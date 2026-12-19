"""Would a loudness gate skip the looks that hear nothing? For every look of a finished run: how much
louder its loudest half second is than the sound's level over the last 30 s. Compares looks that woke
the ear on a wake line with all looks on no-wake sound.

    python gate.py SET_DIR RUN_DIR
"""
import glob, json, sys, wave
import numpy as np

R, C = 16000, 1600
base, run = sys.argv[1], sys.argv[2]
KS = [1.0, 1.2, 1.4, 1.6, 2.0, 2.5]


def loudness(name):
    with wave.open(f"{base}/{name}.wav") as w:
        x = np.frombuffer(w.readframes(w.getnframes()), np.int16).astype(np.float32) / 32768
    x = x[:len(x) // C * C].reshape(-1, C)
    return np.sqrt((x ** 2).mean(1))


woke_g, all_g, all_h = [], [], 0.0
for f in sorted(glob.glob(f"{run}/*.json")):
    for name, r in json.load(open(f)).items():
        if name == "N_hard":
            continue
        ev = r["events"]
        L = loudness(name)
        half = np.convolve(L, np.ones(5) / 5, "same")

        def g(pos, n):
            a, b = (pos - n) // C, pos // C
            level = np.median(L[max(0, a - 300):max(a, 1)]) if a > 0 else L[0]
            return float(half[a:b].max() / max(level, 0.002)) if b > a else 0.0
        looks = [e for e in ev if e["kind"] == "spot" and isinstance(e.get("hint"), str) and e["n"] <= 4.1 * R]
        lab = json.load(open(f"{base}/{name}.json")).get("pos", [])
        if lab:
            for e in ev:
                if e["kind"] == "log" and e["text"].startswith("heard its name"):
                    look = max((x for x in looks if x["pos"] <= e["pos"]), key=lambda x: x["pos"], default=None)
                    if look and any(l["start"] - R // 2 <= e["pos"] <= l["end"] + 4 * R for l in lab):
                        woke_g.append((name, g(look["pos"], look["n"])))
        elif name.startswith("N_"):
            all_g += [g(x["pos"], x["n"]) for x in looks]
            all_h += r["audio_s"] / 3600
print(f"wake looks {len(woke_g)}, looks on no-wake sound {len(all_g)} in {all_h:.1f} h")
for k in KS:
    kept = sum(v >= k for _, v in woke_g)
    by = {}
    for n, v in woke_g:
        s = n.rsplit("_", 1)[-1] if n.startswith("P_") and n != "P_quiet" else n
        by.setdefault(s, [0, 0]); by[s][0] += v >= k; by[s][1] += 1
    print(f"gate {k}: wakes kept {kept}/{len(woke_g)}  ({', '.join(f'{s} dB {a}/{b}' if s.isdigit() else f'{s} {a}/{b}' for s, (a, b) in sorted(by.items()))}); "
          f"no-wake looks {sum(v >= k for v in all_g) / all_h:.0f}/h of {len(all_g) / all_h:.0f}/h")
