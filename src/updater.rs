//! Mises à jour côté application : quand chercher, quoi afficher, quand installer.
//!
//! - Au lancement (puis toutes les 24 h si Plume reste ouvert), si la dernière recherche date
//!   de plus de 24 h et que auto-update ne vaut pas off : recherche en arrière-plan.
//! - notify : petit message « Plume x.y.z est disponible », cliquable ; download : la mise à
//!   jour est téléchargée et vérifiée en arrière-plan, puis « Plume x.y.z est prête ».
//! - Le message, l'action check_updates et les menus ouvrent plume://update : version, notes
//!   de version, et le seul bouton qui installe (« Redémarrer pour mettre à jour »). Rien n'est
//!   jamais installé sans ce clic.
//!
//! Réseau et installation tournent sur des fils secondaires ; leurs résultats reviennent par
//! le proxy de la boucle (Msg::Update).

use std::{
    path::PathBuf,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use crate::{
    App, Ev, Msg,
    bar::js_str,
    config::AutoUpdate,
    install, local_page,
    prefs::data_dir,
    update::{self, Failure, Manifest},
};

pub(crate) const UPDATE: &str = "plume://update";

/// Intervalle entre deux recherches automatiques.
const EVERY: Duration = Duration::from_secs(24 * 3600);
/// Délai après le lancement : le réseau n'est pas toujours prêt tout de suite.
const AFTER_LAUNCH: Duration = Duration::from_secs(5);

/// Où en est la mise à jour.
#[derive(Debug, Default)]
pub(crate) enum State {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Manifest),
    Downloading(Manifest),
    Ready(Manifest, PathBuf),
    Installing(Manifest),
    Failed(String),
}

/// Résultats des fils secondaires.
#[derive(Debug)]
pub(crate) enum Event {
    /// Recherche terminée ; `user` : demandée (menu, page), pas automatique.
    Checked(Result<Option<Manifest>, Failure>, bool),
    Downloaded(Manifest, Result<PathBuf, Failure>),
    Installed(Result<install::Installed, install::Error>),
}

/// Message de la page plume://update (origine vérifiée).
#[derive(Debug, PartialEq)]
pub(crate) enum Command {
    Get,
    Check,
    Download,
    Install,
}

pub(crate) fn trusted_origin(origin: &str) -> bool {
    crate::settings::page_origin(origin, "update")
}

pub(crate) fn parse(body: &str) -> Option<Command> {
    Some(match body {
        "get" => Command::Get,
        "check" => Command::Check,
        "download" => Command::Download,
        "install" => Command::Install,
        _ => return None,
    })
}

/// Heure (s depuis 1970) de la dernière recherche réussie, dans update-check.txt.
fn last_check_file() -> Option<PathBuf> {
    data_dir().map(|d| d.join("update-check.txt"))
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Prochaine recherche automatique, d'après la dernière réussie.
pub(crate) fn first_check(mode: AutoUpdate) -> Option<Instant> {
    if mode == AutoUpdate::Off || update::platform().is_none() {
        return None;
    }
    let last: u64 = last_check_file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| t.trim().parse().ok()).unwrap_or(0);
    let wait = (last + EVERY.as_secs()).saturating_sub(now_secs());
    Some(Instant::now() + Duration::from_secs(wait).max(AFTER_LAUNCH))
}

impl App {
    /// Recherche automatique due (boucle d'événements).
    pub(crate) fn update_tick(&mut self, now: Instant) {
        if self.cfg.auto_update == AutoUpdate::Off {
            self.update_at = None;
            return;
        }
        // Réactivé dans config.txt : reprend d'après la dernière recherche.
        if self.update_at.is_none() {
            self.update_at = first_check(self.cfg.auto_update);
        }
        if self.update_at.is_some_and(|at| now >= at) {
            self.update_at = Some(now + EVERY);
            self.check_updates(false);
        }
    }

    /// Lance une recherche en arrière-plan (sauf si une est déjà en cours, ou une mise à jour
    /// déjà téléchargée ou en installation).
    pub(crate) fn check_updates(&mut self, user: bool) {
        if matches!(self.update, State::Checking | State::Downloading(_) | State::Installing(_)) {
            return;
        }
        if !user && matches!(self.update, State::Ready(..)) {
            return;
        }
        self.update = State::Checking;
        self.send_update();
        let proxy = self.shared.proxy.clone();
        std::thread::spawn(move || {
            let result = update::check(&update::current_version());
            let _ = proxy.send_event(Ev(None, Msg::Update(Event::Checked(result, user))));
        });
    }

    fn download_update(&mut self, m: Manifest) {
        self.update = State::Downloading(m.clone());
        self.send_update();
        let proxy = self.shared.proxy.clone();
        std::thread::spawn(move || {
            let result = update::download(&m, &update::download_dir());
            let _ = proxy.send_event(Ev(None, Msg::Update(Event::Downloaded(m, result))));
        });
    }

    /// Message discret cliquable dans la fenêtre au premier plan (ouvre plume://update).
    fn update_notice(&self, text: &str) {
        if let Some(t) = self.target(None) {
            self.wins[t].notice_action(text, "update-open");
        }
    }

    pub(crate) fn update_event(&mut self, e: Event) {
        match e {
            Event::Checked(result, user) => {
                if result.is_ok()
                    && let Some(f) = last_check_file()
                {
                    let _ = std::fs::write(f, now_secs().to_string());
                }
                match result {
                    Ok(None) => self.update = State::UpToDate,
                    Ok(Some(m)) if self.cfg.auto_update == AutoUpdate::Download && !user => self.download_update(m),
                    Ok(Some(m)) => {
                        if !user {
                            self.update_notice(&format!("Plume {} est disponible", m.version));
                        }
                        self.update = State::Available(m);
                    }
                    Err(f) => {
                        eprintln!("plume: mise à jour : {}", f.message());
                        // Recherche automatique en échec : discrète, rien ne change à l'écran.
                        self.update = if user { State::Failed(f.message().into()) } else { State::Idle };
                    }
                }
            }
            Event::Downloaded(m, Ok(path)) => {
                self.update_notice(&format!("Plume {} est prête : redémarrer pour mettre à jour", m.version));
                self.update = State::Ready(m, path);
            }
            Event::Downloaded(_, Err(f)) => self.update = State::Failed(f.message().into()),
            Event::Installed(Ok(done)) => match install::relaunch(&done) {
                Ok(()) => self.quit = true,
                Err(_) => self.update = State::Failed("Mise à jour installée : quittez et rouvrez Plume pour l'utiliser.".into()),
            },
            Event::Installed(Err(e)) => {
                // Fichier sain à installer à la main : ouvert (.dmg) ou montré (plume.exe).
                if let Some(p) = &e.manual {
                    if cfg!(target_os = "macos") {
                        crate::prefs::open_path(p);
                    } else {
                        crate::prefs::reveal_path(p);
                    }
                }
                self.update = State::Failed(e.message);
            }
        }
        self.send_update();
    }

    /// Message de plume://update.
    pub(crate) fn update_page(&mut self, cmd: Command) {
        match (cmd, std::mem::take(&mut self.update)) {
            (Command::Check, state) => {
                self.update = state;
                return self.check_updates(true);
            }
            (Command::Download, State::Available(m)) => return self.download_update(m),
            (Command::Install, State::Ready(m, path)) => {
                self.update = State::Installing(m.clone());
                let proxy = self.shared.proxy.clone();
                std::thread::spawn(move || {
                    let result = install::install(&path, &m.version);
                    let _ = proxy.send_event(Ev(None, Msg::Update(Event::Installed(result))));
                });
            }
            (_, state) => self.update = state,
        }
        self.send_update();
    }

    /// Ouvre plume://update ; une recherche est lancée si rien n'est encore connu.
    pub(crate) fn open_update(&mut self, t: usize, check: bool) {
        self.open_page(t, "update", UPDATE);
        if check && matches!(self.update, State::Idle | State::UpToDate | State::Failed(_)) {
            self.check_updates(true);
        }
        self.send_update();
    }

    /// État envoyé aux onglets qui affichent plume://update :
    /// `load({current, state, version, notes, message})`.
    pub(crate) fn send_update(&self) {
        let (state, m, message): (&str, Option<&Manifest>, &str) = match &self.update {
            State::Idle => ("idle", None, ""),
            State::Checking => ("checking", None, ""),
            State::UpToDate => ("uptodate", None, ""),
            State::Available(m) => ("available", Some(m), ""),
            State::Downloading(m) => ("downloading", Some(m), ""),
            State::Ready(m, _) => ("ready", Some(m), ""),
            State::Installing(m) => ("installing", Some(m), ""),
            State::Failed(text) => ("failed", None, text),
        };
        let js = format!(
            "load({{current:{},state:{},version:{},notes:{},message:{}}})",
            js_str(env!("CARGO_PKG_VERSION")),
            js_str(state),
            js_str(m.map_or("", |m| m.version.as_str())),
            js_str(m.map_or("", |m| m.notes.as_str())),
            js_str(message),
        );
        for w in &self.wins {
            for view in w.tabs.iter().filter(|t| local_page(&t.url) == Some("update")).filter_map(|t| t.view.as_ref()) {
                let _ = view.evaluate_script(&js);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_messages() {
        assert_eq!(parse("get"), Some(Command::Get));
        assert_eq!(parse("install"), Some(Command::Install));
        assert_eq!(parse("install:x"), None);
        assert!(trusted_origin("plume://update") || trusted_origin("plume://update/"));
        assert!(!trusted_origin("plume://downloads") && !trusted_origin("https://update"));
    }
}
