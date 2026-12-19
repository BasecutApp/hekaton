#!/bin/bash
# run_pool.sh SET_DIR NAME JOBS STREAM...: sim.py once per recording, JOBS at a time, 2 threads each,
# at idle priority, into SET_DIR/res/NAME/<stream>.json. EAR (default ..) is the ear folder to test.
B=$1; V=$2; J=$3; shift 3
PY=${PY:-python}
mkdir -p "$B/res/$V"
printf '%s\n' "$@" | xargs -P "$J" -I{} sh -c "[ -f '$B/res/$V/{}.json' ] || $PY sim.py ${EAR:-..} '$B/res/$V/{}.json' '$B/{}.wav' --cache '$B/cache' --threads 2 2>&1 | grep -v Warning | sed 's/^/[{}] /'"
