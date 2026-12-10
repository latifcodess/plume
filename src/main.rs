use std::{borrow::Cow, fmt::Write as _, path::PathBuf};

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
}

struct Tab {
    id: u32,
    view: WebView,
    url: String,
    title: String,
    loading: bool,
}

impl Tab {
    fn new(id: u32, view: WebView, url: &str) -> Self {
        Tab { id, view, url: url.into(), title: String::new(), loading: true }
    }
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

/// ~/Library/Application Support/Plume, %APPDATA%\Plume ou ~/.config/plume.
fn config_path() -> Option<PathBuf> {
    let dir = if cfg!(target_os = "linux") { "plume" } else { "Plume" };
    Some(dirs::config_dir()?.join(dir).join("config.txt"))
}

/// Lit une ligne `search = <moteur>` (la dernière valide l'emporte) ;
/// Google si la ligne manque. Un moteur inconnu est signalé puis ignoré.
fn search_engine(config: &str) -> &'static str {
    let mut engine = ENGINES[0].1;
    for (key, value) in config.lines().filter_map(|l| l.split_once('=')) {
        if key.trim() != "search" {
            continue;
        }
        let value = value.trim().to_ascii_lowercase();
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

fn is_newtab(url: &str) -> bool {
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
fn build_menu() -> Menu {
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
    menu
}

fn open_tab(window: &Window, proxy: &EventLoopProxy<Msg>, id: u32, url: &str) -> wry::Result<WebView> {
    let (w, h) = logical_size(window);
    let (p, pt) = (proxy.clone(), proxy.clone());
    WebViewBuilder::new()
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
        .with_on_page_load_handler(move |ev, url| {
            let _ = p.send_event(match ev {
                PageLoadEvent::Started => Msg::Started(id, url),
                PageLoadEvent::Finished => Msg::Loaded(id, url),
            });
        })
        .with_document_title_changed_handler(move |title| {
            let _ = pt.send_event(Msg::Title(id, title));
        })
        .build_as_child(window)
}

fn render(bar: &WebView, tabs: &[Tab], active: usize) {
    let join = |f: &dyn Fn(&Tab) -> String| tabs.iter().map(f).collect::<Vec<_>>().join(",");
    // La barre n'affiche jamais plume://newtab : URL et titre vides → « Nouvel onglet ».
    let page = |t: &Tab, s: &str| js_str(if is_newtab(&t.url) { "" } else { s });
    let urls = join(&|t| page(t, &t.url));
    let titles = join(&|t| page(t, &t.title));
    let loading = join(&|t| t.loading.to_string());
    let _ = bar.evaluate_script(&format!("render([{urls}], {active}, [{titles}], [{loading}])"));
}

fn main() -> wry::Result<()> {
    let search = config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map_or(ENGINES[0].1, |c| search_engine(&c));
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

    let menu = build_menu();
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
            id => parse_ipc(id).into_iter().collect(),
        };
        for m in msgs {
            let _ = p.send_event(m);
        }
    })));

    let mut tabs = vec![Tab::new(0, open_tab(&window, &proxy, 0, NEWTAB)?, NEWTAB)];
    let mut active = 0;
    let mut next_id = 1;
    let mut fullscreen = false;
    window.set_visible(true);

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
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
                for t in &tabs {
                    let _ = t.view.set_bounds(content_rect(w, h));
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
                        let _ = tabs[active].view.load_url(&url);
                        tabs[active].url = url;
                    }
                    Msg::NewTab => {
                        if let Ok(view) = open_tab(&window, &proxy, next_id, NEWTAB) {
                            let _ = tabs[active].view.set_visible(false);
                            tabs.push(Tab::new(next_id, view, NEWTAB));
                            active = tabs.len() - 1;
                            next_id += 1;
                        }
                    }
                    Msg::CloseTab if tabs.len() > 1 => {
                        tabs.remove(active); // drop = webview détruit, RAM libérée
                        active = active.min(tabs.len() - 1);
                        let _ = tabs[active].view.set_visible(true);
                    }
                    Msg::CloseAt(i) if i < tabs.len() && tabs.len() > 1 => {
                        tabs.remove(i);
                        if i < active {
                            active -= 1; // même onglet actif, décalé d'un cran
                        } else if i == active {
                            active = active.min(tabs.len() - 1);
                            let _ = tabs[active].view.set_visible(true);
                        }
                    }
                    Msg::Switch(i) if i < tabs.len() => {
                        let _ = tabs[active].view.set_visible(false);
                        active = i;
                        let _ = tabs[active].view.set_visible(true);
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
                render(&bar, &tabs, active);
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
}
