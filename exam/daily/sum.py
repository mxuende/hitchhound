"""Adds up the days in a folder of day.txt files: python3 -I sum.py FOLDER [expected people ...]"""
import collections, json, pathlib, re, sys

HIGHEST = ("slowest_verdict_ms", "private_kb", "working_kb", "handles", "cpu_all_percent", "cpu_own_percent")
SHORT = ("felt", "planted", "right", "unsure", "missed", "half", "wrong_kind", "innocent", "natural", "agrees", "n_unsure", "n_missed", "unexplained", "empty", "real_notes", "bad_moment", "broken")


def plain(line):  # a job log puts its name and the time in front
    line = re.sub(r"^[^\t]*\t[^\t]*\t", "", line)
    return re.sub(r"^\ufeff?[0-9T:.\-]{20,}Z ", "", line)


def main(folder):
    total, people, last = {}, [], {}
    parts = {"wrong answers": [], "rules broken": [], "notes": [], "answers without evidence": [], "how they ended": []}
    kinds, doubts = collections.defaultdict(collections.Counter), collections.Counter()
    for f in sorted(pathlib.Path(folder).rglob("*.txt")):
        lines = [plain(l) for l in f.read_text("utf8", "replace").splitlines()]
        who = f.stem
        for i, l in enumerate(lines):
            m = re.match(r"  \S+ +\d+ ms .* ([\w-]+)( \(starting\))?: (\w+); truth ", l)
            if m:
                kinds[m[1]][m[3]] += 1
                if m[3] == "Unsure":
                    doubts[(l.split("; doubt: ") + l.split("; EMPTY: ") + ["no reason given"])[1 if "; doubt: " in l else -2 if "; EMPTY: " in l else -1][:110]] += 1
            if l.startswith("LIFE "):
                who = l.split()[0 + 1].split("=")[1]
                last[who] = "began"
            elif l.startswith("TOTAL {"):
                j = json.loads(l[6:])
                people.append(who)
                last[who] = "played"
                for k, v in j.items():
                    if isinstance(v, (int, float)):
                        total[k] = max(total.get(k, 0), v) if k in HIGHEST else total.get(k, 0) + v
                print(who, " ".join(f"{k} {j[k]}" for k in SHORT if j.get(k)))
            elif re.match(r"  \d\d:\d\d\.\d .*: (Refuted|WrongKind|Innocent);", l):
                parts["wrong answers"].append("\n".join([who + l] + lines[i + 1 : i + 4]))
            elif l.startswith("BROKEN "):
                parts["rules broken"].append(f"{who} {l[7:]}")
            elif l.startswith("  a real note") or l.startswith("  note at"):
                parts["notes"].append(f"{who} {l.strip()}")
            elif l.startswith("EMPTY "):
                parts["answers without evidence"].append(f"{who} {l[6:]}")
            elif re.match(r"ENDED .* with [^0]", l) or l.startswith("::error::stuck") or l.startswith("##[error]stuck"):
                parts["how they ended"].append(f"{who} {l}")
    for name, all_ in parts.items():
        print(f"\n== {name}: {len(all_)}")
        for x in all_:
            print("\n".join(y[:640] for y in x.split("\n")))
    print("\n== freezes we caused, by cause")
    for k, c in sorted(kinds.items()):
        print(f"{k:<14}", ", ".join(f"{m} {n}" for m, n in c.most_common()))
    print("\n== why not sure about them")
    for d, n in doubts.most_common(14):
        print(n, d)
    print(f"\n== {len(people)} people")
    for w, s in last.items():
        if s != "played":
            print(f"NOT PLAYED TO THE END: {w}")
    print("ALL", json.dumps({k: round(v, 3) for k, v in total.items()}))


main(sys.argv[1])
