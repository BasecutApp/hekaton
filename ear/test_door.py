"""One ear at a time: python ear/test_door.py (Talk's or the ear's Python). Uses a temporary folder
and a port on this computer only."""
import json, queue, sys, tempfile
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent))
import ear, wake

home = Path(tempfile.mkdtemp())
assert not wake.knock(home), "no ear yet: nobody answers"
chunks = queue.Queue()
door = ear.Door(chunks, home)
assert wake.knock(home), "the ear that runs answers"
assert wake.knock(home, "open") and chunks.get(timeout=2) == "key", "Talk opened by hand: the ear opens Talk, as its key does"
assert wake.knock(home, "stop") and chunks.get(timeout=2) == "stop listening", "Stop listening in Talk's menu ends the ear"
d = json.loads((home / wake.DOOR).read_text())
(home / wake.DOOR).write_text(json.dumps({**d, "key": "not the key"}))
assert not wake.knock(home, "open") and chunks.empty(), "a knock without the key does nothing"
(home / wake.DOOR).write_text(json.dumps(d))
door.close()
assert not (home / wake.DOOR).exists() and not wake.knock(home), "closed: its file is gone and nobody answers"
(home / wake.DOOR).write_text(json.dumps(d))
assert not wake.knock(home), "a file left by an ear that ended: nobody answers, so a new ear starts"

# the ear's loop: Stop listening ends it, whether it comes by the door or as Talk's exit code; Talk closing otherwise does not
import types
ns = types.SimpleNamespace(wav=["x"], no_sound=True, talk="off", awake=False, reader="cpu", pause=1.2, awake_minutes=5, mic=None)
for last in ("stop listening", "talk closed 3"):
    q = queue.Queue(); e = ear.Ear(ns, ear.Dry(), q, ear.Sieve(q), None)
    q.put("talk closed 0"); q.put(last); q.put("never reached")
    e.run(); assert q.get_nowait() == "never reached", last
print("door parts pass")
