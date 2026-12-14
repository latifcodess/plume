//! Téléchargements : nom de fichier sûr et unique, attribut de quarantaine (macOS), liste des
//! téléchargements terminés (downloads.txt) et page plume://downloads (messages IPC, état).
//!
//! wry ne donne que le début (URL, chemin proposé, accepter ou refuser) et la fin (chemin,
//! réussite) : pas de progression, pas de taille annoncée, pas d'annulation en cours de route.

use std::path::{Path, PathBuf};

use crate::bar::js_str;

/// Nombre maximal de téléchargements gardés dans la liste.
const MAX_ITEMS: usize = 1000;

/// Un téléchargement terminé.
#[derive(Clone, Debug, PartialEq)]
pub struct Download {
    /// Fin du téléchargement, secondes Unix.
    pub time: u64,
    /// Taille du fichier à la fin, en octets.
    pub size: u64,
    /// Site d'origine (domaine de la page qui a lancé le téléchargement).
    pub origin: String,
    /// Adresse du fichier (data: réduit à « data: »).
    pub url: String,
    /// Fichier enregistré.
    pub path: String,
}

impl Download {
    pub fn name(&self) -> &str {
        Path::new(&self.path).file_name().and_then(|n| n.to_str()).unwrap_or(&self.path)
    }
}

/// Liste des téléchargements, du plus récent au plus ancien, et son fichier.
pub struct Downloads {
    file: Option<PathBuf>,
    pub items: Vec<Download>,
}

impl Downloads {
    pub fn load(file: Option<PathBuf>) -> Downloads {
        let text = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        Downloads { file, items: parse_list(&text) }
    }

    /// Ajoute un téléchargement en tête et réécrit le fichier.
    pub fn add(&mut self, d: Download) {
        self.items.retain(|x| x.path != d.path);
        self.items.insert(0, d);
        self.items.truncate(MAX_ITEMS);
        self.save();
    }

    /// Retire de la liste (pas du disque) ; `false` si le chemin n'y était pas.
    pub fn remove(&mut self, path: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|x| x.path != path);
        let removed = self.items.len() != before;
        if removed {
            self.save();
        }
        removed
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.save();
    }

    pub fn contains(&self, path: &str) -> bool {
        self.items.iter().any(|x| x.path == path)
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        let written = file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(file, serialize(&self.items)));
        if let Err(e) = written {
            eprintln!("plume: impossible d'écrire {} : {e}", file.display());
        }
    }
}

/// downloads.txt : une ligne par téléchargement, « fin<TAB>taille<TAB>site<TAB>url<TAB>chemin ».
fn parse_list(text: &str) -> Vec<Download> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.splitn(5, '\t');
            let (time, size) = (f.next()?.parse().ok()?, f.next()?.parse().ok()?);
            let (origin, url, path) = (f.next()?.to_owned(), f.next()?.to_owned(), f.next()?.to_owned());
            (!path.is_empty()).then_some(Download { time, size, origin, url, path })
        })
        .take(MAX_ITEMS)
        .collect()
}

fn serialize(items: &[Download]) -> String {
    let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    items
        .iter()
        .map(|d| format!("{}\t{}\t{}\t{}\t{}\n", d.time, d.size, clean(&d.origin), clean(&d.url), d.path.replace(['\n', '\r'], " ")))
        .collect()
}

/// Adresse gardée dans la liste : une URL data: (contenu du fichier) est réduite à « data: ».
pub fn stored_url(url: &str) -> String {
    if url.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:")) { "data:".into() } else { url.chars().take(2048).collect() }
}

/// Nom de fichier sûr : sans dossier, sans caractère interdit (Windows compris), ni caché
/// (point initial), ni nom réservé de Windows, 200 octets au plus (extension gardée).
pub fn sanitize(name: &str) -> String {
    // Dernier composant seulement, quel que soit le séparateur.
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base
        .chars()
        .map(|c| if c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    let mut s = cleaned.trim().trim_start_matches('.').trim_end_matches(['.', ' ']).to_owned();
    if s.is_empty() {
        s = "téléchargement".into();
    }
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        s.insert(0, '_');
    }
    if s.len() > 200 {
        let (stem, ext) = split_ext(&s);
        let ext = if ext.len() <= 20 { ext } else { "" };
        let mut cut = 200 - ext.len();
        while !stem.is_char_boundary(cut) {
            cut -= 1;
        }
        s = format!("{}{ext}", &stem[..cut]);
    }
    s
}

/// « nom.ext » → (« nom », « .ext ») ; « archive.tar.gz » garde « .gz ».
fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    }
}

/// Chemin libre dans `dir` : `name`, sinon « nom (1).ext », « nom (2).ext »… Jamais un fichier
/// existant ni un chemin déjà promis à un autre téléchargement en cours (`taken`).
pub fn unique(dir: &Path, name: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let (stem, ext) = split_ext(name);
    let free = |p: &Path| !taken(p) && std::fs::symlink_metadata(p).is_err();
    let first = dir.join(name);
    if free(&first) {
        return first;
    }
    (1..10_000).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| free(p)).unwrap_or_else(|| {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        dir.join(format!("{stem} ({t}){ext}"))
    })
}

/// Nom d'origine d'un chemin proposé par le moteur, avant son « (n) » anti-doublon. wry (et
/// WebView2) vérifie les doublons dans le dossier Téléchargements du système et renomme
/// « nom.ext » en « nom (1).ext », « nom (2).ext »… (wry coupe au premier point :
/// « archive (1).tar.gz »). Ce renommage n'a de sens que pour ce dossier-là : ailleurs
/// (download-dir), Plume repart du nom d'origine et vérifie lui-même les doublons. Le « (n) »
/// n'est retiré que si tous les noms précédents existent bien dans le dossier proposé : sinon,
/// c'était le vrai nom du fichier.
pub fn original_name(proposed: &Path) -> Option<String> {
    let dir = proposed.parent()?;
    let name = proposed.file_name()?.to_str()?;
    // Dernier « (n) » suivi de la fin ou d'un point.
    let (open, n) = name.rmatch_indices(" (").find_map(|(i, _)| {
        let rest = &name[i + 2..];
        let close = rest.find(')')?;
        let n: u32 = rest[..close].parse().ok().filter(|n| *n >= 1 && rest[..close].bytes().all(|b| b.is_ascii_digit()))?;
        let after = &rest[close + 1..];
        (after.is_empty() || after.starts_with('.')).then_some((i, n))
    })?;
    let close = open + name[open..].find(')')?;
    let (base, ext) = (&name[..open], &name[close + 1..]);
    let original = format!("{base}{ext}");
    let taken = |p: PathBuf| std::fs::symlink_metadata(p).is_ok();
    (taken(dir.join(&original)) && (1..n).all(|k| taken(dir.join(format!("{base} ({k}){ext}"))))).then_some(original)
}

/// Dossier d'enregistrement : download-dir (« ~/ » = dossier personnel), sinon le dossier
/// Téléchargements du système.
pub fn target_dir(configured: &str) -> PathBuf {
    let v = configured.trim();
    let custom = match v.strip_prefix("~/") {
        Some(rest) => dirs::home_dir().map(|h| h.join(rest)),
        None if !v.is_empty() => Some(PathBuf::from(v)),
        None => None,
    };
    custom
        .or_else(dirs::download_dir)
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// macOS : le fichier doit porter com.apple.quarantine, comme dans Safari (Gatekeeper le
/// vérifie à l'ouverture). Ajouté s'il manque ; un attribut déjà posé n'est pas touché.
#[cfg(target_os = "macos")]
pub fn ensure_quarantine(path: &Path) -> std::io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    unsafe extern "C" {
        fn getxattr(path: *const i8, name: *const i8, value: *mut u8, size: usize, position: u32, options: i32) -> isize;
        fn setxattr(path: *const i8, name: *const i8, value: *const u8, size: usize, position: u32, options: i32) -> i32;
    }
    let c_path = CString::new(path.as_os_str().as_bytes())?;
    let name = c"com.apple.quarantine";
    // SAFETY : chaînes C valides et terminées ; taille 0 = simple test de présence.
    if unsafe { getxattr(c_path.as_ptr(), name.as_ptr(), std::ptr::null_mut(), 0, 0, 0) } >= 0 {
        return Ok(());
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    // Drapeaux 0081 : mis en quarantaine par une application qui télécharge ; agent « Plume ».
    let value = format!("0081;{now:08x};Plume;");
    // SAFETY : chaînes C valides ; `value` vit jusqu'à la fin de l'appel.
    if unsafe { setxattr(c_path.as_ptr(), name.as_ptr(), value.as_ptr(), value.len(), 0, 0) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// download-ask : boîte de dialogue « Enregistrer » du système, ouverte sur `dest` (dossier et
/// nom proposés). `None` = annulée. Linux : pas de boîte de dialogue, `dest` est gardé.
#[cfg(target_os = "macos")]
pub fn save_dialog(_dir: &Path, dest: &Path) -> Option<PathBuf> {
    use objc2_app_kit::{NSModalResponseOK, NSSavePanel};
    use objc2_foundation::{NSString, NSURL};
    let mtm = objc2::MainThreadMarker::new()?;
    let panel = NSSavePanel::savePanel(mtm);
    if let Some(dir) = dest.parent() {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&dir.to_string_lossy()));
        panel.setDirectoryURL(Some(&url));
    }
    let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    panel.setNameFieldStringValue(&NSString::from_str(&name));
    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    let path = panel.URL()?.path()?;
    Some(PathBuf::from(path.to_string()))
}

#[cfg(target_os = "windows")]
pub fn save_dialog(dir: &Path, dest: &Path) -> Option<PathBuf> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows::{
        Win32::UI::Controls::Dialogs::{GetSaveFileNameW, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW},
        core::{PCWSTR, PWSTR},
    };
    let mut file = [0u16; 32_768];
    let name: Vec<u16> = dest.file_name().map(|n| n.encode_wide().collect()).unwrap_or_default();
    let n = name.len().min(file.len() - 1);
    file[..n].copy_from_slice(&name[..n]);
    let dir: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let max = file.len() as u32;
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: max,
        lpstrInitialDir: PCWSTR(dir.as_ptr()),
        Flags: OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    // SAFETY : tampons valides pendant l'appel ; la boîte de dialogue est modale.
    if !unsafe { GetSaveFileNameW(&mut ofn) }.as_bool() {
        return None;
    }
    let len = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    Some(PathBuf::from(std::ffi::OsString::from_wide(&file[..len])))
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn save_dialog(_dir: &Path, dest: &Path) -> Option<PathBuf> {
    Some(dest.to_owned())
}

/// Message envoyé par la page plume://downloads (chemins exacts de la liste).
#[derive(Debug, PartialEq)]
pub enum Command {
    Get,
    Open(String),
    Reveal(String),
    Remove(String),
    ClearAll,
    /// Annule un téléchargement en cours (identifiant).
    Cancel(u64),
}

/// Seule la page plume://downloads peut lire la liste ou ouvrir un fichier par ce canal.
pub fn trusted_origin(origin: &str) -> bool {
    crate::settings::page_origin(origin, "downloads")
}

/// Lit un message : `get`, `open:<chemin>`, `reveal:<chemin>`, `remove:<chemin>`, `clear-all`.
pub fn parse(body: &str) -> Option<Command> {
    let (cmd, arg) = body.split_once(':').unwrap_or((body, ""));
    let path = || (!arg.is_empty()).then(|| arg.to_owned());
    Some(match cmd {
        "get" if arg.is_empty() => Command::Get,
        "open" => Command::Open(path()?),
        "reveal" => Command::Reveal(path()?),
        "remove" => Command::Remove(path()?),
        "clear-all" if arg.is_empty() => Command::ClearAll,
        "cancel" => Command::Cancel(arg.parse().ok()?),
        _ => return None,
    })
}

/// Taille lisible : « 820 octets », « 12,4 Mo », « 80 Mo » (unités de 1000, comme le Finder).
pub fn size_text(n: u64) -> String {
    let units = ["octets", "Ko", "Mo", "Go", "To"];
    let (mut v, mut i) = (n as f64, 0);
    while v >= 1000.0 && i < units.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 {
        return format!("{n} octets");
    }
    // Une décimale sous 100 (« 12,4 Mo »), sans « ,0 ».
    let text = if v < 100.0 { format!("{:.1}", (v * 10.0).round() / 10.0) } else { format!("{:.0}", v) };
    format!("{} {}", text.trim_end_matches(".0").replace('.', ","), units[i])
}

/// Temps restant : « 45 s », « 3 min », « 1 h 05 ».
pub fn eta_text(secs: f64) -> String {
    let s = secs.ceil().max(1.0) as u64;
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min", s.div_ceil(60)),
        _ => format!("{} h {:02}", s / 3600, s % 3600 / 60),
    }
}

/// Ligne d'un téléchargement en cours : « 12,4 Mo sur 80 Mo · 1,2 Mo/s · 1 min restante ».
pub fn progress_text(received: u64, total: Option<u64>, speed: f64, remaining: Option<f64>) -> String {
    let mut parts = vec![match total {
        Some(t) => format!("{} sur {}", size_text(received), size_text(t)),
        None => size_text(received),
    }];
    if speed >= 1.0 {
        parts.push(format!("{}/s", size_text(speed as u64)));
    }
    if let Some(r) = remaining {
        let eta = eta_text(r);
        let left = if eta == "1 s" || eta == "1 min" { "restante" } else { "restantes" };
        parts.push(format!("{eta} {left}"));
    }
    parts.join(" · ")
}

/// Appel `load({items:[[chemin,nom,taille,fin,site,existe]…],private})` pour la page.
pub fn state_js(items: &[Download], private: bool) -> String {
    let rows: Vec<String> = items
        .iter()
        .map(|d| {
            let exists = Path::new(&d.path).exists();
            format!("[{},{},{},{},{},{exists}]", js_str(&d.path), js_str(d.name()), d.size, d.time, js_str(&d.origin))
        })
        .collect();
    format!("load({{items:[{}],private:{private}}})", rows.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_texts() {
        assert_eq!(size_text(820), "820 octets");
        assert_eq!(size_text(12_400_000), "12,4 Mo");
        assert_eq!(size_text(2_000_000), "2 Mo");
        assert_eq!(size_text(80_000_000), "80 Mo");
        assert_eq!(size_text(9_960_000), "10 Mo"); // 9,96 arrondi : pas « 10,0 »
        assert_eq!(size_text(250_400_000), "250 Mo");
        assert_eq!(size_text(1_500_000_000), "1,5 Go");
        assert_eq!(eta_text(44.2), "45 s");
        assert_eq!(eta_text(150.0), "3 min");
        assert_eq!(eta_text(3900.0), "1 h 05");
        assert_eq!(progress_text(12_400_000, Some(80_000_000), 1_200_000.0, Some(63.0)), "12,4 Mo sur 80 Mo · 1,2 Mo/s · 2 min restantes");
        assert_eq!(progress_text(1_000, Some(2_000), 1_000.0, Some(60.0)), "1 Ko sur 2 Ko · 1 Ko/s · 1 min restante");
        assert_eq!(progress_text(500, None, 0.0, None), "500 octets");
        assert_eq!(parse("cancel:7").map(|c| matches!(c, Command::Cancel(7))), Some(true));
        assert!(parse("cancel:").is_none());
    }

    #[test]
    fn file_names() {
        assert_eq!(sanitize("rapport.pdf"), "rapport.pdf");
        assert_eq!(sanitize("../../etc/passwd"), "passwd");
        assert_eq!(sanitize("C:\\Windows\\evil.exe"), "evil.exe");
        assert_eq!(sanitize("a:b*c?d\"e<f>g|h.txt"), "a_b_c_d_e_f_g_h.txt");
        assert_eq!(sanitize("..bashrc"), "bashrc");
        assert_eq!(sanitize("  notes.txt. "), "notes.txt");
        assert_eq!(sanitize("CON.txt"), "_CON.txt");
        assert_eq!(sanitize("com1"), "_com1");
        assert_eq!(sanitize("console.log"), "console.log");
        assert_eq!(sanitize(""), "téléchargement");
        assert_eq!(sanitize("/"), "téléchargement");
        assert_eq!(sanitize("tab\there\n.txt"), "tab_here_.txt");
        let long = format!("{}.pdf", "é".repeat(150));
        let s = sanitize(&long);
        assert!(s.len() <= 200 && s.ends_with(".pdf"), "{s}");
    }

    #[test]
    fn original_names() {
        let dir = std::env::temp_dir().join(format!("plume-dl-orig-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Rien d'existant : « (2) » fait partie du vrai nom.
        assert_eq!(original_name(&dir.join("photo (2).jpg")), None);
        for f in ["a.tar.gz", "a (1).tar.gz", "LISEZMOI", "notes.txt"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        assert_eq!(original_name(&dir.join("a (2).tar.gz")).as_deref(), Some("a.tar.gz"));
        assert_eq!(original_name(&dir.join("a (1).tar.gz")).as_deref(), Some("a.tar.gz"));
        assert_eq!(original_name(&dir.join("LISEZMOI (1)")).as_deref(), Some("LISEZMOI"));
        // « (3) » alors que « (2) » n'existe pas : pas un renommage du moteur.
        assert_eq!(original_name(&dir.join("a (3).tar.gz")), None);
        assert_eq!(original_name(&dir.join("notes (x).txt")), None);
        assert_eq!(original_name(&dir.join("notes.txt")), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unique_names() {
        let dir = std::env::temp_dir().join(format!("plume-dl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(unique(&dir, "a.pdf", |_| false), dir.join("a.pdf"));
        std::fs::write(dir.join("a.pdf"), "x").unwrap();
        assert_eq!(unique(&dir, "a.pdf", |_| false), dir.join("a (1).pdf"));
        // Déjà promis à un téléchargement en cours.
        assert_eq!(unique(&dir, "a.pdf", |p| p == dir.join("a (1).pdf")), dir.join("a (2).pdf"));
        assert_eq!(unique(&dir, "LISEZMOI", |_| false), dir.join("LISEZMOI"));
        std::fs::write(dir.join("LISEZMOI"), "x").unwrap();
        assert_eq!(unique(&dir, "LISEZMOI", |_| false), dir.join("LISEZMOI (1)"));
        #[cfg(target_os = "macos")]
        {
            let f = dir.join("a.pdf");
            ensure_quarantine(&f).unwrap();
            let out = std::process::Command::new("xattr").arg("-p").arg("com.apple.quarantine").arg(&f).output().unwrap();
            assert!(String::from_utf8_lossy(&out.stdout).starts_with("0081;"), "{out:?}");
            ensure_quarantine(&f).unwrap(); // déjà posé : inchangé
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn list_round_trip() {
        let d = Download { time: 1_700_000_000, size: 42, origin: "example.com".into(), url: "https://example.com/a.pdf".into(), path: "/tmp/dl/a\tb.pdf".into() };
        let items = parse_list(&serialize(std::slice::from_ref(&d)));
        assert_eq!(items, std::slice::from_ref(&d));
        assert_eq!(items[0].name(), "a\tb.pdf");
        assert!(parse_list("x\ty\n1\t2\n").is_empty());
        assert_eq!(stored_url("DATA:application/pdf;base64,AAAA"), "data:");
        let mut list = Downloads { file: None, items: Vec::new() };
        list.add(d.clone());
        list.add(Download { path: "/tmp/dl/b.pdf".into(), ..d.clone() });
        assert_eq!(list.items[0].path, "/tmp/dl/b.pdf");
        assert!(list.contains("/tmp/dl/a\tb.pdf") && list.remove("/tmp/dl/a\tb.pdf") && !list.remove("/nope"));
        list.clear();
        assert!(list.items.is_empty());
    }

    #[test]
    fn page_messages() {
        assert!(trusted_origin("plume://downloads"));
        for bad in ["plume://history", "plume://downloadsx", "https://evil.example/plume://downloads", ""] {
            assert!(!trusted_origin(bad), "{bad}");
        }
        assert_eq!(parse("get"), Some(Command::Get));
        assert_eq!(parse("open:/tmp/a:b.pdf"), Some(Command::Open("/tmp/a:b.pdf".into())));
        assert_eq!(parse("reveal:/tmp/a.pdf"), Some(Command::Reveal("/tmp/a.pdf".into())));
        assert_eq!(parse("remove:"), None);
        assert_eq!(parse("clear-all"), Some(Command::ClearAll));
        assert_eq!(parse("run:/bin/sh"), None);
        assert_eq!(state_js(&[], false), "load({items:[],private:false})");
    }
}
