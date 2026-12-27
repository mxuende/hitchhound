//! What a "make it gentle" button changes, what it cannot change, and what remains when we are gone.
use super::act::*;
use super::sys::*;
use std::io::Write;
use std::path::Path;
use windows_sys::Win32::System::Threading::*;

fn show(s: State) -> String {
    format!("class {:#x} eco {}/{} disk {} memory {} cores {:#x}", s.class, s.eco.0, s.eco.1, s.io, s.memory, s.cores)
}
fn look(pid: u32) -> String {
    open(pid, PROCESS_QUERY_LIMITED_INFORMATION).map_or_else(|e| format!("error {e}"), |h| show(state(h.0)))
}

pub fn main(dir: &Path) -> i32 {
    step("facts", 180);
    let _ = std::fs::create_dir_all(dir);
    println!("F {}", like_home());
    println!("F rights: debug {}", privilege("SeDebugPrivilege"));
    let every = [Do::Class(IDLE_PRIORITY_CLASS), Do::Eco, Do::Io(0), Do::Memory(1)];

    // 1. Put back exactly. A copy of cmd under its own name, so that nobody else is touched.
    let _ = std::fs::copy(r"C:\Windows\System32\cmd.exe", dir.join("mother.exe"));
    let job = Job::new();
    let p = std::process::Command::new(dir.join("mother.exe")).arg("/q").current_dir(dir).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn();
    let Ok(mut p) = p else {
        println!("F could not start the test program");
        return 1;
    };
    job.take(&p);
    sleep(500);
    println!("F fresh program       {}", look(p.id()));
    let (was, bad) = apply(&["mother.exe"], &every);
    println!("F made gentle         {} {bad}", look(p.id()));
    let left = undo(&was);
    println!("F undone              {} ({left} not as before)", look(p.id()));

    // 2. What do programs inherit that a gentle program starts?
    let (_, bad) = apply(&["mother.exe"], &every);
    if let Some(i) = p.stdin.as_mut() {
        let _ = i.write_all(b"start /b waitfor.exe /t 20 nobody\r\n");
        let _ = i.flush();
    }
    sleep(2000);
    println!("F gentle mother       {} {bad}", look(p.id()));
    named(&["waitfor.exe"]).into_iter().for_each(|c| println!("F started by it       {}", look(c)));
    job.kill();
    let _ = p.wait();
    sleep(500);

    // 3. The helper that made it gentle is gone; then the culprit is started again.
    for again in [false, true] {
        let job = Job::new();
        let Ok(k) = start("waitfor.exe /t 60 somebody", dir) else { continue };
        job.take(&k);
        sleep(500);
        if again {
            println!("F culprit started anew {}", look(k.id()));
        } else {
            let me = std::env::current_exe().unwrap_or_default();
            let o = std::process::Command::new(me).args(["gentle", "--name", "waitfor.exe"]).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
            println!("F helper said {o:?} and is gone; the culprit is now {}", look(k.id()));
        }
        job.kill();
        sleep(500);
    }

    // 4. Who can be made gentle at all? Nothing is changed here: only the door is tried.
    for n in ["MsMpEng.exe", "NisSrv.exe", "SearchIndexer.exe", "TiWorker.exe", "TrustedInstaller.exe", "WmiPrvSE.exe", "svchost.exe", "csrss.exe", "services.exe", "lsass.exe", "dwm.exe", "audiodg.exe", "explorer.exe", "spoolsv.exe", "OneDrive.exe", "MoUsoCoreWorker.exe", "RuntimeBroker.exe"] {
        let (mut ok, mut no, mut first) = (0, vec![], String::new());
        for pid in named(&[n]) {
            match open(pid, CHANGE) {
                Ok(h) => {
                    ok += 1;
                    if ok == 1 {
                        first = show(state(h.0));
                    }
                }
                Err(e) => no.push(e),
            }
        }
        let refused = no.len();
        no.sort();
        no.dedup();
        println!("F door {n}: {ok} can be changed, {refused} refused {no:?} {first}");
    }
    0
}
