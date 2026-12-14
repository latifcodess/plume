//! Installation d'une mise à jour déjà téléchargée et vérifiée (update.rs), puis relance.
//!
//! - macOS (comme Pulse) : le .dmg est monté en lecture seule ; Plume.app y est contrôlée
//!   (identifiant, version annoncée, signature de code intacte, processeur), copiée à côté de
//!   l'app installée, puis les deux sont échangées d'un coup (`renamex_np`, `RENAME_SWAP`) : à
//!   tout instant, une app complète est en place. Dossier sans droit d'écriture (app installée
//!   par un autre compte) : même copie avec les droits d'administrateur (macOS demande le mot
//!   de passe ou Touch ID) ; refus ou échec : le .dmg est ouvert pour une installation à la
//!   main. La signature ad hoc de la nouvelle app est gardée telle quelle (copie par ditto).
//! - Windows : le .zip est extrait (tar.exe du système) à côté de plume.exe ; plume.exe, en
//!   cours d'exécution, est renommé plume.exe.old (Windows le permet), puis le nouveau prend sa
//!   place ; en cas d'échec, l'ancien est remis. plume.exe.old est supprimé au lancement suivant.
//!
//! Relance : le nouveau Plume est lancé avec --updated (message « Plume x.y.z est installée »),
//! après la fermeture de l'ancien.

use std::path::{Path, PathBuf};

/// Argument de la relance après une mise à jour.
pub const UPDATED: &str = "--updated";

/// Échec de l'installation : message, et le fichier sain à installer à la main (le .dmg, ou
/// le nouveau plume.exe) le cas échéant.
#[derive(Debug)]
pub struct Error {
    pub message: String,
    pub manual: Option<PathBuf>,
}

fn fail(message: impl Into<String>) -> Error {
    Error { message: message.into(), manual: None }
}

/// Ce qu'il reste à faire après une installation réussie : relancer, en supprimant l'ancienne
/// version une fois Plume fermé (macOS).
#[derive(Debug)]
pub struct Installed {
    pub target: PathBuf,
    /// Ancienne version mise de côté (macOS), supprimée par le script de relance.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub old: Option<PathBuf>,
}

/// Nom aléatoire suffisant pour un dossier de travail (pid et horloge).
fn unique(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    format!("{prefix}{}-{nanos}", std::process::id())
}

pub use platform::{cleanup, install, relaunch};

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::{
        ffi::CString,
        os::unix::ffi::OsStrExt,
        process::{Command, Stdio},
    };

    /// Début du nom des copies de travail posées à côté de l'app.
    const STAGING: &str = ".Plume-update-";
    const IDENTIFIER: &str = "codes.latif.plume";

    unsafe extern "C" {
        fn renamex_np(from: *const std::ffi::c_char, to: *const std::ffi::c_char, flags: std::ffi::c_uint) -> std::ffi::c_int;
    }
    const RENAME_SWAP: std::ffi::c_uint = 0x2;

    fn run(cmd: &str, args: &[&std::ffi::OsStr]) -> bool {
        Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    }

    fn output(cmd: &str, args: &[&std::ffi::OsStr]) -> Option<String> {
        let out = Command::new(cmd).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    /// Plume.app qui contient l'exécutable en cours (None : lancé hors d'une app, cargo run).
    fn bundle() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
        let app = exe.parent()?.parent()?.parent()?;
        (app.extension()? == "app" && exe.parent()?.ends_with("Contents/MacOS")).then(|| app.to_owned())
    }

    /// Volume monté, démonté à la fin de la portée.
    struct Mount(PathBuf);
    impl Drop for Mount {
        fn drop(&mut self) {
            run("/usr/bin/hdiutil", &["detach".as_ref(), self.0.as_os_str(), "-force".as_ref()]);
            let _ = std::fs::remove_dir(&self.0); // seulement s'il est vide (démonté)
        }
    }

    /// La nouvelle app doit être Plume, dans la version annoncée, intacte, et tourner sur ce Mac.
    fn problem(app: &Path, version: &str) -> Option<String> {
        let plist = app.join("Contents/Info.plist");
        let key = |k: &str| output("/usr/bin/plutil", &["-extract".as_ref(), k.as_ref(), "raw".as_ref(), "-o".as_ref(), "-".as_ref(), plist.as_os_str()]);
        if key("CFBundleIdentifier").as_deref() != Some(IDENTIFIER) || key("CFBundleShortVersionString").as_deref() != Some(version) {
            return Some(format!("La mise à jour ne contient pas Plume {version}."));
        }
        if !run("/usr/bin/codesign", &["--verify".as_ref(), "--deep".as_ref(), "--strict".as_ref(), app.as_os_str()]) {
            return Some("L'app de la mise à jour est abîmée (signature de code).".into());
        }
        let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x86_64" };
        let archs = output("/usr/bin/lipo", &["-archs".as_ref(), app.join("Contents/MacOS/plume").as_os_str()]).unwrap_or_default();
        if !archs.split_whitespace().any(|a| a == arch) {
            return Some("Cette mise à jour n'est pas prévue pour le processeur de ce Mac.".into());
        }
        None
    }

    pub fn install(dmg: &Path, version: &str) -> Result<Installed, Error> {
        let target = bundle().ok_or_else(|| fail("Plume ne tourne pas depuis Plume.app : mise à jour impossible ici."))?;
        install_into(&target, dmg, version)
    }

    /// Remplace l'app `target` par celle du .dmg (séparé d'`install` pour les tests).
    pub(super) fn install_into(target: &Path, dmg: &Path, version: &str) -> Result<Installed, Error> {
        let target = target.to_owned();
        let parent = target.parent().ok_or_else(|| fail("Emplacement de Plume.app introuvable."))?.to_owned();
        let manual = |message: &str| Error { message: message.into(), manual: Some(dmg.to_owned()) };

        let mount = Mount(std::env::temp_dir().join(unique("plume-update-")));
        std::fs::create_dir_all(&mount.0).map_err(|_| fail("Impossible de préparer l'image disque."))?;
        let attach = ["attach".as_ref(), dmg.as_os_str(), "-nobrowse".as_ref(), "-readonly".as_ref(), "-noautoopen".as_ref(), "-mountpoint".as_ref(), mount.0.as_os_str()];
        if !run("/usr/bin/hdiutil", &attach) {
            return Err(fail("Impossible d'ouvrir l'image disque téléchargée."));
        }
        let new_app = mount.0.join("Plume.app");
        if let Some(p) = problem(&new_app, version) {
            return Err(fail(p));
        }

        let staged = parent.join(format!("{}.app", unique(STAGING)));
        if run("/usr/bin/ditto", &[new_app.as_os_str(), staged.as_os_str()]) {
            let (from, to) = (CString::new(staged.as_os_str().as_bytes()), CString::new(target.as_os_str().as_bytes()));
            let (Ok(from), Ok(to)) = (from, to) else { return Err(fail("Chemin invalide.")) };
            // SAFETY : chaînes C valides le temps de l'appel.
            if unsafe { renamex_np(from.as_ptr(), to.as_ptr(), RENAME_SWAP) } == 0 {
                return Ok(Installed { target, old: Some(staged) }); // `staged` contient l'ancienne
            }
            let _ = std::fs::remove_dir_all(&staged);
            return Err(manual("macOS a refusé de remplacer Plume : glissez la nouvelle version dans Applications."));
        }
        let _ = std::fs::remove_dir_all(&staged);
        // Pas le droit d'écrire à côté de l'app : même opération en administrateur. Les chemins
        // sont passés en arguments (quoted form), jamais insérés tels quels dans le script.
        if admin_replace(&new_app, &target, &staged) {
            return Ok(Installed { target, old: None });
        }
        Err(manual("Mise à jour non installée (droits refusés) : glissez la nouvelle version dans Applications."))
    }

    /// Copie puis échange avec les droits d'administrateur (fenêtre de mot de passe de macOS).
    /// L'ancienne version est mise de côté puis supprimée ; en cas d'échec, elle est remise.
    fn admin_replace(new_app: &Path, target: &Path, staged: &Path) -> bool {
        let old = staged.with_extension("old");
        let script = r#"new="$1"; target="$2"; staged="$3"; old="$4"
/usr/bin/ditto "$new" "$staged" || exit 1
/bin/mv "$target" "$old" || { /bin/rm -rf "$staged"; exit 1; }
if /bin/mv "$staged" "$target"; then /bin/rm -rf "$old"; else /bin/mv "$old" "$target"; /bin/rm -rf "$staged"; exit 1; fi"#;
        let apple = [
            "on run argv",
            "set cmd to \"/bin/sh -c \" & quoted form of (item 1 of argv) & \" sh\"",
            "repeat with i from 2 to count of argv",
            "set cmd to cmd & \" \" & quoted form of (item i of argv)",
            "end repeat",
            "do shell script cmd with prompt \"Plume veut installer sa mise à jour.\" with administrator privileges",
            "end run",
        ];
        let mut cmd = Command::new("/usr/bin/osascript");
        for line in apple {
            cmd.arg("-e").arg(line);
        }
        cmd.arg(script).arg(new_app).arg(target).arg(staged).arg(&old);
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    }

    /// Attend la fermeture de Plume, supprime l'ancienne version, ouvre la nouvelle.
    pub fn relaunch(done: &Installed) -> std::io::Result<()> {
        let script = r#"pid="$1"; app="$2"; old="$3"; tries=0
while kill -0 "$pid" 2>/dev/null; do
  tries=$((tries + 1)); if [ "$tries" -gt 150 ]; then kill -9 "$pid" 2>/dev/null; fi
  /bin/sleep 0.2
done
[ -n "$old" ] && /bin/rm -rf "$old"
/usr/bin/open -n "$app" --args --updated"#;
        let old = done.old.as_deref().map(|p| p.as_os_str().to_owned()).unwrap_or_default();
        Command::new("/bin/sh")
            .args(["-c", script, "sh"])
            .arg(std::process::id().to_string())
            .arg(&done.target)
            .arg(old)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
    }

    /// Copies de travail laissées par une mise à jour interrompue.
    pub fn cleanup() {
        let Some(parent) = bundle().and_then(|b| b.parent().map(Path::to_owned)) else { return };
        for entry in std::fs::read_dir(parent).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(STAGING) && (name.ends_with(".app") || name.ends_with(".old")) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use std::process::{Command, Stdio};

    const STAGING: &str = ".plume-update-";

    fn exe() -> Option<PathBuf> {
        std::env::current_exe().ok()
    }

    fn old_of(exe: &Path) -> PathBuf {
        exe.with_extension("exe.old")
    }

    /// tar.exe de Windows (10 et plus) lit les .zip.
    fn extract(zip: &Path, dir: &Path) -> bool {
        let tar = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from).join(r"System32\tar.exe");
        Command::new(tar).arg("-xf").arg(zip).arg("-C").arg(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    }

    pub fn install(zip: &Path, _version: &str) -> Result<Installed, Error> {
        let exe = exe().ok_or_else(|| fail("Emplacement de plume.exe introuvable."))?;
        let dir = exe.parent().ok_or_else(|| fail("Dossier de plume.exe introuvable."))?.to_owned();
        // Extrait à côté de plume.exe (même volume : remplacement par simple renommage), ou,
        // sans droit d'écriture, dans le cache, pour un remplacement à la main.
        let staging = dir.join(unique(STAGING));
        if std::fs::create_dir(&staging).is_err() {
            let fallback = zip.with_extension("");
            let _ = std::fs::remove_dir_all(&fallback);
            let _ = std::fs::create_dir_all(&fallback);
            let manual = extract(zip, &fallback).then(|| fallback.join("plume.exe")).filter(|p| p.is_file());
            return Err(Error {
                message: format!("Pas le droit d'écrire dans {} : remplacez plume.exe à la main.", dir.display()),
                manual,
            });
        }
        let cleanup = |e: Error| {
            let _ = std::fs::remove_dir_all(&staging);
            e
        };
        if !extract(zip, &staging) {
            return Err(cleanup(fail("Impossible d'extraire la mise à jour.")));
        }
        let new = staging.join("plume.exe");
        let is_pe = std::fs::read(&new).is_ok_and(|b| b.starts_with(b"MZ"));
        if !is_pe {
            return Err(cleanup(fail("La mise à jour ne contient pas plume.exe.")));
        }
        let old = old_of(&exe);
        let _ = std::fs::remove_file(&old);
        if std::fs::rename(&exe, &old).is_err() {
            return Err(cleanup(fail("Windows a refusé de remplacer plume.exe.")));
        }
        if std::fs::rename(&new, &exe).is_err() {
            let _ = std::fs::rename(&old, &exe); // l'ancienne version reste en place
            return Err(cleanup(fail("Windows a refusé de remplacer plume.exe.")));
        }
        // Licences et notices : au mieux (le programme est déjà en place).
        for name in ["LICENSE", "NOTICE", "THIRD_PARTY_LICENSES"] {
            let _ = std::fs::rename(staging.join(name), dir.join(name));
        }
        let _ = std::fs::remove_dir_all(&staging);
        Ok(Installed { target: exe, old: None })
    }

    /// Lance le nouveau plume.exe, qui attend la fermeture de celui-ci (--wait-pid).
    pub fn relaunch(done: &Installed) -> std::io::Result<()> {
        Command::new(&done.target).arg(UPDATED).arg("--wait-pid").arg(std::process::id().to_string()).spawn().map(|_| ())
    }

    /// Au lancement : attend l'ancien Plume s'il se ferme encore (--wait-pid), puis supprime
    /// plume.exe.old et les dossiers d'extraction restés là.
    pub fn cleanup() {
        let args: Vec<String> = std::env::args().collect();
        if let Some(pid) = args.iter().position(|a| a == "--wait-pid").and_then(|i| args.get(i + 1)).and_then(|p| p.parse::<u32>().ok()) {
            wait(pid);
        }
        let Some(exe) = exe() else { return };
        let _ = std::fs::remove_file(old_of(&exe));
        let Some(dir) = exe.parent() else { return };
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with(STAGING) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }

    /// Attend (10 s au plus) la fin du processus `pid`.
    fn wait(pid: u32) {
        use windows::Win32::{
            Foundation::CloseHandle,
            System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        };
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                WaitForSingleObject(h, 10_000);
                let _ = CloseHandle(h);
            }
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    use super::*;

    pub fn install(_: &Path, _: &str) -> Result<Installed, Error> {
        let _ = unique("");
        Err(fail("Mises à jour intégrées indisponibles sur ce système."))
    }

    pub fn relaunch(_: &Installed) -> std::io::Result<()> {
        Ok(())
    }

    pub fn cleanup() {}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::platform::install_into;

    /// Avec un vrai .dmg (scripts/package-macos) : cargo test install -- --ignored.
    #[test]
    #[ignore]
    fn swap_app() {
        let version = env!("CARGO_PKG_VERSION");
        let dmg = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("dist/Plume-{version}-macos.dmg"));
        assert!(dmg.is_file(), "lancer scripts/package-macos d'abord");
        let dir = std::env::temp_dir().join(format!("plume-install-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let target = dir.join("Plume.app");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("ancienne"), "x").unwrap();
        // Mauvaise version annoncée : refusée, l'ancienne app intacte.
        let err = install_into(&target, &dmg, "9.9.9").unwrap_err();
        assert!(err.message.contains("9.9.9"), "{}", err.message);
        assert!(target.join("ancienne").is_file());
        // Bonne version : échangée ; l'ancienne est dans `old`.
        let done = install_into(&target, &dmg, version).unwrap();
        assert!(target.join("Contents/MacOS/plume").is_file());
        let old = done.old.unwrap();
        assert!(old.join("ancienne").is_file());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2); // l'app et l'ancienne, rien d'autre
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
