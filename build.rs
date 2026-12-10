//! Empreinte de la liste de règles embarquée : le bloqueur ne recompile son cache
//! WebKit que si src/adblock-rules.json change.
fn main() {
    let path = "src/adblock-rules.json";
    println!("cargo:rerun-if-changed={path}");
    let rules = std::fs::read(path).expect("src/adblock-rules.json (voir scripts/update-adblock.py)");
    // FNV-1a 64 bits : sans dépendance, largement suffisant pour détecter un changement.
    let hash = rules.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
    println!("cargo:rustc-env=PLUME_ADBLOCK_HASH={hash:016x}");
}
