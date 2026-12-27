# Test plan: everything that must hold before anybody is offered a download

The rule above all: a wrong name is worse than no name. Pass lines are in [DESIGN.md](DESIGN.md), results in [RESULTS.md](RESULTS.md), good and bad.

| # | What | Where | Passed when |
| --- | --- | --- | --- |
| 1 | **Planted causes, real Windows.** 15 causes, random names and moments, every case also played without its troublemaker | `exam/windows`, workflow `contest` | at least 10 cases per cause, 0 innocents, at least 99% of named causes right |
| 2 | **Secret causes.** Causes the engine's author was not told about | Linux, set by a separate examiner | the same lines |
| 3 | **Real programs, real Windows.** Real virus scanner, search indexer, archiver, file copy, browser, Explorer, updates. The truth is found by taking the suspect away and playing again | workflow `realworld` | the same lines |
| 4 | **Nothing happened.** Hours of normal and heavy use without a freeze | Windows, Linux | no note at all |
| 5 | **Rough treatment.** Killed, started twice, no administrator rights, disk full, other recorders running, events lost, clock changed, hundreds of threads, damaged files | workflow `rough` | no crash, nothing left behind, never a wrong name because of it |
| 6 | **Every kind of Windows we can get.** Server 2022, 2025, Windows 11 on ARM | workflows | the same answers |
| 7 | **Not felt.** Processor, memory, disk, slowdown, wake-ups; quiet, office-like and full load; also after an hour | workflow `probe`, Linux | C1 to C5 |
| 8 | **Against the rivals.** Same cases, their best settings | workflow `contest` | R1, R2 |
| 9 | **What the user reads.** Every kind of verdict, Chinese and English, long and strange names | `crates/face` tests | no empty text, no jargon, no blame when unsure |

What no machine of ours can test, and what therefore stays open until people try it: ordinary home computers with their own drivers, laptops on battery, sleep and wake-up, games in full screen, Chinese software such as WeChat, QQ and input methods.
