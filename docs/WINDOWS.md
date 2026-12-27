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
| A full disk does not stop us. A look needs its own size (24 MB) and leaves at least 10 MB. For the time when there is less we keep an empty file of 24 MB, made while more than 256 MB are free; it gives its place to the recording and is made again afterwards | A full disk is one of the main reasons to ask why a computer is slow, and in the first contest with people drawn by lot 165 of 290 doubts were empty because of it: we refused below 88 MB. If the file is missing too, nothing is written. Then a freeze is "itself" only if the window's thread was on a processor for 90% of it by its own [processor time][times], and "not sure" with the reason otherwise. | [M], rules tested; real Windows to follow |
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

**Left out on purpose:** windows not in front, programs held by a debugger, the first 10 s after sleep, freezes nobody was there to feel. Each of them leaves a line `skip` with the reason in the log. Full-screen games are not treated specially yet.

**Limits.** One look in 5 s, of which three may come close together (30 in an hour at most); after every ten looks in an hour a freeze must be twice as long for the next one. Freezes often come in a row: the first is looked at at once; the second look waits up to 1 s for others, as long as the answer can still be there within 2 s, and explains everything until then, up to 16 freezes. Three freezes in a row are all answered within 2 s, of ten in a row some still wait longer (see 6). At most 3 notes a day, only for freezes of 0.4 s or more, none when unsure, none twice for the same culprit on a day. A note waits until mouse and keyboard have rested for 2 s, for a minute at most: after a freeze people go on typing at once, and 9 of 26 notes came right into it. All freezes that were looked at are in the history.

## 3. Reading and judging
A second process of our own at low priority reads the file, answers and ends. So all its memory goes back to Windows, and a damaged file cannot take the main program down with it. If it crashes, the recording goes on, and the freeze is told as "not sure" (tried with 24 kills). [W]
It starts with low priority. If it is not done after 0.3 s, the computer is busy and it gets normal priority: before, a verdict took 15 to 30 s on a fully busy computer, now 0.7 to 1.0 s. [W]

**Memory.** Programs that wait for the disk because memory is full are slowed by somebody they never meet. So we note three things, always in moments when we are awake anyway. At every heartbeat (0.1 s): how much memory is free ([GlobalMemoryStatusEx][memstat], what "can be immediately reused"). Once a minute while somebody is there: how much each program has; the last two notes are kept. At a look: the same list again. The reading process gets them in a text file beside the recording. Not over a pipe: if it starved on a full computer, we would hang with it. If the memory in use grew much more than all programs in the list together, somebody we cannot see took it, and nobody is named. On real Windows a note takes 1.4 ms, and in the probe run the list and the memory in use agree to within 6 MB. [W]; that it names the right one when memory is short is not proven

**A closer look.** If the window in front has not answered for 0.3 s, a few seconds of stacks and refused files are recorded about it while it still hangs ([how and with what results](ETL.md)). A second process of ours (1.3 MB, asleep) stays from then on and ends our recordings if we are killed. There is no closer look while we rest (30 s without input). Tested alone on real Windows; inside the whole program it was there for 7 of the 10 freezes of [a probe run](https://github.com/mxuende/hitchhound/actions/runs/52129594570) and nothing broke; planted causes are to follow.

## 4. What it costs

`cost` and `slowdown` measure this; the numbers are in [RESULTS.md](RESULTS.md).
* C2, the slowdown of a computer that is busy on all processors, seven of ten planned runs of 100 pairs, the last one 300, on different machines (Windows Server 2025, 4 processors): -0.14%, 0.26%, 0.43%, 1.45%, 0.86%, 0.43% and 0.34% (2 x standard error 0.45, 0.63, 0.51, 0.73, 0.83, 0.30, 1.13). Mean 0.52%. **Not proven yet:** the runs differ more from each other than their errors allow, so the machines differ, or the error is larger than it looks. The number of pairs and runs was fixed beforehand, and every run counts. A fixed piece of work, in pairs with and without recording, in the order AB BA; no pair is thrown out. The program says "not measured well enough" when the error is too large, instead of passing.
* Honest limit: recording costs about 0.1 millionth of a second at **every** switch between threads. A job that does nothing but hand over became **7.2% slower** at 740,000 hand-overs a second (standard error 0.4) and 14.5% at 1,240,000 (standard error 4.3); one that does nothing but send single bytes over the computer's own network 8.5% and 4.4% (standard errors 3.0 and 4.7). Real programs are far below that rate, but the cost is not zero. Without the clock and network events the busy computer was not faster (0.22% and 0.65%, errors 0.17 and 0.23).
* C1: 0.0000% of one core with nobody there and no wake-up in 60 s; on a fully busy computer with everything always on 0.038%, 0.056% and 0.081% in three runs with five questions a second. The memory note takes 1.3 to 1.4 ms once a minute, 0.002%.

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
Ten freezes in 12 s, Windows Server 2025, one run ([log](https://github.com/mxuende/hitchhound/actions/workflows/cost.yml)). "Before": pieces of 128 KB, two looks at once, then one in 10 s. "Now": 1024 KB, three looks, then one in 5 s. Another program reads 4 KB again and again; a window draws 60 pictures a second.

| | looks | all readings over 20 ms together | longest reading | late pictures |
| --- | --- | --- | --- | --- |
| quiet disk, nobody looks | 0 | 107 ms | 84 ms | 0 of 720 |
| quiet disk, before | 3, 3 | 1328, 1345 ms | 353, 375 ms | 0 |
| quiet disk, now | 5, 5 | 771, 860 ms | 100, 104 ms | 0 |
| flooded disk, nobody looks | 0 | 1325 ms | 38 ms | 0 |
| flooded disk, before | 3, 3 | 2535, 5277 ms | 368, 1438 ms | 0 |
| flooded disk, now | 5, 5 | 2084, 2425 ms | 160, 159 ms | 0 |

So more looks cost less than fewer did before, but more than none.

## 5. Security of the administrator part
The program runs with administrator rights, so the question is what an ordinary program of the same user could make it do.

| Way | What we do | |
| --- | --- | --- |
| Exchange the program the task starts | It lies in Program Files, where only administrators write. The task belongs to one user by his number (SID), not by a name that could be given away. | [M] |
| Put a library beside our .exe | Libraries come only from System32: the linker setting `/DEPENDENTLOADFLAG:0x800` and `SetDefaultDllDirectories` at the start; `check` fails if one from elsewhere is loaded. | [M] |
| Lead our settings, history or page to another file by a link | They no longer lie in %LOCALAPPDATA%, but in `Program Files\Hitchhound\data\<SID>`: the user may read them, only administrators write. | [M] |
| Put a folder with one of our names into Windows\Temp, or a link in place of one, so that we delete something else | A leftover is deleted only if it is a real folder (no link) that belongs to Administrators or SYSTEM, and then only files of ours directly in it. In Wine a link to another folder and a foreign folder stayed untouched. | [M] |
| Read our recording, which shows what every program does | It lies in a new folder that only administrators can open, and is deleted after reading. | [W] |
| Make us start something | The browser and the settings are opened through Explorer, with the user's rights. We take no commands from other programs except "show the page". | [M] |

What remains: whoever can exchange the .exe in the Downloads folder before it is started the first time gets the administrator rights the user grants it; without a signature Windows cannot tell the two apart. And a user without administrator rights cannot use the program: the task would belong to the administrator who typed his password.

## 6. Known gaps
* The answer within 2 s depends on the disk. On Windows Server 2022 at GitHub saving 24 MB took 1.1 to 2.4 s in the worst cases and reading it back up to 0.9 s (4.6 MB once 1.6 s, with 31 ms of processor time: waiting for the disk); 7 answers took more than 2 s, the longest 3.4 s. On Server 2025 saving took 0.07 to 0.8 s.
* Two people logged in at the same time share one recording. If one logs off, the other's program notices at its next look and starts again; that one freeze is lost.
* On a computer with 60,000 switches a second the memory reaches back only 6.4 s (measured). A freeze that has to wait longer than that for its look is then told without a cause.
* An answer after more than 2 s has had three reasons so far. A row of freezes: those that come after the third look wait for the next one (one in 5 s). With the earlier limit (two looks, one in 10 s) three in a row were answered within 1.2 s on real Windows (18 of 18 right), and of ten in a row the last ones after up to 8.2 s (37 right, 5 not sure, 0 wrong). With the present limit it should be about 5 s at worst, calculated, not measured. **Ten in a row still miss the 2 s.** A slow disk: see above. And a clock that was changed looked like a third one (5.4 s once), but 4.6 s of that were spent on opening and reading our own file. It happens again and again after a changed clock (2.5 to 4.2 s, all answers right), although reading back takes only 20 to 30 ms on a flooded disk. The cause is not known yet.
* If eight other programs already record, ours cannot start; it says so.

## 7. Still to be verified on real Windows
From an administrator prompt. "GitHub" = possible there, "PC" = needs a real computer with a screen and a person.

| Question | How | Where |
| --- | --- | --- |
| Films, calls and games with a controller count as somebody watching | `watch --log w.jsonl --seconds 40`, then `freeze.exe --film --every 12000 --count 2` without touching anything: `"state":"Quiet"` must not appear and both freezes must be there; then a real browser video and a real game | GitHub, PC |
| Ctrl+C and Ctrl+Break end `watch` and its recording | press it, then `logman query -ets` | PC |
| Driver names on Windows 11 24H2 and later (addresses need a [special right][drivers]) | `record --seconds 5 --out x.etl`, then `explain x.etl` and count `drivers` in the answer of `record` (0 = failed; 257 seen on Server 2025) | [W] for Server, PC for Windows 11 |
| Install asks once, starts at log-on without asking, uninstall leaves nothing | start the program, log off and on, `lagcam.exe uninstall`; then no task, no folder in Program Files after a restart, nothing left in Program Files | PC |
| The browser opened from the menu does not run as administrator, and the page opens at the right place | Task Manager, column "Elevated" | PC |
| First input after 5 minutes wakes the watcher; also touch and pen | `watch --log w.jsonl`, wait 6 minutes, move the mouse, look for `"state":"Busy"` | PC |
| Sleep and wake-up, fast start-up | sleep for a minute; no freeze may be reported for the first 10 s, and `check` must still work | PC |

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
