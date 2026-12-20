"""Builds N_chat: one side of a conversation with someone in the room, short replies with no name in
them, some said near the microphone, some from across the room or turned away from it. This is the
sound that opened Talk four times in one evening: the small reader, led by its hint, wrote a lone
"Hekaton." over "Thank you." or "How are you doing?".

    python chat.py SET_DIR [--passes 2] [--seed 7] [--hard]

Writes SET_DIR/N_chat.wav and N_chat.json (its hours and every clip, with how it was said). --hard
writes N_chat_hard: the same replies only from far off, muffled or through a narrow band, the ways
that made the reader write the name 3 to 6 times in 100 (said near the microphone: under 1).
"""
import argparse, json, sys
from pathlib import Path
import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import build as B
import texts as T

RATES = ["medium", "fast", "x-fast"]


def main():
    p = argparse.ArgumentParser()
    p.add_argument("out")
    p.add_argument("--passes", type=int, default=2)
    p.add_argument("--seed", type=int, default=7)
    p.add_argument("--hard", action="store_true")
    a = p.parse_args()
    out = Path(a.out)
    rng = np.random.default_rng(a.seed)
    L = B.Lines(out)
    keys = [L.want(f"reply{i:03d}_{v}_{r}", t, v, r, B.PITCHES[(i + k) % 3])
            for i, t in enumerate(T.REPLIES) for k, v in enumerate(B.VOICES) for r in RATES]
    print(f"{len(L.jobs)} lines to speak", flush=True)
    L.speak()
    segs, clips, at = [], [], 0
    for _ in range(a.passes):
        order = [keys[int(i)] for i in rng.permutation(len(keys))][: len(keys) // 2]
        for k in order:
            y = L.get(k)
            way = rng.choice(["quiet", "far", "narrow", "muffled"] if a.hard else ["near", "far", "turned"],
                             p=[0.25] * 4 if a.hard else [0.35, 0.35, 0.3])
            if way == "quiet":  # a quiet voice across the room
                y = B.reverb(y, rng)
                gain = B.db(rng.uniform(-20, -14))
            elif way == "narrow":  # a voice on a phone's speaker, or in another room
                y = B.band(y, 300, 2500)
                gain = B.db(rng.uniform(-10, -4))
            elif way == "muffled":  # behind a hand or turned well away
                y = B.band(B.reverb(y, rng, rt=0.7, wet=0.7), 150, 1500)
                gain = B.db(rng.uniform(-12, -6))
            elif way == "near":
                if rng.random() < 0.5:
                    y = B.reverb(y, rng)
                gain = B.db(rng.uniform(-4, 4))
            elif way == "far":  # across the room: quieter, more of the room in it
                y = B.reverb(y, rng, rt=rng.uniform(0.4, 0.8), wet=rng.uniform(0.4, 0.7))
                gain = B.db(rng.uniform(-14, -6))
            else:  # turned away from the microphone: the highs and lows go first
                y = B.band(B.reverb(y, rng), 250, 3500)
                gain = B.db(rng.uniform(-12, -4))
            y = y * B.SPEECH * gain / max(B.active_rms(y), 1e-9)
            gap = np.zeros(int(rng.uniform(0.8, 4) * B.RATE), np.float32)  # the other person's turn
            clips.append(dict(start=at + len(gap), end=at + len(gap) + len(y), key=k, text=L.meta[k]["text"], way=str(way)))
            segs += [gap, y]
            at += len(gap) + len(y)
    x = np.concatenate(segs + [np.zeros(3 * B.RATE, np.float32)])
    x = x + B.room(len(x), rng, level=-55)
    name = "N_chat_hard" if a.hard else "N_chat"
    B.save(out / f"{name}.wav", x)
    json.dump(dict(hours=len(x) / B.RATE / 3600, clips=clips), open(out / f"{name}.json", "w"))
    print(f"{name}: {len(x) / B.RATE / 60:.1f} min, {len(clips)} replies", flush=True)


if __name__ == "__main__":
    main()
