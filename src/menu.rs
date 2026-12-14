//! Menu natif : items, libellés et raccourcis (keybind), et leur état selon l'onglet actif.

use muda::{Menu, MenuItem, PredefinedMenuItem, Submenu};

use crate::{App, adblock::{self, Blocker, Temp}, config::{Action, Config}, library::bookmarkable};

/// Libellés de l'item du bloqueur selon l'état du site.
pub(crate) const ADBLOCK_OFF: &str = "Désactiver le bloqueur sur ce site";
pub(crate) const ADBLOCK_ON: &str = "Réactiver le bloqueur sur ce site";

/// Libellés de l'item des favoris selon la page.
pub(crate) const BOOKMARK_ADD: &str = "Ajouter aux favoris";
pub(crate) const BOOKMARK_REMOVE: &str = "Retirer des favoris";

/// Libellé d'une action dans le menu.
pub(crate) fn action_label(a: Action) -> String {
    match a {
        Action::NewTab => "Nouvel onglet",
        Action::CloseTab => "Fermer l'onglet",
        Action::FocusAddressBar => "Ouvrir la barre d'adresse",
        Action::NextTab => "Onglet suivant",
        Action::PreviousTab => "Onglet précédent",
        Action::GotoTab(n) => return format!("Onglet {n}"),
        Action::NewWindow => "Nouvelle fenêtre",
        Action::NewPrivateWindow => "Nouvelle fenêtre privée",
        Action::OpenSettings => "Réglages…",
        Action::ReloadConfig => "Recharger la configuration",
        Action::ToggleAdblockSite => ADBLOCK_OFF,
        Action::Reload => "Recharger la page",
        Action::Back => "Précédent",
        Action::Forward => "Suivant",
        Action::ZoomIn => "Zoom avant",
        Action::ZoomOut => "Zoom arrière",
        Action::ZoomReset => "Taille réelle",
        Action::OpenMenu => "Ouvrir le menu",
        Action::ToggleBookmark => BOOKMARK_ADD,
        Action::OpenHistory => "Historique",
        Action::OpenDownloads => "Téléchargements",
        #[cfg(target_os = "macos")]
        Action::AutofillPasswords => "Remplir un mot de passe…",
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        Action::CheckUpdates => "Rechercher des mises à jour…",
    }
    .into()
}

/// Menu natif : ses raccourcis (keybind) marchent quel que soit le webview qui a le focus,
/// sans JavaScript dans les pages, et les items Édition prédéfinis font marcher
/// copier/coller. Une action = un item ; ses raccourcis suivants vont dans « Autres raccourcis ».
pub(crate) struct Menus {
    pub(crate) menu: Menu,
    pub(crate) items: Vec<(Action, MenuItem)>,
    pub(crate) extra: Submenu,
    pub(crate) extra_items: Vec<MenuItem>,
    pub(crate) extra_shown: bool,
}

impl Menus {
    pub(crate) fn new() -> Menus {
        let mut items: Vec<(Action, MenuItem)> = Vec::new();
        let mut item = |a: Action| {
            let it = MenuItem::with_id(a.name(), action_label(a), true, None);
            items.push((a, it.clone()));
            it
        };
        let sep = PredefinedMenuItem::separator;
        let file = Submenu::with_items(
            "Fichier",
            true,
            &[
                &item(Action::NewTab),
                &item(Action::NewWindow),
                &item(Action::NewPrivateWindow),
                &item(Action::CloseTab),
                &sep(),
                &item(Action::FocusAddressBar),
                &sep(),
                &item(Action::ToggleAdblockSite),
            ],
        )
        .expect("menu Fichier");
        #[cfg(target_os = "windows")]
        let _ = file.append_items(&[&sep(), &item(Action::CheckUpdates)]);
        #[cfg(not(target_os = "macos"))]
        file.append_items(&[
            &sep(),
            &item(Action::OpenSettings),
            &item(Action::ReloadConfig),
            &sep(),
            &PredefinedMenuItem::quit(Some("Quitter")),
        ])
        .expect("menu Fichier");
        let edit = Submenu::with_items(
            "Édition",
            true,
            &[
                &PredefinedMenuItem::undo(Some("Annuler")),
                &PredefinedMenuItem::redo(Some("Rétablir")),
                &sep(),
                &PredefinedMenuItem::cut(Some("Couper")),
                &PredefinedMenuItem::copy(Some("Copier")),
                &PredefinedMenuItem::paste(Some("Coller")),
                &PredefinedMenuItem::select_all(Some("Tout sélectionner")),
            ],
        )
        .expect("menu Édition");
        // Raccourci du sélecteur de mots de passe : macOS ajoute ensuite son propre sous-menu
        // « Remplissage automatique » à ce menu.
        #[cfg(target_os = "macos")]
        let _ = edit.append_items(&[&sep(), &item(Action::AutofillPasswords)]);
        let view = Submenu::with_items(
            "Présentation",
            true,
            &[&item(Action::Reload), &sep(), &item(Action::ZoomIn), &item(Action::ZoomOut), &item(Action::ZoomReset)],
        )
        .expect("menu Présentation");
        let nav = Submenu::with_items("Navigation", true, &[&item(Action::Back), &item(Action::Forward), &sep(), &item(Action::ToggleBookmark), &item(Action::OpenHistory), &item(Action::OpenDownloads)])
            .expect("menu Navigation");
        let tabs = Submenu::with_items("Onglets", true, &[&item(Action::NextTab), &item(Action::PreviousTab), &sep()])
            .expect("menu Onglets");
        for n in 1..=9 {
            let _ = tabs.append(&item(Action::GotoTab(n)));
        }

        let menu = Menu::new();
        #[cfg(target_os = "macos")]
        {
            let about = muda::AboutMetadata {
                name: Some("Plume".into()),
                version: Some(env!("CARGO_PKG_VERSION").into()),
                ..Default::default()
            };
            let app = Submenu::with_items(
                "Plume",
                true,
                &[
                    &PredefinedMenuItem::about(Some("À propos de Plume"), Some(about)),
                    &item(Action::CheckUpdates),
                    &sep(),
                    &item(Action::OpenSettings),
                    &item(Action::ReloadConfig),
                    &sep(),
                    &PredefinedMenuItem::quit(Some("Quitter Plume")),
                ],
            )
            .expect("menu Plume");
            let _ = menu.append(&app);
        }
        let _ = menu.append_items(&[&file, &edit, &view, &nav, &tabs]);
        Menus { menu, items, extra: Submenu::new("Autres raccourcis", true), extra_items: Vec::new(), extra_shown: false }
    }

    pub(crate) fn item(&self, a: Action) -> Option<&MenuItem> {
        self.items.iter().find(|(x, _)| *x == a).map(|(_, it)| it)
    }

    /// Raccourcis de la config : le premier de chaque action sur son item, les suivants dans
    /// « Autres raccourcis » (affiché seulement s'il y en a).
    pub(crate) fn apply_keybinds(&mut self, cfg: &Config) {
        for (a, it) in &self.items {
            let _ = it.set_accelerator(cfg.keybind(*a).map(|b| b.accel));
        }
        for it in self.extra_items.drain(..) {
            let _ = self.extra.remove(&it);
        }
        for (n, b) in cfg.keybinds.iter().enumerate() {
            let Some(main) = self.item(b.action) else { continue };
            if cfg.keybind(b.action).is_some_and(|first| first.accel == b.accel) {
                continue;
            }
            let it = MenuItem::with_id(format!("{}#{n}", b.action.name()), main.text(), true, Some(b.accel));
            let _ = self.extra.append(&it);
            self.extra_items.push(it);
        }
        let want = !self.extra_items.is_empty();
        if want != self.extra_shown {
            let _ = if want { self.menu.append(&self.extra) } else { self.menu.remove(&self.extra) };
            self.extra_shown = want;
        }
    }
}

/// Met l'item du bloqueur en phase avec le site de l'onglet actif.
pub(crate) fn sync_adblock_item(item: &MenuItem, blocker: &Blocker, url: &str, temp: Option<&Temp>) {
    item.set_enabled(blocker.active() && adblock::host(url).is_some());
    item.set_text(if blocker.excepted(url, temp) { ADBLOCK_ON } else { ADBLOCK_OFF });
}

impl App {
    /// Items « bloqueur sur ce site » et favoris du menu, d'après l'onglet actif de la fenêtre
    /// au premier plan.
    pub(crate) fn sync_menu(&self) {
        let Some(w) = self.target(None).map(|i| &self.wins[i]) else { return };
        let url = &w.tabs[w.active].url;
        if let Some(item) = self.menus.item(Action::ToggleAdblockSite) {
            sync_adblock_item(item, &self.shared.blocker, url, w.temp());
        }
        if let Some(item) = self.menus.item(Action::ToggleBookmark) {
            item.set_text(if self.bookmarks.position(url).is_some() { BOOKMARK_REMOVE } else { BOOKMARK_ADD });
            item.set_enabled(bookmarkable(url));
        }
    }
}
