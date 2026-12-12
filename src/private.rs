//! Navigation privée : ce que garde une fenêtre privée (exceptions temporaires du bloqueur,
//! stockage web propre à la fenêtre sur macOS).

use std::rc::Rc;

use crate::adblock::{self, Temp};

/// Fenêtre privée : rien d'écrit sur le disque (ni historique, ni allowlist.txt, ni données
/// des sites), exceptions du bloqueur gardées le temps de la fenêtre.
pub(crate) struct Private {
    pub(crate) allow: Temp,
    /// macOS : magasin de données non persistant (cookies, cache, stockage local) partagé par
    /// les onglets de la fenêtre, oublié quand elle se ferme. Sous Windows, WebView2 partage
    /// une session InPrivate entre ses webviews privés.
    #[cfg(target_os = "macos")]
    pub(crate) store: objc2::rc::Retained<objc2_web_kit::WKWebsiteDataStore>,
}

impl Private {
    pub(crate) fn new() -> Private {
        Private {
            allow: Rc::new(std::cell::RefCell::new(adblock::Allowlist::parse("", None))),
            #[cfg(target_os = "macos")]
            store: unsafe {
                objc2_web_kit::WKWebsiteDataStore::nonPersistentDataStore(objc2::MainThreadMarker::new().expect("fil principal"))
            },
        }
    }
}
