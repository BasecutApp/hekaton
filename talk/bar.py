"""The bar you talk to, and the marks Hekaton can draw on your screen. Windows 10 2004 or later."""
import ctypes, math, os, queue, random, time, tkinter as tk
from ctypes import wintypes as w
from tkinter import simpledialog
from PIL import Image, ImageDraw, ImageFont, ImageTk

INK, PANEL, FIELD, LINE, TEXT, SOFT = "#14161b", "#14161b", "#20232b", "#343946", "#f4f1e8", "#9097a6"
GOLD, RED, GREY = (231, 180, 76), (226, 96, 80), (112, 118, 132)
U, G, K, D = ctypes.windll.user32, ctypes.windll.gdi32, ctypes.windll.kernel32, ctypes.windll.dwmapi
for f, a, r in ((U.GetDC, [w.HWND], w.HDC), (U.ReleaseDC, [w.HWND, w.HDC], ctypes.c_int), (G.CreateCompatibleDC, [w.HDC], w.HDC), (G.SelectObject, [w.HDC, w.HGDIOBJ], w.HGDIOBJ),
                (G.DeleteObject, [w.HGDIOBJ], w.BOOL), (G.DeleteDC, [w.HDC], w.BOOL), (U.DestroyWindow, [w.HWND], w.BOOL), (U.SetWindowDisplayAffinity, [w.HWND, w.DWORD], w.BOOL),
                (U.ShowWindow, [w.HWND, ctypes.c_int], w.BOOL), (U.GetParent, [w.HWND], w.HWND), (U.SetWindowPos, [w.HWND, w.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, w.UINT], w.BOOL)): f.argtypes, f.restype = a, r
U.CreateWindowExW.restype = w.HWND
U.CreateWindowExW.argtypes = [w.DWORD, w.LPCWSTR, w.LPCWSTR, w.DWORD, *[ctypes.c_int] * 4, w.HWND, w.HMENU, w.HINSTANCE, w.LPVOID]
G.CreateDIBSection.restype = w.HBITMAP
G.CreateDIBSection.argtypes = [w.HDC, ctypes.c_void_p, w.UINT, ctypes.POINTER(ctypes.c_void_p), w.HANDLE, w.DWORD]
U.UpdateLayeredWindow.argtypes = [w.HWND, w.HDC, ctypes.c_void_p, ctypes.c_void_p, w.HDC, ctypes.c_void_p, w.DWORD, ctypes.c_void_p, w.DWORD]


def font(px, bold=False):
    return ImageFont.truetype(os.path.join(os.environ["WINDIR"], "Fonts", "seguisb.ttf" if bold else "segoeui.ttf"), round(px))


class Mark:
    """A ring, box, arrow or underline drawn over everything. Clicks go through it, and Hekaton's own pictures leave it out."""
    def __init__(self, kind, a, b, note, scale, film):
        self.s, self.kind, self.note, self.born, self.hwnd = scale, kind, note, time.time(), None
        x0, y0, x1, y1 = min(a[0], b[0]), min(a[1], b[1]), max(a[0], b[0]), max(a[1], b[1])
        if kind == "ring" and (x1 - x0 < 8 or y1 - y0 < 8): x0, y0, x1, y1 = a[0] - 44 * scale, a[1] - 30 * scale, a[0] + 44 * scale, a[1] + 30 * scale
        self.f = font(17 * scale, True); tw = self.f.getlength(note) if note else 0; pad = 26 * scale; self.nh = 34 * scale if note else 0
        left, right = min(x0, (x0 + x1) / 2 - tw / 2) - pad, max(x1, (x0 + x1) / 2 + tw / 2) + pad
        sw, sh = U.GetSystemMetrics(0), U.GetSystemMetrics(1); self.above = y1 + pad + self.nh > sh - 130 * scale
        top, bottom = y0 - pad - (self.nh if self.above else 0), y1 + pad + (0 if self.above else self.nh)
        self.x, self.y, self.w, self.h = int(left), int(top), int(right - left), int(bottom - top)
        self.box = (x0 - left, y0 - top, x1 - left, y1 - top); self.line = (a[0] - left, a[1] - top, b[0] - left, b[1] - top); self.tw = tw
        random.seed(7); self.jit = [random.uniform(-1, 1) for _ in range(8)]
        self.hwnd = U.CreateWindowExW(0x80000 | 0x20 | 0x8 | 0x80 | 0x8000000, "Static", "Hekaton mark", 0x80000000, self.x, self.y, self.w, self.h, None, None, None, None)
        if not film: U.SetWindowDisplayAffinity(self.hwnd, 0x11)
        self.paint(0.05); U.ShowWindow(self.hwnd, 4)

    def points(self, t):
        x0, y0, x1, y1 = self.box; n = 72
        if self.kind == "ring":
            cx, cy, rx, ry = (x0 + x1) / 2, (y0 + y1) / 2, (x1 - x0) / 2 + 8 * self.s, (y1 - y0) / 2 + 8 * self.s
            for i in range(int(n * 1.06 * t) + 1):
                q = i / n; ang = -2.2 + q * 2 * math.pi; wob = 1 + 0.018 * math.sin(3 * ang + self.jit[0]) + 0.05 * max(0, q - 0.9)
                yield cx + rx * wob * math.cos(ang), cy + ry * wob * math.sin(ang)
        elif self.kind == "box":
            e = 7 * self.s; c = [(x0 - e, y0 - e), (x1 + e, y0 - e + self.jit[1] * 2), (x1 + e, y1 + e), (x0 - e, y1 + e + self.jit[2] * 2), (x0 - e, y0 - e)]
            for i in range(int(4 * 18 * t) + 1):
                k, q = min(3, i // 18), (i - min(3, i // 18) * 18) / 18; yield c[k][0] + (c[k + 1][0] - c[k][0]) * q, c[k][1] + (c[k + 1][1] - c[k][1]) * q
        else:
            ax, ay, bx, by = self.line; bend = 0 if self.kind == "underline" else 0.12; nx, ny = -(by - ay) * bend, (bx - ax) * bend
            for i in range(int(n * t) + 1):
                q = i / n; o = 4 * q * (1 - q); yield ax + (bx - ax) * q + nx * o, ay + (by - ay) * q + ny * o

    def paint(self, t, alpha=255):
        z = 2; im = Image.new("RGBA", (self.w * z, self.h * z)); d = ImageDraw.Draw(im); p = [(x * z, y * z) for x, y in self.points(t)]; th = round(5 * self.s * z)
        for width, col in ((th + 5 * z, (20, 22, 27, 150)), (th, GOLD + (255,))):
            if len(p) > 1: d.line(p, fill=col, width=width, joint="curve")
            for x, y in (p[0], p[-1]): d.ellipse((x - width / 2, y - width / 2, x + width / 2, y + width / 2), fill=col)
        if self.kind == "arrow" and t >= 1 and len(p) > 12:
            (x, y), (u, v) = p[-1], p[-10]; a = math.atan2(y - v, x - u); r = 22 * self.s * z
            for o in (2.55, -2.55): d.line([(x, y), (x + r * math.cos(a + o), y + r * math.sin(a + o))], fill=GOLD + (255,), width=th)
        im = im.resize((self.w, self.h), Image.LANCZOS)
        if self.note and t > 0.6:
            d = ImageDraw.Draw(im); cx = (self.box[0] + self.box[2]) / 2; y = 2 if self.above else self.h - self.nh - 2; q = 12 * self.s
            d.rounded_rectangle((cx - self.tw / 2 - q, y, cx + self.tw / 2 + q, y + self.nh - 2), radius=9 * self.s, fill=(20, 22, 27, 240)); d.text((cx, y + self.nh / 2 - 1), self.note, font=self.f, fill=(244, 241, 232, 255), anchor="mm")
        push(self.hwnd, im, self.x, self.y, alpha)

    def tick(self):
        """False when it is gone."""
        age = time.time() - self.born
        if age < 0.45: self.paint(min(1, age / 0.38))
        elif age < 0.6: self.paint(1)
        elif age > 8.6: self.close(); return False
        elif age > 8: self.paint(1, int(255 * (8.6 - age) / 0.6))
        return True

    def close(self):
        if self.hwnd: U.DestroyWindow(self.hwnd); self.hwnd = None


def push(hwnd, im, x, y, alpha=255):
    r, g, b, a = im.split(); from PIL import ImageChops as C
    raw = Image.merge("RGBA", (C.multiply(b, a), C.multiply(g, a), C.multiply(r, a), a)).tobytes(); W, H = im.size
    head = (ctypes.c_byte * 40).from_buffer_copy(b"".join(v.to_bytes(n, "little", signed=True) for v, n in ((40, 4), (W, 4), (-H, 4), (1, 2), (32, 2), (0, 4), (0, 4), (0, 4), (0, 4), (0, 4), (0, 4))))
    bits = ctypes.c_void_p(); sdc = U.GetDC(None); mdc = G.CreateCompatibleDC(sdc); bmp = G.CreateDIBSection(sdc, head, 0, ctypes.byref(bits), None, 0); ctypes.memmove(bits, raw, len(raw)); old = G.SelectObject(mdc, bmp)
    U.UpdateLayeredWindow(hwnd, sdc, ctypes.byref(w.POINT(x, y)), ctypes.byref(w.SIZE(W, H)), mdc, ctypes.byref(w.POINT(0, 0)), 0, (ctypes.c_byte * 4)(0, 0, alpha - 256 if alpha > 127 else alpha, 1), 2)
    G.SelectObject(mdc, old); G.DeleteObject(bmp); G.DeleteDC(mdc); U.ReleaseDC(None, sdc)


class Bar:
    """Everything here runs on the main thread. Other threads only put events in `self.events`."""
    def __init__(self, app, film=False, at=None):
        ctypes.windll.shcore.SetProcessDpiAwareness(2)
        self.app, self.film, self.events, self.marks = app, film, queue.Queue(), []
        r = self.root = tk.Tk(); r.withdraw(); r.overrideredirect(True); r.title("Hekaton"); r.configure(bg=PANEL)
        s = self.s = at[2] if at else U.GetDpiForSystem() / 96; r.tk.call("tk", "scaling", s * 96 / 72); px = lambda n: round(n * s)
        self.W, self.state, self.loud, self.caption_at, self.drag, self.question = px(640), "ready", 0.0, 0.0, None, None
        self.orb = tk.Label(r, bg=PANEL, bd=0); self.orb.place(x=px(16), y=px(14)); self.O = px(44)
        self.cap = tk.Label(r, bg=PANEL, fg=TEXT, font=("Segoe UI Variable Text Semibold", 12), anchor="w", justify="left", wraplength=px(400)); self.cap.place(x=px(74), y=px(12), width=px(404), height=px(26))
        self.sub = tk.Label(r, bg=PANEL, fg=SOFT, font=("Segoe UI Variable Text", 9), anchor="w"); self.sub.place(x=px(74), y=px(38), width=px(404), height=px(20))
        self.btn = {}
        for i, (name, glyph, do) in enumerate((("mic", "", app.toggle_mic), ("stop", "", app.stop), ("gear", "", self.menu), ("hide", "", app.toggle))):
            b = tk.Label(r, text=glyph, bg=PANEL, fg=TEXT, font=("Segoe Fluent Icons", 12), cursor="hand2"); b.place(x=px(484 + i * 36), y=px(18), width=px(34), height=px(34)); b.bind("<Button-1>", lambda e, f=do: f())
            b.bind("<Enter>", lambda e, b=b: b.config(bg=FIELD)); b.bind("<Leave>", lambda e, b=b: b.config(bg=PANEL)); self.btn[name] = b
        self.field = tk.Frame(r, bg=FIELD, highlightthickness=1, highlightbackground=LINE, highlightcolor="#e7b44c"); self.field.place(x=px(16), y=px(68), width=self.W - px(32), height=px(38))
        self.entry = tk.Entry(self.field, bg=FIELD, fg=TEXT, insertbackground=TEXT, bd=0, font=("Segoe UI Variable Text", 11)); self.entry.pack(fill="both", expand=True, padx=px(12)); self.hint = "Talk, or type here and press Enter"
        self.entry.bind("<FocusIn>", lambda e: self.blank(False)); self.entry.bind("<FocusOut>", lambda e: self.blank(True)); self.entry.bind("<Return>", self.typed); self.entry.bind("<Escape>", lambda e: r.focus_set()); self.blank(True)
        for x in (self.entry, self.field): x.bind("<Button-1>", lambda e: (r.focus_force(), self.entry.focus_force()))
        self.ask = tk.Frame(r, bg=PANEL); self.yes = self.button("Yes", "#e7b44c", "#14161b", True); self.no = self.button("No", FIELD, TEXT, False)
        for x in (self.orb, self.cap, self.sub): x.bind("<Button-1>", lambda e: setattr(self, "drag", (e.x_root - r.winfo_x(), e.y_root - r.winfo_y()))); x.bind("<B1-Motion>", lambda e: r.geometry(f"+{e.x_root - self.drag[0]}+{e.y_root - self.drag[1]}"))
        area = w.RECT(); U.SystemParametersInfoW(48, 0, ctypes.byref(area), 0); self.H = px(120)
        r.geometry(f"{self.W}x{self.H}+{(area.left + area.right - self.W) // 2}+{area.bottom - self.H - px(18)}"); at and r.geometry(f"+{int(at[0])}+{int(at[1])}"); r.update_idletasks()
        self.hwnd = U.GetParent(r.winfo_id()) or r.winfo_id()
        for k, v in ((33, 2), (34, 0x00463934), (20, 1)): D.DwmSetWindowAttribute(self.hwnd, k, ctypes.byref(ctypes.c_int(v)), 4)
        if not film: U.SetWindowDisplayAffinity(self.hwnd, 0x11)
        self.frames = [self.orb_image(m, i / 24) for m in ("ready",) for i in range(1)]; self.show(True); r.after(30, self.tick)

    def button(self, text, bg, fg, answer):
        b = tk.Label(self.ask, text=text, bg=bg, fg=fg, font=("Segoe UI Variable Text Semibold", 11), cursor="hand2", padx=round(22 * self.s), pady=round(7 * self.s)); b.pack(side="left", padx=(0, round(10 * self.s))); b.bind("<Button-1>", lambda e: self.app.answer(answer)); return b

    def blank(self, on):
        if on and not self.entry.get(): self.entry.insert(0, self.hint); self.entry.config(fg=SOFT); self.empty = True
        elif not on and getattr(self, "empty", False): self.entry.delete(0, "end"); self.entry.config(fg=TEXT); self.empty = False

    def typed(self, e=None):
        text = "" if self.empty else self.entry.get().strip(); self.entry.delete(0, "end")
        if text: self.app.typed(text)

    def show(self, on):
        self.shown = on
        if on: self.root.deiconify(); self.root.attributes("-topmost", True); U.SetWindowPos(self.hwnd, w.HWND(-1), 0, 0, 0, 0, 0x53)
        else: self.root.withdraw(); self.clear()

    def clear(self, keep=0):
        """Take the marks away, except those younger than `keep` seconds."""
        now = time.time(); old = [m for m in self.marks if now - m.born >= keep]
        for m in old: m.close()
        self.marks = [m for m in self.marks if m not in old]

    def menu(self):
        a, m = self.app, tk.Menu(self.root, tearoff=0, font=("Segoe UI", 10)); c = a.cfg; v = [tk.StringVar(value=c["brain"]), tk.StringVar(value=c["apps"]), tk.BooleanVar(value=c["countdown"])]; self.keep = v
        sp = tk.Menu(m, tearoff=0)
        for label, key in (("Fastest (Haiku)", "haiku"), ("Balanced (Sonnet)", "sonnet"), ("Smartest (Opus)", "opus"), ("A model on this PC", "local")): sp.add_radiobutton(label=label, value=key, variable=v[0], command=lambda k=key: a.change("brain", k))
        sp.add_separator(); sp.add_command(label="Address of the local model...", command=lambda: self.edit("local_url", "Address of an OpenAI-style model server")); m.add_cascade(label="Model and speed", menu=sp)
        ap = tk.Menu(m, tearoff=0)
        for label, key in (("Web browsers only", "brave.exe,chrome.exe,msedge.exe,firefox.exe"), ("Any app", "")): ap.add_radiobutton(label=label, value=key, variable=v[1], command=lambda k=key: a.change("apps", k))
        ap.add_separator(); ap.add_command(label="Choose...", command=lambda: self.edit("apps", "Programs it may touch, for example: msedge.exe, spotify.exe")); m.add_cascade(label="What it may touch", menu=ap)
        m.add_checkbutton(label="Wait 3 seconds before Send, Buy or Delete", variable=v[2], command=lambda: a.change("countdown", v[2].get()))
        m.add_command(label="My standing instructions...", command=lambda: self.edit("instructions", "What should it always know or do?")); m.add_command(label="Forget what it remembered", command=a.forget)
        m.add_separator(); m.add_command(label="Start over", command=a.restart); m.add_command(label="Quit", command=a.quit)
        b = self.btn["gear"]; m.tk_popup(b.winfo_rootx(), b.winfo_rooty() - round(150 * self.s))

    def edit(self, key, text):
        v = simpledialog.askstring("Hekaton", text, initialvalue=self.app.cfg[key], parent=self.root)
        if v is not None: self.app.change(key, v.strip())

    def orb_image(self, state, t):
        z, n = 4, self.O; N = n * z; im = Image.new("RGBA", (N, N)); d = ImageDraw.Draw(im); c = N / 2
        col = {"stopped": RED, "muted": GREY, "ready": GREY}.get(state, GOLD); lv = min(1, self.loud * 9); ring = c * (0.62 + 0.34 * (lv if state == "listening" else 0.10 + 0.06 * math.sin(t * 2.4)))
        d.ellipse((c - ring, c - ring, c + ring, c + ring), fill=tuple(int(p * 0.36 + q * 0.64) for p, q in zip(col, (20, 22, 27))) + (255,))
        k = c * 0.5; d.ellipse((c - k, c - k, c + k, c + k), fill=col + (255,)); h = k * 0.5; d.ellipse((c - h * 1.1, c - h * 1.3, c + h * 0.3, c + h * 0.1), fill=tuple(min(255, v + 34) for v in col) + (255,))
        if state == "working": a = t * 300 % 360; q = c * 0.86; d.arc((c - q, c - q, c + q, c + q), a, a + 110, fill=GOLD + (255,), width=round(z * 3 * self.s))
        return im.resize((n, n), Image.LANCZOS)

    def say(self, text, sub=None):
        text = text.replace("\n", " "); f = self.cap; big = len(text) > 52
        f.config(text=text if len(text) < 110 else "..." + text[-106:], font=("Segoe UI Variable Text Semibold", 10 if big else 12)); f.place_configure(height=round((38 if big else 26) * self.s), y=round((6 if big else 12) * self.s)); self.sub.place_configure(y=round((44 if big else 38) * self.s))
        if sub is not None: self.sub.config(text=sub)

    def put(self, kind, value): self.events.put((kind, value))

    def tick(self):
        try:
            while True:
                e = self.events.get_nowait(); self.handle(*e)
                if e[0] == "quit": return
        except queue.Empty: pass
        t = time.time(); self.loud *= 0.82
        if self.shown: self.pic = ImageTk.PhotoImage(self.orb_image(self.state, t)); self.orb.config(image=self.pic)
        if self.question and self.question.get("until"):
            left = self.question["until"] - t; self.sub.config(text=f"in {max(0, math.ceil(left))}. Say stop, or press No." if left > 0 else "")
        self.marks = [m for m in self.marks if m.tick()]; self.root.after(33, self.tick)

    def handle(self, kind, v):
        if kind == "loud": self.loud = max(self.loud, v)
        elif kind == "state": self.state = v; self.btn["mic"].config(text="" if v == "muted" else "", fg="#e26050" if v == "muted" else TEXT)
        elif kind == "caption": self.say(*v)
        elif kind == "shown": self.show(v)
        elif kind == "mark": self.marks.append(Mark(*v, self.s, self.film))
        elif kind == "clear": self.clear(v)
        elif kind == "question":
            self.question = v
            if v: self.show(True); self.say(v["text"], "Say yes or no, or press a button." if not v.get("until") else ""); self.yes.config(text=v.get("yes", "Yes")); self.field.place_forget(); self.ask.place(x=round(74 * self.s), y=round(68 * self.s))
            else: self.ask.place_forget(); self.field.place(x=round(16 * self.s), y=round(68 * self.s), width=self.W - round(32 * self.s), height=round(38 * self.s)); self.sub.config(text="")
        elif kind == "quit": self.clear(); self.root.destroy()


def hotkey(press, choices=((0x2 | 0x4, 0x20, "Ctrl+Shift+Space"), (0x2 | 0x1, 0x48, "Ctrl+Alt+H"), (0x8 | 0x4, 0x48, "Win+Shift+H"))):
    """Register the first free key and call `press` each time. Runs in its own thread; returns through `named`."""
    import threading; named = queue.Queue()
    def run():
        for mod, key, name in choices:
            if U.RegisterHotKey(None, 1, mod | 0x4000, key): named.put(name); break
        else: named.put(None); return
        m = w.MSG()
        while U.GetMessageW(ctypes.byref(m), None, 0, 0) > 0:
            if m.message == 0x312: press()
    threading.Thread(target=run, daemon=True).start(); return named.get()
