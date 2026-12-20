"""Its name alone is not enough: the asleep ear, fed sentences with a stand-in reader that writes what
the real small reader wrote on a real evening, when Talk opened four times while its owner talked to
someone else. Led by its hint, the reader wrote a lone "Hekaton." over "Thank you." and "How are you
doing?"; read with no hint, the same sound has no name in it. No microphone, no model, no screen.

    python ear/test_lone.py            the ear in this folder
    python ear/test_lone.py OLD_DIR    an older ear.py and wake.py, to see the test fail there
"""
import queue, sys, types
from pathlib import Path

ear_dir = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent
sys.path.insert(0, str(ear_dir))
import numpy as np
import ear as E
import wake as W

RATE = E.RATE


def sentence(secs=1.6):
    """Quiet, a voice, quiet: what the gates let through to a look."""
    rng = np.random.default_rng(1)
    quiet = lambda s: (rng.standard_normal(int(s * RATE)) * 0.001).astype(np.float32)
    return np.concatenate([quiet(3), (rng.standard_normal(int(secs * RATE)) * 0.05).astype(np.float32), quiet(2.5)])


def run(reads):
    """The sleeping ear over one sentence. `reads` says what the reader writes: "look" (under the
    look hint), "again" (the short second read under the name hint), "plain" (no hint at all) and
    "whole" (the whole sentence under the name hint). Returns (what Talk opened with, the log)."""
    logs, opened = [], []
    E.log = logs.append

    def reader(audio, hint=False, most=None, whole=False):
        if hint == W.LOOK_HINT:
            return reads["look"]
        if not hint:
            return reads["plain"]
        return reads["again"] if most else reads["whole"]

    q, x = queue.Queue(), sentence()
    for i in range(0, len(x), E.CHUNK):
        q.put(x[i:i + E.CHUNK])
    q.put(None)

    class R:
        used = 1e18
        def running(self): return True
        def start(self): pass
        def ready_now(self): return False
        def close(self): pass
        def __call__(self, audio, hint=False, most=None, whole=False): return reader(audio, hint, most, whole)

    a = types.SimpleNamespace(wav=["x"], no_sound=True, talk="off", awake=False, reader="cpu", pause=1.2,
                              awake_minutes=5, mic=None, names=None)
    daemon = types.SimpleNamespace(send=lambda event, text="": "ok")
    e = E.Ear(a, daemon, q, types.SimpleNamespace(open=True), None)
    e.quick = e.big = R()
    e.talk, e.talk_python = Path("talk.py"), Path("python")
    e.open_talk = opened.append
    e.run()
    return opened, logs


fails = []


def check(what, reads, want, said=None, private=None):
    """`private`: words said to someone else, which the log must not keep."""
    opened, logs = run(reads)
    ok = (opened == [] if want is None else opened == [want]) and (said is None or any(said in l for l in logs))
    ok = ok and not (private and any(private in l for l in logs))
    print(("ok   " if ok else "FAIL ") + f"{what}: opened {opened or 'nothing'}")
    if not ok:
        fails.append(what)
        print("     log: " + " | ".join(logs))


# Tonight's three: the hint wrote the name, the sound had none.
for words, cut in [("Thank you.", "you."), ("How are you doing?", "are you doing?"),
                   ("I have no idea what you're talking about.", "have no idea what you're talking about.")]:
    check(f'"{words}"', dict(look="Hekaton.", again="Hekaton.", plain=words, whole=words), None,
          said="read again with no hint", private=cut)
# The no-hint read has the name, but the whole sentence is about it, not to it.
check('"I paid a lot for Hekaton."', dict(look="Hekaton.", again="Hekaton.", plain="I paid a lot for Hekaton.",
                                          whole="I paid a lot for Hekaton."), None, said="not opened")
# The no-hint read made up a name; the whole sentence only went on.
check('"I have no idea" with a name made up once', dict(look="Hekaton.", again="Hekaton.", plain="Hekaton, I have no idea",
                                                        whole="I have no idea what you're talking about."), None,
      said="not opened")
# Real wakes still open, and the log says why.
check('"Hekaton, open mail."', dict(look="Hekaton.", again="Hekaton.", plain="Hekaton, open mail.",
                                    whole="Hekaton, open mail."), "open mail.", said="opens Talk because of its name alone")
check('"Hey Hekaton, open mail."', dict(look="Hey Hekaton, open mail.", again="Hey Hekaton, open mail.", plain="Hey, can you open mail?",
                                        whole="Hey Hekaton, open mail."), "open mail.", said="opens Talk because of a greeting")
check('"Hey Hekaton" with the name lost in the whole read', dict(look="Hey Hekaton, open the downloads", again="Hey Hekaton, open the",
                                                                 plain="", whole="Hey, Hikita, open the downloads folder."),
      "open the downloads folder.", said="where its name was")

print(f"{'all lone-name checks pass' if not fails else f'{len(fails)} failed'} ({ear_dir})")
sys.exit(1 if fails else 0)
