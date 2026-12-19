#!/bin/bash
# Hekaton's ear on a Mac: listens for "hey Hekaton" and hands what you say to the AI app driving
# Hekaton. The first run makes its own Python setup in ~/Library/Application Support/hekaton-ear.
# The Mac asks once for the microphone (System Settings > Privacy & Security > Microphone, for the
# terminal or app that starts this).
set -euo pipefail
# Inside hekaton.app nothing may be written next to the ear (it would break the app's signature).
export PYTHONDONTWRITEBYTECODE=1
here="$(cd "$(dirname "$0")" && pwd)"
venv="$HOME/Library/Application Support/hekaton-ear/venv"
if [ ! -f "$venv/ready" ]; then
  echo "Setting up Hekaton's ear. This happens once and downloads a few Python packages."
  py=""
  # The speech packages have no build for Python 3.15 yet.
  for v in 3.11 3.14 3.12 3.13; do
    if command -v "python$v" >/dev/null 2>&1; then py="python$v"; fi
  done
  if [ -z "$py" ]; then
    echo "Hekaton's ear needs Python 3.11, 3.12, 3.13 or 3.14 (python.org or Homebrew)." >&2
    exit 1
  fi
  echo "Using $py."
  "$py" -m venv --clear "$venv"
  "$venv/bin/python" -m pip install -q --disable-pip-version-check -r "$here/requirements.txt"
  echo ok > "$venv/ready"
fi
exec "$venv/bin/python" "$here/ear.py" "$@"
