"""Adds up the days in a folder of day.txt files: python3 -I sum.py FOLDER
With PEOPLE='["1000", "1001"]' in the environment, everybody who was asked for is accounted for: the file day-3.txt belongs to
the fourth of them, and whoever left no file, or did not get to the end, is counted and named."""
import collections, json, os, pathlib, re, sys

HIGHEST = ("slowest_verdict_ms", "private_kb", "working_kb", "handles", "cpu_all_percent", "cpu_own_percent")
SHORT = ("felt", "planted", "right", "unsure", "missed", "rested", "half", "wrong_kind", "innocent", "unjudged", "unjudged_wrong", "natural", "agrees", "n_unsure", "n_missed", "n_rested", "unexplained", "empty", "short", "late", "real_notes", "bad_moment", "broken")


def plain(line):  # a job log puts its name and the time in front
    line = re.sub(r"^[^\t]*\t[^\t]*\t", "", line)
    return re.sub(r"^\ufeff?[0-9T:.\-]{20,}Z ", "", line)


def ending(lines):
    """Why somebody did not play to the end, from what his log says last."""
    crash = next((l for l in lines if "the test itself crashed" in l), "")
    stuck = next((l for l in lines if "stuck at:" in l), "")
    code = next((l.rsplit(" ", 1)[1] for l in reversed(lines) if l.startswith("ENDED ")), "")
    error = next((l for l in lines if l.startswith("::error::") or l.startswith("##[error]")), "")
    why = {"139": "the test itself crashed", "3": "the test was stuck", "124": "out of time", "137": "out of time", "": "the log breaks off"}
    return f"{crash or stuck or why.get(code, error or 'the test broke')[:300]} (exit code {code or 'unknown'})"


def main(folder, asked):
    total, people, broke = {}, [], {}
    seen = set()
    parts = {"wrong answers": [], "rules broken": [], "notes": [], "judged otherwise by the rules of 2026-12-28 (half, disk, threads: confirmed only by the new rule)": [], "answers the watcher's signs speak against": [], "answers without evidence": [], "only a part of the freeze told": [], "freezes in which our own program held up the disk": [], "answers later than 5 s": [], "answers that waited until memory was back, on purpose": [], "how they ended": []}
    told = collections.Counter()
    kinds, doubts = collections.defaultdict(collections.Counter), collections.Counter()
    for f in sorted(pathlib.Path(folder).rglob("*.txt")):
        lines = [plain(l) for l in f.read_text("utf8", "replace").splitlines()]
        who = f.stem
        place = re.fullmatch(r"day-(\d+)", f.stem)
        if place and int(place[1]) < len(asked):
            who = asked[int(place[1])]
            seen.add(int(place[1]))
        if not any(l.startswith("TOTAL {") for l in lines):
            broke[who] = ending(lines)
        for i, l in enumerate(lines):
            if "% OF IT TOLD" in l and int(re.match(r"  \S+ +(\d+) ms", l)[1]) >= 1000:
                parts["only a part of the freeze told"].append(f"{who}{l}")
            m = re.match(r"  \S+ +\d+ ms .* ([\w-]+)( \(starting\))?: (\w+); truth ", l)
            if m:
                kinds[m[1]][m[3]] += 1
                if m[3] == "Unsure":
                    doubts[(l.split("; doubt: ") + l.split("; EMPTY: ") + ["no reason given"])[1 if "; doubt: " in l else -2 if "; EMPTY: " in l else -1][:110]] += 1
            if l.startswith("LIFE ") and not place:
                who = l.split()[1].split("=")[1]
            elif l.startswith("TOTAL {"):
                j = json.loads(l[6:])
                people.append(who)
                for k, v in j.items():
                    if isinstance(v, (int, float)):
                        total[k] = max(total.get(k, 0), v) if k in HIGHEST else total.get(k, 0) + v
                print(who, " ".join(f"{k} {j[k]}" for k in SHORT if j.get(k)))
            elif re.match(r"  \d\d:\d\d\.\d .*: (Refuted|WrongKind|Innocent);", l):
                parts["wrong answers"].append("\n".join([who + l] + lines[i + 1 : i + 4]))
            elif l.startswith("BROKEN "):
                parts["rules broken"].append(f"{who} {l[7:]}")
            if m := re.match(r"  note at \S+ \(([\w ]+),", l):
                told[m[1]] += 1
            if l.startswith("  a real note") or l.startswith("  note at"):
                parts["notes"].append(f"{who} {l.strip()}")
            elif l.startswith("LATE "):
                parts["answers later than 5 s"].append(f"{who} {l[5:]}")
            elif l.startswith("AGAINST "):
                parts["answers the watcher's signs speak against"].append(f"{who} {l[8:]}")
            elif l.startswith("NEWRULE "):
                parts["judged otherwise by the rules of 2026-12-28 (half, disk, threads: confirmed only by the new rule)"].append(f"{who} {l[8:]}")
            elif l.startswith("OURS "):
                parts["freezes in which our own program held up the disk"].append(f"{who} {l[5:]}")
            elif l.startswith("HELD "):
                parts["answers that waited until memory was back, on purpose"].append(f"{who} {l[5:]}")
            elif l.startswith("EMPTY "):
                parts["answers without evidence"].append(f"{who} {l[6:]}")
            elif re.match(r"ENDED .* with [^0]", l) or l.startswith("::error::stuck") or l.startswith("##[error]stuck"):
                parts["how they ended"].append(f"{who} {l}")
    n = total.get("no_limit", -1)
    print("\nPLAYED", "as a user has it" if n == 0 else "WITH --no-limit: every freeze is looked at, nobody has it like that" if n in (-1, len(people)) else "some with and some without --no-limit: do not add them up")
    print(f"What they were told in {total.get('minutes', 0):.0f} minutes: {sum(told.values())} notes:", ", ".join(f"{k} {n}" for k, n in told.most_common()) or "none")
    seen_ = {k: total.get(k, 0) for k in ("right", "half", "agrees", "unsure", "n_unsure", "unexplained", "wrong_kind", "innocent", "missed", "n_missed", "rested", "n_rested", "unjudged")}
    print("Of", total.get("felt", 0), "freezes:", ", ".join(f"{k} {n}" for k, n in seen_.items() if n))
    for name, all_ in parts.items():
        print(f"\n== {name}: {len(all_)}")
        for x in all_[:60] if name.startswith("answers later") else all_:
            print("\n".join(y[: 260 if name.startswith("only") else 640] for y in x.split("\n")))
    print("\n== freezes we caused, by cause")
    for k, c in sorted(kinds.items()):
        print(f"{k:<14}", ", ".join(f"{m} {n}" for m, n in c.most_common()))
    print("\n== why not sure about them")
    for d, n in doubts.most_common(14):
        print(n, d)
    broke.update({w: "no log: the computer was lost, or the job never began" for i, w in enumerate(asked) if i not in seen})
    print(f"\n== {len(asked) or len(people) + len(broke)} people asked for, {len(people)} played to the end, {len(broke)} not")
    for w, why in broke.items():
        print(f"NOT PLAYED TO THE END: {w}: {why}")
    print("ALL", json.dumps({k: round(v, 3) for k, v in total.items()}))
    return bool(broke)


sys.exit(main(sys.argv[1], json.loads(os.environ.get("PEOPLE") or "[]")))
