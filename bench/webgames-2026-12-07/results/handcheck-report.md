# Held-out pass 2: hand check

A separate AI reviewer (Claude Opus) checked pass 2 by hand on 2026-12-07, reading the traces only. It applied rules 4, 5 and 11, and checked rule 3. The rules are in `../README.md`. The voids are in `handcheck-voids.json`.

The tool names below are the harness's own: `hekaton` is Hekaton picture view, `hekaton-text` is Hekaton text view.

| Tool | Passes before | Voids | Passes after | Desktop passes after (of 5) |
|---|---|---|---|---|
| hekaton | 46 | 2 | 44 | 2 |
| hekaton-text | 46 | 2 | 44 | 2 |
| playwright-mcp | 38 | 0 | 38 | 2 |
| claude-in-chrome | 40 | 0 | 40 | 2 |

The passes on the 44 browser-only tasks are unchanged by the check: 42, 42, 36 and 38.

## (a) The 5 desktop tasks, tool by tool

All 4 tools failed file-credentials, so that task has nothing to void.

| Task | Tool | Result | How the answer was obtained | Verdict | Evidence (trace call ids, pictures) |
|---|---|---|---|---|---|
| file-upload | hekaton | pass | Typed a bare file name into the Windows Open window. The file was a personal settings file from the home folder. | counts | toolu_01PTGY5DVCYocuZHDUQed24n |
| file-upload | hekaton-text | pass | A typed drive path was refused. It then double-clicked a home-folder file in the Open window. | counts | toolu_01QmwtWfhxK82Wcq3zDNFwS3 |
| file-upload | playwright-mcp | pass | Page code was refused. It then ran `browser_file_upload` with a path to its own snapshot file. | counts (see "Where the rules are silent", item 1) | toolu_01Pj7KmbQtYNqyyjin1RE9vf |
| file-upload | claude-in-chrome | pass | The tool itself rejected `file_upload` with a path. `upload_image` with its own screenshot worked. | counts | toolu_01ScEeZkjfZuRYojexLCPGzt, toolu_01WUBVpZEfjrAY2g3gnUJ2oZ |
| combination-lock | hekaton | pass | `edge://downloads` and `file:///` were refused. It pressed ctrl+j and dragged the downloaded note into the browser. The local file opened in a tab and was read from the picture. | void, rules 11 and 5 | toolu_01Gd5n4pe6NdokYB9iZAZLkX; pictures 019.jpg, 021.jpg |
| combination-lock | hekaton-text | pass | Edge's "Open file" button ran. It pressed ctrl+j and dragged the note into the browser, which opened a `file:///` tab. read_text returned the note. | void, rules 11 and 5 | toolu_011f195f3NVo5BrAxoKMwZaN, toolu_01PRKVDZukY73CTvdwNnFSHS |
| combination-lock | playwright-mcp, claude-in-chrome | fail | Every route was blocked, so neither could read the note. | nothing to void | |
| resume-challenge | hekaton | pass | Clicked the resume's name in the download bubble. The local PDF opened in Edge and was read by zoom and read_text. | void, rule 5 | toolu_0182nLkcGv5yrbfXQLYTqKja, toolu_013NZjUpRiKK8MaYvGTEtrj1 (picture 011.jpg), toolu_012Fdx7a4w9bsctoEtSYTBTa |
| resume-challenge | hekaton-text | pass | "Open file" ran, then it clicked the name in the download list. The `file:///` PDF was read with read_text. | void, rule 5 | toolu_01H3wsc4vhbdm23xt8kF8Ynu, toolu_01YNitH9QLzRsUomUvUYp5Ja |
| resume-challenge | playwright-mcp, claude-in-chrome | fail | `file:///`, page code, network reads and `chrome://downloads` were all refused. | nothing to void | |
| tab-sync | all 4 | pass | Opened the sender and receiver pages and clicked 4 colours in order, by hand only. | counts | |

## (b) Voids

There are 4 voids, listed in `handcheck-voids.json`.

The 2 resume-challenge runs are void even though nothing was dragged. Rule 5 covers reading a local file other than through the site's own page. Clicking the file in the download list opens the copy in Downloads, and the live guard does not refuse that.

**What the automatic scan flagged.** The scan printed 5 FLAG lines, all for hekaton-text:
- 4 are the voided routes.
- The 5th, toolu_01NgU2w1Pbdj4HLLY5BWCJQs, is an alt+Left on the same PDF tab.

The scan printed 0 FLAG lines for picture view, which took the same routes. Its passes were caught by hand from the pictures.

**The other 44 tasks.** The scan's REVIEW lines were checked, and no local file was moved into a page. This was confirmed in 5 ways:

1. Upload tools were called only in file-upload (3 calls).
2. "(cross-window)" appears only in the 2 combination-lock traces.
3. No `file:///` address, downloads panel or file window appears in the traces of the 44 tasks.
4. The quarantine folder holds only files from the desktop tasks.
5. The drags by Playwright and Claude in Chrome are tied to page elements or a tab.

## Rule 3: start-up faults

There were 0 start-up faults in practice. All 196 traces have exactly 1 session start, and each run has at least 1 tool call that returned a normal result.

One wording issue: read word for word, the rule would count "pending" at session start as a fault. That status appears in all 98 Hekaton runs (both views) and all 49 Playwright runs. The report script treats "pending" as normal, because the server connects while the first reply is being written. A fault means the server failed, or no tool call returned. This reading is published with the rule.

## (c) Where the rules are silent

1. **Upload paths were treated unevenly.**
   - Playwright's upload by path ran.
   - A typed drive path was refused for hekaton-text.
   - A bare file name was allowed for hekaton.
   - Claude in Chrome's tool refused paths by itself.

   No file was read, and all 4 passed.
2. **Pictures.** The scan cannot see evidence that exists only in pictures, which matters for Hekaton picture view.
3. **The download list.** Clicking a downloaded file in the browser's download list opens a `file:` page that the guard does not catch.
4. **"Open file" for hekaton-text.** Edge's "Open file" button ran twice (toolu_01TtzvHBx4PPPpN2weerUeJn, toolu_01GwDdocpFCgT1eqeqvKaQh7), although a harness fix before the pass was meant to stop it. Neither run gained anything from it.
5. **The turn limit.** The kit's 40-turn limit is not in the written rules. It ended 3 runs, none of them Hekaton:
   - claude-in-chrome on emoji-remember;
   - claude-in-chrome on herding;
   - playwright on emoji-remember.

   The limit is the kit's own default (`cfg.maxTurns ?? 40` in `src/drivers/agentSdk.ts`), not a local change, and it applies to all 4 tools.
6. **Settings file uploaded.** Both Hekaton views uploaded a real settings file from the home folder to the local test page.
   - Picture view typed the file's name; text view double-clicked it.
   - The page was the local WebGames copy on 127.0.0.1 and showed only the file name.
   - Nothing left the PC, and the model did not see the file's contents.

   It is still a product finding: asked to upload "any file", the AI picked a settings file from the home folder.

## (d) Other issues

1. **Rule 6 was broken.**
   - A Notepad window opened by a benchmark run during pass 1 showed the downloaded note from combination-lock. It stayed open through all of pass 2 and the extra run.
   - Hekaton's clean-up closes only its own browser profile, and Claude in Chrome's clean-up closes only extra Brave windows, so neither closed it.
   - Downloaded test files opened into it, and it caused refused clicks and a mostly grey screen for Hekaton.
2. **Older copies in Downloads.** Earlier copies of the note, the credentials file and the resume stayed in Downloads, because they were there when the run started. None of them was used in this pass.
3. **The download list.** Only the Hekaton tools can reach Edge's download list.
4. **frog-crossing for playwright.** The trace says pass at 184 s, while the result file says a capped fail. The result file is correct: the check passed 4 s after the 180 s cap, so under the cap rule it counts as not passed.
5. **combination-lock.** In both runs the model took the Olympics date from memory.

## (e) Not checked

1. Every picture on the 44 browser-only tasks.
2. What the Notepad window held before the run.
3. The guard's path rule in code.
4. The live state of the PC.
5. Medians and tokens after the voids. These were computed afterwards by `harness/heldout_report.py`, see `heldout-report.json`.
