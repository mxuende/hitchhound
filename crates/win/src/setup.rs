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
use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SE_FILE_OBJECT};
use windows_sys::Win32::Security::{IsWellKnownSid, WinBuiltinAdministratorsSid, WinLocalSystemSid, OWNER_SECURITY_INFORMATION, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Environment::SetCurrentDirectoryW;
use windows_sys::Win32::System::LibraryLoader::{SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::System::WindowsProgramming::DRIVE_FIXED;
use windows_sys::Win32::System::Threading::{WaitForSingleObject, INFINITE};
use windows_sys::Win32::UI::Shell::{SHGetFolderPathW, ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, CSIDL_COMMON_PROGRAMS, CSIDL_PROGRAM_FILES, CSIDL_WINDOWS};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The task, its folder and its line in Windows' list of programs all carry the product name.
/// Every user has a task of his own: it starts the program with his rights, on his desktop.
fn task(sid: &str) -> String {
    format!("{PRODUCT} {sid}")
}

/// Folders come from Windows itself: environment variables can be changed by any program of the user.
pub fn folder(csidl: u32) -> String {
    let mut b = [0u16; 260];
    unsafe { SHGetFolderPathW(null_mut(), csidl as i32, null_mut(), 0, b.as_mut_ptr()) };
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)])
}
pub fn windows() -> String {
    folder(CSIDL_WINDOWS)
}

/// The first thing we do: libraries are loaded from System32 only (for those we need from the start see build.rs).
pub fn trust_only_windows() {
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
}

/// Leaves the folder we were started in. It may be a stick or a network drive, and what we start would look there for its files.
pub fn leave_folder() {
    unsafe { SetCurrentDirectoryW(wide(&format!("{}\\System32", windows())).as_ptr()) };
}

/// A new folder with rights of its own instead of those of the folder it is in. It belongs to the administrators.
fn make_folder(path: &str, more: &str) -> Result<(), u32> {
    unsafe {
        let mut sd = null_mut();
        let rules = wide(&format!("O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA){more}"));
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(rules.as_ptr(), 1, &mut sd, null_mut()) == 0 {
            return Err(last_error());
        }
        let a = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd, bInheritHandle: 0 };
        let ok = CreateDirectoryW(wide(path).as_ptr(), &a);
        let e = last_error();
        LocalFree(sd);
        if ok == 0 {
            Err(e)
        } else {
            Ok(())
        }
    }
}

/// Settings, history and the page of this user. We write with administrator rights, so this must be a place where no ordinary
/// program can put a link that leads us to a file of Windows, and no folder that can be moved to a network drive: in the
/// user's own folders both can happen. The user may read here, other users may not.
pub fn data_folder() -> PathBuf {
    all_data().join(user_sid().unwrap_or("user".into()))
}

fn all_data() -> PathBuf {
    PathBuf::from(folder(CSIDL_PROGRAM_FILES)).join(PRODUCT).join("data")
}

/// The same, made if it is not there yet.
pub fn my_data_folder() -> PathBuf {
    let (all, mine) = (all_data(), data_folder());
    if !mine.exists() {
        let _ = std::fs::create_dir_all(all);
        let _ = make_folder(&mine.to_string_lossy(), &user_sid().map_or(String::new(), |s| format!("(A;OICI;FRFX;;;{s})")));
    }
    mine
}

/// A folder only administrators can open: a recording of the whole computer is nobody else's business.
/// Windows creates the .etl file with the rights of its folder. A new one for every use, gone with the value:
/// so nothing depends on what became of the last one.
pub struct Folder(PathBuf);

/// Who has a full disk asks more often than others why his computer is slow, and a look needs a file as large as the ring.
/// So while there is plenty of room we keep a file of that size; when the disk is full it gives its place to the recording
/// and is made again afterwards. Nothing is ever written into it, Windows only sets the room aside.
pub struct Room {
    file: PathBuf,
    /// The most a recording can need.
    pub need: u64,
}

/// How this reason begins; the page has a sentence of its own for it.
pub const FULL: &str = lagcam_face::NO_ROOM;
/// This much stays free on the disk whatever we do.
const SPARE: u64 = 10 << 20;
/// Only who has this much left will not miss what we set aside.
const PLENTY: u64 = 256 << 20;
/// While we look the room is free for all, and somebody may take a bit of it.
const LOSS: u64 = 2 << 20;

impl Room {
    pub fn new(need: u64) -> Room {
        Room { file: all_data().join("room"), need }
    }
    fn free(&self) -> u64 {
        free_bytes(&format!("{}\\Temp\\x", windows())).unwrap_or(0)
    }
    fn size(&self) -> u64 {
        std::fs::metadata(&self.file).map_or(0, |m| m.len())
    }
    fn make(&self, bytes: u64) {
        let _ = std::fs::create_dir_all(all_data());
        if !std::fs::File::create(&self.file).is_ok_and(|f| f.set_len(bytes).is_ok()) {
            self.drop_it();
        }
    }
    pub fn keep(&self) {
        let all = self.need + LOSS;
        if self.size() < all && self.free() >= all + PLENTY {
            self.make(all);
        }
    }
    pub fn drop_it(&self) -> bool {
        std::fs::remove_file(&self.file).is_ok()
    }
    /// After a look that used it: as much as we gave, but `before` stays free as it was.
    pub fn take_back(&self, before: u64) {
        let bytes = self.free().saturating_sub(before).min(self.need + LOSS);
        if bytes >= self.need / 2 {
            self.make(bytes);
        }
    }
    /// May we write a recording now? `Some`: only because the file has given up its place; so much was free before.
    /// An error writes nothing.
    pub fn ask(&self) -> Result<Option<u64>, String> {
        let (before, ours) = (self.free(), self.size());
        if before >= self.need + SPARE {
            return Ok(None);
        }
        // Even the largest recording must fit into what we give and what is free.
        if ours > 0 && self.drop_it() && before + ours >= self.need {
            if self.free() + (1 << 20) >= before + ours {
                return Ok(Some(before));
            }
            self.take_back(before); // somebody else was faster
        }
        Err(format!("{FULL}: {} MB free, a recording needs {}", before >> 20, (self.need + SPARE) >> 20))
    }
}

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
        Self::below(&format!("{}\\Temp\\", windows()))
    }
    /// The same on another disk of this computer, when the one with Windows is full.
    pub fn elsewhere(need: u64) -> Option<Folder> {
        other_disks().into_iter().filter(|d| free_bytes(d).is_some_and(|b| b >= need + PLENTY)).find_map(|d| Self::below(&d).ok())
    }
    fn below(place: &str) -> Result<Folder, String> {
        let folder = format!("{place}{PRODUCT}-{}-{}", std::process::id(), qpc());
        make_folder(&folder, "").map_err(|e| format!("{folder}: {}", why(e)))?;
        OPEN.lock().unwrap_or_else(|e| e.into_inner()).push(folder.clone().into());
        Ok(Folder(folder.into()))
    }
    pub fn file(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

const FILE_PERSISTENT_ACLS: u32 = 8; // the file system keeps rights

/// The roots of the disks without Windows, "D:\". Only built-in ones that know who may read what: no sticks, no cards, no network.
fn other_disks() -> Vec<String> {
    let system = windows()[..1].to_uppercase();
    let fits = |root: &String| built_in(root) && unsafe {
        let mut can = 0;
        let w = wide(root);
        GetDriveTypeW(w.as_ptr()) == DRIVE_FIXED && GetVolumeInformationW(w.as_ptr(), null_mut(), 0, null_mut(), null_mut(), &mut can, null_mut(), 0) != 0 && can & FILE_PERSISTENT_ACLS != 0
    };
    ('A'..='Z').filter(|c| !system.starts_with(*c)).map(|c| format!("{c}:\\")).filter(fits).collect()
}

/// What killed copies have left on other disks. Once at the start, not before every look: such a disk may be asleep, and then
/// it takes seconds. So never wait for it.
pub fn sweep_other_disks() {
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(|| other_disks().iter().for_each(|d| sweep_in(d)));
}

impl Drop for Folder {
    fn drop(&mut self) {
        OPEN.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| *p != self.0);
        if !remove_folder(&self.0) {
            LEFT.lock().unwrap_or_else(|e| e.into_inner()).push(self.0.clone());
        }
    }
}

/// A real folder, no link, that belongs to the administrators. In Windows' folder for temporary files everybody may make
/// folders, also with our name, and swap them for a link while we are deleting: then we would delete the files of others.
/// Nobody else can change or move one of ours.
fn is_ours(p: &Path) -> bool {
    unsafe {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
        let h = Handle(CreateFileW(wide(&p.to_string_lossy()).as_ptr(), FILE_READ_ATTRIBUTES | READ_CONTROL, share, null(), OPEN_EXISTING, flags, null_mut()));
        let mut info = std::mem::zeroed::<BY_HANDLE_FILE_INFORMATION>();
        if GetFileInformationByHandle(h.0, &mut info) == 0 || info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != FILE_ATTRIBUTE_DIRECTORY {
            return false;
        }
        let (mut owner, mut sd) = (null_mut(), null_mut());
        if GetSecurityInfo(h.0, SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION, &mut owner, null_mut(), null_mut(), null_mut(), &mut sd) != 0 {
            return false;
        }
        let ours = IsWellKnownSid(owner, WinBuiltinAdministratorsSid) != 0 || IsWellKnownSid(owner, WinLocalSystemSid) != 0;
        LocalFree(sd);
        ours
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

/// A whole file, asked for in many parts at once. Behind the queue of a full disk every request waits, and one after the other they
/// added up to 10 to 22 s for our own 21 MB (seen on real Windows); together they wait once.
pub fn read_all(file: &str) -> std::io::Result<Vec<u8>> {
    use std::os::windows::fs::FileExt;
    const PART: usize = 1 << 20;
    let mut all = vec![0u8; std::fs::metadata(file)?.len() as usize];
    std::thread::scope(|s| {
        let mut parts = Vec::new();
        for (i, part) in all.chunks_mut(PART).enumerate() {
            // Each with a handle of its own: Windows does the requests of one handle one after the other.
            let read = move || -> std::io::Result<()> {
                let (f, mut done) = (std::fs::File::open(file)?, 0);
                while done < part.len() {
                    match f.seek_read(&mut part[done..], (i * PART + done) as u64)? {
                        0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
                        n => done += n,
                    }
                }
                Ok(())
            };
            parts.push(std::thread::Builder::new().stack_size(64 * 1024).spawn_scoped(s, read)?);
        }
        parts.into_iter().try_for_each(|p| p.join().unwrap_or_else(|_| Err(std::io::ErrorKind::Other.into())))
    })?;
    Ok(all)
}

/// Deletes what we could not delete before and what copies of us that were killed have left behind.
/// The folder of a copy that is still running (a test beside the installed program) stays.
pub fn sweep() {
    LEFT.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| !remove_folder(p));
    sweep_in(&format!("{}\\Temp", windows()));
}

/// Is there still a recording of ours in Windows' folder for temporary files?
fn leftovers() -> bool {
    let all = std::fs::read_dir(format!("{}\\Temp", windows())).into_iter().flatten().flatten();
    all.into_iter().any(|f| folder_owner(&f.file_name().to_string_lossy(), PRODUCT).is_some() && is_ours(&f.path()))
}

fn sweep_in(place: &str) {
    let me = std::env::current_exe().map(|p| file_name(&p.to_string_lossy()).to_string()).unwrap_or_default();
    let alive = |pid| open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION).and_then(|h| process_path(&h)).is_some_and(|p| file_name(&p).eq_ignore_ascii_case(&me));
    for old in std::fs::read_dir(place).into_iter().flatten().flatten() {
        let owner = folder_owner(&old.file_name().to_string_lossy(), PRODUCT);
        if owner.is_some_and(|pid| !alive(pid)) && is_ours(&old.path()) {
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
    let sid = user_sid().ok_or("Windows does not say who the user is")?;
    let xml = task_xml(&sid, &target().to_string_lossy(), at_logon);
    let bytes: Vec<u8> = [0xFEFFu16].into_iter().chain(xml.encode_utf16()).flat_map(u16::to_le_bytes).collect();
    std::fs::write(&file, bytes).map_err(|e| format!("{file}: {e}"))?;
    run("schtasks.exe", &["/Create", "/F", "/TN", &task(&sid), "/XML", &file])
}

/// Is a program installed that is older than we are?
pub fn older_one() -> Option<String> {
    let numbers = |v: &str| -> Vec<u32> { v.split('.').map(|n| n.parse().unwrap_or(0)).collect() };
    let old = file_version(&target())?;
    (numbers(&old) < numbers(env!("CARGO_PKG_VERSION"))).then_some(old)
}

/// Starts the installed program. False = it is not installed for this user.
pub fn start() -> bool {
    let started = target().exists() && user_sid().is_some_and(|sid| run("schtasks.exe", &["/Run", "/TN", &task(&sid)]).is_ok());
    // "Started" only means that Windows will try.
    started && (0..100).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        !find_running().is_null()
    })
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

/// Windows lets nobody overwrite or delete a program that is running, but it may be moved. So that the place is free at once: a
/// deletion at the next start of Windows would also hit a program that was installed again in the meantime.
fn out_of_the_way(p: &Path) -> std::io::Result<()> {
    if !p.exists() || std::fs::remove_file(p).is_ok() {
        return Ok(());
    }
    let old = format!("{}\\Temp\\{PRODUCT}-old-{}.exe", windows(), qpc());
    std::fs::rename(p, &old)?;
    unsafe { MoveFileExW(wide(&old).as_ptr(), null(), MOVEFILE_DELAY_UNTIL_REBOOT) };
    Ok(())
}

/// The entry in the Start menu, for all users. Whoever has quit the program finds it again there.
fn start_menu() -> PathBuf {
    PathBuf::from(folder(CSIDL_COMMON_PROGRAMS)).join(format!("{PRODUCT}.lnk"))
}

/// Elevated, called once. The program must live where only administrators can write: a task with highest rights
/// that starts a file anybody can replace would hand administrator rights to every program of the user.
pub fn install() -> Result<(), String> {
    leave_folder();
    let to = target();
    let from = std::env::current_exe().map_err(|e| e.to_string())?;
    stop_running();
    // Another user may be running the same file: then it stays as it is.
    let same = from == to || std::fs::read(&from).ok().is_some_and(|new| std::fs::read(&to).is_ok_and(|old| old == new));
    if !same {
        let new = to.with_extension("new");
        let put = || {
            std::fs::create_dir_all(to.parent().unwrap_or(Path::new(".")))?;
            std::fs::copy(&from, &new)?; // the old one stays until the new one is there
            out_of_the_way(&to)?;
            std::fs::rename(&new, &to)
        };
        put().map_err(|e| format!("{}: {e}", to.display()))?;
    }
    my_data_folder(); // `uninstall` sees from it whose tasks there are
    write_task(true)?;
    let exe = to.to_string_lossy();
    let remove = format!("\"{exe}\" uninstall");
    for (name, value) in [("DisplayName", PRODUCT), ("DisplayIcon", &*exe), ("UninstallString", &remove), ("Publisher", PRODUCT), ("DisplayVersion", env!("CARGO_PKG_VERSION"))] {
        let _ = run("reg.exe", &["add", &uninstall_key(), "/v", name, "/t", "REG_SZ", "/d", value, "/f"]);
    }
    if !shortcut(&exe, &start_menu().to_string_lossy()) {
        note!("no entry in the Start menu");
    }
    if start() {
        Ok(())
    } else {
        Err(format!("Windows did not start {PRODUCT}"))
    }
}

/// Removes everything of all users, the history included.
pub fn uninstall() -> Result<(), String> {
    leave_folder();
    stop_running();
    // Other users who are logged in may run it too, and their windows cannot be reached from here.
    let name = file_name(&target().to_string_lossy()).to_string();
    let _ = run("taskkill.exe", &["/F", "/IM", &name, "/FI", &format!("PID ne {}", std::process::id())]);
    for n in crate::etw::names(true) {
        crate::etw::stop(&n);
    }
    // Nobody will start again and clean up what a program left that was killed.
    for _ in 0..20 {
        sweep();
        other_disks().iter().for_each(|d| sweep_in(d));
        if !leftovers() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100)); // Windows still writes the end of a recording
    }
    let mine = user_sid().unwrap_or_default();
    let mut r = run("schtasks.exe", &["/Delete", "/F", "/TN", &task(&mine)]);
    let _ = run("reg.exe", &["delete", &uninstall_key(), "/f"]);
    let _ = std::fs::remove_file(start_menu());
    for user in std::fs::read_dir(all_data()).into_iter().flatten().flatten() {
        let sid = user.file_name().to_string_lossy().into_owned();
        if sid != mine {
            let _ = run("schtasks.exe", &["/Delete", "/F", "/TN", &task(&sid)]);
        }
        for f in ["settings.txt", "history.txt", crate::tray::PAGE, "advice.html"] {
            let _ = std::fs::remove_file(user.path().join(f));
        }
        let _ = std::fs::remove_dir(user.path());
    }
    let _ = std::fs::remove_file(all_data().join("room"));
    let _ = std::fs::remove_dir(all_data());
    if let Err(e) = out_of_the_way(&target()) {
        r = r.and(Err(format!("{}: {e}", target().display())));
    }
    let _ = std::fs::remove_dir(target().parent().unwrap_or(Path::new("")));
    r
}

/// Starts ourselves again with administrator rights; Windows asks the user. False = the user said no.
pub fn run_elevated(args: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let (verb, file, args) = (wide("runas"), wide(&exe.to_string_lossy()), wide(args));
    unsafe {
        let mut x: SHELLEXECUTEINFOW = std::mem::zeroed();
        x.cbSize = size_of_val(&x) as u32;
        x.fMask = SEE_MASK_NOCLOSEPROCESS;
        (x.lpVerb, x.lpFile, x.lpParameters, x.nShow) = (verb.as_ptr(), file.as_ptr(), args.as_ptr(), SW_SHOWNORMAL);
        if ShellExecuteExW(&mut x) == 0 {
            return false;
        }
        WaitForSingleObject(Handle(x.hProcess).0, INFINITE);
    }
    true
}

/// Opens a file or an ms-settings: address with the user's normal rights: the running Explorer does it for us.
/// Starting it directly would start the user's browser as administrator.
pub fn open(what: &str) {
    // Whoever was clicked may come to the front, and he may pass that on: to Explorer and from there to the browser. Without it
    // the page opens behind all other windows.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let _ = Command::new(format!("{}\\explorer.exe", windows())).arg(what).spawn();
}
