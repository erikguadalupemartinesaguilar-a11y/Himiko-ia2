// libgit2-sys en Windows necesita símbolos de Advapi32 (criptografía/registro) que no siempre se
// enlazan por sí solos. Se decide por el SO de DESTINO (no el del anfitrión): al compilar para Linux
// o Android desde Windows, o viceversa, no se añade nada que no corresponda.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rustc-link-lib=advapi32");
    }
}
