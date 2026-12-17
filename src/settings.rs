//! Page de réglages plume://settings : messages IPC et vérification de leur origine. Chaque
//! changement est écrit dans config.txt (config::set_value) puis la configuration est relue
//! (prefs.rs).

/// Message envoyé par la page de réglages.
#[derive(Debug, PartialEq)]
pub enum Setting {
    /// Demande l'état actuel des réglages.
    Get,
    /// Moteur de recherche (nom de ENGINES, ou « custom » si search-url est réglée).
    Search(String),
    Adblock(bool),
    History(bool),
    /// Thème : system, light ou dark (menu de la barre).
    Theme(String),
    /// Délai de déchargement des onglets, en minutes (0 = jamais).
    UnloadAfter(u64),
    /// Retire un site des exceptions du bloqueur.
    Unallow(String),
    ClearHistory,
    /// Ouvre config.txt dans l'éditeur par défaut du système.
    OpenConfig,
    ReloadConfig,
    /// Faire de Plume le navigateur par défaut (macOS demande confirmation).
    DefaultBrowser,
    /// Bandeau « navigateur par défaut » au lancement (« Ne plus demander » = false).
    CheckDefaultBrowser(bool),
    /// Favori n° i : renommer, retirer, monter (true) ou descendre d'un cran.
    BookmarkRename(usize, String),
    BookmarkRemove(usize),
    BookmarkMove(usize, bool),
}

/// Délai de déchargement maximal accepté depuis la page (une semaine).
const MAX_UNLOAD_MIN: u64 = 7 * 24 * 60;

/// Lit un message de la page : `get`, `search:<moteur>`, `adblock:on|off`, `history:on|off`,
/// `unload:<minutes>`, `unallow:<domaine>`, `clear-history`, `open-config`, `reload-config`,
/// `default-browser`, `check-default-browser:on|off`, `bm-rename:<i>:<nom>`, `bm-remove:<i>`, `bm-up:<i>`, `bm-down:<i>`.
pub fn parse(body: &str) -> Option<Setting> {
    let (cmd, arg) = body.split_once(':').unwrap_or((body, ""));
    let on = |v: &str| match v {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    };
    Some(match cmd {
        "get" if arg.is_empty() => Setting::Get,
        "search" if arg == "custom" || crate::config::ENGINES.iter().any(|e| e.0 == arg) => Setting::Search(arg.into()),
        "adblock" => Setting::Adblock(on(arg)?),
        "history" => Setting::History(on(arg)?),
        "theme" if matches!(arg, "system" | "light" | "dark") => Setting::Theme(arg.into()),
        "unload" => Setting::UnloadAfter(arg.parse().ok().filter(|m| *m <= MAX_UNLOAD_MIN)?),
        "unallow" if !arg.is_empty() => Setting::Unallow(arg.into()),
        "clear-history" if arg.is_empty() => Setting::ClearHistory,
        "open-config" if arg.is_empty() => Setting::OpenConfig,
        "reload-config" if arg.is_empty() => Setting::ReloadConfig,
        "default-browser" if arg.is_empty() => Setting::DefaultBrowser,
        "check-default-browser" => Setting::CheckDefaultBrowser(on(arg)?),
        "bm-rename" => {
            let (i, name) = arg.split_once(':')?;
            Setting::BookmarkRename(i.parse().ok()?, name.into())
        }
        "bm-remove" => Setting::BookmarkRemove(arg.parse().ok()?),
        "bm-up" => Setting::BookmarkMove(arg.parse().ok()?, true),
        "bm-down" => Setting::BookmarkMove(arg.parse().ok()?, false),
        _ => return None,
    })
}

/// Seule la page de réglages peut lire ou modifier les réglages. `origin` est l'URL du document
/// qui a envoyé le message IPC, donnée par WebKit (frameInfo du message, donc celle du cadre
/// émetteur, pas de l'onglet) ou par WebView2 (Source) : plume://settings, ou
/// http://plume.settings/ sous Windows, où wry sert les protocoles personnalisés ainsi.
pub fn trusted_origin(origin: &str) -> bool {
    page_origin(origin, "settings")
}

/// `origin` est exactement la page interne plume://<page> (ou http://plume.<page>/ sous Windows).
pub fn page_origin(origin: &str, page: &str) -> bool {
    let rest = origin.strip_prefix("plume://").and_then(|r| r.strip_prefix(page)).or_else(|| {
        if cfg!(target_os = "windows") { origin.strip_prefix("http://plume.").and_then(|r| r.strip_prefix(page)) } else { None }
    });
    matches!(rest, Some("" | "/"))
}

/// État envoyé à la page.
pub struct State<'a> {
    /// Nom du moteur actuel (ENGINES ou « custom »).
    pub search: &'a str,
    /// URL de recherche personnalisée (search-url), vide si aucune.
    pub search_url: &'a str,
    /// Chemin de config.txt, affiché sous les boutons.
    pub config_path: String,
    pub adblock: bool,
    /// Plume est le navigateur par défaut ; None : impossible à demander ici.
    pub default_browser: Option<bool>,
    pub history: bool,
    pub entries: usize,
    pub unload_min: u64,
    pub allowed: Vec<String>,
    pub bookmarks: &'a [crate::bookmarks::Bookmark],
}

/// Moteurs proposés, `[nom,libellé],…` : ceux de ENGINES, plus le moteur personnalisé s'il y
/// a une search-url.
pub fn engines_js(search_url: &str) -> String {
    use crate::js_str;
    let mut engines: Vec<String> =
        crate::config::ENGINES.iter().map(|e| format!("[{},{}]", js_str(e.0), js_str(e.1))).collect();
    if !search_url.is_empty() {
        let host = crate::adblock::host(search_url).unwrap_or_default();
        engines.push(format!("[\"custom\",{}]", js_str(&format!("Personnalisé ({host})"))));
    }
    engines.join(",")
}

/// `true`, `false` ou `null`.
pub fn option_js(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "true",
        Some(false) => "false",
        None => "null",
    }
}

/// Appel `load({...})` pour la page de réglages (chaînes échappées par js_str).
pub fn state_js(s: &State) -> String {
    use crate::js_str;
    let allowed: Vec<String> = s.allowed.iter().map(|d| js_str(d)).collect();
    let bookmarks: Vec<String> = s.bookmarks.iter().map(|b| format!("[{},{}]", js_str(&b.name), js_str(&b.url))).collect();
    format!(
        "load({{search:{},engines:[{}],adblock:{},adblockAvailable:{},defaultBrowser:{},history:{},entries:{},unload:{},allowed:[{}],configPath:{},bookmarks:[{}]}})",
        js_str(s.search),
        engines_js(s.search_url),
        s.adblock,
        cfg!(target_os = "macos"),
        option_js(s.default_browser),
        s.history,
        s.entries,
        s.unload_min,
        allowed.join(","),
        js_str(&s.config_path),
        bookmarks.join(","),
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
        assert_eq!(parse("search:custom"), Some(Setting::Search("custom".into())));
        assert_eq!(parse("reload-config"), Some(Setting::ReloadConfig));
        assert_eq!(parse("adblock:off"), Some(Setting::Adblock(false)));
        assert_eq!(parse("history:on"), Some(Setting::History(true)));
        assert_eq!(parse("history:yes"), None);
        assert_eq!(parse("theme:dark"), Some(Setting::Theme("dark".into())));
        assert_eq!(parse("theme:rose"), None);
        assert_eq!(parse("unload:0"), Some(Setting::UnloadAfter(0)));
        assert_eq!(parse("unload:-1"), None);
        assert_eq!(parse("unload:99999999"), None);
        assert_eq!(parse("unallow:example.com"), Some(Setting::Unallow("example.com".into())));
        assert_eq!(parse("unallow:"), None);
        assert_eq!(parse("clear-history"), Some(Setting::ClearHistory));
        assert_eq!(parse("default-browser"), Some(Setting::DefaultBrowser));
        assert_eq!(parse("check-default-browser:off"), Some(Setting::CheckDefaultBrowser(false)));
        assert_eq!(parse("go:https://evil.example"), None);
        assert_eq!(parse("bm-rename:2:Le: Monde"), Some(Setting::BookmarkRename(2, "Le: Monde".into())));
        assert_eq!(parse("bm-rename:x:a"), None);
        assert_eq!(parse("bm-remove:0"), Some(Setting::BookmarkRemove(0)));
        assert_eq!(parse("bm-up:1"), Some(Setting::BookmarkMove(1, true)));
        assert_eq!(parse("bm-down:-1"), None);
    }

    #[test]
    fn state_is_escaped() {
        let js = state_js(&State {
            search: "duckduckgo",
            search_url: "",
            config_path: "/x".into(),
            adblock: true,
            default_browser: None,
            history: false,
            entries: 3,
            unload_min: 5,
            allowed: vec!["a\"b".into()],
            bookmarks: &[crate::bookmarks::Bookmark { name: "</script>".into(), url: "https://a.example".into() }],
        });
        assert!(js.starts_with(r#"load({search:"duckduckgo",engines:[["google","Google"],"#), "{js}");
        assert!(js.ends_with(r#"history:false,entries:3,unload:5,allowed:["a\"b"],configPath:"/x",bookmarks:[["</script>","https://a.example"]]})"#), "{js}");
    }
}
