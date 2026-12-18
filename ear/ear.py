"""Hekaton's ear: any AI app that drives Hekaton can hear you. Windows.

  Start-Ear.cmd                     listens on the default microphone
  Start-Ear.cmd --mic "Headset"     another microphone
  python ear.py --wav a.wav b.wav   reads recordings instead of the microphone (for tests)

It starts asleep: say "hey Hekaton" to wake it (a rising chime), and "go away" or "ignore me" to
put it back to sleep (a falling chime). It also falls asleep after 5 quiet minutes. Asleep, only a
tiny speech reader on the processor listens for the name, and nothing said is sent anywhere,
except a lone "stop", which always pauses Hekaton. --awake keeps it awake from the start.

Awake, what you say is turned into words on this computer (Whisper) and sent to the Hekaton daemon
on this computer. The sound is never saved or sent anywhere. Hekaton gives the words to whichever
AI app is driving it: a running call stops when you start talking, and its reply carries what you
said. "stop" pauses Hekaton, as Shift+Esc does; "go on" resumes it.
"""
import argparse
import gc
import json
import os
import queue
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request
import wave
from pathlib import Path

os.environ.setdefault("OPENBLAS_NUM_THREADS", "1")  # numpy's maths threads hold 740 MB the ear never needs
import numpy as np  # noqa: E402

from wake import Spotter, dismissed, is_stop, may_dismiss, rest, trim, wake

RATE = 16000
CHUNK = RATE // 10  # 100 ms
QUIET = 0x08000000  # no console window for helper programs
HOME = Path(os.environ.get("LOCALAPPDATA", ".")) / "hekaton-ear"


def log(line):
    print(time.strftime("%H:%M:%S"), line, flush=True)


class Daemon:
    """The Hekaton daemon on this computer. The token is read again for every event: the daemon
    writes a new one each time it starts."""

    def __init__(self, port, state):
        self.url = f"http://127.0.0.1:{port}/voice"
        self.token_file = Path(state) / "token"
        self.down = False

    def send(self, event, text=""):
        try:
            token = self.token_file.read_text().strip()
            body = json.dumps({"event": event, "text": text}).encode()
            req = urllib.request.Request(self.url, data=body, method="POST", headers={
                "X-Hekaton-Token": token, "Content-Type": "application/json"})
            with urllib.request.urlopen(req, timeout=3) as r:
                answer = json.loads(r.read() or b"{}").get("result", "")
        except urllib.error.HTTPError as e:
            answer = f"refused ({e.code}): {e.read()[:160].decode(errors='replace')}"
        except OSError as e:
            if not self.down:
                log(f"Hekaton is not running yet ({e.__class__.__name__}); still listening")
            self.down = True
            return ""
        self.down = False
        return answer


class Reader:
    """Turns sound into words. Uses the graphics card when it has room, else the processor."""

    def __init__(self, where):
        self.model, self.device = None, "cpu"
        if where == "cpu" or (where == "auto" and self.room() < 2500):
            self.load("base", "cpu", "int8")
        else:
            self.load("large-v3-turbo", "cuda", "int8_float16")
        self(np.zeros(RATE, np.float32))  # the first read is slow: do it before anyone talks

    def close(self):
        """Gives the memory back (on the graphics card too) while the ear sleeps."""
        self.model = None
        gc.collect()

    @staticmethod
    def room():
        try:
            out = subprocess.run(["nvidia-smi", "--query-gpu=memory.free", "--format=csv,noheader,nounits"],
                                 capture_output=True, text=True, creationflags=QUIET).stdout
            return int(out.split()[0])
        except Exception:
            return 0

    def load(self, name, device, kind):
        if device == "cuda":  # where the card's maths files can live
            for d in [Path(os.environ.get("LOCALAPPDATA", ".")) / "hekaton-talk" / "cuda",
                      *Path(sys.prefix).glob("Lib/site-packages/nvidia/*/bin")]:
                if d.is_dir():
                    os.add_dll_directory(str(d))
                    os.environ["PATH"] = f"{d};{os.environ['PATH']}"
        from faster_whisper import WhisperModel
        try:
            self.model = WhisperModel(name, device=device, compute_type=kind, cpu_threads=8)
            self.device = device
            log(f"reading speech with {name} on the {'graphics card' if device == 'cuda' else 'processor'}")
        except Exception as e:
            if device == "cpu":
                raise
            log(f"graphics card not usable ({str(e)[:60]}); using the processor")
            self.load("base", "cpu", "int8")

    def __call__(self, audio):
        for _ in range(2):
            try:
                parts, _info = self.model.transcribe(
                    audio[-28 * RATE:], language="en", beam_size=1, without_timestamps=True,
                    condition_on_previous_text=False, vad_filter=False)
                return " ".join(p.text.strip() for p in parts if p.no_speech_prob < 0.6).strip()
            except RuntimeError as e:  # the card can fill up mid-sentence (a local model loads)
                if self.device == "cpu":
                    raise
                log(f"graphics card full ({str(e)[:60]}); using the processor")
                self.load("base", "cpu", "int8")
        return ""


def chime(kind, on):
    """A soft rising chime when the ear wakes, a falling one when it sleeps."""
    if not on:
        return
    import winsound
    path = HOME / f"{kind}.wav"
    if not path.exists():
        HOME.mkdir(parents=True, exist_ok=True)
        notes = (660, 880) if kind == "wake" else (880, 587)
        t = np.arange(int(0.11 * 22050)) / 22050
        fade = np.minimum(1, np.minimum(t, t[::-1]) / 0.015)
        x = np.concatenate([0.18 * np.sin(2 * np.pi * f * t) * fade for f in notes])
        with wave.open(str(path), "wb") as w:
            w.setnchannels(1)
            w.setsampwidth(2)
            w.setframerate(22050)
            w.writeframes((x * 32767).astype(np.int16).tobytes())
    winsound.PlaySound(str(path), winsound.SND_FILENAME | winsound.SND_ASYNC | winsound.SND_NODEFAULT)


def microphone(name, out):
    import sounddevice as sd
    rate = int(sd.query_devices(name or None, "input")["default_samplerate"])
    grid = np.arange(CHUNK) * rate / RATE

    def heard(data, frames, t, status):
        x = data[:, 0]
        out.put(np.interp(grid, np.arange(len(x)), x).astype(np.float32))

    with sd.InputStream(device=name or None, channels=1, samplerate=rate, blocksize=rate // 10,
                        dtype="float32", callback=heard):
        threading.Event().wait()


def recording(paths, out):
    """16 kHz mono wavs, fed one after another at the speed they were spoken, with silence around."""
    x = [np.zeros(RATE, np.float32)]
    for path in paths:
        w = wave.open(str(path))
        if w.getframerate() != RATE or w.getnchannels() != 1:
            raise SystemExit(f"{path}: needs 16 kHz mono")
        x += [np.frombuffer(w.readframes(w.getnframes()), np.int16).astype(np.float32) / 32768,
              np.zeros(3 * RATE, np.float32)]
    x = np.concatenate(x)
    start = time.time()
    for i in range(0, len(x), CHUNK):
        time.sleep(max(0.0, start + i / RATE - time.time()))
        out.put(x[i:i + CHUNK])
    out.put(None)


def letters(text):
    return sum(c.isalpha() for c in text)


class Ear:
    """Cuts sound into sentences. Awake, a sentence's words so far go to Hekaton about twice a
    second while it is said (the first of them stops a running call), and the whole of it when it
    ends. Asleep, only the start of each sentence is read, for the name."""

    def __init__(self, a, daemon):
        self.a, self.daemon = a, daemon
        self.sound = not a.wav and not a.no_sound
        self.reader, self.spotter, self.awake = None, None, False
        self.spoke = time.time()
        if a.awake:
            self.wake_up()
        else:
            self.fall_asleep("starting", quiet=True)

    def wake_up(self):
        if self.reader is None or self.reader.model is None:
            self.reader = Reader(self.a.reader)
        self.awake, self.spoke = True, time.time()
        self.daemon.send("ready")
        chime("wake", self.sound)
        log("awake: listening. \"Go away\" or \"ignore me\" puts it back to sleep.")

    def fall_asleep(self, why, quiet=False):
        self.awake = False
        if self.reader is not None:
            self.reader.close()
        if self.spotter is None:
            self.spotter = Spotter()
        self.daemon.send("bye")  # nothing is listening for the AI app now
        if not quiet:
            chime("sleep", self.sound)
        log(f"asleep ({why}): say \"hey Hekaton\" to wake it")
        trim()

    def read(self, audio):
        return rest(self.reader(audio))

    def run(self, chunks):
        keep, talking, quiet, floor, last, sent, looked = [], False, 0.0, 0.004, 0.0, "", False
        pause = self.a.pause
        while True:
            c = chunks.get()
            if c is None:
                return
            loud = float(np.sqrt(np.mean(c ** 2))) if len(c) else 0.0
            if not talking:
                floor = 0.95 * floor + 0.05 * min(loud, 0.02)
            voiced = loud > max(0.008, floor * 3)
            keep.append(c)
            quiet = 0.0 if voiced else quiet + len(c) / RATE
            if not talking:
                keep = keep[-4:]  # a little sound from before, so the first word is whole
                if voiced:
                    talking, last, sent, looked = True, 0.0, "", False
                elif self.awake and not self.a.awake and time.time() - self.spoke > self.a.awake_minutes * 60:
                    self.fall_asleep(f"{self.a.awake_minutes:g} quiet minutes")
                continue
            audio = np.concatenate(keep)
            ended = quiet >= pause or len(audio) > 25 * RATE
            if not self.awake:
                if not looked and (quiet >= 0.5 or len(audio) >= 3 * RATE or ended):
                    looked = True
                    heard = self.spotter(audio)
                    if wake(heard)[0]:
                        self.wake_up()  # and this same sentence goes on, awake
                    elif is_stop(heard) and quiet >= 0.5:
                        log(f"stop -> {self.daemon.send('done', 'stop')}")
                    if not self.awake:
                        trim()
                if not self.awake:
                    if ended:
                        keep, talking = [], False
                    continue
            if ended:
                text = self.read(audio)
                keep, talking, self.spoke = [], False, time.time()
                if not self.a.awake and dismissed(text):
                    if sent:
                        self.daemon.send("cancel")
                    self.fall_asleep("asked")
                elif letters(text) >= 2:
                    log(f"said: {text}  -> {self.daemon.send('done', text)}")
                elif sent:
                    self.daemon.send("cancel")
            elif chunks.empty() and time.time() - last > 0.5 and len(audio) > 0.6 * RATE:
                last = time.time()
                now = self.read(audio)
                if letters(now) >= 2 and now != sent and not (not self.a.awake and may_dismiss(now)):
                    sent = now
                    self.daemon.send("words", now)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--mic", help="part of the microphone's name; the default microphone if left out")
    p.add_argument("--wav", nargs="+", help="read these recordings instead of the microphone")
    p.add_argument("--port", type=int, default=int(os.environ.get("HEKATON_PORT", "47811")))
    p.add_argument("--state", default=str(Path(os.environ.get("LOCALAPPDATA", ".")) / "hekaton"),
                   help="Hekaton's folder, where the daemon keeps its token")
    p.add_argument("--reader", choices=["auto", "gpu", "cpu"], default="auto")
    p.add_argument("--pause", type=float, default=1.2, help="seconds of silence that end a sentence")
    p.add_argument("--awake", action="store_true", help="no wake word: listen from the start, never sleep")
    p.add_argument("--awake-minutes", type=float, default=5, help="quiet minutes before it falls asleep")
    p.add_argument("--no-sound", action="store_true", help="no chimes")
    a = p.parse_args()
    daemon = Daemon(a.port, a.state)
    ear = Ear(a, daemon)
    chunks = queue.Queue()
    source = threading.Thread(target=(lambda: recording(a.wav, chunks)) if a.wav else (lambda: microphone(a.mic, chunks)),
                              daemon=True)
    source.start()

    def hello():
        while True:
            time.sleep(30)
            if ear.awake:
                daemon.send("ready")

    threading.Thread(target=hello, daemon=True).start()
    log("listening. Ctrl+C here stops the ear.")
    try:
        ear.run(chunks)
    except KeyboardInterrupt:
        pass
    finally:
        daemon.send("bye")


if __name__ == "__main__":
    main()
