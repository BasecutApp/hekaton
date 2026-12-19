"""'Go away' and 'ignore me': reads each clip the way Talk does (whole sentence, no name hint) with the
big reader and the processor reader, and checks wake.dismissed().

    python dis.py EAR_DIR SET_DIR OUT.json
"""
import json, sys, wave, ctypes
import numpy as np
sys.path.insert(0, sys.argv[1])
import ear as E, wake as W
k32 = ctypes.windll.kernel32; k32.SetPriorityClass(k32.GetCurrentProcess(), 0x4000)
base = sys.argv[2]
out = {}
for where in ["cpu", "gpu"]:
    r = E.Reader("quick" if where == "cpu" else "auto", 4)
    print(where, r.name, r.device, flush=True)
    for name in ["D_dismiss", "D_keep"]:
        lab = json.load(open(f"{base}/{name}.json"))["clips"]
        with wave.open(f"{base}/{name}.wav") as w:
            x = np.frombuffer(w.readframes(w.getnframes()), np.int16).astype(np.float32) / 32768
        # also over noise: the same clip with a TV-like talk track under it at 10 dB and 5 dB
        with wave.open(f"{base}/N_tv.wav") as w:
            tv = np.frombuffer(w.readframes(16000 * 600), np.int16).astype(np.float32) / 32768
        fr = np.sqrt(np.mean(tv[:len(tv) // 320 * 320].reshape(-1, 320) ** 2, axis=1))
        tv = tv / float(np.sqrt(np.mean(fr[fr > fr.max() * 0.1] ** 2))) * 10 ** (-26 / 20)  # its talk at the clip's level
        rows = []
        for i, c in enumerate(lab):
            seg = x[max(0, c["start"] - 4800): c["end"] + 9600]
            for cond, g in [("clean", 0.0), ("tv10", 10 ** (-10 / 20)), ("tv5", 10 ** (-5 / 20))]:
                y = seg.copy()
                if g:
                    a = (i * 37 * 16000) % (len(tv) - len(seg))
                    y = y + g * tv[a:a + len(seg)]
                t = r(y.astype(np.float32))
                rows.append(dict(text=c["text"], key=c["key"], cond=cond, heard=t, dismissed=bool(W.dismissed(t))))
        out[f"{where}:{name}"] = rows
        hit = sum(r_["dismissed"] for r_ in rows)
        print(f"{where} {name}: dismissed {hit}/{len(rows)}", flush=True)
    del r
json.dump(out, open(sys.argv[3], "w"), indent=0)
