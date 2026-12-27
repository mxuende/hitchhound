//! The small window at the bottom right, in plain Win32. It never takes the keyboard away from what the user is doing,
//! stays away from full-screen programs, goes by itself and leaves nothing behind.
use crate::{Act, Choice, Lang, Note, PRODUCT};
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering::SeqCst};

use win32::*;

const ACTION: usize = 101;
const MUTE: usize = 102;
const CLOSE: usize = 103;
const HOTKEY: usize = 1;
const TIMER: usize = 1;
/// Two sentences take about this long to read.
const SECONDS: u32 = 12;

/// The note on the screen, for `close`.
static OPEN: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static BUSY: AtomicBool = AtomicBool::new(false);
static CLOSED: AtomicU32 = AtomicU32::new(0);

/// Shows the note and waits until the user has chosen or the time is over. Opens nothing itself.
pub fn show(note: &Note, lang: Lang) -> Choice {
    let before = CLOSED.load(SeqCst);
    if BUSY.swap(true, SeqCst) {
        return Choice::NotShown;
    }
    // Physical pixels on every screen, whatever the program's manifest says.
    let old = unsafe { SetThreadDpiAwarenessContext(-4isize as Handle) };
    let choice = unsafe { run(note, lang, before) };
    unsafe { SetThreadDpiAwarenessContext(old) };
    BUSY.store(false, SeqCst);
    choice
}

/// Closes a note that is on the screen. Any thread may call it.
pub fn close() {
    CLOSED.fetch_add(1, SeqCst);
    let hwnd = OPEN.load(SeqCst);
    if !hwnd.is_null() {
        unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().filter(|c| *c != 0).chain([0]).collect()
}

/// Colours as Windows wants them, 0xBBGGRR. The same ones as on the page.
#[derive(Clone, Copy)]
struct Look {
    ground: u32,
    ink: u32,
    soft: u32,
    line: u32,
}

impl Look {
    unsafe fn now() -> Look {
        let mut c = HighContrast { size: size_of::<HighContrast>() as u32, flags: 0, scheme: null_mut() };
        if SystemParametersInfoW(SPI_GETHIGHCONTRAST, c.size, &mut c as *mut _ as _, 0) != 0 && c.flags & 1 != 0 {
            let ink = GetSysColor(COLOR_WINDOWTEXT);
            return Look { ground: GetSysColor(COLOR_WINDOW), ink, soft: ink, line: ink };
        }
        match setting(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") {
            Some(0) => Look { ground: 0x3a352f, ink: 0xf5f6f4, soft: 0xd0cbc3, line: 0x6a6259 },
            _ => Look { ground: 0xffffff, ink: 0x23201c, soft: 0x615b52, line: 0xcdcdc5 },
        }
    }
}

/// A number from the user's own settings.
unsafe fn setting(key: &str, name: &str) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4u32);
    let r = RegGetValueW(HKEY_CURRENT_USER as Handle, wide(key).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_DWORD, null_mut(), &mut value as *mut _ as _, &mut size);
    (r == 0).then_some(value)
}

unsafe fn system_number(what: u32) -> u32 {
    let mut n = 0u32;
    SystemParametersInfoW(what, 0, &mut n as *mut _ as _, 0);
    n
}

struct Window {
    /// Title, body, name of this program, action, mute, close.
    parts: [Cell<Handle>; 6],
    texts: [String; 6],
    fonts: [Cell<Handle>; 3],
    brush: Handle,
    look: Look,
    act: Option<Act>,
    /// The bottom right corner of the free part of the screen.
    corner: (i32, i32),
    /// Its width.
    room: i32,
    scale: f32,
    rounded: bool,
    choice: Cell<Option<Choice>>,
}

const TITLE: usize = 0;
const BODY: usize = 1;
const FROM: usize = 2;

unsafe fn run(note: &Note, lang: Lang, before: u32) -> Choice {
    let front = GetForegroundWindow();
    let Some(m) = screen(front) else { return Choice::NotShown };
    if in_the_way(front, &m, note.asked).is_some() {
        return Choice::NotShown;
    }

    // People who cannot use the mouse get a key to enter the note, and all the time they need.
    let keys = system_number(SPI_GETSCREENREADER) != 0 || system_number(SPI_GETKEYBOARDPREF) != 0;
    let mut body = note.body.clone();
    if keys {
        body += lang.pick("按 Ctrl+Shift+F9 可以进入这个提示。", " Press Ctrl+Shift+F9 to enter this note.");
    }
    let (action, act) = note.action.clone().map_or((String::new(), None), |(t, a)| (t, a));
    let look = Look::now();
    let w = Window {
        parts: Default::default(),
        texts: [note.title.clone(), body, PRODUCT.into(), action, note.mute.clone(), note.close.clone()],
        fonts: Default::default(),
        brush: CreateSolidBrush(look.ground),
        look,
        act,
        corner: (m.work.right, m.work.bottom),
        room: m.work.right - m.work.left,
        scale: setting(r"Software\Microsoft\Accessibility", "TextScaleFactor").unwrap_or(100).clamp(100, 225) as f32 / 100.0,
        rounded: false,
        choice: Cell::new(None),
    };
    let choice = talk(w, note, m.work, keys, before);
    choice.unwrap_or(Choice::NotShown)
}

unsafe fn talk(mut w: Window, note: &Note, work: Rect, keys: bool, before: u32) -> Option<Choice> {
    let instance = GetModuleHandleW(null());
    let class = wide(&format!("{PRODUCT}Note"));
    let c = WndClass { style: CS_DROPSHADOW, proc: Some(proc), class_extra: 0, window_extra: 0, instance, icon: null_mut(), cursor: LoadCursorW(null_mut(), IDC_HAND as *const u16), background: null_mut(), menu: null(), name: class.as_ptr() };
    if RegisterClassW(&c) == 0 {
        DeleteObject(w.brush);
        return None;
    }
    // The window's name is the whole message, for programs that read the screen aloud.
    let spoken = wide(&format!("{}. {}", note.title, w.texts[BODY]));
    let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_CONTROLPARENT;
    let hwnd = CreateWindowExW(ex, class.as_ptr(), spoken.as_ptr(), WS_POPUP | WS_CLIPCHILDREN, work.right - 1, work.bottom - 1, 1, 1, null_mut(), null_mut(), instance, null_mut());
    if !hwnd.is_null() {
        let (round, dark) = (2u32, u32::from(w.look.ground & 0xff < 0x80));
        w.rounded = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as _, 4) >= 0;
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
        for (i, text) in w.texts.iter().enumerate() {
            let (kind, style, id) = match i {
                TITLE | BODY | FROM => ("STATIC", SS_NOPREFIX, 0),
                _ => ("BUTTON", BS_OWNERDRAW | WS_TABSTOP, ACTION + i - 3),
            };
            if !text.is_empty() {
                w.parts[i].set(CreateWindowExW(0, wide(kind).as_ptr(), wide(text).as_ptr(), WS_CHILD | WS_VISIBLE | style, 0, 0, 1, 1, hwnd, id as Handle, instance, null_mut()));
            }
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &w as *const Window as isize);
        layout(hwnd, &w, GetDpiForWindow(hwnd));
        let time = 1000 * system_number(SPI_GETMESSAGEDURATION).clamp(SECONDS, 300);
        if !keys {
            SetTimer(hwnd, TIMER, time, null_mut());
        } else {
            RegisterHotKey(hwnd, HOTKEY as i32, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, VK_F9);
        }
        OPEN.store(hwnd, SeqCst);
        if CLOSED.load(SeqCst) != before {
            w.choice.set(Some(Choice::Closed));
        } else {
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            NotifyWinEvent(EVENT_SYSTEM_ALERT, hwnd, OBJID_CLIENT, 0);
        }
        let mut msg = Msg::default();
        while w.choice.get().is_none() && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        OPEN.store(null_mut(), SeqCst);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        // Takes the parts, the timer and the hot key with it.
        DestroyWindow(hwnd);
    }
    for f in &w.fonts {
        DeleteObject(f.get());
    }
    DeleteObject(w.brush);
    UnregisterClassW(class.as_ptr(), instance);
    w.choice.get().or((!hwnd.is_null()).then_some(Choice::Closed))
}

/// Why a note would not come up now, in plain words for a log. `None`: it would. `asked`: as in `Note`.
pub fn obstacle(asked: bool) -> Option<String> {
    unsafe {
        let old = SetThreadDpiAwarenessContext(-4isize as Handle);
        let front = GetForegroundWindow();
        let r = screen(front).map_or(Some("no screen".into()), |m| in_the_way(front, &m, asked));
        SetThreadDpiAwarenessContext(old);
        r
    }
}

/// The screen the user is looking at.
unsafe fn screen(front: Handle) -> Option<MonitorInfo> {
    let mut m = MonitorInfo { size: size_of::<MonitorInfo>() as u32, all: Rect::default(), work: Rect::default(), flags: 0 };
    (GetMonitorInfoW(MonitorFromWindow(front, MONITOR_DEFAULTTOPRIMARY), &mut m) != 0).then_some(m)
}

unsafe fn in_the_way(front: Handle, m: &MonitorInfo, asked: bool) -> Option<String> {
    let mut state = 0;
    let known = SHQueryUserNotificationState(&mut state) >= 0;
    let why = match state {
        1 => "nobody is there, or the screen is locked",
        2 => "a full-screen program (Windows says so)",
        3 => "a full-screen game",
        4 => "a presentation",
        6 if !asked => "the quiet first hour of a new Windows",
        _ => "",
    };
    if known && !why.is_empty() {
        return Some(why.into());
    }
    // The question above does not find every full-screen program, so look at the one in front and the one the note would cover.
    let spot = Point { x: m.work.right - 60, y: m.work.bottom - 60 };
    let name = full_screen(front, m).or_else(|| full_screen(GetAncestor(WindowFromPoint(spot), GA_ROOT), m))?;
    Some(format!("the full-screen window {name}"))
}

/// The kind of window, if it covers the whole screen.
unsafe fn full_screen(hwnd: Handle, m: &MonitorInfo) -> Option<String> {
    let mut r = Rect::default();
    if hwnd.is_null() || GetWindowRect(hwnd, &mut r) == 0 {
        return None;
    }
    let covers = r.left <= m.all.left && r.top <= m.all.top && r.right >= m.all.right && r.bottom >= m.all.bottom;
    // A maximised window can cover the whole screen too when the taskbar hides itself, but it keeps its title bar.
    if !covers || GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION {
        return None;
    }
    let mut name = [0u16; 64];
    let n = GetClassNameW(hwnd, name.as_mut_ptr(), 64).clamp(0, 64) as usize;
    let name = String::from_utf16_lossy(&name[..n]);
    // The desktop itself covers everything.
    (!["Progman", "WorkerW", "Shell_TrayWnd", "#32769"].contains(&name.as_str())).then_some(name)
}

/// Sizes and places everything for this many dots per inch.
unsafe fn layout(hwnd: Handle, w: &Window, dpi: u32) {
    let dpi = if dpi == 0 { 96 } else { dpi } as f32 / 96.0;
    let px = |n: f32| (n * dpi).round() as i32;
    let mut face = NonClientMetrics { size: size_of::<NonClientMetrics>() as u32, ..NonClientMetrics::default() };
    SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, face.size, &mut face as *mut _ as _, 0);
    for (font, (size, weight)) in w.fonts.iter().zip([(17.0, 600), (15.0, 400), (13.0, 400)]) {
        let f = CreateFontW(-px(size * w.scale), 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY, 0, face.message.face.as_ptr());
        let old = font.replace(f);
        DeleteObject(old);
    }
    let font = |i: usize| w.fonts[match i { TITLE => 0, FROM => 2, _ => 1 }].get();
    let dc = GetDC(hwnd);
    let measure = |i: usize, width: i32| {
        let mut r = Rect { right: width, ..Rect::default() };
        if w.texts[i].is_empty() {
            return (0, 0);
        }
        let old = SelectObject(dc, font(i));
        DrawTextW(dc, wide(&w.texts[i]).as_ptr(), -1, &mut r, DT_CALCRECT | DT_NOPREFIX | if width > 0 { DT_WORDBREAK | DT_EXPANDTABS } else { DT_SINGLELINE });
        SelectObject(dc, old);
        (r.right, r.bottom)
    };
    let pad = px(18.0);
    // Wider for larger letters, but never wider than the screen.
    let width = px(376.0 * (1.0 + (w.scale - 1.0) * 0.6)).min(w.room - 2 * px(12.0));
    let inner = width - 2 * pad;
    let put = |i: usize, x: i32, y: i32, cx: i32, cy: i32| {
        let part = w.parts[i].get();
        if !part.is_null() {
            SendMessageW(part, WM_SETFONT, font(i) as usize, 0);
            SetWindowPos(part, null_mut(), x, y, cx, cy, SWP_NOZORDER | SWP_NOACTIVATE);
            InvalidateRect(part, null(), 1);
        }
    };
    // Grows with the letters as the other buttons do: who needs large letters needs a large cross to see and to hit.
    let cross = px(12.0 + 20.0 * w.scale);
    let mut y = px(12.0);
    let (_, h) = measure(FROM, inner - cross);
    put(FROM, pad, y, inner - cross, h);
    put(5, width - cross - px(8.0), px(8.0), cross, cross);
    y = (y + h + px(8.0)).max(cross + px(8.0));
    let (_, h) = measure(TITLE, inner);
    put(TITLE, pad, y, inner, h);
    y += h + px(5.0);
    let (_, h) = measure(BODY, inner);
    put(BODY, pad, y, inner, h);
    y += h + px(14.0);
    let (a, h) = measure(3, 0);
    let (b, h2) = measure(4, 0);
    let tall = h.max(h2) + px(14.0);
    let grown = |n: i32| if n > 0 { n + px(28.0) } else { 0 };
    let (a, b, gap) = (grown(a), grown(b), px(8.0));
    let side_by_side = a + gap + b <= inner;
    if a > 0 {
        put(3, pad, y, a.min(inner), tall);
    }
    match (a > 0 && b > 0, side_by_side) {
        (true, true) => put(4, pad + a + gap, y, b, tall),
        (true, false) => {
            y += tall + gap;
            put(4, pad, y, b.min(inner), tall);
        }
        _ => put(4, pad, y, b.min(inner), tall),
    }
    y += tall + pad;
    ReleaseDC(hwnd, dc);
    let margin = px(12.0);
    SetWindowPos(hwnd, HWND_TOPMOST as Handle, w.corner.0 - width - margin, w.corner.1 - y - margin, width, y, SWP_NOACTIVATE);
    InvalidateRect(hwnd, null(), 1);
}

unsafe extern "system" fn proc(hwnd: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    let w = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Window;
    let Some(w) = w.as_ref() else { return DefWindowProcW(hwnd, msg, wp, lp) };
    let choose = |c: Choice| w.choice.set(w.choice.get().or(Some(c)));
    match msg {
        // Clicks work, but the keyboard stays where it is.
        WM_MOUSEACTIVATE => return MA_NOACTIVATE,
        WM_LBUTTONUP => choose(Choice::OpenPage),
        WM_CLOSE => choose(Choice::Closed),
        WM_COMMAND => {
            let mut id = wp & 0xffff;
            if id == IDOK {
                // Enter: the button that has the focus.
                id = GetDlgCtrlID(GetFocus()) as usize;
            }
            match (id, wp >> 16) {
                (ACTION, 0) => choose(w.act.map_or(Choice::OpenAdvice, Choice::Act)),
                (MUTE, 0) => choose(Choice::Mute),
                (CLOSE | IDCANCEL, 0) => choose(Choice::Closed),
                _ => {}
            }
        }
        WM_HOTKEY => {
            SetForegroundWindow(hwnd);
            let first = w.parts.iter().skip(3).map(Cell::get).find(|p| !p.is_null());
            SetFocus(first.unwrap_or(hwnd));
        }
        WM_TIMER => {
            // Not while somebody is using it.
            let (mut p, mut r) = (Point::default(), Rect::default());
            GetCursorPos(&mut p);
            GetWindowRect(hwnd, &mut r);
            let inside = (r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y);
            if inside || GetForegroundWindow() == hwnd {
                SetTimer(hwnd, TIMER, 3000, null_mut());
            } else {
                choose(Choice::TimedOut);
            }
        }
        WM_DPICHANGED => layout(hwnd, w, (wp & 0xffff) as u32),
        WM_ERASEBKGND => {
            let mut r = Rect::default();
            GetClientRect(hwnd, &mut r);
            FillRect(wp as Handle, &r, w.brush);
            if !w.rounded {
                // Windows 11 draws an edge itself.
                let edge = CreateSolidBrush(w.look.line);
                FrameRect(wp as Handle, &r, edge);
                DeleteObject(edge);
            }
            return 1;
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            SetTextColor(wp as Handle, if lp as Handle == w.parts[FROM].get() { w.look.soft } else { w.look.ink });
            SetBkColor(wp as Handle, w.look.ground);
            return w.brush as isize;
        }
        WM_DRAWITEM => {
            if let Some(d) = (lp as *const DrawItem).as_ref() {
                button(w, d);
            }
            return 1;
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}

unsafe fn button(w: &Window, d: &DrawItem) {
    let Look { ground, ink, soft, line } = w.look;
    let (r, dpi) = (d.rect, GetDpiForWindow(d.hwnd).max(96) as i32);
    let px = |n: i32| (n * dpi + 48) / 96;
    let (down, focus) = (d.state & ODS_SELECTED != 0, d.state & ODS_FOCUS != 0);
    // Full: the thing to do. With an edge: the other one. Bare: the cross.
    let (fill, edge, text) = match d.id as usize {
        ACTION if down => (soft, soft, ground),
        ACTION => (ink, ink, ground),
        CLOSE if focus => (ground, ink, ink),
        CLOSE => (ground, ground, soft),
        _ if focus => (ground, ink, ink),
        _ => (if down { line } else { ground }, line, ink),
    };
    FillRect(d.dc, &r, w.brush);
    let (brush, pen) = (CreateSolidBrush(fill), CreatePen(0, px(1), edge));
    let (old_brush, old_pen) = (SelectObject(d.dc, brush), SelectObject(d.dc, pen));
    RoundRect(d.dc, r.left, r.top, r.right, r.bottom, px(8), px(8));
    if d.id as usize == CLOSE {
        let size = |n: i32| (px(n) as f32 * w.scale).round() as i32;
        let cross = CreatePen(0, size(1), text);
        SelectObject(d.dc, cross);
        let (x, y, n) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2, size(5));
        MoveToEx(d.dc, x - n, y - n, null_mut());
        LineTo(d.dc, x + n + 1, y + n + 1);
        MoveToEx(d.dc, x + n, y - n, null_mut());
        LineTo(d.dc, x - n - 1, y + n + 1);
        SelectObject(d.dc, pen);
        DeleteObject(cross);
    } else {
        let (old_font, mut r) = (SelectObject(d.dc, w.fonts[1].get()), r);
        SetBkMode(d.dc, 1);
        SetTextColor(d.dc, text);
        let label = &w.texts[(d.id as usize).saturating_sub(ACTION - 3).min(5)];
        DrawTextW(d.dc, wide(label).as_ptr(), -1, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
        SelectObject(d.dc, old_font);
    }
    if focus {
        // A second line inside, visible on the full button too.
        let inner = CreatePen(0, px(1), text);
        SelectObject(d.dc, inner);
        SelectObject(d.dc, GetStockObject(NULL_BRUSH));
        let n = px(3);
        RoundRect(d.dc, r.left + n, r.top + n, r.right - n, r.bottom - n, px(5), px(5));
        SelectObject(d.dc, pen);
        DeleteObject(inner);
    }
    SelectObject(d.dc, old_brush);
    SelectObject(d.dc, old_pen);
    DeleteObject(brush);
    DeleteObject(pen);
}

/// The few parts of Windows used above, so that no other crate is needed.
mod win32 {
    use std::ffi::c_void;
    pub type Handle = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Rect { pub left: i32, pub top: i32, pub right: i32, pub bottom: i32 }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Point { pub x: i32, pub y: i32 }
    #[repr(C)]
    pub struct MonitorInfo { pub size: u32, pub all: Rect, pub work: Rect, pub flags: u32 }
    #[repr(C)]
    pub struct HighContrast { pub size: u32, pub flags: u32, pub scheme: *mut u16 }
    #[repr(C)]
    pub struct Msg { pub hwnd: Handle, pub message: u32, pub wp: usize, pub lp: isize, pub time: u32, pub at: Point, pub private: u32 }
    impl Default for Msg {
        fn default() -> Msg {
            Msg { hwnd: std::ptr::null_mut(), message: 0, wp: 0, lp: 0, time: 0, at: Point::default(), private: 0 }
        }
    }
    #[repr(C)]
    pub struct WndClass {
        pub style: u32,
        pub proc: Option<unsafe extern "system" fn(Handle, u32, usize, isize) -> isize>,
        pub class_extra: i32,
        pub window_extra: i32,
        pub instance: Handle,
        pub icon: Handle,
        pub cursor: Handle,
        pub background: Handle,
        pub menu: *const u16,
        pub name: *const u16,
    }
    #[repr(C)]
    pub struct DrawItem { pub kind: u32, pub id: u32, pub item: u32, pub action: u32, pub state: u32, pub hwnd: Handle, pub dc: Handle, pub rect: Rect, pub data: usize }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct LogFont { pub numbers: [i32; 5], pub bytes: [u8; 8], pub face: [u16; 32] }
    #[repr(C)]
    #[derive(Default)]
    pub struct NonClientMetrics {
        pub size: u32,
        pub widths: [i32; 5],
        pub caption: LogFont,
        pub small: [i32; 2],
        pub small_caption: LogFont,
        pub menu_size: [i32; 2],
        pub menu: LogFont,
        pub status: LogFont,
        pub message: LogFont,
        pub border: i32,
    }

    pub const CS_DROPSHADOW: u32 = 0x20000;
    pub const WS_POPUP: u32 = 0x8000_0000;
    pub const WS_CHILD: u32 = 0x4000_0000;
    pub const WS_VISIBLE: u32 = 0x1000_0000;
    pub const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    pub const WS_CAPTION: u32 = 0x00c0_0000;
    pub const WS_TABSTOP: u32 = 0x0001_0000;
    pub const WS_EX_TOPMOST: u32 = 0x8;
    pub const WS_EX_TOOLWINDOW: u32 = 0x80;
    pub const WS_EX_CONTROLPARENT: u32 = 0x10000;
    pub const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
    pub const SS_NOPREFIX: u32 = 0x80;
    pub const BS_OWNERDRAW: u32 = 0xb;
    pub const SW_SHOWNOACTIVATE: i32 = 4;
    pub const SWP_NOZORDER: u32 = 0x4;
    pub const SWP_NOACTIVATE: u32 = 0x10;
    pub const HWND_TOPMOST: isize = -1;
    pub const GWLP_USERDATA: i32 = -21;
    pub const GWL_STYLE: i32 = -16;
    pub const GA_ROOT: u32 = 2;
    pub const MONITOR_DEFAULTTOPRIMARY: u32 = 1;
    pub const IDC_HAND: usize = 32649;
    pub const IDOK: usize = 1;
    pub const IDCANCEL: usize = 2;
    pub const MA_NOACTIVATE: isize = 3;
    pub const WM_CLOSE: u32 = 0x10;
    pub const WM_ERASEBKGND: u32 = 0x14;
    pub const WM_MOUSEACTIVATE: u32 = 0x21;
    pub const WM_DRAWITEM: u32 = 0x2b;
    pub const WM_SETFONT: u32 = 0x30;
    pub const WM_COMMAND: u32 = 0x111;
    pub const WM_TIMER: u32 = 0x113;
    pub const WM_CTLCOLORBTN: u32 = 0x135;
    pub const WM_CTLCOLORSTATIC: u32 = 0x138;
    pub const WM_LBUTTONUP: u32 = 0x202;
    pub const WM_DPICHANGED: u32 = 0x2e0;
    pub const WM_HOTKEY: u32 = 0x312;
    pub const ODS_SELECTED: u32 = 0x1;
    pub const ODS_FOCUS: u32 = 0x10;
    pub const MOD_CONTROL: u32 = 0x2;
    pub const MOD_SHIFT: u32 = 0x4;
    pub const MOD_NOREPEAT: u32 = 0x4000;
    pub const VK_F9: u32 = 0x78;
    pub const EVENT_SYSTEM_ALERT: u32 = 0x2;
    pub const OBJID_CLIENT: i32 = -4;
    pub const COLOR_WINDOW: i32 = 5;
    pub const COLOR_WINDOWTEXT: i32 = 8;
    pub const SPI_GETNONCLIENTMETRICS: u32 = 0x29;
    pub const SPI_GETHIGHCONTRAST: u32 = 0x42;
    pub const SPI_GETKEYBOARDPREF: u32 = 0x44;
    pub const SPI_GETSCREENREADER: u32 = 0x46;
    pub const SPI_GETMESSAGEDURATION: u32 = 0x2016;
    pub const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    pub const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    pub const DEFAULT_CHARSET: u32 = 1;
    pub const CLEARTYPE_QUALITY: u32 = 5;
    pub const NULL_BRUSH: i32 = 5;
    pub const DT_CENTER: u32 = 0x1;
    pub const DT_VCENTER: u32 = 0x4;
    pub const DT_WORDBREAK: u32 = 0x10;
    pub const DT_SINGLELINE: u32 = 0x20;
    pub const DT_EXPANDTABS: u32 = 0x40;
    pub const DT_CALCRECT: u32 = 0x400;
    pub const DT_NOPREFIX: u32 = 0x800;
    pub const DT_END_ELLIPSIS: u32 = 0x8000;
    /// (HKEY)(ULONG_PTR)((LONG)0x80000001)
    pub const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as i32 as isize;
    pub const RRF_RT_REG_DWORD: u32 = 0x10;

    #[link(name = "user32")]
    extern "system" {
        pub fn SetThreadDpiAwarenessContext(c: Handle) -> Handle;
        pub fn GetDpiForWindow(h: Handle) -> u32;
        pub fn PostMessageW(h: Handle, m: u32, w: usize, l: isize) -> i32;
        pub fn SendMessageW(h: Handle, m: u32, w: usize, l: isize) -> isize;
        pub fn SystemParametersInfoW(what: u32, n: u32, p: *mut c_void, f: u32) -> i32;
        pub fn GetSysColor(i: i32) -> u32;
        pub fn GetForegroundWindow() -> Handle;
        pub fn SetForegroundWindow(h: Handle) -> i32;
        pub fn GetFocus() -> Handle;
        pub fn SetFocus(h: Handle) -> Handle;
        pub fn GetDlgCtrlID(h: Handle) -> i32;
        pub fn MonitorFromWindow(h: Handle, f: u32) -> Handle;
        pub fn GetMonitorInfoW(m: Handle, i: *mut MonitorInfo) -> i32;
        pub fn WindowFromPoint(p: Point) -> Handle;
        pub fn GetAncestor(h: Handle, f: u32) -> Handle;
        pub fn GetWindowRect(h: Handle, r: *mut Rect) -> i32;
        pub fn GetClientRect(h: Handle, r: *mut Rect) -> i32;
        pub fn GetCursorPos(p: *mut Point) -> i32;
        pub fn GetClassNameW(h: Handle, s: *mut u16, n: i32) -> i32;
        pub fn GetWindowLongPtrW(h: Handle, i: i32) -> isize;
        pub fn SetWindowLongPtrW(h: Handle, i: i32, v: isize) -> isize;
        pub fn RegisterClassW(c: *const WndClass) -> u16;
        pub fn UnregisterClassW(n: *const u16, i: Handle) -> i32;
        pub fn LoadCursorW(i: Handle, n: *const u16) -> Handle;
        pub fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, cx: i32, cy: i32, parent: Handle, menu: Handle, i: Handle, p: *mut c_void) -> Handle;
        pub fn DestroyWindow(h: Handle) -> i32;
        pub fn DefWindowProcW(h: Handle, m: u32, w: usize, l: isize) -> isize;
        pub fn ShowWindow(h: Handle, n: i32) -> i32;
        pub fn SetWindowPos(h: Handle, after: Handle, x: i32, y: i32, cx: i32, cy: i32, f: u32) -> i32;
        pub fn InvalidateRect(h: Handle, r: *const Rect, erase: i32) -> i32;
        pub fn SetTimer(h: Handle, id: usize, ms: u32, f: *mut c_void) -> usize;
        pub fn RegisterHotKey(h: Handle, id: i32, m: u32, vk: u32) -> i32;
        pub fn NotifyWinEvent(e: u32, h: Handle, object: i32, child: i32);
        pub fn GetMessageW(m: *mut Msg, h: Handle, a: u32, b: u32) -> i32;
        pub fn IsDialogMessageW(h: Handle, m: *const Msg) -> i32;
        pub fn TranslateMessage(m: *const Msg) -> i32;
        pub fn DispatchMessageW(m: *const Msg) -> isize;
        pub fn GetDC(h: Handle) -> Handle;
        pub fn ReleaseDC(h: Handle, dc: Handle) -> i32;
        pub fn DrawTextW(dc: Handle, s: *const u16, n: i32, r: *mut Rect, f: u32) -> i32;
        pub fn FillRect(dc: Handle, r: *const Rect, b: Handle) -> i32;
        pub fn FrameRect(dc: Handle, r: *const Rect, b: Handle) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        pub fn CreateSolidBrush(c: u32) -> Handle;
        pub fn CreatePen(style: i32, width: i32, c: u32) -> Handle;
        pub fn CreateFontW(h: i32, w: i32, e: i32, o: i32, weight: i32, italic: u32, under: u32, strike: u32, charset: u32, out: u32, clip: u32, quality: u32, pitch: u32, face: *const u16) -> Handle;
        pub fn GetStockObject(i: i32) -> Handle;
        pub fn SelectObject(dc: Handle, o: Handle) -> Handle;
        pub fn DeleteObject(o: Handle) -> i32;
        pub fn SetTextColor(dc: Handle, c: u32) -> u32;
        pub fn SetBkColor(dc: Handle, c: u32) -> u32;
        pub fn SetBkMode(dc: Handle, m: i32) -> i32;
        pub fn RoundRect(dc: Handle, l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> i32;
        pub fn MoveToEx(dc: Handle, x: i32, y: i32, old: *mut Point) -> i32;
        pub fn LineTo(dc: Handle, x: i32, y: i32) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        pub fn GetModuleHandleW(n: *const u16) -> Handle;
    }
    #[link(name = "advapi32")]
    extern "system" {
        pub fn RegGetValueW(k: Handle, sub: *const u16, name: *const u16, f: u32, kind: *mut u32, data: *mut c_void, size: *mut u32) -> i32;
    }
    #[link(name = "shell32")]
    extern "system" {
        pub fn SHQueryUserNotificationState(s: *mut i32) -> i32;
    }
    #[link(name = "dwmapi")]
    extern "system" {
        pub fn DwmSetWindowAttribute(h: Handle, a: u32, v: *const c_void, n: u32) -> i32;
    }
}
