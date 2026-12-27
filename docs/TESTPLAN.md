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
| 10 | **People nobody planned.** Random users with random habits on random computers, every one of them repeatable; see below | `exam/daily`, workflow `daily` | the same lines as 1, nothing on the list "must always hold" broken, over at least 100 different random people |

What no machine of ours can test, and what therefore stays open until people try it: ordinary home computers with their own drivers, laptops on battery, sleep and wake-up, games in full screen, Chinese software such as WeChat, QQ and input methods.

## Random people (line 10)
Causes that we think up only find mistakes that we can imagine. So a person is drawn by lot, not written down:

* **Hands:** patient or hasty; mouse or keyboard only; clicks again and again when nothing happens, types on into a frozen window, switches away, starts the same program three times, ends it with the Task Manager.
* **Habits:** which programs, how many windows and tabs at once, everything maximised or side by side, several things started at the same moment, long breaks, screen locked in between, films.
* **Computer:** few or many programs in the background, disk nearly full, little free memory, thousands of files on the desktop, names and folders in any script, a slow or missing network drive, another recorder running.
* **Our own program:** started late, paused and resumed, language changed, killed and started again, left running for hours.
* **Trouble:** any known cause, 0.2 to 30 s long, also two at the same time, also while a program is starting.

Rules
1. Everything follows from one number. Whoever goes wrong can be played again, and is then made smaller step by step until only what is needed for the mistake is left. That small case becomes a permanent test.
2. Half of the draws go by likelihood, the other half to combinations that have not come up yet. Pure chance would show the common things a hundred times and the rare ones never.
3. A planted freeze has a known cause and is marked right or wrong. For the others nobody knows the truth, so an independent watcher gives its evidence, and doubtful ones are played again without the suspect.
4. What must always hold, whatever happens: our own program is never named; nobody is named who was not running at that moment; no note without a freeze that a person would feel; at most 3 notes a day; no crash; our use of memory, handles and processor stays flat; nothing is left behind.

What this cannot replace: real home computers and real people.
