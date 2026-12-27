//! The engine's own random worlds live in a test file, which cannot be used from outside. This makes a copy that can.
use std::{env, fs, path::Path};

fn main() {
    let core = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../crates/core/tests");
    println!("cargo:rerun-if-changed={}", core.display());
    let text = fs::read_to_string(core.join("worlds.rs")).unwrap_or_default();
    let path = |m: &str| format!("#[allow(dead_code, unused)] #[path = {:?}] mod {m};", core.join(m).join("mod.rs").to_string_lossy());
    let text = text.lines().filter(|l| !l.starts_with("//!")).collect::<Vec<_>>().join("\n");
    let text = text.replace("mod common;", &path("common")).replace("mod sim;", &path("sim"));
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("worlds.rs"), text).unwrap();
}
