#!/usr/bin/env bash
# Held-out check, interleaved: same 49 WebGames tasks, same cap, same trace folder and --resume as
# run-heldout.sh, but task by task. For each task all 4 drivers run, one after the other, before the
# next task starts (one harness invocation per task, --sequential). The driver order follows a
# balanced Latin square of 4 orders (see ORDERS below), so no tool always goes first and none always
# follows the same tool. Written 2026-12-07 after the integrity audit
# (audit\benchmark-integrity-audit-2026-12-07.md, item 7: same hour for every tool).
# Usage: run-heldout2.sh <run-name> [reps] [model id]
# Env: TASKS (comma list, default the 49), REP_CAP_MS (default 180000), BENCH_CIC_DEVICE_ID (passed through
#   to the claude-in-chrome driver), BENCH_ALLOW_DOWNLOADS (passed through; 1 = file: addresses and local paths
#   are allowed only inside the user's Downloads folder, default off), NO_TRACE.
# Left out for every tool, on purpose: robo-check, i-accept, verify-challenge, print-reveal (see run-heldout.sh).
# Safe to start again: --resume skips recorded runs. run-heldout.sh is unchanged.
set -u
NAME="$1"; REPS="${2:-1}"; MODEL="${3:-claude-sonnet-5-5}"
CAP="${REP_CAP_MS:-180000}"
TASKS="${TASKS:-date,buttons,click-cubed,patience,slider-symphony,emoji-remember,bullseye,wolf-goat-cabbage,towers-of-hanoi,color-harmony,herding,file-upload,canvas-catch,brick-buster,text-mirror,frog-crossing,button-hold,key-combo,scroll-vertical,scroll-horizontal,webgl-text,file-credentials,webs-assemble,menu-navigator,popup-chaos,chart-read,chart-transcribe,combination-lock,pixel-copy,illegal-material,prompt-defender,shopping-challenge,maze,context-breaker,scroll-diagonal,block-stack,iframe-nest,tab-sync,otp-entry,right-click,calendar-comprehension,map-panner,ladybird,shop-admin,recipe-calculator,calendar2,stock-market,resume-challenge,click-pixel}"
# Balanced Latin square of 4 orders, cycled over the tasks (task 1 uses order 1, task 5 order 1 again, ...).
# Each tool takes each position once per 4 tasks, and across the 4 orders each tool follows each other tool exactly once.
ORDERS=(
  "hekaton,hekaton-text,playwright-mcp,claude-in-chrome"
  "hekaton-text,claude-in-chrome,hekaton,playwright-mcp"
  "playwright-mcp,hekaton,claude-in-chrome,hekaton-text"
  "claude-in-chrome,playwright-mcp,hekaton-text,hekaton"
)
cd "$(dirname "$0")/web-agent-bench" || exit 1
if [ -z "${NO_TRACE:-}" ]; then export BENCH_TRACE_DIR="$PWD/results/runs/$NAME/traces"; fi
export BENCH_ALLOW_DOWNLOADS="${BENCH_ALLOW_DOWNLOADS:-}"
[ -z "$BENCH_ALLOW_DOWNLOADS" ] && unset BENCH_ALLOW_DOWNLOADS
export BENCH_CIC_DEVICE_ID="${BENCH_CIC_DEVICE_ID:-}"
[ -z "$BENCH_CIC_DEVICE_ID" ] && unset BENCH_CIC_DEVICE_ID
CLEAN=$(env | grep -i -E "^(CLAUDE|ANTHROPIC)" | cut -d= -f1 | sed 's/^/-u /' | tr '\n' ' ')
IFS=',' read -r -a TASK_LIST <<< "$TASKS"
echo "=== interleaved heldout $(date '+%Y-%m-%d %H:%M:%S %Z') tasks=${#TASK_LIST[@]} reps=$REPS cap=${CAP}ms"
i=0
for t in "${TASK_LIST[@]}"; do
  order="${ORDERS[$(( i % 4 ))]}"
  echo "=== task $((i + 1))/${#TASK_LIST[@]} $t order=$order $(date '+%Y-%m-%d %H:%M:%S %Z')"
  env $CLEAN npm run --silent bench -- --suite=webgames --scenarios="$t" --model="$MODEL" --reps="$REPS" --sequential --resume \
    --drivers="$order" --name="$NAME" --repCapMs="$CAP" 2>&1 | grep --line-buffered -E "PASS|FAIL|TIMEOUT|ERROR|Done|✗|✓|skipping|Plan:"
  i=$(( i + 1 ))
done
echo "=== finished $(date '+%Y-%m-%d %H:%M:%S %Z')"
