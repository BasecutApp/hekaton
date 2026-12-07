"""Scripted check of the round 1 form target: the 12-field form filled and submitted in 3 `computer` calls
or fewer, with the result line readable as text (no picture).

No model is involved: the calls are the ones a model should make. Success is judged from the qa_server log.

Usage: python form_check.py <hekaton.exe> <qa_log.jsonl> [--label new] [--state-root DIR] [--port N] [--browser brave.exe]
TAKES THE SCREEN: it opens a browser tab and the fill types into the page. Ask the owner first.
The daemon is the exe's own test daemon (see round_bench.py); it must already be acknowledged.
"""
import argparse
import json
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import round_bench as rb  # noqa: E402

ap = argparse.ArgumentParser()
ap.add_argument("exe")
ap.add_argument("log")
ap.add_argument("--label", default="new")
ap.add_argument("--state-root", default=str(Path.home() / "hk-bench-state"))
ap.add_argument("--port", type=int, default=47922)
ap.add_argument("--browser", default="brave.exe")
ap.add_argument("--daemon-args", default="daemon --no-hotkey")
a = ap.parse_args()

target = rb.Target(a.label, a.exe, a.port, a.state_root, a.daemon_args)
run = f"r1check{int(time.time())}"
calls = [
    {"action": "open_app", "text": f"http://localhost:8765/form?run={run}", "browser": a.browser, "shot": False},
    {"actions": [
        {"action": "fill", "params": {
            "Full name": "Dana Whitfield", "Email": "dana.whitfield@example.com", "Phone": "555-0142",
            "Company": "Northwind Cabs", "Role": "Manager", "Fleet size": "48", "Start date": "2027-01-15",
            "Plan": "Pro", "Airport": True, "Wheelchair": False, "Parcel": True, "State": "Missouri",
            "Notes": "Call after 3 pm. Gate code is not needed.", "I agree to the terms": True}},
        {"action": "click_text", "text": "Submit sign-up"},
    ], "shot": False, "only_apps": [a.browser]},
]
out = {"run": run, "calls": []}
for c in calls:
    text, ms, rc = rb.hk_call(target, c)
    out["calls"].append({"payload": c, "ms": round(ms), "rc": rc, "chars": len(text), "reply": text})
    print(f"--- call {len(out['calls'])}: {round(ms)} ms, {len(text)} chars, rc {rc}\n{text}\n")
    time.sleep(0.5)
time.sleep(1.0)
score = None
for line in Path(a.log).read_text(encoding="utf-8").splitlines():
    rec = json.loads(line)
    if rec.get("run") == run and "score" in rec:
        score = rec
out["server"] = score
out["saved_line_in_text"] = any("Saved. Reference" in c["reply"] for c in out["calls"])
out["pictures"] = sum(c["reply"].count('"data"') for c in out["calls"])
print(json.dumps({k: v for k, v in out.items() if k != "calls"}, indent=1))
Path(a.log).with_name(f"form_check-{run}.json").write_text(json.dumps(out, indent=1), encoding="utf-8")
