//! What the user can do about it. Only steps that are safe and can be undone, each with the vendor's own page.
//! No page, no advice. The pages were checked through web search on 2026-12-26, not opened one by one.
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

struct Page {
    zh: (&'static str, &'static str),
    en: (&'static str, &'static str),
}

const ONEDRIVE: Page = Page {
    zh: ("微软：怎么暂停 OneDrive 同步（繁体）", "https://support.microsoft.com/zh-tw/onedrive/how-to-pause-and-resume-onedrive-sync"),
    en: ("Microsoft: pause OneDrive syncing", "https://support.microsoft.com/en-us/onedrive/how-to-pause-and-resume-onedrive-sync"),
};
const DROPBOX: Page = Page { zh: ("Dropbox：怎么暂停同步（英文）", "https://help.dropbox.com/sync/pause-resume"), en: ("Dropbox: pause syncing", "https://help.dropbox.com/sync/pause-resume") };
const GOOGLE_DRIVE: Page =
    Page { zh: ("Google：怎么暂停云端硬盘同步", "https://support.google.com/drive/answer/13470231?hl=zh-Hans"), en: ("Google: pause Drive syncing", "https://support.google.com/drive/answer/13470231?hl=en") };
const SCAN: Page = Page {
    zh: ("微软：怎么改扫描时间（繁体）", "https://support.microsoft.com/zh-hk/windows/experience/schedule-a-scan-in-microsoft-defender-antivirus"),
    en: ("Microsoft: schedule a scan", "https://support.microsoft.com/en-us/windows/experience/schedule-a-scan-in-microsoft-defender-antivirus"),
};
const SEARCH: Page = Page {
    zh: ("微软：搜索怎么给文件编目录", "https://support.microsoft.com/zh-cn/windows/experience/performance-optimization/search-indexing-in-windows"),
    en: ("Microsoft: how search indexing works", "https://support.microsoft.com/en-us/windows/search-indexing-in-windows-da061c83-af6b-095c-0f7a-4dfecda4d15a"),
};
const UPDATES: Page = Page {
    zh: ("微软：怎么暂停更新", "https://support.microsoft.com/zh-cn/windows/deployment/updates-lifecycle/pause-updates-in-windows"),
    en: ("Microsoft: pause updates", "https://support.microsoft.com/en-us/windows/pause-updates-in-windows-643e9ea7-3cf6-7da6-a25c-95d4f7f099fe"),
};
const DEFRAG: Page = Page {
    zh: ("微软：怎么整理硬盘", "https://support.microsoft.com/zh-cn/windows/experience/storage-filemanagement/defragment-optimize-your-data-drives-in-windows"),
    en: ("Microsoft: optimize your drives", "https://support.microsoft.com/en-us/windows/defragment-optimize-your-data-drives-in-windows-54d4fed1-c96e-46db-b843-8c6b34bd27a4"),
};
const CHROME: Page =
    Page { zh: ("Google：Chrome 的省内存模式", "https://support.google.com/chrome/answer/12929150?hl=zh-Hans"), en: ("Google: Memory Saver in Chrome", "https://support.google.com/chrome/answer/12929150?hl=en") };
const EDGE: Page = Page {
    zh: ("微软：Edge 的睡眠标签页", "https://support.microsoft.com/zh-cn/edge/learn-about-performance-features-in-microsoft-edge"),
    en: ("Microsoft: sleeping tabs in Edge", "https://support.microsoft.com/en-us/edge/learn-about-performance-features-in-microsoft-edge"),
};
const STEAM: Page =
    Page { zh: ("Steam：怎么限制下载速度（英文）", "https://help.steampowered.com/en/faqs/view/163C-7C89-406E-2F63"), en: ("Steam: limit the download speed", "https://help.steampowered.com/en/faqs/view/163C-7C89-406E-2F63") };
const WSL: Page =
    Page { zh: ("微软：.wslconfig 怎么写（英文）", "https://learn.microsoft.com/en-us/windows/wsl/wsl-config"), en: ("Microsoft: settings in .wslconfig", "https://learn.microsoft.com/en-us/windows/wsl/wsl-config") };
const EFFICIENCY: Page = Page {
    zh: ("微软：效率模式是什么（英文）", "https://devblogs.microsoft.com/performance-diagnostics/reduce-process-interference-with-task-manager-efficiency-mode/"),
    en: ("Microsoft: what Efficiency mode does", "https://devblogs.microsoft.com/performance-diagnostics/reduce-process-interference-with-task-manager-efficiency-mode/"),
};
const STARTUP: Page = Page {
    zh: ("微软：怎么管理开机启动", "https://support.microsoft.com/zh-cn/windows/%E5%9C%A8-windows-%E4%B8%AD%E9%85%8D%E7%BD%AE%E5%90%AF%E5%8A%A8%E5%BA%94%E7%94%A8%E7%A8%8B%E5%BA%8F-115a420a-0bff-4a6f-90e0-1934c844e473"),
    en: ("Microsoft: manage startup apps", "https://support.microsoft.com/en-us/windows/experience/startup-boot/configure-startup-applications-in-windows"),
};
const TIPS: Page = Page {
    zh: ("微软：让电脑变快的办法", "https://support.microsoft.com/zh-cn/windows/experience/performance-optimization/tips-to-improve-pc-performance-in-windows"),
    en: ("Microsoft: ways to speed up your PC", "https://support.microsoft.com/en-us/windows/experience/performance-optimization/tips-to-improve-pc-performance-in-windows"),
};
const REPAIR: Page = Page {
    zh: ("微软：怎么修复软件", "https://support.microsoft.com/zh-cn/windows/apps/repair-apps-and-programs-in-windows"),
    en: ("Microsoft: repair a program", "https://support.microsoft.com/en-us/windows/apps/repair-apps-and-programs-in-windows"),
};
const DRIVERS: Page = Page {
    zh: ("微软：怎么更新驱动", "https://support.microsoft.com/zh-cn/windows/%E9%80%9A%E8%BF%87-windows-%E4%B8%AD%E7%9A%84%E8%AE%BE%E5%A4%87%E7%AE%A1%E7%90%86%E5%99%A8%E6%9B%B4%E6%96%B0%E9%A9%B1%E5%8A%A8%E7%A8%8B%E5%BA%8F-ec62f46c-ff14-c91d-eead-d7126dc1f7b6"),
    en: ("Microsoft: update a driver", "https://support.microsoft.com/en-us/windows/update-drivers-through-device-manager-in-windows-ec62f46c-ff14-c91d-eead-d7126dc1f7b6"),
};
const NVIDIA: Page = Page {
    zh: ("NVIDIA：怎么清洁安装驱动（英文）", "https://nvidia.custhelp.com/app/answers/detail/a_id/10/~/nvidia-app-driver-installation-failed.-how-do-i-manually-clean-install-the"),
    en: ("NVIDIA: make a clean installation", "https://nvidia.custhelp.com/app/answers/detail/a_id/10/~/nvidia-app-driver-installation-failed.-how-do-i-manually-clean-install-the"),
};
const AMD: Page = Page {
    zh: ("AMD：自动检测工具（英文）", "https://www.amd.com/en/resources/support-articles/faqs/GPU-Driver-Autodetect.html"),
    en: ("AMD: the driver detection tool", "https://www.amd.com/en/resources/support-articles/faqs/GPU-Driver-Autodetect.html"),
};
const INTEL_GRAPHICS: Page = Page {
    zh: ("Intel：怎么装显卡驱动（英文）", "https://www.intel.com/content/www/us/en/support/articles/000005629/graphics.html"),
    en: ("Intel: install the graphics driver", "https://www.intel.com/content/www/us/en/support/articles/000005629/graphics.html"),
};
const INTEL_WIFI: Page = Page {
    zh: ("Intel：怎么装无线网卡驱动（英文）", "https://www.intel.com/content/www/us/en/support/articles/000005478/wireless.html"),
    en: ("Intel: install the Wi-Fi driver", "https://www.intel.com/content/www/us/en/support/articles/000005478/wireless.html"),
};
const DISK_HEALTH: Page = Page {
    zh: ("微软：硬盘出现警告怎么办", "https://support.microsoft.com/zh-cn/topic/%E5%AF%B9%E5%AD%98%E5%82%A8%E8%AE%BE%E5%A4%87%E7%9A%84%E4%B8%A5%E9%87%8D%E8%AD%A6%E5%91%8A%E7%9A%84%E5%A4%84%E7%90%86%E6%96%B9%E6%B3%95-258e0042-e091-277d-5fa6-3c710fba70d7"),
    en: ("Microsoft: what a disk warning means", "https://support.microsoft.com/en-us/windows/experience/storage-filemanagement/what-to-do-about-a-critical-warning-for-a-storage-device"),
};
const WIFI: Page = Page {
    zh: ("微软：怎么修好无线网络", "https://support.microsoft.com/zh-cn/windows/experience/connectivity-networking/fix-wi-fi-connection-issues-in-windows"),
    en: ("Microsoft: fix Wi-Fi problems", "https://support.microsoft.com/en-us/windows/experience/connectivity-networking/fix-wi-fi-connection-issues-in-windows"),
};

/// Best step first, at most three. Empty when we are not sure or know nothing that is safe and documented.
pub fn advice(h: &Hiccup, lang: Lang) -> Vec<Advice> {
    let tip = |p: Page, act: Option<Act>, zh: &str, en: &str| {
        let (source, url) = lang.pick(p.zh, p.en);
        Advice { text: lang.pick(zh, en).to_string(), source, url, act }
    };
    if words::sure(h) == Sure::Unsure {
        return vec![];
    }
    let close_tabs = |kind| match kind {
        Kind::Chrome => Some(tip(
            CHROME,
            None,
            "在 Chrome 的“设置 > 性能”里打开“省内存模式”，久不看的网页会自动歇着，点一下就回来。",
            "In Chrome, open Settings > Performance and turn on Memory Saver. Tabs you have not looked at for a while go to rest and come back with a click.",
        )),
        Kind::Edge => Some(tip(
            EDGE,
            None,
            "在 Edge 的“设置 > 系统和性能 > 性能”里打开“睡眠标签页”，久不看的网页会自动歇着，点一下就回来。",
            "In Edge, open Settings > System and performance > Performance and let tabs go to sleep. They come back with a click.",
        )),
        _ => None,
    };
    if words::is_itself(h) {
        let kind = names::kind(&h.victim);
        return match kind {
            _ if h.victim.trim().is_empty() => vec![],
            Kind::Windows | Kind::Defender | Kind::Guard | Kind::Search | Kind::Update | Kind::Defrag | Kind::Wsl => vec![],
            _ => close_tabs(kind)
                .into_iter()
                .chain([tip(
                    REPAIR,
                    None,
                    "如果它老是这样，先更新到最新版。还不行，就在“设置 > 应用 > 已安装的应用”里找到它，看看“高级选项”或“修改”里有没有“修复”。",
                    "If this keeps happening, update it first. If that does not help, find it in Settings > Apps > Installed apps and look for Repair under Advanced options or Modify.",
                )])
                .collect(),
        };
    }
    match &h.verdict.culprit {
        Culprit::Program { name, .. } => match names::kind(name) {
            Kind::OneDrive => vec![tip(
                ONEDRIVE,
                None,
                "急着用电脑时，在右下角的 OneDrive 云朵图标上点右键，选“暂停同步”，可以停 2、8 或 24 小时，到时间会自己接着同步。",
                "When you need the computer, right-click the OneDrive cloud in the corner of the screen and pause syncing for 2, 8 or 24 hours. It carries on by itself afterwards.",
            )],
            Kind::Dropbox => vec![tip(
                DROPBOX,
                None,
                "急着用电脑时，点右下角的 Dropbox 图标，把鼠标移到状态栏上，就能让同步停 30 分钟、1 小时或到明天。",
                "When you need the computer, click the Dropbox icon in the corner of the screen, point at the status bar and pause syncing for 30 minutes, an hour or until tomorrow.",
            )],
            Kind::GoogleDrive => vec![tip(
                GOOGLE_DRIVE,
                None,
                "急着用电脑时，点右下角的 Google 云端硬盘图标，打开设置菜单，选“暂停同步”。用完记得点“继续同步”。",
                "When you need the computer, click the Google Drive icon in the corner of the screen, open its settings menu and choose Pause syncing. Remember to resume it later.",
            )],
            Kind::Defender => vec![tip(
                SCAN,
                None,
                "它在保护你的电脑，别关掉它。可以给它换个时间：打开“任务计划程序”，在 Microsoft > Windows > Windows Defender 里，把定期扫描改到你不用电脑的时候。",
                "It protects your computer, so leave it on. You can move it to another time: open Task Scheduler, go to Microsoft > Windows > Windows Defender and set the scheduled scan to an hour when you are away.",
            )],
            Kind::Search => vec![tip(
                SEARCH,
                Some(Act::OpenSettings("ms-settings:cortana-windowssearch")),
                "它在给你的文件编目录，方便以后搜索，编完就安静了。如果老是这样，在“设置 > 隐私和安全性 > 搜索 Windows”里选“经典”，或者排除又大又常变的文件夹。",
                "It is making a list of your files so you can find them later, and goes quiet when done. If it keeps doing this, open Settings > Privacy & security > Searching Windows, choose Classic or exclude big folders that change a lot.",
            )],
            Kind::Update => vec![tip(
                UPDATES,
                Some(Act::OpenSettings("ms-settings:windowsupdate")),
                "装完就好了，一般不用管。手头正忙的话，可以在“设置 > Windows 更新”里先暂停几天，忙完记得恢复，更新能修补安全漏洞。",
                "It ends when the update is installed, so you can usually ignore it. If you are busy, pause updates for some days in Settings > Windows Update. Do resume them later, they close security holes.",
            )],
            Kind::Defrag => vec![tip(
                DEFRAG,
                None,
                "整理硬盘可以换个时间：在任务栏搜索“碎片整理”，打开后点“更改设置”。",
                "You can change when this runs: search for \"defrag\" in the taskbar, open it and choose Change settings.",
            )],
            Kind::Steam => vec![tip(
                STEAM,
                None,
                "如果它正在下载或更新游戏，可以在 Steam 的“设置 > 下载”里限制下载速度。",
                "If it is downloading or updating a game, you can limit the download speed in Steam under Settings > Downloads.",
            )],
            Kind::Wsl => vec![tip(
                WSL,
                None,
                "可以在用户文件夹的 .wslconfig 文件里，限制它最多用多少内存和几个处理器。",
                "You can limit how much memory and how many processors it may use, in the file .wslconfig in your user folder.",
            )],
            Kind::Windows | Kind::Guard => vec![],
            kind @ (Kind::Chrome | Kind::Edge) => close_tabs(kind).into_iter().collect(),
            Kind::Other => {
                let mut out = vec![tip(TIPS, None, "现在用不着它的话，先把它关掉，需要时再打开。", "If you do not need it right now, close it and open it again when you do.")];
                if h.verdict.how == How::TookProcessor {
                    out.push(tip(
                        EFFICIENCY,
                        Some(Act::GoGentle),
                        "Windows 11 上可以让它谦让一点：打开任务管理器，在它上面点右键，选“效率模式”。万一它变得不正常，重新打开它就恢复了。",
                        "On Windows 11 you can make it more considerate: open Task Manager, right-click it and choose Efficiency mode. If it misbehaves, restart it and all is as before.",
                    ));
                }
                out.push(tip(
                    STARTUP,
                    Some(Act::OpenSettings("ms-settings:startupapps")),
                    "如果它总是跟着开机自动启动，可以在“设置 > 应用 > 启动”里关掉它的开关，以后想开随时再开。",
                    "If it always starts together with Windows, switch it off in Settings > Apps > Startup. You can switch it back on at any time.",
                ));
                out
            }
        },
        Culprit::Driver { module } => {
            let own = match names::maker(module) {
                Maker::Windows => return vec![],
                Maker::Nvidia => Some(tip(NVIDIA, None, "装一次 NVIDIA 官网上最新的显卡驱动，安装时选“清洁安装”。", "Install the latest graphics driver from NVIDIA's own site and choose a clean installation.")),
                Maker::Amd => Some(tip(AMD, None, "用 AMD 官网的自动检测工具，装一次最新的驱动。", "Use AMD's own detection tool to install the latest driver.")),
                Maker::IntelGraphics => Some(tip(INTEL_GRAPHICS, None, "到 Intel 官网装一次最新的显卡驱动。", "Install the latest graphics driver from Intel's own site.")),
                Maker::IntelWifi => Some(tip(INTEL_WIFI, None, "到 Intel 官网装一次最新的无线网卡驱动。", "Install the latest Wi-Fi driver from Intel's own site.")),
                Maker::Other => None,
            };
            own.into_iter()
                .chain([tip(
                    DRIVERS,
                    None,
                    "驱动是让硬件工作的小程序。先看看“Windows 更新”里有没有新的；如果是最近更新驱动以后才开始卡，可以在“设备管理器”里打开这个硬件的属性，选“回退驱动程序”。",
                    "A driver is a small program that makes a piece of hardware work. See if Windows Update has a newer one. If the freezes began after a driver update, open that device in Device Manager and choose Roll Back Driver.",
                )])
                .collect()
        }
        Culprit::SlowDisk { .. } => vec![
            tip(
                DISK_HEALTH,
                Some(Act::OpenSettings("ms-settings:storagesense")),
                "偶尔一次不要紧。如果经常这样，先把重要的东西备份好，再到“设置 > 系统 > 存储 > 高级存储设置 > 磁盘和卷”里点这块硬盘的“属性”，看有没有警告（老式硬盘可能看不到）。",
                "Once in a while is fine. If it happens often, back up what matters first. Then open Settings > System > Storage > Advanced storage settings > Disks & volumes, choose Properties of this disk and look for a warning (older disks may not show one).",
            ),
            tip(TIPS, None, "硬盘快满了也会变慢，可以在“设置 > 系统 > 存储”里清一清。", "A nearly full disk is slow too. You can free up space in Settings > System > Storage."),
        ],
        Culprit::Memory { biggest } => {
            let kind = biggest.as_deref().map_or(Kind::Other, names::kind);
            [tip(TIPS, None, "关掉用不着的网页和程序。开了很多天没关过机的话，重启一次也很管用。", "Close web pages and programs you do not need. If the computer has been on for days, a restart helps too.")]
                .into_iter()
                .chain(close_tabs(kind))
                .collect()
        }
        Culprit::Network => vec![tip(
            WIFI,
            None,
            "如果经常这样，先把路由器拔掉电源，过一会儿再插上；离路由器近一点再试试。",
            "If this happens often, unplug your router, plug it back in after a moment, and try closer to it.",
        )],
        Culprit::AddOn { .. } => vec![tip(
            REPAIR,
            None,
            "它是另一个软件装进来的一块。先更新那个软件；不管用的话，到“设置 > 应用 > 安装的应用”里修复它，或者不用就卸载。",
            "Another program put it there. Update that program first. If that does not help, repair it in Settings > Apps > Installed apps, or remove it if you do not need it.",
        )],
        Culprit::Itself | Culprit::System | Culprit::Unknown => vec![],
    }
}

/// The text on the button for an act.
pub fn act_label(a: &Act, lang: Lang) -> &'static str {
    match a {
        Act::OpenSettings("ms-settings:startupapps") => lang.pick("管理开机启动", "Startup settings"),
        Act::OpenSettings("ms-settings:cortana-windowssearch") => lang.pick("打开搜索设置", "Search settings"),
        Act::OpenSettings("ms-settings:windowsupdate") => lang.pick("打开更新设置", "Update settings"),
        Act::OpenSettings("ms-settings:storagesense") => lang.pick("打开存储设置", "Storage settings"),
        Act::OpenSettings(_) => lang.pick("打开设置", "Open settings"),
        Act::GoGentle => lang.pick("让它谦让一点", "Slow it down"),
        Act::GentleScan => lang.pick("让扫描慢一点", "Slow the scan down"),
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
            for lang in [Lang::Zh, Lang::En] {
                let tips = advice(&h, lang);
                assert!(tips.len() <= 3);
                // Two links in one answer never read the same: each says what it explains.
                let said: std::collections::BTreeSet<_> = tips.iter().map(|t| t.source).collect();
                assert_eq!(said.len(), tips.len(), "{said:?}");
                for t in tips {
                    assert!(t.url.starts_with("https://") && t.url.is_ascii() && !t.source.is_empty());
                    let vendor = ["microsoft.com", "google.com", "dropbox.com", "steampowered.com", "nvidia.custhelp.com", "amd.com", "intel.com"];
                    let host = t.url[8..].split('/').next().unwrap();
                    assert!(vendor.iter().any(|v| host == *v || host.ends_with(&format!(".{v}"))), "{host}");
                    assert!(t.text.ends_with(['。', '.']) && names::width(&t.text) < 300, "{}", t.text);
                    assert_eq!(lang == Lang::En, !t.text.chars().any(names::is_wide), "{}", t.text);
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
