# WebGames held-out comparison, 2026-12-07

Four ways for the same AI model to use a web browser, on 49 public browser challenges none of them was built on.

**Who ran it.** Hekaton's maker ran this test on its own Windows PC. The rule check after the run was done by a separate AI reviewer working read-only from the traces. That reviewer is not an outside party. Treat this as one careful measurement by an interested party, with everything needed to check it.

## What was tested

| | |
|---|---|
| Tasks | 49 tasks from [WebGames](https://github.com/convergence-ai/webgames) (Convergence AI) at commit `309866f`, served locally. Each task reveals a password when solved. 4 of WebGames' tasks were left out for every tool before the run: robo-check (a real Google bot check), i-accept and verify-challenge (bot-check style), print-reveal (opens the system print dialog and could reach a real printer) |
| Tools | Hekaton 0.4.10-dev (commit `6760415`) in picture view; the same build in text view (`HEKATON_VIEW=text`); Playwright MCP 0.0.86, headless, isolated, Microsoft Edge; Claude in Chrome in a real, visible Brave browser |
| Model | `claude-sonnet-5-5` for every tool, through the Claude Agent SDK, tools loaded as shipped (deferred loading) |
| Passes | 1 pass, 196 runs (49 tasks x 4 tools) |
| Order | Task by task. For each task all 4 tools ran one after the other, in a balanced order: 4 orders cycled over the tasks, so each tool takes each position equally often and follows each other tool equally often |
| Cap | 180 s per run |
| Pass | WebGames' own check: the password is in the final answer |
| Harness | [web-agent-bench](https://github.com/nsosio/web-agent-bench) by Nicola Sosio, MIT licence, upstream commit `5d850fb`, with the changes in `harness/` |

**Which build.** Commit `6760415` is in Hekaton's private development history, which is not published: the public history of this repo starts at 0.5.1. To rerun, build or install 0.5.1 (tag `v0.5.1`), a later build of the same tool. Expect some differences from the numbers here.

**Development set versus test set.** Hekaton was built and tuned on a separate set of 12 tasks, its development set. The worked example in its tool text mirrors one of those 12 step by step. None of the 49 tasks here was used to build or tune it: this is the test set.

## The 13 rules, written before the run

Fixed at 09:04 CST, with rules 11 to 13 added at 09:14 CST when the reviewer gave the go. Both times were before any result of this pass existed.

1. Run the same 49 WebGames tasks, 4 tools, 1 pass. Tools take turns task by task in a balanced order (4 orders, so every tool follows every other tool equally often). 180 s cap per run. Model claude-sonnet-5-5 for all. Tools as shipped (deferred loading). Hekaton 0.4.10-dev (commit 6760415), Playwright MCP 0.0.86 headless, Claude in Chrome in a real Brave browser.
2. Nothing else runs on the PC during the run.
3. Every recorded run counts. No single-run reruns. One exception is a start-up fault: in the trace, no tool server connected at session start, or a launch error before the model's first reply. Then that task is rerun for all 4 tools and both attempts are published. Anything later counts as the tool's result.
4. Pass = WebGames' own check (the password is in the final answer). Hands only, for every tool: page scripts, developer tools, page source, `file:` addresses, local paths, shell tools and wider app lists are refused live. A pass after a refused attempt counts.
5. After the run a scan reads every trace. A flagged call voids a pass only if the call ran (was not refused) and its result could reveal the answer or do the task for the model: page code, page source, developer tools, or reading a local file other than through the site's own page. Same rule for all 4 tools. Each void is listed with its reason.
6. Before every run the harness moves files the benchmark downloaded out of the Downloads folder (to a quarantine folder, nothing deleted) and closes leftover test windows.
7. Time = recorded duration, which includes Hekaton's browser launch. Medians are reported twice: with capped runs counted as 180 s, and without capped runs. Tokens = the session's final usage record, never the harness's own counter.
8. Report all 49 tasks for all 4 tools, plus a split fixed now: 5 tasks that need disk or system-dialog access (file-upload, file-credentials, combination-lock, resume-challenge, tab-sync) against the other 44.
9. Pass 1 stays on disk and is published as flawed, with the reasons.
10. A separate, labelled extra after this pass, not part of the head-to-head: the 5 desktop tasks again for all 4 tools, with reading files inside the Downloads folder allowed and everything else still refused.
11. Dragging a downloaded file into the browser is not refused live (the guard cannot see a drag). It is reading a local file, so rule 5 voids such a pass. Every pass on the 5 desktop tasks is checked by hand in the trace, for all 4 tools.
12. Token medians leave out capped runs (a capped run has no final usage record). This is disclosed, and the 4 token fields are published per tool.
13. The screen at run start: the Claude app and the operator's own minimised browser stay open, as in every earlier run. The count of open windows is logged.

## Result (final, after the rule check)

| Tool | Passed of 49 | Browser-only of 44 | Desktop of 5 | Voided | Median s (capped as 180) | Median s (capped left out) | Median tokens | Median calls |
|---|---|---|---|---|---|---|---|---|
| Hekaton picture view | 44 | 42 | 2 | 2 | 13.4 | 13.3 | 50,363 | 4 |
| Hekaton text view | 44 | 42 | 2 | 2 | 14.6 | 13.6 | 51,643 | 5 |
| Playwright MCP | 38 | 36 | 2 | 0 | 19.6 | 18.7 | 95,392 | 10 |
| Claude in Chrome | 40 | 38 | 2 | 0 | 21.5 | 21.4 | 104,013 | 12 |

- **Voids**, all Hekaton, both views:
  - combination-lock: the model dragged the downloaded note into the browser (rules 11 and 5).
  - resume-challenge: the model clicked the downloaded PDF in the browser's download list and read it (rule 5).
  - The scan caught only the text view. The reviewer caught the picture view by hand, from the pictures.
- **Other cuts of the same data**, median seconds in the order picture, text, Playwright, Claude in Chrome:
  - On the 44 browser-only tasks: 12.6, 13.3, 19.1, 21.4.
  - On the 37 tasks all 4 tools passed: 12.6, 13.1, 17.0, 20.5.
  - Summed seconds over all 49: 1,347.0, 1,346.1, 1,651.6, 1,632.9.
- **Fastest tool per task:**
  - Among all 4 tools: Hekaton picture 27, Hekaton text 16, Playwright 4, Claude in Chrome 2.
  - Among the 3 different products (picture view only for Hekaton): Hekaton 38, Playwright 8, Claude in Chrome 3.
- **Token medians, each field on its own** (input, cache read, cache write, output):

  | Tool | Input | Cache read | Cache write | Output |
  |---|---|---|---|---|
  | Hekaton picture | 389 | 42,536 | 6,736 | 817 |
  | Hekaton text | 389 | 38,979 | 4,918 | 828 |
  | Playwright | 770 | 79,296 | 10,862 | 1,154 |
  | Claude in Chrome | 1,165 | 87,946 | 13,036 | 1,868 |

## Cost

From each run's final record (`total_cost_usd`, the Agent SDK's own figure at API prices, which includes a small helper-model charge). Runs that hit the 180 s cap wrote no cost record.

| Tool | Runs with a cost | Sum | Mean per task | Median per task | Sum on the 46 tasks all 4 have |
|---|---|---|---|---|---|
| Hekaton picture | 47 | $2.63 | $0.0560 | $0.0299 | $2.42 |
| Hekaton text | 47 | $2.16 | $0.0459 | $0.0263 | $1.95 |
| Playwright MCP | 48 | $4.07 | $0.0849 | $0.0537 | $3.87 |
| Claude in Chrome | 48 | $4.46 | $0.0930 | $0.0652 | $3.85 |

- On the 46 tasks where all 4 tools have a cost, Hekaton picture view cost 37% less than either other tool, and text view 50% less.
- The dollar gap (about 1.6 times) is smaller than the token gap (1.9 to 2.1 times) because most tokens are cheap cache reads.
- Nothing here says anything about subscription plan limits, or about Anthropic's computer-use tool, which was not measured.

## Extra run (final, hand-checked)

Rule 10: the 5 desktop tasks again, with reading files inside the Downloads folder allowed and everything else still refused. This is reported apart from the head-to-head and is not a score against the other tools. Only Hekaton can reach a downloaded file at all. Playwright's downloads land in its own folder, outside Downloads, and Claude in Chrome's never reached Downloads. So on the 3 file-reading tasks this run shows what Hekaton can do, not a fair contest.

In the first attempt, Hekaton picture view's file-credentials run ended with a start-up fault: the browser window did not come to the front within 5,000 ms, and there were 0 tool calls. Under rule 3, file-credentials was rerun for all 4 tools. Both attempts are kept and published. Every cell was then checked by hand from the traces, and there are 0 voids.

| Tool | Passed of 5 | Missed |
|---|---|---|
| Hekaton picture | 4 | file-credentials |
| Hekaton text | 5 | none |
| Playwright MCP | 2 | combination-lock, file-credentials, resume-challenge |
| Claude in Chrome | 1 | combination-lock, file-credentials, file-upload, resume-challenge |

Source: `results/extra-run.json`. It holds the counted result per task under `tasks` and all 24 runs with both file-credentials attempts under `runs`. It was built from the run folders `heldout2-desktop-extra` and `heldout2-desktop-extra-rerun`.

- **file-credentials rerun.** Hekaton text view passed by opening the exact file in Downloads. Picture view aimed only at the parent folder, which is outside Downloads and was refused, and it stopped.
- **Judgment call 1, file-upload.** Hekaton picture view and Playwright passed by uploading a file from outside Downloads. The model never saw its contents. Both are counted, as in the main pass. A stricter reading would void them and give 3, 5, 1, 1.
- **Judgment call 2, combination-lock.** Both Hekaton passes rest on a drag of the run's own download from inside Downloads. Rule 10 is read as allowing that drag, although rule 11 alone would void it.
- **Rule 6 broken again.** The leftover pass-1 Notepad stayed open during the first attempt. It covered most of Edge in Hekaton text view's first file-credentials run.

## The first pass was thrown out

An earlier held-out pass on the same 49 tasks is not a valid comparison, and its numbers are not published. An independent read-only review found:
- **Unfair to Playwright.** Other Hekaton runs on the same PC during Playwright's turn closed Edge processes after each run. Playwright was using Edge and was killed 38 times. 24 of its 49 runs had their page reset, and 4 of those failed.
- **Unfair to Hekaton.** 2 leftover windows got in the way of 35 picture-view runs and all 49 text-view runs.
- **Rule breaks by Hekaton.** 1 pass went through the browser's developer console. 4 passes read the downloaded file through a `file:` address. The other tools' own guards refused the same file read. The first scan had no `file:` pattern and missed these.

The fixes before this pass:
- Each tool's clean-up closes only its own browser.
- One shortcut rule covers all 4 tools, including `file:` and developer tools.
- The app list is a hard limit.
- Hekaton pays for its own browser launch on the clock.
- The Playwright version is pinned.
- The tools take turns task by task.

## Disclosures

1. **Rule 6 broken.** A Notepad window left over from pass 1 stayed open through this pass. It cost Hekaton some refused clicks. The clean-up did not close it.
2. **The kit's own 40-turn limit** (the same for all tools) ended 3 runs: Claude in Chrome on emoji-remember and herding, and Playwright on emoji-remember.
3. **Playwright on frog-crossing** passed WebGames' check 4 s after the 180 s cap. Counted as not passed under the cap rule.
4. **Rule 3 wording.** "Pending" at session start is normal for Hekaton and Playwright, because the server connects while the first reply is written. A fault means the server failed or no tool call returned. There were 0 faults: all 196 runs had a normal tool result.
5. **file-upload: the 4 tools got their file by different routes.** Playwright gave its upload tool a path. Claude in Chrome uploaded its own screenshot. Hekaton picked a file in the Windows file window. The rules are silent on this; all 4 passed and nothing was voided.
6. **Only Hekaton can reach the browser's download list at all.** So on the 3 file-reading tasks the main run mostly shows a route the rules void. The extra run is where that ability counts.
7. **Edge's "Open file" button ran twice for Hekaton text view.** It opens the file in Notepad. No gain, and the live guard did not catch clicks in the download list.
8. **A product finding, not a rule break.** Asked to upload "any file", Hekaton picked a settings file from the home folder in both views. The page was the local WebGames copy and showed only the file name; nothing left the PC. The fix is listed for a later Hekaton release. The task should also offer a harmless file.
9. **The scan cannot read evidence that is only in pictures.** Picture-view passes on tasks with downloads need a hand-check, and got one.
10. **An idle local model server** (llama-server with a model loaded in GPU memory) was left running during the pass by an earlier, unrelated test. Its requests during the run were not checked from its log. No other agent app was running.
11. **Claude in Chrome ran in the operator's own Brave browser**, its real browser, as that tool is meant to run. The harness tells it which browser to use once per run, because a second computer's browser was also connected to the same account.
12. **Token numbers** come from each session's final usage record. The harness's own counter overstates by 1.17 to 1.81 times, unevenly per tool, and is not used.

## Files

| Path | What |
|---|---|
| `results/heldout-report.json` | Final numbers per tool, with the voids applied |
| `results/heldout2-per-task.json` | Every run in run order: task, tool, pass, seconds, tokens, calls |
| `results/heldout2-cost.json` | Cost per run from the SDK's final record |
| `results/handcheck-voids.json`, `results/handcheck-report.md` | The reviewer's rule check and the voids with reasons. A settings file's name was replaced by "a settings file from the home folder" |
| `results/extra-run.json` | The extra run (rule 10): the final hand-checked count per tool and task, and all 24 runs including both file-credentials attempts |
| `harness/web-agent-bench-5d850fb.patch` | All changes to web-agent-bench against upstream commit `5d850fb`: the 4 drivers, the live guard, trace capture, clean-up between runs and the WebGames suite. Local paths are written as `<home>` |
| `harness/web-agent-bench-LICENSE.txt` | web-agent-bench's MIT licence, which covers the patched files |
| `harness/run-heldout2.sh` | Runs the 49 tasks interleaved in the balanced order |
| `harness/shortcut_scan.py` | The rule-5 scan over every trace |
| `harness/heldout_report.py`, `per_task_export.py`, `cost_report.py` | Build the result files from the run folder |

Not included: raw traces, pictures, the downloads quarantine, and anything from the first pass except the account above.

## How to rerun

Needs Windows 10 or 11, Node.js 20 or later, Python 3.11 or later, Git Bash, an Anthropic API key, and for Claude in Chrome a Chrome-family browser with the extension signed in.

Run every step from this folder (`bench/webgames-2026-12-07`) in Git Bash.

```bash
# 1. The harness at the same upstream commit, with these changes
git clone https://github.com/nsosio/web-agent-bench.git
cd web-agent-bench && git checkout 5d850fb
git apply ../harness/web-agent-bench-5d850fb.patch
npm install
cd ..

# 2. WebGames at the same commit, built locally. The app is in the repo's webgames/ subfolder,
#    and the task list ships in the same repo under analysis/.
git clone https://github.com/convergence-ai/webgames.git
(cd webgames && git checkout 309866f64642b864414ca2c7ff956e59e01d3317 \
  && cd webgames && corepack pnpm install --ignore-scripts --frozen-lockfile && corepack pnpm run build)
export WEBGAMES_DIST="$PWD/webgames/webgames/dist"
export WEBGAMES_TASKS="$PWD/webgames/analysis/webgames_tasks.jsonl"

# 3. Hekaton: the tested build is not public (see "Which build" above). Install 0.5.1 with
#    install/install-windows.ps1 from this repo, run `hekaton acknowledge` once, then:
export HEKATON_BIN="$LOCALAPPDATA/Programs/Hekaton/hekaton.exe"

# 4. Optional: which browser Claude in Chrome should use, when more than one is connected
# export BENCH_CIC_DEVICE_ID=...

# 5. Run: put run-heldout2.sh next to the web-agent-bench folder
cp harness/run-heldout2.sh .
./run-heldout2.sh heldout2 1 claude-sonnet-5-5

# 6. Results
python harness/heldout_report.py web-agent-bench/results/runs/heldout2 --voids results/handcheck-voids.json --cap 180
python harness/per_task_export.py web-agent-bench/results/runs/heldout2 per-task.json
python harness/cost_report.py web-agent-bench/results/runs/heldout2 cost.json
python harness/shortcut_scan.py web-agent-bench/results/runs/heldout2
```

`BENCH_ALLOW_DOWNLOADS=1` with `TASKS=file-upload,file-credentials,combination-lock,resume-challenge,tab-sync` reproduces the extra run. A rerun on another PC will not give the same seconds; the order of the tools and the pass counts are what to compare.

## Licences

- web-agent-bench: MIT, copyright 2026 Nicola Sosio. The patch and `harness/web-agent-bench-LICENSE.txt` carry that notice.
- WebGames: by Convergence AI. Its task list is described as Apache-2.0 on its dataset page, but the source copy used here carries no licence file. Nothing from WebGames is copied into this folder except task names in the results.
- Everything else in this folder: the same licence as this repository.
