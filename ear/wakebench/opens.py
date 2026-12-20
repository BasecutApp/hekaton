"""Counts the times Talk would have opened in sim.py results, against the recordings' labels: an open
near a "hey Hekaton" line is a wake, any other is a false open. Also counts why each open happened,
from the ear's own log line.

    python opens.py SET_DIR RESULTS.json [RESULTS.json ...]
"""
import json, re, sys
from collections import Counter
from pathlib import Path

RATE = 16000


def main():
    base = Path(sys.argv[1])
    res = {}
    for f in sys.argv[2:]:
        res.update(json.load(open(f)))
    print("| recording | hours | wakes opened | false opens | per hour |")
    print("|---|---|---|---|---|")
    falses, why, nf, nh = [], Counter(), 0, 0.0
    for name in sorted(res):
        r = res[name]
        lab = json.load(open(base / f"{name}.json")) if (base / f"{name}.json").exists() else {}
        pos = lab.get("pos", [])
        clips = lab.get("clips", [])
        opens = [e for e in r["events"] if e["kind"] == "open"]
        for e in r["events"]:
            if e["kind"] == "log" and e["text"].startswith("opens Talk because of"):
                why[re.sub(r'\(".*?"\)', "(...)", e["text"])[:120]] += 1
        hit, used = 0, set()
        for j, L in enumerate(pos):
            to = min(L["end"] + 9 * RATE, pos[j + 1]["start"] - RATE // 2 if j + 1 < len(pos) else 1 << 60)
            w = [i for i, e in enumerate(opens) if L["start"] - RATE // 2 <= e["pos"] <= to and i not in used]
            if w:
                hit += 1
                used.add(w[0])
        false = [e for i, e in enumerate(opens) if i not in used]
        for e in false:
            near = [c["text"] for c in clips if c["start"] - RATE <= e["pos"] <= c["end"] + 5 * RATE]
            falses.append(f"{name}: opened with {e['first']!r}" + (f" for {near[-1]!r}" if near else ""))
        hours = r["audio_s"] / 3600
        if not pos and name != "N_hard":  # sound-alikes ("hey Hekate") are counted on their own
            nf += len(false)
            nh += hours
        print(f"| {name} | {hours:.2f} | {f'{hit}/{len(pos)}' if pos else ''} | {len(false)} | {len(false) / hours:.2f} |")
    if nh:
        print(f"\nrecordings with no wake word (sound-alikes apart): {nf} false opens in {nh:.1f} h = {nf / nh:.2f} per hour")
    print("\nfalse opens:")
    print("\n".join(falses[:60]))
    if why:
        print("\nwhy it opened:")
        for k, v in why.most_common(12):
            print(f"{v}  {k}")


if __name__ == "__main__":
    main()
