"""Only for Hekaton 0.6.0, which can neither ask the person at the moment of a press nor say where its picture is on the screen. The bridge looks at the first buttons of a call before it starts, and finds places from one look at where it sees the pointer; it never moves the pointer for that. Delete this file once nobody has that version."""
import ctypes, json, re, subprocess, time
import ctypes.wintypes as W
from bridge import QUIET, steps_in

RISK = re.compile(r"^\W*(?:(?:yes|ok|okay)\b\W*)?(?:send|delete|buy|purchase|pay|post|publish|submit|place (?:your )?order|order now|checkout|check out|transfer|empty trash|discard"
                  r"|(?:un|dis)?enroll?|(?:un|de)?register|drop(?!\W?downs?\b)|swap|withdraw|confirm|finish|complete (?:purchase|order|enrollment|registration))\b", re.I)


def risky(args):
    for s in steps_in(args):
        if isinstance(s, dict) and (s.get("action") in ("click_text", "press") or "target" in s):
            m = RISK.match(str(s.get("text") or s.get("target") or ""))
            if m: return str(s.get("text") or s.get("target"))[:40]


def from_screen(rect, long, x, y):
    """Where Hekaton shows a point of the screen in a picture of `rect` whose long edge is at most `long`: its own sum (scale.rs from_screen), clamped inside the picture."""
    left, top, right, bottom = rect; w, h = right - left, bottom - top; s = min(1, long / max(w, h, 1)); sw, sh = int(w * s), int(h * s)
    return [min(max(round((x - left) * s), 0), sw - 1), min(max(round((y - top) * s), 0), sh - 1)]


def to_screen(rect, long, xy):
    left, top, right, bottom = rect; s = min(1, long / max(right - left, bottom - top, 1)); return [left + int(xy[0] / s), top + int(xy[1] / s)]


def fit(rects, longs, cursor, seen):
    """The picture frames (screen part, long edge) that put the real pointer where Hekaton says it sees it, best first. A frame the pointer is inside counts most;
    one it is outside of still counts when Hekaton's clamp to the picture's edge gives the same pixel, which rules out most of the others."""
    x, y = cursor; ok = [(r, n) for r in dict.fromkeys(rects) for n in dict.fromkeys(longs) if from_screen(r, n, x, y) == list(seen)]
    return sorted(ok, key=lambda f: not (f[0][0] <= x < f[0][2] and f[0][1] <= y < f[0][3]))


class Place:
    """Turns a pixel of the model's last picture into a point of the real screen, and never moves the pointer to do it (Jon, 2026-12-18: the pointer jumped to a button and back 8 times in 75 s).
    One look at where Hekaton sees the pointer, held against the monitors and the window, tells which part of the screen the picture shows and at what size."""
    LONGS = (1440, 1024)  # the bridge asks for 1440 wide pictures; a hand keeps Hekaton's own 1024
    def __init__(self, hekaton, session, hwnd): self.cmd, self.hwnd, self.map = [hekaton, "hk", "computer", "action=cursor_position", f"session_id={session}", *([f"scope=hwnd:{hwnd}"] if hwnd else [])], int(hwnd or 0), None; self.woken = set()

    def seen(self):
        r = subprocess.run(self.cmd, capture_output=True, text=True, encoding="utf-8", creationflags=QUIET); m = re.search(r"cursor at \[(-?\d+), ?(-?\d+)\]", r.stdout)
        if not m: raise RuntimeError((r.stdout + r.stderr).strip()[:200])
        return int(m[1]), int(m[2])

    def rects(self, top):
        """Every part of the screen a picture can show, the likeliest first: the window it is scoped to, the monitor of the window in front, then every monitor."""
        U, out = ctypes.windll.user32, []
        if self.hwnd:
            r = W.RECT(); ctypes.windll.dwmapi.DwmGetWindowAttribute(W.HWND(self.hwnd), 9, ctypes.byref(r), ctypes.sizeof(r)); out.append((r.left, r.top, r.right, r.bottom))
            U.GetWindowRect(W.HWND(self.hwnd), ctypes.byref(r)); out.append((r.left, r.top, r.right, r.bottom))
        class MI(ctypes.Structure): _fields_ = [("cb", W.DWORD), ("rc", W.RECT), ("work", W.RECT), ("flags", W.DWORD)]
        def mon(h):
            i = MI(); i.cb = ctypes.sizeof(MI); U.GetMonitorInfoW(h, ctypes.byref(i)); return i.rc.left, i.rc.top, i.rc.right, i.rc.bottom
        if top: out.append(mon(U.MonitorFromWindow(W.HWND(top), 2)))
        each = []; cb = ctypes.WINFUNCTYPE(W.BOOL, W.HMONITOR, W.HDC, ctypes.POINTER(W.RECT), W.LPARAM)(lambda h, *_: each.append(mon(h)) or True)
        U.EnumDisplayMonitors(None, None, cb, 0); return out + each

    def __call__(self, xy):
        U, c = ctypes.windll.user32, W.POINT(); r = W.RECT(); top = U.GetForegroundWindow(); ctypes.windll.dwmapi.DwmGetWindowAttribute(W.HWND(self.hwnd or top), 9, ctypes.byref(r), ctypes.sizeof(r)); w, h = r.right - r.left, r.bottom - r.top
        if max(xy) <= 1: return [round(r.left + xy[0] * w), round(r.top + xy[1] * h)]
        for _ in range(3):  # the person may move the pointer while Hekaton looks: then look again
            U.GetCursorPos(ctypes.byref(c)); was = c.x, c.y; seen = self.seen(); U.GetCursorPos(ctypes.byref(c))
            if (c.x, c.y) == was: break
        rects = self.rects(top); found = fit([*(self.map[:1] if self.map else ()), *rects], [*(self.map[1:] if self.map else ()), *self.LONGS], (c.x, c.y), seen)
        if found: self.map = found[0]
        return to_screen(*(self.map or (rects[0], 1024 if self.hwnd else 1440)), xy)  # nothing fits (a picture of a window that moved): the last frame that fitted, else the likeliest one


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


def first_risk(args, labels, place, look):
    """The first button of a call that cannot simply be undone, as far as it can be seen before the call starts."""
    hit = risky(args) or next((labels[k] for s in steps_in(args) if s.get("action") == "press" and RISK.match(labels.get(k := str(s.get("text")), ""))), None)
    spots = [s.get("coordinate") or s["at"] for s in steps_in(args) if s.get("action") in ("left_click", "double_click") and len(s.get("coordinate") or s.get("at") or ()) == 2][:6]
    if hit or not spots: return hit
    t = look()
    try: return next((n[:40] for n in (named(place, c) for c in spots) if len(n) < 40 and RISK.match(n)), None)
    except Exception: return None  # an app that tells nothing about itself
    finally: t.give()
