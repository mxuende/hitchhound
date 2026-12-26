# The other programs: what they do, how, and where they are better

Read on 2026-12-26 from source, not from advertising. No code was copied. Nothing here was run on Windows yet, so everything about behaviour is "the source says", and every cost figure is the project's own claim unless marked otherwise. Line numbers belong to the commit named.

| Project | Commit read | Licence | Finds ordinary desktop freezes | Follows who waits for whom |
|---|---|---|---|---|
| WTFIsStalling (Tyberious) | `8deca8d` | MIT | yes, when you press a key or when a processor is held | one step, no claim about the cause |
| Stuttometer (xdr0p) | `54389b2` | GPL-3.0 | only for windows that show frames | no |
| who-lagged (santigolucass) | `452c63d` | MIT | no, games only | no |
| DiskTrace (Sgame312) | `21c6b79` | none stated | whole-computer hitches | no |
| WhoLagged (swyongqiang1-stack) | `46359a7` | GPL-3.0 | no, a 10-second overall survey | no |
| LagCam (MHA1611) | `04cddbc` | none | no code: the only file is `.gitattributes` | - |

## WTFIsStalling
**Records.** One kernel session read live (`src/etw/mod.rs:130`), up to 320 buffers of 256 KB (`:147-149`): processes, threads, disk, hard page faults, DPC and ISR (`:199-204`), file names (`:210`), processor samples (`:215`), context switches and wake-ups (`:225`), disk request starts (`:238`). Separate sessions for the graphics kernel (`src/gputrace`) and the storage driver (`src/storport`). A real-time thread on every processor wakes each millisecond and measures how late it is (`src/overhead.rs:20`). The program in front is noted once a second (`src/foreground.rs:1`). Switches are kept for 6 seconds (`src/state.rs:439`), at most 96 MB (`:454-458`).

**Finds the culprit in two ways.**
1. By itself, when a probe thread wakes late: drivers and firmware first, or "CPUs were saturated, biggest consumer: X" when less than 25% was idle (`src/analyze.rs:1575-1594`).
2. When you say "I felt it" (Enter in the command line, `src/bin/cli.rs:177-185`): it looks 3 s back and 0.3 s forward (`src/analyze.rs:262-264`).

**What it can name.** Drivers by file and device; the program that uses up the processor; the program that keeps a slow disk busy (`src/diskwhy.rs:75`); who was stuck behind a slow disk request, and one more step to whoever waited for a lock that thread held (`src/diskstuck.rs:194`, `:236`).

**What it does not name.**
* It says who *woke* a waiting program, one step only, and states that it does not know why (`src/summary/stalls.rs:408-416`, `:456-463`). Such a finding is capped at "medium".
* Waits of the kind UserRequest are left out on purpose, because an idle window looks the same (`src/switches.rs:118-129`). Named locks, events, pipes with an event and many waits for another program are of this kind. The reason is sound: without knowing that the window was frozen, the two cannot be told apart. We know when the window was frozen.
* If you press the key and no processor was held for 3 ms or longer, it says "look inside the app or at the GPU" and returns before the wait analysis (`src/analyze.rs:989-1005`; the analysis is called only at `:742` and `:1037`).

**When it switches itself down.** With 4 or fewer processors, or on battery (`src/overhead.rs:24`, `:200-208`), light mode turns off context switches, graphics and call stacks (`src/engine.rs:372-375`, `:408`). `--no-light` turns them back on (`src/bin/cli.rs`, option `no_light`). GitHub's Windows machines have 4 processors, so **our contest always passes `--no-light`**. `--deep` adds where each waiting thread was blocked; its README measures about twice its own processor use (`README.md:496`).

**Cost.** Each report states its own processor use and lost events (`README.md:275`). We will measure it.

## Stuttometer
**Records.** Real-time sessions (`src/etw_session.cpp:421`, `:678`) into a fixed ring of 262,144 slots (`include/stuttometer/constants.hpp:15`): frames, graphics kernel, desktop compositor, audio, DPC/ISR, disk, page faults. Context switches **only with `--tier full`** (`include/stuttometer/internal/session_helpers.hpp:31`); the default tier is "standard" (`src/cli_parser.cpp:236`). Wake-ups are not recorded in any tier (flags at `src/etw_session.cpp:640-662`), so it cannot see who let whom go.

**Trigger.** A late frame, a compositor or an audio glitch. A window that shows no frames never triggers it. Gaps of 2 s or more count as a pause (`include/stuttometer/constants.hpp:53`, `frame_pacing_tracker.hpp:654`).

**Finds the culprit** by scoring about 17 explanations and ranking them (`src/correlator.cpp`). Programs are named for: slow disk (whoever issued the request, `:326-329`), involuntary loss of the processor for 5 ms or more (whoever ran last before the thread came back, `:330-339`, `:606-641`), page faults, shader work, antivirus. If the thread waited voluntarily (lock, pipe, another program), it blames the graphics pipeline of the program itself (`:340-342`, `:966-972`) or says "insufficient evidence" (`:1579-1583`).

**Cost.** README: 23-24 MB and under 0.1% processor for the command line (`README.md:91`). We will measure it.

**For the contest** it needs a victim that shows frames, so ours does; `--tier full`; and a window longer than its default 250 ms (`src/cli_parser.cpp:120`).

## who-lagged (santigolucass)
Tray program for games. Frame times come from Intel's PresentMon, started for one game process (`crates/wl-collect/src/presentmon.rs:80-88`). It looks at the front window only if it fills the screen or uses the graphics card, and skips a long list of ordinary programs (`crates/who-lagged/src/detect.rs:21-47`). Load is sampled once a second, programs every 5 s (`crates/who-lagged/src/recorder.rs:1-8`). The culprit comes from thresholds on those samples: another program is blamed if it jumps to 15% processor, 50 MB/s disk or 20% graphics (`crates/wl-core/src/analysis/rules.rs:272-286`). No context switches, no waits: a program that sleeps while holding a lock is invisible. No command line for diagnosis. README: 0.03-0.04% processor, 60 MB.

## DiskTrace (Sgame312)
Window program in Python (tkinter), no command line. A thread wakes every 100 ms and calls a gap of 300 ms or more a hitch (`disktrace/stutter.py:11-12`, `:106`): that notices the whole computer stopping, not one frozen window. It then takes one snapshot and decides in fixed order: disk queue long and some program above 5 MB/s, else a program above 70% processor, else memory low, else "probably driver or hardware" (`disktrace/attribution.py:37-140`). Only after a hitch, `disktrace/hang.py:119-153` asks every window for a sign of life and lists those that do not answer within 300 ms (`disktrace/main.py:144`): the *frozen* programs, not who froze them. With administrator rights it also counts DPC/ISR time per driver (`disktrace/forensics.py:10`, `:579`). No context switches, no waits.

## WhoLagged (swyongqiang1-stack)
One C# file. Records context switches and disk requests for 10 seconds (`Program.cs:34`, `:78-81`), then names the program with the most switches if above 5,000 a second (`:174`), otherwise the one with the most added-up disk time above 500 ms (`:178`). It does not notice when a freeze happens, takes no arguments and ends by waiting for a key (`:52`). The README promises drivers (DPC); the list for them is declared (`:58`) and never filled, and DPC events are not switched on. It looks for switches under the name "CSwitch" in the event library's *dynamic* parser (`:100-102`); we doubt that kernel events arrive there, but have not run it.

It is the only one of the four that names a program from a console. Not in the contest: it answers "who was busy in these 10 seconds", not "who caused this freeze".

## Is a text search enough to say none of the four follows waits?
Confirmed by reading: none of the four records wake-ups or asks Windows for wait chains. Only WhoLagged switches on context switches, and it merely counts them.

## Where they are better than us
* **Drivers and firmware** (WTFIsStalling, Stuttometer, partly DiskTrace): driver file and device names, time spent in DPC/ISR, processors that went dark because of firmware (`src/analyze.rs:1351`).
* **Whole-computer freezes** (WTFIsStalling): treats them as one problem and warns that whoever was running is a bystander (`src/summary/freezes.rs:1-10`).
* **Graphics and sound** (Stuttometer, who-lagged): frame pacing, shader compilation, full video memory, audio dropouts, temperature and power limits.
* **Disk health, throttling, event log, network filter drivers, before/after comparison, detailed advice** (WTFIsStalling).
* **Proven on real computers.** They have users and bug reports. We have none yet.

## What we should learn
1. Check that a processor was held by a driver before blaming a program, and say "driver" or "whole computer" rather than naming a bystander.
2. "Who woke it" is not "whose fault it was". WTFIsStalling refuses to claim it; we may only claim it when the chain is complete.
3. State our own cost and the number of lost events in every report.
4. After a hitch, take the evidence from the beginning of the hitch, not from its end (DiskTrace learned this, `disktrace/main.py:77-95`).
5. A background program that jumps to high load is a good second opinion when the chain is unclear, never the first.
