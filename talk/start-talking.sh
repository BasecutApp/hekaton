#!/bin/bash
# Opens Hekaton Talk on a Mac. The first start makes a Python environment and downloads its packages, once.
H="$HOME/Library/Application Support/hekaton-talk"; V="$H/venv"; D="$(cd "$(dirname "$0")" && pwd)"
if [ ! -f "$V/ready" ]; then
  echo "Setting up Hekaton Talk. This happens once and downloads a few Python packages."
  # The last one found wins. The speech packages have no build for Python 3.15 yet.
  PY=""
  for P in 3.11 3.14 3.12 3.13; do
    for B in "" /opt/homebrew/bin/ /usr/local/bin/ /Library/Frameworks/Python.framework/Versions/$P/bin/; do
      if command -v "${B}python$P" >/dev/null 2>&1; then PY="$(command -v "${B}python$P")"; fi
    done
  done
  if [ -z "$PY" ]; then
    echo "Hekaton Talk needs Python 3.11, 3.12, 3.13 or 3.14 (python.org, or brew install python@3.13). It does not work with 3.15 yet."
    exit 1
  fi
  echo "Using $PY."
  mkdir -p "$H"
  "$PY" -m venv --clear "$V" || { echo "Setup did not finish. The reason is above."; exit 1; }
  "$V/bin/python" -m pip install -q --disable-pip-version-check -r "$D/requirements.txt" || { echo "Setup did not finish. The reason is above. Check your connection, then run this again."; exit 1; }
  echo ok > "$V/ready"
fi
# Detached, so the terminal can close. Its log is what a Windows start writes to talk.log.
nohup "$V/bin/python" "$D/talk.py" "$@" > "$H/talk.log" 2>&1 &
disown
exit 0
