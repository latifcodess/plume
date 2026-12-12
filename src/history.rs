//! Historique de navigation : fichier texte simple, chargé en mémoire au démarrage et
//! réécrit par lots (flush périodique et à la fermeture), 5 000 entrées au plus.
//!
//! Format (history.txt) : une entrée par ligne, champs séparés par des tabulations :
//! `dernière visite (secondes Unix)  visites  URL  titre`.

use std::{
    collections::HashMap,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

pub const MAX_ENTRIES: usize = 5_000;
/// Marge avant élagage, pour ne pas trier à chaque visite.
const SLACK: usize = 100;
const HEADER: &str = "# Historique Plume : dernière visite (s)\tvisites\tURL\ttitre";

pub struct Entry {
    pub url: String,
    pub title: String,
    pub visits: u32,
    pub last: u64,
    /// Champs en minuscules pour la recherche (calculés une fois).
    host: String,
    lc_url: String,
    lc_title: String,
}

impl Entry {
    fn new(url: &str, title: &str, visits: u32, last: u64) -> Self {
        let host = crate::adblock::host(url).unwrap_or_default();
        let host = host.strip_prefix("www.").map(str::to_owned).unwrap_or(host);
        let title = clean(title);
        let (lc_url, lc_title) = (url.to_ascii_lowercase(), title.to_lowercase());
        Entry { url: url.into(), title, visits, last, host, lc_url, lc_title }
    }

    fn set_title(&mut self, title: &str) {
        self.title = clean(title);
        self.lc_title = self.title.to_lowercase();
    }

    /// Fréquence + récence : √visites, pondéré par l'ancienneté (demi-valeur ~3 jours).
    fn frecency(&self, now: u64) -> f32 {
        let age_h = now.saturating_sub(self.last) as f32 / 3600.0;
        (self.visits as f32).sqrt() * (0.25 + 1.0 / (1.0 + age_h / 72.0))
    }

    /// Hôte sans « www. ».
    pub fn host(&self) -> &str {
        &self.host
    }
}

/// Un titre ne doit contenir ni tabulation ni retour à la ligne (format du fichier).
fn clean(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_owned()
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub struct History {
    entries: Vec<Entry>,
    index: HashMap<String, usize>,
    path: Option<PathBuf>,
    dirty: bool,
}

impl History {
    pub fn parse(text: &str, path: Option<PathBuf>) -> Self {
        let mut h = History { entries: Vec::new(), index: HashMap::new(), path, dirty: false };
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            let mut f = line.splitn(4, '\t');
            let (Some(last), Some(visits), Some(url)) = (f.next(), f.next(), f.next()) else { continue };
            let (Ok(last), Ok(visits)) = (last.parse(), visits.parse()) else { continue };
            if !url.is_empty() && !h.index.contains_key(url) {
                h.index.insert(url.into(), h.entries.len());
                h.entries.push(Entry::new(url, f.next().unwrap_or(""), visits, last));
            }
        }
        h.prune(now());
        h
    }

    pub fn load(path: Option<PathBuf>) -> Self {
        let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        Self::parse(&text, path)
    }


    /// Des changements attendent d'être écrits.
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// Nombre de pages enregistrées.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Efface tout l'historique, en mémoire puis dans le fichier.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.index.clear();
        self.dirty = true;
        self.flush();
    }

    /// Pages enregistrées, de la plus récemment visitée à la plus ancienne.
    pub fn recent(&self) -> Vec<&Entry> {
        let mut v: Vec<&Entry> = self.entries.iter().collect();
        v.sort_by_key(|e| std::cmp::Reverse(e.last));
        v
    }

    /// Supprime les pages pour lesquelles `gone` est vrai, en mémoire puis dans le fichier.
    /// Rend le nombre de pages supprimées.
    pub fn remove_where(&mut self, gone: impl Fn(&Entry) -> bool) -> usize {
        let before = self.entries.len();
        self.entries.retain(|e| !gone(e));
        let removed = before - self.entries.len();
        if removed > 0 {
            self.index = self.entries.iter().enumerate().map(|(i, e)| (e.url.clone(), i)).collect();
            self.dirty = true;
            self.flush();
        }
        removed
    }

    /// Enregistre une visite (l'appelant écarte les pages plume:// et les recherches).
    pub fn visit(&mut self, url: &str, title: &str, at: u64) {
        match self.index.get(url) {
            Some(&i) => {
                let e = &mut self.entries[i];
                e.visits = e.visits.saturating_add(1);
                e.last = at;
                if !title.is_empty() {
                    e.set_title(title);
                }
            }
            None => {
                self.index.insert(url.into(), self.entries.len());
                self.entries.push(Entry::new(url, title, 1, at));
                if self.entries.len() > MAX_ENTRIES + SLACK {
                    self.prune(at);
                }
            }
        }
        self.dirty = true;
    }

    /// Met à jour le titre d'une page déjà enregistrée (le titre arrive souvent après le chargement).
    pub fn set_title(&mut self, url: &str, title: &str) {
        if let Some(&i) = self.index.get(url)
            && !title.is_empty()
            && self.entries[i].title != title
        {
            self.entries[i].set_title(title);
            self.dirty = true;
        }
    }

    /// Garde les MAX_ENTRIES entrées de meilleure fréquence + récence.
    fn prune(&mut self, now: u64) {
        if self.entries.len() <= MAX_ENTRIES {
            return;
        }
        self.entries.sort_by(|a, b| b.frecency(now).total_cmp(&a.frecency(now)));
        self.entries.truncate(MAX_ENTRIES);
        self.index = self.entries.iter().enumerate().map(|(i, e)| (e.url.clone(), i)).collect();
        self.dirty = true;
    }

    /// Réécrit le fichier si quelque chose a changé (écriture dans un fichier temporaire puis renommage).
    pub fn flush(&mut self) {
        if self.path.is_none() || !self.dirty {
            return;
        }
        self.prune(now()); // le fichier ne dépasse jamais MAX_ENTRIES
        let Some(path) = &self.path else { return };
        let mut text = String::with_capacity(self.entries.len() * 120);
        text.push_str(HEADER);
        text.push('\n');
        for e in &self.entries {
            text.push_str(&format!("{}\t{}\t{}\t{}\n", e.last, e.visits, e.url, e.title));
        }
        let tmp = path.with_extension("txt.tmp");
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|_| std::fs::write(&tmp, text))
            .and_then(|_| std::fs::rename(&tmp, path));
        match written {
            Ok(()) => self.dirty = false,
            Err(e) => eprintln!("plume: impossible d'écrire {} : {e}", path.display()),
        }
    }

    /// Entrées correspondant à tous les mots de `query` (titre, domaine ou URL), classées
    /// par pertinence : qualité de la correspondance × fréquence + récence.
    pub fn search(&self, query: &str, limit: usize, now: u64) -> Vec<&Entry> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() || limit == 0 {
            return Vec::new();
        }
        let mut scored: Vec<(f32, &Entry)> = self
            .entries
            .iter()
            .filter_map(|e| {
                let mut quality = 0.0;
                for w in &words {
                    quality += if e.host.starts_with(w.as_str()) {
                        4.0
                    } else if e.host.contains(w.as_str()) || word_start(&e.lc_title, w) {
                        2.0
                    } else if e.lc_title.contains(w.as_str()) {
                        1.5
                    } else if e.lc_url.contains(w.as_str()) {
                        1.0
                    } else {
                        return None; // chaque mot doit correspondre quelque part
                    };
                }
                Some((quality * e.frecency(now), e))
            })
            .collect();
        let limit = limit.min(scored.len());
        if limit == 0 {
            return Vec::new();
        }
        scored.select_nth_unstable_by(limit - 1, |a, b| b.0.total_cmp(&a.0));
        scored.truncate(limit);
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        scored.into_iter().map(|(_, e)| e).collect()
    }

    /// Complétion en ligne : l'adresse (voir `complete_url`) de l'entrée la plus fréquentée
    /// qui commence par le texte tapé.
    pub fn complete(&self, typed: &str, now: u64) -> Option<String> {
        let key = completion_key(typed)?;
        self.entries
            .iter()
            .filter_map(|e| Some((e.frecency(now), complete_url(&e.lc_url, &key)?)))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, c)| c)
    }
}

/// Texte tapé sous la forme comparée par la complétion : minuscules, sans « https:// » ni
/// « www. ». `None` s'il est vide ou contient un espace (c'est alors une recherche).
pub fn completion_key(typed: &str) -> Option<String> {
    if typed.contains(char::is_whitespace) {
        return None;
    }
    let typed = typed.to_ascii_lowercase();
    let typed = typed.strip_prefix("https://").or_else(|| typed.strip_prefix("http://")).unwrap_or(&typed);
    let typed = typed.strip_prefix("www.").unwrap_or(typed);
    (!typed.is_empty()).then(|| typed.to_owned())
}

/// Complète `key` (voir `completion_key`) avec l'URL `lc_url` (en minuscules) : jusqu'à la fin
/// du domaine, ou, si `key` contient déjà un « / », jusqu'à la fin du segment de chemin en
/// cours. `None` si l'URL ne commence pas par `key` ou s'il n'y a rien à ajouter.
pub fn complete_url(lc_url: &str, key: &str) -> Option<String> {
    let rest = lc_url.split_once("://")?.1;
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let tail = rest.strip_prefix(key)?;
    let end = if key.contains('/') {
        // jusqu'au prochain « / » inclus, ou avant « ? » / « # »
        tail.find(['/', '?', '#']).map_or(tail.len(), |i| i + usize::from(tail[i..].starts_with('/')))
    } else {
        tail.find(['/', '?', '#']).unwrap_or(tail.len())
    };
    (end > 0).then(|| format!("{key}{}", &tail[..end]))
}

/// `w` apparaît en début de mot dans `text`.
fn word_start(text: &str, w: &str) -> bool {
    text.match_indices(w).any(|(i, _)| i == 0 || !text[..i].chars().next_back().is_some_and(char::is_alphanumeric))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_titles() {
        let mut h = History::parse("", None);
        h.visit("https://www.lemonde.fr/", "Le Monde\tactualité\n", 100);
        h.visit("https://www.lemonde.fr/", "", 200);
        h.set_title("https://www.lemonde.fr/", "Le Monde.fr");
        let e = &h.entries[0];
        assert_eq!((e.visits, e.last, e.title.as_str(), e.host()), (2, 200, "Le Monde.fr", "lemonde.fr"));

        let text: String = h.entries.iter().map(|e| format!("{}\t{}\t{}\t{}\n", e.last, e.visits, e.url, e.title)).collect();
        let back = History::parse(&format!("{HEADER}\n{text}ligne cassée\n"), None);
        assert_eq!(back.len(), 1);
        assert_eq!(back.entries[0].title, "Le Monde.fr");
    }

    #[test]
    fn clear_empties_memory() {
        let mut h = History::parse("", None);
        h.visit("https://example.com/", "Example", 100);
        h.clear();
        assert_eq!(h.len(), 0);
        assert!(h.search("example", 8, 100).is_empty());
        assert_eq!(h.complete("exa", 100), None);
    }

    #[test]
    fn prune_keeps_frequent_and_recent() {
        let mut h = History::parse("", None);
        let now = 10_000_000;
        h.visit("https://favori.example/", "", now - 86_400 * 30);
        for _ in 0..50 {
            h.visit("https://favori.example/", "", now - 86_400 * 30);
        }
        for i in 0..MAX_ENTRIES + SLACK + 1 {
            h.visit(&format!("https://site{i}.example/"), "", now - 86_400 * 60 + i as u64);
        }
        assert!(h.len() <= MAX_ENTRIES + SLACK);
        h.prune(now); // fait par flush() avant chaque écriture
        assert_eq!(h.len(), MAX_ENTRIES);
        assert!(h.index.contains_key("https://favori.example/"));
        assert!(!h.index.contains_key("https://site0.example/")); // le plus ancien, visité une fois
        assert!(h.entries.iter().enumerate().all(|(i, e)| h.index[&e.url] == i));
    }

    #[test]
    fn search_ranking() {
        let now = 100_000_000;
        let mut h = History::parse("", None);
        h.visit("https://www.lemonde.fr/", "Le Monde", now);
        h.visit("https://www.lemonde.fr/", "Le Monde", now);
        h.visit("https://example.com/monde", "Autre chose", now);
        h.visit("https://www.20min.ch/fr", "20 minutes", now - 86_400 * 100);
        let urls = |q: &str| h.search(q, 8, now).iter().map(|e| e.url.clone()).collect::<Vec<_>>();
        assert_eq!(urls("lem"), ["https://www.lemonde.fr/"]);
        assert_eq!(urls("monde"), ["https://www.lemonde.fr/", "https://example.com/monde"]);
        assert_eq!(urls("20 min"), ["https://www.20min.ch/fr"]);
        assert!(urls("introuvable").is_empty());
        assert_eq!(h.complete("lem", now).as_deref(), Some("lemonde.fr"));
        assert_eq!(h.complete("HTTPS://www.LEM", now).as_deref(), Some("lemonde.fr"));
        assert_eq!(h.complete("www.20", now).as_deref(), Some("20min.ch"));
        assert_eq!(h.complete("20min.ch/f", now).as_deref(), Some("20min.ch/fr"));
        assert_eq!(h.complete("lemonde.fr", now), None); // rien à ajouter
        assert_eq!(h.complete("le monde", now), None);
        assert_eq!(h.complete("lem ", now), None);
    }

    #[test]
    fn completion_stops_at_domain_or_segment() {
        let url = "https://www.lemonde.fr/international/article/2026/12/11/x.html?ref=a";
        assert_eq!(complete_url(url, "lem").as_deref(), Some("lemonde.fr"));
        assert_eq!(complete_url(url, "lemonde.fr/").as_deref(), Some("lemonde.fr/international/"));
        assert_eq!(complete_url(url, "lemonde.fr/international/article/2026/12/11/x").as_deref(),
            Some("lemonde.fr/international/article/2026/12/11/x.html"));
        assert_eq!(complete_url("http://localhost:8080/a", "local").as_deref(), Some("localhost:8080"));
        assert_eq!(complete_url(url, "monde"), None);
    }

    #[test]
    fn search_is_fast() {
        let now = 1_000_000;
        let mut h = History::parse("", None);
        for i in 0..MAX_ENTRIES {
            h.visit(
                &format!("https://www.site{i}.example.com/articles/{i}/un-titre-assez-long?ref=accueil"),
                &format!("Article numéro {i} : un titre de page assez long pour être réaliste"),
                now - i as u64 * 60,
            );
        }
        let start = std::time::Instant::now();
        let runs = 20;
        for q in ["si", "site12", "article titre", "zzz"].iter().cycle().take(runs) {
            std::hint::black_box(h.search(q, 8, now));
            std::hint::black_box(h.complete(q, now));
        }
        let per_query = start.elapsed() / runs as u32;
        eprintln!("recherche + complétion sur {} entrées : {per_query:?} par frappe", h.len());
        let limit = if cfg!(debug_assertions) { 50 } else { 5 };
        assert!(per_query.as_millis() < limit, "{per_query:?}");
    }
}
