//! Habits that make a day wilder: a second screen size, a remote computer, an evening with twenty programs open, somebody who
//! ends programs in the Task Manager. Only what GitHub's computers can really do; docs/DAILY.md says what they cannot.
use super::super::crew::OTHER;
use super::*;
use windows_sys::Win32::Graphics::Gdi::{ChangeDisplaySettingsW, EnumDisplaySettingsW, CDS_FULLSCREEN, DEVMODEW, DISP_CHANGE_SUCCESSFUL, DM_PELSHEIGHT, DM_PELSWIDTH};

/// Another size of the screen, as a dock, a projector or an old game brings it. `None` = as before. Says whether it worked.
pub fn screen(size: Option<(u32, u32)>) -> bool {
    unsafe {
        let Some((w, h)) = size else { return ChangeDisplaySettingsW(std::ptr::null(), 0) == DISP_CHANGE_SUCCESSFUL };
        let mut m: DEVMODEW = std::mem::zeroed();
        m.dmSize = std::mem::size_of_val(&m) as u16;
        (m.dmPelsWidth, m.dmPelsHeight, m.dmFields) = (w, h, DM_PELSWIDTH | DM_PELSHEIGHT);
        ChangeDisplaySettingsW(&m, CDS_FULLSCREEN) == DISP_CHANGE_SUCCESSFUL
    }
}
/// Another size than the present one that this computer can really show.
pub fn other_size() -> Option<(u32, u32)> {
    let now = unsafe { (GetSystemMetrics(SM_CXSCREEN) as u32, GetSystemMetrics(SM_CYSCREEN) as u32) };
    (0..400)
        .map_while(|i| unsafe {
            let mut m: DEVMODEW = std::mem::zeroed();
            m.dmSize = std::mem::size_of_val(&m) as u16;
            (EnumDisplaySettingsW(std::ptr::null(), i, &mut m) != 0).then_some((m.dmPelsWidth, m.dmPelsHeight))
        })
        .filter(|s| *s != now && s.0 >= 1024 && s.1 >= 720)
        .max_by_key(|s| if s.0 != now.0 { s.0 } else { 0 })
}

/// A laptop without its charger: the power plan that saves most, and Windows' message to everybody that it changed.
pub fn battery(on: bool) {
    let plan = if on { "SCHEME_MAX" } else { "SCHEME_BALANCED" };
    let said = ps(&format!("powercfg /setacvalueindex SCHEME_MAX SUB_PROCESSOR PROCTHROTTLEMAX 40; powercfg /setactive {plan}; powercfg /getactivescheme"));
    unsafe { PostMessageW(HWND_BROADCAST, WM_POWERBROADCAST, PBT_APMPOWERSTATUSCHANGE as usize, 0) };
    say(&format!("on battery {on}: {said}"));
}

/// Lets the other user of this same computer come in by remote desktop. No door is opened in the firewall.
pub fn remote_ready() {
    say(&format!(
        "remote desktop: {}",
        ps(&format!(
            "Set-ItemProperty 'HKLM:\\System\\CurrentControlSet\\Control\\Terminal Server' fDenyTSConnections 0; Start-Service TermService; Add-LocalGroupMember 'Remote Desktop Users' {OTHER}; $k = 'HKCU:\\Software\\Microsoft\\Terminal Server Client'; New-Item -Force $k | Out-Null; Set-ItemProperty $k AuthenticationLevelOverride 0 -Type DWord; cmdkey /generic:TERMSRV/127.0.0.2 /user:$env:COMPUTERNAME\\{OTHER} /pass:$env:DAILY_OTHER | Out-Null; (Get-Service TermService).Status"
        ))
    ));
}
pub fn remote_over() {
    ps("cmdkey /delete:TERMSRV/127.0.0.2; Set-ItemProperty 'HKLM:\\System\\CurrentControlSet\\Control\\Terminal Server' fDenyTSConnections 1");
}

impl Player {
    /// The screen of a remote computer in a window: this same computer, where the other user signs in.
    pub(super) fn remote(&mut self) {
        let Some(w) = self.window("remote", "mstsc.exe /v:127.0.0.2 /w:1000 /h:700", "mstsc.exe", "TscShellContainerClass") else { return };
        step("signing in at the remote computer", 200);
        self.think(9_000, 20_000);
        for _ in 0..self.r.range(3, 6) {
            to_front(&w);
            point_at(&w, 0.5, 0.5);
            click();
            press(&[VK_ESCAPE]);
            self.write(1);
            self.look_around(&w, 1);
        }
        // Somebody in a hurry just closes the window; it asks, and he does not read it.
        if self.r.chance(60) {
            self.windows.remove("remote");
            close(&w);
            self.think(600, 1_500);
            press(&[VK_RETURN]);
            sleep(1_500);
            if alive(&w) {
                self.end(&w);
            }
        }
    }

    /// A long evening: twenty programs are open and stay open.
    pub fn evening(&mut self) {
        self.diary.push((qpc(), "twenty programs".into()));
        *DOING.lock().unwrap_or_else(|e| e.into_inner()) = "twenty programs".into();
        let (d, u) = (self.dir.display().to_string(), format!("http://127.0.0.1:{}", web::PORT));
        let mut all: Vec<String> = ["mmc.exe services.msc", "mmc.exe devmgmt.msc", "mmc.exe eventvwr.msc", "regedit.exe /m", "charmap.exe", "msinfo32.exe", "perfmon.exe /res", "dfrgui.exe", "control.exe", "win32calc.exe", "conhost.exe powershell.exe -NoProfile", "conhost.exe cmd.exe", "taskmgr.exe", "cleanmgr.exe"]
            .map(String::from)
            .into();
        all.extend([
            format!("notepad.exe {d}\\notes.txt"),
            format!("notepad.exe {d}\\evening.txt"),
            format!("mspaint.exe {d}\\photo.bmp"),
            format!("explorer.exe {d}\\many"),
            format!("explorer.exe {d}"),
            format!("\"{EDGE}\" --no-first-run --user-data-dir={d}\\evening1 --new-window {u}/news/2 {u}/article/4 {u}/film/1"),
            format!("\"{CHROME}\" --no-first-run --no-default-browser-check --user-data-dir={d}\\evening2 --new-window {u}/sheet/1 {u}/news/5"),
        ]);
        let _ = std::fs::write(self.dir.join("evening.txt"), "What we saw today.\r\n");
        self.r.shuffle(&mut all);
        let before = windows().len();
        for line in &all {
            step("opening twenty programs", 90);
            match start(line, &self.dir.clone(), 0) {
                Ok(c) => self.job.take(&c),
                Err(e) => say(&format!("evening: {e}")),
            }
            sleep(self.r.range(400, 2_500) as u32);
        }
        sleep(4_000);
        say(&format!("evening: {before} windows before, {} now", windows().len()));
    }

    /// Looks at the list in the Task Manager and ends something. Ended as the Task Manager does it, but not through its
    /// buttons: a slip there would end the machinery that writes this log.
    pub(super) fn ends_programs(&mut self) {
        if let Some(w) = self.window("task-manager", "taskmgr.exe", "taskmgr.exe", "TaskManagerWindow") {
            self.look_around(&w, 2);
        }
        match self.r.range(0, 3) {
            0 => {
                say("ends Windows' own Explorer");
                let shell = windows().into_iter().filter(|w| name_of(w.pid) == "explorer.exe").map(|w| w.pid).collect::<std::collections::HashSet<_>>();
                let all = unsafe { owner(GetShellWindow()) };
                shell.into_iter().chain((all.pid != 0).then_some(all.pid)).collect::<std::collections::HashSet<_>>().into_iter().for_each(end_program);
                sleep(6_000);
                // The Task Manager's "Run new task", when it does not come back by itself.
                if unsafe { GetShellWindow() }.is_null() {
                    let _ = start("explorer.exe", &self.dir.clone(), 0);
                    sleep(5_000);
                }
            }
            1 => {
                let exe = self.browser().1;
                if let Some(w) = windows().into_iter().find(|w| name_of(w.pid) == exe) {
                    say(&format!("ends {exe}"));
                    end_program(w.pid);
                }
            }
            _ => match self.crew.end_one(&mut self.r) {
                Some(n) => say(&format!("ends {n}")),
                None => say("nothing left to end"),
            },
        }
        self.windows.retain(|_, (w, _)| alive(w));
        self.think(1_000, 4_000);
    }
}

fn end_program(pid: u32) {
    use windows_sys::Win32::System::Threading::*;
    if let Some(h) = Handle::new(unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) }) {
        unsafe { TerminateProcess(h.0, 1) };
    }
}
