"""Asleep over game sound: does "hey Hekaton" wake it? python ear/test_asleep.py BENCH_DIR [lines]

Takes the first lines of the bench's P_game_10 recording (see wakebench/README.md: "hey Hekaton" said
10 dB over game sound, every 10 to 18 s) and plays them two ways:

  now     the ear, as Talk's sleep is now: ear.py --wav ... --test, its real readers, in real time
  before  Talk asleep on its own, as it was until 2026-12-19 (and still is on a Mac): its listening
          loop with the tiny reader, which looks at a sentence once; over game sound a sentence
          never ends, so that is about once every 25 s

Passes when the ear wakes for at least 6 of every 10 lines and for twice as many as Talk on its own.
On 2026-12-19, first 10 lines: the ear 7, Talk on its own 3. In the bench's simulation, which does not
lose time to reading, the ear wakes for 37 of all 40 lines. Needs the bench recordings; opens no
microphone and nothing on the screen.
"""
import json, re, subprocess, sys, tempfile, threading, time, types, wave
from pathlib import Path
import numpy as np

HERE = Path(__file__).resolve().parent
RATE = 16000


def main():
    if len(sys.argv) < 2 or not (Path(sys.argv[1]) / "P_game_10.wav").is_file():
        print("skipped: give the bench folder that holds P_game_10.wav (build it with wakebench/build.py)")
        return
    bench, n = Path(sys.argv[1]), int(sys.argv[2]) if len(sys.argv) > 2 else 10
    lines = json.loads((bench / "P_game_10.json").read_text())["pos"][:n]
    with wave.open(str(bench / "P_game_10.wav")) as w:
        a, b = max(0, lines[0]["start"] - 4 * RATE), lines[-1]["end"] + 3 * RATE
        w.setpos(a)
        x = w.readframes(b - a)
    clip = Path(tempfile.mkdtemp()) / "game.wav"
    with wave.open(str(clip), "wb") as w:
        w.setnchannels(1); w.setsampwidth(2); w.setframerate(RATE); w.writeframes(x)
    secs = (b - a) / RATE
    print(f"{n} lines over game sound, {secs:.0f} s")

    # now: the ear
    out = subprocess.run([sys.executable, "-u", str(HERE / "ear.py"), "--wav", str(clip), "--test", str(secs + 15),
                          "--names", "Hekaton"], capture_output=True, text=True, encoding="utf-8", errors="replace").stdout
    now = len(re.findall(r"heard its name", out))
    print(f"now (the ear): woke {now} times")
    for line in out.splitlines():
        if "heard its name" in line or "would open Talk" in line:
            print("   ", line)

    # before: Talk asleep on its own
    sys.path.insert(0, str(HERE.parent / "talk"))
    import talk
    args = dict(apps=None, brain=None, ear=None, local_url=None, instructions=None, fresh=True, hands=None, hold_for=0,
                wav=str(clip), scene=None, mic=None, mode="live", pause=1.6, work=tempfile.mkdtemp())
    app = talk.App(types.SimpleNamespace(**args), lambda *k: None)
    app.over, app.asleep, app.muted, woke = True, True, True, []
    app.wake_up = lambda: woke.append(1)  # count, and stay asleep for the next line
    sound = np.frombuffer(x, np.int16).astype(np.float32) / 32768

    def feed(path, q):  # the recording at the loop's own pace: each 0.1 s piece once the last is taken
        for i in range(0, len(sound), RATE // 10):
            q.put(sound[i:i + RATE // 10])
            while not q.empty():
                time.sleep(0.001)
        q.put(None)
    talk.playback = feed
    talk.listen(app.a, app, lambda *k: None, lambda audio: "")
    before = len(woke)
    print(f"before (Talk asleep on its own): woke {before} times")
    assert now >= 0.6 * n and now >= 2 * before, f"the ear woke {now} of {n} times, Talk on its own {before}"
    print("asleep over game sound passes")


if __name__ == "__main__":
    main()
