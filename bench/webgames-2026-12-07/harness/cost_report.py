# Real API cost per tool for one run folder, from each trace's final `sdk_result` record
# (`total_cost_usd`, the SDK's own figure at the model's API prices). Runs with no final record
# (capped before the end) have no cost and are counted apart.
# Usage: python cost_report.py <run folder> [out json]
import glob, json, os, statistics, sys
run = sys.argv[1]
DRIVERS = ["hekaton", "hekaton-text", "playwright-mcp", "claude-in-chrome"]
out = {}
for d in DRIVERS:
    costs, missing, per_task = [], [], {}
    for f in sorted(glob.glob(os.path.join(run, "traces", d, "*.jsonl"))):
        if f.endswith((".stream.jsonl", ".daemon.jsonl")):
            continue
        task = os.path.basename(f).split("__")[0]
        c = None
        model_usage = None
        for line in open(f, encoding="utf-8", errors="replace"):
            if '"sdk_result"' not in line:
                continue
            try:
                e = json.loads(line)
            except Exception:
                continue
            if e.get("kind") == "sdk_result":
                c = e.get("msg", {}).get("total_cost_usd")
                model_usage = e.get("msg", {}).get("modelUsage")
        if c is None:
            missing.append(task)
        else:
            costs.append(c); per_task[task] = round(c, 4)
    out[d] = {"runs_with_cost": len(costs), "runs_without": missing, "sum_usd": round(sum(costs), 2),
              "mean_usd": round(statistics.mean(costs), 4), "median_usd": round(statistics.median(costs), 4),
              "per_task": per_task}
# same-task comparison: only tasks where every tool has a cost
common = set.intersection(*[set(out[d]["per_task"]) for d in DRIVERS])
for d in DRIVERS:
    out[d]["sum_usd_common_tasks"] = round(sum(out[d]["per_task"][t] for t in common), 2)
out["common_tasks"] = len(common)
if len(sys.argv) > 2:
    json.dump(out, open(sys.argv[2], "w", encoding="utf-8"), indent=1)
for d in DRIVERS:
    o = out[d]
    print(f"{d}: runs with cost {o['runs_with_cost']}, without {len(o['runs_without'])} {o['runs_without']}; sum ${o['sum_usd']}, mean ${o['mean_usd']}, median ${o['median_usd']}; sum on {len(common)} common tasks ${o['sum_usd_common_tasks']}")
