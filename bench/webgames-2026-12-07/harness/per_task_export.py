# Per-task export for charts: seconds and state per tool, from a run folder and its heldout-report.json.
# Usage: python per_task_export.py <run folder> <out json> [run log]
# With a run log (the "=== task N/49 <id> order=..." lines), tasks are listed in the order they ran and each
# row carries `n` (1-based position) and `order` (the order the 4 tools took their turns on that task).
# Seconds: wall seconds of the run (Hekaton includes its browser launch); a capped run counts as the cap.
# State comes from heldout-report.json (pass, fail, capped, void), so voids are applied if the report had them.
import glob, json, os, re, sys
run, out = sys.argv[1], sys.argv[2]
rep = json.load(open(os.path.join(run, "heldout-report.json"), encoding="utf-8"))
DRIVERS = ["hekaton", "hekaton-text", "playwright-mcp", "claude-in-chrome"]
rows, totals = [], {d: 0.0 for d in DRIVERS}
seq = {}
if len(sys.argv) > 3:
    for line in open(sys.argv[3], encoding="utf-8", errors="replace"):
        m = re.match(r"=== task (\d+)/\d+ (\S+) order=(\S+)", line)
        if m:
            seq[m.group(2)] = (int(m.group(1)), m.group(3).split(","))
tasks = sorted(rep["tasks"], key=lambda t: seq.get(t["id"], (9999, []))[0]) if seq else rep["tasks"]
for t in tasks:
    row = {"id": t["id"], "desktop": t["desktop"]}
    if t["id"] in seq:
        row["n"], row["order"] = seq[t["id"]]
    for d in DRIVERS:
        fs = glob.glob(os.path.join(run, "*", t["id"], d, "rep*.json"))
        if not fs:
            continue
        r = json.load(open(fs[0], encoding="utf-8"))
        m = re.search(r"exceeded (\d+)s rep cap", str(r.get("error") or ""))
        s = float(m.group(1)) if m else round(r.get("durationMs", 0) / 1000.0, 1)
        row[d] = {"s": s, "state": t.get(d)}
        totals[d] += s
    rows.append(row)
json.dump({"tasks": rows, "total_seconds": {d: round(v, 1) for d, v in totals.items()}}, open(out, "w", encoding="utf-8"), indent=1)
print({d: round(v, 1) for d, v in totals.items()})
