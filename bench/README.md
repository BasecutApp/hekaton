# Benchmarks

How Hekaton was measured, with the scripts, the data and the written method for each run. Every run here was done by Hekaton's maker on one machine; each folder says which machine, which build and which model.

## Published comparisons

| Folder | What it measures | Start here |
|---|---|---|
| [webgames-2026-12-07/](webgames-2026-12-07/) | The same AI model using four browser tools (Hekaton picture view, Hekaton text view, Playwright MCP, Claude in Chrome) on 49 public WebGames tasks none of them was built on. Rules written before the run, the rule check after it, and the per-task results. | [README](webgames-2026-12-07/README.md) |
| [local-model-2026-12-07/](local-model-2026-12-07/) | Hekaton 0.5.1 driven by a free local model (Qwen4 35B-A3B on one RTX 3090) through `model_ab.py`, in three passes: `simple`, `simple-vision` and `full`. One run per pass, 9 of the suite's 10 tasks. | [RESULTS.md](local-model-2026-12-07/RESULTS.md) |
| [h2h/](h2h/) | A first head-to-head pass against other desktop and browser tools: a web form, a desktop task, the size of each tool's definition, single-call speed and a prompt-injection probe. One run per task, so the numbers are first readings. | [BENCH-PROCEDURE.md](h2h/BENCH-PROCEDURE.md), [RESULTS-2026-12-06.md](h2h/RESULTS-2026-12-06.md) |

## Model A/B: full tool or simple mode

[README-model-ab.md](README-model-ab.md) explains it. `model_ab.py` runs one model through the same tasks with the full `computer` tool and with simple mode, against the local pages in `fixtures/`, using the tasks in `suites/model-ab.json`. `test_model_ab.py` tests the runner itself with `fake_mcp.py`, a stand-in MCP server that touches no desktop.

## Speed and gauntlet scripts (Windows)

These drive a running daemon over HTTP and were used for the numbers in [docs/RELEASE-NOTES.md](../docs/RELEASE-NOTES.md). They act on the real desktop, so run them on a machine or virtual machine you are not using.

| Script | What it does |
|---|---|
| `drive.py` | Sends `computer` calls (one, or a suite such as `suites/read-micro.json` or `suites/uia-ab.json`) to an installed daemon (`--target old`, port 47811) or a second daemon on port 47911 (`--target new`), and prints median and p95 time per call. |
| `fixtures/reflex.html` | A page that gives a signal at a random moment, again and again, and times each click from the first frame that shows the signal. `?mode=cue` (a button with new text at a new place), `price` (a number crosses 50), `box` (a box changes colour), `side` (the signal says which of two buttons is right), `send` (the third button is a Send button); `&n=20` sets the count. Run one `loop` call against it; the page prints the middle time, stray clicks and wrong clicks. |
| `l1_notepad.py` | Types Unicode text into Notepad, saves it through Save As and compares the file byte for byte. |
| `l1_more.py` | Calculator, Explorer and window operations, each checked against real state. |
| `l2_excel.py` | Builds a small Excel table with formulas through the window, saves it and checks every cell and formula in the file. |
| `l2_ledger.py` | Writes 100,000 rows through the Excel power channel and checks the totals and formulas in the saved file. |

The gauntlet scripts write to a fixed test folder (`C:\Users\you\tools\hekaton-test-state\...`) named near the top of each script, and `drive.py` reads the second daemon's state folder from `HEKATON_TEST_STATE`. Change those for your machine first.
