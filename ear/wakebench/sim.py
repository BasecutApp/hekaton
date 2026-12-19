"""Runs the ear's own listening loop over recordings, as fast as the reader allows (no waiting for
real time), and writes every read, wake and Talk opening with its place in the recording.

    python sim.py EAR_DIR OUT.json STREAM.wav [STREAM.wav ...] [--cache DIR] [--threads 4]

EAR_DIR holds the ear.py and wake.py under test. WAKE_NAMES="Claude" tries other wake names.
Reads are cached by their exact sound, so a change to the name rules alone costs no new reading.
"""
import argparse, collections, ctypes, glob, hashlib, json, os, pickle, sys, time, types, wave
from pathlib import Path
import numpy as np


class P(np.ndarray):
    pos = 0


def main():
    p = argparse.ArgumentParser()
    p.add_argument("ear"); p.add_argument("out"); p.add_argument("streams", nargs="+")
    p.add_argument("--cache", default="")
    p.add_argument("--threads", type=int, default=2)
    p.add_argument("--model", default="")
    a = p.parse_args()
    sys.path.insert(0, a.ear)
    import ear as E, wake as W
    k32 = ctypes.windll.kernel32
    k32.SetPriorityClass(k32.GetCurrentProcess(), 0x40)  # idle: the person at the PC comes first
    if os.environ.get("HEAD_GATE"):
        E.HEAD_GATE = float(os.environ["HEAD_GATE"])
    if os.environ.get("GATE"):
        E.GATE = float(os.environ["GATE"])
    if os.environ.get("GONE"):
        E.GONE = float(os.environ["GONE"])
    for k in ("LOOK", "HOP", "SHORT_PAD"):  # look schedule to try, in seconds: LOOK=4 HOP=3
        if os.environ.get(k):
            setattr(E, k, int(float(os.environ[k]) * E.RATE))
    if a.model == "none":  # no reading at all: counts the looks a schedule makes
        class Blank:
            name = "none"
            def __call__(self, x, hint=False, most=None, whole=False): return ""
        E.Reader = lambda *k: Blank()
    elif a.model:  # try another reader size for the sleeping ear
        orig = E.Reader.load
        E.Reader.load = lambda self, name, device, kind: orig(self, a.model if device == "cpu" else name, device, kind)
    reader = E.Reader("quick", a.threads)
    tag = f"{reader.name}|{getattr(W, 'HINT', '')}" + (f"|short{E.SHORT_PAD}" if hasattr(E, "SHORT") else "")
    if os.environ.get("CT2_USE_MKL") == "0":  # the other maths library writes slightly different words
        tag += "|dnnl"
    cache, fresh = {}, {}
    if a.cache:
        os.makedirs(a.cache, exist_ok=True)
        for f in glob.glob(os.path.join(a.cache, "*.pkl")):
            try:
                cache.update(pickle.load(open(f, "rb")))
            except Exception:
                pass
    def flush():
        if a.cache and fresh:
            pickle.dump(dict(fresh), open(os.path.join(a.cache, f"{os.getpid()}-{time.time_ns()}.pkl"), "wb"))
            fresh.clear()

    results = {}
    for stream in a.streams:
        events, stats = [], collections.Counter()

        class Feed:
            def __init__(self):
                self.w = wave.open(stream)
                self.q, self.pos, self.src = collections.deque(), 0, 0

            def put(self, c):
                self.q.append(c)

            def empty(self):
                return not self.q

            def get(self, timeout=None):
                while not self.q:
                    b = self.w.readframes(E.CHUNK)
                    if not b:
                        return None
                    c = (np.frombuffer(b, np.int16).astype(np.float32) / 32768).view(P)
                    c.pos = self.src
                    self.src += len(c)
                    sieve.put(c)
                c = self.q.popleft()
                if isinstance(c, P):
                    self.pos = c.pos + len(c)
                return c

        class Reader:
            used = 1e18

            def running(self): return True
            def start(self): pass
            def ready_now(self): return False
            def close(self): pass

            def __call__(self, audio, hint=False, most=None, whole=False):
                if isinstance(audio, str):  # a read kept out of the events
                    x, most = hint, most
                    key = hashlib.sha1(x.tobytes() + f"{tag}|Hey, Hekaton.|{most}".encode()).hexdigest()
                    if key not in cache:
                        cache[key] = fresh[key] = reader(x, "Hey, Hekaton.", most)
                        stats["reads"] += 1
                    return cache[key]
                x = np.ascontiguousarray(audio, np.float32)
                key = hashlib.sha1(x.tobytes() + f"{tag}|{hint}|{most}{'|whole' if whole else ''}".encode()).hexdigest()
                if key in cache:
                    txt = cache[key]; stats["cached"] += 1
                else:
                    t = time.perf_counter(); c0 = time.process_time()
                    txt = reader(x, hint, most, whole)
                    stats["read_s"] += time.perf_counter() - t; stats["cpu_s"] += time.process_time() - c0
                    stats["reads"] += 1; stats["read_audio_s"] += len(x) / E.RATE
                    cache[key] = fresh[key] = txt
                    if len(fresh) >= 100:
                        flush()
                ev = dict(kind="spot" if hint and most else "read", pos=feed.pos, n=len(x), text=txt, hint=hint, whole=whole)
                if hint and most:
                    ev["wake"] = bool(W.wake(txt)[0] or W.find(txt)[0])
                events.append(ev)
                return txt

        class Daemon:
            def send(self, event, text=""):
                events.append(dict(kind="send", pos=feed.pos, event=event, text=text))
                return "ok"

        E.log = lambda line: events.append(dict(kind="log", pos=feed.pos, text=line))
        feed = Feed()
        sieve = E.Sieve(feed)
        ns = types.SimpleNamespace(wav=[stream], no_sound=True, talk="off", awake=False, reader="cpu", pause=1.2,
                                   awake_minutes=5, mic=None, names=os.environ.get("WAKE_NAMES"))  # WAKE_NAMES="Claude"
        ear = E.Ear(ns, Daemon(), feed, sieve, None)
        ear.quick = ear.big = Reader()
        ear.talk, ear.talk_python = Path("talk.py"), Path("python")
        ear.open_talk = lambda first: events.append(dict(kind="open", pos=feed.pos, first=first))
        t0 = time.time()
        ear.run()
        frames = feed.src
        results[Path(stream).stem] = dict(events=events, stats=dict(stats), audio_s=frames / E.RATE, wall_s=time.time() - t0)
        print(f"{Path(stream).stem}: {frames / E.RATE / 60:.1f} min audio, {stats['reads']} reads "
              f"({stats['cached']} cached), {sum(e['kind'] == 'spot' and e['wake'] for e in events)} wakes, "
              f"{time.time() - t0:.0f} s", flush=True)
        json.dump(results, open(a.out, "w"))
        flush()


if __name__ == "__main__":
    main()
