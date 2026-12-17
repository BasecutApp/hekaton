"""Sits between the model and Hekaton. Adds `show` and `remember`, waits before Send, Buy or Delete, and puts Hekaton's own questions on the bar."""
import ctypes, json, os, re, socket, subprocess, sys, threading

RISK = re.compile(r"^\W*(send|send now|delete|delete forever|buy|buy now|pay|pay now|post|publish|submit|place order|place your order|order now|checkout|check out|transfer|empty trash|discard)\b", re.I)
SHOW = {"name": "show", "description": "Draw marks on the person's real screen to point things out. Use it when they ask where something is or how to do something, or to mark something. One call draws up to 6 marks in order, and two or more get numbers, so a how-to is one call with a mark per step. Mark only things you can see on the screen now. text: the exact words written on the thing, always give it when there are any, it is how the mark finds it. coordinate=[x,y] is the middle of the thing, as a pixel of the last picture from `computer`. The mark fits itself around the word, icon or button there. Only for a bigger area also give to=[x,y]: coordinate is then one corner and `to` the opposite one. An arrow goes from coordinate to `to`. note: at most 6 words. Marks fade after 11 s.",
        "inputSchema": {"type": "object", "properties": {"marks": {"type": "array", "minItems": 1, "maxItems": 6, "items": {"type": "object", "properties": {"kind": {"type": "string", "enum": ["ring", "box", "arrow", "underline"]}, "coordinate": {"type": "array", "items": {"type": "integer"}}, "text": {"type": "string"}, "to": {"type": "array", "items": {"type": "integer"}}, "note": {"type": "string"}}, "required": ["kind", "coordinate"]}}}, "required": ["marks"]}}
HANDS = {"name": "hands", "description": "Send out several hands that work at the same time, each in its own window, when a request has 2 to 8 parts that do not need each other: plan a trip, compare shops, look things up in several places. They hear the person themselves and show their own answers. Call it again with a name that is out to give that hand a new job.",
         "inputSchema": {"type": "object", "properties": {"jobs": {"type": "array", "minItems": 1, "maxItems": 8, "items": {"type": "object", "properties": {"name": {"type": "string", "description": "one plain word for the part, for example Flights"}, "open": {"type": "string", "description": "the web address that gets it closest to the answer, or the name of a program"}, "task": {"type": "string", "description": "one sentence with everything this hand needs to know, real dates included"}}, "required": ["name", "open", "task"]}}}, "required": ["jobs"]}}
REMEMBER = {"name": "remember", "description": "Keep one short fact or wish for next time. Only when the person asks you to remember something.", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}}
QUIET = 0x08000000


def ask_app(**q):
    """One question to the bar's program, one answer back. With no bar everything goes ahead."""
    port = os.environ.get("TALK_PORT")
    if not port: return {}
    with socket.create_connection(("127.0.0.1", int(port)), 5) as s:
        s.settimeout(130); s.sendall((json.dumps({"key": os.environ["TALK_KEY"], **q}) + "\n").encode()); return json.loads(s.makefile().readline() or "{}")


class Turn:
    """Our turn with the one mouse. It ends with `give`, or by itself when this program ends."""
    def __init__(self, name, act=""):
        self.s = None; port = os.environ.get("TALK_PORT")
        if not port: return
        self.s = socket.create_connection(("127.0.0.1", int(port)), 5); self.s.settimeout(90); self.s.sendall((json.dumps({"key": os.environ["TALK_KEY"], "turn": name, "act": act}) + "\n").encode()); self.s.recv(64)
    def give(self):
        s, self.s = self.s, None
        if s: s.close()


def risky(args):
    for s in args.get("actions") or [args]:
        if isinstance(s, dict) and (s.get("action") in ("click_text", "press") or "target" in s):
            m = RISK.match(str(s.get("text") or s.get("target") or ""))
            if m: return str(s.get("text") or s.get("target"))[:40]


def point(hekaton, session, xy):
    """A pixel of the model's last picture as a point on the real screen: move the pointer there, read where it is, and put it back."""
    class P(ctypes.Structure): _fields_ = [("x", ctypes.c_long), ("y", ctypes.c_long)]
    was, p = P(), P(); ctypes.windll.user32.GetCursorPos(ctypes.byref(was))
    r = subprocess.run([hekaton, "hk", "computer", "action=mouse_move", f"coordinate=[{int(xy[0])},{int(xy[1])}]", f"session_id={session}", "shot=false"], capture_output=True, text=True, encoding="utf-8", creationflags=QUIET)
    if r.returncode: raise RuntimeError((r.stdout + r.stderr).strip()[:200])
    ctypes.windll.user32.GetCursorPos(ctypes.byref(p)); ctypes.windll.user32.SetCursorPos(was.x, was.y); return [p.x, p.y]


def words_at(hekaton, session, marks):
    """Where the words on each marked thing really are, as pixels of the last picture: Hekaton reads them off the screen, and the one nearest to the model's own aim counts."""
    want = [str(m.get("text") or "").strip() for m in marks]; steps = [{"action": "find_text", "text": t} for t in dict.fromkeys(filter(None, want))]
    if not steps: return [None] * len(marks)
    r = subprocess.run([hekaton, "hk", "computer", f"actions={json.dumps(steps)}", f"session_id={session}", "shot=false"], capture_output=True, text=True, encoding="utf-8", creationflags=QUIET); flat = lambda s: re.sub(r"[^a-z0-9]+", "", s.lower())
    spots = [(flat(a or b), int(x), int(y)) for a, b, x, y in re.findall(r"(?:<- '([^'\n]+)' itself|([^\n@|]+?)) @\[(\d+), ?(\d+)\]", r.stdout)]; out = []
    for m, t in zip(marks, want): x, y = m["coordinate"][:2]; near = [(abs(a - x) + abs(b - y), [a, b]) for n, a, b in spots if t and n == flat(t)]; out.append(min(near)[1] if near else None)
    return out


def main(session, server):
    ctypes.windll.shcore.SetProcessDpiAwareness(2); hekaton = server[0]; hand, hwnd, held, dead = os.environ.get("TALK_HAND", ""), os.environ.get("TALK_HWND"), {}, set()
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
                lists.discard(m["id"]); m["result"]["tools"] += [] if hand else ([SHOW, HANDS] if any(t["name"] == "computer" for t in m["result"]["tools"]) else []) + [REMEMBER]
            if "method" not in m and m.get("id") in held: held.pop(m["id"]).give()
            if m.get("result", {}).get("isError") and "paused" in json.dumps(m["result"].get("content", ""))[:400].lower(): ask_app(paused=True)
            out(m)
    threading.Thread(target=from_hekaton, daemon=True).start()

    def call(m):
        a, name, i = m["params"].setdefault("arguments", {}), m["params"]["name"], m["id"]
        try:
            if name == "remember": ask_app(remember=str(a["text"])[:300]); return text(i, "kept")
            if name == "show":
                t = Turn(hand); marks = []
                try:
                    asked = (a.get("marks") or [a])[:6]
                    for k, at in zip(asked, words_at(hekaton, session, asked)): one = point(hekaton, session, at or k["coordinate"]); marks.append({"kind": k.get("kind", "ring"), "a": one, "b": point(hekaton, session, k["to"]) if k.get("to") and not at else one, "note": re.sub(r"^\W*\d+[.):]\s*", "", str(k.get("note") or ""))[:60]})
                finally: t.give()
                bad = ask_app(mark=marks).get("empty") or []; return text(i, f"drawn{', except mark ' + ', '.join(str(n + 1) for n in bad) + ': nothing is there. Zoom in, then aim again' if bad else ''}", bool(bad))
            if name == "hands": return text(i, ask_app(hands=a["jobs"]).get("told", "no hands here: do it yourself"))
            hit = risky(a)
            if hit and ask_app(hold=hit).get("no"): return text(i, f"not run: the person said stop before \"{hit}\" was pressed", True)
        except Exception as e: return text(i, f"failed: {e}", True)
        if name == "computer":
            a["session_id"] = session
            if hwnd:
                a["scope"] = f"hwnd:{hwnd}"
                for x in [a, *(y for y in a.get("actions") or [] if isinstance(y, dict))]:  # a long wait would hold up every other hand
                    if x.get("action") in ("wait", "wait_for_text"): x["duration" if x["action"] == "wait" else "timeout"] = 0.6
            t = Turn(hand, next((x.get("action") for x in (a.get("actions") or [a]) if isinstance(x, dict)), ""))
            if i in dead: return t.give()  # cut off while it stood in line
            held[i] = t
        down(m)

    for line in sys.stdin.buffer:
        try: m = json.loads(line)
        except ValueError: continue
        if m.get("method") == "initialize" and os.environ.get("TALK_PORT"): m["params"].setdefault("capabilities", {})["elicitation"] = {}
        if m.get("method") == "notifications/cancelled":  # the person changed their mind, and no answer will come for this one
            i = m["params"].get("requestId"); dead.add(i); down(m); t = held.pop(i, None); t and t.give(); continue
        if m.get("method") == "tools/list": lists.add(m["id"])
        if m.get("method") == "tools/call": threading.Thread(target=call, args=(m,), daemon=True).start()
        else: down(m)
    p.stdin.close(); p.wait(5)


if __name__ == "__main__": main(sys.argv[1], sys.argv[2:])
