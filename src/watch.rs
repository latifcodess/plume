//! Historique de navigation d'un onglet : les flèches précédent/suivant et l'URL suivent aussi
//! les navigations sans chargement (history.pushState, fréquent dans les applications web),
//! qui ne déclenchent aucun événement de chargement.
//!
//! macOS : KVO sur canGoBack, canGoForward et URL du WKWebView. Windows : événement
//! HistoryChanged de WebView2. Ailleurs : rien (mise à jour aux chargements seulement).
//! Chaque changement envoie `Msg::History(id)`.

use wry::WebView;

use crate::{Ev, Msg, Proxy};

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::ffi::c_void;

    use objc2::{
        DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
        rc::Retained,
        runtime::{AnyObject, NSObject},
    };
    use objc2_foundation::{NSKeyValueObservingOptions, NSObjectNSKeyValueObserverRegistration, NSString};
    use wry::WebViewExtMacOS;

    /// Propriétés observées du WKWebView.
    const KEYS: [&str; 3] = ["canGoBack", "canGoForward", "URL"];

    pub struct Ivars {
        id: u32,
        proxy: Proxy,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "PlumeHistoryObserver"]
        #[ivars = Ivars]
        pub struct Observer;

        impl Observer {
            #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
            fn observe(&self, _key: Option<&NSString>, _object: Option<&AnyObject>, _change: Option<&AnyObject>, _context: *mut c_void) {
                let ivars = self.ivars();
                let _ = ivars.proxy.send_event(Ev(None, Msg::History(ivars.id)));
            }
        }
    );

    /// Observation en cours ; retirée quand l'onglet perd son webview (drop), avant que
    /// l'observateur ne disparaisse.
    pub struct Watch {
        view: Retained<NSObject>,
        observer: Retained<Observer>,
    }

    pub fn watch(view: &WebView, proxy: &Proxy, id: u32) -> Option<Watch> {
        let mtm = MainThreadMarker::new()?;
        let observer = Observer::alloc(mtm).set_ivars(Ivars { id, proxy: proxy.clone() });
        let observer: Retained<Observer> = unsafe { msg_send![super(observer), init] };
        let view: Retained<NSObject> = Retained::into_super(Retained::into_super(Retained::into_super(Retained::into_super(view.webview()))));
        for key in KEYS {
            unsafe {
                view.addObserver_forKeyPath_options_context(
                    &observer,
                    &NSString::from_str(key),
                    NSKeyValueObservingOptions::New,
                    std::ptr::null_mut(),
                )
            };
        }
        Some(Watch { view, observer })
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            for key in KEYS {
                unsafe { self.view.removeObserver_forKeyPath(&self.observer, &NSString::from_str(key)) };
            }
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use webview2_com::HistoryChangedEventHandler;
    use wry::WebViewExtWindows;

    /// Le gestionnaire vit avec le webview WebView2 : rien à retirer.
    pub struct Watch;

    pub fn watch(view: &WebView, proxy: &Proxy, id: u32) -> Option<Watch> {
        let proxy = proxy.clone();
        let handler = HistoryChangedEventHandler::create(Box::new(move |_, _| {
            let _ = proxy.send_event(Ev(None, Msg::History(id)));
            Ok(())
        }));
        let mut token = 0i64;
        unsafe { view.webview().add_HistoryChanged(&handler, &mut token) }.ok()?;
        Some(Watch)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    use super::*;

    pub struct Watch;

    pub fn watch(_view: &WebView, _proxy: &Proxy, _id: u32) -> Option<Watch> {
        None
    }
}

pub use platform::{Watch, watch};
