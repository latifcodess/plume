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
    window::Tab,
};

/// CSS d'apparence (config) et texte du nouvel onglet, lus par le gestionnaire plume:// (qui
/// peut tourner sur un autre fil, d'où le verrou).
pub(crate) static PAGES: RwLock<(String, String)> = RwLock::new((String::new(), String::new()));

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
    css.push('}');
    let vars = |p: &config::Palette| {
        let mut v = String::new();
        for (name, color) in [("bg", p.background), ("fg", p.foreground), ("accent", p.accent)] {
            if let Some(color) = color {
                let _ = write!(v, "--{name}:{};", color.css());
            }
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
        let (cfg, warnings) = Config::parse(&text, &self.cfg);
        for w in &warnings {
            eprintln!("plume: config.txt, {w}");
        }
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
    }

    /// Applique une nouvelle configuration, sans redémarrer.
    pub(crate) fn apply_config(&mut self, new: Config) {
        let old = std::mem::replace(&mut self.cfg, new);
        let c = &self.cfg;
        self.shared.bar_h.set(c.bar_height);
        self.shared.theme.set(c.theme);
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
        if c.show_bookmarks != old.show_bookmarks {
            self.push_bookmarks();
        }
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
            Setting::Theme(name) => self.write_config("theme", &name),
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
