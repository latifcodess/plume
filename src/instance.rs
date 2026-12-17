//! Une seule instance de Plume : un second lancement (`plume <url>`, plume.exe <url>) transmet
//! ses adresses à la première, qui passe au premier plan, puis s'arrête.
//!
//! Canal local, propre à l'utilisateur : socket plume.sock dans le dossier de données (macOS,
//! Linux), tube nommé (Windows). Une adresse par ligne ; tout ce qui arrive repasse par le filtre
//! d'external.rs. Les builds de debug ont leur propre canal : `cargo run` marche à côté du Plume
//! installé.

use std::io::Read;

use crate::{Ev, Msg, Proxy};

/// Taille maximale d'un message.
const MAX: u64 = 64 * 1024;

const NAME: &str = if cfg!(debug_assertions) { "plume-debug" } else { "plume" };

pub(crate) enum Claim {
    /// Première instance ; None : canal indisponible, Plume marche alors sans.
    First(Option<platform::Listener>),
    /// Déjà lancé : adresses transmises.
    Sent,
}

/// Devient la première instance, ou transmet `urls` à celle qui tourne.
pub(crate) fn claim(urls: &[String]) -> Claim {
    platform::claim(&urls.join("\n"))
}

/// Reçoit les adresses des lancements suivants, sur un fil secondaire.
pub(crate) fn serve(listener: platform::Listener, proxy: Proxy) {
    std::thread::spawn(move || listener.run(|urls| proxy.send_event(Ev(None, Msg::External(urls))).is_ok()));
}

/// Lit un message ; None s'il est illisible.
fn read(from: impl Read) -> Option<Vec<String>> {
    let mut text = String::new();
    from.take(MAX).read_to_string(&mut text).ok()?;
    Some(text.lines().filter(|l| !l.trim().is_empty()).map(str::to_owned).collect())
}

#[cfg(unix)]
mod platform {
    use std::{
        io::Write,
        os::unix::{
            fs::PermissionsExt,
            net::{UnixListener, UnixStream},
        },
        path::{Path, PathBuf},
        time::Duration,
    };

    use super::*;

    const TIMEOUT: Option<Duration> = Some(Duration::from_secs(2));

    pub struct Listener(UnixListener);

    fn path() -> Option<PathBuf> {
        crate::prefs::data_dir().map(|d| d.join(format!("{NAME}.sock")))
    }

    pub fn claim(message: &str) -> Claim {
        path().map_or(Claim::First(None), |p| claim_at(&p, message))
    }

    pub fn claim_at(path: &Path, message: &str) -> Claim {
        if let Ok(mut s) = UnixStream::connect(path) {
            let _ = s.set_write_timeout(TIMEOUT);
            if s.write_all(message.as_bytes()).is_ok() {
                return Claim::Sent;
            }
        }
        // Personne n'écoute : socket absent, ou reste d'un Plume arrêté.
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::remove_file(path);
        match UnixListener::bind(path) {
            Ok(l) => {
                let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
                Claim::First(Some(Listener(l)))
            }
            Err(e) => {
                eprintln!("plume: instance unique indisponible : {e}");
                Claim::First(None)
            }
        }
    }

    impl Listener {
        pub fn run(self, send: impl Fn(Vec<String>) -> bool) {
            for s in self.0.incoming().flatten() {
                let _ = s.set_read_timeout(TIMEOUT);
                if let Some(urls) = read(s)
                    && !send(urls)
                {
                    return; // boucle terminée
                }
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::{
        fs::{File, OpenOptions},
        io::Write,
        mem::ManuallyDrop,
        os::windows::{fs::OpenOptionsExt, io::FromRawHandle},
        time::Duration,
    };

    use windows::{
        Win32::{
            Foundation::HANDLE,
            Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND},
            System::Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_TYPE_BYTE, PIPE_WAIT,
            },
            UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow},
        },
        core::HSTRING,
    };

    use super::*;

    /// SECURITY_IDENTIFICATION : l'autre bout ne peut pas agir au nom de l'utilisateur.
    const IDENTIFICATION: u32 = 0x0001_0000;

    pub struct Listener(HANDLE);
    // Un HANDLE de tube s'utilise depuis n'importe quel fil ; un seul s'en sert ici.
    unsafe impl Send for Listener {}

    pub fn claim(message: &str) -> Claim {
        let name = format!(r"\\.\pipe\{NAME}-{}", std::env::var("USERNAME").unwrap_or_default());
        // Droits par défaut d'un tube : écriture pour l'utilisateur et les administrateurs.
        // FIRST_PIPE_INSTANCE : échoue si un Plume l'a déjà créé.
        let pipe = unsafe {
            CreateNamedPipeW(
                &HSTRING::from(&name),
                PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                0,
                MAX as u32,
                0,
                None,
            )
        };
        if !pipe.is_invalid() {
            return Claim::First(Some(Listener(pipe)));
        }
        // Le Plume qui tourne a le droit de passer au premier plan (celui-ci vient d'être lancé).
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        // Tube occupé par un autre lancement : nouvel essai, 2 s au plus.
        for _ in 0..40 {
            if let Ok(mut f) = OpenOptions::new().write(true).security_qos_flags(IDENTIFICATION).open(&name)
                && f.write_all(message.as_bytes()).is_ok()
            {
                return Claim::Sent;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        eprintln!("plume: instance unique indisponible");
        Claim::First(None)
    }

    impl Listener {
        pub fn run(self, send: impl Fn(Vec<String>) -> bool) {
            loop {
                // Erreur possible sans gravité : client connecté juste avant l'appel.
                let _ = unsafe { ConnectNamedPipe(self.0, None) };
                // Le tube reste ouvert pour le client suivant.
                let file = ManuallyDrop::new(unsafe { File::from_raw_handle(self.0.0) });
                let urls = read(&*file);
                let _ = unsafe { DisconnectNamedPipe(self.0) };
                match urls.map(&send) {
                    Some(true) => {}
                    Some(false) => return, // boucle terminée
                    None => std::thread::sleep(Duration::from_millis(50)),
                }
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::{platform::claim_at, *};

    #[test]
    fn second_launch_is_forwarded() {
        let path = std::env::temp_dir().join(format!("plume-{}.sock", std::process::id()));
        std::fs::write(&path, "").unwrap(); // reste d'un Plume arrêté
        let Claim::First(Some(listener)) = claim_at(&path, "ignoré") else { panic!("première instance attendue") };
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || listener.run(|urls| tx.send(urls).is_ok()));
        let wait = std::time::Duration::from_secs(5);
        assert!(matches!(claim_at(&path, "https://a.example/\nhttps://b.example/"), Claim::Sent));
        assert_eq!(rx.recv_timeout(wait).unwrap(), ["https://a.example/", "https://b.example/"]);
        assert!(matches!(claim_at(&path, ""), Claim::Sent)); // sans adresse : premier plan seulement
        assert!(rx.recv_timeout(wait).unwrap().is_empty());
        std::fs::remove_file(path).unwrap();
    }
}
