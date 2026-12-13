//! Listes de blocage (src/adblock/*.json) : compression DEFLATE dans OUT_DIR et empreinte
//! par liste, pour que le cache WebKit ne soit recompilé que pour une liste qui change.
//! Génère OUT_DIR/adblock_lists.rs : `LISTS: &[(identifiant, données compressées)]`.
//! Windows (MSVC) : écrit aussi OUT_DIR/plume.res, l'icône de plume.exe (voir `icon_res`).
use std::{env, fs, path::Path};

fn main() {
    let dir = Path::new("src/adblock");
    println!("cargo:rerun-if-changed={}", dir.display());
    let out = env::var("OUT_DIR").unwrap();
    let mac = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos");

    let mut files: Vec<_> = fs::read_dir(dir)
        .expect("src/adblock (voir scripts/update-adblock.py)")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();

    let mut code = String::from("pub const LISTS: &[(&str, &[u8])] = &[\n");
    // Le bloqueur n'existe que sur macOS : ailleurs, rien à embarquer.
    for path in files.iter().filter(|_| mac) {
        println!("cargo:rerun-if-changed={}", path.display());
        let name = path.file_stem().unwrap().to_string_lossy();
        let rules = fs::read(path).unwrap();
        // FNV-1a 64 bits : sans dépendance, largement suffisant pour détecter un changement.
        let hash = rules.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
        let file = format!("{name}.json.deflate");
        fs::write(Path::new(&out).join(&file), miniz_oxide::deflate::compress_to_vec(&rules, 10)).unwrap();
        code += &format!("    (\"{name}-{hash:016x}\", include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{file}\"))),\n");
    }
    code += "];\n";
    fs::write(Path::new(&out).join("adblock_lists.rs"), code).unwrap();

    // Icône de plume.exe : un fichier de ressources compilé (.res), que link.exe accepte tel quel.
    // Écrit ici à partir de plume.ico, sans rc.exe ni dépendance de build.
    let windows_msvc = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if windows_msvc {
        let ico = Path::new("assets/icon/out/plume.ico");
        println!("cargo:rerun-if-changed={}", ico.display());
        let res = Path::new(&out).join("plume.res");
        fs::write(&res, icon_res(&fs::read(ico).expect("assets/icon/out/plume.ico (voir scripts/make-icons)"))).unwrap();
        println!("cargo:rustc-link-arg-bins={}", res.display());
    }
}

/// Fichier .res (format des ressources Win32 compilées) contenant les images de `ico` en
/// RT_ICON (identifiants 1 à n) et le groupe RT_GROUP_ICON 1, la première icône de l'exécutable,
/// celle qu'affichent l'Explorateur et la barre des tâches.
fn icon_res(ico: &[u8]) -> Vec<u8> {
    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    let u16_at = |i: usize| u16::from_le_bytes([ico[i], ico[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes([ico[i], ico[i + 1], ico[i + 2], ico[i + 3]]);
    assert!(ico.len() >= 6 && u16_at(0) == 0 && u16_at(2) == 1, "plume.ico : en-tête ICO invalide");
    let count = u16_at(4) as usize;

    // En-tête d'une ressource (type et nom ordinaux, langue neutre) puis ses données, alignées sur 4.
    fn resource(out: &mut Vec<u8>, kind: u16, name: u16, flags: u16, data: &[u8]) {
        for v in [data.len() as u32, 32] {
            out.extend(v.to_le_bytes());
        }
        for v in [0xffff, kind, 0xffff, name] {
            out.extend(u16::to_le_bytes(v));
        }
        out.extend(0u32.to_le_bytes()); // DataVersion
        out.extend(flags.to_le_bytes()); // MemoryFlags
        out.extend(0u16.to_le_bytes()); // LanguageId : neutre
        out.extend([0u8; 8]); // Version, Characteristics
        out.extend(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }

    let mut res = Vec::new();
    resource(&mut res, 0, 0, 0, &[]); // entrée vide qui ouvre tout fichier .res 32 bits
    let mut group = Vec::new();
    for v in [0u16, 1, count as u16] {
        group.extend(v.to_le_bytes());
    }
    for n in 0..count {
        let e = 6 + 16 * n;
        assert!(ico.len() >= e + 16, "plume.ico : entrée {n} tronquée");
        let (size, offset) = (u32_at(e + 8) as usize, u32_at(e + 12) as usize);
        let image = ico.get(offset..offset + size).expect("plume.ico : image hors du fichier");
        let id = n as u16 + 1;
        resource(&mut res, RT_ICON, id, 0x1010, image); // MOVEABLE | DISCARDABLE
        group.extend(&ico[e..e + 8]); // largeur, hauteur, couleurs, réservé, plans, bits par pixel
        group.extend((size as u32).to_le_bytes());
        group.extend(id.to_le_bytes());
    }
    resource(&mut res, RT_GROUP_ICON, 1, 0x1030, &group); // MOVEABLE | PURE | DISCARDABLE
    res
}
