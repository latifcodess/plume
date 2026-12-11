mod adblock;
mod guard;
mod history;
mod settings;

use std::{
    borrow::Cow,
    fmt::Write as _,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use adblock::Blocker;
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

const BAR_H: f64 = 40.0;
/// Pages locales. Sous Windows, wry les sert en http://plume.<nom>/ (réécriture de with_url) :
/// local_page() reconnaît les deux formes.
const NEWTAB: &str = "plume://newtab";
const SETTINGS: &str = "plume://settings";
/// Délai par défaut avant déchargement d'un onglet inactif (minutes).
const UNLOAD_AFTER_MIN: u64 = 5;
/// Intervalle de vérification des onglets à décharger.
const UNLOAD_CHECK: Duration = Duration::from_secs(30);
/// Délai d'écriture groupée de l'historique après une visite.
const HISTORY_FLUSH: Duration = Duration::from_secs(30);
/// Suggestions sous la barre, dont au plus MAX_TAB_SUGGESTIONS onglets ouverts.
const MAX_SUGGESTIONS: usize = 8;
const MAX_TAB_SUGGESTIONS: usize = 3;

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
    url: String,
    title: String,
    /// Le titre a changé depuis le début du chargement (sinon c'est celui de la page précédente).
    fresh_title: bool,
    loading: bool,
    /// Dernier instant où l'onglet était l'onglet actif.
    last_active: Instant,
}

impl Tab {
    fn new(id: u32, (view, guard): (WebView, Rc<Guard>), url: &str) -> Self {
        Tab {
            id,
            view: Some(view),
            guard,
            url: url.into(),
            title: String::new(),
            fresh_title: false,
            loading: true,
            last_active: Instant::now(),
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

/// Fond de fenêtre, identique à `--bg` dans bar.html : pas de flash blanc.
fn bg_color(theme: Theme) -> (u8, u8, u8, u8) {
    match theme {
        Theme::Dark => (30, 30, 32, 255),
        _ => (240, 240, 242, 255),
    }
}

/// Moteurs de recherche : nom dans le fichier de config → préfixe de requête.
/// Le premier est celui par défaut.
/// (nom dans config.txt, nom affiché, préfixe de requête).
const ENGINES: &[(&str, &str, &str)] = &[
    ("google", "Google", "https://www.google.com/search?q="),
    ("duckduckgo", "DuckDuckGo", "https://duckduckgo.com/?q="),
    ("brave", "Brave Search", "https://search.brave.com/search?q="),
    ("startpage", "Startpage", "https://www.startpage.com/sp/search?query="),
    ("ecosia", "Ecosia", "https://www.ecosia.org/search?q="),
];

/// Nom affiché du moteur dont `search` est le préfixe de requête.
fn engine_label(search: &str) -> &'static str {
    ENGINES.iter().find(|e| e.2 == search).map_or("le moteur de recherche", |e| e.1)
}

/// Page de résultats d'un des moteurs connus : jamais enregistrée dans l'historique.
fn is_search_url(url: &str) -> bool {
    ENGINES.iter().any(|e| url.starts_with(e.2))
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

/// Valeurs des lignes `<key> = <valeur>` de config.txt, dans l'ordre du fichier.
fn config_values<'a>(config: &'a str, key: &'a str) -> impl Iterator<Item = &'a str> {
    config
        .lines()
        .filter_map(|l| l.split_once('='))
        .filter(move |(k, _)| k.trim() == key)
        .map(|(_, v)| v.trim())
}

/// Lit une ligne `search = <moteur>` (la dernière valide l'emporte) ;
/// Google si la ligne manque. Un moteur inconnu est signalé puis ignoré.
fn search_engine(config: &str) -> &'static str {
    let mut engine = ENGINES[0].2;
    for value in config_values(config, "search") {
        let value = value.to_ascii_lowercase();
        match ENGINES.iter().find(|e| e.0 == value) {
            Some(e) => engine = e.2,
            None => {
                let known: Vec<_> = ENGINES.iter().map(|e| e.0).collect();
                eprintln!(
                    "plume: moteur de recherche inconnu « {value} » dans config.txt, ignoré (valeurs possibles : {})",
                    known.join(", ")
                );
            }
        }
    }
    engine
}

/// Lit `<key> = on|off` (la dernière valide l'emporte) ; « on » par défaut.
fn switch(config: &str, key: &str) -> bool {
    let mut on = true;
    for value in config_values(config, key) {
        match value.to_ascii_lowercase().as_str() {
            "on" => on = true,
            "off" => on = false,
            _ => eprintln!("plume: valeur « {value} » invalide pour {key} dans config.txt, ignorée (on ou off)"),
        }
    }
    on
}

fn adblock_enabled(config: &str) -> bool {
    switch(config, "adblock")
}

/// `history = off` : rien n'est enregistré (l'historique existant reste proposé).
fn history_enabled(config: &str) -> bool {
    switch(config, "history")
}

/// Lit `unload_after = <minutes>` (la dernière valide l'emporte) ; 5 par défaut,
/// 0 désactive le déchargement (`None`). Une valeur invalide est signalée puis ignorée.
fn unload_after(config: &str) -> Option<Duration> {
    let mut minutes = UNLOAD_AFTER_MIN;
    for value in config_values(config, "unload_after") {
        match value.parse::<u64>() {
            Ok(m) => minutes = m,
            Err(_) => eprintln!(
                "plume: valeur « {value} » invalide pour unload_after dans config.txt, ignorée (nombre de minutes attendu, 0 = désactivé)"
            ),
        }
    }
    (minutes > 0).then(|| Duration::from_secs(minutes.saturating_mul(60)))
}

/// Page locale (« newtab » ou « settings ») affichée par cette URL.
pub(crate) fn local_page(url: &str) -> Option<&'static str> {
    let rest = url
        .strip_prefix("plume://")
        .or_else(|| url.strip_prefix("http://plume."))
        .or_else(|| url.strip_prefix("https://plume."))?;
    ["newtab", "settings"].into_iter().find(|p| rest.trim_end_matches('/') == *p)
}

pub(crate) fn is_newtab(url: &str) -> bool {
    local_page(url) == Some("newtab")
}

fn bar_rect(w: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(0.0, 0.0).into(),
        size: LogicalSize::new(w, BAR_H).into(),
    }
}

/// Barre agrandie de `list` px pour la liste de suggestions (sans dépasser la fenêtre).
fn bar_bounds(w: f64, h: f64, list: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(0.0, 0.0).into(),
        size: LogicalSize::new(w, (BAR_H + list).min(h.max(BAR_H))).into(),
    }
}

fn content_rect(w: f64, h: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(0.0, BAR_H).into(),
        size: LogicalSize::new(w, (h - BAR_H).max(0.0)).into(),
    }
}

fn logical_size(window: &Window) -> (f64, f64) {
    let s = window.inner_size().to_logical::<f64>(window.scale_factor());
    (s.width, s.height)
}

/// Pages enregistrées dans l'historique : http(s), hors nouvel onglet et pages de résultats.
fn records(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://")) && local_page(url).is_none() && !is_search_url(url)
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
        format!("{search}{}", urlencoding::encode(s))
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
        Some(("tab", i)) => Msg::Switch(i.parse().ok()?),
        Some(("close", i)) => Msg::CloseAt(i.parse().ok()?),
        Some(("q", text)) => Msg::Query(text.into()),
        Some(("list", h)) => Msg::Overlay(h.parse::<f64>().ok().filter(|h| h.is_finite())?.max(0.0)),
        _ if body == "new" => Msg::NewTab,
        _ if body == "close" => Msg::CloseTab,
        _ if body == "drag" => Msg::Drag,
        _ if body == "zoom" => Msg::Zoom,
        _ => return None,
    })
}

/// Menu natif : ses raccourcis marchent quel que soit le webview qui a le focus,
/// et les items Édition prédéfinis font marcher copier/coller dans les pages.
/// Libellés de l'item du bloqueur selon l'état du site.
const ADBLOCK_OFF: &str = "Désactiver le bloqueur sur ce site";
const ADBLOCK_ON: &str = "Réactiver le bloqueur sur ce site";

fn build_menu() -> (Menu, MenuItem) {
    let item = |id: &str, text: &str, accel: &str| MenuItem::with_id(id, text, true, accel.parse().ok());
    let file = Submenu::with_items(
        "Fichier",
        true,
        &[
            &item("new", "Nouvel onglet", "CmdOrCtrl+T"),
            &item("close", "Fermer l'onglet", "CmdOrCtrl+W"),
            &PredefinedMenuItem::separator(),
            &item("url", "Ouvrir la barre d'adresse", "CmdOrCtrl+L"),
        ],
    )
    .expect("menu Fichier");
    let adblock = item("adblock", ADBLOCK_OFF, "CmdOrCtrl+Shift+B");
    file.append_items(&[&PredefinedMenuItem::separator(), &adblock]).expect("menu Fichier");
    #[cfg(not(target_os = "macos"))]
    file.append_items(&[
        &PredefinedMenuItem::separator(),
        &item("settings", "Réglages…", "CmdOrCtrl+Comma"),
        &PredefinedMenuItem::separator(),
        &PredefinedMenuItem::quit(Some("Quitter")),
    ])
    .expect("menu Fichier");
    let edit = Submenu::with_items(
        "Édition",
        true,
        &[
            &PredefinedMenuItem::undo(Some("Annuler")),
            &PredefinedMenuItem::redo(Some("Rétablir")),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::cut(Some("Couper")),
            &PredefinedMenuItem::copy(Some("Copier")),
            &PredefinedMenuItem::paste(Some("Coller")),
            &PredefinedMenuItem::select_all(Some("Tout sélectionner")),
        ],
    )
    .expect("menu Édition");
    let tabs = Submenu::new("Onglets", true);
    for n in 1..=9 {
        let _ = tabs.append(&item(&format!("tab:{}", n - 1), &format!("Onglet {n}"), &format!("CmdOrCtrl+{n}")));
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
                &PredefinedMenuItem::separator(),
                &item("settings", "Réglages…", "CmdOrCtrl+Comma"),
                &PredefinedMenuItem::separator(),
                &PredefinedMenuItem::quit(Some("Quitter Plume")),
            ],
        )
        .expect("menu Plume");
        let _ = menu.append(&app);
    }
    let _ = menu.append_items(&[&file, &edit, &tabs]);
    (menu, adblock)
}

/// Met l'item du bloqueur en phase avec le site de l'onglet actif.
fn sync_adblock_item(item: &MenuItem, blocker: &Blocker, url: &str) {
    item.set_enabled(blocker.active() && adblock::host(url).is_some());
    item.set_text(if blocker.excepted(url) { ADBLOCK_ON } else { ADBLOCK_OFF });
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

fn open_tab(
    window: &Window,
    proxy: &Proxy,
    blocker: &Rc<Blocker>,
    id: u32,
    url: &str,
) -> wry::Result<(WebView, Rc<Guard>)> {
    let (w, h) = logical_size(window);
    let (p, pt, ps, pn) = (proxy.clone(), proxy.clone(), proxy.clone(), proxy.clone());
    let hook = blocker.hook();
    let nav_hook = hook.clone();
    let guard = Rc::new(Guard::default());
    if guard::is_internal(url) {
        guard.trust(Trust::Url(url.to_owned()));
    }
    let (nav_guard, load_guard) = (guard.clone(), guard.clone());
    let view = WebViewBuilder::new()
        .with_custom_protocol("plume".into(), |_, req| {
            let (status, body) = match local_page(&req.uri().to_string()) {
                Some("newtab") => (200, include_str!("newtab.html")),
                Some("settings") => (200, include_str!("settings.html")),
                _ => (404, ""),
            };
            Response::builder()
                .status(status)
                .header(CONTENT_TYPE, "text/html; charset=utf-8")
                // Jamais intégrée dans un cadre (ni par un site, ni par une autre page).
                .header("X-Frame-Options", "DENY")
                .header("Content-Security-Policy", "frame-ancestors 'none'")
                .body(Cow::Borrowed(body.as_bytes()))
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
        .with_bounds(content_rect(w, h))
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
        .build_as_child(window)?;
    hook.bind(&view);
    Ok((view, guard))
}

fn hide(tab: &Tab) {
    if let Some(view) = &tab.view {
        let _ = view.set_visible(false);
    }
}

/// Affiche un onglet, en recréant son webview s'il était déchargé.
fn show(tab: &mut Tab, window: &Window, proxy: &Proxy, blocker: &Rc<Blocker>) {
    if wake(tab, window, proxy, blocker)
        && let Some(view) = &tab.view
    {
        let _ = view.set_visible(true);
    }
}

/// Recrée le webview d'un onglet déchargé (il apparaît visible). `false` si la création échoue.
fn wake(tab: &mut Tab, window: &Window, proxy: &Proxy, blocker: &Rc<Blocker>) -> bool {
    if tab.view.is_none() {
        match open_tab(window, proxy, blocker, tab.id, &tab.url) {
            Ok((view, guard)) => {
                tab.view = Some(view);
                tab.guard = guard;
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
type Suggestion = (&'static str, String, String, String);

/// Suggestions pour le texte tapé : aller à l'adresse ou rechercher, puis les onglets
/// ouverts qui correspondent, puis l'historique classé par pertinence.
fn suggestions(text: &str, search: &str, tabs: &[Tab], active: usize, history: &History, now: u64) -> Vec<Suggestion> {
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
    let query = format!("{search}{}", urlencoding::encode(text));
    out.push(("search", text.into(), engine_label(search).into(), query));

    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    let mut open: Vec<&str> = Vec::new();
    for (i, t) in tabs.iter().enumerate() {
        if open.len() == MAX_TAB_SUGGESTIONS {
            break;
        }
        let hay = format!("{}\n{}", t.title.to_lowercase(), t.url.to_lowercase());
        if i != active && local_page(&t.url).is_none() && words.iter().all(|w| hay.contains(w.as_str())) {
            open.push(&t.url);
            out.push(("tab", display_url(&t.url), t.title.clone(), i.to_string()));
        }
    }

    let room = MAX_SUGGESTIONS.saturating_sub(out.len());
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

fn render(bar: &WebView, tabs: &[Tab], active: usize, blocker: &Blocker) {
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
    let excepted = join(&|t| (blocker.active() && blocker.excepted(&t.url)).to_string());
    // Onglet actif vide : les suggestions s'affichent dans la page, sinon en îlot flottant.
    let blank = tabs.get(active).is_some_and(|t| is_newtab(&t.url));
    let _ = bar.evaluate_script(&format!(
        "render([{urls}], {active}, [{titles}], [{loading}], [{unloaded}], [{excepted}], {blank})"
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
}

impl Win {
    fn id(&self) -> WindowId {
        self.window.id()
    }

    fn render(&self, blocker: &Blocker) {
        render(&self.bar, &self.tabs, self.active, blocker);
    }

    /// Barre et pages recalées sur la taille de la fenêtre.
    fn relayout(&self) {
        let (w, h) = logical_size(&self.window);
        let _ = self.bar.set_bounds(bar_bounds(w, h, self.overlay));
        for view in self.tabs.iter().filter_map(|t| t.view.as_ref()) {
            let _ = view.set_bounds(content_rect(w, h));
        }
    }

    /// Ouvre `url` dans un nouvel onglet, qui devient l'onglet actif.
    fn open(&mut self, app: &Shared, id: u32, url: &str) -> bool {
        match open_tab(&self.window, &app.proxy, &app.blocker, id, url) {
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
        if i < self.tabs.len() && i != self.active && wake(&mut self.tabs[i], &self.window, &app.proxy, &app.blocker) {
            hide(&self.tabs[self.active]);
            self.active = i;
            self.tabs[i].last_active = Instant::now();
            show(&mut self.tabs[i], &self.window, &app.proxy, &app.blocker);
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
            show(&mut self.tabs[self.active], &self.window, &app.proxy, &app.blocker);
        }
    }
}

/// Ce dont les fenêtres ont besoin pour créer des onglets.
struct Shared {
    proxy: Proxy,
    blocker: Rc<Blocker>,
}

/// Crée une fenêtre avec sa barre et un premier onglet sur `url`.
fn create_window(target: &EventLoopWindowTarget<Ev>, app: &Shared, menu: &Menu, id: u32, url: &str) -> wry::Result<Win> {
    let builder = WindowBuilder::new()
        .with_title("Plume")
        .with_inner_size(tao::dpi::LogicalSize::new(1200.0, 800.0))
        .with_visible(false);
    // Barre de titre transparente : les feux tricolores se posent dans la barre Plume,
    // centrés verticalement dans ses 40 px (bar.html réserve la place à gauche).
    #[cfg(target_os = "macos")]
    let builder = builder
        .with_titlebar_transparent(true)
        .with_fullsize_content_view(true)
        .with_title_hidden(true)
        .with_traffic_light_inset(tao::dpi::LogicalPosition::new(14.0, 18.0));
    let window = builder.build(target).expect("fenêtre");
    window.set_background_color(Some(bg_color(window.theme())));

    let (w, _) = logical_size(&window);
    let (p, wid) = (app.proxy.clone(), window.id());
    let bar = WebViewBuilder::new()
        .with_html(include_str!("bar.html"))
        .with_bounds(bar_rect(w))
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
        })
        .build_as_child(&window)?;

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

    let first = open_tab(&window, &app.proxy, &app.blocker, id, url)?;
    let win = Win { window, bar, tabs: vec![Tab::new(id, first, url)], active: 0, overlay: 0.0, fullscreen: false };
    win.window.set_visible(true);
    Ok(win)
}

/// État de Plume : fenêtres, réglages, historique.
struct App {
    shared: Shared,
    wins: Vec<Win>,
    /// Fenêtre au premier plan : cible du menu et des raccourcis.
    focused: Option<WindowId>,
    next_id: u32,
    search: &'static str,
    unload: Option<Duration>,
    adblock_on: bool,
    record: bool,
    config_path: Option<PathBuf>,
    history: History,
    /// Menu natif : gardé en vie (macOS : menu de l'application ; ailleurs, installé sur chaque
    /// fenêtre créée).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    menu: Menu,
    adblock_item: MenuItem,
    next_check: Instant,
    flush_at: Option<Instant>,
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

    fn render_all(&self) {
        for w in &self.wins {
            w.render(&self.shared.blocker);
        }
    }

    /// Item « bloqueur sur ce site » du menu, d'après l'onglet actif de la fenêtre au premier plan.
    fn sync_menu(&self) {
        if let Some(w) = self.target(None).map(|i| &self.wins[i]) {
            sync_adblock_item(&self.adblock_item, &self.shared.blocker, &w.tabs[w.active].url);
        }
    }

    /// Déchargement : drop des webviews inactifs, on ne garde que l'URL et le titre.
    fn unload_idle(&mut self, now: Instant) {
        let Some(after) = self.unload else { return };
        if now < self.next_check {
            return;
        }
        self.next_check = now + UNLOAD_CHECK;
        for w in &mut self.wins {
            let idle = w.tabs.iter().map(|t| (t.view.is_some(), t.last_active));
            let unloaded = tabs_to_unload(idle, w.active, now, after);
            for &i in &unloaded {
                w.tabs[i].view = None;
                w.tabs[i].loading = false;
            }
            if !unloaded.is_empty() {
                w.render(&self.shared.blocker);
            }
        }
    }

    fn settings_state(&self) -> settings::State<'_> {
        settings::State {
            search: self.search,
            adblock: self.adblock_on,
            history: self.record,
            entries: self.history.len(),
            unload_min: self.unload.map_or(0, |d| d.as_secs() / 60),
            allowed: self.shared.blocker.allowed(),
        }
    }

    fn send_settings(&self) {
        let state = self.settings_state();
        for w in &self.wins {
            send_settings(&w.tabs, &state);
        }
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
        let on_off = |on: bool| if on { "on" } else { "off" };
        let path = self.config_path.as_deref();
        let blocker = &self.shared.blocker;
        match setting {
            Setting::Get => {}
            Setting::Search(name) => {
                if let Some(e) = ENGINES.iter().find(|e| e.0 == name) {
                    self.search = e.2; // prochaine recherche
                    settings::save_config(path, "search", e.0);
                }
            }
            Setting::Adblock(on) => {
                self.adblock_on = on;
                blocker.set_enabled(on);
                start_blocker(blocker, &self.shared.proxy); // première activation
                // Listes mises ou retirées tout de suite ; effet au prochain chargement.
                for t in self.wins.iter().flat_map(|w| &w.tabs) {
                    if let Some(view) = &t.view {
                        blocker.apply(view, &t.url);
                    }
                }
                settings::save_config(path, "adblock", on_off(on));
            }
            Setting::History(on) => {
                self.record = on;
                settings::save_config(path, "history", on_off(on));
            }
            Setting::UnloadAfter(min) => {
                self.unload = (min > 0).then(|| Duration::from_secs(min * 60)); // prochaine vérification
                settings::save_config(path, "unload_after", &min.to_string());
            }
            Setting::Unallow(domain) => blocker.unallow(&domain), // prochain chargement
            Setting::ClearHistory => self.history.clear(),
        }
        self.send_settings();
    }

    /// Traite un message ; `target` = fenêtre visée (barre émettrice ou premier plan).
    fn handle(&mut self, win: Option<WindowId>, msg: Msg) {
        let Some(t) = self.target(win) else { return };
        let blocker = self.shared.blocker.clone();
        match msg {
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
                let rows = suggestions(&text, self.search, &w.tabs, w.active, &self.history, now);
                let completion = inline_completion(&text, &w.tabs, &self.history, now);
                let _ = w.bar.evaluate_script(&suggest_js(&text, &rows, completion.as_deref()));
                return;
            }
            Msg::Overlay(list) => {
                let w = &mut self.wins[t];
                w.overlay = list;
                let (width, h) = logical_size(&w.window);
                let _ = w.bar.set_bounds(bar_bounds(width, h, list));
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
                for t in self.wins.iter().flat_map(|w| &w.tabs) {
                    if let Some(view) = &t.view {
                        blocker.apply(view, &t.url);
                    }
                }
            }
            Msg::ToggleAdblock => {
                let w = &self.wins[t];
                let tab = &w.tabs[w.active];
                if blocker.active()
                    && blocker.toggle(&tab.url).is_some()
                    && let Some(view) = &tab.view
                {
                    blocker.apply(view, &tab.url);
                    let _ = view.reload();
                }
            }
            Msg::Navigate(input) => {
                let url = normalize(&input, self.search);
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
                let id = self.new_id();
                self.wins[t].open(&self.shared, id, NEWTAB);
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
            Msg::Settings(setting) => self.apply_setting(setting),
            Msg::Started(id, url) => {
                if let Some((w, i)) = self.find_tab(id) {
                    let tab = &mut self.wins[w].tabs[i];
                    tab.url = url;
                    tab.loading = true;
                    tab.fresh_title = false;
                }
            }
            Msg::Loaded(id, url) => {
                if let Some((w, i)) = self.find_tab(id) {
                    let tab = &mut self.wins[w].tabs[i];
                    tab.url = url;
                    tab.loading = false;
                    if self.record && records(&tab.url) {
                        let title = if tab.fresh_title { tab.title.as_str() } else { "" };
                        self.history.visit(&tab.url, title, history::now());
                    }
                }
            }
            Msg::Title(id, title) => {
                if let Some((w, i)) = self.find_tab(id) {
                    let tab = &mut self.wins[w].tabs[i];
                    tab.title = title;
                    tab.fresh_title = true;
                    if self.record {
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

fn main() -> wry::Result<()> {
    let config_dir = config_dir();
    let config = config_dir
        .as_ref()
        .and_then(|d| std::fs::read_to_string(d.join("config.txt")).ok())
        .unwrap_or_default();
    let allowlist = adblock::Allowlist::load(config_dir.as_ref().map(|d| d.join("allowlist.txt")));
    let adblock_on = adblock_enabled(&config);
    let event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    let shared = Shared { proxy: event_loop.create_proxy(), blocker: Blocker::new(adblock_on, allowlist) };

    let (menu, adblock_item) = build_menu();
    let p = shared.proxy.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        let msgs = match e.id.as_ref() {
            "new" => vec![Msg::NewTab, Msg::Edit(true)],
            "url" => vec![Msg::Edit(false)],
            "adblock" => vec![Msg::ToggleAdblock],
            "settings" => vec![Msg::OpenSettings],
            id => parse_ipc(id).into_iter().collect(),
        };
        for m in msgs {
            let _ = p.send_event(Ev(None, m));
        }
    })));

    start_blocker(&shared.blocker, &shared.proxy);
    let first = create_window(&event_loop, &shared, &menu, 0, NEWTAB)?;
    let mut app = App {
        focused: Some(first.id()),
        wins: vec![first],
        shared,
        next_id: 0,
        search: search_engine(&config),
        unload: unload_after(&config),
        adblock_on,
        record: history_enabled(&config),
        config_path: config_dir.as_ref().map(|d| d.join("config.txt")),
        history: History::load(data_dir().map(|d| d.join("history.txt"))),
        menu,
        adblock_item,
        next_check: Instant::now() + UNLOAD_CHECK,
        flush_at: None,
    };

    event_loop.run(move |event, _target, control_flow| {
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
        let deadline = [app.unload.map(|_| app.next_check), app.flush_at].into_iter().flatten().min();
        *control_flow = deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil);
        match event {
            // macOS : le menu s'installe une fois NSApp lancé (comme l'exemple tao de muda).
            Event::NewEvents(StartCause::Init) => {
                #[cfg(target_os = "macos")]
                app.menu.init_for_nsapp();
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
            }
            Event::WindowEvent { window_id, event: WindowEvent::Resized(_), .. } => {
                if let Some(w) = app.wins.iter_mut().find(|w| w.id() == window_id) {
                    w.relayout();
                    // Plein écran : les feux tricolores disparaissent, la barre récupère leur place.
                    let fs = w.window.fullscreen().is_some();
                    if fs != w.fullscreen {
                        w.fullscreen = fs;
                        let _ = w.bar.evaluate_script(&format!("document.body.classList.toggle('fs', {fs})"));
                    }
                }
            }
            Event::WindowEvent { window_id, event: WindowEvent::ThemeChanged(theme), .. } => {
                if let Some(w) = app.wins.iter().find(|w| w.id() == window_id) {
                    w.window.set_background_color(Some(bg_color(theme)));
                }
            }
            Event::UserEvent(Ev(win, msg)) => app.handle(win, msg),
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
            assert!(!super::records(u), "{u}");
        }
        assert_eq!(super::local_page("https://example.com/plume://settings"), None);
    }

    #[test]
    fn search_config() {
        use super::search_engine;
        assert_eq!(search_engine(""), "https://www.google.com/search?q=");
        assert_eq!(search_engine("search = ecosia"), "https://www.ecosia.org/search?q=");
        assert_eq!(search_engine("# commentaire\n  search=Brave  \n"), "https://search.brave.com/search?q=");
        assert_eq!(search_engine("search = bing"), "https://www.google.com/search?q=");
        assert_eq!(search_engine("search = startpage\nsearch = duckduckgo"), "https://duckduckgo.com/?q=");
    }

    #[test]
    fn search_query_is_encoded() {
        let q = super::normalize("c'est 100% & ça?", "https://duckduckgo.com/?q=");
        assert_eq!(q, "https://duckduckgo.com/?q=c%27est%20100%25%20%26%20%C3%A7a%3F");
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
    fn unload_config() {
        use super::unload_after;
        use std::time::Duration;
        assert_eq!(unload_after(""), Some(Duration::from_secs(300)));
        assert_eq!(unload_after("unload_after = 12"), Some(Duration::from_secs(720)));
        assert_eq!(unload_after("unload_after=0"), None);
        assert_eq!(unload_after("unload_after = bientôt"), Some(Duration::from_secs(300)));
        assert_eq!(unload_after("search = ecosia\nunload_after = 1\nunload_after = -3"), Some(Duration::from_secs(60)));
    }

    #[test]
    fn suggestion_order() {
        use super::{History, Tab, suggest_js, suggestions};
        let tab = |url: &str, title: &str| Tab {
            id: 0,
            view: None,
            guard: Default::default(),
            url: url.into(),
            title: title.into(),
            fresh_title: true,
            loading: false,
            last_active: std::time::Instant::now(),
        };
        let tabs = [tab("https://www.lemonde.fr/", "Le Monde"), tab("https://news.example/", "Monde"), tab("plume://newtab", "")];
        let mut h = History::parse("", None);
        let now = 100_000_000;
        h.visit("https://www.lemonde.fr/", "Le Monde", now);
        h.visit("https://www.lemonde.fr/international/", "International", now);
        for i in 0..20 {
            h.visit(&format!("https://monde{i}.example/"), "", now);
        }
        let google = "https://www.google.com/search?q=";

        // Recherche : en premier, puis l'onglet ouvert (pas l'actif), puis l'historique sans doublon.
        let rows = suggestions("monde", google, &tabs, 1, &h, now);
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[0].0, "search");
        assert_eq!((rows[0].1.as_str(), rows[0].2.as_str()), ("monde", "Google"));
        assert_eq!(rows[0].3, "https://www.google.com/search?q=monde");
        assert_eq!((rows[1].0, rows[1].1.as_str(), rows[1].2.as_str(), rows[1].3.as_str()), ("tab", "lemonde.fr", "Le Monde", "0"));
        assert!(rows[2..].iter().all(|r| r.0 == "hist" && r.3 != "https://www.lemonde.fr/"));

        // Adresse : « Aller à » en premier, la recherche reste proposée.
        let rows = suggestions(" lemonde.fr ", google, &tabs, 0, &h, now);
        assert_eq!((rows[0].0, rows[0].1.as_str(), rows[0].3.as_str()), ("go", "lemonde.fr", "https://lemonde.fr"));
        assert_eq!((rows[1].0, rows[1].3.as_str()), ("search", "https://www.google.com/search?q=lemonde.fr"));
        assert!(suggestions("  ", google, &tabs, 0, &h, now).is_empty());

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
    fn history_config() {
        assert!(super::history_enabled(""));
        assert!(!super::history_enabled("history = off"));
        assert!(super::records("https://example.com/"));
        for url in ["plume://newtab", "http://plume.newtab/", "https://duckduckgo.com/?q=x", "file:///tmp/a.html"] {
            assert!(!super::records(url), "{url}");
        }
    }

    #[test]
    fn adblock_config() {
        use super::adblock_enabled;
        assert!(adblock_enabled(""));
        assert!(!adblock_enabled("adblock = off"));
        assert!(adblock_enabled("adblock = OFF\nadblock = on"));
        assert!(!adblock_enabled("adblock = off\nadblock = peut-être"));
    }
}
