//! Listes de blocage (src/adblock/*.json) : compression DEFLATE dans OUT_DIR et empreinte
//! par liste, pour que le cache WebKit ne soit recompilé que pour une liste qui change.
//! Génère OUT_DIR/adblock_lists.rs : `LISTS: &[(identifiant, données compressées)]`.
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
}
