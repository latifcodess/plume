//! Page de réglages plume://settings : messages IPC, vérification de leur origine, écriture
//! de config.txt. L'application des réglages se fait dans la boucle d'événements (main.rs).

/// Message envoyé par la page de réglages.
#[derive(Debug, PartialEq)]
pub enum Setting {
    /// Demande l'état actuel des réglages.
    Get,
    /// Moteur de recherche (nom de ENGINES).
    Search(String),
    Adblock(bool),
    History(bool),
    /// Délai de déchargement des onglets, en minutes (0 = jamais).
    UnloadAfter(u64),
    /// Retire un site des exceptions du bloqueur.
    Unallow(String),
    ClearHistory,
}

/// Délai de déchargement maximal accepté depuis la page (une semaine).
const MAX_UNLOAD_MIN: u64 = 7 * 24 * 60;

/// Lit un message de la page : `get`, `search:<moteur>`, `adblock:on|off`, `history:on|off`,
/// `unload:<minutes>`, `unallow:<domaine>`, `clear-history`.
pub fn parse(body: &str) -> Option<Setting> {
    let (cmd, arg) = body.split_once(':').unwrap_or((body, ""));
    let on = |v: &str| match v {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    };
    Some(match cmd {
        "get" if arg.is_empty() => Setting::Get,
        "search" if crate::ENGINES.iter().any(|e| e.0 == arg) => Setting::Search(arg.into()),
        "adblock" => Setting::Adblock(on(arg)?),
        "history" => Setting::History(on(arg)?),
        "unload" => Setting::UnloadAfter(arg.parse().ok().filter(|m| *m <= MAX_UNLOAD_MIN)?),
        "unallow" if !arg.is_empty() => Setting::Unallow(arg.into()),
        "clear-history" if arg.is_empty() => Setting::ClearHistory,
        _ => return None,
    })
}

/// Seule la page de réglages peut lire ou modifier les réglages. `origin` est l'URL du document
/// qui a envoyé le message IPC, donnée par WebKit (frameInfo du message, donc celle du cadre
/// émetteur, pas de l'onglet) ou par WebView2 (Source) : plume://settings, ou
/// http://plume.settings/ sous Windows, où wry sert les protocoles personnalisés ainsi.
pub fn trusted_origin(origin: &str) -> bool {
    let rest = origin.strip_prefix("plume://settings").or_else(|| {
        if cfg!(target_os = "windows") { origin.strip_prefix("http://plume.settings") } else { None }
    });
    matches!(rest, Some("" | "/"))
}

/// Remplace la valeur de `key` dans le texte de config.txt : la première ligne `key = …` est
/// réécrite, les suivantes (ignorées de toute façon, la dernière l'emportant) sont retirées.
/// Les commentaires et les lignes inconnues restent tels quels ; la ligne est ajoutée à la fin
/// si elle manque.
pub fn set_config_value(text: &str, key: &str, value: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut done = false;
    for line in text.lines() {
        let is_key = !line.trim_start().starts_with('#') && line.split_once('=').is_some_and(|(k, _)| k.trim() == key);
        if !is_key {
            out.push(line.to_owned());
        } else if !done {
            out.push(format!("{key} = {value}"));
            done = true;
        }
    }
    if !done {
        out.push(format!("{key} = {value}"));
    }
    let mut text = out.join("\n");
    text.push('\n');
    text
}

/// Écrit `key = value` dans config.txt (créé au besoin).
pub fn save_config(path: Option<&std::path::Path>, key: &str, value: &str) {
    let Some(path) = path else { return };
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|_| std::fs::write(path, set_config_value(&text, key, value)));
    if let Err(e) = written {
        eprintln!("plume: impossible d'écrire {} : {e}", path.display());
    }
}

/// État envoyé à la page.
pub struct State<'a> {
    /// Préfixe de requête du moteur actuel.
    pub search: &'a str,
    pub adblock: bool,
    pub history: bool,
    pub entries: usize,
    pub unload_min: u64,
    pub allowed: Vec<String>,
}

/// Appel `load({...})` pour la page de réglages (chaînes échappées par js_str).
pub fn state_js(s: &State) -> String {
    use crate::js_str;
    let engines: Vec<String> =
        crate::ENGINES.iter().map(|e| format!("[{},{}]", js_str(e.0), js_str(e.1))).collect();
    let current = crate::ENGINES.iter().find(|e| e.2 == s.search).map_or("", |e| e.0);
    let allowed: Vec<String> = s.allowed.iter().map(|d| js_str(d)).collect();
    format!(
        "load({{search:{},engines:[{}],adblock:{},adblockAvailable:{},history:{},entries:{},unload:{},allowed:[{}]}})",
        js_str(current),
        engines.join(","),
        s.adblock,
        cfg!(target_os = "macos"),
        s.history,
        s.entries,
        s.unload_min,
        allowed.join(","),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_settings_page_is_trusted() {
        for ok in ["plume://settings", "plume://settings/"] {
            assert!(trusted_origin(ok), "{ok}");
        }
        assert_eq!(trusted_origin("http://plume.settings/"), cfg!(target_os = "windows"));
        for bad in [
            "https://evil.example/",
            "https://evil.example/plume://settings",
            "plume://settings.evil.example/",
            "plume://settings/../newtab",
            "plume://settings?x=1",
            "plume://settings#x",
            "plume://settingsx",
            "plume://newtab",
            "http://plume.settings.evil.example/",
            "https://plume.settings/",
            "PLUME://SETTINGS",
            "about:blank",
            "data:text/html,plume://settings",
            "",
        ] {
            assert!(!trusted_origin(bad), "{bad}");
        }
    }

    #[test]
    fn messages() {
        assert_eq!(parse("get"), Some(Setting::Get));
        assert_eq!(parse("search:brave"), Some(Setting::Search("brave".into())));
        assert_eq!(parse("search:bing"), None);
        assert_eq!(parse("adblock:off"), Some(Setting::Adblock(false)));
        assert_eq!(parse("history:on"), Some(Setting::History(true)));
        assert_eq!(parse("history:yes"), None);
        assert_eq!(parse("unload:0"), Some(Setting::UnloadAfter(0)));
        assert_eq!(parse("unload:-1"), None);
        assert_eq!(parse("unload:99999999"), None);
        assert_eq!(parse("unallow:example.com"), Some(Setting::Unallow("example.com".into())));
        assert_eq!(parse("unallow:"), None);
        assert_eq!(parse("clear-history"), Some(Setting::ClearHistory));
        assert_eq!(parse("go:https://evil.example"), None);
    }

    #[test]
    fn config_keeps_comments_and_unknown_lines() {
        let text = "# mon réglage\nsearch = google\nfoo = bar\n  # search = brave\nsearch=ecosia\n";
        assert_eq!(
            set_config_value(text, "search", "duckduckgo"),
            "# mon réglage\nsearch = duckduckgo\nfoo = bar\n  # search = brave\n"
        );
        assert_eq!(set_config_value("foo = bar", "history", "off"), "foo = bar\nhistory = off\n");
        assert_eq!(set_config_value("", "unload_after", "0"), "unload_after = 0\n");
    }

    #[test]
    fn state_is_escaped() {
        let js = state_js(&State {
            search: "https://duckduckgo.com/?q=",
            adblock: true,
            history: false,
            entries: 3,
            unload_min: 5,
            allowed: vec!["a\"b".into()],
        });
        assert!(js.starts_with(r#"load({search:"duckduckgo",engines:[["google","Google"],"#), "{js}");
        assert!(js.ends_with(r#"history:false,entries:3,unload:5,allowed:["a\"b"]})"#), "{js}");
    }
}
