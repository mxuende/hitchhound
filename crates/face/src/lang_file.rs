//! Reads a language file. Used by `build.rs`, which puts the texts into the program, and by the tests.
use std::collections::{BTreeMap, BTreeSet};

pub type Texts = BTreeMap<String, String>;

/// How a language counts: which numbers use the text with ".one", ".few" or ".many". All others use the plain key.
pub const PLURALS: [&str; 4] = ["none", "one", "zero-one", "slavic"];
pub const FORMS: [&str; 3] = [".one", ".few", ".many"];

/// All `key = text` lines of a file, and what is wrong with the lines that cannot be used.
pub fn read(file: &str) -> (Texts, Vec<String>) {
    let (mut texts, mut wrong) = (Texts::new(), vec![]);
    for (i, line) in file.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line.split_once('=').map(|(k, t)| (k.trim(), t.trim().replace("\\n", "\n"))) {
            None => wrong.push(format!("line {}: no '=' in \"{line}\"", i + 1)),
            Some((key, _)) if texts.contains_key(key) => wrong.push(format!("line {}: {key} is there twice", i + 1)),
            Some((key, text)) => {
                texts.insert(key.into(), text);
            }
        }
    }
    (texts, wrong)
}

/// The {places} in a text, each once. `None`: a brace without its partner.
pub fn places(text: &str) -> Option<BTreeSet<&str>> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(i) = rest.find(['{', '}']) {
        let (place, after) = rest[i..].strip_prefix('{')?.split_once('}')?;
        if place.is_empty() || place.contains('{') {
            return None;
        }
        out.insert(place);
        rest = after;
    }
    Some(out)
}

/// Takes out every text the program cannot use, so that the English one is shown instead, and says why.
pub fn check(texts: &mut Texts, english: &Texts) -> Vec<String> {
    let plural = texts.get("plural").or(english.get("plural")).cloned().unwrap_or_default();
    let mut wrong = vec![];
    texts.retain(|key, text| {
        let fault = fault(key, text, english, &plural);
        wrong.extend(fault.iter().map(|f| format!("{key}: {f}")));
        fault.is_none()
    });
    wrong
}

fn site(url: &str) -> Option<&str> {
    let plain = url.bytes().all(|b| b.is_ascii_graphic() && !b"\\\"'<>@".contains(&b));
    url.strip_prefix("https://")?.split_once('/').map(|(site, _)| site).filter(|_| plain)
}

fn fault(key: &str, text: &str, english: &Texts, plural: &str) -> Option<String> {
    let list = |p: &BTreeSet<&str>| p.iter().map(|p| format!("{{{p}}}")).collect::<Vec<_>>().join(" ");
    // "times.one" belongs to "times", which has a number in it.
    let base = FORMS.iter().find_map(|f| key.strip_suffix(f)).and_then(|b| english.get(b)).filter(|t| t.contains("{n}"));
    let Some(original) = base.or(english.get(key)) else { return Some("en.txt has no such key".into()) };
    if text.is_empty() {
        return Some("the text is empty".into());
    }
    if key == "plural" && !PLURALS.contains(&text) {
        return Some(format!("\"{text}\" is none of {}", PLURALS.join(", ")));
    }
    // A link in a translation may lead to the same maker's page in another language, and nowhere else.
    if key.ends_with(".url") && (site(text).is_none() || site(text) != site(original)) {
        return Some(format!("{text} is not on the site of {original}"));
    }
    let (Some(want), Some(have)) = (places(original), places(text)) else { return Some("a { or } without its partner".into()) };
    if want == have {
        return None;
    }
    // "once" needs no number, if this text is for the number 1 and no other.
    let mut without = want.clone();
    without.remove("n");
    if base.is_some() && key.ends_with(".one") && plural == "one" && have == without {
        return None;
    }
    Some(format!("has the places {} where English has {}", list(&have), list(&want)))
}
