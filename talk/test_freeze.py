"""Hekaton's hands wait for the person's voice: python test_freeze.py [BENCH_DIR]

1. Words: "oh, actually wait", "okay hold up", "one sec" and the rest correct a running job; remarks do not.
2. A running job and a spoken "Oh, actually wait." (a Windows voice, made here and thrown away): the hands are held within
   0.3 s of the voice starting, the running steps are cut, and the hands are let go once it is quiet.
3. A cough while it works: held, then let go by itself about a second later, nothing cut.
4. With the bench recordings (ear/wakebench/build.py makes them in BENCH_DIR): 10 minutes of game sound coming out of
   the speakers starts no hold, and voices 10 dB over it are caught within 0.3 s.

No microphone, no screen, no model, no real Hekaton: the holds are written down, not sent."""
import json, os, subprocess, sys, tempfile, threading, time, types, wave
from pathlib import Path
import numpy as np
import talk

RATE, CHUNK = talk.RATE, talk.RATE // 10
A = dict(apps=None, brain=None, ear=None, local_url=None, instructions=None, fresh=True, hands=None, hold_for=.6, wav="x", scene=None, mic=None, mode="live", pause=1.6, work=tempfile.mkdtemp())


class Brain:
    live, busy, gone = True, True, False
    def __init__(s): s.out, s.cut, s.ready = [], 0, threading.Event(); s.ready.set()
    def tell(s, t): s.out.append(t)
    def glance(s): pass
    def interrupt(s): s.cut += 1
    def close(s): pass


def new(busy=True):
    app = talk.App(types.SimpleNamespace(**A), lambda *x: None); app.brain = Brain(); app.brain.busy = busy
    app.held = []; app.send_hold = lambda ms: app.held.append((time.time(), ms)); app.hekaton = lambda *w: None
    return app


def spoken(text, path):
    """A Windows voice says text into a 16 kHz wave file (for this test only; it is deleted after)."""
    ps = ("Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; "
          "$f = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo 16000, ([System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen), ([System.Speech.AudioFormat.AudioChannel]::Mono); "
          f"$s.SetOutputToWaveFile('{path}', $f); $s.Speak('{text}'); $s.Dispose()")
    subprocess.run(["powershell", "-NoProfile", "-Command", ps], check=True, capture_output=True)
    with wave.open(str(path)) as w: return np.frombuffer(w.readframes(w.getnframes()), np.int16).astype(np.float32) / 32768


def write(path, x):
    with wave.open(str(path), "wb") as w: w.setnchannels(1); w.setsampwidth(2); w.setframerate(RATE); w.writeframes((np.clip(x, -1, 1) * 32767).astype(np.int16).tobytes())


def run(app, x, texts):
    """Play x into Talk's own listening loop in real time, the reader answering with texts; returns when the sound starts."""
    f = Path(tempfile.mkdtemp()) / "in.wav"; write(f, x); app.a.wav = str(f); start = []
    real = talk.playback
    def timed(path, q): start.append(time.time()); real(path, q)
    talk.playback = timed; it = iter(texts); last = [""]
    def hear(audio): last[0] = next(it, last[0]); return last[0]
    try: talk.listen(app.a, app, app.show, hear)
    finally: talk.playback = real; f.unlink()
    return start[0] + 1.0  # playback puts a second of silence first


def first_sound(x, level=0.01):
    n = len(x) // 160; e = np.sqrt((x[:n * 160].reshape(n, 160) ** 2).mean(1))
    return int(np.argmax(e > level)) * 160 / RATE


# 1. the words
for said, want in [("oh actually wait", "turn"), ("uh wait", "turn"), ("okay hold up", "turn"), ("hold up", "turn"), ("whoa", "turn"),
                   ("not yet", "turn"), ("dont", "turn"), ("one sec", "turn"), ("never mind", "turn"), ("so well hang on a second", "turn"),
                   ("hey hey hey back up", "turn"), ("um scratch that", "turn"), ("no wait", "turn"), ("oh stop", "stop"), ("okay stop that", "stop"),
                   ("i dont know", None), ("dont stop", None), ("nice", None), ("open the next one", None), ("stop listening", None),
                   ("can you play the strike card on the left", None)]:
    got = talk.interrupting(talk.norm(said)); assert got == want, (said, got, want)
assert talk.instruction(talk.norm("use all of my cards")) and talk.instruction(talk.norm("open spotify"))
assert not talk.instruction(talk.norm("oh no")) and not talk.instruction(talk.norm("nice one")) and not talk.instruction(talk.norm("and the second one"))
assert talk.command(talk.norm("open spotify")) and talk.command(talk.norm("um scroll down")) and not talk.command(talk.norm("I think we should open the file later today"))
assert {p: talk.brains.PACES[p]["settle"] for p in talk.brains.PACES} == {"careful": 1.0, "normal": 0.7, "fast": 0.5}
print("1. words pass")

# 2. a running job and "Oh, actually wait."
tmp = Path(tempfile.mkdtemp()); voice = spoken("Oh, actually wait.", tmp / "v.wav"); (tmp / "v.wav").unlink()
rng = np.random.default_rng(3); room = lambda n: rng.normal(0, 0.001, n).astype(np.float32)
x = np.concatenate([room(3 * RATE), voice * 0.5, room(3 * RATE)]) + 0
at = 3 + first_sound(voice * 0.5)
app = new(); app.cfg["pace"] = "fast"; t0 = run(app, x, ["Oh, actually wait."])
holds = [(t - t0 - at, ms) for t, ms in app.held]
first = holds[0][0] if holds else None
assert first is not None and -0.05 <= first <= 0.3, f"the hands were held {first} s after the voice started: {holds}"
assert app.brain.cut == 1, f"the running steps were cut {app.brain.cut} times"
assert holds[-1][1] is None, "the hands were let go at the end"
print(f"2. 'oh, actually wait' passes: held {first * 1000:.0f} ms after the voice started (the tenth of a second it is heard in), steps cut, let go {holds[-1][0] - holds[0][0]:.1f} s later")

# 3. a cough while it works: held, let go by itself, nothing cut
t = np.arange(int(0.3 * RATE)) / RATE
cough = (rng.normal(0, 1, len(t)) * np.exp(-t / 0.08) * 0.25).astype(np.float32)
x = np.concatenate([room(3 * RATE), cough, room(3 * RATE)])
app = new(); app.cfg["pace"] = "fast"; t0 = run(app, x, [""])
holds = [(round(t - t0 - 3, 2), ms) for t, ms in app.held]
assert holds and holds[0][1] == talk.HOLD_MS and holds[-1][1] is None, f"held and let go: {holds}"
let_go = holds[-1][0]
assert let_go <= 0.3 + 0.5 + 0.35 and app.brain.cut == 0 and not app.stopped, (holds, app.brain.cut)
print(f"3. a cough passes: held at {holds[0][0]:.2f} s, let go at {let_go:.2f} s after it began, nothing cut")

# 4. game sound from the speakers, from the bench
bench = Path(sys.argv[1]) if len(sys.argv) > 1 else None
if not (bench and (bench / "N_game.wav").is_file()): print("4. skipped: give the bench folder (ear/wakebench/build.py) to run it"); sys.exit(0)
def read(name, mins):
    with wave.open(str(bench / f"{name}.wav")) as w: return np.frombuffer(w.readframes(min(w.getnframes(), int(mins * 60 * RATE))), np.int16).astype(np.float32) / 32768
out = read("N_game", 10)
echo = np.exp(-np.arange(int(0.15 * RATE)) / (0.04 * RATE)).astype(np.float32); echo /= echo.sum()
d = int(0.015 * RATE); m = np.concatenate([np.zeros(d, np.float32), out[:-d]]); mic = np.convolve(m, echo)[:len(out)] * 0.7 + m * 0.3 + room(len(out))
peaks = np.abs(out[:len(out) // CHUNK * CHUNK].reshape(-1, CHUNK)).max(1)
def hands(x, meter):
    """Talk's gate and hold over x a tenth of a second at a time, the speaker meter reading the game as it plays (or none).
    Returns when each hold began and, for each tenth, whether the hands were held."""
    app = new(); app.cfg["pace"] = "fast"; onset = talk.Onset(None); onset.ratio = 3.0 if meter else 4.0; began, held = [], []
    for i in range(len(x) // CHUNK):
        onset.peak = peaks[i] if meter else 0.0; c = x[i * CHUNK:(i + 1) * CHUNK]; was = app.frozen
        app.voice(onset(float(np.sqrt(np.mean(c ** 2)))), now=1000 + (i + 1) / 10)
        if app.frozen and not was: began.append(app.frozen - 1000)
        held.append(bool(app.frozen))
    return began, held
with_meter, _ = hands(mic, True); without, _ = hands(mic, False)
q = read("P_quiet", 30); lab = json.load(open(bench / "P_quiet.json"))["pos"][::6][:30]
act = lambda z: np.sqrt(np.mean(z[np.abs(z) > np.percentile(np.abs(z), 50)] ** 2))
x, ats, at = mic.copy(), [], 5 * RATE
for l in lab:
    y = q[l["start"] - 1600:l["end"] + 1600]; y = y * act(mic) * 10 ** 0.5 / max(act(y), 1e-9)
    if at + len(y) >= len(x): break
    x[at:at + len(y)] += y; ats.append((at + 1600) / RATE); at += len(y) + 12 * RATE
_, held = hands(x, True)
caught = sum(held[min(len(held) - 1, int((s + 0.3) * 10))] for s in ats)  # held by the end of the tenth that holds s + 0.3 s
print(f"4. game sound, 10 min: {len(with_meter)} holds with the speaker meter, {len(without)} without it; voices 10 dB over it held within 0.3 s: {caught} of {len(ats)}")
assert len(with_meter) <= 2, f"game sound held the hands {len(with_meter)} times in 10 minutes"
assert caught >= 0.6 * len(ats), f"only {caught} of {len(ats)} voices held the hands in time"
print("hands wait for the voice: all pass")
