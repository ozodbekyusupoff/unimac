//! Embeds the loader and the rule base, and asks Windows for administrator rights.
use std::{env, fs, path::Path};

fn main() {
    let root = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("..");
    let out = env::var("OUT_DIR").unwrap();

    let loader = root.join("target/x86_64-unknown-uefi/release/unimac-boot.efi");
    println!("cargo:rerun-if-changed={}", loader.display());
    // Empty when `cargo boot` was not run first; creating a drive then fails with a clear message.
    fs::write(Path::new(&out).join("loader.efi"), fs::read(&loader).unwrap_or_default()).unwrap();

    let rules = root.join("rules");
    println!("cargo:rerun-if-changed={}", rules.display());
    let mut files: Vec<_> = fs::read_dir(&rules).unwrap().map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml")).collect();
    files.sort();
    let list: String = files.iter().map(|p| {
        let name = p.file_name().unwrap().to_str().unwrap();
        format!("({name:?}, include_str!({:?})),", p.canonicalize().unwrap())
    }).collect();
    fs::write(Path::new(&out).join("rules.rs"), format!("&[{list}]")).unwrap();

    if env::var("CARGO_CFG_TARGET_OS").unwrap() == "windows" && env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc" {
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:level='requireAdministrator' uiAccess='false'");
    }
}
