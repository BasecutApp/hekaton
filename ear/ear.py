"""Hekaton's ear: any AI app that drives Hekaton can hear you. Windows.

  Start-Ear.cmd                     listens on the default microphone
  Start-Ear.cmd --mic "Headset"     another microphone
  python ear.py --wav a.wav b.wav   reads recordings instead of the microphone (for tests)

It starts asleep and can stay on all day: say "hey Hekaton" to wake it (a rising chime), and "go
away" or "ignore me" to put it back to sleep (a falling chime). It also falls asleep after 5 quiet
minutes. Asleep, it only listens for its name, and nothing said is sent anywhere, except a lone
"stop", which always pauses Hekaton. --awake keeps it awake from the start.

With Hekaton Talk beside it (talk\\talk.py), the wake word opens Talk instead, with the rest of the
sentence as your first request, and Ctrl+Alt+Space (Talk's key setting) opens it too. Talk then listens until you send
it away; the ear waits and takes over again when Talk closes.

Without Talk, what you say is turned into words on this computer (Whisper) and sent to the Hekaton
daemon on this computer. Hekaton gives the words to whichever AI app is driving it: a running call
stops when you start talking, and its reply carries what you said. "stop" pauses Hekaton, as
Shift+Esc does; "go on" resumes it. The sound is never saved or sent anywhere.

What stays on is small: the microphone and a loudness check. The speech readers run in their own
processes, started when they are needed and ended when they are not, so their memory (on the
graphics card too) is given back whole.
"""
import argparse
import collections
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

from wake import HINT, KEY, chord, dismissed, is_stop, may_dismiss, rest, wake  # noqa: E402

RATE = 16000
CHUNK = RATE // 10  # 100 ms
MAC = sys.platform == "darwin"
QUIET = 0x08000000 if os.name == "nt" else 0  # no console window for helper programs (Windows only)
HERE = Path(__file__).resolve().parent
# where Hekaton keeps its own files: %LOCALAPPDATA% on Windows, ~/Library/Application Support on a Mac
DATA = Path.home() / "Library" / "Application Support" if MAC else Path(os.environ.get("LOCALAPPDATA", "."))
HOME = DATA / "hekaton-ear"
QUICK_IDLE = 60  # seconds without speech before the quick reader's process ends


def trim():
    """Hands the sleeping ear's memory pages back to Windows (they come back when it next reads).
    A Mac does that by itself."""
    if os.name != "nt":
        return
    try:
        import ctypes
        k32, psapi = ctypes.windll.kernel32, ctypes.windll.psapi
        k32.GetCurrentProcess.restype = ctypes.c_void_p
        psapi.EmptyWorkingSet.argtypes = [ctypes.c_void_p]
        psapi.EmptyWorkingSet(k32.GetCurrentProcess())
    except Exception:
        pass


# ---------------------------------------------------------------- starting at login

RUN_KEY = r"Software\Microsoft\Windows\CurrentVersion\Run"
RUN_NAME = "Hekaton ear"
PLIST = Path.home() / "Library" / "LaunchAgents" / "com.basecut.hekaton-ear.plist"


def login_command():
    """This ear, on the Python it runs on now, without a console window on Windows."""
    py = Path(sys.executable)
    if os.name == "nt" and py.with_name("pythonw.exe").is_file():
        py = py.with_name("pythonw.exe")
    return [str(py), str(HERE / "ear.py")]


def at_login(on, mac=MAC, run_key=RUN_KEY, plist=PLIST, home=None):
    """Start the ear at each login, or stop doing so. Only for this user: a Run entry on Windows,
    a LaunchAgent on a Mac. The choice is kept, so the ear never adds itself back after an off."""
    home = Path(home or HOME)
    home.mkdir(parents=True, exist_ok=True)
    (home / "login.json").write_text(json.dumps({"at_login": bool(on)}), encoding="utf-8")
    cmd = login_command()
    if mac:
        plist = Path(plist)
        if not on:
            plist.unlink(missing_ok=True)
            return "The ear no longer starts at login."
        plist.parent.mkdir(parents=True, exist_ok=True)
        args = "".join(f"<string>{a}</string>" for a in cmd)
        plist.write_text(
            '<?xml version="1.0" encoding="UTF-8"?>\n'
            '<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n'
            f'<plist version="1.0"><dict><key>Label</key><string>{plist.stem}</string>'
            f"<key>ProgramArguments</key><array>{args}</array>"
            "<key>RunAtLoad</key><true/></dict></plist>\n", encoding="utf-8")
        return "The ear starts at each login (turn off: start-ear.sh --at-login off)."
    import winreg
    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, run_key) as k:
        if on:
            winreg.SetValueEx(k, RUN_NAME, 0, winreg.REG_SZ, subprocess.list2cmdline(cmd))
        else:
            try:
                winreg.DeleteValue(k, RUN_NAME)
            except FileNotFoundError:
                pass
    return ("The ear starts at each login (turn off: Start-Ear.cmd --at-login off)." if on
            else "The ear no longer starts at login.")


def login_wanted(state, home=None):
    """Yes in Hekaton's setup ("listen for hey Hekaton"), and no earlier on or off for login."""
    if (Path(home or HOME) / "login.json").exists():
        return False
    try:
        return json.loads((Path(state) / "config.json").read_text(encoding="utf-8")).get("voice") is True
    except (OSError, ValueError, AttributeError):
        return False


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
                log(f"Hekaton is not running ({e.__class__.__name__}); still listening")
            self.down = True
            return ""
        self.down = False
        return answer


# ---------------------------------------------------------------- the readers, each in its own process

class Reader:
    """Turns sound into words, inside a reader process. "quick" is the small reader on the
    processor; "auto" uses the graphics card when it has room."""

    def __init__(self, where, threads):
        self.model, self.device, self.name, self.threads = None, "cpu", "", threads
        if where in ("quick", "cpu") or (where == "auto" and self.room() < 2500):
            self.load("base", "cpu", "int8")
        else:
            self.load("large-v3-turbo", "cuda", "int8_float16")
        self(np.zeros(RATE, np.float32))  # the first read is slow: do it before anyone talks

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
            self.model = WhisperModel(name, device=device, compute_type=kind, cpu_threads=self.threads)
            self.device, self.name = device, name
        except Exception:
            if device == "cpu":
                raise
            self.load("base", "cpu", "int8")

    def __call__(self, audio, hint=False, most=None):
        for _ in range(2):
            try:
                parts, _info = self.model.transcribe(
                    audio[-28 * RATE:], language="en", beam_size=1, without_timestamps=True,
                    condition_on_previous_text=False, vad_filter=False,
                    initial_prompt=HINT if hint else None, max_new_tokens=most)
                return " ".join(p.text.strip() for p in parts if p.no_speech_prob < 0.6).strip()
            except RuntimeError:  # the card can fill up mid-sentence (a local model loads)
                if self.device == "cpu":
                    raise
                self.load("base", "cpu", "int8")
        return ""


def serve(where, threads):
    """The reader process: one JSON line {"n": samples, "hint": bool, "max": tokens} and then n
    float32 samples in, one JSON line {"text": ...} out, until its input closes."""
    out = sys.stdout.buffer

    def say(msg):
        out.write(json.dumps(msg).encode() + b"\n")
        out.flush()

    try:
        r = Reader(where, threads)
    except Exception as e:
        return say({"error": str(e)[:200]})
    say({"ready": True, "device": r.device, "name": r.name})
    inp = sys.stdin.buffer
    while True:
        head = inp.readline()
        if not head:
            return
        q = json.loads(head)
        x = np.frombuffer(inp.read(4 * q["n"]), np.float32)
        say({"text": r(x, q.get("hint", False), q.get("max"))})


def within(read, secs):
    """read() if it answers within secs, else None."""
    box = queue.Queue(1)
    threading.Thread(target=lambda: box.put(read()), daemon=True).start()
    try:
        return box.get(timeout=secs)
    except queue.Empty:
        return None


def kill_tree(p):
    """Ends p and what it started (a venv's python.exe is a launcher: the reader is its child)."""
    if os.name == "nt":
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], capture_output=True, creationflags=QUIET)
    else:
        p.kill()


class Child:
    """A reader in its own process: started when needed, ended to give all its memory back
    (unloading a model inside one process keeps about 1 GB, some of it on the graphics card)."""

    READ = 90  # seconds for one read: a few are normal, more means the reader hangs

    def __init__(self, where, threads):
        self.where, self.threads = where, threads
        self.p, self.ready, self.failed, self.used = None, threading.Event(), None, 0.0
        self.lock = threading.Lock()

    def running(self):
        return self.p is not None and self.p.poll() is None

    def start(self):
        """Starts the process if it is not running; does not wait for it."""
        if self.running():
            return
        self.ready.clear()
        self.failed, self.used = None, time.time()
        self.p = subprocess.Popen([sys.executable, "-u", str(HERE / "ear.py"), "--serve", self.where, str(self.threads)],
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                  creationflags=QUIET)
        threading.Thread(target=self._hello, args=(self.p,), daemon=True).start()

    def _hello(self, p):
        line = p.stdout.readline()
        msg = json.loads(line) if line else {"error": "the reader ended while starting"}
        self.failed = msg.get("error")
        if not self.failed:
            log(f"reading speech with {msg['name']} on the {'graphics card' if msg['device'] == 'cuda' else 'processor'}")
        self.ready.set()

    def ready_now(self):
        return self.running() and self.ready.is_set() and not self.failed

    def __call__(self, audio, hint=False, most=None):
        self.start()
        if not self.ready.wait(90) or self.failed:
            raise RuntimeError(self.failed or "the reader did not start")
        x = np.ascontiguousarray(audio, np.float32)
        with self.lock:
            try:
                self.p.stdin.write(json.dumps({"n": len(x), "hint": hint, "max": most}).encode() + b"\n" + x.tobytes())
                self.p.stdin.flush()
                line = within(self.p.stdout.readline, self.READ)
            except (OSError, AttributeError) as e:
                raise RuntimeError(f"the reader ended ({e.__class__.__name__})")
            if line is None:  # a hung reader must not freeze the ear while hello() says it listens (hk-review 17)
                self.close(hard=True)
                raise RuntimeError(f"the reader gave no answer in {self.READ} s")
        if not line:
            raise RuntimeError("the reader ended")
        self.used = time.time()
        return json.loads(line).get("text", "")

    def close(self, hard=False):
        p, self.p = self.p, None
        if p is None:
            return
        try:
            if hard:
                raise TimeoutError
            p.stdin.close()
            p.wait(3)
        except Exception:
            kill_tree(p)


# ---------------------------------------------------------------- sound in, sound out

def chime(kind, on):
    """A soft rising chime when the ear wakes, a falling one when it sleeps."""
    if not on:
        return
    try:
        import winsound
    except ImportError:  # a Mac
        winsound = None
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
    if winsound:
        winsound.PlaySound(str(path), winsound.SND_FILENAME | winsound.SND_ASYNC | winsound.SND_NODEFAULT)
    elif MAC:
        subprocess.Popen(["/usr/bin/afplay", str(path)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


class Sieve:
    """Between the microphone and the ear. While the ear sleeps and the room is quiet, each piece of
    sound is weighed here and dropped, so the ear's own thread does not wake ten times a second; the
    first loud piece goes through with the few before it, so the first word is whole."""

    def __init__(self, out):
        self.out, self.floor, self.back, self.open = out, 0.004, collections.deque(maxlen=4), True

    def put(self, c):
        if self.open or c is None or isinstance(c, str):
            self.out.put(c)
            return
        loud = float(np.sqrt(np.mean(c ** 2))) if len(c) else 0.0
        self.floor = 0.95 * self.floor + 0.05 * min(loud, 0.02)
        if loud > max(0.008, self.floor * 3):
            self.open = True
            for b in self.back:
                self.out.put(b)
            self.back.clear()
            self.out.put(c)
        else:
            self.back.append(c)


class Mic:
    """The microphone, in 100 ms pieces at 16 kHz. Closed while Talk has it."""

    def __init__(self, name, out):
        self.name, self.out, self.stream = name, out, None

    def open(self):
        import sounddevice as sd
        rate = int(sd.query_devices(self.name or None, "input")["default_samplerate"])
        grid = np.arange(CHUNK) * rate / RATE

        def heard(data, frames, t, status):
            x = data[:, 0]
            self.out.put(np.interp(grid, np.arange(len(x)), x).astype(np.float32))

        self.stream = sd.InputStream(device=self.name or None, channels=1, samplerate=rate, blocksize=rate // 10,
                                     dtype="float32", callback=heard)
        self.stream.start()

    def close(self):
        s, self.stream = self.stream, None
        if s is not None:
            s.stop()
            s.close()


def recording(paths, out):
    """16 kHz mono wavs, fed one after another at the speed they were spoken, with silence around.
    Read a piece at a time, so a long one costs no memory."""
    def pieces():
        for _ in range(10):
            yield np.zeros(CHUNK, np.float32)
        for path in paths:
            with wave.open(str(path)) as w:
                if w.getframerate() != RATE or w.getnchannels() != 1:
                    raise SystemExit(f"{path}: needs 16 kHz mono")
                while True:
                    b = w.readframes(CHUNK)
                    if not b:
                        break
                    yield np.frombuffer(b, np.int16).astype(np.float32) / 32768
            for _ in range(30):
                yield np.zeros(CHUNK, np.float32)

    start, n = time.time(), 0
    for x in pieces():
        time.sleep(max(0.0, start + n / RATE - time.time()))
        out.put(x)
        n += len(x)
    out.put(None)


def talk_key():
    """The key Talk shows and hides itself with: Talk's saved setting, else Ctrl+Alt+Space."""
    try:
        saved = json.loads((DATA / "hekaton-talk" / "settings.json").read_text(encoding="utf-8")).get("key")
    except (OSError, ValueError, AttributeError):
        saved = None
    return chord(saved) or chord(KEY)


class Key:
    """Talk's key (Ctrl+Alt+Space unless changed) while Talk is closed opens it. Talk holds the key
    itself while it runs."""

    def __init__(self, press):
        self.press, self.tid, self.up = press, None, threading.Event()
        self.mods, self.code, self.name = talk_key()
        threading.Thread(target=self.run, daemon=True).start()
        self.up.wait(2)

    def run(self):
        import ctypes
        from ctypes import wintypes
        u, k = ctypes.windll.user32, ctypes.windll.kernel32
        self.tid = k.GetCurrentThreadId()
        held = bool(u.RegisterHotKey(None, 1, self.mods | 0x4000, self.code))
        if not held:
            log(f"{self.name} is taken by another program; the wake word still works")
        self.up.set()
        m = wintypes.MSG()
        while u.GetMessageW(ctypes.byref(m), None, 0, 0) > 0:
            if m.message == 0x312:
                self.press()
            elif m.message == 0x8001 and held:
                held = not u.UnregisterHotKey(None, 1)
            elif m.message == 0x8002 and not held:
                held = bool(u.RegisterHotKey(None, 1, self.mods | 0x4000, self.code))

    def _post(self, msg):
        if self.tid:
            import ctypes
            ctypes.windll.user32.PostThreadMessageW(self.tid, msg, 0, 0)

    def release(self):
        self._post(0x8001)
        time.sleep(0.05)

    def take(self):
        self._post(0x8002)


def letters(text):
    return sum(c.isalpha() for c in text)


def talk_script(choice):
    """Talk's talk.py and the Python it runs on: its own, set up by talk\\Start-Talking.cmd."""
    if choice == "off" or os.name != "nt":  # Talk is Windows only so far; on a Mac the ear talks to the AI app
        return None
    path = HERE.parent / "talk" / "talk.py" if choice == "auto" else Path(choice)
    if not path.is_file():
        return None
    venv = Path(os.environ.get("LOCALAPPDATA", ".")) / "hekaton-talk" / "venv"
    if (venv / "ready").exists():
        return path, venv / "Scripts" / "pythonw.exe"
    if choice != "auto":  # named on purpose, as in tests: this Python
        pyw = Path(sys.executable).with_name("pythonw.exe")
        return path, pyw if pyw.is_file() else Path(sys.executable)
    log("Hekaton Talk is here but not set up: open talk\\Start-Talking.cmd once to use it with the ear")
    return None


# ---------------------------------------------------------------- the ear

class Ear:
    """Cuts sound into sentences. Asleep, only the start of each sentence is read, for the name.
    Awake (no Talk), a sentence's words so far go to Hekaton about twice a second while it is said
    (the first of them stops a running call), and the whole of it when it ends."""

    def __init__(self, a, daemon, chunks, sieve, mic):
        self.a, self.daemon, self.chunks, self.sieve, self.mic = a, daemon, chunks, sieve, mic
        self.sound = not a.wav and not a.no_sound
        self.talk, self.talk_python = talk_script(a.talk) or (None, None)
        self.quick = Child("quick", 4)
        self.big = Child(a.reader, 8)
        self.awake, self.talking_to_talk, self.spoke, self.key = False, None, time.time(), None
        if self.talk and not a.wav:
            self.key = Key(lambda: chunks.put("key"))
        if a.awake and not self.talk:
            self.wake_up()
        else:
            self.fall_asleep("starting", quiet=True)

    # --- states

    def wake_up(self):
        self.sieve.open = True
        self.big.start()  # loads while the person goes on; the quick reader covers until it is ready
        self.quick.start()
        self.awake, self.spoke = True, time.time()
        self.daemon.send("ready")
        chime("wake", self.sound)
        log("awake: listening. \"Go away\" or \"ignore me\" puts it back to sleep.")

    def fall_asleep(self, why, quiet=False):
        self.awake = False
        self.big.close()
        self.daemon.send("bye")  # nothing is listening for the AI app now
        if not quiet:
            chime("sleep", self.sound)
        log(f"asleep ({why}): say \"hey Hekaton\" to wake it")
        trim()

    def open_talk(self, first):
        """Talk takes over: it gets the microphone, the key and the first request."""
        if self.talking_to_talk is not None:
            return
        if self.mic:
            self.mic.close()
        if self.key:
            self.key.release()
        self.quick.close()
        cmd = [str(self.talk_python), str(self.talk), "--from-ear"] + (["--say", first] if first else [])
        p = subprocess.Popen(cmd, cwd=str(self.talk.parent), creationflags=QUIET)
        self.talking_to_talk = p
        chime("wake", self.sound)
        log("Talk is open" + (f" with: {first}" if first else ""))
        threading.Thread(target=lambda: (p.wait(), self.chunks.put("talk closed")), daemon=True).start()

    def talk_closed(self):
        self.talking_to_talk = None
        if self.mic:
            self.mic.open()
        if self.key:
            self.key.take()
        log("Talk closed: asleep, say \"hey Hekaton\" to open it")
        trim()

    def hear(self, reader, audio, **k):
        """What a reader makes of the sound; nothing when its process failed (it starts again next time)."""
        try:
            return reader(audio, **k)
        except Exception as e:
            log(f"the speech reader failed ({str(e)[:80]})")
            reader.close()
            return ""

    def read(self, audio):
        if self.big.ready_now():
            if self.quick.running():
                self.quick.close()
            return rest(self.hear(self.big, audio))
        return rest(self.hear(self.quick, audio))

    # --- the loop

    def run(self):
        keep, talking, quiet, floor, last, sent, looked, opening = [], False, 0.0, 0.004, 0.0, "", False, False
        pause = self.a.pause
        while True:
            try:  # asleep with no reader running, nothing needs a clock: wait for sound
                c = self.chunks.get(timeout=5 if self.awake or self.quick.running() else None)
            except queue.Empty:
                self.tick()
                continue
            if c is None:
                return
            if isinstance(c, str):  # "key" or "talk closed"
                if c == "key" and self.talk:
                    self.open_talk("")
                elif c == "talk closed":
                    self.talk_closed()
                keep, talking = [], False
                continue
            if self.talking_to_talk is not None:  # recordings go on while Talk listens
                continue
            loud = float(np.sqrt(np.mean(c ** 2))) if len(c) else 0.0
            if not talking:
                floor = 0.95 * floor + 0.05 * min(loud, 0.02)
            voiced = loud > max(0.008, floor * 3)
            keep.append(c)
            quiet = 0.0 if voiced else quiet + len(c) / RATE
            if not talking:
                keep = keep[-4:]  # a little sound from before, so the first word is whole
                if voiced:
                    talking, last, sent, looked, opening = True, 0.0, "", False, False
                    if not self.awake:
                        self.quick.start()  # starts while the sentence is said
                else:
                    self.tick()
                    if not self.awake:
                        self.sieve.open = False  # quiet and asleep: the sieve weighs the sound from here
                continue
            audio = np.concatenate(keep)
            ended = quiet >= pause or len(audio) > 25 * RATE
            if not self.awake:
                if not looked and (quiet >= 0.5 or len(audio) >= 3 * RATE or ended):
                    looked = True
                    heard = self.hear(self.quick, audio[:3 * RATE], hint=True, most=24)
                    if wake(heard)[0]:
                        if self.talk:
                            opening = True  # Talk opens when the sentence ends, with the rest of it
                        else:
                            self.wake_up()  # and this same sentence goes on, awake
                    elif is_stop(heard) and quiet >= 0.5:
                        log(f"stop -> {self.daemon.send('done', 'stop')}")
                if opening and ended:
                    first = rest(self.hear(self.quick, audio))
                    keep, talking = [], False
                    self.open_talk("" if dismissed(first) else first)
                    continue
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
            elif self.chunks.empty() and time.time() - last > 0.5 and len(audio) > 0.6 * RATE:
                last = time.time()
                now = self.read(audio)
                if letters(now) >= 2 and now != sent and not (not self.a.awake and may_dismiss(now)):
                    sent = now
                    self.daemon.send("words", now)

    def tick(self):
        """Clocks: asleep after quiet minutes; the quick reader's process ends after a quiet minute."""
        if self.awake and not self.a.awake and time.time() - self.spoke > self.a.awake_minutes * 60:
            self.fall_asleep(f"{self.a.awake_minutes:g} quiet minutes")
        elif not self.awake and self.quick.running() and time.time() - self.quick.used > QUICK_IDLE:
            self.quick.close()
            trim()

    def close(self):
        self.quick.close()
        self.big.close()


def main():
    if len(sys.argv) == 4 and sys.argv[1] == "--serve":
        return serve(sys.argv[2], int(sys.argv[3]))
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--mic", help="part of the microphone's name; the default microphone if left out")
    p.add_argument("--wav", nargs="+", help="read these recordings instead of the microphone")
    p.add_argument("--port", type=int, default=int(os.environ.get("HEKATON_PORT", "47811")))
    p.add_argument("--state", default=str(DATA / "hekaton"),
                   help="Hekaton's folder, where the daemon keeps its token")
    p.add_argument("--reader", choices=["auto", "gpu", "cpu"], default="auto")
    p.add_argument("--pause", type=float, default=1.2, help="seconds of silence that end a sentence")
    p.add_argument("--awake", action="store_true", help="no wake word: listen from the start, never sleep (not with Talk)")
    p.add_argument("--awake-minutes", type=float, default=5, help="quiet minutes before it falls asleep")
    p.add_argument("--talk", default="auto", help="Hekaton Talk's talk.py to open at the wake word; "
                   "auto finds it beside the ear, off never opens it")
    p.add_argument("--no-sound", action="store_true", help="no chimes")
    p.add_argument("--at-login", choices=["on", "off"], help="start the ear at each login, or stop that, then exit")
    a = p.parse_args()
    if a.at_login:
        print(at_login(a.at_login == "on"))
        return
    if sys.stdout is None:  # started at login without a console
        HOME.mkdir(parents=True, exist_ok=True)
        sys.stdout = sys.stderr = open(HOME / "ear.log", "w", encoding="utf-8", buffering=1)
    if not a.wav and login_wanted(a.state):
        log(at_login(True))
    daemon = Daemon(a.port, a.state)
    chunks = queue.Queue()
    sieve = Sieve(chunks)
    mic = None
    if a.wav:
        threading.Thread(target=recording, args=(a.wav, sieve), daemon=True).start()
    else:
        mic = Mic(a.mic, sieve)
        mic.open()
    ear = Ear(a, daemon, chunks, sieve, mic)

    def hello():
        while True:
            time.sleep(30)
            if ear.awake:
                daemon.send("ready")

    threading.Thread(target=hello, daemon=True).start()
    log("listening. Ctrl+C here stops the ear.")
    try:
        ear.run()
    except KeyboardInterrupt:
        pass
    finally:
        ear.close()
        daemon.send("bye")


if __name__ == "__main__":
    main()
