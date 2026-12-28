# The Windows program: decisions, evidence, open questions

Code: `crates/win`. Results of the tests on real Windows: [RESULTS.md](RESULTS.md). The file format: [ETL.md](ETL.md).

Every line says how sure we are:
**[W]** seen on real Windows (GitHub's machines: 4 processors, no screen, no sound, no battery) ·
**[D]** Microsoft's documentation says so, not tried ·
**[M]** tried with Wine or a unit test only; Wine has no real event recording ·
**[?]** open, see the list at the end.

## 1. The recorder

| Decision | Why | |
| --- | --- | --- |
| A kernel recording of our own (`EVENT_TRACE_SYSTEM_LOGGER_MODE`) into a ring in memory (`EVENT_TRACE_BUFFERING_MODE`). Nobody reads it while all is well. | Reading is the expensive part. With [buffering mode][modes] Windows overwrites the oldest buffer and writes no file. The size is MinimumBuffers x BufferSize and never grows. | [W] |
| 6 MB per processor, at least 24 MB, under 32 MB together with the second session | A look comes up to 6 s after a freeze began (see 2). Measured on 4 processors with everything busy: 16 MB held 5.3 s and 24 MB held 9.5 s (44,000 and 41,000 switches a second); with the large buffers 24 MB held 9.1 s, 7.9 s of them on every processor (34,000 a second). A quiet computer: minutes. | [W] |
| Large buffers: 1024 KB up to 8 processors, then 512, 256, 128, so that every processor has at least three | Windows writes the ring buffer by buffer and waits for the disk after each, and meanwhile everybody else's small readings wait too. Measured with `disk` for 22 to 23 MB (Windows Server 2025, 4 processors, median): see [the table](#what-a-look-does-to-the-disk). It was 128 KB at first. [Microsoft][props] reserves at least two buffers per processor. | [W], up to 4 processors |
| Whole only where every processor is | Every processor fills buffers of its own. When the ring has gone round, a busy one has lost its beginning while a quiet one still has it. A freeze that begins before the last processor's beginning is answered with "not sure". Events Windows could not record count only if they were lost since the look before. | [M] |
| Saved with `ControlTrace(FLUSH)` and a file name; if that fails, with `UPDATE` | Both ways are documented ([FlushTrace][flush], [ControlTrace][control]). FLUSH worked every time, 2 to 40 ms for the call. An UPDATE must repeat EnableFlags, otherwise Windows switches the recording off. An error code means a torn file, which is deleted unread. | FLUSH [W], UPDATE [D] |
| Recorded: switches, wake-ups (ReadyThread), disk start and end, hard page faults, driver routines (DPC, interrupts), start and end of processes and threads, end of waits by the clock, network traffic | What the engine needs to follow a wait. The clock events are a group without a documented name (third word of the mask, 0x20000); without them "waited for its time limit" and "slept" look the same. Network events contain addresses; they stay in the private recording that is deleted after reading, no text of ours shows them. | [W] |
| **Not** recorded: file names, loaded modules, hardware description | The names of files that are already open are written only [when a recording ends][fileio]; ours goes on, so a look would never contain them. The list of loaded modules is written [when it starts][image], and the ring overwrites it. We ask Windows for processes, threads and drivers at the moment of the look instead. | [D] |
| If another tool ends one of our two sessions, it is started again: at once for the reports (Windows wakes our reader), within 10 s for the ring while somebody is there | Otherwise freezes would be missed until the next restart of the computer. Tried on Server 2022, 2 of 2. | [W] |
| A recording left over from a crash is stopped and started again under the same fixed name | Windows allows only [eight][system] such recordings on a computer, so they must never pile up. | [W] |
| Every snapshot gets a new folder that only administrators can open; both are deleted after reading. Folders of copies that were killed are deleted at the next start and before every look; at the end we try for 2 s | It shows what every program did. [Trace files take over the rights of their folder][props]. After 24 kills in the middle of recording, saving and reading nothing was left after the next start (Server 2022 and 2025, Windows 11 ARM). | [W] |
| A full disk does not stop us. A look needs its own size (24 MB) and leaves at least 10 MB. For the time when there is less we keep an empty file of 24 MB, made while more than 256 MB are free; it gives its place to the recording and is made again afterwards. If that is missing too, the recording goes to another disk that is built into the computer, with a folder that only administrators can open, and is deleted like the others; never to a USB disk or stick (we ask by which cable it is connected) and never over the network | A full disk is one of the main reasons to ask why a computer is slow, and in the first contest with people drawn by lot 165 of 290 doubts were empty because of it: we refused below 88 MB. If there is no place at all, nothing is written. Then a freeze is "itself" only if the window's thread was on a processor for 90% of it by its own [processor time][times], and "not sure" with the reason otherwise; more cannot be known without a recording. | [W]: 36 of 36 right with 40, 20 and 0 MB left on Server 2022, 2025 and Windows 11 ARM, and at least 23 MB stayed free where 40 were; started for the first time on a full disk: 24 of 24 "not sure" with the reason, nothing written. The other disk: [M] |
| A look writes the whole ring to the disk, 24 MB, and we could not avoid it | Measured with `disk`: 5 looks = 118 MB of files = 119 MB more on the disk. A file marked as short-lived beforehand: 119 MB, Windows writes past its cache. A compressed folder: 88 MB, but saving takes 2.0 s instead of 0.4 s. Reading the ring without a file is not offered: in [buffering mode][modes] events "are not written to a log file or delivered in real-time", the mode must not be combined with real-time delivery, and [the snapshot goes to a file][props]. Real-time delivery instead of a ring would mean that we handle every event all day (not measured by us; it is what the ring is there to avoid). A file in a RAM disk needs a driver, and we install none. So nothing is written while all is well, and up to 24 MB for every look. The limit on looks (30 in an hour) is also the limit on writing: at most about 740 MB in the worst hour, by calculation. | [W], documentation |

**Administrator rights.** Windows lets only administrators record what all programs do. The program explains this once, asks once, copies itself to Program Files and adds a scheduled task ([highest rights][runlevel], normal [priority][prio] 5; the default 7 would also slow down our disk access). The task may only point to a file that normal users cannot change, otherwise any program could use it to become administrator. Web pages are opened through Explorer, so that the browser does not run as administrator. No driver, nothing is injected into other programs, no global hook. [M]

## 2. Noticing a freeze
Three reporters, because each one misses something. Compared on real Windows:

| | Windows' own report (Win32k event 38) | Asking the window (`SendMessageTimeout`, an empty message) | Our own heartbeat |
| --- | --- | --- | --- |
| Notices | a window that does not come back for its messages; Windows 11 and Server 2025: 250 ms 3 of 3, 150 ms 0 of 3. **Server 2022: 500 ms 3 of 3, 400 ms and less 0 of 9**, so probably Windows 10 as well | also a window that wants to run and gets no processor | that nobody at all got a processor |
| Misses | a window that waits for messages, is woken and gets no processor, unless input is waiting for it: silent for 720 and 571 ms with a processor hog, no report | freezes under 0.2 s; those of 0.2 to 0.4 s if they fall between two questions | everything that stops only one program |
| Length | right to a clock tick (16 ms) | from the question on; the recording shows since when the window wanted to run | right |
| Cost for the watched program | none | woken five times a second while somebody uses the computer | none |

* The report comes from the provider Microsoft-Windows-Win32k, keyword UIUnresponsiveness. It is **not documented by Microsoft**; the layout is from the [provider's manifest][manifest]. It is written by the frozen thread when it comes back and needs no input. [W]
* A question that was answered late proves nothing if it was only our thread that came late. The recording shows when the window answered (it wakes the one who asked); only that counts. [M]
* A window that waits for the answer of another program (SendMessage) wakes up for our question, answers and goes on waiting. In the recording that looked as if the wait had ended with us, and once we named ourselves (contest 6004, "not sure"). So our questions are taken out of the recording before it is judged: the wake-up, the answer and the short run of under 2 ms, also when the window is pushed off the processor in between (our asking thread is more important and does that itself). The log says how many were taken out and how many had to stay (`questions_removed`, `questions_kept`: somebody else woke it too, it did more than answer, it took longer). If the window got no processor for longer, that is the freeze itself and stays."Ours" is the process that records and the helpers it started before, known by process number and not by name, so a renamed copy is covered too; the engine gets the same number and never gives us as the answer. The helper that reads the recording was started after it and is not in it, so its own number is not used: it may have belonged to another program a moment earlier. [M]
* A late heartbeat (200 ms) counts only if the recording shows that our thread wanted to run and got no processor, or that the clock itself came late. Waiting for a disk or for memory of its own does not count: that gave 3 false "whole computer" alarms on real Windows. [M]
* Heartbeat and window tell of the same freeze: one answer, the one about the window, unless only the other one knows the cause. [M]
* **We look when the freeze is over.** What a program waited for is proven by what ends the wait; before that the answer can only be "not sure" (seen on real Windows). Only a window that hangs for 30 s is looked at while it hangs, because it may never come back; if it does, the new answer takes the place of the first. Whether it hangs we ask Windows once a second ([IsHungAppWindow][hung]). [W]; 30 s [M]
* No input for 30 s: no heartbeat, no questions, only Windows' own reports. So a freeze that only a processor hog causes may go unnoticed then. It was 6 s at first; then 5 of 18 such second freezes without any input went unnoticed (contest seeds 7000 to 7004), 0.9 to 1.3 s long and all begun 8 to 10 s after we had gone to rest, and none of the 84 others. With 30 s, the test that sits still in front of a film found its freezes on all three systems; the contest scenes that failed are still to be repeated. Not so while a program keeps the screen on (a film, a call, a game with a controller): somebody is watching, so everything goes on ([SystemExecutionState][power]) [?]. For 5 minutes: nothing at all until the next input, which [raw input][raw] reports once and is then switched off again; we never look at what was typed. 0 wake-ups in 60 s. [W]; that the first input wakes it again [M]

**Marked:** freezes of programs younger than 10 s are judged like all others and marked as `starting`; no note for them.

**Somebody comes back in the middle of a freeze.** After 30 s without input we have no heartbeat and ask nobody; we only wait for the first message about mouse or keyboard. If all processors are taken by somebody else, that message reached us only when the freeze was over, and on Windows 11 ARM 10 of 24 such freezes left no trace (1.2 to 2 s). Now the thread that waits stands as far in front as the heartbeat does, and it reads the time that Windows wrote on the message: if that is 0.5 s ago or more, it is a late heartbeat like any other, and the recording must prove that we were ready to run and got no processor. By reading and tests only so far. If nobody comes back, freezes of that kind are not noticed, on purpose: nobody felt them.

**Short freezes on Windows 10 and Server 2022.** There Windows itself reports nothing below about 0.5 s. Our own question to the window finds some, but a window that waits for the answer of another program still answers us. In the examination of 2026-12-28 26 of 27 freezes missed on Server 2022 with somebody there lasted 0.31 to 0.48 s, one 0.67 s.

**Left out on purpose:** windows not in front, programs held by a debugger, freezes nobody was there to feel. Each of them leaves a line `skip` with the reason in the log. A freeze that still waited for its look when we are paused or ended leaves one too. While paused we say nothing, also not about a window we had asked before. Full-screen games are not treated specially yet.

**Seen, but not looked into.** Somebody felt these, so they are in the history with the reason, name nobody and open no note: the computer had just woken up, we looked often within the hour, memory was nearly gone, the disk was at its limit. Many in a row are one line with their number.

**When memory is short, our look can cause the next freeze.** On four computers with full memory, 16 minutes together for each way: 0 freezes without us, 14 with the usual looks, 5 with one look in 20 s; all but one on the same computer ([run](https://github.com/mxuende/hitchhound/actions/runs/52241578314)). Which part costs more, saving or the helper, could not be told apart. Then the four ways in turn on six computers, 72 blocks of 20 s each: a freeze in 7 blocks without us, in 7 with the recording only stopped, in 15 with the usual looks, in 13 with one look in 20 s ([run](https://github.com/mxuende/hitchhound/actions/runs/52284333074)). So in that state nothing is saved and no helper starts. All events are switched off, which takes 0.1 to 3 ms: the last seconds then stay in the buffers that we own anyway. What will not wait is noted at once: free memory, who had how much, the names of all programs. When memory is back, or after two minutes, the recording is saved and judged, and a new one begins. Proof that nothing is lost: a thread noted when it woke up; after a minute of hard work by others every one of its marks was still in the recording, less than 0.03 ms away, on 2022, 2025 and 11 ARM; with the events left on, none was ([run](https://github.com/mxuende/hitchhound/actions/runs/52245683875)). The history gets its line at once ("seen, not looked into, memory was nearly gone"), and the answer takes its place: whatever happens until then, the freeze does not disappear. Other freezes in that time are not looked into. If memory does not come back there is one look in ten minutes.

How we know that memory is short: Windows writes more than 500 pages a second to the paging file. On four computers it was 0 with nothing going on and also while files were listed and a compiler started, 1,700 to 3,800 with full memory. The amount of free memory says little: it was 1 to 2 GB of 16 then. It counts only when nearly nothing is left (a 64th), for computers without a paging file. Whether a very big program that starts on a healthy computer also looks like that is not tested.

**How long an answer waits then.** The pages of the last 10 s are counted together. Until 2026-12-28 we waited 10 s more after that, so an answer came 20 to 29 s after the freeze although the memory was long free. Now it is 2 s more, so about 10 to 13 s, and nothing at all once a quarter of the memory is free: with full memory it was never more than 2.6 of 16 GB. By tests of the rule only; whether the shorter wait causes freezes is to be measured again on real Windows.

**A crowded disk makes the helper slow.** On random, very busy computers it took 0.2 to 0.6 s of processor, but in 11 looks 10 to 23 s only to read our own 21 MB back, and once 105 s after that. Why is not proven: with 32 other readers and writers on the disk alone it took 0.1 to 0.5 s, whether in one go or all parts at once. The virus scanner and missing memory are the next to be looked at. What helps in any case: a freeze that waits for 2 s behind a slow helper is saved meanwhile (three looks at a time at most); before, one helper that waited for 107 s cost seven other freezes their answer. Files on other computers and on sticks are never asked about.

**Just woken up.** A freeze that begins in the first 10 s after sleep is not looked into. We could: the recording goes on. But everything starts at once then (disk, network, every program with a clock), and a window waits for all of it a little; whoever is named is hardly the reason. And it cannot be checked: the computers at GitHub do not sleep, so no name given in that time was ever compared with the truth. The 10 s are a guess, not measured; section 8 says how to find out on a real computer. A freeze that lasted from before the sleep until after it counts from waking up, not with the hours of sleep. That the computer slept is seen at two clocks of Windows of which one stands still during sleep, because the message "woke up" can come after the first freeze is over.

**Limits.** One look in 5 s, of which three may come close together (60 in an hour at most, which writes 1.4 GB); after every twenty looks in an hour a freeze must be twice as long for the next one. Freezes often come in a row: the first is looked at at once; the second look waits up to 1 s for others, as long as the answer can still be there within 2 s, and explains everything until then, up to 16 freezes. Three freezes in a row are all answered within 2 s, of ten in a row some still wait longer (see 6). At most 3 notes a day, only for freezes of 0.4 s or more, none when unsure, none twice for the same culprit on a day. A note waits until mouse and keyboard have rested for 2 s, for a minute at most: after a freeze people go on typing at once, and 9 of 26 notes came right into it. A note about a freeze that is over for more than a minute is not shown any more. Every freeze that somebody felt is in the history, also those not looked into.

## 3. Reading and judging
A second process of our own at low priority reads the file, answers and ends. So all its memory goes back to Windows, and a damaged file cannot take the main program down with it. If it crashes, the recording goes on, and the freeze is told as "not sure" (tried with 24 kills). [W]
It starts with low priority. If it is not done after 0.3 s, the computer is busy and it gets normal priority: before, a verdict took 15 to 30 s on a fully busy computer, now 0.7 to 1.0 s. [W]

**Memory.** Programs that wait for the disk because memory is full are slowed by somebody they never meet. So we note three things, always in moments when we are awake anyway. At every heartbeat (0.1 s): how much memory is free ([GlobalMemoryStatusEx][memstat], what "can be immediately reused"). Once a minute while somebody is there: how much each program has; the last two notes are kept. At a look: the same list again. The reading process gets them in a text file beside the recording. Not over a pipe: if it starved on a full computer, we would hang with it. If the memory in use grew much more than all programs in the list together, somebody we cannot see took it, and nobody is named. On real Windows a note takes 1.4 ms, and in the probe run the list and the memory in use agree to within 6 MB. [W]; that it names the right one when memory is short is not proven

**A closer look.** If the window in front has not answered for 0.3 s, a few seconds of stacks and refused files are recorded about it while it still hangs ([how and with what results](ETL.md)). A second process of ours (1.3 MB, asleep) stays from then on and ends our recordings if we are killed. There is no closer look while we rest (30 s without input). Tested alone on real Windows; inside the whole program it was there for 7 of the 10 freezes of [a probe run](https://github.com/mxuende/hitchhound/actions/runs/52129594570) and nothing broke; planted causes are to follow.

## 4. What it costs

`cost` and `slowdown` measure this; the numbers are in [RESULTS.md](RESULTS.md).
* C2, the slowdown of a computer that is busy on all processors: **0.56% on average, 2 x standard error 0.28** (Windows Server 2025, 4 processors). That is the mean of ten runs on different machines; the number of runs and pairs was fixed beforehand (100 pairs each, the last four 300) and every run counts: -0.14%, 0.26%, 0.43%, 1.45%, 0.86%, 0.43%, 0.34%, 0.40%, 0.65% and 0.98%. The mean passes the line of 1%, one run of the ten does not. The runs differ more from each other than their own errors allow (chi squared 24 for 9 degrees of freedom), so it depends on the machine; the error given here is therefore taken from the spread between the runs, not from the pairs. A fixed piece of work, in pairs with and without recording, in the order AB BA; no pair is thrown out. The program says "not measured well enough" when the error is too large, instead of passing.
* Honest limit: recording costs about 0.1 millionth of a second at **every** switch between threads. A job that does nothing but hand over became **7.2% slower** at 740,000 hand-overs a second (standard error 0.4) and 14.5% at 1,240,000 (standard error 4.3); one that does nothing but send single bytes over the computer's own network 8.5% and 4.4% (standard errors 3.0 and 4.7). Real programs are far below that rate, but the cost is not zero. Which event costs most ([run](https://github.com/mxuende/hitchhound/actions/workflows/cost.yml), 80 pairs each): thread switches about 62 billionths of a second at every hand-over, with the wake-ups 97, with disk and drivers 109, with clock and network as well 93 (standard errors about 20). So about two thirds are the switches and one third the wake-ups, everything else is too small to measure; and those two are what the engine cannot do without. Between this extreme and ordinary work: a busy computer with four times as many hand-overs (88,000 a second on 4 processors) lost 2.6% (standard error 0.8). A real program that uses all processors, 7-Zip packing files, lost nothing we could measure (-0.9%, standard error 0.4).
* C1: 0.0000% of one core with nobody there and no wake-up in 60 s; with everything always on 0.044% and 0.045% in the last two runs. Before it was 0.038% to 0.090%, most of it for two things done ten times a second that are only needed when something is late: handing over the reports early (31 to 42 millionths of a second each time) and asking for the free memory. Now they are done when something is late, and once a second. The list of all programs takes 0.63 ms once a minute, 0.001%.
* C3: 1.9 MB of memory of our own and 24.1 MB of buffers. After an hour with 2,416 freezes on six machines 2.1 to 2.8 MB: what a look needs is given back to Windows after it.
* C4: 0 bytes written while nothing is wrong. One version wrote 74 bytes in a minute, a line about its own memory in the log; now that line is only written together with a look. The .exe has 1.3 MB.

### What a look does to the disk
Medians of 5 looks each with 21 to 24 MB, on two computers with Windows Server 2025 at GitHub ([1](https://github.com/mxuende/hitchhound/actions/runs/52098071356), [2](https://github.com/mxuende/hitchhound/actions/runs/52129628078)). "Small readings" are 4 KB each by another program; without a look they take 0.3 ms, and 7 to 12 ms while a third program floods the disk.

| Buffer | saving | small readings on a quiet disk | on a flooded disk |
| --- | --- | --- | --- |
| 64 KB | 951, 781 ms | 150, 230 ms | 644, 347 ms |
| 128 KB (at first) | 532, 507 ms | 352, 153 ms | 379, 600 ms |
| 512 KB | 179, 154 ms | 43, 65 ms | 209, 99 ms |
| 1024 KB (now) | 115, 102 ms | 96, 58 ms | 130, 126 ms |

Reading the file back fell from 0.2 to 1.9 s to under 0.1 s as well. So the bad moment is short now, but not gone: for about 0.1 s after a freeze others wait for the disk because of us (longest reading 0.16 s).

### What a row of freezes costs others
Ten freezes in 12 s, Windows Server 2025, three runs, the table shows the first ([log](https://github.com/mxuende/hitchhound/actions/workflows/cost.yml)). "Before": pieces of 128 KB, two looks at once, then one in 10 s. "Now": 1024 KB, three looks, then one in 5 s. Another program reads 4 KB again and again; a window draws 60 pictures a second.

| | looks | all readings over 20 ms together | longest reading | late pictures |
| --- | --- | --- | --- | --- |
| quiet disk, nobody looks | 0 | 107 ms | 84 ms | 0 of 720 |
| quiet disk, before | 3, 3 | 1328, 1345 ms | 353, 375 ms | 0 |
| quiet disk, now | 5, 5 | 771, 860 ms | 100, 104 ms | 0 |
| flooded disk, nobody looks | 0 | 1325 ms | 38 ms | 0 |
| flooded disk, before | 3, 3 | 2535, 5277 ms | 368, 1438 ms | 0 |
| flooded disk, now | 5, 5 | 2084, 2425 ms | 160, 159 ms | 0 |

In the other two runs the longest reading was 97 to 181 ms now, and 353 to 452 ms (up to 1,438 ms on a flooded disk) before. So more looks cost less than fewer did before, but more than none.

## 5. Security of the administrator part
The program runs with administrator rights, so the question is what an ordinary program of the same user could make it do.

| Way | What we do | |
| --- | --- | --- |
| Exchange the program the task starts | It lies in Program Files, where only administrators write. Every user has a task of his own, which belongs to him by his number (SID), not by a name that could be given away. | [M] |
| Put a library beside our .exe | Libraries come only from System32: the linker setting `/DEPENDENTLOADFLAG:0x800` and `SetDefaultDllDirectories` at the start; `check` fails if one from elsewhere is loaded. | [M] |
| Lead our settings, history or page to another file by a link | They no longer lie in %LOCALAPPDATA%, but in `Program Files\Hitchhound\data\<SID>`: the user may read them, only administrators write. | [M] |
| Put a folder with one of our names into Windows\Temp, or a link in place of one, so that we delete something else | A leftover is deleted only if it is a real folder (no link) that belongs to Administrators or SYSTEM, and then only files of ours directly in it. In Wine a link to another folder and a foreign folder stayed untouched. | [M] |
| Read our recording, which shows what every program does | It lies in a new folder that only administrators can open, and is deleted after reading. | [W] |
| Make us start something | The browser and the settings are opened through Explorer, with the user's rights. We take no commands from other programs except "show the page". | [M] |

What remains: whoever can exchange the .exe in the Downloads folder before it is started the first time gets the administrator rights the user grants it; without a signature Windows cannot tell the two apart. And a user without administrator rights cannot use the program: the task would belong to the administrator who typed his password. He is told so at once, before Windows asks for a password.

## 6. Known gaps
* The answer within 2 s depends on the disk. On Windows Server 2022 at GitHub saving 24 MB took 1.1 to 2.4 s in the worst cases and reading it back up to 0.9 s (4.6 MB once 1.6 s, with 31 ms of processor time: waiting for the disk); 7 answers took more than 2 s, the longest 3.4 s. On Server 2025 saving took 0.07 to 0.8 s.
* Two users with a screen each at the same time, which only happens on servers, share one recording. If one logs off, the other's program notices within 10 s and starts it again; a freeze in between is lost.
* On a computer with 60,000 switches a second the memory reaches back only 6.4 s (measured). A freeze that has to wait longer than that for its look is then told without a cause.
* An answer after more than 2 s has three reasons. A row of freezes: those that come after the third look wait for the next one (one in 5 s). Three in a row are answered within 1.2 s (18 of 18 right); **ten in a row still miss the 2 s**, the slowest took 4.7 to 5.6 s in the last runs, all 20 right. A slow disk: see above. And a clock that was changed (1.4 s on Server 2022, 2.8 to 4.7 s on Server 2025, all right): the disk is at its limit then. Reading 24 MB took 3.9 s once, and in another run the same amount took 2.8 s to write without us having any part in it. Reading past the cache was no faster (14 to 54 ms against 18 to 47 ms), so it stays as it is.
* If eight other programs already record, ours cannot start; it says so.

## 7. Coming and going
| Decision | Why | |
| --- | --- | --- |
| After installing the page opens by itself: it says that we are watching now, where the icon is and that we are only heard from after a freeze | The icon alone is easily missed, new ones are hidden behind the arrow. Without a sign people start the file again and again. | [M] |
| A newer file asks once whether it may replace the older one; an older or equal one asks nothing and opens the page | Before, a second double-click always opened the page of the old program, so an update was impossible without removing it first. | [M] |
| A program that is running is moved to Windows\Temp and only that copy is deleted at the next start of Windows | Before, "remove" marked the file in Program Files for deletion at the next start, and Windows would have deleted a program that was installed again in the meantime. | [M] |
| Every user has his own task, settings and history. "Remove" removes all of them | Before, the second user took over the first one's task, and the program no longer started for him. | [M] |
| Only the program of the user who has the screen records. When Windows switches to another user, our recording ends, and begins again when the screen is ours | All of ours have the same name, and Windows allows only eight such recordings. Before, the second user's program ended the reports of the first one, whose program did not notice and heard nothing from Windows any more. Nobody needs a recording of a screen that nobody sees. | [M] |
| An entry in the Start menu | Whoever chose Quit had no way to start it again except the file he once downloaded. | [M] |

**Building the files of a release.** `crates/win/release.sh FOLDER` in Git Bash on Windows builds `hitchhound-x64.exe` or `hitchhound-arm64.exe` and `SHA256SUMS.txt`. The versions of Rust, of Microsoft's linker and of the Windows SDK are fixed in the script, the dependencies in Cargo.lock, and no folder of the computer gets into the file. The same source gives the same file: built twice in different folders on each of three computers, the x64 file was the same byte for byte on Windows Server 2022 and 2025, and the ARM file both times ([run](https://github.com/mxuende/hitchhound/actions/runs/52204901511)). With the linker each computer happened to have, the two differed. Whoever does not want to install anything copies the repository on GitHub and starts the workflow `release` there. It publishes nothing.

## 8. Still to be verified on real Windows
From an administrator prompt. "GitHub" = possible there, "PC" = needs a real computer with a screen and a person.

| Question | How | Where |
| --- | --- | --- |
| Films, calls and games with a controller count as somebody watching | `watch --log w.jsonl --seconds 40`, then `freeze.exe --film --every 12000 --count 2` without touching anything: `"state":"Quiet"` must not appear and both freezes must be there; then a real browser video and a real game | GitHub, PC |
| Ctrl+C and Ctrl+Break end `watch` and its recording | press it, then `logman query -ets` | PC |
| Driver names on Windows 11 24H2 and later (addresses need a [special right][drivers]) | `record --seconds 5 --out x.etl`, then `explain x.etl` and count `drivers` in the answer of `record` (0 = failed; 257 seen on Server 2025) | [W] for Server, PC for Windows 11 |
| Windows' own questions on the way of a new user: "protected your PC", the question for administrator rights | download the file with Edge, double-click it. GitHub's computers have the second one switched off; everything else on that way: workflow `newuser` | PC |
| It starts at log-on without asking, also for a second user | log off and on; then the same with another account | PC |
| The browser opened from the menu does not run as administrator, and the page opens at the right place | Task Manager, column "Elevated" | PC |
| First input after 5 minutes wakes the watcher; also touch and pen | `watch --log w.jsonl`, wait 6 minutes, move the mouse, look for `"state":"Busy"` | PC |
| Sleep and wake-up, fast start-up | sleep for a minute, open a program at once: a freeze in the first 10 s must stand in the history as "had just woken up", with its length after waking up, and `check` must still work | PC |
| Are 10 s after waking up right? | set `WAKING_MS` in `crates/win/src/logic.rs` to 0 and build; wake the computer up twenty times and freeze a window with a known cause 1, 3 and 8 s later. If every name is right, the time can be shorter | PC |

[modes]: https://github.com/MicrosoftDocs/win32/blob/docs/desktop-src/ETW/logging-mode-constants.md
[props]: https://github.com/MicrosoftDocs/sdk-api/blob/docs/sdk-api-src/content/evntrace/ns-evntrace-event_trace_properties.md
[flush]: https://github.com/MicrosoftDocs/sdk-api/blob/docs/sdk-api-src/content/evntrace/nf-evntrace-flushtracew.md
[control]: https://github.com/MicrosoftDocs/sdk-api/blob/docs/sdk-api-src/content/evntrace/nf-evntrace-controltracew.md
[system]: https://github.com/MicrosoftDocs/win32/blob/docs/desktop-src/ETW/configuring-and-starting-a-systemtraceprovider-session.md
[fileio]: https://github.com/MicrosoftDocs/win32/blob/docs/desktop-src/ETW/fileio.md
[image]: https://github.com/MicrosoftDocs/win32/blob/docs/desktop-src/ETW/image.md
[runlevel]: https://github.com/MicrosoftDocs/win32/blob/docs/desktop-src/TaskSchd/taskschedulerschema-runlevel-principaltype-element.md
[prio]: https://github.com/MicrosoftDocs/win32/blob/docs/desktop-src/TaskSchd/taskschedulerschema-priority-settingstype-element.md
[manifest]: https://github.com/repnz/etw-providers-docs/blob/master/Manifests-Win10-17134/Microsoft-Windows-Win32k.xml
[hung]: https://github.com/MicrosoftDocs/sdk-api/blob/docs/sdk-api-src/content/winuser/nf-winuser-ishungappwindow.md
[power]: https://github.com/MicrosoftDocs/sdk-api/blob/docs/sdk-api-src/content/powerbase/nf-powerbase-callntpowerinformation.md
[memstat]: https://github.com/MicrosoftDocs/sdk-api/blob/docs/sdk-api-src/content/sysinfoapi/ns-sysinfoapi-memorystatusex.md
[raw]: https://github.com/MicrosoftDocs/win32/blob/docs/desktop-src/inputdev/about-raw-input.md
[times]: https://github.com/MicrosoftDocs/sdk-api/blob/docs/sdk-api-src/content/processthreadsapi/nf-processthreadsapi-getthreadtimes.md
[drivers]: https://github.com/MicrosoftDocs/sdk-api/blob/docs/sdk-api-src/content/psapi/nf-psapi-enumdevicedrivers.md
