"""Every call that only one operating system has, in one place: Windows (user32, dwmapi, kernel32, winreg) and macOS (pyobjc). The rest of Talk asks here and never names either.
Windows ids are HWNDs. Mac ids are Hekaton's own handle for a window: the owner's pid shifted left 32 bits, plus the CGWindowID. Rects are (left, top, right, bottom) in the units Hekaton uses: pixels on Windows, points of the global display space (origin top left of the main display) on a Mac.
The pyobjc modules are imported only inside Mac functions, so Windows never loads them and nothing here touches ctypes.windll on a Mac."""
import atexit, os, queue, re, shutil, signal, subprocess, sys, threading, time
from pathlib import Path

IS_WIN, IS_MAC = sys.platform == "win32", sys.platform == "darwin"
if not (IS_WIN or IS_MAC): raise ImportError("Hekaton Talk runs on Windows and macOS")
OS, QUIET, MINE = ("Windows", 0x08000000, "HekatonTalk") if IS_WIN else ("Mac", 0, "HekatonTalk")
HOME = Path(os.environ["LOCALAPPDATA"]) / "hekaton-talk" if IS_WIN else Path.home() / "Library/Application Support/hekaton-talk"
BROWSERS = "brave.exe,chrome.exe,msedge.exe,firefox.exe" if IS_WIN else "Safari,Google Chrome,Brave Browser,Firefox,Microsoft Edge,Arc"
APPS_EG, APPS_ARG = ("msedge.exe, spotify.exe", "msedge.exe,spotify.exe") if IS_WIN else ("Safari, TextEdit", "Safari,TextEdit")  # for the "Choose..." prompt and for --apps
UI = "'Segoe UI Variable Text'" if IS_WIN else "'-apple-system', 'SF Pro Text', 'Helvetica Neue'"  # font families, as a style sheet writes them
ICON = "'Segoe Fluent Icons', 'Segoe MDL2 Assets'" if IS_WIN else "'-apple-system', 'Apple Symbols', 'Arial Unicode MS'"
GLYPH = {"mic": "\ue720", "stop": "\ue71a", "gear": "\ue713", "hide": "\ue70d", "muted": "\uf781"} if IS_WIN else {"mic": "\u25cf", "stop": "\u25a0", "gear": "\u2699", "hide": "\u2304", "muted": "\u25cb"}  # the Mac has no icon font: plain shapes
def hekaton_door():
    """Where Hekaton's daemon listens and the key it wants: (port, token), or None. The token is rewritten at each daemon start."""
    data = Path(os.environ["LOCALAPPDATA"]) / "hekaton" if IS_WIN else Path.home() / "Library/Application Support/hekaton"
    try: token = (data / "token").read_text(encoding="utf-8").strip()
    except OSError: return None
    port = os.environ.get("HEKATON_PORT")
    if not port:
        try: port = __import__("json").loads((data / "config.json").read_text(encoding="utf-8")).get("port")
        except (OSError, ValueError, AttributeError): port = None
    return int(port or 47811), token


PATH_RE = r"[A-Za-z]:[^\n\"]+?\.(?:png|jpe?g|webp)" if IS_WIN else r"(?<![\w:/.])/[^\n\"]+?\.(?:png|jpe?g|webp)"  # a picture file named in Hekaton's answer


def hekaton_candidates(env, home, which):
    """Where a Mac may keep hekaton, best first."""
    return [p for p in (env.get("HEKATON_BIN"), home + "/Applications/hekaton.app/Contents/MacOS/hekaton", "/Applications/hekaton.app/Contents/MacOS/hekaton", which("hekaton")) if p]


def claude_candidates(which, home):
    """Where a Mac may keep Claude Code, in the order to look."""
    return list(dict.fromkeys(p for p in (which("claude"), home + "/.claude/local/claude", home + "/.local/bin/claude", "/opt/homebrew/bin/claude", "/usr/local/bin/claude") if p))


def hekaton_bin():
    if IS_WIN: return Path(os.environ["LOCALAPPDATA"]) / "Programs/Hekaton/hekaton.exe"
    c = hekaton_candidates(os.environ, str(Path.home()), shutil.which); return Path(next((p for p in c if Path(p).is_file()), c[0] if c else "hekaton"))


HEKATON = hekaton_bin()
_kids, _keep = [], []


if IS_WIN:
    import ctypes
    from ctypes import wintypes as w
    U, K, D = ctypes.windll.user32, ctypes.windll.kernel32, ctypes.windll.dwmapi
    for f, a, r in ((U.SetWindowDisplayAffinity, [w.HWND, w.DWORD], w.BOOL), (U.SetForegroundWindow, [w.HWND], w.BOOL), (U.GetForegroundWindow, [], w.HWND), (U.ShowWindow, [w.HWND, ctypes.c_int], w.BOOL), (U.IsIconic, [w.HWND], w.BOOL), (U.SetPropW, [w.HWND, w.LPCWSTR, w.HANDLE], w.BOOL), (U.GetPropW, [w.HWND, w.LPCWSTR], w.HANDLE), (U.SetWindowPos, [w.HWND, w.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, w.UINT], w.BOOL), (U.GetWindow, [w.HWND, w.UINT], w.HWND), (D.DwmGetWindowAttribute, [w.HWND, w.DWORD, ctypes.c_void_p, w.DWORD], None)):
        f.argtypes = a
        if r is not None: f.restype = r
    EACH = ctypes.WINFUNCTYPE(ctypes.c_bool, w.HWND, w.LPARAM)

    class MI(ctypes.Structure): _fields_ = [("cb", w.DWORD), ("rc", w.RECT), ("work", w.RECT), ("flags", w.DWORD)]
    def dpi_aware(): ctypes.windll.shcore.SetProcessDpiAwareness(2)
    def app_id(): ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID("Hekaton.Talk")
    def agent(): pass
    def scale(): return U.GetDpiForSystem() / 96
    def cursor(): p = w.POINT(); U.GetCursorPos(ctypes.byref(p)); return p.x, p.y
    def mouse_down(): return bool(U.GetAsyncKeyState(1) & 0x8000)
    def stop_key_down(): return any(U.GetAsyncKeyState(k) & 0x8000 for k in (0x1B, 0x13))  # Esc or Pause: every stop key Hekaton offers
    def foreground(): return U.GetForegroundWindow() or 0
    def own(widget): return int(widget.winId())
    def focused(widget): return U.GetForegroundWindow() == int(widget.winId())
    def front(h, restore=False):
        if restore and U.IsIconic(h): U.ShowWindow(h, 4)
        U.SetForegroundWindow(h)
    def put_away(widget, away): U.ShowWindow(int(widget.winId()), 7 if away else 4)  # minimised, so its taskbar button stays; neither takes the keyboard
    def overlay(widget, glass=False, film=False):
        """Left out of screen pictures (unless filming). Windows: that is all it takes, the click-through comes from Qt's flags."""
        return None if film else U.SetWindowDisplayAffinity(int(widget.winId()), 0x11)
    def mark(widget): U.SetPropW(int(widget.winId()), MINE, 1)  # how a second start finds the first bar
    def _rect(h): r = w.RECT(); D.DwmGetWindowAttribute(h, 9, ctypes.byref(r), 16); return r
    def frame(h): r = _rect(h); return r.left, r.top, r.right, r.bottom
    def outer(h): r = w.RECT(); U.GetWindowRect(w.HWND(h), ctypes.byref(r)); return r.left, r.top, r.right, r.bottom
    def put(h, x, y, W, H):
        """Place a window so that the part you can see fills the box. Returns what you can see."""
        U.ShowWindow(h, 9); U.SetWindowPos(h, None, x, y, W, H, 0x14); o, r = w.RECT(), _rect(h); U.GetWindowRect(h, ctypes.byref(o)); U.SetWindowPos(h, None, x - (r.left - o.left), y - (r.top - o.top), W + (r.left - o.left) + (o.right - r.right), H + (r.top - o.top) + (o.bottom - r.bottom), 0x54); r = _rect(h); return [r.left, r.top, r.right - r.left, r.bottom - r.top]
    def title(h): b = ctypes.create_unicode_buffer(300); U.GetWindowTextW(h, b, 300); return b.value
    def program(hwnd):
        """The program of a window as its file name in lower case, and its process id."""
        pid = w.DWORD(); U.GetWindowThreadProcessId(w.HWND(hwnd), ctypes.byref(pid)); K.OpenProcess.restype = w.HANDLE; h = K.OpenProcess(0x1000, False, pid); b = ctypes.create_unicode_buffer(400); n = w.DWORD(400); ok = h and K.QueryFullProcessImageNameW(w.HANDLE(h), 0, b, ctypes.byref(n)); h and K.CloseHandle(w.HANDLE(h)); return (Path(b.value).name.lower() if ok else ""), pid.value
    def same_program(name, what): return name == what.lower().removesuffix(".exe") + ".exe"
    def front_name(): return program(foreground())[0]
    def own_names(): return set()
    def windows():
        """Every ordinary window that can be seen, newest on top first."""
        out = []
        def each(h, _):
            off = ctypes.c_int(); D.DwmGetWindowAttribute(h, 14, ctypes.byref(off), 4)
            if U.IsWindowVisible(h) and not off.value and U.GetWindowTextLengthW(h) and not U.GetWindow(h, 4) and not U.GetWindowLongW(h, -20) & 0x80: out.append(h)
            return True
        U.EnumWindows(EACH(each), 0); return out
    def _mon(h): i = MI(); i.cb = ctypes.sizeof(MI); U.GetMonitorInfoW(h, ctypes.byref(i)); return i.rc.left, i.rc.top, i.rc.right, i.rc.bottom
    def monitor_of(h): return _mon(U.MonitorFromWindow(w.HWND(h), 2))
    def monitors():
        each = []; cb = ctypes.WINFUNCTYPE(w.BOOL, w.HMONITOR, w.HDC, ctypes.POINTER(w.RECT), w.LPARAM)(lambda h, *_: each.append(_mon(h)) or True); U.EnumDisplayMonitors(None, None, cb, 0); return each
    def name_at(x, y):
        """What the thing at a point of the screen calls itself, as a screen reader would say it (MSAA). Empty when the program does not tell."""
        class Var(ctypes.Structure): _fields_ = [("vt", ctypes.c_ushort), ("r", ctypes.c_ushort * 3), ("v", ctypes.c_void_p), ("w", ctypes.c_void_p)]
        ole, aut = ctypes.windll.ole32, ctypes.windll.oleaut32; ole.CoInitialize(None); acc, child, name = ctypes.c_void_p(), Var(), ctypes.c_void_p(); pt = ctypes.c_longlong((y << 32) | (x & 0xFFFFFFFF))
        if ctypes.windll.oleacc.AccessibleObjectFromPoint(pt, ctypes.byref(acc), ctypes.byref(child)) or not acc: return ""
        table = ctypes.cast(ctypes.cast(acc, ctypes.POINTER(ctypes.c_void_p))[0], ctypes.POINTER(ctypes.c_void_p))
        try:
            ctypes.WINFUNCTYPE(ctypes.c_long, ctypes.c_void_p, Var, ctypes.POINTER(ctypes.c_void_p))(table[10])(acc, child, ctypes.byref(name))
            if not name: return ""
            s = ctypes.wstring_at(name); aut.SysFreeString(name); return s
        finally: ctypes.WINFUNCTYPE(ctypes.c_ulong, ctypes.c_void_p)(table[2])(acc)
    def first():
        """Only one Talk at a time, or two would listen and act. A second start brings the first one up and is over."""
        K.CreateMutexW(None, False, "Local\\" + MINE)
        if K.GetLastError() != 183: return True
        def each(h, _):
            if U.GetPropW(h, MINE): U.IsIconic(h) and U.ShowWindow(h, 4); U.SetForegroundWindow(h)
            return True
        U.EnumWindows(EACH(each), 0); return False
    def hotkey(press, key=None, more=((0x2 | 0x1, 0x48, "Ctrl+Alt+H"), (0x8 | 0x4, 0x48, "Win+Shift+H"))):
        """Register the saved key (Ctrl+Alt+Space unless changed; Ctrl+Shift+Space is ChatGPT's), or else the first free fallback, and call `press` each time. Runs in its own thread; returns the name of the key."""
        import wake
        choices = [c for c in (wake.chord(key), wake.chord(wake.KEY)) if c] + list(more); named = queue.Queue()
        def run():
            for mod, key, name in choices:
                if U.RegisterHotKey(None, 1, mod | 0x4000, key): named.put(name); break
            else: named.put(None); return
            m = w.MSG()
            while U.GetMessageW(ctypes.byref(m), None, 0, 0) > 0:
                if m.message == 0x312: press()
        threading.Thread(target=run, daemon=True).start(); return named.get()
    def tie(p, made=[]):
        """A model's process ends when Talk does, even if Talk crashes or is killed. What that process started itself is let go and ends by itself."""
        K.CreateJobObjectW.restype = ctypes.c_void_p
        if not made: made.append(K.CreateJobObjectW(None, None)); info = (ctypes.c_uint32 * 36)(); info[4] = 0x2000 | 0x1000; K.SetInformationJobObject(ctypes.c_void_p(made[0]), 9, info, 144)  # kill when closed, children break away
        return bool(K.AssignProcessToJobObject(ctypes.c_void_p(made[0]), ctypes.c_void_p(int(p._handle))))
    def kill_tree(pid): subprocess.run(["taskkill", "/F", "/T", "/PID", str(pid)], capture_output=True, creationflags=QUIET)
    def reap(): pass
    def guard(): pass
    def speaker_meter():
        """How loud the speakers play right now (0 to 1, the peak), from Windows' own meter on the default output: a function
        that reads it (about 60 microseconds), or None. Lets Talk tell a voice in the room from a game, a TV or music playing."""
        import ctypes, uuid
        from ctypes import POINTER, WINFUNCTYPE, HRESULT, byref, c_float, c_int, c_uint, c_void_p
        class GUID(ctypes.Structure): _fields_ = [("b", ctypes.c_ubyte * 16)]
        def guid(t): g = GUID(); ctypes.memmove(byref(g), uuid.UUID(t).bytes_le, 16); return g
        def call(obj, i, types, *args): return WINFUNCTYPE(HRESULT, c_void_p, *types)(ctypes.cast(obj, POINTER(POINTER(c_void_p)))[0][i])(obj, *args)
        try:
            ole = ctypes.OleDLL("ole32"); ole.CoInitializeEx(None, 0)
            en, dev, meter = c_void_p(), c_void_p(), c_void_p()
            ole.CoCreateInstance(byref(guid("BCDE0395-E52F-467C-8E3D-C4579291692E")), None, 23, byref(guid("A95664D2-9614-4F35-A746-DE8DB63617E6")), byref(en))  # the device list
            call(en, 4, (c_int, c_int, POINTER(c_void_p)), 0, 1, byref(dev))  # the default output, for media
            call(dev, 3, (c_void_p, c_uint, c_void_p, POINTER(c_void_p)), byref(guid("C02216F6-8C67-4B5B-9D00-D008E73E0064")), 23, None, byref(meter))  # its peak meter
        except OSError: return None
        def level():
            v = c_float()
            try: call(meter, 3, (POINTER(c_float),), byref(v)); return v.value
            except OSError: return None
        return level

    def mic_users():
        """Which other programs take sound from a microphone right now (dictation, a call, a game's voice chat): a function that
        returns their program paths, or None. From Windows' own list of recording sessions, the one behind its microphone icon;
        about a millisecond. This process is left out."""
        import ctypes, uuid
        from ctypes import POINTER, WINFUNCTYPE, HRESULT, byref, c_int, c_uint, c_ulong, c_void_p, wintypes
        class GUID(ctypes.Structure): _fields_ = [("b", ctypes.c_ubyte * 16)]
        def guid(t): g = GUID(); ctypes.memmove(byref(g), uuid.UUID(t).bytes_le, 16); return g
        def call(obj, i, types, *args): return WINFUNCTYPE(HRESULT, c_void_p, *types)(ctypes.cast(obj, POINTER(POINTER(c_void_p)))[0][i])(obj, *args)
        def free(obj): obj and WINFUNCTYPE(c_ulong, c_void_p)(ctypes.cast(obj, POINTER(POINTER(c_void_p)))[0][2])(obj)
        k32 = ctypes.WinDLL("kernel32", use_last_error=True); k32.OpenProcess.restype = wintypes.HANDLE
        k32.QueryFullProcessImageNameW.argtypes = [wintypes.HANDLE, wintypes.DWORD, wintypes.LPWSTR, POINTER(wintypes.DWORD)]
        def path(pid):
            h = k32.OpenProcess(0x1000, False, pid)  # read its name only
            if not h: return f"pid {pid}"
            try: b, n = ctypes.create_unicode_buffer(1024), wintypes.DWORD(1024); return b.value if k32.QueryFullProcessImageNameW(h, 0, b, byref(n)) else f"pid {pid}"
            finally: k32.CloseHandle(h)
        ole, me = ctypes.OleDLL("ole32"), os.getpid()
        def users():
            try: ole.CoInitializeEx(None, 0)
            except OSError: pass
            en, col, found = c_void_p(), c_void_p(), []
            try:
                ole.CoCreateInstance(byref(guid("BCDE0395-E52F-467C-8E3D-C4579291692E")), None, 23, byref(guid("A95664D2-9614-4F35-A746-DE8DB63617E6")), byref(en))
                call(en, 3, (c_int, c_uint, POINTER(c_void_p)), 1, 1, byref(col))  # every working microphone
                n = c_uint(); call(col, 3, (POINTER(c_uint),), byref(n))
                for i in range(n.value):
                    dev, man, lst = c_void_p(), c_void_p(), c_void_p()
                    try:
                        call(col, 4, (c_uint, POINTER(c_void_p)), i, byref(dev))
                        call(dev, 3, (c_void_p, c_uint, c_void_p, POINTER(c_void_p)), byref(guid("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F")), 23, None, byref(man))  # its sessions
                        call(man, 5, (POINTER(c_void_p),), byref(lst)); m = c_int(); call(lst, 3, (POINTER(c_int),), byref(m))
                        for j in range(m.value):
                            ses, ses2 = c_void_p(), c_void_p()
                            try:
                                call(lst, 4, (c_int, POINTER(c_void_p)), j, byref(ses)); st = c_int(); call(ses, 3, (POINTER(c_int),), byref(st))
                                if st.value != 1: continue  # only a session that records now
                                call(ses, 0, (c_void_p, POINTER(c_void_p)), byref(guid("BFB7FF88-7239-4FC9-8FA2-07C950BE9C6D")), byref(ses2)); pid = c_ulong(); call(ses2, 14, (POINTER(c_ulong),), byref(pid))
                                if pid.value not in (0, me): found.append(path(pid.value))
                            except OSError: continue
                            finally: free(ses2.value); free(ses.value)
                    except OSError: continue
                    finally: free(lst.value); free(man.value); free(dev.value)
            except OSError: return None
            finally: free(col.value); free(en.value)
            return found
        return users

    def ear_at_login():
        """Hekaton's ear starts at each login: its Run entry."""
        import winreg
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Run") as k: winreg.QueryValueEx(k, "Hekaton ear"); return True
        except OSError: return False
    def trim_memory():
        """Hands the sleeping ear's memory pages back to Windows (they come back when it next reads)."""
        k32, psapi = ctypes.windll.kernel32, ctypes.windll.psapi; k32.GetCurrentProcess.restype = ctypes.c_void_p; psapi.EmptyWorkingSet.argtypes = [ctypes.c_void_p]; psapi.EmptyWorkingSet(k32.GetCurrentProcess())
    def browser():
        """The person's own default browser."""
        import winreg
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice") as k: p = winreg.QueryValueEx(k, "ProgId")[0]
        with winreg.OpenKey(winreg.HKEY_CLASSES_ROOT, p + r"\shell\open\command") as k: c = winreg.QueryValueEx(k, "")[0]
        return [re.match(r'"([^"]+)"|(\S+)', c).group(0).strip('"')]
    def new_window(exe, url): return [*exe, "-new-window" if "firefox" in exe[0].lower() else "--new-window", url]
    def launch(what): os.startfile(what)

else:
    import ctypes
    _own = os.getpid()
    BUNDLES = {"com.apple.safari": "Safari", "com.google.chrome": "Google Chrome", "com.brave.browser": "Brave Browser", "org.mozilla.firefox": "Firefox", "com.microsoft.edgemac": "Microsoft Edge", "company.thebrowser.browser": "Arc", "com.vivaldi.vivaldi": "Vivaldi", "com.operasoftware.opera": "Opera", "org.chromium.chromium": "Chromium"}
    def dpi_aware(): pass  # Qt on a Mac already works in points
    def app_id(): pass
    def agent():
        """No Dock icon and no menu bar of its own: Talk is a bar, not an app you switch to. (A guess that it still takes the keyboard when asked: it is how launchers like Alfred work.)"""
        try: from AppKit import NSApplication; NSApplication.sharedApplication().setActivationPolicy_(1)
        except Exception: pass
    def scale(): return 1.0  # Qt reports points, and Hekaton's numbers are points too
    def cursor(): import Quartz; p = Quartz.CGEventGetLocation(Quartz.CGEventCreate(None)); return round(p.x), round(p.y)
    def stop_key_down(): return False  # the Mac's Hekaton has its hold: nothing to watch
    def mouse_down(): import Quartz; return bool(Quartz.CGEventSourceButtonState(Quartz.kCGEventSourceStateCombinedSessionState, Quartz.kCGMouseButtonLeft))
    def _all():
        import Quartz; return Quartz.CGWindowListCopyWindowInfo(Quartz.kCGWindowListOptionOnScreenOnly | Quartz.kCGWindowListExcludeDesktopElements, Quartz.kCGNullWindowID) or []  # front to back
    def _id(d): return int(d["kCGWindowOwnerPID"]) << 32 | int(d["kCGWindowNumber"])
    def _ok(d): b = d.get("kCGWindowBounds") or {}; return d.get("kCGWindowLayer") == 0 and d.get("kCGWindowAlpha", 1) > .01 and b.get("Width", 0) >= 32 and b.get("Height", 0) >= 32  # Hekaton's own idea of an ordinary window
    def _info(h):
        import Quartz; r = Quartz.CGWindowListCopyWindowInfo(Quartz.kCGWindowListOptionIncludingWindow, int(h) & 0xFFFFFFFF) or (); return r[0] if r else {}
    def windows(): return [_id(d) for d in _all() if _ok(d)]
    def foreground():
        """The window in front that is not Talk's: when the person clicks the bar, the program they were in is still the one meant."""
        return next((_id(d) for d in _all() if _ok(d) and int(d["kCGWindowOwnerPID"]) != _own), 0)
    def own(widget):
        """Talk's own window as the same kind of id (needs the NSWindow to exist)."""
        import objc; v = objc.objc_object(c_void_p=ctypes.c_void_p(int(widget.winId()))); n = v.window(); return _own << 32 | int(n.windowNumber()) if n else 0
    def focused(widget): from AppKit import NSWorkspace; a = NSWorkspace.sharedWorkspace().frontmostApplication(); return bool(a) and a.processIdentifier() == _own
    def front(h, restore=False):
        from AppKit import NSRunningApplication; a = NSRunningApplication.runningApplicationWithProcessIdentifier_(int(h) >> 32)
        if a: a.activateWithOptions_(2)  # NSApplicationActivateIgnoringOtherApps
    def put_away(widget, away): widget.setVisible(not away)  # no taskbar button to keep: hidden and shown
    def overlay(widget, glass=False, film=False):
        """An overlay window: kept out of screen pictures (unless filming), on every Space and over full-screen apps, no shadow. Glass also lets every click through and stays when Talk is not the front program; the touch window sits one level above it.
        Returns None when Qt has made no NSWindow yet (call it again after show())."""
        import objc
        win = objc.objc_object(c_void_p=ctypes.c_void_p(int(widget.winId()))).window()
        if win is None: return None
        film or win.setSharingType_(0)  # NSWindowSharingNone
        if glass: win.setIgnoresMouseEvents_(True); win.setHidesOnDeactivate_(False)  # Qt.Tool makes a panel, which hides when another program is in front
        win.setCollectionBehavior_(1 << 0 | 1 << 4 | 1 << 6 | 1 << 8)  # all Spaces, stationary, out of Cmd+Tab, auxiliary to full-screen
        win.setLevel_(1000 if glass else 1001); win.setHasShadow_(False); return True
    def mark(widget): pass
    def frame(h): b = _info(h).get("kCGWindowBounds"); return (round(b["X"]), round(b["Y"]), round(b["X"] + b["Width"]), round(b["Y"] + b["Height"])) if b else (0, 0, 0, 0)
    outer = frame
    def put(h, x, y, W, H):
        """Place a window so that the part you can see fills the box (a Mac window has no invisible border). Uses Accessibility, which Hekaton has been granted. Returns what you can see."""
        import Quartz
        from ApplicationServices import AXUIElementCreateApplication, AXUIElementCopyAttributeValue, AXUIElementSetAttributeValue, AXValueCreate, AXValueGetValue
        l, t, r, b = frame(h); app = AXUIElementCreateApplication(int(h) >> 32); err, wins = AXUIElementCopyAttributeValue(app, "AXWindows", None); best = None
        for win in wins or ():
            e1, pos = AXUIElementCopyAttributeValue(win, "AXPosition", None); e2, size = AXUIElementCopyAttributeValue(win, "AXSize", None)
            if e1 or e2: continue
            p, s = AXValueGetValue(pos, 1, None)[1], AXValueGetValue(size, 2, None)[1]; d = abs(p.x - l) + abs(p.y - t) + abs(s.width - (r - l)) + abs(s.height - (b - t))
            if best is None or d < best[0]: best = d, win
        if best:
            win = best[1]; AXUIElementSetAttributeValue(win, "AXMinimized", False); sz = lambda: AXUIElementSetAttributeValue(win, "AXSize", AXValueCreate(2, Quartz.CGSizeMake(W, H)))
            sz(); AXUIElementSetAttributeValue(win, "AXPosition", AXValueCreate(1, Quartz.CGPointMake(x, y))); sz(); time.sleep(.05)
        l, t, r, b = frame(h); return [l, t, r - l, b - t]
    def title(h): return str(_info(h).get("kCGWindowName") or "")  # empty without the Screen Recording grant
    def program(h):
        """The app's name as Hekaton reports it (its display name), and its process id."""
        pid = int(h) >> 32
        try: from AppKit import NSRunningApplication; a = NSRunningApplication.runningApplicationWithProcessIdentifier_(pid); return str(a.localizedName() or ""), pid
        except Exception: return str(_info(h).get("kCGWindowOwnerName") or ""), pid
    def same_program(name, what): return name.lower() == what.lower().removesuffix(".app")
    def front_name():
        from AppKit import NSWorkspace; a = NSWorkspace.sharedWorkspace().frontmostApplication(); return str(a.localizedName() or "") if a else ""
    def own_names(): return {Path(sys.executable).name, Path(sys.executable).resolve().name}
    def monitors():
        from AppKit import NSScreen
        ss = [s.frame() for s in NSScreen.screens()]; H = ss[0].size.height if ss else 0  # the first is the main display; Cocoa counts up from its bottom left, Hekaton down from its top left
        return [(round(f.origin.x), round(H - f.origin.y - f.size.height), round(f.origin.x + f.size.width), round(H - f.origin.y)) for f in ss]
    def monitor_of(h):
        l, t, r, b = frame(h); cx, cy = (l + r) / 2, (t + b) / 2; m = monitors(); return next((q for q in m if q[0] <= cx < q[2] and q[1] <= cy < q[3]), m[0] if m else (0, 0, 0, 0))
    def name_at(x, y): return ""  # a Mac has no one call for the name under a point; "" means no name, and the bar then has no wait before a press
    def _lock(path, grab):
        """True when this is the only Talk: `grab` takes the lock on an open file or raises OSError."""
        path.parent.mkdir(parents=True, exist_ok=True); f = open(path, "w")
        try: grab(f)
        except OSError: f.close(); return False
        _keep.append(f); return True
    def first():
        import fcntl; return _lock(HOME / "talk.lock", lambda f: fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB))  # a second start just ends; the first bar keeps its lock until it dies
    MAC_MODS = {0x2: 0x40000, 0x1: 0x80000, 0x4: 0x20000, 0x8: 0x100000}  # ctrl, alt (option), shift, win (command)
    MAC_KEYS = {**dict(zip("asdfhgzxcv", range(10))), "b": 11, "q": 12, "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "o": 31, "u": 32, "i": 34, "p": 35, "l": 37, "j": 38, "k": 40, "n": 45, "m": 46, " ": 49}

    def mac_chord(text):
        """'ctrl+alt+space' as a Mac's (modifier flags, key code, name): Control+Option+Space. Letters and Space only."""
        import wake
        c = wake.chord(text)
        if not c: return None
        last = str(text).replace("-", "+").split("+")[-1].strip().lower(); last = " " if last == "space" else last
        if last not in MAC_KEYS: return None
        flags = sum(v for k, v in MAC_MODS.items() if c[0] & k)
        return flags, MAC_KEYS[last], c[2].replace("Alt", "Opt").replace("Win", "Cmd")

    def hotkey(press, key=None, more=((0x40000 | 0x80000, 4, "Ctrl+Opt+H"),)):
        """Watch for the first key that can be watched and call `press` each time (on its own thread); returns its name. Needs the Accessibility grant, which the terminal or Python Talk runs from usually has already for Hekaton. Without it the key does nothing, silently.
        A global monitor sees keys sent to other programs and a local one keys sent to Talk. Neither takes the key away from anyone, and neither needs Input Monitoring (unlike an event tap). Must run on the main thread."""
        import wake
        choices = [c for c in (mac_chord(key), mac_chord(wake.KEY)) if c] + list(more)
        from AppKit import NSEvent
        for want, code, name in choices:
            def one(e, want=want, code=code):
                if e.keyCode() == code and e.modifierFlags() & 0x1E0000 == want and not getattr(e, "isARepeat", lambda: False)(): threading.Thread(target=press, daemon=True).start()  # control, shift, option, command only
                return e
            g = NSEvent.addGlobalMonitorForEventsMatchingMask_handler_(1 << 10, one)  # key down
            if g: _keep.append((g, NSEvent.addLocalMonitorForEventsMatchingMask_handler_(1 << 10, one))); return name
    def tie(p): _kids.append(p); return True  # ended by reap() when Talk ends: a Mac has no job object, so a Talk that is killed hard leaves its model to end by itself when its input closes
    def kill_tree(pid):
        subprocess.run(["pkill", "-KILL", "-P", str(pid)], capture_output=True)
        try: os.kill(pid, getattr(signal, "SIGKILL", 9))
        except OSError: pass
    def reap():
        for p in _kids:
            if p.poll() is None:
                try: p.kill()
                except OSError: pass
    def guard():
        """Talk's models end with Talk: at exit and when it is asked to end."""
        atexit.register(reap)
        for s in (signal.SIGTERM, signal.SIGHUP): signal.signal(s, lambda *_: (reap(), os._exit(0)))
    def trim_memory(): pass  # a Mac gives back idle pages by itself (compressed memory); there is no call to ask for it
    def speaker_meter(): return None  # no meter without another library: on a Mac only a voice clearly louder than the room holds the hands
    def mic_users(): return None  # not known on a Mac without another library: there only the follow-up time asks for the name
    def ear_at_login(): return (Path.home() / "Library/LaunchAgents/com.basecut.hekaton-ear.plist").exists()  # Hekaton's ear starts at each login: its LaunchAgent
    def browser():
        """The person's own default browser: its app name."""
        import plistlib
        try:
            with open(Path.home() / "Library/Preferences/com.apple.LaunchServices/com.apple.launchservices.secure.plist", "rb") as f: hs = plistlib.load(f).get("LSHandlers", [])
            bid = next((h.get("LSHandlerRoleAll") or h.get("LSHandlerRoleViewer") or "" for h in hs if h.get("LSHandlerURLScheme") == "https"), "")
        except Exception: bid = ""
        return [BUNDLES.get(bid.lower(), "Safari")]
    def new_window(exe, url):
        """The command that opens `url` in a new window of the browser. An app name goes through AppleScript (`open` cannot ask for a new window of a running app); a path or a list with options is run as it is."""
        name = exe[0]
        if name.startswith("/") or len(exe) > 1: return [*exe, "-new-window" if "firefox" in name.lower() else "--new-window", url]
        q = lambda s: s.replace("\\", "\\\\").replace('"', '\\"')
        if name == "Firefox": return ["/Applications/Firefox.app/Contents/MacOS/firefox", "-new-window", url]  # it has no AppleScript; its own binary hands the address to the running one
        if name == "Safari": return ["osascript", "-e", f'tell application "Safari" to make new document with properties {{URL:"{q(url)}"}}', "-e", 'tell application "Safari" to activate']
        return ["osascript", "-e", f'tell application "{q(name)}"', "-e", "make new window", "-e", f'set URL of active tab of front window to "{q(url)}"', "-e", "activate", "-e", "end tell"]
    def launch(what):
        r = subprocess.run(["open"] + ([what] if what.startswith(("/", "~")) else ["-a", what]), capture_output=True)
        if r.returncode: raise OSError(what)
