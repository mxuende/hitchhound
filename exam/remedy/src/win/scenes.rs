//! Which culprit, which frozen window, and which remedies are tried on it.
//! Remedies marked "tip" are what people pass on; whether they do anything is the question.
use super::act::{self, Do, EFFICIENCY};
use super::sys::*;
use super::Ctx;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Threading::*;

pub const ALL: &[&str] = &["cpu-7z", "cpu-chrome", "scan-cpu", "scan-files", "disk-copy", "disk-cached", "disk-7z", "memory", "wmi", "held-file", "full-disk", "drives", "printer", "servicing", "search"];

pub enum Victim {
    Window(String),
    /// A real .NET window whose button runs this script on the window's own thread.
    Form(String),
}
type Fun = Box<dyn Fn() -> String>;
pub enum Remedy {
    /// Done to every process with one of these names, and undone.
    Culprit(&'static [&'static str], Vec<Do>),
    /// The frozen window itself gets a higher priority.
    Window(u32),
    /// Something switched on and off again; `restart` = the culprit starts its work anew each time.
    Setting { on: Fun, off: Fun, restart: bool },
}
pub struct Scene {
    pub words: &'static str,
    pub victim: Victim,
    pub names: &'static [&'static str],
    /// Command lines; `@` becomes a number that is never the same twice.
    pub culprit: Vec<String>,
    /// ms from the start of the culprit to the first click.
    pub lead: u32,
    /// ms from the change to the first click.
    pub settle: u32,
    pub rest: u32,
    pub clicks: usize,
    /// The culprit stays the same one for all rounds.
    pub keep: bool,
    /// The culprit starts anew for every click.
    pub each: bool,
    pub prepare: Box<dyn Fn(&Ctx) -> Result<(), String>>,
    pub stop: Box<dyn Fn()>,
    pub tidy: Box<dyn Fn(&Ctx)>,
    pub remedies: Vec<(&'static str, Remedy)>,
}
impl Default for Scene {
    fn default() -> Scene {
        Scene {
            words: "", victim: Victim::Window("cpu|90".into()), names: &[], culprit: vec![], lead: 3_000, settle: 1_200, rest: 250, clicks: 3, keep: false, each: false,
            prepare: Box::new(|_| Ok(())), stop: Box::new(|| ()), tidy: Box::new(|_| ()), remedies: vec![],
        }
    }
}

const BELOW: Do = Do::Class(BELOW_NORMAL_PRIORITY_CLASS);
const IDLE: Do = Do::Class(IDLE_PRIORITY_CLASS);
const SCAN: &str = r#""C:\Program Files\Windows Defender\MpCmdRun.exe" -Scan -ScanType 3 -DisableRemediation -File "#;
const ZIP: &str = r#""C:\Program Files\7-Zip\7z.exe""#;

fn shell(on: impl Into<String>, off: impl Into<String>, restart: bool) -> Remedy {
    let (on, off) = (on.into(), off.into());
    Remedy::Setting { on: Box::new(move || ps(&on)), off: Box::new(move || ps(&off)), restart }
}
fn cleaner() -> Remedy {
    Remedy::Setting { on: Box::new(act::cleaner), off: Box::new(String::new), restart: false }
}
fn make(p: std::path::PathBuf) -> Result<String, String> {
    std::fs::create_dir_all(&p).map_err(|e| e.to_string())?;
    Ok(p.display().to_string())
}
/// A big file of chance, so that nobody can take a shortcut.
fn blob(c: &Ctx, name: &str, mb: usize) -> Result<String, String> {
    use std::io::Write;
    let p = c.dir.join(name);
    if p.metadata().map_or(0, |m| m.len()) != (mb as u64) << 20 {
        let mut f = std::fs::File::create(&p).map_err(|e| e.to_string())?;
        for _ in 0..mb {
            let b: Vec<u8> = (0..131_072).flat_map(|_| c.next(0, u64::MAX - 1).to_le_bytes()).collect();
            f.write_all(&b).map_err(|e| e.to_string())?;
        }
        f.sync_all().map_err(|e| e.to_string())?;
    }
    Ok(p.display().to_string())
}
/// A web page that calculates in `n` workers.
fn busy_page(c: &Ctx, n: u32) -> Result<String, String> {
    let page = c.dir.join(format!("busy{n}.html"));
    std::fs::write(&page, format!("<script>const b=new Blob(['let x=1;while(1){{x=Math.sin(x)+1}}']);for(let i=0;i<{n};i++)new Worker(URL.createObjectURL(b))</script>busy")).map_err(|e| e.to_string())?;
    Ok(format!(
        r#""C:\Program Files\Google\Chrome\Application\chrome.exe" --no-first-run --no-default-browser-check --user-data-dir={}\chrome{n} --window-position=700,500 --window-size=500,300 file:///{}"#,
        c.dir.display(), page.display().to_string().replace('\\', "/")
    ))
}
fn cancel_scan() {
    let _ = start(r#""C:\Program Files\Windows Defender\MpCmdRun.exe" -Scan -Cancel"#, std::path::Path::new("C:\\")).map(|mut c| c.wait());
}
/// Drive Z: leads to an address that nobody has (reserved for examples), as after a server was switched off.
fn dead_drive(there: bool) -> String {
    let flags = if there { DDD_RAW_TARGET_PATH } else { DDD_RAW_TARGET_PATH | DDD_REMOVE_DEFINITION | DDD_EXACT_MATCH_ON_REMOVE };
    let ok = unsafe { DefineDosDeviceW(flags, wide("Z:").as_ptr(), wide(r"\??\UNC\192.0.2.44\files").as_ptr()) };
    if ok == 0 { format!("drive letter: error {}", unsafe { windows_sys::Win32::Foundation::GetLastError() }) } else { String::new() }
}
/// One big film on the little full disk.
fn film(there: bool) -> String {
    use std::io::Write;
    let r = if there {
        std::fs::File::create("V:\\film.bin").and_then(|mut f| {
            let b = vec![5u8; 1 << 20];
            (0..900).try_for_each(|_| f.write_all(&b))?;
            f.sync_all()
        })
    } else {
        std::fs::remove_file("V:\\film.bin")
    };
    r.map_or_else(|e| format!("film: {e}"), |_| String::new())
}
fn letters(dir: &std::path::Path, turn: &std::cell::Cell<u64>) {
    let t = "the quick brown fox jumps over the lazy dog and writes another line of a letter\r\n".repeat(150);
    turn.set(turn.get() + 1);
    (0..1500).for_each(|i| drop(std::fs::write(dir.join(format!("letter{}-{i}.txt", turn.get())), format!("{i} {} {t}", turn.get()))));
}

pub fn scene(name: &str, c: &Ctx) -> Result<Scene, String> {
    let d = c.dir.display().to_string();
    let gentle = |n: &'static [&'static str]| vec![("below", Remedy::Culprit(n, vec![BELOW])), ("efficiency", Remedy::Culprit(n, EFFICIENCY.to_vec()))];
    let disk = |n: &'static [&'static str]| {
        vec![
            ("efficiency", Remedy::Culprit(n, EFFICIENCY.to_vec())),
            ("io-low", Remedy::Culprit(n, vec![Do::Io(1)])),
            ("io-verylow", Remedy::Culprit(n, vec![Do::Io(0)])),
            ("efficiency+io-verylow", Remedy::Culprit(n, vec![IDLE, Do::Eco, Do::Io(0)])),
        ]
    };
    // Reads past the cache and saves, as a program does that opens and stores a document.
    let reader = |c: &Ctx| -> Result<Victim, String> { Ok(Victim::Window(format!("read|{}|40|64+save|{d}\\letter|3|256", blob(c, "own.bin", 1500)?))) };
    let many = |c: &Ctx| -> Result<String, String> {
        let m = make(c.dir.join("many"))?;
        (0..8).try_for_each(|i| blob(c, &format!("many\\{i}.bin"), 400).map(drop))?;
        Ok(m)
    };
    Ok(match name {
        "cpu-7z" => {
            const N: &[&str] = &["7z.exe"];
            const KEY: &str = r"Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control\PriorityControl Win32PrioritySeparation";
            let plan = ps("(powercfg /getactivescheme) -replace '.*GUID: ([0-9a-f-]+).*','$1'");
            let sched = ps(r"(Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control\PriorityControl).Win32PrioritySeparation");
            println!("power plan {plan}, scheduling {sched}");
            Scene {
                words: "one archiver with 16 threads takes all processors",
                names: N,
                culprit: vec![format!(r"{ZIP} a -mx7 -md16m -mmt16 {d}\@.7z C:\hostedtoolcache\windows\go")],
                remedies: vec![
                    ("below", Remedy::Culprit(N, vec![BELOW])),
                    ("idle", Remedy::Culprit(N, vec![IDLE])),
                    ("eco", Remedy::Culprit(N, vec![Do::Eco])),
                    ("efficiency", Remedy::Culprit(N, EFFICIENCY.to_vec())),
                    ("tip-half-the-cores", Remedy::Culprit(N, vec![Do::Half])),
                    ("tip-window-high", Remedy::Window(HIGH_PRIORITY_CLASS)),
                    ("tip-power-plan", shell("powercfg /setactive 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c", format!("powercfg /setactive {plan}"), false)),
                    ("tip-programs-first", shell(format!("{KEY} 38"), format!("{KEY} {sched}"), false)),
                    ("tip-memory-cleaner", cleaner()),
                ],
                ..Scene::default()
            }
        }
        "cpu-chrome" => {
            const N: &[&str] = &["chrome.exe"];
            Scene { words: "a web page takes all processors", names: N, culprit: vec![busy_page(c, 14)?], lead: 7_000, keep: true, remedies: gentle(N), ..Scene::default() }
        }
        "scan-cpu" | "scan-files" => {
            const N: &[&str] = &["MsMpEng.exe"];
            let go = std::fs::read_dir(r"C:\hostedtoolcache\windows\go").map_err(|e| e.to_string())?.flatten().next().ok_or("no go")?.path();
            let exe = ["x64", "arm64"].iter().map(|a| go.join(a).join(r"bin\go.exe")).find(|p| p.exists()).ok_or("no go.exe")?;
            let old = |k: &str| ps(&format!("(Get-MpPreference).{k}"));
            let (load, low, only) = (old("ScanAvgCPULoadFactor"), old("EnableLowCpuPriority"), old("ThrottleForScheduledScanOnly"));
            println!("Defender: load {load}, low priority {low}, throttle for scheduled scans only {only}");
            println!("{}", ps("Set-MpPreference -ScanAvgCPULoadFactor 100"));
            let limit = |on: &str, off: &str| shell(format!("Set-MpPreference {on}"), format!("Set-MpPreference {off}"), true);
            let cpu = name == "scan-cpu";
            Scene {
                words: if cpu { "Defender scans a big folder" } else { "Defender scans a big folder while the window unpacks new programs" },
                victim: Victim::Window(if cpu { "cpu|90".into() } else { format!("unpack|{}|{d}|12|3000", exe.display()) }),
                names: N,
                culprit: vec![format!(r"{SCAN}C:\hostedtoolcache")],
                lead: 8_000,
                stop: Box::new(cancel_scan),
                remedies: vec![
                    ("efficiency", Remedy::Culprit(N, EFFICIENCY.to_vec())),
                    ("io-verylow", Remedy::Culprit(N, vec![Do::Io(0)])),
                    ("cpu-limit-20", limit("-ScanAvgCPULoadFactor 20 -ThrottleForScheduledScanOnly $true", "-ScanAvgCPULoadFactor 100")),
                    ("cpu-limit-20-by-hand-too", limit("-ScanAvgCPULoadFactor 20 -ThrottleForScheduledScanOnly $false", "-ScanAvgCPULoadFactor 100 -ThrottleForScheduledScanOnly $true")),
                    ("low-priority-setting", limit("-EnableLowCpuPriority $true", "-EnableLowCpuPriority $false")),
                ],
                tidy: Box::new(move |_| println!("{}", ps(&format!("Set-MpPreference -ScanAvgCPULoadFactor {load} -EnableLowCpuPriority ${low} -ThrottleForScheduledScanOnly ${only}")))),
                ..Scene::default()
            }
        }
        "disk-copy" | "disk-cached" => {
            const N: &[&str] = &["Robocopy.exe"];
            let direct = name == "disk-copy";
            Scene {
                words: if direct { "a big copy keeps the disk busy (past the cache)" } else { "a big copy keeps the disk busy (through the cache, as Explorer copies)" },
                victim: reader(c)?,
                names: N,
                culprit: vec![format!(r#"cmd.exe /c "for /l %i in (1,1,99) do robocopy.exe {} {d}\copy /MT:32 {}/IS /IT""#, many(c)?, if direct { "/J " } else { "" })],
                lead: 2_500,
                keep: true,
                remedies: disk(N),
                tidy: Box::new(|c| drop(std::fs::remove_dir_all(c.dir.join("copy")))),
                ..Scene::default()
            }
        }
        "disk-7z" => {
            const N: &[&str] = &["7z.exe"];
            let (many, out) = (many(c)?, make(c.dir.join("out"))?);
            Scene {
                words: "three backups run at once and keep the disk busy",
                victim: reader(c)?,
                names: N,
                culprit: (0..3).map(|i| format!(r#"cmd.exe /c "for /l %i in (1,1,99) do ({ZIP} a -mx0 -ssw {out}\{i}.7z {many} & del {out}\{i}.7z)""#)).collect(),
                lead: 2_500,
                keep: true,
                remedies: disk(N),
                tidy: Box::new(|c| drop(std::fs::remove_dir_all(c.dir.join("out")))),
                ..Scene::default()
            }
        }
        "memory" => {
            const N: &[&str] = &["node.exe"];
            let js = c.dir.join("leak.js");
            std::fs::write(&js, "const os=require('os'),k=[];const f=()=>{while(os.freemem()>250e6){const b=Buffer.allocUnsafe(64<<20);for(let i=0;i<b.length;i+=8)b.writeDoubleLE(Math.random()*i,i);k.push(b)}for(const b of k)for(let i=0;i<b.length;i+=4096)b[i]++;setTimeout(f,50)};f()").map_err(|e| e.to_string())?;
            Scene {
                words: "one program has eaten the memory and keeps using it",
                victim: Victim::Window("touch|700".into()),
                names: N,
                culprit: vec![format!("node.exe {}", js.display())],
                lead: 60_000,
                settle: 4_000,
                rest: 2_500,
                clicks: 2,
                keep: true,
                remedies: vec![
                    ("efficiency", Remedy::Culprit(N, EFFICIENCY.to_vec())),
                    ("memory-verylow", Remedy::Culprit(N, vec![Do::Memory(1)])),
                    ("memory-verylow+trim", Remedy::Culprit(N, vec![Do::Memory(1), Do::Trim])),
                    ("tip-memory-cleaner", cleaner()),
                ],
                ..Scene::default()
            }
        }
        "wmi" => {
            const N: &[&str] = &["pwsh.exe"];
            Scene {
                words: "twelve scripts keep asking WMI, the window asks WMI too",
                victim: Victim::Form("Get-WmiObject Win32_Process -Filter 'ProcessId=4' | Out-Null".into()),
                names: N,
                culprit: vec![r#"pwsh.exe -NoProfile -Command "while (1) { Get-CimInstance Win32_Process | Out-Null }""#.into(); 12],
                lead: 12_000,
                keep: true,
                remedies: gentle(N).into_iter().chain([("efficiency-on-wmiprvse", Remedy::Culprit(&["WmiPrvSE.exe"], EFFICIENCY.to_vec()))]).collect(),
                ..Scene::default()
            }
        }
        // Here the window waits FOR the culprit. Making the culprit slower should make it worse: when never to offer the button.
        "held-file" => {
            const N: &[&str] = &["7z.exe"];
            let doc = blob(c, "report.bin", 60)?;
            Scene {
                words: "a backup has the document open, the window waits for it, a web page keeps the processors busy",
                victim: Victim::Window(format!("insist|{doc}|60")),
                names: N,
                // The page needs a moment to start; then the archiver comes.
                culprit: vec![busy_page(c, 8)?, format!(r#"cmd.exe /c "ping -n 7 127.0.0.1 >nul & {ZIP} a -mx3 -mmt4 {d}\held@.7z {doc}""#)],
                lead: 7_000,
                settle: 0,
                rest: 100,
                clicks: 1,
                each: true,
                remedies: gentle(N),
                ..Scene::default()
            }
        }
        // Its own small disk in a file, nearly full, the free space in small holes; the remedy deletes one big film.
        "full-disk" => Scene {
            words: "saving on a disk that is nearly full",
            victim: Victim::Window(r"save|V:\letter|4|20000".into()),
            prepare: Box::new(|c| {
                let (f, s) = (c.dir.join("small.vhdx"), c.dir.join("disk.txt"));
                std::fs::write(&s, format!("create vdisk file={} maximum=3000 type=fixed\r\nattach vdisk\r\ncreate partition primary\r\nformat fs=ntfs quick\r\nassign letter=V\r\n", f.display())).map_err(|e| e.to_string())?;
                println!("disk: {}", ps(&format!("(diskpart /s {}) -match 'success|error'", s.display())).chars().take(400).collect::<String>());
                let e = film(true);
                if !e.is_empty() {
                    return Err(e);
                }
                let (b, mut n) = (vec![6u8; 128 << 10], 0);
                while std::fs::write(format!("V:\\{n}.dat"), &b).is_ok() {
                    n += 1;
                }
                (0..n).step_by(8).for_each(|i| drop(std::fs::remove_file(format!("V:\\{i}.dat"))));
                println!("{n} files; {}", ps("$v = Get-Volume V; \"$([int]($v.SizeRemaining/1MB)) of $([int]($v.Size/1MB)) MB free\""));
                Ok(())
            }),
            settle: 2_500,
            remedies: vec![("free-space", Remedy::Setting { on: Box::new(|| film(false)), off: Box::new(|| film(true)), restart: false })],
            tidy: Box::new(|c| {
                let _ = std::fs::write(c.dir.join("off.txt"), format!("select vdisk file={}\r\ndetach vdisk\r\n", c.dir.join("small.vhdx").display()));
                ps(&format!("diskpart /s {}", c.dir.join("off.txt").display()));
            }),
            ..Scene::default()
        },
        "drives" => Scene {
            words: "drive Z: leads to a server that is gone; the window asks every drive for its free space, as Save as does",
            victim: Victim::Window("drives".into()),
            settle: 3_000,
            clicks: 1,
            // The first look is taken before the drive is there: that is the click alone.
            remedies: vec![("disconnect-the-drive", Remedy::Setting { on: Box::new(|| dead_drive(false)), off: Box::new(|| dead_drive(true)), restart: false })],
            tidy: Box::new(|_| drop(dead_drive(false))),
            ..Scene::default()
        },
        "printer" => Scene {
            words: "the default printer is a network printer that is switched off; the window asks for its paper sizes",
            victim: Victim::Form("$s = New-Object Drawing.Printing.PrinterSettings; $s.IsValid; $s.DefaultPageSettings.PaperSize; $s.PaperSizes.Count".into()),
            prepare: Box::new(|_| {
                println!("printer: {}", ps("Add-PrinterPort -Name gone -PrinterHostAddress 192.0.2.50; Add-PrinterDriver -Name 'Generic / Text Only' -ErrorAction SilentlyContinue; Add-Printer -Name gone -PortName gone -DriverName 'Generic / Text Only'; (Get-Printer).Name -join ','; rundll32 printui.dll,PrintUIEntry /y /n gone"));
                Ok(())
            }),
            settle: 2_000,
            remedies: vec![("another-default-printer", shell("rundll32 printui.dll,PrintUIEntry /y /n 'Microsoft Print to PDF'; sleep 1", "rundll32 printui.dll,PrintUIEntry /y /n gone; sleep 1", false))],
            ..Scene::default()
        },
        "servicing" => {
            const N: &[&str] = &["TiWorker.exe", "Dism.exe", "DismHost.exe"];
            Scene {
                words: "Windows checks its own files, as during an update",
                victim: Victim::Window(format!("cpu|60+save|{d}\\letter|6|256")),
                names: N,
                culprit: vec!["dism.exe /Online /Cleanup-Image /ScanHealth".into()],
                lead: 15_000,
                keep: true,
                remedies: vec![("efficiency+io-verylow", Remedy::Culprit(N, vec![IDLE, Do::Eco, Do::Io(0)]))],
                ..Scene::default()
            }
        }
        "search" => {
            const N: &[&str] = &["SearchIndexer.exe", "SearchProtocolHost.exe", "SearchFilterHost.exe"];
            let home = std::path::Path::new(&std::env::var("USERPROFILE").unwrap_or_default()).join("Documents").join("remedy");
            let h = make(home.clone())?;
            println!("search: {}", ps("Set-Service WSearch -StartupType Manual; Start-Service WSearch; (Get-Service WSearch).Status"));
            let n = std::rc::Rc::new(std::cell::Cell::new(0));
            letters(&home, &n);
            let change = |sign: &str| -> Fun {
                let (line, home, n) = (format!("attrib {sign}I '{h}' /S /D"), home.clone(), n.clone());
                Box::new(move || {
                    let said = ps(&line);
                    letters(&home, &n);
                    said
                })
            };
            Scene {
                words: "Windows Search reads 1500 new letters",
                victim: Victim::Window(format!("cpu|90+save|{d}\\letter|3|256")),
                names: N,
                lead: 0,
                settle: 4_000,
                remedies: vec![("folder-not-indexed", Remedy::Setting { on: change("+"), off: change("-"), restart: false })],
                tidy: Box::new(move |_| drop(std::fs::remove_dir_all(&home))),
                ..Scene::default()
            }
        }
        x => return Err(format!("no scene called {x}")),
    })
}
