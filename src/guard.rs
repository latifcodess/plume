//! Garde des pages internes : un site web ne peut jamais ouvrir une page plume://.
//!
//! Chaque onglet a sa garde, consultée par le gestionnaire de navigation de wry pour toute
//! navigation (page principale, cadres, redirections, liens, formulaires, window.location).
//! Une page interne ne s'ouvre que si :
//! - Plume l'a demandée lui-même (barre, menu, raccourci, bouton, onglet recréé) : `trust`
//!   pose un jeton juste avant le chargement, consommé par la décision suivante ;
//! - ou le document qui navigue est lui-même une page interne.

use std::cell::RefCell;

/// URL servie par Plume : schéma plume:, ou http(s)://plume.<nom>/ sous Windows, où wry sert
/// ainsi les protocoles personnalisés (toute adresse plume.* y est interceptée).
pub fn is_internal(url: &str) -> bool {
    let lc = url.trim_start().to_ascii_lowercase();
    lc.starts_with("plume:")
        || (cfg!(target_os = "windows") && (lc.starts_with("http://plume.") || lc.starts_with("https://plume.")))
}

/// Règle de décision : `origin` = document qui navigue (URL de l'onglet, ou cible déjà acceptée
/// d'une navigation en cours), `dest` = cible, `trusted` = demande venant de Plume.
pub fn allowed(origin: &str, dest: &str, trusted: bool) -> bool {
    !is_internal(dest) || trusted || is_internal(origin)
}

/// Jeton de confiance posé par Plume avant de lancer une navigation.
#[derive(Debug, PartialEq)]
pub enum Trust {
    /// Chargement de cette URL (load_url, with_url).
    Url(String),
    /// Précédent, suivant, recharger : la cible n'est pas connue à l'avance.
    Any,
}

#[derive(Default)]
pub struct Guard {
    /// Document qui navigue : dernière page validée (commit), ou cible web déjà acceptée, pour
    /// qu'une redirection serveur vers plume:// soit jugée d'après le site, pas d'après la page
    /// interne qu'on quitte.
    origin: RefCell<String>,
    trust: RefCell<Option<Trust>>,
}

impl Guard {
    /// Plume lance lui-même une navigation.
    pub fn trust(&self, t: Trust) {
        *self.trust.borrow_mut() = Some(t);
    }

    /// Une page est validée (début de chargement) : elle devient l'origine des navigations.
    pub fn committed(&self, url: &str) {
        *self.origin.borrow_mut() = url.to_owned();
    }

    /// Gestionnaire de navigation de wry : `true` = autorisée. Le jeton ne sert qu'une fois.
    pub fn decide(&self, dest: &str) -> bool {
        let trusted = match self.trust.borrow_mut().take() {
            Some(Trust::Any) => true,
            Some(Trust::Url(u)) => same_page(&u, dest),
            None => false,
        };
        let ok = allowed(&self.origin.borrow(), dest, trusted);
        if ok && !is_internal(dest) {
            *self.origin.borrow_mut() = dest.to_owned();
        }
        if !ok {
            eprintln!("plume: navigation vers {dest} refusée (page interne ouverte par un site)");
        }
        ok
    }
}

/// Même page, au « / » final et à la forme Windows près (plume://x ↔ http://plume.x/).
fn same_page(a: &str, b: &str) -> bool {
    let norm = |u: &str| {
        let u = u.to_ascii_lowercase();
        let u = u.strip_prefix("http://plume.").or_else(|| u.strip_prefix("https://plume.")).map_or(u.clone(), |r| format!("plume://{r}"));
        u.trim_end_matches('/').to_owned()
    };
    norm(a) == norm(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decision_origin_by_destination() {
        let web = [
            "https://evil.example/",
            "http://evil.example/",
            "data:text/html,<a href=plume://settings>",
            "file:///tmp/a.html",
            "about:blank",
            "",
            "javascript:alert(1)",
            "blob:https://evil.example/1",
        ];
        let internal = ["plume://settings", "plume://newtab", "PLUME://SETTINGS", "plume:settings", " plume://settings"];
        for o in web {
            for d in internal {
                assert!(!allowed(o, d, false), "{o} → {d}");
                assert!(allowed(o, d, true), "{o} → {d} demandé par Plume");
            }
            assert!(allowed(o, "https://other.example/", false), "{o}");
        }
        for o in ["plume://newtab", "plume://settings/"] {
            for d in internal {
                assert!(allowed(o, d, false), "{o} → {d}");
            }
            assert!(allowed(o, "https://example.com/", false));
        }
        // Forme Windows des pages internes.
        let win = cfg!(target_os = "windows");
        assert_eq!(!allowed("https://evil.example/", "http://plume.settings/", false), win);
        assert_eq!(allowed("http://plume.newtab/", "plume://settings", false), win);
        assert!(!allowed("http://plume.example.com.evil/", "plume://settings", false) || win);
    }

    #[test]
    fn guard_tokens() {
        let g = Guard::default();
        // Onglet neuf : seule la page demandée par Plume passe.
        assert!(!g.decide("plume://newtab"));
        g.trust(Trust::Url("plume://newtab".into()));
        assert!(g.decide("plume://newtab/"));
        g.committed("plume://newtab");
        // Depuis une page interne : tout passe ; une cible web devient l'origine…
        assert!(g.decide("plume://settings"));
        assert!(g.decide("https://evil.example/"));
        // … donc une redirection serveur vers plume:// est refusée avant même le commit.
        assert!(!g.decide("plume://settings"));
        g.committed("https://evil.example/");
        assert!(!g.decide("plume://newtab"));
        // Le jeton sert une fois, et seulement pour sa cible.
        g.trust(Trust::Url("plume://newtab".into()));
        assert!(!g.decide("plume://settings"));
        assert!(!g.decide("plume://newtab"));
        g.trust(Trust::Any);
        assert!(g.decide("plume://newtab"));
        assert!(!g.decide("plume://newtab"));
        assert!(same_page("http://plume.settings/", "plume://settings"));
    }
}
