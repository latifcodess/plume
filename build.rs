//! Liste de blocage : empreinte (le cache WebKit n'est recompilé que si la liste change)
//! et compression DEFLATE dans OUT_DIR, pour ne pas embarquer 13 Mo de JSON brut.
use std::{env, fs, path::Path};

fn main() {
    let path = "src/adblock-rules.json";
    println!("cargo:rerun-if-changed={path}");
    let rules = fs::read(path).expect("src/adblock-rules.json (voir scripts/update-adblock.py)");
    // FNV-1a 64 bits : sans dépendance, largement suffisant pour détecter un changement.
    let hash = rules.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
    println!("cargo:rustc-env=PLUME_ADBLOCK_HASH={hash:016x}");

    // Le bloqueur n'existe que sur macOS : ailleurs, rien à embarquer.
    let compressed = match env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("macos") => miniz_oxide::deflate::compress_to_vec(&rules, 10),
        _ => Vec::new(),
    };
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("adblock-rules.json.deflate");
    fs::write(out, compressed).expect("écriture de la liste compressée");
}
