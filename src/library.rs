//! Historique et favoris : ce qui est enregistré, et la liaison des favoris avec les fenêtres
//! (⌘D, liste de la page vide, rechargement de bookmarks.txt).

use std::{path::Path, time::Duration};

use crate::{App, bar::{bookmark_rows, is_search_url, js_str, without_domain}, downloads, history_page, local_page, prefs};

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
    /// Envoie la liste des pages aux onglets qui affichent plume://history.
    pub(crate) fn send_history(&self) {
        let recent = self.history.recent();
        for w in &self.wins {
            let js = history_page::state_js(&recent, w.private.is_some());
            for view in w.tabs.iter().filter(|t| local_page(&t.url) == Some("history")).filter_map(|t| t.view.as_ref()) {
                let _ = view.evaluate_script(&js);
            }
        }
    }

    /// Message de plume://history : liste demandée, ou suppression appliquée tout de suite (en
    /// mémoire et dans history.txt ; les suggestions ne proposent plus ces pages).
    pub(crate) fn history_page(&mut self, t: usize, cmd: history_page::Command) {
        if cmd != history_page::Command::Get {
            let n = self.history.remove_where(|e| history_page::matches(&cmd, e));
            let text = match n {
                0 => "Rien à supprimer".to_owned(),
                1 => "1 page supprimée de l'historique".to_owned(),
                n => format!("{n} pages supprimées de l'historique"),
            };
            self.wins[t].notice(&text, false);
            self.send_settings(); // nombre de pages
        }
        self.send_history();
    }

    /// Liste des téléchargements envoyée aux onglets qui affichent plume://downloads.
    pub(crate) fn send_downloads(&self) {
        for w in &self.wins {
            let js = downloads::state_js(&self.downloads.items, w.private.is_some());
            for view in w.tabs.iter().filter(|t| local_page(&t.url) == Some("downloads")).filter_map(|t| t.view.as_ref()) {
                let _ = view.evaluate_script(&js);
            }
        }
        self.send_active(true);
    }

    /// Message de plume://downloads. Seuls les fichiers de la liste peuvent être ouverts ou
    /// affichés : la page ne peut pas désigner un autre fichier du disque.
    pub(crate) fn downloads_page(&mut self, t: usize, cmd: downloads::Command) {
        match cmd {
            downloads::Command::Get => {}
            downloads::Command::Cancel(id) => return self.cancel_download(id),
            downloads::Command::Open(p) if self.downloads.contains(&p) => prefs::open_path(Path::new(&p)),
            downloads::Command::Reveal(p) if self.downloads.contains(&p) => prefs::reveal_path(Path::new(&p)),
            downloads::Command::Open(_) | downloads::Command::Reveal(_) => {}
            downloads::Command::Remove(p) => {
                self.downloads.remove(&p);
            }
            downloads::Command::ClearAll => {
                self.downloads.clear();
                self.wins[t].notice("Liste des téléchargements effacée", false);
            }
        }
        self.send_downloads();
    }

    /// Appel `bookmarks(favoris, affichés)` : liste de la page vide dans la barre.
    pub(crate) fn bookmarks_js(&self) -> String {
        let rows: Vec<String> = bookmark_rows(self.bookmarks.items.iter())
            .into_iter()
            .map(|row| if self.cfg.suggest_domain { row } else { without_domain(row) })
            .map(|(_, name, host, url)| format!("[{},{},{}]", js_str(&name), js_str(&host), js_str(&url)))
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
