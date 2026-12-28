//! One HTML file that works without a network: the last freeze told as a replay, the past week as a road sign, the history.
use crate::lang::{count, join, part, say, starting, text};
use crate::when::{self, DAY};
use crate::{advice, names, words, Act, Hiccup, Lang, Report, State, Unrecorded, Watch, PRODUCT};
use lagcam_core::model::{Culprit, How, Link, Sure, Verdict};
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

/// A text of the language file, fit for the page.
fn t(lang: Lang, key: &str) -> String {
    esc(text(lang, key))
}

/// A number as `count` wants it.
fn tenths(n: usize) -> u64 {
    n as u64 * 10
}

/// The whole file. Any order of history, any content.
pub fn render(r: &Report) -> String {
    render_with(r, &Watch::default())
}

pub fn render_with(r: &Report, w: &Watch) -> String {
    let lang = r.lang;
    let mut all: Vec<&Hiccup> = r.history.iter().collect();
    all.sort_by_key(|h| std::cmp::Reverse(h.at));
    // Clocks can be set back.
    let since = w.since.filter(|s| *s <= r.now);
    // One that we did not look into says little. If one shortly before it was looked into, that one stands at the top; the list has both.
    let first = all.first().map(|new| *all.iter().find(|h| !h.unrecorded.spared() && new.at - h.at < 600).unwrap_or(new));
    let title = first.map_or_else(|| quiet_title(r.now, since, w.state, lang), |h| words::headline_at(h, r.now, lang));
    let mut o = String::with_capacity(16_384 + all.len() * 200);
    let _ = write!(
        o,
        "<!DOCTYPE html>\n<html lang=\"{}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:\">\n<meta name=\"referrer\" content=\"no-referrer\">\n<title>{} – {PRODUCT}</title>\n<style>{STYLE}</style>\n</head>\n<body>\n<main>\n",
        lang.code(),
        esc(&title),
    );
    if w.example {
        let _ = writeln!(o, "<p class=\"mark-example\">{}</p>", t(lang, "page.example"));
    }
    match first {
        Some(h) => {
            stopped(&mut o, w.state, lang);
            last(&mut o, h, r.now, w.state, lang);
        }
        None => quiet(&mut o, r.now, since, w.state, lang),
    }
    if !all.is_empty() {
        week(&mut o, &all, r.now, since, w.example, lang);
        past(&mut o, &all, r.now, lang);
    }
    let day = when::day_name(when::day_of(r.now), when::day_of(r.now), lang);
    let _ = write!(
        o,
        "</main>\n<footer><p>{}</p></footer>\n<script>{SCRIPT}</script>\n</body>\n</html>\n",
        esc(&say(lang, "page.footer", &[("product", PRODUCT), ("day", &day), ("clock", &when::clock(r.now))])),
    );
    o
}

// ---------------------------------------------------------------- nothing to tell

/// Whole days since we were installed.
fn days_since(now: i64, since: Option<i64>) -> i64 {
    since.map_or(0, |s| when::day_of(now).saturating_sub(when::day_of(s)))
}

fn quiet_title(now: i64, since: Option<i64>, state: State, lang: Lang) -> String {
    match (state, days_since(now, since)) {
        (State::Paused, _) => text(lang, "quiet.paused").into(),
        (State::Broken, _) => text(lang, "quiet.broken").into(),
        (_, ..=0) => text(lang, "quiet.new").into(),
        (_, 1) => text(lang, "quiet.yesterday").into(),
        (_, n) => count(lang, "quiet.days", tenths(n as usize), &[]),
    }
}

/// What we do not see. Silence must not pass for proof that all is well.
fn limits(lang: Lang) -> String {
    t(lang, "quiet.limits")
}

/// Paused and broken must not look like good news.
fn stopped(o: &mut String, state: State, lang: Lang) {
    let text = match state {
        State::Watching => return,
        State::Paused => t(lang, "stopped.paused"),
        State::Broken => t(lang, "stopped.broken"),
    };
    let _ = writeln!(o, "<p class=\"stopped\">{text}</p>");
}

/// The history is empty: just installed, a good day, a good week, or not recording.
fn quiet(o: &mut String, now: i64, since: Option<i64>, state: State, lang: Lang) {
    let days = days_since(now, since);
    let _ = write!(o, "<section class=\"last\">\n<h1>{}</h1>\n", quiet_title(now, since, state, lang));
    stopped(o, state, lang);
    let started = since.map(|s| when::day_name(when::day_of(s), when::day_of(now), lang)).unwrap_or_default();
    if state == State::Watching {
        let _ = writeln!(o, "<p class=\"why\">{}</p>", match days {
            0 => t(lang, "quiet.new_text"),
            _ => esc(&say(lang, "quiet.days_text", &[("day", &started)])),
        });
    }
    if state == State::Watching && days > 0 {
        let _ = writeln!(o, "<figure class=\"road\"><svg class=\"replay\" height=\"96\" role=\"img\" aria-label=\"{0}\"><line class=\"mark\" x1=\"0\" x2=\"100%\" y1=\"32\" y2=\"32\"/><line class=\"mark\" x1=\"0\" x2=\"100%\" y1=\"64\" y2=\"64\"/><text class=\"clear\" x=\"50%\" y=\"55\">{0}</text></svg></figure>\n<p class=\"limits\">{1}</p>", t(lang, "quiet.road"), limits(lang));
    }
    if days == 0 {
        let facts = [
            ("fact.when", "fact.when_text"),
            ("fact.limits", "quiet.limits"),
            ("fact.where", "fact.where_text"),
            ("fact.icon", "fact.icon_text"),
        ];
        let _ = writeln!(o, "<dl class=\"facts\">");
        for (a, b) in facts {
            let _ = writeln!(o, "<div><dt>{}</dt><dd>{}</dd></div>", t(lang, a), t(lang, b));
        }
        o.push_str("</dl>\n");
    }
    o.push_str("</section>\n");
    // Folded away once it is no longer new.
    let ask = t(lang, "sample.title");
    let _ = match days {
        0 => writeln!(o, "<section id=\"advice\" class=\"sample\">\n<h2>{ask}</h2>"),
        _ => writeln!(o, "<details id=\"advice\" class=\"sample\">\n<summary>{ask}</summary>"),
    };
    let h = sample(now, lang);
    let _ = write!(
        o,
        "<p class=\"mark-example\">{}</p>\n<h3>{}</h3>\n<p class=\"why\">{}</p>\n",
        t(lang, "sample.mark"),
        esc(&words::headline_now(&h, lang)),
        esc(&words::explain(&h, lang)),
    );
    replay(o, &h, lang);
    o.push_str(if days == 0 { "</section>\n" } else { "</details>\n" });
}

/// No real product is accused in an example.
fn sample(now: i64, lang: Lang) -> Hiccup {
    let [a, b, c] = ["sample.chat", "sample.keyboard", "sample.drive"].map(|k| text(lang, k));
    let link = |who: &str, on: &str, how, ms: u64| Link { who: who.into(), on: on.into(), how, took: ms * 1_000_000 };
    Hiccup {
        at: now,
        victim: a.into(),
        complete: true,
        unrecorded: Default::default(),
        verdict: Verdict {
            culprit: Culprit::Program { name: c.into(), pid: 0 },
            how: How::HeldLock,
            sure: Sure::Certain,
            chain: vec![link(a, b, How::SlowAnswer, 1100), link(b, c, How::HeldLock, 900)],
            shares: vec![],
            took: 1_200_000_000,
        },
    }
}

// ---------------------------------------------------------------- the last freeze

const LANE: usize = 84;

struct Lane {
    name: String,
    status: String,
    /// As exactly as it is written next to the bar.
    took: u64,
    /// The one who did it: yellow, with a warning sign.
    lead: bool,
    unknown: bool,
}

/// Who waited for whom, from the frozen program to the culprit.
fn lanes(h: &Hiccup, lang: Lang) -> Vec<Lane> {
    let v = &h.verdict;
    let me = words::frozen(h, lang);
    let lane = |name: String, status: String, took: u64| Lane { name: starting(lang, &name), status, took: when::shown(took.min(v.took)), lead: false, unknown: false };
    if words::sure(h) == Sure::Unsure {
        return vec![
            lane(me, text(lang, "bar.stood_still").into(), v.took),
            Lane { unknown: true, ..lane(text(lang, "bar.somebody").into(), text(lang, "bar.no_proof").into(), v.took) },
        ];
    }
    if words::is_itself(h) {
        return vec![Lane { lead: true, ..lane(me, words::did_by(h, lang).into(), v.took) }];
    }
    let who = words::actor(h, lang).unwrap_or_default();
    let mid = words::between(h);
    // How much of the freeze went through each one: the link that ends at it.
    let took_into = |raw: &str| v.chain.iter().find(|l| l.on == raw).map(|l| l.took);
    let names: Vec<String> = mid.iter().map(|m| names::anyone(m, lang)).chain([who.clone()]).collect();
    let mut out = Vec::new();
    for (i, on) in names.iter().enumerate() {
        let last = i + 1 == names.len();
        let status = match v.how {
            How::TookProcessor if last => text(lang, "bar.no_turn").to_string(),
            How::FloodedDisk if last => text(lang, "bar.disk_line").to_string(),
            _ => part(lang, "bar.waited", &[("program", on)]),
        };
        out.push(match i {
            0 => lane(me.clone(), status, v.took),
            _ => lane(names[i - 1].clone(), status, took_into(mid[i - 1]).unwrap_or(v.took)),
        });
    }
    let took = v.chain.last().map_or(v.took, |l| l.took);
    out.push(Lane { lead: true, ..lane(who, words::did_by(h, lang).into(), took) });
    if out.len() > 6 {
        // Too many to read: keep both ends.
        let n = out.len() - 5;
        let more = count(lang, "bar.more", tenths(n), &[]);
        let took = out[2].took;
        out.splice(2..2 + n, [lane(more, text(lang, "bar.each").into(), took)]);
    }
    out
}

fn last(o: &mut String, h: &Hiccup, now: i64, state: State, lang: Lang) {
    let v = &h.verdict;
    let (day, clock) = (when::day_said(when::day_of(h.at), when::day_of(now), lang), when::clock(h.at));
    let sure = match (h.complete, h.unrecorded) {
        (false, Unrecorded::NoRoom) if words::sure(h) > Sure::Unsure => text(lang, "sureness.no_room"),
        (false, Unrecorded::Recorded) => text(lang, "sureness.gaps"),
        _ => words::sureness(h, lang),
    };
    // Good news belongs here too, as far as we know.
    let since = match when::day_of(now).saturating_sub(when::day_of(h.at)) {
        _ if h.unrecorded == Unrecorded::NoRoom && words::sure(h) > Sure::Unsure => text(lang, "next.no_room"),
        1.. if state == State::Watching => text(lang, "page.none_since"),
        _ => "",
    };
    let _ = write!(
        o,
        "<section class=\"last\">\n<h1>{}</h1>\n<p class=\"why\">{}</p>\n<p class=\"sure\">{}</p>\n",
        esc(&words::headline_at(h, now, lang)),
        esc(&words::explain(h, lang)),
        esc(&join(lang, &say(lang, "page.when", &[("day", &day), ("clock", &clock), ("sureness", sure)]), since)),
    );
    replay(o, h, lang);
    if words::sure(h) == Sure::Unsure {
        known(o, h, lang);
    }
    let tips = advice::advice(h, lang);
    if !tips.is_empty() {
        let _ = write!(o, "<section id=\"advice\">\n<h2>{}</h2>\n<ul class=\"tips\">\n", t(lang, "page.advice"));
        for tip in tips {
            let _ = write!(o, "<li><p>{}</p><p class=\"links\">", esc(&tip.text));
            if let Some(Act::OpenSettings(uri)) = tip.act {
                let _ = write!(o, "<a class=\"button\" href=\"{}\">{}</a> ", esc(uri), esc(advice::act_label(&Act::OpenSettings(uri), lang)));
            }
            let _ = writeln!(o, "<a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">{}</a></p></li>", esc(tip.url), esc(tip.source));
        }
        o.push_str("</ul>\n</section>\n");
    }
    if words::sure(h) != Sure::Unsure {
        let _ = write!(o, "<details class=\"raw\">\n<summary>{}</summary>\n<pre>", t(lang, "page.experts"));
        let _ = writeln!(o, "{}  {:?}  {:?}  {} ms", esc(&names::shorten(&format!("{:?}", v.culprit), 120)), v.how, v.sure, v.took / 1_000_000);
        let name = |raw: &str| esc(&names::shorten(&names::clean(raw), 60));
        for l in v.chain.iter().take(32) {
            let _ = writeln!(o, "{:>8.1} ms  {} → {}  {:?}", l.took as f64 / 1e6, name(&l.who), name(&l.on), l.how);
        }
        for (c, t) in v.shares.iter().take(12) {
            let _ = writeln!(o, "{:>8.1} %   {}", 100.0 * *t as f64 / v.took.max(1) as f64, esc(&names::shorten(&format!("{c:?}"), 90)));
        }
        o.push_str("</pre>\n</details>\n");
    }
    o.push_str("</section>\n");
}

/// "Not sure" still says everything we know, what is missing, and what happens next.
fn known(o: &mut String, h: &Hiccup, lang: Lang) {
    let mut sure = say(lang, "known.stopped", &[("program", &words::frozen(h, lang)), ("time", &when::took(h.verdict.took, lang))]);
    if let Some(clue) = words::seen(h.verdict.how, lang) {
        sure = join(lang, &sure, &say(lang, "known.clue", &[("clue", clue)]));
    }
    let gap = match h.complete {
        true => "",
        false if h.unrecorded.spared() => text(lang, "open.spared"),
        false => text(lang, if h.unrecorded == Unrecorded::NoRoom { "open.no_room" } else { "open.gap" }),
    };
    let next = text(lang, &format!("next.{}", h.unrecorded.key().unwrap_or("text")));
    let open = if h.unrecorded.spared() { gap.into() } else { join(lang, words::missing(h.verdict.how, lang), gap) };
    let _ = writeln!(o, "<dl class=\"facts\">");
    for (title, b) in [("known.title", sure.as_str()), ("open.title", open.as_str()), ("next.title", next)] {
        let _ = writeln!(o, "<div><dt>{}</dt><dd>{}</dd></div>", t(lang, title), esc(b));
    }
    o.push_str("</dl>\n");
}

/// One text, or a long one for wide windows and a short one (at `narrow_x`) for narrow ones.
#[allow(clippy::too_many_arguments)]
fn svg_text(o: &mut String, class: &str, x: &str, dx: usize, y: usize, long: &str, short: &str, narrow_x: Option<&str>) {
    if long == short && narrow_x.is_none() {
        let _ = writeln!(o, "<text class=\"{class}\" x=\"{x}\" dx=\"{dx}\" y=\"{y}\">{}</text>", esc(long));
        return;
    }
    let _ = writeln!(o, "<text class=\"{class} wide\" x=\"{x}\" dx=\"{dx}\" y=\"{y}\">{}</text>", esc(long));
    let class = if narrow_x.is_some() { class.trim_end_matches(" end") } else { class };
    let _ = writeln!(o, "<text class=\"{class} narrow\" x=\"{}\" dx=\"{dx}\" y=\"{y}\">{}</text>", narrow_x.unwrap_or(x), esc(short));
}

fn replay(o: &mut String, h: &Hiccup, lang: Lang) {
    let lanes = lanes(h, lang);
    let total = when::shown(h.verdict.took).max(1) as f64;
    // Real speed up to 4 seconds; longer ones are shown faster.
    let secs = (total / 1e9).clamp(0.3, 4.0);
    let height = lanes.len() * LANE + 26;
    let spoken: Vec<String> = lanes.iter().map(|l| format!("{} {} {}", l.name, l.status, when::took(l.took, lang))).collect();
    let _ = write!(o, "<figure class=\"road\">\n<svg class=\"replay\" height=\"{height}\" role=\"img\" aria-label=\"{}\">\n", esc(&spoken.join(&join(lang, text(lang, "bar.separator"), "\u{1}").replace('\u{1}', ""))));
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
        let took = when::took_short(l.took, lang);
        // A window 360 points wide leaves 286 for the drawing, one of 320 (or a page zoomed to 400%) 246. Text that does not fit there gets a short twin; the style sheet picks one.
        let room = (234 - indent as i64 - 9 * names::width(&took) as i64).max(80) as usize / 10;
        svg_text(o, "name", "0", indent, y + 27, &l.name, &names::shorten(&l.name, room), None);
        let _ = writeln!(o, "<text class=\"took\" x=\"100%\" y=\"{}\">{}</text>", y + 27, esc(&took));
        let class = if l.unknown { "unknown" } else if l.lead { "lead" } else { "queue" };
        let _ = writeln!(
            o,
            "<rect class=\"bar {class}\" x=\"{x:.2}%\" y=\"{}\" width=\"{:.2}%\" height=\"16\" rx=\"4\" style=\"animation-delay:{:.2}s;animation-duration:{:.2}s\"><title>{} {}</title></rect>",
            y + 38,
            100.0 * share,
            secs * (1.0 - share),
            secs * share,
            esc(&l.name),
            esc(&took),
        );
        // Below the start of its bar, or flush right when there is no room to the right of it.
        let (tx, class) = if x > 45.0 { (100.0, "status end") } else { (x, "status") };
        let fits = names::width(&l.status) as f64 * 8.2 < if x > 45.0 { 246.0 } else { 246.0 * share };
        let short = if fits { l.status.clone() } else { names::shorten(&l.status, 31) };
        svg_text(o, class, &format!("{tx:.2}%"), 0, y + 72, &l.status, &short, (!fits).then_some("0"));
    }
    let y = lanes.len() * LANE;
    let _ = write!(
        o,
        "<line class=\"kerb\" x1=\"0\" x2=\"100%\" y1=\"{y}\" y2=\"{y}\"/><text class=\"end0\" x=\"0\" y=\"{}\">{}</text><text class=\"end1\" x=\"100%\" y=\"{}\">{}</text>\n</svg>\n",
        y + 20,
        t(lang, "bar.froze"),
        y + 20,
        t(lang, "bar.moved"),
    );
    let note = if lanes.len() > 1 && !lanes.iter().any(|l| l.unknown) { t(lang, "bar.help") } else { String::new() };
    let again = t(lang, if total <= 4e9 { "bar.replay_real" } else { "bar.replay" });
    let _ = write!(o, "<figcaption><span>{note}</span><button type=\"button\" id=\"again\" hidden>{again}</button></figcaption>\n</figure>\n");
}

// ---------------------------------------------------------------- the past week

struct Rank {
    name: String,
    n: usize,
    program: bool,
    /// It came from inside the program: that is no accusation of it.
    inside: bool,
    private: bool,
}

/// A program we do not know: its file name may tell where the user works or what they do.
fn is_private(h: &Hiccup) -> bool {
    match &h.verdict.culprit {
        Culprit::Program { name, .. } => !names::known(name),
        Culprit::Itself => !names::known(&h.victim),
        Culprit::AddOn { module } => !names::known(module),
        _ => false,
    }
}

fn times(n: usize, lang: Lang) -> String {
    count(lang, "times", tenths(n), &[])
}

fn week(o: &mut String, all: &[&Hiccup], now: i64, since: Option<i64>, example: bool, lang: Lang) {
    let today = when::day_of(now);
    // Installed less than a week ago: no claims about the days before. (A freeze from before that: the date of installing is wrong.)
    let oldest = all.last().map_or(today, |h| when::day_of(h.at));
    let start = since.map_or(i64::MIN, when::day_of).min(oldest);
    let first = today.saturating_sub(6).max(start);
    let whole = first > start || start <= today.saturating_sub(6);
    let days: Vec<&Hiccup> = all.iter().copied().filter(|h| (first..=today).contains(&when::day_of(h.at))).collect();
    let total = days.len();
    if total == 1 {
        return; // The top of the page has just told it.
    }
    // Several programs with one friendly name count as one.
    let mut ranks: Vec<Rank> = Vec::new();
    let mut unsure = 0;
    for h in &days {
        match words::suspect(h, lang) {
            None => unsure += 1,
            Some(s) => match ranks.iter_mut().find(|r| r.name == s) {
                Some(r) => r.n += 1,
                None => ranks.push(Rank { name: s, n: 1, program: words::suspect_is_program(h), inside: words::is_itself(h), private: is_private(h) }),
            },
        }
    }
    ranks.sort_by(|a, b| b.n.cmp(&a.n).then_with(|| a.name.cmp(&b.name)));
    let top = ranks.first().filter(|r| r.n >= 2);
    let inside = top.is_some_and(|t| t.inside && t.program);

    let _ = write!(o, "<section class=\"week\">\n<div class=\"share\">\n<div class=\"sign\" id=\"sign\">\n<div class=\"plate\">\n<h2>{}</h2>\n", esc(&match total {
        0 => text(lang, "week.none").to_string(),
        n if whole => count(lang, "week.count", tenths(n), &[]),
        n if first == today => count(lang, "week.today", tenths(n), &[]),
        n => count(lang, "week.days", tenths(n), &[("days", &(today - first + 1).to_string())]),
    }));
    let line = match top.map(|t| (t.n, t.program && !t.inside)) {
        _ if total == 0 => None,
        _ if total > 1 && unsure * 2 > total => Some(text(lang, "week.mostly_unknown").to_string()),
        Some((n, true)) if n == total => Some(text(lang, "week.all_one_program").into()),
        Some((n, true)) => Some(count(lang, "week.one_program", tenths(n), &[])),
        Some((n, _)) => Some(count(lang, if inside { "week.one_inside" } else { "week.one_reason" }, tenths(n), &[])),
        None => None,
    };
    if let Some(l) = line {
        let _ = writeln!(o, "<p class=\"line\">{}</p>", esc(&l));
    }
    let some = t(lang, "week.some_program");
    if total > 0 {
        o.push_str("<ol>\n");
        for r in ranks.iter().take(5) {
            let (name, n) = (esc(&starting(lang, &r.name)), esc(&times(r.n, lang)));
            // `aria-pressed`: hidden. The other name of the button waits in `data-other`.
            let _ = match (r.program, r.private) {
                (false, _) => writeln!(o, "<li><span>{name}</span><span>{n}</span></li>"),
                (true, false) => writeln!(o, "<li><button type=\"button\" class=\"who\" aria-pressed=\"false\" data-other=\"{some}\">{name}</button><span>{n}</span></li>"),
                (true, true) => writeln!(o, "<li><button type=\"button\" class=\"who\" aria-pressed=\"true\" data-other=\"{name}\">{some}</button><span>{n}</span></li>"),
            };
        }
        let rest: usize = ranks.iter().skip(5).map(|r| r.n).sum();
        for (n, key) in [(rest, "week.others"), (unsure, "week.unknown")] {
            if n > 0 {
                let _ = writeln!(o, "<li class=\"dim\"><span>{}</span><span>{}</span></li>", t(lang, key), esc(&times(n, lang)));
            }
        }
        o.push_str("</ol>\n");
    }
    let sum = days.iter().fold(0u64, |s, h| s.saturating_add(h.verdict.took));
    let (a, b) = (when::day_name(first, today, lang), when::day_name(today, today, lang));
    let _ = write!(
        o,
        "<p class=\"foot\"><span>{}</span><span>{}</span></p>\n</div>\n</div>\n",
        esc(&match total {
            0 => say(lang, "week.dates", &[("from", &a), ("to", &b)]),
            _ => say(lang, "week.dates_waited", &[("from", &a), ("to", &b), ("time", &when::took(sum, lang))]),
        }),
        if example { esc(&say(lang, "week.example", &[("product", PRODUCT)])) } else { PRODUCT.into() },
    );
    if total > 0 {
        let _ = writeln!(
            o,
            "<p class=\"tools\"><button type=\"button\" id=\"save\" hidden data-file=\"{}\">{}</button><span id=\"hint\" hidden>{}</span></p>",
            t(lang, "week.file"),
            t(lang, "week.save"),
            t(lang, if ranks.iter().take(5).any(|r| r.program && r.private) { "week.hint_hidden" } else { "week.hint" }),
        );
    }
    o.push_str("</div>\n");

    // Fewer than five show no pattern.
    if total >= 5 {
        let _ = write!(o, "<div class=\"days\">\n<h2>{}</h2>\n<div class=\"road\">\n", t(lang, "week.hours"));
        for d in (first..=today).rev() {
            let on: Vec<&&Hiccup> = days.iter().filter(|h| when::day_of(h.at) == d).collect();
            let name = esc(&say(lang, "week.weekday", &[("weekday", when::weekday_name(d, lang)), ("day", &when::date(d).2.to_string())]));
            let _ = write!(o, "<div class=\"day\"><span>{name}</span><svg height=\"30\" role=\"img\" aria-label=\"{}\"><line class=\"mark\" x1=\"0\" x2=\"100%\" y1=\"29\" y2=\"29\"/>", esc(&times(on.len(), lang)));
            // The yellow ones last, so that nothing covers them.
            for lead in [false, true] {
                for h in on.iter().filter(|h| (top.is_some() && words::suspect(h, lang) == top.map(|t| t.name.clone())) == lead) {
                    let x = 100.0 * h.at.rem_euclid(DAY) as f64 / DAY as f64;
                    let _ = write!(o, "<g><title>{} {}</title><rect class=\"hit\" x=\"{x:.2}%\" y=\"0\" width=\"16\" height=\"30\"/><rect class=\"{}\" x=\"{x:.2}%\" y=\"6\" width=\"4\" height=\"16\" rx=\"2\"/></g>", when::clock(h.at), esc(&row(h, lang)), if lead { "lead" } else { "queue" });
                }
            }
            let _ = writeln!(o, "</svg><b>{}</b></div>", on.len());
        }
        o.push_str("<div class=\"day hours\"><span></span><p>");
        for hour in [0, 6, 12, 18, 24] {
            let _ = write!(o, "<span>{}</span>", esc(&say(lang, "week.hour", &[("hour", &hour.to_string())])));
        }
        o.push_str("</p><b></b></div>\n</div>\n");
        if let Some(Rank { name, .. }) = top {
            let _ = writeln!(
                o,
                "<p class=\"key\"><i class=\"lead\"></i>{}<i class=\"queue\"></i>{}</p>",
                esc(&starting(lang, name)),
                t(lang, "week.other_reason")
            );
        }
        o.push_str("</div>\n");
    }
    o.push_str("</section>\n");
}

// ---------------------------------------------------------------- the history

/// "微信 1.2 秒，OneDrive 占着东西没放手"
fn row(h: &Hiccup, lang: Lang) -> String {
    say(lang, "list.row", &[("program", &words::frozen(h, lang)), ("time", &when::took_short(h.verdict.took, lang)), ("what", &blame(h, lang))])
}

fn blame(h: &Hiccup, lang: Lang) -> String {
    let clue = h.unrecorded.key().map(|k| text(lang, &format!("clue.{k}"))).or_else(|| words::seen(h.verdict.how, lang));
    words::who_did(h, lang).unwrap_or_else(|| match clue {
        None => text(lang, "list.unclear").into(),
        Some(clue) => say(lang, "list.unclear_clue", &[("clue", clue)]),
    })
}

fn past(o: &mut String, all: &[&Hiccup], now: i64, lang: Lang) {
    let today = when::day_of(now);
    let _ = write!(o, "<section class=\"past\">\n<h2>{}</h2>\n", t(lang, "list.title"));
    let mut rest = all;
    let mut shown = 0;
    while let Some(h) = rest.first() {
        if shown == 7 {
            let days = rest.chunk_by(|a, b| when::day_of(a.at) == when::day_of(b.at)).count();
            let more = esc(&count(lang, "list.earlier", tenths(days), &[]));
            let _ = writeln!(o, "<details class=\"older\"><summary><b>{more}</b> <span>{}</span></summary>", esc(&times(rest.len(), lang)));
        }
        let day = when::day_of(h.at);
        let n = rest.iter().take_while(|x| when::day_of(x.at) == day).count();
        let (now_day, later) = rest.split_at(n);
        let sum = now_day.iter().fold(0u64, |s, h| s.saturating_add(h.verdict.took));
        // Those we did not look into come in rows, and there is nothing to say about any of them: one line with their number.
        let rows = || now_day.chunk_by(|a, b| a.unrecorded.spared() && a.unrecorded == b.unrecorded);
        let open = if shown == 0 && rows().count() <= 12 { " open" } else { "" };
        let _ = writeln!(
            o,
            "<details{open}><summary><b>{}</b> <span>{}</span></summary>\n<ul>",
            esc(&when::day_said(day, today, lang)),
            esc(&say(lang, "list.day", &[("times", &times(n, lang)), ("time", &when::took(sum, lang))])),
        );
        for row in rows() {
            let h = row[0];
            let mut names: Vec<_> = Vec::new();
            for name in row.iter().map(|h| words::frozen(h, lang)) {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            let more = if names.len() > 3 { ", …" } else { "" };
            let v = starting(lang, &(names[..names.len().min(3)].join(", ") + more));
            let sum = when::took_short(row.iter().fold(0, |s, h| s.saturating_add(h.verdict.took)), lang);
            let took = if row.len() == 1 { sum } else { say(lang, "list.day", &[("times", &times(row.len(), lang)), ("time", &sum)]) };
            let _ = writeln!(
                o,
                "<li><time>{}</time><b>{}</b><span class=\"t{}\">{}</span><span class=\"w\">{}</span></li>",
                when::clock(h.at),
                esc(&v),
                if row.len() == 1 { "" } else { " many" },
                esc(&took),
                esc(&blame(h, lang))
            );
        }
        o.push_str("</ul></details>\n");
        rest = later;
        shown += 1;
    }
    if shown > 7 {
        o.push_str("</details>\n");
    }
    o.push_str("</section>\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::tests::{all, hiccup, program, LONG};

    const NOW: i64 = 1_798_295_581;

    fn page(history: &[Hiccup], lang: Lang) -> String {
        render(&Report { history, now: NOW, lang })
    }

    /// The page without the parts that are always the same.
    fn told(history: &[Hiccup], lang: Lang) -> String {
        page(history, lang).replace(STYLE, "").replace(SCRIPT, "")
    }

    #[test]
    fn what_was_not_looked_into_is_said_with_the_reason_in_one_line() {
        let at = |ago, h: Hiccup| Hiccup { at: NOW - ago, ..h };
        let spared = |ago, victim: &str, unrecorded| at(ago, Hiccup { complete: false, unrecorded, ..hiccup(victim, Culprit::Unknown, How::Unknown, Sure::Unsure, &[]) });
        let known = |ago| at(ago, hiccup("WeChat.exe", program("OneDrive.exe"), How::HeldLock, Sure::Certain, &[]));
        let mut all: Vec<_> = (0..20).map(|i| spared(60 + i, if i % 2 == 0 { "freeze.exe" } else { "chrome.exe" }, Unrecorded::Memory)).collect();
        all.push(known(90));
        all.extend([spared(100, "freeze.exe", Unrecorded::Disk), spared(101, "freeze.exe", Unrecorded::Often)]);
        for lang in Lang::all() {
            let has = |html: &str, key: &str| html.contains(&*esc(text(lang, key)));
            let html = told(&all, lang);
            well_formed(&html);
            assert_eq!(html.matches("<li><time>").count(), 4, "twenty of one kind, one looked into, one and one: {html}");
            for key in ["clue.spared_memory", "clue.spared_disk", "clue.spared_often"] {
                assert!(has(&html, key), "{key}");
            }
            assert!(html.contains(&*esc(&times(20, lang))));
            assert!(html.contains(&*esc(&words::explain(&all[20], lang))) && !has(&html, "unsure.spared_memory"), "the one with an answer stands on top");
            // Nothing with an answer within ten minutes: the reason stands on top, with what to do.
            let html = told(&[all[0].clone(), known(60 + 601)], lang);
            for key in ["unsure.spared_memory", "open.spared", "next.spared_memory"] {
                assert!(has(&html, key), "{key}: {html}");
            }
            assert!(!has(&html, "next.text"));
        }
    }

    /// Every tag is closed in the right order, and no stray `<` or `&` came through.
    fn well_formed(html: &str) {
        let mut open: Vec<&str> = vec![];
        let mut rest = html;
        while let Some(i) = rest.find('<') {
            let end = i + rest[i..].find('>').expect("a tag that never ends");
            let tag = &rest[i + 1..end];
            let name = tag.trim_start_matches('/').split([' ', '\n']).next().unwrap();
            assert!(name.starts_with("!DOCTYPE") || name.chars().all(|c| c.is_ascii_alphanumeric()) && !name.is_empty(), "<{tag}>");
            assert_eq!(tag.matches('"').count() % 2, 0, "<{tag}>");
            if tag.starts_with('/') {
                assert_eq!(open.pop(), Some(name), "closed too early or too late");
            } else if !(tag.ends_with('/') || name.starts_with('!') || name == "meta") {
                open.push(name);
            }
            rest = &rest[end + 1..];
        }
        assert!(open.is_empty(), "{open:?}");
        for part in html.split('&').skip(1) {
            assert!(["amp;", "lt;", "gt;", "quot;", "#39;"].iter().any(|e| part.starts_with(e)), "&{}", &part[..part.len().min(20)]);
        }
    }

    #[test]
    fn every_combination_becomes_a_sound_page() {
        // Every 11th of 25,200: meets every culprit, way, certainty, victim and chain.
        // Each in English and Chinese and in one of the other languages, which take turns.
        let others: Vec<Lang> = Lang::all().filter(|l| ![Lang::En, Lang::Zh].contains(l)).collect();
        for (i, h) in all().into_iter().step_by(11).enumerate() {
            for lang in [Lang::En, Lang::Zh, others[(i + i / others.len()) % others.len()]] {
                let two = [h.clone(), Hiccup { at: h.at - 90_000, ..h.clone() }];
                let html = told(&two, lang);
                well_formed(&html);
                let main = html.split("<pre>").next().unwrap();
                assert!(!main.contains("NaN") && !main.contains("inf%") && !main.contains("  ") && !main.contains("自己自己"), "{h:?}\n{main}");
                assert!(!main.contains(".exe") && !main.contains("Some(") && !main.contains("><b></b><span"), "{main}");
                assert!(row(&h, lang).len() > 10);
                for l in lanes(&h, lang) {
                    assert!(!l.name.trim().is_empty() && !l.status.trim().is_empty() && l.took <= h.verdict.took, "{h:?}");
                }
            }
        }
    }

    #[test]
    fn nobody_is_named_when_unsure_not_even_in_tooltips() {
        for sure in [Sure::Unsure, Sure::Likely] {
            for lang in Lang::all() {
                let h: Vec<_> = (0..6).map(|i| Hiccup { at: NOW - 60 - i * 3000, ..hiccup("WeChat.exe", program("OneDrive.exe"), How::HeldLock, sure, &["SogouCloud.exe"]) }).collect();
                let html = page(&h, lang);
                let named = html.contains("OneDrive") || html.contains(&names::program("SogouCloud.exe", lang)) || html.contains("SogouCloud");
                assert_eq!(named, sure == Sure::Likely, "{html}");
                assert_eq!(html.contains("id=\"advice\""), sure == Sure::Likely);
            }
        }
    }

    #[test]
    fn names_from_the_computer_stay_text() {
        for bad in ["<script>alert(1)</script>", "\"onload=\"x.exe", "'&amp;<!--.exe", "]]></style><img src=x>", "\u{202e}exe.cod\0\n<b>"] {
            for lang in Lang::all() {
                let mut h = hiccup(bad, program(bad), How::HeldLock, Sure::Certain, &[bad, "Alpha.exe"]);
                h.verdict.shares = vec![(program(bad), 5)];
                let more = [h.clone(), Hiccup { victim: "WeChat.exe".into(), ..h.clone() }, h.clone(), hiccup("", Culprit::Driver { module: bad.into() }, How::DriverHeldCpu, Sure::Certain, &[]), h];
                let html = told(&more, lang);
                well_formed(&html);
                assert!(!html.contains("<img") && !html.contains("<b>\n") && !html.contains("<!--") && !html.contains('\u{202e}') && !html.contains('\0'), "{html}");
                assert_eq!(html.matches("<script>").count(), 1);
            }
        }
    }

    #[test]
    fn the_sign_shows_no_private_names_unless_asked() {
        let secret = r"C:\Users\Alice Example\Clients\Contoso\PayrollContoso.exe";
        let h: Vec<_> = (0..6).map(|i| Hiccup { at: NOW - 60 - i * 3000, ..hiccup("WeChat.exe", program(if i < 4 { secret } else { "OneDrive.exe" }), How::HeldLock, Sure::Certain, &[]) }).collect();
        for lang in Lang::all() {
            let html = page(&h, lang);
            let sign = &html[html.find("id=\"sign\"").unwrap()..html.find("id=\"save\"").unwrap()];
            // What a person sees is outside the tags.
            let seen: String = sign.split('<').map(|t| t.split_once('>').map_or("", |x| x.1)).collect();
            assert!(!seen.contains("Payroll") && !seen.contains("WeChat") && !seen.contains("微信") && seen.contains("OneDrive"), "{seen}");
            assert!(sign.contains("aria-pressed=\"true\" data-other=\"PayrollContoso\""), "{sign}");
            // The folders are not told anywhere for ordinary readers.
            let raw = html.find("<pre>").unwrap()..html.find("</pre>").unwrap();
            assert!(!html[..raw.start].contains("Alice") && !html[raw.end..].contains("Alice"));
        }
    }

    /// "It never goes online" is a promise, so nothing in any page may load anything or send anything by itself.
    #[test]
    fn nothing_is_fetched() {
        // Every program and driver with advice of its own, so that all links are on some page.
        let mut every: Vec<Hiccup> = ["OneDrive.exe", "Dropbox.exe", "GoogleDriveFS.exe", "MsMpEng.exe", "SearchIndexer.exe", "TiWorker.exe", "defrag.exe", "steam.exe", "vmmemWSL", "chrome.exe", "msedge.exe", "other.exe"]
            .into_iter()
            .map(|p| hiccup("WeChat.exe", program(p), How::TookProcessor, Sure::Certain, &[]))
            .chain(["nvlddmkm.sys", "amdkmdag.sys", "igdkmd64.sys", "netwtw10.sys"].into_iter().map(|m| hiccup("", Culprit::Driver { module: m.into() }, How::DriverHeldCpu, Sure::Certain, &[])))
            .collect();
        every.extend(all().into_iter().step_by(97));
        let mut pages: Vec<String> = Vec::new();
        for lang in Lang::all() {
            // Every hiccup is once on top, where the advice with its links is.
            pages.extend(every.iter().map(|h| page(std::slice::from_ref(h), lang)));
            pages.push(page(&every, lang));
            for (state, days, example) in [(State::Watching, 0, false), (State::Watching, 7, true), (State::Paused, 1, false), (State::Broken, 1, false)] {
                pages.push(render_with(&Report { history: &[], now: NOW, lang }, &Watch { since: Some(NOW - days * DAY), state, example }));
            }
        }
        let mut hosts = std::collections::BTreeSet::new();
        for html in &pages {
            // The browser itself refuses everything that is not in the file.
            let rule = html.split("Content-Security-Policy\" content=\"").nth(1).unwrap().split('"').next().unwrap();
            assert!(rule.starts_with("default-src 'none'") && !rule.contains("http") && !rule.contains('*') && !rule.contains("connect-src"), "{rule}");
            // An address stands only in a link that a person has to click, and only the advice has any.
            for link in html.split("https://").skip(1) {
                hosts.insert(link.split(['/', '"']).next().unwrap().to_string());
            }
            for a in html.split("<a ").skip(1) {
                assert!(!a.split('>').next().unwrap().contains("ping"));
            }
            for part in html.split("http").skip(1) {
                assert!(part.starts_with("-equiv") || part.starts_with("s://") || part.starts_with("://www.w3.org/2000/svg"), "{}", &part[..30]);
            }
            // Addresses only where a person has to click.
            assert_eq!(html.matches("https://").count(), html.matches("href=\"https://").count());
            assert_eq!(html.matches("url(").count(), html.matches("url(#").count());
            for word in [
                "src=", "srcset", "@import", "@font-face", "<link", "<iframe", "<img", "<form", "<object", "<embed", "<base", "\"refresh\"", "fetch(", "XMLHttp", "WebSocket", "EventSource",
                "sendBeacon", "RTCPeer", "import(", "importScripts", "Worker(", "window.open", "location", "localStorage", "indexedDB", "cookie",
            ] {
                assert!(!html.contains(word), "{word}");
            }
        }
        assert!(hosts.len() > 5 && hosts.iter().all(|h| !h.is_empty()), "{hosts:?}");
        println!("{} pages, links to {hosts:?}", pages.len());
    }

    #[test]
    fn from_nothing_to_very_much() {
        for lang in [Lang::Zh, Lang::En] {
            let empty = told(&[], lang);
            well_formed(&empty);
            assert!(empty.contains(lang.pick("开始替你留意了", "We are watching now")) && !empty.contains("id=\"sign\""));
            let one = [hiccup("WeChat.exe", program("OneDrive.exe"), How::HeldLock, Sure::Certain, &[])];
            assert!(!told(&one, lang).contains("id=\"sign\""));
            let old = [Hiccup { at: NOW - 40 * DAY, ..one[0].clone() }];
            assert!(told(&old, lang).contains(lang.pick("最近一周没发现卡顿", "No freezes noticed in the past week")));
            let many: Vec<_> = (0..500).map(|i| Hiccup { at: NOW - i * 5000, ..one[0].clone() }).collect();
            let html = page(&many, lang);
            well_formed(&told(&many, lang));
            assert_eq!(html.matches("<time>").count(), 500);
            assert!(html.len() < 200_000, "{}", html.len());
            // Clocks can be wrong and files can be damaged.
            for at in [i64::MIN, -1, 0, i64::MAX] {
                for took in [0, 1, u64::MAX] {
                    let mut h = one[0].clone();
                    h.at = at;
                    h.verdict.took = took;
                    well_formed(&told(&[h.clone(), h.clone(), one[0].clone()], lang));
                    well_formed(&render(&Report { history: &[h], now: at, lang }).replace(STYLE, "").replace(SCRIPT, ""));
                }
            }
        }
    }

    #[test]
    fn the_week_is_counted_right() {
        let mk = |i: i64, name: &str, sure| Hiccup { at: NOW - 60 - i * 7000, ..hiccup("WeChat.exe", program(name), How::HeldLock, sure, &[]) };
        let mut h: Vec<_> = (0..31).map(|i| mk(i, "OneDrive.exe", Sure::Certain)).collect();
        h.extend((31..43).map(|i| mk(i, if i % 2 == 0 { "chrome.exe" } else { LONG }, Sure::Likely)));
        h.push(Hiccup { at: NOW - 8 * DAY, ..h[0].clone() });
        let zh = page(&h, Lang::Zh);
        assert!(zh.contains("最近一周卡了 43 次") && zh.contains("31 次是同一个软件干的"));
        assert!(page(&h, Lang::En).contains("31 of them by the same program"));
        // Mostly unknown: no culprit in the big line.
        let mut u: Vec<_> = (0..5).map(|i| mk(i, "OneDrive.exe", Sure::Unsure)).collect();
        u.extend((5..8).map(|i| mk(i, "OneDrive.exe", Sure::Certain)));
        assert!(page(&u, Lang::Zh).contains("多数没查清是谁干的") && !page(&u, Lang::Zh).contains("同一个软件"));
    }

    #[test]
    fn silence_is_told_honestly() {
        for lang in [Lang::Zh, Lang::En] {
            let page = |days: i64, state| {
                let html = render_with(&Report { history: &[], now: NOW, lang }, &Watch { since: Some(NOW - days * DAY), state, example: false }).replace(STYLE, "").replace(SCRIPT, "");
                well_formed(&html);
                // The example is always marked, and names no real product.
                assert!(html.contains(lang.pick("这是编出来的例子", "This is a made-up example")) && html.contains("id=\"advice\""));
                assert!(!html.contains("OneDrive") && !html.contains("微信") && !html.contains("WeChat"));
                html
            };
            let good = lang.pick("还没发现哪个软件卡住", "have not noticed any program freeze");
            let (new, day, week) = (page(0, State::Watching), page(1, State::Watching), page(7, State::Watching));
            assert!(!new.contains(good) && new.contains(lang.pick("从不联网", "never goes online")));
            assert!(day.contains(good) && day.contains(lang.pick("昨天到现在，没发现卡顿", "No freezes noticed since yesterday")));
            assert!(week.contains(good) && week.contains(lang.pick("7 天了，没发现卡顿", "7 days, no freezes noticed")));
            // Silence proves nothing, so every quiet page says what we do not see, and none says that all is well.
            for html in [&new, &day, &week] {
                assert!(html.contains(&limits(lang)));
                for bad in ["一路畅通", "好消息", "没卡过", "All clear", "good news", "without a freeze"] {
                    assert!(!html.contains(bad), "{bad}");
                }
            }
            for state in [State::Paused, State::Broken] {
                let html = page(7, state);
                assert!(!html.contains(good) && !html.contains(lang.pick("没发现卡顿", "no freezes noticed")) && html.contains("class=\"stopped\""), "{html}");
                let old = [Hiccup { at: NOW - 3 * DAY, ..hiccup("WeChat.exe", program("OneDrive.exe"), How::HeldLock, Sure::Certain, &[]) }];
                for (state, quiet) in [(state, false), (State::Watching, true)] {
                    let html = render_with(&Report { history: &old, now: NOW, lang }, &Watch { state, ..Watch::default() });
                    assert_eq!(html.contains(lang.pick("之后没再发现卡顿", "None noticed since then")), quiet);
                    assert_eq!(html.contains("class=\"stopped\""), !quiet);
                }
            }
            // A clock that was set back.
            assert!(page(-3, State::Watching).contains(lang.pick("开始替你留意了", "We are watching now")));
        }
    }

    #[test]
    fn no_claims_about_the_time_before_we_were_there() {
        let h: Vec<_> = (0..6).map(|i| Hiccup { at: NOW - 60 - i * 20_000, ..hiccup("WeChat.exe", program("OneDrive.exe"), How::HeldLock, Sure::Certain, &[]) }).collect();
        let zh = |h: &[Hiccup], days: i64| render_with(&Report { history: h, now: NOW, lang: Lang::Zh }, &Watch { since: Some(NOW - days * DAY), ..Watch::default() });
        assert!(zh(&h, 1).contains("2 天里卡了 6 次") && zh(&h, 1).matches("class=\"day\"").count() == 2);
        assert!(zh(&h[..2], 0).contains("今天卡了 2 次"));
        assert!(zh(&h, 6).contains("最近一周卡了 6 次") && zh(&h, 60).contains("最近一周卡了 6 次"));
        // Older than the installation: then that date is wrong.
        assert!(zh(&h, 0).contains("2 天里卡了 6 次"));
    }

    #[test]
    fn not_sure_still_says_what_is_known() {
        for h in all().into_iter().step_by(7).filter(|h| words::sure(h) == Sure::Unsure) {
            for (lang, titles) in [(Lang::Zh, ["查到的", "没查到的", "接下来"]), (Lang::En, ["What we know", "What we do not know", "What happens next"])] {
                let html = told(&[h.clone()], lang);
                assert!(titles.iter().all(|t| html.contains(&format!("<dt>{t}</dt>"))), "{html}");
                assert!(html.contains(&esc(words::missing(h.verdict.how, lang))));
                assert_eq!(html.contains(lang.pick("缺了一段", "is missing")), !h.complete);
            }
        }
    }

    /// A full disk is told as the reason, with what to do; nobody gets a name for it.
    #[test]
    fn a_full_disk_is_told_as_the_reason() {
        let h = |culprit, how, sure| Hiccup { complete: false, unrecorded: Unrecorded::NoRoom, ..hiccup("WeChat.exe", culprit, how, sure, &[]) };
        for lang in Lang::all() {
            let has = |html: &str, key: &str| html.contains(&*esc(text(lang, key)));
            for how in words::tests::HOWS {
                let unsure = h(program("OneDrive.exe"), how, Sure::Unsure);
                let html = told(&[unsure.clone()], lang);
                for key in ["unsure.no_room", "sureness.unsure", "open.no_room", "next.no_room", "clue.no_room"] {
                    assert!(has(&html, key), "{key} {html}");
                }
                assert!(!has(&html, "open.gap") && !has(&html, "next.text") && !html.contains("OneDrive"), "{html}");
                assert!(!has(&told(&[Hiccup { unrecorded: Unrecorded::Recorded, ..unsure }], lang), "next.no_room"));
            }
            // Its own work is proven by the processor time, without a recording.
            let own = h(Culprit::Itself, How::OwnWork, Sure::Likely);
            let html = told(&[own.clone()], lang);
            assert!(html.contains(&*esc(&words::explain(&own, lang))) && has(&html, "sureness.no_room") && has(&html, "next.no_room"), "{html}");
            assert_eq!(words::explain(&own, lang), words::explain(&Hiccup { unrecorded: Unrecorded::Recorded, ..own.clone() }, lang));
        }
    }

    #[test]
    fn made_up_data_says_so_everywhere() {
        let h: Vec<_> = (0..6).map(|i| Hiccup { at: NOW - 60 - i * 3000, ..hiccup("WeChat.exe", program("OneDrive.exe"), How::HeldLock, Sure::Certain, &[]) }).collect();
        for (example, times) in [(true, 1), (false, 0)] {
            let html = render_with(&Report { history: &h, now: NOW, lang: Lang::Zh }, &Watch { example, ..Watch::default() });
            assert_eq!(html.matches("示例：这一页的内容是编出来的").count(), times);
            assert_eq!(html.matches(&format!("示例，{PRODUCT}")).count(), times, "also on the picture people share");
        }
    }

    #[test]
    fn the_product_name_can_change() {
        for (file, text) in [("page.rs", include_str!("page.rs")), ("page.js", SCRIPT), ("page.css", STYLE), ("words.rs", include_str!("words.rs")), ("advice.rs", include_str!("advice.rs"))] {
            assert!(!text.contains(PRODUCT), "{file}");
        }
    }
}
