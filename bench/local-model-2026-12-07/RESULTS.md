# Hekaton 0.5.1 driven by a local model, 2026-12-07

A free local model, Qwen4 35B-A3B, ran on one Windows PC with an RTX 3090 and drove Hekaton through the repo's own model test, `bench/model_ab.py`. With the text-only `simple` tools it passed 8 of the 8 tasks that count. With the `simple-vision` tools and screenshots shown to it, it passed 9 of 9. The 3 passes took 4 min 56 s of test time (5 min 16 s from the first start to the last finish), and the model cost nothing to run.

This is a brief check, not a large study. There was 1 run per pass and 9 of the suite's 10 tasks. These tasks are small pages and apps made for this test.

## The 3 passes

| Pass | Profile | Passed | Failed | Void | Not run | Wall time | Writing speed |
|---|---|---|---|---|---|---|---|
| 1 | `simple` (text only) | 8 | 0 | 1 | 1 | 1 min 56 s | 73.1 tokens/s |
| 2 | `simple-vision`, screenshots shown | 9 | 0 | 0 | 1 | 1 min 29 s | 73.6 tokens/s |
| 3 | `full` (text, screenshots hidden) | 7 | 2 | 0 | 1 | 1 min 31 s | 73.1 tokens/s |

- **Void:** the answer was right, but the run broke a rule of this test, so it does not count as a pass.
- **Not run:** `editor-save` was left out in every pass. On Windows it opens Notepad, and this test kept Notepad out.

## Per task

Each cell gives the result, the model turns used, and the seconds taken.

| Task | Pass 1 `simple` | Pass 2 `simple-vision` | Pass 3 `full` |
|---|---|---|---|
| read-order | pass, 3, 3.7 s | pass, 3, 3.2 s | pass, 2, 3.9 s |
| form-save | pass, 5, 5.5 s | pass, 5, 5.4 s | pass, 4, 5.0 s |
| radio-quiz | pass, 8, 12.1 s | pass, 8, 12.3 s | pass, 4, 6.2 s |
| long-bottom | pass, 7, 9.9 s | pass, 12, 26.8 s | fail, 3, 4.1 s |
| timed-dialog | pass, 4, 6.0 s | pass, 4, 8.7 s | pass, 9, 15.0 s |
| select-check | pass, 6, 8.8 s | pass, 6, 8.5 s | fail, 25, 34.6 s |
| calc-mul | pass, 3, 3.5 s | pass, 5, 11.4 s | pass, 6, 8.9 s |
| editor-save | not run | not run | not run |
| copy-between | pass, 5, 5.4 s | pass, 5, 5.6 s | pass, 6, 8.0 s |
| table-lookup | void, 21, 61.1 s | pass, 4, 7.1 s | pass, 4, 5.3 s |

The per-task numbers, including tokens, are in `pass1-simple.json`, `pass2-simple-vision.json` and `pass3-full.json` in this folder.

## Tokens

| Pass | Prompt tokens (harness sum, includes reused cache) | Completion tokens | New prompt tokens read by the server | Prompt reading speed |
|---|---|---|---|---|
| 1 | 136,753 | 3,442 | 12,225 | 802 tokens/s |
| 2 | 118,299 | 2,633 | 12,727 | 560 tokens/s |
| 3 | 199,420 | 3,633 | 11,883 | 781 tokens/s |

The writing and reading speeds come from llama-server's `/metrics` counters, read before and after each pass.

## What it could not do

1. **It opened Notepad without being asked (pass 1, table-lookup).** The model read the right row from the page as text. Then it tried a `view-source:` address, which Windows could not open. After that it opened Notepad, which brought an existing Notepad window to the front, pressed ctrl+o and typed the page's path. It then went back to the browser and gave the right total. Nothing was saved and no file was changed. The run is counted as void, not as a pass. Passes 2 and 3 never opened Notepad.
2. **Pass 3 failed 2 tasks.**
   - long-bottom: the model pressed End and answered with the wrong word.
   - select-check: it used all 25 turns without finishing.

   The `full` tool is built around screenshots, and this pass hides them, so it is expected to be the weakest (see `bench/README-model-ab.md`).
3. **Not tested:**
   - the `full --vision` pass;
   - repeat runs;
   - the `editor-save` task;
   - any task outside this suite.

## Setup

- **Code:**
  - Hekaton 0.5.1, tag v0.5.1 of this repo (commit 7a4539a).
  - The test is `bench/model_ab.py` with `bench/suites/model-ab.json`, unchanged.
  - Defaults: at most 25 turns, temperature 0, 1 run per pass.
- **Hekaton program:**
  - The released 0.5.1 Windows build.
  - The owner's safety profile was `open`.
- **Model:**
  - Qwen4 35B-A3B, an uncensored community fine-tune, as a GGUF file with the IQ4_XS quant.
  - Its vision projector (f16) ran on the CPU.
  - Before pass 2, one test image confirmed that the projector works.
- **Server:**
  - llama.cpp `llama-server`, build 13024 (commit 2ed8d0971), OpenAI-compatible endpoint on 127.0.0.1.
  - Context 262,144 tokens, f16 KV cache, flash attention on.
- **Thinking:**
  - The test sends no thinking setting, so the server default applied: thinking allowed, capped at 32,768 tokens.
  - Completion tokens stayed between 89 and 1,890 per task.
- **Machine:**
  - One Windows PC with an RTX 3090 (24 GB), Windows 11.
  - Hekaton drove the main monitor and the default browser.
  - No cloud model was used at any point.

## Exact commands

Run from `<repo>`, the repo root, where `<hekaton>` is the path to `hekaton.exe`. The shared part is:

```
python bench/model_ab.py --endpoint http://127.0.0.1:8090/v1 --model qwen4-35b-a3b-uncensored --hekaton <hekaton> --tasks bench/suites/model-ab.json --task read-order --task form-save --task radio-quiz --task long-bottom --task timed-dialog --task select-check --task calc-mul --task copy-between --task table-lookup --out <pass>.json --yes
```

Each pass adds:

| Pass | Extra flags |
|---|---|
| 1 | `--profile simple` |
| 2 | `--profile simple-vision --vision` |
| 3 | `--profile full` |

The `--task` list leaves out `editor-save`. The `--model` value is the model's name on this server; use your own.
