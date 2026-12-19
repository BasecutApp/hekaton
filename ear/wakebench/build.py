"""Builds the wake test set: Windows voices say the lines in texts.py, mixed over room noise, music,
TV-like talk, podcast-like talk and game sound. Writes 16 kHz mono wavs plus a labels file for each.

    python build.py OUT_DIR [--music FOLDER_OF_MP3S] [--hours-talk 3]
"""
import argparse, glob, json, os, random, subprocess, sys, wave
from pathlib import Path
import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import texts as T

RATE = 16000
VOICES = ["David", "Zira", "Mark", "DavidM", "ZiraM"]
RATES = ["slow", "medium", "fast"]
PITCHES = ["low", "medium", "high"]
SPEECH = 10 ** (-26 / 20)  # speech level, about a person a metre from a laptop microphone


def db(x):
    return 10 ** (x / 20)


def rms(x):
    return float(np.sqrt(np.mean(x.astype(np.float64) ** 2))) if len(x) else 0.0


def active_rms(x):
    """Level of the spoken part only (pauses left out)."""
    n = len(x) // 320 * 320
    if n == 0:
        return rms(x)
    fr = np.sqrt(np.mean(x[:n].reshape(-1, 320).astype(np.float64) ** 2, axis=1))
    top = fr.max()
    return float(np.sqrt(np.mean(fr[fr > top * 0.1] ** 2))) if top > 0 else 0.0


def load(path):
    with wave.open(str(path)) as w:
        x = np.frombuffer(w.readframes(w.getnframes()), np.int16).astype(np.float32) / 32768
        if w.getframerate() != RATE:
            x = resample(x, RATE / w.getframerate())
    return trim(x)


def trim(x, gate=0.003):
    idx = np.nonzero(np.abs(x) > gate)[0]
    return x[max(0, idx[0] - 800): idx[-1] + 800] if len(idx) else x


def resample(x, f):
    n = int(len(x) * f)
    return np.interp(np.arange(n) / f, np.arange(len(x)), x).astype(np.float32)


def save(path, x):
    y = np.clip(x, -1, 1)
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1); w.setsampwidth(2); w.setframerate(RATE)
        w.writeframes((y * 32767).astype(np.int16).tobytes())


def fftconv(x, h):
    n = 1 << int(np.ceil(np.log2(len(x) + len(h))))
    return np.fft.irfft(np.fft.rfft(x, n) * np.fft.rfft(h, n), n)[:len(x)].astype(np.float32)


def reverb(x, rng, rt=None, wet=None):
    rt = rt or rng.uniform(0.2, 0.6)
    wet = wet if wet is not None else rng.uniform(0.15, 0.4)
    t = np.arange(int(rt * RATE)) / RATE
    ir = rng.standard_normal(len(t)).astype(np.float32) * np.exp(-6.9 * t / rt).astype(np.float32)
    ir[:int(0.01 * RATE)] *= np.linspace(0, 1, int(0.01 * RATE))  # first reflections arrive a little late
    y = fftconv(x, ir)
    y *= rms(x) / max(rms(y), 1e-9)
    return (x + wet * y).astype(np.float32)


def band(x, lo, hi):
    X = np.fft.rfft(x)
    f = np.fft.rfftfreq(len(x), 1 / RATE)
    X[(f < lo) | (f > hi)] = 0
    return np.fft.irfft(X, len(x)).astype(np.float32)


def pink(n, rng):
    X = np.fft.rfft(rng.standard_normal(n))
    f = np.fft.rfftfreq(n, 1 / RATE)
    X /= np.sqrt(np.maximum(f, 20))
    y = np.fft.irfft(X, n).astype(np.float32)
    return y / max(rms(y), 1e-9)


def room(n, rng, level=-60):
    """Microphone hiss, a fan and mains hum."""
    t = np.arange(n) / RATE
    fan = band(rng.standard_normal(n).astype(np.float32), 60, 900)
    fan /= max(rms(fan), 1e-9)
    hum = np.sin(2 * np.pi * 60 * t) + 0.4 * np.sin(2 * np.pi * 120 * t)
    x = pink(n, rng) + rng.uniform(0.3, 1.5) * fan + rng.uniform(0, 0.3) * hum.astype(np.float32)
    return (x / max(rms(x), 1e-9) * db(level)).astype(np.float32)


# --- game sounds, made here
def shot(rng):
    n = int(rng.uniform(0.12, 0.3) * RATE)
    t = np.arange(n) / RATE
    x = rng.standard_normal(n).astype(np.float32) * np.exp(-t / rng.uniform(0.02, 0.06)).astype(np.float32)
    x += 0.6 * np.sin(2 * np.pi * rng.uniform(60, 110) * t).astype(np.float32) * np.exp(-t / 0.05).astype(np.float32)
    return x


def burst(rng):
    k, gap = rng.integers(2, 9), rng.uniform(0.07, 0.13)
    out = np.zeros(int((k * gap + 0.4) * RATE), np.float32)
    for i in range(k):
        s = shot(rng); a = int(i * gap * RATE)
        out[a:a + len(s)] += s[:len(out) - a]
    return out


def boom(rng):
    n = int(rng.uniform(1.0, 2.5) * RATE)
    t = np.arange(n) / RATE
    x = band(rng.standard_normal(n).astype(np.float32), 20, 700) * np.exp(-t / rng.uniform(0.3, 0.7)).astype(np.float32)
    return 3 * x / max(np.abs(x).max(), 1e-9)


def steps(rng):
    n = int(rng.uniform(1.5, 4) * RATE)
    out = np.zeros(n, np.float32)
    for a in range(0, n - 1600, int(rng.uniform(0.28, 0.45) * RATE)):
        c = band(rng.standard_normal(1600).astype(np.float32), 100, 3000) * np.exp(-np.arange(1600) / 200).astype(np.float32)
        out[a:a + 1600] += 0.3 * c
    return out


def beep(rng):
    t = np.arange(int(0.12 * RATE)) / RATE
    return (0.2 * np.sin(2 * np.pi * rng.choice([660, 880, 1320]) * t)).astype(np.float32)


class Lines:
    """Spoken lines: speaks them once with the PC's voices and keeps the wavs."""

    def __init__(self, out):
        self.dir = Path(out) / "voice"
        self.dir.mkdir(parents=True, exist_ok=True)
        self.jobs, self.meta = [], {}

    def want(self, key, text, voice, rate, pitch):
        p = self.dir / f"{key}.wav"
        self.meta[key] = dict(text=text, voice=voice, rate=rate, pitch=pitch, path=str(p))
        if not p.exists():
            self.jobs.append(dict(text=text, voice=voice, rate=rate, pitch=pitch, out=str(p)))
        return key

    def speak(self):
        if not self.jobs:
            return
        for i in range(0, len(self.jobs), 400):
            jf = self.dir / "jobs.json"
            json.dump(self.jobs[i:i + 400], open(jf, "w", encoding="utf-8"))
            subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(HERE / "gen_tts.ps1"),
                            "-Jobs", str(jf)], check=True)
            print(f"spoke {min(i + 400, len(self.jobs))}/{len(self.jobs)}", flush=True)
        self.jobs = []

    def get(self, key):
        return load(self.meta[key]["path"])


def music_bank(folder, out):
    cache = Path(out) / "music.npy"
    if cache.exists():
        return np.load(cache)
    parts = []
    for f in sorted(glob.glob(os.path.join(folder, "*.mp3")) + glob.glob(os.path.join(folder, "*.wav"))):
        raw = subprocess.run(["ffmpeg", "-v", "error", "-i", f, "-ac", "1", "-ar", str(RATE), "-f", "s16le", "-"],
                             capture_output=True, check=True).stdout
        parts.append(trim(np.frombuffer(raw, np.int16).astype(np.float32) / 32768))
    x = np.concatenate(parts) if parts else pink(RATE * 600, np.random.default_rng(3))
    np.save(cache, x)
    return x


def music(bank, n, rng):
    a = int(rng.integers(0, max(1, len(bank) - n)))
    x = np.resize(bank[a:], n) if len(bank) - a < n else bank[a:a + n]
    return (x / max(active_rms(x), 1e-9)).astype(np.float32)


class Track:
    """A stream being laid out: speech and sounds placed at sample positions."""

    def __init__(self, n):
        self.x = np.zeros(n, np.float32)

    def add(self, at, y, gain=1.0):
        a = max(0, at); b = min(len(self.x), at + len(y))
        if b > a:
            self.x[a:b] += gain * y[a - at:b - at]


def talk_track(lines, keys, n, rng, gaps=(0.4, 2.5), tv=False, level=SPEECH):
    """Lines one after another, as in a conversation; returns the track and how long it ran."""
    tr, at = Track(n), int(rng.uniform(0.5, 2) * RATE)
    while at < n:
        k = keys[int(rng.integers(len(keys)))]
        y = lines.get(k)
        if tv:
            y = band(reverb(y, rng, rt=rng.uniform(0.3, 0.7)), 150, 6000)
        tr.add(at, y, level * db(rng.uniform(-4, 4)) / max(active_rms(y), 1e-9))
        at += len(y) + int(rng.uniform(*gaps) * RATE)
    return tr.x


def game_track(lines, gkeys, bank, n, rng):
    x = 0.35 * music(bank, n, rng)
    at = 0
    while at < n:
        at += int(rng.uniform(0.5, 4) * RATE)
        kind = rng.choice(["burst", "shot", "boom", "steps", "beep", "line", "line"])
        y = dict(burst=burst, shot=shot, boom=boom, steps=steps, beep=beep).get(kind, lambda r: None)(rng)
        if kind == "line":
            y = lines.get(gkeys[int(rng.integers(len(gkeys)))])
            y = band(y, 200, 7000) * (1.0 / max(active_rms(y), 1e-9))
        if at >= n:
            break
        a, b = at, min(n, at + len(y))
        x[a:b] += 0.6 * y[:b - a]
    return x.astype(np.float32)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("out")
    p.add_argument("--music", default="")
    p.add_argument("--hours-talk", type=float, default=3)
    p.add_argument("--seed", type=int, default=1)
    a = p.parse_args()
    out = Path(a.out); out.mkdir(parents=True, exist_ok=True)
    rng = np.random.default_rng(a.seed)
    L = Lines(out)

    pos = [L.want(f"pos{i:02d}_{v}_{r}_{pi}", t, v, r, pi)
           for i, t in enumerate(T.POSITIVE) for v in VOICES for r in RATES for pi in PITCHES]
    hard = [L.want(f"hard{i:02d}_{v}_{j}", t, v, RATES[j], PITCHES[(i + j) % 3])
            for i, t in enumerate(T.HARD) for v in VOICES for j in range(3)]
    dis = [L.want(f"dis{i:02d}_{v}_{j}", t, v, RATES[j], PITCHES[(i + 2 * j) % 3])
           for i, t in enumerate(T.DISMISS) for v in VOICES for j in range(3)]
    nod = [L.want(f"nod{i:02d}_{v}_{j}", t, v, RATES[j], PITCHES[(i + j) % 3])
           for i, t in enumerate(T.NOT_DISMISS) for v in VOICES for j in range(2)]
    chat = [L.want(f"chat{i:03d}_{v}", t, v, RATES[(i + k) % 3], PITCHES[(i * 2 + k) % 3])
            for i, t in enumerate(T.CHAT) for k, v in enumerate(VOICES)]
    game = [L.want(f"game{i:02d}_{v}", t, v, RATES[(i + k) % 3], PITCHES[(i + k) % 3])
            for i, t in enumerate(T.GAME) for k, v in enumerate(VOICES)]
    prose = json.load(open(HERE / "prose.json"))
    paras, i = [], 0
    while i < len(prose) and len(paras) < int(a.hours_talk * 3600 / 22 * 1.6):
        k = int(rng.integers(2, 5))
        v, r, pi = VOICES[len(paras) % 5], RATES[int(rng.integers(3))], PITCHES[int(rng.integers(3))]
        paras.append(L.want(f"para{len(paras):04d}", " ".join(prose[i:i + k]), v, r, pi))
        i += k
    print(f"{len(L.jobs)} lines to speak", flush=True)
    L.speak()
    json.dump(L.meta, open(out / "lines.json", "w"), indent=0)
    bank = music_bank(a.music, out) if a.music else pink(RATE * 900, rng)

    def write(name, x, labels):
        save(out / f"{name}.wav", x)
        json.dump(labels, open(out / f"{name}.json", "w"))
        print(f"{name}: {len(x) / RATE / 60:.1f} min, {len(labels.get('pos', []))} wakes", flush=True)

    # 1. Wakes alone in a quiet room, one after another (some with an echoey room, some pitched up or down).
    have = lambda name: (out / f"{name}.json").exists()
    order = list(pos); rng.shuffle(order)
    segs, labels, at = [], [], 0
    for k in (order if not have("P_quiet") else []):
        y = L.get(k)
        if rng.random() < 0.33:
            y = resample(y, rng.uniform(0.94, 1.06))
        if rng.random() < 0.5:
            y = reverb(y, rng)
        y = y * SPEECH * db(rng.uniform(-6, 6)) / max(active_rms(y), 1e-9)
        gap = np.zeros(int(rng.uniform(3, 5) * RATE), np.float32)
        labels.append(dict(start=at + len(gap), end=at + len(gap) + len(y), key=k, text=L.meta[k]["text"]))
        segs += [gap, y]; at += len(gap) + len(y)
    if segs:
        x = np.concatenate(segs + [np.zeros(3 * RATE, np.float32)])
        write("P_quiet", x + room(len(x), rng), dict(pos=labels))

    # 2. Wakes said over something else playing, at 10, 5 and 0 dB above it.
    talkish = paras + chat
    for bg in ["room", "music", "tv", "podcast", "game"]:
        for snr in [10, 5, 0]:
            if have(f"P_{bg}_{snr}"):
                continue
            n = int(11 * 60 * RATE)
            if bg == "room":
                b = room(n, rng, level=-40)
            elif bg == "music":
                b = music(bank, n, rng)
            elif bg == "tv":
                b = talk_track(L, talkish, n, rng, gaps=(0.1, 0.8), tv=True) + 0.2 * SPEECH * music(bank, n, rng)
            elif bg == "podcast":
                b = talk_track(L, talkish, n, rng, gaps=(0.1, 0.6))
            else:
                b = game_track(L, game, bank, n, rng)
            b = b / max(active_rms(b), 1e-9) * SPEECH * db(-snr)
            tr, labels, at = Track(n), [], int(8 * RATE)
            while at < n - 10 * RATE:
                k = pos[int(rng.integers(len(pos)))]
                y = L.get(k)
                y = y * SPEECH * db(rng.uniform(-2, 2)) / max(active_rms(y), 1e-9)
                tr.add(at, y)
                labels.append(dict(start=at, end=at + len(y), key=k, text=L.meta[k]["text"]))
                at += len(y) + int(rng.uniform(10, 18) * RATE)
            write(f"P_{bg}_{snr}", tr.x + b + room(n, rng), dict(pos=labels, bg=bg, snr=snr))

    # 3. Sound-alikes and dismissals, alone in a quiet room.
    for name, keys in [("N_hard", hard), ("D_dismiss", dis), ("D_keep", nod)]:
        if have(name):
            continue
        segs, labels, at = [], [], 0
        for k in keys:
            y = L.get(k)
            y = y * SPEECH * db(rng.uniform(-4, 4)) / max(active_rms(y), 1e-9)
            gap = np.zeros(int(rng.uniform(3, 4) * RATE), np.float32)
            labels.append(dict(start=at + len(gap), end=at + len(gap) + len(y), key=k, text=L.meta[k]["text"]))
            segs += [gap, y]; at += len(gap) + len(y)
        x = np.concatenate(segs + [np.zeros(3 * RATE, np.float32)])
        write(name, x + room(len(x), rng), dict(clips=labels))

    # 4. Long stretches with no wake word.
    hours = dict(talk=a.hours_talk, podcast=1, tv=1, game=1, music=0.5, room=0.5)
    for bg, h in hours.items():
        if have(f"N_{bg}"):
            continue
        w = wave.open(str(out / f"N_{bg}.wav"), "wb")
        w.setnchannels(1); w.setsampwidth(2); w.setframerate(RATE)
        for _ in range(int(round(h * 6))):  # ten minutes at a time
            x = block(bg, L, paras, chat, talkish, game, bank, rng)
            w.writeframes((np.clip(x, -1, 1) * 32767).astype(np.int16).tobytes())
        w.close()
        json.dump(dict(hours=h), open(out / f"N_{bg}.json", "w"))
        print(f"N_{bg}: {h:g} h", flush=True)


def block(bg, L, paras, chat, talkish, game, bank, rng):
    if True:
        n = int(600 * RATE)
        if bg == "talk":
            mix = paras + chat[: len(chat)]  # every line said once in a while
            x = talk_track(L, mix, n, rng, gaps=(0.4, 2.5))
            x = x + room(n, rng)
        elif bg == "podcast":
            x = talk_track(L, talkish, n, rng, gaps=(0.1, 0.6)) + 0.1 * SPEECH * music(bank, n, rng) + room(n, rng)
        elif bg == "tv":
            x = talk_track(L, talkish, n, rng, gaps=(0.1, 0.8), tv=True) + 0.25 * SPEECH * music(bank, n, rng) + room(n, rng)
        elif bg == "game":
            x = game_track(L, game, bank, n, rng)
            x = x / max(active_rms(x), 1e-9) * SPEECH + room(n, rng)
        elif bg == "music":
            x = SPEECH * music(bank, n, rng) + room(n, rng)
        else:
            x = room(n, rng, level=-45)
            for at in range(0, n, int(20 * RATE)):  # a door, a cough of noise, a chair
                y = band(rng.standard_normal(int(0.3 * RATE)).astype(np.float32), 80, 4000) * 0.05
                x[at:at + len(y)] += y[:len(x) - at]
        return x.astype(np.float32)


if __name__ == "__main__":
    main()
