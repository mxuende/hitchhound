# How the engine decides

`crates/core` gets a recording of what the kernel did and a stall ("this thread did not answer from here to there"). It gives back a name, a reason, a certainty and the chain that leads to the name. It knows nothing about particular programs, apart from the few Windows and Linux parts listed at the end.

## The one rule above all others
A name is given (`Likely` or `Certain`) only if events in the recording carry the decision: who ran, who woke whom, who had requests open at the disk. If the deciding part rests on "it is usually like that", the answer is `Unsure`. A wrong name does more harm than none.

## How it looks for the cause
It goes through the stall moment by moment and asks what the frozen thread was doing.

1. **It ran.** Then the time is its own, unless a driver routine sat on the same processor.
2. **It was ready but had no processor.** Then whoever ran on the processors it could have used is charged. Less important programs count for a tenth, because they would have stepped aside. A program that ran just as much before the stall counts for less than one that has just started.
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
| memory | pages were read back from swap space, or pages of ordinary files were read although the program had long been running and hardly any memory was free (see below) |
| network | the recording says that a network driver ended the wait, no program on this computer that had itself just been reached through the network was running at that moment, and the processors were not full meanwhile (a sender on this computer may have waited for one) |
| driver | a driver routine sat on the processor. A wait that merely ended through a device driver is `Unsure`, unless a part of the system or another thread of the frozen program ran just before and had been kept from the processor for most of the wait; then whoever kept it is charged |
| itself | it computed, read its own files, slept with a plain sleep, or got many answers of the same helper during the stall and no single one took most of the time: many answers are many questions, whichever thread of the helper gave them |

## What is never taken as proof
* **A wait that ran into a time limit.** On Windows a sleep made with a timer object and a vain wait for a dead server look the same.
* **Many short sleeps in a row.** The program looks again and again for something that leaves no trace, such as a file somebody has open. (Short sleeps of a helper that belong to our many questions are not that.)
* **Being poked.** A window that waits for another one wakes up for every message, answers it and goes on with the same wait. The wait is taken as one if whoever ended it had been asked before it began, or if everybody in between was answered and the one who ended it did one and the same thing all the time. First one lock and then the next looks much the same; where the two cannot be told apart the answer is `Unsure`.
* **Pages of a program's own files.** Every program that starts reads its files page by page, and two that start together do so at the same time. That is no short memory.
* **A page that came late although the disk had nothing to do.** Something held it up on its way, a virus scanner or a dead network drive. The engine follows whoever ended the wait.
* **A slow disk while another disk was busy.** The slow one may be a file on the other one.
* **Wake-ups there and back.** Questions and answers look like pokes that are answered. It counts who began: the first question finds a helper that had been waiting for longer.
* **Being ended.** If a thread is woken and does next to nothing until it exits within 200 ms, somebody closed the program. That says nothing about why it hung. The same goes for a recording that ends before the thread has done anything.
* **The system as the culprit at the disk.** Kernel workers write what programs left behind. If exactly one program set the worker to work, that program is named, otherwise nobody.
* **csrss.exe, dwm.exe and the like.** They pass on what the clock, the mouse or the screen says. The engine looks at what they were waiting for. They never count as customers of a helper either.
* **The next customer of an idle helper.** If a helper waits until another customer asks, that customer did not hold it up.
* **A thread below a driver routine.** While the routine runs the thread stands still, so the wake-up was the driver's.
* **Ourselves.** Hitchhound asks windows whether they are alive, and nobody ever waits for it. It is never given as the answer, whether known by its name or by its process number (`explain_for`), and a chain that leads through it ends in "not sure".
* **Some interrupt or other.** If the recording does not say which hardware ended a wait, a network routine that ran at that moment may have been a coincidence.

## Whose questions kept a helper busy
If the frozen program got many answers during the stall, the question is who ordered most of the helper's work. The time before each answer belongs to the one who got it, the frozen program included; so whoever asked ten times as often pays ten times as much. This holds in both directions and is tested with 2, 5, 10 and 90 times as many questions, evenly and all at once.

At least five processes of one program that a second program has just started count as one party with it.

## When memory counts as short
Only if the recording says how much was free (`Trace.free`), or if swap space was read. Short: at most three times the amount at which Windows itself reports low memory (32 MB for every 4 GB, at most 64 MB), so 192 MB on a computer with 16 GB. Plenty: a tenth of all memory or more. In between, or if nobody looked, page reads give `Unsure`, unless the program has only just started. Measured on real Windows with 16 GB: 0 MB in nine real shortages, 180 MB in one; 13.4 to 14.9 GB while programs were starting.

## Missing events
Some gaps prove themselves: a thread goes on after a wait without having been woken, is woken twice in a row, seems to run in two places, wakes somebody while it is not running, or leaves a processor it never entered. The time around such a gap counts as unknown. The verdict is `Unsure` if

* the recording does not cover the whole stall,
* more than one event in a thousand was lost, or any was lost and there is a gap in the stall,
* three or more processors have a gap at the same moment.

Windows runs small driver routines all the time. If a Windows recording of a second or more shows none at all, drivers are invisible in it, and time that a thread seems to have computed proves nothing.

If any event was lost, `Certain` is not given.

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
* Tell a slow helper from a huge order.
* Tell one lock after the other from one wait that was interrupted, if nobody is woken in between.
* See orders that want no answer while the helper is busy anyway: they leave no trace.
* Notice a loss that leaves no trace, for example when all events of one processor are missing for a while and its story fits together again afterwards.
* Name the program that uses up the memory; it only says that memory was short.

## Names it knows
Drivers and interrupts are sorted into network, disk, clock and other by their file names (`kind_of` in `src/blame.rs`). Kernel threads are recognised in `src/index.rs`, the parts that only pass things on in `PASSERS`. An unknown driver counts as "other", which makes the answer more careful, never bolder.

## Tests
`tests/causes.rs` draws one small recording per cause, `tests/traps.rs` one per way to be misled. `tests/worlds.rs` simulates a small computer with 65 planted causes and random innocent programs around them. To play more or other worlds:

    WORLDS=40 SEED=7 cargo test --release -p lagcam-core --test worlds planted -- --nocapture
