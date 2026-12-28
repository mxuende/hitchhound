//! One headline and one explaining sentence for every verdict. Plain words, no accusation without proof.
use crate::lang::{begins_at, count, join, part, say, say_count, text};
use crate::{names, when, Hiccup, Lang, PRODUCT};
use lagcam_core::model::{Culprit, How, Sure};

/// How sure we may sound: a recording with gaps never sounds certain, and nobody is named when unsure.
pub fn sure(h: &Hiccup) -> Sure {
    match h.verdict {
        _ if h.verdict.culprit == Culprit::Unknown => Sure::Unsure,
        // an add-on of nobody is no answer
        _ if matches!(h.verdict.culprit, Culprit::AddOn { .. }) && h.victim.trim().is_empty() => Sure::Unsure,
        _ if !h.complete => h.verdict.sure.min(Sure::Likely),
        _ => h.verdict.sure,
    }
}

/// The frozen program; `None` when the whole computer stopped.
pub fn victim(h: &Hiccup, lang: Lang) -> Option<String> {
    (!h.victim.trim().is_empty()).then(|| names::program(&h.victim, lang))
}

/// The frozen program or "the whole computer".
pub fn frozen(h: &Hiccup, lang: Lang) -> String {
    victim(h, lang).unwrap_or_else(|| text(lang, "name.whole_computer").into())
}

/// It did it to itself, or another process of the same program did.
pub fn is_itself(h: &Hiccup) -> bool {
    match &h.verdict.culprit {
        Culprit::Itself => true,
        Culprit::Program { name, .. } => victim(h, Lang::En).is_some_and(|v| v == names::program(name, Lang::En)),
        _ => false,
    }
}

/// Who did it, for lists. `None` when we are not sure. "修图软件里面" when it came from inside the frozen program:
/// that can be the program or an add-on in it, and we cannot tell the two apart.
pub fn suspect(h: &Hiccup, lang: Lang) -> Option<String> {
    let name = blamed(h, lang)?;
    Some(match victim(h, lang) {
        Some(_) if is_itself(h) => part(lang, "suspect.inside", &[("program", &name)]),
        _ => name,
    })
}

fn blamed(h: &Hiccup, lang: Lang) -> Option<String> {
    if sure(h) == Sure::Unsure {
        return None;
    }
    Some(match &h.verdict.culprit {
        Culprit::Program { name, .. } => names::program(name, lang),
        Culprit::Itself => frozen(h, lang),
        Culprit::AddOn { module } => names::add_on(module, lang),
        Culprit::Driver { module } => names::driver(module, lang),
        Culprit::SlowDisk { .. } => text(lang, "suspect.disk").into(),
        Culprit::Memory { .. } => text(lang, "suspect.memory").into(),
        Culprit::Network => text(lang, "suspect.network").into(),
        Culprit::System => names::anyone("system", lang),
        Culprit::Unknown => return None,
    })
}

/// The suspect as the subject of `did_by`: "硬盘" + "反应慢了半拍".
pub fn actor(h: &Hiccup, lang: Lang) -> Option<String> {
    let name = blamed(h, lang)?;
    Some(match &h.verdict.culprit {
        Culprit::SlowDisk { .. } => names::anyone("disk", lang),
        Culprit::Memory { .. } => names::anyone("memory", lang),
        Culprit::Network => names::anyone("network", lang),
        _ => name,
    })
}

/// Is the suspect a program (not a disk, a driver or the network)?
pub fn suspect_is_program(h: &Hiccup) -> bool {
    sure(h) != Sure::Unsure && (matches!(h.verdict.culprit, Culprit::Program { .. }) || h.verdict.culprit == Culprit::Itself && !h.victim.trim().is_empty())
}

/// "刚才微信卡了 1.2 秒"
pub fn headline_now(h: &Hiccup, lang: Lang) -> String {
    say(lang, "headline.now", &[("program", &frozen(h, lang)), ("time", &when::took(h.verdict.took, lang))])
}

/// The same for a page that may be opened later: "昨天 14:32，微信卡了 1.2 秒".
pub fn headline_at(h: &Hiccup, now: i64, lang: Lang) -> String {
    if (0..600).contains(&now.saturating_sub(h.at)) {
        return headline_now(h, lang);
    }
    let day = when::day_said(when::day_of(h.at), when::day_of(now), lang);
    let (program, time) = (frozen(h, lang), when::took(h.verdict.took, lang));
    say(lang, "headline.later", &[("day", &day), ("clock", &when::clock(h.at)), ("program", &program), ("time", &time)])
}

/// The word the language files use for a way of holding others up.
fn way(how: How) -> &'static str {
    match how {
        How::TookProcessor => "processor",
        How::FloodedDisk => "disk",
        How::HeldLock => "in_use",
        How::KeptHelperBusy => "helper",
        How::SlowAnswer => "no_answer",
        How::AteMemory => "memory",
        How::DriverHeldCpu => "hardware",
        How::OwnWork => "busy",
        How::OwnWait => "waiting",
        How::Unknown => "unknown",
    }
}

/// The same for a part of a program: we see much less of what goes on inside.
fn way_inside(how: How) -> &'static str {
    match how {
        How::OwnWait => "waiting",
        How::OwnWork => "busy",
        _ => "stuck",
    }
}

/// What the culprit did, without saying to whom: "占着东西没放手".
pub fn did(how: How, lang: Lang) -> &'static str {
    text(lang, &format!("did.{}", way(how)))
}

/// The same for the culprits that are not somebody doing something.
pub fn did_by(h: &Hiccup, lang: Lang) -> &'static str {
    let how = h.verdict.how;
    match &h.verdict.culprit {
        Culprit::Itself if h.victim.trim().is_empty() => text(lang, "did.computer"),
        _ if is_itself(h) && how == How::KeptHelperBusy => text(lang, "did.inside.asked_too_much"),
        _ if is_itself(h) => text(lang, &format!("did.inside.{}", way_inside(how))),
        Culprit::AddOn { .. } => text(lang, &format!("did.add_on.{}", way_inside(how))),
        Culprit::SlowDisk { .. } => text(lang, "did.slow_disk"),
        Culprit::Memory { .. } => text(lang, "did.short_memory"),
        Culprit::Network => text(lang, "did.network"),
        _ => did(how, lang),
    }
}

/// "OneDrive" + "占着东西没放手", as a sentence of its own.
pub fn who_did(h: &Hiccup, lang: Lang) -> Option<String> {
    Some(say(lang, "who_did", &[("culprit", &actor(h, lang)?), ("did", did_by(h, lang))]))
}

/// Which story fits: what the culprit did to the one who had to wait.
fn story(culprit: &Culprit, how: How) -> String {
    match culprit {
        Culprit::AddOn { .. } => format!("add_on_{}", way_inside(how)),
        Culprit::SlowDisk { .. } => "slow_disk".into(),
        Culprit::Memory { .. } => "short_memory".into(),
        Culprit::Network => "network".into(),
        _ => way(how).into(),
    }
}

/// The ones between the frozen program and the culprit, as the engine spells them.
pub fn between(h: &Hiccup) -> Vec<&str> {
    let chain = &h.verdict.chain;
    let who = |s: &str| names::anyone(s, Lang::En);
    let mut out: Vec<&str> = Vec::new();
    for l in chain.iter().take(chain.len().saturating_sub(1)) {
        let n = who(&l.on);
        let last = out.last().map_or_else(|| who(&h.victim), |p| who(p));
        if n != last && Some(&n) != actor(h, Lang::En).as_ref() {
            out.push(&l.on);
        }
    }
    out
}

/// What was going on, without saying who did it. `None`: no useful clue.
pub fn seen(how: How, lang: Lang) -> Option<&'static str> {
    let key = match how {
        How::KeptHelperBusy => "no_answer",
        How::OwnWait => "stood_still",
        How::Unknown => return None,
        _ => way(how),
    };
    Some(text(lang, &format!("clue.{key}")))
}

/// The question that stayed open, to go with `seen`.
pub fn missing(how: How, lang: Lang) -> &'static str {
    let key = match how {
        How::KeptHelperBusy => "no_answer",
        How::OwnWait => "stood_still",
        _ => way(how),
    };
    text(lang, &format!("open.{key}"))
}

/// The sentence below the headline.
pub fn explain(h: &Hiccup, lang: Lang) -> String {
    let v = &h.verdict;
    let me = victim(h, lang);
    let level = match sure(h) {
        Sure::Unsure => {
            return match seen(v.how, lang) {
                _ if h.unrecorded.key().is_some() => text(lang, &format!("unsure.{}", h.unrecorded.key().unwrap_or_default())).into(),
                Some(clue) => say(lang, "unsure.clue", &[("clue", clue)]),
                None => text(lang, "unsure.no_clue").into(),
            }
        }
        Sure::Likely => "likely",
        Sure::Certain => "sure",
    };
    if is_itself(h) {
        return itself(v.how, me.as_deref(), level, lang);
    }
    let culprit = actor(h, lang).unwrap_or_default();
    let mid = between(h);
    let names: Vec<String> = mid.iter().map(|m| names::anyone(m, lang)).collect();
    let verdict = format!("verdict.{}{level}{}", if me.is_some() { "" } else { "computer." }, if names.is_empty() { "" } else { "_chain" });
    // Every text knows whether it begins a sentence or stands in the middle of one.
    let tell = |place: &str| if begins_at(lang, &verdict, place) { say } else { part };
    let way = story(&v.culprit, v.how);
    let other = format!("story.other.{way}");
    // "the disk needed something" makes no sense, so the plain words get the short form. So does the memory: the text
    // gets long enough with who had grown the most.
    let plain = matches!(v.culprit, Culprit::Memory { .. }) || mid.first().is_some_and(|m| matches!(*m, "disk" | "network" | "memory" | "system" | "unknown" | ""));
    let told = match (&names[..], &me) {
        ([], Some(_)) => tell("story")(lang, &format!("story.it.{way}"), &[("culprit", &culprit)]),
        ([], None) => tell("story")(lang, &other, &[("culprit", &culprit), ("program", text(lang, "name.everything_else"))]),
        ([m], _) if !plain => tell("story")(lang, &other, &[("culprit", &culprit), ("program", m)]),
        _ => tell("story")(lang, "who_did", &[("culprit", &culprit), ("did", did_by(h, lang))]),
    };
    let who = me.as_deref().unwrap_or(text(lang, "name.whole_computer"));
    let chain = match &names[..] {
        [] => String::new(),
        [a] => tell("chain")(lang, "chain.1", &[("program", who), ("first", a)]),
        [a, b] => tell("chain")(lang, "chain.2", &[("program", who), ("first", a), ("second", b)]),
        [a, others @ ..] => (if begins_at(lang, &verdict, "chain") { say_count } else { count })(lang, "chain.more", others.len() as u64 * 10, &[("program", who), ("first", a)]),
    };
    let out = say(lang, &verdict, &[("program", who), ("story", &told), ("chain", &chain)]);
    match &v.culprit {
        Culprit::Memory { biggest: Some(b) } => join(lang, &out, &say(lang, "memory.grew", &[("program", &names::program(b, lang))])),
        _ => out,
    }
}

/// The trouble came from inside the frozen program. That is as far as we can see: an add-on, a right-click entry
/// or an input method loaded into it looks the same, so the text says so every time.
fn itself(how: How, me: Option<&str>, level: &str, lang: Lang) -> String {
    let Some(me) = me else { return text(lang, &format!("nobody.{level}")).into() };
    let what = if how == How::KeptHelperBusy { "asked_too_much" } else { way_inside(how) };
    say(lang, &format!("inside.{level}"), &[("program", me), ("what", text(lang, &format!("inside.what.{what}")))])
}

/// How sure we are, as a short phrase of its own.
pub fn sureness(h: &Hiccup, lang: Lang) -> &'static str {
    text(
        lang,
        match sure(h) {
            Sure::Certain if is_itself(h) => "sureness.inside",
            Sure::Certain => "sureness.sure",
            Sure::Likely => "sureness.likely",
            Sure::Unsure => "sureness.unsure",
        },
    )
}

/// What "不再提醒这个" is about. Store it, and skip the note while the key of a new hiccup is stored.
pub fn mute_key(h: &Hiccup) -> String {
    if sure(h) == Sure::Unsure {
        return "unsure".into();
    }
    if is_itself(h) {
        return format!("itself:{}", names::key(&h.victim));
    }
    match &h.verdict.culprit {
        Culprit::Program { name, .. } => format!("program:{}", names::key(name)),
        Culprit::AddOn { module } => format!("add-on:{}", names::key(module)),
        Culprit::Driver { module } => format!("driver:{}", names::key(module)),
        Culprit::SlowDisk { .. } => "disk".into(),
        Culprit::Memory { .. } => "memory".into(),
        Culprit::Network => "network".into(),
        Culprit::Itself | Culprit::System => "system".into(),
        Culprit::Unknown => "unsure".into(),
    }
}

pub fn mute_label(h: &Hiccup, lang: Lang) -> &'static str {
    match sure(h) {
        Sure::Unsure => text(lang, "note.mute_unclear"),
        _ => text(lang, "note.mute"),
    }
}

/// What the icon says when the mouse rests on it. Dates, not "today": Windows keeps the text for days.
pub fn tip(last: Option<&Hiccup>, lang: Lang) -> String {
    let watching = menu(lang).watching;
    let Some(h) = last else { return format!("{watching}\n{}", menu(lang).nothing_yet) };
    let (day, clock) = (when::day_name(when::day_of(h.at), when::day_of(h.at), lang), when::clock(h.at));
    format!("{watching}\n{}", part(lang, "icon.last", &[("day", &day), ("clock", &clock)]))
}

/// Everything the menu of the tray icon says.
#[derive(Clone, Copy, Debug)]
pub struct Menu {
    pub last_hiccup: &'static str,
    pub open_history: &'static str,
    pub pause: &'static str,
    pub resume: &'static str,
    /// Undo every "不再提醒这个".
    pub unmute_all: &'static str,
    pub start_with_windows: &'static str,
    pub language: &'static str,
    /// First entry of the language menu: no choice of its own.
    pub same_as_windows: &'static str,
    pub quit: &'static str,
    /// Below the icon while recording / while paused / before the first hiccup.
    pub watching: &'static str,
    pub paused: &'static str,
    pub nothing_yet: &'static str,
    /// Shown before Windows asks for administrator rights.
    pub needs_admin: &'static str,
    /// Shown when recording could not start or stopped.
    pub cannot_record: &'static str,
}

/// A newer file was started while an older version is installed.
pub fn update(lang: Lang, old: &str, new: &str) -> String {
    say(lang, "start.update", &[("product", PRODUCT), ("old", old), ("new", new)])
}

/// Shown instead of the question for administrator rights when this account does not have them.
pub fn no_admin(lang: Lang) -> String {
    say(lang, "start.no_admin", &[("product", PRODUCT)])
}

pub fn menu(lang: Lang) -> Menu {
    let t = |key| text(lang, key);
    Menu {
        last_hiccup: t("menu.last"),
        open_history: t("menu.history"),
        pause: t("menu.pause"),
        resume: t("menu.resume"),
        unmute_all: t("menu.unmute"),
        start_with_windows: t("menu.start_with_windows"),
        language: t("menu.language"),
        same_as_windows: t("menu.same_as_windows"),
        quit: t("menu.quit"),
        watching: t("icon.watching"),
        paused: t("icon.paused"),
        nothing_yet: t("icon.nothing_yet"),
        needs_admin: t("start.permission"),
        cannot_record: t("icon.cannot_record"),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use lagcam_core::model::{Link, Verdict};

    pub const HOWS: [How; 10] = [How::TookProcessor, How::FloodedDisk, How::HeldLock, How::KeptHelperBusy, How::SlowAnswer, How::AteMemory, How::DriverHeldCpu, How::OwnWork, How::OwnWait, How::Unknown];
    pub const LONG: &str = "AcmeCorporationBackgroundUpdateServiceHelper64.exe";

    pub fn hiccup(victim: &str, culprit: Culprit, how: How, sure: Sure, mid: &[&str]) -> Hiccup {
        let end = match &culprit {
            Culprit::Program { name, .. } => name.clone(),
            Culprit::Itself => victim.into(),
            Culprit::AddOn { module } | Culprit::Driver { module } => module.clone(),
            Culprit::SlowDisk { .. } => "disk".into(),
            Culprit::Memory { .. } => "memory".into(),
            Culprit::Network => "network".into(),
            Culprit::System => "system".into(),
            Culprit::Unknown => "unknown".into(),
        };
        let all: Vec<&str> = [victim].iter().chain(mid).copied().chain([end.as_str()]).collect();
        let n = all.len();
        let chain = all.windows(2).enumerate().map(|(i, w)| Link { who: w[0].into(), on: w[1].into(), how: if i + 2 == n { how } else { How::SlowAnswer }, took: 1_200_000_000 - i as u64 * 50_000_000 }).collect();
        Hiccup { at: 1_798_295_521, victim: victim.into(), complete: true, unrecorded: Default::default(), verdict: Verdict { culprit, how, sure, chain, shares: vec![], took: 1_200_000_000 } }
    }

    pub fn program(name: &str) -> Culprit {
        Culprit::Program { name: name.into(), pid: 42 }
    }

    /// Every culprit, how, certainty, victim and chain length, with short and very long names.
    pub fn all() -> Vec<Hiccup> {
        let culprits = [
            program("OneDrive.exe"),
            program("MsMpEng.exe"),
            program("svchost.exe"),
            program(LONG),
            program(""),
            Culprit::Itself,
            Culprit::AddOn { module: "menu.dll".into() },
            Culprit::AddOn { module: "averyveryverylongnameofaninputmethod.ime".into() },
            Culprit::AddOn { module: String::new() },
            Culprit::Driver { module: "nvlddmkm.sys".into() },
            Culprit::Driver { module: "averyveryverylongdrivername_x64.sys".into() },
            Culprit::Driver { module: String::new() },
            Culprit::SlowDisk { dev: 0 },
            Culprit::Memory { biggest: None },
            Culprit::Memory { biggest: Some(LONG.into()) },
            Culprit::Network,
            Culprit::System,
            Culprit::Unknown,
        ];
        let mids: [&[&str]; 7] = [&[], &["SogouCloud.exe"], &["disk"], &["unknown"], &[LONG, "explorer.exe"], &["Alpha.exe", "Bravo.exe", "Charlie.exe", "Delta.exe"], &["OneDrive.exe"]];
        let mut out = vec![];
        for c in &culprits {
            for how in HOWS {
                for sure in [Sure::Unsure, Sure::Likely, Sure::Certain] {
                    for v in ["WeChat.exe", "", LONG, "OneDrive.exe"] {
                        for m in mids {
                            for complete in [true, false] {
                                let mut h = hiccup(v, c.clone(), how, sure, m);
                                h.complete = complete;
                                out.push(h);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    #[test]
    fn an_add_on_is_named_and_the_program_is_not_accused() {
        for (module, zh_name, en_name) in [("menu.dll", "插件 menu.dll", "the add-on menu.dll"), ("pinyin.ime", "输入法 pinyin.ime", "the input method pinyin.ime")] {
            for how in [How::OwnWait, How::OwnWork, How::SlowAnswer] {
                let h = hiccup("Paint.exe", Culprit::AddOn { module: module.into() }, how, Sure::Certain, &[]);
                assert_eq!((suspect(&h, Lang::Zh).as_deref(), suspect(&h, Lang::En).as_deref()), (Some(zh_name), Some(en_name)));
                let (zh, en) = (explain(&h, Lang::Zh), explain(&h, Lang::En));
                println!("{zh}\n{en}");
                assert!(zh.contains(zh_name) && en.to_lowercase().contains(en_name), "{zh} {en}");
                assert!(!is_itself(&h) && !zh.contains("看不出来") && !en.contains("cannot tell"), "{zh} {en}");
            }
        }
        // without a program it was inside of, there is nothing to say
        assert_eq!(suspect(&hiccup("", Culprit::AddOn { module: "menu.dll".into() }, How::OwnWait, Sure::Certain, &[]), Lang::En), None);
    }

    /// An add-on, a right-click entry or an input method inside a program looks to us like the program itself.
    /// (That was so in 10 of 75 real cases.) So "it came from inside" never reads as "the program did it".
    #[test]
    fn a_program_is_not_accused_of_what_an_add_on_may_have_done() {
        let mut n = 0;
        for h in all().iter().filter(|h| is_itself(h) && sure(h) != Sure::Unsure) {
            n += 1;
            let (zh, en) = (explain(h, Lang::Zh), explain(h, Lang::En));
            assert!(zh.contains("还看不出来") && en.contains("We cannot tell yet"), "{zh} {en}");
            if victim(h, Lang::Zh).is_some() {
                assert!(zh.contains("插件") && en.contains("add-on"), "{zh} {en}");
                assert!(suspect(h, Lang::Zh).unwrap().ends_with("里面") && suspect(h, Lang::En).unwrap().starts_with("Inside "));
            }
            for (text, bad) in [(zh, ["别的软件没有", "自己在埋头", "自己卡住"]), (en, ["No other program", "all by itself", "its own doing"])] {
                assert!(!bad.iter().any(|b| text.contains(b)), "{text}");
            }
            for lang in [Lang::Zh, Lang::En] {
                let short = did_by(h, lang);
                assert!(!short.contains("自己") && !short.contains("itself") && !short.contains("own"), "{short}");
                assert_ne!(sureness(h, lang), lang.pick("查清楚了", "We are sure about this"));
            }
        }
        assert!(n > 10, "{n}");
        for lang in Lang::all() {
            let h = |sure| hiccup("WeChat.exe", Culprit::Itself, How::OwnWork, sure, &[]);
            assert_ne!(suspect(&h(Sure::Certain), lang), victim(&h(Sure::Certain), lang), "{lang:?}: the program itself stands in the list");
            assert_ne!(sureness(&h(Sure::Certain), lang), text(lang, "sureness.sure"));
        }
    }

    /// Words only programmers use, in every language we have. A new language should add its own.
    fn jargon(lang: Lang) -> &'static [&'static str] {
        match lang.code() {
            "zh-CN" => &["线程", "锁", "中断", "进程", "内核", "句柄", "CPU"],
            "zh-TW" => &["執行緒", "鎖", "中斷", "行程", "核心", "控制代碼", "CPU"],
            "ja" => &["スレッド", "ロック", "割り込み", "プロセス", "カーネル", "ハンドル", "CPU"],
            "ko" => &["스레드", "뮤텍스", "인터럽트", "커널", "핸들", "CPU"],
            _ => &["thread", "lock ", "interrupt", "process ", "kernel", "handle", "CPU", "mutex", "Thread", "Kernel", "Handle", "Prozess ", "proceso ", "processus", "processo ", "hilo", "поток", "процесс ", "ядр"],
        }
    }

    #[test]
    fn every_combination_reads_well() {
        let all = all();
        std::thread::scope(|threads| {
            for lang in Lang::all() {
                let all = &all;
                threads.spawn(move || reads_well(all, lang));
            }
        });
    }

    fn reads_well(all: &[Hiccup], lang: Lang) {
        let mut seen = std::collections::HashSet::new();
        let mut read = std::collections::HashSet::new();
        for h in all {
            let (a, b, c) = (headline_now(h, lang), explain(h, lang), headline_at(h, h.at + 90_000, lang));
            for s in [&a, &b, &c] {
                if !read.insert(s.clone()) {
                    continue;
                }
                let ctx = || format!("{lang:?} {h:?}\n{s}");
                assert!(!s.trim().is_empty(), "{}", ctx());
                assert!(!s.contains(['{', '}', '\n', '\t']) && !s.contains("  ") && !s.contains(".exe") && !s.contains("None"), "{}", ctx());
                assert_eq!(s.trim(), s.as_str());
                assert!(!jargon(lang).iter().any(|w| s.contains(w)), "{}", ctx());
                // A name with an article or a small letter at the start of a sentence, or twice the same word.
                let first = s.chars().next().unwrap();
                assert!(!first.is_lowercase(), "{}", ctx());
                for (x, y) in s.split(' ').zip(s.split(' ').skip(1)) {
                    assert!(x != y || x.chars().any(char::is_numeric), "{}", ctx());
                }
                if lang == Lang::En {
                    assert!(!s.chars().any(names::is_wide), "{}", ctx());
                    assert!(!s.contains("memory ran short ran") && !s.contains("oo little memory"), "{}", ctx());
                } else if lang == Lang::Zh {
                    assert!(!s.contains("慢自己") && !s.contains("不够用不够") && !s.contains("的的") && !s.contains("它它") && !s.contains("自己自己"), "{}", ctx());
                }
            }
            assert!(b.ends_with(['。', '.']), "{b}");
            // The note on the screen is as wide as 52 letters and grows downwards; more than six lines are too many.
            assert!(names::width(&a) <= 80 && names::width(&c) <= 95, "{a} | {c}");
            assert!(names::width(&b) <= 300, "{} {b}", names::width(&b));
            seen.insert(b);
        }
        assert!(seen.len() > 500, "{}", seen.len());
        if std::env::var("SHOW").is_ok_and(|v| v == lang.code()) {
            let mut all: Vec<_> = seen.into_iter().filter(|s| !s.contains("Acme") && !s.contains("averyvery")).collect();
            all.sort();
            println!("{}", all.join("\n"));
        }
    }

    #[test]
    fn nobody_is_named_when_unsure() {
        for mut h in all() {
            let unknown = h.verdict.culprit == Culprit::Unknown;
            if h.verdict.sure != Sure::Unsure && !unknown {
                continue;
            }
            for lang in Lang::all() {
                let own = victim(&h, lang).unwrap_or_default();
                let text = headline_now(&h, lang) + &explain(&h, lang) + &headline_at(&h, i64::MAX, lang) + did(h.verdict.how, lang);
                if let Culprit::Program { name, .. } = &h.verdict.culprit {
                    let bad = names::program(name, lang);
                    assert!(own == bad || !text.contains(&bad), "{text}");
                }
                for l in &h.verdict.chain {
                    if l.on.ends_with(".exe") {
                        let bad = names::program(&l.on, lang);
                        assert!(own == bad || !text.contains(&bad), "{text}");
                    }
                }
                assert_eq!(suspect(&h, lang), None);
            }
            h.verdict.culprit = program("Other.exe");
            assert_eq!(mute_key(&h) == "unsure", h.verdict.sure == Sure::Unsure);
        }
    }

    #[test]
    fn a_recording_with_gaps_never_sounds_certain() {
        for h in all().into_iter().filter(|h| !h.complete) {
            assert!(sure(&h) < Sure::Certain);
            let zh = explain(&h, Lang::Zh);
            assert!(zh.contains("多半") || zh.contains("看样子") || zh.contains("没查清"), "{zh}");
            let en = explain(&h, Lang::En).to_lowercase();
            assert!(en.contains("probably") || en.contains("looks like") || en.contains("could not tell"), "{en}");
        }
    }

    #[test]
    fn the_tone_we_want() {
        let h = |c, how, s, m: &[&str]| hiccup("WeChat.exe", c, how, s, m);
        let zh = |h: &Hiccup| explain(h, Lang::Zh);
        let en = |h: &Hiccup| explain(h, Lang::En);
        let a = h(program("OneDrive.exe"), How::HeldLock, Sure::Certain, &["SogouCloud.exe"]);
        assert_eq!(headline_now(&a, Lang::Zh), "刚才微信卡了 1.2 秒");
        assert_eq!(zh(&a), "不是微信的错：OneDrive 占着搜狗输入法要用的东西没放手。微信在等搜狗输入法。");
        assert_eq!(en(&a), "Not WeChat's fault: OneDrive would not let go of something Sogou Input needed. WeChat was waiting for Sogou Input.");
        let b = h(program("MsMpEng.exe"), How::FloodedDisk, Sure::Likely, &[]);
        assert_eq!(zh(&b), "多半不是微信的错：看样子是 Windows 安全中心的扫描把硬盘堵住了，它只好在后面排队。");
        assert_eq!(en(&b), "Probably not WeChat's fault: it looks like the Windows Security scan kept the disk busy and it had to wait in line.");
        // First who did it, then who was waiting for whom: one long sentence was too much.
        let b2 = h(Culprit::Memory { biggest: None }, How::AteMemory, Sure::Likely, &["SogouCloud.exe", "OneDrive.exe"]);
        assert_eq!(en(&b2), "Probably not WeChat's fault. It looks like this: the memory ran short. WeChat was waiting for Sogou Input, which was waiting for OneDrive.");
        assert_eq!(zh(&b2), "多半不是微信的错。看样子是这样：内存不够用了。微信在等搜狗输入法，搜狗输入法又在等 OneDrive。");
        let c = h(Culprit::Itself, How::OwnWork, Sure::Certain, &[]);
        assert_eq!(zh(&c), "问题出在微信里面：它在埋头忙，顾不上理你。是它自己，还是装在它里面的插件，现在还看不出来。");
        let d = hiccup("", Culprit::Driver { module: "nvlddmkm.sys".into() }, How::DriverHeldCpu, Sure::Certain, &[]);
        assert_eq!(headline_now(&d, Lang::En), "The whole computer just froze for 1.2 seconds");
        assert_eq!(zh(&d), "NVIDIA 显卡驱动占着处理器不放，别的都得停下来等。");
        // Another process of the frozen program is the program itself.
        let e = h(program("WeChatAppEx.exe"), How::TookProcessor, Sure::Certain, &[]);
        assert_eq!(zh(&e), "问题出在微信里面：它卡住了。是它自己，还是装在它里面的插件，现在还看不出来。");
        assert_eq!(mute_key(&e), "itself:wechat");
    }

    #[test]
    fn menus_are_complete() {
        for lang in Lang::all() {
            let text = format!("{:?}", menu(lang));
            assert!(!text.contains("\"\""), "{text}");
            // Windows cuts what the icon says after 127 characters; the name of the program and a new line come first.
            let h = hiccup(LONG, program(LONG), How::HeldLock, Sure::Certain, &[]);
            for t in [tip(None, lang), tip(Some(&h), lang)] {
                assert!(t.lines().count() == 2 && t.encode_utf16().count() < 100, "{t}");
            }
            assert!(tip(Some(&h), lang).ends_with("14:32"), "{}", tip(Some(&h), lang));
        }
        let h = hiccup("", Culprit::Unknown, How::Unknown, Sure::Unsure, &[]);
        assert!(tip(Some(&h), Lang::Zh).contains("12 月 26 日 14:32") && tip(Some(&h), Lang::En).contains("26 December, 14:32"));
    }
}
