//! Fichier de configuration, façon Ghostty : `clé = valeur`, lignes `#` ignorées, clés en
//! kebab-case (les anciens noms en snake_case restent lus), `keybind` répétable.
//!
//! Une valeur invalide est signalée et la valeur précédente est gardée (celle de la
//! configuration en cours au rechargement, sinon celle par défaut).

use std::collections::BTreeMap;

use muda::accelerator::{Accelerator, Code, Modifiers};

use crate::style::{self, Kind, Scheme};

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
    /// Couleurs des éléments (style::STYLE), par variable CSS.
    pub fine: BTreeMap<&'static str, Rgb>,
}

impl Palette {
    /// `self` complété par `under` (thème) là où rien n'est choisi.
    fn over(mut self, under: &Palette) -> Palette {
        self.background = self.background.or(under.background);
        self.foreground = self.foreground.or(under.foreground);
        self.accent = self.accent.or(under.accent);
        for (k, v) in &under.fine {
            self.fine.entry(k).or_insert(*v);
        }
        self
    }
}

/// Onglet choisi à la fermeture de l'onglet actif.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CloseSelect {
    Right,
    Left,
    LastUsed,
}

/// Fermeture du dernier onglet d'une fenêtre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LastTab {
    /// Rien ne se passe (l'onglet reste).
    Keep,
    /// Remplacé par un onglet vide.
    Blank,
    CloseWindow,
}

/// Types de suggestions qu'on peut ordonner (suggestions-order).
pub const SUGGEST_KINDS: [&str; 3] = ["tabs", "bookmarks", "history"];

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

/// Clé auto-update : ce que fait la recherche de mises à jour au lancement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AutoUpdate {
    /// Petit message « Plume x.y.z est disponible ».
    Notify,
    /// Téléchargée et vérifiée en arrière-plan, puis « Redémarrer pour mettre à jour ».
    Download,
    Off,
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
    NewWindow,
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
    OpenDownloads,
    /// Sélecteur de mots de passe du système (Édition > Remplissage automatique), macOS seulement.
    #[cfg(target_os = "macos")]
    AutofillPasswords,
    /// Rechercher des mises à jour (macOS et Windows : seules plateformes publiées).
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    CheckUpdates,
}

const NAMED_ACTIONS: &[(&str, Action)] = &[
    ("new_tab", Action::NewTab),
    ("close_tab", Action::CloseTab),
    ("focus_address_bar", Action::FocusAddressBar),
    ("next_tab", Action::NextTab),
    ("previous_tab", Action::PreviousTab),
    ("new_window", Action::NewWindow),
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
    ("open_downloads", Action::OpenDownloads),
    #[cfg(target_os = "macos")]
    ("autofill_passwords", Action::AutofillPasswords),
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    ("check_updates", Action::CheckUpdates),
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
        ("n", "new_window"),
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
    out.push(if cfg!(target_os = "macos") { "cmd+alt+l=open_downloads" } else { "ctrl+j=open_downloads" }.into());
    if cfg!(target_os = "macos") {
        out.push("cmd+alt+p=autofill_passwords".into());
    }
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
    /// Apparence : system, light ou dark (clé appearance, ou theme = system|light|dark).
    pub theme: ThemePref,
    /// Thème de couleurs : « nom » ou « light:nom1,dark:nom2 » ; vide = couleurs intégrées.
    pub themes: String,
    /// Clés de style hors couleurs (style::STYLE) : clé → valeur CSS.
    pub style: BTreeMap<&'static str, String>,
    pub new_tab_after_current: bool,
    pub close_select: CloseSelect,
    pub last_tab: LastTab,
    pub suggestions: bool,
    /// Lignes au plus par type : onglets, favoris, historique.
    pub suggest_tabs: usize,
    pub suggest_bookmarks: usize,
    pub suggest_history: usize,
    /// Ordre des types (SUGGEST_KINDS).
    pub suggest_order: [&'static str; 3],
    pub inline_completion: bool,
    /// Domaine ou URL en gris dans les suggestions et les favoris.
    pub suggest_domain: bool,
    /// Raccourcis de recherche (« yt chat ») : (mot, URL avec {q}).
    pub shortcuts: Vec<(String, String)>,
    pub window_width: f64,
    pub window_height: f64,
    pub remember_window: bool,
    /// Zoom des pages, 1 = 100 %.
    pub default_zoom: f64,
    pub remember_zoom: bool,
    pub clear_history_on_exit: bool,
    /// Vide = celui de WebKit / WebView2.
    pub user_agent: String,
    /// Fichier CSS de l'interface (ui-css), tel qu'écrit dans config.txt.
    pub ui_css: String,
    /// Dossier des téléchargements (download-dir) ; vide = dossier Téléchargements du système.
    pub download_dir: String,
    /// Demander où enregistrer chaque téléchargement (boîte de dialogue du système).
    pub download_ask: bool,
    /// Proposer, au lancement, de faire de Plume le navigateur par défaut (macOS).
    pub check_default_browser: bool,
    /// Mises à jour au lancement : message, téléchargement en arrière-plan, ou rien.
    pub auto_update: AutoUpdate,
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
            themes: String::new(),
            style: BTreeMap::new(),
            new_tab_after_current: false,
            close_select: CloseSelect::Right,
            last_tab: LastTab::Keep,
            suggestions: true,
            suggest_tabs: 3,
            suggest_bookmarks: 3,
            suggest_history: 20,
            suggest_order: SUGGEST_KINDS,
            inline_completion: true,
            suggest_domain: true,
            shortcuts: Vec::new(),
            window_width: 1200.0,
            window_height: 800.0,
            remember_window: false,
            default_zoom: 1.0,
            remember_zoom: false,
            clear_history_on_exit: false,
            user_agent: String::new(),
            ui_css: String::new(),
            download_dir: String::new(),
            download_ask: false,
            check_default_browser: true,
            auto_update: AutoUpdate::Notify,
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
    ("Thème", "theme", "system", "Thème de couleurs : nom d'un thème (plume, graphite, sepia, ink, ou fichier du dossier themes/), ou light:nom1,dark:nom2. system, light ou dark : apparence seule (comme appearance)."),
    ("Thème", "appearance", "system", "Apparence : system (suit le système), light ou dark."),
    ("Thème", "background", "", "Couleur de fond (#rrggbb) des deux thèmes ; vide = celle du thème."),
    ("Thème", "foreground", "", "Couleur du texte des deux thèmes ; vide = celle du thème."),
    ("Thème", "accent", "", "Couleur d'accent (trait de l'onglet actif, ligne choisie) des deux thèmes ; vide = couleur du texte, atténuée."),
    ("Thème", "light-background", "", "Fond en thème clair (remplace background) ; vide = #f0f0f2."),
    ("Thème", "light-foreground", "", "Texte en thème clair ; vide = #1d1d1f."),
    ("Thème", "light-accent", "", "Accent en thème clair ; vide = couleur du texte, atténuée."),
    ("Thème", "dark-background", "", "Fond en thème sombre ; vide = #1e1e20."),
    ("Thème", "dark-foreground", "", "Texte en thème sombre ; vide = #ececee."),
    ("Thème", "dark-accent", "", "Accent en thème sombre ; vide = couleur du texte, atténuée."),
    ("Police", "font-family", "", "Police de la barre et des pages de Plume ; vide = celle du système."),
    ("Police", "font-size", "12", "Taille du texte des onglets, en px (9 à 20)."),
    ("Barre", "bar-height", "40", "Hauteur de la barre, en px (32 à 64)."),
    ("Barre", "bar-padding", "12", "Marge gauche et droite des onglets et du champ d'adresse, en px (0 à 48)."),
    ("Barre", "address-bar-padding", "16", "Marge intérieure du texte dans le champ d'adresse, en px (4 à 40)."),
    ("Barre", "show-nav-buttons", "true", "Boutons précédent et suivant dans la barre (true ou false)."),
    ("Barre", "show-new-tab-button", "true", "Bouton « + » dans la barre (true ou false)."),
    ("Barre", "show-settings-button", "true", "Bouton réglages (engrenage) dans la barre (true ou false)."),
    ("Barre", "show-menu-button", "true", "Bouton menu (⋯) dans la barre (true ou false)."),
    ("Onglets", "tab-max-width", "0", "Largeur maximale d'un onglet, en px (80 à 600) ; 0 = pas de limite."),
    ("Onglets", "tab-align", "left", "Onglets alignés à gauche (left) ou centrés (center)."),
    ("Onglets", "tab-gap", "6", "Espace entre les onglets, en px (0 à 24)."),
    ("Onglets", "new-tab-position", "end", "Nouvel onglet : à la fin (end) ou juste après l'onglet actif (after-current)."),
    ("Onglets", "close-tab-select", "right", "Onglet affiché après fermeture de l'onglet actif : right, left ou last-used."),
    ("Onglets", "last-tab-close", "keep", "Fermer le dernier onglet : keep (rien ne se passe), blank (onglet vide) ou close-window."),
    ("Suggestions", "suggestions", "true", "Suggestions pendant la saisie (true ou false)."),
    ("Suggestions", "suggestions-max", "8", "Nombre maximal de suggestions sous la barre (1 à 20)."),
    ("Suggestions", "suggestions-tabs", "3", "Onglets ouverts au plus parmi les suggestions (0 à 20)."),
    ("Suggestions", "suggestions-bookmarks", "3", "Favoris au plus parmi les suggestions (0 à 20)."),
    ("Suggestions", "suggestions-history", "20", "Pages de l'historique au plus parmi les suggestions (0 à 20)."),
    ("Suggestions", "suggestions-order", "tabs,bookmarks,history", "Ordre des types, après « Rechercher » : tabs, bookmarks et history, séparés par des virgules."),
    ("Suggestions", "inline-completion", "true", "Complétion en gris du domaine dans le champ (true ou false)."),
    ("Suggestions", "suggestions-show-domain", "true", "Adresse ou domaine dans les suggestions et les favoris (true ou false) ; false = noms et titres seuls."),
    ("Recherche", "search", "google", "Moteur : google, duckduckgo, brave, startpage, ecosia ou custom."),
    ("Recherche", "search-url", "", "Avec search = custom : URL de recherche, {q} = texte cherché."),
    ("Page vide", "homepage", "plume://newtab", "Page des nouveaux onglets et fenêtres : plume://newtab ou une URL."),
    ("Page vide", "newtab-text", "Plume", "Texte au centre de la page nouvel onglet ; vide = rien."),
    ("Page vide", "show-bookmarks", "true", "Favoris (bookmarks.txt) sur la page vide (true ou false)."),
    ("Fenêtre", "window-width", "1200", "Largeur d'une nouvelle fenêtre, en px (400 à 10000)."),
    ("Fenêtre", "window-height", "800", "Hauteur d'une nouvelle fenêtre, en px (300 à 10000)."),
    ("Fenêtre", "remember-window", "false", "Rouvrir la fenêtre à la taille et à la position de la dernière fermeture (true ou false)."),
    ("Fenêtre", "default-zoom", "100", "Zoom des pages, en % (30 à 300)."),
    ("Fenêtre", "remember-zoom", "false", "Mémoriser le zoom choisi pour chaque site (true ou false)."),
    ("Confidentialité", "history", "true", "Enregistrer l'historique (true ou false)."),
    ("Confidentialité", "clear-history-on-exit", "false", "Effacer l'historique en quittant Plume (true ou false)."),
    ("Confidentialité", "adblock", "true", "Bloqueur de pubs et de traqueurs, macOS (true ou false)."),
    ("Confidentialité", "private-accent", "#8a869c", "Teinte de la barre des fenêtres privées (#rrggbb)."),
    ("Confidentialité", "private-shortcut-enabled", "true", "Raccourci de new_private_window actif (true ou false)."),
    ("Confidentialité", "user-agent", "", "User-agent envoyé aux sites (nouveaux onglets) ; vide = celui du système."),
    ("Téléchargements", "download-dir", "", "Dossier où enregistrer les téléchargements (chemin absolu ou ~/…) ; vide = dossier Téléchargements du système."),
    ("Téléchargements", "download-ask", "false", "Demander où enregistrer chaque téléchargement, avec la boîte de dialogue du système (true ou false ; macOS et Windows)."),
    ("Navigateur par défaut", "check-default-browser", "true", "Proposer au lancement de faire de Plume le navigateur par défaut, tant qu'il ne l'est pas, macOS (true ou false)."),
    ("Mises à jour", "auto-update", "notify", "Recherche au lancement, une fois par 24 h (macOS et Windows) : notify (message discret), download (téléchargée en arrière-plan, installée seulement sur votre demande) ou off."),
    ("Performance", "unload-after", "5", "Minutes avant de décharger un onglet inactif ; 0 = jamais."),
    ("CSS", "ui-css", "", "Fichier CSS chargé après le style de Plume (barre, suggestions, menu, pages internes) ; chemin absolu ou relatif au dossier de config.txt."),
];

/// Ordre des catégories de `--show-default-config` et du README.
pub const GROUPS: &[&str] = &[
    "Thème", "Couleurs des éléments", "Opacités", "Police", "Barre", "Onglets", "Formes", "Animations",
    "Suggestions", "Recherche", "Page vide", "Fenêtre", "Téléchargements", "Navigateur par défaut", "Mises à jour", "Confidentialité", "Performance", "CSS",
];

/// Toutes les clés documentées, par catégorie : (groupe, clé, défaut, commentaire).
pub fn documented_keys() -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
    let all = KEYS.iter().copied().chain(style::STYLE.iter().map(|s| (s.group, s.key, s.default, s.help)));
    let mut v: Vec<_> = all.collect();
    v.sort_by_key(|k| GROUPS.iter().position(|g| *g == k.0).unwrap_or(GROUPS.len()));
    v
}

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

fn parse_mode(v: &str) -> Option<ThemePref> {
    match v.to_ascii_lowercase().as_str() {
        "system" | "auto" => Some(ThemePref::System),
        "light" => Some(ThemePref::Light),
        "dark" => Some(ThemePref::Dark),
        _ => None,
    }
}

/// « nom » ou « light:nom1,dark:nom2 » (ordre libre), noms vérifiés.
fn parse_theme_spec(v: &str) -> Result<String, String> {
    let err = || "nom de thème, ou light:nom1,dark:nom2, attendu".to_owned();
    if !v.contains(':') {
        return style::valid_theme_name(v).then(|| v.to_owned()).ok_or_else(err);
    }
    let (mut light, mut dark) = (None, None);
    for part in v.split(',') {
        let (k, name) = part.split_once(':').ok_or_else(err)?;
        let name = name.trim();
        if !style::valid_theme_name(name) {
            return Err(err());
        }
        match k.trim().to_ascii_lowercase().as_str() {
            "light" => light = Some(name),
            "dark" => dark = Some(name),
            _ => return Err(err()),
        }
    }
    match (light, dark) {
        (Some(l), Some(d)) => Ok(format!("light:{l},dark:{d}")),
        _ => Err(err()),
    }
}

/// (thème clair, thème sombre) d'une spécification déjà vérifiée.
pub fn theme_names(spec: &str) -> (&str, &str) {
    match spec.strip_prefix("light:").and_then(|r| r.split_once(",dark:")) {
        Some((l, d)) => (l, d),
        None => (spec, spec),
    }
}

/// Thème intégré (style::THEMES).
pub fn builtin_theme(name: &str) -> Option<String> {
    style::THEMES.iter().find(|t| t.0 == name).map(|t| t.1.to_owned())
}

/// Lit un fichier de thème : seules les clés de couleur et d'opacité sont acceptées.
fn parse_theme(name: &str, text: &str, warnings: &mut Vec<String>) -> Config {
    let mut t = Config { keybinds: Vec::new(), ..Config::default() };
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = format!("thème « {name} », ligne {}", n + 1);
        let Some((k, v)) = line.split_once('=') else {
            warnings.push(format!("{at} : « {line} » ignorée"));
            continue;
        };
        let key = canonical(k);
        let base = key.strip_prefix("light-").or_else(|| key.strip_prefix("dark-")).unwrap_or(&key);
        let allowed = matches!(base, "background" | "foreground" | "accent")
            || style::find(&key).is_some_and(|(s, _)| matches!(s.kind, Kind::Color | Kind::Opacity));
        if !allowed {
            warnings.push(format!("{at} : clé « {} » ignorée (couleurs et opacités seulement)", k.trim()));
            continue;
        }
        if let Err(e) = t.set(&key, v.trim()) {
            warnings.push(format!("{at} : valeur « {} » invalide pour {key} ({e})", v.trim()));
        }
    }
    t
}

/// Nom canonique d'une clé : minuscules, « _ » → « - » (anciens noms : unload_after…).
pub fn canonical(key: &str) -> String {
    key.trim().to_ascii_lowercase().replace('_', "-")
}

impl Config {
    /// Applique une ligne `key = value` ; `Err` = valeur invalide (rien n'est changé).
    fn set(&mut self, key: &str, v: &str) -> Result<(), String> {
        if let Some((sk, scheme)) = style::find(key) {
            return self.set_style(sk, scheme, v);
        }
        match key {
            "theme" => match parse_mode(v) {
                Some(mode) => {
                    self.theme = mode;
                    self.themes.clear();
                }
                None => self.themes = parse_theme_spec(v)?,
            },
            "appearance" => self.theme = parse_mode(v).ok_or("system, light ou dark attendu")?,
            "new-tab-position" => {
                self.new_tab_after_current = match v.to_ascii_lowercase().as_str() {
                    "end" => false,
                    "after-current" => true,
                    _ => return Err("end ou after-current attendu".into()),
                }
            }
            "close-tab-select" => {
                self.close_select = match v.to_ascii_lowercase().as_str() {
                    "right" => CloseSelect::Right,
                    "left" => CloseSelect::Left,
                    "last-used" => CloseSelect::LastUsed,
                    _ => return Err("right, left ou last-used attendu".into()),
                }
            }
            "last-tab-close" => {
                self.last_tab = match v.to_ascii_lowercase().as_str() {
                    "keep" => LastTab::Keep,
                    "blank" => LastTab::Blank,
                    "close-window" => LastTab::CloseWindow,
                    _ => return Err("keep, blank ou close-window attendu".into()),
                }
            }
            "suggestions" => self.suggestions = parse_bool(v)?,
            "suggestions-tabs" => self.suggest_tabs = parse_num(v, 0.0, 20.0)? as usize,
            "suggestions-bookmarks" => self.suggest_bookmarks = parse_num(v, 0.0, 20.0)? as usize,
            "suggestions-history" => self.suggest_history = parse_num(v, 0.0, 20.0)? as usize,
            "suggestions-order" => {
                let mut order = [""; 3];
                let parts: Vec<String> = v.split(',').map(|x| x.trim().to_ascii_lowercase()).collect();
                for (i, part) in parts.iter().enumerate() {
                    let kind = SUGGEST_KINDS.iter().find(|k| **k == part).filter(|k| !order.contains(*k));
                    match (i < 3, kind) {
                        (true, Some(k)) => order[i] = k,
                        _ => return Err("tabs, bookmarks et history, chacun une fois, attendus".into()),
                    }
                }
                if parts.len() != 3 {
                    return Err("tabs, bookmarks et history, chacun une fois, attendus".into());
                }
                self.suggest_order = order;
            }
            "inline-completion" => self.inline_completion = parse_bool(v)?,
            "suggestions-show-domain" => self.suggest_domain = parse_bool(v)?,
            "search-shortcut" => {
                let (word, url) = v.split_once('=').ok_or("mot=URL attendu (ex. yt=https://…{q})")?;
                let (word, url) = (word.trim().to_lowercase(), url.trim());
                if word.is_empty() || word.chars().any(|c| c.is_whitespace() || c.is_control()) {
                    return Err("mot sans espace attendu avant « = »".into());
                }
                if !(url.starts_with("https://") || url.starts_with("http://")) || !url.contains("{q}") || url.contains(char::is_whitespace) {
                    return Err("URL http(s):// contenant {q} attendue".into());
                }
                self.shortcuts.retain(|s| s.0 != word);
                self.shortcuts.push((word, url.into()));
            }
            "window-width" => self.window_width = parse_num(v, 400.0, 10000.0)?.round(),
            "window-height" => self.window_height = parse_num(v, 300.0, 10000.0)?.round(),
            "remember-window" => self.remember_window = parse_bool(v)?,
            "default-zoom" => self.default_zoom = parse_num(v.trim_end_matches('%'), 30.0, 300.0)? / 100.0,
            "remember-zoom" => self.remember_zoom = parse_bool(v)?,
            "clear-history-on-exit" => self.clear_history_on_exit = parse_bool(v)?,
            "user-agent" => {
                if v.len() > 512 || v.chars().any(char::is_control) {
                    return Err("texte d'une ligne de 512 caractères au plus attendu".into());
                }
                self.user_agent = v.into();
            }
            "download-dir" => {
                let absolute = v.starts_with("~/") || std::path::Path::new(v).is_absolute();
                if v.chars().any(char::is_control) || !(v.is_empty() || absolute) {
                    return Err("chemin absolu ou commençant par ~/ attendu (vide = Téléchargements)".into());
                }
                self.download_dir = v.into();
            }
            "download-ask" => self.download_ask = parse_bool(v)?,
            "check-default-browser" => self.check_default_browser = parse_bool(v)?,
            "auto-update" => {
                self.auto_update = match v.to_ascii_lowercase().as_str() {
                    "notify" => AutoUpdate::Notify,
                    "download" => AutoUpdate::Download,
                    "off" => AutoUpdate::Off,
                    _ => return Err("notify, download ou off attendu".into()),
                }
            }
            "ui-css" => {
                if v.chars().any(char::is_control) {
                    return Err("chemin de fichier attendu".into());
                }
                self.ui_css = v.into();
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
            "theme" => {
                self.theme = prev.theme;
                self.themes = prev.themes.clone();
            }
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
            "appearance" => self.theme = prev.theme,
            "new-tab-position" => self.new_tab_after_current = prev.new_tab_after_current,
            "close-tab-select" => self.close_select = prev.close_select,
            "last-tab-close" => self.last_tab = prev.last_tab,
            "suggestions" => self.suggestions = prev.suggestions,
            "suggestions-tabs" => self.suggest_tabs = prev.suggest_tabs,
            "suggestions-bookmarks" => self.suggest_bookmarks = prev.suggest_bookmarks,
            "suggestions-history" => self.suggest_history = prev.suggest_history,
            "suggestions-order" => self.suggest_order = prev.suggest_order,
            "inline-completion" => self.inline_completion = prev.inline_completion,
            "suggestions-show-domain" => self.suggest_domain = prev.suggest_domain,
            "window-width" => self.window_width = prev.window_width,
            "window-height" => self.window_height = prev.window_height,
            "remember-window" => self.remember_window = prev.remember_window,
            "default-zoom" => self.default_zoom = prev.default_zoom,
            "remember-zoom" => self.remember_zoom = prev.remember_zoom,
            "clear-history-on-exit" => self.clear_history_on_exit = prev.clear_history_on_exit,
            "user-agent" => self.user_agent = prev.user_agent.clone(),
            "ui-css" => self.ui_css = prev.ui_css.clone(),
            "download-dir" => self.download_dir = prev.download_dir.clone(),
            "download-ask" => self.download_ask = prev.download_ask,
            "check-default-browser" => self.check_default_browser = prev.check_default_browser,
            "auto-update" => self.auto_update = prev.auto_update,
            // search-shortcut : une ligne invalide est ignorée, les autres restent.
            "search-shortcut" => {}
            key => {
                if let Some((sk, scheme)) = style::find(key) {
                    self.keep_style(prev, sk, scheme);
                }
            }
        }
    }

    /// Clé de style : couleur (par thème) ou valeur CSS.
    fn set_style(&mut self, sk: &'static style::StyleKey, scheme: Scheme, v: &str) -> Result<(), String> {
        if sk.kind == Kind::Color {
            let c = parse_color(v)?;
            for p in match scheme {
                Scheme::Both => vec![&mut self.light, &mut self.dark],
                Scheme::Light => vec![&mut self.light],
                Scheme::Dark => vec![&mut self.dark],
            } {
                match c {
                    Some(c) => p.fine.insert(sk.var, c),
                    None => p.fine.remove(sk.var),
                };
            }
            return Ok(());
        }
        // Valeur par défaut : rien à émettre (le HTML a le même repli).
        match style::css_value(sk.kind, v)? {
            Some(css) if style::css_value(sk.kind, sk.default) != Ok(Some(css.clone())) => self.style.insert(sk.key, css),
            _ => self.style.remove(sk.key),
        };
        Ok(())
    }

    fn keep_style(&mut self, prev: &Config, sk: &'static style::StyleKey, scheme: Scheme) {
        if sk.kind != Kind::Color {
            match prev.style.get(sk.key) {
                Some(v) => self.style.insert(sk.key, v.clone()),
                None => self.style.remove(sk.key),
            };
            return;
        }
        let pairs = match scheme {
            Scheme::Both => vec![(&mut self.light, &prev.light), (&mut self.dark, &prev.dark)],
            Scheme::Light => vec![(&mut self.light, &prev.light)],
            Scheme::Dark => vec![(&mut self.dark, &prev.dark)],
        };
        for (p, old) in pairs {
            match old.fine.get(sk.var) {
                Some(c) => p.fine.insert(sk.var, *c),
                None => p.fine.remove(sk.var),
            };
        }
    }

    /// Valeur d'une clé de style (hors couleurs), ou None si elle n'est pas réglée.
    pub fn style(&self, key: &str) -> Option<&str> {
        self.style.get(key).map(String::as_str)
    }

    /// Lit le fichier. `prev` = configuration en cours (valeurs gardées si invalides).
    /// Renvoie aussi les avertissements, un par ligne fautive.
    #[cfg(test)]
    pub fn parse(text: &str, prev: &Config) -> (Config, Vec<String>) {
        Self::parse_with(text, prev, &builtin_theme)
    }

    /// Comme `parse`, avec les thèmes lus par `themes` (nom → contenu du fichier).
    pub fn parse_with(text: &str, prev: &Config, themes: &dyn Fn(&str) -> Option<String>) -> (Config, Vec<String>) {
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
        // Une ligne appearance fixe l'apparence ; sinon un thème introuvable rend aussi la précédente.
        let has_appearance = text.lines().any(|l| l.split_once('=').is_some_and(|(k, _)| canonical(k) == "appearance"));
        c.apply_themes(prev, themes, has_appearance, &mut warnings);
        (c, warnings)
    }

    /// Couleurs du thème (theme = nom ou light:a,dark:b) sous celles de config.txt. Thème
    /// introuvable : avertissement et thème précédent.
    fn apply_themes(&mut self, prev: &Config, themes: &dyn Fn(&str) -> Option<String>, has_appearance: bool, warnings: &mut Vec<String>) {
        if self.themes.is_empty() {
            return;
        }
        let load = |spec: &str, warnings: &mut Vec<String>| -> Result<(Palette, Palette, BTreeMap<&'static str, String>), String> {
            let (light, dark) = theme_names(spec);
            let mut read = |name: &str| -> Result<Config, String> {
                let text = themes(name).ok_or_else(|| name.to_owned())?;
                Ok(parse_theme(name, &text, warnings))
            };
            let l = read(light)?;
            let d = if dark == light { l.clone() } else { read(dark)? };
            let mut style = l.style.clone();
            for (k, v) in d.style {
                style.entry(k).or_insert(v);
            }
            Ok((l.light, d.dark, style))
        };
        let resolved = match load(&self.themes, warnings) {
            Ok(t) => Some(t),
            Err(name) => {
                warnings.push(format!("thème « {name} » introuvable (dossier themes/ ou thèmes intégrés), thème précédent gardé"));
                self.themes = prev.themes.clone();
                if !has_appearance {
                    self.theme = prev.theme;
                }
                if self.themes.is_empty() { None } else { load(&self.themes, &mut Vec::new()).ok() }
            }
        };
        if let Some((light, dark, style)) = resolved {
            self.light = std::mem::take(&mut self.light).over(&light);
            self.dark = std::mem::take(&mut self.dark).over(&dark);
            for (k, v) in style {
                self.style.entry(k).or_insert(v);
            }
        }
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
    for (g, key, value, help) in documented_keys() {
        if g != group {
            group = g;
            out.push_str(&format!("\n# --- {g} ---\n\n"));
            if g == "Couleurs des éléments" {
                out.push_str("# Chaque couleur existe aussi en light-<clé> et dark-<clé> (un seul thème).\n");
            }
        }
        out.push_str(format!("# {help}\n{key} = {value}").trim_end());
        out.push('\n');
        if key == "search-url" {
            out.push_str(
                "# Raccourcis de recherche, répétable : search-shortcut = <mot>=<URL avec {q}>.\n\
                 # « yt chat » cherche « chat » avec ce raccourci. Exemple :\n\
                 # search-shortcut = yt=https://www.youtube.com/results?search_query={q}\n",
            );
        }
    }
    out.push_str(
        "\n# --- Raccourcis ---\n\n# keybind = <touches>=<action>, répétable. Modificateurs : cmd (ou super), ctrl, alt, shift.\n\
         # <touches>=unbind retire un raccourci par défaut ; « keybind = clear » les retire tous.\n\
         # Actions : new_tab, close_tab, focus_address_bar, next_tab, previous_tab, goto_tab_1 à goto_tab_9,\n\
         # new_window, new_private_window, open_settings, reload_config, toggle_adblock_site, reload, back, forward,\n\
         # zoom_in, zoom_out, zoom_reset, open_menu, toggle_bookmark, open_history,\n\
         # open_downloads, autofill_passwords (macOS), check_updates (macOS, Windows).\n",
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
        assert!(w[3].contains("« not a line »"));
        assert!(w[4].contains("thème « rose » introuvable"), "{}", w[4]);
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

    #[test]
    fn themes_and_fine_colors() {
        let d = Config::default();
        // Thème intégré, puis couleur de config.txt par-dessus.
        let (c, w) = Config::parse("theme = sepia\nlight-background = #ffffff\n", &d);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(c.themes, "sepia");
        assert_eq!(c.theme, ThemePref::System);
        assert_eq!(c.light.background, Some(Rgb(255, 255, 255)));
        assert_eq!(c.dark.background, Some(Rgb(0x21, 0x1c, 0x17)));
        assert_eq!(c.light.fine.get("field"), Some(&Rgb(0xfb, 0xf7, 0xf0)));
        // Un thème par apparence, et appearance à part.
        let (c, w) = Config::parse("theme = dark:ink, light:graphite\nappearance = dark\n", &d);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!((c.themes.as_str(), c.theme), ("light:graphite,dark:ink", ThemePref::Dark));
        assert_eq!(c.dark.background, Some(Rgb(0, 0, 0)));
        assert_eq!(c.light.background, Some(Rgb(0xe9, 0xea, 0xec)));
        assert_eq!(c.style("tab-inactive-opacity"), Some("0.6")); // opacité du thème ink
        // theme = dark : l'apparence seule, sans thème de couleurs.
        let (c, _) = Config::parse("theme = dark\n", &d);
        assert_eq!((c.themes.as_str(), c.theme), ("", ThemePref::Dark));
        // Fichier de thème : couleurs et opacités seulement.
        let files = |name: &str| (name == "mien").then(|| "bar-background = #101010\nbar-height = 60\n".to_owned());
        let (c, w) = Config::parse_with("theme = mien\n", &d, &files);
        assert_eq!(c.light.fine.get("bar-bg"), Some(&Rgb(16, 16, 16)));
        assert_eq!(c.bar_height, 40.0);
        assert_eq!(w.len(), 1, "{w:?}");
        // Couleur fine par thème, clé invalide gardée.
        let (c, w) = Config::parse("dark-tab-indicator-color = #ff0000\nmenu-radius = 99\nshadow = false\n", &d);
        assert_eq!((c.dark.fine.get("tab-mark"), c.light.fine.get("tab-mark")), (Some(&Rgb(255, 0, 0)), None));
        assert_eq!((c.style("menu-radius"), c.style("shadow")), (None, Some("false")));
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(Config::parse("theme = a/b\n", &d).1[0].contains("thème"));
    }

    #[test]
    fn behaviour_keys() {
        let d = Config::default();
        let text = "new-tab-position = after-current\nclose-tab-select = last-used\nlast-tab-close = close-window\n\
                    suggestions-order = history, tabs, bookmarks\nsuggestions-history = 4\ninline-completion = false\n\
                    search-shortcut = YT=https://www.youtube.com/results?search_query={q}\nsearch-shortcut = w=https://fr.wikipedia.org/w/index.php?search={q}\n\
                    window-width = 900\ndefault-zoom = 125%\nremember-zoom = true\nclear-history-on-exit = true\nuser-agent = Mozilla/5.0 Test\nui-css = ui.css\n";
        let (c, w) = Config::parse(text, &d);
        assert!(w.is_empty(), "{w:?}");
        assert!(c.new_tab_after_current);
        assert_eq!((c.close_select, c.last_tab), (CloseSelect::LastUsed, LastTab::CloseWindow));
        assert_eq!(c.suggest_order, ["history", "tabs", "bookmarks"]);
        assert_eq!((c.suggest_history, c.inline_completion), (4, false));
        assert_eq!(c.shortcuts.len(), 2);
        assert_eq!(c.shortcuts[0].0, "yt");
        assert_eq!((c.window_width, c.default_zoom), (900.0, 1.25));
        assert!(c.remember_zoom && c.clear_history_on_exit);
        assert_eq!((c.user_agent.as_str(), c.ui_css.as_str()), ("Mozilla/5.0 Test", "ui.css"));
        // Valeurs invalides : précédentes gardées.
        let bad = "suggestions-order = tabs,tabs,history\nsearch-shortcut = yt=ftp://x\nsearch-shortcut = yt=https://x/\n\
                   last-tab-close = maybe\ndefault-zoom = 900\n";
        let (c2, w) = Config::parse(bad, &c);
        assert_eq!(w.len(), 5, "{w:?}");
        assert_eq!(c2.suggest_order, ["history", "tabs", "bookmarks"]);
        assert_eq!((c2.last_tab, c2.default_zoom), (LastTab::CloseWindow, 1.25));
        assert!(c2.shortcuts.is_empty());
    }

    #[test]
    fn readme_documents_every_key() {
        let readme = include_str!("../README.md");
        for (_, key, _, _) in documented_keys() {
            assert!(readme.contains(&format!("| `{key}` |")), "{key} absent du README");
        }
    }

    #[test]
    fn every_documented_key_parses_its_default() {
        let keys = documented_keys();
        assert_eq!(keys.iter().filter(|k| !GROUPS.contains(&k.0)).count(), 0);
        let (c, w) = Config::parse(&default_config_text(), &Config::default());
        assert!(w.is_empty(), "{w:?}");
        assert!(c.style.is_empty(), "{:?}", c.style);
    }
}
