"""Outside review (hk-review, 2026-12-18): checks that fail on 8868620. python test_review.py

Each prints PASS or FAIL with the reason, and the run ends non-zero when one fails. The report is
C:/Users/ikill/tools/hekaton-reports/hk-review.md."""
import tempfile, threading, time, types
import talk, bridge

talk.subprocess = types.SimpleNamespace(run=lambda c, **k: None, PIPE=-1)  # no real Hekaton
A = dict(apps=None, brain=None, ear=None, local_url=None, instructions=None, fresh=True, hands=None, hold_for=.6, wav="x", scene=None, mic=None, mode="live", pause=1.6, work=tempfile.mkdtemp())
failed = []


def check(name, ok, why=""):
    print(("PASS " if ok else "FAIL ") + name + ("" if ok else f": {why}"))
    ok or failed.append(name)


# 1. Two questions on the bar at once (two hands, or a card and a countdown). The person answers the
# one they see, the newest. App.wait drains and shares one reply queue, so the older waiter takes the
# answer, and the newest runs out its countdown, whose default is "go ahead".
app = talk.App(types.SimpleNamespace(**A), lambda *x: None)
got = {}
older = threading.Thread(target=lambda: got.update(ask=app.asked({"ask": "Allow opening Settings?"})))
older.start(); time.sleep(.1)
newer = threading.Thread(target=lambda: got.update(hold=app.asked({"hold": "Send"})))
newer.start(); time.sleep(.1)
shown = (app.question or {}).get("text", "")
app.answer(False)  # "no", said to the question on the bar
newer.join(3); app.answer(False); older.join(3)
check("a no to the shown countdown stops that press", got.get("hold") == {"no": True},
      f"the bar showed {shown!r}, the person said no, and the press got {got.get('hold')}")

# 2. Show mode: the person asked to be shown, so acting calls are refused. `shortcut` sends a key
# (it can be Send), `recipe` runs saved steps, `excel` writes cells, `file_dialog` saves a file.
for step in ({"action": "shortcut", "text": "send"}, {"action": "recipe", "name": "pay-bill"},
             {"action": "excel", "op": "write", "range": "A1", "values": [[1]]},
             {"action": "file_dialog", "text": "C:\\x.txt"}):
    check(f"show mode counts {step['action']} as acting", bridge.acting(step), "it runs in show mode")

raise SystemExit(1 if failed else 0)
