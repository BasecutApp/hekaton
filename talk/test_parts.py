"""Checks without a model, a microphone or the real Hekaton. python test_parts.py"""
import argparse, json, os, queue, subprocess, sys, tempfile, threading, time, types
from pathlib import Path
import numpy as np, talk, bridge, legacy
ran = []; real_run = subprocess.run
talk.subprocess = types.SimpleNamespace(run=lambda c, **k: ran.append(c[-1]), PIPE=-1)
A = dict(apps=None, brain=None, ear=None, local_url=None, instructions=None, fresh=True, hands=None, hold_for=.6, wav="x", scene=None, mic=None, mode="live", pause=1.6, work=tempfile.mkdtemp())
class Brain:
    live, busy, gone = True, True, False
    def __init__(s): s.out, s.cut, s.ready = [], 0, threading.Event(); s.ready.set()
    def tell(s, t): s.out.append(t)
    def glance(s): s.out.append("<look>")
    def interrupt(s): s.cut += 1
    def close(s): pass
def new(**k): a = talk.App(types.SimpleNamespace(**{**A, **k}), lambda *x: None); a.brain = Brain(); ran.clear(); return a

def play(lumps, texts, app=None, **k):
    app = app or new(**k)
    def fake(path, q):
        for lump in lumps:  # each lump arrives at once, in the microphone's 0.1 s pieces
            x = np.concatenate([np.full(int(d * talk.RATE), v, np.float32) for d, v in lump]); n = talk.RATE // 10
            for i in range(0, len(x), n): q.put(x[i:i + n])
            time.sleep(0.15)
        time.sleep(0.2); q.put(None)
    talk.playback = fake; it = iter(texts); last = [""]
    def hear(x): last[0] = next(it, last[0]); return last[0]
    talk.listen(app.a, app, app.show, hear); return app.brain.out, app
F = "[finished] The whole request was: "

# listening
out, app = play([[(.5, .1)], [(.45, 0)]], ["Stop."]); assert out == ["<look>"] and ran == ["pause"] and app.stopped and app.brain.cut == 1, (out, ran)
assert play([[(.8, .1)], [(.75, 0)]], ["Save that."])[0] == ["<look>", F + "Save that."], "closing words end it early"
assert not any("finished" in x for x in play([[(.8, .1)], [(.75, 0)]], ["Open the orders"])[0]), "a breath is not the end"
assert play([[(.8, .1)], [(.5, 0)], [(.8, .1), (1.7, 0)]], ["Add a note.", "Add a note. And save that."])[0][-1] == F + "Add a note. And save that."
assert play([[(15.5, .1)], [(.5, 0)], [(1, .1)], [(1.7, 0)]], ["First long part here.", "And the second part."])[0][-1] == F + "First long part here. And the second part."
assert play([[(.8, .1)], [(1.7, 0)]], ["Open the orders tab please"], mode="wait")[0] == ["<look>", F + "Open the orders tab please"]
app = new(); app.muted = True; assert play([[(.8, .1)], [(1.7, 0)]], ["Delete everything"], app)[0] == [], "a muted microphone hears nothing"
# after a stop only "go on" or typing starts it again, and nothing said in between reaches the model
app = new(); app.stop(); assert play([[(.8, .1)], [(1.7, 0)]], ["What on earth was that"], app)[0] == ["<look>"] and app.stopped
app.brain.out.clear(); out, _ = play([[(.8, .1)], [(1.7, 0)]], ["Go on, but use the second one."], app); assert out == ["<look>", F + "I stopped you. Now go on, and: use the second one."] and not app.stopped and ran[-1] == "resume", (out, ran)
app = new(); app.stop(); app.typed("open the reports"); assert app.brain.out[-1] == F + "I stopped you earlier. open the reports" and not app.stopped
app = new(); app.typed("stop"); assert app.stopped and app.brain.out == []

# a correction cuts off what is running, once, and only while it works
app = new(); out, _ = play([[(.8, .1)], [(.5, 0)], [(1, .1), (1.7, 0)]], ["No wait.", "No wait. Use the second one."], app); assert app.brain.cut == 1 and out[-1] == F + "No wait. Use the second one." and not app.stopped, (app.brain.cut, out)
time.sleep(.1); assert ran[:2] == ["pause", "resume"], ran; app.asked({"paused": True}); assert not app.stopped, "its own short pause is not a stop"
# a Stop that lands inside that short pause stays a stop: the correction does not switch Hekaton back on (GPT review, 2026-12-17)
app = new(); calls = []
def during(*w): calls.append(w[0]); app.stop() if calls == ["pause"] else None
app.hekaton = during; assert app.turn(["no", "wait"]); time.sleep(.2); assert calls == ["pause", "pause"] and app.stopped, calls
app = new(); app.brain.busy = False; play([[(.8, .1)], [(1.7, 0)]], ["No wait use that"], app); assert app.brain.cut == 0
app = new(); play([[(.8, .1)], [(1.7, 0)]], ["And use the second one"], app); assert app.brain.cut == 0, "an addition does not stop the work"
# a job is announced when the first step is taken and is over when nobody works any more; a Hekaton that does not know the word is asked once
class Says:
    def __init__(s, code): s.returncode = code
for code, want in ((0, ["start", "end"]), (2, ["start"])):
    a = new(); a.brain.busy = True; talk.subprocess.run = lambda c, **k: ran.append(c[-1]) or Says(code); time.sleep(.5); assert not ran, ran
    a.show("acts", [{"action": "left_click"}]); time.sleep(.5); a.brain.busy = False; time.sleep(.5); assert ran == want, ran; a.over = True
talk.subprocess.run = lambda c, **k: ran.append(c[-1])

# questions: silence means go for the countdown, and no for an approval; a spoken word or a button answers
def asked(app, q): r = []; t = threading.Thread(target=lambda: r.append(app.asked(q))); t.start(); time.sleep(.1); return r, t
app = new(); r, t = asked(app, {"hold": "Send"}); t.join(2); assert r == [{"no": False}], r
for word, want in ((["stop"], True), (["no"], True), (["yes"], False)):
    app = new(); r, t = asked(app, {"hold": "Send"}); assert app.brake(word); t.join(2); assert r == [{"no": want}] and not app.stopped, (word, r, app.stopped)
app = new(); r, t = asked(app, {"ask": "Press Delete?"}); out, _ = play([[(.5, .1)], [(.45, 0)]], ["Yes."], app); t.join(2); assert r == [{"yes": True}] and F not in "".join(out), (r, out)
app = new(); app.cfg["countdown"] = False; assert app.asked({"hold": "Send"}) == {}
app = new(); app.asked({"remember": "the truck is a Tacoma"}); assert "Tacoma" in app.cfg["memory"]; app.asked({"paused": True}); assert app.stopped
# Jon took the mouse back (2026-12-18): Hekaton's pause reaches Talk, and the reply being written is cut too, not only the steps
app = new(); app.asked({"paused": True}); assert app.stopped and app.brain.cut == 1 and "pause" in ran, (app.brain.cut, ran)
# a new request after he used the mouse in between lets Hekaton act again; a stopped Talk still needs "go on"
app = new(); app.brain.busy = False; app.tell("open the map"); assert ran == ["resume"], ran
app = new(); app.stopped = True; app.brain.busy = False; app.tell("open the map"); assert "resume" not in ran, ran
app = new(); app.answer(True); assert ran == ["resume"], ran; app = new(); app.answer(False); assert ran == [], ran
# finding where a pixel of the picture is on the screen never moves the pointer (8 jumps in 75 s, 2026-12-18): one look at where Hekaton sees it is enough
assert "SetCursorPos" not in Path(legacy.__file__).read_text(encoding="utf-8")
main, side = (0, 0, 2560, 1440), (2560, 60, 4480, 1140)
assert legacy.from_screen(main, 1440, 1280, 720) == [720, 405] and legacy.from_screen(main, 1440, 3063, 753) == [1439, 424], "clamped at the edge, as Hekaton does"
assert legacy.fit([side, main], [1440, 1024], (1280, 720), (720, 405)) == [(main, 1440)], "the pointer inside the picture tells the frame and its size"
assert legacy.fit([side, main], [1440, 1024], (3063, 753), (1439, 424))[0] == (main, 1440), "outside it, the clamp still rules the other monitor out"
assert legacy.fit([side, main], [1440, 1024], (3063, 753), (377, 520))[0] == (side, 1440)
assert legacy.to_screen(side, 1440, [720, 405]) == [3520, 600] and legacy.to_screen(main, 1024, [512, 288]) == [1280, 720]
assert [bool(legacy.risky(x)) for x in ({"action": "click_text", "text": "Send"}, {"actions": [{"action": "type", "text": "send it"}, {"action": "click_text", "text": "Delete forever"}]}, {"target": "Buy now"}, {"action": "type", "text": "Send"}, {"action": "click_text", "text": "Sender list"}, {"action": "click_text", "text": "Payments"})] == [True, True, True, False, False, False]
# signing up for a class and leaving one cannot simply be undone either: every button of such a page waits, its plain links and lists do not
for word in ("Enroll", "enrol", "Finish Enrolling", "Finish", "Register", "Drop Classes", "Drop Selected Classes", "Swap", "Swap Classes", "Withdraw", "Confirm", "Yes, drop it", "OK, confirm", "Unenroll", "Complete purchase", "Purchase", "Send now", "Place your order"): assert legacy.risky({"action": "click_text", "text": word}), word
for word in ("Class Search", "Enrollment Dates", "Enrolled Classes", "My Class Schedule", "Dropbox", "Drop-down menu", "Dropdown", "Registrar", "Confirmation number", "Finished", "Yes", "OK", "Withdrawal policy", "Shopping Cart", "Validate"): assert not legacy.risky({"action": "click_text", "text": word}), word
assert legacy.risky({"actions": [{"action": "if", "when": "Cart", "steps": [], "else": [{"action": "loop", "steps": [{"action": "click_text", "text": "Drop Classes"}]}]}]}) == "Drop Classes", "also deep inside a rule"
assert talk.plain([{"action": "screenshot"}, {"action": "click_text", "text": "Orders"}]) == "Clicking Orders"

# the bridge, with a small program in Hekaton's place that asks the person a question when told to click "Wipe"
fake = Path(A["work"]) / "fake.py"; fake.write_text('''import json, sys
say = lambda o: (sys.stdout.write(json.dumps(o) + "\\n"), sys.stdout.flush())
card = False
for line in sys.stdin:
    m = json.loads(line); k = m.get("method")
    if k == "initialize": card = "elicitation" in m["params"]["capabilities"]; say({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {}}})
    elif k == "tools/list": say({"jsonrpc": "2.0", "id": m["id"], "result": {"tools": [{"name": "computer", "inputSchema": {}}]}})
    elif k == "tools/call":
        a = m["params"]["arguments"]; hold = m["id"]
        if a.get("text") == "Wipe": say({"jsonrpc": "2.0", "id": "q", "method": "elicitation/create", "params": {"message": "Click Wipe?", "requestedSchema": {"properties": {}}}}); continue
        say({"jsonrpc": "2.0", "id": m["id"], "result": {"content": [{"type": "text", "text": "did " + json.dumps(a)}]}})
    elif m.get("id") == "q": say({"jsonrpc": "2.0", "id": hold, "result": {"content": [{"type": "text", "text": "card " + str(card) + " " + m["result"]["action"]}]}})
''')
app = new(); env = {**os.environ, "TALK_PORT": str(app.server.server_address[1]), "TALK_KEY": app.key}
p = subprocess.Popen([sys.executable, str(Path(bridge.__file__)), "s1", sys.executable, str(fake)], stdin=-1, stdout=-1, env=env, text=True)
def rpc(i, method, **params): p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params}) + "\n"); p.stdin.flush()
def got(): m = json.loads(p.stdout.readline()); return m["result"].get("content", [{}])[0].get("text") if "content" in m["result"] else m["result"]
rpc(1, "initialize", capabilities={}); got(); rpc(2, "tools/list"); assert [t["name"] for t in got()["tools"]] == ["computer", "show", "hands", "remember"]
rpc(3, "tools/call", name="computer", arguments={"action": "click_text", "text": "Orders"}); assert '"session_id": "s1"' in got()
rpc(4, "tools/call", name="computer", arguments={"action": "click_text", "text": "Send"}); time.sleep(.25); app.answer(False); assert got().startswith("not run: the person said stop")
rpc(5, "tools/call", name="computer", arguments={"action": "click_text", "text": "Send"}); assert got().startswith("did ")
rpc(6, "tools/call", name="computer", arguments={"action": "click_text", "text": "Wipe"}); time.sleep(.25); assert app.question["text"] == "Click Wipe?"; app.answer(True); assert got() == "card True accept"
rpc(7, "tools/call", name="computer", arguments={"action": "click_text", "text": "Wipe"}); time.sleep(.25); app.answer(False); assert got() == "card True decline"
rpc(8, "tools/call", name="remember", arguments={"text": "likes Edge"}); assert got() == "kept" and "likes Edge" in app.cfg["memory"]
p.stdin.close(); p.wait(5)
# a newer Hekaton asks by itself, at the moment of the press, and says which button and where: the bar shows exactly that, and marks come from where its picture is, with the pointer left alone
fake.write_text('''import json, sys
say = lambda o: (sys.stdout.write(json.dumps(o) + "\\n"), sys.stdout.flush())
for line in sys.stdin:
    m = json.loads(line); k = m.get("method")
    if k == "initialize": say({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {"experimental": {"hekaton": {"askFirst": True, "frame": True}}}}})
    elif k == "tools/call":
        a = m["params"]["arguments"]; meta = {"_meta": {"hekaton/frame": {"left": -100, "top": 50, "width": 2880, "height": 1800, "scale": .5}}} if "_meta" in m["params"] else {}
        if len(a.get("actions") or []) == 7: hold = m["id"]; say({"jsonrpc": "2.0", "id": "q", "method": "elicitation/create", "params": {"message": "Click \\"Enroll\\" in msedge.exe", "requestedSchema": {"properties": {"decision": {"enum": ["Allow", "Deny"]}}}, "_meta": {"hekaton/press": {"kind": "irreversible-button", "name": "Enroll", "rect": [300, 400, 380, 430]}}}}); continue
        if a.get("text") == "Next": import time; time.sleep(.3); say({"jsonrpc": "2.0", "id": m["id"], "result": {"content": [{"type": "text", "text": "clicked"}, {"type": "image", "data": "x"}]}}); continue
        said = "'Cart' @[40, 60]" if a.get("actions") else "cursor at [1, 1]" if a.get("action") == "cursor_position" else "did"
        say({"jsonrpc": "2.0", "id": m["id"], "result": {"content": [{"type": "text", "text": said}], **meta}})
    elif m.get("id") == "q": say({"jsonrpc": "2.0", "id": hold, "result": {"content": [{"type": "text", "text": m["result"]["action"] + " " + str(m["result"].get("content"))}]}})
''')
app = new(); env = {**os.environ, "TALK_PORT": str(app.server.server_address[1]), "TALK_KEY": app.key}; marks = []; seen = []
app.bar = types.SimpleNamespace(put=lambda k, v: (marks.extend(v[0]), v[1].put([])) if k == "mark" else seen.append(v) if k == "question" else None)
p = subprocess.Popen([sys.executable, str(Path(bridge.__file__)), "s1", sys.executable, str(fake)], stdin=-1, stdout=-1, env=env, text=True)
rpc(1, "initialize", capabilities={}); got(); seven = [{"action": "left_click", "coordinate": [5, 5]}] * 7
rpc(2, "tools/call", name="computer", arguments={"actions": seven}); time.sleep(.25); assert (app.question["text"], app.question["spot"]) == ('About to click "Enroll"', [300, 400, 380, 430]), app.question; app.answer(False); assert got().startswith("decline")
rpc(3, "tools/call", name="computer", arguments={"actions": seven}); assert got() == "accept {'decision': 'Allow'}", "nobody says no: it goes ahead"
rpc(4, "tools/call", name="show", arguments={"marks": [{"kind": "ring", "coordinate": [38, 58], "text": "Cart"}, {"kind": "arrow", "coordinate": [100, 100], "to": [200, 100]}]}); assert got() == "drawn"
assert [(m["a"], m["b"]) for m in marks] == [([-20, 170], [-20, 170]), ([100, 250], [300, 250])], marks
# a look sent in the same breath as a click does nothing: the click's answer has that picture. After that answer, or after a step without a picture, a look is a look
look = dict(name="computer", arguments={"action": "screenshot"}); click = dict(name="computer", arguments={"action": "click_text", "text": "Next"})
rpc(5, "tools/call", **click); rpc(6, "tools/call", **look); assert (got(), got()) == ("clicked", bridge.SEEN)
rpc(7, "tools/call", **look); assert got() == "did"
rpc(8, "tools/call", **click); rpc(9, "tools/call", name="computer", arguments={"action": "wait_for_text", "text": "Done"}); rpc(10, "tools/call", **look); assert sorted(got() for _ in range(3)) == ["clicked", "did", "did"]
p.stdin.close(); p.wait(5)
from scene import Scene
c = Scene((0, 0, 1920, 1040), 1); c.handle("question", {"text": "x", "spot": [300, 400, 380, 430]}, 1.0); assert c.marks[0]["rect"] == [300, 400, 80, 30] and not c.marks[0]["gone"]; c.handle("question", None, 2.0); assert c.marks[0]["gone"] == 2.0
# a local model: it may not look forever, and a word or a stop lands between two steps of one reply
import brains
call = lambda i, name, **a: {"id": f"c{i}", "type": "function", "function": {"name": name, "arguments": json.dumps(a)}}
def local(replies, on_tool=lambda b, n: None):
    said, ran, asked = [], [], []; b = object.__new__(brains.Local); b.cfg = {}; b.tools = []; b.chat = [{"role": "system", "content": "x"}]; b.inbox = queue.Queue(); b.halt = False; b.busy = True; b.ready = threading.Event(); b.show = lambda k, v: said.append((k, v))
    def rpc(method, params): ran.append(params["name"]); on_tool(b, len(ran)); return {"content": [{"type": "text", "text": "seen " * 10}]}
    def ask(tools=True): asked.append(tools); return replies(len(asked), tools, b)
    b.rpc, b.ask = rpc, ask; threading.Thread(target=b._run, daemon=True).start(); b.inbox.put("go"); assert b.ready.wait(5); return b, [v for k, v in said if k == "says"], ran, asked
b, said, ran, asked = local(lambda n, tools, b: {"role": "assistant", "tool_calls": [call(n, "look")]} if tools else {"role": "assistant", "content": "It is open."})
assert said == ["It is open."] and len(ran) == 5 and asked[-1] is False and "changed nothing" in b.chat[-2]["content"]
b, said, ran, asked = local(lambda n, tools, b: {"role": "assistant", "tool_calls": [call(i, "key", keys="left") for i in range(50)]} if n == 1 else {"role": "assistant", "content": "ok"}, lambda b, n: n == 3 and b.inbox.put("no, right"))
assert len(ran) == 3 and any("no, right" in str(m["content"]) for m in b.chat if m["role"] == "user") and sum(m["role"] == "tool" for m in b.chat) == 50
b, said, ran, asked = local(lambda n, tools, b: {"role": "assistant", "tool_calls": [call(i, "key", keys="left") for i in range(50)]}, lambda b, n: n == 4 and b.interrupt())
assert len(ran) == 4 and len(asked) == 1 and not said
b.chat = [{"role": "tool", "tool_call_id": str(i), "content": "y" * 9000} for i in range(20)]; assert sum(len(m["content"]) for m in brains.Local.trim(b)) < 70000 and len(brains.Local.trim(b)[-1]["content"]) == 9000
# the graphics card fills up in the middle of a sentence: the processor takes over
notes = []; ear = talk.Ear.__new__(talk.Ear); ear.show = lambda *k: notes.append(k); ear.device = "cuda"
def full(*a, **k): raise RuntimeError("CUDA failed with error out of memory")
ear.m = types.SimpleNamespace(transcribe=full)
def load(name, device, kind): ear.device = device; ear.m = types.SimpleNamespace(transcribe=lambda *a, **k: ([types.SimpleNamespace(text=" Save it. ", no_speech_prob=0)], None))
ear.load = load; assert ear(np.zeros(talk.RATE, np.float32)) == "Save it." and ear.device == "cpu" and "processor" in notes[0][1], notes
assert talk.brief("One two. " * 20).endswith("two.") and len(talk.brief("One two. " * 20).split()) <= 26 and talk.brief("Short one.") == "Short one."
import crew
assert crew.plate("The Gage 4.6 American; Purple Pig 4.6") == "The Gage 4.6 American" and len(crew.plate("word " * 30)) <= 49 and crew.plate("$4.60 at Joe's") == "$4.60 at Joe's"
class Still:
    def __init__(self): self.got = []
    def tell(self, t): self.got.append(t); c.hands.setdefault(f"new{len(c.hands)}", crew.Hand("new")) if len(c.hands) < 5 else None
c = crew.Crew(None); h = c.hands["a"] = crew.Hand("a"); h.brain = Still(); late = c.hands["b"] = crew.Hand("b"); c.tell("[talking] hi")
assert h.brain.got == ["[talking] hi"] and late.missed == ["[talking] hi"], "words must reach every hand, also while a new one is added"
import talk as T
assert all(T.TERMS.match(x) for x in ("The second this says click,", "Okay, as soon as it opens", "When it is done,", "and if it fails")) and not any(T.TERMS.match(x) for x in ("Plan my weekend in Chicago.", "Open the second file", "Iffy", "Oh, actually, wait", "The weather"))
import bridge
assert bridge.unquote({"action": "loop", "when": '{"text":"Go"}', "until": "Done", "steps": '[{"action":"if","when":"{\\"text\\":\\"a\\"}","steps":[]}]'}) == {"action": "loop", "when": {"text": "Go"}, "until": "Done", "steps": [{"action": "if", "when": {"text": "a"}, "steps": []}]}
# hidden, Talk listens only for its name; "go away" hides it again (2026-12-18)
import wake
app = new(); app.sleep("test"); app.spot = lambda x: "We should talk about Hekaton tomorrow."
assert play([[(.8, .1)], [(1.7, 0)]], ["We should talk about Hekaton tomorrow."], app)[0] == [] and app.asleep, "asleep, nothing said reaches the model"
app = new(); app.sleep("test"); app.spot = lambda x: "Hey Hekaton, open the orders."
out, _ = play([[(.8, .1)], [(1.7, 0)]], ["Open the orders."], app); assert not app.asleep and out[-1] == F + "Open the orders.", out
app = new(); out, _ = play([[(.8, .1)], [(1.7, 0)]], ["Go away."], app); assert app.asleep and not any("Go away" in x for x in out), out
app = new(); app.sleep("test"); app.spot = lambda x: "Stop."; ran.clear(); play([[(.8, .1)], [(1.7, 0)]], ["Stop."], app); assert app.stopped and app.asleep and ran == ["pause"], ran
app = new(); app.sleep("test"); app.spot = lambda x: "Hm."; kinds = []; app.show = lambda k, v=None: kinds.append(k); play([[(.8, .1)], [(1.7, 0)]], ["Hm."], app); assert "loud" not in kinds, "asleep, the hidden bar gets no sound level"
app = new(from_ear=True); quits = []; app.quit = lambda: quits.append(1); play([[(.8, .1)], [(1.7, 0)]], ["Go away."], app); assert quits == [1] and app.asleep, "opened by the ear, go away closes Talk"
assert wake.rest("Hey Hekaton, show me the settings.") == "show me the settings." and wake.rest("Hey hackathon!") == "" and wake.rest("Open it") == "Open it"
assert wake.wake("Hey, Hikitan! Show me")[0] and not wake.wake("A hackathon is next week")[0] and not wake.wake("Hekaton, open mail")[0] and not wake.wake("Hey, can you hand me that cup?")[0]
assert wake.dismissed("All right, go away") and wake.dismissed("Ignor me until I say hey Hekaton again.") and not wake.dismissed("go to the settings")
assert wake.may_dismiss("Go") and not wake.may_dismiss("Stop") and wake.is_stop("Hey Hekaton, stop!") and not wake.is_stop("stop the music")
assert wake.chord(wake.KEY) == (0x3, 0x20, "Ctrl+Alt+Space") and wake.chord("Ctrl-Alt-H") == (0x3, 0x48, "Ctrl+Alt+H") and wake.chord("win+shift+f9")[1] == 0x78
assert wake.chord("shift+a") is None and wake.chord("space") is None and wake.chord("ctrl+nope") is None and wake.chord(None) is None, "Shift alone, no modifier or an unknown key is not a key"
# the model's sentence on what it is doing is the bar's line, and each step goes under it until the next sentence or the answer
class Shown:
    def __init__(s): s.got = []
    def put(s, kind, v): s.got.append((kind, v))
app = new(); app.bar = Shown(); cap = lambda: [v for k, v in app.bar.got if k == "caption"][-1]
app.show("acts", [{"action": "left_click"}]); assert cap() == ("Clicking", ""), cap()
app.show("doing", "Killing the Cultist first, it attacks next turn"); assert cap()[0] == "Killing the Cultist first, it attacks next turn"
app.show("acts", [{"action": "click_text", "text": "Strike"}]); assert cap() == ("Killing the Cultist first, it attacks next turn", "Clicking Strike"), cap()
app.show("acts", [{"action": "click_text", "text": "End turn", "doing": "Ending the turn, nothing else is playable"}]); assert cap() == ("Ending the turn, nothing else is playable", "Clicking End turn"), cap()
app.show("says", "Done, the Cultist is down."); app.show("acts", [{"action": "key", "text": "e"}]); assert cap() == ("Pressing e", ""), "a finished answer clears the sentence"
app.over = True
# looking, planning and learning (hk-think 2026-12-18)
a = bridge.short_waits({"actions": [{"action": "wait_for_text", "text": "Your turn", "timeout": 90}, {"action": "loop", "until": {"text": "Victory"}, "timeout": 100, "steps": [{"action": "wait", "duration": 30}]},
                                    {"action": "loop", "when": {"text": "Go"}, "timeout": 60, "steps": [{"action": "click_text", "text": "Go"}]}, {"action": "wait_for_text", "text": "x", "timeout": "soon"}]})["actions"]
assert a[0]["timeout"] == 12 and a[1]["timeout"] == 12 and a[1]["steps"][0]["duration"] == 12 and a[2]["timeout"] == 60 and a[3]["timeout"] == "soon", a
# a wait the model wrote itself waits for the screen, at most the pace's limit (2026-12-19: 173 waits, 364 s)
one = bridge.settle_waits({"actions": [{"action": "click_text", "text": "Proceed"}, {"action": "wait", "duration": 4}, {"action": "wait", "duration": 0.5}, {"action": "wait", "until": "Map", "duration": 9},
                                       {"action": "if", "when": {"text": "End Turn"}, "steps": [{"action": "key", "text": "e"}, {"action": "wait", "duration": 2, "expect": {"text": "Your turn"}}]},
                                       {"action": "loop", "until": {"text": "Victory"}, "steps": [{"action": "wait", "duration": 2}]}]}, 3, True)["actions"]
assert one[1] == {"action": "wait", "timeout": 3} and one[2]["duration"] == .5 and one[3]["duration"] == 9 and one[4]["steps"][1] == {"action": "wait", "timeout": 2, "expect": {"text": "Your turn"}} and one[5]["steps"][0]["duration"] == 2, one
row = bridge.settle_waits({"actions": [{"action": "left_click", "coordinate": [1, 2]}, {"action": "wait", "duration": 2.6, "expect": {"text": "Go"}}]}, 6)["actions"]
assert row[1:] == [{"action": "wait"}, {"action": "wait"}, {"action": "wait", "expect": {"text": "Go"}}], "an older Hekaton: a row of waits that each end when the screen is still"
assert bridge.settle_waits({"action": "wait", "duration": 5, "session_id": "s"}, 3, True) == {"action": "wait", "timeout": 3, "session_id": "s"}
assert bridge.settle_waits({"action": "wait", "duration": 2, "session_id": "s"}, 3) == {"session_id": "s", "actions": [{"action": "wait"}, {"action": "wait"}]}
import brains
assert brains.used({"num_turns": 15, "total_cost_usd": 0.1812, "usage": {"input_tokens": 30, "cache_read_input_tokens": 305685, "cache_creation_input_tokens": 28742, "output_tokens": 2137}}, 0.0143) == \
    "15 model calls, 305,715 tokens read, 28,742 written, 2,137 out, $0.167 at list price", "a job's own use; the cost on the line is the session's so far"
assert brains.pace({"pace": "fast"})["wait"] < brains.pace({})["wait"] < brains.pace({"pace": "careful"})["wait"] and "Never put a wait after a click" in brains.pace({"pace": "fast"})["say"]
assert brains.plan_line("**Kill the slime** with two Strikes, then end the turn.") == "Kill the slime with two Strikes, then end the turn." and len(brains.plan_line("word " * 40)) <= 90
assert brains.lessons("Won the fight.\nLearned: drag cards from their middle, the edge does not pick them up.\nlearned - End Turn stays visible in the enemy turn.\nLearned: three") == ("Won the fight.", ["drag cards from their middle, the edge does not pick them up.", "End Turn stays visible in the enemy turn."])
assert brains.lessons("Done.") == ("Done.", [])
import notes as N
d = tempfile.mkdtemp(); N.add(d, "slaythespire2.exe", ["Drag from the middle of a card."]); N.add(d, "slaythespire2.exe", ["drag from the middle of a card", "Potions sit at the top left."])
assert N.read(d, "slaythespire2.exe").splitlines() == ["Drag from the middle of a card.", "Potions sit at the top left."]
N.add(d, "slaythespire2.exe", [f"lesson number {i} " + "x" * 120 for i in range(20)]); assert len(N.read(d, "slaythespire2.exe")) <= N.MOST and "lesson number 19" in N.read(d, "slaythespire2.exe")
assert "slaythespire2.exe" in N.for_job(d, "[finished] Play Slay the Spire for me", "") and N.for_job(d, "[finished] open the orders", "") == "" and "slaythespire2" in N.for_job(d, "hi", "slaythespire2.exe")
for bad in ("the", "notes/x", ""):
    try: N.add(bad, "msedge.exe", ["a lesson"]); raise AssertionError(f"relative notes folder {bad!r} was taken")
    except ValueError: pass
try: talk.folder("the"); raise AssertionError("a folder that does not exist was taken")
except argparse.ArgumentTypeError: pass
assert talk.folder(d) == str(Path(d).resolve())
app = new(notes=d); app.brain.busy = False; app.tell("[finished] Play Slay the Spire"); assert app.brain.out[-1].startswith("[notes about this app, slaythespire2.exe") and app.brain.out[-1].endswith("Play Slay the Spire"), app.brain.out
app.brain.busy = True; app.tell("[talking] more"); assert app.brain.out[-1] == "[talking] more", "notes come once, at the start of a job"
app.job_app = "game.exe"; N.front_app = lambda: ""; app.show("learned", ["Wait for the energy number, not the banner."]); assert N.read(d, "game.exe") == "Wait for the energy number, not the banner."
seen = []; app.bar = types.SimpleNamespace(put=lambda k, v: seen.append((k, v)), s=1); app.show("plan", "Kill the slime first."); app.show("acts", [{"action": "left_click_drag"}])
assert ("plan", "Kill the slime first.") in seen and ("caption", ("Kill the slime first.", "Dragging")) in seen, seen
app.show("says", "Won."); seen.clear(); app.show("acts", [{"action": "left_click"}]); assert ("caption", ("Clicking", "")) in seen, seen
# pace and show mode
a = bridge.paced({"actions": [{"action": "click_text", "text": "A"}, {"action": "loop", "until": {"text": "x"}, "steps": [{"action": "left_click"}, {"action": "left_click"}]}, {"action": "key", "text": "enter"}]}, 0.6)["actions"]
assert [x["action"] for x in a] == ["click_text", "wait", "loop", "key"] and len(a[2]["steps"]) == 2, a
assert bridge.paced({"actions": [{"action": "left_click"}, {"action": "left_click"}]}, 0)["actions"] == [{"action": "left_click"}, {"action": "left_click"}]
# 2026-12-20 film take: the rests took a 27-step list to 53, over the 50 Hekaton takes, and none of it ran
a = bridge.paced({"actions": [{"action": "left_click"}] * 27}, 0.15)["actions"]; assert len(a) == bridge.LIMIT and a[1] == {"action": "wait", "duration": 0.15} and [x["action"] for x in a].count("left_click") == 27, len(a)
assert len(bridge.paced({"actions": [{"action": "left_click"}] * 50}, 0.15)["actions"]) == 50 and len(bridge.paced({"actions": [{"action": "key"}] * 9}, 0.15)["actions"]) == 17
assert bridge.acting({"actions": [{"action": "screenshot"}, {"action": "loop", "until": {"text": "x"}, "steps": [{"action": "left_click"}]}]}) and not bridge.acting({"actions": [{"action": "zoom"}, {"action": "scroll"}, {"action": "goto", "text": "x"}]})
assert brains.pace({"pace": "careful"})["gap"] > brains.pace({})["gap"] > brains.pace({"pace": "fast"})["gap"] and brains.pace({"pace": "nonsense"}) == brains.PACES["normal"]
app = new(); app.brain.busy = False; app.tell("[talking] show me where I go to"); assert app.brain.out[-1] == "[show mode] [talking] show me where I go to" and app.asked({"showing": 1}) == {"showing": True}
app.brain.busy = True; app.tell("[finished] The whole request was: show me where I go to delete games"); assert app.brain.out[-1].startswith("[show mode] [finished]")
app.brain.busy = False; app.tell("[finished] The whole request was: Okay, take me there."); assert app.brain.out[-1] == "[finished] The whole request was: Okay, take me there." and not app.showing
app.tell("[finished] The whole request was: How do I uninstall a game?"); assert app.showing
# the model starts on first use, not with Talk, and rests after a quiet while (footprint, 2026-12-18)
app = new(); app.brain = None; started = []; app.begin = lambda quiet=False: started.append(quiet)
app.tell(F + "open the mail"); app.tell(F + "open the mail now"); time.sleep(.1); assert started == [True] and app.later == F + "open the mail now", "words start the model once and wait for it"
app = new(); app.brain.busy = False; app.used = time.time() - talk.REST - 1; b = app.brain; closed = []; b.close = lambda: closed.append(1)
time.sleep(1.4); assert app.brain is None and closed == [1], "a quiet model rests"; app.over = True
app = new(); app.brain.busy = True; app.used = time.time() - talk.REST - 1; time.sleep(1.4); assert app.brain is not None, "a model at work never rests"; app.over = True
# a hidden, still bar has no timer; a put from another thread wakes it, a level meter does not (footprint, 2026-12-18)
from PySide6.QtCore import QCoreApplication, QTimer, Qt
import bar as barmod
qa = QCoreApplication.instance() or QCoreApplication([]); b = object.__new__(barmod.Bar); b.events, b.asleep, b.ended = queue.Queue(), False, False
b.timer = QTimer(); b.timer.start(8); b.waker = barmod.Waker(); b.waker.ring.connect(b.wake, Qt.ConnectionType.QueuedConnection)
b.sleep(); assert b.asleep and not b.timer.isActive()
b.put("loud", .5); qa.processEvents(); assert b.events.empty() and not b.timer.isActive(), "a level meter neither wakes nor piles up"
threading.Thread(target=lambda: b.put("shown", True)).start(); time.sleep(.1); qa.processEvents(); assert b.timer.isActive() and not b.asleep and b.events.get_nowait() == ("shown", True)
b.timer.stop(); b.put("state", "ready"); b.sleep(); assert not b.asleep and b.timer.isActive(), "something put just before sleeping is not stranded"
b.timer.stop()
# quitting ends the model and the hands at the same time, and stops a rule Hekaton still runs (footprint, 2026-12-18)
app = new(); ran.clear(); shut = []; app.brain.close = lambda: (time.sleep(.3), shut.append("brain"))
def gone(): x = threading.Thread(target=lambda: (time.sleep(.3), shut.append("hand"))); x.start(); return [x]
app.crew.away = gone
t0 = time.time(); app.end(); assert sorted(shut) == ["brain", "hand"] and time.time() - t0 < .55 and ran[:2] == ["pause", "resume"] and app.brain is None, (shut, time.time() - t0, ran)
app = new(); app.brain.busy = False; ran.clear(); app.end(); assert "pause" not in ran, "an idle Talk has nothing to stop"
app = new(); live, most, starts = [0], [0], []
def one_start(quiet): live[0] += 1; most[0] = max(most[0], live[0]); starts.append(quiet); time.sleep(.15); live[0] -= 1
app.start = one_start; app.restart(); app.restart(); app.restart(); app.warm(); time.sleep(.6)
assert most[0] == 1 and len(starts) == 2, (most, starts)  # never two models starting at once; the settings changed during a start start it once more
# the speech reader runs in its own process; a stand-in here, no model (hk-review 17)
fake = tempfile.NamedTemporaryFile("w", suffix=".py", delete=False); fake.write(r"""
import json, sys, time
out = sys.stdout.buffer
def say(m): out.write(json.dumps(m).encode() + b"\n"); out.flush()
say({"note": "Getting the speech model (base), once"}); say({"ready": "cpu"})
inp = sys.stdin.buffer
while (head := inp.readline()):
    n = json.loads(head)["n"]; inp.read(4 * n)
    if n == 7: time.sleep(30)
    say({"text": f"{n} samples"})
"""); fake.close()
talk.subprocess = subprocess  # earlier parts put a stand-in there
shown = []; r = talk.Reader("cpu", lambda *k: shown.append(k), cmd=[sys.executable, "-u", fake.name])
assert shown == [("note", "Getting the speech model (base), once")], shown
assert r(np.zeros(16000, np.float32)) == "16000 samples"
first = r.p; r.close(); assert first.poll() is not None and r.p is None, "sleep ends the reader and gives its memory back"
assert r(np.zeros(5, np.float32)) == "5 samples" and r.p.pid != first.pid, "the next words start it again"
r.READ = 1; t0 = time.time()
try: r(np.zeros(7, np.float32)); assert False, "a hung reader must not hang Talk"
except RuntimeError as e: assert "no answer" in str(e) and time.time() - t0 < 5 and r.p is None, e
assert r(np.zeros(3, np.float32)) == "3 samples"; r.close(); os.unlink(fake.name)

# the quiet clock counts from the last thing that happened, not the person's last words: Talk slept the moment an 811 s job
# ended, with the person watching it (2026-12-19). The quiet time is a setting, "never" included.
app = new(); app.brain.busy = False; app.over = True
app.heard_at = time.time() - 765  # the person's last words; then Talk played for 811 s and said how it went
for _ in range(3): app.show("acts", [{"action": "left_click"}])
app.show("says", "Done. The run is over: we beat the boss.")
assert app.drowsy() is None, "it slept the moment a long job ended"
app.heard_at = time.time() - 301; assert app.drowsy() == "5 quiet minutes"
app.brain.busy = True; assert app.drowsy() is None, "never while it works"
app.brain.busy = False; app.cfg["quiet_minutes"] = 0; assert app.drowsy() is None, "never, as set"
app.cfg["quiet_minutes"] = 15; assert app.drowsy() is None; app.heard_at = time.time() - 901; assert app.drowsy() == "15 quiet minutes"
app.heard_at = time.time() - 901; app.question = {"text": "Press Send?"}; assert app.drowsy() is None, "never with a question up"
# the wake name is a setting: Hekaton with its sound-alikes, or other names as written
import wake
app = new(); app.change("names", "hackathon,  Claude"); assert app.cfg["names"] == "Hekaton, Claude" and wake.wake("Hey Claude, open my mail.") == (True, "open my mail.")
assert wake.wake("Hey Hackathon, open it")[0] and not wake.wake("Hey cloud, open it")[0]
app.change("names", ""); assert app.cfg["names"] == "Hekaton" and not wake.wake("Hey Claude, open my mail.")[0]
# opened by hand, Talk goes through the ear; tests, a named setting or a first request do not
a = types.SimpleNamespace(**{**A, "wav": None, "fresh": False, "from_ear": False, "no_bar": False, "scene": None, "no_mic": False, "say": None, "record": None, "at": None, "film": False})
assert not talk.through_ear(types.SimpleNamespace(**{**vars(a), "fresh": True})) and not talk.through_ear(types.SimpleNamespace(**{**vars(a), "brain": "opus"}))
# a long job goes on in a fresh session past RELAY_AT, with what was asked and the last moves (2026-12-19: 65,000 tokens a call)
import brains
spawn, find = brains.Claude._spawn, brains.claude_code
def fake(self):
    p = subprocess.Popen([sys.executable, str(Path(__file__).with_name("fake_claude.py"))], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open(self.work / "err.txt", "a"), text=True, encoding="utf-8"); brains.tie(p); return p
brains.Claude._spawn, brains.claude_code = fake, lambda: "claude"
try:
    seen, work = [], Path(tempfile.mkdtemp()); c = brains.Claude({"brain": "opus", "apps": "", "pace": "fast"}, lambda k, v: seen.append((k, v)), work, {}); c.glance = lambda: None
    assert c.ready.wait(10); c.ready.clear(); first = c.p
    c.tell("[finished] Play the card game and win."); assert c.ready.wait(10), seen
    assert c.p is not first and ("used", "went on in a fresh session at 38,000 tokens") in seen and seen[-1] == ("says", "Done."), seen
    assert [k for k, v in seen].count("idle") == 2 and not c.busy and not c.gone, "the hand-over is not the end of the job"
    carried = json.loads((work / "err.txt").read_text(encoding="utf-8").splitlines()[-1])["carried"]; assert "Play the card game and win." in carried and '"coordinate": [4, 4]' in carried, carried
    assert "never reply with a single dot" in carried, "a dot after the hand-over ended a job unfinished (2026-12-20)"
    assert any(k == "used" and v.startswith("3 model calls, 69,000 tokens read") for k, v in seen), seen
    c.close()
finally: brains.Claude._spawn, brains.claude_code = spawn, find
# 2026-12-20 film take: clicks at a spot from an older picture picked the wrong account in a list that opened scrolled
assert "with click_text by its name, never at a spot from an older picture" in brains.SYSTEM
# 2026-12-20 night run: 111 of 478 calls were a lone End Turn or Proceed click, or the wait after one; 3 turns ended with energy left
assert "never goes in a call of its own: it ends the list of the moves before it" in brains.SYSTEM and "the wait for what comes next follows it" in brains.SYSTEM
assert "make sure nothing you meant to do is left: put expect on the last move" in brains.SYSTEM
print("all parts pass")
# show mode only for a wish to be shown where or how, not for a bare "show me" (film session, 2026-12-19: "just show me the weather" did nothing)
assert not talk.SHOW.search("just show me the weather") and not talk.SHOW.search("show me my calendar for tomorrow") and not talk.SHOW.search("plan my weekend and show me the forecast")
assert all(talk.SHOW.search(x) for x in ("show me where the save button is", "show me how to export this", "where do I change the font", "point me to the settings", "show me which button sends it"))
print("show mode words: all pass")
