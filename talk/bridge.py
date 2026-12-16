"""Sits between the model and Hekaton. Adds `show` and `remember`, waits before Send, Buy or Delete, and puts Hekaton's own questions on the bar."""
import ctypes, json, os, re, socket, subprocess, sys, threading

RISK = re.compile(r"^\W*(send|send now|delete|delete forever|buy|buy now|pay|pay now|post|publish|submit|place order|place your order|order now|checkout|check out|transfer|empty trash|discard)\b", re.I)
SHOW = {"name": "show", "description": "Draw a mark on the person's real screen to point something out. Use it when they ask where something is, how to do something, or to mark or highlight something. coordinate=[x,y] is a pixel of the last picture from `computer`. For a ring or box around an area also give to=[x,y], the opposite corner; for an arrow or underline `to` is where it ends. note: at most 8 words. It fades after 8 s.",
        "inputSchema": {"type": "object", "properties": {"kind": {"type": "string", "enum": ["ring", "box", "arrow", "underline"]}, "coordinate": {"type": "array", "items": {"type": "integer"}}, "to": {"type": "array", "items": {"type": "integer"}}, "note": {"type": "string"}}, "required": ["kind", "coordinate"]}}
REMEMBER = {"name": "remember", "description": "Keep one short fact or wish for next time. Only when the person asks you to remember something.", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}}
QUIET = 0x08000000


def ask_app(**q):
    """One question to the bar's program, one answer back. With no bar everything goes ahead."""
    port = os.environ.get("TALK_PORT")
    if not port: return {}
    with socket.create_connection(("127.0.0.1", int(port)), 5) as s:
        s.settimeout(130); s.sendall((json.dumps({"key": os.environ["TALK_KEY"], **q}) + "\n").encode()); return json.loads(s.makefile().readline() or "{}")


def risky(args):
    for s in args.get("actions") or [args]:
        if isinstance(s, dict) and (s.get("action") in ("click_text", "press") or "target" in s):
            m = RISK.match(str(s.get("text") or s.get("target") or ""))
            if m: return str(s.get("text") or s.get("target"))[:40]


def point(hekaton, session, xy):
    """A pixel of the model's last picture as a point on the real screen: move the pointer there and read where it is."""
    r = subprocess.run([hekaton, "hk", "computer", "action=mouse_move", f"coordinate=[{int(xy[0])},{int(xy[1])}]", f"session_id={session}", "shot=false"], capture_output=True, text=True, encoding="utf-8", creationflags=QUIET)
    if r.returncode: raise RuntimeError((r.stdout + r.stderr).strip()[:200])
    class P(ctypes.Structure): _fields_ = [("x", ctypes.c_long), ("y", ctypes.c_long)]
    p = P(); ctypes.windll.user32.GetCursorPos(ctypes.byref(p)); return [p.x, p.y]


def main(session, server):
    ctypes.windll.shcore.SetProcessDpiAwareness(2); hekaton = server[0]
    p = subprocess.Popen(server, stdin=subprocess.PIPE, stdout=subprocess.PIPE); lock, inlock, lists = threading.Lock(), threading.Lock(), set()
    def out(m):
        with lock: sys.stdout.buffer.write(json.dumps(m).encode() + b"\n"); sys.stdout.buffer.flush()
    def down(m):
        with inlock: p.stdin.write(json.dumps(m).encode() + b"\n"); p.stdin.flush()
    text = lambda i, t, bad=False: out({"jsonrpc": "2.0", "id": i, "result": {"content": [{"type": "text", "text": t}], "isError": bad}})

    def from_hekaton():
        for line in p.stdout:
            try: m = json.loads(line)
            except ValueError: continue
            if m.get("method") == "elicitation/create":  # Hekaton asks the person: show it on the bar
                def card(m=m):
                    yes = ask_app(ask=m["params"].get("message", "Allow this?")[:160]).get("yes"); props = (m["params"].get("requestedSchema") or {}).get("properties") or {}
                    down({"jsonrpc": "2.0", "id": m["id"], "result": {"action": "accept", "content": {k: (v.get("enum") or [True])[0] for k, v in props.items()}} if yes else {"action": "decline"}})
                threading.Thread(target=card, daemon=True).start(); continue
            if m.get("id") in lists and "result" in m:
                lists.discard(m["id"]); m["result"]["tools"] += ([SHOW] if any(t["name"] == "computer" for t in m["result"]["tools"]) else []) + [REMEMBER]
            if m.get("result", {}).get("isError") and "paused" in json.dumps(m["result"].get("content", ""))[:400].lower(): ask_app(paused=True)
            out(m)
    threading.Thread(target=from_hekaton, daemon=True).start()

    def call(m):
        a, name, i = m["params"].setdefault("arguments", {}), m["params"]["name"], m["id"]
        try:
            if name == "remember": ask_app(remember=str(a["text"])[:300]); return text(i, "kept")
            if name == "show":
                one = point(hekaton, session, a["coordinate"]); two = point(hekaton, session, a["to"]) if a.get("to") else one
                ask_app(mark=[a.get("kind", "ring"), one, two, str(a.get("note", ""))[:70]]); return text(i, "drawn")
            hit = risky(a)
            if hit and ask_app(hold=hit).get("no"): return text(i, f"not run: the person said stop before \"{hit}\" was pressed", True)
        except Exception as e: return text(i, f"failed: {e}", True)
        if name == "computer": a["session_id"] = session
        down(m)

    for line in sys.stdin.buffer:
        try: m = json.loads(line)
        except ValueError: continue
        if m.get("method") == "initialize" and os.environ.get("TALK_PORT"): m["params"].setdefault("capabilities", {})["elicitation"] = {}
        if m.get("method") == "tools/list": lists.add(m["id"])
        if m.get("method") == "tools/call": threading.Thread(target=call, args=(m,), daemon=True).start()
        else: down(m)
    p.stdin.close(); p.wait(5)


if __name__ == "__main__": main(sys.argv[1], sys.argv[2:])
