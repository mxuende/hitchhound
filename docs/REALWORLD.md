# Real programs, real Windows: is the named culprit right when nobody planted it?

Lines 3 and 4 of the [test plan](TESTPLAN.md). Code: `exam/realworld`. Played by the workflow `realworld` on GitHub's windows-latest: Windows Server 2025 (24H2) with the full desktop, 4 processors, 16 GB, administrator, Defender's real-time protection switched on, two virtual disks.

## How the truth is found
Nobody tells us who froze a window, so we take the suspect away and look again.

1. A window is in front, somebody is at the mouse, and the same click comes again and again, about 15 s apart: at least five times with the suspect at work and five times without it, in random order, during one run of our program.
2. A separate thread that nobody can hold up asks the window fifty times a second whether it still answers. A silence of 200 ms or more is a freeze. This is the only thing that says when and how long; our program is not asked.
3. The middle values decide (`exam/realworld/src/judge.rs`, written before our program was asked for the first time):

| Without the suspect the freeze is | then the truth is | right answer | wrong answer |
| --- | --- | --- | --- |
| gone (under 100 ms, or at most a quarter) | the suspect | the suspect | everybody else, also the frozen program itself, also a program that only passed the delay on |
| the same (at least 80%) | what remains: the window's own work | "it was the program itself" | the suspect and everybody else |
| shorter but still there | nobody can say | only "not sure" | anybody who had nothing to do with it; naming one of the two is counted apart ("half") |

* "Not sure" is never wrong and never right. A freeze nobody noticed is counted as missed.
* Every verdict during a click counts. If our program speaks twice and one of the two is wrong, the case is wrong.
* Verdicts at other times are listed as "extra". Those that name somebody else than the program really at work are counted as unexplained.
* A scene counts as passed with at least five freezes with a known truth, none of them wrong.
* A new seed means other sizes, numbers, window names and orders.
