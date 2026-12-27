# hitchhound: the dash cam for your computer

Your computer hiccups. One second later a small note says who did it, how, and what to do. Otherwise you never notice it exists.
For ordinary Windows users first (Chinese and English); hobbyists judge it. Free, open source, MIT, nothing leaves the computer.

## How it is built, and why
* **Record into memory, read only after a hiccup.** Windows' own event recorder runs in circular in-memory mode (EVENT_TRACE_BUFFERING_MODE), nobody reads it while all is well. Both rivals read every event live. The closest one (WTFIsStalling) therefore switches its wait tracing off on battery and on PCs with 4 or fewer processors.
* **Follow the wait, not the load.** Start from the frozen thread. Was it ready but not given a processor? Who had it? Was it waiting? Who woke it, and what was *that* thread doing meanwhile? Repeat until someone is found who was not waiting for anybody else.
* **Own file reader.** The snapshot is an .etl file; we parse it ourselves in plain Rust, so it is tested on Linux against Microsoft's public sample recordings.
* **One engine for every system**: `crates/core`. Linux is the proving ground because kernel events are real here.
* **No browser engine, no runtime.** One small .exe. The small note is a plain window; "see what happened" writes one local HTML page and opens it in the user's browser, so nothing heavy stays in memory.
* **Better silent than wrong.** Three levels of certainty. When unsure it says so and names nobody.

## Pass lines (written 2026-12-26, before the code)
Cost while nothing is wrong
* C1 our own process: under 0.1% of one core, averaged over 60 s, on a busy machine
* C2 slowdown of a fixed job caused by the recording: under 1%, measured with enough paired repeats that the error bar is under 0.5%
* C3 memory: our process at most 10 MB, recording buffers at most 32 MB and fixed
* C4 disk writes while nothing is wrong: zero; the .exe at most 3 MB
* C5 nobody at the computer: no wake-ups from us at all
Accuracy, on recordings the engine's author has never seen, including causes they were not told about
(made stricter on 2026-12-26 after the first run on real Windows blamed wrongly 6 times out of 6; a wrong name is the one thing the user will not accept)
* A1 when it names a cause, it is right: at least 99%
* A2 an innocent program named: 0 in the whole test
* A3 "not sure" in at most 20%. Doubt is always the better answer than a guess
* A4 programs that froze themselves: never blamed on somebody else, and said so in at least 95%
* A5 from the end of the stall to the verdict: at most 2 s
**Gate: nothing is offered for download until A1, A2 and A4 pass on real Windows, for every planted cause, with at least 10 separate cases per cause.**
Against the rivals
* R1 on the same planted stalls on a real Windows machine: at least 20 points more right than WTFIsStalling, or the project is not worth it
* R2 lower running cost than both rivals on the same machine
Every result, passed or failed, goes into docs/RESULTS.md with how it was measured.

## Who owns what
core = engine; etl = reader for Windows recordings; linux = live recorder on Linux; win = the Windows program; exam = tests nobody else may peek into.
Shared types live in `crates/core/src/model.rs`. Change them only through the main agent.
