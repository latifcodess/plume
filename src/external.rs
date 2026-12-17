//! Liens venus de l'extérieur : envoyés par le système (Event::Opened de tao : clic dans une
//! autre app, fichier HTML ouvert avec Plume) ou par la ligne de commande (`plume <url>`).
//!
//! Même règle que pour les sites : jamais une page interne plume://. `accept` est le seul passage
//! vers un onglet, et n'accepte que http, https et les fichiers HTML locaux.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use url::Url;

use crate::{App, guard, window::load};

/// Fichiers ouverts par Plume (CFBundleDocumentTypes d'Info.plist).
const HTML: &[&str] = &["html", "htm", "xhtml", "xht"];

/// Nombre maximal d'adresses ouvertes d'un coup.
const MAX: usize = 20;

/// Au lancement, un lien reçu dans ce délai remplace la page d'accueil (macOS l'envoie juste
/// après le démarrage, pas dans les arguments).
const AT_LAUNCH: Duration = Duration::from_secs(5);

fn is_html(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| HTML.contains(&ext.to_ascii_lowercase().as_str()))
}

/// Adresse externe acceptée, normalisée ; None pour tout le reste (plume:, javascript:, data:,
/// about:, autres fichiers…).
pub(crate) fn accept(input: &str) -> Option<String> {
    let url = Url::parse(input.trim()).ok()?;
    let ok = match url.scheme() {
        // http://plume.<page>/ : adresse des pages internes sous Windows (même avec user@).
        "http" | "https" => {
            let host = url.host_str()?;
            !(cfg!(target_os = "windows") && host.starts_with("plume."))
        }
        "file" => url.host_str().is_none_or(str::is_empty) && is_html(url.path()),
        _ => false,
    };
    let url = encode(url.as_str());
    (ok && !guard::is_internal(&url)).then_some(url)
}

/// Encode ce que la norme du web tolère mais que NSURL peut refuser (wry s'arrêterait net).
fn encode(url: &str) -> String {
    let bytes = url.as_bytes();
    let mut out = String::with_capacity(url.len());
    for (i, &b) in bytes.iter().enumerate() {
        let lone_percent = b == b'%' && !bytes.get(i + 1..i + 3).is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit));
        if lone_percent || b <= b' ' || b >= 0x7f || b"|^{}`\"<>\\".contains(&b) {
            out.push_str(&format!("%{b:02X}"));
        } else {
            out.push(b as char);
        }
    }
    out
}

/// Argument de la ligne de commande : adresse complète, fichier HTML existant, ou adresse sans
/// « https:// » (exemple.com/page, localhost:8080).
fn from_arg(arg: &str) -> Option<String> {
    if arg.contains("://") {
        return accept(arg);
    }
    if is_html(arg) && Path::new(arg).is_file() {
        let path = std::path::absolute(arg).ok()?;
        return accept(Url::from_file_path(path).ok()?.as_str());
    }
    // « schéma:… » (javascript:, plume:…) refusé ; « hôte:port » accepté.
    let port = arg.split_once(':').is_none_or(|(_, rest)| rest.starts_with(|c: char| c.is_ascii_digit()));
    let host = arg.split(['/', '?', '#', ':']).next().unwrap_or("");
    let address = port && !arg.contains(char::is_whitespace) && (host.contains('.') || host == "localhost");
    // Serveur local de développement : rarement en HTTPS.
    let scheme = if matches!(host, "localhost" | "127.0.0.1") { "http" } else { "https" };
    address.then(|| accept(&format!("{scheme}://{arg}"))).flatten()
}

/// Adresses de la ligne de commande (sans le nom du programme). Options ignorées ; un argument
/// qui n'est pas une adresse est signalé dans le terminal.
pub(crate) fn from_args(args: impl Iterator<Item = String>) -> Vec<String> {
    let mut urls = Vec::new();
    let mut args = args;
    while let Some(arg) = args.next() {
        if arg == "--wait-pid" {
            args.next(); // son numéro de processus
        } else if !arg.starts_with('-') {
            match from_arg(&arg) {
                Some(url) => urls.push(url),
                None => eprintln!("plume: « {arg} » ignoré (adresse http(s) ou fichier HTML attendu)"),
            }
        }
    }
    urls
}

impl App {
    /// Ouvre des liens externes en nouveaux onglets de la dernière fenêtre normale passée au
    /// premier plan, sinon dans une nouvelle fenêtre : jamais dans une fenêtre privée. Liste
    /// vide : Plume passe seulement au premier plan.
    pub(crate) fn open_external(&mut self, links: &[String]) {
        let mut urls: Vec<String> = links
            .iter()
            .filter_map(|l| {
                let url = accept(l);
                if url.is_none() {
                    eprintln!("plume: lien externe refusé : {l}");
                }
                url
            })
            .take(MAX)
            .collect();
        let target = if urls.is_empty() {
            self.target(None)
        } else {
            latest_normal(self.wins.iter().map(|w| (w.private.is_some(), w.focused_at)))
        };
        let Some(mut t) = target else {
            // Fenêtre déjà demandée par un lien précédent, pas encore créée : même fenêtre.
            match self.want_windows.iter_mut().find(|(private, waiting)| !private && !waiting.is_empty()) {
                Some((_, waiting)) => waiting.append(&mut urls),
                None => self.want_windows.push((false, urls)),
            }
            return;
        };
        // Plume vient de démarrer à cause de ce lien : il remplace la page d'accueil.
        if !urls.is_empty()
            && let Some((id, at)) = self.launch.take()
            && at.elapsed() < AT_LAUNCH
            && let Some((w, i)) = self.find_tab(id)
        {
            let url = urls.remove(0);
            let tab = &mut self.wins[w].tabs[i];
            load(tab, &url);
            tab.url = url;
            t = w;
        }
        for url in urls {
            let id = self.new_id();
            self.wins[t].open(&self.shared, id, &url);
        }
        let window = &self.wins[t].window;
        window.set_minimized(false);
        window.set_focus();
        self.render_all();
        self.sync_menu();
    }
}

/// Fenêtre normale passée le plus récemment au premier plan, parmi des (privée, date).
fn latest_normal(wins: impl Iterator<Item = (bool, Instant)>) -> Option<usize> {
    wins.enumerate().filter(|(_, (private, _))| !private).max_by_key(|(_, (_, at))| *at).map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_a_private_window() {
        let t0 = Instant::now();
        let at = |s| t0 + Duration::from_secs(s);
        // Privée au premier plan : la normale la plus récente, quel que soit l'ordre d'ouverture.
        assert_eq!(latest_normal([(false, at(1)), (false, at(5)), (false, at(3)), (true, at(9))].into_iter()), Some(1));
        assert_eq!(latest_normal([(true, at(9)), (true, at(2))].into_iter()), None); // nouvelle fenêtre
        assert_eq!(latest_normal(std::iter::empty()), None);
    }

    #[test]
    fn only_web_and_html_files() {
        for ok in ["https://example.com/", "http://example.com/a?b=c#d", "HTTPS://Example.com", "file:///tmp/a%20b.html", "file:///tmp/a.XHTML"] {
            assert!(accept(ok).is_some(), "{ok}");
        }
        for bad in [
            "plume://settings", "PLUME://settings", " plume://settings", "plume:settings", "javascript:alert(1)",
            "data:text/html,x", "about:blank", "blob:https://a.example/1", "file:///etc/passwd", "file://serveur/a.html",
            "view-source:https://a.example", "ftp://a.example/x.html", "", "https://",
        ] {
            assert_eq!(accept(bad), None, "{bad}");
        }
        // Pages internes servies en http sous Windows, même cachées derrière un nom d'utilisateur.
        for win in ["http://plume.settings/", "https://x@plume.settings/", "http://PLUME.settings"] {
            assert_eq!(accept(win).is_none(), cfg!(target_os = "windows"), "{win}");
        }
    }

    #[test]
    fn normalized_for_nsurl() {
        assert_eq!(accept("https://a.example/x|y?q={1}&p=100%").as_deref(), Some("https://a.example/x%7Cy?q=%7B1%7D&p=100%25"));
        assert_eq!(accept("https://a.example/%C3%A9").as_deref(), Some("https://a.example/%C3%A9"));
        assert_eq!(accept("https://a.example/é b").as_deref(), Some("https://a.example/%C3%A9%20b"));
    }

    #[test]
    fn arguments() {
        let parse = |a: &[&str]| from_args(a.iter().map(|s| s.to_string()));
        assert_eq!(parse(&["https://a.example/"]), ["https://a.example/"]);
        assert_eq!(parse(&["example.com/x", "localhost:8080"]), ["https://example.com/x", "http://localhost:8080/"]);
        assert!(parse(&["--updated", "--wait-pid", "1234", "-psn_0_1"]).is_empty());
        assert!(parse(&["plume://settings", "plume:a.b", "javascript:a.b", "deux mots.fr", "mot", "/absent.html"]).is_empty());
        let file = std::env::temp_dir().join(format!("plume essai {}.html", std::process::id()));
        std::fs::write(&file, "x").unwrap();
        let urls = parse(&[file.to_str().unwrap()]);
        assert!(urls.len() == 1 && urls[0].starts_with("file:///") && urls[0].contains("plume%20essai"), "{urls:?}");
        std::fs::remove_file(file).unwrap();
    }
}
