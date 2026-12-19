"""Talk tells the truth about a stopped Hekaton: python test_stopped.py

The owner, 2026-12-19: Hekaton had stayed paused since a stop in an older Talk. A new Talk took the first words as a fresh
stop, "go on" said "Hekaton may act again", and he walked away with Hekaton still paused. Here a stand-in for Hekaton's
daemon (a small local web server, no real Hekaton, nothing on screen) is paused, let go and paused again from outside.

1. Talk opens while Hekaton is paused: it says so at once, by what and how long ago, and is stopped itself.
2. "go on" lets Hekaton go: it is not paused after, and the model is told to go on.
3. "go on" while something pauses it again at once: the bar says it is still stopped, by what, and how to let it go;
   the model is told nothing.
4. Paused from outside while Talk works (the stop key): within 2 s Talk is stopped too, the model's reply is cut, the bar
   names the stop key.
5. Let go from outside (the stop and resume key): Talk may act again too.
6. Talk's own short pause for a correction is not taken for a stop from outside.
7. An older Hekaton that does not say who: "Hekaton is stopped".
8. Words that are not "go on" while stopped: the bar says why it is stopped, not only "Say go on"."""
import json, tempfile, threading, time, types
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import talk

A = dict(apps=None, brain=None, ear=None, local_url=None, instructions=None, fresh=True, hands=None, hold_for=.6, wav="x", scene=None, mic=None, mode="live", pause=1.6, work=tempfile.mkdtemp())
TOKEN = "test-token"


class Hekaton:
    """The daemon's pause, its health and the routes Talk posts to."""
    def __init__(s):
        s.paused, s.by, s.at, s.names, s.sticky, s.calls = False, None, None, True, False, []
        me = s
        class H(BaseHTTPRequestHandler):
            def log_message(self, *a): pass
            def reply(self, code, body):
                b = json.dumps(body).encode(); self.send_response(code); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
            def do_GET(self):
                if self.headers.get("X-Hekaton-Token") != TOKEN: return self.reply(401, {"error": "unauthorized"})
                h = {"paused": me.paused, "hotkey": "ctrl+alt+shift+f12", "version": "test"}
                if me.names: h.update(paused_by=me.by if me.paused else None, paused_at=me.at if me.paused else None)
                self.reply(200, h)
            def do_POST(self):
                if self.headers.get("X-Hekaton-Token") != TOKEN: return self.reply(401, {"error": "unauthorized"})
                body = json.loads(self.rfile.read(int(self.headers.get("Content-Length") or 0)) or b"{}"); route = self.path.strip("/"); me.calls.append(route)
                if route == "pause": me.pause(body.get("by") or "hekaton pause from a program")
                elif route == "resume" and not me.sticky: me.paused = False
                self.reply(200, {"ok": True, "result": route})
        s.server = ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=s.server.serve_forever, daemon=True).start()
        s.door = (s.server.server_address[1], TOKEN)

    def pause(s, by, ago=0):
        if not s.paused: s.paused, s.by, s.at = True, by, int(time.time() - ago)


class Brain:
    live, busy, gone = True, False, False
    def __init__(s): s.out, s.cut, s.ready = [], 0, threading.Event(); s.ready.set()
    def tell(s, t): s.out.append(t)
    def glance(s): pass
    def interrupt(s): s.cut += 1
    def close(s): pass


def new(hk, watch=False):
    app = talk.App(types.SimpleNamespace(**A), lambda *x: None); app.brain = Brain(); app.door = hk.door
    app.notes = []; real = app.show; app.show = lambda k, v=None: (app.notes.append(v) if k == "note" else None, real(k, v))[1]
    app.hekaton = lambda *w: None; app.send_hold = lambda ms: None
    if not watch: app.pause_seen = time.time() + 1e9  # this test looks itself, when it wants
    return app


def last(app): return app.notes[-1] if app.notes else ""


# 1. Talk opens while Hekaton is paused
hk = Hekaton(); hk.pause("Talk, on your stop", ago=35 * 60); app = new(hk)
assert app.opened_stopped() and app.stopped, "opened while paused: stopped here too"
assert last(app) == 'Hekaton is stopped by Talk, on your stop, 35 min ago. Say "go on" to let it act.', last(app)
print(f"1. opened while paused passes: {last(app)}")

# 8. other words while stopped
app.said("Hackathon.")
assert last(app).startswith("Hekaton is stopped by Talk, on your stop") and not app.brain.out, (last(app), app.brain.out)
print("8. other words while stopped pass: the bar says why")

# 2. "go on" lets it go
app.said("Go on.")
assert not hk.paused and not app.stopped and any("go on" in m for m in app.brain.out), (hk.paused, app.stopped, app.brain.out)
print("2. 'go on' passes: Hekaton is not paused after, the model goes on")

# 3. "go on" while something pauses it again at once
hk = Hekaton(); hk.pause("the stop key Shift+Esc", ago=90); hk.sticky = True; app = new(hk); app.opened_stopped(); app.brain.out.clear()
app.said("Go on.")
assert hk.paused and app.stopped and not app.brain.out, (hk.paused, app.stopped, app.brain.out)
assert last(app) == 'Hekaton is still stopped by the stop key Shift+Esc, 1 min ago. Press Ctrl+Alt+Shift+F12 or say "go on" again.', last(app)
print(f"3. 'go on' that does not take passes: {last(app)}")

# 4. paused from outside while Talk works, found by Talk's own heartbeat
hk = Hekaton(); app = new(hk, watch=True); app.brain.busy = True; time.sleep(0.3)
hk.pause("the stop key Shift+Esc"); t = time.time()
while not (app.stopped and "the stop key" in last(app)) and time.time() - t < 4: time.sleep(0.05)  # the flag comes first, the bar a moment after
took = time.time() - t
assert app.stopped and app.brain.cut == 1 and "the stop key Shift+Esc" in last(app), (app.stopped, app.brain.cut, app.notes)
print(f"4. paused from outside passes: Talk stopped {took:.1f} s later, the model cut once, the bar says: {last(app)}")

# 5. let go from outside
hk.paused = False; t = time.time()
while (app.stopped or last(app) != "Hekaton may act again.") and time.time() - t < 4: time.sleep(0.05)
assert not app.stopped and last(app) == "Hekaton may act again.", (app.stopped, app.notes)
print(f"5. let go from outside passes: Talk may act again {time.time() - t:.1f} s later")
app.over = True

# 6. Talk's own short pause for a correction
hk = Hekaton(); app = new(hk); app.brain.busy = True; app.turning = time.time() + 3; hk.pause("Talk, for a correction")
app.watch_pause()
assert not app.stopped and app.brain.cut == 0, (app.stopped, app.brain.cut)
print("6. Talk's own short pause passes: not a stop")

# 7. an older Hekaton that does not say who
hk = Hekaton(); hk.names = False; hk.pause("x"); app = new(hk); app.opened_stopped()
assert last(app) == 'Hekaton is stopped. Say "go on" to let it act.', last(app)
print("7. an older Hekaton passes: 'Hekaton is stopped'")

# 9. a hand-back while it works: the job stops, the next request lets it act again
HAND_BACK = "taking back the mouse or keyboard while it acted"
hk = Hekaton(); app = new(hk); app.brain.busy = True; hk.pause(HAND_BACK); app.watch_pause()
assert app.stopped and app.brain.cut == 1 and last(app) == "Hekaton gave you the mouse back. Your next request lets it act again.", (app.stopped, app.brain.cut, app.notes)
app.brain.busy = False; app.said("Open Spotify.")
assert not hk.paused and not app.stopped and app.brain.out == ["[finished] The whole request was: Open Spotify."], (hk.paused, app.stopped, app.brain.out)
hk = Hekaton(); app = new(hk); app.stop("Talk, when you took the mouse"); app.typed("open spotify")  # Talk's own hand-back (an older Hekaton), typed
assert not app.stopped and app.brain.out[-1].endswith("The whole request was: open spotify"), app.brain.out
print("9. a hand-back passes: the job stopped, the next request let it act again with no 'go on'")

# 10. the stop key, a spoken stop and an unknown cause still need "go on"
for by in ("the stop key Shift+Esc", "the stop key Control+Option+Shift+F12 or taking back the mouse", 'a spoken "stop"', None):
    hk = Hekaton(); app = new(hk); hk.pause(by or "x"); hk.names = by is not None; app.watch_pause(); app.said("Open Spotify.")
    assert hk.paused and app.stopped and not app.brain.out, (by, hk.paused, app.stopped, app.brain.out)
print("10. the stop key, a spoken stop and an unknown cause pass: a request alone does not lift them")
print("a stopped Hekaton: all pass")
