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
| 6 MB per processor, at least 24 MB, under 32 MB together with the second session | A look comes up to 6 s after a freeze began (see 2). Measured: 16 MB held 5.3 s, 24 MB held 9.5 s, both on 4 processors with everything busy (about 44,000 and 41,000 switches a second). A quiet computer: minutes. | [W] |
| 128 KB per buffer, 64 KB with more than 32 processors | [Microsoft][props] calls 64 to 128 KB large enough for a few MB a second and reserves at least two buffers per processor. | [D] |
| Whole only where every processor is | Every processor fills buffers of its own. When the ring has gone round, a busy one has lost its beginning while a quiet one still has it. A freeze that begins before the last processor's beginning is answered with "not sure". Events Windows could not record count only if they were lost since the look before. | [M] |
| Saved with `ControlTrace(FLUSH)` and a file name; if that fails, with `UPDATE` | Both ways are documented ([FlushTrace][flush], [ControlTrace][control]). FLUSH worked every time, 2 to 40 ms for the call. An UPDATE must repeat EnableFlags, otherwise Windows switches the recording off. An error code means a torn file, which is deleted unread. Nothing is saved when the disk has less than 64 MB to spare. | FLUSH [W], UPDATE [D] |
| Recorded: switches, wake-ups (ReadyThread), disk start and end, hard page faults, driver routines (DPC, interrupts), start and end of processes and threads | What the engine needs to follow a wait. | [W] |
| **Not** recorded: file names, loaded modules, hardware description | The names of files that are already open are written only [when a recording ends][fileio]; ours goes on, so a look would never contain them. The list of loaded modules is written [when it starts][image], and the ring overwrites it. We ask Windows for processes, threads and drivers at the moment of the look instead. | [D] |
| If another tool ends one of our two sessions, it is started again: at once for the reports (Windows wakes our reader), within 10 s for the ring while somebody is there | Otherwise freezes would be missed until the next restart of the computer. | [?] |
| A recording left over from a crash is stopped and started again under the same fixed name | Windows allows only [eight][system] such recordings on a computer, so they must never pile up. | [?] |
| Every snapshot gets a new folder that only administrators can open; both are deleted after reading. Folders of copies that were killed are deleted at the next start and before every look | It shows what every program did. [Trace files take over the rights of their folder][props]. | [M] |

**Administrator rights.** Windows lets only administrators record what all programs do. The program explains this once, asks once, copies itself to Program Files and adds a scheduled task ([highest rights][runlevel], normal [priority][prio] 5; the default 7 would also slow down our disk access). The task may only point to a file that normal users cannot change, otherwise any program could use it to become administrator. Web pages are opened through Explorer, so that the browser does not run as administrator. No driver, nothing is injected into other programs, no global hook. [M]

## 2. Noticing a freeze

Compared on real Windows, 600 ms freezes, first full run:

| | Windows' own report (Win32k event 38) | Asking the window (`SendMessageTimeout`) |
| --- | --- | --- |
| Noticed | 6 of 6 | 3 of 3 with mouse movement; without anybody there it does not ask |
| Length reported | 593 to 609 ms of 600 | 365, 405 and 598 ms of 600: only from the moment of the question |
| Verdict after the end | 1.1 to 1.2 s | 0.3 s |
| Cost for the watched program | none while it answers | woken 4 times a second |
| Cost for us | none until something happens | a timer |

So the program uses Windows' own report. Asking exists only for comparison (`--detector ask`). When both notice the same freeze the longer time counts.

* The report comes from the provider Microsoft-Windows-Win32k, keyword UIUnresponsiveness. It is **not documented by Microsoft**; the layout is from the [provider's manifest][manifest]. It is written by the frozen thread when it comes back. That it needs no mouse or keyboard input is [W]. That it begins at about 200 ms is from secondary sources only [?].
* A window that never comes back sends no report. So once a second, while somebody is there, we ask Windows ([IsHungAppWindow][hung], after 5 s; it asks nothing of the window). The look happens then, because the beginning is where the cause is; when the window comes back only the length is corrected. [M] [?]
* The whole desktop stopping: a thread of ours with high priority wakes ten times a second while somebody is there. If it wakes 200 ms late, so did everybody. [M]
* Nobody there for 6 s: no heartbeat. For 5 minutes: nothing at all until the next input, which [raw input][raw] reports once and is then switched off again; we never look at what was typed. 0 wake-ups in 60 s. [W]; that the first input wakes it again [M]

**Left out on purpose:** programs younger than 10 s (loading), windows not in front, programs held by a debugger, the first 10 s after sleep, freezes nobody was there to feel. Full-screen games are not treated specially yet.

**Limits.** At most one look in 10 s, and the more looks in an hour, the longer a freeze must be for the next one. At most 3 notes a day, only for freezes of 0.4 s or more, none when unsure, none twice for the same culprit on a day. All freezes that were looked at are in the history.

## 3. Reading and judging
A second process of our own at low priority reads the file, answers and ends. So all its memory goes back to Windows, and a damaged file cannot take the main program down with it. If it crashes, the recording goes on. [M]

## 4. What it costs

`cost` and `slowdown` measure this; the numbers are in [RESULTS.md](RESULTS.md).
* Honest limit: recording costs time at **every** switch between threads. A job that does nothing but hand over (750,000 times a second) became **16% slower** (standard error 6, 20 pairs). An earlier figure of 7% was measured with a job that mostly did not reach Windows at all and is worthless. Real programs are far below that rate, but the cost is not zero.
* C2 is measured with a fixed piece of work of 0.1 s that keeps all processors busy, in pairs with and without recording, in the order AB BA. No pair is thrown out. The program says "not measured well enough" when the error bar is too wide, instead of passing.
* C1 on a busy computer has not been measured yet: `cost --seconds 60 --always --load`.

## 5. Known gaps
* Two people logged in at the same time share one recording. If one logs off, the other's program notices at its next look and starts again; that one freeze is lost.
* A freeze that changes its cause after 6 s is explained by its beginning.
* If eight other programs already record, ours cannot start; it says so.

## 6. Still to be verified on real Windows
From an administrator prompt. "GitHub" = possible there, "PC" = needs a real computer with a screen and a person.

| Question | How | Where |
| --- | --- | --- |
| Where do Windows' own reports begin? | `watch --log w.jsonl --seconds 60 --no-limit`, then `freeze.exe --ms 150 --count 3`, the same with 200 and 250. Look for `"by":"win32k"`, also in lines with `"t":"skip"` | GitHub |
| A freeze over 5 s: look while it hangs, length corrected after | the same with `freeze.exe --ms 8000 --every 12000 --count 1 --input`; expect one `"by":"hung"` and one `"t":"came back"` with about 8000 ms. Is Windows' grey stand-in window handled? | GitHub, PC |
| C1 on a busy computer | `cost --seconds 60 --always --load` | GitHub |
| C2 | `slowdown --pairs 200` | GitHub |
| A recording left behind by a kill | `watch --seconds 60`, then `taskkill /F /IM lagcam.exe`, `logman query -ets` (one is left), `check` (must say ok), `logman query -ets` (none is left) | GitHub |
| Another tool ends our sessions | `watch --log w.jsonl --seconds 60 --always`, then `logman stop "LagCam Test Delays" -ets` and `logman stop "LagCam Test Recorder" -ets`; expect a line "started again" for each and a freeze after that to be noticed | GitHub |
| Lost events | the same with `--ring-kb 64 --buffer-kb 4`: no certain verdict may come out | GitHub |
| Ctrl+C and Ctrl+Break end `watch` and its recording | press it, then `logman query -ets` | PC |
| Ring full of old events after a look: does the next look still go back far enough? | two freezes 15 s apart, compare `"recording":{"seconds"}` | GitHub |
| Driver names on Windows 11 24H2 and later (addresses need a [special right][drivers]) | `record --seconds 5 --out x.etl`, then `explain x.etl` and count `drivers` in the answer of `record` (0 = failed; 257 seen on Server 2025) | [W] for Server, PC for Windows 11 |
| Install asks once, starts at log-on without asking, uninstall leaves nothing | start the program, log off and on, `lagcam.exe uninstall`; then no task, no folder in Program Files after a restart, no folder in %LOCALAPPDATA% | PC |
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
[raw]: https://github.com/MicrosoftDocs/win32/blob/docs/desktop-src/inputdev/about-raw-input.md
[drivers]: https://github.com/MicrosoftDocs/sdk-api/blob/docs/sdk-api-src/content/psapi/nf-psapi-enumdevicedrivers.md
