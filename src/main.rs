use tao::{
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Window, WindowBuilder},
};
use wry::{
    dpi::{LogicalPosition, LogicalSize},
    PageLoadEvent, Rect, WebView, WebViewBuilder,
};

const BAR_H: f64 = 40.0;
const HOME: &str = "https://duckduckgo.com";

enum Msg {
    Navigate(String),
    NewTab,
    CloseTab,
    Switch(usize),
    Loaded(u32, String),
}

struct Tab {
    id: u32,
    view: WebView,
    url: String,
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

fn normalize(input: &str) -> String {
    let s = input.trim();
    if s.contains("://") {
        s.into()
    } else if s.contains('.') && !s.contains(' ') {
        format!("https://{s}")
    } else {
        format!("https://duckduckgo.com/?q={}", s.replace(' ', "+"))
    }
}

fn open_tab(window: &Window, proxy: &EventLoopProxy<Msg>, id: u32, url: &str) -> wry::Result<WebView> {
    let (w, h) = logical_size(window);
    let p = proxy.clone();
    WebViewBuilder::new()
        .with_url(url)
        .with_bounds(content_rect(w, h))
        .with_on_page_load_handler(move |ev, url| {
            if let PageLoadEvent::Finished = ev {
                let _ = p.send_event(Msg::Loaded(id, url));
            }
        })
        .build_as_child(window)
}

fn render(bar: &WebView, tabs: &[Tab], active: usize) {
    let urls: Vec<String> = tabs.iter().map(|t| format!("{:?}", t.url)).collect();
    let _ = bar.evaluate_script(&format!("render([{}], {active})", urls.join(",")));
}

fn main() -> wry::Result<()> {
    let event_loop = EventLoopBuilder::<Msg>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let window = WindowBuilder::new()
        .with_title("Plume")
        .with_inner_size(tao::dpi::LogicalSize::new(1200.0, 800.0))
        .build(&event_loop)
        .expect("window");

    let (w, _) = logical_size(&window);
    let p = proxy.clone();
    let bar = WebViewBuilder::new()
        .with_html(include_str!("bar.html"))
        .with_bounds(bar_rect(w))
        .with_ipc_handler(move |req| {
            let body = req.body();
            let msg = match body.split_once(':') {
                Some(("go", url)) => Msg::Navigate(url.into()),
                Some(("tab", i)) => match i.parse() {
                    Ok(i) => Msg::Switch(i),
                    Err(_) => return,
                },
                _ if body == "new" => Msg::NewTab,
                _ if body == "close" => Msg::CloseTab,
                _ => return,
            };
            let _ = p.send_event(msg);
        })
        .build_as_child(&window)?;

    let mut tabs = vec![Tab { id: 0, view: open_tab(&window, &proxy, 0, HOME)?, url: HOME.into() }];
    let mut active = 0;
    let mut next_id = 1;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                *control_flow = ControlFlow::Exit
            }
            Event::WindowEvent { event: WindowEvent::Resized(_), .. } => {
                let (w, h) = logical_size(&window);
                let _ = bar.set_bounds(bar_rect(w));
                for t in &tabs {
                    let _ = t.view.set_bounds(content_rect(w, h));
                }
            }
            Event::UserEvent(msg) => {
                match msg {
                    Msg::Navigate(input) => {
                        let url = normalize(&input);
                        let _ = tabs[active].view.load_url(&url);
                        tabs[active].url = url;
                    }
                    Msg::NewTab => {
                        if let Ok(view) = open_tab(&window, &proxy, next_id, HOME) {
                            let _ = tabs[active].view.set_visible(false);
                            tabs.push(Tab { id: next_id, view, url: HOME.into() });
                            active = tabs.len() - 1;
                            next_id += 1;
                        }
                    }
                    Msg::CloseTab if tabs.len() > 1 => {
                        tabs.remove(active); // drop = webview détruit, RAM libérée
                        active = active.min(tabs.len() - 1);
                        let _ = tabs[active].view.set_visible(true);
                    }
                    Msg::Switch(i) if i < tabs.len() => {
                        let _ = tabs[active].view.set_visible(false);
                        active = i;
                        let _ = tabs[active].view.set_visible(true);
                    }
                    Msg::Loaded(id, url) => {
                        if let Some(t) = tabs.iter_mut().find(|t| t.id == id) {
                            t.url = url;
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