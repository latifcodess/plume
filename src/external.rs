//! Liens venus de l'extérieur : envoyés par le système (Event::Opened de tao : clic dans une
//! autre app, fichier HTML ouvert avec Plume).
//!
//! Même règle que pour les sites : jamais une page interne plume://. `accept` est le seul passage
//! vers un onglet, et n'accepte que http, https et les fichiers HTML locaux.

use url::Url;

use crate::{App, guard, window::load};

/// Fichiers ouverts par Plume (CFBundleDocumentTypes d'Info.plist).
const HTML: &[&str] = &["html", "htm", "xhtml", "xht"];

/// Nombre maximal d'adresses ouvertes d'un coup.
const MAX: usize = 20;

/// Au lancement, un lien reçu dans ce délai remplace la page d'accueil (macOS l'envoie juste
/// après le démarrage, pas dans les arguments).
const AT_LAUNCH: std::time::Duration = std::time::Duration::from_secs(5);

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

impl App {
    /// Ouvre des liens externes dans la fenêtre au premier plan (nouveaux onglets), ou dans une
    /// nouvelle fenêtre si aucune n'est ouverte. Liste vide : Plume passe seulement au premier plan.
    pub(crate) fn open_external(&mut self, links: &[String]) {
        let mut urls = links
            .iter()
            .filter_map(|l| {
                let url = accept(l);
                if url.is_none() {
                    eprintln!("plume: lien externe refusé : {l}");
                }
                url
            })
            .take(MAX);
        let Some(t) = self.target(None) else {
            self.want_windows.push((false, urls.next()));
            return;
        };
        // Plume vient de démarrer à cause de ce lien : il remplace la page d'accueil.
        if !links.is_empty()
            && let Some((id, at)) = self.launch.take()
            && at.elapsed() < AT_LAUNCH
            && let Some((w, i)) = self.find_tab(id)
            && let Some(url) = urls.next()
        {
            let tab = &mut self.wins[w].tabs[i];
            load(tab, &url);
            tab.url = url;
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
