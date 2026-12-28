# People drawn by lot

The other tests ask: do we name a cause we thought of? This one asks: what happens on computers we did not plan, with people who do not behave? The program that plays them is `exam/daily`, the workflow is `daily`. Results are in [RESULTS.md](RESULTS.md).

## One number makes one person
A person is a list of traits. All of them follow from one number, so everybody can be played again.

| | Traits |
| --- | --- |
| Hands | normal, hasty or slow; mouse or keyboard only; when a window hangs: waits, clicks again and again, types on, switches away, starts the program three times, ends it |
| Habits | paperwork, studies, programming, family; one browser or two; one tab to thirty; closes windows or never; maximised or side by side; several things at once; long breaks; films; an office program; opens everything at once in the morning; games over the whole screen with Alt+Tab; video calls while working; from number 3000 on also: works on a remote computer; a long evening with twenty programs open; ends programs in the Task Manager |
| Computer | few or many programs in the background; two or four processors; 13, 4 or 2 GB of free memory; disk nearly full or full; thousands of files on the desktop; names in Chinese, Cyrillic, Arabic, with emoji; dead network drives and links; a switched-off printer; a USB stick that is pulled out while in use; a slow system disk; a second user who did not log off; another recorder running; virus scanner on, off or scanning everything; from number 3000 on also: a screen that changes its size (docked and undocked, or by an old game); battery |
| Our program | there all day, started late, paused and resumed, in Chinese, killed and started again, started twice |
| Trouble | 18 known causes, 0.2 to 30 s, also two at once, also while a program is starting |

Even numbers are drawn by likelihood. Odd numbers are chosen so that they bring pairs of traits nobody before them had. `daily who 2000 2001` says who they are and how many pairs they cover.

They use the real programs: Edge, Chrome, Notepad, Paint, Explorer, the Task Manager, 7-Zip, git, Go and Rust compilers, LibreOffice, Defender. Keys and mouse are sent as Windows gets them from a real keyboard. The internet is a small web server on the same computer. The program under test runs as on every day, with its icon, its notes and its own restraint: it does not look at every freeze when there are many or when looking would hurt. Such freezes are counted apart ("rested"), not as missed. With `-f every_freeze=true` it looks at all of them. That finds wrong names faster, but its results are never added to the others.

## Who says what is true?
* **Planted freezes**: we caused them, so we know who it was. Trouble that hits whatever is in front (a hungry program, no memory, a dead folder) does not hit every freeze of that moment. It is taken off a freeze only when the watcher has proof against it. If he has no proof either way, the freeze is counted apart ("cannot be judged"), and an answer that contradicts what we planted stays a mistake.
* **All others**: a watcher of its own asks the window in front about 40 times a second. While a window is silent, it looks ten times a second whether the frozen thread runs, wants to run or waits, who uses the processors, how much memory is free, and what Windows' own wait chain says. For exactly the time of the silence it also counts how many processor cycles the frozen thread and its program used, and which programs had requests at the disk. The disk requests come from Windows' own events, in a small recording of the watcher's own: our program reads the same kind of events, but none of its code is used here. (Windows' ready-made disk counters per program stay at zero on these computers.) More than half of the time spent computing means "itself"; a wait for a file while one other program moved 60% of the data or sent 60% of the requests means that program. Before every run a small test checks these signs against known work. If all that agrees with our answer, the freeze counts as "agrees". If our answer cannot be true ("memory ran short" with a quarter of it free, "it was busy itself" while it hardly ran), it counts as "refuted". Everything else is "unexplained" and printed with all evidence; where the signs point to somebody else, it is listed as "speaks against".

**Changed on 2026-12-28.** Until then "itself" needed 70% of the silence, seen by samples ten times a second, and nobody looked at the disk. Now 50% is enough, because the time is counted exactly, and the disk requests and the other threads of the same program count as well. This confirms more answers. So that nobody has to trust it, every freeze that is judged otherwise than before is printed in a list of its own ("judged otherwise by the rules of 2026-12-28"), also those that lost their confirmation. Results from before that day were not counted again.

The disk requests also show us ourselves. When a window waited for the disk and our own program moved most of the data at that moment (it was saving its recording of the freeze before), the freeze is printed in a list of its own: "our own program held up the disk".

A freeze counts when the window in front was silent for 0.2 s or more and somebody was there.

## What must always hold
The job fails when one of these is broken, whatever the reason:

* our own program is never named, not in the chain, not even when unsure
* nobody is named who was not running at that moment
* no note without a freeze a person would feel, at most three a day, never over a full screen, never taking the keyboard
* silent while paused
* no crash; it stops when told to; nothing is left behind (recordings, sessions, programs)
* memory, handles and windows at the end as at the beginning, at most 10 MB

It also fails for every wrong and every refuted answer.

## When somebody goes wrong
`daily smaller` plays the person again, twice if needed. Then it leaves out one trait after the other, and all troubles but one, as long as the mistake still comes. What is left is one line of text that can be played for ever. People who once found a mistake are kept in `exam/daily/cases.txt` and played again with `-f people=cases`.

## Running it
    gh workflow run daily.yml -f people="1000-1005;2003" -f minutes=12

Every person gets a computer of his own. Some overload it so much that GitHub loses it; then only that one day is lost. The last job adds everything up, names everybody who did not play to the end, with the reason, and fails if there is one. A crash of the test itself says where it happened. A person is a number, `office:901` (one of the four people written by hand in the first round), or a line such as `seed=1004 react=0 plants=2 minutes=3`.

## Limits
* The computers are GitHub's: Windows Server 2025 without a graphics card, 4 processors, 16 GB. Few processors and little memory are made by taking them away. No real laptop, no real game, no real plug-in from a shop. There is one screen, and no second one can be added without a foreign driver; what can be played is a screen that changes its size. There is no battery; what can be played is the plan that saves most power and Windows' message that the power changed. Whether that slows the processor is up to the host.
* The remote computer is the same computer: the other user signs in there through Remote Desktop. So the picture comes without a slow line in between. Our program is tested outside, not inside of that session.
* The Task Manager is open and looked at, but the program is ended by the test, in the same way. A slip on its buttons would end the machinery that writes the log.
* They cannot sleep. For "lid closed" Windows' messages about sleep are sent, the screen goes dark and the clock jumps an hour. The screen cannot be locked, because nobody could unlock it.
* "Disk full" means 40 MB left. When less than half of that is left, the test tidies up a little: with nothing at all left, GitHub's own machinery stops and the log is lost.
* The USB stick is a disk in a file that is detached without a warning.
* Notes: Windows is quiet in the first hour of a new user, so the clock is put forward before the day begins.
* A tab that hangs inside a browser does not freeze the browser's window. Neither the watcher nor our program sees it.
* The watcher asks only the window in front. A program that is slow to show its first window is not seen by it.
