mod adblock;
mod bookmarks;
mod config;
mod guard;
mod history;
mod settings;
mod watch;

use std::{
    borrow::Cow,
    cell::Cell,
    fmt::Write as _,
    path::{Path, PathBuf},
    rc::Rc,
    sync::RwLock,
    time::{Duration, Instant, SystemTime},
};

use adblock::{Blocker, Temp};
use bookmarks::{Bookmark, Bookmarks};
use config::{Action, Config, ENGINES, ThemePref};
use guard::{Guard, Trust};
use history::History;

use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
#[cfg(target_os = "macos")]
use tao::platform::macos::WindowBuilderExtMacOS;
use tao::{
    event::{Event, StartCause, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget},
    window::{Theme, Window, WindowBuilder, WindowId},
};
use wry::{
    dpi::{LogicalPosition, LogicalSize},
    http::{header::CONTENT_TYPE, Response},
    NewWindowResponse, PageLoadEvent, Rect, WebView, WebViewBuilder,
};

/// Pages locales. Sous Windows, wry les sert en http://plume.<nom>/ (réécriture de with_url) :
/// local_page() reconnaît les deux formes.
const NEWTAB: &str = "plume://newtab";
const SETTINGS: &str = "plume://settings";
/// Intervalle de vérification des onglets à décharger.
const UNLOAD_CHECK: Duration = Duration::from_secs(30);
/// Délai d'écriture groupée de l'historique après une visite.
const HISTORY_FLUSH: Duration = Duration::from_secs(30);
/// Au plus MAX_TAB_SUGGESTIONS onglets ouverts parmi les suggestions (suggestions-max).
const MAX_TAB_SUGGESTIONS: usize = 3;
/// Niveaux de zoom d'une page (zoom_in, zoom_out, zoom_reset = 1).
const ZOOMS: &[f64] = &[0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

/// CSS d'apparence (config) et texte du nouvel onglet, lus par le gestionnaire plume:// (qui
/// peut tourner sur un autre fil, d'où le verrou).
static PAGES: RwLock<(String, String)> = RwLock::new((String::new(), String::new()));

enum Msg {
    Navigate(String),
    NewTab,
    /// Lien ouvert dans une nouvelle fenêtre par la page de l'onglet `id` (target=_blank,
    /// window.open) : ouvert dans un nouvel onglet de la même fenêtre.
    OpenTab(u32, String),
    CloseTab,
    CloseAt(usize),
    Switch(usize),
    Started(u32, String),
    Loaded(u32, String),
    Title(u32, String),
    Drag,
    Zoom,
    /// Passe la barre en mode saisie avec le focus clavier ; `true` = champ vide.
    Edit(bool),
    /// Bascule l'exception du bloqueur pour le site de l'onglet actif.
    ToggleAdblock,
    /// La liste de blocage est prête (chargée du cache ou compilée).
    AdblockReady,
    /// Texte tapé dans le champ : la barre attend des suggestions.
    Query(String),
    /// Hauteur (px) de la liste de suggestions, 0 = fermée : la barre s'agrandit d'autant,
    /// par-dessus le haut de la page.
    Overlay(f64),
    /// Ouvre plume://settings (ou bascule sur l'onglet qui l'affiche déjà).
    OpenSettings,
    /// Message de la page de réglages, dont l'origine a déjà été vérifiée.
    Settings(settings::Setting),
    /// Action du menu ou d'un raccourci (keybind).
    Action(Action),
    /// La barre a fini de charger : elle attend son apparence et ses onglets.
    BarReady,
    /// Historique de l'onglet `id` changé sans chargement possible (pushState, précédent…) :
    /// flèches et URL à mettre à jour.
    History(u32),
    /// Ouvre une adresse dans un nouvel onglet (⌘clic ou clic molette sur un favori).
    OpenNew(String),
    /// La barre ouvre son menu ⋯ (ou le rafraîchit) ; `true` = ouvert au clavier.
    MenuState(bool),
    /// Menu fermé au clavier : le focus revient à la page.
    FocusPage,
    About,
}

/// Événement de la boucle : message, et fenêtre concernée quand il vient de sa barre. Sinon
/// (menu, raccourci) c'est la fenêtre active ; les messages d'onglet portent l'id de l'onglet.
struct Ev(Option<WindowId>, Msg);
type Proxy = EventLoopProxy<Ev>;

struct Tab {
    id: u32,
    /// `None` = onglet déchargé : seuls l'URL et le titre sont gardés.
    view: Option<WebView>,
    /// Qui peut ouvrir une page plume:// dans cet onglet (recréée avec le webview).
    guard: Rc<Guard>,
    /// Observation de l'historique du webview (retirée avec lui).
    watch: Option<watch::Watch>,
    url: String,
    title: String,
    /// Le titre a changé depuis le début du chargement (sinon c'est celui de la page précédente).
    fresh_title: bool,
    loading: bool,
    /// Dernier instant où l'onglet était l'onglet actif.
    last_active: Instant,
    /// Zoom de la page (1 = 100 %), réappliqué quand l'onglet est recréé.
    zoom: f64,
}

impl Tab {
    fn new(id: u32, (view, guard, watch): (WebView, Rc<Guard>, Option<watch::Watch>), url: &str) -> Self {
        Tab {
            id,
            view: Some(view),
            guard,
            watch,
            url: url.into(),
            title: String::new(),
            fresh_title: false,
            loading: true,
            last_active: Instant::now(),
            zoom: 1.0,
        }
    }
}

/// Indices des onglets à décharger : chargés, pas actifs, et inactifs depuis au moins `after`.
/// Chaque élément de `tabs` vaut (chargé, dernier instant actif).
fn tabs_to_unload(
    tabs: impl IntoIterator<Item = (bool, Instant)>,
    active: usize,
    now: Instant,
    after: Duration,
) -> Vec<usize> {
    tabs.into_iter()
        .enumerate()
        .filter(|&(i, (loaded, last_active))| {
            i != active && loaded && now.saturating_duration_since(last_active) >= after
        })
        .map(|(i, _)| i)
        .collect()
}

/// Fond de fenêtre, identique à `--bg` dans bar.html (ou à la couleur de la config) : pas de
/// flash blanc.
fn bg_color(theme: Theme, cfg: &Config) -> (u8, u8, u8, u8) {
    let (palette, builtin) = match theme {
        Theme::Dark => (&cfg.dark, (30, 30, 32)),
        _ => (&cfg.light, (240, 240, 242)),
    };
    let config::Rgb(r, g, b) = palette.background.unwrap_or(config::Rgb(builtin.0, builtin.1, builtin.2));
    (r, g, b, 255)
}

/// Thème affiché par une fenêtre : celui de la config, sinon celui du système.
fn effective_theme(window: &Window, pref: ThemePref) -> Theme {
    match pref {
        ThemePref::Light => Theme::Light,
        ThemePref::Dark => Theme::Dark,
        ThemePref::System => window.theme(),
    }
}

/// CSS d'apparence commun à la barre et aux pages plume:// : variables, puis couleurs par
/// thème. Valeurs déjà validées (couleurs hex, police sans caractère spécial).
fn appearance_css(c: &Config) -> String {
    let mut css = format!(
        ":root{{--bar-h:{}px;--font-size:{}px;--tab-max:{}px;--tab-justify:{};--tab-gap:{}px;--bar-pad:{}px;--addr-pad:{}px",
        c.bar_height,
        c.font_size,
        c.tab_max_width,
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
fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Apparence et texte du nouvel onglet pour les pages plume:// ; `true` si ça a changé.
fn set_pages(c: &Config) -> bool {
    let pages = (appearance_css(c), c.newtab_text.clone());
    let mut current = PAGES.write().unwrap_or_else(|e| e.into_inner());
    std::mem::replace(&mut *current, pages) != *current
}

/// Page plume:// avec l'apparence de la config.
fn local_html(page: &str) -> String {
    let pages = PAGES.read().unwrap_or_else(|e| e.into_inner());
    page.replace("/*CSS*/", &pages.0).replace("<!--TEXT-->", &html_escape(&pages.1))
}

/// URL de recherche : {q} remplacé par le texte encodé.
fn search_url(template: &str, q: &str) -> String {
    template.replace("{q}", &urlencoding::encode(q))
}

/// Nom affiché du moteur : celui de ENGINES, sinon le domaine de l'URL personnalisée.
fn engine_label(template: &str) -> String {
    match ENGINES.iter().find(|e| e.2 == template) {
        Some(e) => e.1.into(),
        None => adblock::host(template).unwrap_or_else(|| "le moteur de recherche".into()),
    }
}

/// Page de résultats d'un moteur (prédéfini ou actuel) : jamais enregistrée dans l'historique.
fn is_search_url(url: &str, template: &str) -> bool {
    let prefix = |t: &str| t.split("{q}").next().unwrap_or(t).to_owned();
    ENGINES.iter().map(|e| prefix(e.2)).chain([prefix(template)]).any(|p| !p.is_empty() && url.starts_with(&p))
}

/// Dossier Plume dans `base` : « Plume », ou « plume » sous Linux.
fn plume_dir(base: Option<PathBuf>) -> Option<PathBuf> {
    Some(base?.join(if cfg!(target_os = "linux") { "plume" } else { "Plume" }))
}

/// ~/Library/Application Support/Plume, %APPDATA%\Plume ou ~/.config/plume.
fn config_dir() -> Option<PathBuf> {
    plume_dir(dirs::config_dir())
}

/// Données de Plume (historique, cache du bloqueur) : ~/Library/Application Support/Plume,
/// %APPDATA%\Plume ou ~/.local/share/plume.
fn data_dir() -> Option<PathBuf> {
    plume_dir(dirs::data_dir())
}

/// Page locale (« newtab » ou « settings ») affichée par cette URL.
pub(crate) fn local_page(url: &str) -> Option<&'static str> {
    let rest = url
        .strip_prefix("plume://")
        .or_else(|| url.strip_prefix("http://plume."))
        .or_else(|| url.strip_prefix("https://plume."))?;
    ["newtab", "settings"].into_iter().find(|p| rest.trim_end_matches('/') == *p)
}

/// Page qu'on peut mettre en favori : une adresse, pas une page plume:// ni un onglet vide.
fn bookmarkable(url: &str) -> bool {
    !url.is_empty() && local_page(url).is_none() && !url.starts_with("about:")
}

pub(crate) fn is_newtab(url: &str) -> bool {
    local_page(url) == Some("newtab")
}

fn bar_rect(w: f64, bar_h: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(0.0, 0.0).into(),
        size: LogicalSize::new(w, bar_h).into(),
    }
}

/// Barre agrandie de `list` px pour la liste de suggestions (sans dépasser la fenêtre).
fn bar_bounds(w: f64, h: f64, list: f64, bar_h: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(0.0, 0.0).into(),
        size: LogicalSize::new(w, (bar_h + list).min(h.max(bar_h))).into(),
    }
}

fn content_rect(w: f64, h: f64, bar_h: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(0.0, bar_h).into(),
        size: LogicalSize::new(w, (h - bar_h).max(0.0)).into(),
    }
}

fn logical_size(window: &Window) -> (f64, f64) {
    let s = window.inner_size().to_logical::<f64>(window.scale_factor());
    (s.width, s.height)
}

/// Pages enregistrées dans l'historique : http(s), hors pages plume:// et pages de résultats.
fn records(url: &str, search: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://")) && local_page(url).is_none() && !is_search_url(url, search)
}

/// Le texte tapé est une adresse (sinon c'est une recherche) : même règle que `normalize`.
fn is_address(input: &str) -> bool {
    let s = input.trim();
    s.contains("://") || (s.contains('.') && !s.contains(' '))
}

fn normalize(input: &str, search: &str) -> String {
    let s = input.trim();
    if s.contains("://") {
        s.into()
    } else if is_address(s) {
        format!("https://{s}")
    } else {
        search_url(search, s)
    }
}

/// Littéral de chaîne JS sûr : les titres viennent des pages, donc non fiables.
fn js_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c < ' ' || c == '\u{2028}' || c == '\u{2029}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Messages de la barre (IPC) ; réutilisé par le menu pour les mêmes actions.
fn parse_ipc(body: &str) -> Option<Msg> {
    Some(match body.split_once(':') {
        Some(("go", url)) => Msg::Navigate(url.into()),
        Some(("open", url)) => Msg::OpenNew(url.into()),
        Some(("tab", i)) => Msg::Switch(i.parse().ok()?),
        Some(("close", i)) => Msg::CloseAt(i.parse().ok()?),
        Some(("q", text)) => Msg::Query(text.into()),
        Some(("list", h)) => Msg::Overlay(h.parse::<f64>().ok().filter(|h| h.is_finite())?.max(0.0)),
        _ if body == "new" => Msg::NewTab,
        _ if body == "close" => Msg::CloseTab,
        _ if body == "drag" => Msg::Drag,
        _ if body == "zoom" => Msg::Zoom,
        _ if body == "ready" => Msg::BarReady,
        // Menu ⋯ de la barre.
        Some(("act", name)) => Msg::Action(Action::parse(name)?),
        Some(("set", setting)) => Msg::Settings(settings::parse(setting)?),
        _ if body == "menu" => Msg::MenuState(false),
        _ if body == "page" => Msg::FocusPage,
        _ if body == "about" => Msg::About,
        _ => return None,
    })
}

/// Libellés de l'item du bloqueur selon l'état du site.
const ADBLOCK_OFF: &str = "Désactiver le bloqueur sur ce site";
const ADBLOCK_ON: &str = "Réactiver le bloqueur sur ce site";

/// Libellés de l'item des favoris selon la page.
const BOOKMARK_ADD: &str = "Ajouter aux favoris";
const BOOKMARK_REMOVE: &str = "Retirer des favoris";

/// Libellé d'une action dans le menu.
fn action_label(a: Action) -> String {
    match a {
        Action::NewTab => "Nouvel onglet",
        Action::CloseTab => "Fermer l'onglet",
        Action::FocusAddressBar => "Ouvrir la barre d'adresse",
        Action::NextTab => "Onglet suivant",
        Action::PreviousTab => "Onglet précédent",
        Action::GotoTab(n) => return format!("Onglet {n}"),
        Action::NewPrivateWindow => "Nouvelle fenêtre privée",
        Action::OpenSettings => "Réglages…",
        Action::ReloadConfig => "Recharger la configuration",
        Action::ToggleAdblockSite => ADBLOCK_OFF,
        Action::Reload => "Recharger la page",
        Action::Back => "Précédent",
        Action::Forward => "Suivant",
        Action::ZoomIn => "Zoom avant",
        Action::ZoomOut => "Zoom arrière",
        Action::ZoomReset => "Taille réelle",
        Action::OpenMenu => "Ouvrir le menu",
        Action::ToggleBookmark => BOOKMARK_ADD,
    }
    .into()
}

/// Menu natif : ses raccourcis (keybind) marchent quel que soit le webview qui a le focus,
/// sans JavaScript dans les pages, et les items Édition prédéfinis font marcher
/// copier/coller. Une action = un item ; ses raccourcis suivants vont dans « Autres raccourcis ».
struct Menus {
    menu: Menu,
    items: Vec<(Action, MenuItem)>,
    extra: Submenu,
    extra_items: Vec<MenuItem>,
    extra_shown: bool,
}

impl Menus {
    fn new() -> Menus {
        let mut items: Vec<(Action, MenuItem)> = Vec::new();
        let mut item = |a: Action| {
            let it = MenuItem::with_id(a.name(), action_label(a), true, None);
            items.push((a, it.clone()));
            it
        };
        let sep = PredefinedMenuItem::separator;
        let file = Submenu::with_items(
            "Fichier",
            true,
            &[
                &item(Action::NewTab),
                &item(Action::NewPrivateWindow),
                &item(Action::CloseTab),
                &sep(),
                &item(Action::FocusAddressBar),
                &sep(),
                &item(Action::ToggleAdblockSite),
            ],
        )
        .expect("menu Fichier");
        #[cfg(not(target_os = "macos"))]
        file.append_items(&[
            &sep(),
            &item(Action::OpenSettings),
            &item(Action::ReloadConfig),
            &sep(),
            &PredefinedMenuItem::quit(Some("Quitter")),
        ])
        .expect("menu Fichier");
        let edit = Submenu::with_items(
            "Édition",
            true,
            &[
                &PredefinedMenuItem::undo(Some("Annuler")),
                &PredefinedMenuItem::redo(Some("Rétablir")),
                &sep(),
                &PredefinedMenuItem::cut(Some("Couper")),
                &PredefinedMenuItem::copy(Some("Copier")),
                &PredefinedMenuItem::paste(Some("Coller")),
                &PredefinedMenuItem::select_all(Some("Tout sélectionner")),
            ],
        )
        .expect("menu Édition");
        let view = Submenu::with_items(
            "Présentation",
            true,
            &[&item(Action::Reload), &sep(), &item(Action::ZoomIn), &item(Action::ZoomOut), &item(Action::ZoomReset)],
        )
        .expect("menu Présentation");
        let nav = Submenu::with_items("Navigation", true, &[&item(Action::Back), &item(Action::Forward), &sep(), &item(Action::ToggleBookmark)])
            .expect("menu Navigation");
        let tabs = Submenu::with_items("Onglets", true, &[&item(Action::NextTab), &item(Action::PreviousTab), &sep()])
            .expect("menu Onglets");
        for n in 1..=9 {
            let _ = tabs.append(&item(Action::GotoTab(n)));
        }

        let menu = Menu::new();
        #[cfg(target_os = "macos")]
        {
            let about = muda::AboutMetadata {
                name: Some("Plume".into()),
                version: Some(env!("CARGO_PKG_VERSION").into()),
                ..Default::default()
            };
            let app = Submenu::with_items(
                "Plume",
                true,
                &[
                    &PredefinedMenuItem::about(Some("À propos de Plume"), Some(about)),
                    &sep(),
                    &item(Action::OpenSettings),
                    &item(Action::ReloadConfig),
                    &sep(),
                    &PredefinedMenuItem::quit(Some("Quitter Plume")),
                ],
            )
            .expect("menu Plume");
            let _ = menu.append(&app);
        }
        let _ = menu.append_items(&[&file, &edit, &view, &nav, &tabs]);
        Menus { menu, items, extra: Submenu::new("Autres raccourcis", true), extra_items: Vec::new(), extra_shown: false }
    }

    fn item(&self, a: Action) -> Option<&MenuItem> {
        self.items.iter().find(|(x, _)| *x == a).map(|(_, it)| it)
    }

    /// Raccourcis de la config : le premier de chaque action sur son item, les suivants dans
    /// « Autres raccourcis » (affiché seulement s'il y en a).
    fn apply_keybinds(&mut self, cfg: &Config) {
        for (a, it) in &self.items {
            let _ = it.set_accelerator(cfg.keybind(*a).map(|b| b.accel));
        }
        for it in self.extra_items.drain(..) {
            let _ = self.extra.remove(&it);
        }
        for (n, b) in cfg.keybinds.iter().enumerate() {
            let Some(main) = self.item(b.action) else { continue };
            if cfg.keybind(b.action).is_some_and(|first| first.accel == b.accel) {
                continue;
            }
            let it = MenuItem::with_id(format!("{}#{n}", b.action.name()), main.text(), true, Some(b.accel));
            let _ = self.extra.append(&it);
            self.extra_items.push(it);
        }
        let want = !self.extra_items.is_empty();
        if want != self.extra_shown {
            let _ = if want { self.menu.append(&self.extra) } else { self.menu.remove(&self.extra) };
            self.extra_shown = want;
        }
    }
}

/// Met l'item du bloqueur en phase avec le site de l'onglet actif.
fn sync_adblock_item(item: &MenuItem, blocker: &Blocker, url: &str, temp: Option<&Temp>) {
    item.set_enabled(blocker.active() && adblock::host(url).is_some());
    item.set_text(if blocker.excepted(url, temp) { ADBLOCK_ON } else { ADBLOCK_OFF });
}

/// Charge `url` dans un onglet existant. Une page plume:// est autorisée par un jeton : c'est
/// Plume qui la demande, pas la page affichée.
fn load(tab: &Tab, url: &str) {
    if let Some(view) = &tab.view {
        if guard::is_internal(url) {
            tab.guard.trust(Trust::Url(url.to_owned()));
        }
        let _ = view.load_url(url);
    }
}

/// Crée le webview d'un onglet. `private` : onglet d'une fenêtre privée (stockage non persistant).
fn open_tab(window: &Window, app: &Shared, id: u32, url: &str, private: Option<&Private>) -> wry::Result<(WebView, Rc<Guard>, Option<watch::Watch>)> {
    let (w, h) = logical_size(window);
    let proxy = &app.proxy;
    let (p, pt, ps, pn) = (proxy.clone(), proxy.clone(), proxy.clone(), proxy.clone());
    let hook = app.blocker.hook(private.map(|p| p.allow.clone()));
    let nav_hook = hook.clone();
    let guard = Rc::new(Guard::default());
    if guard::is_internal(url) {
        guard.trust(Trust::Url(url.to_owned()));
    }
    let (nav_guard, load_guard) = (guard.clone(), guard.clone());
    let view = WebViewBuilder::new()
        .with_custom_protocol("plume".into(), |_, req| {
            let (status, body) = match local_page(&req.uri().to_string()) {
                Some("newtab") => (200, local_html(include_str!("newtab.html"))),
                Some("settings") => (200, local_html(include_str!("settings.html"))),
                _ => (404, String::new()),
            };
            Response::builder()
                .status(status)
                .header(CONTENT_TYPE, "text/html; charset=utf-8")
                // Jamais intégrée dans un cadre (ni par un site, ni par une autre page).
                .header("X-Frame-Options", "DENY")
                .header("Content-Security-Policy", "frame-ancestors 'none'")
                .body(Cow::Owned(body.into_bytes()))
                .expect("réponse plume://")
        })
        // Pages plume:// : seulement à la demande de Plume ou depuis une autre page plume://.
        .with_navigation_handler(move |dest| nav_guard.decide(&dest))
        // target=_blank, window.open : nouvel onglet, sauf vers une page interne.
        .with_new_window_req_handler(move |dest, _| {
            if !guard::is_internal(&dest) {
                let _ = pn.send_event(Ev(None, Msg::OpenTab(id, dest)));
            } else {
                eprintln!("plume: ouverture de {dest} dans une nouvelle fenêtre refusée");
            }
            NewWindowResponse::Deny
        })
        .with_url(url)
        .with_bounds(content_rect(w, h, app.bar_h.get()))
        // Cookies, cache, stockage local : en mémoire seulement (macOS : voir Private).
        .with_incognito(private.is_some())
        // Builds de debug : pages inspectables depuis Safari (menu Développement › Plume).
        .with_devtools(cfg!(debug_assertions))
        .with_on_page_load_handler(move |ev, url| {
            let _ = p.send_event(Ev(None, match ev {
                PageLoadEvent::Started => {
                    // Page validée : elle est désormais l'origine des navigations de l'onglet.
                    load_guard.committed(&url);
                    // Synchrone, avant les sous-ressources : bloqueur mis ou retiré selon le site.
                    nav_hook.navigating(&url);
                    Msg::Started(id, url)
                }
                PageLoadEvent::Finished => Msg::Loaded(id, url),
            }));
        })
        .with_document_title_changed_handler(move |title| {
            let _ = pt.send_event(Ev(None, Msg::Title(id, title)));
        })
        // Seule la page plume://settings peut lire ou modifier les réglages : tout message venant
        // d'un autre document (site web, cadre intégré…) est ignoré.
        .with_ipc_handler(move |req| {
            if !settings::trusted_origin(&req.uri().to_string()) {
                return;
            }
            if let Some(s) = settings::parse(req.body()) {
                let _ = ps.send_event(Ev(None, Msg::Settings(s)));
            }
        })
        ;
    #[cfg(target_os = "windows")]
    let view = wry::WebViewBuilderExtWindows::with_theme(view, wry_theme(app.theme.get()));
    // macOS : avec incognito seul, chaque onglet aurait son propre magasin (connexion perdue d'un
    // onglet à l'autre). Configuration neuve par onglet, mais magasin commun à la fenêtre.
    #[cfg(target_os = "macos")]
    let view = match private {
        Some(p) => {
            use objc2_web_kit::WKWebViewConfiguration;
            use wry::WebViewBuilderExtMacos;
            let mtm = objc2::MainThreadMarker::new().expect("fil principal");
            let config = unsafe { WKWebViewConfiguration::new(mtm) };
            unsafe { config.setWebsiteDataStore(&p.store) };
            view.with_webview_configuration(config)
        }
        None => view,
    };
    let view = view.build_as_child(window)?;
    hook.bind(&view);
    let watch = watch::watch(&view, proxy, id);
    Ok((view, guard, watch))
}

fn hide(tab: &Tab) {
    if let Some(view) = &tab.view {
        let _ = view.set_visible(false);
    }
}

/// Affiche un onglet, en recréant son webview s'il était déchargé.
fn show(tab: &mut Tab, window: &Window, app: &Shared, private: Option<&Private>) {
    if wake(tab, window, app, private)
        && let Some(view) = &tab.view
    {
        let _ = view.set_visible(true);
    }
}

/// Recrée le webview d'un onglet déchargé (il apparaît visible). `false` si la création échoue.
fn wake(tab: &mut Tab, window: &Window, app: &Shared, private: Option<&Private>) -> bool {
    if tab.view.is_none() {
        match open_tab(window, app, tab.id, &tab.url, private) {
            Ok((view, guard, watch)) => {
                if tab.zoom != 1.0 {
                    let _ = view.zoom(tab.zoom);
                }
                tab.view = Some(view);
                tab.guard = guard;
                tab.watch = watch;
                tab.loading = true;
            }
            Err(e) => {
                eprintln!("plume: impossible de recharger l'onglet {} : {e}", tab.url);
                return false;
            }
        }
    }
    true
}

/// URL affichée dans les suggestions : sans « https:// », « http:// » ni « www. », et sans le
/// « / » final d'une page d'accueil (« https://www.lemonde.fr/ » → « lemonde.fr »).
fn display_url(url: &str) -> String {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    match rest.split_once('/') {
        Some((host, "")) => host.to_owned(),
        _ => rest.to_owned(),
    }
}

/// Ligne de suggestion : (genre, texte principal, info en gris, cible).
/// - « go » : adresse tapée, sans info ; cible = URL.
/// - « search » : texte tapé, info = nom du moteur ; cible = URL de recherche.
/// - « tab » et « hist » : URL sans schéma ni « www. », info = titre ; cible = indice de
///   l'onglet (tab) ou URL (hist).
/// - « mark » : nom du favori, info = domaine ; cible = URL.
type Suggestion = (&'static str, String, String, String);

/// Favoris proposés au plus dans les suggestions.
const MAX_BOOKMARK_SUGGESTIONS: usize = 3;

/// Lignes « mark » d'une liste de favoris (liste de la page vide).
fn bookmark_rows<'a>(marks: impl Iterator<Item = &'a Bookmark>) -> Vec<Suggestion> {
    marks.map(|b| ("mark", b.name.clone(), bookmarks::host(&b.url).to_owned(), b.url.clone())).collect()
}

/// Suggestions pour le texte tapé : aller à l'adresse ou rechercher, puis les onglets
/// ouverts qui correspondent, puis les favoris, puis l'historique classé par pertinence.
#[allow(clippy::too_many_arguments)]
fn suggestions(
    text: &str,
    search: &str,
    tabs: &[Tab],
    active: usize,
    marks: &[Bookmark],
    history: &History,
    now: u64,
    max: usize,
) -> Vec<Suggestion> {
    let text = text.trim();
    let mut out: Vec<Suggestion> = Vec::new();
    if text.is_empty() {
        return out;
    }
    if is_address(text) {
        let url = normalize(text, search);
        out.push(("go", display_url(&url), String::new(), url));
    }
    // URL de recherche explicite : « lemonde.fr » peut aussi être cherché, pas seulement ouvert.
    out.push(("search", text.into(), engine_label(search), search_url(search, text)));

    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    let mut open: Vec<&str> = Vec::new();
    let tab_room = MAX_TAB_SUGGESTIONS.min(max.saturating_sub(out.len()));
    for (i, t) in tabs.iter().enumerate() {
        if open.len() == tab_room {
            break;
        }
        let hay = format!("{}\n{}", t.title.to_lowercase(), t.url.to_lowercase());
        if i != active && local_page(&t.url).is_none() && words.iter().all(|w| hay.contains(w.as_str())) {
            open.push(&t.url);
            out.push(("tab", display_url(&t.url), t.title.clone(), i.to_string()));
        }
    }

    out.truncate(max);
    let mark_room = MAX_BOOKMARK_SUGGESTIONS.min(max.saturating_sub(out.len()));
    let found_marks = marks.iter().filter(|b| {
        let hay = format!("{}\n{}", b.name.to_lowercase(), b.url.to_lowercase());
        !open.contains(&b.url.as_str()) && words.iter().all(|w| hay.contains(w.as_str()))
    });
    let found_marks: Vec<&Bookmark> = found_marks.take(mark_room).collect();
    open.extend(found_marks.iter().map(|b| b.url.as_str()));
    out.extend(bookmark_rows(found_marks.into_iter()));
    let room = max.saturating_sub(out.len());
    let found = history.search(text, room + open.len(), now);
    for e in found.into_iter().filter(|e| !open.contains(&e.url.as_str())).take(room) {
        out.push(("hist", display_url(&e.url), e.title.clone(), e.url.clone()));
    }
    out
}

/// Complétion en ligne : ce qu'il faut ajouter au texte tapé pour atteindre le domaine (ou le
/// segment d'URL) le plus visité de l'historique, sinon d'un onglet ouvert.
fn inline_completion(text: &str, tabs: &[Tab], history: &History, now: u64) -> Option<String> {
    let key = history::completion_key(text)?;
    let full = history.complete(text, now).or_else(|| {
        let urls = tabs.iter().filter(|t| local_page(&t.url).is_none()).map(|t| t.url.to_ascii_lowercase());
        urls.filter_map(|u| history::complete_url(&u, &key)).next()
    })?;
    full.get(key.len()..).filter(|rest| !rest.is_empty()).map(str::to_owned)
}

/// Appel `suggest(texte, lignes, complétion)` pour la barre (chaînes échappées par js_str).
fn suggest_js(text: &str, rows: &[Suggestion], completion: Option<&str>) -> String {
    let rows: Vec<String> = rows
        .iter()
        .map(|(kind, title, host, target)| format!("[{},{},{},{}]", js_str(kind), js_str(title), js_str(host), js_str(target)))
        .collect();
    format!("suggest({},[{}],{})", js_str(text), rows.join(","), js_str(completion.unwrap_or("")))
}

/// Double-clic sur une zone vide de la barre, comme sur une barre de titre macOS : suit le
/// réglage « Double-cliquer sur la barre de titre d'une fenêtre pour » (relu à chaque fois).
/// `zoom:` bascule entre la taille agrandie et la taille précédente.
#[cfg(target_os = "macos")]
fn title_bar_double_click(window: &Window) {
    use objc2_app_kit::NSWindow;
    use objc2_foundation::{NSString, NSUserDefaults};
    use tao::platform::macos::WindowExtMacOS;

    let Some(ns_window) = (unsafe { window.ns_window().cast::<NSWindow>().as_ref() }) else { return };
    let defaults = NSUserDefaults::standardUserDefaults();
    let action = defaults.stringForKey(&NSString::from_str("AppleActionOnDoubleClick"));
    match action.map(|a| a.to_string()).as_deref() {
        Some("Minimize") => ns_window.miniaturize(None),
        Some("None") => {}
        Some(_) => ns_window.zoom(None), // « Maximize » (Zoom) ou « Fill » (Remplir)
        // Réglage jamais modifié : ancienne clé, sinon Zoom (défaut du système).
        None if defaults.boolForKey(&NSString::from_str("AppleMiniaturizeOnDoubleClick")) => ns_window.miniaturize(None),
        None => ns_window.zoom(None),
    }
}

/// Ailleurs : bascule agrandie / taille précédente.
#[cfg(not(target_os = "macos"))]
fn title_bar_double_click(window: &Window) {
    window.set_maximized(!window.is_maximized());
}

/// Remet la barre au premier plan : créée avant les pages, elle est sinon dessous, et la
/// liste de suggestions serait cachée. macOS : tri des sous-vues de la vue de contenu
/// (sans retirer la vue, donc sans perdre le focus clavier) ; Windows : SetWindowPos(HWND_TOP)
/// sur la fenêtre conteneur créée par wry.
#[cfg(target_os = "macos")]
fn raise(bar: &WebView) {
    use objc2_app_kit::NSView;
    use objc2_foundation::NSComparisonResult;
    use std::{ffi::c_void, ptr::NonNull};
    use wry::WebViewExtMacOS;

    unsafe extern "C-unwind" fn bar_last(a: NonNull<NSView>, b: NonNull<NSView>, bar: *mut c_void) -> NSComparisonResult {
        let bar = bar.cast::<NSView>();
        if a.as_ptr() == bar {
            NSComparisonResult::Descending
        } else if b.as_ptr() == bar {
            NSComparisonResult::Ascending
        } else {
            NSComparisonResult::Same
        }
    }
    let webview = bar.webview();
    let view: &NSView = &webview;
    if let Some(parent) = unsafe { view.superview() } {
        let context = std::ptr::from_ref(view).cast_mut().cast::<c_void>();
        unsafe { parent.sortSubviewsUsingFunction_context(bar_last, context) };
    }
}

#[cfg(target_os = "windows")]
fn raise(bar: &WebView) {
    use windows::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos},
    };
    use wry::WebViewExtWindows;
    let mut hwnd = HWND::default();
    unsafe {
        if bar.controller().ParentWindow(&mut hwnd).is_ok() {
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

/// Linux : pas encore géré (la liste peut passer sous la page).
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn raise(_: &WebView) {}

/// Lance le chargement des listes du bloqueur (sans effet s'il est désactivé ou déjà lancé).
fn start_blocker(blocker: &Rc<Blocker>, proxy: &Proxy) {
    let p = proxy.clone();
    blocker.start(move || {
        let _ = p.send_event(Ev(None, Msg::AdblockReady));
    });
}

/// Envoie l'état des réglages aux onglets qui affichent plume://settings.
fn send_settings(tabs: &[Tab], state: &settings::State) {
    let js = settings::state_js(state);
    for view in tabs.iter().filter(|t| local_page(&t.url) == Some("settings")).filter_map(|t| t.view.as_ref()) {
        let _ = view.evaluate_script(&js);
    }
}

fn render(bar: &WebView, tabs: &[Tab], active: usize, blocker: &Blocker, temp: Option<&Temp>) {
    let join = |f: &dyn Fn(&Tab) -> String| tabs.iter().map(f).collect::<Vec<_>>().join(",");
    // La barre n'affiche jamais l'URL des pages plume:// (champ vide en saisie). Titre vide
    // pour un nouvel onglet (« Nouvel onglet »), « Réglages » en attendant celui de la page.
    let urls = join(&|t| js_str(if local_page(&t.url).is_some() { "" } else { &t.url }));
    let titles = join(&|t| {
        js_str(match local_page(&t.url) {
            Some("newtab") => "",
            Some("settings") if t.title.is_empty() => "Réglages",
            _ => &t.title,
        })
    });
    let loading = join(&|t| t.loading.to_string());
    let unloaded = join(&|t| t.view.is_none().to_string());
    let excepted = join(&|t| (blocker.active() && blocker.excepted(&t.url, temp)).to_string());
    // Onglet actif vide : les suggestions s'affichent dans la page, sinon en îlot flottant.
    let blank = tabs.get(active).is_some_and(|t| is_newtab(&t.url));
    // Précédent / suivant possibles dans l'onglet actif (canGoBack/CanGoBack via wry) ; onglet
    // déchargé : non, jusqu'à son rechargement.
    let view = tabs.get(active).and_then(|t| t.view.as_ref());
    let back = view.is_some_and(|v| v.can_go_back().unwrap_or(false));
    let fwd = view.is_some_and(|v| v.can_go_forward().unwrap_or(false));
    let _ = bar.evaluate_script(&format!(
        "render([{urls}], {active}, [{titles}], [{loading}], [{unloaded}], [{excepted}], {blank}, {back}, {fwd})"
    ));
}

/// Une fenêtre de navigation : sa barre et ses onglets.
struct Win {
    window: Window,
    bar: WebView,
    tabs: Vec<Tab>,
    active: usize,
    /// Hauteur de la liste de suggestions (0 = fermée).
    overlay: f64,
    fullscreen: bool,
    /// Fenêtre privée.
    private: Option<Private>,
    /// Passer en mode saisie dès que la barre est prête (nouvelle fenêtre privée).
    edit_on_ready: bool,
}

impl Win {
    fn id(&self) -> WindowId {
        self.window.id()
    }

    /// Exceptions temporaires du bloqueur (fenêtre privée).
    fn temp(&self) -> Option<&Temp> {
        self.private.as_ref().map(|p| &p.allow)
    }

    fn render(&self, blocker: &Blocker) {
        render(&self.bar, &self.tabs, self.active, blocker, self.temp());
    }

    /// Listes du bloqueur remises sur chaque onglet (prêtes, activées ou désactivées).
    fn apply_blocker(&self, blocker: &Blocker) {
        for t in &self.tabs {
            if let Some(view) = &t.view {
                blocker.apply(view, &t.url, self.temp());
            }
        }
    }

    /// Barre et pages recalées sur la taille de la fenêtre.
    fn relayout(&self, bar_h: f64) {
        let (w, h) = logical_size(&self.window);
        let _ = self.bar.set_bounds(bar_bounds(w, h, self.overlay, bar_h));
        for view in self.tabs.iter().filter_map(|t| t.view.as_ref()) {
            let _ = view.set_bounds(content_rect(w, h, bar_h));
        }        // La barre borne la hauteur de son menu sur celle de la fenêtre.
        let _ = self.bar.evaluate_script(&format!("winHeight({h})"));
    }

    /// Ouvre `url` dans un nouvel onglet, qui devient l'onglet actif.
    fn open(&mut self, app: &Shared, id: u32, url: &str) -> bool {
        match open_tab(&self.window, app, id, url, self.private.as_ref()) {
            Ok(view) => {
                hide(&self.tabs[self.active]);
                self.tabs.push(Tab::new(id, view, url));
                self.active = self.tabs.len() - 1;
                true
            }
            Err(e) => {
                eprintln!("plume: impossible d'ouvrir un onglet : {e}");
                false
            }
        }
    }

    /// Bascule sur l'onglet `i` (recréé s'il était déchargé ; si ça échoue, on reste où on est).
    fn switch(&mut self, app: &Shared, i: usize) {
        if i < self.tabs.len() && i != self.active && wake(&mut self.tabs[i], &self.window, app, self.private.as_ref()) {
            hide(&self.tabs[self.active]);
            self.active = i;
            self.tabs[i].last_active = Instant::now();
            show(&mut self.tabs[i], &self.window, app, self.private.as_ref());
        }
    }

    /// Ferme l'onglet `i` (jamais le dernier).
    fn close(&mut self, app: &Shared, i: usize) {
        if i >= self.tabs.len() || self.tabs.len() < 2 {
            return;
        }
        self.tabs.remove(i); // drop = webview détruit, RAM libérée
        if i < self.active {
            self.active -= 1; // même onglet actif, décalé d'un cran
        } else if i == self.active {
            self.active = self.active.min(self.tabs.len() - 1);
            show(&mut self.tabs[self.active], &self.window, app, self.private.as_ref());
        }
    }

    /// Petit message dans la barre (`error` = avertissement).
    fn notice(&self, text: &str, error: bool) {
        let _ = self.bar.evaluate_script(&format!("notice({},{error})", js_str(text)));
    }

    /// Thème forcé ou celui du système, et fond de fenêtre assorti.
    fn apply_theme(&self, cfg: &Config) {
        self.window.set_theme(match cfg.theme {
            ThemePref::System => None,
            ThemePref::Light => Some(Theme::Light),
            ThemePref::Dark => Some(Theme::Dark),
        });
        #[cfg(target_os = "windows")]
        {
            use wry::WebViewExtWindows;
            let theme = wry_theme(cfg.theme);
            let _ = self.bar.set_theme(theme);
            for view in self.tabs.iter().filter_map(|t| t.view.as_ref()) {
                let _ = view.set_theme(theme);
            }
        }
        self.window.set_background_color(Some(bg_color(effective_theme(&self.window, cfg.theme), cfg)));
    }
}

/// Thème WebView2 (Windows) : prefers-color-scheme des pages.
#[cfg(target_os = "windows")]
fn wry_theme(pref: ThemePref) -> wry::Theme {
    match pref {
        ThemePref::System => wry::Theme::Auto,
        ThemePref::Light => wry::Theme::Light,
        ThemePref::Dark => wry::Theme::Dark,
    }
}

/// Position des feux tricolores : centrés verticalement dans la barre.
#[cfg(target_os = "macos")]
fn traffic_lights(bar_h: f64) -> tao::dpi::LogicalPosition<f64> {
    tao::dpi::LogicalPosition::new(14.0, 18.0 + (bar_h - 40.0) / 2.0)
}

/// Ce dont les fenêtres ont besoin pour créer des onglets.
struct Shared {
    proxy: Proxy,
    blocker: Rc<Blocker>,
    /// Hauteur de la barre (bar-height).
    bar_h: Cell<f64>,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))] // WebView2 : thème à la création
    theme: Cell<ThemePref>,
}

/// Fenêtre privée : rien d'écrit sur le disque (ni historique, ni allowlist.txt, ni données
/// des sites), exceptions du bloqueur gardées le temps de la fenêtre.
struct Private {
    allow: Temp,
    /// macOS : magasin de données non persistant (cookies, cache, stockage local) partagé par
    /// les onglets de la fenêtre, oublié quand elle se ferme. Sous Windows, WebView2 partage
    /// une session InPrivate entre ses webviews privés.
    #[cfg(target_os = "macos")]
    store: objc2::rc::Retained<objc2_web_kit::WKWebsiteDataStore>,
}

impl Private {
    fn new() -> Private {
        Private {
            allow: Rc::new(std::cell::RefCell::new(adblock::Allowlist::parse("", None))),
            #[cfg(target_os = "macos")]
            store: unsafe {
                objc2_web_kit::WKWebsiteDataStore::nonPersistentDataStore(objc2::MainThreadMarker::new().expect("fil principal"))
            },
        }
    }
}

/// Crée une fenêtre avec sa barre et un premier onglet sur `url` (invisible : à montrer).
fn create_window(
    target: &EventLoopWindowTarget<Ev>,
    app: &Shared,
    menu: &Menu,
    id: u32,
    url: &str,
    private: Option<Private>,
) -> wry::Result<Win> {
    let bar_h = app.bar_h.get();
    let builder = WindowBuilder::new()
        .with_title(if private.is_some() { "Plume — fenêtre privée" } else { "Plume" })
        .with_inner_size(tao::dpi::LogicalSize::new(1200.0, 800.0))
        .with_visible(false);
    // Barre de titre transparente : les feux tricolores se posent dans la barre Plume,
    // centrés verticalement (bar.html réserve la place à gauche).
    #[cfg(target_os = "macos")]
    let builder = builder
        .with_titlebar_transparent(true)
        .with_fullsize_content_view(true)
        .with_title_hidden(true)
        .with_traffic_light_inset(traffic_lights(bar_h));
    let window = builder.build(target).expect("fenêtre");

    let (w, _) = logical_size(&window);
    let (p, wid) = (app.proxy.clone(), window.id());
    let bar = WebViewBuilder::new()
        .with_html(include_str!("bar.html"))
        .with_bounds(bar_rect(w, bar_h))
        .with_transparent(true) // laisse voir le fond de fenêtre avant le premier rendu
        .with_accept_first_mouse(true) // déplacer/cliquer même quand la fenêtre est inactive
        // La barre ne quitte jamais sa page (un lien déposé dessus, par exemple).
        .with_navigation_handler({
            let first = std::cell::Cell::new(true);
            move |_| first.replace(false)
        })
        .with_ipc_handler(move |req| {
            if let Some(msg) = parse_ipc(req.body()) {
                let _ = p.send_event(Ev(Some(wid), msg));
            }
        });
    #[cfg(target_os = "windows")]
    let bar = wry::WebViewBuilderExtWindows::with_theme(bar, wry_theme(app.theme.get()));
    let bar = bar.build_as_child(&window)?;

    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::WindowExtWindows;
        let _ = unsafe { menu.init_for_hwnd(window.hwnd() as _) };
    }
    #[cfg(target_os = "linux")]
    {
        use tao::platform::unix::WindowExtUnix;
        let _ = menu.init_for_gtk_window(window.gtk_window(), window.default_vbox());
    }
    #[cfg(target_os = "macos")]
    let _ = menu; // menu de l'application, installé une fois pour toutes

    let first = open_tab(&window, app, id, url, private.as_ref())?;
    Ok(Win {
        window,
        bar,
        tabs: vec![Tab::new(id, first, url)],
        active: 0,
        overlay: 0.0,
        fullscreen: false,
        private,
        edit_on_ready: false,
    })
}

/// Lit config.txt : texte et date de modification (vide si le fichier manque).
fn read_config(path: Option<&Path>) -> (String, Option<SystemTime>) {
    let Some(path) = path else { return (String::new(), None) };
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    (std::fs::read_to_string(path).unwrap_or_default(), mtime)
}

/// Message de la barre pour les avertissements de config.txt (le détail est dans le terminal).
fn warnings_notice(warnings: &[String]) -> Option<String> {
    match warnings {
        [] => None,
        [one] => Some(format!("config.txt, {one}")),
        [first, ..] => Some(format!("config.txt : {} erreurs, dont {first}", warnings.len())),
    }
}

/// Ouvre config.txt dans l'éditeur par défaut du système (créé s'il manque).
fn open_in_editor(path: &Path) {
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

/// État de Plume : fenêtres, configuration, historique.
struct App {
    shared: Shared,
    wins: Vec<Win>,
    /// Fenêtre au premier plan : cible du menu et des raccourcis.
    focused: Option<WindowId>,
    next_id: u32,
    cfg: Config,
    config_path: Option<PathBuf>,
    /// Date de modification de config.txt à la dernière lecture.
    config_mtime: Option<SystemTime>,
    history: History,
    bookmarks: Bookmarks,
    menus: Menus,
    next_check: Instant,
    flush_at: Option<Instant>,
    /// Message à afficher quand la première barre sera prête (erreurs de config au démarrage).
    pending_notice: Option<String>,
    /// Fenêtres privées demandées : créées par la boucle (qui a accès à la cible tao).
    want_private: usize,
}

impl App {
    /// Fenêtre visée : celle de la barre qui a parlé, sinon la fenêtre au premier plan.
    fn target(&self, win: Option<WindowId>) -> Option<usize> {
        let id = win.or(self.focused);
        self.wins.iter().position(|w| Some(w.id()) == id).or((!self.wins.is_empty()).then_some(0))
    }

    /// Fenêtre et indice de l'onglet `id`.
    fn find_tab(&mut self, id: u32) -> Option<(usize, usize)> {
        self.wins.iter().enumerate().find_map(|(w, win)| win.tabs.iter().position(|t| t.id == id).map(|i| (w, i)))
    }

    fn new_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    fn search(&self) -> &str {
        self.cfg.search_template()
    }

    fn unload(&self) -> Option<Duration> {
        (self.cfg.unload_after > 0).then(|| Duration::from_secs(self.cfg.unload_after * 60))
    }

    fn render_all(&self) {
        for w in &self.wins {
            w.render(&self.shared.blocker);
        }
    }

    /// Items « bloqueur sur ce site » et favoris du menu, d'après l'onglet actif de la fenêtre
    /// au premier plan.
    fn sync_menu(&self) {
        let Some(w) = self.target(None).map(|i| &self.wins[i]) else { return };
        let url = &w.tabs[w.active].url;
        if let Some(item) = self.menus.item(Action::ToggleAdblockSite) {
            sync_adblock_item(item, &self.shared.blocker, url, w.temp());
        }
        if let Some(item) = self.menus.item(Action::ToggleBookmark) {
            item.set_text(if self.bookmarks.position(url).is_some() { BOOKMARK_REMOVE } else { BOOKMARK_ADD });
            item.set_enabled(bookmarkable(url));
        }
    }

    /// Appel `bookmarks(favoris, affichés)` : liste de la page vide dans la barre.
    fn bookmarks_js(&self) -> String {
        let rows: Vec<String> = bookmark_rows(self.bookmarks.items.iter())
            .iter()
            .map(|(_, name, host, url)| format!("[{},{},{}]", js_str(name), js_str(host), js_str(url)))
            .collect();
        format!("bookmarks([{}],{})", rows.join(","), self.cfg.show_bookmarks)
    }

    /// Favoris changés : barres, page de réglages et menu natif à jour.
    fn push_bookmarks(&self) {
        let js = self.bookmarks_js();
        for w in &self.wins {
            let _ = w.bar.evaluate_script(&js);
        }
        self.send_settings();
        self.sync_menu();
    }

    /// bookmarks.txt modifié à la main : relu.
    fn reload_bookmarks(&mut self) {
        if self.bookmarks.changed() {
            self.bookmarks.reload();
            self.push_bookmarks();
        }
    }

    /// ⌘D : ajoute la page de l'onglet actif aux favoris, ou l'en retire.
    fn toggle_bookmark(&mut self, t: usize) {
        let w = &self.wins[t];
        let tab = &w.tabs[w.active];
        let text = if !bookmarkable(&tab.url) {
            "Pas de favori pour cette page".to_owned()
        } else if w.private.is_some() {
            "Fenêtre privée : favoris non modifiés".to_owned()
        } else {
            let (b, added) = self.bookmarks.toggle(&tab.url, &tab.title);
            format!("{} : {}", if added { "Ajouté aux favoris" } else { "Retiré des favoris" }, b.name)
        };
        self.wins[t].notice(&text, false);
        self.push_bookmarks();
    }

    /// Déchargement : drop des webviews inactifs, on ne garde que l'URL et le titre.
    fn unload_idle(&mut self, now: Instant) {
        let Some(after) = self.unload() else { return };
        if now < self.next_check {
            return;
        }
        self.next_check = now + UNLOAD_CHECK;
        for w in &mut self.wins {
            // Linux : WebKitGTK n'a qu'un contexte éphémère par onglet privé, un onglet recréé y
            // perdrait sa session.
            if cfg!(target_os = "linux") && w.private.is_some() {
                continue;
            }
            let idle = w.tabs.iter().map(|t| (t.view.is_some(), t.last_active));
            let unloaded = tabs_to_unload(idle, w.active, now, after);
            for &i in &unloaded {
                w.tabs[i].watch = None; // avant le webview qu'elle observe
                w.tabs[i].view = None;
                w.tabs[i].loading = false;
            }
            if !unloaded.is_empty() {
                w.render(&self.shared.blocker);
            }
        }
    }

    fn send_settings(&self) {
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
    fn reload_config(&mut self, notify: bool) {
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
    fn config_changed(&self) -> bool {
        read_config(self.config_path.as_deref()).1 != self.config_mtime
    }

    /// Applique une nouvelle configuration, sans redémarrer.
    fn apply_config(&mut self, new: Config) {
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
                    w.window.set_traffic_light_inset(traffic_lights(c.bar_height));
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
    fn write_config(&mut self, key: &str, value: &str) {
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
    fn open_settings(&mut self, target: usize) {
        let found = self.wins.iter().enumerate().find_map(|(w, win)| {
            win.tabs.iter().position(|t| local_page(&t.url) == Some("settings")).map(|i| (w, i))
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
                self.wins[target].open(&self.shared, id, SETTINGS);
            }
        }
    }

    fn apply_setting(&mut self, setting: settings::Setting) {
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

    /// Appel `menu(état, clavier)` : contenu du menu ⋯ de la barre de la fenêtre `t`.
    fn menu_js(&self, t: usize, keyboard: bool) -> String {
        let w = &self.wins[t];
        let tab = &w.tabs[w.active];
        let blocker = &self.shared.blocker;
        let keys: Vec<String> = [
            Action::NewTab,
            Action::NewPrivateWindow,
            Action::ZoomIn,
            Action::ZoomOut,
            Action::ZoomReset,
            Action::ToggleAdblockSite,
            Action::OpenSettings,
            Action::ReloadConfig,
            Action::ToggleBookmark,
        ]
        .iter()
        .map(|a| {
            let shown = self.cfg.keybind(*a).map(|k| config::display_accel(&k.accel)).unwrap_or_default();
            format!("{}:{}", js_str(&a.name()), js_str(&shown))
        })
        .collect();
        format!(
            "menu({{keys:{{{}}},zoom:{},adblock:{},site:{},engines:[{}],search:{},history:{},theme:{},private:{},bookmarkable:{},bookmarked:{}}},{keyboard})",
            keys.join(","),
            (tab.zoom * 100.0).round(),
            blocker.active() && adblock::host(&tab.url).is_some(),
            !blocker.excepted(&tab.url, w.temp()),
            settings::engines_js(&self.cfg.search_url),
            js_str(&self.cfg.search),
            self.cfg.history,
            js_str(self.cfg.theme.name()),
            w.private.is_some(),
            bookmarkable(&tab.url),
            self.bookmarks.position(&tab.url).is_some(),
        )
    }

    /// Action du menu ou d'un raccourci, pour la fenêtre `t`.
    fn action(&mut self, t: usize, a: Action) {
        let win = Some(self.wins[t].id());
        let (active, count) = (self.wins[t].active, self.wins[t].tabs.len());
        match a {
            Action::NewTab => {
                self.handle(win, Msg::NewTab);
                self.handle(win, Msg::Edit(true));
            }
            Action::CloseTab => self.handle(win, Msg::CloseTab),
            Action::FocusAddressBar => self.handle(win, Msg::Edit(false)),
            Action::NextTab => self.handle(win, Msg::Switch((active + 1) % count)),
            Action::PreviousTab => self.handle(win, Msg::Switch((active + count - 1) % count)),
            Action::GotoTab(n) => self.handle(win, Msg::Switch(usize::from(n) - 1)),
            Action::OpenSettings => self.handle(win, Msg::OpenSettings),
            Action::ReloadConfig => self.reload_config(true),
            Action::ToggleAdblockSite => self.handle(win, Msg::ToggleAdblock),
            Action::Reload | Action::Back | Action::Forward => {
                // Précédent/suivant peuvent mener à une page plume:// : demandé par Plume.
                let tab = &self.wins[t].tabs[active];
                if let Some(view) = &tab.view {
                    tab.guard.trust(Trust::Any);
                    let _ = match a {
                        Action::Back => view.go_back(),
                        Action::Forward => view.go_forward(),
                        _ => view.reload(),
                    };
                }
            }
            Action::ZoomIn | Action::ZoomOut | Action::ZoomReset => {
                let tab = &mut self.wins[t].tabs[active];
                tab.zoom = zoom_step(tab.zoom, a);
                if let Some(view) = &tab.view {
                    let _ = view.zoom(tab.zoom);
                }
            }
            Action::NewPrivateWindow => self.want_private += 1,
            Action::ToggleBookmark => self.toggle_bookmark(t),
            Action::OpenMenu => {
                let bar = &self.wins[t].bar;
                let _ = bar.focus();
                let _ = bar.evaluate_script(&self.menu_js(t, true));
            }
        }
    }

    /// Traite un message ; `win` = fenêtre de la barre émettrice (sinon premier plan).
    fn handle(&mut self, win: Option<WindowId>, msg: Msg) {
        let Some(t) = self.target(win) else { return };
        let blocker = self.shared.blocker.clone();
        match msg {
            Msg::Action(a) => return self.action(t, a),
            Msg::MenuState(keyboard) => {
                let _ = self.wins[t].bar.evaluate_script(&self.menu_js(t, keyboard));
                return;
            }
            Msg::FocusPage => {
                let w = &self.wins[t];
                if let Some(view) = &w.tabs[w.active].view {
                    let _ = view.focus();
                }
                return;
            }
            Msg::About => {
                let text = format!("Plume {} : navigateur ultra-léger en Rust (tao + wry)", env!("CARGO_PKG_VERSION"));
                self.wins[t].notice(&text, false);
                return;
            }
            Msg::BarReady => {
                let marks = self.bookmarks_js();
                let w = &mut self.wins[t];
                let _ = w.bar.evaluate_script(&format!("style({})", js_str(&appearance_css(&self.cfg))));
                w.relayout(self.cfg.bar_height); // hauteur de la fenêtre pour la barre
                if w.private.is_some() {
                    let _ = w.bar.evaluate_script("document.documentElement.classList.add('private')");
                }
                if std::mem::take(&mut w.edit_on_ready) {
                    let _ = w.bar.focus();
                    let _ = w.bar.evaluate_script("edit('')");
                }
                let _ = w.bar.evaluate_script(&marks);
                if let Some(text) = self.pending_notice.take() {
                    w.notice(&text, true);
                }
            }
            Msg::Drag => {
                let _ = self.wins[t].window.drag_window();
                return;
            }
            Msg::Zoom => {
                title_bar_double_click(&self.wins[t].window);
                return;
            }
            Msg::Query(text) => {
                let w = &self.wins[t];
                let now = history::now();
                let marks = &self.bookmarks.items;
                let rows = suggestions(&text, self.search(), &w.tabs, w.active, marks, &self.history, now, self.cfg.suggestions_max);
                let completion = inline_completion(&text, &w.tabs, &self.history, now);
                let _ = w.bar.evaluate_script(&suggest_js(&text, &rows, completion.as_deref()));
                return;
            }
            Msg::Overlay(list) => {
                let w = &mut self.wins[t];
                w.overlay = list;
                let (width, h) = logical_size(&w.window);
                let _ = w.bar.set_bounds(bar_bounds(width, h, list, self.cfg.bar_height));
                if list > 0.0 {
                    raise(&w.bar);
                }
                return;
            }
            Msg::Edit(clear) => {
                let bar = &self.wins[t].bar;
                let _ = bar.focus();
                let _ = bar.evaluate_script(if clear { "edit('')" } else { "edit()" });
                return;
            }
            Msg::AdblockReady => {
                for w in &self.wins {
                    w.apply_blocker(&blocker);
                }
            }
            Msg::ToggleAdblock => {
                let w = &self.wins[t];
                let tab = &w.tabs[w.active];
                let toggled = match (w.temp(), adblock::host(&tab.url)) {
                    _ if !blocker.active() => false,
                    (_, None) => false,
                    // Fenêtre privée : exception temporaire, allowlist.txt n'est pas touché.
                    (Some(_), Some(_)) if blocker.saved_exception(&tab.url) => {
                        w.notice("Exception enregistrée : à retirer depuis une fenêtre normale", true);
                        false
                    }
                    (Some(temp), Some(host)) => {
                        temp.borrow_mut().toggle(&host);
                        true
                    }
                    (None, Some(_)) => blocker.toggle(&tab.url).is_some(),
                };
                if toggled && let Some(view) = &tab.view {
                    blocker.apply(view, &tab.url, w.temp());
                    let _ = view.reload();
                }
                self.send_settings(); // liste des exceptions
            }
            Msg::Navigate(input) => {
                let url = normalize(&input, self.search());
                // load_url ne réécrit pas les protocoles personnalisés sous Windows.
                #[cfg(target_os = "windows")]
                let url = match url.strip_prefix("plume://") {
                    Some(rest) => format!("http://plume.{rest}"),
                    None => url,
                };
                let w = &mut self.wins[t];
                load(&w.tabs[w.active], &url);
                w.tabs[w.active].url = url;
            }
            Msg::NewTab => {
                let (id, home) = (self.new_id(), self.cfg.homepage.clone());
                self.wins[t].open(&self.shared, id, &home);
            }
            Msg::OpenNew(input) => {
                let (id, url) = (self.new_id(), normalize(&input, self.search()));
                self.wins[t].open(&self.shared, id, &url);
            }
            Msg::OpenTab(from, url) => {
                if let Some((w, _)) = self.find_tab(from) {
                    let id = self.new_id();
                    self.wins[w].open(&self.shared, id, &url);
                }
            }
            Msg::CloseTab => {
                let w = &mut self.wins[t];
                let i = w.active;
                w.close(&self.shared, i);
            }
            Msg::CloseAt(i) => self.wins[t].close(&self.shared, i),
            Msg::Switch(i) => self.wins[t].switch(&self.shared, i),
            Msg::OpenSettings => self.open_settings(t),
            Msg::Settings(setting) => return self.apply_setting(setting),
            Msg::Started(id, url) => {
                if let Some((w, i)) = self.find_tab(id) {
                    let tab = &mut self.wins[w].tabs[i];
                    tab.url = url;
                    tab.loading = true;
                    tab.fresh_title = false;
                }
            }
            Msg::Loaded(id, url) => {
                let search = self.search().to_owned();
                if let Some((w, i)) = self.find_tab(id) {
                    let private = self.wins[w].private.is_some();
                    let tab = &mut self.wins[w].tabs[i];
                    tab.url = url;
                    tab.loading = false;
                    // Fenêtre privée : rien dans l'historique.
                    if self.cfg.history && !private && records(&tab.url, &search) {
                        let title = if tab.fresh_title { tab.title.as_str() } else { "" };
                        self.history.visit(&tab.url, title, history::now());
                    }
                }
            }
            Msg::History(id) => {
                // L'URL suit pushState ; render() relit canGoBack/canGoForward.
                if let Some((w, i)) = self.find_tab(id) {
                    let tab = &mut self.wins[w].tabs[i];
                    if let Some(url) = tab.view.as_ref().and_then(|v| v.url().ok()).filter(|u| !u.is_empty()) {
                        tab.url = url;
                    }
                }
            }
            Msg::Title(id, title) => {
                if let Some((w, i)) = self.find_tab(id) {
                    let private = self.wins[w].private.is_some();
                    let tab = &mut self.wins[w].tabs[i];
                    tab.title = title;
                    tab.fresh_title = true;
                    if self.cfg.history && !private {
                        self.history.set_title(&tab.url, &tab.title);
                    }
                }
            }
        }
        self.render_all();
        self.sync_menu();
        // Un onglet créé pendant la saisie passerait au-dessus de la liste.
        for w in self.wins.iter().filter(|w| w.overlay > 0.0) {
            raise(&w.bar);
        }
    }
}

/// Niveau de zoom suivant (zoom_in), précédent (zoom_out) ou 100 % (zoom_reset).
fn zoom_step(current: f64, a: Action) -> f64 {
    match a {
        Action::ZoomIn => ZOOMS.iter().copied().find(|z| *z > current + 1e-6).unwrap_or(current),
        Action::ZoomOut => ZOOMS.iter().rev().copied().find(|z| *z < current - 1e-6).unwrap_or(current),
        _ => 1.0,
    }
}

fn main() -> wry::Result<()> {
    if std::env::args().any(|a| a == "--show-default-config") {
        print!("{}", config::default_config_text());
        return Ok(());
    }
    let config_dir = config_dir();
    let config_path = config_dir.as_ref().map(|d| d.join("config.txt"));
    let (text, config_mtime) = read_config(config_path.as_deref());
    let (cfg, warnings) = Config::parse(&text, &Config::default());
    for w in &warnings {
        eprintln!("plume: config.txt, {w}");
    }
    let allowlist = adblock::Allowlist::load(config_dir.as_ref().map(|d| d.join("allowlist.txt")));
    let event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    let shared = Shared {
        proxy: event_loop.create_proxy(),
        blocker: Blocker::new(cfg.adblock, allowlist),
        bar_h: Cell::new(cfg.bar_height),
        theme: Cell::new(cfg.theme),
    };

    let menus = Menus::new();
    let p = shared.proxy.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        // Raccourcis supplémentaires : « <action>#<n> ».
        let id = e.id.as_ref().split('#').next().unwrap_or_default();
        if let Some(a) = Action::parse(id) {
            let _ = p.send_event(Ev(None, Msg::Action(a)));
        }
    })));

    start_blocker(&shared.blocker, &shared.proxy);
    set_pages(&cfg);
    let first = create_window(&event_loop, &shared, &menus.menu, 0, &cfg.homepage, None)?;
    let mut app = App {
        focused: Some(first.id()),
        wins: vec![first],
        shared,
        next_id: 0,
        // Remplacée par `cfg` juste après : tout est appliqué comme un rechargement.
        cfg: Config { keybinds: Vec::new(), ..Config::default() },
        config_path,
        config_mtime,
        history: History::load(data_dir().map(|d| d.join("history.txt"))),
        bookmarks: Bookmarks::load(config_dir.as_ref().map(|d| d.join("bookmarks.txt"))),
        menus,
        next_check: Instant::now() + UNLOAD_CHECK,
        flush_at: None,
        pending_notice: warnings_notice(&warnings),
        want_private: 0,
    };
    app.apply_config(cfg);
    app.wins[0].window.set_visible(true);

    event_loop.run(move |event, target, control_flow| {
        let now = Instant::now();
        // L'onglet actif de chaque fenêtre est rafraîchi à chaque événement : au moment où on
        // le quitte, `last_active` vaut donc l'instant du changement.
        for w in &mut app.wins {
            w.tabs[w.active].last_active = now;
        }
        app.unload_idle(now);
        // Historique : écrit au plus tard HISTORY_FLUSH après la première visite non écrite.
        if app.history.dirty() {
            let at = *app.flush_at.get_or_insert(now + HISTORY_FLUSH);
            if now >= at {
                app.history.flush();
                app.flush_at = None;
            }
        }
        let deadline = [app.unload().map(|_| app.next_check), app.flush_at].into_iter().flatten().min();
        *control_flow = deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil);
        match event {
            // macOS : le menu s'installe une fois NSApp lancé (comme l'exemple tao de muda).
            Event::NewEvents(StartCause::Init) => {
                #[cfg(target_os = "macos")]
                app.menus.menu.init_for_nsapp();
            }
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. } => {
                app.wins.retain(|w| w.id() != window_id); // drop = fenêtre et webviews détruits
                if app.wins.is_empty() {
                    app.history.flush();
                    *control_flow = ControlFlow::Exit;
                } else {
                    app.sync_menu();
                }
            }
            // ⌘Q passe par ici sans CloseRequested.
            Event::LoopDestroyed => app.history.flush(),
            Event::WindowEvent { window_id, event: WindowEvent::Focused(true), .. } => {
                app.focused = Some(window_id);
                app.sync_menu();
                // Rechargement à chaud : config.txt ou bookmarks.txt modifié pendant qu'on était ailleurs.
                if app.config_changed() {
                    app.reload_config(true);
                } else {
                    app.reload_bookmarks();
                }
            }
            Event::WindowEvent { window_id, event: WindowEvent::Resized(_), .. } => {
                if let Some(w) = app.wins.iter_mut().find(|w| w.id() == window_id) {
                    w.relayout(app.cfg.bar_height);
                    // Plein écran : les feux tricolores disparaissent, la barre récupère leur place.
                    let fs = w.window.fullscreen().is_some();
                    if fs != w.fullscreen {
                        w.fullscreen = fs;
                        let _ = w.bar.evaluate_script(&format!("document.body.classList.toggle('fs', {fs})"));
                    }
                }
            }
            Event::WindowEvent { event: WindowEvent::ThemeChanged(_), .. } => {
                for w in &app.wins {
                    w.window.set_background_color(Some(bg_color(effective_theme(&w.window, app.cfg.theme), &app.cfg)));
                }
            }
            Event::UserEvent(Ev(win, msg)) => {
                app.handle(win, msg);
                // Nouvelle fenêtre privée : premier onglet sur la page d'accueil, barre en saisie.
                while app.want_private > 0 {
                    app.want_private -= 1;
                    let (id, home) = (app.new_id(), app.cfg.homepage.clone());
                    match create_window(target, &app.shared, &app.menus.menu, id, &home, Some(Private::new())) {
                        Ok(mut w) => {
                            w.apply_theme(&app.cfg);
                            w.edit_on_ready = true;
                            w.window.set_visible(true);
                            w.window.set_focus();
                            app.focused = Some(w.id());
                            app.wins.push(w);
                            app.sync_menu();
                        }
                        Err(e) => eprintln!("plume: impossible d'ouvrir une fenêtre privée : {e}"),
                    }
                }
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::js_str;

    #[test]
    fn js_str_escapes() {
        assert_eq!(
            js_str("a\\b\"c\nd\re\tf\u{2028}g\u{2029}h"),
            r#""a\\b\"c\u000ad\u000de\u0009f\u2028g\u2029h""#
        );
    }

    #[test]
    fn newtab_forms() {
        for u in ["plume://newtab", "plume://newtab/", "http://plume.newtab/", "https://plume.newtab"] {
            assert!(super::is_newtab(u), "{u}");
        }
        for u in ["plume://other", "https://newtab.com", "http://plume.newtab.evil.com/"] {
            assert!(!super::is_newtab(u), "{u}");
        }
        for u in ["plume://settings", "plume://settings/", "http://plume.settings/"] {
            assert_eq!(super::local_page(u), Some("settings"), "{u}");
            assert!(!super::records(u, ""), "{u}");
        }
        assert_eq!(super::local_page("https://example.com/plume://settings"), None);
    }

    #[test]
    fn search_query_is_encoded() {
        let q = super::normalize("c'est 100% & ça?", "https://duckduckgo.com/?q={q}");
        assert_eq!(q, "https://duckduckgo.com/?q=c%27est%20100%25%20%26%20%C3%A7a%3F");
        let custom = "https://kagi.com/search?q={q}&r=fr";
        assert_eq!(super::normalize("a b", custom), "https://kagi.com/search?q=a%20b&r=fr");
        assert_eq!(super::engine_label(custom), "kagi.com");
        assert!(super::is_search_url("https://kagi.com/search?q=x&r=fr", custom));
        assert!(super::is_search_url("https://duckduckgo.com/?q=x", custom));
        assert!(!super::records("https://kagi.com/search?q=x", custom));
    }

    #[test]
    fn bar_menu_messages() {
        use super::{Action, Msg, parse_ipc, settings::Setting};
        assert!(matches!(parse_ipc("act:zoom_in"), Some(Msg::Action(Action::ZoomIn))));
        assert!(matches!(parse_ipc("act:new_private_window"), Some(Msg::Action(Action::NewPrivateWindow))));
        assert!(parse_ipc("act:rm -rf").is_none());
        assert!(matches!(parse_ipc("set:theme:dark"), Some(Msg::Settings(Setting::Theme(t))) if t == "dark"));
        assert!(matches!(parse_ipc("set:search:ecosia"), Some(Msg::Settings(Setting::Search(_)))));
        assert!(parse_ipc("set:theme:rose").is_none());
        assert!(matches!(parse_ipc("menu"), Some(Msg::MenuState(false))));
    }

    #[test]
    fn zoom_steps() {
        use super::{Action, zoom_step};
        assert_eq!(zoom_step(1.0, Action::ZoomIn), 1.1);
        assert_eq!(zoom_step(1.0, Action::ZoomOut), 0.9);
        assert_eq!(zoom_step(3.0, Action::ZoomIn), 3.0);
        assert_eq!(zoom_step(0.5, Action::ZoomOut), 0.5);
        assert_eq!(zoom_step(1.75, Action::ZoomReset), 1.0);
    }

    #[test]
    fn appearance() {
        use super::{Config, appearance_css};
        let (c, _) = Config::parse("dark-background = #000
font-family = Inter
show-new-tab-button = false
tab-align = center", &Config::default());
        let css = appearance_css(&c);
        assert!(css.starts_with(":root{--bar-h:40px;--font-size:12px;--tab-max:220px;--tab-justify:center;--tab-gap:6px;--bar-pad:12px;--addr-pad:16px;--private:#8e5cf7;--font:Inter, "), "{css}");
        assert!(css.contains("@media (prefers-color-scheme: dark){:root{--bg:#000000;}}"), "{css}");
        assert!(!css.contains("light"), "{css}");
        assert!(css.ends_with("#new{display:none}"));
        let (spaced, _) = Config::parse("show-nav-buttons = false\ntab-gap = 0\nbar-padding = 20\naddress-bar-padding = 22", &Config::default());
        let spaced = appearance_css(&spaced);
        assert!(spaced.contains("--tab-gap:0px;--bar-pad:20px;--addr-pad:22px"), "{spaced}");
        assert!(spaced.contains("#back{display:none}#fwd{display:none}"), "{spaced}");
        assert_eq!(super::html_escape("<b>&\""), "&lt;b&gt;&amp;&quot;");
        assert_eq!(super::bg_color(tao::window::Theme::Dark, &c), (0, 0, 0, 255));
        assert_eq!(super::bg_color(tao::window::Theme::Light, &c), (240, 240, 242, 255));
    }

    #[test]
    fn unload_selection() {
        use super::tabs_to_unload;
        use std::time::{Duration, Instant};
        let now = Instant::now();
        let min = |m: u64| now - Duration::from_secs(m * 60);
        let after = Duration::from_secs(5 * 60);
        let tabs = [
            (true, min(10)),  // 0 : inactif depuis 10 min → déchargé
            (true, min(10)),  // 1 : actif → jamais déchargé
            (true, min(4)),   // 2 : inactif depuis 4 min → gardé
            (false, min(60)), // 3 : déjà déchargé → ignoré
            (true, min(5)),   // 4 : pile 5 min → déchargé
        ];
        assert_eq!(tabs_to_unload(tabs, 1, now, after), vec![0, 4]);
        assert!(tabs_to_unload([(true, min(60))], 0, now, after).is_empty());
        // Horloge qui recule : pas de panique, rien à décharger.
        assert!(tabs_to_unload([(true, now + after)], 1, now, after).is_empty());
    }

    #[test]
    fn suggestion_order() {
        use super::{Bookmark, History, Tab, suggest_js, suggestions};
        let tab = |url: &str, title: &str| Tab {
            id: 0,
            view: None,
            guard: Default::default(),
            watch: None,
            url: url.into(),
            title: title.into(),
            fresh_title: true,
            loading: false,
            last_active: std::time::Instant::now(),
            zoom: 1.0,
        };
        let tabs = [tab("https://www.lemonde.fr/", "Le Monde"), tab("https://news.example/", "Monde"), tab("plume://newtab", "")];
        let mut h = History::parse("", None);
        let now = 100_000_000;
        h.visit("https://www.lemonde.fr/", "Le Monde", now);
        h.visit("https://www.lemonde.fr/international/", "International", now);
        for i in 0..20 {
            h.visit(&format!("https://monde{i}.example/"), "", now);
        }
        let google = "https://www.google.com/search?q={q}";

        // Recherche : en premier, puis l'onglet ouvert (pas l'actif), puis l'historique sans doublon.
        let rows = suggestions("monde", google, &tabs, 1, &[], &h, now, 8);
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[0].0, "search");
        assert_eq!((rows[0].1.as_str(), rows[0].2.as_str()), ("monde", "Google"));
        assert_eq!(rows[0].3, "https://www.google.com/search?q=monde");
        assert_eq!((rows[1].0, rows[1].1.as_str(), rows[1].2.as_str(), rows[1].3.as_str()), ("tab", "lemonde.fr", "Le Monde", "0"));
        assert!(rows[2..].iter().all(|r| r.0 == "hist" && r.3 != "https://www.lemonde.fr/"));

        // Adresse : « Aller à » en premier, la recherche reste proposée.
        let rows = suggestions(" lemonde.fr ", google, &tabs, 0, &[], &h, now, 8);
        assert_eq!((rows[0].0, rows[0].1.as_str(), rows[0].3.as_str()), ("go", "lemonde.fr", "https://lemonde.fr"));
        assert_eq!((rows[1].0, rows[1].3.as_str()), ("search", "https://www.google.com/search?q=lemonde.fr"));
        assert!(suggestions("  ", google, &tabs, 0, &[], &h, now, 8).is_empty());
        // suggestions-max : la recherche d'abord, puis au plus ce nombre de lignes.
        assert_eq!(suggestions("monde", google, &tabs, 1, &[], &h, now, 3).len(), 3);
        assert_eq!(suggestions("monde", google, &tabs, 1, &[], &h, now, 1)[0].0, "search");

        // Favoris : après les onglets, avant l'historique, sans doublon dans l'historique.
        let marks = [
            Bookmark { name: "International".into(), url: "https://www.lemonde.fr/international/".into() },
            Bookmark { name: "Onglet déjà ouvert".into(), url: "https://news.example/".into() },
            Bookmark { name: "Autre".into(), url: "https://autre.example/".into() },
        ];
        let rows = suggestions("monde", google, &tabs, 0, &marks, &h, now, 8);
        let kinds: Vec<&str> = rows.iter().map(|r| r.0).collect();
        assert_eq!(&kinds[..3], ["search", "tab", "mark"]);
        assert_eq!((rows[2].1.as_str(), rows[2].2.as_str()), ("International", "lemonde.fr"));
        assert!(rows[3..].iter().all(|r| r.0 == "hist" && r.3 != "https://www.lemonde.fr/international/"));

        // Complétion en ligne : historique d'abord, sinon onglet ouvert ; rien pour une recherche.
        assert_eq!(super::inline_completion("lem", &tabs, &h, now).as_deref(), Some("onde.fr"));
        assert_eq!(super::inline_completion("news", &tabs, &h, now).as_deref(), Some(".example"));
        assert_eq!(super::inline_completion("le m", &tabs, &h, now), None);
        assert_eq!(super::inline_completion("lemonde.fr", &tabs, &h, now), None);

        // Titres de page échappés pour le JS.
        let js = suggest_js("a\"b", &[("hist", "</script>\"".into(), "x".into(), "u".into())], None);
        assert_eq!(js, r#"suggest("a\"b",[["hist","</script>\"","x","u"]],"")"#);
    }

    #[test]
    fn display_urls() {
        use super::display_url;
        assert_eq!(display_url("https://www.lemonde.fr/"), "lemonde.fr");
        assert_eq!(display_url("http://example.com"), "example.com");
        assert_eq!(display_url("https://www.20min.ch/fr/"), "20min.ch/fr/");
        assert_eq!(display_url("https://a.b/x?q=1"), "a.b/x?q=1");
        assert_eq!(display_url("file:///tmp/a.html"), "file:///tmp/a.html");
    }

    #[test]
    fn history_records() {
        let google = "https://www.google.com/search?q={q}";
        assert!(super::records("https://example.com/", google));
        for url in ["plume://newtab", "http://plume.newtab/", "https://duckduckgo.com/?q=x", "file:///tmp/a.html"] {
            assert!(!super::records(url, google), "{url}");
        }
    }
}
