//! Embeds `windows.manifest` in the executables built for Windows with MSVC: the confirmation
//! window's controls need common controls 6. Other systems build nothing here.

fn main() {
    println!("cargo:rerun-if-changed=windows.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let folder = std::env::var("CARGO_MANIFEST_DIR").expect("Cargo names the package folder");
        let manifest = std::path::Path::new(&folder).join("windows.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest.display()
        );
    }
}
