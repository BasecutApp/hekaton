# Held-out report from the raw results and traces of one run folder.
# Usage: python heldout_report.py <run folder> [--voids voids.json] [--cap 180]
#   <run folder> is for example web-agent-bench\results\runs\heldout1
#   voids.json is a list of {"driver": ..., "task": ..., "reason": ...}: those passes count as NOT passed and are listed.
# Writes the same numbers as JSON to <run folder>\heldout-report.json.
#
# Definitions (fixed here so they cannot drift):
#  - total: number of recorded results (one per task and rep) of the driver.
#  - passed: result.success, minus voids. passed_browser_only: passes on the 44 browser-only tasks;
#    passed_desktop: passes on the 5 desktop tasks (file-upload, file-credentials, combination-lock,
#    resume-challenge, tab-sync).
#  - median_s: wall seconds from the result file (for Hekaton this includes launchMs), with a capped run
#    (error "exceeded Ns rep cap") counted as the cap. median_s_no_capped: the same without capped runs.
#  - median_tokens: true tokens, from the trace's final `sdk_result.usage`: input_tokens +
#    cache_read_input_tokens + cache_creation_input_tokens + output_tokens (the harness counter is not used).
#    Runs with no sdk_result have no value and are left out. Capped runs are always left out (rule 12).
#    token_fields: the median of each of the 4 fields on its own (they do not add up to median_tokens).
#  - tasks (in the JSON only): one row per task with each driver's state: pass, fail, capped, void.
#  - median_calls and zero-call runs: tool calls seen by the guard (`tool_start` events) minus ToolSearch;
#    if a run has no trace, the result's toolCalls.
#  - refused: `tool_blocked` events. Counted per driver.
#  - start-up faults: in the trace `init` event no MCP server is listed, or a server is failed / errored /
#    disconnected / needs-auth (status "pending" is normal: the server connects while the first reply is
#    written), or the run ended with an error before the first `sdk_assistant` event.
import glob
import json
import os
import re
import statistics
import sys

DESKTOP = {"file-upload", "file-credentials", "combination-lock", "resume-challenge", "tab-sync"}
DRIVERS = ["hekaton", "hekaton-text", "playwright-mcp", "claude-in-chrome"]
BAD_STATUS = {"failed", "error", "disconnected", "needs-auth"}
TOKEN_FIELDS = [("input", "input_tokens"), ("cache_read", "cache_read_input_tokens"),
                ("cache_write", "cache_creation_input_tokens"), ("output", "output_tokens")]

args = sys.argv[1:]
if not args:
    sys.exit("usage: heldout_report.py <run folder> [--voids voids.json] [--cap 180]")
run = args[0]
voids_file = args[args.index("--voids") + 1] if "--voids" in args else None
cap_default = float(args[args.index("--cap") + 1]) if "--cap" in args else 180.0
voids = {}
if voids_file:
    for v in json.load(open(voids_file, encoding="utf-8")):
        voids[(v["driver"], v["task"])] = v.get("reason", "")


def med(xs):
    return round(statistics.median(xs), 1) if xs else None


def trace_files(driver, task):
    d = os.path.join(run, "traces", driver)
    fs = [f for f in glob.glob(os.path.join(d, f"{task}__*.jsonl")) if not f.endswith((".stream.jsonl", ".daemon.jsonl"))]
    return sorted(fs)


def read_trace(f):
    info = {"tokens": None, "fields": None, "calls": 0, "blocked": 0, "fault": False}
    first_assistant = False
    init_seen = False
    run_end_error = False
    for line in open(f, encoding="utf-8", errors="replace"):
        try:
            d = json.loads(line)
        except Exception:
            continue
        k = d.get("kind")
        if k == "sdk_system" and d.get("msg", {}).get("subtype") == "init":
            init_seen = True
            servers = d["msg"].get("mcp_servers") or []
            if not servers or any(str(s.get("status", "")).lower() in BAD_STATUS for s in servers):
                info["fault"] = True
        elif k == "sdk_assistant":
            first_assistant = True
        elif k == "tool_start" and d.get("tool") != "ToolSearch":
            info["calls"] += 1
        elif k == "tool_blocked":
            info["blocked"] += 1
        elif k == "sdk_result":
            u = d.get("msg", {}).get("usage") or {}
            info["fields"] = {name: int(u.get(key) or 0) for name, key in TOKEN_FIELDS}
            info["tokens"] = sum(info["fields"].values())
        elif k == "run_end" and d.get("error"):
            run_end_error = True
    if run_end_error and not first_assistant:
        info["fault"] = True
    if not init_seen and not first_assistant:
        info["fault"] = True
    return info


per = {}
for f in sorted(glob.glob(os.path.join(run, "*", "*", "*", "rep*.json"))):
    parts = f.replace("\\", "/").split("/")
    task, driver = parts[-3], parts[-2]
    if driver not in DRIVERS:
        continue
    try:
        r = json.load(open(f, encoding="utf-8"))
    except Exception:
        continue
    rep = int(re.sub(r"\D", "", parts[-1]) or 1)
    per.setdefault(driver, []).append((task, rep, r))

out = {}
grid = {}
for driver in DRIVERS:
    rows = per.get(driver, [])
    if not rows:
        continue
    passed = pb = pd = nb = nd = 0
    secs_cap, secs_nocap, toks, calls = [], [], [], []
    refused = zero = faults = capped = 0
    misses, voided = [], []
    fields = {name: [] for name, _ in TOKEN_FIELDS}
    for task, rep, r in rows:
        is_desktop = task in DESKTOP
        nd += is_desktop
        nb += not is_desktop
        ok = bool(r.get("success"))
        state = "pass" if ok else "fail"
        if ok and (driver, task) in voids:
            ok = False
            state = "void"
            voided.append(f"{task} ({voids[(driver, task)]})")
        if ok:
            passed += 1
            pb += not is_desktop
            pd += is_desktop
        else:
            misses.append(task)
        err = str(r.get("error") or "")
        m = re.search(r"exceeded (\d+)s rep cap", err)
        if m:
            capped += 1
            if state == "fail":
                state = "capped"
            secs_cap.append(float(m.group(1)))
        else:
            secs_cap.append(r.get("durationMs", 0) / 1000.0)
            secs_nocap.append(r.get("durationMs", 0) / 1000.0)
        tf = trace_files(driver, task)
        n_calls = r.get("toolCalls", 0)
        if tf:
            t = read_trace(tf[min(rep, len(tf)) - 1])
            n_calls = t["calls"]
            refused += t["blocked"]
            faults += t["fault"]
            # Rule 12: token medians leave out capped runs.
            if t["tokens"] is not None and not m:
                toks.append(t["tokens"])
                for name, _ in TOKEN_FIELDS:
                    fields[name].append(t["fields"][name])
        calls.append(n_calls)
        zero += n_calls == 0
        grid.setdefault(task, {"id": task, "desktop": is_desktop})[driver] = state
    out[driver] = {
        "passed": passed, "total": len(rows),
        "passed_browser_only": pb, "total_browser_only": nb,
        "passed_desktop": pd, "total_desktop": nd,
        "median_s": med(secs_cap), "median_s_no_capped": med(secs_nocap), "capped_runs": capped,
        "median_tokens": int(statistics.median(toks)) if toks else None, "runs_with_tokens": len(toks),
        "token_fields": {name: (int(statistics.median(v)) if v else None) for name, v in fields.items()},
        "median_calls": med(calls), "refused_calls": refused, "zero_call_runs": zero, "startup_faults": faults,
        "misses": sorted(misses), "voided": voided,
    }

out["tasks"] = [grid[t] for t in sorted(grid)]
json.dump(out, open(os.path.join(run, "heldout-report.json"), "w", encoding="utf-8"), indent=2)
tasks_out = out.pop("tasks")
print(f"Held-out report for {run} (cap counted as {cap_default:.0f} s when the error text has no number)")
for d, o in out.items():
    print(f"\n## {d}")
    print(f"  passed {o['passed']} of {o['total']} | browser-only {o['passed_browser_only']} of {o['total_browser_only']} | desktop {o['passed_desktop']} of {o['total_desktop']}")
    print(f"  median seconds: {o['median_s']} (capped runs counted as cap, {o['capped_runs']} capped) | {o['median_s_no_capped']} without capped runs")
    print(f"  median true tokens: {o['median_tokens']} (over {o['runs_with_tokens']} runs, capped runs left out) | median tool calls: {o['median_calls']}")
    print(f"  median of each token field: {o['token_fields']}")
    print(f"  refused calls: {o['refused_calls']} | runs with 0 tool calls: {o['zero_call_runs']} | start-up faults: {o['startup_faults']}")
    print(f"  misses ({len(o['misses'])}): {', '.join(o['misses']) or 'none'}")
    if o["voided"]:
        print(f"  voided passes: {'; '.join(o['voided'])}")
sys.exit(0)
