"""Several hands at work at once: each has its own window and its own Claude session. They think at the same time and take turns with the one mouse."""
import os, re, subprocess, threading, time
from collections import deque
from pathlib import Path
import brains, plat

SHORT = "When you have it, reply with only the answer: your one best pick, at most 7 words, no list, no sentence."
MOST = 8


class Turns:
    """Who may use the mouse now. First come, first served."""
    def __init__(self): self.line, self.c = deque(), threading.Condition()
    def take(self, wait=60):
        me = object()
        with self.c:
            self.line.append(me); ok = self.c.wait_for(lambda: self.line[0] is me, wait)
            if not ok: self.line.remove(me); self.c.notify_all()
        return me if ok else None
    def give(self, me):
        with self.c:
            if me in self.line: self.line.remove(me); self.c.notify_all()


program, windows, frame, put, browser = plat.program, plat.windows, plat.frame, plat.put, plat.browser  # every call that only one system has is in plat.py


class Hand:
    def __init__(self, name): self.name, self.hwnd, self.brain, self.said, self.note, self.missed = name, None, None, "", "", []


def plate(s, most=46):
    """An answer as it fits on its window: the first thing said, cut between words."""
    s = re.split(r"[;\n]|\. ", s)[0].strip(); return s if len(s) <= most else s[:most].rsplit(" ", 1)[0].rstrip(",:") + "..."


class Crew:
    def __init__(self, app): self.app, self.hands, self.turns, self.lock, self.out, self.news = app, {}, Turns(), threading.Lock(), False, False; self.t0 = 0
    busy = property(lambda s: s.out and any(not h.brain or h.brain.busy for h in list(s.hands.values())))

    def send(self, jobs):
        """New names get a window and a session, known names get their new job. Comes back at once."""
        jobs = [{"name": " ".join(str(j["name"]).split())[:18], "open": str(j.get("open") or ""), "task": str(j["task"])} for j in jobs if j.get("name") and j.get("task")]; new = [j for j in jobs if j["name"] not in self.hands]; room = MOST - len(self.hands)
        for j in jobs:
            if j not in new: h = self.hands[j["name"]]; h.said = ""; h.brain and h.brain.tell(f"[finished] Your job is now: {j['task']} {SHORT}")
        for j in new[:room]: self.hands[j["name"]] = Hand(j["name"])
        self.out, self.t0, self.wish = True, time.time(), self.app.words; threading.Thread(target=self.open, args=(new[:room],), daemon=True).start(); return f"{len(self.hands)} hands are out" + (f"; no room for {len(new) - room} more" if len(new) > room else "") + ". They tell the person their own answers. Reply with a single dot now."

    def place(self, q):
        """Where a hand goes when it types an address instead of using the mouse: the address bar."""
        h = self.hands.get(q["turn"]); f = q.get("act") == "goto" and h and h.hwnd and frame(h.hwnd); return {"at": [f[0] + (f[2] - f[0]) * 3 // 10, f[1] + 56]} if f else {}

    def boxes(self, n):
        x, y, W, H = self.app.area(); rows = 1 if n < 4 else 2; g = 8; top = -(-n // rows); return [(x + i * W // k + g // 2, y + r * H // rows + g // 2, W // k - g, H // rows - g) for r, k in enumerate((top, n - top)[:rows]) for i in range(k)]  # every row is filled

    def open(self, jobs):
        with self.lock:
            place = dict(zip(list(self.hands), self.boxes(len(self.hands)))); seen = []
            for h in list(self.hands.values()):
                if h.hwnd: seen.append({"name": h.name, "rect": put(h.hwnd, *place[h.name])})
            seen and self.app.put("hands", seen)
            for j in jobs:
                h = self.hands.get(j["name"])
                if not h: continue
                h.hwnd = self.window(j["open"])
                if not h.hwnd: self.hands.pop(h.name); self.app.show("note", f"Could not open {j['open'][:40]}"); continue
                seen.append({"name": h.name, "rect": put(h.hwnd, *place[h.name])}); self.app.put("hands", list(seen)); self.app.count(len(self.hands)); threading.Thread(target=self.begin, args=(h, j["task"]), daemon=True).start()

    def window(self, what):
        before = set(windows()); web = re.match(r"(https?://)?[\w-]+(\.[\w-]+)+([/?#]\S*)?$", what) or not what
        if web: exe = self.app.a.browser.split("|") if self.app.a.browser else browser(); url = what or "about:blank"; subprocess.Popen(plat.new_window(exe, url if re.match(r"https?:|about:", url) else "https://" + url))
        else:
            for h in before:  # a program that is open already
                if (what.lower() in plat.title(h).lower() or plat.same_program(program(h)[0], what)) and h not in {x.hwnd for x in self.hands.values()}: return h
            try: plat.launch(what)
            except OSError: return None
        end = time.time() + 20
        while time.time() < end:
            for h in windows():
                if h not in before and program(h)[1] != os.getpid(): return h
            time.sleep(.05)

    def begin(self, h, task):
        def show(kind, v):
            if h.name not in self.hands: return
            if kind == "acts": h.note = "acted"; h.said and self.app.put("hand", {"name": h.name, "said": ""}); h.said = ""; self.app.log("hand", f"{h.name}: {self.app.plain(v)}")
            elif kind == "says" and h.brain: self.news = True; h.said = re.sub(r"[*`\n]+", " ", v).strip(" ."); self.app.put("hand", {"name": h.name, "said": plate(h.said)}); self.app.log("DONE", f"{h.name}: {h.said}"); self.check()
            elif kind == "idle" and h.brain: self.app.put("hand", {"name": h.name, "said": plate(h.said)}) if h.said else None; self.check()
            elif kind == "gone": h.said = "stopped working"; self.app.put("hand", {"name": h.name, "said": h.said})
        try: h.brain = brains.Claude(self.app.cfg, show, Path(self.app.a.work) / f"hand-{re.sub(r'[^a-z0-9]', '', h.name.lower())}", self.app.env(), self.app.hands_spec, hand={"name": h.name, "hwnd": h.hwnd, "task": f'The person said: "{self.wish}" Your part: {task} Never ask back, decide yourself. {SHORT}'})
        except Exception as e: self.app.show("note", f"{h.name}: {str(e)[:80]}"); return
        while h.missed: h.brain.tell(h.missed.pop(0))  # what was said while it was starting

    def check(self):
        """All done: the main model gets every answer and sums them up for the person."""
        with self.turns.c:
            if not self.out or self.busy or not all(h.said for h in list(self.hands.values())): return
            self.out = False; news, self.news = self.news, False
        if not news: return self.app.mood()  # those words were not for them
        self.app.log("note", f"all {len(self.hands)} hands done in {time.time() - self.t0:.1f} s"); self.app.summed("[hands] Tell the person the outcome in one plain sentence of at most 14 words, no list. " + "; ".join(f"{h.name}: {h.said}" for h in self.hands.values()))

    def tell(self, text, again=True):
        self.out, self.t0 = True, time.time()
        if text.startswith("[finished]"): text += f" ({SHORT} If it has nothing to do with your part, only a dot.)"
        for h in list(self.hands.values()): h.brain.tell(text) if h.brain else h.missed.append(text)
    def interrupt(self, wave=True):
        for h in list(self.hands.values()):
            if h.brain: h.said = ""; h.brain.interrupt()
        self.hands and wave and self.app.put("wave", 0)
    def away(self):
        """Send every hand home. Their windows stay."""
        old, self.hands, self.out = list(self.hands.values()), {}, False; old and self.app.put("hands", []); t = [threading.Thread(target=h.brain.close, daemon=True) for h in old if h.brain]; [x.start() for x in t]; return t
