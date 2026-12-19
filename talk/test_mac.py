"""Checks of the Mac parts on any computer, with no Mac: it says it is on one (sys.platform) and puts small fakes where pyobjc would be. python test_mac.py
What it cannot check is what the real macOS does with these calls: see the list of steps for a real Mac in the hand-off."""
import ast, ctypes, importlib, json, os, plistlib, queue, sys, tempfile, threading, time, types
from pathlib import Path
from unittest import mock
here = Path(__file__).parent
import numpy as np, talk, bar, brains, bridge, crew, legacy, notes, wake, look, scene  # loaded as the real system first: what only reads the system's name at import is then fine

# 0. everything parses, and no file but plat.py names a Windows-only call
for f in sorted(here.glob("*.py")): ast.parse(f.read_text(encoding="utf-8"), f.name)
for f in sorted(here.glob("*.py")):
    t = f.read_text(encoding="utf-8")
    if f.name not in ("plat.py", "test_mac.py", "test_parts.py"): assert not any(x in t for x in ("windll", "winreg", "wintypes", "os.startfile")), f"{f.name} still names a Windows call"

# a Mac: ctypes.windll and winreg now blow up if anything touches them, and the Windows folders are gone from the environment
class Poison:
    def __getattr__(s, n): raise AssertionError("ctypes.windll touched on a Mac: " + n)
ctypes.windll = Poison(); sys.modules["winreg"] = None; sys.platform = "darwin"
for k in ("LOCALAPPDATA", "APPDATA"): os.environ.pop(k, None)

class Win:  # an NSWindow
    def __init__(s): s.calls = []
    def __getattr__(s, n):
        if n.startswith("set"): return lambda *a: s.calls.append((n, *a))
        raise AttributeError(n)
    def windowNumber(s): return 77
WINS, now_win = {}, []
class Widget:
    def __init__(s, key, win=True): s.key = key; WINS[key] = types.SimpleNamespace(window=lambda: s.win); s.win = Win() if win else None
    def winId(s): return s.key
fake_objc = types.ModuleType("objc"); fake_objc.objc_object = lambda c_void_p=None: WINS[c_void_p.value]
class Monitors:
    def __init__(s): s.added = []
    def add(s, kind, mask, h): s.added.append((kind, mask, h)); return object()
M = Monitors()
class NSEvent:
    addGlobalMonitorForEventsMatchingMask_handler_ = staticmethod(lambda mask, h: M.add("global", mask, h))
    addLocalMonitorForEventsMatchingMask_handler_ = staticmethod(lambda mask, h: M.add("local", mask, h))
class Rect:
    def __init__(s, x, y, w, h): s.origin, s.size = types.SimpleNamespace(x=x, y=y), types.SimpleNamespace(width=w, height=h)
class App:
    def __init__(s, name): s.name = name
    def localizedName(s): return s.name
    def processIdentifier(s): return 500
    def activateWithOptions_(s, o): ACTIVATED.append((s.name, o))
ACTIVATED = []
fake_appkit = types.ModuleType("AppKit"); fake_appkit.NSEvent = NSEvent
fake_appkit.NSScreen = types.SimpleNamespace(screens=lambda: [types.SimpleNamespace(frame=lambda: Rect(0, 0, 1440, 900)), types.SimpleNamespace(frame=lambda: Rect(1440, -180, 1920, 1080))])
fake_appkit.NSRunningApplication = types.SimpleNamespace(runningApplicationWithProcessIdentifier_=lambda pid: App("Safari") if pid == 500 else None)
fake_appkit.NSWorkspace = types.SimpleNamespace(sharedWorkspace=lambda: types.SimpleNamespace(frontmostApplication=lambda: App("Safari")))
LIST = [{"kCGWindowOwnerPID": os.getpid(), "kCGWindowNumber": 5, "kCGWindowLayer": 1001, "kCGWindowAlpha": 1, "kCGWindowBounds": {"X": 0, "Y": 0, "Width": 400, "Height": 100}},
        {"kCGWindowOwnerPID": 500, "kCGWindowNumber": 9, "kCGWindowLayer": 0, "kCGWindowAlpha": 1, "kCGWindowName": "Inbox", "kCGWindowBounds": {"X": 10, "Y": 20, "Width": 800, "Height": 600}},
        {"kCGWindowOwnerPID": 501, "kCGWindowNumber": 10, "kCGWindowLayer": 0, "kCGWindowAlpha": 1, "kCGWindowBounds": {"X": 0, "Y": 0, "Width": 10, "Height": 10}}]
fake_quartz = types.ModuleType("Quartz")
fake_quartz.kCGWindowListOptionOnScreenOnly, fake_quartz.kCGWindowListExcludeDesktopElements, fake_quartz.kCGNullWindowID, fake_quartz.kCGWindowListOptionIncludingWindow = 1, 16, 0, 8
fake_quartz.CGWindowListCopyWindowInfo = lambda opts, rel: LIST if opts & 8 == 0 else [d for d in LIST if d["kCGWindowNumber"] == rel]
sys.modules.update(objc=fake_objc, AppKit=fake_appkit, Quartz=fake_quartz)
for m in ("plat", "notes", "brains", "crew", "legacy", "bridge", "talk", "bar", "look", "wake", "scene"): sys.modules.pop(m, None)
import plat, notes, brains, crew, legacy, bridge, talk, bar

# 1. it imports on a Mac without touching windll, and it is the Mac side
assert plat.IS_MAC and not plat.IS_WIN and plat.OS == "Mac" and plat.QUIET == 0 and brains.QUIET == 0 and bridge.QUIET == 0

# 2. the names of programs, fonts and buttons are the Mac's
assert talk.BROWSERS == "Safari,Google Chrome,Brave Browser,Firefox,Microsoft Edge,Arc" and plat.APPS_EG == "Safari, TextEdit"
assert "Mac computer" in brains.HAND and "Mac computer" in brains.LOCAL and "Windows" not in brains.HAND + brains.LOCAL
assert "Segoe" not in bar.QSS + bar.MENU + bar.DIALOG and "-apple-system" in bar.QSS and "@UI@" not in bar.QSS + bar.MENU + bar.DIALOG and "@ICON@" not in bar.QSS
assert all(not (0xe000 <= ord(c) <= 0xf8ff) for g in plat.GLYPH.values() for c in g), "no private-use icon font glyphs on a Mac"
assert {"python", "python3", "hekaton", "claude", "Python"} <= notes.OWN and "hekaton.exe" not in notes.OWN
assert plat.same_program("Google Chrome", "google chrome") and plat.same_program("TextEdit", "TextEdit.app") and not plat.same_program("Safari", "Chrome")
assert notes.add and notes.for_job(tempfile.mkdtemp(), "x", "Google Chrome") == ""
d = tempfile.mkdtemp(); notes.add(d, "Google Chrome", ["Use the address bar."]); assert notes.read(d, "Google Chrome") == "Use the address bar." and "google chrome" in notes.for_job(d, "open google chrome please", "")
assert notes.for_job(d, "hi", "Google Chrome").startswith("[notes about this app, Google Chrome")
assert plat.PATH_RE and __import__("re").findall(plat.PATH_RE, 'saved "/var/folders/x/shot.png" ok') == ["/var/folders/x/shot.png"] and __import__("re").findall(plat.PATH_RE, "see https://a.b/c and /tmp/p.jpg") == ["/tmp/p.jpg"]

# 3. where things are kept and found
assert str(plat.HOME).replace("\\", "/").endswith("Library/Application Support/hekaton-talk") and talk.HOME == plat.HOME and brains.TRACE == plat.HOME / "trace"
h = "/Users/me"
assert plat.hekaton_candidates({"HEKATON_BIN": "/x/hk"}, h, lambda n: "/opt/bin/hekaton") == ["/x/hk", h + "/Applications/hekaton.app/Contents/MacOS/hekaton", "/Applications/hekaton.app/Contents/MacOS/hekaton", "/opt/bin/hekaton"]
assert plat.hekaton_candidates({}, h, lambda n: None) == [h + "/Applications/hekaton.app/Contents/MacOS/hekaton", "/Applications/hekaton.app/Contents/MacOS/hekaton"]
assert plat.claude_candidates(lambda n: "/usr/bin/claude", h) == ["/usr/bin/claude", h + "/.claude/local/claude", h + "/.local/bin/claude", "/opt/homebrew/bin/claude", "/usr/local/bin/claude"]
assert plat.claude_candidates(lambda n: "/usr/local/bin/claude", h)[-1] == "/opt/homebrew/bin/claude" and len(plat.claude_candidates(lambda n: "/usr/local/bin/claude", h)) == 4 and plat.claude_candidates(lambda n: None, h)[0] == h + "/.claude/local/claude"
tmp = Path(tempfile.mkdtemp()); fake_hk = tmp / "hk"; fake_hk.write_text("x")
with mock.patch.dict(os.environ, {"HEKATON_BIN": str(fake_hk)}): assert plat.hekaton_bin() == fake_hk
with mock.patch.object(Path, "home", return_value=tmp / "nobody"), mock.patch("shutil.which", return_value=None), mock.patch.dict(os.environ, {"HEKATON_BIN": ""}): assert plat.hekaton_bin().name == "hekaton" and "Applications" in str(plat.hekaton_bin())
with mock.patch.object(Path, "home", return_value=tmp):
    (tmp / "Library/Preferences/com.apple.LaunchServices").mkdir(parents=True); assert plat.browser() == ["Safari"], "no setting: Safari"
    (tmp / "Library/Preferences/com.apple.LaunchServices/com.apple.launchservices.secure.plist").write_bytes(plistlib.dumps({"LSHandlers": [{"LSHandlerURLScheme": "http", "LSHandlerRoleAll": "com.apple.safari"}, {"LSHandlerURLScheme": "https", "LSHandlerRoleAll": "com.brave.Browser"}]}))
    assert plat.browser() == ["Brave Browser"]
assert plat.new_window(["Safari"], "https://a.b")[0] == "osascript" and any("https://a.b" in x for x in plat.new_window(["Google Chrome"], "https://a.b"))
assert plat.new_window(["/x/chrome", "--profile-directory=1"], "https://a.b") == ["/x/chrome", "--profile-directory=1", "--new-window", "https://a.b"] and 'a\\"b' in "".join(plat.new_window(["Brave Browser"], 'https://a"b'))

# 4. the overlay helper: kept out of pictures, click-through for glass, on every Space, over full-screen apps, no shadow
g = Widget(1); assert plat.overlay(g, True) is True
want = {("setSharingType_", 0), ("setIgnoresMouseEvents_", True), ("setLevel_", 1000), ("setHasShadow_", False), ("setCollectionBehavior_", 1 | 16 | 64 | 256), ("setHidesOnDeactivate_", False)}
assert want <= set(g.win.calls), g.win.calls
t = Widget(2); plat.overlay(t, False); assert ("setSharingType_", 0) in t.win.calls and not any(c[0] == "setIgnoresMouseEvents_" for c in t.win.calls) and ("setLevel_", 1001) in t.win.calls, t.win.calls
f = Widget(3); plat.overlay(f, True, film=True); assert not any(c[0] == "setSharingType_" for c in f.win.calls) and ("setIgnoresMouseEvents_", True) in f.win.calls, "filming shows the glass in recordings"
assert plat.overlay(Widget(4, win=False), True) is None, "no NSWindow yet: nothing happens, no error"
assert plat.own(g) == os.getpid() << 32 | 77

# 5. windows, in Hekaton's own handle (pid in the high half), points, top left
w9 = 500 << 32 | 9
assert plat.windows() == [w9] and plat.foreground() == w9 and plat.frame(w9) == (10, 20, 810, 620) and plat.title(w9) == "Inbox" and plat.program(w9) == ("Safari", 500) and plat.front_name() == "Safari" and notes.front_app() == "Safari"
assert plat.monitors() == [(0, 0, 1440, 900), (1440, 0, 3360, 1080)] and plat.monitor_of(w9) == (0, 0, 1440, 900) and plat.scale() == 1.0 and plat.name_at(5, 5) == ""
assert bridge.on_screen({}, [.5, .5], w9) == [410, 320]
plat.front(w9); assert ACTIVATED == [("Safari", 2)]
assert crew.Crew(types.SimpleNamespace()).place({"turn": "x"}) == {} and crew.program is plat.program

# 6. the key: Ctrl+Opt+Space (the saved setting), seen by a global and a local monitor, not taken from anyone
pressed = threading.Event(); name = plat.hotkey(pressed.set); assert name == "Ctrl+Opt+Space" and [k for k, _, _ in M.added] == ["global", "local"] and M.added[0][1] == 1 << 10
class Ev:
    def __init__(s, code, flags): s.c, s.f = code, flags
    def keyCode(s): return s.c
    def modifierFlags(s): return s.f
h0 = M.added[0][2]
h0(Ev(4, 0x40000 | 0x80000)); h0(Ev(49, 0x40000)); h0(Ev(49, 0x40000 | 0x20000)); h0(Ev(49, 0x40000 | 0x20000 | 0x80000)); time.sleep(.1); assert not pressed.is_set(), "wrong chords do nothing"
assert M.added[1][2](Ev(49, 0x40000 | 0x80000 | 0x10000)) is not None, "caps lock does not matter, and a local monitor hands the key on"; assert pressed.wait(1)
M.added.clear(); tries = []
NSEvent.addGlobalMonitorForEventsMatchingMask_handler_ = staticmethod(lambda mask, h: tries.append(1) or (None if len(tries) == 1 else M.add("global", mask, h)))
assert plat.hotkey(lambda: None) == "Ctrl+Opt+H" and plat.mac_chord("cmd+shift+k")[:2] == (0x100000 | 0x20000, 40) and plat.mac_chord("ctrl+f5") is None, "the next chord when the first cannot be watched"

# 7. one Talk at a time
held = set()
def grab(fh):
    if fh.name in held: raise OSError("held")
    held.add(fh.name)
lock = Path(tempfile.mkdtemp()) / "a" / "talk.lock"; assert plat._lock(lock, grab) is True and plat._lock(lock, grab) is False
try: import fcntl
except ImportError: print("note: no fcntl here (Windows): the real flock was not tried, only the lock logic")
else:
    p2 = Path(tempfile.mkdtemp()) / "talk.lock"; lk = lambda fh: fcntl.flock(fh, fcntl.LOCK_EX | fcntl.LOCK_NB); assert plat._lock(p2, lk) is True and plat._lock(p2, lk) is False

# 8. the model's process ends with Talk
class Proc:
    def __init__(s): s.dead = False; s.pid = 1
    def poll(s): return 0 if s.dead else None
    def kill(s): s.dead = True
a, b = Proc(), Proc(); b.dead = True; assert brains.tie(a) is True and brains.tie(b) is True; plat.reap(); assert a.dead
calls = []
with mock.patch("subprocess.run", lambda c, **k: calls.append(c)), mock.patch("os.kill", lambda *x: calls.append(x)): plat.kill_tree(4242)
assert calls[0][:3] == ["pkill", "-KILL", "-P"] and calls[1][0] == 4242

# 9. speech on the processor, and a missing microphone name
shown = []; ear = talk.Ear.__new__(talk.Ear); ear.show, ear.where = lambda *k: shown.append(k), "gpu"; loaded = []
def load(name, device, kind): loaded.append((name, device, kind)); ear.device = device; ear.m = types.SimpleNamespace(transcribe=lambda *a, **k: ([], None))
ear.load = load; ear.open(); assert loaded == [("base", "cpu", "int8")], loaded
seen = []
class Stream:
    def __init__(s, **k): seen.append(k["device"]); raise RuntimeError("stop")
sd = types.ModuleType("sounddevice"); sd.PortAudioError = type("PortAudioError", (Exception,), {})
def qd(name, kind):
    if name == "Microphone (Realtek Audio)": raise ValueError("no such device")
    return {"default_samplerate": 48000}
sd.query_devices, sd.InputStream = qd, Stream; sys.modules["sounddevice"] = sd
try: talk.microphone("Microphone (Realtek Audio)", queue.Queue())
except RuntimeError: pass
assert seen == [None], "an unknown microphone name falls back to the default one"

# 10. Pace reaches the model on a Mac as it does anywhere: the menu changes the setting, which is saved and restarts the model; the model reads it for its prompt, the bridge for the rest between steps
A = types.SimpleNamespace(apps=None, brain=None, ear=None, local_url=None, instructions=None, fresh=True, hands=None, hold_for=.6, wav="x", scene=None, mic=None, mode="live", pause=1.6, work=tempfile.mkdtemp(), notes=None)
app = talk.App(A, lambda *x: None); restarted = []; app.restart = lambda: restarted.append(1)
for key, gap in (("careful", .6), ("fast", 0.0), ("normal", .15)): app.change("pace", key); assert app.cfg["pace"] == key and brains.pace(app.cfg)["gap"] == gap, key
assert len(restarted) == 3 and bridge.paced({"actions": [{"action": "left_click"}, {"action": "left_click"}]}, brains.pace({"pace": "careful"})["gap"])["actions"][1] == {"action": "wait", "duration": .6}
assert 'a.change("pace", k)' in (here / "bar.py").read_text(encoding="utf-8"); app.over = True
print("all mac parts pass")
