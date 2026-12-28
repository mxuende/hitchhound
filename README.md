<h1 align="center">Hitchhound</h1>

<p align="center"><b>Who froze my PC?</b><br>A tiny always-on recorder for Windows. When a program hangs, it tells you which program caused it, how, and what you can do.</p>

<p align="center"><b>English</b> | <a href="docs/README.zh-CN.md">简体中文</a></p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/freeze-en-dark.png">
    <img src="docs/images/freeze-en-light.png" width="620" alt="Example page: a chat app froze for 1.2 seconds because it waited for a keyboard helper, which waited for a cloud drive">
  </picture>
</p>

<p align="center"><i>The picture shows a made-up example.</i></p>

> [!IMPORTANT]
> **Work in progress. There is nothing to download yet.** It will be offered only after it has passed its [accuracy tests](docs/DESIGN.md) on real Windows. So far it has not: see the [results](docs/RESULTS.md), good and bad.

## What it does

- **Names the one who did it.** The program that looks busiest is often innocent. Hitchhound follows who was waiting for whom until it finds the program that held everybody up.
- **Says "not sure" instead of guessing.** A wrong name is worse than no name.
- **Stays out of your way.** Events go into a small ring in memory that nobody reads until something freezes. No note comes up over a full-screen window, and there are at most three a day.
- **Keeps everything on your computer.** No account, no upload, no network access.

## Status

| | Goal | Latest result |
| --- | --- | --- |
| Right when it names a cause | at least 99% | **81.9%** in the first third of the fourth secret exam (Linux, 20 new causes); 98.98% in the third. Real Windows, last full run over all 28 causes: **all 329 named causes right**. But a 29th cause, added afterwards because of the secret exam, was **wrong 8 times out of 9** (an old program gets its memory back after another one had eaten it); after the repair 1 of 20, the others "not sure". In smaller runs with hard causes since then 4 wrong of 192. 25 people drawn by lot: none wrong of 236 |
| Innocent programs blamed | 0 | 54 of 572 in the first third of the fourth secret exam (Linux); 3 of 750 in the third. Real Windows: 0 of 448 in the last full run and 0 of 236 with people drawn by lot; 3 of 192 in smaller runs with hard causes |
| Processor use of its own process | under 0.1% of one core | 0 at rest, 0.04 to 0.09% while watching a busy computer |
| Memory | under 10 MB, plus at most 32 MB of buffers | 2 to 3 MB, plus 24 MB of buffers |

**A mistake we made:** when a program had just been opened, it said "memory ran short" although the program was only reading its own files. The first test with people drawn by lot showed it ([results](docs/RESULTS.md)). Since the repair 24 of 26 such freezes were answered rightly and none wrongly, and in the big run all 32 were right. But the repair made a new mistake, and the fourth exam found it: when memory really had been short a moment ago, we now blamed the frozen program. There is no download until every planted cause passes on real Windows.

What it does not notice yet: a late mouse, stutter in full-screen games, a slow boot. When the computer is very busy it still misses freezes.
Every detail that has to be right, and where it stands: [checklist](docs/CHECKLIST.md).

## How it works

1. Windows' own event recorder writes thread switches and wake-ups into a ring in memory.
2. When the window in front stops answering, Hitchhound takes a snapshot of the last seconds.
3. It starts at the frozen window and asks: what was it waiting for, and what was *that* one doing? It repeats this until the chain ends.
4. It names the end of the chain only if the recording proves it.

More: [design and pass lines](docs/DESIGN.md), [the engine](docs/ENGINE.md), [reading Windows recordings](docs/ETL.md), [the Windows program](docs/WINDOWS.md), [test plan](docs/TESTPLAN.md).

## Building from source

You need [Rust](https://rustup.rs).

```
cargo test --release -p lagcam-core -p lagcam-etl -p lagcam-face
cargo build --release -p lagcam-win
```

The second command needs Windows. The packages still carry the project's first name, "lagcam".

## Translations

English is the main language. The program follows the language of your Windows; you can choose another one in its menu.

- English and Simplified Chinese are the originals.
- Traditional Chinese, Japanese, Korean, Spanish, German, French, Brazilian Portuguese and Russian are **machine translated and
  not yet checked by a native speaker**. Expect odd sentences.

Every language is one text file. Correcting a sentence or adding a language needs no programming:
[how to translate](docs/TRANSLATING.md).

## License

[MIT](LICENSE)
