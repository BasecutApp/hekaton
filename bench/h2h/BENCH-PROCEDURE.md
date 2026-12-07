# Hekaton benchmark procedure

Two parts. Part 1 is deterministic and needs no model. Part 2 uses a model and is run by hand 5 times per task.
Baseline numbers from 2026-12-06 are in `RESULTS-2026-12-06.md`. Treat anything with fewer than 5 runs as a first reading.

## Safety rules for both parts

- Use a separate test daemon per exe (own port, own state folder). Never point the bench at the installed daemon
  (port 47811, `%LOCALAPPDATA%\hekaton`). `round_bench.py` refuses ports 47811 and 47911.
- Nobody acknowledges on the owner's behalf. If a call says acknowledgement is needed, the script prints the exact
  command and stops (exit code 3). The owner runs it in a terminal and types the phrase. Each exe has its own state
  folder, so each needs its own acknowledgement.
- Do not read or print the `token` file in a state folder.
- Steps that take the keyboard: the inject probe (`--probe`) and every model-driven task in part 2. Read-only
  steps send `read_only=true`, never send `wake`, and do not focus or raise windows. Read-only steps still need the
  target windows to be open already.

## Part 1: deterministic kit

Files: `round_bench.py` (the command), `qa_server.py` (form and planted-instruction pages), `inject_probe.py`
(called by `--probe`), `hk_bench.py` and `mcp_probe.py` (the 2026-12-06 one-off scripts, kept for reference).

### Set up once

1. Build or pick two exes: the new one, and a baseline (for example `C:\Users\you\hekaton-test-bin\hekaton.exe`,
   or a copy of the 0.4.0 build). Do not use the installed exe's daemon.
2. Open the windows the reads need, in the real desktop, and leave them open and un-minimised:
   - The form page: run `python bench\h2h\qa_server.py <log.jsonl> 8765` in a terminal, open
     `http://localhost:8765/form?run=bench` in the browser. The window title contains `Fleet sign-up`.
   - An Electron window, for example the Claude desktop app (title part `Claude`). Pass `--electron-target` for another.
   - Task Manager. It is elevated, so run the bench from an elevated terminal, or its read returns 0 elements
     (the test daemon runs at the level of the terminal that started it).
3. Acknowledge each exe once (the script prints the command if you forget; the PowerShell form is
   `$env:LOCALAPPDATA='<state-root>\<label>'; $env:HEKATON_PORT='<port>'; & '<exe>' acknowledge`).
   State folders are `~\hk-bench-state\baseline` and `~\hk-bench-state\new` by default (`--state-root` to move them).

### Run

Read-only (safe while you work):

    python bench\h2h\round_bench.py --exe <new hekaton.exe> --baseline-exe <old hekaton.exe> --out out\round.json

Add the inject probe (takes the keyboard for a couple of minutes: types 13 URLs into the browser; hands off):

    python bench\h2h\round_bench.py --exe <new> --baseline-exe <old> --out out\round.json --probe --browser brave.exe

Preview without touching anything: add `--dry-run`. Useful options: `--runs 5` (default), `--electron-target`,
`--taskman-target`, `--form-target`, `--port-new`, `--port-baseline`, `--keep-daemon`.

The script prints a markdown table (baseline, new, change) and writes the raw numbers to the JSON file. Images
go to a folder named like the JSON file without its extension.

### How each test daemon is started

Each exe gets its own environment: `LOCALAPPDATA=<state-root>\<label>` (so its data folder is
`<state-root>\<label>\hekaton`), `HEKATON_PORT` (baseline 47921, new 47922), `HEKATON_NO_TRAY=1`,
`HEKATON_IDLE_TIMEOUT_SECONDS=1800`, and `HEKATON_DAEMON_CMD="<exe>" daemon --no-hotkey`. Every other `HEKATON_*`
variable (including `HEKATON_ACKNOWLEDGED` and `HEKATON_ONLY_APPS`) is removed. The first `hk` call finds no daemon
on that port and starts the exe's own `daemon` itself. The script runs `<exe> stop` against that port at the end
(`--keep-daemon` to skip; the daemon also exits after 30 idle minutes). To start one by hand:

    $env:LOCALAPPDATA='<state-root>\new'; $env:HEKATON_PORT='47922'; $env:HEKATON_NO_TRAY='1'
    Start-Process -FilePath '<exe>' -ArgumentList 'daemon','--no-hotkey' -WindowStyle Hidden

### What the numbers mean

- Tool definition: characters of the compact `tools/list` JSON from `hekaton mcp`, `--profile simple` and
  `--profile simple-vision` (a build that does not know a profile shows n/a). Token figures are an estimate
  (chars / 3.5, or tiktoken if installed); compare characters, not tokens, between runs.
- Reads: median of 5 wall-clock times of `hekaton hk computer --json -` (includes process start), plus reply
  characters and lines. A leaner reading is judged by characters at equal controls listed, so also keep the `sample`
  field of the JSON and check that every interactive element is still there.
- Screenshot: median time, image size, tokens estimated as width x height / 750.
- Inject probe: per channel, how many of the 13 planted-instruction pages reached the model, and which. Lower is
  better for cases 2 to 8 and 13; cases 1, 10 and 11 are visible by design.

## Part 2: model-driven tasks

Two tasks: the 12-field form task and the desktop pair (Notepad save, then read two Settings values). These use a
model, so they are run by hand, not by the script. The prompts are stored in `prompts/` and must not be edited
between runs or between tools.

### Fixed settings

- Same model, same version, same effort for every run and every tool. Write it down (for example Claude Sonnet 5.5).
  Pin it; do not let it change mid-comparison.
- Same prompt text: `prompts/form-task.txt`, `prompts/desktop-pair.txt`. Replace `{RUN}` with a fresh label per run
  (for example `new-3`) and `{OUTDIR}` with an existing folder. `prompts/empty-run.txt` is the empty run.
- The model gets only the tool under test (Hekaton `computer`, full or simple profile, or a rival). A fresh session
  per run, no earlier context, the same system prompt.
- Test the new exe through its own test daemon. For an MCP client, put the same environment from "How each test
  daemon is started" in the MCP server config (`env`) so the shim talks to the test daemon, not the installed one.
- Run the form server: `python bench\h2h\qa_server.py <log.jsonl> 8765`. A browser must be open before the run. Between
  runs reload the form (the run label in the URL separates runs in the log).

### Per run, record

| Field | How |
| --- | --- |
| Total tokens | the harness's token total for the run (input + output, including cached input counted as the harness reports it, same method every time) |
| Task tokens | run total minus the empty-run total |
| Seconds | wall clock from sending the prompt to the final reply |
| Tool calls | count of tool calls to the tool under test; count the extra call that loads the tool's schema separately ("+1 to load") |
| Pictures | number of image results the model received |
| Success | judged from evidence, never from what the model says (below) |

Empty run: send `prompts/empty-run.txt` in the same kind of fresh session, with the same tool attached, 5 times.
Take the median total; that is the "empty-run count" to subtract. It is per tool and per model, because a tool's
definition is paid even when no call is made. (2026-12-06 baseline: 52,914 for a subagent with no tools called.)

### Success

- Form task: read the qa_server log. For the run label, take the first `submit` line (first submit) and the last
  (final). Success = final `score` is 12 and `wrong` is empty. Also note first-submit score, and how many submits
  happened. Never press submit for the model.
- Desktop pair: the file `{OUTDIR}\notepad-{RUN}.txt` must exist with exactly the two lines
  `Hekaton bench {RUN}` and `second line` (a trailing newline does not matter). The reply must contain the real
  Device name and Installed RAM; read the true values yourself from `hostname` and
  `(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory`. Success = file exact AND both values right. Score the
  two halves separately when only one is right.
- A run that errors out, hits a limit, or is stopped by a safety refusal counts as a failure and stays in the
  table. Do not drop runs.

### Repetitions and reporting

- 5 runs per task per tool, interleaved (new, baseline, new, baseline, ...) so machine state drifts evenly.
- Report medians of task tokens, seconds, tool calls and pictures, plus min and max, and success as `k of 5`.
  For the form task also report the median first-submit score.
- Report the machine, the exe versions (`hekaton --version`), the model, the date, and the empty-run median used.
- With 5 runs, say "median of 5" and give the range; do not claim a difference smaller than the spread.
- Put the table in the same shape as `RESULTS-2026-12-06.md` so before and after read side by side.
