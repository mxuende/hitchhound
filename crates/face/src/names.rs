//! Friendly names for programs and drivers.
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

/// (file name in lower case without ".exe", Chinese, English, kind)
const PROGRAMS: &[(&str, &str, &str, Kind)] = &[
    // Windows itself
    ("system", "Windows 系统", "Windows", Windows),
    ("registry", "Windows 系统", "Windows", Windows),
    ("memory compression", "Windows 系统", "Windows", Windows),
    ("ntoskrnl", "Windows 系统", "Windows", Windows),
    ("csrss", "Windows 系统", "Windows", Windows),
    ("wininit", "Windows 系统", "Windows", Windows),
    ("winlogon", "Windows 登录", "Windows sign-in", Windows),
    ("services", "Windows 系统", "Windows", Windows),
    ("lsass", "Windows 登录", "Windows sign-in", Windows),
    ("smss", "Windows 系统", "Windows", Windows),
    ("svchost", "Windows 后台服务", "a Windows background service", Windows),
    ("dwm", "Windows 桌面显示", "the Windows desktop", Windows),
    ("explorer", "文件资源管理器", "File Explorer", Windows),
    ("audiodg", "Windows 声音", "Windows sound", Windows),
    ("ctfmon", "Windows 输入法", "Windows text input", Windows),
    ("textinputhost", "Windows 输入法", "Windows text input", Windows),
    ("chsime", "微软拼音", "Microsoft Pinyin", Windows),
    ("shellexperiencehost", "Windows 开始菜单", "the Windows Start menu", Windows),
    ("startmenuexperiencehost", "Windows 开始菜单", "the Windows Start menu", Windows),
    ("searchhost", "Windows 搜索框", "the Windows search box", Windows),
    ("runtimebroker", "Windows 系统", "Windows", Windows),
    ("wmiprvse", "Windows 后台服务", "a Windows background service", Windows),
    ("spoolsv", "Windows 打印", "Windows printing", Windows),
    ("taskmgr", "任务管理器", "Task Manager", Windows),
    ("werfault", "Windows 错误报告", "Windows error reporting", Windows),
    ("compattelrunner", "Windows 兼容性检查", "the Windows compatibility check", Windows),
    ("vssvc", "Windows 系统还原", "Windows restore points", Windows),
    ("defrag", "Windows 硬盘整理", "the Windows drive optimizer", Defrag),
    ("dfrgui", "Windows 硬盘整理", "the Windows drive optimizer", Defrag),
    ("msmpeng", "Windows 安全中心的扫描", "the Windows Security scan", Defender),
    ("mpdefendercoreservice", "Windows 安全中心的扫描", "the Windows Security scan", Defender),
    ("nissrv", "Windows 安全中心", "Windows Security", Windows),
    ("searchindexer", "Windows 搜索", "Windows Search", Search),
    ("searchprotocolhost", "Windows 搜索", "Windows Search", Search),
    ("searchfilterhost", "Windows 搜索", "Windows Search", Search),
    ("tiworker", "Windows 更新", "Windows Update", Update),
    ("trustedinstaller", "Windows 更新", "Windows Update", Update),
    ("wuauclt", "Windows 更新", "Windows Update", Update),
    ("usoclient", "Windows 更新", "Windows Update", Update),
    ("mousocoreworker", "Windows 更新", "Windows Update", Update),
    ("setuphost", "Windows 更新", "Windows Update", Update),
    ("vmmem", "Windows 里的 Linux 或虚拟机", "Linux or a virtual machine", Wsl),
    ("vmmemwsl", "Windows 里的 Linux", "Linux on Windows", Wsl),
    ("vmwp", "虚拟机", "a virtual machine", Other),
    // Syncing
    ("onedrive", "OneDrive", "OneDrive", OneDrive),
    ("onedrive.sync.service", "OneDrive", "OneDrive", OneDrive),
    ("filecoauth", "OneDrive", "OneDrive", OneDrive),
    ("dropbox", "Dropbox", "Dropbox", Dropbox),
    ("googledrivefs", "Google 云端硬盘", "Google Drive", GoogleDrive),
    ("baidunetdisk", "百度网盘", "Baidu Netdisk", Other),
    ("baidunetdiskhost", "百度网盘", "Baidu Netdisk", Other),
    ("adrive", "阿里云盘", "Aliyun Drive", Other),
    ("nutstore", "坚果云", "Nutstore", Other),
    ("nutstoreclient", "坚果云", "Nutstore", Other),
    ("iclouddrive", "iCloud 云盘", "iCloud Drive", Other),
    ("thunder", "迅雷", "Xunlei", Other),
    // Chat and meetings
    ("wechat", "微信", "WeChat", Other),
    ("weixin", "微信", "WeChat", Other),
    ("wechatappex", "微信", "WeChat", Other),
    ("wechatocr", "微信", "WeChat", Other),
    ("wxwork", "企业微信", "WeCom", Other),
    ("qq", "QQ", "QQ", Other),
    ("tim", "TIM", "TIM", Other),
    ("dingtalk", "钉钉", "DingTalk", Other),
    ("feishu", "飞书", "Feishu", Other),
    ("lark", "Lark", "Lark", Other),
    ("wemeetapp", "腾讯会议", "Tencent Meeting", Other),
    ("zoom", "Zoom", "Zoom", Other),
    ("teams", "Teams", "Teams", Other),
    ("ms-teams", "Teams", "Teams", Other),
    ("slack", "Slack", "Slack", Other),
    ("discord", "Discord", "Discord", Other),
    ("telegram", "Telegram", "Telegram", Other),
    ("whatsapp", "WhatsApp", "WhatsApp", Other),
    // Typing
    ("sogoucloud", "搜狗输入法", "Sogou Input", Other),
    ("sogouimebroker", "搜狗输入法", "Sogou Input", Other),
    ("sgtool", "搜狗输入法", "Sogou Input", Other),
    ("qqpinyin", "QQ 拼音", "QQ Pinyin", Other),
    ("baidupinyin", "百度输入法", "Baidu Input", Other),
    ("iflyinput", "讯飞输入法", "iFlytek Input", Other),
    // Browsers
    ("chrome", "Chrome", "Chrome", Chrome),
    ("msedge", "Edge", "Edge", Edge),
    ("msedgewebview2", "Edge 网页组件", "the Edge web component", Edge),
    ("firefox", "Firefox", "Firefox", Other),
    ("brave", "Brave", "Brave", Other),
    ("opera", "Opera", "Opera", Other),
    ("360se", "360 浏览器", "360 Browser", Other),
    ("360chrome", "360 极速浏览器", "360 Speed Browser", Other),
    ("qqbrowser", "QQ 浏览器", "QQ Browser", Other),
    // Work
    ("winword", "Word", "Word", Other),
    ("excel", "Excel", "Excel", Other),
    ("powerpnt", "PowerPoint", "PowerPoint", Other),
    ("outlook", "Outlook", "Outlook", Other),
    ("olk", "Outlook", "Outlook", Other),
    ("onenote", "OneNote", "OneNote", Other),
    ("wps", "WPS", "WPS Office", Other),
    ("wpscloudsvr", "WPS 云服务", "WPS Cloud", Other),
    ("et", "WPS 表格", "WPS Spreadsheets", Other),
    ("wpp", "WPS 演示", "WPS Presentation", Other),
    ("acrobat", "Acrobat", "Acrobat", Other),
    ("photoshop", "Photoshop", "Photoshop", Other),
    ("creative cloud", "Adobe Creative Cloud", "Adobe Creative Cloud", Other),
    ("ccxprocess", "Adobe Creative Cloud", "Adobe Creative Cloud", Other),
    ("adobeipcbroker", "Adobe Creative Cloud", "Adobe Creative Cloud", Other),
    ("code", "VS Code", "VS Code", Other),
    ("devenv", "Visual Studio", "Visual Studio", Other),
    ("notepad", "记事本", "Notepad", Other),
    ("7zfm", "7-Zip", "7-Zip", Other),
    ("7zg", "7-Zip", "7-Zip", Other),
    ("winrar", "WinRAR", "WinRAR", Other),
    ("bandizip", "Bandizip", "Bandizip", Other),
    ("docker desktop", "Docker", "Docker", Other),
    ("com.docker.backend", "Docker", "Docker", Other),
    // Games, music, video
    ("steam", "Steam", "Steam", Steam),
    ("steamwebhelper", "Steam", "Steam", Steam),
    ("steamservice", "Steam", "Steam", Steam),
    ("epicgameslauncher", "Epic 游戏平台", "the Epic Games Launcher", Other),
    ("wegame", "WeGame", "WeGame", Other),
    ("cloudmusic", "网易云音乐", "NetEase Cloud Music", Other),
    ("qqmusic", "QQ 音乐", "QQ Music", Other),
    ("spotify", "Spotify", "Spotify", Other),
    ("obs64", "OBS", "OBS", Other),
    ("gamebar", "Xbox 游戏栏", "Xbox Game Bar", Other),
    ("nvcontainer", "NVIDIA 后台程序", "the NVIDIA background program", Other),
    ("nvidia app", "NVIDIA 应用", "the NVIDIA app", Other),
    // Guards and cleaners
    ("360tray", "360 安全卫士", "360 Total Security", Guard),
    ("360sd", "360 杀毒", "360 Antivirus", Guard),
    ("zhudongfangyu", "360 安全卫士", "360 Total Security", Guard),
    ("qqpctray", "腾讯电脑管家", "Tencent PC Manager", Guard),
    ("qqpcrtp", "腾讯电脑管家", "Tencent PC Manager", Guard),
    ("hipsdaemon", "火绒", "Huorong", Guard),
    ("hipstray", "火绒", "Huorong", Guard),
    ("avastsvc", "Avast", "Avast", Guard),
    ("avgsvc", "AVG", "AVG", Guard),
    ("nortonsvc", "Norton", "Norton", Guard),
    ("avp", "卡巴斯基", "Kaspersky", Guard),
    ("bdservicehost", "Bitdefender", "Bitdefender", Guard),
    ("mcshield", "McAfee", "McAfee", Guard),
    ("mbamservice", "Malwarebytes", "Malwarebytes", Guard),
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

/// (start of the file name in lower case, Chinese, English, maker)
const DRIVERS: &[(&str, &str, &str, Maker)] = &[
    ("nvlddmkm", "NVIDIA 显卡驱动", "the NVIDIA graphics driver", Maker::Nvidia),
    ("nvhda", "NVIDIA 声音驱动", "the NVIDIA sound driver", Maker::Nvidia),
    ("amdkmdag", "AMD 显卡驱动", "the AMD graphics driver", Maker::Amd),
    ("atikmdag", "AMD 显卡驱动", "the AMD graphics driver", Maker::Amd),
    ("igdkmd", "Intel 显卡驱动", "the Intel graphics driver", Maker::IntelGraphics),
    ("netwtw", "Intel 无线网卡驱动", "the Intel Wi-Fi driver", Maker::IntelWifi),
    ("rtwlan", "Realtek 无线网卡驱动", "the Realtek Wi-Fi driver", Maker::Other),
    ("rt640", "Realtek 网卡驱动", "the Realtek network driver", Maker::Other),
    ("rt68", "Realtek 网卡驱动", "the Realtek network driver", Maker::Other),
    ("rtkvhd", "Realtek 声卡驱动", "the Realtek sound driver", Maker::Other),
    ("hdaudbus", "声卡驱动", "the sound driver", Maker::Other),
    ("bthport", "蓝牙驱动", "the Bluetooth driver", Maker::Other),
    ("ibtusb", "Intel 蓝牙驱动", "the Intel Bluetooth driver", Maker::Other),
    ("usbxhci", "USB 接口驱动", "the USB driver", Maker::Other),
    ("stornvme", "硬盘驱动", "the disk driver", Maker::Other),
    ("storport", "硬盘驱动", "the disk driver", Maker::Other),
    ("storahci", "硬盘驱动", "the disk driver", Maker::Other),
    ("iastor", "Intel 硬盘驱动", "the Intel disk driver", Maker::Other),
    ("ndis", "网络驱动", "the network driver", Maker::Other),
    ("tcpip", "Windows 网络部分", "Windows networking", Maker::Windows),
    ("dxgkrnl", "Windows 显示部分", "Windows graphics", Maker::Windows),
    ("dxgmms", "Windows 显示部分", "Windows graphics", Maker::Windows),
    ("win32k", "Windows 显示部分", "Windows graphics", Maker::Windows),
    ("ntoskrnl", "Windows 系统", "Windows", Maker::Windows),
    ("hal.", "Windows 系统", "Windows", Maker::Windows),
    ("acpi", "主板电源驱动", "the power management driver", Maker::Other),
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
    PROGRAMS.iter().find(|p| p.0 == k).map_or(Other, |p| p.3)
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
        return lang.pick(p.1, p.2).to_string();
    }
    let file = clean(raw);
    match without_exe(&file) {
        "" => lang.pick("一个不知名的程序", "a program without a name").to_string(),
        name => shorten(name, 24),
    }
}

pub fn maker(module: &str) -> Maker {
    let k = clean(module).to_lowercase();
    DRIVERS.iter().find(|d| k.starts_with(d.0)).map_or(Maker::Other, |d| d.3)
}

/// What to call a part of another program that was loaded into the frozen one ("menu.dll").
pub fn add_on(module: &str, lang: Lang) -> String {
    let file = shorten(&clean(module), 24);
    match (file.is_empty(), file.to_lowercase().ends_with(".ime"), lang) {
        (true, _, Lang::Zh) => "一个插件".into(),
        (true, _, Lang::En) => "an add-on".into(),
        (_, true, Lang::Zh) => format!("输入法 {file}"),
        (_, true, Lang::En) => format!("the input method {file}"),
        (_, _, Lang::Zh) => format!("插件 {file}"),
        (_, _, Lang::En) => format!("the add-on {file}"),
    }
}

/// What to call a driver, by its file name ("nvlddmkm.sys").
pub fn driver(module: &str, lang: Lang) -> String {
    let file = clean(module);
    let k = file.to_lowercase();
    if let Some(d) = DRIVERS.iter().find(|d| k.starts_with(d.0)) {
        return lang.pick(d.1, d.2).to_string();
    }
    match (file.is_empty(), lang) {
        (true, Lang::Zh) => "一个硬件驱动".into(),
        (true, Lang::En) => "a hardware driver".into(),
        (false, Lang::Zh) => format!("硬件驱动 {}", shorten(&file, 24)),
        (false, Lang::En) => format!("the driver {}", shorten(&file, 24)),
    }
}

/// The name of anything that appears in a `Link`: a program, a driver file or one of the engine's plain words.
pub fn anyone(raw: &str, lang: Lang) -> String {
    match raw {
        "disk" => lang.pick("硬盘", "the disk").into(),
        "network" => lang.pick("网络", "the network").into(),
        "memory" => lang.pick("内存", "the memory").into(),
        "system" => lang.pick("Windows 自己", "Windows itself").into(),
        "unknown" | "" => lang.pick("一样没查清的东西", "something we could not see").into(),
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
            assert!(!p.1.is_empty() && !p.2.is_empty() && width(p.1) <= 32 && width(p.2) <= 32, "{}", p.0);
            assert!(!PROGRAMS[..i].iter().any(|q| q.0 == p.0), "twice: {}", p.0);
        }
    }
}
