//! What the user can do about it. Only steps that are safe and can be undone, each with the vendor's own page.
//! No page, no advice. The pages were checked through web search on 2026-12-26, not opened one by one.
use crate::lang::text;
use crate::{names, words, Act, Hiccup, Lang};
use lagcam_core::model::{Culprit, How, Sure};
use names::{Kind, Maker};

#[derive(Clone, Debug, PartialEq)]
pub struct Advice {
    pub text: String,
    /// Whose page it is: "微软的说明".
    pub source: &'static str,
    pub url: &'static str,
    /// One click that does it, or takes the user to the right place. See `LATER` for the ones not built yet.
    pub act: Option<Act>,
}

/// Steps this program could do itself later, what they would change, how to undo them, and the vendor's page.
pub const LATER: &[(Act, &str, &str)] = &[
    (
        Act::GoGentle,
        "Low priority plus efficiency mode for the culprit, as Task Manager does. Undone by restarting that program.",
        "https://devblogs.microsoft.com/performance-diagnostics/reduce-process-interference-with-task-manager-efficiency-mode/",
    ),
    (
        Act::GentleScan,
        "Set-MpPreference -ScanAvgCPULoadFactor 20. Undone by setting it back to 50, the default. Needs administrator rights.",
        "https://learn.microsoft.com/en-us/powershell/module/defender/set-mppreference?view=windowsserver2025-ps",
    ),
];

/// Best step first, at most three. Empty when we are not sure or know nothing that is safe and documented.
pub fn advice(h: &Hiccup, lang: Lang) -> Vec<Advice> {
    // Whom to close, update or switch off: "it" could be the wrong one of two.
    let whom = names::program(if let Culprit::Program { name, .. } = &h.verdict.culprit { name } else { &h.victim }, lang);
    let tip = |link: &str, act: Option<Act>, key: &str| {
        let link = format!("link.{link}");
        Advice { text: text(lang, key).replace("{program}", &whom), source: text(lang, &link), url: text(lang, &(link + ".url")), act }
    };
    if words::sure(h) == Sure::Unsure {
        return vec![];
    }
    let close_tabs = |kind| match kind {
        Kind::Chrome => Some(tip("chrome", None, "tip.chrome")),
        Kind::Edge => Some(tip("edge", None, "tip.edge")),
        _ => None,
    };
    if words::is_itself(h) {
        let kind = names::kind(&h.victim);
        return match kind {
            _ if h.victim.trim().is_empty() => vec![],
            Kind::Windows | Kind::Defender | Kind::Guard | Kind::Search | Kind::Update | Kind::Defrag | Kind::Wsl => vec![],
            _ => close_tabs(kind)
                .into_iter()
                .chain([tip("repair", None, "tip.repair")])
                .collect(),
        };
    }
    match &h.verdict.culprit {
        Culprit::Program { name, .. } => match names::kind(name) {
            Kind::OneDrive => vec![tip("onedrive", None, "tip.onedrive")],
            Kind::Dropbox => vec![tip("dropbox", None, "tip.dropbox")],
            Kind::GoogleDrive => vec![tip("google_drive", None, "tip.google_drive")],
            Kind::Defender => vec![tip("virus_scan", None, "tip.virus_scan")],
            Kind::Search => vec![tip("search", Some(Act::OpenSettings("ms-settings:cortana-windowssearch")), "tip.search")],
            Kind::Update => vec![tip("update", Some(Act::OpenSettings("ms-settings:windowsupdate")), "tip.update")],
            Kind::Defrag => vec![tip("defrag", None, "tip.defrag")],
            Kind::Steam => vec![tip("steam", None, "tip.steam")],
            Kind::Wsl => vec![tip("linux", None, "tip.linux")],
            Kind::Windows | Kind::Guard => vec![],
            kind @ (Kind::Chrome | Kind::Edge) => close_tabs(kind).into_iter().collect(),
            Kind::Other => {
                let mut out = vec![tip("faster", None, "tip.close")];
                if h.verdict.how == How::TookProcessor {
                    out.push(tip("efficiency", Some(Act::GoGentle), "tip.efficiency"));
                }
                out.push(tip("startup", Some(Act::OpenSettings("ms-settings:startupapps")), "tip.startup"));
                out
            }
        },
        Culprit::Driver { module } => {
            let own = match names::maker(module) {
                Maker::Windows => return vec![],
                Maker::Nvidia => Some(tip("nvidia", None, "tip.nvidia")),
                Maker::Amd => Some(tip("amd", None, "tip.amd")),
                Maker::IntelGraphics => Some(tip("intel_graphics", None, "tip.intel_graphics")),
                Maker::IntelWifi => Some(tip("intel_wifi", None, "tip.intel_wifi")),
                Maker::Other => None,
            };
            own.into_iter()
                .chain([tip("driver", None, "tip.driver")])
                .collect()
        }
        Culprit::SlowDisk { .. } => vec![
            tip("disk", Some(Act::OpenSettings("ms-settings:storagesense")), "tip.disk"),
            tip("faster", None, "tip.full_disk"),
        ],
        Culprit::Memory { biggest } => {
            let kind = biggest.as_deref().map_or(Kind::Other, names::kind);
            [tip("faster", None, "tip.memory")]
                .into_iter()
                .chain(close_tabs(kind))
                .collect()
        }
        Culprit::Network => vec![tip("wifi", None, "tip.network")],
        Culprit::AddOn { .. } => vec![tip("repair", None, "tip.add_on")],
        Culprit::Itself | Culprit::System | Culprit::Unknown => vec![],
    }
}

/// The text on the button for an act.
pub fn act_label(a: &Act, lang: Lang) -> &'static str {
    match a {
        Act::OpenSettings("ms-settings:startupapps") => text(lang, "button.startup"),
        Act::OpenSettings("ms-settings:cortana-windowssearch") => text(lang, "button.search"),
        Act::OpenSettings("ms-settings:windowsupdate") => text(lang, "button.update"),
        Act::OpenSettings("ms-settings:storagesense") => text(lang, "button.storage"),
        Act::OpenSettings(_) => text(lang, "button.settings"),
        Act::GoGentle => text(lang, "button.slow_down"),
        Act::GentleScan => text(lang, "button.slow_scan"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{note_for, words::tests::*};

    #[test]
    fn every_tip_is_complete() {
        let mut urls = std::collections::BTreeSet::new();
        for h in all() {
            for lang in Lang::all() {
                let tips = advice(&h, lang);
                assert!(tips.len() <= 3);
                // Two links in one answer never read the same: each says what it explains.
                let said: std::collections::BTreeSet<_> = tips.iter().map(|t| t.source).collect();
                assert_eq!(said.len(), tips.len(), "{said:?}");
                for t in tips {
                    assert!(!t.text.contains('{'), "{}", t.text);
                    assert!(t.url.starts_with("https://") && t.url.is_ascii() && !t.source.is_empty());
                    let vendor = ["microsoft.com", "google.com", "dropbox.com", "steampowered.com", "nvidia.custhelp.com", "amd.com", "intel.com"];
                    let host = t.url[8..].split('/').next().unwrap();
                    assert!(vendor.iter().any(|v| host == *v || host.ends_with(&format!(".{v}"))), "{host}");
                    assert!(t.text.ends_with(['。', '.']) && names::width(&t.text) < 420, "{}", t.text);
                    assert_eq!(["zh-CN", "zh-TW", "ja", "ko"].contains(&lang.code()), t.text.chars().any(names::is_wide), "{}", t.text);
                    assert!(!t.act.is_some_and(|a| act_label(&a, lang).is_empty()));
                    urls.insert(t.url);
                }
                if words::sure(&h) == Sure::Unsure {
                    assert!(advice(&h, lang).is_empty());
                }
            }
        }
        assert!(urls.len() > 10, "{urls:?}");
    }

    #[test]
    fn says_whom_to_close_and_whom_to_update() {
        let say = |h: &Hiccup| advice(h, Lang::find("en").unwrap()).into_iter().map(|t| t.text).collect::<Vec<_>>().join(" ");
        assert!(say(&hiccup("notes.exe", program("backup.exe"), How::TookProcessor, Sure::Certain, &[])).starts_with("If you do not need backup right now"));
        assert!(say(&hiccup("notes.exe", Culprit::Itself, How::OwnWork, Sure::Certain, &[])).contains("update notes first"));
    }

    #[test]
    fn never_advises_to_close_windows_or_a_virus_scanner() {
        for name in ["svchost.exe", "explorer.exe", "dwm.exe", "360tray.exe", "HipsDaemon.exe", "avp.exe", "lsass.exe"] {
            assert!(advice(&hiccup("WeChat.exe", program(name), How::TookProcessor, Sure::Certain, &[]), Lang::Zh).is_empty(), "{name}");
        }
        let scan = &advice(&hiccup("WeChat.exe", program("MsMpEng.exe"), How::FloodedDisk, Sure::Certain, &[]), Lang::Zh)[0];
        assert!(scan.text.contains("别关掉它"));
    }

    #[test]
    fn the_note_only_offers_what_the_caller_can_do() {
        let h = hiccup("WeChat.exe", program("SearchIndexer.exe"), How::FloodedDisk, Sure::Certain, &[]);
        assert_eq!(note_for(&h, Lang::Zh, &[]).action, Some(("怎么办".into(), None)));
        let act = Act::OpenSettings("ms-settings:cortana-windowssearch");
        assert_eq!(note_for(&h, Lang::Zh, &[Act::OpenSettings("")]).action, Some(("打开搜索设置".into(), Some(act))));
        assert_eq!(note_for(&h, Lang::Zh, &[Act::GoGentle]).action, Some(("怎么办".into(), None)));
        let unsure = hiccup("WeChat.exe", program("SearchIndexer.exe"), How::FloodedDisk, Sure::Unsure, &[]);
        assert_eq!(note_for(&unsure, Lang::Zh, &[act]).action, None);
    }

    #[test]
    fn later_acts_have_a_page() {
        assert!(LATER.iter().all(|(a, what, url)| !matches!(a, Act::OpenSettings(_)) && what.contains("Undone by") && url.starts_with("https://")));
    }
}
