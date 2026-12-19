"""Everything Hekaton Talk draws on the screen, on the graphics card: the ember, its glass, the hands and their threads, the window edges and the gold ink."""
import math, struct
from pathlib import Path
import plat
from PySide6.QtCore import QPointF, QRectF, Qt
from PySide6.QtGui import QColor, QFont, QFontDatabase, QFontMetricsF, QGuiApplication, QImage, QLinearGradient, QOffscreenSurface, QOpenGLContext, QPainter, QPainterPath, QPen, QSurfaceFormat
from PySide6.QtOpenGL import QOpenGLBuffer, QOpenGLFramebufferObject, QOpenGLFramebufferObjectFormat, QOpenGLShader, QOpenGLShaderProgram, QOpenGLTexture, QOpenGLVertexArrayObject

HERE = Path(__file__).with_name("look"); GOLD, PALE, SOFT = QColor("#f0b95a"), QColor("#fff4df"), QColor(255, 244, 223, 150)
VERT = "#version 330 core\nlayout(location=0) in vec2 p; out vec2 uv; uniform vec4 rect; uniform vec2 screen; void main(){ uv = p; vec2 q = (rect.xy + p * rect.zw) / screen * 2. - 1.; gl_Position = vec4(q.x, -q.y, 0., 1.); }"
PIC = "in vec2 uv; out vec4 fragColor; uniform float op; uniform sampler2D pic; void main(){ fragColor = texture(pic, uv) * op; }"
DIM = "in vec2 uv; out vec4 fragColor; uniform float op; uniform vec2 size; uniform vec4 h0; uniform vec4 h1; uniform vec4 h2; uniform vec4 h3; uniform vec4 h4; uniform vec4 h5; float k(vec4 h) { return h.z <= 0. ? 1. : smoothstep(.80, 1.7, length((uv * size - h.xy) / h.zw)); } void main(){ fragColor = vec4(0., 0., 0., k(h0) * k(h1) * k(h2) * k(h3) * k(h4) * k(h5) * op); }"
ease = lambda x: 1 - (1 - min(1, max(0, x))) ** 3
def spring(x): x = max(0, x); return 1 - math.exp(-7.5 * x) * math.cos(9 * x) if x < 1.4 else 1.0
def font(px, weight=QFont.Weight.DemiBold, small=False): f = QFont("Segoe UI Variable Text" if small else "Segoe UI Variable Display") if plat.IS_WIN else QFontDatabase.systemFont(QFontDatabase.SystemFont.GeneralFont); f.setPixelSize(round(px)); f.setWeight(weight); f.setHintingPreference(QFont.HintingPreference.PreferNoHinting); f.setStyleStrategy(QFont.StyleStrategy.NoSubpixelAntialias); return f


class Painter:
    """Draws one effect or picture in a rectangle given in screen pixels. Needs a current OpenGL context."""
    def __init__(self):
        self.f = QOpenGLContext.currentContext().functions(); self.prog, self.pics = {}, {}
        for n, src in (("pic", PIC), ("dim", DIM), *((n, (HERE / f"{n}.frag").read_text(encoding="utf-8")) for n in ("ember", "ink", "thread", "edge", "tap"))):
            g = QOpenGLShaderProgram(); ok = g.addShaderFromSourceCode(QOpenGLShader.ShaderTypeBit.Vertex, VERT) and g.addShaderFromSourceCode(QOpenGLShader.ShaderTypeBit.Fragment, "#version 330 core\n" + src) and g.link()
            if not ok: raise RuntimeError(f"{n}: {g.log()}")
            self.prog[n] = g
        self.vao = QOpenGLVertexArrayObject(); self.vao.create(); self.vao.bind(); self.vbo = QOpenGLBuffer(); self.vbo.create(); self.vbo.bind(); d = struct.pack("8f", 0, 0, 1, 0, 0, 1, 1, 1); self.vbo.allocate(d, len(d))
        self.f.glEnableVertexAttribArray(0); self.prog["pic"].bind(); self.prog["pic"].setAttributeBuffer(0, 0x1406, 0, 2, 0)
    def start(self, w, h, scale=1.0, at=(0, 0)):
        self.screen, self.at = (w, h), at; f = self.f; f.glViewport(0, 0, round(w * scale), round(h * scale)); f.glClearColor(0, 0, 0, 0); f.glClear(0x4000); f.glEnable(0x0BE2); f.glBlendFunc(1, 0x0303); self.vao.bind()
    def draw(self, name, rect, op=1.0, **u):
        if op <= .002 or rect[2] <= 0 or rect[3] <= 0: return
        g = self.prog[name]; g.bind(); g.setUniformValue("rect", float(rect[0] - self.at[0]), float(rect[1] - self.at[1]), float(rect[2]), float(rect[3])); g.setUniformValue("screen", *map(float, self.screen)); g.setUniformValue1f("op", float(op))
        for k, v in u.items():
            if isinstance(v, (tuple, list)): g.setUniformValue(k, *map(float, v))
            else: g.setUniformValue1f(k, float(v))
        self.f.glDrawArrays(5, 0, 4)
    def picture(self, key, make, x, y, op=1.0, z=1.0):
        """A drawing made once with QPainter, then kept on the card."""
        if key not in self.pics:
            if len(self.pics) > 400: [t.destroy() for t, _ in self.pics.values()]; self.pics.clear()
            im = make(); t = QOpenGLTexture(im.convertToFormat(QImage.Format.Format_RGBA8888_Premultiplied), QOpenGLTexture.MipMapGeneration.GenerateMipMaps); t.setMinMagFilters(QOpenGLTexture.Filter.LinearMipMapLinear, QOpenGLTexture.Filter.Linear); t.setWrapMode(QOpenGLTexture.WrapMode.ClampToEdge); self.pics[key] = (t, (im.width() / im.devicePixelRatio(), im.height() / im.devicePixelRatio()))
        t, (w, h) = self.pics[key]; t.bind(0); g = self.prog["pic"]; g.bind(); g.setUniformValue1i("pic", 0); self.draw("pic", (x, y, w * z, h * z), op); t.release(); return w * z, h * z


def sheet(w, h, paint, ss=2):
    im = QImage(round(w * ss), round(h * ss), QImage.Format.Format_ARGB32_Premultiplied); im.setDevicePixelRatio(ss); im.fill(0); p = QPainter(im); p.setRenderHints(QPainter.RenderHint.Antialiasing | QPainter.RenderHint.TextAntialiasing); paint(p); p.end(); return im


def glass(w, h, r, s, pad):
    """Near black glass: a deep body, a bright upper rim, a soft shadow."""
    def paint(p):
        for i in range(18): k = i / 18; p.setPen(QPen(QColor(0, 0, 0, round(15 * (1 - k) ** 2)), 2 * s * (1 + i * .9))); p.setBrush(Qt.BrushStyle.NoBrush); p.drawRoundedRect(QRectF(pad, pad + 5 * s, w, h), r, r)
        b = QLinearGradient(0, pad, 0, pad + h); b.setColorAt(0, QColor(38, 33, 28, 238)); b.setColorAt(.45, QColor(20, 17, 15, 240)); b.setColorAt(1, QColor(12, 10, 9, 244)); p.setPen(Qt.PenStyle.NoPen); p.setBrush(b); p.drawRoundedRect(QRectF(pad, pad, w, h), r, r)
        e = QLinearGradient(0, pad, 0, pad + h); e.setColorAt(0, QColor(255, 222, 166, 120)); e.setColorAt(.35, QColor(255, 210, 140, 34)); e.setColorAt(1, QColor(255, 190, 110, 52)); p.setBrush(Qt.BrushStyle.NoBrush); p.setPen(QPen(e, 1.1 * s)); p.drawRoundedRect(QRectF(pad + .6 * s, pad + .6 * s, w - 1.2 * s, h - 1.2 * s), r, r)
    return sheet(w + 2 * pad, h + 2 * pad, paint)


def words(text, px, color=PALE, weight=QFont.Weight.DemiBold, small=False):
    f = font(px, weight, small); m = QFontMetricsF(f); w, h = m.horizontalAdvance(text) + 4, m.height()
    def paint(p): p.setFont(f); p.setPen(color); p.drawText(QPointF(2, m.ascent()), text)
    return (w, h), lambda: sheet(w, h, paint)


def pointer(s):
    """The gold pointer, with a lit side, a shaded side and a dark outline so it reads on any page."""
    def paint(p):
        p.scale(s, s); p.translate(6, 5); tip = [(0, 0), (0, 25.5), (6.1, 19.9), (10.3, 29.4), (14.6, 27.5), (10.5, 18.3), (18.6, 17.8)]; path = QPainterPath(QPointF(*tip[0])); [path.lineTo(*q) for q in tip[1:]]; path.closeSubpath()
        for i in range(7): p.setPen(QPen(QColor(0, 0, 0, 16), 2 + i * 1.3)); p.drawPath(path.translated(.8, 1.6))
        o = QPen(QColor(38, 22, 6), 2.6); o.setJoinStyle(Qt.PenJoinStyle.RoundJoin); p.setPen(o); p.drawPath(path); g = QLinearGradient(0, 0, 16, 22); [g.setColorAt(k, QColor(c)) for k, c in ((0, "#fff3cf"), (.28, "#f7c766"), (.55, "#e09a34"), (1, "#a9611a"))]; p.setPen(Qt.PenStyle.NoPen); p.setBrush(g); p.drawPath(path)
        lit = QPainterPath(QPointF(0, 0)); [lit.lineTo(*q) for q in ((0, 25.5), (2.4, 23.3), (2.4, 5.4))]; lit.closeSubpath(); p.setBrush(QColor(255, 250, 230, 190)); p.drawPath(lit)
    return sheet(34 * s, 44 * s, paint)
