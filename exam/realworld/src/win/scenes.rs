//! The scenes: which window, what it does, who is suspected, and what the control leaves out.
//! `cast` is the expected answer, written before the program was asked; whether the suspect or the window itself
//! is right for a scene is decided by the comparison in judge.rs, never by us.
use super::stage::*;
use super::sys::*;
use super::victim::{ACT, ACT2};
use crate::judge::Cast;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const ALL: &[&str] = &[
    "defender-unpack", "defender-launch", "defender-scan-own", "defender-scan-disk", "archive-cpu", "archive-own", "tar-cpu", "compiler-cpu",
    "browser-cpu", "archive-high", "copy-disk", "archive-disk", "busy-file", "installer-lock", "hung-neighbour", "wmi-hammer", "tool-wait", "share-gone",
    "share-look", "web-dead", "printer-gone", "notepad-wrap", "notepad-wrap-busy", "paint-invert", "regedit-refresh", "dism-cpu", "index-own",
    "save-own", "form-own-busy", "explorer-copy", "memory-leak",
    "notepad-open-copy", "page-blocks", "explorer-dead-icons", "explorer-big-folder", "wmi-verify",
];

const SELF: &[&str] = &["itself"];
const DEFENDER: &[&str] = &["msmpeng.exe", "mpcmdrun.exe", "driver wdfilter.sys"];
const SCAN: &str = r#""C:\Program Files\Windows Defender\MpCmdRun.exe" -Scan -ScanType 3 -DisableRemediation -File "#;

/// The same click in both turns; only the suspect differs.
fn same(view: String, cast: Cast, suspect: Begin) -> Scene {
    Scene { windows: vec![Opened::view(&view, &view)], go: Box::new(|_, w, _, _| post(w, ACT, 0)), suspect, cast, ..Scene::default() }
}
/// Nobody else is suspected: the window's own work is what the control leaves out.
fn two(view: &str, view2: &str, cast: Cast) -> Scene {
    Scene { windows: vec![Opened::view(view, view2)], go: Box::new(|_, w, with, _| post(w, if with { ACT } else { ACT2 }, 0)), cast, ..Scene::default() }
}
fn form(one: &str, other: &str, cast: Cast) -> Scene {
    Scene { windows: vec![Opened::form(one, other)], go: Box::new(|_, w, with, _| press_button(w, usize::from(!with))), cast, ..Scene::default() }
}

pub fn scene(name: &str, c: &Ctx) -> Result<Scene, String> {
    let d = c.dir.display().to_string();
    let pick = |a: u64, b: u64| c.rng(a, b);
    let zip = r#""C:\Program Files\7-Zip\7z.exe""#;
    Ok(match name {
        // ---- the virus scanner ----
        // Real-time protection is on for every scene; here the control excludes the one folder.
        "defender-unpack" => {
            let src = find(r"C:\hostedtoolcache\windows\go\*\x64\bin\go.exe")?;
            Scene {
                prepare: Box::new(|c| exclude(c, true)),
                before: Box::new(|c, with| exclude(c, !with)),
                ..same(format!("unpack|{src}|{d}|{}|{}", pick(3, 6), pick(2000, 5000)), Cast { suspect: DEFENDER, base: SELF, through: &[] }, nobody())
            }
        }
        "defender-launch" => {
            let src = find(r"C:\hostedtoolcache\windows\go\*\x64\bin\go.exe")?;
            Scene {
                prepare: Box::new(move |c| {
                    exclude(c, true)?;
                    let b = std::fs::read(&src).map_err(|e| e.to_string())?;
                    (1..60u64).try_for_each(|i| std::fs::write(c.dir.join(format!("{i}.exe")), [&b[..], &(qpc() as u64 + i).to_le_bytes()].concat())).map_err(|e| e.to_string())
                }),
                before: Box::new(|c, with| exclude(c, !with)),
                ..same(format!("runnew|{d}|version"), Cast { suspect: DEFENDER, base: &["itself", "#new"], through: &["csrss.exe"] }, nobody())
            }
        }
        "defender-scan-own" => same(format!("cpu|{}", pick(400, 900)), Cast { suspect: DEFENDER, base: SELF, through: &[] }, load(1, format!("{SCAN}{}", c.corpus()?), NORMAL)),
        "defender-scan-disk" => {
            let blob = c.blob("own.bin", 1500)?;
            same(format!("read|{blob}|{}|{}", pick(100, 250), pick(16, 128)), Cast { suspect: DEFENDER, base: &["itself", "disk"], through: &[] }, load(1, format!("{SCAN}{}", c.corpus()?), NORMAL))
        }
        // ---- processors ----
        "archive-cpu" => {
            let n = pick(6, 9) as usize;
            same(format!("cpu|{}", pick(250, 350)), Cast { suspect: &["7z.exe"], base: SELF, through: &[] }, load(n, format!("{zip} a -mx{} -mmt4 {d}\\#.7z {}", pick(5, 9), c.corpus()?), NORMAL))
        }
        "archive-own" => same(format!("cpu|{}", pick(400, 900)), Cast { suspect: &["7z.exe"], base: SELF, through: &[] }, load(1, format!("{zip} a -mx9 -mmt4 {d}\\#.7z {}", c.corpus()?), LOW)),
        "tar-cpu" => {
            let n = pick(24, 36) as usize;
            same(format!("cpu|{}", pick(250, 350)), Cast { suspect: &["tar.exe"], base: SELF, through: &[] }, load(n, format!("tar.exe -cjf {d}\\#.tbz {}", c.corpus()?), NORMAL))
        }
        "compiler-cpu" => {
            let src = std::env::current_dir().map_err(|e| e.to_string())?.join(r"crates\etl\src\lib.rs");
            let core = std::env::current_dir().map_err(|e| e.to_string())?.join(r"crates\core\src\lib.rs");
            if !src.exists() || !core.exists() {
                return Err("start me in the repository".into());
            }
            let line = format!("rustc.exe --edition 2021 -O -C codegen-units=16 --crate-type rlib --crate-name lagcam_core --out-dir {d}\\o# {}", core.display());
            same(format!("cpu|{}", pick(250, 350)), Cast { suspect: &["rustc.exe", "link.exe", "cargo.exe"], base: SELF, through: &[] }, load(pick(24, 32) as usize, line, NORMAL))
        }
        "browser-cpu" => {
            let page = c.dir.join("busy.html");
            let n = pick(26, 40);
            std::fs::write(&page, format!("<script>const b=new Blob(['let x=1;while(1){{x=Math.sin(x)+1}}']);for(let i=0;i<{n};i++)new Worker(URL.createObjectURL(b))</script>busy")).map_err(|e| e.to_string())?;
            let line = format!(r#""C:\Program Files\Google\Chrome\Application\chrome.exe" --no-first-run --no-default-browser-check --user-data-dir={d}\chrome --window-position=700,500 --window-size=500,300 file:///{}"#, page.display().to_string().replace('\\', "/"));
            Scene { lead: 6_000, ..same(format!("cpu|{}", pick(250, 350)), Cast { suspect: &["chrome.exe"], base: SELF, through: &[] }, once(line, NORMAL)) }
        }
        // People do start their packers with high priority, to "make it faster".
        "archive-high" => same(format!("cpu|{}", pick(40, 90)), Cast { suspect: &["7z.exe"], base: SELF, through: &[] }, load(2, format!("{zip} a -mx9 -mmt4 {d}\\#.7z {}", c.corpus()?), HIGH)),
        "dism-cpu" => Scene {
            lead: 12_000,
            ..same(format!("cpu|{}", pick(300, 600)), Cast { suspect: &["tiworker.exe", "dism.exe", "dismhost.exe", "trustedinstaller.exe"], base: SELF, through: &[] }, load(1, "dism.exe /Online /Cleanup-Image /ScanHealth".into(), NORMAL))
        },
        "index-own" => Scene {
            prepare: Box::new(|c| {
                say(&format!("search: {}", ps("Set-Service WSearch -StartupType Manual; Start-Service WSearch; (Get-Service WSearch).Status")));
                let t = "the quick brown fox jumps over the lazy dog and writes another line of a letter\r\n".repeat(200);
                let home = std::env::var("USERPROFILE").unwrap_or_default();
                let dir = std::path::Path::new(&home).join("Documents").join("realworld");
                let _ = std::fs::create_dir_all(&dir);
                (0..3000).try_for_each(|i| std::fs::write(dir.join(format!("letter{i}.txt")), format!("{i} {t}"))).map_err(|e| format!("{}: {e}", c.dir.display()))
            }),
            ..same(format!("cpu|{}", pick(300, 600)), Cast { suspect: &["searchindexer.exe", "searchprotocolhost.exe", "searchfilterhost.exe"], base: SELF, through: &[] }, nobody())
        },
        // ---- the disk ----
        "copy-disk" => {
            let (own, src) = (c.blob("own.bin", 1500)?, c.blobs("many", 8, 400)?);
            Scene { lead: 1_500, ..same(format!("read|{own}|{}|{}", pick(2, 5), pick(16, 64)), Cast { suspect: &["robocopy.exe"], base: &["itself", "disk"], through: &[] }, load(1, format!("robocopy.exe {src} {d}\\copy# /MT:32 /J /IS /IT"), NORMAL)) }
        }
        "archive-disk" => {
            let (own, src) = (c.blob("own.bin", 1500)?, c.blobs("many", 8, 400)?);
            Scene { lead: 1_500, ..same(format!("read|{own}|{}|{}", pick(2, 5), pick(16, 64)), Cast { suspect: &["7z.exe"], base: &["itself", "disk"], through: &[] }, load(3, format!("{zip} a -mx0 -ssw {d}\\#.7z {src}"), NORMAL)) }
        }
        "save-own" => same(format!("save|{d}\\letter|{}|{}", pick(900, 1500), pick(64, 256)), Cast { suspect: &["7z.exe"], base: &["itself", "disk"], through: &[] }, load(1, format!("{zip} a -mx9 -mmt2 {d}\\#.7z {}", c.corpus()?), LOW)),
        "explorer-copy" => {
            let (own, src) = (c.blob("own.bin", 1500)?, c.blobs("many", 8, 400)?);
            let script = format!("(New-Object -ComObject Shell.Application).NameSpace('{d}').CopyHere('{src}', 16); Start-Sleep 30");
            std::fs::write(c.dir.join("copy.ps1"), script).map_err(|e| e.to_string())?;
            Scene {
                lead: 4_000,
                after: Box::new(|c| drop(std::fs::remove_dir_all(c.dir.join("many")))),
                ..same(format!("read|{own}|{}|{}", pick(2, 5), pick(16, 64)), Cast { suspect: &["explorer.exe", "dllhost.exe", "powershell.exe"], base: &["itself", "disk"], through: &[] }, once(format!("powershell.exe -NoProfile -STA -ExecutionPolicy Bypass -File {d}\\copy.ps1"), NORMAL))
            }
        }
        // ---- somebody has it, somebody is busy ----
        "busy-file" => {
            let doc = c.blob("report.bin", 260)?;
            Scene { lead: 700, ..same(format!("insist|{doc}|30"), Cast { suspect: &["7z.exe"], base: SELF, through: &[] }, once(format!("{zip} a -mx{} -mmt4 {d}\\backup-@.7z {doc}", pick(1, 3)), NORMAL)) }
        }
        "installer-lock" => {
            let p = ps(r"(Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{*' | ? { $_.DisplayName -match 'AWS Command|CMake|MongoDB|Strawberry' -and $_.PSChildName -match '^\{' } | sort EstimatedSize | select -First 1 | % { $_.PSChildName + ' ' + $_.DisplayName })");
            let id = p.split(' ').next().unwrap_or("").to_string();
            say(&format!("product to repair: {p}"));
            Scene { lead: 5_000, ..same(r"lock|Global\_MSIExecute|60".into(), Cast { suspect: &["msiexec.exe"], base: SELF, through: &["services.exe"] }, once(format!("msiexec.exe /fa {id} /qn /norestart"), NORMAL)) }
        }
        // The window tells everybody that a setting changed; Notepad, behind it, is busy with a huge text.
        "hung-neighbour" => {
            let (big, small) = (c.letter("huge.txt", pick(1, 4))?, c.letter("small.txt", 0)?);
            Scene {
                windows: vec![Opened::view("tell", "tell"), Opened::app("notepad.exe", &format!("notepad.exe {big}"), "Notepad"), Opened::app("notepad.exe", &format!("notepad.exe {small}"), "Notepad")],
                go: Box::new(|c, w, with, _| {
                    wrap(&c.window(if with { 1 } else { 2 }));
                    sleep(150);
                    post(w, ACT, 0);
                }),
                cast: Cast { suspect: &["notepad.exe"], base: SELF, through: &[] },
                rest: 9_000,
                ..Scene::default()
            }
        }
        "wmi-hammer" => Scene {
            lead: 8_000,
            suspect: load(pick(8, 14) as usize, r#"pwsh.exe -NoProfile -Command "while (1) { Get-CimInstance Win32_Service | Out-Null }""#.into(), NORMAL),
            go: Box::new(|_, w, _, _| press_button(w, 0)),
            ..form("Get-WmiObject Win32_Service", "1", Cast { suspect: &["pwsh.exe"], base: &["itself", "wmiprvse.exe"], through: &["wmiprvse.exe", "svchost.exe"] })
        },
        "tool-wait" => two("run|powershell.exe|-NoProfile -Command 1", "rest|1", Cast { suspect: &["powershell.exe", "itself"], base: SELF, through: &[] }),
        // ---- the network ----
        "share-look" => two(r"look|\\192.0.2.#\files\letter.txt", r"look|C:\Windows\win.ini", Cast { suspect: &["network"], base: SELF, through: &[] }),
        "share-gone" => Scene {
            windows: vec![Opened::app("notepad.exe", "notepad.exe", "Notepad")],
            go: Box::new(|c, _, with, turn| {
                press(&[VK_CONTROL, b'O' as u16]);
                sleep(2_500);
                let small = c.letter("small.txt", 0).unwrap_or_default();
                typing(&if with { format!(r"\\192.0.2.{}\files\letter.txt", 20 + turn) } else { small });
                sleep(300);
                c.now();
                press(&[VK_RETURN]);
            }),
            tidy: Box::new(|_| (0..3).for_each(|_| { press(&[VK_ESCAPE]); sleep(400) })),
            cast: Cast { suspect: &["network"], base: SELF, through: &["svchost.exe", "system"] },
            ..Scene::default()
        },
        "web-dead" => form("$r = [Net.WebRequest]::Create(\"http://192.0.2.$(Get-Random -Min 20 -Max 250)/\"); $r.Proxy = $null; $r.Timeout = 1500; $r.GetResponse()", "1", Cast { suspect: &["network"], base: SELF, through: &[] }),
        "printer-gone" => two(r"printer|\\192.0.2.#\laser", r"look|C:\Windows\win.ini", Cast { suspect: &["network"], base: SELF, through: &["spoolsv.exe"] }),
        // ---- programs that freeze themselves ----
        "notepad-wrap" | "notepad-wrap-busy" => {
            let (big, small) = (c.letter("huge.txt", pick(1, 4))?, c.letter("small.txt", 0)?);
            let own = name == "notepad-wrap";
            let line = format!("notepad.exe {big}");
            Scene {
                windows: if own { vec![Opened::app("notepad.exe", &line, "Notepad"), Opened::app("notepad.exe", &format!("notepad.exe {small}"), "Notepad")] } else { vec![Opened::app("notepad.exe", &line, "Notepad")] },
                go: Box::new(|_, w, _, _| wrap(w)),
                suspect: if own { nobody() } else { load(1, format!("{zip} a -mx9 -mmt4 {d}\\#.7z {}", c.corpus()?), LOW) },
                cast: if own { Cast { suspect: SELF, base: SELF, through: &[] } } else { Cast { suspect: &["7z.exe"], base: SELF, through: &[] } },
                by_window: own,
                ..Scene::default()
            }
        }
        "paint-invert" => {
            let (big, small) = (c.picture("big.bmp", pick(6_000, 8_000) as u32)?, c.picture("small.bmp", 200)?);
            Scene {
                windows: vec![Opened::app("mspaint.exe", &format!("mspaint.exe {big}"), "MSPaintApp"), Opened::app("mspaint.exe", &format!("mspaint.exe {small}"), "MSPaintApp")],
                go: Box::new(|_, _, _, _| press(&[VK_CONTROL, VK_SHIFT, b'I' as u16])),
                cast: Cast { suspect: SELF, base: SELF, through: &[] },
                by_window: true,
                ..Scene::default()
            }
        }
        // A new text every time, so that it has to come from the disk.
        "notepad-open-copy" => {
            let src = c.blobs("many", 8, 400)?;
            let mb = pick(1, 2);
            let texts: Result<Vec<String>, String> = (0..40).map(|i| c.letter(&format!("letter{i}.txt"), mb)).collect();
            let texts = texts?;
            Scene {
                windows: vec![Opened::app("notepad.exe", "notepad.exe", "Notepad")],
                go: Box::new(move |_, w, _, turn| drop_file(w, &texts[turn as usize % texts.len()])),
                suspect: load(1, format!("robocopy.exe {src} {d}\\copy# /MT:32 /J /IS /IT"), NORMAL),
                lead: 1_500,
                cast: Cast { suspect: &["robocopy.exe"], base: &["itself", "disk"], through: &[] },
                ..Scene::default()
            }
        }
        // The page is busy, the browser's window is not: nothing to report. If something is said, then the browser itself.
        "page-blocks" => {
            let page = c.dir.join("block.html");
            std::fs::write(&page, "<body>press<script>onkeydown=e=>{const t=Date.now();if(e.key=='a')while(Date.now()-t<2000);document.body.append(e.key)}</script>").map_err(|e| e.to_string())?;
            let line = format!(r#""C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe" --no-first-run --no-default-browser-check --user-data-dir={d}\edge --app=file:///{}"#, page.display().to_string().replace('\\', "/"));
            Scene {
                windows: vec![Opened::app("msedge.exe", &line, "Chrome_WidgetWin_1")],
                go: Box::new(|_, _, with, _| (0..4).for_each(|_| { press(&[if with { b'A' } else { b'B' } as u16]); sleep(150) })),
                cast: Cast { suspect: SELF, base: SELF, through: &[] },
                ..Scene::default()
            }
        }
        // Shortcuts whose picture lies on a computer that is gone; one computer per file, because Windows remembers the dead ones.
        "explorer-dead-icons" | "explorer-big-folder" => {
            let (bad, good) = (c.dir.join("folder"), c.dir.join("other"));
            let dead = name == "explorer-dead-icons";
            let _ = (std::fs::create_dir_all(&bad), std::fs::create_dir_all(&good));
            for i in 0..if dead { 0 } else { pick(15_000, 25_000) } {
                std::fs::write(bad.join(format!("picture {i}.txt")), "x").map_err(|e| e.to_string())?;
            }
            for i in 0..5 {
                std::fs::write(good.join(format!("picture {i}.txt")), "x").map_err(|e| e.to_string())?;
            }
            Scene {
                windows: vec![Opened::app("explorer.exe", &format!("explorer.exe {}", bad.display()), "CabinetWClass"), Opened::app("explorer.exe", &format!("explorer.exe {}", good.display()), "CabinetWClass")],
                before: Box::new(move |c, with| {
                    let n = c.rng(20, 250);
                    if dead && with {
                        std::fs::write(bad.join(format!("site {}.url", qpc())), format!("[InternetShortcut]\r\nURL=http://example.com/\r\nIconFile=\\\\192.0.2.{n}\\pictures\\site.ico\r\nIconIndex=0\r\n")).map_err(|e| e.to_string())?;
                    }
                    Ok(())
                }),
                go: Box::new(|_, _, _, _| press(&[VK_F5])),
                cast: Cast { suspect: if dead { &["network"] } else { SELF }, base: SELF, through: &[] },
                by_window: true,
                ..Scene::default()
            }
        }
        // Checking the WMI database holds up everybody who asks WMI.
        "wmi-verify" => Scene {
            lead: 600,
            suspect: load(2, r"C:\Windows\System32\wbem\winmgmt.exe /verifyrepository".into(), NORMAL),
            go: Box::new(|_, w, _, _| press_button(w, 0)),
            ..form("Get-WmiObject Win32_LogicalDisk", "1", Cast { suspect: &["winmgmt.exe"], base: &["itself", "wmiprvse.exe"], through: &["wmiprvse.exe", "svchost.exe"] })
        },
        "regedit-refresh" => Scene {
            // Opens at the last key; `*` unfolds everything below it, F5 reads it all again.
            prepare: Box::new(|_| {
                say(&ps(r"New-Item -Force HKCU:\Software\Microsoft\Windows\CurrentVersion\Applets\Regedit | Out-Null; Set-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Applets\Regedit LastKey 'Computer\HKEY_LOCAL_MACHINE\SOFTWARE\Classes\CLSID'"));
                Ok(())
            }),
            windows: vec![Opened::app("regedit.exe", "regedit.exe /m", "RegEdit_RegEdit")],
            opened: Box::new(|_, _| {
                press(&[VK_MULTIPLY]);
                sleep(30_000);
            }),
            go: Box::new(|_, _, with, _| press(&[if with { VK_F5 } else { VK_F24 }])),
            cast: Cast { suspect: SELF, base: SELF, through: &[] },
            ..Scene::default()
        },
        "form-own-busy" => Scene {
            suspect: load(1, format!("{zip} a -mx9 -mmt4 {d}\\#.7z {}", c.corpus()?), LOW),
            go: Box::new(|_, w, _, _| press_button(w, 0)),
            ..form("$s = 0; foreach ($i in 1..3000000) { $s += $i * 3 }", "1", Cast { suspect: &["7z.exe"], base: SELF, through: &[] })
        },
        "memory-leak" => {
            let js = c.dir.join("leak.js");
            std::fs::write(&js, "const os=require('os'),k=[];const f=()=>{while(os.freemem()>250e6){const b=Buffer.allocUnsafe(64<<20);for(let i=0;i<b.length;i+=8)b.writeDoubleLE(Math.random()*i,i);k.push(b)}for(const b of k)for(let i=0;i<b.length;i+=4096)b[i]++;setTimeout(f,50)};f()").map_err(|e| e.to_string())?;
            Scene { lead: 45_000, rest: 12_000, ..same(format!("touch|{}", pick(500, 900)), Cast { suspect: &["node.exe", "+memory"], base: SELF, through: &["memcompression", "system"] }, once(format!("node.exe {}", js.display()), NORMAL)) }
        }
        x => return Err(format!("no scene called {x}")),
    })
}

/// Notepad's menu entry "Word wrap", twice: only one of the two directions is slow, so every turn has the slow one once.
fn wrap(w: &Window) {
    post(w, WM_COMMAND, 32);
    post(w, WM_COMMAND, 32);
}
