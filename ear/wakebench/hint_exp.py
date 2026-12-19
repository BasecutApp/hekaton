"""Which reader hint makes "hey Hekaton" come out whole, without making the name up on other talk?
Reads the same 3 s windows with each hint: one around each wake line (over noise, music, TV, talk),
and windows of no-wake TV, podcast and talk.

    python hint_exp.py SET_DIR OUT.json [N_POS] [N_NEG] [THREADS] [SHARD/SHARDS]
    python hint_exp.py --score OUT1.json OUT2.json ...
"""
import ctypes, json, random, sys, time, wave
from pathlib import Path
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))  # the ear folder
import wake as W
HINTS = ["none", "names", "hey", "hey2", "app", "twice"]


def score(rows):
    for h in HINTS:
        p = [r for r in rows if r["kind"] == "pos"]
        n = [r for r in rows if r["kind"] == "neg"]
        pw = sum(W.wake(r[h])[0] or W.find(r[h])[0] for r in p)
        nw = sum(W.wake(r[h])[0] or W.find(r[h])[0] for r in n)
        print(f"{h:6s} wake lines heard {pw}/{len(p)}  no-wake windows that woke {nw}/{len(n)}")


if sys.argv[1] == "--score":
    score([r for f in sys.argv[2:] for r in json.load(open(f))])
    sys.exit()

k32 = ctypes.windll.kernel32
k32.SetPriorityClass(k32.GetCurrentProcess(), 0x40)
base, out = sys.argv[1], sys.argv[2]
n_pos = int(sys.argv[3]) if len(sys.argv) > 3 else 240
n_neg = int(sys.argv[4]) if len(sys.argv) > 4 else 360
threads = int(sys.argv[5]) if len(sys.argv) > 5 else 2
shard, shards = map(int, (sys.argv[6] if len(sys.argv) > 6 else "0/1").split("/"))
R = 16000
PROMPTS = {"none": None, "names": "Names: Hekaton, Hekaton Talk.", "hey": "Hey Hekaton.", "hey2": "Hey, Hekaton.",
         "app": "Hekaton is an app. Hey Hekaton, open it.", "twice": "Hey Hekaton, hey Hekaton."}
rng = random.Random(5)


def window(path, start):
    with wave.open(f"{base}/{path}.wav") as w:
        w.setpos(max(0, start))
        return np.frombuffer(w.readframes(3 * R), np.int16).astype(np.float32) / 32768


jobs = []
for name in ["P_quiet", "P_room_5", "P_music_5", "P_music_10", "P_tv_10", "P_tv_5", "P_podcast_10", "P_game_10"]:
    lab = json.load(open(f"{base}/{name}.json"))["pos"]
    for L in rng.sample(lab, min(len(lab), n_pos // 8)):
        jobs.append(dict(kind="pos", src=name, text=L["text"], x=window(name, L["start"] - int(0.3 * R))))
for name, hours in [("N_tv", 1), ("N_podcast", 1), ("N_talk", 3), ("N_game", 1)]:
    for _ in range(n_neg // 4):
        jobs.append(dict(kind="neg", src=name, x=window(name, rng.randrange(0, int(hours * 3600 - 4) * R))))

jobs = jobs[shard::shards]
from faster_whisper import WhisperModel
m = WhisperModel("base", device="cpu", compute_type="int8", cpu_threads=threads)
rows = []
t0 = time.time()
for i, j in enumerate(jobs):
    row = dict(kind=j["kind"], src=j["src"], text=j.get("text", ""))
    for h, hint in PROMPTS.items():
        parts, _ = m.transcribe(j["x"], language="en", beam_size=1, without_timestamps=True, condition_on_previous_text=False,
                                vad_filter=False, initial_prompt=hint, max_new_tokens=24)
        txt = " ".join(p.text.strip() for p in parts if p.no_speech_prob < 0.6).strip()
        row[h] = txt
    rows.append(row)
    if i % 50 == 0:
        print(f"{i}/{len(jobs)} {time.time() - t0:.0f} s", flush=True)
        json.dump(rows, open(out, "w"))
json.dump(rows, open(out, "w"))
score(rows)
