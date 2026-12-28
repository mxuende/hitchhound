//! The part a person sees: icon, menu, note, history. Everything here sleeps until Windows sends a message.
use crate::etw::names;
use crate::hub::{self, Cfg, Fresh, Hub, FRESH, GREW, WM_FRESH, WM_TRAY};
use crate::logic::{grow, replace, Notes, NOTE_LATE_S};
use crate::setup::{self, data_folder, my_data_folder};
use crate::sys::*;
use lagcam_face::{note, note_for, page, when::day_of, words, Act, Choice, Hiccup, Lang, Report, PRODUCT};
use std::cell::RefCell;
use std::io::Write;
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// From a note (which has its own thread) to the window thread.
const WM_CHOICE: u32 = WM_APP + 4;
static CHOICES: Mutex<Vec<(Choice, String)>> = Mutex::new(Vec::new());
/// A second start of the program asks the first one to show the page.
/// The page "see what happened"; written anew every time it is opened.
pub const PAGE: &str = "freezes.html";

fn show_message() -> u32 {
    unsafe { RegisterWindowMessageW(wide(&format!("{PRODUCT}.Show")).as_ptr()) }
}

const LAST: usize = 1;
const HISTORY: usize = 2;
const PAUSE: usize = 3;
const UNMUTE: usize = 4;
const AUTOSTART: usize = 5;
const QUIT: usize = 6;
/// The language of Windows; the ones after it are the languages in the order of `Lang::all`.
const LANGUAGE: usize = 100;


/// The first of the user's display languages that we speak.
fn language_of_windows() -> Lang {
    let (mut n, mut len, mut text) = (0, 512, [0u16; 512]);
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut n, text.as_mut_ptr(), &mut len) } == 0 {
        return Lang::En;
    }
    let names = String::from_utf16_lossy(&text[..(len as usize).min(text.len())]);
    Lang::for_windows(names.split('\0').filter(|n| !n.is_empty()))
}

struct Settings {
    /// Only if the user chose one in the menu.
    chosen: Option<Lang>,
    lang: Lang,
    autostart: bool,
    muted: Vec<String>,
    notes: Notes,
}

impl Settings {
    fn load() -> Settings {
        let mut s = Settings { chosen: None, lang: language_of_windows(), autostart: true, muted: vec![], notes: Notes::default() };
        for line in std::fs::read_to_string(data_folder().join("settings.txt")).unwrap_or_default().lines() {
            match line.split_once('=') {
                Some(("lang", v)) => s.choose(Lang::find(v)),
                Some(("autostart", v)) => s.autostart = v != "0",
                Some(("mute", v)) => s.muted.push(v.into()),
                Some(("day", v)) => s.notes.day = v.parse().unwrap_or(0),
                Some(("shown", v)) => s.notes.shown.push(v.into()),
                _ => {}
            }
        }
        s
    }

    /// `None`: whatever Windows speaks.
    fn choose(&mut self, lang: Option<Lang>) {
        self.chosen = lang;
        self.lang = lang.unwrap_or_else(language_of_windows);
    }

    fn save(&self) {
        let mut t = format!("autostart={}\nday={}\n", self.autostart as u8, self.notes.day);
        self.chosen.iter().for_each(|l| t += &format!("lang={}\n", l.code()));
        self.muted.iter().for_each(|m| t += &format!("mute={m}\n"));
        self.notes.shown.iter().for_each(|m| t += &format!("shown={m}\n"));
        let _ = std::fs::write(my_data_folder().join("settings.txt"), t);
    }
}

/// Newest last. Damaged lines are left out.
fn history() -> Vec<Hiccup> {
    String::from_utf8_lossy(&std::fs::read(data_folder().join("history.txt")).unwrap_or_default()).lines().filter_map(Hiccup::from_line).collect()
}

fn rewrite(all: &[Hiccup]) {
    let text: String = all.iter().map(|h| h.to_line() + "\n").collect();
    let _ = std::fs::write(my_data_folder().join("history.txt"), text);
}

fn remember(new: &Fresh) {
    let h = &new.hiccup;
    let file = my_data_folder().join("history.txt");
    if std::fs::metadata(&file).is_ok_and(|m| m.len() > 512 * 1024) {
        let all = history();
        rewrite(&all[all.len() / 2..]);
    }
    if new.again {
        let mut all = history();
        if replace(&mut all, h) {
            return rewrite(&all);
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&file) {
        let _ = f.write_all(format!("{}\n", h.to_line()).as_bytes());
    }
}

struct App {
    hub: Hub,
    settings: Settings,
    last: Option<Hiccup>,
    show: u32,
    taskbar: u32,
    broken: bool,
}

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });

/// Short borrows only: menus and message boxes call the window procedure again from inside.
fn with<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

fn icon(hwnd: HWND, what: NOTIFY_ICON_MESSAGE) {
    let Some((lang, paused, broken)) = with(|a| (a.settings.lang, a.hub.paused(), a.broken)) else { return };
    let m = words::menu(lang);
    let tip = format!("{PRODUCT}\n{}", if broken { m.cannot_record } else if paused { m.paused } else { m.watching });
    unsafe {
        let mut n: NOTIFYICONDATAW = zeroed();
        n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        n.hWnd = hwnd;
        n.uID = 1;
        n.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        n.uCallbackMessage = WM_TRAY;
        n.hIcon = LoadImageW(GetModuleHandleW(null()), 1 as _, IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), LR_SHARED) as _;
        for (to, c) in n.szTip[..127].iter_mut().zip(tip.encode_utf16()) {
            *to = c;
        }
        Shell_NotifyIconW(what, &n);
    }
}

fn menu(hwnd: HWND) {
    let Some((lang, chosen, paused, last, muted, autostart)) = with(|a| (a.settings.lang, a.settings.chosen, a.hub.paused(), a.last.is_some(), !a.settings.muted.is_empty(), a.settings.autostart)) else { return };
    let w = words::menu(lang);
    unsafe {
        let m = CreatePopupMenu();
        let l = CreatePopupMenu();
        let add = |m, flags: u32, id: usize, text: &str| AppendMenuW(m, MF_STRING | flags, id, wide(text).as_ptr());
        let tick = |on| if on { MF_CHECKED } else { 0 };
        add(m, if last { 0 } else { MF_GRAYED }, LAST, if last { w.last_hiccup } else { w.nothing_yet });
        add(m, 0, HISTORY, w.open_history);
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        add(m, 0, PAUSE, if paused { w.resume } else { w.pause });
        if muted {
            add(m, 0, UNMUTE, w.unmute_all);
        }
        add(m, tick(autostart), AUTOSTART, w.start_with_windows);
        add(l, tick(chosen.is_none()), LANGUAGE, w.same_as_windows);
        AppendMenuW(l, MF_SEPARATOR, 0, null());
        for (i, one) in Lang::all().enumerate() {
            add(l, tick(chosen == Some(one)), LANGUAGE + 1 + i, one.name());
        }
        add(m, MF_POPUP, l as usize, w.language);
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        add(m, 0, QUIT, w.quit);
        let mut p = zeroed();
        GetCursorPos(&mut p);
        SetForegroundWindow(hwnd); // otherwise the menu stays when the user clicks elsewhere
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, 0, hwnd, null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(m); // takes the language menu with it
        if id != 0 {
            command(hwnd, id as usize);
        }
    }
}

fn command(hwnd: HWND, id: usize) {
    match id {
        LAST => {
            if let Some((Some(h), lang)) = with(|a| (a.last.clone(), a.settings.lang)) {
                show_note(hwnd, h, lang, true);
            }
        }
        HISTORY => open_page(""),
        PAUSE => {
            with(|a| a.hub.pause(!a.hub.paused()));
            icon(hwnd, NIM_MODIFY);
        }
        UNMUTE => change(|s| s.muted.clear()),
        AUTOSTART => {
            let on = with(|a| !a.settings.autostart).unwrap_or(true);
            match setup::write_task(on) {
                Ok(()) => change(|s| s.autostart = on),
                Err(e) => say(&e),
            }
        }
        LANGUAGE.. => {
            change(|s| s.choose(id.checked_sub(LANGUAGE + 1).and_then(|i| Lang::all().nth(i))));
            icon(hwnd, NIM_MODIFY);
        }
        QUIT => unsafe {
            DestroyWindow(hwnd);
        },
        _ => {}
    }
}

fn change(f: impl FnOnce(&mut Settings)) {
    with(|a| {
        f(&mut a.settings);
        a.settings.save();
    });
}

pub fn say(text: &str) {
    unsafe { MessageBoxW(null_mut(), wide(text).as_ptr(), wide(PRODUCT).as_ptr(), MB_OK | MB_SETFOREGROUND) };
}

/// Writes the page and opens it in the user's browser. `at` = a place on the page.
fn open_page(at: &str) {
    note::close(); // the page says the same and more, and must not lie under it
    let Some(lang) = with(|a| a.settings.lang) else { return };
    let page = page::render(&Report { history: &history(), now: local_now(), lang });
    let file = my_data_folder().join(PAGE);
    let mut open = file.clone();
    if let Err(e) = std::fs::write(&file, page) {
        return say(&e.to_string());
    }
    if !at.is_empty() {
        // Explorer opens files, not places inside files: a second small file jumps there.
        open = data_folder().join("advice.html");
        let _ = std::fs::write(&open, format!("<!doctype html><meta http-equiv=\"refresh\" content=\"0;url={PAGE}#{at}\">"));
    }
    setup::open(&open.to_string_lossy());
}

/// After a freeze people go on typing at once, and a note would come right into it. So it waits until mouse and keyboard have
/// rested for 2 s, but not for ever, and only the newest one.
fn a_good_moment() -> bool {
    static NEWEST: AtomicU32 = AtomicU32::new(0);
    let me = NEWEST.fetch_add(1, Relaxed) + 1;
    let begin = Instant::now();
    loop {
        let ago = input_ago_ms();
        if ago >= REST_MS {
            return NEWEST.load(Relaxed) == me;
        }
        if begin.elapsed() > Duration::from_secs(60) || NEWEST.load(Relaxed) != me {
            return false;
        }
        std::thread::sleep(Duration::from_millis(REST_MS - ago + 20));
    }
}
const REST_MS: u64 = 2_000;

/// `asked`: the user chose it in the menu, so it comes up whatever Windows thinks of the moment.
fn show_note(hwnd: HWND, h: Hiccup, lang: Lang, asked: bool) {
    let hwnd = hwnd as isize;
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
        let c = if asked || a_good_moment() {
            let mut n = note_for(&h, lang, &[Act::OpenSettings("")]);
            n.asked |= asked;
            note::show(&n, lang)
        } else {
            Choice::NotShown // it is in the list anyway
        };
        CHOICES.lock().unwrap_or_else(|e| e.into_inner()).push((c, words::mute_key(&h)));
        unsafe { PostMessageW(hwnd as HWND, WM_CHOICE, 0, 0) };
    });
}

fn fresh(hwnd: HWND) {
    let all = std::mem::take(&mut *FRESH.lock().unwrap_or_else(|e| e.into_inner()));
    all.iter().for_each(remember);
    grown();
    // One look can explain several freezes at the same moment; the longest one is the one that was felt.
    let Some(h) = all.into_iter().filter(|f| !f.starting).map(|f| f.hiccup).max_by_key(|h| h.verdict.took) else { return };
    let key = words::mute_key(&h);
    let note = with(|a| {
        // "Show the last one" in the menu: rather one with an answer than one of a row that we did not look into.
        if !h.unrecorded.spared() || a.last.as_ref().is_none_or(|l| l.unrecorded.spared() || h.at - l.at >= 600) {
            a.last = Some(h.clone());
        }
        let s = &mut a.settings;
        let show = local_now() - h.at <= NOTE_LATE_S && !s.muted.contains(&key) && s.notes.allow(day_of(h.at), &key, &h.verdict);
        if show {
            s.save();
        }
        show.then_some(s.lang)
    });
    if let Some(Some(lang)) = note {
        show_note(hwnd, h, lang, false);
    }
}

/// Corrects the length of freezes we looked at while they were still going on.
fn grown() {
    let mut grew = GREW.lock().unwrap_or_else(|e| e.into_inner());
    if grew.is_empty() {
        return;
    }
    let mut all = history();
    let now = local_now();
    let before = grew.len();
    grew.retain(|(victim, ms)| !grow(&mut all, victim, *ms, now)); // the rest waits for its verdict
    if grew.len() < before {
        rewrite(&all);
        with(|a| a.last = all.pop());
    }
    let extra = grew.len().saturating_sub(8);
    grew.drain(..extra);
}

fn chosen() {
    let all = std::mem::take(&mut *CHOICES.lock().unwrap_or_else(|e| e.into_inner()));
    for (choice, key) in all {
        match choice {
            Choice::OpenPage => open_page(""),
            Choice::OpenAdvice => open_page("advice"),
            Choice::Act(Act::OpenSettings(address)) => setup::open(address),
            Choice::Mute => change(|s| s.muted.push(key)),
            // Nobody saw it, so it does not count as one of today's three, nor as "said already".
            Choice::NotShown => change(|s| s.notes.shown.retain(|k| *k != key)),
            _ => {}
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if let Some(Some(r)) = with(|a| a.hub.message(hwnd, msg, w)) {
        return r;
    }
    match msg {
        WM_TRAY if matches!(l as u32, WM_RBUTTONUP | WM_CONTEXTMENU) => menu(hwnd),
        WM_TRAY if l as u32 == WM_LBUTTONUP => open_page(""),
        WM_FRESH => fresh(hwnd),
        WM_CHOICE => chosen(),
        WM_WTSSESSION_CHANGE => {
            match w as u32 {
                WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => drop(with(|a| a.hub.switched(false))),
                WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => drop(with(|a| a.hub.switched(true))),
                _ => {}
            }
        }
        // Windows does not wait for us after this message, so stop recording inside it.
        WM_ENDSESSION if w != 0 => {
            with(|a| a.hub.quit()); // first, or it would notice the end and start again
            for n in names(true) {
                crate::etw::stop(&n);
            }
        }
        WM_DESTROY => {
            icon(hwnd, NIM_DELETE);
            PostQuitMessage(0);
        }
        _ => match with(|a| (a.show, a.taskbar)) {
            Some((s, _)) if msg == s => open_page(""),
            Some((_, t)) if msg == t => icon(hwnd, NIM_ADD), // Explorer was restarted
            _ => return DefWindowProcW(hwnd, msg, w, l),
        },
    }
    0
}

/// The installed program. Returns when the user quits.
pub fn run(cfg: Cfg) -> Result<(), String> {
    let _one = unsafe { Handle(CreateMutexW(null(), 1, wide(&format!("Local\\{PRODUCT}")).as_ptr())) };
    if last_error() == ERROR_ALREADY_EXISTS {
        poke();
        return Ok(());
    }
    setup::leave_folder();
    setup::sweep();
    setup::sweep_other_disks();
    let hub = Hub::new(cfg);
    let settings = Settings::load();
    let lang = settings.lang;
    let (show, taskbar) = unsafe { (show_message(), RegisterWindowMessageW(wide("TaskbarCreated").as_ptr())) };
    let last = history().pop();
    APP.with(|a| *a.borrow_mut() = Some(App { hub: hub.clone(), settings, last, show, taskbar, broken: false }));
    let hwnd = hub::window(Some(proc));
    // We run with higher rights than Explorer; without this Windows drops its messages to us.
    for m in [show, taskbar, WM_TRAY] {
        unsafe { ChangeWindowMessageFilterEx(hwnd, m, MSGFLT_ALLOW, null_mut()) };
    }
    unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) };
    // First the recording: the icon needs an answer from Explorer, and Explorer may be the one that hangs.
    let running = hub.run(hwnd);
    with(|a| a.broken = running.is_err());
    icon(hwnd, NIM_ADD);
    if let Err(e) = &running {
        say(&format!("{}\n\n{e}", words::menu(lang).cannot_record));
    }
    pump();
    note::close();
    drop(running);
    setup::farewell();
    Ok(())
}

pub fn pump() {
    unsafe {
        let mut m = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

/// True when a running LagCam was asked to show its page.
pub fn poke() -> bool {
    let w = setup::find_running();
    !w.is_null() && unsafe {
        AllowSetForegroundWindow(ASFW_ANY); // see `setup::open`
        PostMessageW(w, show_message(), 0, 0) != 0
    }
}

/// Somebody double-clicked the file.
pub fn started_by_hand() -> Result<(), String> {
    let older = setup::older_one();
    if older.is_none() && (poke() || (setup::start() && poke())) {
        return Ok(());
    }
    let lang = Settings::load().lang;
    let ask = |text: &str, buttons| unsafe { MessageBoxW(null_mut(), wide(text).as_ptr(), wide(PRODUCT).as_ptr(), buttons | MB_ICONINFORMATION | MB_SETFOREGROUND | MB_TOPMOST) == IDOK };
    if !may_be_admin() {
        // The password of another account would not help: the program would then belong to that one.
        ask(&words::no_admin(lang), MB_OK);
        return Ok(());
    }
    let text = older.map_or(words::menu(lang).needs_admin.into(), |old| words::update(lang, &old, env!("CARGO_PKG_VERSION")));
    if ask(&text, MB_OKCANCEL) {
        // The icon alone is easily missed. We show the page, not the installer: it was us who was clicked, so it may come to the front.
        if setup::run_elevated("install") {
            poke();
        }
    }
    Ok(())
}

