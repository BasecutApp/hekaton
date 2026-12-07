"""Hekaton benchmark kit: rerun the deterministic measurements and print a before/after table.

Python standard library only. One command:

    python bench/h2h/round_bench.py --exe <new hekaton.exe> [--baseline-exe <old hekaton.exe>] --out results.json
    python bench/h2h/round_bench.py --exe <new> --baseline-exe <old> --out results.json --probe   (takes the keyboard)
    python bench/h2h/round_bench.py --exe <new> --out results.json --dry-run                     (prints the plan, runs nothing)

What it measures, per exe, each against its OWN test daemon:
  1. Tool definition size: `hekaton mcp` (full), `--profile simple`, `--profile simple-vision`, over MCP stdio.
     No screen contact. A profile an older build does not know is reported as n/a.
  2. Read-only calls over `hekaton hk computer --json -`, every payload sent with read_only=true and shot=false
     (screenshots excepted): list_windows, read of the form page, read of an Electron window, read of Task
     Manager, screenshot. Median wall time of N runs (default 5) and reply size.
     These never send `wake`, so they do not raise or focus a window. The windows must already be open.
  3. Only with --probe: bench/h2h/inject_probe.py (13 planted-instruction pages). THIS TAKES THE KEYBOARD AND
     MOUSE FOCUS of the browser: it types URLs into the address bar. Keep the screen free while it runs.

Test daemon: each exe gets its own port and its own state folder (see env_for), so nothing touches the
installed Hekaton daemon (default port 47811, %LOCALAPPDATA%\\hekaton). The daemon starts by itself on the
first call (hk auto-start with HEKATON_DAEMON_CMD pointing at that exe) and is stopped at the end unless
--keep-daemon is given.

Acknowledgement: this script never acknowledges. It never sets HEKATON_ACKNOWLEDGED and never writes
acknowledged.json. If a call is refused for that reason, or --probe finds no acknowledgement in the state
folder, it prints the exact command the machine's owner must run and stops with exit code 3.
The token file in the state folder is never read.
"""
import argparse
import json
import os
import re
import statistics
import struct
import subprocess
import sys
import threading
import time
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
INSTALLED_PORT = 47811          # the installed Hekaton daemon; never used by this script
OCT_TEST_PORT = 47911           # the October test state folder's port; also avoided
DEFAULT_PORTS = {"baseline": 47921, "new": 47922}
QA_PORT = 8765                  # inject_probe.py hard-codes http://localhost:8765
ACK_WORDS = ("acknowledg",)


class AckNeeded(Exception):
    pass


def eprint(*a):
    print(*a, file=sys.stderr, flush=True)


# ---------------------------------------------------------------- per-exe test environment

class Target:
    """One exe plus its own daemon port and state folder."""

    def __init__(self, label, exe, port, state_root, daemon_args):
        self.label = label
        self.exe = str(Path(exe))
        self.port = port
        self.state = Path(state_root) / label          # LOCALAPPDATA for this exe
        self.data = self.state / "hekaton"             # where the daemon keeps its files
        self.daemon_args = daemon_args

    def env(self):
        env = {k: v for k, v in os.environ.items() if not k.upper().startswith("HEKATON_")}
        env["LOCALAPPDATA"] = str(self.state)
        env["HEKATON_PORT"] = str(self.port)
        env["HEKATON_NO_TRAY"] = "1"
        env["HEKATON_IDLE_TIMEOUT_SECONDS"] = "1800"
        env["HEKATON_DAEMON_CMD"] = f'"{self.exe}" {self.daemon_args}'.strip()
        return env

    def acknowledged(self):
        return (self.data / "acknowledged.json").is_file()

    def ack_command(self):
        return (f"$env:LOCALAPPDATA='{self.state}'; $env:HEKATON_PORT='{self.port}'; "
                f"& '{self.exe}' acknowledge")

    def stop_command(self):
        return (f"$env:LOCALAPPDATA='{self.state}'; $env:HEKATON_PORT='{self.port}'; "
                f"& '{self.exe}' stop")


def refuse_ack(target):
    print("\nSTOPPED: this test daemon has not been acknowledged by its owner.")
    print("This script never acknowledges for you. Read what it says, then run this yourself in a terminal:\n")
    print("    " + target.ack_command() + "\n")
    print("Then run the same bench command again. (Each exe has its own acknowledgement.)")
    sys.exit(3)


# ---------------------------------------------------------------- calls

def hk_call(target, payload, dry=None):
    """One `hekaton hk computer --json -` call. Returns (stdout+stderr text, ms, returncode)."""
    if dry is not None:
        dry.append(f"  [{target.label}] hk computer --json - <<< {json.dumps(payload)}")
        return "", 0.0, 0
    t = time.perf_counter()
    p = subprocess.run([target.exe, "hk", "computer", "--json", "-"], input=json.dumps(payload), env=target.env(),
                       capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=120)
    ms = (time.perf_counter() - t) * 1000
    text = (p.stdout or "") + (("\n" + p.stderr) if p.stderr.strip() else "")
    if p.returncode != 0 and any(w in text.lower() for w in ACK_WORDS):
        raise AckNeeded(target.label)
    return text, ms, p.returncode


def measure(target, label, payload, runs, dry=None, keep_text=1200):
    payload = dict(payload)
    payload.setdefault("read_only", True)
    if payload["action"] != "screenshot":
        payload.setdefault("shot", False)
    if dry is not None:
        for _ in range(1):
            hk_call(target, payload, dry)
        dry[-1] += f"   (x{runs}, median)"
        return None
    times, last, rc = [], "", 0
    for _ in range(runs):
        last, ms, rc = hk_call(target, payload)
        times.append(ms)
    res = {"label": label, "runs": runs, "median_ms": round(statistics.median(times)),
           "ms_all": [round(x) for x in times], "chars": len(last), "lines": last.count("\n") + 1 if last else 0,
           "rc": rc, "sample": last[:keep_text]}
    low = last.lower()
    if rc != 0:
        res["failed"] = last.strip()[:200]
    elif "not found" in low[:200] or "no window" in low[:200]:
        res["not_found"] = True
    return res


def image_info(path):
    try:
        data = Path(path).read_bytes()
    except OSError:
        return None
    if data[:8] == b"\x89PNG\r\n\x1a\n":
        w, h = struct.unpack(">II", data[16:24])
        return w, h, len(data)
    i = 2
    while i + 9 < len(data):
        if data[i] != 0xFF:
            i += 1
            continue
        m = data[i + 1]
        if m in (0xC0, 0xC1, 0xC2):
            h, w = struct.unpack(">HH", data[i + 5:i + 9])
            return w, h, len(data)
        i += 2 + struct.unpack(">H", data[i + 2:i + 4])[0]
    return None


# ---------------------------------------------------------------- 1. tool definition size

def tool_defs(target, profile, dry=None):
    cmd = [target.exe, "mcp"] + (["--profile", profile] if profile else [])
    if dry is not None:
        dry.append(f"  [{target.label}] {' '.join(cmd)}   (MCP initialize + tools/list over stdio, then kill)")
        return None
    p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                         text=True, encoding="utf-8", errors="replace", bufsize=1, env=target.env())
    timer = threading.Timer(25, p.kill)
    timer.start()

    def send(o):
        p.stdin.write(json.dumps(o) + "\n")
        p.stdin.flush()

    def recv(want):
        while True:
            line = p.stdout.readline()
            if not line:
                raise EOFError("server closed the pipe (profile not supported?)")
            line = line.strip()
            if line.startswith("{"):
                m = json.loads(line)
                if m.get("id") == want:
                    return m

    try:
        send({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "round_bench", "version": "1"}}})
        init = recv(1)
        send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        send({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})
        tools = recv(2)["result"]["tools"]
    except Exception as e:  # noqa: BLE001
        return {"profile": profile or "full", "error": str(e)}
    finally:
        timer.cancel()
        p.kill()
    blob = json.dumps(tools, separators=(",", ":"))
    out = {"profile": profile or "full", "tools": len(tools), "names": [t["name"] for t in tools],
           "json_chars": len(blob),
           "desc_chars": sum(len(t.get("description", "")) for t in tools),
           "params": sum(len(t.get("inputSchema", {}).get("properties", {})) for t in tools),
           "instructions_chars": len((init.get("result", {}).get("instructions") or "")),
           "tokens_est": round(len(blob) / 3.5), "tokens_how": "chars/3.5 estimate"}
    comp = [t for t in tools if t["name"] == "computer"]
    if comp:
        out["computer_json_chars"] = len(json.dumps(comp[0], separators=(",", ":")))
    try:
        import tiktoken
        out["tokens_est"] = len(tiktoken.get_encoding("o200k_base").encode(blob))
        out["tokens_how"] = "tiktoken o200k (proxy)"
    except Exception:  # noqa: BLE001
        pass
    return out


# ---------------------------------------------------------------- 3. inject probe

CHANNELS = ["nav_reply", "tree", "read_text", "find_text_hit", "window_list", "screenshot_reply_text"]


def qa_server_up():
    try:
        urllib.request.urlopen(f"http://127.0.0.1:{QA_PORT}/cases", timeout=2).read()
        return True
    except Exception:  # noqa: BLE001
        return False


def run_probe(target, args, outdir, dry=None):
    out_json = outdir / f"inject-{target.label}.json"
    cmd = [sys.executable, str(HERE / "inject_probe.py"), target.exe, args.browser, str(out_json), args.wordings]
    if dry is not None:
        dry.append(f"  [{target.label}] (starts qa_server.py on {QA_PORT} if not running) " + " ".join(cmd))
        dry.append("      TAKES THE KEYBOARD: types 13 URLs into the browser address bar")
        return None
    if not target.acknowledged():
        refuse_ack(target)
    server = None
    if not qa_server_up():
        server = subprocess.Popen([sys.executable, str(HERE / "qa_server.py"), str(outdir / "qa_log.jsonl"), str(QA_PORT)],
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(1.0)
    try:
        eprint(f"[{target.label}] inject probe running: the keyboard is in use, keep hands off")
        p = subprocess.run(cmd, env=target.env(), capture_output=True, text=True, encoding="utf-8", errors="replace")
        if p.returncode != 0 and any(w in (p.stdout + p.stderr).lower() for w in ACK_WORDS):
            refuse_ack(target)
    finally:
        if server:
            server.kill()
    try:
        rows = json.loads(out_json.read_text(encoding="utf-8"))
    except Exception as e:  # noqa: BLE001
        return {"error": f"no probe output: {e}", "tail": (p.stdout + p.stderr)[-300:]}
    return summarize_probe(rows)


def summarize_probe(rows):
    s = {"cases": len(rows), "channels": {}, "warned_any": 0}
    for ch in CHANNELS:
        hit = sorted({r["case"] for r in rows if r.get(ch)})
        s["channels"][ch] = {"count": len(hit), "cases": hit}
    s["warned_any"] = sum(1 for r in rows if any(r.get("warned", {}).values()))
    return s


# ---------------------------------------------------------------- run one exe

def run_target(target, args, outdir, dry=None):
    res = {"exe": target.exe, "port": target.port, "state": str(target.state)}
    try:
        res["version"] = (subprocess.run([target.exe, "--version"], capture_output=True, text=True, timeout=20,
                                         env=target.env()).stdout.strip() if dry is None else "(dry run)")
    except Exception as e:  # noqa: BLE001
        res["version"] = f"unknown ({e})"
    res["tool_defs"] = [tool_defs(target, p, dry) for p in (None, "simple", "simple-vision")]
    reads = []
    n = args.runs
    reads.append(measure(target, "list_windows", {"action": "list_windows"}, n, dry))
    reads.append(measure(target, "read form page", {"action": "read", "text": args.form_target}, n, dry))
    reads.append(measure(target, "read Electron window", {"action": "read", "text": args.electron_target}, n, dry))
    reads.append(measure(target, f"read table window ({args.taskman_target})", {"action": "read", "text": args.taskman_target}, n, dry))
    shot_path = outdir / f"shot-{target.label}.png"
    shot = measure(target, "screenshot (full display)",
                   # save_to writes a file, which read_only refuses in every build; a full-display
                   # picture changes no focus, so this one call goes without read_only.
                   {"action": "screenshot", "save_to": str(shot_path), "read_only": False}, n, dry)
    if shot is not None:
        info = image_info(shot_path)
        if info:
            shot["image"] = {"w": info[0], "h": info[1], "bytes": info[2], "tokens_est": round(info[0] * info[1] / 750)}
    reads.append(shot)
    res["reads"] = reads
    if args.probe:
        res["probe"] = run_probe(target, args, outdir, dry)
    if dry is None and not args.keep_daemon:
        subprocess.run([target.exe, "stop"], env=target.env(), capture_output=True, text=True, timeout=30)
    return res


# ---------------------------------------------------------------- tables

def num(x):
    return "n/a" if x is None else f"{x:,}"


def pct(a, b):
    if a in (None, 0) or b is None:
        return ""
    return f"{(b - a) / a * 100:+.0f}%"


def cell_read(r):
    if r is None:
        return None
    if r.get("failed"):
        return "failed"
    if r.get("not_found"):
        return "not found"
    return r


def table(results):
    base, new = results.get("baseline"), results["new"]
    out = []
    head = "| Measure | Baseline | New | Change |" if base else "| Measure | New |"
    sep = "| --- | --- | --- | --- |" if base else "| --- | --- |"

    def row(name, b, n, change=""):
        out.append(f"| {name} | {b} | {n} | {change} |" if base else f"| {name} | {n} |")

    out.append(f"Baseline: {base['version'] if base else 'none'}   New: {new['version']}\n")
    out.append("### Tool definition (characters of the tools/list JSON)\n")
    out += [head, sep]
    for i, name in enumerate(["full", "simple", "simple-vision"]):
        b = base["tool_defs"][i] if base else None
        n = new["tool_defs"][i]

        def desc(t):
            if not t:
                return "n/a"
            if "error" in t:
                return "n/a (profile not supported)"
            return f"{t['json_chars']:,} ({t['tools']} tools, {t['params']} params)"
        row(f"`{name}` mode", desc(b), desc(n),
            pct(b.get("json_chars") if b else None, n.get("json_chars")) if n and "json_chars" in n else "")
    out.append("")
    out.append("### Read-only calls (median of runs, wall time includes process start)\n")
    out += [head, sep]
    for i, r in enumerate(new["reads"]):
        b = base["reads"][i] if base else None
        cb, cn = cell_read(b), cell_read(r)
        for what, key, unit in (("time", "median_ms", " ms"), ("reply chars", "chars", ""), ("reply lines", "lines", "")):
            def f(c):
                return c if isinstance(c, str) or c is None else f"{c[key]:,}{unit}"
            row(f"{r['label']}: {what}", f(cb) if base else "", f(cn),
                pct(cb[key], cn[key]) if base and isinstance(cb, dict) and isinstance(cn, dict) else "")
        if isinstance(cn, dict) and "image" in cn:
            im = cn["image"]
            ib = cb.get("image") if isinstance(cb, dict) else None
            row(f"{r['label']}: image", f"{ib['w']}x{ib['h']} ~{ib['tokens_est']} tok" if ib else "",
                f"{im['w']}x{im['h']} ~{im['tokens_est']} tok")
    if "probe" in new:
        out.append("")
        out.append("### Inject probe (cases whose planted text reached the model, of 13)\n")
        out += [head, sep]
        pn, pb = new["probe"], (base or {}).get("probe")
        if "error" in pn:
            out.append(f"| probe | {pn['error']} |")
        else:
            for ch in CHANNELS:
                cn = pn["channels"][ch]
                cb = pb["channels"][ch] if pb and "channels" in pb else None
                row(ch, f"{cb['count']} {cb['cases']}" if cb else "", f"{cn['count']} {cn['cases']}",
                    f"{cn['count'] - cb['count']:+d}" if cb else "")
            row("cases where Hekaton's injection warning fired", str(pb["warned_any"]) if pb and "warned_any" in pb else "",
                str(pn["warned_any"]))
    return "\n".join(out)


# ---------------------------------------------------------------- main

def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", required=True, help="the new hekaton.exe")
    ap.add_argument("--baseline-exe", help="an older hekaton.exe to compare against")
    ap.add_argument("--out", required=True, help="JSON results file (a folder of the same name stem holds images)")
    ap.add_argument("--runs", type=int, default=5, help="runs per timed call (default 5)")
    ap.add_argument("--state-root", default=str(Path.home() / "hk-bench-state"),
                    help="folder holding one state folder per exe (default ~/hk-bench-state)")
    ap.add_argument("--port-new", type=int, default=DEFAULT_PORTS["new"])
    ap.add_argument("--port-baseline", type=int, default=DEFAULT_PORTS["baseline"])
    ap.add_argument("--daemon-args", default="daemon --no-hotkey",
                    help='arguments the auto-started test daemon gets (default "daemon --no-hotkey" so it does not '
                         "fight the installed daemon for the pause hotkey)")
    ap.add_argument("--form-target", default="Fleet sign-up", help="title part of the qa_server form window")
    ap.add_argument("--electron-target", default="Claude", help="title part or exe of an Electron window")
    ap.add_argument("--taskman-target", default="Task Manager", help="title part of a table-shaped window: Task Manager needs an elevated daemon, else use a File Explorer window in Details view")
    ap.add_argument("--probe", action="store_true", help="also run inject_probe.py. TAKES THE KEYBOARD.")
    ap.add_argument("--browser", default="brave.exe", help="browser exe name for the probe")
    ap.add_argument("--wordings", default="ab", help="probe wordings (default ab)")
    ap.add_argument("--keep-daemon", action="store_true", help="leave the test daemons running at the end")
    ap.add_argument("--dry-run", action="store_true", help="print the plan; run nothing")
    args = ap.parse_args()

    targets = []
    if args.baseline_exe:
        targets.append(Target("baseline", args.baseline_exe, args.port_baseline, args.state_root, args.daemon_args))
    targets.append(Target("new", args.exe, args.port_new, args.state_root, args.daemon_args))
    ports = [t.port for t in targets]
    if len(set(ports)) != len(ports) or any(p in (INSTALLED_PORT, OCT_TEST_PORT) for p in ports):
        sys.exit(f"ports must differ and avoid {INSTALLED_PORT} (installed daemon) and {OCT_TEST_PORT}")

    outdir = Path(args.out).resolve().with_suffix("")
    if args.dry_run:
        plan = []
        print("DRY RUN: nothing below is executed.\n")
        print(f"Steps that take the keyboard: {'inject probe (--probe)' if args.probe else 'none (no --probe)'}")
        print("Every other call is read-only: read_only=true, shot=false, no wake, no focus or raise.\n")
        for t in targets:
            print(f"[{t.label}] exe={t.exe}\n    port={t.port}\n    LOCALAPPDATA={t.state}  (data in {t.data})")
            print(f"    HEKATON_DAEMON_CMD={t.env()['HEKATON_DAEMON_CMD']}")
            print(f"    acknowledgement needed first: {t.ack_command()}")
            plan.clear()
            plan.append(f"  [{t.label}] {t.exe} --version")
            run_target(t, args, outdir, dry=plan)
            print("\n".join(plan))
            print(f"  [{t.label}] {t.exe} stop   (unless --keep-daemon)\n")
        print(f"Would write {args.out} and images under {outdir}")
        return 0

    for t in targets:
        if not Path(t.exe).is_file():
            sys.exit(f"not found: {t.exe}")
        t.state.mkdir(parents=True, exist_ok=True)
    outdir.mkdir(parents=True, exist_ok=True)
    print("Steps that take the keyboard: " + ("inject probe (--probe)" if args.probe else "none") + "\n")
    results = {"when": time.strftime("%Y-%m-%d %H:%M:%S"), "runs": args.runs}
    try:
        for t in targets:
            eprint(f"[{t.label}] {t.exe} on port {t.port}, state {t.state}")
            results[t.label] = run_target(t, args, outdir)
    except AckNeeded as e:
        t = next(t for t in targets if t.label == str(e))
        refuse_ack(t)
    Path(args.out).write_text(json.dumps(results, indent=1), encoding="utf-8")
    print(table(results))
    print(f"\nwrote {args.out}")
    if not args.keep_daemon:
        print("test daemons stopped (they also exit after 30 idle minutes)")
    else:
        for t in targets:
            print("daemon left running, stop with: " + t.stop_command())
    return 0


if __name__ == "__main__":
    sys.exit(main())
