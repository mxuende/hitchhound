# Results

Everything measured goes here, passed or failed, with how it was measured. Pass lines: [DESIGN.md](DESIGN.md).

## 2026-12-26: recording into memory works on real Windows
Machine: GitHub's windows-latest, 4 processors. Run: https://github.com/mxuende/hitchhound/actions/runs/51958430212 (`.github/workflows/probe.yml`)

| Question | Result |
| --- | --- |
| Does a private kernel recording into memory start, with nobody reading it? | yes |
| Can it be saved on demand? | yes, in 2 to 3 ms |
| Does our own reader agree with Windows' own (tracerpt)? | yes: 15,533 context switches and 10,051 wake-ups on both sides |
| Lost events | 0 |
| Events per second, idle / while compiling | 2,060 / 4,148 |
| History that 32 MB would hold, idle / while compiling | about 428 s / 199 s, calculated from 20 s recordings |

Not measured yet: running cost, a heavily loaded computer, an ordinary home PC, and whether the culprit is named correctly on Windows.

## 2026-12-26: first full run on real Windows: notices freezes, costs almost nothing, but blames wrongly
Same kind of machine. Run: https://github.com/mxuende/hitchhound/actions/runs/51959197654

**Noticing.** 6 of 6 planted freezes of 600 ms were noticed (3 with mouse movement, 3 without), no false alarm. Verdict 0.3 s to 1.2 s after the end (A5: at most 2 s, passed on this test).

**Naming: failed.** All 6 verdicts were wrong. The window froze itself; the program said "waiting for the network". Cause: a wait that ends by the clock was recorded the same way as a wait that ends by a network answer. Being fixed.

**Cost**
| Pass line | Measured | |
| --- | --- | --- |
| C1 under 0.1% of one core | 0.0006% with nobody at the computer, 0.02% when always watching | passed on a quiet machine; the line asks for a busy one, still to do |
| C2 slowdown under 1%, error bar under 0.5% | 0.34% ± 0.23% (2 standard errors, 20 pairs, 13,900 switches per second) | passed |
| C3 at most 10 MB, recording at most 32 MB | 1.35 MB, 16 MB | passed |
| C4 nothing written, .exe at most 3 MB | 0 bytes, 0.66 MB | passed |
| C5 no wake-ups when nobody is there | 0 in 60 s | passed |

Worst case: a job that does nothing but hand over between threads (5.3 million per second) became 7.1% slower (standard error 4.0). Real programs are far from that.

History at full load (about 44,000 switches per second): 16 MB held 5.3 s.

## 2026-12-27: self-inflicted freezes are now judged correctly; network waits are not yet
Run: https://github.com/mxuende/hitchhound/actions/runs/52028572598 and https://github.com/mxuende/hitchhound/actions/runs/52029485293

* The same 6 freezes as before: 6 of 6 noticed with their full length, 6 of 6 named correctly ("it did it to itself"). One kind of freeze only, so this proves little.
* Known waits, 20 rounds each: clock, disk, own thread and other process are told apart correctly 20 of 20 times. **Failed: an answer from the internet is taken for a clock in 15 of 20 cases**, an answer from the same computer in 2 of 20. Being fixed.
* C2 **not passed** this time: 0.77% slowdown ± 0.82% (2 standard errors); the error bar must be under 0.5%.
* The first try of the 15-cause test on 5 machines did not start: its own self-check hung.

## 2026-12-27: secret exam, round 1 (baseline): failed
Engine feb3f0c, Linux. 636 stalls from 503 separate incidents, 22 causes and traps the engine's author was not told about. Saved recordings, so A5 is not tested here.

| Pass line | Result | |
| --- | --- | --- |
| A1 right when it names a cause, at least 99% | 496 of 518, 95.8% (the true rate could be as low as 93.7%) | **failed** |
| A2 innocents named, 0 | 9 of 636, 1.4% | **failed** |
| A3 "not sure", at most 20% | 108 of 636, 17.0% | passed, narrowly |
| A4 self-freezes blamed on others, 0; said so in at least 95% | 7 of 78; 88.5% | **failed** |

6 of the 9 false accusations were made with full certainty. "Likely" was right in only 20 of 26 cases.

Same stalls, other methods: busiest program right in 28.1% and an innocent named in 71.9%; our old prototype 62.1% and 37.6%.

Correction made during marking: the examiner found an error in the truth rule for one cause (a flooded helper keeps working through its queue after the flood has stopped) and applied one new rule to all recordings; 13 stalls changed. Before it: 491 of 513, 9 innocents, 8 of 79 self-freezes. The verdict is the same either way.

## 2026-12-27: 15 planted causes on real Windows, first full run: failed, but 9 causes are clean
Run: https://github.com/mxuende/hitchhound/actions/runs/52030309284, engine 2d8fdd9, 5 machines, only our program

| Pass line | Result | |
| --- | --- | --- |
| A1 a named cause is right, at least 99% | 90 of 110 | **failed** |
| A2 innocent programs named, 0 | 0 | passed |
| A3 no answer, at most 20% | 11 of 121, 7 of them not noticed at all | passed |
| A4 own fault said so, never somebody else | 20 of 20 | passed |
| A5 verdict within 2 s | middle 0.8 s, longest 2.5 s | **failed** |
| at least 10 usable cases per cause | not for hog, high-burst, child-swarm, memory: our own test did not cause a freeze often enough | **failed** |
| False alarms | 0 | passed |

10 of 10 right: named lock, locked file, hung window, chain of 2, chain of 3, own work, own waiting, slow network. Flooded disk: 9 of 10, one "not sure".
All 20 wrong answers are of two kinds: a file held open by another program (10 of 10: "it did it to itself") and a flooded helper (10 of 10: the helper was named instead of the one flooding it).

## 2026-12-27: first simulated days: no wrong name, but it stays silent when a program starts slowly
Run: https://github.com/mxuende/hitchhound/actions/runs/52033234682. Four people, 42 minutes together, real programs, real Windows. An independent watcher counted 39 freezes a person would feel.

* Planted freezes: 6. Right 5, not sure 1, wrong 0, innocents 0.
* Freezes nobody planted: 33. **32 stayed without an answer, nearly all because the program in front was still starting**: we ignore that on purpose today. For a person it is the most frequent wait of the day, so this rule has to change.
* False alarms in the log: 6; none was shown as a note.
* Verdicts took up to 3.5 s. **A5 not passed.** 47 to 142 MB were written over a day because snapshots go through the disk.

20 minutes of quiet use of real programs (https://github.com/mxuende/hitchhound/actions/runs/52033183422): 1 false alarm in the log, not shown.
On Windows 11 for ARM and in the second rough round many freezes were not noticed ("not the window in front"); it is not clear yet whether the test or the program is at fault.

## 2026-12-27: secret exam, round 2: failed, but wrong names became much rarer
Engine 84fb3c4, Linux. New recordings nobody but the examiner had seen, with 5 new causes: 668 stalls from 516 separate incidents.

| Pass line | Round 1 | Round 2 | |
| --- | --- | --- | --- |
| A1 right when it names a cause, at least 99% | 95.8% | 401 of 407, 98.5% (could be as low as 96.8%) | **failed** |
| A2 innocents named, 0 | 9 of 636 | 4 of 668, all four the same mistake | **failed** |
| A3 "not sure" although it could be known, at most 20% | 17.0% | 231 of 668, 34.6% | **failed** |
| A4 self-freezes blamed on others, 0; said so in at least 95% | 7 of 78; 88.5% | 4 of 82; 91.5% | **failed** |

The new caution has a price: twice as many "not sure". The examiner judges that about 190 of the 231 doubts could be answered from evidence in the recording (checked directly for 48 of them).
Same stalls, other methods: our old prototype 66.0% right and 34.0% innocents; busiest program 40.3% and 59.7%.
The next version, c1beb49, on the same set: 399 of 405, 4 innocents, 233 not sure, the same 6 mistakes.
Not done yet: playing round 2 again without the troublemakers. Two recordings had overflowed and were made again before marking.

## 2026-12-27: 16 planted causes on real Windows, second full run: failed, wrong names went from 20 to 2
Run: https://github.com/mxuende/hitchhound/actions/runs/52063580493, version 8032047, 5 machines, only our program. 160 planted freezes, 10 per cause; 8 did not freeze anything and do not count, 152 remain.

| Pass line | First run | This run | |
| --- | --- | --- | --- |
| A1 a named cause is right, at least 99% | 90 of 110 | 88 of 90, 97.8% (6 of the 88 only say "memory", not which program ate it) | **failed** |
| A2 innocent programs named, 0 | 0 | 2, both times **our own program** | **failed** |
| A3 "not sure" or silent, at most 20% | 11 of 121 | 48 "not sure" (31.6%), 14 not noticed | **failed** |
| A4 own fault said so, never somebody else | 20 of 20 | 30 of 30 | passed |
| A5 verdict within 2 s | longest 2.5 s | under 1 s in the middle for every cause but memory (7.7 s, longest 9.4 s) | **failed** |
| at least 10 usable cases per cause | 4 causes missing | all but "flooded disk" (2 of 10); there and in "many children" (10 of 10 not noticed) the scenes were too weak, most freezes under 0.2 s | **failed** |

* Why our own program was named: since the version before, we send the window in front an empty message a few times a second. A window that was already waiting for somebody wakes up for it, answers and waits on, and the recording then says "woken by us". Since af12c03 our messages are taken out before judging. Not yet proven on real Windows.
* 10 of 10 right: work of its own, waiting of its own, a timer of its own, a named lock, a locked part of a file. Processor hog 8 of 10.
* "Not sure" on purpose: a file held open by another program (10 of 10) and a flooded helper (10 of 10). In the first run both got a wrong name every time.
* Worse than the first run: hung window (3 right, 5 not sure, 2 wrong; was 10 right), chain of 3 (5 right; was 10), chain of 2 and slow network (6 right each; were 10).

## 2026-12-27: rough treatment on three Windows systems: no wrong name
Run: https://github.com/mxuende/hitchhound/actions/runs/52065748664, version 2e52500, Windows Server 2022, 2025 and Windows 11 on ARM; the groups "long" and "misc" only.

* 32 of 33 checks passed: 30 freezes in a row, two at once, freezes longer than the recording, 5000 more threads, 300 more programs, the clock set back and forth, a locked screen, a frozen program that is ended.
* 230 answers right, 35 "not sure", **0 wrong**.
* Failed: one answer took 3.4 s while the clock was being changed (A5 allows 2 s).
* Silent 8 times: 4 behind a locked screen, 2 freezes of 0.25 and 0.3 s on Server 2022, and twice the first freeze of 3 s in the check "longer than the recording". The last one is still to be explained.
* In this version both our program (it asks more often) and the test (it waits longer on ARM) were changed, so we do not know which of the two made ARM pass.

## 2026-12-27: real Windows, 9 causes again: nobody named wrongly, but half of the answers are "not sure"
Run: https://github.com/mxuende/hitchhound/actions/runs/52093141060, version 5b14163, 5 machines, new seeds. 110 planted freezes, 8 too short to count, 102 remain.

| Pass line | Result | |
| --- | --- | --- |
| A1 a named cause is right, at least 99% | 45 of 45 (too few to prove 99%) | open |
| A2 innocent programs named, 0 | 0 | passed in this run |
| A3 "not sure" or silent, at most 20% | 52 "not sure" (51%), 5 not noticed | **failed** |

* Our own program is no longer named. But in 4 of 10 cases with a hung window part of the time is still booked on it, and therefore there is no answer.
* The right program is found but not said for certain whenever it computes while others wait for its answer (22 of 22). When it only waits, the answer is certain (18 of 18).
* A hung window with the mouse moving: every message wakes the waiting window for a moment, and we take that for the end of the wait.
* The 5 not noticed happened when nobody had touched mouse or keyboard for over 14 seconds. We go quiet then on purpose. From now on such freezes are counted in a column of their own, and a new case checks that a freeze is noticed when somebody comes back in the middle of it.

## 2026-12-27: the first people drawn by lot: one wrong answer, and a mistake nobody had planned for
Run: https://github.com/mxuende/hitchhound/actions/runs/52096236594, version d7a43fa. A trial of the test itself with 8 random people, 8 to 10 minutes each. Three more people could not be played because of a mistake in the test: it had already started our program and then got stuck itself, while it made shortcuts to addresses that do not answer (all three with dead drives stopped there, none of the others). Repaired in 433d7a8. Whether our program copes with dead drives is therefore still open.

* 5 days, 117 freezes a person would feel. Of the 28 planted ones 11 were answered rightly, 16 "not sure", **1 wrong**.
* The wrong one: a network folder that did not answer; we said "memory ran short", for certain. Six freezes that nobody had planted got the same answer although there was no sign of a shortage.
* The reason: a program that starts reads its own files from the disk, and so do others at the same moment. We took that for memory being fetched back. No planned test had shown it. From now on it needs a proof that memory really was short.
* By the rules one note would have come up although the watcher had seen no freeze. (No note really came up in that run.)
* Once our own program was in the chain (not named): saving the recording had kept the disk busy for 0.3 s.
* The slowest answer took 20 s.

## 2026-12-27: one hour without a break on three Windows systems: passed
Run: https://github.com/mxuende/hitchhound/actions/runs/52093160493, version 991a953, 6 machines (Windows Server 2022, 2025, Windows 11 on ARM; with and without the icon), 60 minutes each. The other half of that run (watching a film) failed in the test itself and passed later.

* 2329 freezes: 1568 right, 736 "not sure" (31.6%), 25 without an answer, **0 wrong**. Those 25 were no freezes: the window was held up for 0 to 41 ms, the planted cause did not work there.
* Memory, handles, threads, windows and processor use stay within what we allow (private memory 1.8 to 2.5 MB; processor 59 to 234 ms per minute, with a freeze about every 9 s). No file and no recording is left behind.

## 2026-12-27: names, gaps, freezes in a row
Runs: https://github.com/mxuende/hitchhound/actions/runs/52097160352 (names, 94c4291), https://github.com/mxuende/hitchhound/actions/runs/52096895929 (all groups, 0125914), https://github.com/mxuende/hitchhound/actions/runs/52096817874 (in a row, 369bf1c)

* Names: Chinese, emoji, very long and odd names came out letter for letter in 120 of 120 answers on three systems. In the run before it was 16 of 20 per check; long names that are not English were cut.
* Gaps: 15,600 holes cut into 12 real recordings: **0 wrong names**. Nearly all of them become "not sure".
* Ten freezes in a row: the later ones wait up to 8.2 s for their answer (A5 allows 2 s). **Failed.** Clock changes: up to 5.4 s. **Failed.**
* Disk full: after there is room again the first freeze stayed without an answer on one of three systems. **Failed.**

## 2026-12-27: more causes on real Windows, with somebody coming back in the middle
Run: https://github.com/mxuende/hitchhound/actions/runs/52096858572, version 0125914, 100 planted freezes, 1 void.

* **0 wrong.** 64 right, 8 right in kind ("memory" without the program), 19 "not sure", 8 not noticed (nobody was at the computer).
* Somebody comes back in the middle of the freeze: all 40 were noticed, 32 named rightly (hog 10 of 10, own work 10 of 10, hung window 7 of 10, chain of three 5 of 10), 8 "not sure".
* Slow: the answer took up to 9.5 s when memory was short.

## 2026-12-27: six causes again after the engine learned from the last exam
Run: https://github.com/mxuende/hitchhound/actions/runs/52094492856, engine 2c8bf22, 60 planted freezes: 51 right, 8 "not sure", 1 not noticed, **0 wrong**.

## 2026-12-27: secret exam, round 3: failed, by one case and three innocents
Engine 2c8bf22, new recordings (Linux), 10 causes never used before, plus recordings in which doubt is the only right answer. 750 freezes from 589 separate incidents.

| | Goal | Result |
| --- | --- | --- |
| A1 right when it names a cause | at least 99% | **failed**: 390 of 394 = 98.98% (it could be as low as 97.4%) |
| A2 innocent programs blamed | 0 | **failed**: 3 of 750 |
| A3 "not sure" although it could be known | at most 20% | **failed**: 237 = 31.6% |
| A4 own fault: never blamed on others, and said so | 0 blamed, at least 95% said | 0 of 59 blamed: passed; said 53 of 59 = 89.8%: **failed** |

* When it says "certain" it was right 354 of 355 times, when it says "likely" 36 of 39.
* All 12 recordings in which only doubt is right: passed.
* On the same set "blame the busiest program" is right in 35.5%, our first prototype in 57.7%.
* The mistakes: three times it said "the program itself" although a helper was busy with orders that nearly all came from another program; once "slow disk" for a virtual disk whose real disk was flooded.
* The first kind is new: the engine learned something wrong from round 2. On the old round 2 it now makes that mistake 14 times (98.5% before, 96.4% now); the four old mistakes are gone.
* The engine's author saw one of the invented worlds by accident in a list of running programs. It was replaced. Without everything that world contained: 322 of 326, and 3 innocents of 613.

## 2026-12-27: the two known exams again with a newer engine (comparison only)
Engine 77ea8f1. It has learned from both, so this proves nothing about new causes; round 4 will.

* Round 2: named rightly 402 of 403, innocents 0 of 668, not sure 228 (34.1%).
* Round 3: named rightly 419 of 420, innocents 0 of 750, not sure 215 (28.7%), own faults never blamed on others.
* The same worlds without the planted culprit: 561 incidents, no false alarm.

## 2026-12-27: 28 people drawn by lot: failed. A full disk made us silent
Run: https://github.com/mxuende/hitchhound/actions/runs/52128796053, version 5e0bf4b (before the repair of the "memory ran short" mistake). The logs of 11 people were lost at GitHub, so 17 people count: 210 minutes, 534 freezes a person would feel (132 of them while a program was starting), 148 of them planted.

* Planted: 44 right, 99 "not sure", 2 right in kind, 1 not noticed, **1 wrong kind** ("memory ran short" while Paint was busy itself), **1 innocent**: a network folder did not answer, and we named the virus scanner. (Looked at later: the scanner was computing for the frozen program at that moment. It did what it had been asked to do, and that is not its fault. Repaired in facf208.)
* Not planted: nobody knows the truth, but five times "it was busy itself" does not fit what an independent watcher saw, and once "memory ran short" could not be true.
* **On computers whose disk is full we could not save a recording, and so never had an answer**: 179 of the answers contain nothing at all, for one person 77 of 84. A full disk is one of the main reasons why a computer is slow.
* Of 26 notes 9 came at a bad moment. Three notes came without a freeze.

## 2026-12-27: programs that are just starting, dead folders, real shortage of memory
* Before the repair (version 5576f81, https://github.com/mxuende/hitchhound/actions/runs/52131002287): 19 freezes, 2 right, 15 "not sure", **2 wrong** ("memory ran short" at a cold start). The mistake of the first random people can be repeated.
* After it (version a84dcef, https://github.com/mxuende/hitchhound/actions/runs/52132672295): 59 freezes, **0 wrong**, 11 right, 11 right in kind (short memory without a name), but 37 "not sure" (63%). Safe, not yet useful there.

## 2026-12-27: one hour again: our own memory grows. Failed
Run: https://github.com/mxuende/hitchhound/actions/runs/52131943817, version 218a097, six machines, 2417 freezes, 0 wrong.
Private memory grew from about 3 to 4 MB within the hour on three of six machines; the version before stayed below 2.5 MB. Being looked for.

## 2026-12-27: rough treatment, open failures
Runs: https://github.com/mxuende/hitchhound/actions/runs/52130321129, https://github.com/mxuende/hitchhound/actions/runs/52131899664. 0 wrong. Open: ten freezes in a row (answers up to 8.5 s late, limit changed since), clock changes (up to 4.4 s), files left behind when we are killed in the middle of a freeze (4 of 4), the icon does not come back after Explorer was restarted (one of three systems), a disk that fills up (one answer took 79 s). Switching the user in the middle of a freeze: the test itself does not manage it yet.

## 2026-12-27: two contests with a fault in the test itself
* Version 4c1fa89 (https://github.com/mxuende/hitchhound/actions/runs/52129626553), 33 freezes that count: 1 right, 3 right in kind, 14 "not sure", **15 wrong**. Five are the known mistake (a cold start called short memory). In the other ten, a dead network folder, the test program itself broke off the wait, and we said "it waited by itself": the scene was wrong, not the answer. It now waits until Windows gives up.
* Version 5e9c2db on Windows 11 on ARM (https://github.com/mxuende/hitchhound/actions/runs/52165760409): 70 of 83 freezes not noticed, 0 wrong. In 68 of them the log says that the test window was not in front, and such windows are left out on purpose. The test has to be repeated with the window in front; until then nothing is known about these causes on ARM.

## 2026-12-27/28: the causes that were hard, again on real Windows: no wrong answer
* Version abc0e11, four machines (https://github.com/mxuende/hitchhound/actions/runs/52169563695), 122 freezes that count: **0 wrong**, 72 right, 16 right in kind (short memory, without the name of who took it), 34 "not sure" (28%). Programs that were just starting: 24 of 26 right; two days before it was wrong or unsure in nearly all of them. A dead network folder: 16 of 16 "not sure".
* Version 5e9c2db (before the change above), Windows Server 2022 (https://github.com/mxuende/hitchhound/actions/runs/52165639953), 89 freezes that count: 0 wrong, 38 right, 3 right in kind, 44 "not sure", 4 not noticed.

## 2026-12-27/28: one hour without a break: passed again, our memory stays flat
Run: https://github.com/mxuende/hitchhound/actions/runs/52170294041, version da00f96, six machines. 2416 freezes: 1587 right, 829 "not sure" (34%), **0 wrong**, none without an answer. Private memory 2.1 to 2.8 MB from the first minute to the last on all six. (Ten freezes in a row are still late in the same run: up to 5.6 s.)

## 2026-12-27/28: add-ons and files that somebody holds, first time in the whole program
Run: https://github.com/mxuende/hitchhound/actions/runs/52171376789, version e2ecc41, Windows Server 2022 and 2025, 210 freezes: **0 wrong**, 94 right, 45 "inside this program" without naming the add-on, 71 "not sure". Files that somebody else has open are never named yet, all of them are "not sure". A DLL that only passes calls on was never blamed.

## 2026-12-27/28: random people, again
* Version 5e9c2db (https://github.com/mxuende/hitchhound/actions/runs/52165632242), 11 people counted, 98 planted freezes: 27 right, 67 "not sure", 2 right in kind, 1 not noticed, **1 wrong** ("the browser itself", 0.25 s, while another program ate the memory). Looked at later: the independent watcher had recorded nothing for that moment, so nobody can say whether the memory was the reason. It stays counted as wrong.
* Version e7f49f7 (https://github.com/mxuende/hitchhound/actions/runs/52169872161): of 28 people 25 could not be played: the test program itself crashed at the end of each day, not Hitchhound. To be repeated.

## 2026-12-27/28: cost
Runs https://github.com/mxuende/hitchhound/actions/runs/52167007782 and https://github.com/mxuende/hitchhound/actions/runs/52169762207: slowdown 0.40% (give or take 0.23) and 0.65% (0.42); 0.04 to 0.07% of a core while always watching; 1.9 MB plus 24 MB of buffers; nothing written while all is well, except 74 bytes in the first of the two.

## 2026-12-27/28: a full disk no longer makes us silent
Run: https://github.com/mxuende/hitchhound/actions/runs/52170254999, version 741bee0, Windows Server 2022, 2025 and Windows 11 on ARM. With 40, 20 and 0 MB left on the system disk: 36 of 36 freezes answered rightly. If Hitchhound is started for the first time when the disk is already full (20 or 0 MB), all 24 are "not sure", and it says why. Nothing is left on the disk. Once an answer took 63 s while something filled the disk at the same moment.

## 2026-12-28: secret exam, round 4, first third: clearly failed
Engine c948398, new recordings (Linux) with 20 causes never used before. 19 of 58 worlds were chosen by lot beforehand and judged once: 572 freezes from 427 separate incidents. The other two thirds stay closed until the next version is final.

| | Goal | Result, by the rules as written |
| --- | --- | --- |
| A1 right when it names a cause | at least 99% | **failed**: 249 of 304 = 81.9% (77 to 86) |
| A2 innocent programs blamed | 0 | **failed**: 54 of 572 (9.4%) |
| A3 "not sure" although it could be known | at most 20% | **failed**: 161 = 28.1% |
| A4 own fault: never blamed on others, and said so | 0 blamed, at least 95% said | 0 of 48 blamed: passed; said 47 of 60: **failed** |

* 33 of the 54: memory had been short, and we blamed the frozen program, because it was reading its own pages back. That is a mistake we made ourselves with the last repair: we had taught the engine that a program which reads its own files is only starting.
* 16: the system rationed the processor time, and we named a compiler that was running at the same time.
* All other causes together: 255 of 256 right, 1 innocent in 462. (This split was made after seeing the results.)
* The examiner found two errors in their own rules afterwards. Without them: 255 of 304 right, 49 innocents, 50 of 60 own faults said.
* 45 recordings with a hole, a late beginning or without the freeze itself: nobody was named, which is right. The same worlds without the planted culprits: 429 incidents, no false alarm.
* While it was being recorded, other work took more than half of the machine in most worlds: "not sure" was 31% there and 15% elsewhere.

## 2026-12-28: full run over all 28 causes on real Windows: no wrong answer, but the gate is not passed
Run: https://github.com/mxuende/hitchhound/actions/runs/52203589463, version a9b9442, Windows Server 2025, 8 machines, 448 freezes. **0 wrong.** 329 right, 96 "not sure", 13 not noticed (all while nobody was at the computer), 10 void.

| Causes | Right of 16 |
| --- | --- |
| chain-3 (three kinds), disk-flood, file-lock, high-burst, hog, memory, memory-start, mutex, own-timer, own-work (two kinds) | 16 each |
| own-wait, cold-start, cold-start-scan, child-swarm, hog-back | 13 or 14 each, the others void or "not sure" |
| hung-window, hung-window-back, slow-net, slow-net-known, chain-2-known | 12, 10, 10, 8, 8, the others "not sure" |
| chain-2, file-open | 5, 1, the others "not sure" |
| dead-folder, helper-flood | 0, all "not sure" |
| hog-alone (nobody at the computer) | 1, 13 not noticed |

Every name was compared with the truth a second time, by another program. Why this does not open the gate:
* The rule asks for at least 10 separate cases per cause. Here every cause had 8 (8 machines, two freezes on each).
* This version has the mistake with memory that the secret exam found the same night. The run has to be repeated with the repaired one.

## 2026-12-28: one more day of a person drawn by lot: 3 wrong
Run: https://github.com/mxuende/hitchhound/actions/runs/52207252485, version 27324de. The browser of person 2008 froze again and again while another program ate the memory: 23 planted freezes, 8 right, 11 "not sure", 1 not noticed, **3 wrong**. Once a part of Windows was blamed for the disk, twice "the network", and once the user would have seen it in a note. In all three the memory was the reason. Being repaired. (The smaller runs of that night: 25 right, 10 "not sure", 9 void, 0 wrong. In the rough tests one wrong name on ARM, when the recording stopped while a program was being ended; repaired in 033abf4, not yet confirmed.)

## 2026-12-28: cost, ten runs
Agreed beforehand, all counted: a busy computer becomes **0.56% slower on average** (2 x standard error 0.28); one of the ten was over the line (1.4%). Packing with 7-Zip on all processors: no loss that could be measured (-0.9%, 0.8). Only a job that does nothing but hand over between threads loses 6% to 15% ([how](WINDOWS.md#4-what-it-costs)).

## 2026-12-28: a new cause on real Windows: wrong 8 times out of 9
Runs: https://github.com/mxuende/hitchhound/actions/runs/52238901843, https://github.com/mxuende/hitchhound/actions/runs/52238993116, https://github.com/mxuende/hitchhound/actions/runs/52239083006, version ef9a492, Windows Server 2022, 2025 and Windows 11 on ARM, 2 machines each.
The secret exam had found the mistake on Linux, so the contest got a cause for it: another program eats the memory and ends; ten seconds later an old program is used again and has to fetch its memory back. We said "it is the program's own fault, certain" in **8 of 9** freezes. That is wrong: something else had pushed its memory out. All causes of these three trials together: 50 freezes, 22 right, 16 "not sure", 3 not noticed, **9 wrong** (the ninth: a frozen window waited for another program, and we named the Windows Explorer). Repair on its way: a program only counts as "just started" if the recording saw it start.

## 2026-12-28: our own look makes a bad moment worse
Windows with 16 GB filled up, 12 blocks of 20 s each, freezes of 0.2 s and more in a window that needs its memory: 3.0 a minute without us, 4.8 with our usual rhythm (+1.8, standard error 0.9), 5.0 with one look in 20 s (+2.0, standard error 1.2). Few blocks, so not certain, but it points the wrong way. So from the next version on: when memory is nearly gone we look once and then leave the computer alone until there is memory again, and the history says so. To be measured again on four machines.
Measured again on four machines the same day (Windows Server 2022 and 2025, 16 minutes for each way): without us 0 freezes, with our usual rhythm 14, with one look in 20 s 5; 14 of these 19 began within a second of a look, and all but one were on the same machine. So there our look is the cause. How to notice in time that memory is short was found as well: how much Windows writes out per second. The amount of "available memory" says nothing.

## 2026-12-28: the repair for old programs, on real Windows
Ten smaller contest runs with versions c797916 to 1f9fe7d (for example https://github.com/mxuende/hitchhound/actions/runs/52242495585 and https://github.com/mxuende/hitchhound/actions/runs/52246019400), mostly the hard causes, 192 freezes: 60 right, 108 "not sure", 12 not noticed, 8 void, **4 wrong**.
* An old program that fetches its memory back: before 8 of 9 wrong ("its own fault, certain"); now 20 noticed, 19 "not sure", **1 wrong** ("the disk is slow").
* The other three wrong ones are one mistake: a window waits for another program, somebody else sends it messages meanwhile, and we named the sender (twice the test program itself, once a part of Edge). All three as "probably". Not repaired yet.
* Better than in the full run: helper-flood 12 of 12 right (0 of 16 before), file-open 5 of 6 (1 of 16 before). A folder on a dead computer is still never answered (30 of 30 "not sure").

## 2026-12-28: 25 random people, the way a user has the program
Run: https://github.com/mxuende/hitchhound/actions/runs/52244934510, version 60fe4b5. 28 were asked for; 3 did not play to the end or their log was lost. 236 planted freezes: 66 right, 79 "not sure", 3 not noticed, 88 seen but left alone on purpose (too many in a row, or memory short), **0 wrong**. Compressed days have more freezes in a row than real ones.
* 504 more freezes came by themselves. 28 answers to them could not be confirmed by the independent watcher; it had evidence for something else in one of these (it said "the program itself", we said "the disk").
* 35 notes came up: 30 right or in agreement with the watcher, 5 that nobody can confirm.
* The slowest answer took 111 s. In one day our memory grew from 2.2 to 4.2 MB; in one a second copy of the program stayed for 10 s. Being looked into.

## 2026-12-28: stop now, save later
Run: https://github.com/mxuende/hitchhound/actions/runs/52245683875. When memory is short our own look does harm (see above). A way out: switch the recording off, keep it in the memory that we own anyway, and save it when memory is back. On Windows Server 2022, 2025 and Windows 11 on ARM everything was still there after 60 s (149 of 149 marks); the call takes 0.1 to 3 ms. Without switching off nothing was left. In the program since 99df50e.

Measured on six machines with full memory (Windows Server 2025, 16 GB, 24 minutes for each way, freezes from 0.2 s, https://github.com/mxuende/hitchhound/actions/runs/52284333074):

| Way | 20 s blocks with a freeze, of 72 | Freezes on the four calm machines | All freezes |
| --- | --- | --- | --- |
| without us | 7 | 0 | 78 |
| recording only stopped (new) | 7 | 3 | 34 |
| our old rhythm | 15 | 15 | 42 |
| one look in 20 s | 13 | 18 | 65 |

Two machines froze in bursts by themselves, so the blocks say more than the sums. The new way cannot be told from "without us"; the 3 freezes on calm machines may be chance, but that is not proven. The new limits (when memory counts as short, 60 looks an hour) are not in this table.

## 2026-12-28: five hours without a break
Run: https://github.com/mxuende/hitchhound/actions/runs/52203468915 (started from a9b9442), Windows Server 2025 and Windows 11 on ARM, about seven freezes a minute under changing load. 4,005 freezes: 2,912 right, 1,091 "not sure" (27%), **0 wrong**, 2 without any answer. From the first to the last hour our own memory stayed the same (2.5 to 2.6 MB and 2.9 to 2.9 MB), as did handles, threads and processor time. Nothing was left behind. The slowest answer took 5.9 s. The causes are ones we had planned, and few in kind; this test is about lasting, not about new causes.

## 2026-12-28: the gate, first try: not passed
Version 2195e48 on three systems, 33 planted causes, 6 machines with 2 rounds each: Windows Server 2025 (https://github.com/mxuende/hitchhound/actions/runs/52287242351), Windows Server 2022 (https://github.com/mxuende/hitchhound/actions/runs/52287358009), Windows 11 on ARM (https://github.com/mxuende/hitchhound/actions/runs/52287473703). This is the run that decides whether there is a download.

| | Server 2025 | Server 2022 | ARM | all |
| --- | --- | --- | --- | --- |
| freezes that count | 778 | 691 | 768 | 2,237 |
| right | 509 | 451 | 517 | 1,477 |
| right kind, no name | 0 | 0 | 4 | 4 |
| not sure | 203 | 168 | 173 | 544 |
| left alone | 24 | 19 | 21 | 64 |
| not noticed | 42 | 50 | 51 | 143 |
| **wrong** | **0** | **3** | **2** | **5** |
| void (the planted cause made no freeze, or it froze without it too) | 14 | 101 | 24 | 139 |

* **Innocents blamed: 3, allowed are 0.** All on Server 2022: a hung window that got messages from another program all the time; we named the sender of the messages.
* **"Itself" twice, wrongly,** on ARM: an old program got its memory back from the disk after another one had eaten it. The pages have no file name in the recording, and we took the reading for the program's own work.
* When a cause was named it was right in 1,481 of 1,486 (99.7%). Programs that froze by their own doing: 389 of 392 said so, three times "not sure", nobody else blamed.
* **"Not sure" or left alone: 608 of 2,237 (27%), allowed are 20%.** Counted by the stricter rule of the contest, where unnoticed freezes are in it too, it is 32 to 34%. Never answered: a folder on a silent computer (0 of 72), an old program after a shortage of memory (0 of 72), the same with the swap file (0 of 64). Hardly ever: a hung window that others ask questions (2 of 72).
* **Not noticed: 143.** 51 of them came while memory was short, each the last freeze of its round. In every one of them our program had kept the recording to answer later, and the round ended before that: a fault of the test, repaired. 47 had nobody at the computer. 45 are real misses.
* On Server 2022 three causes (a program that takes the processor) hardly froze anything, so they do not have the ten separate cases that we ask for. Neither have the two cold starts: nine and eight on Server 2022, nine and nine on ARM.
* When memory was short most answers came after 22 s or more, the slowest after 57 s; allowed are 2 s. The recording waits until memory is back.

There is still nothing to download. All tables: [contest](CONTEST.md). (Corrected the same day: at first five freezes were counted that the rules make void, because the program also froze without the planted cause.)

## 2026-12-28: secret exam round 4, the other two thirds: not passed
39 worlds on Linux that nobody but the examiner had seen, judged once with 2195e48.

| | rules as written before | after corrections |
| --- | --- | --- |
| named and right | 435 of 444 (98.0%) | 429 of 436 (98.4%) |
| innocents blamed | 7 of 1,190 | 7 of 1,130 |
| other wrong answers | 2 | 0 |
| not sure | 514 (43.2%) | 462 (40.9%) |
| own freeze blamed on others | 0 of 134 | 0 of 134 |
| own freeze, and we said so | 59 of 134 (44%) | the same |

The left column counts. The corrections (freezes that belonged to another incident, one broken world) were found after the answers were known.

* Four of the seven: the frozen program was only allowed a ration of processor time, and we named a program that happened to compute at the same time. Three: memory was short, and we blamed the frozen program itself.
* The first third of this round had 81.9% right and 28% "not sure" with the version before. The new version is far less often wrong and more often "not sure": on that same third 41%.
* 90 recordings with holes: nobody named in any, as it should be.
* All worlds of this round are known now. The next version gets a new round.

## 2026-12-28, evening: a small trial after the repairs: 2 wrong of 614, not passed
Version 2c45711, only the causes that had gone wrong or badly in the gate. Runs: Server 2022 (https://github.com/mxuende/hitchhound/actions/runs/52341717680 with seeds of the gate, https://github.com/mxuende/hitchhound/actions/runs/52341768518 new), Server 2025 (https://github.com/mxuende/hitchhound/actions/runs/52341816201 new), ARM (https://github.com/mxuende/hitchhound/actions/runs/52341863420 and https://github.com/mxuende/hitchhound/actions/runs/52341922986 seeds of the gate, https://github.com/mxuende/hitchhound/actions/runs/52341969844 new).

| | seeds of the gate | new seeds | all |
| --- | --- | --- | --- |
| freezes that count | 205 | 409 | 614 |
| right | 109 | 226 | 335 |
| right kind, no name | 4 | 13 | 17 |
| not sure | 70 | 134 | 204 |
| left alone | 2 | 8 | 10 |
| not noticed | 19 | 27 | 46 |
| **wrong** | **1** | **1** | **2** |

* **Wrong 1**, Server 2022: the sender of messages again, in a case we thought was repaired. This time the wait was taken for a lock.
* **Wrong 2**, ARM: an old program after a shortage was called "itself, certain". Nearly all the time was processor time, with hardly any reading from the disk. Our guess, not proven: Windows 11 had compressed its memory, and getting that back costs the program's own processor time.
* **Better: an old program whose memory had gone to the swap file.** In the gate 0 of 64 were answered; now 24 of 29 on the two servers and 3 of 14 on ARM. The recording now shows which pages came out of the swap file.
* **Better: somebody comes back while a program takes the processor.** 40 of 48 right, none missed. On ARM 10 of 24 had been missed in the gate.
* Unchanged: an old program after a shortage without swap file, and a window that others ask questions, are nearly always "not sure".
* 29 of the 46 that were not noticed had nobody at the computer.

The next version gets a new trial with new seeds. The gate is repeated only after a trial without a wrong answer.

## 2026-12-28, evening: eleven people drawn by lot, again
Version 10dfee9 with the looser limits, run https://github.com/mxuende/hitchhound/actions/runs/52337173230. Ten people finished, one was lost through a fault of the test.

* 304 freezes, **0 wrong names**. Of the 74 planted ones 33 right, 31 "not sure", 10 left alone.
* The same seven people as in the morning: 25.5 planted freezes right instead of 18.
* **Open, and more important than that:** these seven felt 232.5 freezes instead of 189. Nearly all of the difference comes from two people. One day each cannot tell chance from our own doing, so the same days are now played with and without our program.
* In 8 freezes the window waited for the disk while our own program was writing its recording and moved most of the bytes, twice for 2.6 and 4.4 s. That does not prove that we caused them, but it must not happen.
* Once our program used 21 MB of memory; allowed are 10.
