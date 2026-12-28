//! The languages: one file each in the folder `lang`, put into the program when it is built.
//! Nothing is read or prepared while the program runs; a text is looked up when it is needed.
include!(concat!(env!("OUT_DIR"), "/texts.rs"));

/// One of the languages in the folder `lang`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Lang(u8);

const fn same(a: &[u8], b: &[u8]) -> bool {
    let mut i = 0;
    while i < a.len() && i < b.len() && a[i] == b[i] {
        i += 1;
    }
    i == a.len() && i == b.len()
}

const fn number(code: &str) -> Lang {
    let mut i = 0;
    while !same(TEXTS[i].0.as_bytes(), code.as_bytes()) {
        i += 1;
    }
    Lang(i as u8)
}

#[allow(non_upper_case_globals)]
impl Lang {
    pub const En: Lang = number("en");
    pub const Zh: Lang = number("zh-CN");
}

impl std::fmt::Debug for Lang {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl Lang {
    /// Every language there is, English first.
    pub fn all() -> impl Iterator<Item = Lang> {
        (0..TEXTS.len()).map(|i| Lang(i as u8))
    }

    /// "en", "zh-CN": the name of its file.
    pub fn code(self) -> &'static str {
        TEXTS[self.0 as usize].0
    }

    /// What its speakers call it: "Deutsch".
    pub fn name(self) -> &'static str {
        text(self, "language")
    }

    /// The best language for a name as Windows writes it: "de-AT" gets "de", "zh-HK" gets "zh-TW". `None`: we do not have it.
    pub fn find(name: &str) -> Option<Lang> {
        let mut name = name.trim();
        loop {
            let fits = |l: &Lang| l.code().eq_ignore_ascii_case(name) || own(*l, "also_for").unwrap_or("").split(' ').any(|n| n.eq_ignore_ascii_case(name));
            if let Some(l) = Lang::all().find(fits) {
                return Some(l);
            }
            name = &name[..name.rfind('-')?];
        }
    }

    /// From the list of display languages in Windows, the preferred one first. English if we have none of them.
    pub fn for_windows<'a>(names: impl IntoIterator<Item = &'a str>) -> Lang {
        names.into_iter().find_map(Lang::find).unwrap_or(Lang::En)
    }

    /// For tests that know the words of two languages.
    #[cfg(test)]
    pub(crate) fn pick<T>(self, zh: T, en: T) -> T {
        match self {
            Lang::Zh => zh,
            Lang::En => en,
            _ => panic!("only for Chinese and English"),
        }
    }
}

/// The text of this language, without looking at English.
fn own(lang: Lang, key: &str) -> Option<&'static str> {
    let texts = TEXTS[lang.0 as usize].1;
    texts.binary_search_by(|t| t.0.cmp(key)).ok().map(|i| texts[i].1)
}

/// The text for a key; the English one if this language has none that can be used.
pub(crate) fn text(lang: Lang, key: &str) -> &'static str {
    #[cfg(test)]
    tests::ASKED.with(|a| a.borrow_mut().insert(key.to_string()));
    let found = own(lang, key).or_else(|| own(Lang::En, key));
    debug_assert!(found.is_some(), "en.txt has no {key}");
    found.unwrap_or("")
}

/// A whole sentence with its {places} filled in: it begins with a capital letter.
pub(crate) fn say(lang: Lang, key: &str, with: &[(&str, &str)]) -> String {
    fill(lang, text(lang, key), with, true)
}

/// The same for a piece that goes into the middle of a sentence.
pub(crate) fn part(lang: Lang, key: &str, with: &[(&str, &str)]) -> String {
    fill(lang, text(lang, key), with, false)
}

/// Does a sentence begin at this place? In some languages (German) one also begins after a colon.
pub(crate) fn begins_at(lang: Lang, key: &str, place: &str) -> bool {
    let before = text(lang, key).split_once(&format!("{{{place}}}")).map_or("-", |t| t.0).trim_end();
    before.is_empty() || before.ends_with(['.', '!', '?']) || before.ends_with(':') && text_is(lang, "capital_after_colon", "yes")
}

fn fill(lang: Lang, text: &str, with: &[(&str, &str)], start: bool) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    let mut rest = text;
    if start && !text.starts_with('{') {
        let first = text.chars().next().map_or(0, char::len_utf8);
        out += &text[..first].to_uppercase();
        rest = &text[first..];
    }
    while let Some((before, after)) = rest.split_once('{') {
        let (place, tail) = after.split_once('}').unwrap_or(("", after));
        out += before;
        let value = with.iter().find(|w| w.0 == place);
        debug_assert!(value.is_some(), "nothing for {{{place}}} in \"{text}\"");
        let value = value.map_or("", |w| w.1);
        // After a colon only if more follows: "waited for: the disk" is no sentence.
        let colon = || out.ends_with(": ") && !tail.is_empty() && text_is(lang, "capital_after_colon", "yes");
        match if out.is_empty() { start } else { out.ends_with([' ', '\n']) && out.trim_end().ends_with(['.', '!', '?']) || colon() } {
            true => out += &starting(lang, value),
            false => out += value,
        }
        rest = tail;
    }
    out += rest;
    if text_is(lang, "script_gap", "yes") {
        spaced(&out)
    } else {
        out
    }
}

/// "the disk" at the start of a sentence becomes "The disk". Names of programs keep their own spelling.
pub(crate) fn starting(lang: Lang, name: &str) -> String {
    let ours = |t: &str| t == name || t.split_once('{').is_some_and(|(before, _)| !before.is_empty() && name.starts_with(before));
    let first = name.chars().next().map_or(0, char::len_utf8);
    let texts = || TEXTS[lang.0 as usize].1.iter().chain(TEXTS[0].1).filter(|t| t.0.starts_with("name.") || t.0.starts_with("sample."));
    match name[..first].to_uppercase() {
        big if big != name[..first] && texts().any(|t| ours(t.1)) => big + &name[first..],
        _ => name.to_string(),
    }
}

/// The same as `say` for a text with a number {n}, given in tenths: languages differ in "1 freeze", "2 freezes", "5 freezes".
pub(crate) fn say_count(lang: Lang, key: &str, tenths: u64, with: &[(&str, &str)]) -> String {
    counted(lang, key, tenths, with, true)
}

/// The same as `part` for a text with a number.
pub(crate) fn count(lang: Lang, key: &str, tenths: u64, with: &[(&str, &str)]) -> String {
    counted(lang, key, tenths, with, false)
}

/// Which of the extra lines a number uses.
fn form_for(plural: &str, tenths: u64) -> &'static str {
    match (plural, tenths / 10, tenths % 10) {
        ("one", 1, 0) | ("zero-one", 0 | 1, _) => ".one",
        ("slavic", n, 0) => match (n % 10, n % 100) {
            (1, t) if t != 11 => ".one",
            (2..=4, t) if !(12..=14).contains(&t) => ".few",
            _ => ".many",
        },
        _ => "",
    }
}

fn counted(lang: Lang, key: &str, tenths: u64, with: &[(&str, &str)], start: bool) -> String {
    let form = form_for(text(lang, "plural"), tenths);
    let n = match tenths % 10 {
        0 => (tenths / 10).to_string(),
        d => format!("{}{}{d}", tenths / 10, text(lang, "decimal")),
    };
    let with: Vec<(&str, &str)> = with.iter().copied().chain([("n", n.as_str())]).collect();
    // A language that needs no form for this number has only the plain text.
    let special = format!("{key}{form}");
    match own(lang, &special) {
        Some(_) => fill(lang, text(lang, &special), &with, start),
        None => fill(lang, text(lang, key), &with, start),
    }
}

fn text_is(lang: Lang, key: &str, value: &str) -> bool {
    text(lang, key) == value
}

/// Puts a second sentence behind the first.
pub(crate) fn join(lang: Lang, first: &str, second: &str) -> String {
    let gap = if first.is_empty() || second.is_empty() || !text_is(lang, "sentence_gap", "yes") { "" } else { " " };
    format!("{first}{gap}{second}")
}

/// Puts a space between Chinese characters and Latin letters or digits, as printers do.
fn spaced(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    let mut last = ' ';
    for c in s.chars() {
        let han = |c: char| matches!(c as u32, 0x3400..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x3fffd);
        let latin = |c: char| c.is_alphanumeric() && !crate::names::is_wide(c);
        if (han(last) && latin(c)) || (latin(last) && han(c)) {
            out.push(' ');
        }
        out.push(c);
        last = c;
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::lang_file::{check, read, Texts, FORMS};
    use crate::{advice, hello, names, note_for, page, when, words, Act, Hiccup, Report, State, Unrecorded, Watch};
    use lagcam_core::model::{Culprit, Sure};
    use std::cell::RefCell;
    use std::collections::{BTreeSet, HashSet};

    thread_local!(/// Every key this test has asked for.
        pub static ASKED: RefCell<HashSet<String>> = RefCell::default());

    /// (code, content) of every language file as it is on the disk.
    fn files() -> Vec<(String, String)> {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/lang");
        let mut out: Vec<_> = std::fs::read_dir(folder)
            .unwrap()
            .map(|f| f.unwrap().path())
            .map(|p| (p.file_name().unwrap().to_str().unwrap().strip_suffix(".txt").expect("only language files belong into this folder").to_string(), std::fs::read_to_string(&p).unwrap()))
            .collect();
        out.sort();
        out
    }

    fn english() -> Texts {
        read(&files().into_iter().find(|f| f.0 == "en").unwrap().1).0
    }

    /// If this fails after you changed a translation: the message says which line and why.
    #[test]
    fn every_line_of_every_language_can_be_used() {
        let english = english();
        let mut wrong = vec![];
        for (code, content) in files() {
            let (mut texts, mut bad) = read(&content);
            bad.extend(check(&mut texts, &english));
            wrong.extend(bad.iter().map(|w| format!("lang/{code}.txt: {w}")));
            let missing: Vec<_> = english.keys().filter(|k| !texts.contains_key(*k) && !k.starts_with("name.") && !k.ends_with(".url") && !FORMS.iter().any(|f| k.ends_with(f))).collect();
            if !missing.is_empty() {
                println!("lang/{code}.txt: {} texts are still in English: {missing:?}", missing.len());
            }
            if missing.len() * 10 > english.len() {
                wrong.push(format!("lang/{code}.txt: more than a tenth is missing"));
            }
        }
        assert!(wrong.is_empty(), "\n{}\n", wrong.join("\n"));
    }

    #[test]
    fn a_broken_file_loses_only_its_broken_lines() {
        let english = english();
        let file = "\u{feff}# note\r\n\nday.today = heute\r\n no sign here\nday.today = nochmal\nnot.a.key = x\nheadline.now = {program} hängt\nbar.waited = wartete auf {programm}\nbar.froze = {\nbar.moved =\nplural = two\ntimes = {n} mal\ntimes.one = einmal\ntimes.few = manchmal\nweek.file.one = x\nlink.amd.url = https://amd.com.evil.example/x\nlink.intel_wifi.url = http://www.intel.com/x\nlink.nvidia.url = https://nvidia.custhelp.com/de\nstart.permission = a\\nb = c\n";
        let (mut texts, mut wrong) = read(file);
        wrong.extend(check(&mut texts, &english));
        assert_eq!(texts.keys().collect::<Vec<_>>(), ["day.today", "link.nvidia.url", "start.permission", "times"], "{wrong:?}");
        assert_eq!((texts["day.today"].as_str(), texts["start.permission"].as_str()), ("heute", "a\nb = c"));
        assert_eq!(wrong.len(), 13, "{wrong:#?}");
        // Whatever is in the file, reading it ends well.
        for junk in ["", "=", "= =", "{{{", "}{", "\0=\0", "a={b}{", "plural=slavic\ntimes.few={n}{n}"] {
            check(&mut read(junk).0, &english);
        }
        // Chinese has no name of its own for this program, so it shows the English one.
        assert!(own(Lang::Zh, "name.onedrive").is_none() && text(Lang::Zh, "name.onedrive") == "OneDrive");
    }

    /// Goes through everything the program can say. A key nobody asks for is a text nobody will ever see.
    #[test]
    fn every_text_is_used_and_every_used_text_is_there() {
        ASKED.with(|a| a.borrow_mut().clear());
        let lang = Lang::En;
        let now = 1_798_295_521;
        let mut every: Vec<Hiccup> = words::tests::all().into_iter().step_by(11).collect();
        every.iter_mut().step_by(20).for_each(|h| h.verdict.took = 9_000_000_000);
        every.extend(names::every_driver().iter().map(|d| words::tests::hiccup("", Culprit::Driver { module: d.to_string() }, words::tests::HOWS[6], Sure::Certain, &[])));
        every.extend(names::every().iter().map(|n| words::tests::hiccup("WeChat.exe", words::tests::program(n), words::tests::HOWS[0], Sure::Certain, &[])));
        for unrecorded in [Unrecorded::NoRoom, Unrecorded::Memory, Unrecorded::Disk, Unrecorded::Often, Unrecorded::WokeUp, Unrecorded::TooLate] {
            every.push(Hiccup { complete: false, unrecorded, ..words::tests::hiccup("WeChat.exe", Culprit::Unknown, words::tests::HOWS[9], Sure::Unsure, &[]) });
        }
        every.push(Hiccup { complete: false, unrecorded: Unrecorded::NoRoom, ..words::tests::hiccup("WeChat.exe", Culprit::Itself, words::tests::HOWS[7], Sure::Likely, &[]) });
        for h in &every {
            note_for(h, lang, &[Act::OpenSettings("")]);
            words::did(h.verdict.how, lang);
            page::render(&Report { history: std::slice::from_ref(h), now, lang });
            page::render(&Report { history: std::slice::from_ref(h), now: now + 700_000, lang });
        }
        let many = ["Alpha.exe", "Bravo.exe", "Charlie.exe", "Delta.exe", "Echo.exe", "Foxtrot.exe"];
        page::render(&Report { history: &[words::tests::hiccup("WeChat.exe", Culprit::Network, words::tests::HOWS[4], Sure::Certain, &many)], now, lang });
        let same = vec![every.last().unwrap().clone(); 8];
        for h in every.chunks(60).chain([&same[..]]) {
            for (step, since) in [(5000, 9), (5000, 1), (400, 0), (30_000, 30), (86_400, 30)] {
                let h: Vec<Hiccup> = h.iter().enumerate().map(|(i, h)| Hiccup { at: now - i as i64 * step, ..h.clone() }).collect();
                page::render_with(&Report { history: &h, now, lang }, &Watch { since: Some(now - since * 86_400), example: true, ..Watch::default() });
            }
        }
        for (days, state) in [(0, State::Watching), (1, State::Watching), (5, State::Watching), (5, State::Paused), (5, State::Broken)] {
            page::render_with(&Report { history: &[], now, lang }, &Watch { since: Some(now - days * 86_400), state, example: false });
        }
        for d in 0..400 {
            when::day_name(d, 0, lang);
            when::weekday_name(d, lang);
        }
        for ms in [0, 1000, 2000, 65_000, 120_000, 4_000_000] {
            (when::took(ms * 1_000_000, lang), when::took_short(ms * 1_000_000, lang));
        }
        for a in ["ms-settings:startupapps", "ms-settings:cortana-windowssearch", "ms-settings:windowsupdate", "ms-settings:storagesense", "ms-settings:"] {
            advice::act_label(&Act::OpenSettings(a), lang);
        }
        (advice::act_label(&Act::GoGentle, lang), advice::act_label(&Act::GentleScan, lang));
        (names::driver("", lang), names::driver("x.sys", lang), names::anyone("system", lang), names::anyone("memory", lang), names::anyone("network", lang));
        names::every_driver().iter().for_each(|d| drop(names::driver(d, lang)));
        (words::menu(lang), words::update(lang, "0.1.0", "0.2.0"), words::no_admin(lang), words::tip(every.first(), lang), hello(lang, 3), lang.name());

        let asked: BTreeSet<String> = ASKED.with(|a| a.borrow().iter().cloned().collect());
        // Not shown to anybody, or shown by the note itself, which only exists on Windows.
        let quiet = ["also_for", "note.keyboard"];
        let known: BTreeSet<String> = english().into_keys().filter(|k| !quiet.contains(&k.as_str())).collect();
        assert_eq!(known.difference(&asked).collect::<Vec<_>>(), Vec::<&String>::new(), "nobody asks for these");
        assert_eq!(asked.difference(&known).collect::<Vec<_>>(), Vec::<&String>::new(), "en.txt does not have these");
    }

    /// Where English says two different things about how sure we are, every language does.
    #[test]
    fn not_sure_stays_not_sure() {
        for lang in Lang::all() {
            for (a, b) in [
                ("verdict.sure", "verdict.likely"),
                ("verdict.sure_chain", "verdict.likely_chain"),
                ("verdict.computer.sure", "verdict.computer.likely"),
                ("verdict.computer.sure_chain", "verdict.computer.likely_chain"),
                ("inside.sure", "inside.likely"),
                ("nobody.sure", "nobody.likely"),
                ("sureness.sure", "sureness.likely"),
                ("sureness.sure", "sureness.unsure"),
                ("sureness.sure", "sureness.gaps"),
                ("sureness.sure", "sureness.inside"),
                ("sureness.likely", "sureness.unsure"),
                ("suspect.inside", "name.whole_computer"),
            ] {
                assert_ne!(text(lang, a), text(lang, b), "{lang:?} {a} {b}");
            }
            // The guess is longer than the fact, because it says that it is one.
            assert!(text(lang, "verdict.likely").len() > text(lang, "verdict.sure").len(), "{lang:?}");
            // Two sentences: nobody is named, and what we saw. The same for what we cannot tell.
            for key in ["unsure.clue", "unsure.no_clue", "inside.sure", "inside.likely", "nobody.sure", "nobody.likely"] {
                assert!(text(lang, key).matches(['.', '。']).count() >= 2, "{lang:?} {key}: a sentence is missing");
            }
        }
    }

    /// Room on buttons, in the menu and in the drawing of the page.
    #[test]
    fn short_texts_are_short() {
        let mut long = vec![];
        for lang in Lang::all() {
            for (key, _) in TEXTS[0].1 {
                let most = match key.split('.').next().unwrap() {
                    "name" | "suspect" => 40,
                    "menu" => 45,
                    "button" => 40,
                    "note" if *key != "note.keyboard" => 40,
                    "week" if !key.starts_with("week.hint") => 60,
                    // What fits below a bar and above it in a window 320 points wide; longer ones lose their middle.
                    "bar" if ["bar.stood_still", "bar.no_proof", "bar.no_turn", "bar.disk_line", "bar.each", "bar.more"].contains(key) => 31,
                    "did" => 31,
                    "sample" if ["sample.chat", "sample.keyboard", "sample.drive"].contains(key) => 18,
                    "bar" if *key == "bar.somebody" => 18,
                    "bar" if *key != "bar.help" => 48,
                    "clue" => 75,
                    "link" if !key.ends_with(".url") => 70,
                    "day" | "month" | "times" | "time" => 32,
                    "weekday" => 5,
                    "stopped" | "quiet" | "fact" | "next" => 330,
                    "sureness" => 75,
                    _ => 460,
                };
                let is = names::width(text(lang, key));
                if is > most {
                    long.push(format!("lang/{}.txt: {key} is {is} letters wide, {most} fit", lang.code()));
                }
            }
        }
        assert!(long.is_empty(), "\n{}\n", long.join("\n"));
    }

    #[test]
    fn the_language_follows_windows() {
        let find = |name| Lang::find(name).map(Lang::code);
        for (name, code) in [("en-US", "en"), ("EN-gb", "en"), ("en", "en"), ("zh-CN", "zh-CN"), ("zh-Hans-CN", "zh-CN"), ("zh-SG", "zh-CN"), ("zh", "zh-CN")] {
            assert_eq!(find(name), Some(code), "{name}");
        }
        for name in ["", "-", "x-", "tlh", "e", "zhx", "日本"] {
            assert_eq!(find(name), None, "{name}");
        }
        assert_eq!(Lang::for_windows(["tlh-DE", "zh-CN", "en-US"]), Lang::Zh);
        assert_eq!(Lang::for_windows(["tlh-DE"]), Lang::En);
        assert_eq!(Lang::for_windows([]), Lang::En);
        for lang in Lang::all() {
            assert_eq!(Lang::find(lang.code()), Some(lang));
            assert!(!lang.name().is_empty() && lang.name() != "English" || lang == Lang::En);
            // No two languages want the same Windows.
            for name in own(lang, "also_for").unwrap_or("").split_whitespace() {
                assert_eq!(Lang::find(name), Some(lang), "{name}");
            }
        }
    }

    #[test]
    fn sentences_begin_with_a_capital_letter_and_names_keep_theirs() {
        assert_eq!(starting(Lang::En, "the disk"), "The disk");
        assert_eq!(starting(Lang::En, "the driver foo.sys"), "The driver foo.sys");
        for name in ["python3", "myTool", "the", "", "disk", "微信"] {
            assert_eq!(starting(Lang::En, name), name);
        }
        let fill = |t, start| fill(Lang::En, t, &[("a", "the disk"), ("b", "python3")], start);
        assert_eq!(fill("{a} and {a}. {a}, {b}. {b}", true), "The disk and the disk. The disk, python3. python3");
        assert_eq!(fill("{a}: {a}", false), "the disk: the disk");
        assert_eq!(fill("so {b}", true), "So python3");
        // German: a sentence after a colon begins with a capital letter, a single name does not.
        let de = |key: &str, with: &[(&str, &str)]| Lang::find("de").map(|l| say(l, key, with));
        assert_eq!(de("headline.later", &[("day", "Heute"), ("clock", "9:01"), ("program", "der Datei-Explorer"), ("time", "2 Sekunden")]).unwrap(), "Heute, 9:01 Uhr: Der Datei-Explorer war 2 Sekunden lang eingefroren");
        assert_eq!(de("bar.waited", &[("program", "der Datei-Explorer")]).unwrap(), "Wartete auf: der Datei-Explorer");
    }

    #[test]
    fn numbers_choose_the_right_text() {
        let texts = |form: &str, n: u64, tenths: u64| -> &'static str {
            // The rule on its own, as `counted` uses it.
            form_for(form, n * 10 + tenths)
        };
        assert_eq!([0, 1, 2, 5].map(|n| texts("one", n, 0)), ["", ".one", "", ""]);
        assert_eq!((texts("one", 1, 2), texts("zero-one", 1, 2), texts("zero-one", 2, 0)), ("", ".one", ""));
        assert_eq!([0, 1, 2, 5, 11, 12, 14, 21, 22, 111, 121].map(|n| texts("slavic", n, 0)), [".many", ".one", ".few", ".many", ".many", ".many", ".many", ".one", ".few", ".many", ".one"]);
        assert_eq!((texts("slavic", 1, 5), texts("none", 1, 0)), ("", ""));
        assert_eq!((count(Lang::En, "times", 10, &[]), count(Lang::En, "times", 20, &[]), count(Lang::Zh, "times", 10, &[])), ("once".into(), "2 times".into(), "1 次".into()));
    }
}
