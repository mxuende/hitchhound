# Checklist

**English** | [简体中文](CHECKLIST.zh-CN.md)

Every detail that has to be right. Nothing counts as done without a proof: a test, a number or a link. Results are in [RESULTS.md](RESULTS.md), pass lines in [DESIGN.md](DESIGN.md).

✅ proven　🔧 being worked on　❌ tested and failed　⬜ not started　👤 only the computers of real people can prove it

## 1. The verdict is right (first of all: nobody gets a download before this passes)
| Detail | State |
| --- | --- |
| Right when it names a cause, at least 99% | ❌ the gate on three systems: 1,481 of 1,486 named causes right, but 5 wrong and too few cases for some causes ([2025](https://github.com/mxuende/hitchhound/actions/runs/52287242351), [2022](https://github.com/mxuende/hitchhound/actions/runs/52287358009), [ARM](https://github.com/mxuende/hitchhound/actions/runs/52287473703)); ❌ secret exam 81.9% in the first third of round 4 with 20 new causes (98.98% in round 3, 98.5% in round 2, 95.8% in round 1); ✅ real Windows 329 of 329 in the third full run ([run](https://github.com/mxuende/hitchhound/actions/runs/52203589463); 88 of 90 and 90 of 110 before); ❌ a new cause added afterwards: wrong 8 of 9 ([run](https://github.com/mxuende/hitchhound/actions/runs/52238901843)); ✅ 25 people drawn by lot: 0 wrong of 236 ([run](https://github.com/mxuende/hitchhound/actions/runs/52244934510)); ❌ 4 wrong of 192 in smaller runs with hard causes |
| A program that only starts is not called "memory ran short", a real shortage is | ✅ real Windows, full run of 2026-12-28: starting programs 26 of 26 right, a real shortage beside starting programs 16 of 16 ([run](https://github.com/mxuende/hitchhound/actions/runs/52203589463), Server 2025; before, 10 of 10 starts were called "memory"); the other systems are to come |
| An old program that has to fetch its memory back after another one ate it all and ended is not called "itself" | ❌ 8 of 9 wrong on Server 2025, 2022 and Windows 11 on ARM, "itself, for certain" ([run](https://github.com/mxuende/hitchhound/actions/runs/52238901843), scene memory-old of the contest); a day later 1 of 20 ("slow disk"), 19 not sure; that one is repaired with a drawn recording; in the gate memory-old was never wrong, but also never answered (41 not sure, 31 left alone of 72), and memory-swap was called "itself, likely" in 2 of 64 ([2025](https://github.com/mxuende/hitchhound/actions/runs/52287242351), [2022](https://github.com/mxuende/hitchhound/actions/runs/52287358009), [ARM](https://github.com/mxuende/hitchhound/actions/runs/52287473703)) |
| No innocent program blamed | ❌ the gate: 3 of 2,237, all on Server 2022 ([2025](https://github.com/mxuende/hitchhound/actions/runs/52287242351), [2022](https://github.com/mxuende/hitchhound/actions/runs/52287358009), [ARM](https://github.com/mxuende/hitchhound/actions/runs/52287473703)); ❌ secret exam 54 of 572 in the first third of round 4 (3 in round 3, 4 in round 2, 9 in round 1); ✅ real Windows 0 of 448 in the third full run ([run](https://github.com/mxuende/hitchhound/actions/runs/52203589463)); ✅ 25 people drawn by lot: 0 of 236; ❌ 3 of 192 in smaller runs with hard causes |
| A program that froze itself is not blamed on others | ✅ never in round 3 of the secret exam (0 of 59; 4 of 82 in round 2), real Windows 88 of 88 said rightly (third full run); ❌ in the exam it said so only 53 of 59 times, 95% wanted |
| "Not sure" in at most 20% | ❌ secret exam 28.1% in the first third of round 4 (31.6% in round 3, 34.6% in round 2, 17% in round 1); real Windows 96 of 425 = 22.6% in the third full run |
| Right for random people with random habits, not only for causes we thought of ([how](TESTPLAN.md#random-people-line-10)) | ❌ not yet 100 people. Played as a user has it: 25 of 28 people ([run](https://github.com/mxuende/hitchhound/actions/runs/52244934510)): of 236 planted freezes 66 right, 79 not sure, 3 missed, 88 left alone, 0 wrong. A newer version with 10 of 11 people, 7 of them old ones ([run](https://github.com/mxuende/hitchhound/actions/runs/52337173230)): of 74 planted 33 right, 31 not sure, 10 left alone, 0 wrong. ❌ In 8 of its 304 freezes the window waited for the disk while our own program moved most of the data; one person had 21 MB of our memory (10 allowed) |
| Tells apart: clock, network, disk, another program | ✅ 780 of 780 answers from the network found, none of 4,944 other waits called the network, on six machines ([run](https://github.com/mxuende/hitchhound/actions/runs/52242289117)); also right while the same program loads something ([numbers](ETL.md#who-ended-the-wait)) |
| Gaps in a recording make it less sure, never wrong | ✅ real recordings: 15,600 holes, and cut off at every length ([run](https://github.com/mxuende/hitchhound/actions/runs/52283280162)), 0 wrong; 🔧 made-up worlds: a few seeds are still wrong when nothing says that something is missing ([list](ROUGH.md#open)) |
| Names the plug-in, input method or right-click add-on inside a program | ✅ planted ones on real Windows: 12 of 24 freezes named, 10 not sure, 2 "inside the program", none wrong ([run](https://github.com/mxuende/hitchhound/actions/runs/52207258594)); ❌ add-ons written in .NET, hooks, and an add-on's own thread are not named ([limits](ETL.md#the-closer-look-as-it-is-built-in)); 👤 real add-ons not tried yet |
| Names who keeps a file locked | ✅ opening, and saving with `ReplaceFile`: 8 of 8 on real Windows ([run](https://github.com/mxuende/hitchhound/actions/runs/52207258594)); ❌ saving with plain `MoveFileEx`: not sure, Windows does not say why it refuses; ❌ two programs at once: not sure |
| Names the network drive, printer or disk | 🔧 network drive: a folder on a computer that does not answer shows itself in the stack, 2 of 2 on real Windows ([run](https://github.com/mxuende/hitchhound/actions/runs/52242098248)), the engine uses it; in the contest still not sure: the closer look stopped too early (repaired), and where Linux in Windows is installed the sign is left out ([numbers](ETL.md#the-closer-look-as-it-is-built-in)); ⬜ printer |
| The 3 real complaints where our design would be wrong (driver of a backup drive, storage driver, folder watcher) | ⬜ |

## 2. It notices
| Detail | State |
| --- | --- |
| A window that hangs for 0.2 s or more | ✅ under normal load, from 0.4 s on for certain (0.25 and 0.3 s: 8 of 9 each); full processors: in the six hours of the endurance test every freeze that really happened was noticed, the 25 "silent" ones had lasted 0 to 41 ms; ❌ memory full: not repeated yet |
| A freeze 10 to 30 s after the last touch of mouse or keyboard | ❌ 5 of 18 not noticed ([run](https://github.com/mxuende/hitchhound/actions/runs/52093141060)); the program now rests after 30 s instead of 6, to be repeated |
| Somebody comes back in the middle of a freeze after nobody was there for 40 s | ✅ noticed 40 of 40 times: 32 right, 8 "not sure", 0 wrong ([run](https://github.com/mxuende/hitchhound/actions/runs/52096858572)); ❌ on Windows 11 ARM with full processors 10 of 24 later left no trace; 🔧 repaired, to be repeated |
| Programs that start slowly | 🔧 now judged and logged, no note yet |
| Freezes in a row, two at once, very long ones | ✅ found on three Windows systems ([run](https://github.com/mxuende/hitchhound/actions/runs/52065748664)); ❌ a first freeze of 3 s stayed without an answer twice; three in a row all within 1.2 s (18 of 18 right); ❌ in a row of ten the later answers come up to 8.2 s late ([run](https://github.com/mxuende/hitchhound/actions/runs/52096817874)) |
| Freezes of 0.3 to 0.5 s on Windows 10 and Server 2022 | ❌ can be missed, a limit: Windows reports nothing below about 0.5 s there (26 in the big test of 2026-12-28). The page and [WINDOWS.md](WINDOWS.md) say so |
| A freeze under bursts of a program that Windows prefers (high-burst) | ⬜ one of 0.67 s was missed on Server 2022 (seed 10027), not explained |
| A late mouse, stutter in full-screen games | ⬜ not noticed today |
| Slow boot, slow after waking up | ⬜ 👤 |
| Never reports a freeze that did not happen | ❌ a few in the log, none shown to the user |
| Verdict within 2 s | ❌ 99 of 100 in one run ([run](https://github.com/mxuende/hitchhound/actions/runs/52093141060)). Two reasons for more: freezes in a row had to queue (one took 10.0 s, changed since, to be measured), and a slow disk (up to 3.4 s, [run](https://github.com/mxuende/hitchhound/actions/runs/52095192918); saving and reading back take a quarter of the time since the recording is written in large pieces, late answers to be counted again). With a full memory 6 of 10 were late |

## 3. Nobody feels it
| Detail | State |
| --- | --- |
| Under 0.1% of one core | ✅ 0.0000% at rest, 0.044% and 0.045% with everything always on, in the last two runs; up to 0.090% before, [why](WINDOWS.md#4-what-it-costs) |
| At most 10 MB, plus at most 32 MB of buffers | ✅ 1.9 MB + 24 MB (same run), and 1.3 MB for the guard after the first freeze ([how](ETL.md)) |
| No wake-ups when nobody uses the computer | ✅ 0 in 60 s, 6.5 minutes after the last input (same run); once 2, reason not found, since then the test says it |
| Slows the computer by less than 1% | ✅ on average: 0.56%, 2 x standard error 0.28, over ten runs agreed beforehand, all counted; one of the ten was over the line (1.4%). A job that only hands over between threads loses 6% to 15% ([how](WINDOWS.md#4-what-it-costs)) |
| Writes nothing to the disk | ✅ while all is well; ❌ a look into a freeze writes a temporary file of up to 24 MB and deletes it; Windows offers no way without a file ([why](WINDOWS.md#1-the-recorder)). For about 0.1 s others wait for the disk because of it, 0.5 s before ([numbers](WINDOWS.md#what-a-look-does-to-the-disk)) |
| The same cost after an hour and after a day | ✅ flat after an hour on six machines ([run](https://github.com/mxuende/hitchhound/actions/runs/52170294041)); after five hours on two ([run](https://github.com/mxuende/hitchhound/actions/runs/52203468915)); one version before it grew; ⬜ after a day |
| Battery use on laptops | 👤 |

## 4. Install, use, remove
| Detail | State |
| --- | --- |
| Double-click to install, administrator rights asked once | 🔧 |
| Starts on a fresh Windows, nothing else to install | ✅ it needs only libraries that are part of Windows, checked at every build ([run](https://github.com/mxuende/hitchhound/actions/runs/52166849129)) |
| Nothing left after removing it | ✅ also after it was killed, three systems ([run](https://github.com/mxuende/hitchhound/actions/runs/52240192272)) |
| Updates keep history and settings | ⬜ |
| Pause, resume, start with Windows | ✅ three systems, twelve pauses, three imitated restarts ([run](https://github.com/mxuende/hitchhound/actions/runs/52240192272)); on ARM half of the answers right after a pause are "not sure" |
| Killed hard: nothing left behind, starts again | ✅ three systems ([run](https://github.com/mxuende/hitchhound/actions/runs/52202798443)), also when started again at once: 40 of 40 ([run](https://github.com/mxuende/hitchhound/actions/runs/52205496015), 2022) |
| Disk full, no rights, other recorders running | ✅ three systems ([run](https://github.com/mxuende/hitchhound/actions/runs/52202798443)); after a full disk answers are right again ([run](https://github.com/mxuende/hitchhound/actions/runs/52205496015), 2022) |
| Two users signed in, switching users | ✅ switched away and back twenty times, nothing recorded meanwhile, three systems ([run](https://github.com/mxuende/hitchhound/actions/runs/52240192272)); 🔧 now and then 4 handles more |

## 5. What people see
| Detail | State |
| --- | --- |
| The note leaves the keyboard alone and stays away from full-screen video and presentations | ✅ Windows Server 2025 ([run](https://github.com/mxuende/hitchhound/actions/runs/52065403998)): goes by itself after 15 s, nothing left after 60 notes, stays away from a full-screen window. 👤 real videos and slide shows |
| At most 3 notes a day, each kind can be switched off | 🔧 |
| No note while somebody is typing | 🔧 9 of 26 came right into it ([run](https://github.com/mxuende/hitchhound/actions/runs/52128796053)); now it waits until mouse and keyboard rest for 2 s, to be repeated |
| Every sentence is clear to a non-expert, natural in each language | 🔧 all combinations are checked automatically in all ten languages; 👤 real people have to read them. Eight languages are machine translated and unchecked, the files, the front page and [how to translate](TRANSLATING.md) say so |
| "Not sure" still says what is known | ✅ test `not_sure_still_says_what_is_known` |
| "The trouble came from inside this program" does not accuse the program itself; it may be an add-on | ✅ test `a_program_is_not_accused_of_what_an_add_on_may_have_done`; ❌ cannot name the add-on yet |
| Quiet pages do not boast and say what cannot be noticed | ✅ test `silence_is_told_honestly` |
| Every verdict comes with one thing to do that was proven to help | 🔧 experiments running |
| Program names in any script, with emoji, very long, with special characters | ✅ 120 of 120 letter for letter on three Windows systems ([run](https://github.com/mxuende/hitchhound/actions/runs/52097160352)) |
| Dark, light, high contrast, 200% size, keyboard only, screen readers | 🔧 dark, light, letters at 200% and keyboard only: ✅ Windows Server 2025 (same run), lowest contrast 6.9. High contrast, screen readers and a real high-resolution screen are open |
| No real product is the villain in an example | ✅ examples in the program, pictures on the front page |
| English first, other languages as translations | ✅ front page, this list and the program: one text file per language, ten languages. A missing or broken line appears in English (test `a_broken_file_loses_only_its_broken_lines`) |
| The program speaks the language of Windows, the menu can change it | 🔧 ✅ the finished program under Wine in German, Japanese, Traditional Chinese, and Italian, which has no file and falls back to English; ✅ test `the_language_follows_windows`; ⬜ a Windows that is not English |
| Texts fit in every language | ✅ the note on Windows Server 2025 in ten languages, buttons side by side ([run](https://github.com/mxuende/hitchhound/actions/runs/52170620208)); the page at 1200, 360 and 320 points in Chromium, nothing sticks out, only long program names lose their middle in a narrow window |

## 6. Safety and privacy
| Detail | State |
| --- | --- |
| Nothing is sent anywhere, proven and not only promised | 🔧 pages: ✅ test `nothing_is_fetched`; the whole program: a test exists, result to be recorded |
| Other programs cannot misuse our administrator rights | 🔧 reviewed, five ways closed ([list](WINDOWS.md#5-security-of-the-administrator-part)); on real Windows only the recording folder is tested so far |
| A full disk | ✅ 36 of 36 right with 40, 20 and 0 MB left on three Windows systems ([run](https://github.com/mxuende/hitchhound/actions/runs/52170254999), [how](WINDOWS.md#1-the-recorder)); if it is started for the first time on a full disk, it says "not sure" and why |
| Recordings can only be read by administrators and are deleted after use | 🔧 |
| Damaged or malicious recordings do not crash it | ❌ crashes in the first round, changed since, to be repeated |
| Program names cannot smuggle code into the page | ✅ test `names_from_the_computer_stay_text` |
| False alarms of virus scanners | ⬜ 👤 |

## 7. On which computers
| Detail | State |
| --- | --- |
| Windows Server 2022 and 2025 | 🔧 |
| Windows 11 on ARM | 🔧 all rough groups run there ([run](https://github.com/mxuende/hitchhound/actions/runs/52202798443)); open: ten freezes in a row, changing the clock ([list](ROUGH.md#open)) |
| Windows 10 and ordinary Windows 11 at home | 👤 not available on the free test machines |
| Graphics, sound and network drivers of different makers | 👤 |
| WeChat, QQ, Chinese virus scanners and input methods | 👤 |

## 8. Code and release
| Detail | State |
| --- | --- |
| All tests run before every commit, a failure stops it | ✅ since 2026-12-27 |
| GitHub runs them again after every push | ✅ workflow `build` |
| The old name LagCam is gone everywhere | 🔧 |
| Name, version and description inside the .exe | ✅ x64 and ARM ([run](https://github.com/mxuende/hitchhound/actions/runs/52204901511)) |
| Icon and description in the ARM version too | ⬜ |
| Windows warns about unsigned programs: find a free way to sign | ⬜ |
| Downloads can be verified, anybody can build the same file | ✅ prepared, nothing published: checksums, and the same file byte for byte on Windows Server 2022 and 2025, each built twice; ARM twice ([run](https://github.com/mxuende/hitchhound/actions/runs/52204901511), [how](WINDOWS.md#7-coming-and-going)) |
| FAQ, how to report a problem, how to report a security hole, how to translate | ⬜; ✅ [how to translate](TRANSLATING.md) |
| Contest with both rivals, published whatever the result | 🔧 ready: both build and start on Windows from fixed versions, rules written before ([rules](CONTEST.md)); it starts once the verdicts pass |
