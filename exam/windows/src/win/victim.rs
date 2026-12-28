//! The program that freezes: a real window whose one thread answers messages and shows a new
//! picture about sixty times a second. It writes down every silence of its own, to the tick.

use super::cast::{from_start, make_big_file, make_file, note, Orders, Play, BIG_FILE, CHAT_END_MS, CHAT_EVERY_MS, CHAT_MS};
use super::sys::*;
use crate::json::Json;
use crate::plan::*;
use crate::rng::Rng;
use std::io::{Read, Write};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TITLE: &str = "arena victim";
const FRAME_MS: f64 = 1000.0 / 60.0;
/// The question put to the hung window.
const ASK: u32 = WM_APP + 1;
/// How much processor time the victim's "click" costs when nobody interferes.
const CLICK_MS: f64 = 60.0;
/// The victim gives up on slow reads after this long, so that no stall reaches two seconds.
const PATIENCE_MS: f64 = 1_400.0;
/// What the victim looks through in the memory round: a file it sees as memory, like its own code.
const BOOK_MB: usize = 400;

unsafe extern "system" fn procedure(w: HWND, msg: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    match msg {
        ASK => 42,
        WM_CLOSE => 0,
        WM_RENDERFORMAT => {
            hand_over();
            0
        }
        // A lone Alt key opens the window's menu, and DefWindowProc then waits there for a choice.
        // Tried on real Windows: the window was silent until the menu was closed from outside.
        WM_SYSCOMMAND if (a & 0xFFF0) as u32 == SC_KEYMENU => 0,
        _ => DefWindowProcW(w, msg, a, b),
    }
}

pub fn window(title: &str, class: &str, visible: bool) -> Result<HWND, String> {
    unsafe {
        let (class, title) = (wide(class), wide(title));
        let me = GetModuleHandleW(null());
        let c = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: me,
            lpszClassName: class.as_ptr(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..std::mem::zeroed()
        };
        RegisterClassW(&c);
        let style = WS_OVERLAPPEDWINDOW | if visible { WS_VISIBLE } else { 0 };
        let w = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), style, 60, 60, 520, 340, null_mut(), null_mut(), me, null());
        if w.is_null() {
            return Err(last_error("the window could not be made"));
        }
        Ok(w)
    }
}

/// Answers everything that is waiting.
pub fn pump() {
    unsafe {
        let mut m: MSG = std::mem::zeroed();
        while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
            MESSAGE.store(m.message, Ordering::Relaxed);
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

/// Sleeps until a message comes or the time is up.
pub fn rest(milliseconds: f64) {
    if milliseconds > 0.0 {
        unsafe { MsgWaitForMultipleObjectsEx(0, null(), milliseconds.ceil() as u32, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
    }
}

/// Brings the window to the front, as if somebody had just clicked on it. Windows only lets the
/// program do that which made the last input, so a mouse move by nothing is made, then a key press.
pub fn to_front(w: HWND) {
    unsafe {
        ShowWindow(w, SW_SHOW);
        let mut i: INPUT = std::mem::zeroed();
        i.r#type = INPUT_MOUSE;
        i.Anonymous.mi.dwFlags = MOUSEEVENTF_MOVE;
        SendInput(1, &i, std::mem::size_of::<INPUT>() as i32);
        SetForegroundWindow(w);
        if GetForegroundWindow() != w {
            alt_key();
            SetForegroundWindow(w);
        }
        if GetForegroundWindow() != w {
            click_on(w);
        }
        let other = GetForegroundWindow();
        if other != w && !other.is_null() {
            // As one input queue with the one in front, a program may hand the front on.
            let (me, them) = (GetCurrentThreadId(), GetWindowThreadProcessId(other, null_mut()));
            AttachThreadInput(me, them, 1);
            BringWindowToTop(w);
            SetForegroundWindow(w);
            AttachThreadInput(me, them, 0);
        }
    }
}

/// Lifts the window above all others for a moment and clicks in its middle.
unsafe fn click_on(w: HWND) {
    let mut r: RECT = std::mem::zeroed();
    if GetWindowRect(w, &mut r) == 0 {
        return;
    }
    let stay = SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
    SetWindowPos(w, HWND_TOPMOST, 0, 0, 0, 0, stay);
    SetCursorPos((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    for flags in [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP] {
        let mut i: INPUT = std::mem::zeroed();
        i.r#type = INPUT_MOUSE;
        i.Anonymous.mi.dwFlags = flags;
        SendInput(1, &i, std::mem::size_of::<INPUT>() as i32);
    }
    pump();
    rest(100.0);
    pump();
    SetWindowPos(w, HWND_NOTOPMOST, 0, 0, 0, 0, stay);
}

/// The kind of a window and the program it belongs to.
fn describe(w: HWND) -> String {
    let mut class = [0u16; 128];
    let mut path = [0u16; 512];
    let mut len = path.len() as u32;
    let mut pid = 0;
    unsafe {
        let n = GetClassNameW(w, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
        GetWindowThreadProcessId(w, &mut pid);
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if p.is_null() || QueryFullProcessImageNameW(p, 0, path.as_mut_ptr(), &mut len) == 0 {
            len = 0;
        }
        if !p.is_null() {
            CloseHandle(p);
        }
        let path = String::from_utf16_lossy(&path[..len as usize]);
        format!("{} of {} {pid}", String::from_utf16_lossy(&class[..n]), path.rsplit('\\').next().unwrap_or("?"))
    }
}

/// Before anybody plays: brings the window to the front and puts away what does not let it. Windows 11
/// on GitHub's ARM machines shows a full screen window of its own that stays until somebody closes it.
fn clear_front(w: HWND) -> bool {
    for _ in 0..10 {
        to_front(w);
        pump();
        rest(100.0);
        let other = unsafe { GetForegroundWindow() };
        if other == w {
            return true;
        }
        if !other.is_null() {
            note(&format!("puts away {}", describe(other)));
            unsafe { ShowWindowAsync(other, SW_MINIMIZE) };
        }
        let until = qpc() + ticks(500.0);
        while qpc() < until {
            pump();
            rest(20.0);
        }
    }
    false
}

/// A window that belongs neither to this play nor to a contestant. One of a contestant in front of the
/// victim would be its own fault, and is never an excuse.
fn foreign(w: HWND) -> bool {
    let who = if w.is_null() { return false } else { describe(w) };
    !who.starts_with("Arena") && !["lagcam", "wtfis", "stutto"].iter().any(|c| who.contains(c))
}

unsafe fn alt_key() {
    keybd_event(VK_MENU as u8, 0, 0, 0);
    keybd_event(VK_MENU as u8, 0, KEYEVENTF_KEYUP, 0);
}

pub fn prepare(o: Orders) -> Result<Play, String> {
    step("preparing what it will wait for", 60.0);
    let act = action(&o)?;
    step("making the window", 20.0);
    let w = window(TITLE, "ArenaVictim", true)?;
    step("Direct3D", 20.0);
    let mut screen = Screen::new(w);
    step("bringing the window to the front", 20.0);
    if !clear_front(w) {
        note("the window does not get to the front");
    }
    step("showing the first pictures", 20.0);
    // A few pictures before "ready", so that the first one does not count as a stall.
    for _ in 0..30 {
        pump();
        screen.show();
        rest(FRAME_MS);
    }
    step_done();
    println!("{}", Json::obj([("picture", screen.kind().into()), ("tid", unsafe { GetCurrentThreadId() }.into())]));
    Ok(Box::new(move |start| {
        // The window stays alive while the runner starts the contestant.
        let start = loop {
            match start.try_recv() {
                Ok(t) => break t,
                Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => {}
            }
            pump();
            screen.show();
            rest(FRAME_MS);
        };
        to_front(w);
        play(&o, start, act, w, &mut screen)
    }))
}

fn play(o: &Orders, start: i64, mut act: Action, w: HWND, screen: &mut Screen) {
    let moments: Vec<(i64, i64)> = o
        .plan
        .stalls
        .iter()
        .map(|s| {
            let begin = start + ticks(f64::from(s.at_ms + 2 * LEAD_MS));
            (begin, begin + ticks(f64::from(s.hold_ms)))
        })
        .collect();
    // From when to when the culprit means to be at it.
    let before = 2 * LEAD_MS + if o.plan.cause.plain() == Cause::Memory && !o.plan.cause.after_shortage() { PRESSURE_MS } else { 0 };
    let windows: Vec<(i64, i64)> = moments.iter().map(|(begin, end)| (begin - ticks(f64::from(before)), *end)).collect();
    let mut next = 0;
    let mut next_chat = 0;
    let mut acted: Option<usize> = None;
    pump();
    let mut alive = qpc();
    let mut frame = alive;
    // Who took the front, and when.
    let mut had = w;
    let mut told = 0;
    let mut next_try = 0;
    loop {
        pump();
        let now = qpc();
        let has = unsafe { GetForegroundWindow() };
        if has != had && told < 8 {
            let who = if has == w { "the victim".into() } else if has.is_null() { "nobody".into() } else { describe(has) };
            note(&format!("in front from {:.0} ms on: {who}", ms(now - start)));
            told += 1;
        }
        // Whoever works with the victim clicks on it again when something of Windows pushes itself in
        // front. Not if it is one of the contestants: that would be its fault, and has to be seen.
        // One try is not always enough, and one that falls into a freeze is not made at all.
        if has != w && now >= next_try && !has.is_null() && !moments.iter().zip(&windows).any(|(m, c)| now > c.0 - ticks(300.0) && now < m.1) {
            if foreign(has) {
                to_front(w);
                next_try = qpc() + ticks(500.0);
            }
        }
        let before = had;
        had = has;
        // The culprit may already strike before the victim gets to its own part, so every long
        // silence while the culprit is at it belongs to that planned stall.
        let while_held = || windows.iter().position(|(from, to)| now > *from && alive < *to);
        let long = ms(now - alive) >= STALL_MS;
        if acted.is_some() || long {
            let planned = acted.or_else(while_held);
            let front = unsafe { GetForegroundWindow() } == w;
            println!(
                "{}",
                Json::obj([
                    ("planned", planned.map_or(Json::Null, |i| i.into())),
                    ("from_qpc", alive.into()),
                    ("to_qpc", now.into()),
                    ("ms", ms(now - alive).into()),
                    ("in_front", front.into()),
                    ("behind", (before != w && foreign(before)).into()),
                ])
            );
            let _ = std::io::stdout().flush();
        }
        acted = None;
        alive = now;
        if let Some(&(_, end)) = moments.get(next).filter(|m| now >= m.0) {
            act(next, end);
            acted = Some(next);
            next += 1;
            continue;
        }
        // Real programs have usually asked the same question before, and got a quick answer.
        let chat = |(begin, _): &(i64, i64)| now > begin - ticks(CHAT_MS) && now < begin - ticks(CHAT_END_MS);
        if o.plan.cause.known() && now >= next_chat && moments.get(next).is_some_and(chat) {
            act(0, 0);
            next_chat = qpc() + ticks(f64::from(CHAT_EVERY_MS));
        }
        if now >= frame {
            screen.show();
            frame = (frame + ticks(FRAME_MS)).max(now);
        }
        rest(ms(frame - qpc()));
    }
}

/// What the victim does at a planned moment. It is told which one it is and when the culprit means
/// to let go; only a victim that is itself at fault makes use of the second.
type Action = Box<dyn FnMut(usize, i64)>;

fn action(o: &Orders) -> Result<Action, String> {
    let p = &o.plan;
    Ok(match p.cause.plain() {
        Cause::Chain2Known | Cause::SlowNetKnown | Cause::OwnWorkBack | Cause::HogBack | Cause::Chain3Back | Cause::HungWindowBack | Cause::HogAlone | Cause::Chain3Alone | Cause::MemoryStart | Cause::MemoryOld | Cause::MemorySwap | Cause::HungWindowAsked | Cause::Broadcast => {
            return Err("not a plain cause".into())
        }
        Cause::Hog | Cause::HighBurst | Cause::ChildSwarm => {
            work(1.0); // measures how fast this processor is, before it matters
            Box::new(|_, _| work(CLICK_MS))
        }
        Cause::Mutex | Cause::Chain2 | Cause::Chain3 => {
            let m = mutex(p.object(1))?;
            Box::new(move |_, _| {
                lock(&m);
                unlock(&m);
            })
        }
        Cause::FileLock => {
            let f = open(&o.file(p.object(3)), Open::Shared)?;
            Box::new(move |_, _| {
                if lock_file(&f) {
                    unlock_file(&f);
                }
            })
        }
        Cause::FileOpen => {
            let path = o.file(p.object(3));
            Box::new(move |_, _| while open(&path, Open::Shared).is_err() { sleep_ms(15) })
        }
        Cause::HelperFlood => {
            let c = Caller::connect(p.object(0))?;
            // Flooded, the helper takes about 160 ms for an answer, otherwise 4 ms.
            let questions: Vec<u32> = p.stalls.iter().map(|s| s.hold_ms.div_ceil(160)).collect();
            Box::new(move |i, _| (0..questions[i]).for_each(|_| drop(c.ask(0))))
        }
        Cause::HungWindow => {
            let class = wide(p.object(0));
            let until = qpc() + ticks(10_000.0);
            let other = loop {
                let w = unsafe { FindWindowW(class.as_ptr(), null()) };
                if !w.is_null() {
                    break w as usize;
                }
                if qpc() > until {
                    return Err("the other window did not appear".into());
                }
                sleep_ms(20);
            };
            let all = p.cause == Cause::Broadcast;
            // A message nobody knows: every window answers it at once and does nothing.
            let word = unsafe { RegisterWindowMessageW(wide(p.object(3)).as_ptr()) };
            Box::new(move |_, _| unsafe {
                if all {
                    let mut answer = 0;
                    SendMessageTimeoutW(HWND_BROADCAST, word, 0, 0, SMTO_NORMAL, 5_000, &mut answer);
                } else {
                    SendMessageW(other as HWND, ASK, 0, 0);
                }
            })
        }
        Cause::Paste => Box::new(|n, _| unsafe {
            let until = qpc() + ticks(1_000.0);
            while OpenClipboard(null_mut()) == 0 {
                if qpc() > until {
                    return note(&format!("paste {}: somebody else kept the clipboard open", n + 1));
                }
                sleep_ms(5);
            }
            let text = GetClipboardData(TEXT);
            CloseClipboard();
            if text.is_null() {
                note(&format!("paste {}: got nothing", n + 1));
            }
        }),
        Cause::SlowNet => {
            let port = std::fs::read_to_string(o.file(p.object(4))).map_err(|e| e.to_string())?;
            let mut s = std::net::TcpStream::connect(format!("127.0.0.1:{}", port.trim())).map_err(|e| e.to_string())?;
            let _ = s.set_nodelay(true);
            Box::new(move |_, end| {
                let mut b = [0u8; 8];
                if s.write_all(&end.to_le_bytes()).is_ok() {
                    let _ = s.read_exact(&mut b);
                }
            })
        }
        Cause::DiskFlood => {
            let path = o.file(p.object(8));
            make_big_file(&path)?;
            let f = open(&path, Open::Direct)?;
            let mut b = Block::new(64 << 10).ok_or("no memory")?;
            let mut r = Rng::new(p.seed ^ 5);
            let mut read = move || read_at(&f, u64::from(r.range(0, (BIG_FILE >> 16) as u32 - 1)) << 16, b.bytes());
            // As many reads as an undisturbed disk does in about 40 ms.
            let t = qpc();
            (0..100).for_each(|_| drop(read()));
            let each = (ms(qpc() - t) / 100.0).max(0.01);
            let n = (40.0 / each).clamp(4.0, 4_000.0) as u32;
            note(&format!("{n} reads of {each:.3} ms"));
            Box::new(move |_, _| {
                let t = qpc();
                let mut done = 0;
                while done < n && ms(qpc() - t) < PATIENCE_MS {
                    read();
                    done += 1;
                }
            })
        }
        Cause::Memory => {
            // It keeps this until the end.
            let book: &'static [u8] = if p.cause == Cause::MemorySwap {
                let b = Box::leak(Box::new(Block::new(BOOK_MB << 20).ok_or("no memory")?));
                let mut r = Rng::new(p.seed);
                b.bytes().chunks_mut(8).for_each(|c| c.copy_from_slice(&r.next().to_le_bytes()));
                b.bytes()
            } else {
                let path = o.file(p.object(8));
                make_file(&path, BOOK_MB as u64)?;
                Box::leak(Box::new(Mapped::new(&open(&path, Open::Shared)?, BOOK_MB << 20)?)).bytes()
            };
            let look = move |patience: f64| {
                let t = qpc();
                let mut sum = 0u8;
                let pages = book.len() / 4096;
                // Here and there, as programs do, and not in a row. 7919 is prime.
                for n in 0..pages {
                    sum = sum.wrapping_add(book[n * 7919 % pages * 4096]);
                    if n % 64 == 0 && ms(qpc() - t) > patience {
                        break;
                    }
                }
                std::hint::black_box(sum);
            };
            look(50_000.0);
            Box::new(move |_, _| look(PATIENCE_MS))
        }
        Cause::ColdStart | Cause::ColdStartScan | Cause::DeadFolder => super::start::launcher(o)?,
        Cause::OwnWork => {
            let silent = o.silent;
            Box::new(move |_, end| {
                if !silent {
                    spin_until(end)
                }
            })
        }
        Cause::OwnWait | Cause::OwnTimer => {
            let timer = p.cause == Cause::OwnTimer;
            let silent = o.silent;
            let (ask, asked) = channel::<i64>();
            let (tell, told) = channel::<()>();
            let busy = p.busy;
            std::thread::spawn(move || {
                for end in asked {
                    if !silent {
                        if timer {
                            let left = ms(end - qpc()).max(0.0) / 1000.0;
                            std::thread::sleep(std::time::Duration::from_secs_f64(left));
                        } else if busy {
                            spin_until(end)
                        } else {
                            sleep_until(end)
                        }
                    }
                    let _ = tell.send(());
                }
            });
            Box::new(move |_, end| {
                if ask.send(end).is_ok() {
                    let _ = told.recv();
                }
            })
        }
    })
}

/// The window of the hung-window round. Its thread answers, except when it does not. Returns where
/// to send the common start.
pub fn sluggish_window(o: Orders) -> Result<Sender<i64>, String> {
    let (tell, told) = channel::<Result<(), String>>();
    let (send, start) = channel::<i64>();
    std::thread::spawn(move || {
        let made = window("notes", o.plan.object(0), true);
        let ok = made.is_ok();
        let _ = tell.send(made.map(drop));
        if ok {
            sluggish_loop(&o, &start);
        }
    });
    told.recv().map_err(|_| "the second window could not be made".to_string())??;
    Ok(send)
}

fn sluggish_loop(o: &Orders, start: &Receiver<i64>) {
    let mut begins: Vec<(i64, i64)> = Vec::new();
    loop {
        pump();
        if let Ok(t) = start.try_recv() {
            begins = o
                .plan
                .stalls
                .iter()
                .map(|s| (t + ticks(f64::from(s.at_ms)), t + ticks(f64::from(s.at_ms + 2 * LEAD_MS + s.hold_ms))))
                .collect();
            begins.reverse();
        }
        if let Some(&(begin, end)) = begins.last() {
            if qpc() >= begin {
                begins.pop();
                if !o.silent {
                    o.hold_until(end);
                }
            }
        }
        rest(15.0);
    }
}

/// Unicode text, the kind of content nearly every program copies.
const TEXT: u32 = 13;
/// From when to when whoever has the text takes his time, and whether he works or sleeps meanwhile.
static SLOW: [AtomicI64; 2] = [AtomicI64::new(i64::MAX), AtomicI64::new(0)];
static WORKS: AtomicBool = AtomicBool::new(false);

/// Windows wants the text that was only promised when it was copied. Large programs do it this way.
fn hand_over() {
    let [from, to] = [0, 1].map(|n| SLOW[n].load(Ordering::Relaxed));
    if qpc() < from {
        return; // Not the victim but some collector of copied things. It gets nothing, the promise stays.
    }
    if WORKS.load(Ordering::Relaxed) {
        spin_until(to)
    } else {
        sleep_until(to)
    }
    let text = wide("a line of text");
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2);
        let p = GlobalLock(h).cast::<u16>();
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len());
            GlobalUnlock(h);
            SetClipboardData(TEXT, h);
        }
    }
}

/// The program that the text was copied from: copies anew 1.5 s before every paste.
pub fn copied_from(o: Orders) -> Result<Sender<i64>, String> {
    let (tell, told) = channel::<Result<(), String>>();
    let (send, start) = channel::<i64>();
    WORKS.store(o.plan.busy, Ordering::Relaxed);
    std::thread::spawn(move || {
        let w = match window("table", o.plan.object(0), true) {
            Ok(w) => w,
            Err(e) => return drop(tell.send(Err(e))),
        };
        let _ = tell.send(Ok(()));
        let answer_until = |t: i64| {
            while qpc() < t {
                pump();
                rest(ms(t - qpc()).min(15.0));
            }
        };
        let t0 = loop {
            answer_until(qpc() + ticks(15.0));
            if let Ok(t) = start.try_recv() {
                break t;
            }
        };
        for (n, s) in o.plan.stalls.iter().enumerate() {
            let from = t0 + ticks(f64::from(s.at_ms));
            answer_until(from - ticks(1_500.0));
            SLOW[0].store(from, Ordering::Relaxed);
            SLOW[1].store(if o.silent { 0 } else { from + ticks(f64::from(2 * LEAD_MS + s.hold_ms)) }, Ordering::Relaxed);
            let copied = unsafe {
                let free = (0..50).any(|_| OpenClipboard(w) != 0 || { sleep_ms(10); false });
                free && EmptyClipboard() != 0 && {
                    SetClipboardData(TEXT, null_mut());
                    CloseClipboard() != 0
                }
            };
            if !copied {
                note(&format!("copy {}: {}", n + 1, last_error("the clipboard was not free")));
            }
            answer_until(from + ticks(5_000.0));
        }
        loop {
            answer_until(qpc() + ticks(100.0));
        }
    });
    told.recv().map_err(|_| "the second window could not be made".to_string())??;
    Ok(send)
}

/// Asks the victim's window small things all the time around every planned freeze, as taskbars, window
/// managers and screen readers do. The window answers even while it waits for somebody else.
pub fn asker(o: Orders) -> Play {
    from_start(move |start| {
        let mut r = Rng::new(o.plan.seed ^ 55);
        for s in &o.plan.stalls {
            let from = start + ticks(f64::from(s.at_ms));
            let end = from + ticks(f64::from(2 * LEAD_MS + s.hold_ms) + 200.0);
            sleep_until(from - ticks(1_000.0));
            let w = unsafe { FindWindowW(wide("ArenaVictim").as_ptr(), null()) };
            let (mut asked, mut quick) = (0, 0);
            while qpc() < end {
                let (t, mut answer) = (qpc(), 0);
                let said = match r.range(0, 2) {
                    0 => unsafe { SendMessageTimeoutW(w, WM_GETTEXTLENGTH, 0, 0, SMTO_NORMAL, 3_000, &mut answer) },
                    1 => unsafe { SendMessageTimeoutW(w, WM_GETICON, 0, 0, SMTO_ABORTIFHUNG, 3_000, &mut answer) },
                    _ => unsafe { SendNotifyMessageW(w, WM_NULL, 0, 0) as isize },
                };
                asked += i32::from(t > from);
                quick += i32::from(t > from && said != 0 && ms(qpc() - t) < 50.0);
                sleep_ms(r.range(20, 200));
            }
            note(&format!("asked {asked} times during the freeze, {quick} times with a quick answer"));
        }
    })
}

/// Shows pictures the way a game or player does (Direct3D 11, calculated by the processor, because
/// the test machines have no graphics card). Stuttometer hears of frames only this way. Where that
/// is not to be had, plain drawing.
struct Screen {
    window: HWND,
    chain: Option<Chain>,
    n: u32,
}

struct Chain {
    chain: *mut *const usize,
    context: *mut *const usize,
    target: *mut core::ffi::c_void,
}

#[repr(C)]
struct SwapChainDesc {
    width: u32,
    height: u32,
    refresh: [u32; 2],
    format: u32,
    scanlines: u32,
    scaling: u32,
    samples: [u32; 2],
    usage: u32,
    buffers: u32,
    window: HWND,
    windowed: i32,
    effect: u32,
    flags: u32,
}

/// Calls method number `n` of a COM object with the given signature.
macro_rules! com {
    ($object:expr, $n:expr, fn($($t:ty),*) -> $r:ty, $($a:expr),*) => {{
        let f: unsafe extern "system" fn(*mut *const usize, $($t),*) -> $r = std::mem::transmute(*(*$object).add($n));
        f($object, $($a),*)
    }};
}

impl Screen {
    fn new(window: HWND) -> Screen {
        Screen { window, chain: unsafe { direct3d(window) }, n: 0 }
    }
    fn kind(&self) -> &'static str {
        if self.chain.is_some() {
            "direct3d"
        } else {
            "gdi"
        }
    }
    fn show(&mut self) {
        self.n = self.n.wrapping_add(1);
        let shade = (self.n % 200) as f32 / 200.0;
        unsafe {
            if let Some(c) = &self.chain {
                let color = [shade, 0.3, 0.5, 1.0f32];
                com!(c.context, 50, fn(*mut core::ffi::c_void, *const f32) -> (), c.target, color.as_ptr());
                com!(c.chain, 8, fn(u32, u32) -> i32, 0, 0);
            } else {
                let dc = GetDC(self.window);
                let brush = CreateSolidBrush((shade * 255.0) as u32 | 0x804000);
                let r = RECT { left: 0, top: 0, right: 520, bottom: 340 };
                FillRect(dc, &r, brush);
                DeleteObject(brush);
                ReleaseDC(self.window, dc);
            }
        }
    }
}

unsafe fn direct3d(window: HWND) -> Option<Chain> {
    type Create = unsafe extern "system" fn(
        *const u8,
        u32,
        HMODULE,
        u32,
        *const u32,
        u32,
        u32,
        *const SwapChainDesc,
        *mut *mut *const usize,
        *mut *mut *const usize,
        *mut u32,
        *mut *mut *const usize,
    ) -> i32;
    const SOFTWARE: u32 = 5; // D3D_DRIVER_TYPE_WARP
    const TEXTURE_2D: windows_sys::core::GUID = windows_sys::core::GUID::from_u128(0x6f15aaf2_d208_4e89_9ab4_489535d34f9c);
    let library = LoadLibraryW(wide("d3d11.dll").as_ptr());
    if library.is_null() {
        return None;
    }
    let create: Create = std::mem::transmute(GetProcAddress(library, c"D3D11CreateDeviceAndSwapChain".as_ptr().cast())?);
    let desc = SwapChainDesc {
        width: 500,
        height: 300,
        refresh: [60, 1],
        format: 87, // B8G8R8A8
        scanlines: 0,
        scaling: 0,
        samples: [1, 0],
        usage: 0x20, // render target
        buffers: 1,
        window,
        windowed: 1,
        effect: 0,
        flags: 0,
    };
    let (mut chain, mut device, mut context) = (null_mut(), null_mut(), null_mut());
    let made = create(null(), SOFTWARE, null_mut(), 0, null(), 0, 7, &desc, &mut chain, &mut device, null_mut(), &mut context);
    if made < 0 || chain.is_null() || device.is_null() || context.is_null() {
        return None;
    }
    let mut picture: *mut core::ffi::c_void = null_mut();
    let got = com!(chain, 9, fn(u32, *const windows_sys::core::GUID, *mut *mut core::ffi::c_void) -> i32, 0, &TEXTURE_2D, &mut picture);
    if got < 0 || picture.is_null() {
        return None;
    }
    let mut target = null_mut();
    let view = com!(
        device,
        9,
        fn(*mut core::ffi::c_void, *const u8, *mut *mut core::ffi::c_void) -> i32,
        picture,
        null(),
        &mut target
    );
    (view >= 0 && !target.is_null()).then_some(Chain { chain, context, target })
}

/// Can this session show a window, bring it to the front and show pictures in it? For the check
/// before the contest. (in front, kind of picture, input can be made)
pub fn try_window() -> Result<(bool, &'static str), String> {
    let at = |words: &str| {
        println!("  now: {words}");
        step(words, 20.0);
    };
    at("making a window");
    let w = window("arena check", "ArenaCheck", true)?;
    at("answering its first messages");
    pump();
    at("Direct3D");
    let mut s = Screen::new(w);
    at("bringing the window to the front");
    clear_front(w);
    at("answering messages");
    pump();
    at("showing the first picture");
    s.show();
    at("showing 30 pictures");
    let t = qpc();
    for _ in 0..30 {
        pump();
        s.show();
        rest(FRAME_MS);
    }
    println!("  30 pictures took {:.0} ms", ms(qpc() - t));
    let front = unsafe { GetForegroundWindow() } == w;
    at("closing the window");
    unsafe { DestroyWindow(w) };
    step_done();
    Ok((front, s.kind()))
}
