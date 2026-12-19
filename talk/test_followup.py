"""Talk takes words only with its name first once its follow-up time has passed, or while another program records: python test_followup.py

1. Words: "hey Hekaton, ...", "Hekaton, ..." and "okay Hekaton" are for Talk; a sentence that only mentions Hekaton is not.
2. When the name is needed: after the follow-up time (30 s by default, 0 never), never while a job runs or a question waits,
   always while another program records. A program that recorded from the start (a mixer such as Wave Link) does not count.
3. A dictation into another app (a Windows voice, made here and thrown away), 60 s after Talk's last turn: nothing goes to
   the model and the hands are never held.
4. "Hey Hekaton, open Spotify." at the same time: taken at once, Talk still open.
5. The same dictation while a job runs and another program records: no hold, nothing cut, nothing told.
6. Inside the follow-up time, "Open Spotify." with no name is taken as before.

No microphone, no screen, no model, no Hekaton."""
import subprocess, tempfile, threading, time, types, wave
from pathlib import Path
import numpy as np
import talk

RATE = talk.RATE
A = dict(apps=None, brain=None, ear=None, local_url=None, instructions=None, fresh=True, hands=None, hold_for=.6, wav="x", scene=None, mic=None, mode="live", pause=1.6, work=tempfile.mkdtemp())


class Brain:
    live, busy, gone = True, False, False
    def __init__(s): s.out, s.cut, s.ready = [], 0, threading.Event(); s.ready.set()
    def tell(s, t): s.out.append(t)
    def glance(s): pass
    def interrupt(s): s.cut += 1
    def close(s): pass


def new(busy=False, quiet_for=60.0, others=()):
    app = talk.App(types.SimpleNamespace(**A), lambda *x: None); app.brain = Brain(); app.brain.busy = busy
    app.held = []; app.send_hold = lambda ms: app.held.append((time.time(), ms)); app.hekaton = lambda *w: None
    app.cfg["pace"] = "fast"; app.active_at = time.time() - quiet_for
    app.mic_users, app.mic_base = (lambda: list(others)), set()  # nothing recorded before Talk began: whatever records now is another program
    return app


def spoken(text):
    """A Windows voice says text (16 kHz, for this test only; the file is deleted after)."""
    path = Path(tempfile.mkdtemp()) / "v.wav"
    ps = ("Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; "
          "$f = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo 16000, ([System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen), ([System.Speech.AudioFormat.AudioChannel]::Mono); "
          f"$s.SetOutputToWaveFile('{path}', $f); $s.Speak('{text}'); $s.Dispose()")
    subprocess.run(["powershell", "-NoProfile", "-Command", ps], check=True, capture_output=True)
    with wave.open(str(path)) as w: x = np.frombuffer(w.readframes(w.getnframes()), np.int16).astype(np.float32) / 32768
    path.unlink(); return x


def run(app, x, text):
    """Play x into Talk's own listening loop in real time, the reader reading text, with a second of room before and after."""
    rng = np.random.default_rng(5); x = np.concatenate([rng.normal(0, 0.001, RATE), x * 0.5, rng.normal(0, 0.001, 3 * RATE)]).astype(np.float32)
    f = Path(tempfile.mkdtemp()) / "in.wav"
    with wave.open(str(f), "wb") as w: w.setnchannels(1); w.setsampwidth(2); w.setframerate(RATE); w.writeframes((np.clip(x, -1, 1) * 32767).astype(np.int16).tobytes())
    app.a.wav = str(f); reads = []
    try: talk.listen(app.a, app, app.show, lambda audio: (reads.append(len(audio)), text)[1])
    finally: f.unlink()
    return len(reads)


# 1. words
for said, want in [("hey Hekaton, open spotify", True), ("Hekaton, open spotify", True), ("okay Hecaton what's up", True), ("uh hey hekaton", True),
                   ("Hekaton.", True), ("it can do the exact same thing as Hekaton right", False), ("open spotify", False), ("so the biggest problem is", False)]:
    assert talk.addressed(said) == want, (said, want)
assert talk.unnamed("Hey Hekaton, go on") == "go on" and talk.unnamed("Hekaton, go on.") == "go on." and talk.unnamed("go on") == "go on"
print("1. words pass")

# 2. when the name is needed
app = new(quiet_for=60); assert app.needs_name()
app = new(quiet_for=10); assert not app.needs_name()
app = new(quiet_for=60, busy=True); assert not app.needs_name(), "never while a job runs"
app = new(quiet_for=60); app.question = {"text": "?"}; assert not app.needs_name(), "never while a question waits"
app = new(quiet_for=600); app.cfg["follow_up"] = 0; assert not app.needs_name(), "follow_up 0: never by time"
app = new(quiet_for=0, busy=True, others=[r"C:\Program Files\Claude\claude.exe"]); assert app.needs_name(), "another program records: always"
steps = [([r"C:\Apps\Elgato.WaveLink.exe", r"C:\Apps\Discord.exe"], False),  # recording when Talk began: always on
         ([r"C:\Apps\Elgato.WaveLink.exe", r"C:\Apps\Discord.exe", r"C:\Apps\claude.exe"], True),  # dictation starts
         ([r"C:\Apps\Elgato.WaveLink.exe"], False),  # dictation and the call end
         ([r"C:\Apps\Elgato.WaveLink.exe", r"C:\Apps\Discord.exe"], True)]  # a program that stopped and starts again counts
app = new(quiet_for=0); now = [steps[0][0]]; app.mic_users = lambda: list(now[0]); app.mic_base = None  # Talk's own clock may read it too: it only ever sees "now"
for rec, want in steps:
    now[0] = rec; app.mic_read = 0; assert app.elsewhere() == want, (rec, want)
assert talk.ours(talk.sys.executable) and talk.ours(r"C:\Program Files\WindowsApps\Elgato.WaveLink_3.5\Elgato.WaveLink.exe") and not talk.ours(r"C:\Program Files\Claude\claude.exe")
print("2. when the name is needed passes: after 30 s of quiet, never during a job or a question, always while another program starts recording")

# 3. a dictation into another app, a minute after Talk's last turn
dictation = "The biggest problem with Skydive is that it costs so much, when it can do the exact same thing as Hekaton."
x = spoken(dictation)
app = new(quiet_for=60); n = run(app, x, dictation)
assert n >= 1 and not app.brain.out and not app.held, (n, app.brain.out, app.held)
print(f"3. a dictation a minute after Talk's last turn passes: read {n} times for the name, nothing went to the model, the hands were never held")

# 4. its name, at the same time
x = spoken("Hey Hekaton, open Spotify."); app = new(quiet_for=60); t = time.time(); run(app, x, "Hey Hekaton, open Spotify.")
told = [m for m in app.brain.out if "open Spotify" in m]
assert told and not app.asleep, app.brain.out
print(f"4. 'hey Hekaton, open Spotify' passes: taken, {len(app.brain.out)} messages to the model, Talk stayed open")

# 5. the dictation while a job runs and another program records
x = spoken(dictation); app = new(quiet_for=0, busy=True, others=[r"C:\Program Files\Claude\claude.exe"]); n = run(app, x, dictation)
assert n >= 1 and not app.held and app.brain.cut == 0 and not app.brain.out and not app.stopped, (app.held, app.brain.cut, app.brain.out)
print("5. a dictation over a running job while another program records passes: no hold, nothing cut, nothing told")

# 6. inside the follow-up time, no name needed
x = spoken("Open Spotify."); app = new(quiet_for=5); run(app, x, "Open Spotify.")
assert any("Open Spotify" in m for m in app.brain.out), app.brain.out
print("6. inside the follow-up time passes: 'open Spotify' taken with no name")
print("its name first: all pass")
