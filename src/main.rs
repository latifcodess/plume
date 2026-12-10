mod adblock;

use std::{
    borrow::Cow,
    fmt::Write as _,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use adblock::Blocker;

use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
#[cfg(target_os = "macos")]
use tao::platform::macos::WindowBuilderExtMacOS;
use tao::{
    event::{Event, StartCause, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Theme, Window, WindowBuilder},
};
use wry::{
    dpi::{LogicalPosition, LogicalSize},
    http::{header::CONTENT_TYPE, Response},
    PageLoadEvent, Rect, WebView, WebViewBuilder,
};

const BAR_H: f64 = 40.0;
/// Page de nouvel onglet locale. Sous Windows, wry la sert en http://plume.newtab/
/// (réécriture de with_url) : is_newtab() reconnaît les deux formes.
const NEWTAB: &str = "plume://newtab";
/// Délai par défaut avant déchargement d'un onglet inactif (minutes).
const UNLOAD_AFTER_MIN: u64 = 5;
/// Intervalle de vérification des onglets à décharger.
const UNLOAD_CHECK: Duration = Duration::from_secs(30);

enum Msg {
    Navigate(String),
    NewTab,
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
}

struct Tab {
    id: u32,
    /// `None` = onglet déchargé : seuls l'URL et le titre sont gardés.
    view: Option<WebView>,
    url: String,
    title: String,
    loading: bool,
    /// Dernier instant où l'onglet était l'onglet actif.
    last_active: Instant,
}

impl Tab {
    fn new(id: u32, view: WebView, url: &str) -> Self {
        Tab {
            id,
            view: Some(view),
            url: url.into(),
            title: String::new(),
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
const ENGINES: &[(&str, &str)] = &[
    ("google", "https://www.google.com/search?q="),
    ("duckduckgo", "https://duckduckgo.com/?q="),
    ("brave", "https://search.brave.com/search?q="),
    ("startpage", "https://www.startpage.com/sp/search?query="),
    ("ecosia", "https://www.ecosia.org/search?q="),
];

/// Dossier Plume dans `base` : « Plume », ou « plume » sous Linux.
fn plume_dir(base: Option<PathBuf>) -> Option<PathBuf> {
    Some(base?.join(if cfg!(target_os = "linux") { "plume" } else { "Plume" }))
}

/// ~/Library/Application Support/Plume, %APPDATA%\Plume ou ~/.config/plume.
fn config_dir() -> Option<PathBuf> {
    plume_dir(dirs::config_dir())
}

/// Données de Plume (cache du bloqueur) : ~/Library/Application Support/Plume sur macOS.
#[cfg(target_os = "macos")]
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
    let mut engine = ENGINES[0].1;
    for value in config_values(config, "search") {
        let value = value.to_ascii_lowercase();
        match ENGINES.iter().find(|(name, _)| *name == value) {
            Some((_, url)) => engine = url,
            None => {
                let known: Vec<_> = ENGINES.iter().map(|(name, _)| *name).collect();
                eprintln!(
                    "plume: moteur de recherche inconnu « {value} » dans config.txt, ignoré (valeurs possibles : {})",
                    known.join(", ")
                );
            }
        }
    }
    engine
}

/// Lit `adblock = on|off` (la dernière valide l'emporte) ; « on » par défaut.
fn adblock_enabled(config: &str) -> bool {
    let mut on = true;
    for value in config_values(config, "adblock") {
        match value.to_ascii_lowercase().as_str() {
            "on" => on = true,
            "off" => on = false,
            _ => eprintln!("plume: valeur « {value} » invalide pour adblock dans config.txt, ignorée (on ou off)"),
        }
    }
    on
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

pub(crate) fn is_newtab(url: &str) -> bool {
    let rest = url
        .strip_prefix("plume://")
        .or_else(|| url.strip_prefix("http://plume."))
        .or_else(|| url.strip_prefix("https://plume."));
    rest.is_some_and(|r| r.trim_end_matches('/') == "newtab")
}

fn bar_rect(w: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(0.0, 0.0).into(),
        size: LogicalSize::new(w, BAR_H).into(),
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

fn normalize(input: &str, search: &str) -> String {
    let s = input.trim();
    if s.contains("://") {
        s.into()
    } else if s.contains('.') && !s.contains(' ') {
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
    file.append_items(&[&PredefinedMenuItem::separator(), &PredefinedMenuItem::quit(Some("Quitter"))])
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

fn open_tab(
    window: &Window,
    proxy: &EventLoopProxy<Msg>,
    blocker: &Rc<Blocker>,
    id: u32,
    url: &str,
) -> wry::Result<WebView> {
    let (w, h) = logical_size(window);
    let (p, pt) = (proxy.clone(), proxy.clone());
    let hook = blocker.hook();
    let nav_hook = hook.clone();
    let view = WebViewBuilder::new()
        .with_custom_protocol("plume".into(), |_, req| {
            let (status, body) = match is_newtab(&req.uri().to_string()) {
                true => (200, include_str!("newtab.html")),
                false => (404, ""),
            };
            Response::builder()
                .status(status)
                .header(CONTENT_TYPE, "text/html; charset=utf-8")
                .body(Cow::Borrowed(body.as_bytes()))
                .expect("réponse plume://")
        })
        .with_url(url)
        .with_bounds(content_rect(w, h))
        // Builds de debug : pages inspectables depuis Safari (menu Développement › Plume).
        .with_devtools(cfg!(debug_assertions))
        .with_on_page_load_handler(move |ev, url| {
            let _ = p.send_event(match ev {
                PageLoadEvent::Started => {
                    // Synchrone, avant les sous-ressources : bloqueur mis ou retiré selon le site.
                    nav_hook.navigating(&url);
                    Msg::Started(id, url)
                }
                PageLoadEvent::Finished => Msg::Loaded(id, url),
            });
        })
        .with_document_title_changed_handler(move |title| {
            let _ = pt.send_event(Msg::Title(id, title));
        })
        .build_as_child(window)?;
    hook.bind(&view);
    Ok(view)
}

fn hide(tab: &Tab) {
    if let Some(view) = &tab.view {
        let _ = view.set_visible(false);
    }
}

/// Affiche un onglet, en recréant son webview s'il était déchargé.
fn show(tab: &mut Tab, window: &Window, proxy: &EventLoopProxy<Msg>, blocker: &Rc<Blocker>) {
    if wake(tab, window, proxy, blocker)
        && let Some(view) = &tab.view
    {
        let _ = view.set_visible(true);
    }
}

/// Recrée le webview d'un onglet déchargé (il apparaît visible). `false` si la création échoue.
fn wake(tab: &mut Tab, window: &Window, proxy: &EventLoopProxy<Msg>, blocker: &Rc<Blocker>) -> bool {
    if tab.view.is_none() {
        match open_tab(window, proxy, blocker, tab.id, &tab.url) {
            Ok(view) => {
                tab.view = Some(view);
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

fn render(bar: &WebView, tabs: &[Tab], active: usize, blocker: &Blocker) {
    let join = |f: &dyn Fn(&Tab) -> String| tabs.iter().map(f).collect::<Vec<_>>().join(",");
    // La barre n'affiche jamais plume://newtab : URL et titre vides → « Nouvel onglet ».
    let page = |t: &Tab, s: &str| js_str(if is_newtab(&t.url) { "" } else { s });
    let urls = join(&|t| page(t, &t.url));
    let titles = join(&|t| page(t, &t.title));
    let loading = join(&|t| t.loading.to_string());
    let unloaded = join(&|t| t.view.is_none().to_string());
    let excepted = join(&|t| (blocker.active() && blocker.excepted(&t.url)).to_string());
    let _ = bar.evaluate_script(&format!(
        "render([{urls}], {active}, [{titles}], [{loading}], [{unloaded}], [{excepted}])"
    ));
}

fn main() -> wry::Result<()> {
    let config_dir = config_dir();
    let config = config_dir
        .as_ref()
        .and_then(|d| std::fs::read_to_string(d.join("config.txt")).ok())
        .unwrap_or_default();
    let search = search_engine(&config);
    let unload = unload_after(&config);
    let allowlist = adblock::Allowlist::load(config_dir.map(|d| d.join("allowlist.txt")));
    let blocker = Blocker::new(adblock_enabled(&config), allowlist);
    let event_loop = EventLoopBuilder::<Msg>::with_user_event().build();
    let proxy = event_loop.create_proxy();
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
    let window = builder.build(&event_loop).expect("window");
    window.set_background_color(Some(bg_color(window.theme())));

    let (w, _) = logical_size(&window);
    let p = proxy.clone();
    let bar = WebViewBuilder::new()
        .with_html(include_str!("bar.html"))
        .with_bounds(bar_rect(w))
        .with_transparent(true) // laisse voir le fond de fenêtre avant le premier rendu
        .with_accept_first_mouse(true) // déplacer/cliquer même quand la fenêtre est inactive
        .with_ipc_handler(move |req| {
            if let Some(msg) = parse_ipc(req.body()) {
                let _ = p.send_event(msg);
            }
        })
        .build_as_child(&window)?;

    let (menu, adblock_item) = build_menu();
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
    let p = proxy.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        let msgs = match e.id.as_ref() {
            "new" => vec![Msg::NewTab, Msg::Edit(true)],
            "url" => vec![Msg::Edit(false)],
            "adblock" => vec![Msg::ToggleAdblock],
            id => parse_ipc(id).into_iter().collect(),
        };
        for m in msgs {
            let _ = p.send_event(m);
        }
    })));

    let p = proxy.clone();
    blocker.start(move || {
        let _ = p.send_event(Msg::AdblockReady);
    });

    let mut tabs = vec![Tab::new(0, open_tab(&window, &proxy, &blocker, 0, NEWTAB)?, NEWTAB)];
    let mut active = 0;
    let mut next_id = 1;
    let mut fullscreen = false;
    let mut next_check = Instant::now() + UNLOAD_CHECK;
    window.set_visible(true);

    event_loop.run(move |event, _, control_flow| {
        let now = Instant::now();
        // L'onglet actif est rafraîchi à chaque événement : au moment où on le quitte,
        // `last_active` vaut donc l'instant du changement.
        tabs[active].last_active = now;
        *control_flow = match unload {
            Some(after) => {
                // Déchargement : drop du webview, on ne garde que l'URL et le titre.
                if now >= next_check {
                    next_check = now + UNLOAD_CHECK;
                    let idle = tabs.iter().map(|t| (t.view.is_some(), t.last_active));
                    let unloaded = tabs_to_unload(idle, active, now, after);
                    for &i in &unloaded {
                        tabs[i].view = None;
                        tabs[i].loading = false;
                    }
                    if !unloaded.is_empty() {
                        render(&bar, &tabs, active, &blocker);
                    }
                }
                ControlFlow::WaitUntil(next_check)
            }
            None => ControlFlow::Wait,
        };
        match event {
            // macOS : le menu s'installe une fois NSApp lancé (comme l'exemple tao de muda).
            Event::NewEvents(StartCause::Init) => {
                #[cfg(target_os = "macos")]
                menu.init_for_nsapp();
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                *control_flow = ControlFlow::Exit
            }
            Event::WindowEvent { event: WindowEvent::Resized(_), .. } => {
                let (w, h) = logical_size(&window);
                let _ = bar.set_bounds(bar_rect(w));
                for view in tabs.iter().filter_map(|t| t.view.as_ref()) {
                    let _ = view.set_bounds(content_rect(w, h));
                }
                // Plein écran : les feux tricolores disparaissent, la barre récupère leur place.
                let fs = window.fullscreen().is_some();
                if fs != fullscreen {
                    fullscreen = fs;
                    let _ = bar.evaluate_script(&format!("document.body.classList.toggle('fs', {fs})"));
                }
            }
            Event::WindowEvent { event: WindowEvent::ThemeChanged(theme), .. } => {
                window.set_background_color(Some(bg_color(theme)));
            }
            Event::UserEvent(msg) => {
                match msg {
                    Msg::Drag => {
                        let _ = window.drag_window();
                        return;
                    }
                    Msg::Zoom => {
                        window.set_maximized(!window.is_maximized());
                        return;
                    }
                    Msg::AdblockReady => {
                        for t in &tabs {
                            if let Some(view) = &t.view {
                                blocker.apply(view, &t.url);
                            }
                        }
                    }
                    Msg::ToggleAdblock => {
                        let t = &tabs[active];
                        if blocker.active()
                            && blocker.toggle(&t.url).is_some()
                            && let Some(view) = &t.view
                        {
                            blocker.apply(view, &t.url);
                            let _ = view.reload();
                        }
                    }
                    Msg::Edit(clear) => {
                        let _ = bar.focus();
                        let _ = bar.evaluate_script(if clear { "edit('')" } else { "edit()" });
                        return;
                    }
                    Msg::Navigate(input) => {
                        let url = normalize(&input, search);
                        // load_url ne réécrit pas les protocoles personnalisés sous Windows.
                        #[cfg(target_os = "windows")]
                        let url = match url.strip_prefix("plume://") {
                            Some(rest) => format!("http://plume.{rest}"),
                            None => url,
                        };
                        if let Some(view) = &tabs[active].view {
                            let _ = view.load_url(&url);
                        }
                        tabs[active].url = url;
                    }
                    Msg::NewTab => {
                        if let Ok(view) = open_tab(&window, &proxy, &blocker, next_id, NEWTAB) {
                            hide(&tabs[active]);
                            tabs.push(Tab::new(next_id, view, NEWTAB));
                            active = tabs.len() - 1;
                            next_id += 1;
                        }
                    }
                    Msg::CloseTab if tabs.len() > 1 => {
                        tabs.remove(active); // drop = webview détruit, RAM libérée
                        active = active.min(tabs.len() - 1);
                        show(&mut tabs[active], &window, &proxy, &blocker);
                    }
                    Msg::CloseAt(i) if i < tabs.len() && tabs.len() > 1 => {
                        tabs.remove(i);
                        if i < active {
                            active -= 1; // même onglet actif, décalé d'un cran
                        } else if i == active {
                            active = active.min(tabs.len() - 1);
                            show(&mut tabs[active], &window, &proxy, &blocker);
                        }
                    }
                    Msg::Switch(i) if i < tabs.len() && i != active => {
                        // Un onglet déchargé est recréé ; si ça échoue, on reste où on est.
                        if wake(&mut tabs[i], &window, &proxy, &blocker) {
                            hide(&tabs[active]);
                            active = i;
                            tabs[active].last_active = now;
                            show(&mut tabs[active], &window, &proxy, &blocker);
                        }
                    }
                    Msg::Started(id, url) => {
                        if let Some(t) = tabs.iter_mut().find(|t| t.id == id) {
                            t.url = url;
                            t.loading = true;
                        }
                    }
                    Msg::Loaded(id, url) => {
                        if let Some(t) = tabs.iter_mut().find(|t| t.id == id) {
                            t.url = url;
                            t.loading = false;
                        }
                    }
                    Msg::Title(id, title) => {
                        if let Some(t) = tabs.iter_mut().find(|t| t.id == id) {
                            t.title = title;
                        }
                    }
                    _ => {}
                }
                render(&bar, &tabs, active, &blocker);
                sync_adblock_item(&adblock_item, &blocker, &tabs[active].url);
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
    fn adblock_config() {
        use super::adblock_enabled;
        assert!(adblock_enabled(""));
        assert!(!adblock_enabled("adblock = off"));
        assert!(adblock_enabled("adblock = OFF\nadblock = on"));
        assert!(!adblock_enabled("adblock = off\nadblock = peut-être"));
    }
}
