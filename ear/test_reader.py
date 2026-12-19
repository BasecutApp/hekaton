"""The ear's speech reader: a reader that hangs is ended, and the ear goes on (hk-review 17). No model."""
import subprocess, sys, tempfile, time, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import numpy as np
import ear

hang = tempfile.NamedTemporaryFile("w", suffix=".py", delete=False)
hang.write("import json, sys, time\nh = sys.stdin.buffer.readline()\nsys.stdin.buffer.read(4 * json.loads(h)['n'])\ntime.sleep(60)\n")
hang.close()
c = ear.Child("cpu", 1)
c.READ = 1
c.start = lambda: None  # the stand-in below is the reader
c.p = subprocess.Popen([sys.executable, "-u", hang.name], stdin=subprocess.PIPE, stdout=subprocess.PIPE, creationflags=ear.QUIET)
c.ready.set()
stuck, t0 = c.p, time.time()
try:
    c(np.zeros(16000, np.float32))
    raise AssertionError("a hung reader must not hang the ear")
except RuntimeError as e:
    assert "no answer" in str(e) and time.time() - t0 < 5, e
time.sleep(0.5)
assert stuck.poll() is not None and c.p is None, "the hung reader is ended"
os.unlink(hang.name)
print("reader parts pass")
