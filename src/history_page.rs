//! Page d'historique plume://history : messages IPC (origine vérifiée comme pour
//! plume://settings) et état envoyé à la page.

use crate::{bar::js_str, history::Entry};

/// Message envoyé par la page d'historique.
#[derive(Debug, PartialEq)]
pub enum Command {
    /// Demande la liste des pages.
    Get,
    /// Supprime ces pages (URL exactes).
    Remove(Vec<String>),
    /// Supprime toutes les pages d'un domaine et de ses sous-domaines.
    Forget(String),
    /// Supprime les pages visitées depuis cet instant (secondes Unix).
    ClearSince(u64),
    ClearAll,
}

/// Seule la page plume://history peut lire ou modifier l'historique par ce canal.
pub fn trusted_origin(origin: &str) -> bool {
    crate::settings::page_origin(origin, "history")
}

/// Lit un message : `get`, `remove:<url>\n<url>…`, `forget:<domaine>`, `clear-since:<s>`,
/// `clear-all`.
pub fn parse(body: &str) -> Option<Command> {
    let (cmd, arg) = body.split_once(':').unwrap_or((body, ""));
    Some(match cmd {
        "get" if arg.is_empty() => Command::Get,
        "remove" => {
            let urls: Vec<String> = arg.lines().filter(|u| !u.is_empty()).map(str::to_owned).collect();
            if urls.is_empty() {
                return None;
            }
            Command::Remove(urls)
        }
        "forget" if !arg.is_empty() && !arg.contains(['/', ' ']) => Command::Forget(arg.to_ascii_lowercase()),
        "clear-since" => Command::ClearSince(arg.parse().ok()?),
        "clear-all" if arg.is_empty() => Command::ClearAll,
        _ => return None,
    })
}

/// La page `e` est-elle concernée par la commande (suppression) ?
pub fn matches(cmd: &Command, e: &Entry) -> bool {
    match cmd {
        Command::Get => false,
        Command::Remove(urls) => urls.contains(&e.url),
        Command::Forget(host) => e.host() == host || e.host().ends_with(&format!(".{host}")),
        Command::ClearSince(t) => e.last >= *t,
        Command::ClearAll => true,
    }
}

/// Appel `load({entries:[[url,titre,domaine,visite]…],private})` pour la page.
pub fn state_js(entries: &[&Entry], private: bool) -> String {
    let rows: Vec<String> = entries
        .iter()
        .map(|e| format!("[{},{},{},{}]", js_str(&e.url), js_str(&e.title), js_str(e.host()), e.last))
        .collect();
    format!("load({{entries:[{}],private:{private}}})", rows.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::History;

    #[test]
    fn only_the_history_page_is_trusted() {
        assert!(trusted_origin("plume://history"));
        assert!(trusted_origin("plume://history/"));
        for bad in ["plume://settings", "plume://historyx", "https://evil.example/plume://history", "plume://history?x", ""] {
            assert!(!trusted_origin(bad), "{bad}");
        }
        assert!(!crate::settings::trusted_origin("plume://history"));
    }

    #[test]
    fn commands() {
        assert_eq!(parse("get"), Some(Command::Get));
        assert_eq!(parse("remove:https://a.example/\nhttps://b.example/x?y=1"), Some(Command::Remove(vec!["https://a.example/".into(), "https://b.example/x?y=1".into()])));
        assert_eq!(parse("remove:"), None);
        assert_eq!(parse("forget:Example.COM"), Some(Command::Forget("example.com".into())));
        assert_eq!(parse("forget:a/b"), None);
        assert_eq!(parse("clear-since:1700000000"), Some(Command::ClearSince(1_700_000_000)));
        assert_eq!(parse("clear-since:x"), None);
        assert_eq!(parse("clear-all"), Some(Command::ClearAll));
        assert_eq!(parse("go:https://x"), None);
    }

    #[test]
    fn removal() {
        let mut h = History::parse("", None);
        h.visit("https://www.example.com/a", "A", 100);
        h.visit("https://news.example.com/b", "B", 200);
        h.visit("https://other.example/c", "C", 300);
        h.visit("https://notexample.com/d", "D", 400);
        assert_eq!(h.remove_where(|e| matches(&Command::Forget("example.com".into()), e)), 2);
        assert!(h.search("example.com", 8, 400).iter().all(|e| e.url.contains("notexample")));
        assert_eq!(h.remove_where(|e| matches(&Command::ClearSince(350), e)), 1);
        assert_eq!(h.recent().iter().map(|e| e.url.as_str()).collect::<Vec<_>>(), ["https://other.example/c"]);
        assert_eq!(h.remove_where(|e| matches(&Command::Remove(vec!["https://other.example/c".into()]), e)), 1);
        assert_eq!(h.len(), 0);
        let js = state_js(&[], true);
        assert_eq!(js, "load({entries:[],private:true})");
    }
}
