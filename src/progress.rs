//! Progression et annulation des téléchargements, avec les API natives : wry ne signale que le
//! début et la fin. Tout passe par le chemin du fichier, seul lien commun entre wry et le moteur.
//!
//! - macOS : le `WKDownload` et son `NSProgress` (octets reçus, total), `cancel:`. wry garde le
//!   délégué du téléchargement et ne transmet pas l'objet : Plume enveloppe une fois la méthode
//!   du délégué de wry qui le reçoit (`download:decideDestinationUsingResponse:…`), le note,
//!   puis appelle la méthode d'origine, qui appelle le gestionnaire de début de Plume.
//! - Windows : un second gestionnaire `DownloadStarting` sur le webview WebView2 de wry garde
//!   l'opération (`BytesReceived`, `TotalBytesToReceive`, `Cancel`), retrouvée par son fichier.
//! - Sinon (ou si l'enveloppe n'a pas pu être posée) : taille du fichier sur le disque, sans
//!   total ni annulation.

use std::path::Path;

/// État d'un téléchargement à un instant donné.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub received: u64,
    /// Taille annoncée ; None si le serveur ne la donne pas.
    pub total: Option<u64>,
}

/// Octets reçus et total, ou à défaut la taille actuelle du fichier.
pub fn sample(path: &Path) -> Option<Sample> {
    platform::sample(path).or_else(|| std::fs::metadata(path).ok().map(|m| Sample { received: m.len(), total: None }))
}

/// Demande l'annulation au moteur. false : pas possible (pas d'objet natif pour ce fichier).
pub fn cancel(path: &Path) -> bool {
    platform::cancel(path)
}

/// Téléchargement terminé : l'objet natif n'est plus gardé.
pub fn forget(path: &Path) {
    platform::forget(path);
}

#[cfg(target_os = "macos")]
pub use platform::{install, started};

#[cfg(target_os = "windows")]
pub use platform::watch;

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::{cell::RefCell, path::PathBuf, sync::OnceLock};

    use objc2::{
        rc::Retained,
        runtime::{AnyClass, AnyObject, Imp, Sel},
        sel,
    };
    use objc2_foundation::NSProgressReporting;
    use objc2_web_kit::WKDownload;

    thread_local! {
        /// Téléchargement dont wry décide la destination, le temps de l'appel.
        static CURRENT: RefCell<Option<Retained<WKDownload>>> = const { RefCell::new(None) };
        /// Téléchargements en cours, par fichier.
        static ACTIVE: RefCell<Vec<(PathBuf, Retained<WKDownload>)>> = const { RefCell::new(Vec::new()) };
    }

    /// Méthode d'origine du délégué de wry.
    static ORIGINAL: OnceLock<Imp> = OnceLock::new();

    type Decide = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut WKDownload, *mut AnyObject, *mut AnyObject, *mut AnyObject);

    unsafe extern "C-unwind" fn decide(
        this: *mut AnyObject,
        cmd: Sel,
        download: *mut WKDownload,
        response: *mut AnyObject,
        name: *mut AnyObject,
        handler: *mut AnyObject,
    ) {
        // SAFETY : objet valide le temps de l'appel (argument de la méthode Objective-C).
        CURRENT.with(|c| *c.borrow_mut() = unsafe { Retained::retain(download) });
        if let Some(original) = ORIGINAL.get() {
            // SAFETY : même signature que la méthode remplacée (sélecteur identique).
            let original: Decide = unsafe { std::mem::transmute::<Imp, Decide>(*original) };
            unsafe { original(this, cmd, download, response, name, handler) };
        }
        CURRENT.with(|c| c.borrow_mut().take());
    }

    /// Pose l'enveloppe, une seule fois, dès que wry a créé sa classe de délégué (après la
    /// création d'un premier webview). Sans la classe ou la méthode attendues (autre version de
    /// wry), rien n'est changé : la progression vient alors de la taille du fichier.
    pub fn install() {
        static TRIED: std::sync::Once = std::sync::Once::new();
        TRIED.call_once(wrap);
    }

    fn wrap() {
        let unavailable = || eprintln!("plume: progression des téléchargements indisponible (délégué de wry inattendu)");
        let Some(class) = AnyClass::get(c"WryDownloadDelegate") else { return unavailable() };
        let Some(method) = class.instance_method(sel!(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:)) else {
            return unavailable();
        };
        // 4 arguments objets après self et _cmd, rien en retour : « v@:@@@@ ».
        if method.return_type().to_str() != Ok("v") || method.arguments_count() != 6 {
            return unavailable();
        }
        // SAFETY : signature vérifiée ci-dessus ; l'ancienne implémentation est gardée et appelée.
        let ours: Imp = unsafe { std::mem::transmute::<Decide, Imp>(decide) };
        let original = unsafe { method.set_implementation(ours) };
        let _ = ORIGINAL.set(original);
    }

    /// Appelé par le gestionnaire de début de Plume (pendant l'appel de wry) : le téléchargement
    /// en cours de décision est noté avec son fichier.
    pub fn started(path: &Path) {
        if let Some(d) = CURRENT.with(|c| c.borrow_mut().take()) {
            ACTIVE.with(|a| a.borrow_mut().push((path.to_owned(), d)));
        }
    }

    fn with<T>(path: &Path, f: impl FnOnce(&WKDownload) -> T) -> Option<T> {
        ACTIVE.with(|a| a.borrow().iter().find(|(p, _)| p == path).map(|(_, d)| f(d)))
    }

    pub fn sample(path: &Path) -> Option<Sample> {
        with(path, |d| {
            let p = d.progress();
            let (done, total) = (p.completedUnitCount(), p.totalUnitCount());
            Sample { received: done.max(0) as u64, total: (total > 0).then_some(total as u64) }
        })
    }

    pub fn cancel(path: &Path) -> bool {
        with(path, |d| unsafe { d.cancel(None) }).is_some()
    }

    pub fn forget(path: &Path) {
        ACTIVE.with(|a| a.borrow_mut().retain(|(p, _)| p != path));
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use std::cell::RefCell;

    use webview2_com::{
        DownloadStartingEventHandler,
        Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_DOWNLOAD_STATE, COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS, ICoreWebView2_4, ICoreWebView2DownloadOperation,
        },
        take_pwstr,
    };
    use windows::core::{Interface, PWSTR};
    use wry::{WebView, WebViewExtWindows};

    thread_local! {
        /// Opérations de téléchargement en cours (tous les webviews).
        static OPS: RefCell<Vec<ICoreWebView2DownloadOperation>> = const { RefCell::new(Vec::new()) };
    }

    /// Second gestionnaire DownloadStarting (celui de wry choisit le fichier) : garde l'opération.
    /// Le gestionnaire vit avec le webview : rien à retirer.
    pub fn watch(view: &WebView) {
        let handler = DownloadStartingEventHandler::create(Box::new(|_, args| {
            if let Some(op) = args.and_then(|a| unsafe { a.DownloadOperation() }.ok()) {
                OPS.with(|o| o.borrow_mut().push(op));
            }
            Ok(())
        }));
        let mut token = 0i64;
        let added = view.webview().cast::<ICoreWebView2_4>().and_then(|w| unsafe { w.add_DownloadStarting(&handler, &mut token) });
        if let Err(e) = added {
            eprintln!("plume: progression des téléchargements indisponible : {e}");
        }
    }

    fn file(op: &ICoreWebView2DownloadOperation) -> Option<String> {
        let mut p = PWSTR::null();
        unsafe { op.ResultFilePath(&mut p) }.ok()?;
        Some(take_pwstr(p))
    }

    fn running(op: &ICoreWebView2DownloadOperation) -> bool {
        let mut s = COREWEBVIEW2_DOWNLOAD_STATE::default();
        unsafe { op.State(&mut s) }.is_ok() && s == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS
    }

    fn with<T>(path: &Path, f: impl FnOnce(&ICoreWebView2DownloadOperation) -> T) -> Option<T> {
        OPS.with(|o| {
            let mut o = o.borrow_mut();
            o.retain(running); // terminées, annulées ou interrompues : plus rien à suivre
            o.iter().find(|op| file(op).is_some_and(|f| Path::new(&f) == path)).map(f)
        })
    }

    pub fn sample(path: &Path) -> Option<Sample> {
        with(path, |op| {
            let (mut done, mut total) = (0i64, 0i64);
            let _ = unsafe { op.BytesReceived(&mut done) };
            let _ = unsafe { op.TotalBytesToReceive(&mut total) };
            Sample { received: done.max(0) as u64, total: (total > 0).then_some(total as u64) }
        })
    }

    pub fn cancel(path: &Path) -> bool {
        with(path, |op| unsafe { op.Cancel() }.is_ok()).unwrap_or(false)
    }

    pub fn forget(path: &Path) {
        OPS.with(|o| o.borrow_mut().retain(|op| running(op) && file(op).is_none_or(|f| Path::new(&f) != path)));
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    use super::*;

    pub fn sample(_: &Path) -> Option<Sample> {
        None
    }

    pub fn cancel(_: &Path) -> bool {
        false
    }

    pub fn forget(_: &Path) {}
}
