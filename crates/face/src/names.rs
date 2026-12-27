//! Friendly names for programs and drivers.
use crate::lang::{part, text};
use crate::Lang;

/// Which advice fits a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    OneDrive,
    Dropbox,
    GoogleDrive,
    Defender,
    /// Other virus scanners: never advise to close them.
    Guard,
    Search,
    Update,
    Defrag,
    Chrome,
    Edge,
    Steam,
    Wsl,
    /// Part of Windows: never advise to close it.
    Windows,
    /// Any ordinary program.
    Other,
}
use Kind::*;

/// (file name in lower case without ".exe", its "name." in the language files, kind)
const PROGRAMS: &[(&str, &str, Kind)] = &[
    // Windows itself
    ("system", "windows", Windows),
    ("registry", "windows", Windows),
    ("memory compression", "windows", Windows),
    ("ntoskrnl", "windows", Windows),
    ("csrss", "windows", Windows),
    ("wininit", "windows", Windows),
    ("winlogon", "windows_sign_in", Windows),
    ("services", "windows", Windows),
    ("lsass", "windows_sign_in", Windows),
    ("smss", "windows", Windows),
    ("svchost", "windows_background_service", Windows),
    ("dwm", "windows_desktop", Windows),
    ("explorer", "file_explorer", Windows),
    ("audiodg", "windows_sound", Windows),
    ("ctfmon", "windows_text_input", Windows),
    ("textinputhost", "windows_text_input", Windows),
    ("chsime", "microsoft_pinyin", Windows),
    ("shellexperiencehost", "windows_start_menu", Windows),
    ("startmenuexperiencehost", "windows_start_menu", Windows),
    ("searchhost", "windows_search_box", Windows),
    ("runtimebroker", "windows", Windows),
    ("wmiprvse", "windows_background_service", Windows),
    ("spoolsv", "windows_printing", Windows),
    ("taskmgr", "task_manager", Windows),
    ("werfault", "windows_error_reporting", Windows),
    ("compattelrunner", "windows_compatibility_check", Windows),
    ("vssvc", "windows_restore_points", Windows),
    ("sihost", "windows", Windows),
    ("fontdrvhost", "windows", Windows),
    ("applicationframehost", "windows", Windows),
    ("openwith", "windows", Windows),
    ("taskhostw", "windows_background_service", Windows),
    ("backgroundtaskhost", "windows_background_service", Windows),
    ("dllhost", "windows_background_service", Windows),
    ("logonui", "windows_sign_in", Windows),
    ("lockapp", "windows_sign_in", Windows),
    ("searchapp", "windows_search_box", Windows),
    ("systemsettings", "windows_settings", Windows),
    ("msiexec", "windows_installer", Windows),
    ("smartscreen", "windows_security", Windows),
    ("securityhealthservice", "windows_security", Windows),
    ("securityhealthsystray", "windows_security", Windows),
    ("cmd", "command_prompt", Other),
    ("conhost", "command_prompt", Other),
    ("windowsterminal", "windows_terminal", Other),
    ("defrag", "windows_drive_optimizer", Defrag),
    ("dfrgui", "windows_drive_optimizer", Defrag),
    ("msmpeng", "windows_security_scan", Defender),
    ("mpdefendercoreservice", "windows_security_scan", Defender),
    ("mpcmdrun", "windows_security_scan", Defender),
    ("nissrv", "windows_security", Windows),
    ("searchindexer", "windows_search", Search),
    ("searchprotocolhost", "windows_search", Search),
    ("searchfilterhost", "windows_search", Search),
    ("tiworker", "windows_update", Update),
    ("trustedinstaller", "windows_update", Update),
    ("wuauclt", "windows_update", Update),
    ("usoclient", "windows_update", Update),
    ("mousocoreworker", "windows_update", Update),
    ("setuphost", "windows_update", Update),
    ("vmmem", "linux_or_a_virtual_machine", Wsl),
    ("vmmemwsl", "linux_on_windows", Wsl),
    ("vmwp", "virtual_machine", Other),
    // Syncing
    ("onedrive", "onedrive", OneDrive),
    ("onedrive.sync.service", "onedrive", OneDrive),
    ("filecoauth", "onedrive", OneDrive),
    ("dropbox", "dropbox", Dropbox),
    ("googledrivefs", "google_drive", GoogleDrive),
    ("baidunetdisk", "baidu_netdisk", Other),
    ("baidunetdiskhost", "baidu_netdisk", Other),
    ("adrive", "aliyun_drive", Other),
    ("nutstore", "nutstore", Other),
    ("nutstoreclient", "nutstore", Other),
    ("iclouddrive", "icloud_drive", Other),
    ("thunder", "xunlei", Other),
    // Chat and meetings
    ("wechat", "wechat", Other),
    ("weixin", "wechat", Other),
    ("wechatappex", "wechat", Other),
    ("wechatocr", "wechat", Other),
    ("wxwork", "wecom", Other),
    ("qq", "qq", Other),
    ("tim", "tim", Other),
    ("dingtalk", "dingtalk", Other),
    ("feishu", "feishu", Other),
    ("lark", "lark", Other),
    ("wemeetapp", "tencent_meeting", Other),
    ("zoom", "zoom", Other),
    ("teams", "teams", Other),
    ("ms-teams", "teams", Other),
    ("slack", "slack", Other),
    ("discord", "discord", Other),
    ("signal", "signal", Other),
    ("skype", "skype", Other),
    ("line", "line", Other),
    ("kakaotalk", "kakaotalk", Other),
    ("telegram", "telegram", Other),
    ("whatsapp", "whatsapp", Other),
    // Typing
    ("sogoucloud", "sogou_input", Other),
    ("sogouimebroker", "sogou_input", Other),
    ("sgtool", "sogou_input", Other),
    ("qqpinyin", "qq_pinyin", Other),
    ("baidupinyin", "baidu_input", Other),
    ("iflyinput", "iflytek_input", Other),
    // Browsers
    ("chrome", "chrome", Chrome),
    ("msedge", "edge", Edge),
    ("msedgewebview2", "edge_web_component", Edge),
    ("firefox", "firefox", Other),
    ("brave", "brave", Other),
    ("opera", "opera", Other),
    ("vivaldi", "vivaldi", Other),
    ("360se", "360_browser", Other),
    ("360chrome", "360_speed_browser", Other),
    ("qqbrowser", "qq_browser", Other),
    // Work
    ("winword", "word", Other),
    ("excel", "excel", Other),
    ("powerpnt", "powerpoint", Other),
    ("outlook", "outlook", Other),
    ("olk", "outlook", Other),
    ("onenote", "onenote", Other),
    ("wps", "wps_office", Other),
    ("wpscloudsvr", "wps_cloud", Other),
    ("et", "wps_spreadsheets", Other),
    ("soffice", "libreoffice", Other),
    ("soffice.bin", "libreoffice", Other),
    ("msaccess", "access", Other),
    ("onenotem", "onenote", Other),
    ("thunderbird", "thunderbird", Other),
    ("obsidian", "obsidian", Other),
    ("notepad++", "notepad_plus_plus", Other),
    ("acrord32", "adobe_reader", Other),
    ("acrocef", "acrobat", Other),
    ("rdrcef", "adobe_reader", Other),
    ("illustrator", "illustrator", Other),
    ("indesign", "indesign", Other),
    ("adobe premiere pro", "premiere_pro", Other),
    ("afterfx", "after_effects", Other),
    ("acad", "autocad", Other),
    ("sldworks", "solidworks", Other),
    ("idea64", "intellij_idea", Other),
    ("pycharm64", "pycharm", Other),
    ("javaw", "java", Other),
    ("java", "java", Other),
    ("wpp", "wps_presentation", Other),
    ("acrobat", "acrobat", Other),
    ("photoshop", "photoshop", Other),
    ("creative cloud", "adobe_creative_cloud", Other),
    ("ccxprocess", "adobe_creative_cloud", Other),
    ("adobeipcbroker", "adobe_creative_cloud", Other),
    ("code", "vs_code", Other),
    ("devenv", "visual_studio", Other),
    ("notepad", "notepad", Other),
    ("7zfm", "7_zip", Other),
    ("7zg", "7_zip", Other),
    ("winrar", "winrar", Other),
    ("bandizip", "bandizip", Other),
    ("docker desktop", "docker", Other),
    ("com.docker.backend", "docker", Other),
    // Games, music, video
    ("steam", "steam", Steam),
    ("steamwebhelper", "steam", Steam),
    ("steamservice", "steam", Steam),
    ("epicgameslauncher", "epic_games_launcher", Other),
    ("eadesktop", "ea_app", Other),
    ("upc", "ubisoft_connect", Other),
    ("ubisoftconnect", "ubisoft_connect", Other),
    ("riotclientservices", "riot_client", Other),
    ("leagueclient", "league_of_legends", Other),
    ("leagueclientux", "league_of_legends", Other),
    ("battle.net", "battle_net", Other),
    ("robloxplayerbeta", "roblox", Other),
    ("itunes", "itunes", Other),
    ("vlc", "vlc", Other),
    ("microsoft.photos", "microsoft_photos", Other),
    ("qbittorrent", "qbittorrent", Other),
    ("radeonsoftware", "amd_software", Other),
    ("icue", "corsair_icue", Other),
    ("lghub", "logitech_g_hub", Other),
    ("lghub_agent", "logitech_g_hub", Other),
    ("lghub_updater", "logitech_g_hub", Other),
    ("wegame", "wegame", Other),
    ("cloudmusic", "netease_cloud_music", Other),
    ("qqmusic", "qq_music", Other),
    ("spotify", "spotify", Other),
    ("obs64", "obs", Other),
    ("gamebar", "xbox_game_bar", Other),
    ("nvcontainer", "nvidia_background_program", Other),
    ("nvidia app", "nvidia_app", Other),
    // Guards and cleaners
    ("360tray", "360_total_security", Guard),
    ("360sd", "360_antivirus", Guard),
    ("zhudongfangyu", "360_total_security", Guard),
    ("qqpctray", "tencent_pc_manager", Guard),
    ("qqpcrtp", "tencent_pc_manager", Guard),
    ("hipsdaemon", "huorong", Guard),
    ("hipstray", "huorong", Guard),
    ("avastsvc", "avast", Guard),
    ("avgsvc", "avg", Guard),
    ("nortonsvc", "norton", Guard),
    ("avp", "kaspersky", Guard),
    ("bdservicehost", "bitdefender", Guard),
    ("mcshield", "mcafee", Guard),
    ("mbamservice", "malwarebytes", Guard),
];

/// Who makes a driver, for the advice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maker {
    Nvidia,
    Amd,
    IntelGraphics,
    IntelWifi,
    Windows,
    Other,
}

/// (start of the file name in lower case, its "name." in the language files, maker)
const DRIVERS: &[(&str, &str, Maker)] = &[
    ("nvlddmkm", "nvidia_graphics_driver", Maker::Nvidia),
    ("nvhda", "nvidia_sound_driver", Maker::Nvidia),
    ("amdkmdag", "amd_graphics_driver", Maker::Amd),
    ("atikmdag", "amd_graphics_driver", Maker::Amd),
    ("igdkmd", "intel_graphics_driver", Maker::IntelGraphics),
    ("netwtw", "intel_wi_fi_driver", Maker::IntelWifi),
    ("rtwlan", "realtek_wi_fi_driver", Maker::Other),
    ("rt640", "realtek_network_driver", Maker::Other),
    ("rt68", "realtek_network_driver", Maker::Other),
    ("rtkvhd", "realtek_sound_driver", Maker::Other),
    ("hdaudbus", "sound_driver", Maker::Other),
    ("bthport", "bluetooth_driver", Maker::Other),
    ("ibtusb", "intel_bluetooth_driver", Maker::Other),
    ("usbxhci", "usb_driver", Maker::Other),
    ("stornvme", "disk_driver", Maker::Other),
    ("storport", "disk_driver", Maker::Other),
    ("storahci", "disk_driver", Maker::Other),
    ("iastor", "intel_disk_driver", Maker::Other),
    ("ndis", "network_driver", Maker::Other),
    ("tcpip", "windows_networking", Maker::Windows),
    ("dxgkrnl", "windows_graphics", Maker::Windows),
    ("dxgmms", "windows_graphics", Maker::Windows),
    ("win32k", "windows_graphics", Maker::Windows),
    ("ntoskrnl", "windows", Maker::Windows),
    ("hal.", "windows", Maker::Windows),
    ("acpi", "power_management_driver", Maker::Other),
];

/// The last part of a path, without anything that could disturb the text around it.
pub(crate) fn clean(raw: &str) -> String {
    let last = raw.rsplit(['\\', '/']).next().unwrap_or(raw);
    // Control characters, and the invisible ones that turn the writing direction around.
    let bad = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    last.chars().filter(|c| !bad(*c)).collect::<String>().trim().to_string()
}

fn without_exe(name: &str) -> &str {
    match name.len().checked_sub(4) {
        Some(n) if n > 0 && name.is_char_boundary(n) && name[n..].eq_ignore_ascii_case(".exe") => &name[..n],
        _ => name,
    }
}

/// Lower case, without path and ".exe"; the key everything about a program is looked up by.
pub fn key(raw: &str) -> String {
    without_exe(&clean(raw)).to_lowercase()
}

pub fn kind(raw: &str) -> Kind {
    let k = key(raw);
    PROGRAMS.iter().find(|p| p.0 == k).map_or(Other, |p| p.2)
}

/// Is the program in our table? If not, its name comes from the user's computer and may be private.
pub fn known(raw: &str) -> bool {
    let k = key(raw);
    PROGRAMS.iter().any(|p| p.0 == k)
}

/// What an ordinary person calls this program. Never empty; an unknown name is at most 24 columns wide.
pub fn program(raw: &str, lang: Lang) -> String {
    let k = key(raw);
    if let Some(p) = PROGRAMS.iter().find(|p| p.0 == k) {
        return text(lang, &format!("name.{}", p.1)).to_string();
    }
    let file = clean(raw);
    match without_exe(&file) {
        "" => text(lang, "name.no_name").to_string(),
        name => shorten(name, 24),
    }
}

pub fn maker(module: &str) -> Maker {
    let k = clean(module).to_lowercase();
    DRIVERS.iter().find(|d| k.starts_with(d.0)).map_or(Maker::Other, |d| d.2)
}

/// What to call a part of another program that was loaded into the frozen one ("menu.dll").
pub fn add_on(module: &str, lang: Lang) -> String {
    let file = shorten(&clean(module), 24);
    match (file.is_empty(), file.to_lowercase().ends_with(".ime")) {
        (true, _) => text(lang, "name.add_on_no_name").into(),
        (_, true) => with_file("name.input_method", &file, lang),
        _ => with_file("name.add_on", &file, lang),
    }
}

/// The file name stays as it is, even where the language puts spaces between scripts.
fn with_file(key: &str, file: &str, lang: Lang) -> String {
    part(lang, key, &[("file", "\u{1}")]).replace('\u{1}', file)
}

/// What to call a driver, by its file name ("nvlddmkm.sys").
pub fn driver(module: &str, lang: Lang) -> String {
    let file = clean(module);
    let k = file.to_lowercase();
    if let Some(d) = DRIVERS.iter().find(|d| k.starts_with(d.0)) {
        return text(lang, &format!("name.{}", d.1)).to_string();
    }
    match file.is_empty() {
        true => text(lang, "name.driver_no_name").into(),
        false => with_file("name.driver", &shorten(&file, 24), lang),
    }
}

/// The name of anything that appears in a `Link`: a program, a driver file or one of the engine's plain words.
pub fn anyone(raw: &str, lang: Lang) -> String {
    match raw {
        "disk" => text(lang, "name.disk").into(),
        "network" => text(lang, "name.network").into(),
        "memory" => text(lang, "name.memory").into(),
        "system" => text(lang, "name.windows_itself").into(),
        "unknown" | "" => text(lang, "name.not_seen").into(),
        _ if clean(raw).to_lowercase().ends_with(".sys") => driver(raw, lang),
        _ => program(raw, lang),
    }
}

/// Columns on the screen: Chinese characters take two, Latin letters one.
pub fn width(s: &str) -> usize {
    s.chars().map(|c| if is_wide(c) { 2 } else { 1 }).sum()
}

pub(crate) fn is_wide(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x115f | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe4f | 0xff00..=0xff60 | 0xffe0..=0xffe6 | 0x1f300..=0x1faff | 0x20000..=0x3fffd)
}

/// Cuts out the middle, because the end of a file name often tells programs apart.
pub fn shorten(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    let room = max.saturating_sub(1);
    fn take(it: impl Iterator<Item = char>, room: usize) -> Vec<char> {
        let mut used = 0;
        it.take_while(|c| {
            used += if is_wide(*c) { 2 } else { 1 };
            used <= room
        })
        .collect()
    }
    let head = take(s.chars(), room * 2 / 3);
    let mut tail = take(s.chars().rev(), room - room * 2 / 3);
    tail.reverse();
    head.into_iter().chain(['…']).chain(tail).collect()
}

/// For the tests: every program and driver we have a name for.
#[cfg(test)]
pub(crate) fn every() -> Vec<&'static str> {
    PROGRAMS.iter().map(|p| p.0).collect()
}

#[cfg(test)]
pub(crate) fn every_driver() -> Vec<&'static str> {
    DRIVERS.iter().map(|d| d.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_and_unknown_programs() {
        assert_eq!(program("WeChat.exe", Lang::Zh), "微信");
        assert_eq!(program("MSMPENG.EXE", Lang::Zh), "Windows 安全中心的扫描");
        assert_eq!(program(r"C:\Users\li\Secret plan\tool.EXE", Lang::En), "tool");
        assert_eq!(program("/usr/bin/python3", Lang::En), "python3");
        assert_eq!(program(".exe", Lang::En), ".exe");
        assert_eq!(program("好.exe", Lang::En), "好");
        assert_eq!(program("", Lang::Zh), "一个不知名的程序");
        assert_eq!(program("\u{202e}gpj.exe", Lang::En), "gpj");
        assert_eq!(driver("nvlddmkm.sys", Lang::Zh), "NVIDIA 显卡驱动");
        assert_eq!(driver(r"\SystemRoot\System32\drivers\foo.sys", Lang::En), "the driver foo.sys");
        assert_eq!(anyone("disk", Lang::Zh), "硬盘");
        assert_eq!(anyone("foo.sys", Lang::Zh), "硬件驱动 foo.sys");
    }

    #[test]
    fn long_names_keep_both_ends() {
        let s = shorten("AcmeCorporationBackgroundUpdateServiceHelper64", 32);
        assert!(width(&s) <= 32 && s.starts_with("Acme") && s.ends_with("Helper64") && s.contains('…'), "{s}");
        let s = shorten(&"很长".repeat(40), 9);
        assert!(width(&s) <= 9 && s.starts_with('很'), "{s}");
        for max in 0..4 {
            assert!(width(&shorten("abcdefg", max)) <= max.max(1));
        }
    }

    #[test]
    fn the_table_is_sound() {
        for (i, p) in PROGRAMS.iter().enumerate() {
            assert_eq!(p.0, p.0.to_lowercase());
            assert!(!PROGRAMS[..i].iter().any(|q| q.0 == p.0), "twice: {}", p.0);
        }
    }
}
