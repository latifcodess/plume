//! Historique et favoris : ce qui est enregistré, et la liaison des favoris avec les fenêtres
//! (⌘D, liste de la page vide, rechargement de bookmarks.txt).

use std::time::Duration;

use crate::{App, bar::{bookmark_rows, is_search_url, js_str}, local_page};

/// Délai d'écriture groupée de l'historique après une visite.
pub(crate) const HISTORY_FLUSH: Duration = Duration::from_secs(30);
/// Page qu'on peut mettre en favori : une adresse, pas une page plume:// ni un onglet vide.
pub(crate) fn bookmarkable(url: &str) -> bool {
    !url.is_empty() && local_page(url).is_none() && !url.starts_with("about:")
}

/// Pages enregistrées dans l'historique : http(s), hors pages plume:// et pages de résultats.
pub(crate) fn records(url: &str, search: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://")) && local_page(url).is_none() && !is_search_url(url, search)
}

impl App {
    /// Appel `bookmarks(favoris, affichés)` : liste de la page vide dans la barre.
    pub(crate) fn bookmarks_js(&self) -> String {
        let rows: Vec<String> = bookmark_rows(self.bookmarks.items.iter())
            .iter()
            .map(|(_, name, host, url)| format!("[{},{},{}]", js_str(name), js_str(host), js_str(url)))
            .collect();
        format!("bookmarks([{}],{})", rows.join(","), self.cfg.show_bookmarks)
    }

    /// Favoris changés : barres, page de réglages et menu natif à jour.
    pub(crate) fn push_bookmarks(&self) {
        let js = self.bookmarks_js();
        for w in &self.wins {
            let _ = w.bar.evaluate_script(&js);
        }
        self.send_settings();
        self.sync_menu();
    }

    /// bookmarks.txt modifié à la main : relu.
    pub(crate) fn reload_bookmarks(&mut self) {
        if self.bookmarks.changed() {
            self.bookmarks.reload();
            self.push_bookmarks();
        }
    }

    /// ⌘D : ajoute la page de l'onglet actif aux favoris, ou l'en retire.
    pub(crate) fn toggle_bookmark(&mut self, t: usize) {
        let w = &self.wins[t];
        let tab = &w.tabs[w.active];
        let text = if !bookmarkable(&tab.url) {
            "Pas de favori pour cette page".to_owned()
        } else if w.private.is_some() {
            "Fenêtre privée : favoris non modifiés".to_owned()
        } else {
            let (b, added) = self.bookmarks.toggle(&tab.url, &tab.title);
            format!("{} : {}", if added { "Ajouté aux favoris" } else { "Retiré des favoris" }, b.name)
        };
        self.wins[t].notice(&text, false);
        self.push_bookmarks();
    }
}
