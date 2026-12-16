//! Mises à jour : recherche, téléchargement et vérification (l'installation est dans install.rs).
//!
//! Chaque release porte un manifeste `plume-update.txt` (version, fichier de chaque plateforme,
//! notes de version), et chaque fichier sa signature minisign (`<fichier>.minisig`, ed25519,
//! scripts/sign-update.mjs). Plume :
//! - ne télécharge qu'en HTTPS, depuis github.com et ses serveurs de fichiers ;
//! - vérifie la signature du manifeste et du fichier avec la clé publique intégrée
//!   (assets/update-key.pub), et le commentaire de confiance signé « plume <version> <fichier> » :
//!   une signature ne resservira ni pour un autre fichier, ni pour une autre version ;
//! - refuse toute version inférieure ou égale à la sienne.
//!
//! Comme Pulse : dernière release GitHub (`releases/latest`), version x.y.z, fichier écrit sous
//! un nom provisoire puis renommé une fois vérifié (supprimé sinon).

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use crate::http;

/// Clé publique des mises à jour (dernière ligne du fichier minisign).
const PUBLIC_KEY_FILE: &str = include_str!("../assets/update-key.pub");

/// Fichiers de la dernière release publiée (GitHub redirige vers ses serveurs de fichiers).
const LATEST: &str = "https://github.com/latifcodess/plume/releases/latest/download/";

/// Hôtes autorisés, redirections comprises (HTTPS seulement).
const HOSTS: &[&str] = &["github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com"];

/// Nom du manifeste dans chaque release.
pub const MANIFEST: &str = "plume-update.txt";

/// Taille maximale acceptée : manifeste, signature, fichier de mise à jour.
const MAX_TEXT: usize = 256 * 1024;
const MAX_FILE: usize = 300 * 1024 * 1024;

/// Délais : recherche, téléchargement.
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);

/// Ce qu'annonce le manifeste d'une release.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub version: String,
    /// Fichier de cette plateforme (None : pas de mise à jour pour elle).
    pub file: Option<String>,
    /// Notes de version (Markdown du CHANGELOG), en texte brut.
    pub notes: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Failure {
    Offline,
    NoRelease,
    /// Adresse refusée : pas en HTTPS, ou hors de GitHub.
    Forbidden,
    /// Manifeste illisible, fichier manquant pour cette plateforme.
    Invalid,
    /// Signature absente, invalide, ou pour un autre fichier ou une autre version.
    BadSignature,
    WriteFailed,
    Unsupported,
}

impl Failure {
    pub fn message(self) -> &'static str {
        match self {
            Failure::Offline => "Pas de connexion à GitHub.",
            Failure::NoRelease => "Aucune version publiée.",
            Failure::Forbidden => "Adresse de mise à jour refusée (HTTPS et GitHub seulement).",
            Failure::Invalid => "La version publiée est incomplète.",
            Failure::BadSignature => "Signature invalide : la mise à jour a été refusée et supprimée.",
            Failure::WriteFailed => "Impossible d'enregistrer la mise à jour.",
            Failure::Unsupported => "Mises à jour intégrées indisponibles sur ce système.",
        }
    }
}

/// « 1.2.3 » → [1, 2, 3]. Chiffres et points seulement (la version sert dans des noms de
/// fichier), deux ou trois nombres.
pub fn parse_version(text: &str) -> Option<[u64; 3]> {
    let parts: Vec<&str> = text.split('.').collect();
    if !(2..=3).contains(&parts.len()) || parts.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) || p.len() > 9) {
        return None;
    }
    let n: Vec<u64> = parts.iter().map(|p| p.parse().unwrap_or(0)).collect();
    Some([n[0], n[1], *n.get(2).unwrap_or(&0)])
}

/// La version candidate est-elle strictement plus récente ? None si l'une est illisible.
pub fn is_newer(candidate: &str, current: &str) -> Option<bool> {
    Some(parse_version(candidate)? > parse_version(current)?)
}

/// Clé « macos » ou « windows » du manifeste pour cette plateforme.
pub fn platform() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        Some("macos")
    } else if cfg!(target_os = "windows") {
        Some("windows")
    } else {
        None
    }
}

/// Nom de fichier sûr : lettres, chiffres, « . », « - », « _ », sans « .. ».
fn safe_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 128 && !name.contains("..") && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// Lit le manifeste : en-tête « plume-update 1 », « version x.y.z », une ligne par plateforme,
/// une ligne vide, puis les notes.
pub fn parse_manifest(text: &str, platform: Option<&str>) -> Option<Manifest> {
    let (head, notes) = text.split_once("\n\n").unwrap_or((text, ""));
    let mut lines = head.lines();
    if lines.next()?.trim() != "plume-update 1" {
        return None;
    }
    let (mut version, mut file) = (None, None);
    for line in lines {
        let (key, value) = line.trim().split_once(' ')?;
        match key {
            "version" => version = Some(value.trim().to_owned()),
            _ if Some(key) == platform => file = Some(value.trim().to_owned()),
            _ => {}
        }
    }
    let version = version.filter(|v| parse_version(v).is_some())?;
    if file.as_deref().is_some_and(|f| !safe_name(f)) {
        return None;
    }
    Some(Manifest { version, file, notes: notes.trim().to_owned() })
}

/// Vérifie la signature minisign de `data` avec la clé `key` (base64), et son commentaire de
/// confiance : « plume <version> <nom> ».
pub fn verify_with(key: &str, data: &[u8], signature: &str, version: &str, name: &str) -> Result<(), Failure> {
    let key = minisign_verify::PublicKey::from_base64(key).map_err(|_| Failure::BadSignature)?;
    let sig = minisign_verify::Signature::decode(signature).map_err(|_| Failure::BadSignature)?;
    // false : signatures « ED » (empreinte BLAKE2b-512) seulement, pas l'ancien format.
    key.verify(data, &sig, false).map_err(|_| Failure::BadSignature)?;
    (sig.trusted_comment() == format!("plume {version} {name}")).then_some(()).ok_or(Failure::BadSignature)
}

fn verify(data: &[u8], signature: &str, version: &str, name: &str) -> Result<(), Failure> {
    let key = PUBLIC_KEY_FILE.trim().lines().last().unwrap_or("");
    verify_with(key, data, signature, version, name)
}

/// Version annoncée par le commentaire de confiance du manifeste (« plume x.y.z plume-update.txt »).
fn signed_version(signature: &str) -> Option<String> {
    let line = signature.lines().find_map(|l| l.strip_prefix("trusted comment: "))?;
    let rest = line.strip_prefix("plume ")?.strip_suffix(&format!(" {MANIFEST}"))?;
    parse_version(rest).map(|_| rest.to_owned())
}

/// Adresse autorisée : HTTPS vers GitHub. Builds de debug seulement (PLUME_UPDATE_URL) : un
/// serveur local en HTTP sur 127.0.0.1 ou localhost.
pub fn allowed(url: &str) -> bool {
    let host_of = |rest: &str| rest.split(['/', '?', '#']).next().unwrap_or("").to_ascii_lowercase();
    if let Some(rest) = url.strip_prefix("https://") {
        let host = host_of(rest);
        return HOSTS.contains(&host.as_str()) || (test_base().is_some() && local(&host));
    }
    url.strip_prefix("http://").is_some_and(|rest| test_base().is_some() && local(&host_of(rest)))
}

fn local(host: &str) -> bool {
    let name = host.rsplit_once(':').map_or(host, |(h, port)| if port.bytes().all(|b| b.is_ascii_digit()) { h } else { host });
    name == "127.0.0.1" || name == "localhost"
}

/// Variable d'environnement d'essai : lue par les builds de debug seulement. Un binaire release
/// (celui qui est distribué) ne contient pas ce code et ignore ces variables.
#[cfg(debug_assertions)]
fn test_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

#[cfg(not(debug_assertions))]
fn test_var(_: &str) -> Option<String> {
    None
}

/// Serveur de test : PLUME_UPDATE_URL, accepté seulement s'il est local (jamais un autre site).
fn test_base() -> Option<String> {
    let url = test_var("PLUME_UPDATE_URL")?;
    let rest = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://"))?;
    local(rest.split('/').next().unwrap_or("")).then(|| if url.ends_with('/') { url } else { format!("{url}/") })
}

fn base() -> String {
    test_base().unwrap_or_else(|| LATEST.to_owned())
}

/// GET vérifié : adresse de départ et d'arrivée (après redirections) autorisées.
fn fetch(url: &str, max: usize, timeout: Duration) -> Result<Vec<u8>, Failure> {
    if !allowed(url) {
        return Err(Failure::Forbidden);
    }
    let reply = http::get(url, max, timeout).map_err(|e| match e {
        http::Error::NotFound => Failure::NoRelease,
        http::Error::TooLarge | http::Error::Status(_) => Failure::Invalid,
        http::Error::Unsupported => Failure::Unsupported,
        http::Error::Network => Failure::Offline,
    })?;
    if !allowed(&reply.url) {
        return Err(Failure::Forbidden);
    }
    Ok(reply.body)
}

fn fetch_text(url: &str) -> Result<String, Failure> {
    String::from_utf8(fetch(url, MAX_TEXT, CHECK_TIMEOUT)?).map_err(|_| Failure::Invalid)
}

/// Version actuelle : celle du binaire, ou PLUME_PRETEND_VERSION en debug (ne fait que
/// rendre Plume plus ancien à ses propres yeux : la mise à jour reste vérifiée).
pub fn current_version() -> String {
    test_var("PLUME_PRETEND_VERSION").filter(|v| parse_version(v).is_some()).unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned())
}

/// Recherche : Some(manifeste) si une version plus récente est publiée pour cette plateforme.
pub fn check(current: &str) -> Result<Option<Manifest>, Failure> {
    let platform = platform().ok_or(Failure::Unsupported)?;
    let base = base();
    let text = fetch_text(&format!("{base}{MANIFEST}"))?;
    let signature = fetch_text(&format!("{base}{MANIFEST}.minisig")).map_err(|e| if e == Failure::NoRelease { Failure::BadSignature } else { e })?;
    let version = signed_version(&signature).ok_or(Failure::BadSignature)?;
    verify(text.as_bytes(), &signature, &version, MANIFEST)?;
    let manifest = parse_manifest(&text, Some(platform)).ok_or(Failure::Invalid)?;
    if manifest.version != version {
        return Err(Failure::BadSignature);
    }
    if is_newer(&manifest.version, current) != Some(true) {
        return Ok(None);
    }
    if manifest.file.is_none() {
        return Err(Failure::Invalid);
    }
    Ok(Some(manifest))
}

/// Dossier des téléchargements de mise à jour (cache de Plume).
pub fn download_dir() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("plume").join("updates")
}

/// Télécharge le fichier de la mise à jour et sa signature, vérifie, puis l'écrit dans `dir`.
/// En cas d'échec, rien ne reste dans `dir`.
pub fn download(manifest: &Manifest, dir: &Path) -> Result<PathBuf, Failure> {
    let name = manifest.file.as_deref().filter(|n| safe_name(n)).ok_or(Failure::Invalid)?;
    let base = base();
    let signature = fetch_text(&format!("{base}{name}.minisig")).map_err(|e| if e == Failure::NoRelease { Failure::BadSignature } else { e })?;
    let data = fetch(&format!("{base}{name}"), MAX_FILE, DOWNLOAD_TIMEOUT).map_err(|e| if e == Failure::NoRelease { Failure::Invalid } else { e })?;
    verify(&data, &signature, &manifest.version, name)?;
    std::fs::create_dir_all(dir).map_err(|_| Failure::WriteFailed)?;
    let path = dir.join(name);
    let partial = dir.join(format!(".{name}.part"));
    let written = std::fs::write(&partial, &data).and_then(|_| std::fs::rename(&partial, &path));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
        return Err(Failure::WriteFailed);
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Clé jetable (sa clé privée n'a jamais été gardée) et fichiers signés par le même procédé
    // que scripts/sign-update.mjs.
    const TEST_KEY: &str = "RWRVP/vJfdepjabLrGyXyyxSxYWFqsil97raLwZROI0sywxMWUXHZyi/";
    const MANIFEST_TEXT: &str = "plume-update 1\nversion 0.2.0\nmacos Plume-0.2.0-macos.dmg\nwindows Plume-0.2.0-windows-x64.zip\n\n### Ajouté\n- Mises à jour intégrées\n";
    const MANIFEST_SIG: &str = "untrusted comment: test\nRURVP/vJfdepjQ0uOOJzd9neY5UmzsUvVFQkeDzAZhWL4JW6RQc8uWzcL4oOH7SQWyVHYDoMv6JB/HD4w48ik7d9feIFypdOCAY=\ntrusted comment: plume 0.2.0 plume-update.txt\nM3blvoDzXYbivqGz5dRrKpFQg6L5Ky5YemkGPPil/tM3d69uB1iSz/8VGlPizQrkooV9463CSxKmR81WZID6CQ==\n";
    const DMG_SIG: &str = "untrusted comment: test\nRURVP/vJfdepjRvaEpFtu9kLHDVJu6bZgSjb8Y+NQOrEvwBjeSmfHtSlxKEzOqXHN9yCmv24Xb63jkHMNfF1nAyGPZstav1QXgE=\ntrusted comment: plume 0.2.0 Plume-0.2.0-macos.dmg\nQakHNu/fiq0gCddk+rxLGJiJZb24ngk+uvNio2QatTHvyGghvBUo1RUy8g/JyTrplbDtXB6FDnyyvu38LHZLAQ==\n";

    #[test]
    fn versions() {
        assert_eq!(parse_version("1.2.3"), Some([1, 2, 3]));
        assert_eq!(parse_version("1.2"), Some([1, 2, 0]));
        for bad in ["2", "1.2.3.4", "1.x", "", "+1.2.3", " 1.2.3", "1..3", "1.2.", "1.2.3/..", "1.-2.3", "1.2.3-beta"] {
            assert_eq!(parse_version(bad), None, "{bad}");
        }
        assert_eq!(is_newer("0.2.0", "0.1.0"), Some(true));
        assert_eq!(is_newer("0.10.0", "0.9.2"), Some(true)); // numérique, pas alphabétique
        assert_eq!(is_newer("0.1.0", "0.1"), Some(false)); // égale : refusée
        assert_eq!(is_newer("0.1.0", "0.2.0"), Some(false)); // plus ancienne : refusée
        assert_eq!(is_newer("1.0.0-beta", "0.1.0"), None);
    }

    #[test]
    fn manifests() {
        let m = parse_manifest(MANIFEST_TEXT, Some("macos")).unwrap();
        assert_eq!(m.version, "0.2.0");
        assert_eq!(m.file.as_deref(), Some("Plume-0.2.0-macos.dmg"));
        assert_eq!(m.notes, "### Ajouté\n- Mises à jour intégrées");
        assert_eq!(parse_manifest(MANIFEST_TEXT, Some("windows")).unwrap().file.as_deref(), Some("Plume-0.2.0-windows-x64.zip"));
        assert_eq!(parse_manifest(MANIFEST_TEXT, None).unwrap().file, None);
        for bad in [
            "version 0.2.0\nmacos a.dmg",
            "plume-update 2\nversion 0.2.0",
            "plume-update 1\nversion 0.2",
            "plume-update 1\nversion latest\nmacos a.dmg",
            "plume-update 1\nversion 0.2.0\nmacos ../../evil.dmg",
            "plume-update 1\nversion 0.2.0\nmacos a/b.dmg",
        ] {
            assert!(parse_manifest(bad, Some("macos")).is_none_or(|m| m.version != "0.2.0" || m.file.is_none()), "{bad}");
        }
        assert!(parse_manifest("plume-update 1\nversion 0.2.0\nmacos ../../evil.dmg", Some("macos")).is_none());
    }

    #[test]
    fn signatures() {
        let ok = |data: &[u8], sig: &str, version: &str, name: &str| verify_with(TEST_KEY, data, sig, version, name);
        assert_eq!(ok(MANIFEST_TEXT.as_bytes(), MANIFEST_SIG, "0.2.0", MANIFEST), Ok(()));
        assert_eq!(signed_version(MANIFEST_SIG).as_deref(), Some("0.2.0"));
        assert_eq!(ok(b"contenu du dmg", DMG_SIG, "0.2.0", "Plume-0.2.0-macos.dmg"), Ok(()));
        // Contenu modifié, autre fichier, autre version, autre clé, signature abîmée : refusés.
        let bad = Err(Failure::BadSignature);
        assert_eq!(ok(b"contenu du dmG", DMG_SIG, "0.2.0", "Plume-0.2.0-macos.dmg"), bad);
        assert_eq!(ok(b"contenu du dmg", DMG_SIG, "0.2.0", "Plume-0.2.0-windows-x64.zip"), bad);
        assert_eq!(ok(b"contenu du dmg", DMG_SIG, "0.3.0", "Plume-0.2.0-macos.dmg"), bad);
        assert_eq!(ok(b"contenu du dmg", MANIFEST_SIG, "0.2.0", "Plume-0.2.0-macos.dmg"), bad);
        assert_eq!(ok(b"contenu du dmg", &DMG_SIG.replace("plume 0.2.0", "plume 9.9.9"), "9.9.9", "Plume-0.2.0-macos.dmg"), bad);
        assert_eq!(ok(b"contenu du dmg", "pas une signature", "0.2.0", "Plume-0.2.0-macos.dmg"), bad);
        let key = PUBLIC_KEY_FILE.trim().lines().last().unwrap();
        assert_eq!(verify_with(key, b"contenu du dmg", DMG_SIG, "0.2.0", "Plume-0.2.0-macos.dmg"), bad);
    }

    #[test]
    fn addresses() {
        assert!(allowed("https://github.com/latifcodess/plume/releases/latest/download/plume-update.txt"));
        assert!(allowed("https://objects.githubusercontent.com/x"));
        assert!(allowed("https://release-assets.githubusercontent.com/x?y=1"));
        for bad in [
            "http://github.com/x",
            "https://github.com.evil.com/x",
            "https://evil.com/github.com",
            "https://user@evil.com/",
            "ftp://github.com/x",
            "file:///etc/passwd",
        ] {
            assert!(!allowed(bad), "{bad}");
        }
        // Sans PLUME_UPDATE_URL, un serveur local n'est pas accepté.
        if cfg!(not(debug_assertions)) || std::env::var("PLUME_UPDATE_URL").is_err() {
            assert!(!allowed("http://127.0.0.1:8765/plume-update.txt"));
        }
        assert!(local("127.0.0.1:8765") && local("localhost") && !local("127.0.0.1.evil.com"));
    }

    /// Binaire release : variables d'essai ignorées, même définies. À lancer avec
    /// `PLUME_PRETEND_VERSION=0.0.1 PLUME_UPDATE_URL=http://127.0.0.1:8765/ cargo test --release`.
    #[cfg(not(debug_assertions))]
    #[test]
    fn release_ignores_test_variables() {
        assert_eq!(test_base(), None);
        assert_eq!(base(), LATEST);
        assert_eq!(current_version(), env!("CARGO_PKG_VERSION"));
    }
}
