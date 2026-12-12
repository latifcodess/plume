//! Bloqueur de pubs et de traqueurs natif.
//!
//! macOS : listes WKContentRuleList (EasyList, EasyPrivacy et Liste FR convertis par
//! scripts/update-adblock.py : réseau et cosmétique, 150 000 règles max. chacune),
//! compilées une seule fois puis gardées en cache par WKContentRuleListStore.
//! Ailleurs : tout compile, mais rien n'est bloqué.
//!
//! Fenêtres privées : exceptions temporaires en plus de allowlist.txt (`Temp`), jamais écrites.
//!
//! Exceptions par site : toutes les listes sont retirées du WKUserContentController de
//! l'onglet au début de chaque navigation vers un site en exception, et remise
//! sinon. Le changement se fait de façon synchrone dans le handler de début de
//! chargement, avant que les sous-ressources de la page ne partent.

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};

use wry::WebView;

use crate::{Ev, Msg, Proxy};

/// Exceptions temporaires d'une fenêtre privée : liste en mémoire, sans fichier.
pub type Temp = Rc<RefCell<Allowlist>>;

/// Hôte d'une URL http(s), en minuscules, sans identifiants ni port.
pub fn host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next()?, // [::1]:8080
        None => host.split(':').next()?,
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// allowlist.txt : un domaine par ligne, lignes « # » ignorées (et conservées à la réécriture).
pub struct Allowlist {
    lines: Vec<String>,
    path: Option<PathBuf>,
}

impl Allowlist {
    pub fn parse(text: &str, path: Option<PathBuf>) -> Self {
        Allowlist { lines: text.lines().map(str::to_owned).collect(), path }
    }

    pub fn load(path: Option<PathBuf>) -> Self {
        let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        Self::parse(&text, path)
    }

    fn domain(line: &str) -> Option<String> {
        let d = line.trim();
        if d.is_empty() || d.starts_with('#') {
            return None;
        }
        Some(d.trim_start_matches("*.").trim_matches('.').to_ascii_lowercase())
    }

    /// example.com couvre example.com et tous ses sous-domaines.
    fn line_covers(line: &str, host: &str) -> bool {
        Self::domain(line).is_some_and(|d| host == d || host.strip_suffix(&d).is_some_and(|p| p.ends_with('.')))
    }

    pub fn covers(&self, host: &str) -> bool {
        self.lines.iter().any(|l| Self::line_covers(l, host))
    }

    /// Domaines en exception, dans l'ordre du fichier, sans doublon.
    pub fn domains(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for d in self.lines.iter().filter_map(|l| Self::domain(l)) {
            if !d.is_empty() && !out.contains(&d) {
                out.push(d);
            }
        }
        out
    }

    /// Retire le domaine `domain` (tel que renvoyé par `domains`) ; les commentaires restent.
    pub fn remove(&mut self, domain: &str) {
        let before = self.lines.len();
        self.lines.retain(|l| Self::domain(l).as_deref() != Some(domain));
        if self.lines.len() != before {
            self.save();
        }
    }

    /// Bascule l'exception pour `host` ; renvoie `true` si le site est désormais en exception.
    /// Désactiver retire toutes les lignes qui couvrent l'hôte ; activer ajoute l'hôte sans « www. ».
    pub fn toggle(&mut self, host: &str) -> bool {
        let excepted = if self.covers(host) {
            self.lines.retain(|l| !Self::line_covers(l, host));
            false
        } else {
            self.lines.push(host.strip_prefix("www.").unwrap_or(host).to_owned());
            true
        };
        self.save();
        excepted
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let mut text = self.lines.join("\n");
        text.push('\n');
        let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(path, text));
        if let Err(e) = written {
            eprintln!("plume: impossible d'écrire {} : {e}", path.display());
        }
    }
}

pub struct Blocker {
    /// `adblock = on` et plateforme prise en charge (macOS) ; modifiable depuis les réglages.
    enabled: Cell<bool>,
    /// Chargement des listes lancé (une seule fois, même après une réactivation).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    started: Cell<bool>,
    allow: RefCell<Allowlist>,
    /// Listes prêtes (réseau, cosmétique…), ajoutées au fur et à mesure.
    #[cfg(target_os = "macos")]
    lists: RefCell<Vec<objc2::rc::Retained<objc2_web_kit::WKContentRuleList>>>,
}

impl Blocker {
    pub fn new(enabled: bool, allow: Allowlist) -> Rc<Self> {
        Rc::new(Blocker {
            enabled: Cell::new(enabled && cfg!(target_os = "macos")),
            started: Cell::new(false),
            allow: RefCell::new(allow),
            #[cfg(target_os = "macos")]
            lists: RefCell::new(Vec::new()),
        })
    }

    /// Le bloqueur peut agir (activé dans config.txt, sur une plateforme prise en charge).
    pub fn active(&self) -> bool {
        self.enabled.get()
    }

    /// Active ou désactive le bloqueur (réglages) ; sans effet hors macOS. Pour l'activer la
    /// première fois, appeler ensuite `start`.
    pub fn set_enabled(&self, on: bool) {
        self.enabled.set(on && cfg!(target_os = "macos"));
    }

    /// Domaines en exception (allowlist.txt).
    pub fn allowed(&self) -> Vec<String> {
        self.allow.borrow().domains()
    }

    /// Retire un site des exceptions et réécrit allowlist.txt.
    pub fn unallow(&self, domain: &str) {
        self.allow.borrow_mut().remove(domain);
    }

    /// Le site de cette URL est en exception (allowlist.txt, ou exception temporaire `temp`).
    pub fn excepted(&self, url: &str, temp: Option<&Temp>) -> bool {
        host(url).is_some_and(|h| self.allow.borrow().covers(&h) || temp.is_some_and(|t| t.borrow().covers(&h)))
    }

    /// Le site est en exception dans allowlist.txt (une fenêtre privée ne peut pas l'en retirer).
    pub fn saved_exception(&self, url: &str) -> bool {
        self.excepted(url, None)
    }

    /// Faut-il bloquer sur cette page ? Jamais sur les pages plume:// ni sur un site en exception.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))] // utilisé par la partie macOS
    pub fn should_block(&self, url: &str, temp: Option<&Temp>) -> bool {
        self.enabled.get() && crate::local_page(url).is_none() && !self.excepted(url, temp)
    }

    /// Bascule l'exception du site de `url` ; `None` si l'URL n'a pas de domaine.
    pub fn toggle(&self, url: &str) -> Option<bool> {
        let host = host(url)?;
        Some(self.allow.borrow_mut().toggle(&host))
    }

    /// Accroche du bloqueur pour un onglet : à créer avant le WebView, à lier après.
    /// `temp` : exceptions temporaires de sa fenêtre privée.
    pub fn hook(self: &Rc<Self>, temp: Option<Temp>) -> TabHook {
        TabHook {
            blocker: self.clone(),
            temp,
            #[cfg(target_os = "macos")]
            ctl: Rc::new(std::cell::OnceCell::new()),
        }
    }
}

/// Lien entre un onglet et le bloqueur (le handler de chargement est créé avant le WebView).
#[derive(Clone)]
pub struct TabHook {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    blocker: Rc<Blocker>,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    temp: Option<Temp>,
    #[cfg(target_os = "macos")]
    ctl: Rc<std::cell::OnceCell<objc2::rc::Retained<objc2_web_kit::WKUserContentController>>>,
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::*;

    impl Blocker {
        pub fn start(self: &Rc<Self>, _on_ready: impl Fn() + 'static) {}
        pub fn apply(&self, _view: &WebView, _url: &str, _temp: Option<&Temp>) {}
    }

    impl TabHook {
        pub fn bind(&self, _view: &WebView) {}
        pub fn navigating(&self, _url: &str) {}
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use block2::RcBlock;
    use objc2::{rc::Retained, MainThreadMarker};
    use objc2_foundation::{NSArray, NSError, NSString, NSURL};
    use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore, WKUserContentController};
    use wry::WebViewExtMacOS;

    /// src/adblock/*.json compressés (DEFLATE) par build.rs : (identifiant, données).
    mod embedded {
        include!(concat!(env!("OUT_DIR"), "/adblock_lists.rs"));
    }
    const ID_PREFIX: &str = "plume-adblock-";

    impl Blocker {
        /// Charge chaque liste depuis le cache WebKit, ou la compile (quelques secondes, une
        /// seule fois par version). `on_ready` est appelé, sur le thread principal, à chaque
        /// liste prête.
        pub fn start(self: &Rc<Self>, on_ready: impl Fn() + 'static) {
            if !self.enabled.get() || self.started.replace(true) {
                return;
            }
            let Some(mtm) = MainThreadMarker::new() else { return };
            let Some(dir) = crate::prefs::data_dir().map(|d| d.join("ContentRuleLists")) else { return };
            let _ = std::fs::create_dir_all(&dir);
            let dir = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&dir.to_string_lossy()), true);
            let Some(store) = (unsafe { WKContentRuleListStore::storeWithURL(Some(&dir), mtm) }) else {
                eprintln!("plume: bloqueur indisponible (magasin de règles WebKit)");
                return;
            };
            let ids: Vec<String> = embedded::LISTS.iter().map(|(name, _)| format!("{ID_PREFIX}{name}")).collect();
            remove_old_lists(&store, ids.clone());
            let on_ready: Rc<dyn Fn()> = Rc::new(on_ready);
            for (&(_, data), id) in embedded::LISTS.iter().zip(ids) {
                self.load(&store, id, data, on_ready.clone());
            }
        }

        fn load(self: &Rc<Self>, store: &Retained<WKContentRuleListStore>, id: String, data: &'static [u8], on_ready: Rc<dyn Fn()>) {
            // « plume-adblock-network-<empreinte> » → « network », pour les messages.
            let label = id.trim_start_matches(ID_PREFIX).rsplit_once('-').map_or(id.clone(), |(n, _)| n.to_owned());
            let ready: Rc<dyn Fn(Retained<WKContentRuleList>)> = {
                let this = self.clone();
                Rc::new(move |list| {
                    this.lists.borrow_mut().push(list);
                    on_ready();
                })
            };
            let (compile_store, ns_id) = (store.clone(), NSString::from_str(&id));
            let lookup = RcBlock::new(move |list: *mut WKContentRuleList, _: *mut NSError| {
                if let Some(list) = unsafe { Retained::retain(list) } {
                    eprintln!("plume: liste de blocage {label} prête (cache)");
                    return ready(list);
                }
                // Décompression seulement ici, quand le cache est absent ou obsolète.
                let Some(json) = miniz_oxide::inflate::decompress_to_vec(data)
                    .ok()
                    .and_then(|bytes| String::from_utf8(bytes).ok())
                else {
                    eprintln!("plume: liste de blocage {label} illisible");
                    return;
                };
                let (ready, label, start) = (ready.clone(), label.clone(), std::time::Instant::now());
                let compiled = RcBlock::new(move |list: *mut WKContentRuleList, err: *mut NSError| {
                    match unsafe { Retained::retain(list) } {
                        Some(list) => {
                            eprintln!("plume: liste de blocage {label} compilée en {:.1} s", start.elapsed().as_secs_f32());
                            ready(list)
                        }
                        None => eprintln!(
                            "plume: échec de compilation de la liste de blocage {label} : {}",
                            unsafe { err.as_ref() }.map_or("erreur inconnue".into(), |e| e.localizedDescription().to_string())
                        ),
                    }
                });
                let id = NSString::from_str(&id);
                unsafe {
                    compile_store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
                        Some(&id),
                        Some(&NSString::from_str(&json)),
                        Some(&compiled),
                    )
                };
            });
            unsafe { store.lookUpContentRuleListForIdentifier_completionHandler(Some(&ns_id), Some(&lookup)) };
        }

        /// Met les listes sur le WebView selon le site affiché (après « prêt » ou une bascule).
        pub fn apply(&self, view: &WebView, url: &str, temp: Option<&Temp>) {
            self.apply_to(&view.manager(), url, temp);
        }

        fn apply_to(&self, ctl: &WKUserContentController, url: &str, temp: Option<&Temp>) {
            let block = self.should_block(url, temp);
            for list in self.lists.borrow().iter() {
                unsafe {
                    // Retirer puis remettre : jamais de doublon, et sans effet si absente.
                    ctl.removeContentRuleList(list);
                    if block {
                        ctl.addContentRuleList(list);
                    }
                }
            }
        }
    }

    impl TabHook {
        pub fn bind(&self, view: &WebView) {
            let _ = self.ctl.set(view.manager());
        }

        /// À appeler au début de chaque navigation de la page principale.
        pub fn navigating(&self, url: &str) {
            if let Some(ctl) = self.ctl.get() {
                self.blocker.apply_to(ctl, url, self.temp.as_ref());
            }
        }
    }

    /// Supprime du cache les listes qui ne sont plus embarquées (anciennes versions).
    fn remove_old_lists(store: &Retained<WKContentRuleListStore>, current: Vec<String>) {
        let owner = store.clone();
        let cleanup = RcBlock::new(move |ids: *mut NSArray<NSString>| {
            let Some(ids) = (unsafe { ids.as_ref() }) else { return };
            for id in ids.iter() {
                let name = id.to_string();
                if name.starts_with(ID_PREFIX) && !current.contains(&name) {
                    let done = RcBlock::new(|_: *mut NSError| {});
                    unsafe { owner.removeContentRuleListForIdentifier_completionHandler(Some(&id), Some(&done)) };
                }
            }
        });
        unsafe { store.getAvailableContentRuleListIdentifiers(Some(&cleanup)) };
    }
}

/// Lance le chargement des listes du bloqueur (sans effet s'il est désactivé ou déjà lancé).
pub(crate) fn start_blocker(blocker: &Rc<Blocker>, proxy: &Proxy) {
    let p = proxy.clone();
    blocker.start(move || {
        let _ = p.send_event(Ev(None, Msg::AdblockReady));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts() {
        assert_eq!(host("https://www.Example.com/a?b").as_deref(), Some("www.example.com"));
        assert_eq!(host("http://user:pw@m.example.com:8080/x").as_deref(), Some("m.example.com"));
        assert_eq!(host("https://[::1]:8080/").as_deref(), Some("::1"));
        assert_eq!(host("https://example.com.").as_deref(), Some("example.com"));
        assert_eq!(host("plume://newtab"), None);
        assert_eq!(host("about:blank"), None);
    }

    #[test]
    fn allowlist_covers_subdomains() {
        let a = Allowlist::parse("# commentaire\nexample.com\n  *.foo.org \n\n", None);
        for h in ["example.com", "www.example.com", "m.example.com", "foo.org", "a.b.foo.org"] {
            assert!(a.covers(h), "{h}");
        }
        for h in ["notexample.com", "example.com.evil.net", "commentaire", "org"] {
            assert!(!a.covers(h), "{h}");
        }
    }

    #[test]
    fn allowlist_toggle() {
        let mut a = Allowlist::parse("# garder\nexample.com\n", None);
        assert!(!a.toggle("www.example.com")); // couvert par example.com → retiré
        assert!(!a.covers("example.com"));
        assert!(a.toggle("www.example.com")); // ajouté sans « www. »
        assert!(a.covers("m.example.com"));
        assert_eq!(a.lines, ["# garder", "example.com"]);
    }

    #[test]
    fn newtab_is_never_blocked() {
        let b = Blocker::new(true, Allowlist::parse("example.com", None));
        assert!(!b.should_block("plume://newtab", None));
        assert!(!b.should_block("https://www.example.com/", None));
        assert_eq!(b.should_block("https://news.site/", None), cfg!(target_os = "macos"));
        let off = Blocker::new(false, Allowlist::parse("", None));
        assert!(!off.should_block("https://news.site/", None));
        assert!(!b.should_block("plume://settings", None));
        // Réglages : désactivé puis réactivé sans redémarrer.
        b.set_enabled(false);
        assert!(!b.should_block("https://news.site/", None));
        b.set_enabled(true);
        assert_eq!(b.should_block("https://news.site/", None), cfg!(target_os = "macos"));
        // Fenêtre privée : exception temporaire, rien d'écrit (liste sans fichier).
        let temp: Temp = Rc::new(RefCell::new(Allowlist::parse("", None)));
        assert!(temp.borrow_mut().toggle("news.site"));
        assert!(!b.should_block("https://news.site/", Some(&temp)));
        assert!(b.excepted("https://www.news.site/x", Some(&temp)));
        assert!(!b.saved_exception("https://news.site/"));
        assert_eq!(b.should_block("https://news.site/", None), cfg!(target_os = "macos"));
    }

    #[test]
    fn allowlist_domains_and_remove() {
        let mut a = Allowlist::parse("# mes sites
*.Example.com
news.site
example.com

", None);
        assert_eq!(a.domains(), ["example.com", "news.site"]);
        a.remove("example.com");
        assert_eq!(a.lines, ["# mes sites", "news.site", ""]);
        assert!(!a.covers("example.com"));
    }
}
