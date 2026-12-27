//! One headline and one explaining sentence for every verdict. Plain words, no accusation without proof.
use crate::{names, when, Hiccup, Lang};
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
    Some(match (victim(h, lang), lang) {
        (Some(_), Lang::Zh) if is_itself(h) => format!("{name}里面"),
        (Some(_), Lang::En) if is_itself(h) => format!("Inside {name}"),
        _ => name,
    })
}

fn blamed(h: &Hiccup, lang: Lang) -> Option<String> {
    if sure(h) == Sure::Unsure {
        return None;
    }
    Some(match &h.verdict.culprit {
        Culprit::Program { name, .. } => names::program(name, lang),
        Culprit::Itself => victim(h, lang).unwrap_or_else(|| lang.pick("整个电脑", "the whole computer").into()),
        Culprit::AddOn { module } => names::add_on(module, lang),
        Culprit::Driver { module } => names::driver(module, lang),
        Culprit::SlowDisk { .. } => lang.pick("硬盘自己慢", "The disk itself").into(),
        Culprit::Memory { .. } => lang.pick("内存不够用", "Too little memory").into(),
        Culprit::Network => lang.pick("网络没回话", "The network").into(),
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

/// Puts a space between Chinese characters and Latin letters or digits, as printers do.
pub fn spaced(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    let mut last = ' ';
    for c in s.chars() {
        let han = |c: char| matches!(c as u32, 0x3400..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x3fffd);
        let latin = |c: char| c.is_alphanumeric() && !names::is_wide(c);
        if (han(last) && latin(c)) || (latin(last) && han(c)) {
            out.push(' ');
        }
        out.push(c);
        last = c;
    }
    out
}

/// "the disk ..." at the start of a sentence becomes "The disk ..."; program names keep their own spelling.
pub fn starting(s: &str) -> String {
    for (small, big) in [("the ", "The "), ("a ", "A "), ("it ", "It "), ("something ", "Something "), ("everything ", "Everything ")] {
        if let Some(rest) = s.strip_prefix(small) {
            return format!("{big}{rest}");
        }
    }
    s.to_string()
}

/// "刚才微信卡了 1.2 秒"
pub fn headline_now(h: &Hiccup, lang: Lang) -> String {
    let t = when::took(h.verdict.took, lang);
    let who = victim(h, lang);
    match (lang, who) {
        (Lang::Zh, Some(v)) => spaced(&format!("刚才{v}卡了 {t}")),
        (Lang::Zh, None) => format!("刚才整个电脑卡了 {t}"),
        (Lang::En, Some(v)) => format!("{} just froze for {t}", starting(&v)),
        (Lang::En, None) => format!("The whole computer just froze for {t}"),
    }
}

/// The same for a page that may be opened later: "昨天 14:32，微信卡了 1.2 秒".
pub fn headline_at(h: &Hiccup, now: i64, lang: Lang) -> String {
    if (0..600).contains(&now.saturating_sub(h.at)) {
        return headline_now(h, lang);
    }
    let day = when::day_said(when::day_of(h.at), when::day_of(now), lang);
    let (t, c) = (when::took(h.verdict.took, lang), when::clock(h.at));
    let who = victim(h, lang);
    match (lang, who) {
        (Lang::Zh, Some(v)) => spaced(&format!("{day} {c}，{v}卡了 {t}")),
        (Lang::Zh, None) => format!("{day} {c}，整个电脑卡了 {t}"),
        (Lang::En, Some(v)) => format!("{day} at {c}, {v} froze for {t}"),
        (Lang::En, None) => format!("{day} at {c}, the whole computer froze for {t}"),
    }
}

/// What the culprit did, without saying to whom: "占着东西没放手".
pub fn did(how: How, lang: Lang) -> &'static str {
    match how {
        How::TookProcessor => lang.pick("抢走了处理器", "hogged the processor"),
        How::FloodedDisk => lang.pick("把硬盘堵住了", "kept the disk busy"),
        How::HeldLock => lang.pick("占着东西没放手", "would not let go of something"),
        How::KeptHelperBusy => lang.pick("让帮手忙不过来", "kept a helper busy"),
        How::SlowAnswer => lang.pick("迟迟没有回话", "was slow to answer"),
        How::AteMemory => lang.pick("把内存占满了", "used up the memory"),
        How::DriverHeldCpu => lang.pick("占着处理器不放", "would not let go of the processor"),
        How::OwnWork => lang.pick("忙得顾不上别的", "was busy with its own work"),
        How::OwnWait => lang.pick("停下来等", "stopped to wait"),
        How::Unknown => lang.pick("拖住了别人", "held the others up"),
    }
}

/// The same for the culprits that are not somebody doing something.
pub fn did_by(h: &Hiccup, lang: Lang) -> &'static str {
    match &h.verdict.culprit {
        Culprit::Itself if h.victim.trim().is_empty() => lang.pick("停了一下", "stopped for a moment"),
        _ if is_itself(h) => match h.verdict.how {
            How::OwnWait => lang.pick("里面停下来等", "stopped to wait on the inside"),
            How::OwnWork => lang.pick("里面在忙", "was busy on the inside"),
            How::KeptHelperBusy => lang.pick("里面派了太多活", "asked a helper for too much at once"),
            _ => lang.pick("里面卡住了", "got stuck on the inside"),
        },
        Culprit::AddOn { .. } => match h.verdict.how {
            How::OwnWait => lang.pick("在里面停下来等", "stopped to wait inside it"),
            How::OwnWork => lang.pick("在里面忙", "was busy inside it"),
            _ => lang.pick("在里面卡住了", "got stuck inside it"),
        },
        Culprit::SlowDisk { .. } => lang.pick("自己慢了半拍", "was slow by itself"),
        Culprit::Memory { .. } => lang.pick("不够用了", "ran short"),
        Culprit::Network => lang.pick("那头迟迟没有回话", "was slow to answer"),
        _ => did(h.verdict.how, lang),
    }
}

/// `c` did `how` to `w`; a full clause without the final stop.
fn deed(culprit: &Culprit, how: How, c: &str, w: &str, lang: Lang) -> String {
    let zh = lang == Lang::Zh;
    match culprit {
        Culprit::AddOn { .. } if zh => return match how {
            How::OwnWait => format!("{c}在{w}里面停下来等，把{w}拖住了"),
            How::OwnWork => format!("{c}在{w}里面埋头忙，把{w}拖住了"),
            _ => format!("{c}在{w}里面卡住了，把{w}也拖住了"),
        },
        Culprit::AddOn { .. } => return match how {
            How::OwnWait => format!("{c} stopped to wait inside {w} and held it up"),
            How::OwnWork => format!("{c} was busy inside {w} and held it up"),
            _ => format!("{c} got stuck inside {w} and held it up"),
        },
        Culprit::SlowDisk { .. } if zh => return format!("{w}在等硬盘，硬盘自己慢了半拍，当时没有哪个软件在拼命用它"),
        Culprit::SlowDisk { .. } => return format!("{w} was waiting for the disk, which was slow although no program was using it hard"),
        Culprit::Memory { .. } if zh => return format!("内存不够用了，{w}的东西被挤到了硬盘上，得一点点搬回来"),
        Culprit::Memory { .. } => return format!("memory ran short, so {w} had to fetch things back from the disk"),
        Culprit::Network if zh => return format!("{w}在等网络那头回话，等了半天"),
        Culprit::Network => return format!("{w} was waiting for an answer from the network"),
        _ => {}
    }
    match (how, zh) {
        (How::TookProcessor, true) => format!("{c}抢走了处理器，{w}轮不上"),
        (How::TookProcessor, false) => format!("{c} hogged the processor and {w} could not get a turn"),
        (How::FloodedDisk, true) => format!("{c}把硬盘堵住了，{w}只好在后面排队"),
        (How::FloodedDisk, false) => format!("{c} kept the disk busy and {w} had to wait in line"),
        (How::HeldLock, true) => format!("{c}占着{w}要用的东西没放手"),
        (How::HeldLock, false) => format!("{c} would not let go of something {w} needed"),
        (How::KeptHelperBusy, true) => format!("{w}正忙着{c}的活"),
        (How::KeptHelperBusy, false) => format!("{w} was busy with work for {c}"),
        (How::SlowAnswer, true) => format!("{w}在等{c}回话，等了半天"),
        (How::SlowAnswer, false) => format!("{w} was waiting for {c} to answer"),
        (How::AteMemory, true) => format!("{c}把内存占满了，{w}的东西被挤到了硬盘上，得一点点搬回来"),
        (How::AteMemory, false) => format!("{c} used up the memory and {w} had to fetch things back from the disk"),
        (How::DriverHeldCpu, true) => format!("{c}占着处理器不放，别的都得停下来等"),
        (How::DriverHeldCpu, false) => format!("{c} would not let go of the processor and everything else had to wait"),
        (How::OwnWork, true) => format!("{c}忙着自己的事，{w}只好干等"),
        (How::OwnWork, false) => format!("{c} was busy with its own work and {w} had to wait"),
        (How::OwnWait, true) => format!("{c}也停在那儿等，{w}只好跟着等"),
        (How::OwnWait, false) => format!("{c} was itself waiting, so {w} had to wait too"),
        (How::Unknown, true) => format!("{c}拖住了{w}"),
        (How::Unknown, false) => format!("{c} held {w} up"),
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
    Some(match how {
        How::TookProcessor => lang.pick("当时处理器一直没空下来", "the processor had no time to spare"),
        How::FloodedDisk => lang.pick("当时硬盘特别忙", "the disk was very busy"),
        How::HeldLock => lang.pick("它在等别人放手", "it was waiting for something in use"),
        How::KeptHelperBusy | How::SlowAnswer => lang.pick("它在等别处回话", "it was waiting for an answer from elsewhere"),
        How::AteMemory => lang.pick("当时内存很紧张", "memory was short"),
        How::DriverHeldCpu => lang.pick("当时处理器被硬件占着", "some hardware kept the processor busy"),
        How::OwnWork => lang.pick("它自己一直在忙", "it was busy itself"),
        How::OwnWait => lang.pick("它停着没动", "it stood still"),
        How::Unknown => return None,
    })
}

/// The question that stayed open, to go with `seen`.
pub fn missing(how: How, lang: Lang) -> &'static str {
    match how {
        How::TookProcessor => lang.pick("是谁让处理器忙成这样", "Who kept the processor so busy"),
        How::FloodedDisk => lang.pick("是谁让硬盘忙成这样", "Who kept the disk so busy"),
        How::HeldLock => lang.pick("它要用的东西在谁手里", "Who was using what it needed"),
        How::KeptHelperBusy | How::SlowAnswer => lang.pick("它在等谁，对方又为什么没回话", "Whose answer it was waiting for, and why none came"),
        How::AteMemory => lang.pick("是谁把内存用掉了", "Who used up the memory"),
        How::DriverHeldCpu => lang.pick("是哪个硬件", "Which hardware it was"),
        How::OwnWork => lang.pick("它是在忙自己的事，还是在替别人干活", "Whether it was busy for itself or for somebody else"),
        How::OwnWait => lang.pick("它停下来等什么", "What it was waiting for"),
        How::Unknown => lang.pick("它为什么停下来", "Why it stopped"),
    }
}

/// The sentence below the headline.
pub fn explain(h: &Hiccup, lang: Lang) -> String {
    let zh = lang == Lang::Zh;
    let v = &h.verdict;
    let sure = sure(h);
    let me = victim(h, lang);
    if sure == Sure::Unsure {
        return match (seen(v.how, lang), zh) {
            (Some(s), true) => format!("没查清是谁干的，所以不点名。只看到{s}。"),
            (Some(s), false) => format!("We could not tell who did it, so we name nobody. We only saw that {s}."),
            (None, true) => "没查清是谁干的，所以不点名。当时没留下有用的线索。".into(),
            (None, false) => "We could not tell who did it, so we name nobody. There were no useful clues.".into(),
        };
    }
    let likely = sure == Sure::Likely;
    if is_itself(h) {
        return itself(v.how, me.as_deref(), likely, lang);
    }
    let culprit = actor(h, lang).unwrap_or_default();
    let (it, everyone) = lang.pick(("它", "别的程序"), ("it", "everything else"));
    let mid = between(h);
    let names: Vec<String> = mid.iter().map(|m| names::anyone(m, lang)).collect();
    let short = || format!("{culprit}{}{}", lang.pick("", " "), did_by(h, lang));
    let subject = if me.is_some() { it } else { lang.pick("电脑", "the computer") };
    let story = match &names[..] {
        [] => deed(&v.culprit, v.how, &culprit, if me.is_some() { it } else { everyone }, lang),
        [m] => {
            // "the disk needed something" makes no sense, so the plain words get the short form.
            let plain = matches!(mid[0], "disk" | "network" | "memory" | "system" | "unknown" | "");
            let end = if plain { short() } else { deed(&v.culprit, v.how, &culprit, m, lang) };
            match zh {
                true => format!("{subject}在等{m}，而{end}"),
                false => format!("{subject} was waiting for {m}, and {end}"),
            }
        }
        [a, b] if zh => format!("{subject}在等{a}，{a}又在等{b}，而{}", short()),
        [a, b] => format!("{subject} was waiting for {a}, which was waiting for {b}, and {}", short()),
        [a, rest @ ..] if zh => format!("{subject}在等{a}，后面还隔着 {} 个程序，最后查到{}", rest.len(), short()),
        [a, rest @ ..] => format!("{subject} was waiting for {a}, then {} more in a row, and at the end {}", rest.len(), short()),
    };
    let mut out = match (zh, me, likely) {
        (true, Some(m), false) => format!("不是{m}的错：{story}。"),
        (true, Some(m), true) => format!("多半不是{m}的错：看样子{}{story}。", if names.is_empty() { "是" } else { "" }),
        (true, None, false) => format!("{story}。"),
        (true, None, true) => format!("看样子{}{story}。", if names.is_empty() { "是" } else { "" }),
        (false, Some(m), false) => format!("Not {m}'s fault: {story}."),
        (false, Some(m), true) => format!("Probably not {m}'s fault: it looks like {story}."),
        (false, None, false) if story.starts_with("memory") => format!("M{}.", &story[1..]),
        (false, None, false) => format!("{}.", starting(&story)),
        (false, None, true) => format!("It looks like {story}."),
    };
    if let Culprit::Memory { biggest: Some(b) } = &v.culprit {
        let b = names::program(b, lang);
        out += &match zh {
            true => format!("在那之前，占用涨得最多的是{b}。"),
            false => format!(" {} had grown the most by then.", starting(&b)),
        };
    }
    if zh {
        spaced(&out)
    } else {
        out
    }
}

/// The trouble came from inside the frozen program. That is as far as we can see: an add-on, a right-click entry
/// or an input method loaded into it looks the same, so the text says so every time.
fn itself(how: How, me: Option<&str>, likely: bool, lang: Lang) -> String {
    let Some(me) = me else {
        return match (lang, likely) {
            (Lang::Zh, false) => "没看到是哪个软件造成的。是 Windows、驱动还是硬件，现在还看不出来。".into(),
            (Lang::Zh, true) => "多半不是哪个软件造成的。是 Windows、驱动还是硬件，现在还看不出来。".into(),
            (Lang::En, false) => "We saw no program causing it. We cannot tell yet whether it was Windows, a driver or the hardware.".into(),
            (Lang::En, true) => "Probably not caused by a program. We cannot tell yet whether it was Windows, a driver or the hardware.".into(),
        };
    };
    if lang == Lang::Zh {
        let what = match how {
            How::OwnWork => "它在埋头忙，顾不上理你",
            How::OwnWait => "它停下来等了一会儿，比如等文件",
            How::KeptHelperBusy => "它一口气给帮手派了太多活，只好等着做完",
            _ => "它卡住了",
        };
        let place = if likely { "多半出在" } else { "出在" };
        return spaced(&format!("问题{place}{me}里面：{what}。是它自己，还是装在它里面的插件，现在还看不出来。"));
    }
    let what = match how {
        How::OwnWork => "it was busy and had no time for you",
        How::OwnWait => "it stopped to wait for something, such as a file",
        How::KeptHelperBusy => "it asked a helper for too much at once and had to wait",
        _ => "it got stuck",
    };
    let place = if likely { "probably " } else { "" };
    format!("The trouble was {place}inside {me}: {what}. We cannot tell yet whether it was the program or an add-on in it.")
}

/// How sure we are, as a short phrase of its own.
pub fn sureness(h: &Hiccup, lang: Lang) -> &'static str {
    match sure(h) {
        Sure::Certain if is_itself(h) => lang.pick("只能查到这一步", "This is as far as we can see"),
        Sure::Certain => lang.pick("查清楚了", "We are sure about this"),
        Sure::Likely => lang.pick("多半是这样，但不敢打包票", "This is likely, not certain"),
        Sure::Unsure => lang.pick("这次没查清", "We are not sure about this one"),
    }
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
        Sure::Unsure => lang.pick("没查清的不用提醒", "Don't show unclear ones"),
        _ => lang.pick("不再提醒这个", "Don't show this again"),
    }
}

/// What the icon says when the mouse rests on it. Dates, not "today": Windows keeps the text for days.
pub fn tip(last: Option<&Hiccup>, lang: Lang) -> String {
    let watching = menu(lang).watching;
    let Some(h) = last else { return format!("{watching}\n{}", menu(lang).nothing_yet) };
    let (day, clock) = (when::day_name(when::day_of(h.at), when::day_of(h.at), lang), when::clock(h.at));
    match lang {
        Lang::Zh => format!("{watching}\n上次卡住：{day} {clock}"),
        Lang::En => format!("{watching}\nLast freeze: {day}, {clock}"),
    }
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

pub fn menu(lang: Lang) -> Menu {
    match lang {
        Lang::Zh => Menu {
            last_hiccup: "看看刚才谁卡了",
            open_history: "以前的记录",
            pause: "先别记录",
            resume: "接着记录",
            unmute_all: "恢复所有提醒",
            start_with_windows: "开机自动启动",
            language: "语言 / Language",
            quit: "退出",
            watching: "正在留意卡顿",
            paused: "已暂停，不会记录",
            nothing_yet: "还没发现卡顿",
            needs_admin: "软件卡住时，帮你查是谁干的。\n\n接下来 Windows 会问你是否允许，请点“是”：只有管理员才能看到各个软件在互相等谁。\n\n记录只留在这台电脑上，从不联网。哪天不想要了，在“设置 > 应用”里就能卸载。",
            cannot_record: "没能开始记录，现在查不出是谁卡的",
        },
        Lang::En => Menu {
            last_hiccup: "Who froze it just now?",
            open_history: "Earlier freezes",
            pause: "Pause",
            resume: "Resume",
            unmute_all: "Show all notes again",
            start_with_windows: "Start with Windows",
            language: "语言 / Language",
            quit: "Quit",
            watching: "Watching for freezes",
            paused: "Paused, nothing is recorded",
            nothing_yet: "No freezes noticed yet",
            needs_admin: "When a program freezes, this looks for who did it.\n\nWindows will now ask for permission. Please choose Yes: only an administrator can see which program is waiting for which.\n\nThe records stay on this computer, and nothing is ever sent anywhere. To remove it, go to Settings > Apps.",
            cannot_record: "Could not start recording, so we cannot tell who causes freezes",
        },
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
        Hiccup { at: 1_798_295_521, victim: victim.into(), complete: true, verdict: Verdict { culprit, how, sure, chain, shares: vec![], took: 1_200_000_000 } }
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
    }

    #[test]
    fn every_combination_reads_well() {
        let jargon_zh = ["线程", "锁", "中断", "进程", "内核", "句柄", "CPU"];
        let jargon_en = ["thread", "lock ", "interrupt", "process ", "kernel", "handle", "CPU", "mutex"];
        let mut seen = std::collections::HashSet::new();
        for h in all() {
            for lang in [Lang::Zh, Lang::En] {
                let (a, b, c) = (headline_now(&h, lang), explain(&h, lang), headline_at(&h, h.at + 90_000, lang));
                for s in [&a, &b, &c] {
                    let ctx = || format!("{h:?}\n{s}");
                    assert!(!s.trim().is_empty(), "{}", ctx());
                    assert!(!s.contains(['{', '}', '\n', '\t']) && !s.contains("  ") && !s.contains(".exe") && !s.contains("None"), "{}", ctx());
                    assert_eq!(s.trim(), s.as_str());
                    let bad = lang.pick(&jargon_zh[..], &jargon_en[..]);
                    assert!(!bad.iter().any(|w| s.contains(w)), "{}", ctx());
                    if lang == Lang::En {
                        assert!(!s.chars().any(names::is_wide), "{}", ctx());
                        assert!(!s.contains("memory ran short ran") && !s.contains("oo little memory"), "{}", ctx());
                        assert!(s.starts_with(|c: char| c.is_uppercase()) || s.starts_with("a program"), "{}", ctx());
                    } else {
                        assert!(!s.contains("慢自己") && !s.contains("不够用不够") && !s.contains("的的") && !s.contains("它它") && !s.contains("自己自己"), "{}", ctx());
                    }
                }
                assert!(b.ends_with(['。', '.']), "{b}");
                assert!(names::width(&a) <= 70 && names::width(&c) <= 80, "{a} | {c}");
                assert!(names::width(&b) <= lang.pick(190, 230), "{} {b}", names::width(&b));
                seen.insert(b);
            }
        }
        assert!(seen.len() > 500, "{}", seen.len());
        if std::env::var("SHOW").is_ok() {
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
            for lang in [Lang::Zh, Lang::En] {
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
        assert_eq!(zh(&a), "不是微信的错：它在等搜狗输入法，而 OneDrive 占着搜狗输入法要用的东西没放手。");
        assert_eq!(en(&a), "Not WeChat's fault: it was waiting for Sogou Input, and OneDrive would not let go of something Sogou Input needed.");
        let b = h(program("MsMpEng.exe"), How::FloodedDisk, Sure::Likely, &[]);
        assert_eq!(zh(&b), "多半不是微信的错：看样子是 Windows 安全中心的扫描把硬盘堵住了，它只好在后面排队。");
        assert_eq!(en(&b), "Probably not WeChat's fault: it looks like the Windows Security scan kept the disk busy and it had to wait in line.");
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
        for lang in [Lang::Zh, Lang::En] {
            let text = format!("{:?}", menu(lang));
            assert!(!text.contains("\"\""), "{text}");
            // Windows cuts what the icon says after 127 characters; the name of the program and a new line come first.
            let h = hiccup(LONG, program(LONG), How::HeldLock, Sure::Certain, &[]);
            for t in [tip(None, lang), tip(Some(&h), lang)] {
                assert!(t.lines().count() == 2 && t.encode_utf16().count() < 100, "{t}");
            }
            assert!(tip(Some(&h), lang).contains(lang.pick("12 月 26 日 14:32", "26 December, 14:32")), "{}", tip(Some(&h), lang));
        }
    }
}
