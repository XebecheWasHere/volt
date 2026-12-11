// Ajoute l'icône de Volt au .exe (ressource précompilée : .res pour MSVC, objet COFF pour GNU).
fn main() {
    let target = std::env::var("TARGET").unwrap_or_default();
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    if target.ends_with("windows-msvc") {
        println!("cargo:rustc-link-arg-bins={dir}/assets/volt.res");
    } else if target.ends_with("windows-gnu") {
        println!("cargo:rustc-link-arg-bins={dir}/assets/volt-res.o");
    }
    println!("cargo:rerun-if-changed=assets/volt.res");
    println!("cargo:rerun-if-changed=assets/volt-res.o");
}
