"""Real-time delay: plays clips into the ear at the speed they were spoken (no microphone) with its
real reader processes, and times the end of each "hey Hekaton" sentence to the moment the ear hands
Talk the words.

    python realtime.py EAR_DIR SET_DIR OUT.json [N]
"""
import json, queue, sys, threading, time, types, wave
from pathlib import Path
import numpy as np

sys.path.insert(0, sys.argv[1])
import ear as E

base = Path(sys.argv[2])
meta = json.load(open(base / "lines.json"))
n_each = int(sys.argv[4]) if len(sys.argv) > 4 else 10
alone = [k for k in sorted(meta) if k.startswith("pos00_") or k.startswith("pos03_")][::9][:n_each]
cmd = [k for k in sorted(meta) if k.startswith("pos07_") or k.startswith("pos08_")][::9][:n_each]
keys = alone + cmd

x, ends, at = [np.zeros(16000, np.float32)], [], 16000
for k in keys:
    with wave.open(meta[k]["path"]) as w:
        y = np.frombuffer(w.readframes(w.getnframes()), np.int16).astype(np.float32) / 32768
    idx = np.nonzero(np.abs(y) > 0.003)[0]
    y = y[idx[0]: idx[-1] + 1] * 0.05 / max(float(np.sqrt(np.mean(y ** 2))), 1e-9)
    x.append(y); at += len(y); ends.append(at)
    gap = np.zeros(8 * 16000, np.float32); x.append(gap); at += len(gap)
audio = np.concatenate(x)

events = []
start = [0.0]


class Daemon:
    def send(self, event, text=""):
        return "ok"


chunks = queue.Queue()
sieve = E.Sieve(chunks)
ns = types.SimpleNamespace(wav=["x"], no_sound=True, talk="off", awake=False, reader="cpu", pause=1.2, awake_minutes=5, mic=None)
ear = E.Ear(ns, Daemon(), chunks, sieve, None)
ear.talk, ear.talk_python = Path("talk.py"), Path("python")
ear.open_talk = lambda first: events.append(dict(kind="open", t=time.time(), first=first))
orig = E.Child.__call__


def spy(self, audio, hint=False, most=None):
    t = time.time()
    txt = orig(self, audio, hint, most)
    events.append(dict(kind="spot" if hint else "read", t=time.time(), took=time.time() - t, text=txt, n=len(audio)))
    return txt


E.Child.__call__ = spy


def feed():
    start[0] = time.time()
    for i in range(0, len(audio), E.CHUNK):
        time.sleep(max(0.0, start[0] + i / 16000 - time.time()))
        sieve.put(audio[i:i + E.CHUNK].copy())
    sieve.put(None)


threading.Thread(target=feed, daemon=True).start()
ear.run()
ear.close()
rows = []
for k, e in zip(keys, ends):
    t_end = start[0] + e / 16000
    o = [v for v in events if v["kind"] == "open" and t_end - 0.5 <= v["t"] <= t_end + 7.5]
    s = [v for v in events if v["kind"] == "spot" and t_end - 3 <= v["t"] <= t_end + 7.5]
    r = [v for v in events if v["kind"] == "read" and t_end - 0.5 <= v["t"] <= t_end + 7.5]
    rows.append(dict(key=k, text=meta[k]["text"], open_after=o[0]["t"] - t_end if o else None,
                     first=o[0]["first"] if o else None, spot_took=s[0]["took"] if s else None,
                     read_took=r[0]["took"] if r else None))
json.dump(dict(rows=rows, events=events), open(sys.argv[3], "w"), indent=1)
d = sorted(v["open_after"] for v in rows if v["open_after"] is not None)
print(f"opened {len(d)}/{len(rows)}; delay after the last word: median {d[len(d) // 2]:.2f} s, max {d[-1]:.2f} s" if d else "none opened")
for v in rows:
    print(v)
