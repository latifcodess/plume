//! Navigateur par défaut du système : état, demande, et bandeau sous la barre.
//!
//! macOS : NSWorkspace dit quelle app ouvre http et https, et demande le changement (macOS
//! affiche sa propre confirmation). Il faut une vraie Plume.app enregistrée par le système : un
//! binaire nu (cargo run) n'a pas d'identifiant, rien n'est alors proposé.
//! Windows, Linux : c'est à un installateur de déclarer Plume ; rien n'est proposé pour l'instant.

use crate::App;

/// Hauteur du bandeau, en px : la page est décalée d'autant.
const HEIGHT: f64 = 32.0;

/// Navigateur par défaut, vu par Plume.
#[derive(Default)]
pub(crate) struct State {
    /// Plume est-il le navigateur par défaut ? None : impossible à dire ou à demander ici.
    pub(crate) is: Option<bool>,
    /// Confirmation de macOS affichée : pas de seconde demande.
    pending: bool,
    /// Refusé (ou accepté) pendant cette session : plus de bandeau jusqu'au prochain lancement.
    closed: bool,
}

impl State {
    pub(crate) fn new() -> State {
        State { is: platform::is_default(), ..State::default() }
    }
}

/// Le bandeau doit-il être proposé ? (Par fenêtre : jamais en fenêtre privée.)
fn proposed(state: &State, check: bool) -> bool {
    check && !state.closed && state.is == Some(false)
}

impl App {
    /// Affiche ou retire le bandeau de chaque fenêtre (barre prête, non privée).
    pub(crate) fn sync_default_banner(&mut self) {
        let on = proposed(&self.default_browser, self.cfg.check_default_browser);
        for w in &mut self.wins {
            let height = if on && w.ready && w.private.is_none() { HEIGHT } else { 0.0 };
            if height != w.banner {
                w.banner = height;
                let _ = w.bar.evaluate_script(&format!("defaultBanner({height})"));
                w.relayout(self.cfg.bar_height);
            }
        }
    }

    /// Relit l'état (fenêtre revenue au premier plan : il a pu changer dans les Réglages Système).
    pub(crate) fn refresh_default_browser(&mut self) {
        let is = platform::is_default();
        if is != self.default_browser.is {
            self.default_browser.is = is;
            self.default_browser_changed();
        }
    }

    fn default_browser_changed(&mut self) {
        self.sync_default_banner();
        self.send_settings();
    }

    /// « Définir par défaut » (bandeau, réglages, menu ⋯).
    pub(crate) fn request_default_browser(&mut self) {
        if self.default_browser.is != Some(false) || self.default_browser.pending {
            return;
        }
        // Depuis le .dmg, ou déplacée par macOS dans un dossier temporaire (quarantaine) :
        // l'app ne serait pas retrouvée ensuite.
        if !platform::installed() {
            if let Some(t) = self.target(None) {
                self.wins[t].notice("Placez d'abord Plume dans le dossier Applications, puis relancez-le", true);
            }
            return;
        }
        self.default_browser.pending = platform::request("http", self.shared.proxy.clone());
    }

    /// Réponse de macOS pour `scheme`.
    pub(crate) fn default_browser_answer(&mut self, scheme: &'static str, result: Result<(), String>) {
        self.default_browser.pending = false;
        match result {
            // http accepté : macOS change en général https en même temps, sinon on le demande.
            Ok(()) if scheme == "http" && platform::is_default() != Some(true) => {
                self.default_browser.pending = platform::request("https", self.shared.proxy.clone());
                return;
            }
            Ok(()) => {
                self.default_browser.is = Some(true);
                if let Some(t) = self.target(None) {
                    self.wins[t].notice("Plume est votre navigateur par défaut", false);
                }
            }
            // Refusé dans la boîte de macOS : le bandeau revient au prochain lancement.
            Err(e) => {
                eprintln!("plume: navigateur par défaut inchangé : {e}");
                self.default_browser.is = platform::is_default();
            }
        }
        self.default_browser.closed = true;
        self.default_browser_changed();
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use objc2::{msg_send, sel};
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSBundle, NSError, NSString, NSURL};

    use crate::{Ev, Msg, Proxy};

    pub fn is_default() -> Option<bool> {
        let id = NSBundle::mainBundle().bundleIdentifier()?;
        let workspace = NSWorkspace::sharedWorkspace();
        let opens = |scheme: &str| {
            let url = NSURL::URLWithString(&NSString::from_str(&format!("{scheme}://example.com/")))?;
            let app = workspace.URLForApplicationToOpenURL(&url)?;
            NSBundle::bundleWithURL(&app)?.bundleIdentifier()
        };
        Some(["http", "https"].iter().all(|s| opens(s).is_some_and(|app| app == id)))
    }

    /// App à un emplacement durable : ni image disque, ni copie temporaire de macOS.
    pub fn installed() -> bool {
        let path = NSBundle::mainBundle().bundlePath().to_string();
        !path.starts_with("/Volumes/") && !path.contains("/AppTranslocation/")
    }

    /// Demande à macOS d'ouvrir `scheme` avec Plume ; la réponse arrive par la boucle
    /// (Msg::DefaultBrowser). `false` : rien n'a été demandé (macOS 11 : Réglages ouverts).
    pub fn request(scheme: &'static str, proxy: Proxy) -> bool {
        let workspace = NSWorkspace::sharedWorkspace();
        let known: bool = unsafe {
            msg_send![&*workspace, respondsToSelector: sel!(setDefaultApplicationAtURL:toOpenURLsWithScheme:completionHandler:)]
        };
        if !known {
            let _ = std::process::Command::new("/usr/bin/open").arg("x-apple.systempreferences:com.apple.preference.general").spawn();
            return false;
        }
        // Appelé par macOS sur un fil quelconque.
        let done = block2::RcBlock::new(move |error: *mut NSError| {
            let result = match unsafe { error.as_ref() } {
                None => Ok(()),
                Some(e) => Err(e.localizedDescription().to_string()),
            };
            let _ = proxy.send_event(Ev(None, Msg::DefaultBrowser(scheme, result)));
        });
        workspace.setDefaultApplicationAtURL_toOpenURLsWithScheme_completionHandler(
            &NSBundle::mainBundle().bundleURL(),
            &NSString::from_str(scheme),
            Some(&done),
        );
        true
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    pub fn is_default() -> Option<bool> {
        None
    }

    pub fn installed() -> bool {
        true
    }

    pub fn request(_: &'static str, _: crate::Proxy) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banner_rules() {
        let state = |is, closed| State { is, pending: false, closed };
        assert!(proposed(&state(Some(false), false), true));
        assert!(!proposed(&state(Some(false), false), false)); // « Ne plus demander »
        assert!(!proposed(&state(Some(false), true), true)); // refusé pendant cette session
        assert!(!proposed(&state(Some(true), false), true)); // déjà par défaut
        assert!(!proposed(&state(None, false), true)); // Windows, Linux, cargo run
    }
}
