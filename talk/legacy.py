"""Only for Hekaton 0.6.0, which can neither ask the person at the moment of a press nor say where its picture is on the screen. The bridge looks at the first buttons of a call before it starts, and finds places by moving the pointer there and back. Delete this file once nobody has that version."""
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


def first_risk(args, labels, place, look):
    """The first button of a call that cannot simply be undone, as far as it can be seen before the call starts."""
    hit = risky(args) or next((labels[k] for s in steps_in(args) if s.get("action") == "press" and RISK.match(labels.get(k := str(s.get("text")), ""))), None)
    spots = [s.get("coordinate") or s["at"] for s in steps_in(args) if s.get("action") in ("left_click", "double_click") and len(s.get("coordinate") or s.get("at") or ()) == 2][:6]
    if hit or not spots: return hit
    t = look()
    try: return next((n[:40] for n in (named(place, c) for c in spots) if len(n) < 40 and RISK.match(n)), None)
    except Exception: return None  # an app that tells nothing about itself
    finally: t.give()
