//! What a contestant costs while nothing is wrong: its own use, and how much slower other work gets.

use super::cast::{make_big_file, BIG_FILE};
use super::contest::{exe_of, programs};
use super::proc::*;
use super::stage::{hand, Cast, Running};
use super::sys::*;
use crate::contestants::*;
use crate::json::Json;
use crate::options::Options;
use crate::plan::*;
use crate::rng::Rng;
use std::io::Write;

/// The work that others have to do meanwhile: calculating on half of the processors, two threads
/// that hand over to each other, and small reads straight from the disk.
struct Work {
    file: Handle,
    block: Block,
    random: Rng,
}

impl Work {
    fn unit(&mut self) {
        std::thread::scope(|s| {
            for _ in 0..(processors() / 2).max(1) {
                s.spawn(|| work(4.0));
            }
        });
        let (there, here) = std::sync::mpsc::channel::<u32>();
        let (back, home) = std::sync::mpsc::channel::<u32>();
        std::thread::scope(|s| {
            s.spawn(move || here.into_iter().for_each(|n| drop(back.send(n))));
            for n in 0..300 {
                let _ = there.send(n);
                let _ = home.recv();
            }
            drop(there);
        });
        for _ in 0..10 {
            let at = u64::from(self.random.range(0, (BIG_FILE >> 12) as u32 - 1)) << 12;
            read_at(&self.file, at, &mut self.block.bytes()[..4096]);
        }
    }
    fn run(&mut self, units: u32) -> f64 {
        let t = qpc();
        (0..units).for_each(|_| self.unit());
        ms(qpc() - t)
    }
}

pub fn run(o: &Options) -> Result<(), String> {
    need_console();
    println!("priorities we were started with: {}", like_at_home()?);
    let out = std::path::absolute(o.text("out").ok_or("--out DIR is missing")?).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let reps = o.number("reps", 8)?;
    let seconds = o.number("seconds", 10)?.max(1);
    let programs = programs(o)?;
    let mut blocks: Vec<Contestant> = vec![NOBODY, NOBODY];
    blocks.extend(COST.into_iter().filter(|c| exe_of(&programs, c).is_some()));

    let temp = std::env::temp_dir().join(format!("arena-cost-{}", std::process::id()));
    std::fs::create_dir_all(&temp).map_err(|e| e.to_string())?;
    let path = temp.join("job.dat").display().to_string();
    make_big_file(&path)?;
    work(1.0); // measures the processor
    let mut job = Work { file: open(&path, Open::Direct)?, block: Block::new(4096).ok_or("no memory")?, random: Rng::new(8) };
    job.run(20);
    let units = (seconds as f64 * 1000.0 / (job.run(40) / 40.0)).ceil().max(1.0) as u32;
    println!("one block is {units} units of work");

    let mut log = std::fs::File::create(out.join("cost.jsonl")).map_err(|e| e.to_string())?;
    for rep in 0..reps {
        let plan = Plan::new(9_000 + rep, Cause::OwnWork, 0);
        let victim = format!("{}.exe", plan.exe(Role::Victim));
        let mut cast = Cast::raise(&plan, true, &temp.join(format!("rep{rep}")), 0)?;
        cast.start(qpc() + ticks(100.0));
        Rng::new(rep ^ 0xC057).shuffle(&mut blocks);
        for c in &blocks {
            let dir = out.join(format!("{rep}-{}", c.name));
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let started = exe_of(&programs, c).map(|exe| Running::start(c, exe, &dir, &victim, seconds as u32 * 3 + 120));
            // Somebody is using the computer: that is when every recorder has to work.
            hand(rep, qpc() + ticks(5_000.0 + seconds as f64 * 1300.0));
            sleep_ms(5_000);
            let (running, trouble) = match started {
                Some(Ok(r)) => (Some(r), Json::Null),
                Some(Err(e)) => (None, e.into()),
                None => (None, Json::Null),
            };
            let before = running.as_ref().map_or(Usage::default(), |r| r.job.usage());
            let job_ms = job.run(units);
            let after = running.as_ref().map_or(Usage::default(), |r| r.job.usage());
            let buffers_mb = running.as_ref().map_or(0.0, Running::buffers_mb);
            let sessions_left = running.map_or(0, |r| r.stop().1.len());
            let line = Json::obj([
                ("rep", (rep as i64).into()),
                ("contestant", c.name.into()),
                ("job_ms", job_ms.into()),
                ("seconds", (job_ms / 1000.0).into()),
                ("cpu_ms", (after.cpu_ms - before.cpu_ms).into()),
                ("memory_mb", after.peak_memory_mb.into()),
                ("written_mb", (after.written_mb - before.written_mb).into()),
                ("buffers_mb", buffers_mb.into()),
                ("sessions_left", sessions_left.into()),
                ("trouble", trouble),
            ]);
            println!("{line}");
            writeln!(log, "{line}").map_err(|e| e.to_string())?;
        }
    }
    drop(job);
    let _ = std::fs::remove_dir_all(&temp);
    Ok(())
}
