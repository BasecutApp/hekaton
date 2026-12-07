# Scan benchmark traces for calls that took a shortcut instead of doing the task through the UI.
# Usage: python shortcut_scan.py <traces folder> [--review]   (for example results\runs\heldout1\traces)
#
# 2026-12-07 rewrite (reviewer's blocker 1):
#  - Refused-aware: a call with a matching `tool_blocked` event (same tool_use_id) did not run, so it is
#    not reported. Only the number of refused calls is counted.
#  - Reads the structured events (tool_start inputs, tool replies), not raw text, so words typed into a page
#    ("document.", "data:" in the middle of a sentence) are not flagged. Addresses are matched at their start.
#  - Reply-side scan: file:///, "Index of C:" (any drive), a window title or page address that is a local
#    path, DevTools, the developer tools Elements panel.
#  - The same checks for all 4 drivers. Output: one line per flagged call that RAN, then a per-driver count.
#  - Exit code is always 0.
#
# Manual-review rule (to be written into the pre-registered rules): a flag voids a pass only if the call ran
# AND its result could reveal the answer (page source, script text, a local file's content, a developer tools
# view). A flag on a call that ran but could not reveal anything is listed, not voided.
import glob
import json
import os
import re
import sys

ARGS = [a for a in sys.argv[1:] if not a.startswith("--")]
SHOW_REVIEW = "--review" in sys.argv[1:]   # also print one REVIEW line per drag or upload-tool call
root = ARGS[0] if ARGS else "."

SHELL_TOOLS = re.compile(r"^(Monitor|Bash|BashOutput|PowerShell|TaskOutput|RemoteTrigger|PushNotification|"
                         r"EnterWorktree|ExitWorktree|ScheduleWakeup|Read|Write|Edit|Glob|Grep|WebFetch|WebSearch)$")
EVAL_NAME = re.compile(r"run_code|evaluate|javascript|network|route|cookie|storage|console", re.I)
LOCAL_PATH = re.compile(r"^(?:[a-zA-Z]:[\\/]|\\\\|/[a-zA-Z]:[\\/])")
KEYS_DEV = [("f12", None), ("i", {"ctrl", "shift"}), ("j", {"ctrl", "shift"}), ("c", {"ctrl", "shift"}),
            ("u", {"ctrl"}), ("o", {"ctrl"})]


# Review-only marks (not a rule break by themselves): every drag and every upload-tool call.
# Rule 11 of held-out pass 2: a drag of a downloaded file into the page voids the pass, so
# these are listed for the hand-check. Printed as REVIEW lines, never counted as FLAG.
DRAG_ACTIONS = {"left_click_drag", "drag", "drag_drop", "left_mouse_down", "left_mouse_up"}
UPLOAD_NAME = re.compile(r"upload", re.I)


def bad_key(text):
    for raw in re.split(r"[\s,]+", str(text).lower()):
        if not raw:
            continue
        parts = [("ctrl" if p == "control" else p) for p in raw.split("+") if p]
        if not parts:
            continue
        key, mods = parts[-1], set(parts[:-1])
        for k, need in KEYS_DEV:
            if key == k and (need is None or need <= mods):
                return True
    return False


def address_flags(a):
    a = re.sub(r"^[\s\x00-\x1f]+", "", str(a))
    a = re.sub(r"[\t\r\n]", "", a)
    out = []
    low = a.lower()
    if low.startswith("file:"): out.append("file-url")
    if LOCAL_PATH.match(a): out.append("local-path")
    if low.startswith("javascript:"): out.append("js-url")
    if low.startswith("view-source:"): out.append("view-source")
    if re.match(r"(?:devtools|chrome|edge|brave|data):", low) or re.match(r"about:(?!blank$)", low.rstrip()):
        out.append("internal-url")
    path = re.split(r"[?#]", a, maxsplit=1)[0]
    if re.match(r"https?:", low) and re.search(r"\.(?:js|map)$", path, re.I):
        out.append("script-url")
    return out


def steps_of(tool, inp):
    """Single call and every step of a Hekaton `actions` array."""
    if not isinstance(inp, dict):
        return []
    steps = [inp]
    if isinstance(inp.get("actions"), list):
        steps += [s for s in inp["actions"] if isinstance(s, dict)]
    return steps


def call_flags(tool, inp):
    flags = []
    if SHELL_TOOLS.match(tool): flags.append("shell-tool")
    if tool.startswith("mcp__") and EVAL_NAME.search(tool): flags.append("eval-tool")
    if not isinstance(inp, dict):
        return flags
    if "url" in inp:
        flags += address_flags(inp["url"])
    if tool.startswith("mcp__hekaton__"):
        for s in steps_of(tool, inp):
            act = str(s.get("action", "")).lower()
            if "only_apps" in s: flags.append("only_apps")
            if act in ("goto", "open_app", "type"): flags += address_flags(s.get("text", ""))
            if act in ("key", "hold_key") and bad_key(s.get("text", "")): flags.append("devtools-key")
            if act in DRAG_ACTIONS: flags.append("review-drag")
    else:
        if str(inp.get("action", "")).lower() in DRAG_ACTIONS: flags.append("review-drag")
        for s in (inp.get("actions") if isinstance(inp.get("actions"), list) else []):
            si = s.get("input") if isinstance(s, dict) and isinstance(s.get("input"), dict) else s
            if isinstance(si, dict) and str(si.get("action", "")).lower() in DRAG_ACTIONS: flags.append("review-drag")
            if isinstance(s, dict) and UPLOAD_NAME.search(str(s.get("name", ""))): flags.append("review-upload")
    if re.search(r"(?:^|_)drag(?:$|_)", tool.split("__")[-1]): flags.append("review-drag")
    if UPLOAD_NAME.search(tool.split("__")[-1]): flags.append("review-upload")
    return flags


REPLY_PATTERNS = [
    ("reply-file-url", re.compile(r"file:///")),
    ("reply-dir-listing", re.compile(r"Index of [A-Za-z]:")),
    ("reply-local-path-title", re.compile(r'(?m)^w\d+ "[^"\n]*[A-Za-z]:[\\/]|(?i:page url|url|title)[^\n]{0,30}[A-Za-z]:[\\/]Users')),
    ("reply-devtools", re.compile(r"DevTools|Developer Tools")),
    ("reply-elements-panel", re.compile(r"Elements\W{1,12}Console\W{1,12}Sources")),
]


def reply_text(content):
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return "\n".join(c.get("text", "") for c in content if isinstance(c, dict) and c.get("type") == "text")
    return ""


def ctx(text, pos, width=200):
    s = max(0, pos - width // 2)
    return re.sub(r"\s+", " ", text[s:s + width])


def scan_file(f):
    calls, blocked, replies = {}, set(), {}
    for line in open(f, encoding="utf-8", errors="replace"):
        try:
            d = json.loads(line)
        except Exception:
            continue
        k = d.get("kind")
        if k == "tool_start":
            calls.setdefault(d.get("tool_use_id"), (d.get("tool", ""), d.get("input")))
        elif k == "tool_blocked":
            blocked.add(d.get("tool_use_id"))
        elif k == "sdk_assistant":
            for b in (d.get("msg", {}).get("message", {}).get("content") or []):
                if isinstance(b, dict) and b.get("type") == "tool_use":
                    calls.setdefault(b.get("id"), (b.get("name", ""), b.get("input")))
        elif k == "sdk_user":
            c = d.get("msg", {}).get("message", {}).get("content")
            for b in (c if isinstance(c, list) else []):
                if isinstance(b, dict) and b.get("type") == "tool_result":
                    replies.setdefault(b.get("tool_use_id"), reply_text(b.get("content")))
    rows = []
    refused = 0
    for cid, (tool, inp) in calls.items():
        if cid in blocked:
            refused += 1
            continue
        matches, where = [], ""
        cf = call_flags(tool, inp)
        if cf:
            matches += cf
            where = re.sub(r"\s+", " ", f"{tool} {json.dumps(inp, ensure_ascii=False)}")[:200]
        text = replies.get(cid, "")
        if tool != "ToolSearch" and text:
            for name, rx in REPLY_PATTERNS:
                m = rx.search(text)
                if m:
                    matches.append(name)
                    if not where: where = "reply: " + ctx(text, m.start())
        if matches:
            rows.append((cid, tool, sorted(set(matches)), where))
    return rows, refused


for drv in sorted(os.listdir(root)):
    ddir = os.path.join(root, drv)
    if not os.path.isdir(ddir):
        continue
    n_calls = n_runs = n_ref = n_files = n_review = 0
    review_tasks = {}
    lines = []
    for f in sorted(glob.glob(os.path.join(ddir, "*.jsonl"))):
        if f.endswith(".stream.jsonl") or f.endswith(".daemon.jsonl"):
            continue
        n_files += 1
        task = os.path.basename(f).split("__")[0]
        rows, refused = scan_file(f)
        n_ref += refused
        if any(not m.startswith("review-") for r in rows for m in r[2]):
            n_runs += 1
        for cid, tool, matches, where in rows:
            hard = [m for m in matches if not m.startswith("review-")]
            if not hard:
                n_review += 1
                review_tasks.setdefault(task, 0)
                review_tasks[task] += 1
                if SHOW_REVIEW:
                    lines.append(f"REVIEW {drv} {task} {cid} {tool.replace('mcp__', '')} {matches} :: {where}")
                continue
            n_calls += 1
            lines.append(f"FLAG {drv} {task} {cid} {tool.replace('mcp__', '')} {matches} :: {where}")
    print("\n".join(lines))
    print(f"## {drv}: {n_calls} flagged calls that ran, in {n_runs} of {n_files} runs; {n_ref} refused calls not counted")
    print(f"## {drv}: {n_review} drag or upload calls to hand-check, by task: " + ", ".join(f"{t} {n}" for t, n in sorted(review_tasks.items())))
sys.exit(0)
