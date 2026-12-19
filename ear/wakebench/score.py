"""Scores sim.py results against the test set's labels.

    python score.py SET_DIR RESULTS.json [RESULTS.json ...]
"""
import json, sys
from collections import defaultdict
from pathlib import Path

RATE = 16000
CORES = 24


def main():
    base = Path(sys.argv[1])
    res = {}
    for f in sys.argv[2:]:
        res.update(json.load(open(f)))
    rows, missed, falses = [], defaultdict(list), []
    tot = defaultdict(float)
    for name in sorted(res):
        r = res[name]
        lab = json.load(open(base / f"{name}.json"))
        ev = r["events"]
        if any(e["kind"] == "log" for e in ev):  # the ear says when it heard its name
            wakes = [e for e in ev if e["kind"] == "log" and e["text"].startswith("heard its name")]
        else:  # older runs: a look that read the name
            wakes = [e for e in ev if e["kind"] == "spot" and e["wake"] and e["n"] <= 3.1 * RATE]
        opens = [e for e in ev if e["kind"] == "open"]
        stops = [e for e in ev if e["kind"] == "send" and e["event"] == "done" and e["text"] == "stop"]
        pos = lab.get("pos", [])
        hit, delays, used = 0, [], set()
        for L in pos:
            lo, hi = L["start"] - RATE // 2, L["end"] + 4 * RATE
            w = [i for i, e in enumerate(wakes) if lo <= e["pos"] <= hi]
            if w:
                hit += 1; used.update(w)
                o = [e for e in opens if e["pos"] >= wakes[w[0]]["pos"]]
                if o:
                    delays.append((o[0]["pos"] - L["end"]) / RATE)
            else:
                missed[name].append(L["text"] + "  <" + L["key"].split("_", 1)[1] + ">  heard: " +
                                    " | ".join(e["text"] for e in ev if e["kind"] == "spot" and lo - 25 * RATE <= e["pos"] <= hi))
        false = [e for i, e in enumerate(wakes) if i not in used]
        clips = lab.get("clips", [])
        for e in false:
            near = [c["text"] for c in clips if c["start"] - RATE <= e["pos"] <= c["end"] + 4 * RATE]
            falses.append(f"{name}: heard '{e['text']}'" + (f" for '{near[0]}'" if near else ""))
        hours = r["audio_s"] / 3600
        st = r["stats"]
        cpu = st.get("cpu_s", 0) / max(r["audio_s"], 1) * 100 / CORES
        delays.sort()
        rows.append((name, f"{r['audio_s'] / 60:.0f}", f"{hit}/{len(pos)}" if pos else "",
                     f"{100 * hit / len(pos):.0f}%" if pos else "", len(false),
                     f"{len(false) / hours:.1f}" if not pos else "", len(stops),
                     f"{delays[len(delays) // 2]:.1f}" if delays else "", st.get("reads", 0),
                     f"{st.get('read_s', 0) / max(st.get('reads', 1), 1):.2f}", f"{cpu:.2f}%"))
        tot["hit"] += hit; tot["pos"] += len(pos)
        if not pos and name.startswith("N_") and name != "N_hard":
            tot["nfalse"] += len(false); tot["nhours"] += hours
    print("| stream | min | woke | rate | false wakes | per hour | stops | median delay s | reads | s/read | CPU (all cores) |")
    print("|---|---|---|---|---|---|---|---|---|---|---|")
    for r in rows:
        print("| " + " | ".join(str(x) for x in r) + " |")
    if tot["pos"]:
        print(f"\nall wakes: {int(tot['hit'])}/{int(tot['pos'])} = {100 * tot['hit'] / tot['pos']:.1f}%")
    if tot["nhours"]:
        print(f"false wakes on no-wake audio: {int(tot['nfalse'])} in {tot['nhours']:.1f} h = {tot['nfalse'] / tot['nhours']:.2f} per hour")
    print("\nfalse wakes:"); print("\n".join(falses[:80]))
    print("\nmissed:")
    for k, v in missed.items():
        print(f"## {k} ({len(v)})"); print("\n".join(v[:40]))


if __name__ == "__main__":
    main()
