// Ajoute l'icône et les infos de version de Volt au .exe (fichier ressource précompilé).
fn main() {
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.ends_with("windows-gnu") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        println!("cargo:rustc-link-arg-bins={dir}/assets/volt-res.o");
    }
    println!("cargo:rerun-if-changed=assets/volt-res.o");
}
