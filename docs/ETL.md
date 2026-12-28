# Reading Windows recordings (.etl)

`crates/etl` turns a Windows recording into the `Trace` that the engine works on. It is plain Rust without
dependencies and runs on Linux and Windows. This page says how the files are built, and for every part whether it was
checked against real recordings or only against files we made ourselves.

    etlinfo file.etl                    what is in it (cargo build --release -p lagcam-etl --example etlinfo)
    etlinfo file.etl --check            is it consistent?
    etlinfo file.etl --waits=12,34      how the waits of these threads ended
    etlinfo file.etl --rounds=list.txt  the same for the known waits that examples/waits.rs makes

The words in the last column:

- **real**: seen in real recordings, and the result agrees with an independent source (see "How it was checked").
- **seen**: read from real recordings without contradictions, but there was nothing to compare with.
- **own**: only tested with files that `crates/etl/tests/builder` makes. The builder follows this page, so if the page
  is wrong, both are wrong.

## The file

A file is a row of buffers. Each starts with 72 bytes (WMI_BUFFER_HEADER); numbers are little-endian.

| at | what | |
|---|---|---|
| 0 | size of the buffer in the file | real |
| 4, 8 | two more fill levels, used when the one at 48 is empty; the one at 8 may be larger than the buffer | own |
| 24 | running number, given when Windows begins the buffer, counted over all processors | real (14 files) |
| 40 | processor: 16 bits if flag 0x20 is set, otherwise 8 bits | real / 8 bits: seen |
| 48 | bytes in use, these 72 included; in a compressed buffer: after unpacking | real |
| 52 | flags: 2 and 4 = something was lost, 0x20 = 16-bit processor number, 0x40 = compressed | real / lost: own |
| 54 | kind of buffer, 4 = the one with the file header | real |

- Behind the last event the buffer is filled with 0xFF or 0.
- Compressed buffers: everything after the 72 bytes is packed with plain LZ77 (Microsoft's MS-XCA, section 2.4).
  Supported. **seen** (PresentMon's test recordings are packed like this; all their switches fit together)
- Buffers of different processors overlap in time, and a memory ring is written out in no useful order. The reader
  sorts them by their first event and merges. **real**
- The same buffer twice (same number, processor and first event): the fuller one is used. **own**
- Space that was taken but not filled when a ring was saved: the hole is stepped over, and an event that is older than
  its buffer is dropped as a leftover. Both count as lost. In 1.2 million real events time never ran backwards inside
  a buffer. **own**
- Damaged headers: the reader looks for the next buffer. What is left out is counted. **own**

## Events

Every event starts on a multiple of 8. The third byte tells the kind of header, the fourth is 0xC0.

| kind | header | size | thread | time | |
|---|---|---|---|---|---|
| 1, 2 | system | 32 | at 8 | at 16 | real |
| 3, 4 | compact | 24 | at 8 | at 16 | real |
| 16, 17 | perfinfo | 16 | none | at 8 | real |
| 10, 20 | full, with the provider's GUID at 24 | 48 | at 8 | at 16 | real |
| 11, 21 | instance | 56 | at 8 | at 16 | own |
| 18, 19 | EVENT_HEADER, GUID at 24, number at 40 | 80 | at 8 | at 16 | seen |

- The first number is for 32-bit pointers, the second for 64-bit. 32-bit is only checked for process events; switches,
  wake-ups and disk requests from a 32-bit Windows are **own**.
- System, compact and perfinfo headers have the size at 4 and the event at 6: type in the low byte, group in the high
  byte. The others have the size at 0.
- 0x90 instead of 0xC0 is a debug message. It is stepped over.

The first event of a file is the file header: pointer size at 44, lost events at 48, processor speed at 52. After two
pointers and a time zone (from 248, or 240 with 32-bit pointers): clock frequency at +8, kind of clock at +24, lost
buffers at +28. **real** for the performance counter (kind 1). Kinds 2 (system time) and 3 (processor cycles) are
**own**. Without this event the clock is taken as 10 MHz. Time 0 of the trace is the earliest time in the file.

## Which event becomes what

| event | becomes | |
|---|---|---|
| 0x0524 context switch | `Switch` | real |
| 0x0532 ready thread | `Wake`, see below | real / by whom: see below |
| 0x010A, 0B, 0E disk read, write, flush | `IoDone`, and fills in the start | real |
| 0x010C, 0D, 0F the same, started | `IoStart`, paired by the address of the request | real |
| 0x0220 hard page fault | `HardFault` | real |
| 0x0301-04 process start, end, lists | name, path, parent | real |
| 0x0501-04 thread start, end, lists; 0x0548 name | thread and its process | real / name: seen |
| 0x0400, 20, 23, 24 file names; 0x0440 opened | names for disk requests and page faults | real / 0x0440: seen |
| 0x0F42, 44, 45 deferred routines; 0x0F43, 0x0F32 interrupts | `Driver` | real recordings from GitHub's Windows machines; every driver found by name |
| 0x0F50, 51, 54, 69 timers: a round of expiry begins, a timer ran out, a thread sets the timer of its own wait, a newer timer ran out | who ended a wait | real, see the table below |
| 0x060B, 0x061B TCP and 0x080B, 0x081B UDP data received, with the process | who ended a wait | real, see the table below |
| 0x030A, 0x1402-04 program files and drivers | path of a program, address range of a driver | real |

Note 0x030A: the kernel files "image loaded" under processes, not under images.

Things to know when using the trace:

- A disk request that never finished has `dev` = `DEV_UNKNOWN` and 0 bytes, because Windows tells both only at the end.
- If the start of a request was not recorded, it is worked out from the response time.
- Names of files are Windows' device paths (`\Device\HarddiskVolume3\...`), not `C:\...`.
- A driver that cannot be found has the name "". A thread that is not known is 0. Few threads have a name.
- Windows gives the number of an ended thread or program to a new one. In the trace the newest owner keeps it, earlier
  ones get numbers from 0x8000_0001 on. The border is the start event in the file; what the caller knows from
  elsewhere (`Known`) never overrules the file. `Recording::thread_at(number, time)` gives the number in the trace.
- `started` = when a program was started. A start in the recording counts first. 0 ("it was there before") is said only
  if the program is in the list at the beginning, or if nothing at all is missing and no start was seen. In a ring that has
  gone round, everything from before `whole_from` is left out, because the number may have a new owner since. Windows
  still knows the start of programs that live (`Known::born`): measured against the start events of 120 programs on Server
  2022, Server 2025 and Windows 11 on ARM it is 0.3 to 14.8 ms too early, never too late, and does not move when
  somebody sets the clock (run 52241820298). The reader counts it as up to 20 ms too early. What nobody knows is missing.
- `lost` = what Windows says it lost + damaged places + events that were too short + switches whose old thread is not
  the one that was running (then something before them is missing) + gaps in the running numbers of the buffers.
  One sort of gap is no loss: when a ring has gone round, the oldest buffers are gone, while a quiet processor may still
  hold an old one. Then `Recording::whole_from` says from when on every processor is there; nothing before that
  can be judged.
- The process event does not hold the program's real name: Windows writes only the low byte of every UTF-16 unit and
  stops at the first zero. A Chinese name becomes nonsense, sometimes nonsense that looks like English. The reader takes
  the full name from the command line, the loaded program file or `Known`, and only if its low bytes agree. If none
  does, the name is "", never a wrong one. Checked with files built for it (Chinese, emoji, spaces, dots, 200
  characters).
- Names of more than 14 characters are written whole, but in the old code page of the computer (seen on Server 2022,
  2025 and Windows 11 on ARM: `“` is the byte 93, a Chinese character is `?`). So there the English letters must agree
  and every other character may be one to three bytes of any kind. Checked with files built for a western, a Chinese and
  a UTF-8 code page; on a real Windows only the western one.

### Why a thread stopped

| Windows says | becomes |
|---|---|
| state 1, 2, 3, 7 (ready, running, standby), or reason 30-33, 38 (quantum end, preempted, ...) | `Runnable` |
| state 4, reason 22 | `Exited` |
| reason 4, 11 (delay) | `Sleep` |
| reason 2, 9, 39 (page in) | `PageIn` |
| reason 0, 7 (executive) | `Io` if one of the thread's own disk requests ended during the wait or is still open, otherwise `Object` |
| reason 15, 16 (a queue, a message from whoever asks) | `Queue`: waits for work |
| reason 17 (the answer to a message) | `Reply` |
| reason 13 (a message of its windows, the answer of another window) | `Window` |
| reason 27, 28, 34 (resource, push lock, fast mutex) | `Lock` |
| reason 8 (free page), but only if a program waits, not a thread of System | `NoMemory` |
| reason 6, 14, 20, 21, 25, 26, 29, 35-37, 40-42 (request, keyed event, mutex, ...) | `Object` |
| the rest | `Unknown` |

The numbers are Microsoft's KTHREAD_STATE and KWAIT_REASON. This is only the first guess; how the wait ended can
correct it:

- The kernel gives reading from a pipe the same reason (4) as a sleep. A `Sleep` that a thread or a driver ended
  becomes `Object`.
- A wait for a timer object is a `Sleep` too. Rust's `thread::sleep` works that way.
- A wait that ended with the thread's own disk request is `Io`, whatever its reason was.
- A `Queue`, `Reply` or `Window` whose time limit ran out stays what it is: whoever asked somebody did not want to sleep.

What the reasons are worth was counted on Server 2022 and Server 2025 (`examples/reasons.rs`, workflow `waits`, job
`reasons`, run 52239840279; 20 situations of 4 seconds on each, the one without memory 30 seconds):

| reason | when it appears | who ends it |
|---|---|---|
| 8, free page | on a healthy computer all the time, but only in resting threads of System (38 of 38 situations). In programs 0 times there, and 679 and 1150 times while another thread of the program ate all memory | System, other threads, the clock |
| 1, free page | never | |
| 24, processor ration | never as a wait. A program that may use 10% of the computer (hard limit) is *ready* and gets no processor for up to 376 ms at a time, 2.4 of 4 seconds, while others are free. With a weight instead of a limit it is not held back while a processor is free | |
| 27, 28, 34, locks of Windows' core | 524 000 of 526 000 while eight threads work with the same files (two machines). On a healthy computer up to 5000 in 4 seconds, together less than 0.3 s, the longest 63 ms | a thread, in all but 5 of about 524 000 waits; never the clock |
| 29, 35 | never | |
| 13, window | `SendMessage` to a window of another program, `GetMessage` | a thread, 505 of 505 |

### Who ended the wait

The ready event says whether it came from interrupt context (flag 1). If not, the waker is the thread that was running
on that processor. From interrupt context, only a sign in the recording counts. The reader looks at what the same
processor recorded since its last switch or the end of its last routine:

| sign | becomes |
|---|---|
| the timer that this thread had set for its own wait ran out | `Timer`: a time limit was reached, and what the thread waited for had not come |
| a timer object ran out, and no driver routine was running | `Timer`, and the wait is a `Sleep` |
| within 0.1 ms, data from another computer arrived for the program of the thread, or its connection was accepted, *and* Windows raised the priority of the woken thread by two | `Network` |
| within 0.1 ms, a disk request of that program ended | `Driver("disk.sys")`: the disk |
| a deferred routine of a driver was running (it is recorded when it ends, so the reader looks back) | `Driver(its file)` |
| a timer routine of Windows' core was running | `Timer` |
| anything else | `Interrupt`: not known |

The network and disk signs also count when a thread of the System process woke the program: some Windows versions
deliver network data that way.

The second half of the network sign was added when we looked for a program that loads something without pause while
another of its threads waits for something else. Data that arrived was then no proof: 31 of 4048 sleeps and time
limits ended by chance within 0.1 ms after data, in the same routine, and were called the network (24 in run 52238699304,
7 in run 52239840279). Windows itself knows
better: it raises the woken thread by 2 if a network driver has finished its request, by 1 after a disk, by 0 if the clock
ended the wait (run 52239840279, both servers):

| the thread waited for | waits | raised by | called the network, before / now |
|---|---|---|---|
| a server far away, in the same or another program that loads | 466 answers with data | 2, all of them | 466 / 466 |
| the disk, while data arrives | 62 844 | 1, all but 6 (those: by a thread) | 0 / 0 |
| a lock, while data arrives | 3 030 | 1 | 0 / 0 |
| the clock (a sleep, a time limit), while data arrives | 2 694 | 0 | 7 / 0 |
| the window of another program, while data arrives | 229 | 2, by a thread | 0 / 0 |

With the new rule all 780 planted answers from the network are still found, and none of 4944 other waits is called the
network (run 52242289117, six machines). What a program sends to another one on the same computer is never the network.

Nothing is concluded from the absence of a sign. An earlier version did ("no routine, so it was the clock") and was
wrong for 15 of 20 answers from the network.

A blocking `recv` waits in two slices: one tick of the clock at most (16 ms), then, some 10 microseconds later, as long
as it takes. The reader gives the first slice the cause of the second. If there are more than two rounds, a program is
asking again and again by its own choice, and they stay `Timer`.

Checked on real Windows with waits whose cause we planted ourselves (`examples/waits.rs`, workflow `waits`): six
machines (Server 2022, Server 2025 and Windows 11 on ARM, two each), 20 rounds of most kinds, once quiet and once with
every processor busy, no event lost.

| planted | rounds | what the reader says |
|---|---|---|
| `Sleep`, `thread::sleep` | 480 | all a `Sleep` ended by the clock |
| waiting with a limit of 1, 5, 15, 16, 50, 300 or 2000 ms that runs out | 1284 | all ended by the clock |
| a condition variable with a limit | 240 | all ended by the clock |
| an answer from github.com, plain or through a completion port | 540 | all the network |
| a name looked up over UDP | 240 | all the network |
| disk: read, read through a completion port, flush | 720 | 718 the disk, 2 `vmbus.sys` (the driver that carries the disk on these machines) |
| lock, event, pipe, from the same program and from another | 960 | all the right thread's program |
| an https answer through WinHTTP | 240 | all a thread of the same program: WinHTTP has threads of its own there |
| data from the same program over localhost, after 0 or 300 ms | 300 | 253 the right program, 47 did not have to wait |
| the same after 5 ms, TCP and UDP | 480 | 394 the right program, 86 the clock |
| `SetTimer` and `GetMessage` | 240 | all a thread of csrss.exe: Windows delivers these messages from there |

The 86: the first slice of `recv` ran out before the data came or just as it did, and the thread did not have to wait
again. The clock did end that wait, but it was no decision to sleep. It concerns at most 16 ms.

## How it was checked

`LAGCAM_ETL_SAMPLES=folder cargo test --release -p lagcam-etl -- --nocapture`. Without the variable the sample tests
say SKIPPED and check nothing. The files are too large for this repository; put these into the folder, unpacked:

| from | what |
|---|---|
| github.com/microsoft/perfview, test inputs of TraceEvent, each in its own folder with its baseline as `baseline.txt` | disk, page faults, processes, threads |
| github.com/GameTechDev/PresentMon, `Tests/Gold`, test_case_0 and 3 | compressed; context switches |
| github.com/Siemens-Healthineers/ETWAnalyzer, test data, the "SRV" recording of 2020-07-17 | everything except interrupts |
| github.com/google/sawbuck, test data `process_data_32_*` | 32-bit |
| github.com/airbus-cert/etl-parser, samples | start-up and shutdown of Windows |

| compared with | result |
|---|---|
| the counts of Microsoft's TraceEvent library in 9 recordings | 154 of 154 equal |
| single events as that library prints them: time, thread, size, duration, file | 251 of 251 found in our trace |
| disk time of one server recording from Microsoft's TraceProcessor library, as ETWAnalyzer's tests have it | read, write and flush equal to the microsecond; same process and threads for one file |
| the process list that sawbuck's tests expect (32-bit) | equal |
| Windows' own `tracerpt`, on two fresh recordings of a real Windows (GitHub's machine) | context switches 15 533 and 13 214, wake-ups 10 051 and 8 903: equal |
| rules that hold for any recording (`tests/sanity`), 371 725 switches of three recordings | the old thread is always the one that was running, no thread runs on two processors |

One difference is open: in one of Microsoft's recordings we count more sampling events (PerfInfo/Sample) than its list
says. The reader does not use these events.

Damage: a test cuts, flips and overwrites bytes in 1000 files (more with `LAGCAM_ETL_ROUNDS`) and demands that nothing
crashes and that no more comes out than can be in the file.

Speed and memory, measured with nothing else running (release build, each file read three times):

| file | read in | memory of the program |
|---|---|---|
| 110 MB, real | 58 to 62 ms and 69 to 83 ms (two files) | 1.0 to 1.1 times the file |
| 90 MB, real | 88 to 132 ms | 1.2 times |
| 32 MB, built with the shortest events only, 1.13 million of them | 108 ms | 79 MB, 2.5 times |

For real files the time depends on how many events the reader uses, not on the size.

## Which DLL inside a frozen program holds it up? An experiment

Built in since, see [the closer look](#the-closer-look-as-it-is-built-in). `examples/stacks.rs` (workflow `waits`, job `stacks`) plants DLLs in a program with a window and lets
it freeze for 1.2 seconds. Once a freeze has lasted 300 ms, extra recording is switched on, and off again when the
window answers.

What was compared:

- **recorded stacks**: Windows adds the stack to every context switch and to 1000 samples a second. A thread that comes
  back from a wait brings the stack of the whole wait, even if the wait began before the recording of stacks was
  switched on. Between two switches a thread cannot have been anywhere else.
- **stacks of wake-ups**: they show who woke the thread, not what it waited for. No use here.
- **looking from outside**: pause the thread, read its stack, let it go on.

An address becomes a file with one question to Windows (`GetMappedFileName`), about 0.7 ms for everything one run
needs. The file that counts is the innermost one that is not a part of Windows. Files of Windows are recognised by
their owner (Windows' own installer), so a foreign file in System32 is still foreign. A DLL in the folder of the program belongs
to the program. A DLL is named if it had the thread for at least 60% of the freeze, and if the wait was not ended by a
thread of the same program that was busy with something else.

Results on Server 2022, Server 2025 and Windows 11 on ARM, quiet and with every processor busy, and with a 32-bit
program on the first two. 5 rounds of each case, 822 freezes in all:

| | right | not sure | wrong |
|---|---|---|---|
| a planted DLL is the reason (it sleeps, computes, waits for a server, has a busy thread, was brought in by a hook, sits in System32) | 270 | 0 | 0 |
| no DLL is the reason (also: a DLL is only loaded, only passes the call on, or waits for the program's own thread) | 526 | 26 | 0 |

All 26 are one case: the program sleeps for 60% of the freeze and the DLL for 40%. An earlier run had 5 wrong answers of
830. The evaluation had mistaken a reused thread number for the old thread; the numbers above are from after that was fixed.

From outside, on 64-bit: 260 of 300 right, 23 wrong, because it sees only the one thread. If a DLL is not named when a
thread of the same program ended the wait, it is 240 right, 57 not sure and 3 wrong. On a busy computer it once held the thread for 203 ms, because Windows gave our program no processor in between. If our program died at that
moment, the thread would stay paused for good. We should not do this.

What the stack also tells is the call, from the names Windows' ntdll.dll exports:

| looks the same in the switches | the stack says |
|---|---|
| sleeping / waiting for a server that does not answer | `NtDelayExecution` / `NtWaitForSingleObject` through mswsock.dll and ws2_32.dll: told apart every time |
| trying a locked file again and again / only pausing | both `NtDelayExecution`; the file events tell them apart: 18 refused opens with the name of the file per freeze, against none |
| a helper computes for us / is busy for somebody else | both `NtReadFile`: not told apart |

Cost while it is on, nothing otherwise: switching on takes 0.02 to 0.03 ms (0.8 at most), off 0.1 ms (up to 156 ms on a busy computer).
Each context switch costs 20 to 47 microseconds more on 64-bit Windows and 3 on ARM. The computers at rest had 300 to
2200 switches a second, which makes 0.1 to 5% of one processor. Two threads per processor that wake each
other without pause become 86 to 91% slower. So it must stay off when there are too many switches. Pure computing
becomes up to 4% slower, which is about the noise of the measurement. The recording grows by 0.1 to 1 MB a second.

Not tried: programs whose code is made while they run (.NET, Java, browsers), real shell extensions and input methods,
protected programs. A freeze that has not ended yet has no stack of its last wait.

## Who holds the file that a frozen program tries again and again? An experiment

Built in since, see [the closer look](#the-closer-look-as-it-is-built-in). `examples/locked.rs` (workflow `waits`, job `locked`). In the switches, a program that tries a locked
file every 50 ms looks like one that only pauses. This finds the reason:

1. 300 ms after the freeze began, a second small recording starts that holds file events only. The main recording is not
   touched.
2. After a quarter of a second it is written out. Was the frozen thread refused the same file at least three times
   because somebody has it open (sharing violation, 0xC0000043)?
3. Windows is asked who has that file open: by the Restart Manager, or directly through the file system
   (`NtQueryInformationFile`, FileProcessIdsUsingFileInformation).
4. The recording goes on for 150 ms. A program is named only if it was the single one, and if the thread was refused
   again **after** the question.

Step 4 is needed. When the real holder let go just before the question and a harmless reader still had the file open,
the harmless reader was named in 60 of 60 tries without step 4, and never with it.

Results on Server 2022, Server 2025 and Windows 11 on ARM, 10 rounds of each case; both ways of asking gave the same:

| | named right | nobody named | wrong |
|---|---|---|---|
| one program is in the way of reading, writing or deleting (also with Chinese names, and the frozen program itself) | 149 | 1 | 0 |
| in the way of saving by replacing the file | 0 | 30 | 0 |
| nobody can or may be named: two programs have it open, no such file, no right to write, refused only once, another program is the one that tries, the holder has let go | - | 300 | 0 |

Replacing a file is not refused as a sharing violation when it is opened, so step 2 does not see it.

Cost, only during such a freeze: starting the recording 29 to 44 ms on our own thread (once 937 ms), writing it out below
1 ms, reading it below 1 ms, asking the file system 4 to 9 ms, the Restart Manager 13 to 18 ms. Programs that open files
without pause on every processor got 6% fewer to 5% more opens done while it ran, and 4 to 16% fewer in the 50 ms of
switching on. No single open took longer than 1.1 ms then, and once 11 ms while it was switched off. Such programs make
the recording grow by 4 to 8 MB in the half second.

Not tried: files on network drives, locks on a part of a file, and drivers that refuse a file themselves, such as virus
scanners.

## The closer look, as it is built in

`crates/win/src/closer.rs`. When the window in front has not answered for 250 ms, a thread of our own does both
experiments from above at once:

1. a small recording of file events only starts (32 MB at most),
2. the list of files in the frozen program's memory is read, about 1 ms,
3. if there are few enough switches, every switch and 1000 samples a second come with their stack.

Nothing waits for it: starting it takes the caller 0.2 ms, ending it 0.03 ms. When the freeze is over, the verdict waits
up to 300 ms for what is still under way, usually 0.5 ms. We never pause a thread of another program, and never look at our own.

**Limits.** No stacks above 20 000 a second on four processors (more if there are more), off after 20 000 stacks in the
first 5 seconds or 40 000 in all, off after 60 seconds. If it gets too much, or after 1 second, only one sort is recorded: the
switches if the frozen thread waits, the samples if it computes. Before, both were recorded for 5 seconds, and in 3 freezes of
22 seconds the limit was reached after about 3: the end of the wait, which tells what it was, had no stack (run 52243175827). Windows cannot write stacks for one thread only. While a computer switches too much, nothing is
switched on, or it is switched off again; we look twice a second whether it has become quiet. Before, we gave up after 0.2 seconds: in 20 of 45 looks at
freezes of more than 2 seconds in the contest nothing was seen because of it, and in 16 of 45 because of the limit.
Then, with the first two repairs, the end of a wait of 21 to 22 seconds had its stack in 3 of 3 freezes on Server 2022, 2 of 3
on Server 2025 and 0 of 3 on Windows 11 on ARM, where a burst had switched it off in the middle (run 52286187600). The pause
was built after that and has not been tried on Windows yet. The recording of refused files is read every 50 ms, more seldom if
reading it takes long, and after 5 seconds. At the first refusal Windows is asked who has the file; it counts only after
three refusals, one of them after the answer.

**Files are asked about, but not at any price.** Whose file it is, the owner and the maker written in it say. On a computer
with a full disk that once took up to 105 seconds. Now all these questions together get 0.7 seconds, on a thread that is left
behind if the disk does not answer. Network drives, sticks and paths without a letter are never opened. A file that nobody could ask about
is unknown: the stack is cut off there, and nobody is named because of it. The log says how long it took and how many files stayed unknown.

**Nothing stays behind.** A recording belongs to Windows, not to the program that started it. So a second small process
of ours (1.1 to 1.5 MB, asleep, never woken up in 10 seconds of watching) waits until the first one is gone, ends the
recordings and removes the temporary files, which hold names of the user's files. Killed 140 times on three kinds of
Windows, before, during and after a look: all recordings were gone within 0.11 seconds; the second process and the
temporary folder within 1 second (the folder was checked 40 times).

**What the reader makes of it** (`add_stacks`, `refusals`): every address becomes a file, and every file belongs to
the program, to Windows or to others. What is not clear cuts the stack off at that place: runtimes (.NET, Java, Python and so on),
graphics drivers, other products of the same maker, files without a known owner. A stack counts as whole only if it reaches the
very beginning of the thread. It may lead through a call from Windows' core back into the program, as with hooks and
messages sent to a window.

**A folder on a computer that does not answer.** A stack begins with the drivers a thread waited in. Windows' driver
mup.sys gets only paths of the form `\\name\folder`, so a thread that waits in there waits for another computer. Seen on
Server 2022: one wait of 22.1 seconds, `NtCreateFile` through mup.sys and dfsc.sys, 2 of 2 (run 52242098248). If a driver is
loaded that answers such paths from this computer (Linux in Windows, VMware, VirtualBox, Parallels, WinFsp, Dokan, CBFS,
WebDAV), these names are left out and nothing is concluded. In run 52286187600 mup.sys was missing on both servers
(on 2025 for this reason; on 2022 probably too, the list of drivers was not looked at), so all 9 freezes stayed "not sure"; the same goes for every computer with Linux in Windows. There is another sign,
which the reader does not use yet: Windows' own connection to port 445 or 139 of the other computer. It was tried again after
1, 3, 7 and 15 seconds (event 0x0610) and given up (0x060d) about 1 ms before the wait ended, once each on Server 2022 and
2025 (run 52286890377). The stack comes with the end of the wait: if the freeze ends before the wait does, there is none.

**Who is in the way of a file that is saved.** Programs save by writing a new file and giving it the name of the old one.
`ReplaceFile` opens the old file, and that is refused like any other opening. `MoveFileEx` is refused as soon as anybody has
the file open, whatever he allows, but with the same number (0xC0000022) as for a file that is read-only or belongs to
somebody else, so it is no proof. Some programs (those written in Rust, for example) then try a newer way, which is refused
with 0xC0000043 only if somebody is in the way (run 52238176932). The reader takes that one.

**A DLL that only passes calls on must never be named.** Protection software, sandboxes and overlays put a DLL into other
programs, between the program and Windows. Whatever the program waits for then looks like the waiting of that DLL. So a file
of others is marked `Everywhere`, and never blamed, if one of these is true:

- a program that has nothing to do with the frozen one has it loaded too,
- a table of addresses in the program, through which it calls Windows, leads into this file,
- the code of any of Windows' own files in System32 was changed inside this program,
- nobody could look: the program is closed, access was refused, or 150 ms were over.

Asking takes 2 to 35 ms, only after a freeze, and only if such a file was on a stack at all. Stacks are also cut where Windows'
own drawing (dxgi, d3d and so on) begins, because overlays stand right in front of it. Real add-ons still get
through: on Windows 11 and Server 2022 all 133 questions about planted ones ended with "only here".

Measured with the closer look alone, on Server 2022, Server 2025 and Windows 11 on ARM (`examples/closer.rs`, workflow
`waits`, job `closer`):

| | right | not sure | wrong |
|---|---|---|---|
| whose code it is, quiet computer, 17 cases | 136 | 17 | 0 |
| the same, every processor busy | 99 | 54 | 0 |
| who holds the file, 7 cases | 63 | 0 | 0 |
| the first, with very many switches: it must stay off | 0 | 119 | 0 |

Known limits:

- One single wait of more than 60 seconds gets no stack: it would come with the end of the wait, and we have stopped by then.
- On a busy computer, computing often stays "not sure": the closer look comes too late to have seen most of it. With more
  than about 20 000 switches a second (on four processors) there are no stacks at all.
- An add-on written in .NET is not named: its code lies in no file that a stack could show. An add-on in ordinary code is, also
  inside a .NET program.
- A DLL that watches others through a hook of Windows is also loaded in the program that set the hook, so it counts as "also in
  others" and is not named.
- If the window waits for a thread of an add-on, the add-on is named only if the waiting can be followed to that thread.
- If two programs have the file open, none of them is named.
- Whoever is in the way of plain `MoveFileEx` is not named.
- On a computer whose protection software changes Windows' code in every program, no add-on is ever named.
- A DLL in between that only one program has, and that neither changes code nor the table of addresses, would not be recognised.
- Freezes below about half a second get no closer look.
- Only the window in front is asked, so only that one gets a closer look.
