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
