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
