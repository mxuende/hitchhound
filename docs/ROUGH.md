# Rough treatment

Somebody will leave Hitchhound running for weeks on their only computer. This test tries to break it: it kills it, starves it, fills the disk, restarts things under it and pulls out what it stands on. The program that does it is `exam/rough`, the workflow is `.github/workflows/rough.yml`.

Every freeze in these tests is planted, so the right answer is known. **A wrong name fails the check, whatever else happened.** So does a freeze of one second or more in the window in front that gets no answer.

Systems: Windows Server 2022, Windows Server 2025, Windows 11 on ARM, all on GitHub's machines (4 processors).

    gh workflow run rough.yml -f systems=2022,2025,arm -f groups=kill,disk -f soak=60

## Results
The last full run: https://github.com/mxuende/hitchhound/actions/runs/52202798443, version 8764aa6, 28 December 2026. ✅ passed, ❌ failed (what became of it is under [Open](#open)), "1 of 2" = one of two checks passed.

### Everyday freezes
| What happens | What must hold | 2022 | 2025 | ARM |
| --- | --- | --- | --- | --- |
| twelve freezes with four causes | every one gets an answer | ✅ | ✅ | ✅ |
| the same | never a wrong name | ✅ | ✅ | ✅ |
| answers with a wrong name are put into the judge of this test | it notices them | ✅ | ✅ | ✅ |
| started without administrator rights | ends at once and says why | ✅ | ✅ | ✅ |
| the same with rights | works | ✅ | ✅ | ✅ |

### Killed
| What happens | What must hold | 2022 | 2025 | ARM |
| --- | --- | --- | --- | --- |
| killed while it watches | the next start takes over the recording, answers are right | ✅ | ✅ | ✅ |
| killed eight times in the middle of saving, and of reading | no program of ours stays, the next start works | ✅ | ✅ | ✅ |
| the files left behind by that | gone after the next start | ✅ | ✅ | ✅ |
| only the helper that reads the recording is killed | an error in the log, the next freeze is answered | ✅ | ✅ | ✅ |

### Killed in the middle of a freeze
| What happens | What must hold | 2022 | 2025 | ARM |
| --- | --- | --- | --- | --- |
| the program is killed while a window hangs | its second process ends the recordings and removes the files by itself | ✅ | ✅ | ✅ |
| only the second process is killed | the program goes on and starts a new one | ✅ | ✅ | ✅ |
| both are killed | the next start cleans up | ✅ | ✅ | ✅ |
| killed, and a new one started 0 to 60 ms later, twelve times | the old second process never ends the new recording | ❌ | ✅ | ✅ |

### Several at once
| What happens | What must hold | 2022 | 2025 | ARM |
| --- | --- | --- | --- | --- |
| started twice, also at the same moment (ten times) | exactly one runs, the other says why not | ✅ | ✅ | ✅ |
| the installed program and a test command together | both answer, one ends, the other goes on | ✅ | ✅ | ✅ |
| the installed program is started again | only the history opens | ✅ | ✅ | ✅ |
| Windows says that the user logs off | the recordings end inside that message | ✅ | ✅ | ✅ |
| another account starts a copy that takes over the recording in a freeze | never a wrong name, then right again | ✅ | ✅ | ✅ |

### Other recorders
| What happens | What must hold | 2022 | 2025 | ARM |
| --- | --- | --- | --- | --- |
| three tools of Windows record too, started before and after us | both work, nobody ends the other | ✅ | ✅ | ✅ |
| a network drive whose server is gone: who asks waits 21 s | we start in under 5 s, answers are right | ✅ | ✅ | ✅ |

### No room for a recording
| What happens | What must hold | 2022 | 2025 | ARM |
| --- | --- | --- | --- | --- |
| all places for recordings are taken | ends at once and says why | ✅ | ✅ | ✅ |
| places are free again | works | ✅ | ✅ | ✅ |
| somebody ends our recording while we run | never a wrong name, starts it again | ✅ | ✅ | ✅ |

### The disk
| What happens | What must hold | 2022 | 2025 | ARM |
| --- | --- | --- | --- | --- |
| we may not write | not sure, then right again | ✅ | ✅ | ✅ |
| a cleaning tool deletes our folder in the middle of a look | never wrong, the next one is right | ✅ | ✅ | ✅ |
| another program holds every new file open | right all the same | ✅ | ✅ | ✅ |
| so much is left on C: | all four freezes named; at least 10 MB stay free, or as much as before | ✅ | ✅ | ✅ |
| C: was full before the program started, another disk has room | all four named, nothing written on C:, nothing left on the other disk | ✅ | ✅ | ✅ |
| killed while the recording lies on the other disk | gone after the next start | ✅ | ✅ | ✅ |
| all disks are full | nothing written, not sure, and it says that the disk is full | ✅ | ✅ | ✅ |
| the disk fills up while we save (eight times) | every freeze gets an answer, none is wrong | ❌ | ✅ | ✅ |

### Holes and damaged recordings
| What happens | What must hold | 2022 | 2025 | ARM |
| --- | --- | --- | --- | --- |
| 1,300 holes of 13 kinds in each of four real recordings | never a wrong name | ✅ | ✅ | ✅ |
| a recording far too small for a storm of events | not sure instead of wrong | ✅ | ✅ | ✅ |
| a minute of damaged and random files | no crash, no endless loop | ✅ | ✅ | ✅ |
| somebody ends a frozen program, twelve times | is not blamed for the freeze | ✅ | ✅ | ❌ |
| many busy programs of high rank | an answer within 10 s, not wrong | ✅ | ✅ | ✅ |

### Long, short and at the same time
| What happens | What must hold | 2022 | 2025 | ARM |
| --- | --- | --- | --- | --- |
| 0.25 to 0.6 s | from 0.4 s on all are noticed | ✅ | ✅ | ✅ |
| longer than the recording reaches back | not sure instead of wrong | ✅ | ✅ | ✅ |
| thirty freezes | no wrong name, memory and handles stay | ✅ | ✅ | ✅ |
| two windows hang at once | both answered, no wrong name | ✅ | ✅ | ✅ |
| the frozen program ends | never a wrong name, the next one is right | ✅ | ✅ | ✅ |

### In a row, with the limit of the installed program
| What happens | What must hold | 2022 | 2025 | ARM |
| --- | --- | --- | --- | --- |
| three freezes of 0.5 s, 0.3 s apart | answers within 2 s | ✅ | ✅ | ✅ |
| ten of them | answers within 2 s | ❌ 0 of 2 | ❌ 0 of 2 | ❌ 0 of 2 |

### Numbers and names
| What happens | What must hold | 2022 | 2025 | ARM |
| --- | --- | --- | --- | --- |
| Windows gives the number of an ended program to another one | never the wrong one of the two | ✅ | ✅ | ✅ |
| names in Chinese, Arabic, with emoji, very long, with quotation marks; the program still there or gone | letter for letter | ✅ | ✅ | ✅ |

### Crowds, clock, lock
| What happens | What must hold | 2022 | 2025 | ARM |
| --- | --- | --- | --- | --- |
| 5,000 threads, 300 programs | right within 2 s | ❌ 1 of 2 | ✅ | ✅ |
| the clock jumps an hour, also in the middle of a freeze | right within 2 s | ✅ | ❌ | ❌ |
| the screen is locked | nothing wrong | ✅ | ✅ | ✅ |

### Is somebody there?
| What happens | What must hold | 2022 | 2025 | ARM |
| --- | --- | --- | --- | --- |
| 40 s without mouse and keyboard, but a film is running | the next freeze is noticed | ✅ | ✅ | ✅ |
| the same without a film | it rests | ✅ | ✅ | ✅ |

### In the middle of a freeze
| What happens | What must hold | 2022 | 2025 | ARM |
| --- | --- | --- | --- | --- |
| the screen gets another size; the news of another scale | this freeze and the next three are answered | ✅ | ✅ | ✅ |
| Explorer is killed and comes back | our icon comes back | ✅ | ✅ | ✅ |
| the program is started again | answered, only the history opens | ✅ | ✅ | ✅ |
| the computer sleeps and wakes up (imitated) | silent about that one, right again after ten seconds | ✅ | ✅ | ✅ |
| the user is switched away for more than 2 s and comes back | answered, right again | ✅ | ✅ | ✅ |

### Days
A newer run of this group: https://github.com/mxuende/hitchhound/actions/runs/52240192272, version 49104dd.

| What happens | What must hold | 2022 | 2025 | ARM |
| --- | --- | --- | --- | --- |
| sleeps and wakes up ten times (imitated), the clock an hour further or back | every morning right | ✅ | ✅ | ✅ |
| a restart is announced and called off | it goes on recording | ✅ | ✅ | ✅ |
| the screen goes dark, comes back in another size, ten times | right every time | ✅ | ✅ | ✅ |
| energy saving, full power, balanced | right every time | ✅ | ✅ | ✅ |
| all of this together | memory, handles and threads as before | ✅ | ✅ | ✅ |
| paused and resumed in the menu, twelve times | silent while paused, answers afterwards, never a wrong name, no handles lost | ✅ | ✅ | ✅ but 6 of 12 "not sure" |
| the user is switched away and comes back, twenty times | nothing is recorded while away, right every time | ✅ | ✅ | ✅ |
| the same | not one handle more in the second half | ✅ | ❌ 4 more, twice | ❌ 4 more, once |
| installed; three restarts in the middle of a freeze (imitated: everything ends at once, files stay), then started by Windows' task | watching within 5 s, old files gone, next freeze right in the history | ✅ | ✅ | ✅ |
| removed | no program, no recording, no task, no history | ✅ | ✅ | ✅ |
| killed, then removed without another start | the same, and no files of the killed one | ✅ | ✅ | ✅ |

After 97 orderly ends of the program nothing was left behind 97 times: no recording, no file, no process.

## One hour, five hours
Load comes and goes (quiet, busy processors, 1,500 threads, many short programs, a storm of thread switches), about seven freezes a minute. Never a wrong name, memory, handles, threads and processor time as at the beginning, nothing left behind.

| | Machines | Freezes | Wrong | No answer | Memory of our own |
| --- | --- | --- | --- | --- | --- |
| [One hour](https://github.com/mxuende/hitchhound/actions/runs/52170294041), version da00f96 | 6 (2022, 2025, ARM) | 2,416 | 0 | 0 | flat |
| [Five hours](https://github.com/mxuende/hitchhound/actions/runs/52203468915) | 2 (2025, ARM) | 4,005 | 0 | 2, both shorter than a second | flat: 2.6 and 2.9 MB private in the last hour, 2.6 and 2.9 MB in the second |

Before that the same test had failed on three of six machines: private memory grew from 3 to 4 MB. It was memory we had given back and Windows kept for us; since then we give it back to Windows after every look.

## Can the checks fail?
A check that cannot fail is worth nothing. `exam/rough/damage.sh` breaks the program on purpose; the workflow builds the broken copy when `damage` is given. What noticed it:

| Broken on purpose | Noticed by |
| --- | --- |
| the recording is not stopped at the end | clean end |
| the next start does not clean up after a killed one | killed while recording (error 183) |
| files are kept | clean end |
| two copies may run | second copy, two at once |
| names of 15 letters are cut | names, tray and watch |
| a wrong name in every answer | right names, rows, two at once, frozen program ends, events lost, extreme load, numbers used again |
| the check for holes is off | holes in a real recording (9 wrong) |
| a handle is lost at every pause and every user switch | pausing costs no handles, switching costs no handles: 2 more each time ([run](https://github.com/mxuende/hitchhound/actions/runs/52237734561)) |
| handles and memory leak | many in a row (213 to 273 handles), one-hour run |
| every answer is late | many threads, many programs, clock |
| it crashes on a full disk | disk full |
| it writes without looking for room | disk full: 20 MB left became 0 ([run](https://github.com/mxuende/hitchhound/actions/runs/52167615184)) |
| nobody cleans up after a killed program | killed in the middle of a freeze ([run](https://github.com/mxuende/hitchhound/actions/runs/52167456175)) |
| the icon does not come back | Explorer restarts (same run) |
| who cleans up also ends the recording of the next program | killed and started at once: 12 of 12 ([run](https://github.com/mxuende/hitchhound/actions/runs/52201384998)); two earlier versions of this check did not see it |

Some checks showed it without help, because the program really failed them once: whoever ended a frozen program was blamed (ARM), names were cut or misspelt, answers stayed "not sure" for ever after one full disk, the recording of a killed program went on until the next start, its files stayed, the old second process ended a new recording (1 of 12), the files of a killed program stayed when it was removed.
Not broken on purpose yet: the dead network drive, screens, power plans, called-off restarts.

## Damaged and random recordings (Linux)
* 131,087 damaged or random recordings with 252 million events: no crash, slowest 0.5 s.
* Holes: the same recording is judged whole and with 13 kinds of holes. In real recordings from Windows: 15,600 holes, 0 wrong names. In made-up worlds none is wrong without a hole, and none if the recording says that something is missing. Wrong names are left where nothing says so, see [Open](#open).
* The same worlds told differently: only the name of a network driver and no data that arrived (must be "not sure"), and old programs that fetch their memory back after a shortage (must never be called guilty themselves). An older version of the engine named them 127 times in 1,782 judgements, the present one never.
* Real recordings cut off at every length: 8 recordings, 64 lengths, 0 wrong ([run](https://github.com/mxuende/hitchhound/actions/runs/52283280162)).
* This test has been wrong itself: with some seeds a made-up world had no freeze at all, and that counted as passed. Now it fails.

## What cannot be tested here
* **Real sleep.** Windows says itself that these machines cannot sleep. We hold the program still, move the clock and send the messages Windows sends. The clocks and drivers of a computer that really wakes up behave differently.
* **A real restart or a Windows Update.** The machine would be lost to us. We end programs and recordings at one blow, leave the files and start the program with Windows' own task.
* **A real log-off.** It would end the test itself. Windows' messages are sent, and the user is really switched away and back.
* **Battery and battery saver.** The machines have none. Only the power plans are switched.
* **Plugging screens in and out.** There is one screen. It goes dark and changes its size.
* **Screen scale.** These machines have one screen that only knows 100 %. The size does change; for the scale only the message is sent.
* **Icon after an Explorer restart on ARM.** That machine shows nobody's icon, not even the test's own.
* Real graphics cards and their drivers, home editions of Windows, a virus scanner other than Defender, a Windows set to Chinese.
* Weeks. The longest run so far is in the table above.

## Open
* ❌ Ten freezes in a row: the later answers take up to 4.9 s, 2 s wanted. A limit on how often we look, on purpose.
* ❌ After the clock jumps by an hour an answer took up to 3.7 s: Windows starts overdue jobs, and our recording waits for the disk. The same with 300 more programs, once (2.4 s).
* ❌ Made-up worlds: a few seeds are wrong if one kind of event is missing altogether without a word, for example everything about drivers. We have not seen Windows do that.
* 🔧 Handles after user switches: now and then 4 more (2025, ARM), not at every switch. Nothing grew in five hours without switches.

Repaired since the last full run, and repeated:
* ✅ Whoever ended a frozen program was named once in 36: now 0 of 150 ([run](https://github.com/mxuende/hitchhound/actions/runs/52205725013), [run](https://github.com/mxuende/hitchhound/actions/runs/52283280162)).
* ✅ After a full disk every later answer was "not sure": now 4 of 4 right ([run](https://github.com/mxuende/hitchhound/actions/runs/52205496015), 2022).
* ✅ The second process of a killed program ended the recording of the next one: now 0 of 40 (same run, 2022).
* ✅ Killed and then removed: nothing stays (three systems, "Days" above).
* ✅ Made-up worlds: if the ring had written over the beginning, "a system thread writes for somebody else" was called a slow disk (2 seeds). Both are right or "not sure" with 2195e48.
* ✅ Made-up worlds: a file whose last pieces were missing gave three wrong names. The reader now compares with the number in the head of the file (e629459), all three are "not sure". That number was right in 12 of 12 real files, also in a ring that had gone round.
