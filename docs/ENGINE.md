# How the engine decides

`crates/core` gets a recording of what the kernel did and a stall ("this thread did not answer from here to there"). It gives back a name, a reason, a certainty and the chain that leads to the name. It knows nothing about particular programs, apart from the few Windows and Linux parts listed at the end.

## The one rule above all others
A name is given (`Likely` or `Certain`) only if events in the recording carry the decision: who ran, who woke whom, who had requests open at the disk. If the deciding part rests on "it is usually like that", the answer is `Unsure`. A wrong name does more harm than none.

## How it looks for the cause
It goes through the stall moment by moment and asks what the frozen thread was doing.

1. **It ran.** Then the time is its own, unless a driver routine sat on the same processor.
2. **It was ready but had no processor.** Then whoever ran on the processors it could have used is charged. Less important programs count for a tenth, because they would have stepped aside. A program that ran just as much before the stall counts for less than one that has just started. If a processor was idle or worked for somebody less important for more than a fifth of that time, nobody next door robbed the thread: the system held it back, for example with a ration of processor time. Then the answer is `Unsure`.
3. **It waited.** Then whoever ended the wait is looked at in the same way for the same time: it may have run, been ready, or waited itself. This is repeated along the chain, up to a fixed depth and a fixed amount of work, so circles end.

Every moment is charged to exactly one name. Processes of the same program count together, and so do its threads: a program that waits for its own helper thread froze itself.

## Which evidence each answer needs

| Answer | What must be in the recording |
|---|---|
| took the processor | the thread was ready, and this program ran meanwhile. Only if a program had come to it with an order may somebody else be behind it; that it told somebody something (as every new thread tells csrss) does not make it a servant |
| held a lock | this program ended the wait, and what it did until then was its own: it ran, slept, or waited for its own disk requests |
| slow answer | the same, and it had been asked. If it *worked* on our own question, that is `Unsure`: a slow helper and a huge order look alike. If it *slept*, it is named |
| kept a helper busy | the helper answered this program at least four times and at least three times as often as any other customer, or three times while we waited for one answer. A customer whose questions usually take a moment is not charged for more than a few times that |
| flooded the disk | our own request was open, and requests of this program filled the queue. If the disk's speed is unknown, the disk must have worked the queue off steadily |
| slow disk | our request took more than five times as long as all open requests together can explain, and others had no more than 4 MB on the way to that disk: a disk with a full cache is many times slower than before |
| memory | pages were read back from swap space, or pages of ordinary files were read that had been in memory before, and hardly any memory was free; or the program had to wait until a page was free (see below) |
| network | the recording says that data from another computer arrived for this very program at that moment and woke the thread (`Waker::Network`), no program on this computer that had itself just been reached that way was running, and the processors were not full meanwhile. That a routine of a network card ran just then is no proof: on a virtual machine the disk comes the same way. Or the closer look saw the thread wait inside Windows' driver for files on other computers (`mup.sys`), a thread of Windows ended the wait, and no thread of Windows waited for a disk of this computer meanwhile |
| driver | a driver routine sat on the processor. A wait that merely ended through a device driver is `Unsure`, unless a part of the system or another thread of the frozen program ran just before and had been kept from the processor for most of the wait; then whoever kept it is charged |
| add-on | a file that is not part of Windows and not the program's own computed, slept or waited inside the frozen program; seen in the stack of a closer look. A file that is loaded in unrelated programs too is named only if it computed itself or Windows called it as an add-on |
| itself | it computed, read its own files while it was seen starting, slept with a plain sleep, or got many answers of the same helper during the stall and no single one took most of the time: many answers are many questions, whichever thread of the helper gave them |

## What is never taken as proof
* **A wait that ran into a time limit.** On Windows a sleep made with a timer object and a vain wait for a dead server look the same.
* **Many short sleeps in a row.** The program looks again and again for something that leaves no trace, such as a file somebody has open. (Short sleeps of a helper that belong to our many questions are not that.)
* **Being poked.** A window that waits for another one wakes up for every message, answers it and goes on with the same wait. The wait is taken as one if whoever ended it had been asked before it began, or if everybody in between was answered and the one who ended it did one and the same thing all the time. First one lock and then the next looks much the same; where the two cannot be told apart the answer is `Unsure`.
* **Pages of a program's own files.** A program that starts reads its files page by page, and two that start together do so at the same time. That is no short memory. An old program that reads its pages again has lost them to somebody, even if a lot of memory is free again by now: that is never its own doing. Which of the two it is, only a start that was *seen* decides (`Trace.started`). That a program did nothing before proves no start, and a start reads without a break: a program that did without the disk for a second after it was started already had what it needs. Computing is no excuse either: fetching a page costs work too, so a program that has to fetch many pages back is never called guilty itself, whatever it computed besides.
* **A message of somebody who was idle.** A window that waits for another window is woken by every message sent to it. If the sender sat at its own message queue meanwhile, it had no question of ours, because a window handles those first. Its message ended no wait.
* **Whoever wakes a waiting window that then goes on waiting.** A window that waits for another one is also woken by the mouse, by a program for remote control and by anybody who sends it something. So whoever ended such a wait is named only if the window visibly asked it, or if it woke the window once and nobody else woke it from there on, however short the rest of the wait was. An answer comes once; whoever comes a second time is on a visit. (An answer to a new question that the recording shows does not count.) Without that proof the answer is `Unsure`. If others woke the window first and somebody else ended the wait last, that one is named with `Likely` at most, and the notes say "last of several"; `LAST_OF_SEVERAL` in `src/blame.rs` switches these names off. Whoever sent it something at least three times before the freeze, was never asked anything by it, and keeps that rhythm during the freeze only comes and goes: then the one who ends the wait last is named, unless yet another program woke the window in between. (This last rule is new and not yet proven on real Windows; `KEEPS_COMING` in `src/blame.rs` switches it off.)
* **Less than clearly more at the disk.** Whoever is said to have flooded the disk must have wanted more than one and a half times as much as the frozen program during the freeze, in bytes and in time of the disk. Otherwise the frozen program filled the queue as much itself, and the answer is `Unsure`.
* **Whoever has the processor while a ration is used up.** Equally important threads take turns. If those that had just had their turn, or that came later, were given the processor for more than half of the time while the frozen thread was ready, then it was not waiting in the queue: the system held it back, and who ran meanwhile did not do it.
* **A slow disk while requests from before the recording are still open**, or while an old program fetches back pages it had lost.
* **The question of Hitchhound itself** whether a window still answers. It ends no wait and is no order.
* **A page that came late although the disk had nothing to do.** Something held it up on its way, a virus scanner or a dead network drive. The engine follows whoever ended the wait.
* **A slow disk while another disk was busy.** The slow one may be a file on the other one.
* **Wake-ups there and back.** Questions and answers look like pokes that are answered. It counts who began: the first question finds a helper that had been waiting for longer.
* **Being ended.** If a thread is woken and does next to nothing until it exits within 200 ms, somebody closed the program. That says nothing about why it hung. The same goes for a recording that ends within 20 ms after the wake-up, or within 200 ms if somebody else woke the thread and another thread of the same process had just ended.
* **The system as the culprit at the disk.** Kernel workers write what programs left behind. If exactly one program set the worker to work, that program is named, otherwise nobody.
* **csrss.exe, dwm.exe and the like.** They pass on what the clock, the mouse or the screen says. The engine looks at what they were waiting for. They never count as customers of a helper either.
* **A question to a thread nobody can put a name to.** Then it is not known who was asked, and whoever ends the wait is not called the holder of a lock with certainty.
* **A wait in a queue.** It says neither that a thread was at rest nor that it was innocent.
* **The next customer of an idle helper.** If a helper waits until another customer asks, that customer did not hold it up.
* **A thread below a driver routine.** While the routine runs the thread stands still, so the wake-up was the driver's.
* **Ourselves.** Hitchhound asks windows whether they are alive, and nobody ever waits for it. It is never given as the answer, whether known by its name or by its process number (`explain_for`), and a chain that leads through it ends in "not sure".
* **Some interrupt or other.** If the recording does not say which hardware ended a wait, a network routine that ran at that moment may have been a coincidence.

## Whose questions kept a helper busy
If the frozen program got many answers during the stall, the question is who ordered most of the helper's work. The time before each answer belongs to the one who got it, the frozen program included; so whoever asked ten times as often pays ten times as much. This holds in both directions and is tested with 2, 5, 10 and 90 times as many questions, evenly and all at once.

A helper may have a queue inside: one thread takes the question, another one works on it. Then the worker's result is followed to the program that gets it, if that program was seen asking.

At least five processes of one program that a second program has just started count as one party with it.

## When memory counts as short
A handful of pages from the page file is none: healthy computers fetch one now and then. Unless little memory is free it takes at least 30 during the freeze.

Only if the recording says how much was free (`Trace.free`), if swap space was read, or if a program had to wait until a page was free. (Threads of Windows itself wait that way on a healthy computer; they do not count.) Short: at most three times the amount at which Windows itself reports low memory (32 MB for every 4 GB, at most 64 MB), so 192 MB on a computer with 16 GB. Plenty: a tenth of all memory or more, but never while one program is taking a lot of memory. In between, or if nobody looked, page reads give `Unsure`, unless the program was seen starting. With proven shortage a starting program that waits for files of Windows is short of memory as well, because all programs share those and they had been thrown out.

The program that took the memory is named only if it, with all its processes, made more than half of all growth and grew by at least a tenth of what all programs use and of what the computer has. It is named as part of the answer "memory", never as the culprit of its own. Measured on real Windows with 16 GB: 0 MB in nine real shortages, 180 MB in one; 13.4 to 14.9 GB while programs were starting.

## Missing events
Some gaps prove themselves: a thread goes on after a wait without having been woken, is woken twice in a row, seems to run in two places, wakes somebody while it is not running, or leaves a processor it never entered. The time around such a gap counts as unknown. The verdict is `Unsure` if

* the recording does not cover the whole stall,
* any event was lost,
* two or more processors have a gap at the same moment. (A processor that slept until its first switch has none.)

Windows runs small driver routines all the time. If a Windows recording of a second or more shows none at all, drivers are invisible in it, and time that a thread seems to have computed proves nothing.

Every doubt is written down with the line of `src/blame.rs` that raised it and how many milliseconds it covers (`explain_with_notes`; "why" in the log of the Windows program).

## Certainty
| | proven part of the stall | second name | unexplained |
|---|---|---|---|
| `Certain` | at least 75%, with no other reading of the events | at most a quarter of the first | at most 10% |
| `Likely` | at least 60% | at most 35% of the first | |
| `Likely` | at least 42% | at most a quarter of the first | at most 10% |
| `Unsure` | everything else | | |

With `Unsure` the best guess is still in `culprit`, unless it would be ourselves. It must not be shown as an answer.

These limits were chosen by hand and checked on invented and practice recordings. They are not measured probabilities.

## What it cannot do
* Say who has a file open or who never answered, if nothing in the recording shows it.
* Tell a slow helper from a huge order. If a program computes for a second on one question, quick answers before that do not help: this question may have been a hundred times larger. The answer stays `Unsure`, also at the end of a chain and over the network.
* Prove a shortage of memory by `swapfile.sys`. Windows puts suspended apps of its store there however much memory is free; only `pagefile.sys` counts, and without proof that little memory is free the answer is `Likely` at most.
* Tell one lock after the other from one wait that was interrupted, if nobody is woken in between.
* See orders that want no answer while the helper is busy anyway: they leave no trace.
* Notice a loss that leaves no trace, for example when all events of one processor are missing for a while and its story fits together again afterwards.
* Name a shortage of memory that is over, if the pages come from ordinary files: the recording does not say that a large program ended. The answer is `Unsure`.
* Name a ration of processor time. It only does not blame the neighbour for it.
* Tell a question from an answer if both programs talk all the time and the reasons of their waits are not recorded.

## Names it knows
Drivers and interrupts are sorted into network, disk, clock and other by their file names (`kind_of` in `src/blame.rs`). Kernel threads are recognised in `src/index.rs`, the parts that only pass things on in `PASSERS`. An unknown driver counts as "other", which makes the answer more careful, never bolder.

## Tests
`tests/causes.rs` draws one small recording per cause, `tests/traps.rs` one per way to be misled. `tests/worlds.rs` simulates a small computer with 67 planted causes and random innocent programs around them. With `WHY=1` and `--nocapture` the traps print the notes of every verdict. To play more or other worlds:

    WORLDS=40 SEED=7 cargo test --release -p lagcam-core --test worlds planted -- --nocapture
