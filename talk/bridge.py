"""Sits between the model and Hekaton. Adds `show`, `hands` and `remember`, and puts Hekaton's questions on the bar: it asks at the moment a button would be pressed that cannot simply be undone (its ask_first setting)."""
import json, os, queue, re, socket, subprocess, sys, threading, time
import plat

SHOW = {"name": "show", "description": "Draw marks on the person's real screen to point things out. Use it when they ask where something is or how to do something, or to mark something. One call draws up to 6 marks in order, and two or more get numbers, so a how-to is one call with a mark per step. Mark only things you can see on the screen now. text: the exact words written on the thing, always give it when there are any, it is how the mark finds it. coordinate=[x,y] is the middle of the thing, as a pixel of the last picture from `computer`. The mark fits itself around the word, icon or button there. Only for a bigger area also give to=[x,y]: coordinate is then one corner and `to` the opposite one. An arrow goes from coordinate to `to`. note: at most 6 words. Marks fade after 11 s.",
        "inputSchema": {"type": "object", "properties": {"marks": {"type": "array", "minItems": 1, "maxItems": 6, "items": {"type": "object", "properties": {"kind": {"type": "string", "enum": ["ring", "box", "arrow", "underline"]}, "coordinate": {"type": "array", "items": {"type": "integer"}}, "text": {"type": "string"}, "to": {"type": "array", "items": {"type": "integer"}}, "note": {"type": "string"}}, "required": ["kind", "coordinate"]}}}, "required": ["marks"]}}
HANDS = {"name": "hands", "description": "Send out several hands that work at the same time, each in its own window, when a request has 2 to 8 parts that do not need each other: plan a trip, compare shops, look things up in several places. They hear the person themselves and show their own answers. Call it again with a name that is out to give that hand a new job.",
         "inputSchema": {"type": "object", "properties": {"jobs": {"type": "array", "minItems": 1, "maxItems": 8, "items": {"type": "object", "properties": {"name": {"type": "string", "description": "one plain word for the part, for example Flights"}, "open": {"type": "string", "description": "the web address that gets it closest to the answer, or the name of a program"}, "task": {"type": "string", "description": "one sentence with everything this hand needs to know, real dates included"}}, "required": ["name", "open", "task"]}}}, "required": ["jobs"]}}
REMEMBER = {"name": "remember", "description": "Keep one short fact or wish for next time. Only when the person asks you to remember something.", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}}
QUIET = plat.QUIET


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


def drop_doing(a):
    """The model's "doing" sentence is for the bar (talk.py reads it from the model's call); Hekaton does not know the key."""
    for x in [a, *steps_in(a)]:
        if isinstance(x, dict): x.pop("doing", None)
    return a


def steps_in(args):
    """Every step of a call, also those inside a loop or an if."""
    for s in args.get("actions") or [args]:
        if isinstance(s, dict): yield s; yield from steps_in({"actions": [*(s.get("steps") or []), *(s.get("else") or [])] or [{}]}) if s.get("steps") or s.get("else") else ()


def words_at(look, marks):
    """Where the words on each marked thing really are, as pixels of the last picture: Hekaton reads them off the screen, and the one nearest to the model's own aim counts."""
    want = [str(m.get("text") or "").strip() for m in marks]; steps = [{"action": "find_text", "text": t} for t in dict.fromkeys(filter(None, want))]
    if not steps: return [None] * len(marks)
    flat = lambda s: re.sub(r"[^a-z0-9]+", "", s.lower())
    spots = [(flat(a or b), int(x), int(y)) for a, b, x, y in re.findall(r"(?:<- '([^'\n]+)' itself|([^\n@|]+?)) @\[(\d+), ?(\d+)\]", look(actions=steps, shot=False)[0])]; out = []
    for m, t in zip(marks, want): x, y = m["coordinate"][:2]; near = [(abs(a - x) + abs(b - y), [a, b]) for n, a, b in spots if t and n == flat(t)]; out.append(min(near)[1] if near else None)
    return out


def on_screen(frame, xy, hwnd=0):
    """A pixel of the model's last picture as a point of the real screen. Two numbers from 0 to 1 are a part of the window in front."""
    if max(xy) > 1 or not hwnd: return [round(frame["left"] + xy[0] / (frame["scale"] or 1)), round(frame["top"] + xy[1] / (frame["scale"] or 1))]
    l, t, r, b = plat.frame(hwnd); return [round(l + xy[0] * (r - l)), round(t + xy[1] * (b - t))]


ACTS = {"left_click", "double_click", "right_click", "triple_click", "middle_click", "click_text", "press", "type", "key", "scroll", "left_click_drag", "goto", "fill", "open_app"}
SEEN = "Nothing new: the picture in the answer just before this one is the screen as it is now. A click, a key and typing always bring it."
# Steps that send no input: run again from the start, they do nothing twice. A click, a key or typing may have half happened.
AGAIN_SAFE = {"screenshot", "zoom", "cursor_position", "wait", "find_text", "read_field", "read_text", "wait_for_text", "wait_for_file", "list_windows", "read", "list_files", "recipe_list", "status", "mouse_move"}
PAUSED_AT = re.compile(r"^step (\d+) \(([^)]*)\) failed: paused by user hotkey\s*$", re.M)
JOIN = "Faster: this step belongs in the actions list of the call before it, like actions=[{the click},{this step}]. One call per reply."


def brings_picture(a):
    """Does Hekaton answer this call with a picture of how the screen looks after it?"""
    s = a.get("actions") or [a]; return isinstance(s[-1], dict) and s[-1].get("action") in ACTS and a.get("shot") is not False and not a.get("compact") and a.get("view") != "text"


def only_looks(a):
    s = a.get("actions") or [a]; return len(s) == 1 and isinstance(s[0], dict) and s[0].get("action") == "screenshot" and not any(k in s[0] or k in a for k in ("save_to", "region", "scope", "display"))


WATCH_MOST = 12  # seconds: a wait for one sign that does not come must not hold the person up longer (2026-12-18: a 96 s stall in a game)


def short_waits(a):
    """Waits for one sign end after WATCH_MOST seconds, so the model looks again instead of staring at a cue it cannot see. A loop that acts on every new round keeps its time."""
    for s in steps_in(a):
        act = s.get("action")
        try:
            if act == "wait_for_text" or act == "find_text" and "timeout" in s: s["timeout"] = min(float(s.get("timeout") or WATCH_MOST), WATCH_MOST)
            elif act == "wait" and isinstance(s.get("duration"), (int, float)): s["duration"] = min(s["duration"], WATCH_MOST)
            elif act == "loop" and not s.get("when") and s.get("until"): s["timeout"] = min(float(s.get("timeout") or 30), WATCH_MOST)
        except (TypeError, ValueError): pass  # Hekaton itself says what is wrong with it
    return a


def settle_waits(a, most, one=False):
    """A wait the model wrote itself (wait duration=N, N of 1 s or more) waits for the screen, not the clock: until it stops
    changing, never longer than N or `most`. 2026-12-19 (Slay the Spire, fast pace): 173 such waits took 364 s, and most
    screens had long been still when they ended. A loop keeps its waits, they pace its rounds. A Hekaton that knows
    wait(timeout) does it in one step (`one`); an older one settles at most 1 s per wait, so the time is a row of those."""
    def fix(steps):
        out = []
        for s in steps:
            if not isinstance(s, dict): out.append(s); continue
            if s.get("action") == "if":
                for k in ("steps", "else"):
                    if isinstance(s.get(k), list): s[k] = fix(s[k])
            d = s.get("duration") if s.get("action") == "wait" and not s.get("until") else None
            if not isinstance(d, (int, float)) or isinstance(d, bool) or d < 1: out.append(s); continue
            c = min(float(d), most); rest = {k: v for k, v in s.items() if k not in ("action", "duration", "timeout")}
            out += [{"action": "wait", "timeout": c, **rest}] if one else [{"action": "wait"} for _ in range(max(1, int(c + .5)) - 1)] + [{"action": "wait", **rest}]
        return out
    if isinstance(a.get("actions"), list): a["actions"] = fix(a["actions"])
    elif a.get("action") == "wait":
        steps = fix([{k: v for k, v in a.items() if k in ("action", "duration", "until")}])
        if len(steps) == 1: a.pop("duration", None); a.update(steps[0])
        else: [a.pop(k, None) for k in ("action", "duration")]; a["actions"] = steps
    return a


LIMIT = 50  # the most steps Hekaton takes in one call (ACTION_LIMIT); more and it runs none of them


def paced(a, gap):
    """The person's pace: a short rest after each acting step of the list, so the app and the person can follow. Not inside a loop, which must react at once.
    The rests never take a list over LIMIT: 2026-12-20 film take, 27 steps for three invoices became 53 with them, Hekaton ran none, and the turn was lost."""
    steps = a.get("actions")
    if gap <= 0 or not isinstance(steps, list): return a
    out, room = [], LIMIT - len(steps)
    for i, s in enumerate(steps):
        out.append(s)
        if room > 0 and isinstance(s, dict) and s.get("action") in ACTS and i < len(steps) - 1: out.append({"action": "wait", "duration": gap}); room -= 1
    a["actions"] = out; return a


# what show mode lets through: looking, waiting, and getting to the right page (hk-review: a list of acting
# names missed shortcut, recipe, excel and file_dialog, so anything not named here counts as acting)
LOOKS = {None, "screenshot", "zoom", "read", "read_text", "read_field", "find_text", "list_windows", "wait", "wait_for_text", "wait_for_file",
         "cursor_position", "status", "list_files", "recipe_list", "clipboard_get", "loop", "if", "goto", "open_app", "scroll", "mouse_move", "hover", "say", "listen"}


def acting(a):
    """Does this call press, type or move anything in an app?"""
    return any(s.get("action") not in LOOKS for s in steps_in(a))


SHOWN = "Not run: they asked to be shown where, not to have it done. Mark the place with show, one step at a time, and let them click."


def main(session, server):
    plat.dpi_aware(); hekaton = server[0]; hand, hwnd, held, dead = os.environ.get("TALK_HAND", ""), os.environ.get("TALK_HWND"), {}, set(); labels, own, waiting, old, legacy = {}, {}, {}, None, None  # labels: what the numbers of the last list of controls stand for. own: what this Hekaton can do by itself
    going, ended, loose, told, prev = {}, {}, set(), 0, None  # going: every call to `computer`, each tells whether its answer had a picture. ended: when that answer came. loose: sent next to another call instead of in its list
    shows = set()  # calls whose answer should bring a picture
    sent, sent_at = {}, {}  # every call to `computer`: its params and when it went to Hekaton, so a list stopped by the voice's own pause can go on where it stopped
    p = subprocess.Popen(server, stdin=subprocess.PIPE, stdout=subprocess.PIPE); lock, inlock, lists = threading.Lock(), threading.Lock(), set()
    def out(m):
        with lock: sys.stdout.buffer.write(json.dumps(m).encode() + b"\n"); sys.stdout.buffer.flush()
    def down(m):
        with inlock: p.stdin.write(json.dumps(m).encode() + b"\n"); p.stdin.flush()
    def came(i, picture):
        if i in going and i not in ended: ended[i] = time.time(); going[i].put(picture)
    def text(i, t, bad=False): came(i, False); out({"jsonrpc": "2.0", "id": i, "result": {"content": [{"type": "text", "text": t}], "isError": bad}})

    def look(**a):
        """One question of our own to the same Hekaton session: its text, and where its picture is on the screen."""
        i = f"talk-{time.monotonic_ns()}"; q = waiting[i] = queue.Queue(); down({"jsonrpc": "2.0", "id": i, "method": "tools/call", "params": {"name": "computer", "arguments": {**a, "session_id": session, **({"scope": f"hwnd:{hwnd}"} if hwnd else {})}, "_meta": {"hekaton/frame": True}}})
        try: r = q.get(timeout=20).get("result") or {}
        finally: waiting.pop(i, None)
        return "\n".join(str(c.get("text") or "") for c in r.get("content", [])), (r.get("_meta") or {}).get("hekaton/frame")

    def from_hekaton():
        nonlocal told
        for line in p.stdout:
            try: m = json.loads(line)
            except ValueError: continue
            if m.get("method") == "elicitation/create":  # Hekaton asks the person: show it on the bar
                def card(m=m):
                    said = m["params"].get("message", "Allow this?"); about = (m["params"].get("_meta") or {}).get("hekaton/press") or {}
                    if about.get("kind") == "irreversible-button": yes = not ask_app(press=re.sub(r" in \S+$", "", said[:1].lower() + said[1:160]), rect=about.get("rect")).get("no")  # a moment to say no, then it goes ahead
                    else: yes = ask_app(ask=said[:160]).get("yes")
                    props = (m["params"].get("requestedSchema") or {}).get("properties") or {}
                    down({"jsonrpc": "2.0", "id": m["id"], "result": {"action": "accept", "content": {k: (v.get("enum") or [True])[0] for k, v in props.items()}} if yes else {"action": "decline"}})
                threading.Thread(target=card, daemon=True).start(); continue
            q = None if "method" in m else waiting.get(m.get("id"))  # one read: look() may give up on it this instant
            if q is not None: q.put(m); continue
            if "method" not in m and m.get("id") in sent and paused(m): threading.Thread(target=go_on, args=(m,), daemon=True).start(); continue
            deliver(m)

    def paused(m): r = m.get("result") or {}; return bool(r.get("isError")) and "paused by user hotkey" in json.dumps(r.get("content", ""))[:4000]

    def go_on(m):
        """A Hekaton without its short hold: the person's voice pauses it instead (talk.py, voice_pause), and the running list fails
        before its next input. Talk says what the voice turned out to be. A remark or a cough: the rest of the list goes again from
        the step that stopped, when that step sends no input; else the model hears it was paused and looks before going on. A
        correction or a stop: the answer goes to the model as it is, with the person's words (the old way)."""
        i = m["id"]; trace("PAUSED", i)
        for _ in range(3):
            try: said = ask_app(paused=True, again=True)
            except OSError: said = {}
            if not said.get("again") or i in dead: break
            a = sent[i].get("arguments") or {}; text_of = "\n".join(str(c.get("text") or "") for c in (m.get("result") or {}).get("content", []) if c.get("type") == "text")
            hit, steps = PAUSED_AT.search(text_of), a.get("actions") if isinstance(a.get("actions"), list) else None
            if sent_at.get(i, 0) >= (said.get("since") or 1e18): n, action, hit = 1, "", None  # sent after the pause began: Hekaton refused it whole, nothing ran
            elif hit and steps: n, action = int(hit.group(1)), hit.group(2).strip()
            elif not steps: n, action = 1, str(a.get("action", "")).strip()
            else: n, action = 0, "list"  # stopped with no step named: how far it got is not known
            if action and action not in AGAIN_SAFE:
                where = f"Step {n} ({action})" if steps and n else "Some of its steps" if steps else f"The {action or 'step'}"
                m["result"]["content"] = [*m["result"]["content"], {"type": "text", "text": f"Paused for a moment by the person's voice; it was not meant for you. {where} may have partly happened. Look, then go on."}]; break
            rid = f"again-{i}-{time.monotonic_ns()}"; q = waiting[rid] = queue.Queue(); sent_at[i] = time.time()
            down({"jsonrpc": "2.0", "id": rid, "method": "tools/call", "params": {**sent[i], "arguments": {**a, "actions": steps[n - 1:]} if steps else a}})
            try: r = q.get(timeout=150)
            except queue.Empty: break
            finally: waiting.pop(rid, None)
            trace("AGAIN", i, f"from step {n}")
            if steps and n > 1:  # one answer, as if nothing stopped: the steps before, then the rest numbered as in the list sent
                before = text_of[:hit.start()].rstrip("\n"); new = r.get("result") or {}
                for c in new.get("content", []):
                    if c.get("type") == "text": c["text"] = re.sub(r"\bstep (\d+)\b", lambda x: f"step {int(x.group(1)) + n - 1}", str(c.get("text") or ""))
                new["content"] = ([{"type": "text", "text": before}] if before else []) + new.get("content", [])
                sent[i] = {**sent[i], "arguments": {**a, "actions": steps}}
            m = {**r, "id": i}
            if not paused(m): break
        if i not in dead: deliver(m, True)

    def deliver(m, asked=False):
        """One message from Hekaton to the model, with what the bridge keeps about it."""
        nonlocal told
        if isinstance(m.get("result"), dict) and "capabilities" in m["result"]: own.update((m["result"]["capabilities"].get("experimental") or {}).get("hekaton") or {})
        if m.get("id") in lists and "result" in m:
            lists.discard(m["id"]); m["result"]["tools"] += [] if hand else ([SHOW, HANDS] if any(t["name"] == "computer" for t in m["result"]["tools"]) else []) + [REMEMBER]
        listed = re.findall(r"^(\d+) [A-Z]\w+ \"([^\"\n]{1,60})\"", "\n".join(str(c.get("text", "")) for c in m["result"].get("content", [])), re.M) if isinstance(m.get("result"), dict) else []; listed and (labels.clear(), labels.update(listed))
        if "method" not in m and m.get("id") in held: held.pop(m["id"]).give()
        if "method" not in m and m.get("id") in loose:  # said at the first few, a session is long
            loose.discard(m["id"]); told += 1
            if told <= 3 and isinstance((m.get("result") or {}).get("content"), list): m["result"]["content"].append({"type": "text", "text": JOIN})
        if "method" not in m and m.get("id") in going: r = m.get("result") or {}; came(m["id"], m["id"] in shows and not r.get("isError") and any(c.get("type") == "image" for c in r.get("content", [])))
        if "method" not in m and m.get("result", {}).get("content"): trace("BACK", m["id"], " | ".join(str(c.get("text") or "[picture]") for c in m["result"]["content"])[:1500])
        if not asked and m.get("result", {}).get("isError") and "paused" in json.dumps(m["result"].get("content", ""))[:400].lower(): ask_app(paused=True)
        if "method" not in m: sent.pop(m.get("id"), None); sent_at.pop(m.get("id"), None)
        out(m)
    threading.Thread(target=from_hekaton, daemon=True).start()

    def call(m, before):
        nonlocal old, legacy
        if not own.get("askFirst") and not old: import legacy; old = legacy.Place(hekaton, session, hwnd)
        a, name, i = m["params"]["arguments"], m["params"]["name"], m["id"]
        try:
            if name == "remember": ask_app(remember=str(a["text"])[:300]); return text(i, "kept")
            if name == "show":
                t = Turn(hand); marks = []
                try:
                    asked = (a.get("marks") or [a])[:6]
                    if old: aims, place = legacy.words_at(hekaton, session, asked), old
                    else: aims, frame = words_at(look, asked), look(action="cursor_position")[1]; place = lambda xy: on_screen(frame, xy, int(hwnd or 0) or plat.foreground())
                    for k, at in zip(asked, aims): one = place(at or k["coordinate"]); marks.append({"kind": k.get("kind", "ring"), "a": one, "b": place(k["to"]) if k.get("to") and not at else one, "note": re.sub(r"^\W*\d+[.):]\s*", "", str(k.get("note") or ""))[:60]})
                finally: t.give()
                bad = ask_app(mark=marks).get("empty") or []; return text(i, f"drawn{', except mark ' + ', '.join(str(n + 1) for n in bad) + ': nothing is there. Zoom in, then aim again' if bad else ''}", bool(bad))
            if name == "hands": return text(i, ask_app(hands=a["jobs"]).get("told", "no hands here: do it yourself"))
            hit = legacy.first_risk(a, labels, old, lambda: Turn(hand, "look")) if old and os.environ.get("TALK_PORT") else None
            if hit and ask_app(hold=hit).get("no"): return text(i, f"not run: the person said stop before \"{hit}\" was pressed", True)
        except Exception as e: return text(i, f"failed: {e}", True)
        if name == "computer":
            if only_looks(a) and before:  # sent in the same breath as a click: the model has not seen yet that the click brings the picture
                try:
                    if before.get(timeout=20): loose.discard(i); return text(i, SEEN)
                except queue.Empty: pass
            a["session_id"] = session
            try: showing = not hand and acting(a) and ask_app(showing=1).get("showing")
            except OSError: showing = False
            if showing: return text(i, SHOWN, True)
            if not hand: a["shot_long"] = 1440; short_waits(a); settle_waits(a, float(os.environ.get("TALK_WAIT_MOST") or WATCH_MOST), bool(own.get("settleWait"))); paced(a, float(os.environ.get("TALK_GAP") or 0))  # every picture the same size, so the model never mixes two scales
            if hwnd:
                a["scope"] = f"hwnd:{hwnd}"
                for x in [a, *(y for y in a.get("actions") or [] if isinstance(y, dict))]:  # a long wait would hold up every other hand
                    if x.get("action") in ("wait", "wait_for_text"): x["duration" if x["action"] == "wait" else "timeout"] = 0.6
            t = Turn(hand, next((x.get("action") for x in (a.get("actions") or [a]) if isinstance(x, dict)), ""))
            if i in dead: return t.give()  # cut off while it stood in line
            if t.out: t.give(); return text(i, "Not done: your hands have the screen now. Give this part to a hand with the hands tool, or reply with a single dot and wait for their answers.", True)
            held[i] = t
        if name == "computer": sent_at[i] = time.time()
        down(m)

    for line in sys.stdin.buffer:
        try: m = json.loads(line)
        except ValueError: continue
        if m.get("method") == "initialize" and os.environ.get("TALK_PORT"): m["params"].setdefault("capabilities", {})["elicitation"] = {}
        if m.get("method") == "notifications/cancelled":  # the person changed their mind, and no answer will come for this one
            i = m["params"].get("requestId"); dead.add(i); came(i, False); down(m); t = held.pop(i, None); t and t.give(); continue
        if m.get("method") == "tools/list": lists.add(m["id"])
        if m.get("method") == "tools/call": trace("CALL", m["id"], json.dumps(m["params"].get("arguments"), ensure_ascii=False)[:3000])
        if m.get("method") == "tools/call":
            a = drop_doing(unquote(m["params"].setdefault("arguments", {}))); before = going.get(prev) if time.time() - ended.get(prev, 1e12) < .25 else None  # no model reads an answer this fast: both were sent in one reply, and Claude Code runs them one after the other
            if m["params"].get("name") == "computer":
                if before: loose.add(m["id"])
                going[m["id"]], prev, sent[m["id"]] = queue.Queue(), m["id"], m["params"]
                if brings_picture(a): shows.add(m["id"])
            threading.Thread(target=call, args=(m, before), daemon=True).start()
        else: down(m)
    if held: [subprocess.run([hekaton, x], capture_output=True) for x in ("pause", "resume")]  # closed in the middle of something: a rule must not go on clicking, and Hekaton 0.6.0 does not listen to a cancel
    p.stdin.close()
    try: p.wait(5)
    except subprocess.TimeoutExpired: p.kill()


if __name__ == "__main__": main(sys.argv[1], sys.argv[2:])
