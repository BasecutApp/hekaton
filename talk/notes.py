"""What the model learned about each app, kept on this PC only (in the hekaton-talk folder, under notes), one small file per program.

After a job the model may end its reply with Learned: lines. They are kept under the program that was in front. At the start of the next
job in that program, or when the request names it, they go to the model with the request.
"""
import re
from pathlib import Path
import plat

MOST = 1200  # characters per program: the newest lines stay
OWN = {"python.exe", "pythonw.exe", "hekaton.exe", "claude.exe"} if plat.IS_WIN else {"python", "python3", "hekaton", "claude", "Python", "Hekaton", *plat.own_names()}  # Talk's own windows say nothing about the job


def front_app():
    """The program of the window in front: its file name in lower case on Windows, its name as Hekaton says it on a Mac, or '' when that cannot be told."""
    try: name = plat.front_name()
    except Exception: return ""
    return "" if name.lower() in {x.lower() for x in OWN} else name


def _file(home, app):
    # Only a full path: a relative one would land in whatever folder the program was started from (2026-12-19, a test script's
    # unquoted request made the word "the" the notes folder, and a note was written to <working folder>/the/notes).
    if not Path(home).is_absolute(): raise ValueError(f"notes folder must be a full path, not {str(home)!r}")
    return Path(home) / "notes" / (re.sub(r"[^a-z0-9._ -]+", "_", app.lower()) + ".txt")
def _flat(s): return re.sub(r"[^a-z]+", "", s.lower())


def read(home, app):
    f = _file(home, app) if app else None
    return f.read_text(encoding="utf-8").strip() if f and f.is_file() else ""


def add(home, app, lines):
    """Keep new lessons for `app`, without repeats, and drop the oldest when the file gets too long."""
    if not app or not lines: return
    f = _file(home, app); old = read(home, app).splitlines(); seen = {_flat(x) for x in old}
    new = [re.sub(r"\s+", " ", x).strip()[:160] for x in lines]; new = [x for x in new if x and _flat(x) not in seen]
    keep = old + new
    while keep and len("\n".join(keep)) > MOST: keep.pop(0)
    f.parent.mkdir(parents=True, exist_ok=True); f.write_text("\n".join(keep) + "\n", encoding="utf-8")


def for_job(home, request, app):
    """The notes that belong with a new request: those of the program in front, and of every program the request names."""
    words, out = _flat(request), []
    d = _file(home, "x").parent
    names = [app] if app else []
    for f in sorted(d.glob("*.txt")) if d.is_dir() else []:
        stem = _flat(f.stem.removesuffix(".exe"))
        if f.stem not in names and len(stem) >= 4 and stem in words: names.append(f.stem)
    for n in names:
        t = read(home, n)
        if t: out.append(f"[notes about this app, {n}, from your earlier jobs]\n{t}")
    return "\n".join(out)
