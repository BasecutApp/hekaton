"""Talk to your computer, and Hekaton does it while you are still speaking. Windows.

  Start-Talking.cmd        opens the bar. Ctrl+Alt+Space shows and hides it (a setting).
  "hey Hekaton"            shows it again by voice; "go away" or "ignore me" hides it. Hidden, it only listens for its name
                           (Hekaton's ear does that, beside Talk: it costs next to nothing and starts at login if you like)

Talk, or type in the bar. Speak up at any time while it works: the newest words win.
  "stop"                   Hekaton's hands stop at once, without asking the model
  "go on", "resume"        it may act again ("go on, but use the other one" works too)
  "yes" / "no"             answers a question on the bar
Shift+Esc stops it too, and so does touching the mouse or keyboard while it works: it gives them back at once.

Your voice is turned into words on this PC (Whisper) and is never saved. Only the words, and pictures of the screen, go to
the model you choose in the bar's menu: Claude through Claude Code, or a model running on this PC.
"""
import argparse, collections, json, os, queue, re, secrets, socketserver, subprocess, sys, threading, time, types, urllib.error, urllib.request, wave
from pathlib import Path
os.environ.setdefault("OPENBLAS_NUM_THREADS", "1")  # numpy's maths threads hold 740 MB Talk never needs
import numpy as np
import brains, notes, plat, wake
from crew import Crew

RATE, HOME, HEKATON, QUIET = 16000, plat.HOME, brains.HEKATON, brains.QUIET
BROWSERS = plat.BROWSERS  # Windows names programs by their file, a Mac by the name of the app
REST = 600  # seconds with nothing asked: the model's session ends, and the first words after it start a new one
CFG = {"brain": "sonnet", "pace": "normal", "apps": "", "countdown": True, "instructions": "", "memory": "", "local_url": "http://127.0.0.1:8080/v1", "local_model": "", "mic": "", "ear": "auto", "wake": True, "key": "ctrl+alt+space", "names": "Hekaton", "quiet_minutes": 5, "follow_up": 30}
SHOW = re.compile(r"\b(show me (where|how|the way|which (button|one|key|menu|option|setting))|show me step by step|where (do|can|would|should) i|how (do|can|would|should) i|walk me through|guide me|point (me|out)|i need help (on|with|finding)|help me find)\b", re.I)  # the person wants to be shown, not to have it done. A bare "show me" is not it: "just show me the weather" is a request (film session, 2026-12-19)
TERMS = re.compile(r"\W*(?:(?:and|so|now|then|okay|ok)\W+)*(?:the (?:second|moment|minute|instant)|as soon as|when|whenever|once|if|every time|each time)\b", re.I)  # an order with a condition: only the whole of it is safe to act on
CLOSING = re.compile(r"\b(save|send|submit|post|book|order|delete|close) (it|that|this|them)\b.{0,24}$|\b(that's it|that is it|that's all|go ahead|thank you|thanks)$", re.I)
GO = re.compile(r"^\W*(?:hekaton\W+)?(?:resume|go on|continue|keep going|carry on)\b[\s,.!]*(?:and|but)?\s*", re.I)
FILLERS = {"oh", "uh", "um", "umm", "uhh", "uhm", "ah", "er", "erm", "hmm", "okay", "ok", "so", "well", "hey"}
HALT = re.compile(r"\b(wait|hold on|hold up|hang on|actually|pause|no|nope|not that|not yet|dont|one sec|one second|never ?mind|scratch that|back up|undo|whoa|woah|oops|sorry|i mean|instead|change that)\b")
NOT_HALT = re.compile(r"\b(dont know|dont stop|no problem|no worries|no idea)\b")  # said while it works, these correct nothing
COMMENT = {"nice", "cool", "good", "great", "awesome", "perfect", "wow", "yes", "yeah", "yep", "ha", "haha", "lol", "damn", "sweet", "huh", "interesting", "alright", "right", "thanks", "thank", "you", "come", "on", "lets", "go", "there", "we", "one", "oh", "no", "god", "my", "man", "dude", "bro", "sick", "beautiful", "love", "it", "that", "this", "is", "was", "so", "very", "really", "pretty"}
ADD = {"and", "also", "plus", "then"}  # an addition to the request it works on: it goes to the model and stops nothing
DO = {"open", "close", "click", "press", "scroll", "go", "play", "type", "search", "find", "show", "end", "save", "select", "pick", "use", "start", "next", "back", "refresh", "reload", "mute", "skip", "zoom", "copy", "paste", "send"}
HOLD_MS = 1200  # one hold on Hekaton's hands; Talk says it again every half second while the person talks


def addressed(text):
    """Said to Talk: its name first ("hey Hekaton, ...", "Hekaton, ...", fillers aside), not somewhere later in a sentence."""
    if wake.wake(text)[0] or wake.alone(text): return True
    w = [x for t in text.split() for x in wake.words(t)]
    while w and w[0] in FILLERS: w = w[1:]
    return any(wake.is_name(w[:k]) for k in (1, 2, 3))


def handed_back(by):
    """Was it a hand-back: Hekaton paused because the person took the mouse or keyboard while it acted (not its stop key)."""
    return bool(by) and "stop key" not in by and ("taking back the mouse" in by or "took the mouse" in by)


def stopped_note(st, still=False):
    """What the bar says while Hekaton is paused: by what, how long ago, and how to let it act."""
    by = st.get("by") if st.get("by") not in (None, "", "unknown") else None
    at = st.get("at"); ago = st.get("ago") or (since(time.time() - at) if at else None)
    if handed_back(by) and not still: return "Hekaton gave you the mouse back. Your next request lets it act again."
    why = (f" by {by}" if by else "") + (f", {ago} ago" if ago else "")
    key = "+".join(k.capitalize() for k in str(st.get("key") or "").split("+") if k)
    return f'Hekaton is still stopped{why}. Press {key} or say "go on" again.' if still and key else f'Hekaton is {"still " if still else ""}stopped{why}. Say "go on" to let it act.'


def since(secs):
    secs = int(max(0, secs))
    return f"{secs} s" if secs < 60 else f"{secs // 60} min" if secs < 3600 else f"{secs // 3600} h" + (f" {secs % 3600 // 60} min" if secs % 3600 // 60 else "")


def unnamed(text):
    """`text` without its name in front ("hey Hekaton, go on" -> "go on")."""
    woke, after = wake.wake(text)
    if woke: return after
    w = text.split(); low = [" ".join(wake.words(t)) for t in w]; i = 0
    while i < len(w) and low[i] in FILLERS: i += 1
    for k in (3, 2, 1):
        if i + k <= len(w) and wake.is_name([x for t in low[i:i + k] for x in t.split()]): return " ".join(w[i + k:]).lstrip(" ,.!?;:-")
    return text


def ours(path):
    """A program that is part of Talk itself: its Python (the ear runs on it too) or Hekaton; or a mixer that holds the
    microphone all day."""
    p = os.path.normcase(str(path)); name = os.path.basename(p)
    mine = {os.path.normcase(str(Path(x).with_name(n))) for x in (sys.executable, getattr(sys, "_base_executable", sys.executable)) for n in ("python.exe", "pythonw.exe", "python", "python3")}
    return p in mine or name in ("hekaton.exe", "hekatond.exe") or any(k in p for k in ("wavelink", "voicemeeter", "nvidia broadcast", "krisp", "steelseries sonar"))


def interrupting(words):
    """"stop", "turn" or None: does what the person just said, while Hekaton works, stop it or correct it? A word from HALT
    anywhere in the first four words after a filler ("oh, actually wait", "okay hold up", "uh, not that"). Stop stays the hard
    stop that needs "go on". the owner, 2026-12-19: "If I say something like actually wait, it should kind of pause immediately."""
    w = list(words)
    while w and w[0] in FILLERS: w.pop(0)
    head = " ".join(w[:4])
    if re.search(r"(?<!dont )\bstop\b(?! listening)", head): return "stop"
    return "turn" if HALT.search(NOT_HALT.sub("", head)) else None


def instruction(words):
    """A new request rather than a remark ("nice", "oh no", "come on") or an addition ("and the second one")."""
    w = [x for x in words if x not in FILLERS]
    return len(w) >= 2 and w[0] not in ADD and not set(w) <= COMMENT


def command(words):
    """A short request that is whole already ("open spotify", "scroll down"): the hands need not wait for more."""
    w = [x for x in words if x not in FILLERS]
    return 1 <= len(w) <= 5 and w[0] in DO


class Onset:
    """Is the person talking, a tenth of a second at a time? Their voice is near the microphone, so it is clearly louder (3 times)
    than the room was and than the speakers explain just then: a game, a TV or music rising in the speaker meter at the same moment
    does not count. Without a meter (a Mac) it must be 4 times louder than the room. Bench (ear/wakebench, 12 to 20 minutes of each
    sound through a simulated room, 2026-12-19): with the meter about 0 to 2.5 false starts per 10 minutes over game, TV, music and
    podcast, and 2 in 3 to 6 in 7 voices 10 dB over them caught within 0.3 s; without it 6 to 9 false starts over game and TV."""
    def __init__(self, meter=None, awake=lambda: True):
        self.room, self.k, self.out, self.peak, self.meter = collections.deque(maxlen=300), collections.deque(maxlen=300), collections.deque([0.0] * 3, maxlen=3), 0.0, meter
        self.ratio = 3.0 if meter else 4.0
        if meter: threading.Thread(target=self.watch, args=(awake,), daemon=True).start()
    def watch(self, awake):
        while True:  # 50 looks a second at the meter, about 0.3% of one core, only while Talk listens
            time.sleep(0.02 if awake() else 0.5)
            v = self.meter() if awake() else None
            if v is not None: self.peak = max(self.peak, v)
    def __call__(self, loud):
        out, self.peak = self.peak, 0.0; self.out.append(out)
        mid = lambda d: sorted(d)[len(d) // 2] if len(d) >= 20 else None
        room, k = mid(self.room) or 0.006, mid(self.k) or 0.0
        voice = loud > self.ratio * max(0.006, room, k * max(self.out))
        if not voice:
            self.room.append(loud)
            if out > 0.01: self.k.append(loud / out)  # how much of the speakers reaches the microphone
        return voice
YES, NO = {"yes", "yeah", "yep", "sure", "ok", "okay", "do it", "go ahead", "yes please", "press it", "yes do it", "yes go ahead"}, {"no", "nope", "stop", "dont", "cancel", "no stop", "wait", "no dont"}
norm = lambda s: re.sub(r"[^a-z0-9 ]", "", s.lower()).split()
EAR = Path(__file__).resolve().parent.parent / "ear" / "ear.py"  # Hekaton's ear: it listens for the name while Talk is closed
EAR_HOME = HOME.parent / "hekaton-ear"
VERB = {"left_click": "Clicking", "click_text": "Clicking", "press": "Pressing", "double_click": "Opening", "right_click": "Right-clicking", "type": "Typing", "fill": "Filling in the form", "key": "Pressing", "scroll": "Scrolling", "goto": "Going to", "open_app": "Opening", "open": "Opening",
        "screenshot": "Looking", "look": "Looking", "read": "Reading", "read_text": "Reading", "find_text": "Looking for", "left_click_drag": "Dragging", "wait_for_text": "Waiting for", "wait": "Waiting", "loop": "Watching", "if": "Checking", "show": "Marking it for you", "remember": "Remembering", "click_at": "Clicking", "window": "Moving a window", "zoom": "Looking closer"}


def plain(steps):
    """What a call does, in words for the bar."""
    s = next((s for s in reversed(steps) if s.get("action") not in ("screenshot", "wait", "zoom")), steps[-1]); a = s.get("action") or "act"
    t = "" if a in ("show", "remember", "loop", "if") else str(s.get("text") or s.get("target") or s.get("keys") or "").split("\n")[0][:46]
    return VERB.get(a, a.replace("_", " ").capitalize()) + (f" {t}" if t else "")


def doing_of(steps):
    """The model's one sentence on what this step is for, when it gave one on a step ("doing")."""
    return next((str(s["doing"]).strip() for s in steps if isinstance(s, dict) and s.get("doing")), "")


def brief(text, most=26):
    """What fits on the bar: whole sentences from the start, as many as fit."""
    w = text.split(); s = " ".join(w[:most]); end = max(s.rfind(c) for c in ".!?"); return s if len(w) <= most else s[:end + 1] if end > 20 else s + "..."


class Ear:
    """Turns sound into words. Uses the graphics card when it has room and moves to the processor when it does not."""
    def __init__(self, where, show):
        self.show, self.m, self.where = show, None, where; self.open()

    def open(self):
        where = self.where
        if plat.IS_MAC or where == "cpu" or (where == "auto" and self.room() < 2500): self.processor("there is no graphics card for it here" if plat.IS_MAC else "the graphics card is busy" if where == "auto" else "as asked")  # a Mac has no CUDA: the processor reads, in int8
        else: self.load("large-v3-turbo", "cuda", "int8_float16")
        self(np.zeros(RATE, np.float32))

    def close(self):
        """Gives the reader's memory back, on the graphics card too, while Talk only listens for its name."""
        import gc; self.m = None; gc.collect()

    @staticmethod
    def room():
        try: return int(subprocess.run(["nvidia-smi", "--query-gpu=memory.free", "--format=csv,noheader,nounits"], capture_output=True, text=True, creationflags=QUIET).stdout.split()[0])
        except Exception: return 0

    def load(self, name, device, kind):
        for d in [HOME / "cuda", *Path(sys.prefix).glob("Lib/site-packages/nvidia/*/bin")]:  # where the card's maths files (cublas64_12.dll) can live
            if device == "cuda" and d.is_dir(): os.add_dll_directory(str(d)); os.environ["PATH"] = f"{d};{os.environ['PATH']}"
        from faster_whisper import WhisperModel
        for here in (True, False):
            try: self.m = WhisperModel(name, device=device, compute_type=kind, cpu_threads=8, local_files_only=here); self.device = device; return
            except Exception as e:
                if here and "local" in str(e).lower(): self.show("note", f"Getting the speech model ({name}), once"); continue
                if device == "cpu": raise
                return self.processor(str(e)[:60])

    def processor(self, why): self.show("note", f"reading speech on the processor ({why}), about half a second slower"); self.load("base", "cpu", "int8")

    def __call__(self, x):
        if self.m is None: self.open()
        for _ in range(2):
            try: return " ".join(p.text.strip() for p in self.m.transcribe(x[-28 * RATE:], language="en", beam_size=1, without_timestamps=True, condition_on_previous_text=False, vad_filter=False)[0] if p.no_speech_prob < 0.6).strip()
            except RuntimeError as e:  # the card can fill up in the middle of a sentence, for example when a local model loads
                if self.device == "cpu": raise
                self.processor(str(e)[:60])



def within(read, secs):
    """read() if it answers within secs, else None (a hung reader must not freeze Talk)."""
    box = queue.Queue(1); threading.Thread(target=lambda: box.put(read()), daemon=True).start()
    try: return box.get(timeout=secs)
    except queue.Empty: return None


def reader(where):
    """The speech reader in its own process (talk.py --reader auto|gpu|cpu): a line {"n": samples} and n float32 samples in,
    {"note": ...} lines and then one {"text": ...} or {"error": ...} line out, until its input closes. Ending this process gives all of the
    model's memory back, on the graphics card too; unloading it inside Talk keeps about 1 GB (hk-review 17)."""
    out = sys.stdout.buffer
    def say(m): out.write(json.dumps(m).encode() + b"\n"); out.flush()
    try: e = Ear(where, lambda kind, text: say({"note": text}))
    except Exception as x: return say({"error": str(x)[:200]})
    say({"ready": e.device}); inp = sys.stdin.buffer
    while (head := inp.readline()):
        x = np.frombuffer(inp.read(4 * json.loads(head)["n"]), np.float32)
        try: say({"text": e(x)})
        except Exception as x: say({"error": str(x)[:200]})


class Reader:
    """Talk's ear: Ear in a process of its own, started for the first words and ended when Talk sleeps."""
    START, READ = 600, 90  # seconds: the first start may fetch the model once; one read of 28 s of speech takes a few
    def __init__(self, where, show, cmd=None):
        py = Path(sys.executable); py = py.with_name("python.exe") if py.name.lower() == "pythonw.exe" else py
        self.cmd, self.show, self.p, self.lock = cmd or [str(py), "-u", str(Path(__file__).resolve()), "--reader", where], show, None, threading.Lock()
        with self.lock: self.start()
    def start(self):
        self.p = subprocess.Popen(self.cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, creationflags=QUIET); plat.tie(self.p)
        self.answer(self.START)
    def answer(self, secs):
        while True:
            line = within(self.p.stdout.readline, secs)
            if not line: self.end(); raise RuntimeError("the speech reader " + ("ended" if line is not None else f"gave no answer in {secs} s"))
            m = json.loads(line)
            if "note" in m: self.show("note", m["note"]); continue  # a note (the model is fetched, the processor reads) restarts the wait
            if "error" in m: raise RuntimeError(m["error"])
            return m
    def __call__(self, x):
        with self.lock:
            if self.p is None or self.p.poll() is not None: self.start()
            x = np.ascontiguousarray(x, np.float32)
            try: self.p.stdin.write(json.dumps({"n": len(x)}).encode() + b"\n" + x.tobytes()); self.p.stdin.flush()
            except OSError: self.end(); raise RuntimeError("the speech reader ended")
            return self.answer(self.READ).get("text", "")
    def end(self):
        p, self.p = self.p, None
        if p is None: return
        try: p.stdin.close(); p.wait(3)
        except Exception: plat.kill_tree(p.pid)  # a venv's python.exe is a launcher: the reader itself is its child
    def close(self):
        """Talk sleeps: the reader ends and its memory goes back; the next words start it again."""
        with self.lock: self.end()

def microphone(name, out):
    import sounddevice as sd
    if plat.IS_MAC and name:  # a name from another computer: the default microphone does it
        try: sd.query_devices(name, "input")
        except (ValueError, sd.PortAudioError): name = ""
    rate = int(sd.query_devices(name or None, "input")["default_samplerate"]); n = rate // 10
    grid = np.arange(RATE // 10) * rate / RATE
    def heard(data, frames, t, status): x = data[:, 0]; out.put(np.interp(grid, np.arange(len(x)), x).astype(np.float32))
    with sd.InputStream(device=name or None, channels=1, samplerate=rate, blocksize=n, dtype="float32", callback=heard): threading.Event().wait()


def sound(path): w = wave.open(path); return np.frombuffer(w.readframes(w.getnframes()), np.int16).astype(np.float32) / 32768


def scene(path, out, app):
    """Recorded lines, each spoken when the work gets there: [file, when]. when: seconds, "done", "acts 3" or "mark"."""
    def feed(x, t):
        for i in range(0, len(x), RATE // 10): time.sleep(max(0, t + i / RATE + 0.1 - time.time())); out.put(x[i:i + RATE // 10])
        return t + len(x) / RATE
    t, hush = time.time(), np.zeros(RATE // 10, np.float32); a0, m0 = 0, 0
    for name, when in json.loads(Path(path).read_text()):
        t0, ready = t, None; when, hold = (when.split("+") + ["0.5"])[:2] if isinstance(when, str) else (when, 0)
        if isinstance(when, str): when = when.strip()
        while True:
            t = feed(hush, t); now = t - t0
            if isinstance(when, (int, float)): ok = now >= when
            elif when == "done": ok = now > 2.5 and not app.working
            elif when == "mark": ok = app.marked > m0
            else: ok = app.acts - a0 >= int(when.split()[1]) or (now > 8 and not app.working)
            if ok and not isinstance(when, (int, float)): ready = ready or t; ok = t - ready >= float(hold)
            if ok or now > 150: break
        a0, m0 = app.acts, app.marked; app.log("LINE", f"{name}"); t = feed(sound(name), t)  # counts from the start of this line: it may act while we talk
    t0 = t
    while (t - t0 < 4 or app.working) and t - t0 < 150: t = feed(hush, t)
    out.put(None)


def playback(path, out):
    a = sound(path)
    a = np.concatenate([np.zeros(RATE, np.float32), a, np.zeros(RATE * 3, np.float32)]); t = time.time()
    for i in range(0, len(a), RATE // 10):
        time.sleep(max(0, t + i / RATE + 0.1 - time.time())); out.put(a[i:i + RATE // 10])
    out.put(None)


def listen(a, app, show, hear):
    """Cut speech into finished parts and hand each one over while the person is still talking."""
    q = queue.Queue(); failed = []
    def source():
        try: scene(a.scene, q, app) if a.scene else (playback if a.wav else microphone)(a.wav or a.mic, q)
        except Exception as e: failed.append(e); show("note", f"No microphone: {str(e)[:70]}. Typing still works."); q.put(None)
    threading.Thread(target=source, daemon=True).start()
    keep, talking, quiet, sent, prev, floor, last, breath, head, turned = [], False, 0.0, 0, [], 0.004, 0.0, None, "", None; looked = False
    onset = Onset(getattr(app, "meter", None) or (None if a.wav or a.scene else plat.speaker_meter()), lambda: not app.asleep and not app.muted)
    gated = False  # this stretch of speech counts only if it opens with the name (needs_name)
    while True:
        got = [q.get()]
        while not q.empty(): got.append(q.get())
        need = app.needs_name()
        for c in got:
            if c is None: return
            if app.muted and not app.asleep: keep, talking = [], False; continue
            loud = float(np.sqrt(np.mean(c ** 2))) if len(c) else 0.0; app.asleep or show("loud", loud)  # the hidden bar needs no level
            if not app.asleep: app.voice(onset(loud) and not (gated if talking else need))  # the hands wait from the first tenth of a second of the person's voice, not for words that are not for Talk
            if not talking: floor = 0.95 * floor + 0.05 * min(loud, 0.02)
            voiced = loud > max(0.008, floor * 3)
            keep.append(c); quiet = 0.0 if voiced else quiet + len(c) / RATE
            if voiced: breath = None  # also when sound arrives in a lump after a busy moment, or its words would be lost
            if not talking:
                keep = keep[-4:]
                if voiced:
                    talking, sent, prev, last, breath, head, turned = True, 0, [], time.time(), None, "", None; looked = False; gated = need and not app.asleep
                    if not gated: app.heard_at = time.time(); app.asleep or app.glance()
        if not talking or not keep: continue
        if app.asleep:  # only its name wakes it; nothing else said goes anywhere, except a lone "stop"
            audio = np.concatenate(keep); ended = quiet >= a.pause or len(audio) > 25 * RATE
            if not looked and (quiet >= 0.5 or len(audio) >= 3 * RATE or ended):
                looked = True; got = app.spot(audio); woke = wake.wake(got)[0]
                app.log("look", f'{chr(34) + got + chr(34) if woke or wake.after_name(got) is not None or "hey" in norm(got) else str(len(got.split())) + " words"} -> {"its name: wakes" if woke else "no name"}')  # the words only when they could be a wake: the log is no record of the room
                if woke: app.wake_up()
                elif wake.is_stop(got) and quiet >= 0.5: app.brake(["stop"])
            if app.asleep:
                if ended: keep, talking = [], False
                continue
        if gated:  # the name first, or these words are not for Talk: one look once the person pauses, or after 2.5 s
            audio = np.concatenate(keep)
            if not (quiet >= 0.4 or len(audio) >= 2.5 * RATE): continue
            got = hear(audio)
            if addressed(got): gated = False; app.heard_at = app.active_at = time.time(); app.log("look", f'"{got[:60]}" -> its name: taken'); app.glance()
            else:
                if app.working and wake.is_stop(got): app.brake(["stop"])  # a lone "stop" still stops
                keep, talking = [], False; continue  # the next words after a pause get a look of their own
        live = a.mode == "live" and app.live and not app.stopped and not app.question; audio = np.concatenate(keep)
        if quiet >= 0.4 and breath is None:  # a short silence: the words so far are settled, but the person may go on
            breath = hear(audio); words = breath.split()
            if not head and app.brake(norm(breath)): keep, talking = [], False; continue  # stop, yes and no never wait for the model
            if breath: show("partial", head + breath)
            seg = norm(" ".join(words[sent:]))
            if turned != sent and app.turn(seg, app.cuts(seg, True)): turned = sent
            if app.frozen and not app.over_job and command(seg): app.voice_at = 0.0  # a short request that is whole already: the hands may go now
            if live and len(words) > sent and len(norm(breath)) > 2 and quiet < a.pause and not TERMS.match(" ".join(words[sent:])) and not wake.may_dismiss(breath):
                piece = " ".join(words[sent:]); sent = len(words); prev = []; show("hears", piece); app.tell("[talking] " + piece)
            if len(audio) > 15 * RATE and quiet < a.pause and words:  # start a new stretch at a breath, the reader only takes 28 s at once
                head += breath + " "; keep, sent, prev, breath = [], 0, [], ""; continue
        closing = breath is not None and CLOSING.search((head + breath).strip(" .!?"))
        if quiet >= (min(0.7, a.pause) if closing else a.pause):
            text = (head + (hear(audio) if breath is None else breath)).strip(); keep, talking = [], False
            if not norm(text): continue
            show("heard", text); show("finish", "closing words" if closing else "long silence"); app.said(text)
        elif quiet < 0.4 and time.time() - last > 0.25 and len(audio) > RATE * (0.6 if app.working else 1):
            last = time.time(); now = hear(audio); parts = [x.strip() for x in re.split(r"(?<=[.,;?!])\s+", now) if x.strip()]; ready = 0
            if now: show("partial", head + now)
            seg = norm(" ".join(now.split()[sent:]))
            if turned != sent and app.turn(seg, app.cuts(seg, False)): turned = sent  # "no, wait" must not let the next clicks through
            if not live: continue
            for i, x in enumerate(parts[:-1]):  # a part counts once more words follow it and two passes agree on it
                if i < len(prev) and norm(prev[i]) == norm(x): ready = i + 1
                else: break
            prev = parts; words = " ".join(parts[:ready]).split()
            if len(words) > sent and not TERMS.match(" ".join(words[sent:])) and not wake.may_dismiss(now):
                piece = " ".join(words[sent:]); sent = len(words); show("hears", piece); app.tell("[talking] " + piece)


class App:
    """What the bar's buttons, the voice and the model all talk to."""
    def __init__(self, a, log):
        self.crew, self.words, self.later = Crew(self), "", None; self.a, self.log, self.cfg, self.bar, self.brain, self.muted, self.stopped, self.turning, self.question, self.asks, self.key = a, log, dict(CFG), None, None, False, False, 0.0, None, [], secrets.token_hex(16); self.asks_lock = threading.Lock()
        self.file = HOME / "settings.json"; self.planned = self.job_app = ""; self.showing = False; self.t0 = time.time(); self.gate = threading.Lock(); self.asleep, self.spotter, self.heard_at = False, None, time.time()
        self.active_at, self.mic_users, self.mic_base, self.mic_read, self.mic_others, self.named_shown, self.pause_seen, self.soft_stop = time.time(), None, None, 0.0, set(), False, 0.0, False
        if not a.fresh and self.file.is_file(): self.cfg.update(json.loads(self.file.read_text(encoding="utf-8")))
        for k in ("apps", "brain", "ear", "local_url", "instructions"):
            if getattr(a, k) is not None: self.cfg[k] = getattr(a, k)
        wake.use(self.cfg.get("names")); self.exit_code, self.testing = 0, False
        self.frozen = self.voice_at = self.renewed = 0.0; self.over_job = self.cut_once = False; self.voice_paused, self.mouse, self.decision, self.decided_at, self.paused_at, self.decided = False, None, None, 0.0, 0.0, threading.Event()
        self.can_hold, self.door, self.holds = True, None, queue.Queue(); threading.Thread(target=self.holder, daemon=True).start()
        app = self
        class Asked(socketserver.StreamRequestHandler):
            def handle(self):
                q = json.loads(self.rfile.readline())
                if q.get("key") != app.key: return
                if "turn" in q:  # held until the other end lets go
                    if not q["turn"] and app.crew.busy: self.wfile.write(b"out\n"); return
                    me = app.crew.turns.take(); app.put("hand", {"name": q["turn"], "acting": True, **app.crew.place(q)})
                    try: self.wfile.write(b"{}\n"); self.wfile.flush(); self.rfile.read(1)
                    except OSError: pass
                    finally: me and app.crew.turns.give(me); app.put("hand", {"name": q["turn"], "acting": False})
                else: self.wfile.write((json.dumps(app.asked(q)) + "\n").encode())
        self.doing = ""; self.acts = self.marked = self.jobs = 0; self.acted = self.over = self.waking = self.again = False; self.starting = threading.Lock(); self.used = time.time(); self.hear = None; threading.Thread(target=self.beat, daemon=True).start(); self.server = socketserver.ThreadingTCPServer(("127.0.0.1", 0), Asked); self.server.daemon_threads = True; threading.Thread(target=self.server.serve_forever, args=(3600,), daemon=True).start()  # nothing calls shutdown, so it need not wake twice a second to look

    live = property(lambda s: bool(s.brain and s.brain.live))
    working = property(lambda s: bool(s.brain and s.brain.busy) or s.crew.busy)
    BROWSERS, EAR = BROWSERS, EAR; plain = staticmethod(plain)
    hands_spec = property(lambda s: json.loads(s.a.hands) if s.a.hands else None)
    def put(self, kind, v): self.bar and self.bar.put(kind, v)
    def env(self): return {"TALK_PORT": str(self.server.server_address[1]), "TALK_KEY": self.key}
    def sub(self): n = len(self.crew.hands); return ""
    def count(self, n): self.put("caption", (self.words, self.sub())) if self.words else None; self.mood()
    def area(self):
        """Where the hands may put their windows: the whole main screen except a strip for the bar."""
        x, y, w, h = self.bar.area if self.bar else (0, 0, 1920, 1040); return x, y, w, h - (round(104 * self.bar.s) if self.bar else 0)
    def summed(self, text):
        if self.brain: self.brain.tell(text)
        def home(t=self.crew.t0):
            time.sleep(25)
            if self.crew.t0 == t and not self.crew.busy: self.crew.away()
        threading.Thread(target=home, daemon=True).start()

    def show(self, kind, v):
        if kind == "acts": self.acts += 1; self.acted = True
        if kind in ("says", "acts", "doing", "plan", "heard", "partial", "writing", "mark"): self.heard_at = time.time()  # something happened: the quiet starts again
        if kind == "says": v = re.sub(r"[*`]+|^#+ ", "", v)  # the bar shows plain words, not Markdown
        if kind == "learned": return self.learn(v)
        if kind == "plan": self.planned = v
        elif kind in ("says", "heard", "idle"): self.planned = ""
        if kind not in ("loud", "partial", "idle", "writing"): self.log(kind, plain(v) if kind == "acts" else v)
        b = self.bar
        if not b: return
        if kind == "loud": return b.put("loud", v)
        if kind in ("partial", "heard"): self.words = v; self.doing = "" if kind == "heard" else self.doing; b.put("caption", (v, self.sub(), True)); b.put("state", "listening")
        elif kind == "doing": self.doing = brief(v, 14); b.put("state", "working"); self.crew.busy or b.put("caption", (self.doing, ""))
        elif kind == "plan": self.doing = brief(v, 14); b.put("plan", v); b.put("state", "working"); self.crew.busy or b.put("caption", (self.doing, ""))  # what it is about to do and why, one short sentence (hk-think), shown as the doing line (hk-look)
        elif kind == "acts":  # the model's sentence stays as the line while the steps under it change
            self.doing = brief(doing_of(v), 14) or self.doing; b.put("state", "working"); v[0].get("action") == "hands" or self.crew.busy or b.put("caption", (self.doing, plain(v)) if self.doing else (plain(v), ""))
        elif kind == "writing": b.put("caption", (f"Writing it, {v} lines so far", ""))
        elif kind == "says" and self.crew.busy and len(v.split()) > 14: return  # chatter about the hands, which speak for themselves
        elif kind == "says": b.put("caption", (brief(v), "")); self.words = self.doing = ""
        elif kind in ("note", "gone"): b.put("caption", (v, ""))
        self.mood()

    def mood(self):
        if self.bar: self.bar.put("state", "stopped" if self.stopped else "working" if self.working and self.brain and self.brain.ready.is_set() else "muted" if self.muted else "listening" if self.brain or self.hear else "ready")

    # what the bridge asks
    def asked(self, q):
        if "showing" in q: return {"showing": self.showing}
        if "remember" in q: self.cfg["memory"] = (self.cfg["memory"] + "\n" + q["remember"]).strip()[-2000:]; self.save(); return {}
        if "mark" in q:
            self.marked += 1; self.log("mark", str(q["mark"])); back = queue.Queue(); self.put("mark", (q["mark"], back))
            try: return {"empty": back.get(timeout=3)} if self.bar else {}
            except queue.Empty: return {}
        if q.get("paused") and q.get("again") and (self.voice_paused or time.time() - self.decided_at < 3):  # the voice's own pause (no hold)
            self.decided.wait(14); return {"again": True, "since": self.paused_at} if self.decision == "again" and not self.stopped else {}  # a freeze ends by 12 s
        if q.get("paused") and time.time() < self.turning and not self.held(): return {}  # Talk's own short pause for a correction, already lifted; a hand-back in that time still stops (hk-review 13)
        if q.get("paused") and not self.stopped: self.stop("Talk, finding it stopped", outside=True); return {}  # the person took the mouse back or pressed the stop key: the reply being written goes too, not only the steps
        if "hands" in q: return {"told": self.crew.send(q["hands"])}
        if "hold" in q or "press" in q:  # rect: the button itself, so the person sees which one
            return {"no": not self.wait({"text": "About to " + (q.get("press") or f'press "{q["hold"]}"'), "spot": q.get("rect"), "until": time.time() + self.a.hold_for, "yes": "Do it now"}, True)} if self.cfg["countdown"] else {}
        if "ask" in q: return {"yes": self.wait({"text": q["ask"]}, False)}
        return {}

    def wait(self, question, default):
        """Put a question on the bar and wait for the person. Several can be up at once (two hands, a card and a countdown): the bar shows the newest, an answer goes to that one only, and the one under it comes back when it ends (hk-review: a "no" to the shown Send went to an older question, and Send was pressed)."""
        mine = (question, queue.Queue())
        with self.asks_lock: self.asks.append(mine); self.question = question
        self.log("ask", question["text"])
        if self.bar: self.bar.put("question", question)
        try: r = mine[1].get(timeout=max(0.1, question.get("until", time.time() + 110) - time.time()))
        except queue.Empty: r = default
        with self.asks_lock:
            self.asks = [x for x in self.asks if x is not mine]; was_shown = self.question is question
            if was_shown: self.question = self.asks[-1][0] if self.asks else None
        self.log("answer", "yes" if r else "no")
        if self.bar and was_shown: self.bar.put("question", self.question)
        return r

    def answer(self, yes):
        if yes and not self.stopped: self.hekaton("resume")  # moving the mouse to the bar's button handed the mouse back: that click says go ahead
        with self.asks_lock: shown = self.asks[-1][1] if self.asks else None
        if shown: shown.put(yes)

    # what the person does
    def brake(self, words):
        """Words that must work at once, without the model. True when they were used up."""
        s = " ".join(words)
        if self.question and (s in YES or s in NO): self.answer(s in YES); return True
        if words and set(words) <= {"stop", "hekaton", "now"} and "stop" in words: self.stop(); return True
        return False

    def turn(self, words, force=False):
        """A correction while it works: cut off the reply being written and the steps being run, so nothing old still happens.
        force: a new request said over a running job (see cuts). A "stop" among the first words is the hard stop."""
        kind = interrupting(words)
        if kind == "stop" and self.working and not self.stopped: self.stop(); return True
        if not (self.working and not self.stopped and not self.question and (kind == "turn" or force)): return False
        self.log("TURN", " ".join(words)); self.turning = time.time() + 3; self.cut_once = True
        def hands():  # its own short pause; the pointer and the frame stay up
            self.pause("Talk, for a correction")
            with self.gate:  # a Stop that came in the meantime stays a stop: nothing here switches Hekaton back on
                if self.stopped: return
                self.hekaton("resume")
            self.job(True)
        threading.Thread(target=hands, daemon=True).start(); self.brain.interrupt(); self.crew.interrupt(); self.put("clear", 0); return True

    def cuts(self, words, ended):
        """Is this a new request said over a running job? It began while the hands worked and after the person's last sentence, and
        it is no remark or addition. Then the running steps go (the owner: "I could be talking ... and it will just continue doing it")."""
        if not (self.frozen and self.over_job and not self.cut_once and instruction(words)): return False
        return ended or len([x for x in words if x not in FILLERS]) >= 3

    def settle(self): return float(self.cfg.get("settle") or brains.pace(self.cfg)["settle"])

    def voice(self, voiced, now=None):
        """Each tenth of a second: hold Hekaton's hands the moment the person's voice starts (the next click or key waits), keep them
        held while they talk, and let go once they have been quiet for the settle time (Pace). What they said decides the rest: a
        correction or a new request cuts the running steps (turn), a stop stops, a remark or a cough lets the hands go on by themselves.
        The owner, 2026-12-19: "Any standard kind of interrupting language, it should kind of freeze for a second." """
        now = now or time.time()
        if voiced: self.voice_at = now
        if not self.frozen:
            if voiced and not (self.stopped or self.testing or self.asleep or self.muted):
                self.frozen = self.renewed = now; self.over_job, self.cut_once = self.working, False; self.holds.put("start")
            return
        if self.stopped or now - self.voice_at >= self.settle() or now - self.frozen > 12:
            self.holds.put("end")
            if self.over_job or self.cut_once: self.log("held", f"{now - self.frozen:.1f} s over a job, {'cut' if self.cut_once else 'it goes on'}")
            self.frozen = 0.0
        elif now - self.renewed >= 0.5: self.renewed = now; self.holds.put("renew")

    def holder(self):
        """Sends the holds one after another, so the listening loop never waits for Hekaton. An older Hekaton has no hold (on the
        owner's PC, 2026-12-19, the newer one stayed blocked): its pause stands in for it (voice_pause, voice_resume)."""
        while True:
            try: what = self.holds.get(timeout=0.02 if self.voice_paused else 1)
            except queue.Empty:  # while the voice's pause is on, Hekaton cannot see its stop key: Talk watches for it
                if self.voice_paused and not self.stopped and plat.stop_key_down(): self.log("note", "the stop key during the voice's pause: a stop"); self.stop("Talk, on Esc or Pause")
                if self.voice_paused and time.time() - self.paused_at > 13: self.voice_resume()  # the listening stopped mid-way (asleep)
                continue
            if what == "renew" and not self.holds.empty(): continue  # a newer word is waiting
            if self.can_hold:
                if self.send_hold(None if what == "end" else HOLD_MS) is not None or self.can_hold: continue
            if what == "start": self.voice_pause()
            elif what == "end": self.voice_resume()

    def voice_pause(self):
        """No hold: pause Hekaton as the stop key does. The running list fails before its next input; its answer says which steps ran
        and which one it stopped before. The glow and the pointer go down until the pause is lifted."""
        if not self.frozen or self.stopped or self.voice_paused or not self.working: return  # nothing running: nothing to hold
        self.decision, self.voice_paused, self.paused_at = None, True, time.time(); self.decided.clear()
        self.pause("Talk, while you spoke")
        time.sleep(0.05); self.mouse = plat.cursor()  # where its pointer stopped

    def voice_resume(self):
        """The person settled. A correction already cut the work and lifted the pause (turn); a stop keeps it. A mouse moved during
        the pause: the person took it back, which is a stop. Otherwise lift the pause, and the bridge sends the rest of the list again."""
        if not self.voice_paused: return
        moved = self.mouse and (lambda p: abs(p[0] - self.mouse[0]) + abs(p[1] - self.mouse[1]) > 8)(plat.cursor())
        if self.cut_once or self.stopped: self.decision = "cut"
        elif moved: self.decision = "cut"; self.log("note", "the mouse moved while the voice held the hands: a stop"); self.stop("Talk, when you took the mouse")
        else:
            self.decision = "again"
            if self.door_post("resume") is None: self.hekaton("resume")
            if self.working: self.job(True)
        self.voice_paused, self.decided_at = False, time.time(); self.decided.set()

    def send_hold(self, ms):
        """Hekaton's hold: ms of waiting before the next input, or None to let go. None back when it could not be said; an older
        Hekaton without the hold route answers 400 or 404, and then can_hold goes off for good."""
        if not self.can_hold: return None
        try: return self.door_post("hold", {"end": True} if ms is None else {"ms": ms}, strict=True)
        except urllib.error.HTTPError as e:
            if e.code not in (400, 404): return None  # a passing trouble, not a missing route
            self.can_hold = False; self.log("note", f"this Hekaton has no hold ({e.code}): its pause holds the hands instead"); return None

    def door_post(self, route, body=None, strict=False):
        """One call to Hekaton's daemon straight over its local port (about a millisecond; starting hekaton.exe takes about 18 ms).
        Its result, or None. In tests (a recording, fake hands) only a door the test set itself is used."""
        if self.a.hands or self.a.wav and not self.door: return None
        for _ in (0, 1):
            self.door = self.door or plat.hekaton_door()
            if not self.door: return None
            port, token = self.door
            try:
                r = urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{port}/{route}", data=json.dumps(body or {}).encode(), headers={"X-Hekaton-Token": token, "Content-Type": "application/json"}), timeout=1)
                return json.loads(r.read() or b"{}").get("result") or "ok"
            except urllib.error.HTTPError as e:
                if e.code == 401 and not self.a.wav: self.door = None; continue  # the daemon started again, with a new key
                if strict: raise
                return None
            except (OSError, ValueError): return None

    def stop(self, by="Talk, on your stop", outside=False):
        """Hekaton stops: its hands, the reply being written, a question on the bar. outside: Hekaton was stopped already, by
        something else (its stop key, a hand-back, another program); the bar then says by what. A hand-back (the person took
        the mouse or keyboard) is a soft stop: the person's next request lets it act again, with no "go on" first."""
        with self.gate: was, self.stopped = self.stopped, True; self.pause(by)
        if outside and was: return  # two looks found it stopped at once: one stop
        self.answer(False) if self.question else None
        if self.brain: self.brain.interrupt()
        st = self.pause_state() if outside else None
        self.soft_stop = handed_back((st or {}).get("by") if outside else by)
        self.crew.interrupt(False); self.log("STOP", "hands stopped" + (f": stopped outside Talk, by {(st or {}).get('by') or 'something Hekaton does not name'}" if outside else "") + (" (a hand-back: the next request goes on)" if self.soft_stop else "")); self.bar and self.bar.put("clear", 0)
        self.show("note", stopped_note(st) if outside and st and st["paused"] else stopped_note({"by": by}) if self.soft_stop else 'Stopped. Say "go on", or type.')

    def pause(self, by):
        """Pause Hekaton and say who: `hekaton status` shows it until the resume (an older Hekaton ignores the name)."""
        if self.door_post("pause", {"by": by}) is None: self.hekaton("pause")

    def door_get(self, route):
        """GET from Hekaton's daemon (its health: paused, by whom, since when). None when it does not answer."""
        if self.a.hands or self.a.wav and not self.door: return None
        for _ in (0, 1):
            self.door = self.door or plat.hekaton_door()
            if not self.door: return None
            port, token = self.door
            try: return json.loads(urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{port}/{route}", headers={"X-Hekaton-Token": token}), timeout=1).read() or b"{}")
            except urllib.error.HTTPError as e:
                if e.code == 401 and not self.a.wav: self.door = None; continue
                return None
            except (OSError, ValueError): return None

    def pause_state(self, slow=False):
        """Is Hekaton paused, by whom and since when: {"paused", "by", "at", "key"}, or None when it cannot be known. Straight from
        its daemon (about a millisecond); slow: else from `hekaton status` (about 18 ms). An older Hekaton does not say who."""
        h = self.door_get("health")
        if h is not None: return {"paused": bool(h.get("paused")), "by": h.get("paused_by"), "at": h.get("paused_at"), "key": h.get("hotkey")}
        if not slow or self.a.hands or self.a.wav: return None
        r = self.hekaton("status"); out = (r.stdout or b"").decode("utf-8", "replace") if r else ""
        if "running" not in out: return None
        by = re.search(r"paused by: (.+?)(?:, (\d+ (?:s|min|h)[\w ]*?) ago)? \(lift it", out); key = re.search(r"stop and resume key: ([^)\s]+)\)", out)
        return {"paused": "paused: true" in out.lower(), "by": by and by.group(1), "at": None, "ago": by and by.group(2), "key": key and key.group(1)}

    def watch_pause(self):
        """Keep Talk true to Hekaton, every 2 s: stopped from outside Talk (its stop key, taking the mouse back, another program)
        is a stop here too, with what stopped it on the bar; let go from outside (its stop and resume key, `hekaton resume`) lets
        Talk go on too. The owner, 2026-12-19: a Talk said "Hekaton may act again" and he walked away, with Hekaton stopped."""
        st = self.pause_state()
        if not st: return
        with self.gate:
            if st["paused"] == self.stopped or self.voice_paused or time.time() < self.turning or self.over: return  # Talk's own short pauses
            if not st["paused"]: self.stopped = self.soft_stop = False
        if st["paused"]: return self.stop("Talk, finding it stopped", outside=True)
        self.log("note", "Hekaton was let go outside Talk: it may act again"); self.show("note", "Hekaton may act again."); self.mood()

    def hekaton(self, *words): return None if self.a.hands else subprocess.run([str(HEKATON), *words], capture_output=True, creationflags=QUIET)
    def held(self, again=0.5):
        """Is Hekaton still paused, after Talk's own short pause has had time to end? Then the person stopped it."""
        for wait in (0, again):
            time.sleep(wait); r = self.hekaton("status")
            if not (r and b"paused: true" in (r.stdout or b"").lower()): return False  # Hekaton writes "paused: True"
        return True
    def job(self, on):
        """Tell Hekaton that a job runs, so its frame and its pointer stay up between two steps. Hekaton 0.6.0 does not know the word."""
        if self.jobs is None or not on and not self.jobs: return
        self.jobs = time.time() if on else 0; r = self.hekaton("job", "start" if on else "end")
        if r and r.returncode == 2: self.jobs = None
    def beat(self):
        while not self.over:
            time.sleep(.2 if self.working or self.jobs else 1); on = self.acted and self.working and not self.stopped  # a second apart while nothing works
            if self.jobs is not None and (on and time.time() - self.jobs > 20 or self.jobs and not self.working): self.job(on)
            if not self.working: self.acted = False
            if self.working or self.question or self.testing: self.heard_at = self.active_at = time.time()
            if time.time() - self.pause_seen >= 2: self.pause_seen = time.time(); self.watch_pause()
            need = self.needs_name()
            if need and not self.named_shown and not self.asleep: self.log("note", "its name first now: " + ("another program records" if self.mic_others else f"{self.cfg.get('follow_up', 30):g} s since its last turn")); self.show("note", 'Say "Hekaton" first')
            self.named_shown = need
            why = self.drowsy()
            if why: self.sleep(why)
            if self.brain and not self.working and not self.question and time.time() - self.used > REST: self.rest()

    def needs_name(self):
        """Talk takes words only with its name first ("hey Hekaton, ...", "Hekaton, ...") while another program records from the
        microphone too (dictation into another app, a call), or once follow_up seconds (a setting, 30 by default, 0 never) have
        passed since its last turn: the person's last request, its last step or reply, a question on the bar. It stays open and
        ready meanwhile, so the name works at once. The owner, 2026-12-19: dictating a message into another app with Talk
        awake, it took the dictation as speech for itself, held its hands twice and had to be stopped."""
        if self.asleep or self.question or self.testing: return False
        if self.elsewhere(): return True
        if self.working: return False
        f = float(self.cfg.get("follow_up", 30) or 0)
        return bool(f) and time.time() - self.active_at > f

    def elsewhere(self):
        """Does another program record from a microphone now (Windows' own list, read at most once a second)? Programs already
        recording when Talk began, and recording ever since, do not count: a mixer like Wave Link keeps the microphone open all
        day. Talk's own Python, the ear and Hekaton do not count either."""
        now = time.time()
        if now - self.mic_read < 1: return bool(self.mic_others)
        self.mic_read = now
        if self.mic_users is None: self.mic_users = (None if self.a.wav or self.a.scene or not self.cfg.get("mic_check", True) else plat.mic_users()) or False
        got = self.mic_users() if self.mic_users else None
        if got is None: self.mic_others = set(); return False
        got = {p for p in got if not ours(p)}
        self.mic_base = got if self.mic_base is None else self.mic_base & got  # one that stops recording no longer counts as always on
        others = got - self.mic_base
        if others != self.mic_others: self.log("note", "another program records: " + ", ".join(sorted(Path(x).name for x in others)) if others else "no other program records now")
        self.mic_others = others; return bool(others)

    def drowsy(self):
        """Why Talk should sleep now, or None. The quiet counts from the last thing that happened: words heard or typed,
        words it said, a step it took, a question on the bar (from the person's last words only, it slept the moment an
        811 s job ended, with the person watching). quiet_minutes is a setting; 0 is never."""
        m = float(self.cfg.get("quiet_minutes", 5) or 0)
        if not m or not self.cfg.get("wake", True) or self.asleep or self.muted or self.working or self.question or self.testing: return None
        return f"{m:g} quiet minutes" if time.time() - self.heard_at > m * 60 else None

    def rest(self):
        """Nothing asked for a while: end the model's session, which frees its memory. The next words start a new one."""
        with self.gate:
            b, self.brain = self.brain, None
        if b: self.log("note", "the model rests until the next words"); b.close(); self.mood()

    def warm(self):
        """Start the model if it is not running, once, without waiting for it."""
        self.used = time.time()
        with self.starting:
            if self.brain or self.waking: return
            self.waking = True
        threading.Thread(target=self.begin, args=(True,), daemon=True).start()

    def go(self):
        """"go on": Hekaton may act again. False, with the reason on the bar, when it is still stopped after all (something else
        paused it again, or its daemon did not answer)."""
        with self.gate:
            self.stopped = self.soft_stop = False
            if self.door_post("resume") is None: self.hekaton("resume")
        st = self.pause_state(slow=True)
        if st and st["paused"]:
            with self.gate: self.stopped = True
            self.log("note", f"still stopped after go on: {st.get('by') or 'by something Hekaton does not name'}"); self.show("note", stopped_note(st, True)); return False
        self.log("note", "Hekaton may act again"); self.mood(); return True

    def opened_stopped(self):
        """Talk opens while Hekaton is paused (an older Talk's stop, its stop key): it says so at once, and it is stopped here too."""
        st = self.pause_state(slow=True)
        if not (st and st["paused"]): return False
        with self.gate: self.stopped, self.soft_stop = True, handed_back(st.get("by"))
        self.log("STOP", f"Hekaton was stopped already when Talk opened: {st.get('by') or 'by something Hekaton does not name'}"); self.show("note", stopped_note(st)); return True

    def said(self, text):
        """A finished request from the voice."""
        if self.cfg.get("wake", True) and wake.dismissed(text): return self.sleep("asked")
        if self.stopped:
            text = unnamed(text); m = GO.match(text)
            if not m and self.soft_stop:  # the person took the mouse back: their next request is the go-ahead
                if self.go(): self.tell("[finished] The whole request was: " + text)
                return
            if not m: st = self.pause_state(); return self.show("note", stopped_note(st) if st and st["paused"] else 'Stopped. Say "go on" first, or type.')
            if not self.go(): return
            rest = text[m.end():].strip(); text = f"I stopped you. Now go on{', and: ' + rest if rest else ' where you were.'}"
        self.tell("[finished] The whole request was: " + text)

    def typed(self, text):
        self.log("typed", text); self.heard_at = time.time()
        if self.brake(norm(text)): return
        if self.stopped:
            soft = self.soft_stop
            if not self.go(): return
            text = text if soft else f"I stopped you earlier. {text}"
        self.show("heard", text); self.glance(); self.tell("[finished] The whole request was: " + text)

    def learn(self, lines):
        """Lessons the model wrote at the end of a job, kept for the program it worked in."""
        where, home = notes.front_app() or self.job_app, self.notes_home()
        if where and home: notes.add(home, where, lines)
        self.log("learned", f"{where or 'no app'}: {' | '.join(lines)}")

    def notes_home(self): return getattr(self.a, "notes", None) or (None if self.a.fresh else HOME)

    def with_notes(self, text):
        """At the start of a job, what the model learned before about the program in front or the one the request names."""
        if self.working or not self.notes_home(): return text
        self.job_app = notes.front_app() or self.job_app; got = notes.for_job(self.notes_home(), text, self.job_app)
        if got: self.log("notes", f"{len(got)} characters for {self.job_app or 'the named app'}")
        return f"{got}\n\n{text}" if got else text

    def show_mode(self, text):
        """Show or do: a request to be shown where something is gets marks and no clicks, for the whole job."""
        words = re.sub(r"^\[\w+\]\s*(The whole request was:\s*)?", "", text)
        new = not self.working
        if SHOW.search(words) and not self.showing: self.showing = True; self.log("mode", "show"); self.put("mode", "show")
        elif new and self.showing and not SHOW.search(words): self.showing = False; self.log("mode", "do"); self.put("mode", "do")
        return "[show mode] " + text if self.showing else text

    def tell(self, text):
        self.active_at = time.time()
        if not self.stopped and self.brain and not self.brain.busy and not self.voice_paused: self.hekaton("resume")  # a new request: Hekaton may act again after the person used the mouse in between
        text = self.with_notes(self.show_mode(text))
        self.used = time.time()
        if self.bar: self.bar.put("clear", 5)  # a mark made while this was still being said stays
        if self.crew.hands: self.crew.tell(text); text += " (Your hands heard this too.)"
        if self.brain and self.brain.gone: self.later = text; return self.restart()  # its session ended: start a new one and give it these words
        if self.brain: self.brain.tell(text)
        else: self.later = text; self.warm()  # the model starts on first use, not with Talk
    def glance(self):
        if self.bar and self.bar.shown and not self.brain: return self.warm()  # someone starts to talk: start the model now, it is ready by the end of the sentence
        self.brain and not self.crew.busy and self.brain.glance()
    def toggle_mic(self): self.muted = not self.muted; self.show("note", "Microphone off. Typing still works." if self.muted else "Listening")
    def toggle(self):
        on = not self.bar.shown
        if self.cfg.get("wake", True): return self.wake_up() if on else self.sleep("hidden")
        self.bar.put("shown", on); self.muted = not on or bool(self.a.wav and False); self.show("note", "Listening")
        if on: self.warm()
    def sleep(self, why):
        """Back to listening for its name only: the bar hides and the big speech reader gives its memory back."""
        if self.asleep: return
        if getattr(self.a, "from_ear", False): self.log("note", f"closing ({why}): the ear listens for hey Hekaton"); self.asleep = self.muted = True; return self.quit()
        self.asleep = self.muted = True; self.bar and self.bar.put("shown", False); self.log("note", f"asleep ({why}): say hey Hekaton")
        if getattr(self, "hear", None): self.hear.close()
        wake.trim()
    def wake_up(self):
        self.asleep = self.muted = False; self.heard_at = self.active_at = time.time(); self.bar and self.bar.put("shown", True); self.log("note", "awake"); self.show("note", "Listening"); self.warm(); self.glance()
    def spot(self, audio):
        if self.spotter is None: self.spotter = wake.Spotter()
        got = self.spotter(audio); self.asleep and wake.trim(); return got
    def save(self):
        if not self.a.fresh: HOME.mkdir(parents=True, exist_ok=True); self.file.write_text(json.dumps(self.cfg, indent=1), encoding="utf-8")
    def change(self, key, value):
        if key == "names": value = ", ".join(wake.use(value))
        self.cfg[key] = value; self.save(); self.restart() if key not in ("countdown", "key", "names", "quiet_minutes", "follow_up") else None
    def forget(self): self.change("memory", "")
    def restart(self):
        """Start the model again with new settings. One start at a time: if one is under way, it starts over once it ends (hk-review: two models started, one leaked)."""
        with self.starting:
            if self.waking: self.again = True; return
            self.waking = True
        threading.Thread(target=self.begin, daemon=True).start()
    def quit(self): self.bar.put("quit", 0) if self.bar else self.end()
    def stop_listening(self):
        """Talk closes and the ear with it: nothing listens until Talk is opened again (or the next login, when it starts then)."""
        self.log("note", "stop listening: Talk and the ear close"); self.exit_code = 3; wake.knock(EAR_HOME, "stop"); self.quit()
    def at_login(self): return plat.ear_at_login()  # does the ear start at each login?
    def login(self, on):
        if not EAR.is_file(): return self.show("note", "Hekaton's ear is not here, so nothing can start at login.")
        r = subprocess.run([str(self.python()), str(EAR), "--at-login", "on" if on else "off"], capture_output=True, text=True, creationflags=QUIET)
        self.show("note", (r.stdout or r.stderr or "").strip().splitlines()[-1][:120] if (r.stdout or r.stderr) else "Done.")
    @staticmethod
    def python():
        py = Path(sys.executable); return py.with_name("python.exe") if py.name.lower() == "pythonw.exe" else py
    def wake_test(self, secs=30, more=()):
        """Settings: the ear's own listening on this microphone for 30 s, each look on the bar: what it read and whether it
        would wake. Nothing opens, nothing is sent, nothing is kept, and Talk does not act on what is said meanwhile."""
        if not EAR.is_file(): return self.show("note", "Hekaton's ear is not here, so the wake word cannot be tested.")
        if self.testing: return
        self.testing, was = True, self.muted; self.muted = True
        cmd = [str(self.python()), "-u", str(EAR), "--test", str(secs), "--names", ", ".join(wake.NAMES)] + (["--mic", self.cfg["mic"]] if self.cfg.get("mic") else []) + list(more)  # more: a recording, for tests
        def run():
            looks = woke = 0
            try:
                p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf-8", errors="replace", creationflags=QUIET); plat.tie(p)
                self.put("caption", (f'Wake test, {secs} s: say "hey {wake.NAMES[0]}" and a request, a few times. Nothing is kept.', ""))
                for line in p.stdout:
                    line = line.strip().split(" ", 1)[-1]  # without the time
                    if line.startswith("look") or line.startswith("heard its name"): looks += 1; woke += line.startswith("heard its name")
                    if line.startswith(("look", "heard its name", "would open", "no look", "no microphone", "stop")): self.put("caption", (line, f"{woke} of {looks} looks would wake it"))
                p.wait()
            except Exception as e: self.put("caption", (f"The wake test did not run: {str(e)[:80]}", ""))
            finally:
                self.muted, self.testing = was, False; self.heard_at = time.time()
                self.put("caption", (f"Wake test done: {woke} of {looks} looks would have woken it." if looks else "Wake test done: nothing was loud enough to look at. Speak up, or nearer the microphone.", ""))
        threading.Thread(target=run, daemon=True).start()
    def end(self):
        """The bar is gone already: everything Talk started ends, at the same time, in a few seconds at most. Its model, its hands and their bridges with them."""
        t0 = time.time(); busy = self.working; self.over = True; self.answer(False) if self.question else None
        if busy: self.pause("Talk, closing"); self.hekaton("resume")  # a rule Hekaton still runs must not go on clicking with nobody to watch it
        with self.gate: b, self.brain = self.brain, None
        left = self.crew.away()
        if b: c = threading.Thread(target=b.close, daemon=True); c.start(); left.append(c)
        [t.join(4) for t in left]; self.job(False); self.log("note", f"closed in {time.time() - t0:.1f} s")

    def begin(self, quiet=False):
        """quiet: started by the person's own words, so the bar keeps showing them instead of notes."""
        try: self.start(quiet)
        finally:
            with self.starting: self.waking, again, self.again = False, self.again, False
            if again: self.restart()

    def start(self, quiet):
        old, self.brain = self.brain, None; self.crew.away()
        if old: old.close()
        quiet or self.show("note", "Getting ready..."); hands = self.hands_spec; env = self.env()
        try: b = (brains.Local if self.cfg["brain"] == "local" else brains.Claude)(self.cfg, self.show, Path(self.a.work).resolve(), env, hands); b.ready.wait(60)
        except Exception as e: return self.show("note", f"Could not start the model: {str(e)[:80]}")
        self.brain = b; text, self.later = self.later, None
        if b.gone: why = (Path(self.a.work) / "err.txt").read_text(encoding="utf-8", errors="replace").strip().splitlines(); return self.show("note", f"The model did not start. {why[-1][:90] if why else 'Try Start over in the menu.'}")
        if text: return b.tell(text)
        quiet or self.show("note", "Listening" if not self.muted else "Ready"); self.log("note", f"ready. May touch: {self.cfg['apps'] or 'any app'}")


def through_ear(a):
    """A person opened Talk and Hekaton's ear is beside it: the ear opens Talk instead (it starts first if it does not run),
    so one of the two listens at a time and sleeping is the ear's job. Talk asleep held 1.9 GB and missed its name over game
    sound; the ear asleep costs 0.2% of one core and 26 MB. True when the ear took it. Windows: there the ear opens Talk."""
    if os.name != "nt" or len(sys.argv) > 1 or not EAR.is_file(): return False  # opened with options (a test, a first request, a setting): this start keeps them
    if a.from_ear or a.no_bar or a.fresh or a.wav or a.scene or a.no_mic or a.say or a.hands or a.record or a.at or a.film: return False
    if any(getattr(a, k) is not None for k in ("apps", "brain", "ear", "local_url", "instructions", "mic")): return False
    try: cfg = {**CFG, **json.loads((HOME / "settings.json").read_text(encoding="utf-8"))}
    except (OSError, ValueError): cfg = dict(CFG)
    if not cfg.get("wake", True) or not (Path(os.environ.get("LOCALAPPDATA", ".")) / "hekaton-talk" / "venv" / "ready").exists(): return False  # the ear opens Talk only on Talk's own Python
    if wake.knock(EAR_HOME, "open"): return True
    py = Path(sys.executable); py = py.with_name("pythonw.exe") if py.with_name("pythonw.exe").is_file() else py
    for flags in (0x01000000 | 0x8 | 0x200, 0x8 | 0x200):  # a process of its own that stays when this one ends (out of any job, where allowed)
        try: subprocess.Popen([str(py), str(EAR), "--open"], cwd=str(EAR.parent), creationflags=flags, close_fds=True); return True
        except OSError: continue
    return False


def folder(p):
    """An existing folder, as a full path, for options that name one: a stray word must not become a folder in the working directory."""
    f = Path(p).expanduser().resolve()
    if not f.is_dir(): raise argparse.ArgumentTypeError(f"no such folder: {p}")
    return str(f)


def main():
    if sys.argv[1:2] == ["--reader"]: return reader(sys.argv[2] if len(sys.argv) > 2 else "auto")
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--apps", help=f"programs it may touch, for example {plat.APPS_ARG}; empty means any"); p.add_argument("--brain", choices=[*brains.MODELS, "local"]); p.add_argument("--local-url", dest="local_url"); p.add_argument("--instructions", help="what it should always know or do")
    p.add_argument("--from-ear", action="store_true", help="opened by Hekaton's ear: close, rather than hide, when sent away or quiet"); p.add_argument("--say", help="the first request, said before Talk opened")
    p.add_argument("--mic"); p.add_argument("--ear", choices=["auto", "gpu", "cpu"], help="where speech is read"); p.add_argument("--pause", type=float, default=1.6, help="seconds of silence that mean you are done (0.7 after words like 'save it')")
    p.add_argument("--mode", default="live", choices=["live", "wait"], help="wait: start only when you have finished"); p.add_argument("--no-bar", action="store_true"); p.add_argument("--film", action="store_true", help="let screen recordings show the bar and the marks")
    t = p.add_argument_group("for tests"); t.add_argument("--wav"); t.add_argument("--scene"); t.add_argument("--at", help="x,y,scale of the bar"); t.add_argument("--browser", help="program and options the hands open pages with, split by |"); t.add_argument("--record", help="write what the bar shows to this file, for replay.py"); t.add_argument("--hands"); t.add_argument("--work", default=str(HOME / "work")); t.add_argument("--hold", type=float, default=0); t.add_argument("--hold-for", dest="hold_for", type=float, default=3); t.add_argument("--fresh", action="store_true", help="ignore and do not change saved settings"); t.add_argument("--no-mic", action="store_true"); t.add_argument("--notes", type=folder, help="read app notes from this folder instead (it must exist)")
    a = p.parse_args(); HOME.mkdir(parents=True, exist_ok=True); t0 = time.time(); plat.guard()
    if through_ear(a): return
    if sys.stdout is None: sys.stdout = sys.stderr = open(HOME / "talk.log", "w", encoding="utf-8", buffering=1)
    log = lambda k, s: print(f"{time.time() - t0:7.2f}  {k:6} {s}", flush=True); app = App(a, log); name = None
    if not a.no_bar:
        from bar import Bar, first, hotkey  # both come from plat: the one-Talk lock and the key
        if not a.fresh and not first(): return
        app.bar = Bar(app, a.film, a.at and [float(v) for v in a.at.split(",")], a.record); name = hotkey(app.toggle, app.cfg.get("key")); log("note", f"bar open, key: {name}")
    def work():
        if a.no_mic or a.wav or a.scene: app.begin()  # tests and recordings talk at once; a person starts the model by talking or typing
        else: app.show("note", "Getting ready...")
        app.opened_stopped()
        if a.say: app.show("heard", a.say); app.said(a.say)
        if a.no_mic: return
        app.hear = Reader(app.cfg["ear"], app.show); app.show("note", f"Listening. {name} hides me." if name else "Listening"); app.stopped and app.opened_stopped(); listen(a, app, app.show, lambda x: wake.rest(app.hear(x))); time.sleep(a.hold); app.quit()
    th = threading.Thread(target=work, daemon=True); th.start()
    try:
        if app.bar: app.bar.run()
        else: th.join()
    except KeyboardInterrupt: pass
    finally: app.end()
    plat.reap(); os._exit(app.exit_code)  # 3: Stop listening, so the ear that opened Talk ends too  # all is closed: leave now, so the microphone, the graphics card or Qt cannot hold the process at exit (Hekaton's ear waits for it to end)


if __name__ == "__main__": main()
