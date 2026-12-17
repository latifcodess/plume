// Windows, builds de release : application graphique, sans fenêtre de console derrière Plume.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod adblock;
mod bar;
mod bookmarks;
mod config;
mod default_browser;
mod downloads;
mod external;
mod guard;
mod history;
mod history_page;
mod http;
mod install;
mod instance;
mod library;
mod menu;
mod prefs;
mod progress;
mod private;
mod settings;
mod style;
mod update;
mod updater;
mod watch;
mod window;

use std::{cell::{Cell, RefCell}, path::PathBuf, rc::Rc, time::{Duration, Instant, SystemTime}};

use muda::MenuEvent;
use tao::{
    event::{Event, StartCause, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::WindowId,
};

use crate::{
    adblock::{Blocker, start_blocker},
    bar::{inline_completion, is_search_url, js_str, resolve, suggest_js, suggestions},
    bookmarks::Bookmarks,
    config::{Action, Config, LastTab},
    guard::Trust,
    history::History,
    library::{HISTORY_FLUSH, records},
    menu::Menus,
    prefs::{
        SiteZoom, appearance_css, bg_color, config_dir, data_dir, effective_theme, load_ui_css, parse_config, read_config, read_geometry,
        set_pages, warnings_notice, watched_files, write_geometry,
    },
    private::Private,
    window::{DownloadPrefs, Shared, TabPrefs, Win, bar_bounds, create_window, load, logical_size, raise, tabs_to_unload, title_bar_double_click, zoom_step},
};

/// Pages locales. Sous Windows, wry les sert en http://plume.<nom>/ (réécriture de with_url) :
/// local_page() reconnaît les deux formes.
const NEWTAB: &str = "plume://newtab";
const SETTINGS: &str = "plume://settings";
const HISTORY: &str = "plume://history";
const DOWNLOADS: &str = "plume://downloads";
/// Intervalle de vérification des onglets à décharger.
const UNLOAD_CHECK: Duration = Duration::from_secs(30);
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
    /// Ouvre plume://history (ou bascule sur l'onglet qui l'affiche déjà).
    OpenHistory,
    /// Message de la page d'historique, dont l'origine a déjà été vérifiée.
    HistoryPage(history_page::Command),
    /// Ouvre plume://downloads (ou bascule sur l'onglet qui l'affiche déjà).
    OpenDownloads,
    /// Message de la page des téléchargements, dont l'origine a déjà été vérifiée.
    DownloadsPage(downloads::Command),
    /// Fichier téléchargé pendant cette session : ouvrir (false) ou afficher dans le dossier
    /// (true). Îlot de la barre et clic sur « Téléchargé : … ».
    RecentDownload(u64, bool),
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
    /// Téléchargement lancé par l'onglet `id` : URL et fichier choisi.
    DownloadStarted(u32, String, PathBuf),
    /// Téléchargement terminé : URL, fichier (absent en cas d'échec), réussite.
    DownloadDone(String, Option<PathBuf>, bool),
    /// Annule le téléchargement en cours (identifiant de `ActiveDownload`).
    CancelDownload(u64),
    /// Résultat d'une recherche, d'un téléchargement ou d'une installation de mise à jour.
    Update(updater::Event),
    /// Message de la page plume://update, dont l'origine a déjà été vérifiée.
    UpdatePage(updater::Command),
    /// Clic sur « Plume x.y.z est disponible » : ouvre plume://update.
    OpenUpdate,
    /// Réponse de macOS à « Définir par défaut », pour ce schéma (http, https).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    DefaultBrowser(&'static str, Result<(), String>),
    /// Liens venus de l'extérieur (système, ligne de commande) : filtrés par external.rs.
    External(Vec<String>),
}

/// Événement de la boucle : message, et fenêtre concernée quand il vient de sa barre. Sinon
/// (menu, raccourci) c'est la fenêtre active ; les messages d'onglet portent l'id de l'onglet.
struct Ev(Option<WindowId>, Msg);
type Proxy = EventLoopProxy<Ev>;

/// Page locale (« newtab » ou « settings ») affichée par cette URL.
pub(crate) fn local_page(url: &str) -> Option<&'static str> {
    let rest = url
        .strip_prefix("plume://")
        .or_else(|| url.strip_prefix("http://plume."))
        .or_else(|| url.strip_prefix("https://plume."))?;
    ["newtab", "settings", "history", "downloads", "update"].into_iter().find(|p| rest.trim_end_matches('/') == *p)
}

pub(crate) fn is_newtab(url: &str) -> bool {
    local_page(url) == Some("newtab")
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
    /// Prochain relevé des téléchargements en cours (None : aucun en cours, pas de réveil).
    download_tick: Option<Instant>,
    /// Message à afficher quand la première barre sera prête (erreurs de config au démarrage).
    pending_notice: Option<String>,
    /// Nouvelles fenêtres demandées (`true` = privée ; adresses, sinon page d'accueil) : créées
    /// par la boucle (qui a accès à la cible tao).
    want_windows: Vec<(bool, Vec<String>)>,
    /// Navigateur par défaut du système : état et bandeau.
    default_browser: default_browser::State,
    /// Premier onglet sur la page d'accueil, et heure du lancement : un lien reçu juste après le
    /// remplace (external.rs).
    launch: Option<(u32, Instant)>,
    /// Thèmes et ui-css lus, avec leur date de modification (rechargement à chaud).
    watched: Vec<(PathBuf, Option<SystemTime>)>,
    /// Zoom mémorisé par site (remember-zoom).
    zooms: SiteZoom,
    /// Dernière taille et position d'une fenêtre (remember-window) : x, y, largeur, hauteur.
    geometry: Option<(f64, f64, f64, f64)>,
    /// La dernière fenêtre a été fermée (last-tab-close = close-window) : quitter.
    quit: bool,
    /// Téléchargements terminés (downloads.txt).
    downloads: downloads::Downloads,
    /// Téléchargements en cours, dans l'ordre de lancement.
    active_downloads: Vec<ActiveDownload>,
    /// Identifiant du prochain téléchargement (barre, page).
    next_download: u64,
    /// Mise à jour : état, et prochaine recherche automatique (None : aucune).
    update: updater::State,
    update_at: Option<Instant>,
    /// Message de bienvenue après une mise à jour (« Plume x.y.z est installée »).
    welcome: Option<String>,
    /// Téléchargements terminés pendant cette session, du plus récent au plus ancien (îlot de la
    /// barre ; en mémoire seulement, fenêtres privées comprises).
    recent: Vec<Recent>,
}

/// Intervalle des relevés de progression pendant un téléchargement (environ 4 par seconde) :
/// assez pour une barre fluide (transition CSS de 250 ms), sans coût mesurable.
const DOWNLOAD_TICK: Duration = Duration::from_millis(250);

/// Téléchargements gardés pour l'îlot, et montrés par fenêtre.
const RECENT_MAX: usize = 30;
const RECENT_SHOWN: usize = 5;

#[derive(Clone, Copy, PartialEq, Debug)]
enum RecentState {
    Done,
    Failed,
    Cancelled,
}

/// Téléchargement terminé pendant cette session.
struct Recent {
    id: u64,
    win: Option<WindowId>,
    name: String,
    path: Option<PathBuf>,
    state: RecentState,
}

impl Recent {
    /// Ligne de l'îlot : [id, nom, texte, état, part reçue].
    fn row_js(&self) -> String {
        let (state, text) = match self.state {
            RecentState::Done => ("done", self.path.as_ref().and_then(|p| std::fs::metadata(p).ok()).map_or_else(|| "Terminé".to_owned(), |m| downloads::size_text(m.len()))),
            RecentState::Failed => ("failed", "Échec du téléchargement".to_owned()),
            RecentState::Cancelled => ("cancelled", "Annulé".to_owned()),
        };
        format!("[{},{},{},{},1]", self.id, js_str(&self.name), js_str(&text), js_str(state))
    }
}

/// Téléchargement en cours : de quoi le retrouver à la fin (wry ne donne que l'URL et le fichier).
struct ActiveDownload {
    id: u64,
    url: String,
    path: PathBuf,
    /// Fenêtre qui l'a lancé (indicateur et message de fin).
    win: Option<WindowId>,
    /// Domaine de la page qui l'a lancé.
    origin: String,
    /// Lancé depuis une fenêtre privée : rien n'est noté dans la liste.
    private: bool,
    /// Octets reçus et taille annoncée (progress.rs), au dernier relevé.
    received: u64,
    total: Option<u64>,
    /// Débit lissé (octets par seconde) et dernier relevé.
    speed: f64,
    sampled: Instant,
    /// Annulé à la demande : message « annulé », pas « échec ».
    cancelled: bool,
}

impl ActiveDownload {
    /// Nouveau relevé : octets reçus, total, débit lissé (moyenne exponentielle, pour une
    /// vitesse et un temps restant qui ne sautent pas à chaque relevé).
    fn update(&mut self, sample: progress::Sample, now: Instant) {
        let dt = now.duration_since(self.sampled).as_secs_f64();
        if dt >= 0.1 {
            let rate = sample.received.saturating_sub(self.received) as f64 / dt;
            self.speed = if self.speed == 0.0 { rate } else { 0.7 * self.speed + 0.3 * rate };
            self.sampled = now;
        }
        self.received = sample.received;
        self.total = sample.total.or(self.total);
    }

    /// Temps restant en secondes, si le total et le débit sont connus.
    fn remaining(&self) -> Option<f64> {
        let left = self.total?.saturating_sub(self.received) as f64;
        (self.speed > 1.0).then(|| left / self.speed)
    }

    /// Ligne de l'îlot et de la page : [id, nom, « 12,4 Mo sur 80 Mo · 1,2 Mo/s · … », "active",
    /// part reçue ou -1].
    fn row_js(&self) -> String {
        let name = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let text = downloads::progress_text(self.received, self.total, self.speed, self.remaining());
        let frac = match self.total {
            Some(t) if t > 0 => format!("{:.3}", (self.received as f64 / t as f64).min(1.0)),
            _ => "-1".to_owned(),
        };
        format!("[{},{},{},\"active\",{frac}]", self.id, js_str(&name), js_str(&text))
    }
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

    /// Déchargement : drop des webviews inactifs, on ne garde que l'URL et le titre.
    /// Ferme l'onglet `i` de la fenêtre `t`. Dernier onglet : selon last-tab-close. Rend
    /// `true` si la fenêtre a été fermée.
    fn close_tab(&mut self, t: usize, i: usize) -> bool {
        if self.wins[t].tabs.len() > 1 {
            self.wins[t].close(&self.shared, i);
            return false;
        }
        match self.cfg.last_tab {
            LastTab::Keep => false,
            LastTab::Blank => {
                let id = self.new_id();
                if self.wins[t].open(&self.shared, id, NEWTAB) {
                    let old = self.wins[t].tabs.iter().position(|tab| tab.id != id).unwrap_or(0);
                    self.wins[t].close(&self.shared, old);
                    let bar = &self.wins[t].bar;
                    let _ = bar.focus();
                    let _ = bar.evaluate_script("edit('')");
                }
                false
            }
            LastTab::CloseWindow => {
                self.close_window(t);
                self.render_all();
                true
            }
        }
    }

    /// Ferme la fenêtre `t` ; la dernière : Plume quitte (`quit`).
    fn close_window(&mut self, t: usize) {
        let w = self.wins.remove(t);
        self.geometry = window::geometry(&w.window).or(self.geometry);
        drop(w);
        if self.wins.is_empty() {
            self.quit = true;
        } else {
            self.sync_menu();
        }
    }

    /// En quittant : taille de la fenêtre (remember-window), historique écrit ou effacé
    /// (clear-history-on-exit).
    fn on_exit(&mut self) {
        if self.cfg.remember_window
            && let Some(g) = self.target(None).and_then(|t| window::geometry(&self.wins[t].window)).or(self.geometry)
        {
            write_geometry(g);
        }
        if self.cfg.clear_history_on_exit {
            self.history.clear();
        } else {
            self.history.flush();
        }
    }

    /// Fin d'un téléchargement : quarantaine (macOS), liste (sauf fenêtre privée), message et
    /// îlot de la barre.
    fn download_done(&mut self, url: &str, path: Option<PathBuf>, ok: bool) {
        // Retrouvé par son fichier, sinon (échec sans fichier) par son URL.
        let i = self
            .active_downloads
            .iter()
            .position(|d| path.as_ref() == Some(&d.path))
            .or_else(|| self.active_downloads.iter().position(|d| d.url == url));
        let active = i.map(|i| self.active_downloads.remove(i));
        let path = path.or_else(|| active.as_ref().map(|d| d.path.clone()));
        if let Some(p) = &path {
            self.shared.downloads.pending.borrow_mut().retain(|(_, q)| q != p);
            progress::forget(p);
        }
        let name = path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| downloads::sanitize(url.split(['?', '#']).next().unwrap_or("").rsplit('/').next().unwrap_or("")));
        let cancelled = active.as_ref().is_some_and(|d| d.cancelled);
        let state = match (ok, cancelled) {
            (_, true) => RecentState::Cancelled,
            (true, false) if path.is_some() => RecentState::Done,
            _ => RecentState::Failed,
        };
        // Message dans la fenêtre qui l'a lancé (sinon celle au premier plan).
        let win = active.as_ref().and_then(|d| d.win);
        let t = win.and_then(|id| self.wins.iter().position(|w| w.id() == id)).or_else(|| self.target(None));
        let id = active.as_ref().map_or_else(|| { self.next_download += 1; self.next_download }, |d| d.id);
        self.recent.insert(0, Recent { id, win, name: name.clone(), path: path.clone(), state });
        self.recent.truncate(RECENT_MAX);
        match state {
            RecentState::Cancelled => {
                // Fichier partiel : nom réservé par Plume pour ce téléchargement, retiré.
                if let Some(p) = path.filter(|p| p.is_file()) {
                    let _ = std::fs::remove_file(p);
                }
                if let Some(t) = t {
                    self.wins[t].notice(&format!("Téléchargement annulé : {name}"), false);
                }
            }
            RecentState::Failed => {
                eprintln!("plume: échec du téléchargement de {url}");
                if let Some(t) = t {
                    self.wins[t].notice(&format!("Échec du téléchargement : {name}"), true);
                }
            }
            RecentState::Done => {
                let path = path.expect("Done a un fichier");
                if let Some(t) = t {
                    self.wins[t].notice_action(&format!("Téléchargé : {name}"), &format!("dl-reveal:{id}"));
                }
                #[cfg(target_os = "macos")]
                if let Err(e) = downloads::ensure_quarantine(&path) {
                    eprintln!("plume: attribut de quarantaine impossible sur {} : {e}", path.display());
                }
                // Fenêtre privée : fichier gardé, rien dans la liste.
                if !active.as_ref().is_some_and(|d| d.private) {
                    self.downloads.add(downloads::Download {
                        time: history::now(),
                        size: std::fs::metadata(&path).map_or(0, |m| m.len()),
                        origin: active.map(|d| d.origin).unwrap_or_default(),
                        url: downloads::stored_url(url),
                        path: path.to_string_lossy().into_owned(),
                    });
                }
            }
        }
        self.sync_downloads();
        self.send_downloads();
    }

    /// Progression relevée et affichée environ 4 fois par seconde, seulement pendant un
    /// téléchargement : sans téléchargement en cours, la boucle n'est pas réveillée.
    fn download_tick(&mut self, now: Instant) {
        if self.active_downloads.is_empty() {
            self.download_tick = None;
            return;
        }
        let at = *self.download_tick.get_or_insert(now + DOWNLOAD_TICK);
        if now >= at {
            self.poll_downloads(now);
            self.sync_downloads();
            self.download_tick = Some(now + DOWNLOAD_TICK);
        }
    }

    /// Relève la progression de chaque téléchargement en cours (progress.rs).
    fn poll_downloads(&mut self, now: Instant) {
        for d in &mut self.active_downloads {
            if let Some(s) = progress::sample(&d.path) {
                d.update(s, now);
            }
        }
    }

    /// Annulation demandée (barre ou page). La fin arrive ensuite par DownloadDone.
    fn cancel_download(&mut self, id: u64) {
        let Some(d) = self.active_downloads.iter_mut().find(|d| d.id == id) else { return };
        if progress::cancel(&d.path) {
            d.cancelled = true;
            return;
        }
        let win = d.win;
        if let Some(t) = self.target(win) {
            self.wins[t].notice("Ce téléchargement ne peut pas être annulé", true);
        }
    }

    /// Clic dans l'îlot ou sur « Téléchargé : … » : ouvre ou affiche un fichier de cette session.
    fn recent_download(&self, id: u64, reveal: bool) {
        let Some(path) = self.recent.iter().find(|r| r.id == id && r.state == RecentState::Done).and_then(|r| r.path.as_ref()) else {
            return;
        };
        if reveal { prefs::reveal_path(path) } else { prefs::open_path(path) }
    }

    /// Indicateur et îlot de chaque barre (téléchargements lancés depuis sa fenêtre), puis
    /// progression dans les pages plume://downloads.
    fn sync_downloads(&self) {
        for w in &self.wins {
            let mine = |win: Option<WindowId>| win == Some(w.id());
            let active: Vec<&ActiveDownload> = self.active_downloads.iter().filter(|d| mine(d.win)).collect();
            // Anneau : part reçue si toutes les tailles sont connues, -1 sinon (animation), null
            // si rien n'est en cours.
            let ring = if active.is_empty() {
                "null".to_owned()
            } else if let Some(total) = active.iter().map(|d| d.total).sum::<Option<u64>>().filter(|t| *t > 0) {
                format!("{:.3}", active.iter().map(|d| d.received).sum::<u64>() as f64 / total as f64)
            } else {
                "-1".to_owned()
            };
            let mut rows: Vec<String> = active.iter().map(|d| d.row_js()).collect();
            rows.extend(self.recent.iter().filter(|r| mine(r.win)).take(RECENT_SHOWN).map(Recent::row_js));
            let js = format!("downloads({{ring:{ring},items:[{}]}})", rows.join(","));
            if *w.sent_downloads.borrow() != js {
                let _ = w.bar.evaluate_script(&js);
                *w.sent_downloads.borrow_mut() = js;
            }
        }
        self.send_active(false);
    }

    /// Téléchargements en cours dans les pages plume://downloads : ceux d'une fenêtre privée
    /// ne sont montrés que dans cette fenêtre. Sans `force` (relevé périodique), seulement si
    /// le texte a changé ; avec (page chargée ou liste modifiée), toujours.
    pub(crate) fn send_active(&self, force: bool) {
        for w in &self.wins {
            let rows: Vec<String> =
                self.active_downloads.iter().filter(|d| !d.private || d.win == Some(w.id())).map(ActiveDownload::row_js).collect();
            let js = format!("active([{}])", rows.join(","));
            if !force && *w.sent_active.borrow() == js {
                continue;
            }
            *w.sent_active.borrow_mut() = js.clone();
            for view in w.tabs.iter().filter(|t| local_page(&t.url) == Some("downloads")).filter_map(|t| t.view.as_ref()) {
                let _ = view.evaluate_script(&js);
            }
        }
    }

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
            Action::OpenHistory => self.handle(win, Msg::OpenHistory),
            Action::OpenDownloads => self.handle(win, Msg::OpenDownloads),
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            Action::CheckUpdates => self.open_update(t, true),
            #[cfg(target_os = "macos")]
            Action::AutofillPasswords => {
                // La commande va au premier répondeur : le webview de la page, et son champ actif.
                let w = &self.wins[t];
                if let Some(view) = &w.tabs[w.active].view {
                    let _ = view.focus();
                }
                if !prefs::autofill_passwords() {
                    w.notice("Remplissage automatique indisponible : cliquez d'abord dans un champ", true);
                }
            }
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
                let private = self.wins[t].private.is_some();
                let tab = &mut self.wins[t].tabs[active];
                tab.zoom = zoom_step(tab.zoom, a, self.cfg.default_zoom);
                if let Some(view) = &tab.view {
                    let _ = view.zoom(tab.zoom);
                }
                // remember-zoom : retenu pour le site (rien n'est écrit en fenêtre privée).
                if self.cfg.remember_zoom && !private && let Some(host) = adblock::host(&tab.url) {
                    self.zooms.set(&host, tab.zoom, self.cfg.default_zoom);
                }
            }
            Action::NewWindow => self.want_windows.push((false, Vec::new())),
            Action::NewPrivateWindow => self.want_windows.push((true, Vec::new())),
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
        // Avant tout : le seul message utile sans fenêtre ouverte.
        if let Msg::External(links) = msg {
            return self.open_external(&links);
        }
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
                w.ready = true;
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
                } else if let Some(text) = self.welcome.take() {
                    w.notice(&text, false);
                }
                self.sync_default_banner();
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
                let rows = suggestions(&text, &self.cfg, &w.tabs, w.active, marks, &self.history, now);
                let completion = if self.cfg.inline_completion { inline_completion(&text, &w.tabs, &self.history, now) } else { None };
                let _ = w.bar.evaluate_script(&suggest_js(&text, &rows, completion.as_deref()));
                return;
            }
            Msg::Overlay(list) => {
                let w = &mut self.wins[t];
                w.overlay = list;
                let (width, h) = logical_size(&w.window);
                let _ = w.bar.set_bounds(bar_bounds(width, h, list.max(w.banner), self.cfg.bar_height));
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
                let url = resolve(&input, &self.cfg);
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
                let (id, url) = (self.new_id(), resolve(&input, &self.cfg));
                self.wins[t].open(&self.shared, id, &url);
            }
            Msg::OpenTab(from, url) => {
                if let Some((w, _)) = self.find_tab(from) {
                    let id = self.new_id();
                    self.wins[w].open(&self.shared, id, &url);
                }
            }
            Msg::CloseTab => {
                let i = self.wins[t].active;
                if self.close_tab(t, i) {
                    return;
                }
            }
            Msg::CloseAt(i) => {
                if self.close_tab(t, i) {
                    return;
                }
            }
            Msg::Switch(i) => self.wins[t].switch(&self.shared, i),
            Msg::OpenSettings => self.open_settings(t),
            Msg::OpenHistory => self.open_page(t, "history", HISTORY),
            Msg::HistoryPage(cmd) => return self.history_page(t, cmd),
            Msg::OpenDownloads => self.open_page(t, "downloads", DOWNLOADS),
            Msg::DownloadsPage(cmd) => return self.downloads_page(t, cmd),
            Msg::RecentDownload(id, reveal) => return self.recent_download(id, reveal),
            Msg::UpdatePage(cmd) => return self.update_page(cmd),
            Msg::OpenUpdate => return self.open_update(t, false),
            Msg::DefaultBrowser(scheme, result) => return self.default_browser_answer(scheme, result),
            Msg::External(_) => return, // traité plus haut
            Msg::Settings(setting) => return self.apply_setting(setting),
            Msg::Started(id, url) => {
                if let Some((w, i)) = self.find_tab(id) {
                    let tab = &mut self.wins[w].tabs[i];
                    tab.url = url;
                    tab.loading = true;
                    tab.fresh_title = false;
                    // remember-zoom : zoom du site, sinon zoom par défaut.
                    if self.cfg.remember_zoom {
                        let zoom = adblock::host(&tab.url).and_then(|h| self.zooms.get(&h)).unwrap_or(self.cfg.default_zoom);
                        if (zoom - tab.zoom).abs() > 1e-6 && let Some(view) = &tab.view {
                            tab.zoom = zoom;
                            let _ = view.zoom(zoom);
                        }
                    }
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
                    // Résultats d'un raccourci de recherche : pas plus enregistrés qu'une recherche.
                    let shortcut = self.cfg.shortcuts.iter().any(|(_, t)| is_search_url(&tab.url, t));
                    if self.cfg.history && !private && records(&tab.url, &search) && !shortcut {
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
            Msg::DownloadStarted(id, url, path) => {
                let found = self.find_tab(id);
                let win = found.map(|(w, _)| &self.wins[w]);
                let page = found.map(|(w, i)| self.wins[w].tabs[i].url.as_str()).unwrap_or("");
                let origin = adblock::host(page).or_else(|| adblock::host(url.trim_start_matches("blob:"))).unwrap_or_default();
                let origin = origin.strip_prefix("www.").unwrap_or(&origin).to_owned();
                let win = win.map(|w| (w.id(), w.private.is_some()));
                self.next_download += 1;
                self.active_downloads.push(ActiveDownload {
                    id: self.next_download,
                    url,
                    path,
                    win: win.map(|w| w.0),
                    origin,
                    private: win.is_some_and(|w| w.1),
                    received: 0,
                    total: None,
                    speed: 0.0,
                    sampled: Instant::now(),
                    cancelled: false,
                });
                self.poll_downloads(Instant::now());
                self.sync_downloads();
                return;
            }
            Msg::DownloadDone(url, path, ok) => {
                self.download_done(&url, path, ok);
                return;
            }
            Msg::CancelDownload(id) => {
                self.cancel_download(id);
                return;
            }
            Msg::Update(e) => return self.update_event(e),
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

fn main() -> wry::Result<()> {
    if std::env::args().any(|a| a == "--show-default-config") {
        // Sans console propre (windows_subsystem) : écrit dans celle qui a lancé plume.exe.
        #[cfg(target_os = "windows")]
        unsafe {
            let _ = windows::Win32::System::Console::AttachConsole(windows::Win32::System::Console::ATTACH_PARENT_PROCESS);
        }
        print!("{}", config::default_config_text());
        return Ok(());
    }
    let mut urls = external::from_args(std::env::args().skip(1));
    // Reste d'une mise à jour : ancienne version, copies de travail (Windows : attend aussi la
    // fermeture de l'ancien plume.exe). Relancé par une mise à jour : avant de chercher une autre
    // instance, sinon l'ancienne qui se ferme serait trouvée. Sinon après : un second lancement ne
    // touche pas à une installation en cours.
    let updated = std::env::args().any(|a| a == install::UPDATED);
    if updated {
        install::cleanup();
    }
    let listener = match instance::claim(&urls) {
        instance::Claim::Sent => return Ok(()), // ouvert par le Plume qui tourne déjà
        instance::Claim::First(listener) => listener,
    };
    if !updated {
        install::cleanup();
    }
    let config_dir = config_dir();
    let config_path = config_dir.as_ref().map(|d| d.join("config.txt"));
    let (text, config_mtime) = read_config(config_path.as_deref());
    let (cfg, mut warnings) = parse_config(&text, &Config::default());
    warnings.extend(load_ui_css(&cfg));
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
        prefs: Cell::new(TabPrefs::of(&cfg)),
        user_agent: RefCell::new(cfg.user_agent.clone()),
        downloads: Rc::new(DownloadPrefs::default()),
    };
    shared.downloads.dir.replace(cfg.download_dir.clone());
    shared.downloads.ask.set(cfg.download_ask);
    // remember-window : la première fenêtre reprend la taille de la dernière fermeture.
    let saved = cfg.remember_window.then(read_geometry).flatten();
    if let Some((_, _, w, h)) = saved {
        shared.prefs.set(TabPrefs { window: (w, h), ..shared.prefs.get() });
    }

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
    if let Some(listener) = listener {
        instance::serve(listener, shared.proxy.clone());
    }
    // `plume <url>` : première adresse à la place de la page d'accueil, les autres en onglets.
    let start = (!urls.is_empty()).then(|| urls.remove(0));
    if !urls.is_empty() {
        let _ = shared.proxy.send_event(Ev(None, Msg::External(urls)));
    }
    let first = create_window(&event_loop, &shared, &menus.menu, 0, start.as_deref().unwrap_or(&cfg.homepage), None)?;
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
        downloads: downloads::Downloads::load(data_dir().map(|d| d.join("downloads.txt"))),
        active_downloads: Vec::new(),
        next_download: 0,
        recent: Vec::new(),
        bookmarks: Bookmarks::load(config_dir.as_ref().map(|d| d.join("bookmarks.txt"))),
        menus,
        next_check: Instant::now() + UNLOAD_CHECK,
        flush_at: None,
        download_tick: None,
        pending_notice: warnings_notice(&warnings),
        update: updater::State::Idle,
        update_at: updater::first_check(cfg.auto_update),
        welcome: updated.then(|| format!("Plume {} est installée", env!("CARGO_PKG_VERSION"))),
        want_windows: Vec::new(),
        default_browser: default_browser::State::new(),
        launch: start.is_none().then(|| (0, Instant::now())),
        watched: watched_files(&cfg),
        zooms: SiteZoom::load(),
        geometry: None,
        quit: false,
    };
    app.apply_config(cfg);
    if let Some((x, y, _, _)) = saved {
        app.wins[0].window.set_outer_position(tao::dpi::LogicalPosition::new(x, y));
    }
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
        app.download_tick(now);
        app.update_tick(now);
        let deadline =
            [app.unload().map(|_| app.next_check), app.flush_at, app.download_tick, app.update_at].into_iter().flatten().min();
        *control_flow = deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil);
        match event {
            // macOS : le menu s'installe une fois NSApp lancé (comme l'exemple tao de muda).
            Event::NewEvents(StartCause::Init) => {
                #[cfg(target_os = "macos")]
                app.menus.menu.init_for_nsapp();
            }
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. } => {
                if let Some(t) = app.wins.iter().position(|w| w.id() == window_id) {
                    app.close_window(t); // drop = fenêtre et webviews détruits
                }
                if app.quit {
                    app.on_exit();
                    *control_flow = ControlFlow::Exit;
                }
            }
            // ⌘Q passe par ici sans CloseRequested.
            Event::LoopDestroyed => app.on_exit(),
            Event::WindowEvent { window_id, event: WindowEvent::Focused(true), .. } => {
                app.focused = Some(window_id);
                if let Some(w) = app.wins.iter_mut().find(|w| w.id() == window_id) {
                    w.focused_at = Instant::now();
                }
                app.sync_menu();
                app.refresh_default_browser();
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
            // macOS : lien cliqué dans une autre app, fichier HTML ouvert avec Plume. Repassé par
            // la boucle, qui sait créer une fenêtre.
            Event::Opened { urls } => {
                let links = urls.iter().map(|u| u.to_string()).collect();
                let _ = app.shared.proxy.send_event(Ev(None, Msg::External(links)));
            }
            Event::WindowEvent { event: WindowEvent::ThemeChanged(_), .. } => {
                for w in &app.wins {
                    w.window.set_background_color(Some(bg_color(effective_theme(&w.window, app.cfg.theme), &app.cfg)));
                }
            }
            Event::UserEvent(Ev(win, msg)) => {
                app.handle(win, msg);
                if app.quit {
                    app.on_exit();
                    *control_flow = ControlFlow::Exit;
                    return;
                }
                // Nouvelle fenêtre (privée ou non) : premier onglet sur la page d'accueil, barre en saisie.
                // Ouverte pour des liens externes : sur ces liens, sans saisie.
                for (private, urls) in std::mem::take(&mut app.want_windows) {
                    let (id, edit) = (app.new_id(), urls.is_empty());
                    let mut urls = urls.into_iter();
                    let url = urls.next().unwrap_or_else(|| app.cfg.homepage.clone());
                    match create_window(target, &app.shared, &app.menus.menu, id, &url, private.then(Private::new)) {
                        Ok(mut w) => {
                            w.apply_theme(&app.cfg);
                            w.edit_on_ready = edit;
                            for url in urls {
                                let id = app.new_id();
                                w.open(&app.shared, id, &url);
                            }
                            w.window.set_visible(true);
                            w.window.set_focus();
                            app.focused = Some(w.id());
                            app.wins.push(w);
                            app.sync_menu();
                        }
                        Err(e) => eprintln!("plume: impossible d'ouvrir une nouvelle fenêtre : {e}"),
                    }
                }
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use crate::bar::js_str;
    use super::{ActiveDownload, Duration, Instant, PathBuf, progress};

    #[test]
    fn download_speed() {
        let t0 = Instant::now();
        let mut d = ActiveDownload {
            id: 1,
            url: String::new(),
            path: PathBuf::new(),
            win: None,
            origin: String::new(),
            private: false,
            received: 0,
            total: None,
            speed: 0.0,
            sampled: t0,
            cancelled: false,
        };
        d.update(progress::Sample { received: 1_000_000, total: Some(4_000_000) }, t0 + Duration::from_secs(1));
        assert_eq!((d.received, d.total, d.speed), (1_000_000, Some(4_000_000), 1_000_000.0));
        // Lissé : 0,7 × 1 Mo/s + 0,3 × 2 Mo/s ; le total reste connu si le relevé ne le redonne pas.
        d.update(progress::Sample { received: 3_000_000, total: None }, t0 + Duration::from_secs(2));
        assert_eq!((d.total, d.speed.round()), (Some(4_000_000), 1_300_000.0));
        // Relevés trop rapprochés : octets à jour, débit inchangé.
        d.update(progress::Sample { received: 3_100_000, total: None }, t0 + Duration::from_millis(2050));
        assert_eq!((d.received, d.speed.round()), (3_100_000, 1_300_000.0));
    }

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
            assert!(!crate::library::records(u, ""), "{u}");
        }
        assert_eq!(super::local_page("https://example.com/plume://settings"), None);
    }

    #[test]
    fn search_query_is_encoded() {
        let q = crate::bar::normalize("c'est 100% & ça?", "https://duckduckgo.com/?q={q}");
        assert_eq!(q, "https://duckduckgo.com/?q=c%27est%20100%25%20%26%20%C3%A7a%3F");
        let custom = "https://kagi.com/search?q={q}&r=fr";
        assert_eq!(crate::bar::normalize("a b", custom), "https://kagi.com/search?q=a%20b&r=fr");
        assert_eq!(crate::bar::engine_label(custom), "kagi.com");
        assert!(crate::bar::is_search_url("https://kagi.com/search?q=x&r=fr", custom));
        assert!(crate::bar::is_search_url("https://duckduckgo.com/?q=x", custom));
        assert!(!crate::library::records("https://kagi.com/search?q=x", custom));
    }

    #[test]
    fn bar_menu_messages() {
        use super::Msg;
        use crate::{bar::parse_ipc, config::Action, settings::Setting};
        assert!(matches!(parse_ipc("act:zoom_in"), Some(Msg::Action(Action::ZoomIn))));
        assert!(matches!(parse_ipc("act:new_private_window"), Some(Msg::Action(Action::NewPrivateWindow))));
        assert!(matches!(parse_ipc("act:new_window"), Some(Msg::Action(Action::NewWindow))));
        assert!(matches!(parse_ipc("dl-cancel:12"), Some(Msg::CancelDownload(12))));
        assert!(parse_ipc("dl-cancel:x").is_none());
        assert!(parse_ipc("act:rm -rf").is_none());
        assert!(matches!(parse_ipc("set:theme:dark"), Some(Msg::Settings(Setting::Theme(t))) if t == "dark"));
        assert!(matches!(parse_ipc("set:search:ecosia"), Some(Msg::Settings(Setting::Search(_)))));
        assert!(parse_ipc("set:theme:rose").is_none());
        assert!(matches!(parse_ipc("menu"), Some(Msg::MenuState(false))));
    }

    #[test]
    fn zoom_steps() {
        use crate::{config::Action, window::zoom_step};
        assert_eq!(zoom_step(1.0, Action::ZoomIn, 1.0), 1.1);
        assert_eq!(zoom_step(1.0, Action::ZoomOut, 1.0), 0.9);
        assert_eq!(zoom_step(3.0, Action::ZoomIn, 1.0), 3.0);
        assert_eq!(zoom_step(0.5, Action::ZoomOut, 1.0), 0.5);
        assert_eq!(zoom_step(1.75, Action::ZoomReset, 1.0), 1.0);
        assert_eq!(zoom_step(1.75, Action::ZoomReset, 1.25), 1.25); // default-zoom
    }

    #[test]
    fn appearance() {
        use crate::{config::Config, prefs::appearance_css};
        let (c, _) = Config::parse("dark-background = #000
font-family = Inter
show-new-tab-button = false
tab-align = center", &Config::default());
        let css = appearance_css(&c);
        assert!(css.starts_with(":root{--bar-h:40px;--font-size:12px;--tab-max:none;--tab-justify:center;--tab-gap:6px;--bar-pad:12px;--addr-pad:16px;--private:#8a869c;--font:Inter, "), "{css}");
        assert!(css.contains("@media (prefers-color-scheme: dark){:root{--bg:#000000;}}"), "{css}");
        assert!(!css.contains("light"), "{css}");
        assert!(css.ends_with("#new{display:none}"));
        let (spaced, _) = Config::parse("show-nav-buttons = false\ntab-gap = 0\nbar-padding = 20\naddress-bar-padding = 22", &Config::default());
        let spaced = appearance_css(&spaced);
        assert!(spaced.contains("--tab-gap:0px;--bar-pad:20px;--addr-pad:22px"), "{spaced}");
        assert!(spaced.contains("#back{display:none}#fwd{display:none}"), "{spaced}");
        assert_eq!(crate::prefs::html_escape("<b>&\""), "&lt;b&gt;&amp;&quot;");
        assert_eq!(crate::prefs::bg_color(tao::window::Theme::Dark, &c), (0, 0, 0, 255));
        assert_eq!(crate::prefs::bg_color(tao::window::Theme::Light, &c), (240, 240, 242, 255));
        // Clés de style : variables (hors valeurs par défaut), couleurs par thème, règles on/off.
        let (styled, _) = Config::parse("island-width = 900\nicon-size = 14\nlight-menu-background = #fafafa\nanimations = false\nbookmarks-align = center", &Config::default());
        let styled = appearance_css(&styled);
        assert!(styled.contains(";--island-w:900px;--marks-align:center}"), "{styled}");
        assert!(!styled.contains("--icon:"), "{styled}");
        assert!(styled.contains("@media (prefers-color-scheme: light){:root{--menu-bg:#fafafa;}}"), "{styled}");
        assert!(styled.ends_with("{transition:none!important;animation:none!important}"), "{styled}");
        // shadow = false : suggestions, menu ⋯ et îlot des téléchargements.
        let (flat, _) = Config::parse("shadow = false", &Config::default());
        assert!(appearance_css(&flat).contains("#list,#menu,#dlpanel{box-shadow:none!important}"));
    }

    #[test]
    fn unload_selection() {
        use crate::window::tabs_to_unload;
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
        use crate::{
            bar::{suggest_js, suggestions},
            bookmarks::Bookmark,
            history::History,
            window::Tab,
        };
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
        use crate::config::Config;
        let cfg = |max: usize| Config { suggestions_max: max, ..Config::default() };

        // Recherche : en premier, puis l'onglet ouvert (pas l'actif), puis l'historique sans doublon.
        let rows = suggestions("monde", &cfg(8), &tabs, 1, &[], &h, now);
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[0].0, "search");
        assert_eq!((rows[0].1.as_str(), rows[0].2.as_str()), ("monde", "Google"));
        assert_eq!(rows[0].3, "https://www.google.com/search?q=monde");
        assert_eq!((rows[1].0, rows[1].1.as_str(), rows[1].2.as_str(), rows[1].3.as_str()), ("tab", "lemonde.fr", "Le Monde", "0"));
        assert!(rows[2..].iter().all(|r| r.0 == "hist" && r.3 != "https://www.lemonde.fr/"));

        // Adresse : « Aller à » en premier, la recherche reste proposée.
        let rows = suggestions(" lemonde.fr ", &cfg(8), &tabs, 0, &[], &h, now);
        assert_eq!((rows[0].0, rows[0].1.as_str(), rows[0].3.as_str()), ("go", "lemonde.fr", "https://lemonde.fr"));
        assert_eq!((rows[1].0, rows[1].3.as_str()), ("search", "https://www.google.com/search?q=lemonde.fr"));
        assert!(suggestions("  ", &cfg(8), &tabs, 0, &[], &h, now).is_empty());
        // suggestions-max : la recherche d'abord, puis au plus ce nombre de lignes.
        assert_eq!(suggestions("monde", &cfg(3), &tabs, 1, &[], &h, now).len(), 3);
        assert_eq!(suggestions("monde", &cfg(1), &tabs, 1, &[], &h, now)[0].0, "search");

        // Favoris : après les onglets, avant l'historique, sans doublon dans l'historique.
        let marks = [
            Bookmark { name: "International".into(), url: "https://www.lemonde.fr/international/".into() },
            Bookmark { name: "Onglet déjà ouvert".into(), url: "https://news.example/".into() },
            Bookmark { name: "Autre".into(), url: "https://autre.example/".into() },
        ];
        let rows = suggestions("monde", &cfg(8), &tabs, 0, &marks, &h, now);
        let kinds: Vec<&str> = rows.iter().map(|r| r.0).collect();
        assert_eq!(&kinds[..3], ["search", "tab", "mark"]);
        assert_eq!((rows[2].1.as_str(), rows[2].2.as_str()), ("International", "lemonde.fr"));
        assert!(rows[3..].iter().all(|r| r.0 == "hist" && r.3 != "https://www.lemonde.fr/international/"));

        // Ordre et nombre par type, raccourci de recherche, domaines masqués.
        let mut c = cfg(8);
        c.suggest_order = ["history", "bookmarks", "tabs"];
        c.suggest_history = 1;
        c.suggest_tabs = 0;
        let kinds: Vec<&str> = suggestions("monde", &c, &tabs, 0, &marks, &h, now).iter().map(|r| r.0).collect();
        assert_eq!(kinds, ["search", "hist", "mark"]);
        c.shortcuts = vec![("yt".into(), "https://www.youtube.com/results?search_query={q}".into())];
        let rows = suggestions("yt monde", &c, &tabs, 0, &marks, &h, now);
        assert_eq!((rows[0].1.as_str(), rows[0].2.as_str()), ("monde", "youtube.com (yt)"));
        assert_eq!(rows[0].3, "https://www.youtube.com/results?search_query=monde");
        assert_eq!(crate::bar::resolve("YT chat noir", &c), "https://www.youtube.com/results?search_query=chat%20noir");
        assert_eq!(crate::bar::resolve("yt", &c), "https://www.google.com/search?q=yt");
        c.suggest_domain = false;
        let rows = suggestions("monde", &c, &tabs, 0, &marks, &h, now);
        assert!(rows.iter().filter(|r| r.0 != "search").all(|r| r.2.is_empty()));
        c.suggestions = false;
        assert!(suggestions("monde", &c, &tabs, 0, &marks, &h, now).is_empty());

        // Complétion en ligne : historique d'abord, sinon onglet ouvert ; rien pour une recherche.
        assert_eq!(crate::bar::inline_completion("lem", &tabs, &h, now).as_deref(), Some("onde.fr"));
        assert_eq!(crate::bar::inline_completion("news", &tabs, &h, now).as_deref(), Some(".example"));
        assert_eq!(crate::bar::inline_completion("le m", &tabs, &h, now), None);
        assert_eq!(crate::bar::inline_completion("lemonde.fr", &tabs, &h, now), None);

        // Titres de page échappés pour le JS.
        let js = suggest_js("a\"b", &[("hist", "</script>\"".into(), "x".into(), "u".into())], None);
        assert_eq!(js, r#"suggest("a\"b",[["hist","</script>\"","x","u"]],"")"#);
    }

    #[test]
    fn display_urls() {
        use crate::bar::display_url;
        assert_eq!(display_url("https://www.lemonde.fr/"), "lemonde.fr");
        assert_eq!(display_url("http://example.com"), "example.com");
        assert_eq!(display_url("https://www.20min.ch/fr/"), "20min.ch/fr/");
        assert_eq!(display_url("https://a.b/x?q=1"), "a.b/x?q=1");
        assert_eq!(display_url("file:///tmp/a.html"), "file:///tmp/a.html");
    }

    #[test]
    fn history_records() {
        let google = "https://www.google.com/search?q={q}";
        assert!(crate::library::records("https://example.com/", google));
        for url in ["plume://newtab", "http://plume.newtab/", "https://duckduckgo.com/?q=x", "file:///tmp/a.html"] {
            assert!(!crate::library::records(url, google), "{url}");
        }
    }
}
