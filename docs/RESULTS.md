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
