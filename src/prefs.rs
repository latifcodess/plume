//! Configuration appliquée : fichiers et dossiers de Plume, apparence (CSS, couleurs, pages
//! plume://), rechargement à chaud de config.txt et réglages de la page plume://settings.

use std::{fmt::Write, path::{Path, PathBuf}, sync::RwLock, time::SystemTime};

use tao::window::{Theme, Window};

use crate::{
    App,
    SETTINGS,
    adblock::start_blocker,
    bar::js_str,
    config::{self, Config, ThemePref},
    local_page,
    settings,
    style::{self, Kind},
    window::Tab,
};

/// CSS d'apparence (config) et texte du nouvel onglet, lus par le gestionnaire plume:// (qui
/// peut tourner sur un autre fil, d'où le verrou).
pub(crate) static PAGES: RwLock<(String, String)> = RwLock::new((String::new(), String::new()));

/// Contenu du fichier ui-css (déjà nettoyé), ajouté après le style de Plume.
static UI_CSS: RwLock<String> = RwLock::new(String::new());

/// Taille maximale du fichier ui-css.
const UI_CSS_MAX: u64 = 512 * 1024;

/// Fichier d'un thème : dossier themes/ à côté de config.txt, « nom » ou « nom.txt ».
fn theme_files(name: &str) -> Vec<PathBuf> {
    config_dir().map(|d| d.join("themes")).map_or(Vec::new(), |d| vec![d.join(name), d.join(format!("{name}.txt"))])
}

/// Contenu d'un thème : fichier du dossier themes/, sinon thème intégré.
pub(crate) fn theme_text(name: &str) -> Option<String> {
    theme_files(name).iter().find_map(|p| std::fs::read_to_string(p).ok()).or_else(|| config::builtin_theme(name))
}

/// Lit config.txt avec les thèmes du dossier themes/.
pub(crate) fn parse_config(text: &str, prev: &Config) -> (Config, Vec<String>) {
    Config::parse_with(text, prev, &theme_text)
}

/// Chemin du fichier ui-css : « ~/ » = dossier personnel, relatif = dossier de config.txt.
fn ui_css_path(c: &Config) -> Option<PathBuf> {
    let v = c.ui_css.trim();
    if v.is_empty() {
        return None;
    }
    let p = match v.strip_prefix("~/") {
        Some(rest) => dirs::home_dir()?.join(rest),
        None => PathBuf::from(v),
    };
    if p.is_absolute() { Some(p) } else { config_dir().map(|d| d.join(p)) }
}

/// Charge le fichier ui-css de la config ; `Some(avertissement)` s'il est illisible.
pub(crate) fn load_ui_css(c: &Config) -> Option<String> {
    let (css, warning) = match ui_css_path(c) {
        None => (String::new(), None),
        Some(p) => match std::fs::metadata(&p) {
            Ok(m) if m.len() > UI_CSS_MAX => (String::new(), Some(format!("ui-css : {} dépasse 512 Ko, ignoré", p.display()))),
            _ => match std::fs::read_to_string(&p) {
                // Glissé dans une balise <style> des pages internes : « </ » n'en sort pas.
                Ok(css) => (css.replace("</", "<\\/"), None),
                Err(e) => (String::new(), Some(format!("ui-css : {} illisible ({e})", p.display()))),
            },
        },
    };
    *UI_CSS.write().unwrap_or_else(|e| e.into_inner()) = css;
    warning
}

/// Fichiers dont la modification recharge la configuration : thèmes utilisés et ui-css.
pub(crate) fn watched_files(c: &Config) -> Vec<(PathBuf, Option<SystemTime>)> {
    let mut files: Vec<PathBuf> = Vec::new();
    if !c.themes.is_empty() {
        let (light, dark) = config::theme_names(&c.themes);
        files.extend(theme_files(light));
        if dark != light {
            files.extend(theme_files(dark));
        }
    }
    files.extend(ui_css_path(c));
    files.into_iter().map(|p| { let t = mtime(&p); (p, t) }).collect()
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Taille et position de la fenêtre (remember-window) : data_dir/window.txt, « x y largeur hauteur ».
pub(crate) fn read_geometry() -> Option<(f64, f64, f64, f64)> {
    let text = std::fs::read_to_string(data_dir()?.join("window.txt")).ok()?;
    let v: Vec<f64> = text.split_whitespace().filter_map(|x| x.parse().ok()).filter(|x: &f64| x.is_finite()).collect();
    match v[..] {
        [x, y, w, h] if w >= 300.0 && h >= 200.0 => Some((x, y, w, h)),
        _ => None,
    }
}

pub(crate) fn write_geometry((x, y, w, h): (f64, f64, f64, f64)) {
    if let Some(dir) = data_dir() {
        let _ = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join("window.txt"), format!("{x} {y} {w} {h}\n")));
    }
}

/// Zoom mémorisé par site (remember-zoom) : data_dir/zoom.txt, « domaine zoom » par ligne.
pub(crate) struct SiteZoom {
    path: Option<PathBuf>,
    zooms: std::collections::BTreeMap<String, f64>,
}

impl SiteZoom {
    pub(crate) fn load() -> SiteZoom {
        let path = data_dir().map(|d| d.join("zoom.txt"));
        let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        let zooms = text
            .lines()
            .filter_map(|l| l.split_once(' '))
            .filter_map(|(h, z)| Some((h.to_owned(), z.trim().parse::<f64>().ok().filter(|z| (0.3..=3.0).contains(z))?)))
            .collect();
        SiteZoom { path, zooms }
    }

    pub(crate) fn get(&self, host: &str) -> Option<f64> {
        self.zooms.get(host).copied()
    }

    /// Mémorise le zoom d'un site (`default` = oublié) et réécrit le fichier.
    pub(crate) fn set(&mut self, host: &str, zoom: f64, default: f64) {
        if (zoom - default).abs() < 1e-6 {
            self.zooms.remove(host);
        } else {
            self.zooms.insert(host.to_owned(), zoom);
        }
        let Some(path) = &self.path else { return };
        let text: String = self.zooms.iter().map(|(h, z)| format!("{h} {z}\n")).collect();
        let _ = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(path, text));
    }
}

/// Fond de fenêtre, identique à `--bg` dans bar.html (ou à la couleur de la config) : pas de
/// flash blanc.
pub(crate) fn bg_color(theme: Theme, cfg: &Config) -> (u8, u8, u8, u8) {
    let (palette, builtin) = match theme {
        Theme::Dark => (&cfg.dark, (30, 30, 32)),
        _ => (&cfg.light, (240, 240, 242)),
    };
    let config::Rgb(r, g, b) = palette.background.unwrap_or(config::Rgb(builtin.0, builtin.1, builtin.2));
    (r, g, b, 255)
}

/// Thème affiché par une fenêtre : celui de la config, sinon celui du système.
pub(crate) fn effective_theme(window: &Window, pref: ThemePref) -> Theme {
    match pref {
        ThemePref::Light => Theme::Light,
        ThemePref::Dark => Theme::Dark,
        ThemePref::System => window.theme(),
    }
}

/// CSS d'apparence commun à la barre et aux pages plume:// : variables, puis couleurs par
/// thème. Valeurs déjà validées (couleurs hex, police sans caractère spécial).
pub(crate) fn appearance_css(c: &Config) -> String {
    let mut css = format!(
        ":root{{--bar-h:{}px;--font-size:{}px;--tab-max:{};--tab-justify:{};--tab-gap:{}px;--bar-pad:{}px;--addr-pad:{}px",
        c.bar_height,
        c.font_size,
        // 0 = pas de limite.
        if c.tab_max_width > 0.0 { format!("{}px", c.tab_max_width) } else { "none".into() },
        if c.tab_center { "center" } else { "flex-start" },
        c.tab_gap,
        c.bar_padding,
        c.address_bar_padding,
    );
    let _ = write!(css, ";--private:{}", c.private_accent.css());
    if !c.font_family.is_empty() {
        let _ = write!(css, ";--font:{}, -apple-system, BlinkMacSystemFont, system-ui, sans-serif", c.font_family);
    }
    // Clés de style réglées (valeurs déjà validées) ; les autres gardent le repli du HTML.
    for sk in style::STYLE.iter().filter(|s| !s.var.is_empty() && s.kind != Kind::Color) {
        if let Some(v) = c.style(sk.key) {
            let _ = write!(css, ";--{}:{v}", sk.var);
        }
    }
    css.push('}');
    let vars = |p: &config::Palette| {
        let mut v = String::new();
        for (name, color) in [("bg", p.background), ("fg", p.foreground), ("accent", p.accent)] {
            if let Some(color) = color {
                let _ = write!(v, "--{name}:{};", color.css());
            }
        }
        for (name, color) in &p.fine {
            let _ = write!(v, "--{name}:{};", color.css());
        }
        v
    };
    for (scheme, p) in [("light", &c.light), ("dark", &c.dark)] {
        let v = vars(p);
        if !v.is_empty() {
            let _ = write!(css, "@media (prefers-color-scheme: {scheme}){{:root{{{v}}}}}");
        }
    }
    for (shown, id) in [
        (c.show_nav_buttons, "back"),
        (c.show_nav_buttons, "fwd"),
        (c.show_new_tab_button, "new"),
        (c.show_settings_button, "gear"),
        (c.show_menu_button, "more"),
    ] {
        if !shown {
            let _ = write!(css, "#{id}{{display:none}}");
        }
    }
    // Clés on/off réglées à false : leur règle.
    for sk in style::STYLE {
        if let (Kind::Off(rule), Some("false")) = (sk.kind, c.style(sk.key)) {
            css.push_str(rule);
        }
    }
    // ui-css en dernier : il l'emporte sur tout le reste.
    let ui = UI_CSS.read().unwrap_or_else(|e| e.into_inner());
    if !ui.is_empty() {
        css.push('\n');
        css.push_str(&ui);
    }
    css
}

/// Texte brut glissé dans du HTML.
pub(crate) fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Apparence et texte du nouvel onglet pour les pages plume:// ; `true` si ça a changé.
pub(crate) fn set_pages(c: &Config) -> bool {
    let pages = (appearance_css(c), c.newtab_text.clone());
    let mut current = PAGES.write().unwrap_or_else(|e| e.into_inner());
    std::mem::replace(&mut *current, pages) != *current
}

/// Page plume:// avec l'apparence de la config.
pub(crate) fn local_html(page: &str) -> String {
    let pages = PAGES.read().unwrap_or_else(|e| e.into_inner());
    page.replace("/*CSS*/", &pages.0).replace("<!--TEXT-->", &html_escape(&pages.1))
}

/// Dossier Plume dans `base` : « Plume », ou « plume » sous Linux.
pub(crate) fn plume_dir(base: Option<PathBuf>) -> Option<PathBuf> {
    Some(base?.join(if cfg!(target_os = "linux") { "plume" } else { "Plume" }))
}

/// ~/Library/Application Support/Plume, %APPDATA%\Plume ou ~/.config/plume.
pub(crate) fn config_dir() -> Option<PathBuf> {
    plume_dir(dirs::config_dir())
}

/// Données de Plume (historique, cache du bloqueur) : ~/Library/Application Support/Plume,
/// %APPDATA%\Plume ou ~/.local/share/plume.
pub(crate) fn data_dir() -> Option<PathBuf> {
    plume_dir(dirs::data_dir())
}

/// Envoie l'état des réglages aux onglets qui affichent plume://settings.
pub(crate) fn send_settings(tabs: &[Tab], state: &settings::State) {
    let js = settings::state_js(state);
    for view in tabs.iter().filter(|t| local_page(&t.url) == Some("settings")).filter_map(|t| t.view.as_ref()) {
        let _ = view.evaluate_script(&js);
    }
}

/// Lit config.txt : texte et date de modification (vide si le fichier manque).
pub(crate) fn read_config(path: Option<&Path>) -> (String, Option<SystemTime>) {
    let Some(path) = path else { return (String::new(), None) };
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    (std::fs::read_to_string(path).unwrap_or_default(), mtime)
}

/// Message de la barre pour les avertissements de config.txt (le détail est dans le terminal).
pub(crate) fn warnings_notice(warnings: &[String]) -> Option<String> {
    match warnings {
        [] => None,
        [one] => Some(format!("config.txt, {one}")),
        [first, ..] => Some(format!("config.txt : {} erreurs, dont {first}", warnings.len())),
    }
}

/// Ouvre un fichier avec l'application par défaut du système. Jamais par un interpréteur de
/// commandes : le nom vient du web.
pub(crate) fn open_path(path: &Path) {
    #[cfg(target_os = "macos")]
    // Chemin absolu (dossier de téléchargement) : jamais lu comme une option.
    let cmd = std::process::Command::new("open").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let cmd = std::process::Command::new("explorer.exe").arg(path).spawn();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let cmd = std::process::Command::new("xdg-open").arg(path).spawn();
    if let Err(e) = cmd {
        eprintln!("plume: impossible d'ouvrir {} : {e}", path.display());
    }
}

/// Affiche le fichier dans le Finder (sélectionné), l'Explorateur, ou ouvre son dossier (Linux).
pub(crate) fn reveal_path(path: &Path) {
    #[cfg(target_os = "macos")]
    let cmd = std::process::Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let cmd = {
        use std::os::windows::process::CommandExt;
        // explorer lit « /select,"chemin" » tel quel : guillemets posés ici, pas par Rust. Un nom
        // de fichier Windows ne peut pas contenir de guillemet.
        std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn()
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let cmd = std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn();
    if let Err(e) = cmd {
        eprintln!("plume: impossible d'afficher {} : {e}", path.display());
    }
}

/// Ouvre le sélecteur de mots de passe du système, comme Édition > Remplissage automatique >
/// Mots de passe… : même commande (`_handleInsertFromPasswordsCommand:`, celle de l'item
/// qu'AppKit ajoute au menu Édition), envoyée au premier répondeur. false : personne ne l'a
/// traitée (aucun champ actif, ou commande absente de cette version de macOS).
#[cfg(target_os = "macos")]
pub(crate) fn autofill_passwords() -> bool {
    let Some(mtm) = objc2::MainThreadMarker::new() else { return false };
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    unsafe { app.sendAction_to_from(objc2::sel!(_handleInsertFromPasswordsCommand:), None, None) }
}

/// Ouvre config.txt dans l'éditeur par défaut du système (créé s'il manque).
pub(crate) fn open_in_editor(path: &Path) {
    if !path.exists() {
        let header = "# Configuration de Plume : une option par ligne, « clé = valeur ».\n\
                      # Toutes les clés et leur valeur par défaut : plume --show-default-config\n";
        let _ = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(path, header));
    }
    #[cfg(target_os = "macos")]
    let cmd = std::process::Command::new("open").arg("-t").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let cmd = std::process::Command::new("notepad.exe").arg(path).spawn();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let cmd = std::process::Command::new("xdg-open").arg(path).spawn();
    if let Err(e) = cmd {
        eprintln!("plume: impossible d'ouvrir {} : {e}", path.display());
    }
}

impl App {
    pub(crate) fn send_settings(&self) {
        let state = settings::State {
            search: &self.cfg.search,
            search_url: &self.cfg.search_url,
            config_path: self.config_path.as_ref().map_or(String::new(), |p| p.display().to_string()),
            adblock: self.cfg.adblock,
            default_browser: self.default_browser.is,
            history: self.cfg.history,
            entries: self.history.len(),
            unload_min: self.cfg.unload_after,
            allowed: self.shared.blocker.allowed(),
            bookmarks: &self.bookmarks.items,
        };
        for w in &self.wins {
            send_settings(&w.tabs, &state);
        }
    }

    /// Relit config.txt et applique la configuration. `notify` : confirme dans la barre.
    /// Les valeurs invalides sont signalées (terminal et barre) et gardent leur valeur actuelle.
    pub(crate) fn reload_config(&mut self, notify: bool) {
        self.reload_bookmarks();
        let (text, mtime) = read_config(self.config_path.as_deref());
        self.config_mtime = mtime;
        let (cfg, mut warnings) = parse_config(&text, &self.cfg);
        warnings.extend(load_ui_css(&cfg));
        for w in &warnings {
            eprintln!("plume: config.txt, {w}");
        }
        self.watched = watched_files(&cfg);
        self.apply_config(cfg);
        let Some(win) = self.target(None).map(|i| &self.wins[i]) else { return };
        match warnings_notice(&warnings) {
            Some(text) => win.notice(&text, true),
            None if notify => win.notice("Configuration rechargée", false),
            None => {}
        }
    }

    /// config.txt modifié depuis la dernière lecture (fenêtre revenue au premier plan).
    pub(crate) fn config_changed(&self) -> bool {
        read_config(self.config_path.as_deref()).1 != self.config_mtime
            || self.watched.iter().any(|(p, t)| mtime(p) != *t)
    }

    /// Applique une nouvelle configuration, sans redémarrer.
    pub(crate) fn apply_config(&mut self, new: Config) {
        let old = std::mem::replace(&mut self.cfg, new);
        let c = &self.cfg;
        self.shared.bar_h.set(c.bar_height);
        self.shared.theme.set(c.theme);
        self.shared.prefs.set(crate::window::TabPrefs::of(c));
        *self.shared.user_agent.borrow_mut() = c.user_agent.clone();
        self.shared.downloads.dir.replace(c.download_dir.clone());
        self.shared.downloads.ask.set(c.download_ask);
        let css = appearance_css(c);
        let pages_changed = set_pages(c);
        for w in &self.wins {
            let _ = w.bar.evaluate_script(&format!("style({})", js_str(&css)));
            w.apply_theme(c);
            if c.bar_height != old.bar_height {
                #[cfg(target_os = "macos")]
                {
                    use tao::platform::macos::WindowExtMacOS;
                    w.window.set_traffic_light_inset(crate::window::traffic_lights(c.bar_height));
                }
                w.relayout(c.bar_height);
            }
            // Pages plume:// servies avec l'ancienne apparence : rechargées.
            if pages_changed {
                for view in w.tabs.iter().filter(|t| local_page(&t.url).is_some()).filter_map(|t| t.view.as_ref()) {
                    let _ = view.reload();
                }
            }
        }
        if c.adblock != old.adblock {
            let blocker = &self.shared.blocker;
            blocker.set_enabled(c.adblock);
            start_blocker(blocker, &self.shared.proxy); // première activation
            // Listes mises ou retirées tout de suite ; effet au prochain chargement.
            for w in &self.wins {
                w.apply_blocker(blocker);
            }
        }
        if c.keybinds != old.keybinds {
            self.menus.apply_keybinds(c);
        }
        if c.show_bookmarks != old.show_bookmarks || c.suggest_domain != old.suggest_domain {
            self.push_bookmarks();
        }
        self.sync_default_banner(); // check-default-browser
        self.send_settings();
        self.render_all();
        self.sync_menu();
    }

    /// Change une clé dans config.txt (commentaires et ordre gardés), puis relit le fichier.
    pub(crate) fn write_config(&mut self, key: &str, value: &str) {
        let Some(path) = self.config_path.clone() else { return };
        let (text, _) = read_config(Some(&path));
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|_| std::fs::write(&path, config::set_value(&text, key, value)));
        if let Err(e) = written {
            eprintln!("plume: impossible d'écrire {} : {e}", path.display());
        }
        self.reload_config(false);
    }

    /// Ouvre plume://settings, ou bascule sur l'onglet qui l'affiche déjà (dans n'importe quelle
    /// fenêtre, alors mise au premier plan).
    pub(crate) fn open_settings(&mut self, target: usize) {
        self.open_page(target, "settings", SETTINGS);
    }

    /// Ouvre la page interne `page` (adresse `url`), ou bascule sur l'onglet qui l'affiche déjà.
    pub(crate) fn open_page(&mut self, target: usize, page: &str, url: &str) {
        let found = self.wins.iter().enumerate().find_map(|(w, win)| {
            win.tabs.iter().position(|t| local_page(&t.url) == Some(page)).map(|i| (w, i))
        });
        match found {
            Some((w, i)) => {
                self.wins[w].switch(&self.shared, i);
                if w != target {
                    self.wins[w].window.set_focus();
                }
            }
            None => {
                let id = self.new_id();
                self.wins[target].open(&self.shared, id, url);
            }
        }
    }

    pub(crate) fn apply_setting(&mut self, setting: settings::Setting) {
        use settings::Setting;
        let bool_str = |on: bool| if on { "true" } else { "false" };
        match setting {
            Setting::Get => self.send_settings(),
            Setting::Search(name) => self.write_config("search", &name), // prochaine recherche
            Setting::Adblock(on) => self.write_config("adblock", bool_str(on)),
            Setting::History(on) => self.write_config("history", bool_str(on)),
            // Avec un thème de couleurs choisi (theme = nom), l'apparence va dans appearance.
            Setting::Theme(name) => {
                // Une ligne appearance existante l'emporterait aussi sur theme : c'est elle qu'on change.
                let (text, _) = read_config(self.config_path.as_deref());
                let has_appearance = text.lines().any(|l| l.split_once('=').is_some_and(|(k, _)| k.trim() == "appearance"));
                let key = if self.cfg.themes.is_empty() && !has_appearance { "theme" } else { "appearance" };
                self.write_config(key, &name)
            }
            Setting::UnloadAfter(min) => self.write_config("unload-after", &min.to_string()), // prochaine vérification
            Setting::Unallow(domain) => {
                self.shared.blocker.unallow(&domain); // prochain chargement
                self.send_settings();
            }
            Setting::ClearHistory => {
                self.history.clear();
                self.send_settings();
                self.send_history();
            }
            Setting::OpenConfig => {
                if let Some(path) = &self.config_path {
                    open_in_editor(path);
                    self.config_mtime = read_config(Some(path)).1; // fichier créé : pas un changement
                }
            }
            Setting::ReloadConfig => self.reload_config(true),
            Setting::DefaultBrowser => self.request_default_browser(),
            Setting::CheckDefaultBrowser(on) => self.write_config("check-default-browser", bool_str(on)),
            Setting::BookmarkRename(i, name) => {
                self.bookmarks.rename(i, &name);
                self.push_bookmarks();
            }
            Setting::BookmarkRemove(i) => {
                self.bookmarks.remove(i);
                self.push_bookmarks();
            }
            Setting::BookmarkMove(i, up) => {
                self.bookmarks.move_by(i, up);
                self.push_bookmarks();
            }
        }
    }
}
