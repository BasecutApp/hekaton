"""Draws a recorded session's overlay over a recording of the screen, with the same code the app uses. python replay.py <screen film> <events.jsonl> <out.mp4> [--size 1920x1080] [--from s] [--to s]"""
import argparse, json, subprocess, sys
from pathlib import Path


def canvas(w, h):
    from PySide6.QtGui import QGuiApplication, QOffscreenSurface, QOpenGLContext, QSurfaceFormat
    from PySide6.QtOpenGL import QOpenGLFramebufferObject, QOpenGLFramebufferObjectFormat
    import look
    app = QGuiApplication.instance() or QGuiApplication([]); fm = QSurfaceFormat(); fm.setVersion(3, 3); fm.setProfile(QSurfaceFormat.OpenGLContextProfile.CoreProfile); c = QOpenGLContext(); c.setFormat(fm); c.create(); s = QOffscreenSurface(); s.setFormat(fm); s.create(); c.makeCurrent(s)
    ff = QOpenGLFramebufferObjectFormat(); ff.setInternalTextureFormat(0x8058); return (app, c, s), look.Painter(), QOpenGLFramebufferObject(w, h, ff)


def render(frames, scene, events, out, size, fps=60, shrink=None, start=0.0, stop=1e9):
    """frames: gives a QImage for each moment, or the same one. events: [time, kind, value], sorted."""
    from PySide6.QtGui import QImage
    W, H = size; keep, P, fb = canvas(W, H); o = shrink or size; i = n = 0
    ff = subprocess.Popen(["ffmpeg", "-y", "-v", "error", "-f", "rawvideo", "-pix_fmt", "bgra", "-s", f"{W}x{H}", "-r", str(fps), "-i", "-", "-vf", f"scale={o[0]}:{o[1]}:flags=lanczos", "-c:v", "libx264", "-crf", "15", "-preset", "fast", "-pix_fmt", "yuv420p", "-movflags", "+faststart", str(out)], stdin=subprocess.PIPE)
    for im in frames:
        t = n / fps; n += 1
        while i < len(events) and events[i][0] <= t: scene.handle(events[i][1], events[i][2], t); i += 1
        scene.step(t)
        if t >= stop: break
        if t < start: continue
        fb.bind(); P.start(W, H); P.pics.pop("back", (None,))[0] and None; P.picture("back", lambda: im, 0, 0); scene.draw_wide(P); scene.draw_bar(P); r = fb.toImage().convertToFormat(QImage.Format.Format_RGB32); ff.stdin.write(bytes(r.constBits())[:W * H * 4])
    ff.stdin.close(); ff.wait()


def film(path, size, fps):
    from PySide6.QtGui import QImage
    W, H = size; p = subprocess.Popen(["ffmpeg", "-v", "error", "-i", str(path), "-vf", f"fps={fps},scale={W}:{H}:flags=lanczos", "-f", "rawvideo", "-pix_fmt", "bgra", "-"], stdout=subprocess.PIPE, bufsize=W * H * 8)
    while True:
        b = p.stdout.read(W * H * 4)
        if len(b) < W * H * 4: return
        yield QImage(b, W, H, W * 4, QImage.Format.Format_RGB32).copy()


if __name__ == "__main__":
    from scene import Scene
    a = argparse.ArgumentParser(); a.add_argument("film"); a.add_argument("events"); a.add_argument("out"); a.add_argument("--size"); a.add_argument("--offset", type=float, default=0, help="seconds from the start of the film to the start of the record"); a.add_argument("--from", dest="a", type=float, default=0); a.add_argument("--to", dest="b", type=float, default=1e9); a = a.parse_args()
    e = [json.loads(x) for x in Path(a.events).read_text(encoding="utf-8").splitlines()]; head = e[0][2]; w, h = head["screen"]; render(film(a.film, (w, h), 60), Scene(head["area"], head["scale"], head["home"]), [[t + a.offset, k, v] for t, k, v in e[1:]], a.out, (w, h), shrink=a.size and tuple(map(int, a.size.split("x"))), start=a.a, stop=a.b)
