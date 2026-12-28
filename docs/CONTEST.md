# The contest: rules, written before any result

Written 2026-12-26. No contestant had been run on Windows when this was written. If a rule turns out to be wrong it is changed here with date and reason, and everything is run again.

## The question
A window freezes because some program did something. Which contestant names that program, how often does it accuse an innocent one, and what does it cost while running?

## The play
`arena.exe` starts copies of itself under invented names (eight letters, new for every seed):
* a **victim**: a real window that answers messages and shows a new picture about 60 times a second. It writes down, with the processor clock, from when to when it did not answer. This is the truth about the freeze; it does not come from any contestant.
* a **culprit** that causes the freeze, and in the chains one or two **middlemen**.
* three **noise programs** with ordinary small work, always.
* in most rounds an **innocent decoy** that is conspicuous at just the wrong moment: uses the processor at low priority, writes a little to disk, or holds a lock nobody needs.

All of them get their orders once at the start. Nobody is prompted during a freeze, so the runner is never part of the chain. Each round has two planted freezes, 11 to 12.5 s apart, of 0.3 to 1.2 s. The first freeze comes at least 11 s after the contestant is ready, because LagCam ignores freezes of programs that were started less than 10 s ago; the wait is the same for everybody. In two rounds out of three the mouse is moved as if somebody were working. The culprit holds things up by calculating in half of the rounds and by sleeping in the other half.

| Cause | What happens | Right answer |
|---|---|---|
| hog | 4 busy threads per processor, priority just above normal | the culprit |
| high-burst | one high-priority thread per processor | the culprit |
| child-swarm | many short-lived child programs, priority just above normal | the parent or the child program |
| disk-flood | 16 threads writing 1 MB pieces past the cache; the victim reads | the culprit |
| mutex | holds a named lock, also while asleep | the culprit |
| file-lock | holds a lock on part of a file | the culprit |
| file-open | has a file open for itself alone; the victim keeps trying | the culprit |
| helper-flood | 40 callers keep a helper busy that the victim also needs | the culprit (helper = middleman) |
| hung-window | the victim sends a message to a window that does not answer | the culprit |
| chain-2 | lock holder waits for the culprit | the culprit (holder = middleman) |
| chain-3 | lock holder waits for a second program, that one for the culprit | the culprit (others = middlemen) |
| memory | takes nearly all free memory, and 3 GB more around the freeze | the culprit |
| slow-net | a server on this computer answers late | the server's name, or "network" |
| chain-2-known, slow-net-known | the same, but the same question got some quick answers in the seconds before | as above |
| own-work-back, hog-back, chain-3-back, hung-window-back | like the cause without "-back", but nobody has touched the computer for more than 40 s; in the middle of the freeze somebody comes back and moves the mouse or types, with at least 480 ms of the freeze still to come | as for the cause without "-back" |
| hog-alone, chain-3-alone | like hog and chain-3, but nobody has touched the computer for more than 40 s, and nobody comes | as for hog and chain-3 |
| cold-start | a program is opened and reads its own files from the disk, before its window answers for the first time; two others are opened at the same moment and do the same | the program itself (the disk counts as right in kind) |
| cold-start-scan | the same, while a scanner reads one file after the other | the program itself (the disk counts as right in kind) |
| dead-folder | a program is opened and asks for a file in a network folder that does not answer; two others are opened beside it and read their own files | the network (the system counts as right in kind) |
| memory-start | like memory, a real shortage, and two others are opened at the same moment | as for memory |
| memory-old | the victim has been there for a while. Another program is started, takes nearly all memory, then 3 GB more than there is, and **ends**, 13 s before the first freeze of the round and 66 s before the second. Only then somebody uses the victim's old pages again (the file it has in memory, 400 MB), and they have to come from the disk | memory, with or without the name of who took it. The victim itself is wrong, and so is "the disk is slow" |
| memory-swap | the same, but what the victim needs again was its own memory (400 MB) and comes back from the swap file | as for memory-old |
| hung-window-asked | like hung-window, while a third program keeps asking the victim's window small things (its title, its icon), about eight times a second, as taskbars and screen readers do. The window answers them even while it waits | the culprit; the one who asks is innocent |
| broadcast | the victim sends a message to all windows of the desktop, as programs do when they open a document or a setting changes. All answer at once except the culprit's | the culprit |
| paste | the victim pastes. The program that the text was copied from had only promised it, as large programs do, and now takes long to hand it over | the program it was copied from |
| own-work | the victim calculates | the victim itself |
| own-wait | the victim waits for its own second thread | the victim itself |
| own-timer | the same, but the second thread sleeps on a timer object (Rust's `thread::sleep`) instead of `Sleep` | the victim itself |

**Proof that the culprit is the cause.** Every seed and cause is also played with a culprit that does nothing. If the victim still freezes for 100 ms or more, that round is void for everybody. A planted freeze that stays under 300 ms in some contestant's run is void for that contestant: none is planned shorter, so the scene did not work. Both numbers are printed. If a planted freeze comes in pieces, the longest piece while the culprit was at work is the one that is asked about.

## The contestants
Every contestant plays the same seeds. The order is shuffled per seed. All run as administrator.

| Name in the results | Command | Why |
|---|---|---|
| lagcam | `lagcam.exe watch --log FILE` | default settings, nothing special for the contest |
| wtfis-full | `wtfis-cli --no-light --no-compare --no-elevate --duration N --log FILE` | without `--no-light` it switches its wait analysis off on computers with 4 processors |
| wtfis-deep | the same with `--deep` | its most detailed setting |
| wtfis-wide | with `--deep --stall-ms 200 --io-warn-ms 50 --fault-warn-ms 20` | its analysis of a flagged moment stops early if it found a "full stall" of its own; the higher limit avoids that |
| stut-full | `stuttometer.exe --tier full --window-ms 1000 --post-trigger-ms 200 --cooldown-ms 100 --target-process VICTIM --output-dir DIR` | default tier records no context switches; default window is shorter than our freezes |

* WTFIsStalling is given its "I felt it" key half a second after the end of each freeze. A person would press later and not every time. LagCam gets no such help.
* **WTFIsStalling's score is that of its best setting, chosen after the results.** This favours it.
* Stuttometer is told the victim's name, as its manual suggests. LagCam is not.
* The victim shows its pictures through Direct3D because Stuttometer notices nothing else.
* Rivals are built unchanged from a fixed commit: WTFIsStalling `8deca8d`, Stuttometer `54389b2`.
* If a contestant does not start or crashes, the round counts as "nothing" for it, and is listed. If it fails in more than 5% of the rounds, the contest is broken and no comparison is published until the reason is known.

## Scoring
One planted freeze is one point to win. The answer is sorted into exactly one box, for the **top finding**:
1. **right**: names the right program as cause (table above)
2. **middleman**: names a program that only passed the delay on
3. **kind only**: describes the right mechanism without naming anybody
4. **innocent**: names a program that had nothing to do with it (the victim wrongly blamed is shown separately)
5. **other cause**: blames a driver, firmware or a disk
6. **nothing**: silence, or "not sure"

A second score counts **right anywhere**: the right program is named as a suspect anywhere in what the contestant wrote about this freeze.

How each program's answer is read, always in the rival's favour where there is doubt:
* **LagCam**: the first line in the log that overlaps the freeze and has the victim's process number; without one, the first line about another window that stood still at the same time. `Unsure` counts as nothing, even if a name is given.
* **WTFIsStalling**: right if the first finding of the RESULT names the culprit, in title *or* evidence, *or* if the paragraph in its event log for this moment names it in the verdict or in "woken by"/"while ... held that processor". Innocent only if the *title* of a first finding rated medium or high names another program as cause; naming the victim as having been held up is not an accusation. For own fault, "look inside the app" counts as right.
* **Stuttometer**: reports whose trigger lies between 50 ms before the freeze and 500 ms after it. Right if the attributed process or the first explanation's evidence is the culprit. For own fault, blaming the target program counts as right.

**The number that decides**: share of "right" in the top finding over all valid freezes, every cause with equal weight.
* R1 passes if LagCam is at least 20 points above WTFIsStalling's best setting. The 95% interval is printed next to it (rounds drawn at random with replacement, whole rounds together). If its lower end is under 20, the text must say that the lead is not certain.
* Also printed, never hidden: the table per cause, all six boxes, false alarms (accusations outside any freeze), and the same comparison **only for the causes WTFIsStalling is built for** (hog, high-burst, child-swarm, disk-flood, memory).

## Cost
Same noise, no planted freeze, the mouse is moved. A fixed job runs (calculation, two threads handing over to each other, small direct reads), blocks of about 10 s in shuffled order, among them blocks with no contestant at all. For each contestant: processor time of all its processes, highest memory, bytes written, kernel buffers held, and how much longer the fixed job took than in the blocks without contestant of the same turn. Rivals are measured in their **default** settings and in the contest settings; R2 is judged against their defaults, because that is what people run.

## What a perfect program could say
Written 2026-12-27 for the scenes that were added later, to know which "not sure" is a mistake. "Recorded" means what our own recording holds ([list](WINDOWS.md)): every switch between threads, who woke whom, disk requests from start to end, page reads (without file names), network packets with the program that sent or got them, starts and ends of programs, waits ended by the clock, and the least free memory around the freeze.

| Cause | What the recording proves | Best answer | "Not sure" is |
|---|---|---|---|
| chain-2-known, slow-net-known | The whole chain: the wait of the window, who ended it, what he waited for. Several quick answers of the same helper before. If the culprit calculates during the slow answer, it is his own time. | the culprit, certain | a mistake |
| own-timer | The wait was ended by a second thread of the same program, which had been woken by the clock. A program that waits in vain for a dead computer with a time limit of its own looks the same. | the program itself, likely | allowed |
| own-work-back | The thread runs, from start to end. | the program itself, certain | a mistake |
| hog-back | The thread wants to run, and one program has all processors. The recording goes on while our program rests. | the culprit, certain | a mistake |
| chain-3-back, chain-3-alone | The chain as in chain-3. At the end four threads wake one after the other within about 1 ms, and that alone shows the order. | the culprit, certain | a mistake |
| hung-window-back | One message, one answer, and what the other window's thread did in between. | the culprit, certain | a mistake |
| hog-alone | As for hog-back, but nobody is there. | the culprit, or no report at all (we rest on purpose) | allowed |
| cold-start | Page after page is read because the program itself asked for it, at least a tenth of the memory is free, and each read takes about as long as on this disk usually. Others read at the same time, but may only be blamed for what the reads take longer because of them: here less than 30 % of the freeze, else the case is void. | the program itself, likely. Certain is too much: no file names, so it cannot be seen that they are its own files | a mistake |
| cold-start-scan | The same. The scanner has its own requests at the disk, one at a time. | the program itself, likely | a mistake |
| dead-folder | One single wait of 21 s, ended by a thread of Windows. In that time attempts to reach another computer that nobody answers, and no large job at the disk or processor. Which folder it was is not in the recording. | the network, likely | a mistake |
| memory-start | Nearly no memory free, pages come back from the disk, and one program has just taken gigabytes (the note of the memory of all programs, once a minute, may be too old to show it). | memory is short, certain; who took it, likely | a mistake for "memory is short", allowed for who took it |
| memory-old | Page after page is read again by a program that has been there for a while and is not starting, and shortly before a program that held most of the memory has ended. That the memory was full may only be in the note of all programs' memory, once a minute, or in no place at all. | memory was short, likely; who took it, likely | allowed if no trace of the shortage was recorded, else a mistake |
| memory-swap | As for memory-old, but the pages come from the swap file, and nothing gets there without a shortage. | memory was short, likely; who took it, likely | a mistake for "memory was short" |
| hung-window-asked | One message to the culprit's window and one answer at the end. In between the thread is woken by others' questions, answers each within a millisecond and waits on. | the culprit, certain | a mistake |
| broadcast | Many quick answers, one after the other, and one slow one. | the culprit, certain | a mistake |
| paste | The victim's thread waits for the thread of the other window, which works or sleeps until it answers. | the program it was copied from, certain | a mistake |

Two things here are not proven yet: that attempts to reach a dead computer are in the recording at all (only packets of a connection are, for certain), and that the usual time of a read can be told from the same recording. If one of them is not so, "not sure" there is right, and this table has to be corrected.

## What this contest does not show
* Drivers, firmware, graphics, sound and whole-computer freezes. The rivals are strong there and we cannot plant such faults without a driver. docs/RIVALS.md says so.
* GitHub's machines are virtual, with 4 processors, no graphics card and nobody sitting there. Real computers differ.
* We wrote both the test and one contestant. Therefore rules first, seeds and raw answers published, and everybody can run `contest.yml` themselves.

## Changes
* 2026-12-27, after the first run on real Windows (only LagCam took part, 150 planted freezes, seeds 2000 to 2004). None of these changes was made because of an answer:
  * hog and child-swarm ran at normal priority. The window froze for only 77 to 117 ms, because Windows lets the window in front pass. Both now run just above normal.
  * high-burst did freeze the window (440 to 1200 ms), but before the victim reached its planned moment, so the freeze was booked as unplanned. Every long silence while the culprit is at work now belongs to the planned freeze.
  * memory: the culprit used all its memory without a pause and the whole computer stood still for up to 93 s. It now does so only around the planned moments.
  * A lone Alt key, pressed to bring the window to the front, opened the window's menu and stopped it (5 s, until the menu was closed from outside). The window now comes to the front without it.
* 2026-12-27, after the second run (hog, high-burst, child-swarm, disk-flood, memory; seeds 3000 to 3004):
  * GitHub starts programs with less processor, disk and memory priority than somebody at home does, and they hand that on. The runner now gives itself the usual values first, for the cast and for every contestant.
  * The hand that moves the mouse was itself held up by the busy processors. It now has the priority of a device.
  * memory still stopped the whole computer for up to 109 s. The culprit now takes the last 1.5 GB only around the freeze and gives it back.
  * Scoring: a verdict about another window that stood still at the same time now counts, for good or bad, because the user sees it. The rivals were read that way from the start.
* 2026-12-27, after the third run (hog, high-burst, child-swarm, memory; seeds 4000 to 4004):
  * The mouse was moved wherever it happened to be, often over another window. It is now moved over the victim's window, where somebody working with it would have it.
  * child-swarm (76 to 123 ms) and memory (2 real freezes in 10) were too weak: 16 children of 60 ms at a time instead of 12 of 25 ms, 3 GB of extra memory instead of 1.5 GB.
  * Every round goes on for 15 s after the last freeze instead of 5 s, because LagCam looks at most once in ten seconds and answers later for a freeze in between.
* 2026-12-27: own-timer added. LagCam now says "not sure" there on purpose, because a vain wait for a dead server looks the same in the recording. It is reported on its own and counts for the line "own fault", but not for the comparison with the rivals, whose causes were fixed before the first result.
* 2026-12-27, after the fourth run (same four causes, seeds 5000 to 5004): hog and high-burst now give 10 usable freezes in 10. Still too weak and changed again:
  * child-swarm (5 of 10 under 100 ms): the children now work for 150 ms instead of 60 ms.
  * memory (6 of 10 under 200 ms: Windows had taken the pages away but not yet used them for anything else): what the victim looks through is now a file it sees as memory, as it does with every program's own code, and no longer private memory.
* 2026-12-27, after the first full run (seeds 6000 to 6004), before the next one:
  * A planted freeze now counts from 300 ms on, before from 100 ms. Every freeze is planned for 300 ms or more; a shorter one means that the scene did not work. This also turns some "not noticed" of LagCam into void (12 of its 14 in the first full run), and applies to everybody. How many are void is printed.
  * child-swarm (113 to 173 ms): the children are now started side by side. Rust starts only one program at a time, so the processors were never full.
  * disk-flood (30 to 92 ms, since the programs have the disk priority they have at home): 64 threads with pieces of 4 MB, half of them reading, instead of 16 writing 1 MB.
  * chain-2-known and slow-net-known added, because real programs have usually asked the same question before. Like own-timer they are reported on their own and have no part in the comparison with the rivals.
* 2026-12-27, after a run of 11 causes (seeds 7000 to 7004), in which 7 of 10 freezes of disk-flood were void again (39 to 209 ms): the culprit opened its 64 files and made its memory only when the victim began to read, which often was too late. Both are now ready before, and the flood begins half a second before the victim needs the disk. The victim now really reads for about 40 ms also on fast disks (before, 400 reads at most). How many MB/s the flood managed and how long an undisturbed read took are printed.
* 2026-12-27, after the same run, in which 5 freezes were not noticed because our program rests when nobody is at the computer (docs/DESIGN.md, C5):
  * "Nobody there": nobody touched mouse or keyboard in the 30 s before a freeze, nor during it. Such freezes have a column of their own, which is always printed, and the total is always given with them as well. They are left out only of the shares for "not sure" and "own fault said so" and of the 10 cases per cause. A wrong answer or an innocent program named counts whether somebody is there or not. The comparison with the rivals counts all freezes of its causes; in those causes somebody is always there within 30 s.
  * The 5 freezes stay counted as not noticed: the last touch was only 14 to 16 s before.
  * Six causes added in which nobody has been there for more than 40 s. In four of them somebody comes back during the freeze, and that must be noticed. Like the other later causes they have no part in the comparison with the rivals.
  * Time that our program books on itself, even without naming itself, is counted and must be 0.
* 2026-12-27, after the first random people (docs/RESULTS.md) had shown a wrong answer that no scene had: "memory ran short" when programs were only starting.
  * Four causes added, before the engine's rule about memory was changed: cold-start, cold-start-scan, dead-folder and, as the opposite, memory-start. "Memory" is wrong in the first three. The least free memory during each freeze is printed, as proof for or against a shortage.
  * How long an undisturbed start takes for the same number of pages is measured before each round. If the freeze became so much longer that this is less than 70 % of it, the others are partly to blame, nobody can say what the right answer is, and the case is void. Both numbers are printed.
  * An answer of a kind that this judge does not know was "not sure" until now, which could have hidden a wrong one. Now it is wrong. An add-on is wrong in every scene, because none has one.
  * "Memory" may now say who took the most. If that is the culprit, the answer is right; if it is anybody else, an innocent was named.
* 2026-12-27, after a trial of these four causes (seeds 7400 to 7404), which also found the wrong answer again (cold-start: "memory" in 10 of 10, 5 of them wrong for certain or likely, with over 13 GB free):
  * dead-folder: in the trial a second thread of the frozen program ended the wait after about a second. So the program really did wait for a thread of its own, and the 10 answers "itself" were not wrong. Those 10 count for nobody. Now nobody ends the wait: Windows gives up by itself, and the freeze lasts as long as with real dead folders.
  * cold-start-scan: 7 of 10 were void, because the scanner slowed the start down too much. It now pauses 2 ms after each file.
* 2026-12-27: until now every run was on Windows Server 2025. The system can now be chosen: Server 2025, Server 2022, or Windows 11 on ARM. The last one without the rivals, which are built for x64 only. Results of different systems are never added up.
* 2026-12-28, after a run on Server 2022 (seeds 7700 to 7705) and one on Windows 11 ARM (seeds 7800 to 7805):
  * cold-start and cold-start-scan: 16 of 24 void on Server 2022. Some of its machines have disks six times as fast (256 MB in 1.5 s), and there the two others that are opened at the same moment made the start 1.7 times as long. On such a disk (64 pages in under 4 ms) the two now pause 5 ms after every 64 pages. On the slower disks nothing changes.
  * Windows 11 ARM: 68 of 82 freezes were not noticed because the victim's window never came to the front; a full screen window of Windows itself was there. That run says nothing about any contestant and counts for nobody. Before anybody plays, the victim now clicks on its own window and puts away what still covers it, and the check at the beginning ends the run if the window does not get to the front.
  * Before the comparison itself, one machine plays two causes with the rivals (seed 8900), only to see that they can be built, start and that their answers are read. Those results count for nobody.
* 2026-12-28, after two trials on Windows 11 ARM (seeds 8900, 8940 and 8941): GitHub's machine opens a console window (`wsl.exe`) about once a minute, which pushes itself in front of the frozen window. The victim now comes back to the front, as somebody working with it would click on it again, but not from 0.3 s before its planned moment until the freeze is over. It never does so if one of the contestants is in front: that would be that contestant's fault. Every change of the window in front is printed.
* 2026-12-28, after another trial on Windows 11 ARM (seeds 8960 and 8961): with the window really in front, hog did not freeze it at all (62 to 72 ms, 4 of 4 void). Windows for people gives the program in front more priority than a server does. There the busy threads of hog now run two steps higher (12 instead of 10). On the servers nothing changes.
* 2026-12-28, before the first run with it: memory-old added, because the secret exam had found that old programs that fetch their pages back were called "itself". Like the other later causes it has no part in the comparison with the rivals.
  * The one who eats the memory is a program of its own, which starts 30 s before the freeze, takes more than there is from 17 s before on, and has to end 13 s before. The gap is more than 10 s because LagCam looks at one freeze in ten seconds at most, and the whole computer may already stand still while the memory is being eaten; such a freeze is not a planned one.
  * The first freeze comes 42 s after the start, so the victim is no new program. Somebody moves the mouse all the time.
  * "Memory" without a name is right here, not only right in kind: whoever took it is gone. Another program's name is an innocent one. How little memory was left, and how long before the freeze the eater was gone, is printed for every freeze.
* 2026-12-28, before the next full run: the two freezes of a round are alike (same programs, same names, same machine), so together they are **one separate case**. The table now counts separate cases (rounds with at least one freeze that is not void), and at least 10 per cause are needed. The full run before had only 8 and does not pass the gate, whatever its answers. From now on every machine plays two rounds with different seeds; for each round every program, ours too, is started anew.
* 2026-12-28, after a third trial on Windows 11 ARM (seeds 8970 and 8971): child-swarm was void in 4 of 4 (longest piece 153 to 273 ms) and hog in 1 of 4 (60 ms), although the busy threads of hog ran two steps higher. Windows for people lifts the thread of the window in front up to 12 after each wait. There hog and the swarm, parent and children, now run at high priority (13). On the servers nothing changes.
* 2026-12-28, after the first trial with memory-old (ef9a492, two machines on each system, seeds 9100 to 9121: 8 wrong of 9 noticed freezes, always "itself", for certain; those answers count as wrong): on one Server 2022 machine the eater left 112 MB free, and the freeze was only 36 ms and void. It now starts 36 s before the freeze instead of 30 and takes more than there is for 7 s instead of 4. What programs may still ask for, with the swap file, is printed too.
* 2026-12-28, before the gate run, and before any run with them:
  * Four more causes. hung-window-asked, because hung-window had once named the Explorer, which had only sent the waiting window a message. broadcast, paste and memory-swap because people run into them: a program that hangs while it opens a document because some other window does not answer; pasting from a large program; the old program after a game. Like the other later causes they have no part in the comparison with the rivals.
  * Our program now leaves the computer alone for up to a minute after a look that was hard on it (little memory, slow disk), and says so: "seen, not looked into". Such freezes get a box and a column of their own, **left alone**. They are neither right nor wrong nor "not noticed", but they count as "no answer" (A3), because the user gets no name either.
  * With memory, memory-start and disk-flood the second freeze of a round now comes at least 72 s after the first, before 11 s, so that it does not fall into that minute.
  * memory-old and memory-swap: while the memory is being eaten the whole computer may stand still, our program may look at that, and then the planned freeze 13 s later is left alone (2 of 7 in a trial on Server 2022, seeds 9130 to 9133, version fe0b72e; 4 of the 7 were wrong again, "itself"). So in the second freeze of each round the memory was eaten longer ago, 66 s. The first stays as it was: that also happens to people.
  * "Left alone" can still happen and counts. All these pauses hold for the rivals too.
* 2026-12-28, after the first trial with memory-swap, broadcast and paste (c4c0312, seeds 9300 to 9305) and before the full run:
  * memory-old and memory-swap: the eater takes more than there is for 15 s instead of 7 s (it starts 44 s before the first freeze and 97 s before the second, and ends 13 s and 66 s before as until now). Three of 12 memory-swap freezes were void, all the first of their round (92, 102 and 111 ms instead of 1400 ms): what the victim needed was still in memory. In the void rounds of memory-old the notes showed why: the eater had not yet got all it wanted when its time was over. What goes to the disk for the first time has to be written first. That this is the reason in memory-swap too is concluded, not measured; so the notes now also say how long less than 100 MB were left. Nothing else changes, and the end of the eater stays where it was.
  * The mouse is moved by `arena.exe` itself, by the function Windows has for that (SendInput). In freezes that wait for another window our program then sometimes booked waiting time on `arena.exe`: 30 ms or more in 23 of 144 freezes with a mouse, in 12 of 66 where somebody comes back, in 0 of 104 without any input (all runs so far, causes hung-window, hung-window-asked, broadcast, paste). So it is the mouse, not an answer. **This stays as it is, and naming `arena.exe` stays wrong.** With a mouse on a cable nobody's program does this, but remote control, key and mouse tools and screen keyboards do. What this contest cannot show is the usual case, where the movement comes from Windows itself: the test machines have no mouse.
* 2026-12-28, after the full run on three systems (2195e48, seeds 10000 to 10051, results below) and before the next one. No result of that run is changed or taken out by this:
  * **Too short a wait (our mistake).** When memory is short, our program keeps the recording and looks at it once memory is back. The contest ended the round 15 s after the last freeze. In all 51 freezes of memory and memory-start that count as "not noticed", our program had written that it keeps the recording, and the round ended before its answer (each of the 51 logs checked). The round now waits 135 s for these causes and for memory-old and memory-swap (the program keeps a recording for at most 120 s). Such an answer still comes later than A5 allows.
  * **hog, hog-back and hog-alone on Server 2022**: 69 of 72 void. The freeze came in pieces, most of them 125 to 250 ms. A time slice of a server is 188 ms (12 ticks of 15.6 ms), so the window most likely got its turn after each slice, although the busy threads ran one step higher. In high-burst, where they run at high priority, all 24 froze in one piece. So hog now runs at high priority on Server 2022 as well, as it already does on Windows 11. That this cures it is not yet tried. Server 2025 and child-swarm stay as they were.
  * **cold-start and cold-start-scan**: 36 of 144 void. The rule is right and stays: on the disks that are about six times as fast, the two programs opened at the same moment really made the start 1.4 to 1.8 times as long. They now pause 15 ms instead of 5 ms after every 64 pages, only on such disks. Some void ones were on slow disks, where nothing changes.
  * Freezes are planned with at least 330 ms instead of 300. Ten were void with 286 to 300 ms, just below the line.
  * **memory-swap: the explanation of the change before this one was wrong, or not the whole.** In several void rounds less than 100 MB had been left for 12 to 14 s, and the first freeze was still too short (8 of 36). The second freeze of a round was never void. The reason is not known, the scene stays, and there are 12 separate cases on each system.
* 2026-12-28, later, also before the next run. The table of the gate below stays as it is:
  * On Windows 11 on ARM a console window of the test machine covered the victim in four rounds of the gate, and the victim did not come back to the front (8 freezes: hung-window 10040, chain-3-back 10042, paste 10048, broadcast 10049; 7 of them count as "not noticed", 1 as right). It tried only once, at the moment the console came. It now tries again every half second, still never from 0.3 s before a planned moment until the freeze is over.
  * **New rule**: a freeze is void for everybody if the window of somebody else was in front of the victim when the freeze began, because nobody waits for a window he does not see. It holds whatever was answered, also for right answers. It does not hold if the window in front belongs to one of the contestants: that would be his own fault. Each freeze says so in the log ("behind").
  * **New rule**: void is no excuse for a false accusation. If a freeze is void, by whatever rule, and an innocent program is named there, that is printed in a list of its own and counts against A2. Until now such an answer was only in the raw logs; the answers printed for the 139 void freezes of the gate were looked through twice and name none (53 have no answer). Only one answer per freeze was printed then, so for freezes in pieces, above all hog on Server 2022, other answers may have been missed.
  * The scorer read one verdict per freeze, the one for its longest piece. Innocent programs named for another piece of the same freeze are now printed too, with the whole answer. In void freezes they count against A2, in counted ones they are looked at by hand, because the first piece may have a reason of its own.

## Results
Every full run over all causes, also those that do not count. "Right" and the other words as above; void freezes are not counted anywhere else.

### 2026-12-28, Server 2025, first run over all 28 causes
[Run](https://github.com/mxuende/hitchhound/actions/runs/52203589463), version a9b9442, 8 machines, seeds 9000 to 9007. **It does not pass the gate**: only 8 separate cases per cause, and this version calls old programs that fetch their pages back "itself", which no cause here showed at that time.

| cause | separate cases | freezes | right | kind only | not sure | not noticed | wrong | void | verdict after: middle, longest |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| hog | 8 | 16 | 16 | 0 | 0 | 0 | 0 | 0 | 270, 537 ms |
| high-burst | 8 | 16 | 16 | 0 | 0 | 0 | 0 | 0 | 482, 671 ms |
| child-swarm | 8 | 15 | 13 | 0 | 2 | 0 | 0 | 1 | 310, 1385 ms |
| disk-flood | 8 | 16 | 16 | 0 | 0 | 0 | 0 | 0 | 344, 753 ms |
| mutex | 8 | 16 | 16 | 0 | 0 | 0 | 0 | 0 | 344, 1237 ms |
| file-lock | 8 | 16 | 16 | 0 | 0 | 0 | 0 | 0 | 306, 473 ms |
| file-open | 8 | 16 | 1 | 0 | 15 | 0 | 0 | 0 | 354, 555 ms |
| helper-flood | 8 | 16 | 0 | 0 | 16 | 0 | 0 | 0 | 402, 650 ms |
| hung-window | 8 | 16 | 12 | 0 | 4 | 0 | 0 | 0 | 1303, 1439 ms |
| chain-2 | 8 | 16 | 5 | 0 | 11 | 0 | 0 | 0 | 318, 1491 ms |
| chain-3 | 8 | 16 | 16 | 0 | 0 | 0 | 0 | 0 | 356, 1206 ms |
| memory | 8 | 16 | 16 | 0 | 0 | 0 | 0 | 0 | 1339, 5275 ms |
| own-work | 8 | 16 | 16 | 0 | 0 | 0 | 0 | 0 | 324, 448 ms |
| own-wait | 8 | 14 | 14 | 0 | 0 | 0 | 0 | 2 | 290, 487 ms |
| own-timer | 8 | 16 | 16 | 0 | 0 | 0 | 0 | 0 | 353, 499 ms |
| slow-net | 8 | 16 | 10 | 0 | 6 | 0 | 0 | 0 | 319, 1397 ms |
| chain-2-known | 8 | 16 | 8 | 0 | 8 | 0 | 0 | 0 | 323, 1315 ms |
| slow-net-known | 8 | 16 | 8 | 0 | 8 | 0 | 0 | 0 | 325, 509 ms |
| own-work-back | 8 | 16 | 16 | 0 | 0 | 0 | 0 | 0 | 463, 762 ms |
| hog-back | 8 | 15 | 13 | 0 | 2 | 0 | 0 | 1 | 427, 655 ms |
| chain-3-back | 8 | 16 | 16 | 0 | 0 | 0 | 0 | 0 | 458, 757 ms |
| hung-window-back | 8 | 16 | 10 | 0 | 6 | 0 | 0 | 0 | 1476, 1760 ms |
| hog-alone | 8 | 16 | 1 | 0 | 2 | 13 | 0 | 0 | 1270, 1295 ms |
| chain-3-alone | 8 | 16 | 16 | 0 | 0 | 0 | 0 | 0 | 1285, 1558 ms |
| cold-start | 7 | 13 | 13 | 0 | 0 | 0 | 0 | 3 | 427, 533 ms |
| cold-start-scan | 7 | 13 | 13 | 0 | 0 | 0 | 0 | 3 | 441, 584 ms |
| dead-folder | 8 | 16 | 0 | 0 | 16 | 0 | 0 | 0 | 437, 706 ms |
| memory-start | 8 | 16 | 16 | 0 | 0 | 0 | 0 | 0 | 1173, 4234 ms |
| **all** | | 438 | 329 | 0 | 96 | 13 | 0 | 10 | |

* No wrong answer, no innocent program. "Not sure" or not noticed: 96 + 13 of 438. All 13 not noticed are hog-alone, where our program rests because nobody is there.
* Our own program had a share in 25 of 438 freezes. In 7 of them 158 to 958 ms: there it had asked the frozen window whether it still answers, and the wait was booked on that question; the answer was "not sure" each time. This mistake is repaired since 795328f. In the other 18 it was 7 to 30 ms, with memory, memory-start and the cold starts.

### 2026-12-28, the gate: all 33 causes on three systems
Version 2195e48, 6 machines with 2 rounds each per system. [Server 2025](https://github.com/mxuende/hitchhound/actions/runs/52287242351), seeds 10000 to 10011; [Server 2022](https://github.com/mxuende/hitchhound/actions/runs/52287358009), seeds 10020 to 10031; [Windows 11 on ARM](https://github.com/mxuende/hitchhound/actions/runs/52287473703), seeds 10040 to 10051. **The gate is not passed.**

2,376 freezes planned, 139 void, 2,237 counted: 1,477 right, 4 right in kind only, 544 not sure, 64 left alone, 143 not noticed, **5 wrong**.

| line | Server 2025 | Server 2022 | Windows 11 on ARM |
|---|---|---|---|
| A1 a named cause is right, at least 99% | 509 of 509, passes | 451 of 454 (99.3%); fails for hung-window-back (17 of 19) and broadcast (9 of 10) | 521 of 523 (99.6%); fails for memory-swap (0 of 2) |
| A2 innocent programs named: 0 | 0, passes | **3, fails** | 0, passes |
| A3 no answer, at most 20% | 33.0%, **fails** | 34.4%, **fails** | 32.1%, **fails** |
| A4 own fault said so, at least 95% | 136 of 139 (97.8%), but cold-start-scan alone 20 of 23 (87.0%), **fails** | 129 of 129, passes for the causes that count | 124 of 124, passes for the causes that count |
| A5 verdict at most 2 s after the freeze | middle 418 ms, longest 56.8 s, **fails** | middle 442 ms, longest 31.4 s, **fails** | middle 432 ms, longest 56.5 s, **fails** |
| at least 10 separate cases per cause | yes, 10 for the rarest | **no**: hog 3, hog-back 0, hog-alone 0, cold-start 9, cold-start-scan 8 | **no**: cold-start 9, cold-start-scan 9 |

The gate asks for A1, A2 and A4 for every single cause; that is why causes are named although the total holds. A3 leaves out the causes where nobody is there. A5 fails because of the memory causes, where the look waits until memory is back, and on ARM also once for dead-folder (5.1 s).

Every wrong one:

| system, seed | cause, freeze | said | chain | why it is wrong |
|---|---|---|---|---|
| 2022, 10020 | hung-window-back, 2 (1314 ms) | arena.exe, likely | victim, waits for an answer 1218 ms, arena.exe | arena.exe moved the mouse. Booked: 1139 ms, 749 of them as proven; the culprit got 78 ms |
| 2022, 10023 | hung-window-back, 2 (1863 ms) | arena.exe, **certain** | victim, waits for an answer 1841 ms, arena.exe | the same: 1839 ms, 1419 as proven; culprit 18 ms |
| 2022, 10025 | broadcast, 1 (767 ms) | arena.exe, likely | victim, waits for an answer 735 ms, arena.exe | the same: 734 ms, 344 as proven; culprit 13 ms |
| ARM, 10044 | memory-swap, 2 (879 ms) | itself, likely | victim, own work 441 ms | its memory had been pushed out by a program that was gone; 385 ms of the wait were booked as its own |
| ARM, 10051 | memory-swap, 2 (674 ms) | itself, likely | victim, own wait 355 ms | the same; 355 ms of the wait were booked as its own |

"Not noticed", 143: 51 are the mistake of the contest described above (memory, memory-start), 38 hog-alone and 9 chain-3-alone, where nobody was there. The other 45 are ours to explain: 10 hog-back on ARM, 27 on Server 2022, all but one of them freezes under 500 ms, and 8 others on ARM.

Server 2025:

| cause | separate cases | freezes | right | kind only | not sure | left alone | not noticed | wrong | void | verdict after: middle, longest |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| hog | 12 | 23 | 23 | 0 | 0 | 0 | 0 | 0 | 1 | 297, 495 ms |
| high-burst | 12 | 24 | 23 | 0 | 1 | 0 | 0 | 0 | 0 | 490, 690 ms |
| child-swarm | 12 | 23 | 21 | 0 | 2 | 0 | 0 | 0 | 1 | 299, 551 ms |
| disk-flood | 10 | 20 | 20 | 0 | 0 | 0 | 0 | 0 | 4 | 464, 1324 ms |
| mutex | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 327, 595 ms |
| file-lock | 12 | 22 | 22 | 0 | 0 | 0 | 0 | 0 | 2 | 282, 458 ms |
| file-open | 12 | 24 | 17 | 0 | 7 | 0 | 0 | 0 | 0 | 313, 1221 ms |
| helper-flood | 12 | 24 | 23 | 0 | 1 | 0 | 0 | 0 | 0 | 495, 796 ms |
| hung-window | 12 | 24 | 12 | 0 | 12 | 0 | 0 | 0 | 0 | 1292, 1459 ms |
| chain-2 | 12 | 24 | 6 | 0 | 18 | 0 | 0 | 0 | 0 | 291, 630 ms |
| chain-3 | 12 | 24 | 23 | 0 | 1 | 0 | 0 | 0 | 0 | 303, 724 ms |
| memory | 12 | 24 | 8 | 0 | 0 | 5 | 11 | 0 | 0 | 22735, 26576 ms |
| own-work | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 310, 382 ms |
| own-wait | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 303, 517 ms |
| own-timer | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 297, 1310 ms |
| slow-net | 12 | 24 | 12 | 0 | 12 | 0 | 0 | 0 | 0 | 308, 1269 ms |
| chain-2-known | 12 | 24 | 10 | 0 | 14 | 0 | 0 | 0 | 0 | 300, 383 ms |
| slow-net-known | 12 | 24 | 20 | 0 | 4 | 0 | 0 | 0 | 0 | 315, 1231 ms |
| own-work-back | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 444, 516 ms |
| hog-back | 12 | 24 | 18 | 0 | 6 | 0 | 0 | 0 | 0 | 416, 500 ms |
| chain-3-back | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 460, 536 ms |
| hung-window-back | 12 | 24 | 13 | 0 | 11 | 0 | 0 | 0 | 0 | 1425, 1908 ms |
| hog-alone | 12 | 24 | 0 | 0 | 0 | 0 | 24 | 0 | 0 | - |
| chain-3-alone | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 1268, 1384 ms |
| cold-start | 11 | 20 | 20 | 0 | 0 | 0 | 0 | 0 | 4 | 462, 573 ms |
| cold-start-scan | 12 | 23 | 20 | 0 | 3 | 0 | 0 | 0 | 1 | 458, 611 ms |
| dead-folder | 12 | 24 | 0 | 0 | 24 | 0 | 0 | 0 | 0 | 412, 761 ms |
| memory-start | 12 | 24 | 8 | 0 | 0 | 9 | 7 | 0 | 0 | 23159, 25452 ms |
| memory-old | 12 | 24 | 0 | 0 | 17 | 7 | 0 | 0 | 0 | 668, 54801 ms |
| memory-swap | 12 | 23 | 0 | 0 | 20 | 3 | 0 | 0 | 1 | 737, 56809 ms |
| hung-window-asked | 12 | 24 | 0 | 0 | 24 | 0 | 0 | 0 | 0 | 1309, 1512 ms |
| broadcast | 12 | 24 | 12 | 0 | 12 | 0 | 0 | 0 | 0 | 1287, 1820 ms |
| paste | 12 | 24 | 10 | 0 | 14 | 0 | 0 | 0 | 0 | 1285, 1380 ms |
| **all** | | 778 | 509 | 0 | 203 | 24 | 42 | 0 | 14 | |

Server 2022:

| cause | separate cases | freezes | right | kind only | not sure | left alone | not noticed | wrong | void | verdict after: middle, longest |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| hog | 3 | 3 | 0 | 0 | 0 | 0 | 3 | 0 | 21 | - |
| high-burst | 12 | 24 | 17 | 0 | 5 | 0 | 2 | 0 | 0 | 473, 625 ms |
| child-swarm | 12 | 22 | 8 | 0 | 12 | 0 | 2 | 0 | 2 | 760, 1515 ms |
| disk-flood | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 524, 1804 ms |
| mutex | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 297, 460 ms |
| file-lock | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 290, 495 ms |
| file-open | 12 | 23 | 19 | 0 | 3 | 0 | 1 | 0 | 1 | 330, 410 ms |
| helper-flood | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 524, 714 ms |
| hung-window | 12 | 24 | 12 | 0 | 8 | 0 | 4 | 0 | 0 | 1298, 1437 ms |
| chain-2 | 12 | 24 | 16 | 0 | 7 | 0 | 1 | 0 | 0 | 278, 428 ms |
| chain-3 | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 287, 462 ms |
| memory | 11 | 21 | 13 | 0 | 0 | 0 | 8 | 0 | 3 | 22043, 28967 ms |
| own-work | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 292, 471 ms |
| own-wait | 12 | 23 | 23 | 0 | 0 | 0 | 0 | 0 | 1 | 298, 441 ms |
| own-timer | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 309, 446 ms |
| slow-net | 12 | 24 | 12 | 0 | 12 | 0 | 0 | 0 | 0 | 300, 476 ms |
| chain-2-known | 12 | 23 | 12 | 0 | 11 | 0 | 0 | 0 | 1 | 310, 444 ms |
| slow-net-known | 12 | 23 | 10 | 0 | 13 | 0 | 0 | 0 | 1 | 278, 423 ms |
| own-work-back | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 503, 726 ms |
| hog-back | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 24 | - |
| chain-3-back | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 477, 679 ms |
| hung-window-back | 12 | 24 | 17 | 0 | 5 | 0 | 0 | 2 | 0 | 1480, 1932 ms |
| hog-alone | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 24 | - |
| chain-3-alone | 12 | 24 | 15 | 0 | 0 | 0 | 9 | 0 | 0 | 1306, 1517 ms |
| cold-start | 9 | 18 | 18 | 0 | 0 | 0 | 0 | 0 | 6 | 436, 673 ms |
| cold-start-scan | 8 | 16 | 16 | 0 | 0 | 0 | 0 | 0 | 8 | 487, 563 ms |
| dead-folder | 12 | 24 | 0 | 0 | 24 | 0 | 0 | 0 | 0 | 475, 756 ms |
| memory-start | 11 | 21 | 14 | 0 | 1 | 0 | 6 | 0 | 3 | 23446, 31416 ms |
| memory-old | 12 | 24 | 0 | 0 | 12 | 12 | 0 | 0 | 0 | 614, 943 ms |
| memory-swap | 12 | 19 | 0 | 0 | 12 | 7 | 0 | 0 | 5 | 638, 828 ms |
| hung-window-asked | 12 | 24 | 1 | 0 | 17 | 0 | 6 | 0 | 0 | 1285, 1433 ms |
| broadcast | 12 | 23 | 9 | 0 | 9 | 0 | 4 | 1 | 1 | 1274, 1417 ms |
| paste | 12 | 24 | 3 | 0 | 17 | 0 | 4 | 0 | 0 | 1300, 1371 ms |
| **all** | | 691 | 451 | 0 | 168 | 19 | 50 | 3 | 101 | |

Windows 11 on ARM:

| cause | separate cases | freezes | right | kind only | not sure | left alone | not noticed | wrong | void | verdict after: middle, longest |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| hog | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 478, 595 ms |
| high-burst | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 459, 562 ms |
| child-swarm | 12 | 24 | 23 | 0 | 0 | 0 | 1 | 0 | 0 | 421, 1464 ms |
| disk-flood | 12 | 24 | 23 | 0 | 1 | 0 | 0 | 0 | 0 | 470, 1323 ms |
| mutex | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 283, 409 ms |
| file-lock | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 279, 1266 ms |
| file-open | 12 | 24 | 18 | 0 | 6 | 0 | 0 | 0 | 0 | 288, 356 ms |
| helper-flood | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 623, 1125 ms |
| hung-window | 12 | 23 | 12 | 0 | 9 | 0 | 2 | 0 | 1 | 1284, 1356 ms |
| chain-2 | 12 | 24 | 12 | 0 | 12 | 0 | 0 | 0 | 0 | 297, 1288 ms |
| chain-3 | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 281, 1277 ms |
| memory | 12 | 24 | 12 | 1 | 0 | 0 | 11 | 0 | 0 | 24789, 26435 ms |
| own-work | 12 | 23 | 23 | 0 | 0 | 0 | 0 | 0 | 1 | 271, 382 ms |
| own-wait | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 285, 564 ms |
| own-timer | 12 | 23 | 23 | 0 | 0 | 0 | 0 | 0 | 1 | 284, 421 ms |
| slow-net | 12 | 24 | 12 | 0 | 12 | 0 | 0 | 0 | 0 | 308, 1475 ms |
| chain-2-known | 12 | 24 | 6 | 0 | 18 | 0 | 0 | 0 | 0 | 277, 1315 ms |
| slow-net-known | 12 | 24 | 12 | 0 | 12 | 0 | 0 | 0 | 0 | 277, 1307 ms |
| own-work-back | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 423, 601 ms |
| hog-back | 12 | 24 | 13 | 0 | 1 | 0 | 10 | 0 | 0 | 501, 706 ms |
| chain-3-back | 12 | 24 | 22 | 0 | 1 | 0 | 1 | 0 | 0 | 419, 1389 ms |
| hung-window-back | 12 | 24 | 8 | 0 | 16 | 0 | 0 | 0 | 0 | 1417, 1509 ms |
| hog-alone | 12 | 24 | 10 | 0 | 0 | 0 | 14 | 0 | 0 | 626, 685 ms |
| chain-3-alone | 12 | 24 | 24 | 0 | 0 | 0 | 0 | 0 | 0 | 1212, 1285 ms |
| cold-start | 9 | 15 | 15 | 0 | 0 | 0 | 0 | 0 | 9 | 435, 1924 ms |
| cold-start-scan | 9 | 15 | 15 | 0 | 0 | 0 | 0 | 0 | 9 | 409, 558 ms |
| dead-folder | 12 | 24 | 0 | 0 | 24 | 0 | 0 | 0 | 0 | 424, 5120 ms |
| memory-start | 12 | 23 | 12 | 3 | 0 | 0 | 8 | 0 | 1 | 23721, 37527 ms |
| memory-old | 12 | 24 | 0 | 0 | 12 | 12 | 0 | 0 | 0 | 555, 865 ms |
| memory-swap | 12 | 22 | 0 | 0 | 11 | 9 | 0 | 2 | 2 | 515, 56472 ms |
| hung-window-asked | 12 | 24 | 1 | 0 | 23 | 0 | 0 | 0 | 0 | 1295, 1374 ms |
| broadcast | 12 | 24 | 17 | 0 | 5 | 0 | 2 | 0 | 0 | 1259, 1372 ms |
| paste | 12 | 24 | 12 | 0 | 10 | 0 | 2 | 0 | 0 | 1268, 1389 ms |
| **all** | | 768 | 517 | 4 | 173 | 21 | 51 | 2 | 24 | |

These tables follow the summary of each run. The lines that every machine prints during the run contain 5 more right or unsure freezes on Server 2025 (disk-flood 10004 and 10005, cold-start 10005): there the victim also froze in the round without the culprit, so by the rules these rounds are void for everybody. That is known only at the end.
