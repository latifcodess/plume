//! Fenêtres et onglets : création des fenêtres et des webviews, disposition de la barre et
//! des pages, affichage, déchargement et zoom des onglets.

use std::{borrow::Cow, cell::{Cell, RefCell}, path::{Path, PathBuf}, rc::Rc, time::{Duration, Instant}};

use muda::Menu;
#[cfg(target_os = "macos")]
use tao::platform::macos::WindowBuilderExtMacOS;
use tao::{event_loop::EventLoopWindowTarget, window::{Theme, Window, WindowBuilder, WindowId}};
use wry::{
    NewWindowResponse,
    PageLoadEvent,
    Rect,
    WebView,
    WebViewBuilder,
    dpi::{LogicalPosition, LogicalSize},
    http::{Response, header::CONTENT_TYPE},
};

use crate::{
    Ev,
    Msg,
    Proxy,
    adblock::{Blocker, Temp},
    bar::{js_str, parse_ipc, render},
    downloads,
    config::{Action, CloseSelect, Config, ThemePref},
    guard::{self, Guard, Trust},
    local_page,
    prefs::{bg_color, effective_theme, local_html},
    private::Private,
    history_page,
    settings,
    watch,
};

/// Niveaux de zoom d'une page (zoom_in, zoom_out, zoom_reset = 1).
pub(crate) const ZOOMS: &[f64] = &[0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

pub(crate) struct Tab {
    pub(crate) id: u32,
    /// `None` = onglet déchargé : seuls l'URL et le titre sont gardés.
    pub(crate) view: Option<WebView>,
    /// Qui peut ouvrir une page plume:// dans cet onglet (recréée avec le webview).
    pub(crate) guard: Rc<Guard>,
    /// Observation de l'historique du webview (retirée avec lui).
    pub(crate) watch: Option<watch::Watch>,
    pub(crate) url: String,
    pub(crate) title: String,
    /// Le titre a changé depuis le début du chargement (sinon c'est celui de la page précédente).
    pub(crate) fresh_title: bool,
    pub(crate) loading: bool,
    /// Dernier instant où l'onglet était l'onglet actif.
    pub(crate) last_active: Instant,
    /// Zoom de la page (1 = 100 %), réappliqué quand l'onglet est recréé.
    pub(crate) zoom: f64,
}

impl Tab {
    /// Nouvel onglet ; `zoom` = zoom par défaut des pages (default-zoom).
    pub(crate) fn new(id: u32, (view, guard, watch): (WebView, Rc<Guard>, Option<watch::Watch>), url: &str, zoom: f64) -> Self {
        if zoom != 1.0 {
            let _ = view.zoom(zoom);
        }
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
            zoom,
        }
    }
}

/// Indices des onglets à décharger : chargés, pas actifs, et inactifs depuis au moins `after`.
/// Chaque élément de `tabs` vaut (chargé, dernier instant actif).
pub(crate) fn tabs_to_unload(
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

pub(crate) fn bar_rect(w: f64, bar_h: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(0.0, 0.0).into(),
        size: LogicalSize::new(w, bar_h).into(),
    }
}

/// Barre agrandie de `list` px pour la liste de suggestions (sans dépasser la fenêtre).
pub(crate) fn bar_bounds(w: f64, h: f64, list: f64, bar_h: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(0.0, 0.0).into(),
        size: LogicalSize::new(w, (bar_h + list).min(h.max(bar_h))).into(),
    }
}

pub(crate) fn content_rect(w: f64, h: f64, bar_h: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(0.0, bar_h).into(),
        size: LogicalSize::new(w, (h - bar_h).max(0.0)).into(),
    }
}

pub(crate) fn logical_size(window: &Window) -> (f64, f64) {
    let s = window.inner_size().to_logical::<f64>(window.scale_factor());
    (s.width, s.height)
}

/// Charge `url` dans un onglet existant. Une page plume:// est autorisée par un jeton : c'est
/// Plume qui la demande, pas la page affichée.
pub(crate) fn load(tab: &Tab, url: &str) {
    if let Some(view) = &tab.view {
        if guard::is_internal(url) {
            tab.guard.trust(Trust::Url(url.to_owned()));
        }
        let _ = view.load_url(url);
    }
}

/// Crée le webview d'un onglet. `private` : onglet d'une fenêtre privée (stockage non persistant).
pub(crate) fn open_tab(window: &Window, app: &Shared, id: u32, url: &str, private: Option<&Private>) -> wry::Result<(WebView, Rc<Guard>, Option<watch::Watch>)> {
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
                Some("history") => (200, local_html(include_str!("history.html"))),
                Some("downloads") => (200, local_html(include_str!("downloads.html"))),
                Some("update") => (200, local_html(include_str!("update.html"))),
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
        // Téléchargements : fichier choisi ici (dossier, nom sûr et unique), fin signalée à l'app.
        .with_download_started_handler({
            let (prefs, proxy) = (app.downloads.clone(), proxy.clone());
            move |url, path| {
                let Some(dest) = prefs.destination(&url, path) else { return false };
                prefs.pending.borrow_mut().push((url.clone(), dest.clone()));
                *path = dest.clone();
                #[cfg(target_os = "macos")]
                crate::progress::started(&dest); // WKDownload noté avec son fichier
                let _ = proxy.send_event(Ev(None, Msg::DownloadStarted(id, url, dest)));
                true
            }
        })
        .with_download_completed_handler({
            let proxy = proxy.clone();
            move |url, path, ok| {
                let _ = proxy.send_event(Ev(None, Msg::DownloadDone(url, path, ok)));
            }
        })
        .with_document_title_changed_handler(move |title| {
            let _ = pt.send_event(Ev(None, Msg::Title(id, title)));
        })
        // Seule la page plume://settings peut lire ou modifier les réglages, et seule
        // plume://history l'historique : tout message venant d'un autre document (site web, cadre
        // intégré…) est ignoré.
        .with_ipc_handler(move |req| {
            let origin = req.uri().to_string();
            let msg = if settings::trusted_origin(&origin) {
                settings::parse(req.body()).map(Msg::Settings)
            } else if history_page::trusted_origin(&origin) {
                history_page::parse(req.body()).map(Msg::HistoryPage)
            } else if downloads::trusted_origin(&origin) {
                downloads::parse(req.body()).map(Msg::DownloadsPage)
            } else if crate::updater::trusted_origin(&origin) {
                crate::updater::parse(req.body()).map(Msg::UpdatePage)
            } else {
                None
            };
            if let Some(msg) = msg {
                let _ = ps.send_event(Ev(None, msg));
            }
        })
        ;
    // user-agent de config.txt, envoyé aux sites ; vide = celui du système.
    let ua = app.user_agent.borrow().clone();
    let view = if ua.is_empty() { view } else { view.with_user_agent(&ua) };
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
    // Progression des téléchargements : wry ne la donne pas (voir progress.rs).
    #[cfg(target_os = "macos")]
    crate::progress::install();
    #[cfg(target_os = "windows")]
    crate::progress::watch(&view);
    hook.bind(&view);
    let watch = watch::watch(&view, proxy, id);
    Ok((view, guard, watch))
}

pub(crate) fn hide(tab: &Tab) {
    if let Some(view) = &tab.view {
        let _ = view.set_visible(false);
    }
}

/// Affiche un onglet, en recréant son webview s'il était déchargé.
pub(crate) fn show(tab: &mut Tab, window: &Window, app: &Shared, private: Option<&Private>) {
    if wake(tab, window, app, private)
        && let Some(view) = &tab.view
    {
        let _ = view.set_visible(true);
    }
}

/// Recrée le webview d'un onglet déchargé (il apparaît visible). `false` si la création échoue.
pub(crate) fn wake(tab: &mut Tab, window: &Window, app: &Shared, private: Option<&Private>) -> bool {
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

/// Double-clic sur une zone vide de la barre, comme sur une barre de titre macOS : suit le
/// réglage « Double-cliquer sur la barre de titre d'une fenêtre pour » (relu à chaque fois).
/// `zoom:` bascule entre la taille agrandie et la taille précédente.
#[cfg(target_os = "macos")]
pub(crate) fn title_bar_double_click(window: &Window) {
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
pub(crate) fn title_bar_double_click(window: &Window) {
    window.set_maximized(!window.is_maximized());
}

/// Remet la barre au premier plan : créée avant les pages, elle est sinon dessous, et la
/// liste de suggestions serait cachée. macOS : tri des sous-vues de la vue de contenu
/// (sans retirer la vue, donc sans perdre le focus clavier) ; Windows : SetWindowPos(HWND_TOP)
/// sur la fenêtre conteneur créée par wry.
#[cfg(target_os = "macos")]
pub(crate) fn raise(bar: &WebView) {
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
pub(crate) fn raise(bar: &WebView) {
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
pub(crate) fn raise(_: &WebView) {}

/// Une fenêtre de navigation : sa barre et ses onglets.
pub(crate) struct Win {
    pub(crate) window: Window,
    pub(crate) bar: WebView,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) active: usize,
    /// Hauteur de la liste de suggestions (0 = fermée).
    pub(crate) overlay: f64,
    pub(crate) fullscreen: bool,
    /// Fenêtre privée.
    pub(crate) private: Option<Private>,
    /// Dernier passage au premier plan (à défaut, création).
    pub(crate) focused_at: Instant,
    /// La barre a fini de charger (Msg::BarReady).
    pub(crate) ready: bool,
    /// Hauteur du bandeau sous la barre (default_browser.rs), 0 = aucun : la page est décalée.
    pub(crate) banner: f64,
    /// Passer en mode saisie dès que la barre est prête (nouvelle fenêtre privée).
    pub(crate) edit_on_ready: bool,
    /// Derniers états de téléchargement envoyés à la barre et aux pages plume://downloads :
    /// rien n'est renvoyé tant que le texte affiché ne change pas.
    pub(crate) sent_downloads: RefCell<String>,
    pub(crate) sent_active: RefCell<String>,
}

impl Win {
    pub(crate) fn id(&self) -> WindowId {
        self.window.id()
    }

    /// Exceptions temporaires du bloqueur (fenêtre privée).
    pub(crate) fn temp(&self) -> Option<&Temp> {
        self.private.as_ref().map(|p| &p.allow)
    }

    pub(crate) fn render(&self, blocker: &Blocker) {
        render(&self.bar, &self.tabs, self.active, blocker, self.temp());
    }

    /// Listes du bloqueur remises sur chaque onglet (prêtes, activées ou désactivées).
    pub(crate) fn apply_blocker(&self, blocker: &Blocker) {
        for t in &self.tabs {
            if let Some(view) = &t.view {
                blocker.apply(view, &t.url, self.temp());
            }
        }
    }

    /// Barre et pages recalées sur la taille de la fenêtre.
    pub(crate) fn relayout(&self, bar_h: f64) {
        let (w, h) = logical_size(&self.window);
        // Suggestions et menus recouvrent le bandeau : la barre prend la plus grande des deux.
        let _ = self.bar.set_bounds(bar_bounds(w, h, self.overlay.max(self.banner), bar_h));
        for view in self.tabs.iter().filter_map(|t| t.view.as_ref()) {
            let _ = view.set_bounds(content_rect(w, h, bar_h + self.banner));
        }
        // La barre borne la hauteur de son menu sur celle de la fenêtre.
        let _ = self.bar.evaluate_script(&format!("winHeight({h})"));
    }

    /// Onglet actif tout juste créé (ou recréé) : placé sous le bandeau, s'il y en a un.
    fn below_banner(&self, app: &Shared) {
        if self.banner > 0.0
            && let Some(view) = &self.tabs[self.active].view
        {
            let (w, h) = logical_size(&self.window);
            let _ = view.set_bounds(content_rect(w, h, app.bar_h.get() + self.banner));
        }
    }

    /// Ouvre `url` dans un nouvel onglet, qui devient l'onglet actif.
    pub(crate) fn open(&mut self, app: &Shared, id: u32, url: &str) -> bool {
        match open_tab(&self.window, app, id, url, self.private.as_ref()) {
            Ok(view) => {
                hide(&self.tabs[self.active]);
                // new-tab-position : à la fin, ou juste après l'onglet actif.
                let at = if app.prefs.get().after_current { self.active + 1 } else { self.tabs.len() };
                self.tabs.insert(at, Tab::new(id, view, url, app.prefs.get().zoom));
                self.active = at;
                self.below_banner(app);
                true
            }
            Err(e) => {
                eprintln!("plume: impossible d'ouvrir un onglet : {e}");
                false
            }
        }
    }

    /// Bascule sur l'onglet `i` (recréé s'il était déchargé ; si ça échoue, on reste où on est).
    pub(crate) fn switch(&mut self, app: &Shared, i: usize) {
        if i < self.tabs.len() && i != self.active && wake(&mut self.tabs[i], &self.window, app, self.private.as_ref()) {
            hide(&self.tabs[self.active]);
            self.active = i;
            self.tabs[i].last_active = Instant::now();
            self.below_banner(app);
            show(&mut self.tabs[i], &self.window, app, self.private.as_ref());
        }
    }

    /// Ferme l'onglet `i` (jamais le dernier).
    pub(crate) fn close(&mut self, app: &Shared, i: usize) {
        if i >= self.tabs.len() || self.tabs.len() < 2 {
            return;
        }
        self.tabs.remove(i); // drop = webview détruit, RAM libérée
        if i < self.active {
            self.active -= 1; // même onglet actif, décalé d'un cran
        } else if i == self.active {
            // close-tab-select : à droite (même place), à gauche, ou le dernier utilisé.
            self.active = match app.prefs.get().close_select {
                CloseSelect::Right => i.min(self.tabs.len() - 1),
                CloseSelect::Left => i.saturating_sub(1),
                CloseSelect::LastUsed => {
                    (0..self.tabs.len()).max_by_key(|&j| self.tabs[j].last_active).unwrap_or(0)
                }
            };
            show(&mut self.tabs[self.active], &self.window, app, self.private.as_ref());
            self.below_banner(app);
        }
    }

    /// Petit message dans la barre (`error` = avertissement).
    pub(crate) fn notice(&self, text: &str, error: bool) {
        let _ = self.bar.evaluate_script(&format!("notice({},{error})", js_str(text)));
    }

    /// Message discret cliquable : le clic envoie `action` (message IPC de la barre).
    pub(crate) fn notice_action(&self, text: &str, action: &str) {
        let _ = self.bar.evaluate_script(&format!("notice({},false,{})", js_str(text), js_str(action)));
    }

    /// Thème forcé ou celui du système, et fond de fenêtre assorti.
    pub(crate) fn apply_theme(&self, cfg: &Config) {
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
pub(crate) fn wry_theme(pref: ThemePref) -> wry::Theme {
    match pref {
        ThemePref::System => wry::Theme::Auto,
        ThemePref::Light => wry::Theme::Light,
        ThemePref::Dark => wry::Theme::Dark,
    }
}

/// Position des feux tricolores : centrés verticalement dans la barre.
#[cfg(target_os = "macos")]
pub(crate) fn traffic_lights(bar_h: f64) -> tao::dpi::LogicalPosition<f64> {
    tao::dpi::LogicalPosition::new(14.0, 18.0 + (bar_h - 40.0) / 2.0)
}

/// Ce dont les fenêtres ont besoin pour créer des onglets.
pub(crate) struct Shared {
    pub(crate) proxy: Proxy,
    pub(crate) blocker: Rc<Blocker>,
    /// Hauteur de la barre (bar-height).
    pub(crate) bar_h: Cell<f64>,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))] // WebView2 : thème à la création
    pub(crate) theme: Cell<ThemePref>,
    /// Réglages des onglets et fenêtres lus à leur création.
    pub(crate) prefs: Cell<TabPrefs>,
    /// User-agent des nouveaux onglets (vide = celui du système).
    pub(crate) user_agent: RefCell<String>,
    /// Réglages et chemins des téléchargements, lus par les gestionnaires de wry.
    pub(crate) downloads: Rc<DownloadPrefs>,
}

/// Téléchargements : dossier et question (config.txt), chemins promis aux téléchargements en
/// cours (URL, fichier), pour ne jamais en donner deux fois le même.
#[derive(Default)]
pub(crate) struct DownloadPrefs {
    pub(crate) dir: RefCell<String>,
    pub(crate) ask: Cell<bool>,
    pub(crate) pending: RefCell<Vec<(String, PathBuf)>>,
}

impl DownloadPrefs {
    /// Choisit le fichier d'un téléchargement : nom nettoyé et unique dans le dossier de la
    /// config, ou celui choisi dans la boîte de dialogue (download-ask). `None` = refusé.
    fn destination(&self, url: &str, proposed: &Path) -> Option<PathBuf> {
        let name = proposed
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| url.split(['?', '#']).next().unwrap_or("").rsplit('/').next().unwrap_or("").to_owned());
        let dir = downloads::target_dir(&self.dir.borrow());
        // Autre dossier que celui où le moteur a cherché les doublons : son « (n) » ne vaut rien ici.
        let name = match proposed.parent() {
            Some(p) if p != dir => downloads::original_name(proposed).unwrap_or(name),
            _ => name,
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            eprintln!("plume: dossier de téléchargement {} : {e}", dir.display());
        }
        let pending = self.pending.borrow();
        let dest = downloads::unique(&dir, &downloads::sanitize(&name), |p| pending.iter().any(|(_, q)| q == p));
        drop(pending);
        if self.ask.get() {
            return downloads::save_dialog(&dir, &dest);
        }
        Some(dest)
    }
}

/// Réglages de config.txt utiles à la création et à la fermeture des onglets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TabPrefs {
    pub(crate) after_current: bool,
    pub(crate) close_select: CloseSelect,
    /// Zoom par défaut des pages (1 = 100 %).
    pub(crate) zoom: f64,
    /// Taille d'une nouvelle fenêtre.
    pub(crate) window: (f64, f64),
}

impl TabPrefs {
    pub(crate) fn of(c: &Config) -> TabPrefs {
        TabPrefs {
            after_current: c.new_tab_after_current,
            close_select: c.close_select,
            zoom: c.default_zoom,
            window: (c.window_width, c.window_height),
        }
    }
}

/// Crée une fenêtre avec sa barre et un premier onglet sur `url` (invisible : à montrer).
pub(crate) fn create_window(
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
        .with_inner_size(tao::dpi::LogicalSize::new(app.prefs.get().window.0, app.prefs.get().window.1))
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
        tabs: vec![Tab::new(id, first, url, app.prefs.get().zoom)],
        active: 0,
        overlay: 0.0,
        fullscreen: false,
        private,
        focused_at: Instant::now(),
        ready: false,
        banner: 0.0,
        edit_on_ready: false,
        sent_downloads: RefCell::default(),
        sent_active: RefCell::default(),
    })
}

/// Niveau de zoom suivant (zoom_in), précédent (zoom_out) ou zoom par défaut (zoom_reset).
pub(crate) fn zoom_step(current: f64, a: Action, reset: f64) -> f64 {
    match a {
        Action::ZoomIn => ZOOMS.iter().copied().find(|z| *z > current + 1e-6).unwrap_or(current),
        Action::ZoomOut => ZOOMS.iter().rev().copied().find(|z| *z < current - 1e-6).unwrap_or(current),
        _ => reset,
    }
}

/// Taille et position (logiques) d'une fenêtre : x, y, largeur, hauteur.
pub(crate) fn geometry(window: &Window) -> Option<(f64, f64, f64, f64)> {
    let scale = window.scale_factor();
    let p = window.outer_position().ok()?.to_logical::<f64>(scale);
    let s = window.inner_size().to_logical::<f64>(scale);
    Some((p.x, p.y, s.width, s.height))
}
