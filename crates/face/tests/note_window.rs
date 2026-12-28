//! The note on a real desktop, used the way a person uses it: mouse, keyboard, waiting. Takes over mouse and keyboard
//! for a minute, so it only runs when asked for:
//! `cargo test -p lagcam-face --test note_window -- --ignored --nocapture --test-threads=1`.
#![cfg(windows)]
use lagcam_core::model::{Culprit, How, Link, Sure, Verdict};
use lagcam_face::{hello, note, note_for, Choice, Hiccup, Lang, Note, PRODUCT};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::mpsc;
use std::thread::{sleep, spawn, JoinHandle};
use std::time::{Duration, Instant};

type Handle = *mut c_void;
type Rect = [i32; 4];

#[link(name = "user32")]
extern "system" {
    fn SetThreadDpiAwarenessContext(c: Handle) -> Handle;
    fn FindWindowW(class: *const u16, name: *const u16) -> Handle;
    fn GetForegroundWindow() -> Handle;
    fn SetForegroundWindow(h: Handle) -> i32;
    fn IsWindowVisible(h: Handle) -> i32;
    fn GetWindowRect(h: Handle, r: *mut Rect) -> i32;
    fn GetWindowTextW(h: Handle, s: *mut u16, n: i32) -> i32;
    fn GetDlgItem(h: Handle, id: i32) -> Handle;
    fn SystemParametersInfoW(what: u32, n: u32, p: *mut c_void, f: u32) -> i32;
    fn GetSystemMetrics(i: i32) -> i32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn mouse_event(f: u32, x: u32, y: u32, d: u32, e: usize);
    fn keybd_event(k: u8, scan: u8, f: u32, e: usize);
    fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, cx: i32, cy: i32, parent: Handle, menu: Handle, i: Handle, p: *mut c_void) -> Handle;
    fn DestroyWindow(h: Handle) -> i32;
    fn PeekMessageW(m: *mut [u64; 8], h: Handle, a: u32, b: u32, f: u32) -> i32;
    fn DispatchMessageW(m: *const [u64; 8]) -> isize;
    fn GetGuiResources(p: Handle, what: u32) -> u32;
    fn GetDC(h: Handle) -> Handle;
    fn ReleaseDC(h: Handle, dc: Handle) -> i32;
    fn GetWindow(h: Handle, what: u32) -> Handle;
    fn SendMessageW(h: Handle, m: u32, w: usize, l: isize) -> isize;
    fn DrawTextW(dc: Handle, s: *const u16, n: i32, r: *mut Rect, f: u32) -> i32;
    fn GetDpiForWindow(h: Handle) -> u32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> Handle;
    fn K32GetProcessMemoryInfo(p: Handle, m: *mut [usize; 10], n: u32) -> i32;
}
#[link(name = "gdi32")]
extern "system" {
    fn CreateSolidBrush(c: u32) -> Handle;
    fn DeleteObject(h: Handle) -> i32;
    fn SelectObject(dc: Handle, o: Handle) -> Handle;
    fn DeleteDC(dc: Handle) -> i32;
    fn CreateCompatibleDC(dc: Handle) -> Handle;
    fn CreateCompatibleBitmap(dc: Handle, w: i32, h: i32) -> Handle;
    fn BitBlt(to: Handle, x: i32, y: i32, w: i32, h: i32, from: Handle, fx: i32, fy: i32, how: u32) -> i32;
    fn GetDIBits(dc: Handle, b: Handle, first: u32, lines: u32, to: *mut u8, info: *mut [u32; 11], how: u32) -> i32;
    fn GetTextFaceW(dc: Handle, n: i32, s: *mut u16) -> i32;
}

const ACTION: i32 = 101;
const MUTE: i32 = 102;
const CLOSE: i32 = 103;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn ms(n: u64) {
    sleep(Duration::from_millis(n));
}

fn rect(h: Handle) -> Rect {
    let mut r = [0; 4];
    unsafe { GetWindowRect(h, &mut r) };
    r
}

fn text(h: Handle) -> String {
    let mut b = [0u16; 1024];
    let n = unsafe { GetWindowTextW(h, b.as_mut_ptr(), 1024) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

/// Somebody else's window in front: another thread, like another program.
struct Front {
    hwnd: usize,
    end: mpsc::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl Front {
    fn new(full_screen: bool) -> Front {
        let ((tell, hear), (end, ended)) = (mpsc::channel(), mpsc::channel());
        let thread = spawn(move || unsafe {
            SetThreadDpiAwarenessContext(-4isize as Handle);
            let (w, h) = (GetSystemMetrics(0), GetSystemMetrics(1));
            // WS_POPUP or WS_OVERLAPPEDWINDOW, and WS_VISIBLE.
            let (style, r) = if full_screen { (0x9000_0000, [0, 0, w, h]) } else { (0x10cf_0000, [40, 40, 500, 300]) };
            let hwnd = CreateWindowExW(0, wide("EDIT").as_ptr(), wide("Front").as_ptr(), style, r[0], r[1], r[2], r[3], null_mut(), null_mut(), null_mut(), null_mut());
            SetForegroundWindow(hwnd);
            tell.send(hwnd as usize).unwrap();
            let mut m = [0u64; 8];
            while ended.try_recv().is_err() {
                while PeekMessageW(&mut m, null_mut(), 0, 0, 1) != 0 {
                    DispatchMessageW(&m);
                }
                ms(5);
            }
            DestroyWindow(hwnd);
        });
        let hwnd = hear.recv().unwrap();
        let until = Instant::now() + Duration::from_secs(3);
        while unsafe { GetForegroundWindow() } as usize != hwnd && Instant::now() < until {
            ms(20);
        }
        Front { hwnd, end, thread: Some(thread) }
    }
    fn has_the_keyboard(&self) -> bool {
        unsafe { GetForegroundWindow() as usize == self.hwnd }
    }
}

impl Drop for Front {
    fn drop(&mut self) {
        let _ = self.end.send(());
        let _ = self.thread.take().map(JoinHandle::join);
    }
}

fn example() -> Note {
    Note {
        title: "刚才聊天软件卡了 1.2 秒".into(),
        body: "不是聊天软件的错：它在等输入法，而网盘占着输入法要用的东西没放手。".into(),
        action: Some(("怎么办".into(), None)),
        mute: "不再提醒这个".into(),
        close: "关闭".into(),
        asked: true,
    }
}

/// Shows a note on its own thread and waits until it is on the screen.
fn up(n: Note) -> (JoinHandle<Choice>, Handle) {
    let t = spawn(move || note::show(&n, Lang::Zh));
    let (class, until) = (wide(&format!("{PRODUCT}Note")), Instant::now() + Duration::from_secs(5));
    loop {
        let h = unsafe { FindWindowW(class.as_ptr(), null()) };
        if !h.is_null() && unsafe { IsWindowVisible(h) } != 0 {
            ms(60);
            return (t, h);
        }
        assert!(Instant::now() < until && !t.is_finished(), "no note came up, in the way: {:?}", note::obstacle(true));
        ms(5);
    }
}

fn press(at: Rect) {
    unsafe {
        SetCursorPos((at[0] + at[2]) / 2, (at[1] + at[3]) / 2);
        ms(60);
        mouse_event(2, 0, 0, 0, 0);
        ms(40);
        mouse_event(4, 0, 0, 0, 0);
    }
}

fn away() {
    unsafe { SetCursorPos(5, 5) };
}

fn keys(k: &[u8]) {
    unsafe {
        k.iter().for_each(|k| keybd_event(*k, 0, 0, 0));
        ms(30);
        k.iter().rev().for_each(|k| keybd_event(*k, 0, 2, 0));
    }
    ms(120);
}

/// GDI and window objects of this process, and the number Windows gives to a new brush.
fn objects() -> (u32, u32, usize) {
    unsafe {
        let b = CreateSolidBrush(0x123456);
        DeleteObject(b);
        (GetGuiResources(GetCurrentProcess(), 0), GetGuiResources(GetCurrentProcess(), 1), b as usize & 0xffff)
    }
}

/// Memory that belongs to this process alone, in KB.
fn memory() -> usize {
    let mut m = [0usize; 10];
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, 80) };
    m[9] / 1024
}

/// What is on the screen there: 4 bytes per point (blue, green, red, nothing), top line first.
struct Picture {
    w: i32,
    h: i32,
    points: Vec<u8>,
}

impl Picture {
    fn take(r: Rect) -> Picture {
        let (w, h) = (r[2] - r[0], r[3] - r[1]);
        let mut points = vec![0u8; (w * h * 4) as usize];
        // Size, width, height (negative: top line first), 1 plane of 32 bits, no compression.
        let mut info = [40, w as u32, -h as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0, 0];
        unsafe {
            let screen = GetDC(null_mut());
            let (dc, b) = (CreateCompatibleDC(screen), CreateCompatibleBitmap(screen, w, h));
            let old = SelectObject(dc, b);
            BitBlt(dc, 0, 0, w, h, screen, r[0], r[1], 0x40cc_0020);
            SelectObject(dc, old);
            GetDIBits(screen, b, 0, h as u32, points.as_mut_ptr(), &mut info, 0);
            DeleteObject(b);
            DeleteDC(dc);
            ReleaseDC(null_mut(), screen);
        }
        Picture { w, h, points }
    }
    fn at(&self, x: i32, y: i32) -> [u8; 3] {
        let i = ((y * self.w + x) * 4) as usize;
        [self.points[i + 2], self.points[i + 1], self.points[i]]
    }
    fn save(&self, file: &str) -> std::io::Result<()> {
        let size = self.points.len() as u32;
        let head = [54 + size, 0, 54, 40, self.w as u32, -self.h as u32, 1 | 32 << 16, 0, size, 0, 0, 0, 0];
        let bytes: Vec<u8> = b"BM".iter().copied().chain(head.iter().flat_map(|n| n.to_le_bytes())).chain(self.points.iter().copied()).collect();
        std::fs::write(file, bytes)
    }
}

fn light(c: [u8; 3]) -> f64 {
    let l = |v: u8| if v < 11 { v as f64 / 255.0 / 12.92 } else { ((v as f64 / 255.0 + 0.055) / 1.055).powf(2.4) };
    0.2126 * l(c[0]) + 0.7152 * l(c[1]) + 0.0722 * l(c[2])
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn setting(key: &str, name: &str, value: u32) {
    let done = std::process::Command::new("reg").args(["add", key, "/v", name, "/t", "REG_DWORD", "/d", &value.to_string(), "/f"]).output();
    assert!(done.is_ok_and(|o| o.status.success()));
}

/// Changes light/dark and the size of letters for this user while it runs. NOTE_PICTURES = folder for the pictures.
#[test]
#[ignore = "changes settings of the user"]
fn the_note_can_be_read() {
    unsafe { SetThreadDpiAwarenessContext(-4isize as Handle) };
    away();
    let (themes, access) = (r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", r"HKCU\Software\Microsoft\Accessibility");
    let english = Note {
        title: "Chat App just froze for 1.2 seconds".into(),
        body: "Not Chat App's fault: it was waiting for Keyboard Helper, and Cloud Drive would not let go of something Keyboard Helper needed.".into(),
        action: Some(("What can I do?".into(), None)),
        mute: "Don't show this again".into(),
        close: "Close".into(),
        asked: true,
    };
    let long = Note { title: "刚才 AcmeCorporation…Helper64 卡了 1 分 15 秒".into(), body: "多半不是 AcmeCorporation…Helper64 的错：看样子它在等 Windows 搜索，Windows 搜索又在等 ThirdPartyDocum…onWorker，而 AnotherVeryLong…ease_x64 让帮手忙不过来。".into(), ..example() };
    // From the words the program really uses: one of them once lost its second sentence.
    let real = |lang, victim: &str, culprit: &str, sure, how| {
        let culprit = if culprit.is_empty() { Culprit::Itself } else { Culprit::Program { name: culprit.into(), pid: 1 } };
        let verdict = Verdict { culprit, how, sure, chain: vec![], shares: vec![], took: 1_240_000_000 };
        Note { asked: true, ..note_for(&Hiccup { at: 0, victim: victim.into(), verdict, complete: true, unrecorded: Default::default() }, lang, &[]) }
    };
    let itself = |lang, victim| real(lang, victim, "", Sure::Certain, How::OwnWork);
    // Last: the scale of the screen, told to the note as Windows tells it when the scale changes. 0: as it is.
    let cases = [("itself-zh-light", itself(Lang::Zh, "修图软件.exe"), 1, 100, 0), ("itself-en-dark", itself(Lang::En, "Photo Editor.exe"), 0, 100, 0), ("itself-explorer-zh", itself(Lang::Zh, "explorer.exe"), 1, 100, 0), ("itself-word-zh", itself(Lang::Zh, "WINWORD.EXE"), 1, 100, 0), ("disk-zh", real(Lang::Zh, "聊天软件.exe", "网盘.exe", Sure::Likely, How::FloodedDisk), 1, 100, 0), ("zh-light", example(), 1, 100, 0), ("zh-dark", example(), 0, 100, 0), ("en-light", english.clone(), 1, 100, 0), ("en-dark", english, 0, 100, 0), ("hello-zh-light", hello(Lang::Zh, 3), 1, 100, 0), ("hello-en-dark", hello(Lang::En, 3), 0, 100, 0), ("long-zh-dark", long.clone(), 0, 100, 0), ("long-zh-large-light", long, 1, 200, 0), ("letters-150", example(), 1, 150, 0), ("letters-200", example(), 1, 200, 0), ("screen-150", example(), 1, 100, 144), ("screen-200", example(), 1, 100, 192)];
    let mut cases: Vec<(String, Note, u32, u32, u32)> = cases.into_iter().map(|(name, n, a, b, c)| (name.to_string(), n, a, b, c)).collect();
    // The other languages: the longest kind of text, and the one whose last sentence got lost before.
    for lang in Lang::all().filter(|l| ![Lang::En, Lang::Zh].contains(l)) {
        let link = |who: &str, on: &str| Link { who: who.into(), on: on.into(), how: How::HeldLock, took: 1_200_000_000 };
        let culprit = Culprit::Program { name: "OneDrive.exe".into(), pid: 1 };
        let chain = vec![link("explorer.exe", "SearchHost.exe"), link("SearchHost.exe", "Payroll.exe"), link("Payroll.exe", "OneDrive.exe")];
        let verdict = Verdict { culprit, how: How::HeldLock, sure: Sure::Likely, chain, shares: vec![], took: 1_240_000_000 };
        let three = Note { asked: true, ..note_for(&Hiccup { at: 0, victim: "explorer.exe".into(), verdict, complete: true, unrecorded: Default::default() }, lang, &[]) };
        cases.push((format!("itself-{}", lang.code()), itself(lang, "WINWORD.EXE"), 1, 100, 0));
        cases.push((format!("chain-{}", lang.code()), three, 0, 100, 0));
    }
    let mut bad = vec![];
    for (name, n, theme, letters, screen) in cases {
        setting(themes, "AppsUseLightTheme", theme);
        setting(access, "TextScaleFactor", letters);
        let (t, h) = up(n);
        let real = unsafe { GetDpiForWindow(h) };
        let dpi = if screen > 0 { screen } else { real };
        if screen > 0 {
            // With the place that Windows suggests, as always: without it real Windows does not deliver the message.
            let place = rect(h);
            unsafe { SendMessageW(h, 0x2e0, (dpi | dpi << 16) as usize, &place as *const Rect as isize) };
        }
        ms(300);
        let r = rect(h);
        let p = Picture::take(r);
        let mut said = format!("{name}: {}x{} at {} dpi", p.w, p.h, dpi);
        // The ground: right of the program's name, where nothing is written.
        let ground = p.at(p.w / 2, 24);
        said += &format!(", ground {ground:?}");
        if (light(ground) > 0.5) != (theme == 1) {
            bad.push(format!("{name}: wrong ground"));
        }
        let mut part = unsafe { GetWindow(h, 5) };
        while !part.is_null() {
            let (b, words) = (rect(part), text(part));
            let inside = Picture::take(b);
            // The strongest contrast in its box is that of its letters.
            let base = inside.at(inside.w / 2, 3);
            let best = (0..inside.w * inside.h).map(|i| contrast(base, inside.at(i % inside.w, i / inside.w))).fold(0.0, f64::max);
            let is_button = unsafe { GetDlgItem(h, ACTION) == part || GetDlgItem(h, MUTE) == part };
            if b[0] < r[0] || b[1] < r[1] || b[2] > r[2] || b[3] > r[3] {
                bad.push(format!("{name}: '{words}' sticks out of the note"));
            }
            if unsafe { GetDlgItem(h, CLOSE) } == part {
                // As large as the letters and the screen ask for: the part that takes the click, and the drawn cross.
                let drawn = |x: i32, y: i32| contrast(base, inside.at(x, y)) > 3.0;
                let columns: Vec<i32> = (0..inside.w).filter(|x| (0..inside.h).any(|y| drawn(*x, y))).collect();
                let (side, cross) = (b[2] - b[0], columns.last().zip(columns.first()).map_or(0, |(a, b)| a - b + 1));
                let (want, want_drawn) = ((12.0 + 0.2 * letters as f32) * dpi as f32 / 96.0, 0.1 * letters as f32 * real as f32 / 96.0);
                said += &format!("\n  {words}: cross takes clicks on {side}x{} (wanted {want:.0}), drawn {cross} wide (wanted at least {want_drawn:.0}), contrast {best:.1}", b[3] - b[1]);
                if (side as f32) < want - 1.0 || (cross as f32) < want_drawn || best < 4.5 {
                    bad.push(format!("{name}: the cross is too small or too pale"));
                }
                part = unsafe { GetWindow(part, 2) };
                continue;
            }
            let (mut need, mut face) = ([0, 0, b[2] - b[0], 0], [0u16; 64]);
            unsafe {
                let dc = GetDC(part);
                let old = SelectObject(dc, SendMessageW(part, 0x31, 0, 0) as Handle);
                GetTextFaceW(dc, 64, face.as_mut_ptr());
                DrawTextW(dc, wide(&words).as_ptr(), -1, &mut need, 0x400 | 0x800 | if is_button { 0x20 } else { 0x10 | 0x40 });
                SelectObject(dc, old);
                ReleaseDC(part, dc);
            }
            // How long it is in one piece: measured with the function that also draws, a lost sentence would go unnoticed.
            let mut whole = [0, 0, 0, 0];
            unsafe {
                let dc = GetDC(part);
                let old = SelectObject(dc, SendMessageW(part, 0x31, 0, 0) as Handle);
                DrawTextW(dc, wide(&words).as_ptr(), -1, &mut whole, 0x400 | 0x800 | 0x20);
                SelectObject(dc, old);
                ReleaseDC(part, dc);
            }
            let lines = (b[3] - b[1]) / whole[3].max(1);
            if lines * (b[2] - b[0]) < whole[2] {
                bad.push(format!("{name}: '{words}' is {} long, but has only {lines} lines of {}", whole[2], b[2] - b[0]));
            }
            let face = String::from_utf16_lossy(&face).trim_end_matches('\0').to_string();
            let fits = need[2] <= b[2] - b[0] && need[3] <= b[3] - b[1];
            said += &format!("\n  {} box {}x{} letters {}x{} contrast {best:.1} {face}", words.chars().take(10).collect::<String>(), b[2] - b[0], b[3] - b[1], need[2], need[3]);
            if !fits {
                bad.push(format!("{name}: '{words}' does not fit"));
            }
            if best < 4.5 {
                bad.push(format!("{name}: '{words}' is hard to read, contrast {best:.1}"));
            }
            part = unsafe { GetWindow(part, 2) };
        }
        let [act, mute] = unsafe { [GetDlgItem(h, ACTION), GetDlgItem(h, MUTE)] };
        if !act.is_null() && !mute.is_null() && letters == 100 && rect(act)[1] != rect(mute)[1] {
            bad.push(format!("{name}: '{}' and '{}' do not fit side by side", text(act), text(mute)));
        }
        println!("{said}");
        // The pictures come last: a folder that is not there must not hide what was measured.
        if let Ok(folder) = std::env::var("NOTE_PICTURES") {
            Picture::take([r[0] - 24, r[1] - 24, r[2] + 12, r[3] + 12]).save(&format!("{folder}/{name}.bmp")).unwrap_or_else(|e| bad.push(format!("{name}: no picture in {folder}: {e}")));
        }
        // A click on the very corner of the cross's box closes it.
        let c = rect(unsafe { GetDlgItem(h, CLOSE) });
        press([c[0] + 2, c[3] - 4, c[0] + 4, c[3] - 2]);
        ms(200);
        let by_click = t.is_finished();
        note::close();
        if t.join().unwrap() != Choice::Closed || !by_click {
            bad.push(format!("{name}: a click on the corner of the cross does not close the note"));
        }
        away();
    }
    setting(themes, "AppsUseLightTheme", 1);
    setting(access, "TextScaleFactor", 100);
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
#[ignore = "takes over mouse and keyboard for a minute"]
fn the_note_behaves() {
    unsafe { SetThreadDpiAwarenessContext(-4isize as Handle) };
    away();
    let front = Front::new(false);
    assert!(front.has_the_keyboard(), "the test could not bring its own window to the front");

    // It comes up in the corner, says everything, and leaves the keyboard alone.
    let (t, h) = up(example());
    assert!(front.has_the_keyboard(), "the note took the keyboard");
    let (r, mut work) = (rect(h), [0; 4]);
    unsafe { SystemParametersInfoW(0x30, 0, &mut work as *mut _ as _, 0) };
    assert!(r[0] > work[0] && r[1] > work[1] && r[2] < work[2] && r[3] < work[3] && r[2] > work[2] - 60 && r[3] > work[3] - 60, "{r:?} in {work:?}");
    let n = example();
    assert_eq!(text(h), format!("{}. {}", n.title, n.body));
    for (id, name) in [(ACTION, "怎么办"), (MUTE, &n.mute), (CLOSE, "关闭")] {
        let part = unsafe { GetDlgItem(h, id) };
        let p = rect(part);
        assert_eq!(text(part), name);
        assert!(p[0] >= r[0] && p[1] >= r[1] && p[2] <= r[2] && p[3] <= r[3] && p[2] - p[0] > 20, "{name} at {p:?} sticks out of {r:?}");
    }
    // Unasked, it stays quiet in the first hour of a new Windows. (Test machines are always new.)
    println!("in the way of an unasked note: {:?}", note::obstacle(false));
    // One at a time, and any thread can close it.
    assert_eq!(note::show(&example(), Lang::Zh), Choice::NotShown);
    note::close();
    assert_eq!(t.join().unwrap(), Choice::Closed);
    if note::obstacle(false).is_some_and(|o| o.contains("first hour")) {
        assert_eq!(note::show(&Note { asked: false, ..example() }, Lang::Zh), Choice::NotShown);
    }
    println!("comes up quietly: ok, {}x{}, {} from the right and {} from the bottom of the free screen", r[2] - r[0], r[3] - r[1], work[2] - r[2], work[3] - r[3]);

    // The mouse.
    for (id, want) in [(ACTION, Choice::OpenAdvice), (MUTE, Choice::Mute), (CLOSE, Choice::Closed), (0, Choice::OpenPage)] {
        let (t, h) = up(example());
        // No button: the words themselves.
        let r = rect(h);
        press(if id == 0 { [r[0], r[1] + 40, r[2] - 80, r[1] + 90] } else { rect(unsafe { GetDlgItem(h, id) }) });
        assert_eq!(t.join().unwrap(), want);
        ms(60);
        assert!(front.has_the_keyboard(), "a click on {want:?} took the keyboard");
        away();
    }
    println!("mouse: ok");

    // The welcome has no button for silence.
    let (t, h) = up(hello(Lang::En, 3));
    assert!(unsafe { GetDlgItem(h, MUTE) }.is_null() && !unsafe { GetDlgItem(h, ACTION) }.is_null());
    note::close();
    t.join().unwrap();

    // Somebody who depends on the keyboard: a key leads into the note, and it waits for them.
    unsafe { SystemParametersInfoW(0x47, 1, null_mut(), 0) };
    for (k, want) in [(&[&[0x0du8][..]][..], Choice::OpenAdvice), (&[&[9], &[0x20]], Choice::Mute), (&[&[9], &[9], &[0x0d]], Choice::Closed), (&[&[0x1b]], Choice::Closed)] {
        let (t, h) = up(example());
        assert!(text(h).contains("Ctrl+Shift+F9") && front.has_the_keyboard());
        keys(&[0x11, 0x10, 0x78]);
        assert!(unsafe { GetForegroundWindow() } == h, "the key does not lead into the note");
        k.iter().for_each(|k| keys(k));
        assert_eq!(t.join().unwrap(), want);
        unsafe { SetForegroundWindow(front.hwnd as Handle) };
        ms(100);
    }
    unsafe { SystemParametersInfoW(0x47, 0, null_mut(), 0) };
    println!("keyboard: ok");

    // Goes by itself, but not under the mouse.
    let start = Instant::now();
    let (t, h) = up(example());
    let r = rect(h);
    unsafe { SetCursorPos(r[0] + 30, r[1] + 30) };
    ms(14_000);
    assert!(!t.is_finished(), "went away under the mouse");
    away();
    assert_eq!(t.join().unwrap(), Choice::TimedOut);
    println!("goes by itself: ok, after {:.1} s", start.elapsed().as_secs_f32());

    // Nothing stays behind.
    let round = || {
        let (t, _) = up(example());
        note::close();
        t.join().unwrap();
    };
    (0..5).for_each(|_| round());
    let (before, kb) = (objects(), memory());
    (0..60).for_each(|_| round());
    let (after, kb2) = (objects(), memory());
    println!("objects (drawing, windows, next number) before {before:?}, after 60 notes {after:?}; memory {kb} KB, then {kb2} KB");
    assert!(kb2 < kb + 600, "memory grows");
    assert!(after.0 <= before.0 + 2 && after.1 <= before.1 + 2 && after.2 < before.2 + 60, "something stays behind");
    drop(front);

    // Never over a full-screen program.
    let front = Front::new(true);
    assert!(front.has_the_keyboard());
    assert_eq!(note::show(&example(), Lang::Zh), Choice::NotShown);
    // The same note came up 60 times a moment ago, so the full-screen window is what keeps it away.
    println!("full screen: ok, it stays away because of {}", note::obstacle(true).unwrap());
}
