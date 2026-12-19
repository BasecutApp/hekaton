"""The windows Hekaton Talk puts on the screen: two sheets of glass that only draw and let every click through, and one small real window with a taskbar button, to type and press buttons in. Windows 10 2004 or later."""
import ctypes, json, os, queue, threading, time
from ctypes import wintypes as w
from pathlib import Path
os.environ.setdefault("QT_ENABLE_HIGHDPI_SCALING", "0"); os.environ.setdefault("QT_LOGGING_RULES", "qt.qpa.*=false")
import numpy as np
from PySide6.QtCore import QEvent, QObject, QPoint, Qt, QTimer, Signal
from PySide6.QtGui import QColor, QGuiApplication, QIcon, QImage, QPainter, QSurfaceFormat
from PySide6.QtOpenGL import QOpenGLWindow
from PySide6.QtWidgets import QApplication, QInputDialog, QLineEdit, QMenu, QPushButton, QWidget
from look import Painter
from scene import Scene

U = ctypes.windll.user32
for f, a, r in ((U.SetWindowDisplayAffinity, [w.HWND, w.DWORD], w.BOOL), (U.SetForegroundWindow, [w.HWND], w.BOOL), (U.GetForegroundWindow, [], w.HWND), (U.ShowWindow, [w.HWND, ctypes.c_int], w.BOOL), (U.IsIconic, [w.HWND], w.BOOL), (U.SetPropW, [w.HWND, w.LPCWSTR, w.HANDLE], w.BOOL), (U.GetPropW, [w.HWND, w.LPCWSTR], w.HANDLE), (U.SetWindowPos, [w.HWND, w.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, w.UINT], w.BOOL)): f.argtypes, f.restype = a, r
F = Qt.WindowType; QSS = """QLineEdit { background: rgba(255, 244, 223, 16); border: 1px solid rgba(255, 214, 150, 46); border-radius: %(r)dpx; color: #fff4df; padding: 0 %(p)dpx; font: 500 %(f)dpx 'Segoe UI Variable Text'; selection-background-color: #b9772a; }
QLineEdit:focus { border: 1px solid rgba(240, 185, 90, 190); background: rgba(255, 244, 223, 24); }
QPushButton { background: transparent; border: none; border-radius: %(b)dpx; color: rgba(255, 244, 223, 185); font: %(i)dpx 'Segoe Fluent Icons', 'Segoe MDL2 Assets'; } QPushButton:hover { background: rgba(255, 214, 150, 34); color: #ffd98f; } QPushButton:pressed { background: rgba(255, 214, 150, 60); }
QPushButton#yes, QPushButton#no { font: 600 %(f)dpx 'Segoe UI Variable Text'; border-radius: %(r)dpx; } QPushButton#yes { background: qlineargradient(x1:0, y1:0, x2:0, y2:1, stop:0 #ffdd94, stop:.5 #efb350, stop:1 #cf8a2f); color: #20140a; } QPushButton#yes:hover { background: #ffd27a; color: #20140a; } QPushButton#no { background: rgba(255, 244, 223, 26); color: #fff4df; } QPushButton#no:hover { background: rgba(255, 244, 223, 48); }"""
MENU = "QMenu { background: #16120f; color: #fff4df; border: 1px solid #57452c; border-radius: 10px; padding: 6px; font: 500 14px 'Segoe UI Variable Text'; } QMenu::item { padding: 8px 30px 8px 26px; border-radius: 6px; } QMenu::item:selected { background: #33281a; color: #ffd98f; } QMenu::separator { height: 1px; background: #33291c; margin: 5px 8px; } QMenu::indicator { width: 8px; height: 8px; left: 9px; border-radius: 4px; } QMenu::indicator:checked { background: #f0b95a; }"
DIALOG = "QWidget { background: #16120f; color: #fff4df; font: 500 14px 'Segoe UI Variable Text'; } QLineEdit, QPlainTextEdit { background: #211b15; border: 1px solid #57452c; border-radius: 8px; padding: 7px; } QPushButton { background: #33281a; border: none; border-radius: 8px; padding: 8px 22px; } QPushButton:default { background: #efb350; color: #20140a; }"


MINE = "HekatonTalk"


def first():
    """Only one Talk at a time, or two would listen and act. A second start brings the first one up and is over."""
    K = ctypes.windll.kernel32; K.CreateMutexW(None, False, "Local\\" + MINE)
    if K.GetLastError() != 183: return True
    def each(h, _):
        if U.GetPropW(h, MINE): U.IsIconic(h) and U.ShowWindow(h, 4); U.SetForegroundWindow(h)
        return True
    U.EnumWindows(ctypes.WINFUNCTYPE(ctypes.c_bool, w.HWND, w.LPARAM)(each), 0); return False


class Pane(QOpenGLWindow):
    """A sheet of glass. Nothing can be clicked on it, and Hekaton's own pictures leave it out."""
    def __init__(self, bar, rect, draw, film):
        super().__init__(); f = QSurfaceFormat(); f.setVersion(3, 3); f.setProfile(QSurfaceFormat.OpenGLContextProfile.CoreProfile); f.setAlphaBufferSize(8); f.setSwapInterval(0); self.setFormat(f); self.bar, self.paint, self.P, self.film = bar, draw, None, film
        self.setFlags(F.FramelessWindowHint | F.WindowStaysOnTopHint | F.Tool | F.WindowTransparentForInput | F.WindowDoesNotAcceptFocus | F.NoDropShadowWindowHint); self.setTitle("Hekaton glass"); self.setGeometry(*map(int, rect)); self.hidden = None if film else U.SetWindowDisplayAffinity(int(self.winId()), 0x11)

    def closeEvent(self, e): self.bar.leave(e)
    def initializeGL(self): self.P = Painter()
    def paintGL(self):
        if self.P: self.P.start(self.width(), self.height(), at=(self.x(), self.y())); self.paint(self.P)


class Touch(QWidget):
    """The part of the bar that takes clicks and typing. It draws nothing but its own field and buttons."""
    def __init__(self, bar, film):
        super().__init__(None, F.Window | F.FramelessWindowHint | F.WindowStaysOnTopHint | F.WindowMinimizeButtonHint | F.NoDropShadowWindowHint); self.bar, self.grip, self.back, self.over = bar, None, None, False; s = bar.s; px = lambda n: round(n * s); self.setWindowTitle("Hekaton"); self.setAttribute(Qt.WidgetAttribute.WA_TranslucentBackground); self.setAttribute(Qt.WidgetAttribute.WA_ShowWithoutActivating); self.setCursor(Qt.CursorShape.PointingHandCursor)
        self.setStyleSheet(QSS % {"r": px(19), "p": px(15), "f": px(16), "b": px(16), "i": px(15)}); self.field = QLineEdit(self); self.field.setPlaceholderText("Type here, or just talk"); self.field.setAccessibleName("Tell Hekaton what to do"); self.field.returnPressed.connect(self.enter); self.field.installEventFilter(self); self.b = {}
        for name, glyph, tip, do in (("mic", "\ue720", "Microphone on or off", bar.app.toggle_mic), ("stop", "\ue71a", "Stop (or say stop)", bar.app.stop), ("gear", "\ue713", "Settings", bar.menu), ("hide", "\ue70d", "Hide", bar.app.toggle), ("yes", "Yes", "", lambda: bar.app.answer(True)), ("no", "No", "", lambda: bar.app.answer(False))):
            q = self.b[name] = QPushButton(glyph, self); q.setObjectName(name); q.setToolTip(tip); q.setAccessibleName(tip or glyph); q.setFocusPolicy(Qt.FocusPolicy.NoFocus); q.clicked.connect(lambda _=False, f=do: f())
        self.hidden = None if film else U.SetWindowDisplayAffinity(int(self.winId()), 0x11); U.SetPropW(int(self.winId()), MINE, 1)

    def closeEvent(self, e): self.bar.leave(e)
    def put_away(self, away): U.ShowWindow(int(self.winId()), 7 if away else 4)  # minimised, so its taskbar button stays; neither takes the keyboard
    def changeEvent(self, e):
        """The taskbar button shows and hides the bar, like the key does."""
        if e.type() == QEvent.Type.WindowStateChange and hasattr(self.bar, "touch") and self.isMinimized() == self.bar.shown: self.bar.app.toggle()

    def fit(self):
        """Follow the bar: where it will be when it stops moving."""
        c, s = self.bar.scene, self.bar.s; x, y, W, H = (round(v) for v in c.rect()); px = lambda n: round(n * s); tall, work = bool(c.typing or c.question), c.state == "working"; key = (x, y, W, H, c.typing, bool(c.question), work, self.over, c.question and c.question.get("yes"))
        if key == getattr(self, "key", None) or self.isMinimized(): return
        self.key = key; self.setGeometry(x, y, W, H); low = H - px(57)
        for n in ("mic", "gear", "hide"): self.b[n].setVisible(tall and not c.question)
        self.b["stop"].setVisible((tall or work and self.over) and not c.question); self.field.setVisible(bool(c.typing and not c.question)); self.field.setGeometry(px(82), low, W - px(104), px(40))
        for i, n in enumerate(("hide", "gear", "stop", "mic")): self.b[n].setGeometry(W - px(22) - px(36) * (i + 1), px(18), px(34), px(34))
        if not tall: self.b["stop"].setGeometry(W - px(50), H // 2 - px(17), px(34), px(34))
        for n, i in (("yes", 0), ("no", 1)): self.b[n].setVisible(bool(c.question)); self.b[n].setGeometry(px(82) + i * px(140), low, px(130), px(38))
        if c.question: self.b["yes"].setText(c.question.get("yes", "Yes"))
        self.update()

    def paintEvent(self, e):  # nearly clear, so the bar can be pressed and moved but is drawn by the glass below
        p = QPainter(self); p.setRenderHint(QPainter.RenderHint.Antialiasing); p.setPen(Qt.PenStyle.NoPen); p.setBrush(QColor(0, 0, 0, 2)); r = round(36 * self.bar.s); p.drawRoundedRect(self.rect(), r, r); p.end()
    def enterEvent(self, e): self.over = self.bar.scene.over = True
    def leaveEvent(self, e): self.over = self.bar.scene.over = False
    def mousePressEvent(self, e): self.grip = (e.globalPosition().toPoint(), self.bar.scene.home, False)
    def mouseMoveEvent(self, e):
        if self.grip:
            a, home, moved = self.grip; d = e.globalPosition().toPoint() - a
            if moved or d.manhattanLength() > 6: self.grip = (a, home, True); self.bar.move(home[0] + d.x(), home[1] + d.y())
    def mouseReleaseEvent(self, e):
        g, self.grip = self.grip, None
        if g and not g[2] and not self.bar.scene.question: self.type(not self.bar.scene.typing)
    def type(self, on):
        if on: self.back = U.GetForegroundWindow()
        self.bar.handle("typing", on); self.bar.scene.step(self.bar.now()); self.fit()
        if on: self.show(); self.raise_(); U.SetForegroundWindow(int(self.winId())); self.activateWindow(); self.field.setFocus()
        elif self.back and U.GetForegroundWindow() == int(self.winId()): U.SetForegroundWindow(self.back)  # the program you were in gets the keyboard back
    def enter(self):
        t = self.field.text().strip(); self.field.clear(); self.type(False)
        if t: self.bar.app.typed(t)
    def eventFilter(self, o, e):
        if e.type() == QEvent.Type.KeyPress and e.key() == Qt.Key.Key_Escape: self.type(False); return True
        if e.type() == QEvent.Type.FocusOut and not self.field.text() and e.reason() == Qt.FocusReason.ActiveWindowFocusReason: QTimer.singleShot(150, lambda: self.bar.scene.typing and not self.isActiveWindow() and not self.bar.busy and self.type(False))
        return False


def fit(image, s):
    """The thing at the middle of a small picture: the word, icon or label there, told apart from what is around it. x, y, w, h. 0: nothing is there. None: something too big to hold."""
    g = image.astype(np.int32); H, W = g.shape[:2]; cy, cx = H // 2, W // 2; near = g[max(0, cy - int(13 * s)):cy + int(13 * s), max(0, cx - int(34 * s)):cx + int(34 * s)].reshape(-1, 3); v, n = np.unique(near // 12, axis=0, return_counts=True); back = v[n.argmax()] * 12 + 6; ink = np.abs(g - back).max(2) > 46; ys, xs = np.nonzero(ink)
    if not len(xs): return 0
    i = (((xs - cx) / 1.6) ** 2 + (ys - cy) ** 2).argmin()
    if abs(xs[i] - cx) > 26 * s or abs(ys[i] - cy) > 16 * s: return 0
    gx, gy = max(2, round(4.2 * s)), max(1, round(1.6 * s)); wide = ink.copy()
    for k in range(1, gx + 1): wide[:, k:] |= ink[:, :-k]; wide[:, :-k] |= ink[:, k:]
    tall = wide.copy()
    for k in range(1, gy + 1): tall[k:] |= wide[:-k]; tall[:-k] |= wide[k:]
    got = np.zeros_like(tall); got[ys[i], xs[i]] = True; size = 0
    while (n := int(got.sum())) != size:
        size = n
        for _ in range(8): q = got.copy(); q[1:] |= got[:-1]; q[:-1] |= got[1:]; q[:, 1:] |= got[:, :-1]; q[:, :-1] |= got[:, 1:]; got = q & tall
    ys, xs = np.nonzero(got & ink); x, y, w_, h_ = int(xs.min()), int(ys.min()), int(np.ptp(xs)) + 1, int(np.ptp(ys)) + 1
    return None if w_ > W * .86 or h_ > 60 * s or w_ * h_ < 12 or x == 0 or x + w_ == W else (x, y, w_, h_)


class Waker(QObject):
    """Rings on the main thread when another thread puts something for a bar that sleeps."""
    ring = Signal()


class Bar:
    """Everything here runs on the main thread. Other threads only use `put`."""
    def __init__(self, app, film=False, at=None, record=None):
        self.app, self.events, self.busy, self.ended = app, queue.Queue(), False, False; ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID("Hekaton.Talk"); self.q = QApplication.instance() or QApplication([]); self.q.setWindowIcon(QIcon(str(Path(__file__).with_name("look") / "hekaton.ico"))); self.q.setQuitOnLastWindowClosed(False); self.q.setStyle("Fusion")
        screen = QGuiApplication.primaryScreen(); g, a = screen.geometry(), screen.availableGeometry(); self.s = s = at[2] if at else U.GetDpiForSystem() / 96; self.area = (a.x(), a.y(), a.width(), a.height()); self.start = time.time(); self.scene = Scene(self.area, s, at and tuple(at[:2])); self.grab = screen; self.scene.away.v = 1  # it rises from the edge of the screen
        self.file = open(record, "w", encoding="utf-8", buffering=1) if record else None; self.file and self.note(0, "head", {"screen": [g.width(), g.height()], "area": self.area, "scale": s, "home": self.scene.home, "start": self.start})
        self.wide = Pane(self, (g.x(), g.y(), g.width(), g.height() - 1), self.scene.draw_wide, film); self.low = Pane(self, self.strip(), self.scene.draw_bar, film); self.touch = Touch(self, film); self.low.show(); self.touch.fit(); self.touch.show()
        self.timer = QTimer(); self.timer.setTimerType(Qt.TimerType.PreciseTimer); self.timer.timeout.connect(self.tick); self.timer.start(8); self.last = self.turned = 0; self.down = self.asleep = False
        self.waker = Waker(); self.waker.ring.connect(self.wake, Qt.ConnectionType.QueuedConnection)

    shown = property(lambda s: s.scene.shown)
    def now(self): return time.time() - self.start
    def strip(self): s, (x, y) = self.s, self.scene.home; return x - 500 * s, y - 170 * s, 1000 * s, 280 * s
    def move(self, x, y): self.scene.home = (x, y); self.low.setGeometry(*map(int, self.strip())); self.touch.fit(); self.file and self.note(self.now(), "home", [x, y])
    def run(self): self.q.exec()
    def put(self, kind, value):
        if self.asleep and kind == "loud": return  # a level meter nobody sees: neither kept nor a reason to wake
        self.events.put((kind, value))
        if self.asleep: self.waker.ring.emit()
    def wake(self):
        if self.asleep and not self.ended: self.asleep = False; self.timer.start(8)
    def sleep(self):
        """Hidden and still: no timer at all until something is put, so a hidden bar costs nothing. It used to look 125 times a second."""
        self.asleep = True; self.timer.stop()
        if not self.events.empty(): self.wake()  # put before it was asleep: it would not have rung
    def leave(self, e):
        """Windows or the person closes the bar: everything ends, like Quit in the menu."""
        if self.ended: return
        self.ended = True; e.ignore(); self.app.quit()
    def note(self, t, kind, v): self.file.write(json.dumps([round(t, 4), kind, v]) + "\n")

    def tick(self):
        try:
            while True:
                e = self.events.get_nowait()
                if e[0] == "quit": self.ended = True; self.timer.stop(); self.wide.close(); self.low.close(); self.touch.close(); self.q.quit(); return
                self.handle(*e)
        except queue.Empty: pass
        t = self.now(); c = self.scene; hand = next((h for h in c.hands.values() if h.acting), None)
        if hand and t - self.turned > .03:  # the working hand is where the real pointer is
            p = w.POINT(); U.GetCursorPos(ctypes.byref(p)); x, y, W, H = hand.rect; self.turned = t
            if x < p.x < x + W and y < p.y < y + H and (p.x, p.y) != (hand.x.to, hand.y.to): self.handle("hand", {"name": hand.name, "at": [p.x, p.y]})
        down = bool(U.GetAsyncKeyState(1) & 0x8000)
        if down and not self.down and (hand or c.state == "working" and not c.hands): p = w.POINT(); U.GetCursorPos(ctypes.byref(p)); self.handle("hand", {"name": hand.name, "at": [p.x, p.y]}) if hand else None; self.handle("tap", [p.x, p.y])
        self.down = down; quiet = not c.moving and not c.open() and c.loud.v < .02 and abs(c.w.v - c.w.to) < .5 and c.heat.v < .2
        if t - self.last < (.045 if quiet else .0): return
        self.last = t; c.step(t); self.touch.fit(); self.low.update()
        if c.moving and not self.wide.isVisible(): self.wide.show(); self.low.raise_(); self.touch.raise_()
        if self.wide.isVisible(): self.wide.update() if c.moving else self.wide.hide()
        if not c.shown and c.away.v > .99 and quiet and not hand and c.state != "working" and not self.wide.isVisible(): self.sleep()

    def handle(self, kind, v):
        if kind == "mark":
            v, back = v; v = [self.found(m) for m in v]; back.put([i for i, m in enumerate(v) if not m]); v = [m for m in v if m]
            if not v: return
        if kind == "question" and v: v = {k: x for k, x in v.items() if k != "until"} | ({"left": v["until"] - time.time()} if v.get("until") else {}); self.shown or (self.handle("shown", True))
        t = self.now(); self.file and self.note(t, kind, v); self.scene.handle(kind, v, t)
        if kind == "shown": self.touch.put_away(not v); (self.low.raise_(), self.touch.raise_()) if v else None
        if kind == "state": m = v == "muted"; self.touch.b["mic"].setText("\uf781" if m else "\ue720"); self.touch.b["mic"].setStyleSheet("color: #ff7a5c" if m else "")

    def found(self, m):
        """Turn the model's point into the exact place of the thing there."""
        (ax, ay), (bx, by) = m["a"], m["b"]; s = self.s; kind = m["kind"]; note = m.get("note") or ""
        if kind in ("arrow", "underline") and (ax, ay) != (bx, by): return {"kind": kind, "line": [[ax, ay], [bx, by]], "rect": [min(ax, bx), min(ay, by), abs(ax - bx) + 1, abs(ay - by) + 1], "note": note}
        if abs(ax - bx) > 10 and abs(ay - by) > 8: x, y, W, H = min(ax, bx), min(ay, by), abs(ax - bx), abs(ay - by)
        else:
            W, H = round(360 * s), round(110 * s); x0, y0 = ax - W // 2, ay - H // 2; im = self.grab.grabWindow(0, x0, y0, W, H).toImage().convertToFormat(QImage.Format.Format_RGB32); r = None
            if im.width() == W and im.height() == H:
                r = fit(np.frombuffer(im.constBits(), np.uint8).reshape(H, im.bytesPerLine() // 4, 4)[:, :W, :3], s)
                if r == 0: return None  # nothing at all is there
            x, y, W, H = (x0 + r[0], y0 + r[1], r[2], r[3]) if r else (ax - 26 * s, ay - 12 * s, 52 * s, 24 * s)
        if kind in ("arrow", "underline"): return {"kind": "underline", "line": [[x - 4 * s, y + H + 5 * s], [x + W + 4 * s, y + H + 5 * s]], "rect": [x, y, W, H + 6 * s], "note": note}
        return {"kind": kind, "rect": [x, y, W, H], "note": note}

    def menu(self):
        a, m = self.app, QMenu(); m.setStyleSheet(MENU); c = a.cfg; m.setWindowFlags(m.windowFlags() | F.FramelessWindowHint | F.NoDropShadowWindowHint); m.setAttribute(Qt.WidgetAttribute.WA_TranslucentBackground)
        def choice(menu, label, on, do): x = menu.addAction(label); x.setCheckable(True); x.setChecked(on); x.triggered.connect(lambda _=False: do())
        def sub(label): q = m.addMenu(label); q.setStyleSheet(MENU); q.setWindowFlags(q.windowFlags() | F.FramelessWindowHint | F.NoDropShadowWindowHint); q.setAttribute(Qt.WidgetAttribute.WA_TranslucentBackground); return q
        sp = sub("Model")  # how smart it is
        for label, key in (("Haiku", "haiku"), ("Sonnet", "sonnet"), ("Opus", "opus"), ("A model on this PC", "local")): choice(sp, label, c["brain"] == key, lambda k=key: a.change("brain", k))
        sp.addSeparator(); sp.addAction("Address of the local model...", lambda: self.edit("local_url", "Address of an OpenAI-style model server")); pc = sub("Pace")  # how fast it clicks and acts, apart from the model
        for label, key in (("Careful", "careful"), ("Normal", "normal"), ("Fast", "fast")): choice(pc, label, c.get("pace", "normal") == key, lambda k=key: a.change("pace", k))
        ap = sub("What it may touch")
        for label, key in (("Web browsers only", a.BROWSERS), ("Any app", "")): choice(ap, label, c["apps"] == key, lambda k=key: a.change("apps", k))
        ap.addSeparator(); ap.addAction("Choose...", lambda: self.edit("apps", "Programs it may touch, for example: msedge.exe, spotify.exe")); choice(m, "Wait 3 seconds before Send, Buy or Delete", c["countdown"], lambda: a.change("countdown", not c["countdown"]))
        m.addAction("My standing instructions...", lambda: self.edit("instructions", "What should it always know or do?", True)); m.addAction("Key that shows and hides me...", lambda: self.edit("key", "A key with Ctrl, Alt or Win, for example ctrl+alt+space. Used from the next start.")); m.addAction("Forget what it remembered", a.forget); m.addSeparator(); m.addAction("Start over", a.restart); m.addAction("Quit", a.quit)
        self.busy = True; b = self.touch.b["gear"]; p = b.mapToGlobal(QPoint(0, 0)); m.exec(QPoint(p.x(), p.y() - m.sizeHint().height() - 8)); self.busy = False

    def edit(self, key, text, long=False):
        d = QInputDialog(self.touch); d.setStyleSheet(DIALOG); d.setWindowTitle("Hekaton"); d.setLabelText(text); d.setOption(QInputDialog.InputDialogOption.UsePlainTextEditForTextInput, long); d.setTextValue(self.app.cfg[key]); d.resize(round(460 * self.s), d.sizeHint().height()); self.busy = True
        if d.exec(): self.app.change(key, d.textValue().strip())
        self.busy = False


def hotkey(press, key=None, more=((0x2 | 0x1, 0x48, "Ctrl+Alt+H"), (0x8 | 0x4, 0x48, "Win+Shift+H"))):
    """Register the saved key, or else the first free fallback, and call `press` each time. Runs in its own thread; returns the name of the key."""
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
