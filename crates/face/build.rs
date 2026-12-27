//! Puts every file of the folder `lang` into the program, so that a new language needs a new file and nothing else.
//! Lines that cannot be used are left out here (the English text is shown instead) and reported by the tests.
#[path = "src/lang_file.rs"]
mod lang_file;

use std::{env, fmt::Write, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/lang_file.rs");
    println!("cargo:rerun-if-changed=lang");
    let folder = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("lang");
    let read = |code: &str| lang_file::read(&fs::read_to_string(folder.join(format!("{code}.txt"))).unwrap());
    let mut codes: Vec<String> = fs::read_dir(&folder)
        .unwrap()
        .filter_map(|f| f.ok()?.file_name().to_str()?.strip_suffix(".txt").map(String::from))
        .filter(|c| c != "en")
        .collect();
    codes.sort();
    codes.insert(0, "en".into());
    let english = read("en").0;
    let mut out = String::from("/// (code of the language, its texts sorted by key). English comes first.\npub(crate) static TEXTS: &[(&str, &[(&str, &str)])] = &[\n");
    for code in &codes {
        let (mut texts, mut wrong) = read(code);
        wrong.extend(lang_file::check(&mut texts, &english));
        for w in wrong {
            println!("cargo:warning=lang/{code}.txt: {w}");
        }
        let _ = writeln!(out, "({code:?}, &[");
        for (key, text) in texts {
            let _ = writeln!(out, "({key:?}, {text:?}),");
        }
        out += "]),\n";
    }
    out += "];\n";
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("texts.rs"), out).unwrap();
}
