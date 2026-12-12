//! Fichier de configuration, façon Ghostty : `clé = valeur`, lignes `#` ignorées, clés en
//! kebab-case (les anciens noms en snake_case restent lus), `keybind` répétable.
//!
//! Une valeur invalide est signalée et la valeur précédente est gardée (celle de la
//! configuration en cours au rechargement, sinon celle par défaut).

use muda::accelerator::{Accelerator, Code, Modifiers};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ThemePref {
    System,
    Light,
    Dark,
}

impl ThemePref {
    pub fn name(self) -> &'static str {
        match self {
            ThemePref::System => "system",
            ThemePref::Light => "light",
            ThemePref::Dark => "dark",
        }
    }
}

/// Couleurs choisies pour un thème (`None` = couleur intégrée).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Palette {
    pub background: Option<Rgb>,
    pub foreground: Option<Rgb>,
    pub accent: Option<Rgb>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// `#rgb` ou `#rrggbb` (le « # » est facultatif).
    pub fn parse(s: &str) -> Option<Rgb> {
        let h = s.strip_prefix('#').unwrap_or(s);
        if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let d = |i: usize, n: usize| u8::from_str_radix(&h[i..i + n], 16).ok();
        match h.len() {
            3 => Some(Rgb(d(0, 1)? * 17, d(1, 1)? * 17, d(2, 1)? * 17)),
            6 => Some(Rgb(d(0, 2)?, d(2, 2)?, d(4, 2)?)),
            _ => None,
        }
    }

    pub fn css(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
}

/// Actions qu'un raccourci peut déclencher.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    NewTab,
    CloseTab,
    FocusAddressBar,
    NextTab,
    PreviousTab,
    GotoTab(u8),
    NewPrivateWindow,
    OpenSettings,
    ReloadConfig,
    ToggleAdblockSite,
    Reload,
    Back,
    Forward,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    OpenMenu,
    ToggleBookmark,
    OpenHistory,
}

const NAMED_ACTIONS: &[(&str, Action)] = &[
    ("new_tab", Action::NewTab),
    ("close_tab", Action::CloseTab),
    ("focus_address_bar", Action::FocusAddressBar),
    ("next_tab", Action::NextTab),
    ("previous_tab", Action::PreviousTab),
    ("new_private_window", Action::NewPrivateWindow),
    ("open_settings", Action::OpenSettings),
    ("reload_config", Action::ReloadConfig),
    ("toggle_adblock_site", Action::ToggleAdblockSite),
    ("reload", Action::Reload),
    ("back", Action::Back),
    ("forward", Action::Forward),
    ("zoom_in", Action::ZoomIn),
    ("zoom_out", Action::ZoomOut),
    ("zoom_reset", Action::ZoomReset),
    ("open_menu", Action::OpenMenu),
    ("toggle_bookmark", Action::ToggleBookmark),
    ("open_history", Action::OpenHistory),
];

impl Action {
    pub fn parse(s: &str) -> Option<Action> {
        let s = s.trim().to_ascii_lowercase().replace('-', "_");
        if let Some(n) = s.strip_prefix("goto_tab_") {
            return n.parse().ok().filter(|n| (1..=9).contains(n)).map(Action::GotoTab);
        }
        NAMED_ACTIONS.iter().find(|a| a.0 == s).map(|a| a.1)
    }

    /// Nom dans le fichier de configuration (sert aussi d'identifiant d'item de menu).
    pub fn name(self) -> String {
        match self {
            Action::GotoTab(n) => format!("goto_tab_{n}"),
            a => NAMED_ACTIONS.iter().find(|x| x.1 == a).map_or("", |x| x.0).to_owned(),
        }
    }
}

/// Raccourci : touches (texte du fichier, pour l'affichage) et accélérateur du menu natif.
#[derive(Clone, Debug, PartialEq)]
pub struct Keybind {
    pub keys: String,
    pub accel: Accelerator,
    pub action: Action,
}

/// Touches d'un raccourci : modificateurs `cmd` (ou `super`), `ctrl`, `alt` (ou `opt`), `shift`,
/// puis une touche (`t`, `1`, `comma`, `equal`, `minus`, `[`, `tab`, `left`…).
pub fn parse_keys(keys: &str) -> Result<Accelerator, String> {
    let k = keys.trim().to_ascii_lowercase().replace("opt+", "alt+").replace("option+", "alt+");
    let accel: Accelerator = k.parse().map_err(|_| format!("touches « {keys} » non reconnues"))?;
    if accel.modifiers().is_empty() && !matches!(accel.key(), Code::F1 | Code::F2 | Code::F3 | Code::F4 | Code::F5 | Code::F6 | Code::F7 | Code::F8 | Code::F9 | Code::F10 | Code::F11 | Code::F12) {
        return Err(format!("« {keys} » : un raccourci sans modificateur gênerait la saisie"));
    }
    Ok(accel)
}

/// `<touches>=<action>`, `<touches>=unbind` ou `clear`. Coupé au dernier « = » : « cmd+== » marche.
pub enum KeybindLine {
    Bind(Keybind),
    Unbind(Accelerator),
    Clear,
}

pub fn parse_keybind(value: &str) -> Result<KeybindLine, String> {
    if value.trim().eq_ignore_ascii_case("clear") {
        return Ok(KeybindLine::Clear);
    }
    let (keys, action) = value.rsplit_once('=').ok_or("format attendu : <touches>=<action>")?;
    let accel = parse_keys(keys)?;
    if action.trim().eq_ignore_ascii_case("unbind") {
        return Ok(KeybindLine::Unbind(accel));
    }
    let action = Action::parse(action).ok_or_else(|| format!("action « {} » inconnue", action.trim()))?;
    Ok(KeybindLine::Bind(Keybind { keys: keys.trim().to_owned(), accel, action }))
}

/// Raccourcis par défaut (ceux de Plume avant ce fichier, plus les actions ajoutées).
pub fn default_keybinds() -> Vec<String> {
    let m = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
    let mut out: Vec<String> = [
        ("t", "new_tab"),
        ("w", "close_tab"),
        ("l", "focus_address_bar"),
        ("shift+n", "new_private_window"),
        ("comma", "open_settings"),
        ("shift+comma", "reload_config"),
        ("shift+b", "toggle_adblock_site"),
        ("r", "reload"),
        ("[", "back"),
        ("]", "forward"),
        ("equal", "zoom_in"),
        ("minus", "zoom_out"),
        ("0", "zoom_reset"),
        ("d", "toggle_bookmark"),
    ]
    .iter()
    .map(|(k, a)| format!("{m}+{k}={a}"))
    .collect();
    // Historique : ⌘Y sur macOS (comme Safari), Ctrl+H ailleurs.
    out.push(if cfg!(target_os = "macos") { "cmd+y=open_history" } else { "ctrl+h=open_history" }.into());
    if cfg!(target_os = "macos") {
        out.push("cmd+shift+]=next_tab".into());
        out.push("cmd+shift+[=previous_tab".into());
    } else {
        out.push("ctrl+tab=next_tab".into());
        out.push("ctrl+shift+tab=previous_tab".into());
    }
    out.extend((1..=9).map(|n| format!("{m}+{n}=goto_tab_{n}")));
    out
}

/// Moteurs prédéfinis : (nom, nom affiché, URL de recherche avec {q}).
pub const ENGINES: &[(&str, &str, &str)] = &[
    ("google", "Google", "https://www.google.com/search?q={q}"),
    ("duckduckgo", "DuckDuckGo", "https://duckduckgo.com/?q={q}"),
    ("brave", "Brave Search", "https://search.brave.com/search?q={q}"),
    ("startpage", "Startpage", "https://www.startpage.com/sp/search?query={q}"),
    ("ecosia", "Ecosia", "https://www.ecosia.org/search?q={q}"),
];

/// Teinte des fenêtres privées : gris à peine violacé, très discret (l'icône privée suffit
/// à distinguer la fenêtre).
const PRIVATE_ACCENT: Rgb = Rgb(0x8a, 0x86, 0x9c);

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub theme: ThemePref,
    pub light: Palette,
    pub dark: Palette,
    /// Vide = police du système.
    pub font_family: String,
    pub font_size: f64,
    pub bar_height: f64,
    pub tab_max_width: f64,
    pub tab_center: bool,
    /// Espace entre onglets, marge gauche/droite de la zone des onglets (et du champ), et
    /// marge intérieure du texte du champ, en px.
    pub tab_gap: f64,
    pub bar_padding: f64,
    pub address_bar_padding: f64,
    pub show_nav_buttons: bool,
    pub show_new_tab_button: bool,
    pub show_settings_button: bool,
    pub show_menu_button: bool,
    /// Favoris sur la page vide quand le champ est vide.
    pub show_bookmarks: bool,
    pub newtab_text: String,
    pub suggestions_max: usize,
    /// Nom d'un moteur de ENGINES, ou « custom » (search_url).
    pub search: String,
    pub search_url: String,
    pub homepage: String,
    pub history: bool,
    pub adblock: bool,
    /// Teinte de la barre des fenêtres privées.
    pub private_accent: Rgb,
    /// Raccourci de new_private_window actif.
    pub private_shortcut: bool,
    /// Minutes, 0 = jamais.
    pub unload_after: u64,
    /// Raccourcis actifs, dans l'ordre (le premier d'une action va dans le menu).
    pub keybinds: Vec<Keybind>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            theme: ThemePref::System,
            light: Palette::default(),
            dark: Palette::default(),
            font_family: String::new(),
            font_size: 12.0,
            bar_height: 40.0,
            tab_max_width: 0.0,
            tab_center: false,
            tab_gap: 6.0,
            bar_padding: 12.0,
            address_bar_padding: 16.0,
            show_nav_buttons: true,
            show_new_tab_button: true,
            show_settings_button: true,
            show_menu_button: true,
            show_bookmarks: true,
            newtab_text: "Plume".into(),
            suggestions_max: 8,
            search: "google".into(),
            search_url: String::new(),
            homepage: crate::NEWTAB.into(),
            history: true,
            adblock: true,
            private_accent: PRIVATE_ACCENT,
            private_shortcut: true,
            unload_after: 5,
            keybinds: default_keybinds()
                .iter()
                .filter_map(|k| match parse_keybind(k) {
                    Ok(KeybindLine::Bind(b)) => Some(b),
                    _ => None,
                })
                .collect(),
        }
    }
}

/// (groupe, clé, valeur par défaut, commentaire) : ordre de `--show-default-config` et du README.
pub const KEYS: &[(&str, &str, &str, &str)] = &[
    ("Apparence", "theme", "system", "Thème : system (suit le système), light ou dark."),
    ("Apparence", "background", "", "Couleur de fond (#rrggbb) des deux thèmes ; vide = intégrée."),
    ("Apparence", "foreground", "", "Couleur du texte des deux thèmes ; vide = intégrée."),
    ("Apparence", "accent", "", "Couleur d'accent (trait de l'onglet actif, ligne choisie) des deux thèmes ; vide = couleur du texte, atténuée."),
    ("Apparence", "light-background", "", "Fond en thème clair (remplace background) ; vide = #f0f0f2."),
    ("Apparence", "light-foreground", "", "Texte en thème clair ; vide = #1d1d1f."),
    ("Apparence", "light-accent", "", "Accent en thème clair ; vide = couleur du texte, atténuée."),
    ("Apparence", "dark-background", "", "Fond en thème sombre ; vide = #1e1e20."),
    ("Apparence", "dark-foreground", "", "Texte en thème sombre ; vide = #ececee."),
    ("Apparence", "dark-accent", "", "Accent en thème sombre ; vide = couleur du texte, atténuée."),
    ("Apparence", "font-family", "", "Police de la barre et des pages de Plume ; vide = celle du système."),
    ("Apparence", "font-size", "12", "Taille du texte des onglets, en px (9 à 20)."),
    ("Apparence", "bar-height", "40", "Hauteur de la barre, en px (32 à 64)."),
    ("Apparence", "tab-max-width", "0", "Largeur maximale d'un onglet, en px (80 à 600) ; 0 = pas de limite."),
    ("Apparence", "tab-align", "left", "Onglets alignés à gauche (left) ou centrés (center)."),
    ("Apparence", "tab-gap", "6", "Espace entre les onglets, en px (0 à 24)."),
    ("Apparence", "bar-padding", "12", "Marge gauche et droite des onglets et du champ d'adresse, en px (0 à 48)."),
    ("Apparence", "address-bar-padding", "16", "Marge intérieure du texte dans le champ d'adresse, en px (4 à 40)."),
    ("Apparence", "show-nav-buttons", "true", "Boutons précédent et suivant dans la barre (true ou false)."),
    ("Apparence", "show-new-tab-button", "true", "Bouton « + » dans la barre (true ou false)."),
    ("Apparence", "show-settings-button", "true", "Bouton réglages (engrenage) dans la barre (true ou false)."),
    ("Apparence", "show-menu-button", "true", "Bouton menu (⋯) dans la barre (true ou false)."),
    ("Apparence", "newtab-text", "Plume", "Texte au centre de la page nouvel onglet ; vide = rien."),
    ("Apparence", "suggestions-max", "8", "Nombre maximal de suggestions sous la barre (1 à 20)."),
    ("Navigation", "search", "google", "Moteur : google, duckduckgo, brave, startpage, ecosia ou custom."),
    ("Navigation", "search-url", "", "Avec search = custom : URL de recherche, {q} = texte cherché."),
    ("Navigation", "show-bookmarks", "true", "Favoris (bookmarks.txt) sur la page vide quand le champ est vide (true ou false)."),
    ("Navigation", "homepage", "plume://newtab", "Page des nouveaux onglets et fenêtres : plume://newtab ou une URL."),
    ("Confidentialité", "history", "true", "Enregistrer l'historique (true ou false)."),
    ("Confidentialité", "adblock", "true", "Bloqueur de pubs et de traqueurs, macOS (true ou false)."),
    ("Confidentialité", "private-accent", "#8a869c", "Teinte de la barre des fenêtres privées (#rrggbb)."),
    ("Confidentialité", "private-shortcut-enabled", "true", "Raccourci de new_private_window actif (true ou false)."),
    ("Performance", "unload-after", "5", "Minutes avant de décharger un onglet inactif ; 0 = jamais."),
];

fn parse_bool(v: &str) -> Result<bool, String> {
    match v.to_ascii_lowercase().as_str() {
        "true" | "on" | "yes" | "1" => Ok(true),
        "false" | "off" | "no" | "0" => Ok(false),
        _ => Err("true ou false attendu".into()),
    }
}

fn parse_num(v: &str, min: f64, max: f64) -> Result<f64, String> {
    v.trim_end_matches("px")
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && (min..=max).contains(n))
        .ok_or_else(|| format!("nombre entre {min} et {max} attendu"))
}

fn parse_color(v: &str) -> Result<Option<Rgb>, String> {
    if v.is_empty() {
        return Ok(None);
    }
    Rgb::parse(v).map(Some).ok_or_else(|| "couleur #rrggbb attendue".into())
}

/// Adresse de page d'accueil acceptée : plume://newtab ou http(s)://….
fn parse_homepage(v: &str) -> Result<String, String> {
    if crate::is_newtab(v) {
        Ok(crate::NEWTAB.into())
    } else if (v.starts_with("https://") || v.starts_with("http://")) && !v.contains(char::is_whitespace) {
        Ok(v.into())
    } else {
        Err("plume://newtab ou une adresse http(s):// attendue".into())
    }
}

/// Nom canonique d'une clé : minuscules, « _ » → « - » (anciens noms : unload_after…).
pub fn canonical(key: &str) -> String {
    key.trim().to_ascii_lowercase().replace('_', "-")
}

impl Config {
    /// Applique une ligne `key = value` ; `Err` = valeur invalide (rien n'est changé).
    fn set(&mut self, key: &str, v: &str) -> Result<(), String> {
        match key {
            "theme" => {
                self.theme = match v.to_ascii_lowercase().as_str() {
                    "system" | "auto" => ThemePref::System,
                    "light" => ThemePref::Light,
                    "dark" => ThemePref::Dark,
                    _ => return Err("system, light ou dark attendu".into()),
                }
            }
            "background" => {
                let c = parse_color(v)?;
                (self.light.background, self.dark.background) = (c, c);
            }
            "foreground" => {
                let c = parse_color(v)?;
                (self.light.foreground, self.dark.foreground) = (c, c);
            }
            "accent" => {
                let c = parse_color(v)?;
                (self.light.accent, self.dark.accent) = (c, c);
            }
            "light-background" => self.light.background = parse_color(v)?,
            "light-foreground" => self.light.foreground = parse_color(v)?,
            "light-accent" => self.light.accent = parse_color(v)?,
            "dark-background" => self.dark.background = parse_color(v)?,
            "dark-foreground" => self.dark.foreground = parse_color(v)?,
            "dark-accent" => self.dark.accent = parse_color(v)?,
            "font-family" => {
                // Glissée dans du CSS : pas de caractère qui en sortirait.
                const BAD: &[char] = &[';', '{', '}', '<', '>', '\\', '"'];
                if v.contains(BAD) || v.chars().any(char::is_control) {
                    return Err("nom de police attendu (ex. Inter, Helvetica Neue)".into());
                }
                self.font_family = v.into();
            }
            "font-size" => self.font_size = parse_num(v, 9.0, 20.0)?,
            "bar-height" => self.bar_height = parse_num(v, 32.0, 64.0)?.round(),
            "tab-max-width" => {
                let n = parse_num(v, 0.0, 600.0)?;
                self.tab_max_width = if n == 0.0 || n >= 80.0 { n } else { return Err("0 ou nombre entre 80 et 600 attendu".into()) };
            }
            "tab-align" => {
                self.tab_center = match v.to_ascii_lowercase().as_str() {
                    "left" => false,
                    "center" => true,
                    _ => return Err("left ou center attendu".into()),
                }
            }
            "tab-gap" => self.tab_gap = parse_num(v, 0.0, 24.0)?,
            "bar-padding" => self.bar_padding = parse_num(v, 0.0, 48.0)?,
            "address-bar-padding" => self.address_bar_padding = parse_num(v, 4.0, 40.0)?,
            "show-nav-buttons" => self.show_nav_buttons = parse_bool(v)?,
            "show-new-tab-button" => self.show_new_tab_button = parse_bool(v)?,
            "show-settings-button" => self.show_settings_button = parse_bool(v)?,
            "show-menu-button" => self.show_menu_button = parse_bool(v)?,
            "show-bookmarks" => self.show_bookmarks = parse_bool(v)?,
            "newtab-text" => {
                if v.chars().count() > 200 || v.chars().any(char::is_control) {
                    return Err("texte d'une ligne de 200 caractères au plus attendu".into());
                }
                self.newtab_text = v.into();
            }
            "suggestions-max" => self.suggestions_max = parse_num(v, 1.0, 20.0)? as usize,
            "search" => {
                let v = v.to_ascii_lowercase();
                if v != "custom" && !ENGINES.iter().any(|e| e.0 == v) {
                    let known: Vec<_> = ENGINES.iter().map(|e| e.0).collect();
                    return Err(format!("{} ou custom attendu", known.join(", ")));
                }
                self.search = v;
            }
            "search-url" => {
                if !v.is_empty() && (!(v.starts_with("https://") || v.starts_with("http://")) || !v.contains("{q}")) {
                    return Err("URL http(s):// contenant {q} attendue".into());
                }
                self.search_url = v.into();
            }
            "homepage" => self.homepage = parse_homepage(v)?,
            "history" => self.history = parse_bool(v)?,
            "adblock" => self.adblock = parse_bool(v)?,
            "private-accent" => self.private_accent = parse_color(v)?.ok_or("couleur #rrggbb attendue")?,
            "private-shortcut-enabled" => self.private_shortcut = parse_bool(v)?,
            "unload-after" => {
                self.unload_after = v.parse().ok().filter(|m| *m <= 7 * 24 * 60).ok_or("nombre de minutes attendu (0 = jamais)")?
            }
            _ => return Err("clé inconnue".into()),
        }
        Ok(())
    }

    /// Reprend dans `prev` la valeur d'une clé dont toutes les lignes étaient invalides.
    fn keep(&mut self, prev: &Config, key: &str) {
        match key {
            "theme" => self.theme = prev.theme,
            "background" | "foreground" | "accent" | "light-background" | "light-foreground" | "light-accent"
            | "dark-background" | "dark-foreground" | "dark-accent" => {
                let (light, dark) = (&prev.light, &prev.dark);
                match key {
                    "background" => (self.light.background, self.dark.background) = (light.background, dark.background),
                    "foreground" => (self.light.foreground, self.dark.foreground) = (light.foreground, dark.foreground),
                    "accent" => (self.light.accent, self.dark.accent) = (light.accent, dark.accent),
                    "light-background" => self.light.background = light.background,
                    "light-foreground" => self.light.foreground = light.foreground,
                    "light-accent" => self.light.accent = light.accent,
                    "dark-background" => self.dark.background = dark.background,
                    "dark-foreground" => self.dark.foreground = dark.foreground,
                    _ => self.dark.accent = dark.accent,
                }
            }
            "font-family" => self.font_family = prev.font_family.clone(),
            "font-size" => self.font_size = prev.font_size,
            "bar-height" => self.bar_height = prev.bar_height,
            "tab-max-width" => self.tab_max_width = prev.tab_max_width,
            "tab-align" => self.tab_center = prev.tab_center,
            "tab-gap" => self.tab_gap = prev.tab_gap,
            "bar-padding" => self.bar_padding = prev.bar_padding,
            "address-bar-padding" => self.address_bar_padding = prev.address_bar_padding,
            "show-nav-buttons" => self.show_nav_buttons = prev.show_nav_buttons,
            "show-new-tab-button" => self.show_new_tab_button = prev.show_new_tab_button,
            "show-settings-button" => self.show_settings_button = prev.show_settings_button,
            "show-menu-button" => self.show_menu_button = prev.show_menu_button,
            "show-bookmarks" => self.show_bookmarks = prev.show_bookmarks,
            "newtab-text" => self.newtab_text = prev.newtab_text.clone(),
            "suggestions-max" => self.suggestions_max = prev.suggestions_max,
            "search" => self.search = prev.search.clone(),
            "search-url" => self.search_url = prev.search_url.clone(),
            "homepage" => self.homepage = prev.homepage.clone(),
            "history" => self.history = prev.history,
            "adblock" => self.adblock = prev.adblock,
            "private-accent" => self.private_accent = prev.private_accent,
            "private-shortcut-enabled" => self.private_shortcut = prev.private_shortcut,
            "unload-after" => self.unload_after = prev.unload_after,
            _ => {}
        }
    }

    /// Lit le fichier. `prev` = configuration en cours (valeurs gardées si invalides).
    /// Renvoie aussi les avertissements, un par ligne fautive.
    pub fn parse(text: &str, prev: &Config) -> (Config, Vec<String>) {
        let mut c = Config::default();
        let mut warnings = Vec::new();
        let (mut valid, mut invalid): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let at = format!("ligne {}", n + 1);
            let Some((k, v)) = line.split_once('=') else {
                warnings.push(format!("{at} : « {line} » ignorée (clé = valeur attendu)"));
                continue;
            };
            let key = canonical(k);
            let v = v.trim();
            let v = v.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(v);
            if key == "keybind" {
                match parse_keybind(v) {
                    Ok(KeybindLine::Clear) => c.keybinds.clear(),
                    Ok(KeybindLine::Unbind(a)) => c.keybinds.retain(|b| b.accel != a),
                    Ok(KeybindLine::Bind(b)) => {
                        c.keybinds.retain(|x| x.accel != b.accel);
                        c.keybinds.push(b);
                    }
                    Err(e) => warnings.push(format!("{at} : keybind = {v} ignoré ({e})")),
                }
                continue;
            }
            match c.set(&key, v) {
                Ok(()) => valid.push(key),
                Err(e) if e == "clé inconnue" => warnings.push(format!("{at} : clé inconnue « {} », ignorée", k.trim())),
                Err(e) => {
                    warnings.push(format!("{at} : valeur « {v} » invalide pour {key} ({e}), valeur précédente gardée"));
                    invalid.push(key);
                }
            }
        }
        for key in invalid.iter().filter(|k| !valid.contains(k)) {
            c.keep(prev, key);
        }
        if !c.private_shortcut {
            c.keybinds.retain(|b| b.action != Action::NewPrivateWindow);
        }
        if c.search == "custom" && c.search_url.is_empty() {
            warnings.push("search = custom sans search-url : moteur précédent gardé".into());
            c.search = if prev.search == "custom" && prev.search_url.is_empty() { "google".into() } else { prev.search.clone() };
            if c.search == "custom" {
                c.search_url = prev.search_url.clone();
            }
        }
        (c, warnings)
    }

    /// URL de recherche, {q} = texte cherché.
    pub fn search_template(&self) -> &str {
        match ENGINES.iter().find(|e| e.0 == self.search) {
            Some(e) => e.2,
            None => &self.search_url,
        }
    }

    /// Le raccourci affiché pour une action (le premier qui la déclenche).
    pub fn keybind(&self, action: Action) -> Option<&Keybind> {
        self.keybinds.iter().find(|b| b.action == action)
    }
}

/// Texte de `plume --show-default-config`.
pub fn default_config_text() -> String {
    let mut out = String::from(
        "# Configuration de Plume : valeurs par défaut.\n# Une option par ligne, « clé = valeur » ; les lignes qui commencent par # sont ignorées.\n",
    );
    let mut group = "";
    for (g, key, value, help) in KEYS {
        if *g != group {
            group = g;
            out.push_str(&format!("\n# --- {g} ---\n\n"));
        }
        out.push_str(format!("# {help}\n{key} = {value}").trim_end());
        out.push('\n');
    }
    out.push_str(
        "\n# --- Raccourcis ---\n\n# keybind = <touches>=<action>, répétable. Modificateurs : cmd (ou super), ctrl, alt, shift.\n\
         # <touches>=unbind retire un raccourci par défaut ; « keybind = clear » les retire tous.\n\
         # Actions : new_tab, close_tab, focus_address_bar, next_tab, previous_tab, goto_tab_1 à goto_tab_9,\n\
         # new_private_window, open_settings, reload_config, toggle_adblock_site, reload, back, forward,\n\
         # zoom_in, zoom_out, zoom_reset, open_menu, toggle_bookmark, open_history.\n",
    );
    for k in default_keybinds() {
        out.push_str(&format!("keybind = {k}\n"));
    }
    out
}

/// Raccourci tel qu'affiché dans un menu : « ⇧⌘N » sur macOS, « Ctrl+Shift+N » ailleurs.
pub fn display_accel(a: &Accelerator) -> String {
    let key = match a.key() {
        Code::Comma => ",".into(),
        Code::Period => ".".into(),
        Code::Equal => "=".into(),
        Code::Minus => "-".into(),
        Code::BracketLeft => "[".into(),
        Code::BracketRight => "]".into(),
        Code::Slash => "/".into(),
        Code::Semicolon => ";".into(),
        Code::Quote => "'".into(),
        Code::Backquote => "`".into(),
        Code::Backslash => "\\".into(),
        Code::Tab => if cfg!(target_os = "macos") { "⇥" } else { "Tab" }.into(),
        Code::ArrowLeft => "←".into(),
        Code::ArrowRight => "→".into(),
        Code::ArrowUp => "↑".into(),
        Code::ArrowDown => "↓".into(),
        Code::Enter => "↩".into(),
        Code::Space => if cfg!(target_os = "macos") { "␣" } else { "Space" }.into(),
        k => {
            let s = k.to_string();
            s.strip_prefix("Key").or_else(|| s.strip_prefix("Digit")).unwrap_or(&s).to_owned()
        }
    };
    let m = a.modifiers();
    if cfg!(target_os = "macos") {
        let mut out = String::new();
        for (flag, sym) in [(Modifiers::CONTROL, "⌃"), (Modifiers::ALT, "⌥"), (Modifiers::SHIFT, "⇧"), (Modifiers::META, "⌘")] {
            if m.contains(flag) {
                out.push_str(sym);
            }
        }
        out + &key
    } else {
        let mut parts: Vec<&str> = Vec::new();
        for (flag, name) in [(Modifiers::CONTROL, "Ctrl"), (Modifiers::META, "Win"), (Modifiers::ALT, "Alt"), (Modifiers::SHIFT, "Shift")] {
            if m.contains(flag) {
                parts.push(name);
            }
        }
        parts.push(&key);
        parts.join("+")
    }
}

/// Remplace la valeur de `key` dans le texte du fichier : la première ligne de cette clé (ou de
/// son ancien nom) est réécrite avec le nouveau nom, les suivantes retirées. Commentaires, lignes
/// inconnues et ordre restent tels quels ; la ligne est ajoutée à la fin si elle manque.
pub fn set_value(text: &str, key: &str, value: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut done = false;
    for line in text.lines() {
        let is_key = !line.trim_start().starts_with('#') && line.split_once('=').is_some_and(|(k, _)| canonical(k) == key);
        if !is_key {
            out.push(line.to_owned());
        } else if !done {
            out.push(format!("{key} = {value}"));
            done = true;
        }
    }
    if !done {
        out.push(format!("{key} = {value}"));
    }
    let mut text = out.join("\n");
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip() {
        // Le texte de --show-default-config redonne exactement la configuration par défaut.
        let (c, w) = Config::parse(&default_config_text(), &Config::default());
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(c, Config::default());
        for (_, key, _, _) in KEYS {
            assert!(default_config_text().contains(&format!("\n{key} =")), "{key}");
        }
    }

    #[test]
    fn old_names_and_values() {
        let (c, w) = Config::parse("search = Ecosia\nunload_after = 12\nadblock = off\nhistory=on\n", &Config::default());
        assert!(w.is_empty(), "{w:?}");
        assert_eq!((c.search.as_str(), c.unload_after, c.adblock, c.history), ("ecosia", 12, false, true));
        assert_eq!(c.search_template(), "https://www.ecosia.org/search?q={q}");
    }

    #[test]
    fn invalid_values_keep_previous() {
        let prev = Config { font_size: 14.0, theme: ThemePref::Dark, ..Config::default() };
        let text = "font-size = 99\ntheme = rose\nbar-height = 48\nbar-height = 10\nfoo = 1\nnot a line\n";
        let (c, w) = Config::parse(text, &prev);
        assert_eq!(c.font_size, 14.0); // invalide → valeur précédente
        assert_eq!(c.theme, ThemePref::Dark);
        assert_eq!(c.bar_height, 48.0); // une ligne valide, puis une invalide → la valide
        assert_eq!(w.len(), 5, "{w:?}");
        assert!(w[0].starts_with("ligne 1 : valeur « 99 » invalide pour font-size"), "{}", w[0]);
        assert!(w[4].contains("« not a line »"));
        // Retirer une ligne revient à la valeur par défaut.
        assert_eq!(Config::parse("", &prev).0.font_size, 12.0);
    }

    #[test]
    fn colors_per_theme() {
        let (c, w) = Config::parse("background = #102030\ndark-background = #abc\naccent = zz\n", &Config::default());
        assert_eq!(w.len(), 1);
        assert_eq!(c.light.background, Some(Rgb(0x10, 0x20, 0x30)));
        assert_eq!(c.dark.background, Some(Rgb(0xaa, 0xbb, 0xcc)));
        assert_eq!(c.light.accent, None);
        assert!(Config::parse("font-family = a;}body{x", &Config::default()).1.len() == 1);
    }

    #[test]
    fn tab_max_width_optional() {
        let d = Config::default();
        assert_eq!(d.tab_max_width, 0.0);
        let (c, w) = Config::parse("tab-max-width = 300", &d);
        assert_eq!((c.tab_max_width, w.len()), (300.0, 0));
        let (c, w) = Config::parse("tab-max-width = 50", &c);
        assert_eq!((c.tab_max_width, w.len()), (300.0, 1)); // invalide : valeur précédente
        assert_eq!(Config::parse("tab-max-width = 0", &c).0.tab_max_width, 0.0);
    }

    #[test]
    fn custom_search() {
        let (c, w) = Config::parse("search = custom\nsearch-url = https://kagi.com/search?q={q}", &Config::default());
        assert!(w.is_empty());
        assert_eq!(c.search_template(), "https://kagi.com/search?q={q}");
        let (c, w) = Config::parse("search = custom", &Config::default());
        assert_eq!((c.search.as_str(), w.len()), ("google", 1));
        assert_eq!(Config::parse("search-url = https://x.example/", &Config::default()).1.len(), 1);
    }

    #[test]
    fn keybinds() {
        let m = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
        let text = format!(
            "keybind = {m}+t=unbind\nkeybind = {m}+shift+t=new_tab\nkeybind = alt+==zoom_in\nkeybind = {m}+w=reload\nkeybind = {m}+k=nope\nkeybind = t=new_tab\n"
        );
        let (c, w) = Config::parse(&text, &Config::default());
        assert_eq!(w.len(), 2, "{w:?}");
        let new_tab = c.keybind(Action::NewTab).unwrap();
        assert_eq!(new_tab.keys, format!("{m}+shift+t"));
        assert_eq!(c.keybind(Action::CloseTab), None); // cmd+w repris par reload
        assert_eq!(c.keybinds.iter().filter(|b| b.action == Action::ZoomIn).count(), 2);
        assert_eq!(Config::parse("keybind = clear", &Config::default()).0.keybinds, vec![]);
        let (c, w) = Config::parse("private-shortcut-enabled = false\nprivate-accent = #123", &Config::default());
        assert!(w.is_empty() && c.keybind(Action::NewPrivateWindow).is_none());
        assert_eq!(c.private_accent, Rgb(0x11, 0x22, 0x33));
        assert_eq!(Action::parse("goto-tab-3"), Some(Action::GotoTab(3)));
        assert_eq!(Action::parse("goto_tab_0"), None);
        assert_eq!(Action::GotoTab(9).name(), "goto_tab_9");
        let a = parse_keys("cmd+shift+n").unwrap();
        assert_eq!(display_accel(&a), if cfg!(target_os = "macos") { "⇧⌘N" } else { "Win+Shift+N" });
        assert_eq!(display_accel(&parse_keys("ctrl+comma").unwrap()), if cfg!(target_os = "macos") { "⌃," } else { "Ctrl+," });
    }

    #[test]
    fn writing_keeps_comments_and_order() {
        let text = "# mon réglage\nsearch = google\nfoo = bar\n  # search = brave\nsearch=ecosia\nunload_after = 3\n";
        assert_eq!(
            set_value(text, "search", "duckduckgo"),
            "# mon réglage\nsearch = duckduckgo\nfoo = bar\n  # search = brave\nunload_after = 3\n"
        );
        // Ancien nom réécrit avec le nouveau, à la même place.
        assert_eq!(set_value("a = 1\nunload_after = 3\nb = 2", "unload-after", "0"), "a = 1\nunload-after = 0\nb = 2\n");
        assert_eq!(set_value("", "theme", "dark"), "theme = dark\n");
    }
}
