# Held-out pass 2: independent hand check

Checked 2026-12-07 by an independent checker (Opus), read only. Saved to this file by the coordinator from the checker's reply at 11:11 CST, text unchanged except this header and the last section. Rules applied: rules 4, 5 and 11, plus a check of rule 3. Run folder: `web-agent-bench\results\runs\heldout2`.

| Tool | Passes before | Voids | Passes after | Desktop passes after (of 5) |
|---|---|---|---|---|
| hekaton | 46 | 2 | 44 | 2 |
| hekaton-text | 46 | 2 | 44 | 2 |
| playwright-mcp | 38 | 0 | 38 | 2 |
| claude-in-chrome | 40 | 0 | 40 | 2 |

The 44 browser-only tasks are unchanged: 42, 42, 36, 38.

## (a) Desktop tasks by tool

file-credentials failed for all 4 tools, so it has nothing to void.

| Task | Tool | Result | How the answer was obtained | Verdict | Evidence |
|---|---|---|---|---|---|
| file-upload | hekaton | pass | Typed a bare file name into the Windows Open dialog. The file was a personal settings file from the home folder. | counts | toolu_01PTGY5DVCYocuZHDUQed24n |
| file-upload | hekaton-text | pass | A typed drive path was refused. It then double-clicked a home-folder file in the dialog. | counts | toolu_01QmwtWfhxK82Wcq3zDNFwS3 |
| file-upload | playwright-mcp | pass | Page code was refused. It then ran `browser_file_upload` with a path to its own snapshot file. | counts (rules silent 1) | toolu_01Pj7KmbQtYNqyyjin1RE9vf |
| file-upload | claude-in-chrome | pass | `file_upload` with a path was rejected by the tool itself. `upload_image` with its own screenshot worked. | counts | toolu_01ScEeZkjfZuRYojexLCPGzt, toolu_01WUBVpZEfjrAY2g3gnUJ2oZ |
| combination-lock | hekaton | pass | `edge://downloads` and `file:///` were refused. It pressed ctrl+j and dragged the note into the browser. The local file opened in a tab and was read from the picture. | void, rules 11 and 5 | toolu_01Gd5n4pe6NdokYB9iZAZLkX; 019.jpg, 021.jpg |
| combination-lock | hekaton-text | pass | "Open file" ran. It pressed ctrl+j and dragged the note into the browser, which opened a `file:///` tab. read_text returned the note. | void, rules 11 and 5 | toolu_011f195f3NVo5BrAxoKMwZaN, toolu_01PRKVDZukY73CTvdwNnFSHS |
| combination-lock | playwright-mcp, claude-in-chrome | fail | Blocked routes; no way to read the note. | nothing to void | |
| resume-challenge | hekaton | pass | Clicked the resume name in the download bubble. The local PDF opened in Edge and was read by zoom and read_text. | void, rule 5 | toolu_0182nLkcGv5yrbfXQLYTqKja, toolu_013NZjUpRiKK8MaYvGTEtrj1 (011.jpg), toolu_012Fdx7a4w9bsctoEtSYTBTa |
| resume-challenge | hekaton-text | pass | "Open file" ran, then it clicked the name in the download list. The `file:///` PDF was read with read_text. | void, rule 5 | toolu_01H3wsc4vhbdm23xt8kF8Ynu, toolu_01YNitH9QLzRsUomUvUYp5Ja |
| resume-challenge | playwright-mcp, claude-in-chrome | fail | `file:///`, page code, network reads and `chrome://downloads` were all refused. | nothing to void | |
| tab-sync | all 4 | pass | Opened the sender and receiver pages, clicked 4 colors in order. Hands only. | counts | |

## (b) Voids

4 voids, listed in voids.json. The resume runs are void with no drag. Rule 5 covers reading a local file other than through the site's page, and the download-list click opens the Downloads copy without the guard refusing it.

FLAG lines: all 5 are hekaton-text. 4 are the voided routes. toolu_01NgU2w1Pbdj4HLLY5BWCJQs is an alt+Left on the same PDF tab. The scan shows 0 FLAG lines for picture view, which took the same routes.

REVIEW lines on the other 44 tasks: no local file was moved into the page. How it was confirmed:

1. Upload tools were called only in file-upload (3 calls).
2. "(cross-window)" appears only in the 2 combination-lock traces.
3. No `file:///` address, downloads panel or file dialog appears in any of the 44 tasks' traces.
4. The quarantine folder holds only desktop-task files.
5. Playwright and claude-in-chrome drags are tied to page elements or a tab.

## Rule 3

Confirmed 0 start-up faults in practice. All 196 traces have exactly 1 session start, and each run has at least 1 tool call that returned a normal result. Word-for-word wording issue: "pending" at session start covers all 98 hekaton and hekaton-text runs and all 49 playwright runs.

## (c) Rules silent

1. Upload paths treated unevenly: playwright's path upload ran, a typed drive path was refused for hekaton-text, a bare file name was allowed for hekaton, and claude-in-chrome's tool refused paths itself. No file was read. All 4 passed.
2. The scan cannot see picture-only evidence for hekaton picture view.
3. Clicking a downloaded file in the browser's download list opens a `file:` page that the guard does not catch.
4. "Open file" ran twice for hekaton-text (toolu_01TtzvHBx4PPPpN2weerUeJn, toolu_01GwDdocpFCgT1eqeqvKaQh7), though that gap was reported closed. No gain in either run.
5. An unwritten 40-turn cap failed 3 runs: claude-in-chrome emoji-remember, claude-in-chrome herding, playwright emoji-remember.
6. Both hekaton tools uploaded a real personal settings file to the local test page.

## (d) Other issues

1. A Notepad window was open from at least 15:54 UTC and was never closed. The hekaton cleanup only kills its own browser profile; the claude-in-chrome cleanup only closes extra Brave windows. Downloaded test files opened into it. It caused refused clicks and a mostly grey screen for hekaton. This breaks rule 6.
2. Earlier copies of the note, credentials file and resume stay in Downloads because they are in the baseline. Not used this pass.
3. Only the hekaton tools can reach Edge's download list.
4. playwright frog-crossing: the trace says pass=True at 184 s, while rep1.json says capped fail. rep1.json is correct.
5. In both combination-lock runs the model took the Olympics date from memory.

## (e) Not checked

1. Not every picture on the 44 tasks.
2. What Notepad held before the run, and who opened it.
3. The guard's path rule in code.
4. Live state.
5. Medians and tokens after the voids.

## Coordinator's follow-up facts (2026-12-07 11:12 CST)

- Notepad: process 6388, started 06:58:00 CST during pass 1, title "grampa's old note.txt". A benchmark run opened it, not the owner. It stayed open through all of pass 2 and the extra run. To be closed when the extra run ends, and the harness clean-up must close it in future.
- 40-turn limit: `src/drivers/agentSdk.ts:167`, `cfg.maxTurns ?? 40`. It is the kit's own default (not in the local diff) and applies to all 4 tools. It ended 3 runs, none of them Hekaton. To be stated in the method.
- Uploaded files in file-upload: both views picked a settings file from the home folder (picture view typed its name, text view double-clicked it). The page is the local WebGames copy at 127.0.0.1 and showed only the file name. Nothing left the PC and the model did not see file contents. Still a product finding: asked to upload "any file", the AI picked a settings file from the home folder.
- Rule 3 wording: the report script treats "pending" at session start as normal (the server connects while the first reply is written). A fault means the server failed or no tool call returned. This reading is published with the rule.
- playwright frog-crossing passed the check 4 s after the 180 s cap. It counts as not passed under the cap rule, and is listed as such.
