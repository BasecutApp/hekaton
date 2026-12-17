"""Sits between the model and Hekaton. Adds `show` and `remember`, waits before Send, Buy or Delete, and puts Hekaton's own questions on the bar."""
import ctypes, json, os, re, socket, subprocess, sys, threading, time
import ctypes.wintypes as W

RISK = re.compile(r"^\W*(?:(?:yes|ok|okay)\b\W*)?(?:send|delete|buy|purchase|pay|post|publish|submit|place (?:your )?order|order now|checkout|check out|transfer|empty trash|discard"
                  r"|(?:un|dis)?enroll?|(?:un|de)?register|drop(?!\W?downs?\b)|swap|withdraw|confirm|finish|complete (?:purchase|order|enrollment|registration))\b", re.I)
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


def trace(*what):
    """For tests: with TALK_TRACE set to a file, every call and answer goes there."""
    f = os.environ.get("TALK_TRACE")
    if f:
        with open(f, "a", encoding="utf-8") as o: print(f"{time.time():.2f}", *what, file=o)


class Turn:
    """Our turn with the one mouse. It ends with `give`, or by itself when this program ends."""
    def __init__(self, name, act=""):
        self.s, self.out = None, False; port = os.environ.get("TALK_PORT")
        if not port: return
        self.s = socket.create_connection(("127.0.0.1", int(port)), 5); self.s.settimeout(90); self.s.sendall((json.dumps({"key": os.environ["TALK_KEY"], "turn": name, "act": act}) + "\n").encode()); self.out = b"out" in self.s.recv(64)  # out: the hands have the screen
    def give(self):
        s, self.s = self.s, None
        if s: s.close()


def unquote(a):
    """Some models send a condition or a list of steps as text with JSON in it. Hekaton would look for that text on the screen."""
    for k, v in list(a.items()) if isinstance(a, dict) else []:
        if k in ("when", "until", "expect", "steps", "else", "actions") and isinstance(v, str) and v.lstrip()[:1] in ("{", "["):
            try: a[k] = v = json.loads(v)
            except ValueError: continue
        for x in v if isinstance(v, list) else []: unquote(x)
    return a


def steps_in(args):
    """Every step of a call, also those inside a loop or an if."""
    for s in args.get("actions") or [args]:
        if isinstance(s, dict): yield s; yield from steps_in({"actions": [*(s.get("steps") or []), *(s.get("else") or [])] or [{}]}) if s.get("steps") or s.get("else") else ()


def risky(args):
    for s in steps_in(args):
        if isinstance(s, dict) and (s.get("action") in ("click_text", "press") or "target" in s):
            m = RISK.match(str(s.get("text") or s.get("target") or ""))
            if m: return str(s.get("text") or s.get("target"))[:40]


class Place:
    """Turns a pixel of the model's last picture into a point of the real screen. Two looks at where Hekaton sees the pointer tell how they relate; after that one look is enough to know it still holds."""
    def __init__(self, hekaton, session, hwnd): self.cmd, self.hwnd, self.map = [hekaton, "hk", "computer", "action=cursor_position", f"session_id={session}", *([f"scope=hwnd:{hwnd}"] if hwnd else [])], int(hwnd or 0), None; self.woken = set()

    def seen(self):
        r = subprocess.run(self.cmd, capture_output=True, text=True, encoding="utf-8", creationflags=QUIET); m = re.search(r"cursor at \[(-?\d+), ?(-?\d+)\]", r.stdout)
        if not m: raise RuntimeError((r.stdout + r.stderr).strip()[:200])
        return int(m[1]), int(m[2])

    def __call__(self, xy):
        U, c = ctypes.windll.user32, W.POINT(); r = W.RECT(); ctypes.windll.dwmapi.DwmGetWindowAttribute(W.HWND(self.hwnd or U.GetForegroundWindow()), 9, ctypes.byref(r), ctypes.sizeof(r)); w, h = r.right - r.left, r.bottom - r.top
        if max(xy) <= 1: return [round(r.left + xy[0] * w), round(r.top + xy[1] * h)]
        U.GetCursorPos(ctypes.byref(c)); was = c.x, c.y; near = lambda p, q: max(abs(p[0] - q[0]), abs(p[1] - q[1])) <= 1
        try:
            if self.map:  # go there and ask where that is
                ox, oy, k = self.map; at = round(ox + xy[0] * k), round(oy + xy[1] * k); U.SetCursorPos(*at)
                if near(self.seen(), xy): return list(at)
            a, d = (r.left + w // 10, r.top + h // 10), (r.right - w // 10, r.bottom - h // 10); U.SetCursorPos(*a); b = self.seen(); U.SetCursorPos(*d); e = self.seen(); k = (d[0] - a[0]) / max(1, e[0] - b[0]); self.map = ox, oy, k = a[0] - b[0] * k, a[1] - b[1] * k, k
            return [round(ox + xy[0] * k), round(oy + xy[1] * k)]
        finally: U.SetCursorPos(*was)


def name_at(x, y):
    """What the thing at a point of the screen calls itself, as a screen reader would say it. Empty when the program does not tell."""
    class Var(ctypes.Structure): _fields_ = [("vt", ctypes.c_ushort), ("r", ctypes.c_ushort * 3), ("v", ctypes.c_void_p), ("w", ctypes.c_void_p)]
    ole, aut = ctypes.windll.ole32, ctypes.windll.oleaut32; ole.CoInitialize(None); acc, child, name = ctypes.c_void_p(), Var(), ctypes.c_void_p(); pt = ctypes.c_longlong((y << 32) | (x & 0xFFFFFFFF))
    if ctypes.windll.oleacc.AccessibleObjectFromPoint(pt, ctypes.byref(acc), ctypes.byref(child)) or not acc: return ""
    table = ctypes.cast(ctypes.cast(acc, ctypes.POINTER(ctypes.c_void_p))[0], ctypes.POINTER(ctypes.c_void_p))
    try:
        ctypes.WINFUNCTYPE(ctypes.c_long, ctypes.c_void_p, Var, ctypes.POINTER(ctypes.c_void_p))(table[10])(acc, child, ctypes.byref(name))
        if not name: return ""
        s = ctypes.wstring_at(name); aut.SysFreeString(name); return s
    finally: ctypes.WINFUNCTYPE(ctypes.c_ulong, ctypes.c_void_p)(table[2])(acc)


def named(place, xy):
    """The name of the thing at a pixel of the last picture. A browser only starts to tell names once something has asked it to: do that once per window."""
    at = place(xy); s = name_at(*at); top = ctypes.windll.user32.GetForegroundWindow()
    if not s and top not in place.woken:
        place.woken.add(top); subprocess.run([*place.cmd[:3], "action=read", "wake=true", "filter=send", "shot=false", *place.cmd[4:]], capture_output=True, creationflags=QUIET); end = time.time() + .6
        while not s and time.time() < end: time.sleep(.05); s = name_at(*at)
    return s


def words_at(hekaton, session, marks):
    """Where the words on each marked thing really are, as pixels of the last picture: Hekaton reads them off the screen, and the one nearest to the model's own aim counts."""
    want = [str(m.get("text") or "").strip() for m in marks]; steps = [{"action": "find_text", "text": t} for t in dict.fromkeys(filter(None, want))]
    if not steps: return [None] * len(marks)
    r = subprocess.run([hekaton, "hk", "computer", f"actions={json.dumps(steps)}", f"session_id={session}", "shot=false"], capture_output=True, text=True, encoding="utf-8", creationflags=QUIET); flat = lambda s: re.sub(r"[^a-z0-9]+", "", s.lower())
    spots = [(flat(a or b), int(x), int(y)) for a, b, x, y in re.findall(r"(?:<- '([^'\n]+)' itself|([^\n@|]+?)) @\[(\d+), ?(\d+)\]", r.stdout)]; out = []
    for m, t in zip(marks, want): x, y = m["coordinate"][:2]; near = [(abs(a - x) + abs(b - y), [a, b]) for n, a, b in spots if t and n == flat(t)]; out.append(min(near)[1] if near else None)
    return out


def main(session, server):
    ctypes.windll.shcore.SetProcessDpiAwareness(2); hekaton = server[0]; hand, hwnd, held, dead = os.environ.get("TALK_HAND", ""), os.environ.get("TALK_HWND"), {}, set(); place = Place(hekaton, session, hwnd); labels = {}  # labels: what the numbers of the last list of controls stand for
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
            listed = re.findall(r"^(\d+) [A-Z]\w+ \"([^\"\n]{1,60})\"", "\n".join(str(c.get("text", "")) for c in m["result"].get("content", [])), re.M) if isinstance(m.get("result"), dict) else []; listed and (labels.clear(), labels.update(listed))
            if "method" not in m and m.get("id") in held: held.pop(m["id"]).give()
            if "method" not in m and m.get("result", {}).get("content"): trace("BACK", m["id"], " | ".join(str(c.get("text") or "[picture]") for c in m["result"]["content"])[:1500])
            if m.get("result", {}).get("isError") and "paused" in json.dumps(m["result"].get("content", ""))[:400].lower(): ask_app(paused=True)
            out(m)
    threading.Thread(target=from_hekaton, daemon=True).start()

    def call(m):
        a, name, i = unquote(m["params"].setdefault("arguments", {})), m["params"]["name"], m["id"]
        try:
            if name == "remember": ask_app(remember=str(a["text"])[:300]); return text(i, "kept")
            if name == "show":
                t = Turn(hand); marks = []
                try:
                    asked = (a.get("marks") or [a])[:6]
                    for k, at in zip(asked, words_at(hekaton, session, asked)): one = place(at or k["coordinate"]); marks.append({"kind": k.get("kind", "ring"), "a": one, "b": place(k["to"]) if k.get("to") and not at else one, "note": re.sub(r"^\W*\d+[.):]\s*", "", str(k.get("note") or ""))[:60]})
                finally: t.give()
                bad = ask_app(mark=marks).get("empty") or []; return text(i, f"drawn{', except mark ' + ', '.join(str(n + 1) for n in bad) + ': nothing is there. Zoom in, then aim again' if bad else ''}", bool(bad))
            if name == "hands": return text(i, ask_app(hands=a["jobs"]).get("told", "no hands here: do it yourself"))
            hit = risky(a); spots = [s.get("coordinate") or s["at"] for s in steps_in(a) if s.get("action") in ("left_click", "double_click") and len(s.get("coordinate") or s.get("at") or ()) == 2][:6]
            if name == "computer" and not hit: hit = next((labels[k] for s in steps_in(a) if s.get("action") == "press" and RISK.match(labels.get(k := str(s.get("text")), ""))), None)
            if name == "computer" and not hit and spots and os.environ.get("TALK_PORT"):  # a click by place: see what is there first
                t = Turn(hand, "look")
                try: hit = next((n[:40] for n in (named(place, c) for c in spots) if len(n) < 40 and RISK.match(n)), None)
                except Exception: pass  # an app that tells nothing about itself
                finally: t.give()
            if hit and ask_app(hold=hit).get("no"): return text(i, f"not run: the person said stop before \"{hit}\" was pressed", True)
        except Exception as e: return text(i, f"failed: {e}", True)
        if name == "computer":
            a["session_id"] = session
            if not hand: a["shot_long"] = 1440  # every picture the same size, so the model never mixes two scales
            if hwnd:
                a["scope"] = f"hwnd:{hwnd}"
                for x in [a, *(y for y in a.get("actions") or [] if isinstance(y, dict))]:  # a long wait would hold up every other hand
                    if x.get("action") in ("wait", "wait_for_text"): x["duration" if x["action"] == "wait" else "timeout"] = 0.6
            t = Turn(hand, next((x.get("action") for x in (a.get("actions") or [a]) if isinstance(x, dict)), ""))
            if i in dead: return t.give()  # cut off while it stood in line
            if t.out: t.give(); return text(i, "Not done: your hands have the screen now. Give this part to a hand with the hands tool, or reply with a single dot and wait for their answers.", True)
            held[i] = t
        down(m)

    for line in sys.stdin.buffer:
        try: m = json.loads(line)
        except ValueError: continue
        if m.get("method") == "initialize" and os.environ.get("TALK_PORT"): m["params"].setdefault("capabilities", {})["elicitation"] = {}
        if m.get("method") == "notifications/cancelled":  # the person changed their mind, and no answer will come for this one
            i = m["params"].get("requestId"); dead.add(i); down(m); t = held.pop(i, None); t and t.give(); continue
        if m.get("method") == "tools/list": lists.add(m["id"])
        if m.get("method") == "tools/call": trace("CALL", m["id"], json.dumps(m["params"].get("arguments"), ensure_ascii=False)[:3000])
        if m.get("method") == "tools/call": threading.Thread(target=call, args=(m,), daemon=True).start()
        else: down(m)
    if held: [subprocess.run([hekaton, x], capture_output=True) for x in ("pause", "resume")]  # closed in the middle of something: a rule must not go on clicking, and Hekaton 0.6.0 does not listen to a cancel
    p.stdin.close()
    try: p.wait(5)
    except subprocess.TimeoutExpired: p.kill()


if __name__ == "__main__": main(sys.argv[1], sys.argv[2:])
