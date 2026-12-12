//! Favoris : bookmarks.txt dans le dossier de configuration, une ligne « nom = url » par
//! favori, dans l'ordre d'affichage. Modifiable à la main ; relu à chaud comme config.txt.

use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Bookmark {
    pub name: String,
    pub url: String,
}

const HEADER: &str = "# Favoris de Plume : une ligne par favori, « nom = url », dans l'ordre d'affichage.\n";

/// Longueur maximale d'un nom raccourci automatiquement (en caractères).
const NAME_MAX: usize = 40;

/// Lit le fichier : lignes vides et commentaires (#) ignorés. Le nom est séparé de l'URL par
/// le dernier « = » entouré d'espaces (une URL n'a pas d'espace), sinon par le premier « = ».
pub fn parse(text: &str) -> Vec<Bookmark> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let (name, url) = l.rsplit_once(" = ").or_else(|| l.split_once('='))?;
            let (name, url) = (name.trim(), url.trim());
            (!url.is_empty() && !url.contains(char::is_whitespace)).then(|| Bookmark {
                name: if name.is_empty() { host(url).to_owned() } else { name.to_owned() },
                url: url.to_owned(),
            })
        })
        .collect()
}

/// Texte du fichier.
pub fn serialize(items: &[Bookmark]) -> String {
    let mut out = String::from(HEADER);
    for b in items {
        out.push_str(&clean_name(&b.name));
        out.push_str(" = ");
        out.push_str(&b.url);
        out.push('\n');
    }
    out
}

/// Nom sur une seule ligne, sans espaces superflus.
fn clean_name(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Domaine sans « www. » (ou l'URL telle quelle si ce n'est pas une adresse web).
pub fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = host.split(':').next().unwrap_or(host);
    host.strip_prefix("www.").unwrap_or(host)
}

/// Même page, à la barre oblique finale près.
fn same(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// Nom court tiré du titre de la page : le morceau du titre (coupé sur « – », « | »…) qui
/// ressemble au domaine, sinon le premier, sans extension de domaine (« Le Monde.fr » → « Le
/// Monde ») ; titre vide : le domaine.
pub fn short_name(title: &str, url: &str) -> String {
    let host = host(url);
    let title = clean_name(title);
    if title.is_empty() {
        return host.to_owned();
    }
    let mut cut = title.clone();
    for sep in [" – ", " — ", " - ", " | ", " · ", " • ", " : ", ": "] {
        cut = cut.replace(sep, "\u{1}");
    }
    let parts: Vec<&str> = cut
        .split('\u{1}')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    // Lettres et chiffres en minuscules, sans accents (Wikipédia ~ wikipedia).
    let squash = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).map(unaccent).collect::<String>();
    // Nom du site : avant-dernier label du domaine (lemonde dans www.lemonde.fr).
    let labels: Vec<&str> = host.split('.').collect();
    let site = squash(labels.len().checked_sub(2).map_or(host, |i| labels[i]));
    let pick = parts
        .iter()
        .find(|p| site.len() >= 3 && (squash(p).contains(&site) || (squash(p).len() >= 3 && site.contains(&squash(p)))))
        .or(parts.first())
        .copied()
        .unwrap_or(&title);
    // « Le Monde.fr » → « Le Monde » : extension de domaine collée au dernier mot.
    let mut name = pick.to_owned();
    if let Some((before, ext)) = name.rsplit_once('.')
        && (2..=4).contains(&ext.len())
        && ext.chars().all(|c| c.is_ascii_alphabetic())
        && before.chars().last().is_some_and(char::is_alphanumeric)
    {
        name.truncate(before.len());
    }
    if name.chars().count() > NAME_MAX {
        let cut: String = name.chars().take(NAME_MAX).collect();
        name = match cut.rsplit_once(' ') {
            Some((head, _)) if head.chars().count() > NAME_MAX / 2 => format!("{head}…"),
            _ => format!("{cut}…"),
        };
    }
    name
}

/// Lettre sans accent (lettres latines courantes), pour comparer un titre à un domaine.
fn unaccent(c: char) -> char {
    match c {
        'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' | 'í' | 'ì' => 'i',
        'ô' | 'ö' | 'ó' | 'ò' | 'õ' => 'o',
        'ù' | 'û' | 'ü' | 'ú' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        'ÿ' => 'y',
        c => c,
    }
}

/// Favoris en mémoire et leur fichier.
pub struct Bookmarks {
    path: Option<PathBuf>,
    mtime: Option<SystemTime>,
    pub items: Vec<Bookmark>,
}

fn read(path: Option<&Path>) -> (String, Option<SystemTime>) {
    let Some(path) = path else { return (String::new(), None) };
    let text = std::fs::read_to_string(path).unwrap_or_default();
    (text, std::fs::metadata(path).and_then(|m| m.modified()).ok())
}

impl Bookmarks {
    pub fn load(path: Option<PathBuf>) -> Bookmarks {
        let (text, mtime) = read(path.as_deref());
        Bookmarks { path, mtime, items: parse(&text) }
    }

    /// Fichier modifié à la main depuis la dernière lecture ou écriture.
    pub fn changed(&self) -> bool {
        read(self.path.as_deref()).1 != self.mtime
    }

    pub fn reload(&mut self) {
        let (text, mtime) = read(self.path.as_deref());
        self.mtime = mtime;
        self.items = parse(&text);
    }

    fn save(&mut self) {
        let Some(path) = &self.path else { return };
        let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(path, serialize(&self.items)));
        match written {
            Ok(()) => self.mtime = read(Some(path)).1,
            Err(e) => eprintln!("plume: impossible d'écrire {} : {e}", path.display()),
        }
    }

    pub fn position(&self, url: &str) -> Option<usize> {
        self.items.iter().position(|b| same(&b.url, url))
    }

    /// Ajoute la page (nom tiré du titre) ou la retire. Rend le favori et `true` s'il a été ajouté.
    pub fn toggle(&mut self, url: &str, title: &str) -> (Bookmark, bool) {
        let out = match self.position(url) {
            Some(i) => (self.items.remove(i), false),
            None => {
                let b = Bookmark { name: short_name(title, url), url: url.to_owned() };
                self.items.push(b.clone());
                (b, true)
            }
        };
        self.save();
        out
    }

    pub fn rename(&mut self, i: usize, name: &str) {
        let name = clean_name(name);
        if let Some(b) = self.items.get_mut(i).filter(|_| !name.is_empty()) {
            b.name = name;
            self.save();
        }
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.items.len() {
            self.items.remove(i);
            self.save();
        }
    }

    /// Monte (`up`) ou descend le favori `i` d'un cran.
    pub fn move_by(&mut self, i: usize, up: bool) {
        let j = if up { i.checked_sub(1) } else { Some(i + 1) };
        if let Some(j) = j.filter(|&j| j < self.items.len() && i < self.items.len()) {
            self.items.swap(i, j);
            self.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_format() {
        let text = "# commentaire\n\nLe Monde = https://www.lemonde.fr/\nRecherche = https://x.example/?q=a=b\n a = b = https://ab.example \nsans espaces=https://s.example/?k=v\n= https://vide.example\npas d'url = \ncassé\n";
        let items = parse(text);
        let pairs: Vec<(&str, &str)> = items.iter().map(|b| (b.name.as_str(), b.url.as_str())).collect();
        assert_eq!(
            pairs,
            [
                ("Le Monde", "https://www.lemonde.fr/"),
                ("Recherche", "https://x.example/?q=a=b"),
                ("a = b", "https://ab.example"),
                ("sans espaces", "https://s.example/?k=v"),
                ("vide.example", "https://vide.example"),
            ]
        );
        assert_eq!(parse(&serialize(&items)), items);
        let multi = [Bookmark { name: "a\nb  c".into(), url: "https://a.example".into() }];
        assert_eq!(serialize(&multi), format!("{HEADER}a b c = https://a.example\n"));
    }

    #[test]
    fn short_names() {
        for (title, url, want) in [
            ("Le Monde.fr – Actualités et infos en France et dans le monde", "https://www.lemonde.fr/", "Le Monde"),
            ("GitHub - latifcodess/plume: navigateur léger", "https://github.com/latifcodess/plume", "GitHub"),
            ("Accueil | Wikipédia", "https://fr.wikipedia.org/wiki/Accueil", "Wikipédia"),
            ("YouTube", "https://www.youtube.com/", "YouTube"),
            ("Hacker News", "https://news.ycombinator.com/", "Hacker News"),
            ("Rust Programming Language", "https://www.rust-lang.org/", "Rust Programming Language"),
            ("", "https://www.example.com/page", "example.com"),
            ("Version 1.5 – Notes", "https://changelog.example/", "Version 1.5"),
        ] {
            assert_eq!(short_name(title, url), want, "{title}");
        }
        let long = short_name("Un titre vraiment très long sans aucun séparateur dedans du tout", "https://a.example/");
        assert!(long.ends_with('…') && long.chars().count() <= NAME_MAX + 1, "{long}");
    }

    #[test]
    fn editing() {
        let dir = std::env::temp_dir().join(format!("plume-bm-{}", std::process::id()));
        let path = dir.join("bookmarks.txt");
        let mut b = Bookmarks::load(Some(path.clone()));
        assert!(b.items.is_empty());
        assert!(b.toggle("https://a.example/", "A – site").1);
        assert!(b.toggle("https://b.example", "B").1);
        assert_eq!(b.position("https://a.example"), Some(0)); // barre finale ignorée
        b.move_by(1, true);
        b.rename(0, "  Bé  ");
        b.rename(0, "   "); // nom vide refusé
        let again = Bookmarks::load(Some(path.clone()));
        assert_eq!(again.items.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Bé", "A"]);
        assert!(!b.changed());
        let (gone, added) = b.toggle("https://a.example/", "");
        assert!(!added && gone.name == "A");
        b.remove(0);
        assert!(b.items.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
