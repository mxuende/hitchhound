//! Who else runs on this computer: the small programs of every household, some of which will cause trouble today.
use super::sys::*;
use crate::judge::Truth;
use crate::rng::Rng;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// Names nobody can guess the role from. They are dealt anew for every day.
const NAMES: [&[&str]; 4] = [
    &[
        "CloudSync", "DriverHelper", "GameLauncher", "PhotoBackup", "ChatNow", "MusicBox", "PdfAssistant", "MousePanel", "SoundCenter", "VpnClient", "WeatherBar", "PrinterMonitor", "ScreenGrab", "FontManager",
        "ClipboardPlus", "TorrentBox", "BatteryCare", "KeyboardLights", "StoreUpdater", "MailNotifier",
    ],
    &["云同步", "驱动助手", "游戏加速器", "相册备份", "聊天宝", "音乐盒子", "看图王", "鼠标设置", "声音中心", "天气预报", "打印监视", "截图工具", "字体管家", "剪贴板增强", "下载大师", "电池医生", "键盘灯", "商店更新", "邮件提醒", "壁纸引擎(2)"],
    &[
        "Облако", "Драйверы", "Игры", "Фотоархив", "Болталка", "Музыка", "ЧтениеПДФ", "Мышь", "Звук", "Погода", "Печать", "Снимок", "Шрифты", "БуферОбмена", "Загрузчик", "Батарея", "Клавиатура", "Обновление", "Почта",
        "ОченьДлинноеНазваниеПрограммыКотороеНикудаНеПомещается",
    ],
    &["مزامنة", "ألعاب", "صور", "دردشة", "موسيقى", "قارئ", "فأرة", "صوت", "طقس", "طابعة", "Ünïcödé", "naïve-app", "app.v2.0", "play🎵er", "日本語ツール", "한국어도구", "a", "x&y", "100%", "it's"],
];
const BOOKS: [&[&str]; 4] = [&["Cashbook", "Recipes", "Timetable", "Invoices", "SongList", "StampAlbum"], &["记账本", "菜谱", "课程表"], &["Рецепты", "Расписание"], &["دفتر", "café"]];

pub struct Crew {
    pub dir: PathBuf,
    names: HashMap<&'static str, String>,
    children: HashMap<&'static str, Child>,
    pub book: String,
    /// Names of locks, pipes and windows, new for every day.
    tag: String,
}

/// Roles: `one` and `two` do whatever is ordered, the others serve.
const ROLES: &[&str] = &["one", "two", "three", "helper", "relay", "single", "neighbour", "child", "web", "noise1", "noise2", "noise3", "noise4", "noise5", "noise6", "noise7", "noise8", "noise9"];

/// The other user of this computer. The password lives as long as this process.
pub const OTHER: &str = "gast";
/// Makes the account and says whether it is there.
pub fn other_user(dir: &Path) -> bool {
    let secret = format!("P{:x}!a", qpc() ^ i64::from(std::process::id()) << 20);
    std::env::set_var("DAILY_OTHER", &secret);
    ps(&format!("New-LocalUser {OTHER} -Password (ConvertTo-SecureString $env:DAILY_OTHER -AsPlainText -Force) | Out-Null; Add-LocalGroupMember Users {OTHER}; icacls '{}' /grant '{OTHER}:(OI)(CI)F' /Q | Out-Null; (Get-LocalUser {OTHER}).Enabled", dir.display())).contains("True")
}
/// `as ...`: starts the same program again as the other user, with our own input, and waits for it.
pub fn as_other(args: &[String]) -> i32 {
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_INPUT_HANDLE};
    use windows_sys::Win32::System::Threading::*;
    let Ok(me) = std::env::current_exe() else { return 1 };
    let mut line = wide(&format!("\"{}\" {}", me.display(), args.iter().map(|a| format!("\"{a}\"")).collect::<Vec<_>>().join(" ")));
    let secret = wide(&std::env::var("DAILY_OTHER").unwrap_or_default());
    unsafe {
        let mut s: STARTUPINFOW = std::mem::zeroed();
        s.cb = std::mem::size_of_val(&s) as u32;
        s.dwFlags = STARTF_USESTDHANDLES;
        s.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
        windows_sys::Win32::Foundation::SetHandleInformation(s.hStdInput, 1, 1);
        let mut p: PROCESS_INFORMATION = std::mem::zeroed();
        if CreateProcessWithLogonW(wide(OTHER).as_ptr(), wide(".").as_ptr(), secret.as_ptr(), LOGON_WITH_PROFILE, std::ptr::null(), line.as_mut_ptr(), CREATE_NO_WINDOW, std::ptr::null(), std::ptr::null(), &s, &mut p) == 0 {
            eprintln!("::warning::the other user's program did not start: {}", std::io::Error::last_os_error());
            return 1;
        }
        WaitForSingleObject(p.hProcess, INFINITE);
    }
    0
}

impl Crew {
    /// `script`: which alphabet the names are written in; `noise`: how many programs are just there.
    pub fn start(dir: &Path, seed: u64, script: usize, noise: usize, other: bool, job: &Job) -> Result<Crew, String> {
        let mut r = Rng::new(seed, "crew");
        let mut names = NAMES[script].to_vec();
        r.shuffle(&mut names);
        let names: HashMap<_, _> = ROLES[..9 + noise].iter().zip(&names).map(|(r, n)| (*r, n.to_string())).collect();
        let mut c = Crew { dir: dir.into(), names, children: HashMap::new(), book: r.pick(BOOKS[script]).to_string(), tag: format!("{:x}", r.next() >> 40) };
        let (book, child) = (c.book.clone(), c.names["child"].clone());
        c.place(&book)?;
        c.place(&child)?;
        for role in ROLES[..9 + noise].iter().filter(|r| **r != "child") {
            let exe = c.place(&c.names[role])?;
            let args: Vec<String> = match *role {
                "web" => vec!["web".into()],
                "helper" => vec!["act".into(), format!("pipe={}", c.pipe("helper"))],
                "single" => vec!["act".into(), format!("single={}", c.pipe("single"))],
                "relay" => vec!["act".into(), format!("relay={},{}", c.pipe("relay"), c.lock(2))],
                "neighbour" => vec!["act".into(), format!("window={}", c.title())],
                n if n.starts_with("noise") => vec!["noise".into(), r.range(1, 1 << 30).to_string(), dir.display().to_string()],
                _ => vec!["act".into()],
            };
            // With two users some programs belong to the other one, who did not log off.
            let mut line = Command::new(&exe);
            if other && matches!(*role, "three" | "noise1" | "noise2") {
                line.arg("as");
            }
            let p = line.args(args).current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().map_err(|e| format!("{}: {e}", exe.display()))?;
            job.take(&p);
            c.children.insert(role, p);
        }
        Ok(c)
    }
    /// A copy of ourselves under its own name in its own folder, like an installed program.
    fn place(&self, name: &str) -> Result<PathBuf, String> {
        let d = self.dir.join("Programs").join(name);
        std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        let to = d.join(format!("{name}.exe"));
        std::fs::copy(std::env::current_exe().map_err(|e| e.to_string())?, &to).map_err(|e| format!("{}: {e}", to.display()))?;
        Ok(to)
    }
    pub fn exe(&self, name: &str) -> String {
        self.dir.join("Programs").join(name).join(format!("{name}.exe")).display().to_string()
    }
    pub fn child(&self) -> String {
        self.exe(&self.names["child"])
    }
    pub fn pipe(&self, role: &str) -> String {
        format!("{role}.{}", self.tag)
    }
    pub fn lock(&self, n: u32) -> String {
        format!("Shared.{}.{n}", self.tag)
    }
    pub fn title(&self) -> String {
        format!("Panel {}", self.tag)
    }
    pub fn name(&self, role: &str) -> String {
        format!("{}.exe", self.names[role]).to_lowercase()
    }
    pub fn truth(&self, kind: &str, right: &[&str], through: &[&str]) -> Truth {
        let f = |l: &[&str]| l.iter().map(|r| if self.names.contains_key(r) { self.name(r) } else { r.to_string() }).collect();
        Truth { kind: kind.into(), index: 0, right: f(right), through: f(through) }
    }
    /// Tells a program what to do from when to when. Always well in advance.
    pub fn order(&mut self, role: &str, verb: &str, from: i64, to: i64, busy: bool, word: &str) {
        if let Some(i) = self.children.get_mut(role).and_then(|c| c.stdin.as_mut()) {
            let _ = writeln!(i, "{verb} {from} {to} {} {word}", i32::from(busy)).and_then(|()| i.flush());
        }
    }
    /// Somebody ends one of the programs that are just there. Those with a part in the troubles stay.
    pub fn end_one(&mut self, r: &mut Rng) -> Option<String> {
        let mut there: Vec<&'static str> = self.children.keys().copied().filter(|k| k.starts_with("noise")).collect();
        there.sort_unstable();
        let role = *there.get(r.range(0, there.len().max(1) as u64 - 1) as usize)?;
        let _ = self.children.remove(role)?.kill();
        Some(self.name(role))
    }
    pub fn gone(&mut self) -> Vec<String> {
        let names = &self.names;
        self.children.iter_mut().filter_map(|(r, c)| c.try_wait().is_ok_and(|s| s.is_some()).then(|| names[r].clone())).collect()
    }
    pub fn list(&self) -> String {
        let mut v: Vec<_> = self.names.iter().map(|(r, n)| format!("{r}={n}")).collect();
        v.sort();
        v.join(" ")
    }
}
