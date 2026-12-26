//! One HTML file that works without a network: the last freeze told as a replay, the past week as a road sign, the history.
use crate::when::{self, DAY};
use crate::{advice, names, words, Act, Hiccup, Lang, Report, PRODUCT};
use lagcam_core::model::{How, Sure};
use std::fmt::Write;

const STYLE: &str = include_str!("page.css");
const SCRIPT: &str = include_str!("page.js");

/// Text from the user's computer never becomes markup.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// The whole file. Any order of history, any content.
pub fn render(r: &Report) -> String {
    let lang = r.lang;
    let mut all: Vec<&Hiccup> = r.history.iter().collect();
    all.sort_by_key(|h| std::cmp::Reverse(h.at));
    let title = all.first().map_or_else(|| lang.pick("还没卡过", "No freezes yet").to_string(), |h| words::headline_at(h, r.now, lang));
    let mut o = String::with_capacity(16_384 + all.len() * 200);
    let _ = write!(
        o,
        "<!DOCTYPE html>\n<html lang=\"{}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:\">\n<meta name=\"referrer\" content=\"no-referrer\">\n<title>{} – {PRODUCT}</title>\n<style>{STYLE}</style>\n</head>\n<body>\n<main>\n",
        lang.pick("zh-CN", "en"),
        esc(&title),
    );
    match all.first() {
        Some(h) => last(&mut o, h, r.now, lang),
        None => nothing_yet(&mut o, lang),
    }
    if !all.is_empty() {
        week(&mut o, &all, r.now, lang);
        past(&mut o, &all, r.now, lang);
    }
    let day = when::day_name(when::day_of(r.now), when::day_of(r.now), lang);
    let _ = write!(
        o,
        "</main>\n<footer><p>{}</p></footer>\n<script>{SCRIPT}</script>\n</body>\n</html>\n",
        match lang {
            Lang::Zh => format!("{PRODUCT} 的记录只留在这台电脑上。这一页写于 {day} {}，不需要联网。", when::clock(r.now)),
            Lang::En => format!("{PRODUCT} keeps its records on this computer only. This page was written on {day} at {} and needs no internet.", when::clock(r.now)),
        }
    );
    o
}

fn nothing_yet(o: &mut String, lang: Lang) {
    let _ = write!(
        o,
        "<section class=\"last\">\n<h1>{}</h1>\n<p class=\"why\">{}</p>\n<figure class=\"road\"><svg class=\"replay\" height=\"{LANE}\" role=\"img\" aria-label=\"{}\"><text class=\"name\" x=\"0\" y=\"26\">{}</text><rect class=\"empty\" x=\"0\" y=\"36\" width=\"100%\" height=\"16\" rx=\"4\"/></svg></figure>\n</section>\n",
        lang.pick("还没卡过", "No freezes yet"),
        lang.pick("一直在留意。下次电脑卡住，过一秒你就能在这里看到是谁干的。", "We are watching. The next time the computer freezes, this page will tell you who did it a second later."),
        lang.pick("一路畅通", "All clear"),
        lang.pick("一路畅通", "All clear"),
    );
}

// ---------------------------------------------------------------- the last freeze

const LANE: usize = 84;

struct Lane {
    name: String,
    status: String,
    took: u64,
    /// The one who did it: yellow, with a warning sign.
    lead: bool,
    unknown: bool,
}

/// Who waited for whom, from the frozen program to the culprit.
fn lanes(h: &Hiccup, lang: Lang) -> Vec<Lane> {
    let v = &h.verdict;
    let whole = || lang.pick("整个电脑", "The whole computer").to_string();
    let me = words::victim(h, lang).unwrap_or_else(whole);
    let lane = |name: String, status: String, took: u64| Lane { name, status, took: took.min(v.took), lead: false, unknown: false };
    if words::sure(h) == Sure::Unsure {
        return vec![
            lane(me, lang.pick("停着不动", "stood still").into(), v.took),
            Lane { unknown: true, ..lane(lang.pick("没查清", "Not known").into(), words::observed(v.how, lang).into(), v.took) },
        ];
    }
    if words::is_itself(h) {
        return vec![Lane { lead: true, ..lane(me, words::did_by(h, lang).into(), v.took) }];
    }
    let who = words::actor(h, lang).unwrap_or_default();
    let mid = words::between(h);
    // How long each one was held up by the next: the link that starts at it.
    let took_from = |raw: &str| v.chain.iter().find(|l| l.who == raw).map(|l| l.took);
    let names: Vec<String> = mid.iter().map(|m| names::anyone(m, lang)).chain([who.clone()]).collect();
    let mut out = Vec::new();
    for (i, on) in names.iter().enumerate() {
        let last = i + 1 == names.len();
        let status = match v.how {
            How::TookProcessor if last => lang.pick("没轮上处理器", "could not get a turn").to_string(),
            How::FloodedDisk if last => lang.pick("在排队等硬盘", "waited in line for the disk").to_string(),
            _ => match lang {
                Lang::Zh => words::spaced(&format!("在等{on}")),
                Lang::En => format!("waited for {on}"),
            },
        };
        out.push(match i {
            0 => lane(me.clone(), status, v.took),
            _ => lane(names[i - 1].clone(), status, took_from(mid[i - 1]).unwrap_or(v.took)),
        });
    }
    let took = v.chain.last().map_or(v.took, |l| l.took);
    out.push(Lane { lead: true, ..lane(who, words::did_by(h, lang).into(), took) });
    if out.len() > 6 {
        // Too many to read: keep both ends.
        let n = out.len() - 5;
        let more = match lang {
            Lang::Zh => format!("还有 {n} 个在排队"),
            Lang::En => format!("{n} more in line"),
        };
        let took = out[2].took;
        out.splice(2..2 + n, [lane(more, lang.pick("一个等一个", "each waited for the next").into(), took)]);
    }
    out
}

fn last(o: &mut String, h: &Hiccup, now: i64, lang: Lang) {
    let v = &h.verdict;
    let at = format!("{} {}", when::day_said(when::day_of(h.at), when::day_of(now), lang), when::clock(h.at));
    let sure = if h.complete { words::sureness(h, lang) } else { lang.pick("这次没录全，说法只能参考", "The recording has gaps, so take this with care") };
    let _ = write!(
        o,
        "<section class=\"last\">\n<h1>{}</h1>\n<p class=\"why\">{}</p>\n<p class=\"sure\">{}{}{}</p>\n",
        esc(&words::headline_at(h, now, lang)),
        esc(&words::explain(h, lang)),
        esc(&at),
        lang.pick("，", ". "),
        sure,
    );
    replay(o, h, lang);
    let tips = advice::advice(h, lang);
    if !tips.is_empty() {
        let _ = write!(o, "<section id=\"advice\">\n<h2>{}</h2>\n<ul class=\"tips\">\n", lang.pick("怎么办", "What you can do"));
        for t in tips {
            let _ = write!(o, "<li><p>{}</p><p class=\"links\">", esc(&t.text));
            if let Some(Act::OpenSettings(uri)) = t.act {
                let _ = write!(o, "<a class=\"button\" href=\"{}\">{}</a> ", esc(uri), advice::act_label(&Act::OpenSettings(uri), lang));
            }
            let _ = write!(o, "<a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">{}</a></p></li>\n", esc(t.url), t.source);
        }
        o.push_str("</ul>\n</section>\n");
    }
    if words::sure(h) != Sure::Unsure {
        let _ = write!(o, "<details class=\"raw\">\n<summary>{}</summary>\n<pre>", lang.pick("给懂行的人看", "For experts"));
        let _ = writeln!(o, "{}  {:?}  {:?}  {} ms", esc(&format!("{:?}", v.culprit)), v.how, v.sure, v.took / 1_000_000);
        for l in v.chain.iter().take(32) {
            let _ = writeln!(o, "{:>8.1} ms  {} <- {}  {:?}", l.took as f64 / 1e6, esc(&names::shorten(&l.who, 60)), esc(&names::shorten(&l.on, 60)), l.how);
        }
        for (c, t) in v.shares.iter().take(12) {
            let _ = writeln!(o, "{:>8.1} %   {}", 100.0 * *t as f64 / v.took.max(1) as f64, esc(&names::shorten(&format!("{c:?}"), 90)));
        }
        o.push_str("</pre>\n</details>\n");
    }
    o.push_str("</section>\n");
}

fn replay(o: &mut String, h: &Hiccup, lang: Lang) {
    let lanes = lanes(h, lang);
    let total = h.verdict.took.max(1) as f64;
    // Real speed up to 4 seconds; longer ones are shown faster.
    let secs = (total / 1e9).clamp(0.3, 4.0);
    let height = lanes.len() * LANE + 26;
    let spoken: Vec<String> = lanes.iter().map(|l| format!("{} {} {}", l.name, l.status, when::took(l.took, lang))).collect();
    let _ = write!(o, "<figure class=\"road\">\n<svg class=\"replay\" height=\"{height}\" role=\"img\" aria-label=\"{}\">\n", esc(&spoken.join(lang.pick("；", "; "))));
    o.push_str("<defs><pattern id=\"unknown\" width=\"12\" height=\"12\" patternUnits=\"userSpaceOnUse\" patternTransform=\"rotate(45)\"><rect class=\"hatch\" width=\"6\" height=\"12\"/></pattern></defs>\n");
    for (i, l) in lanes.iter().enumerate() {
        let y = i * LANE;
        let share = (l.took as f64 / total).clamp(0.02, 1.0);
        let x = 100.0 * (1.0 - share);
        if i > 0 {
            let _ = writeln!(o, "<line class=\"mark\" x1=\"0\" x2=\"100%\" y1=\"{y}\" y2=\"{y}\"/>");
        }
        let indent = if l.lead { 28 } else { 0 };
        if l.lead {
            // The yellow warning triangle of Chinese roads.
            let _ = writeln!(o, "<g transform=\"translate(0 {})\"><path class=\"warn\" d=\"M10.5 1.6 20 18H1Z\"/><path class=\"bang\" d=\"M10.5 7v5.2M10.5 14.6v1\"/></g>", y + 10);
        }
        let _ = writeln!(o, "<text class=\"name\" x=\"{indent}\" y=\"{}\">{}</text><text class=\"took\" x=\"100%\" y=\"{}\">{}</text>", y + 27, esc(&l.name), y + 27, when::took(l.took, lang));
        let class = if l.unknown { "unknown" } else if l.lead { "lead" } else { "queue" };
        let _ = writeln!(
            o,
            "<rect class=\"bar {class}\" x=\"{x:.2}%\" y=\"{}\" width=\"{:.2}%\" height=\"16\" rx=\"4\" style=\"animation-delay:{:.2}s;animation-duration:{:.2}s\"><title>{} {}</title></rect>",
            y + 38,
            100.0 * share,
            secs * (1.0 - share),
            secs * share,
            esc(&l.name),
            when::took(l.took, lang),
        );
        // Below the start of its bar, or flush right when there is no room to the right of it.
        let (tx, class) = if x > 45.0 { (100.0, "status end") } else { (x, "status") };
        let _ = writeln!(o, "<text class=\"{class}\" x=\"{tx:.2}%\" y=\"{}\">{}</text>", y + 72, esc(&l.status));
    }
    let y = lanes.len() * LANE;
    let _ = write!(
        o,
        "<line class=\"kerb\" x1=\"0\" x2=\"100%\" y1=\"{y}\" y2=\"{y}\"/><text class=\"end0\" x=\"0\" y=\"{}\">{}</text><text class=\"end1\" x=\"100%\" y=\"{}\">{}</text>\n</svg>\n",
        y + 20,
        lang.pick("卡住", "Froze"),
        y + 20,
        lang.pick("又能动了", "Moved again"),
    );
    let note = if lanes.len() > 1 { lang.pick("条越长，耽误得越久。这里只画谁在等谁，不代表准确的先后。", "Longer bars mean longer waits. This shows who waited for whom, not the exact moments.") } else { "" };
    let again = if total <= 4e9 { lang.pick("按原速重放", "Replay at real speed") } else { lang.pick("重放", "Replay") };
    let _ = write!(o, "<figcaption><span>{note}</span><button type=\"button\" id=\"again\" hidden>{again}</button></figcaption>\n</figure>\n");
}

// ---------------------------------------------------------------- the past week

fn times(n: usize, lang: Lang) -> String {
    match lang {
        Lang::Zh => format!("{n} 次"),
        Lang::En if n == 1 => "once".into(),
        Lang::En => format!("{n} times"),
    }
}

fn week(o: &mut String, all: &[&Hiccup], now: i64, lang: Lang) {
    let today = when::day_of(now);
    let first = today.saturating_sub(6);
    let days: Vec<&Hiccup> = all.iter().copied().filter(|h| (first..=today).contains(&when::day_of(h.at))).collect();
    let total = days.len();
    // Several programs with one friendly name count as one.
    let mut ranks: Vec<(String, usize, bool)> = Vec::new();
    let mut unsure = 0;
    for h in &days {
        match words::suspect(h, lang) {
            None => unsure += 1,
            Some(s) => match ranks.iter_mut().find(|r| r.0 == s) {
                Some(r) => r.1 += 1,
                None => ranks.push((s, 1, words::suspect_is_program(h))),
            },
        }
    }
    ranks.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let top = ranks.first().filter(|r| r.1 >= 2).cloned();

    let _ = write!(o, "<section class=\"week\">\n<div class=\"share\">\n<div class=\"sign\" id=\"sign\">\n<div class=\"plate\">\n<h2>{}</h2>\n", match (lang, total) {
        (Lang::Zh, 0) => "最近一周没卡过".to_string(),
        (Lang::En, 0) => "No freezes in the past week".to_string(),
        (Lang::Zh, n) => format!("最近一周卡了 {n} 次"),
        (Lang::En, 1) => "1 freeze in the past week".to_string(),
        (Lang::En, n) => format!("{n} freezes in the past week"),
    });
    let line = match (&top, lang) {
        _ if total == 0 => Some(lang.pick("一路畅通", "All clear").to_string()),
        _ if total > 1 && unsure * 2 > total => Some(lang.pick("多数没查清是谁干的", "Most of them are still unexplained").to_string()),
        (Some((_, n, true)), Lang::Zh) if *n == total => Some("全是同一个软件干的".into()),
        (Some((_, n, true)), Lang::En) if *n == total => Some("All by the same program".into()),
        (Some((_, n, true)), Lang::Zh) => Some(format!("{n} 次是同一个软件干的")),
        (Some((_, n, true)), Lang::En) => Some(format!("{n} of them by the same program")),
        (Some((_, n, false)), Lang::Zh) => Some(format!("{n} 次是同一个原因")),
        (Some((_, n, false)), Lang::En) => Some(format!("{n} of them for the same reason")),
        (None, _) => None,
    };
    if let Some(l) = line {
        let _ = writeln!(o, "<p class=\"line\">{l}</p>");
    }
    if total > 0 {
        o.push_str("<ol>\n");
        for (name, n, program) in ranks.iter().take(5) {
            let _ = match program {
                true => writeln!(o, "<li><button type=\"button\" class=\"who\" aria-pressed=\"false\">{}</button><span>{}</span></li>", esc(name), times(*n, lang)),
                false => writeln!(o, "<li><span>{}</span><span>{}</span></li>", esc(name), times(*n, lang)),
            };
        }
        let rest: usize = ranks.iter().skip(5).map(|r| r.1).sum();
        for (n, text) in [(rest, lang.pick("其他", "Others")), (unsure, lang.pick("没查清", "Not known"))] {
            if n > 0 {
                let _ = writeln!(o, "<li class=\"dim\"><span>{text}</span><span>{}</span></li>", times(n, lang));
            }
        }
        o.push_str("</ol>\n");
    }
    let sum = days.iter().fold(0u64, |s, h| s.saturating_add(h.verdict.took));
    let (a, b) = (when::day_name(first, today, lang), when::day_name(today, today, lang));
    let _ = write!(
        o,
        "<p class=\"foot\"><span>{}</span><span>{PRODUCT}</span></p>\n</div>\n</div>\n",
        match (lang, total) {
            (Lang::Zh, 0) => format!("{a}至 {b}"),
            (Lang::En, 0) => format!("{a} to {b}"),
            (Lang::Zh, _) => format!("{a}至 {b}，一共干等 {}", when::took(sum, lang)),
            (Lang::En, _) => format!("{a} to {b}, {} of waiting", when::took(sum, lang)),
        }
    );
    if total > 0 {
        let _ = writeln!(
            o,
            "<p class=\"tools\"><button type=\"button\" id=\"save\" hidden data-file=\"{}\">{}</button><span id=\"hint\" hidden data-hidden=\"{}\">{}</span></p>",
            lang.pick("本周卡顿", "freezes-this-week"),
            lang.pick("存成图片", "Save as a picture"),
            lang.pick("某个软件", "Some program"),
            lang.pick("不想让别人看到的名字，点一下就遮住。", "Click a name to hide it before you share."),
        );
    }
    o.push_str("</div>\n");

    if total > 0 {
        let _ = write!(o, "<div class=\"days\">\n<h2>{}</h2>\n<div class=\"road\">\n", lang.pick("都在几点卡的", "What time it froze"));
        for d in (first..=today).rev() {
            let on: Vec<&&Hiccup> = days.iter().filter(|h| when::day_of(h.at) == d).collect();
            let name = format!("{} {}", when::weekday_name(d, lang), when::date(d).2);
            let _ = write!(o, "<div class=\"day\"><span>{name}</span><svg height=\"30\" role=\"img\" aria-label=\"{}\"><line class=\"mark\" x1=\"0\" x2=\"100%\" y1=\"29\" y2=\"29\"/>", times(on.len(), lang));
            // The yellow ones last, so that nothing covers them.
            for lead in [false, true] {
                for h in on.iter().filter(|h| (top.is_some() && words::suspect(h, lang) == top.as_ref().map(|t| t.0.clone())) == lead) {
                    let x = 100.0 * h.at.rem_euclid(DAY) as f64 / DAY as f64;
                    let _ = write!(o, "<g><title>{} {}</title><rect class=\"hit\" x=\"{x:.2}%\" y=\"0\" width=\"16\" height=\"30\"/><rect class=\"{}\" x=\"{x:.2}%\" y=\"6\" width=\"4\" height=\"16\" rx=\"2\"/></g>", when::clock(h.at), esc(&row(h, lang)), if lead { "lead" } else { "queue" });
                }
            }
            let _ = writeln!(o, "</svg><b>{}</b></div>", on.len());
        }
        o.push_str("<div class=\"day hours\"><span></span><p>");
        for t in [0, 6, 12, 18, 24] {
            let _ = write!(o, "<span>{}</span>", match lang { Lang::Zh => format!("{t} 点"), Lang::En => format!("{t}:00") });
        }
        o.push_str("</p><b></b></div>\n</div>\n");
        if let Some((name, ..)) = &top {
            let _ = writeln!(
                o,
                "<p class=\"key\"><i class=\"lead\"></i>{}<i class=\"queue\"></i>{}</p>",
                esc(name),
                lang.pick("别的原因", "anything else")
            );
        }
        o.push_str("</div>\n");
    }
    o.push_str("</section>\n");
}

// ---------------------------------------------------------------- the history

/// "微信 1.2 秒，OneDrive 占着东西没放手"
fn row(h: &Hiccup, lang: Lang) -> String {
    let v = words::victim(h, lang).unwrap_or_else(|| lang.pick("整个电脑", "The whole computer").into());
    format!("{v} {}{}{}", when::took(h.verdict.took, lang), lang.pick("，", ", "), blame(h, lang))
}

fn blame(h: &Hiccup, lang: Lang) -> String {
    match words::actor(h, lang) {
        None => lang.pick("没查清是谁干的", "not known who did it").into(),
        Some(a) => match lang {
            Lang::Zh => words::spaced(&format!("{a}{}", words::did_by(h, lang))),
            Lang::En => format!("{a} {}", words::did_by(h, lang)),
        },
    }
}

fn past(o: &mut String, all: &[&Hiccup], now: i64, lang: Lang) {
    let today = when::day_of(now);
    let _ = write!(o, "<section class=\"past\">\n<h2>{}</h2>\n", lang.pick("以前的记录", "Earlier freezes"));
    let mut rest = all;
    let mut newest = true;
    while let Some(h) = rest.first() {
        let day = when::day_of(h.at);
        let n = rest.iter().take_while(|x| when::day_of(x.at) == day).count();
        let (now_day, later) = rest.split_at(n);
        let sum = now_day.iter().fold(0u64, |s, h| s.saturating_add(h.verdict.took));
        let open = if newest && n <= 12 { " open" } else { "" };
        let _ = writeln!(
            o,
            "<details{open}><summary><b>{}</b> <span>{}{}{}</span></summary>\n<ul>",
            when::day_said(day, today, lang),
            times(n, lang),
            lang.pick("，一共 ", ", "),
            when::took(sum, lang),
        );
        for h in now_day {
            let v = words::victim(h, lang).unwrap_or_else(|| lang.pick("整个电脑", "The whole computer").into());
            let _ = writeln!(
                o,
                "<li><time>{}</time><b>{}</b><span class=\"t\">{}</span><span class=\"w\">{}</span></li>",
                when::clock(h.at),
                esc(&v),
                when::took(h.verdict.took, lang),
                esc(&blame(h, lang))
            );
        }
        o.push_str("</ul></details>\n");
        rest = later;
        newest = false;
    }
    o.push_str("</section>\n");
}
