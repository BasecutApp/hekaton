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
import secrets
import socket
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request
import wave
from pathlib import Path

os.environ.setdefault("OPENBLAS_NUM_THREADS", "1")  # numpy's maths threads hold 740 MB the ear never needs
os.environ.setdefault("CT2_USE_MKL", "0")  # Intel's maths library keeps a 1 GB packed copy of the reader; no faster
os.environ.setdefault("KMP_BLOCKTIME", "0")  # the reader's threads sleep after a read instead of spinning (0.8 s of CPU)
import numpy as np  # noqa: E402

import wake as rules  # noqa: E402  the names in use and their hints live here (a setting)
from wake import DOOR, KEY, after_end, after_name, alone, chord, dismissed, echoed, find, is_stop, knock, leads, may_dismiss, once, rest, wake, words  # noqa: E402

RATE = 16000
CHUNK = RATE // 10  # 100 ms
SHORT, SHORT_PAD = 8 * RATE, 3 * RATE  # looks this long or shorter are read with 3 s of quiet, not 30
MAC = sys.platform == "darwin"
QUIET = 0x08000000 if os.name == "nt" else 0  # no console window for helper programs (Windows only)
HERE = Path(__file__).resolve().parent
# where Hekaton keeps its own files: %LOCALAPPDATA% on Windows, ~/Library/Application Support on a Mac
DATA = Path.home() / "Library" / "Application Support" if MAC else Path(os.environ.get("LOCALAPPDATA", "."))
HOME = DATA / "hekaton-ear"
QUICK_IDLE = 60  # quiet seconds before the quick reader's process ends (over a TV it stays: a start costs 0.6 s)
GATE, HEAD_GATE = 2.5, 2.0  # see Room.louder; a sentence's first look needs less
GONE = 1.4  # over sound that goes on, a voice this little louder than it has stopped
LOOK, HOP = 3 * RATE, 2 * RATE  # the sleeping ear reads 3 seconds at a time, a new look every 2 s of long sound
OPEN_BY = 8 * RATE  # with sound going on behind the person, Talk opens this long after the name at most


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
        if self.device == "cuda":
            self(np.zeros(RATE, np.float32))  # the card's first read is slow: do it before anyone talks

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

    def __call__(self, audio, hint=False, most=None, whole=False):
        prompt = (rules.HINT if hint is True else hint) or None
        if most and not whole and len(audio) <= SHORT:
            return self.short(audio, prompt, most)
        for _ in range(2):
            try:
                parts, _info = self.model.transcribe(
                    audio[-28 * RATE:], language="en", beam_size=1, without_timestamps=True,
                    condition_on_previous_text=False, vad_filter=False,
                    initial_prompt=prompt, max_new_tokens=most)
                return " ".join(p.text.strip() for p in parts if p.no_speech_prob < 0.6).strip()
            except RuntimeError:  # the card can fill up mid-sentence (a local model loads)
                if self.device == "cpu":
                    raise
                self.load("base", "cpu", "int8")
        return ""

    def short(self, audio, prompt, most):
        """A few seconds read as they are. The reader pads all it reads to 30 s, the length it learned
        on, and most of a read's work goes there; a look at 3 s with 1 s of quiet after it reads the
        name nearly as well (test bench: 169 of 240 wakes against 176, with the check below) for a
        fifth of the work."""
        from faster_whisper.tokenizer import Tokenizer
        from faster_whisper.transcribe import get_suppressed_tokens
        m = self.model
        if getattr(self, "tok", None) is None:
            self.tok = Tokenizer(m.hf_tokenizer, m.model.is_multilingual, task="transcribe", language="en")
            self.quiet = get_suppressed_tokens(self.tok, [-1])
        t = self.tok
        x = np.concatenate([np.asarray(audio, np.float32), np.zeros(SHORT_PAD, np.float32)])
        feats = m.feature_extractor(x)[:, :len(x) // 160]
        ask = ([t.sot_prev] + t.encode(" " + prompt.strip())[-200:] if prompt else []) + t.sot_sequence + [t.no_timestamps]
        r = m.model.generate(m.encode(feats), [ask], beam_size=1, max_length=len(ask) + most, suppress_blank=True,
                             suppress_tokens=self.quiet, return_no_speech_prob=True)[0]
        if r.no_speech_prob >= 0.6:
            return ""
        return t.decode([i for i in r.sequences_ids[0] if i < t.eot]).strip()


def serve(where, threads):
    """The reader process: one JSON line {"n": samples, "hint": bool or words, "max": tokens, "whole": bool} and then n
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
        say({"text": r(x, q.get("hint", False), q.get("max"), q.get("whole", False))})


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

    def __call__(self, audio, hint=False, most=None, whole=False):
        self.start()
        if not self.ready.wait(90) or self.failed:
            raise RuntimeError(self.failed or "the reader did not start")
        x = np.ascontiguousarray(audio, np.float32)
        with self.lock:
            try:
                self.p.stdin.write(json.dumps({"n": len(x), "hint": hint, "max": most, "whole": whole}).encode() + b"\n" + x.tobytes())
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


class Room:
    """How loud the room is with nobody talking: the quieter fifth of the last ten seconds. Speech
    is sound twice that loud, so talk 6 dB over a fan, music or a TV still counts as talk."""

    def __init__(self):
        self.past = collections.deque(maxlen=100)
        self.long = collections.deque(maxlen=300)  # 30 s
        self.said = collections.deque(maxlen=LOOK // CHUNK)

    def voiced(self, loud):
        self.past.append(loud)
        self.long.append(loud)
        self.said.append(loud > max(0.006, sorted(self.past)[len(self.past) // 5] * 2))
        return self.said[-1]

    def skipped(self, louds):
        """Pieces the sieve dropped as quiet: they are the sound before the next sentence. Without them
        the room remembered mostly speech, and the next "hey Hekaton" seemed no louder than it."""
        for loud in louds:
            self.past.append(loud)
            self.long.append(loud)
            self.said.append(False)

    def spoke(self, n):
        """Tenths of a second of talk in the last n samples. "Hey Hekaton" has at least 4; a door, a
        cough or a cup set down has fewer (an hour of room sound: 178 looks without this, 0 with)."""
        return sum(list(self.said)[-(n // CHUNK):])

    def louder(self, n):
        """How many times louder the loudest half second of the last n samples is than the middle
        loudness of the 30 s before them. With the gates below, an hour of nonstop TV gets 124 looks
        instead of 1,675, and a quiet room loses 3 of 924 wakes (test bench); a voice that is not
        clearly louder than the TV or music is lost."""
        p, k = list(self.long), max(n // CHUNK, 5)  # at least the last half second
        if len(p) < k + 20:
            return GATE  # too little sound before it to tell
        before = sorted(p[:-k])[(len(p) - k) // 2]
        top = max(sum(p[i:i + 5]) / 5 for i in range(len(p) - k, len(p) - 4))
        return top / max(before, 0.002)


class Sieve:
    """Between the microphone and the ear. While the ear sleeps and the room is quiet, each piece of
    sound is weighed here and dropped, so the ear's own thread does not wake ten times a second; the
    first loud piece goes through with the few before it, so the first word is whole."""

    def __init__(self, out):
        self.out, self.room, self.back, self.open = out, Room(), collections.deque(maxlen=4), True
        self.dropped = collections.deque(maxlen=300)  # how loud the dropped pieces were, the last 30 s

    def put(self, c):
        if self.open or c is None or isinstance(c, str):
            self.out.put(c)
            return
        loud = float(np.sqrt(np.mean(c ** 2))) if len(c) else 0.0
        if self.room.voiced(loud):
            self.open = True
            if self.dropped:
                self.out.put(("quiet", list(self.dropped)))
                self.dropped.clear()
            for b, _ in self.back:
                self.out.put(b)
            self.back.clear()
            self.out.put(c)
        else:
            if len(self.back) == self.back.maxlen:
                self.dropped.append(self.back[0][1])
            self.back.append((c, loud))


class Mic:
    """The microphone, in 100 ms pieces at 16 kHz. Closed while Talk has it."""

    def __init__(self, name, out):
        self.name, self.out, self.stream = name, out, None

    def open(self):
        try:
            self._open()
        except Exception as e:  # no microphone: Talk's key still opens Talk
            log(f"no microphone ({str(e)[:80]})")

    def _open(self):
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


def talk_names():
    """The names it wakes to: Talk's saved setting ("names"), else Hekaton."""
    try:
        return json.loads((DATA / "hekaton-talk" / "settings.json").read_text(encoding="utf-8")).get("names")
    except (OSError, ValueError, AttributeError):
        return None


class Door:
    """One ear at a time. A port on this computer only, written with a key to ear.json, so a second
    start reaches this ear: Talk opened by hand asks it to open Talk ("open"), Talk's Stop listening
    ends it ("stop"). Waiting for a knock costs nothing."""

    def __init__(self, chunks, home=None):
        self.chunks, self.file, self.key = chunks, Path(home or HOME) / DOOR, secrets.token_hex(16)
        self.s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self.s.bind(("127.0.0.1", 0))
        self.s.listen(4)
        self.file.parent.mkdir(parents=True, exist_ok=True)
        self.file.write_text(json.dumps({"port": self.s.getsockname()[1], "key": self.key, "pid": os.getpid()}),
                             encoding="utf-8")
        threading.Thread(target=self.run, daemon=True).start()

    def run(self):
        while True:
            try:
                c, _ = self.s.accept()
            except OSError:
                return
            with c:
                try:
                    c.settimeout(2)
                    q = json.loads(c.makefile("rb").readline() or b"{}")
                    if q.get("key") != self.key:
                        continue
                    if q.get("open"):
                        self.chunks.put("key")
                    elif q.get("stop"):
                        self.chunks.put("stop listening")
                    c.sendall(b"ok\n")
                except (OSError, ValueError, AttributeError):
                    pass

    def close(self):
        try:
            if json.loads(self.file.read_text(encoding="utf-8")).get("pid") == os.getpid():
                self.file.unlink()
        except (OSError, ValueError, AttributeError):
            pass
        self.s.close()


class Dry:
    """The wake test's stand-in for the daemon: nothing is sent."""

    def send(self, event, text=""):
        return "not sent (wake test)"


CALLS = {"hey", "hay", "hei", "hi", "hello", "hiya", "yo"}


def could_wake(heard):
    """Does a read look like a try at waking it ("hey", or a name)? Only then does the log keep its
    words, so the log is no record of what is said near the computer."""
    return any(w in CALLS for t in heard.split() for w in words(t)) or after_name(heard) is not None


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
    """Cuts sound into sentences. Asleep, the start of each sentence is read for the name, again
    after a pause in it, and every 2 s of sound that goes on and on (a TV, a game), its last 3 s.
    Awake (no Talk), a sentence's words so far go to Hekaton about twice a second while it is said
    (the first of them stops a running call), and the whole of it when it ends."""

    def __init__(self, a, daemon, chunks, sieve, mic):
        self.a, self.daemon, self.chunks, self.sieve, self.mic = a, daemon, chunks, sieve, mic
        self.sound = not a.wav and not a.no_sound
        self.dry = bool(getattr(a, "test", None))  # the wake test: every look is shown, nothing opens or is sent
        self.words = self.dry  # the log keeps the words of every look only then
        self.talk, self.talk_python = (Path("talk.py"), None) if self.dry else (talk_script(a.talk) or (None, None))
        rules.use(getattr(a, "names", None) or (talk_names() if not a.wav else None))
        self.quick = Child("quick", 2)
        self.big = Child(a.reader, 8)
        self.awake, self.talking_to_talk, self.spoke, self.key = False, None, time.time(), None
        self.sounded = 0.0  # when sound last came
        if self.talk and not a.wav and not self.dry:
            self.key = Key(lambda: chunks.put("key"))
        if rules.NAMES != rules.DEFAULT_NAMES:
            log(f"wakes to: {', '.join(rules.NAMES)}")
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
        if self.dry:
            log(f'would open Talk with: "{first}"' if first else "would open Talk")
            return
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
        threading.Thread(target=lambda: self.chunks.put(f"talk closed {p.wait()}"), daemon=True).start()

    def talk_closed(self):
        self.talking_to_talk = None
        if not getattr(self.a, "names", None):
            rules.use(talk_names())  # changed in Talk's menu, maybe
        if self.mic:
            self.mic.open()
        if self.key:
            self.key.take()
        log("Talk closed: asleep, say \"hey Hekaton\" to open it")
        trim()

    def hear(self, reader, audio, **k):
        """What a reader makes of the sound; nothing when its process failed (it starts again next time)."""
        if k.get("hint") is True:  # the names in use: the reader's own process knows only Hekaton
            k["hint"] = rules.HINT
        try:
            return once(reader(audio, **k))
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

    def gate(self, room, n, need, kind):
        """Look only at a voice (0.4 s of it) clearly louder than the sound before it. A voice that is
        not, at a sentence's start or nearly loud enough later on, goes in the log with the numbers."""
        spoke, louder = room.spoke(n), room.louder(n)
        if spoke >= 4 and louder >= need:
            return True
        if spoke >= 4 and (kind == "first" or louder >= 0.7 * need):
            log(f"no look ({kind}): a voice {louder:.1f}x as loud as the sound before it (needs {need:g}x)")
        return False

    def saw(self, kind, heard, verdict):
        """One line for each look: the time, what it read and what came of it. The words only when they
        could be a try at waking it, or in the wake test."""
        log(f"look ({kind}): {self.shown(heard)} -> {verdict}")

    def shown(self, heard):
        return f'"{heard}"' if self.words or could_wake(heard) else f"{len(heard.split())} words"

    # --- the loop

    def run(self):
        keep, talking, quiet, last, sent, room = [], False, 0.0, 0.0, "", Room()
        looked, fresh, opening, wake_at, skip = 0, True, False, 0, 0
        lone, why = False, ""  # a wake on its name alone, and what the looks read, for the log
        pause = self.a.pause
        while True:
            try:  # asleep with no reader running, nothing needs a clock: wait for sound
                c = self.chunks.get(timeout=5 if self.awake or self.quick.running() else None)
            except queue.Empty:
                self.tick()
                continue
            if c is None:
                return
            if isinstance(c, tuple):  # how loud the quiet was that the sieve dropped
                room.skipped(c[1])
                continue
            if isinstance(c, str):  # "key", "talk closed <its exit code>" or "stop listening"
                if c in ("stop listening", "talk closed 3"):  # Stop listening in Talk's menu
                    log("asked to stop listening: the ear ends. Opening Talk starts it again.")
                    return
                if c == "key" and self.talk:
                    self.open_talk("")
                elif c.startswith("talk closed"):
                    self.talk_closed()
                keep, talking = [], False
                continue
            if self.talking_to_talk is not None:  # recordings go on while Talk listens
                continue
            loud = float(np.sqrt(np.mean(c ** 2))) if len(c) else 0.0
            voiced = room.voiced(loud)
            keep.append(c)
            quiet = 0.0 if voiced else quiet + len(c) / RATE
            if voiced:
                self.sounded = time.time()
            fresh = fresh or voiced  # speech since the last look
            if not talking:
                keep = keep[-4:]  # a little sound from before, so the first word is whole
                if voiced:
                    talking, last, sent, looked, fresh, opening, wake_at = True, 0.0, "", 0, True, False, 0
                else:
                    self.tick()
                    if not self.awake:
                        self.sieve.open = False  # quiet and asleep: the sieve weighs the sound from here
                continue
            audio = np.concatenate(keep)
            if not self.awake and len(audio) > 25 * RATE:
                # asleep, sound that goes on and on: keep only its last 10 s, and look on across the
                # cut, so a name said just then is not split in two
                cut = min(len(audio) - 10 * RATE, wake_at if opening else len(audio))
                audio, looked, wake_at = audio[cut:], max(0, looked - cut), max(0, wake_at - cut)
                keep = [audio]
            ended = quiet >= pause or len(audio) > 25 * RATE
            if not self.awake:
                woke, heard, kind, stopped, bare = False, "", "", False, False
                if not self.quick.running() and room.spoke(min(len(audio), LOOK)) >= 4 and \
                        room.louder(min(len(audio), LOOK)) >= HEAD_GATE:
                    self.quick.start()  # a voice that a look will read: the reader starts while it is said
                if not opening and fresh and looked < LOOK and len(audio) - looked >= RATE // 2 and (
                        quiet >= 0.5 or len(audio) >= LOOK or ended):
                    # the start of the sentence, and again after a pause in it ("hey... Hekaton"), when
                    # it is louder than the sound before it: after quiet, always; over a TV, a voice
                    # nearer the microphone than the TV
                    looked, fresh, wake_at = len(audio), False, 0
                    if self.gate(room, min(len(audio), LOOK), HEAD_GATE, "first"):
                        heard, kind = self.hear(self.quick, audio[:LOOK], hint=rules.LOOK_HINT, most=24), "first"
                        woke, after = wake(heard)
                        if not woke:  # over game sound the sentence began before the person did ("Okay, go. Hey Hekaton")
                            woke, after = find(heard)
                        if not woke and alone(heard):
                            woke, after, bare = True, "", True
                        if not woke and is_stop(heard) and quiet >= 0.5:
                            stopped = True
                            log(f"stop -> {self.daemon.send('done', 'stop')}")
                elif not opening and fresh and looked and len(audio) - looked >= HOP:
                    # sound that goes on and on (a TV, a game, a talk): look again at its last seconds,
                    # so a name said in the middle of it is heard too, again only when louder
                    looked, fresh, wake_at = len(audio), False, max(0, len(audio) - LOOK)
                    if self.gate(room, LOOK, GATE, "later"):
                        heard, kind = self.hear(self.quick, audio[wake_at:], hint=rules.LOOK_HINT, most=24), "later"
                        woke, after = find(heard)
                        if not woke and alone(heard):
                            woke, after, bare = True, "", True
                if woke:  # the same seconds again, led by other words: the name must be in them too
                    # Its name alone is the weakest look: led by its hint, the reader writes "Hekaton." over
                    # a mumble or a short reply ("Thank you."), four times in one real evening. So that
                    # look is read again with no hint at all, and only a name heard then counts.
                    lone, part = bare, audio[wake_at:wake_at + LOOK]
                    again = self.hear(self.quick, part, hint=not lone, most=24)
                    if after_name(again) is None:  # the short read lost it: once more, padded to 30 s
                        again = self.hear(self.quick, part, hint=not lone, most=24, whole=True)
                    if after_name(again) is None or echoed(heard):
                        self.saw(kind, heard, "the reader wrote its hint back, not what was said" if echoed(heard)
                                 else f'not its name after all (read again{" with no hint" if lone else ""}: {self.shown(again)})')
                        woke = False
                elif kind:
                    self.saw(kind, heard, "stop: Hekaton pauses" if stopped else "no name")
                if woke:
                    log(f'heard its name ({kind} look): "{heard}"')
                    why = (f'its name alone in the {kind} look ("{heard}") and in a read with no hint ("{again}")' if lone
                           else f'a greeting and its name in the {kind} look ("{heard}"), its name again in a second read ("{again}")')
                    skip = len(heard.split()) - len(after.split())  # words up to and with the name
                    if self.talk:
                        opening = True  # Talk opens when the sentence ends, with the rest of it
                    else:
                        self.wake_up()  # and this same sentence goes on, awake
                # over a TV the sentence never goes quiet: it has ended when the nearer voice has
                # stopped, a pause with nothing in it clearly louder than the sound before
                if opening and (ended or len(audio) - wake_at > OPEN_BY or room.louder(int(pause * RATE)) < GONE):
                    said = self.hear(self.quick, audio[wake_at:], hint=True)
                    got, first = (wake if wake_at == 0 else find)(said)
                    if not got and wake_at == 0:
                        got, first = find(said)
                    where = "after the greeting and its name"
                    if not got and lone:  # its name must begin a sentence: "I paid for Hekaton." is about it
                        first, where = leads(said), "after its name, which began a sentence"
                    elif not got:  # "hey" or the name read differently this time
                        first, where = after_name(said), "after its name"
                        if first is None:  # after a word that ends like the name, or as many words as before
                            first, where = after_end(said, skip + 1), "after the word where its name was"
                    keep, talking, opening = [], False, False
                    if first is None:  # "I have no idea what you're talking about.": a sentence that only went on
                        log(f"not opened: read whole, the sentence does not start with its name ({len(said.split())} words), "
                            f"so it was said to someone else")
                    elif dismissed(first):  # "hey Hekaton, go away"
                        log("asked to go away: stays asleep")
                    else:
                        log(f"opens Talk because of {why}; the request is what came {where}")
                        self.open_talk(first)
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
        """Clocks: asleep after quiet minutes; the quick reader's process ends after a quiet minute
        with no read."""
        if self.awake and not self.a.awake and time.time() - self.spoke > self.a.awake_minutes * 60:
            self.fall_asleep(f"{self.a.awake_minutes:g} quiet minutes")
        elif not self.awake and self.quick.running() and time.time() - max(self.quick.used, self.sounded) > QUICK_IDLE:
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
    p.add_argument("--open", action="store_true", help="open Talk at once (how Talk, opened by hand, starts the ear)")
    p.add_argument("--names", help='names it wakes to, for example "Hekaton, Claude" (else Talk\'s setting)')
    p.add_argument("--test", type=float, metavar="SECONDS", help="the wake test: listen this long and print each look, "
                   "what it read and whether it would wake. Opens nothing, sends nothing, keeps nothing")
    a = p.parse_args()
    if a.at_login:
        print(at_login(a.at_login == "on"))
        return
    if sys.stdout is None:  # started at login without a console
        HOME.mkdir(parents=True, exist_ok=True)
        sys.stdout = sys.stderr = open(HOME / "ear.log", "w", encoding="utf-8", buffering=1)
    if a.test:
        a.no_sound, a.talk = True, "off"
    live = not a.wav and not a.test
    if live and knock(HOME, "open" if a.open else "ping"):
        log("an ear is already listening" + (": it opens Talk" if a.open else ", so this one ends"))
        return
    if live and login_wanted(a.state):
        log(at_login(True))
    daemon = Dry() if a.test else Daemon(a.port, a.state)
    chunks = queue.Queue()
    sieve = Sieve(chunks)
    mic = None
    if a.wav:
        threading.Thread(target=recording, args=(a.wav, sieve), daemon=True).start()
    else:
        mic = Mic(a.mic, sieve)
        if not a.open:  # with --open Talk takes the microphone first
            mic.open()
    ear = Ear(a, daemon, chunks, sieve, mic)
    door = Door(chunks) if live else None
    if a.open:
        chunks.put("key")
    if a.test:
        t = threading.Timer(a.test, chunks.put, args=(None,))
        t.daemon = True
        t.start()

    def hello():
        while True:
            time.sleep(30)
            if ear.awake:
                daemon.send("ready")

    if not a.test:
        threading.Thread(target=hello, daemon=True).start()
    log(f"wake test: {a.test:g} s" if a.test else "listening. Ctrl+C here stops the ear.")
    try:
        while True:
            try:
                ear.run()
                break
            except KeyboardInterrupt:
                raise
            except Exception as e:  # one bad moment must not end an ear that is always on
                log(f"the ear slipped ({e.__class__.__name__}: {str(e)[:80]}); listening again")
                time.sleep(1)
    except KeyboardInterrupt:
        pass
    finally:
        ear.close()
        daemon.send("bye")
        if door:
            door.close()
        if a.test:
            log("wake test over")


if __name__ == "__main__":
    main()
