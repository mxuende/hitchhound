//! Asking for administrator rights exactly once: a log-on task of Windows' Task Scheduler with highest rights.
use crate::logic::{file_name, folder_owner};
use crate::sys::*;
use lagcam_face::PRODUCT;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{LocalFree, HWND};
use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;
use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::Shell::{SHGetFolderPathW, ShellExecuteW, CSIDL_PROGRAM_FILES, CSIDL_WINDOWS};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The task, its folder and its line in Windows' list of programs all carry the product name.
pub const TASK: &str = PRODUCT;

/// Folders come from Windows itself: environment variables can be changed by any program of the user.
pub fn folder(csidl: u32) -> String {
    let mut b = [0u16; 260];
    unsafe { SHGetFolderPathW(null_mut(), csidl as i32, null_mut(), 0, b.as_mut_ptr()) };
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)])
}
fn windows() -> String {
    folder(CSIDL_WINDOWS)
}


/// A folder only administrators can open: a recording of the whole computer is nobody else's business.
/// Windows creates the .etl file with the rights of its folder. A new one for every use, gone with the value:
/// so nothing depends on what became of the last one.
pub struct Folder(PathBuf);

/// Could not be deleted yet, perhaps a virus scanner was reading. Tried again by `sweep`.
static LEFT: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Those in use right now.
static OPEN: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// At the end of the program: an analysis may still be going on, or Windows may still hold a file. Two seconds, then the
/// next start has to do it.
pub fn farewell() {
    let mut left = LEFT.lock().unwrap_or_else(|e| e.into_inner());
    left.append(&mut OPEN.lock().unwrap_or_else(|e| e.into_inner()));
    for _ in 0..20 {
        left.retain(|p| !remove_folder(p));
        if left.is_empty() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

impl Folder {
    pub fn new() -> Result<Folder, String> {
        let folder = format!("{}\\Temp\\{PRODUCT}-{}-{}", windows(), std::process::id(), qpc());
        unsafe {
            let mut sd = null_mut();
            let rules = wide("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)");
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(rules.as_ptr(), 1, &mut sd, null_mut()) == 0 {
                return Err(format!("folder rights: {}", why(last_error())));
            }
            let a = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd, bInheritHandle: 0 };
            let ok = CreateDirectoryW(wide(&folder).as_ptr(), &a);
            let e = last_error();
            LocalFree(sd);
            if ok == 0 {
                return Err(format!("{folder}: {}", why(e)));
            }
        }
        OPEN.lock().unwrap_or_else(|e| e.into_inner()).push(folder.clone().into());
        Ok(Folder(folder.into()))
    }
    pub fn file(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        OPEN.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| *p != self.0);
        if !remove_folder(&self.0) {
            LEFT.lock().unwrap_or_else(|e| e.into_inner()).push(self.0.clone());
        }
    }
}

/// True when it is gone. Only what we put there is deleted.
fn remove_folder(p: &Path) -> bool {
    for f in std::fs::read_dir(p).into_iter().flatten().flatten() {
        if f.path().extension().is_some_and(|e| e == "etl" || e == "xml" || e == "txt") {
            let _ = std::fs::remove_file(f.path());
        }
    }
    std::fs::remove_dir(p).is_ok() || !p.exists()
}

/// Deletes what we could not delete before and what copies of us that were killed have left behind.
/// The folder of a copy that is still running (a test beside the installed program) stays.
pub fn sweep() {
    LEFT.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| !remove_folder(p));
    let me = std::env::current_exe().map(|p| file_name(&p.to_string_lossy()).to_string()).unwrap_or_default();
    let alive = |pid| open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION).and_then(|h| process_path(&h)).is_some_and(|p| file_name(&p).eq_ignore_ascii_case(&me));
    for old in std::fs::read_dir(format!("{}\\Temp", windows())).into_iter().flatten().flatten() {
        let owner = folder_owner(&old.file_name().to_string_lossy(), PRODUCT);
        if owner.is_some_and(|pid| !alive(pid)) && old.file_type().is_ok_and(|t| t.is_dir()) {
            remove_folder(&old.path());
        }
    }
}

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    let mut c = Command::new(format!("{}\\System32\\{program}", windows()));
    c.args(args).stdin(Stdio::null()).creation_flags(CREATE_NO_WINDOW);
    let out = c.output().map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("{program}: {}", String::from_utf8_lossy(if out.stderr.is_empty() { &out.stdout } else { &out.stderr }).trim()))
    }
}

pub fn me() -> String {
    let var = |n| std::env::var(n).unwrap_or_default();
    format!("{}\\{}", var("USERDOMAIN"), var("USERNAME"))
}

fn target() -> PathBuf {
    PathBuf::from(folder(CSIDL_PROGRAM_FILES)).join(PRODUCT).join(format!("{}.exe", PRODUCT.to_lowercase()))
}

fn xml_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn task_xml(user: &str, exe: &str, at_logon: bool) -> String {
    let (user, exe) = (xml_text(user), xml_text(exe));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<Triggers><LogonTrigger><Enabled>{at_logon}</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
<Principals><Principal id="A"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><AllowHardTerminate>true</AllowHardTerminate><StartWhenAvailable>false</StartWhenAvailable><AllowStartOnDemand>true</AllowStartOnDemand><Enabled>true</Enabled><Hidden>false</Hidden><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>5</Priority></Settings>
<Actions Context="A"><Exec><Command>{exe}</Command><Arguments>tray</Arguments></Exec></Actions>
</Task>"#
    )
}

/// (Re)writes the task. It always allows a start by hand without a question; `at_logon` is the user's tick mark.
pub fn write_task(at_logon: bool) -> Result<(), String> {
    let folder = Folder::new()?;
    let file = folder.file("task.xml");
    let xml = task_xml(&me(), &target().to_string_lossy(), at_logon);
    let bytes: Vec<u8> = [0xFEFFu16].into_iter().chain(xml.encode_utf16()).flat_map(u16::to_le_bytes).collect();
    std::fs::write(&file, bytes).map_err(|e| format!("{file}: {e}"))?;
    let r = run("schtasks.exe", &["/Create", "/F", "/TN", TASK, "/XML", &file]);
    let _ = std::fs::remove_file(&file);
    r
}

pub fn installed() -> bool {
    target().exists()
}

pub fn start_task() -> bool {
    run("schtasks.exe", &["/Run", "/TN", TASK]).is_ok()
}

pub fn find_running() -> HWND {
    unsafe { FindWindowW(wide(&crate::hub::class()).as_ptr(), null()) }
}

fn stop_running() {
    let w = find_running();
    if !w.is_null() {
        unsafe { PostMessageW(w, WM_CLOSE, 0, 0) };
        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if find_running().is_null() {
                break;
            }
        }
    }
}

fn uninstall_key() -> String {
    format!(r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall\{PRODUCT}")
}

/// Elevated, called once. The program must live where only administrators can write: a task with highest rights
/// that starts a file anybody can replace would hand administrator rights to every program of the user.
pub fn install() -> Result<(), String> {
    let to = target();
    let from = std::env::current_exe().map_err(|e| e.to_string())?;
    stop_running();
    if from != to {
        std::fs::create_dir_all(to.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
        // The window of the old one is gone, but the program may need another moment to end its recording.
        let mut copied = std::fs::copy(&from, &to);
        for _ in 0..80 {
            if copied.is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            copied = std::fs::copy(&from, &to);
        }
        copied.map_err(|e| format!("{}: {e}", to.display()))?;
    }
    write_task(true)?;
    let exe = to.to_string_lossy();
    let remove = format!("\"{exe}\" uninstall");
    for (name, value) in [("DisplayName", PRODUCT), ("DisplayIcon", &*exe), ("UninstallString", &remove), ("Publisher", PRODUCT), ("DisplayVersion", env!("CARGO_PKG_VERSION"))] {
        let _ = run("reg.exe", &["add", &uninstall_key(), "/v", name, "/t", "REG_SZ", "/d", value, "/f"]);
    }
    if start_task() {
        Ok(())
    } else {
        Err(format!("Windows did not start the {TASK} task"))
    }
}

/// Removes everything, the history included.
pub fn uninstall() -> Result<(), String> {
    stop_running();
    let r = run("schtasks.exe", &["/Delete", "/F", "/TN", TASK]);
    let _ = run("reg.exe", &["delete", &uninstall_key(), "/f"]);
    for f in ["settings.txt", "history.txt", crate::tray::PAGE, "advice.html"] {
        let _ = std::fs::remove_file(crate::tray::data_folder().join(f));
    }
    let _ = std::fs::remove_dir(crate::tray::data_folder());
    // The running file cannot delete itself: Windows does it at the next start.
    unsafe {
        use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};
        for p in [target().as_path(), target().parent().unwrap_or(Path::new(""))] {
            MoveFileExW(wide(&p.to_string_lossy()).as_ptr(), null(), MOVEFILE_DELAY_UNTIL_REBOOT);
        }
    }
    r
}

/// Starts ourselves again with administrator rights; Windows asks the user. False = the user said no.
pub fn run_elevated(args: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let h = unsafe { ShellExecuteW(null_mut(), wide("runas").as_ptr(), wide(&exe.to_string_lossy()).as_ptr(), wide(args).as_ptr(), null(), SW_SHOWNORMAL) };
    h as isize > 32
}

/// Opens a file or an ms-settings: address with the user's normal rights: the running Explorer does it for us.
/// Starting it directly would start the user's browser as administrator.
pub fn open(what: &str) {
    let _ = Command::new(format!("{}\\explorer.exe", windows())).arg(what).spawn();
}
