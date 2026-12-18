"""What is on the screen right now, and how it moves: the bar, the hands, the marks. Knows nothing of windows, so the same scene can be drawn live or into a film."""
import math
from look import GOLD, PALE, SOFT, QColor, QFont, QFontMetricsF, QImage, QPainter, QPen, QRectF, Qt, ease, font, glass, pointer, sheet, spring, words

W5, W6 = QFont.Weight.Medium, QFont.Weight.DemiBold


GAP = 2.5  # between two words; each word's picture already carries a little air


def meet(a, b):
    """The middle of one lies in the other: the same thing on the screen."""
    inside = lambda p, q: q[0] - 6 <= p[0] + p[2] / 2 <= q[0] + q[2] + 6 and q[1] - 6 <= p[1] + p[3] / 2 <= q[1] + q[3] + 6
    return inside(a, b) and inside(b, a)


class Soft:
    """A number that glides to where it should be, the same at any frame rate."""
    def __init__(self, v, speed=11): self.v = self.to = v; self.speed = speed
    def step(self, dt): self.v += (self.to - self.v) * (1 - math.exp(-dt * self.speed)); return self.v


class Hand:
    def __init__(self, name, rect, home, t): self.name, self.rect, self.born, self.acting, self.done, self.said, self.gone, self.n = name, rect, t, False, None, "", None, 0; self.x, self.y = Soft(home[0], 7), Soft(home[1], 7); self.live = Soft(0, 6); x, y, w, h = rect; self.aim(x + w * .5, y + h * .5)
    def move(self, r):
        (a, b, c, d), self.rect = self.rect, r; self.aim(r[0] + (self.x.to - a) / c * r[2], r[1] + (self.y.to - b) / d * r[3])
    def aim(self, x, y): self.x.to, self.y.to = x, y


def inside(a, b, gap=0): return a[0] < b[0] + b[2] + gap and b[0] < a[0] + a[2] + gap and a[1] < b[1] + b[3] + gap and b[1] < a[1] + a[3] + gap


class Scene:
    def __init__(self, area, scale, home=None):
        self.area, self.s, self.t = area, scale, 0.0; x, y, w, h = area; self.home = home or (x + w / 2, y + h - 58 * scale); self.over = False; self.state, self.loud, self.heat, self.hurt = "ready", Soft(0, 16), Soft(0, 4), Soft(0, 6)
        self.words, self.sub, self.at, self.typing, self.question, self.shown = [], "", -99.0, False, None, True; s = scale; self.w, self.h, self.size, self.away = Soft(64 * s, 13), Soft(64 * s, 13), Soft(.62, 9), Soft(0, 12); self.hands, self.marks, self.wave, self.taps = {}, [], -99.0, []

    # ---- what happens
    def handle(self, kind, v, t):
        if kind == "loud": self.loud.v = max(self.loud.v, min(1, v * 9))
        elif kind == "state": self.state = v
        elif kind == "caption": self.caption(v[0], v[1], t, *v[2:])
        elif kind == "shown": self.shown = v; self.marks = self.marks if v else []
        elif kind == "typing": self.typing = v; self.at = t
        elif kind == "question": self.question = v and {**v, "born": t, "end": t + v["left"] if v.get("left") else None}; self.at = t; self.caption(v["text"] if v else "", "", t); self.point(v and v.get("spot"), t)
        elif kind == "mark":  # marks add up while one question is answered; the same thing marked twice stays one mark
            old = [m for m in self.marks if not m["gone"]]; fresh = 0
            for i, m in enumerate(v):
                was = next((o for o in old if meet(o["rect"], m["rect"])), None)
                if was: was["more"] = t
                else: self.marks.append({**m, "born": t + fresh * .55, "gone": None, "n": 0}); fresh += 1
            on = [m for m in self.marks if not m["gone"]]; [m.update(n=i + 1) or m.pop("spot", None) for i, m in enumerate(on)] if len(on) > 1 else None; self.place()
        elif kind == "clear": [m.update(gone=t) for m in self.marks if t - m["born"] >= v and not m["gone"]]
        elif kind == "hands": [h.__setattr__("gone", t) for n, h in self.hands.items() if n not in {x["name"] for x in v}]; self.hands.update({x["name"]: Hand(x["name"], x["rect"], self.home, t + i * .09) for i, x in enumerate(v) if x["name"] not in self.hands or self.hands[x["name"]].gone}); [self.hands[x["name"]].move(x["rect"]) for x in v]
        elif kind == "hand" and v["name"] in self.hands:
            h = self.hands[v["name"]]; h.acting = v.get("acting", h.acting)
            if "at" in v: h.aim(*v["at"])
            if "said" in v:
                h.said, h.done = v["said"], t if v["said"] else None
        elif kind == "tap": self.taps = [x for x in self.taps if t - x[2] < 1] + [(*v, t)]
        elif kind == "wave": self.wave = t; [(setattr(h, "done", None), setattr(h, "said", "")) for h in self.hands.values()]

    def point(self, rect, t):
        """A box around the button a question is about, for as long as the question is there."""
        [m.update(gone=t) for m in self.marks if m.get("asks") and not m["gone"]]
        if rect: x, y, r, b = rect; self.marks.append({"kind": "box", "rect": [x, y, r - x, b - y], "note": "", "born": t, "gone": None, "n": 0, "asks": True})

    def caption(self, text, sub, t, fresh=False):
        new = text.split(); old = self.words; self.sub_born = self.sub_born if (sub or "") == self.sub else t; self.words = [(w, old[i][1] if i < len(old) and old[i][0] == w else t + max(0, i - len(old)) * .028) for i, w in enumerate(new)]; self.sub, self.at, self.fresh = sub or "", t, fresh

    def place(self):
        """Put every note where it covers neither a mark nor another note."""
        s, taken = self.s, [m["rect"] for m in self.marks if not m["gone"]]; ax, ay, aw, ah = self.area; bar = (self.home[0] - 330 * s, self.home[1] - 60 * s, 660 * s, 130 * s)
        for m in self.marks:
            if "spot" in m: taken.append(m["spot"]); continue
            x, y, w, h = m["rect"]; tw = words(m["note"], 17 * s)[0][0] if m["note"] else 0; pw, ph = tw + (30 + (30 if m["n"] else 0)) * s, 38 * s; g = 30 * s
            if not m["note"]: pw = 38 * s if m["n"] else 0
            if not pw: continue
            c = [(x + w / 2 - 18 * s, y + h + g * .9), (x + w + g * .8, y + h + g * .55), (x + w + g, y + h / 2 - ph / 2), (x + w / 2 - pw / 2, y + h + g), (x - g - pw, y + h / 2 - ph / 2), (x + w / 2 - pw / 2, y - g - ph), (x + w + g * .8, y - g * .55 - ph), (x - g * .8 - pw, y + h + g * .55)]
            def cost(p): r = (*p, pw, ph); return sum(inside(r, q, 10 * s) for q in taken) * 3 + inside(r, bar) * 2 + 9 * (p[0] < ax + 8 or p[1] < ay + 8 or p[0] + pw > ax + aw - 8 or p[1] + ph > ay + ah - 8)
            m["spot"] = (*min(c, key=cost), pw, ph); taken.append(m["spot"])

    # ---- how it moves
    lines, px, fresh, sub_born = (), 23, False, -99.0
    def open(self): return bool(self.question or self.typing or self.state == "working" and self.words or self.words and self.t - self.at < max(4.5, 1.5 + .3 * len(self.words)))
    moving = property(lambda s: bool(s.hands or s.marks or any(s.t - x[2] < .6 for x in s.taps)))

    def step(self, t):
        dt = min(.05, max(0, t - self.t)); self.t = t; s = self.s; up = self.open(); self.loud.to = 0; self.loud.step(dt); self.heat.to = 1 if self.state == "working" else .12 if self.state == "listening" else 0; self.heat.step(dt); self.hurt.to = 1 if self.state in ("stopped", "muted") else 0; self.hurt.step(dt); self.away.to = 0 if self.shown else 1; self.away.step(dt)
        full = 64 * s
        if up:
            self.lines = self.fit(); text = max([sum(x[1] for x in l) + GAP * s * (len(l) - 1) for l in self.lines] or [0]); sub = words(self.sub, 15 * s, SOFT, W5, True)[0][0] if self.sub else 0; full = max(230 * s, max(text, sub) + (118 + 34 * (self.over and self.state == "working")) * s)
            if self.typing: full = 660 * s
            if self.question: full = max(full, 420 * s)
        two = up and len(self.lines) > 1; self.w.to, self.h.to = full, ((150 if two else 126) if up and (self.typing or self.question) else 100 if two else 72 if up else 64) * s; self.w.step(dt); self.h.step(dt); self.size.to = 1 if up else .62; self.size.step(dt)
        self.marks = [m for m in self.marks if not (m["gone"] and t - m["gone"] > .5)]
        for m in self.marks:
            if not m["gone"] and t - max(m["born"], m.get("more", 0)) > 11: m["gone"] = t
        for h in self.hands.values(): h.x.step(dt); h.y.step(dt); h.live.to = 1 if h.acting and not h.gone else 0; h.live.step(dt)
        self.hands = {n: h for n, h in self.hands.items() if not (h.gone and t - h.gone > .7)}

    def fit(self):
        """The words as one or two lines, each word with its width. While someone talks the newest words stay in view, an answer is shown from its start."""
        s = self.s
        for size, wide in ((23, 560), (20, 660), (18, 760)):  # longer words get a little smaller and the bar a little wider
            px, most, got, used = size * s, (410 if self.typing else wide) * s, [[]], 0; self.px = px
            for w, born in self.words:
                n = words(w, px)[0][0]
                if got[-1] and used + n > most: got.append([]); used = 0
                got[-1].append((w, n, born)); used += n + GAP * s
            if len(got) < 3 or self.typing: break
        return [l for l in (got[-2:] if self.state == "listening" and self.fresh else got[:2]) if l]

    def rect(self):
        """The bar as it will be once it has stopped moving: x, y, w, h. The first line sits at the bottom when it is tall."""
        return self.home[0] - self.w.to / 2, self.home[1] + 36 * self.s - self.h.to, self.w.to, self.h.to

    # ---- how it looks
    def draw_wide(self, P):
        """The hands and the marks: everything that can be anywhere on the screen."""
        t, s = self.t, self.s; hx, hy = self.ember()
        live = [m for m in self.marks if t > m["born"] - .6]
        if live:
            k = min(1, max(ease((t - m["born"] + .25) / .5) * (1 - ease((t - m["gone"]) / .4) if m["gone"] else 1) for m in live)); holes = [(m["rect"][0] + m["rect"][2] / 2, m["rect"][1] + m["rect"][3] / 2, m["rect"][2] * .75 + 34 * s, m["rect"][3] * .8 + 34 * s) for m in live if t > m["born"] - .25][:6]; holes += [(0, 0, 0, 0)] * (6 - len(holes)); x, y, w, h = self.area; big = (P.at[0], P.at[1], *P.screen); P.draw("dim", big, .40 * k, size=P.screen, **{f"h{i}": (q[0] - P.at[0], q[1] - P.at[1], q[2], q[3]) for i, q in enumerate(holes)})
        for i, h in enumerate(self.hands.values()):  # only the window being worked in has a gold edge; all of them flash once when you change your mind
            x, y, w, b = h.rect; flash = max(0, 1 - abs(t - self.wave - .5 - i * .04) * 2.6); P.draw("edge", (x - 10, y - 10, w + 20, b + 20), min(1, h.live.v + flash), size=(w + 20, b + 20), inset=11, radius=9, t=t + i * .4, live=max(h.live.v, flash), flash=flash)
        for i, h in enumerate(self.hands.values()):  # a thread of light shows where a hand comes from, and carries new words out to it. Then it is gone
            age, run = t - h.born, (t - self.wave) / .7; k = (1 - ease((t - h.gone) / .4)) if h.gone else 1; k *= max(ease(age / .2) * (1 - ease((age - .75) / .5)) if age > 0 else 0, ease(run * 3) * (1 - ease((run - 1.1) / .6)) if run > 0 else 0)
            if k < .01: continue
            px, py = h.x.v, h.y.v; a, b, c = (hx, hy), (px + 7 * s, py + 9 * s), ((hx + px) / 2 + (px - hx) * .12, (hy + py) / 2 + 60 * s); pad = 26; x0, y0, x1, y1 = min(a[0], b[0], c[0]) - pad, min(a[1], b[1], c[1]) - pad, max(a[0], b[0], c[0]) + pad, max(a[1], b[1], c[1]) + pad; pulse = run if 0 <= run < 1.2 else age / .7 if age < .84 else -1
            P.draw("thread", (x0, y0, x1 - x0, y1 - y0), k, size=(x1 - x0, y1 - y0), a=(a[0] - x0, a[1] - y0), c=(c[0] - x0, c[1] - y0), b=(b[0] - x0, b[1] - y0), t=t, live=.8, wave=pulse, seed=i * 1.7)
        for x, y, born in self.taps:
            q = (t - born) / .55
            if 0 <= q < 1: P.draw("tap", (x - 46 * s, y - 46 * s, 92 * s, 92 * s), 1, q=q)
        for i, h in enumerate(self.hands.values()):
            if t >= h.born: self.hand(P, h, t, s)
        for m in live: self.mark(P, m, t, s)

    def hand(self, P, h, t, s):
        """A pointer while it works, its answer when it is done."""
        k = min(1, (t - h.born) * 5) * (1 - ease((t - h.gone) / .5) if h.gone else 1); d = ease((t - h.done) / .4) if h.done else 0; tap = max([0] + [1 - abs(t - b - .05) * 9 for x, y, b in self.taps if h.acting and 0 <= t - b < .2]); P.picture("pointer", lambda: pointer(s), h.x.v - 6 * s, h.y.v - 5 * s, k * (1 - d), 1 - .13 * tap)
        if not h.said: return
        q = spring((t - h.done) * 1.15); x, y, w, b = h.rect; said = self.cut(h.said, 18 * s, w - 90 * s); (tw, th), mk = words(said, 18 * s); pw, ph = round(tw / 2) * 2 + 52 * s, 42 * s; X, Y = x + 14 * s, y + b - ph - 14 * s + (1 - q) * 14 * s; k *= min(1, max(0, q))
        P.picture(f"plate{pw}", lambda: glass(pw, ph, ph / 2, s, 26), X - 26, Y - 26, k); P.picture("tick", lambda: check(s), X + 13 * s, Y + ph / 2 - 9 * s, k); P.picture("a" + said, mk, X + 36 * s, Y + (ph - th) / 2, k)

    def cut(self, text, px, room):
        m = QFontMetricsF(font(px)); return m.elidedText(text.split("\n")[0], Qt.TextElideMode.ElideRight, max(60, room))

    def mark(self, P, m, t, s):
        age = t - m["born"]; k = 1 - ease((t - m["gone"]) / .4) if m["gone"] else 1
        if age < 0: return
        x, y, w, h = m["rect"]; cx, cy = x + w / 2, y + h / 2; p = ease(age / .60); kind = m["kind"]; wide = 3.1 * s; g = 34 * s; seed = 2.3 + m["n"] * 1.3
        if kind in ("ring", "box"): bw, bh = w / 2 + (11 if kind == "ring" else 7) * s, h / 2 + (10 if kind == "ring" else 7) * s; P.draw("ink", (cx - bw - g, cy - bh - g, 2 * (bw + g), 2 * (bh + g)), k, size=(2 * (bw + g), 2 * (bh + g)), box=(bw, bh), p=p, t=t, seed=seed, wide=wide, kind=0 if kind == "ring" else 2, turn=0, bend=0)
        else:
            (ax, ay), (bx, by) = m["line"]; L = max(24 * s, math.hypot(bx - ax, by - ay)); r = L / 2 + g + L * .2; mx, my = (ax + bx) / 2, (ay + by) / 2; P.draw("ink", (mx - r, my - r, 2 * r, 2 * r), k, size=(2 * r, 2 * r), box=(L / 2, 10), p=p, t=t, seed=seed, wide=wide * 1.1, kind=3 if kind == "arrow" else 1, turn=math.atan2(by - ay, bx - ax), bend=.13 if kind == "arrow" else 0)
        if "spot" in m and age > .42:
            x, y, w, h = m["spot"]; q = spring((age - .42) * 1.25); k *= min(1, q); y += (1 - q) * 9 * s; w = round(w); P.picture(f"note{w}", lambda: glass(w, h, h / 2, s, 28), x - 28, y - 28, k); off = 15 * s
            if m["n"]: P.picture(f"no{m['n']}", lambda: badge(m["n"], s), x + 6 * s, y + 6 * s, k); off = 39 * s
            if m["note"]: (tw, th), mk = words(m["note"], 17 * s); P.picture("m" + m["note"], mk, x + off, y + (h - th) / 2, k)

    def ember(self): return self.home[0] - self.w.v / 2 + min(36 * self.s, self.w.v / 2), self.home[1] + self.away.v * 150 * self.s

    def draw_bar(self, P):
        t, s = self.t, self.s; up = self.open(); w, h = self.w.v, self.h.v; cx, cy = self.home; cy += self.away.v * 150 * s; k = 1 - self.away.v; show = min(1, max(0, (w - 78 * s) / (60 * s))); bottom = cy + 36 * s
        if k < .02: return
        if show > 0: W, H = round(w / 4) * 4, round(h / 4) * 4; P.picture(f"bar{W}x{H}", lambda: glass(W, H, 36 * s, s, 44), cx - W / 2 - 44, bottom - H - 44, k * show)
        ex, ey = self.ember(); e = 142 * s * self.size.v; q = self.question; left = cx - w / 2 + 82 * s
        if up and show > .5:
            lines = getattr(self, "lines", []); two = len(lines) > 1; sub = self.sub and not q and not two; fade = k * min(1, (show - .5) * 2); base = bottom - h + (50 if two else 36) * s if h > 118 * s else bottom - h / 2; y0 = base - (10 * s if sub else 0)
            for j, l in enumerate(lines):
                x, y = left, y0 + ((j - .5) * 28 * s if two else 0)
                for word, n, born in l: a = ease((t - born) / .24); (tw, th), mk = words(word, self.px); P.picture(f"b{self.px:.0f}{word}", mk, x - 2, y - th / 2 + (1 - a) * 7 * s, a * fade); x += n + GAP * s
            if sub: a = ease((t - self.sub_born) / .22); (tw, th), mk = words(self.sub, 15 * s, SOFT, W5, True); P.picture("s" + self.sub, mk, left - 2, base + 18 * s - th / 2 + (1 - a) * 4 * s, a * fade)  # each new step under the sentence rises in softly
            if not self.words and self.typing: (tw, th), mk = words("What should I do?", 23 * s); P.picture("ask", mk, left - 2, base - th / 2, fade)
        if q and q["end"]: f = min(1, max(0, (q["end"] - t) / max(.1, q["end"] - q["born"]))); r = 45 * s; P.picture(f"left{round(f * 60)}", lambda: clock(f, r, s), ex - r - 4, ey - r - 4, k)
        P.draw("ember", (ex - e / 2, ey - e / 2, e, e), k, t=t, level=self.loud.v, heat=self.heat.v, hurt=self.hurt.v * (.85 if self.state == "stopped" else .55))


def check(s):
    def paint(p): q = QPen(GOLD, 2.4 * s); q.setCapStyle(Qt.PenCapStyle.RoundCap); q.setJoinStyle(Qt.PenJoinStyle.RoundJoin); p.setPen(q); p.drawPolyline([QPointF_(4, 9.5, s), QPointF_(7.6, 13, s), QPointF_(14, 5.5, s)])
    return sheet(18 * s, 18 * s, paint)


def QPointF_(x, y, s): from PySide6.QtCore import QPointF; return QPointF(x * s, y * s)


def badge(n, s):
    def paint(p): p.setPen(Qt.PenStyle.NoPen); p.setBrush(GOLD); p.drawEllipse(QRectF(0, 0, 26 * s, 26 * s)); p.setPen(QColor("#1b130a")); p.setFont(font(16 * s, QFont.Weight.Bold)); p.drawText(QRectF(0, -1 * s, 26 * s, 26 * s), Qt.AlignmentFlag.AlignCenter, str(n))
    return sheet(26 * s, 26 * s, paint)


def clock(f, r, s):
    def paint(p): q = QPen(GOLD, 3 * s); q.setCapStyle(Qt.PenCapStyle.RoundCap); p.setPen(q); p.drawArc(QRectF(4, 4, 2 * r, 2 * r), 90 * 16, round(f * 360 * 16))
    return sheet(2 * r + 8, 2 * r + 8, paint)
