#!/bin/bash
# Set up Hekaton's ear on this Mac, so you can say "hey Hekaton" to the AI app that drives Hekaton.
# It ships inside hekaton.app (Contents/Resources/voice.sh, next to Contents/Resources/ear) and is
# run by install-mac.sh and `hekaton setup` when you say yes to voice. Safe to run again: it only
# adds what is missing, then starts the ear again.
#
# 1. Python: python3.11 to python3.14 when you have one, otherwise a private Python 3.12 that only
#    Hekaton uses (fetched with uv, pinned and checked by hash), in
#    ~/Library/Application Support/hekaton-ear/python.
# 2. The speech packages, in ~/Library/Application Support/hekaton-ear/venv (no pip cache kept).
# 3. The two small speech readers (tiny and base, about 220 MB). The big one is only fetched on
#    first use, when there is room for it.
# 4. A LaunchAgent (org.hekaton.ear) that starts the ear when you log in. The Mac asks once for
#    the microphone.
#
# Environment: HEKATON_INSTALL_PYTHON=private always uses the private Python (tests);
# HEKATON_INSTALL_NO_START=1 writes the LaunchAgent without starting it.
set -euo pipefail

RES="$(cd "$(dirname "$0")" && pwd)"
EAR="$RES/ear"
SUPPORT="$HOME/Library/Application Support/hekaton-ear"
VENV="$SUPPORT/venv"
RECORD="$SUPPORT/installed.txt"
LABEL="org.hekaton.ear"
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
LOG_DIR="$HOME/Library/Logs/hekaton"
UV_VERSION="0.14.0"
case "$(uname -m)" in
  arm64)
    UV_ASSET="uv-aarch64-apple-darwin"
    UV_SHA="9f29a3f22aff771cb5695eb5e3f77e359177e6d09ea0278b0aa3928ec6b63fb1"
    ;;
  *)
    UV_ASSET="uv-x86_64-apple-darwin"
    UV_SHA="07fdb9ee2c47f75a690aa112499a47795d16f4d4c6003e1fb039d129a7f75f45"
    ;;
esac

say() { printf '==> %s\n' "$*"; }
die() {
  printf 'ERROR: %s\n' "$*" >&2
  exit 1
}

[ "$(uname -s)" = Darwin ] || die "voice.sh is for macOS."
[ -f "$EAR/ear.py" ] || die "The ear is missing from $EAR. Install Hekaton again."
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$SUPPORT" "$LOG_DIR"
touch "$RECORD"

req="$EAR/requirements.txt"
hash=$(shasum -a 256 "$req" | cut -d' ' -f1)
if [ -x "$VENV/bin/python" ] && grep -q "$hash" "$VENV/ready" 2>/dev/null; then
  say "The Python setup for voice is already there"
else
  py=""
  if [ "${HEKATON_INSTALL_PYTHON:-}" != private ]; then
    # The speech packages have no build for Python 3.15 yet. The last one found wins.
    for v in 3.11 3.14 3.12 3.13; do
      if command -v "python$v" >/dev/null 2>&1; then py="python$v"; fi
    done
  fi
  if [ -n "$py" ]; then
    say "Setting up voice with $py (Python packages, about 2 minutes)"
    "$py" -m venv --clear "$VENV"
    "$VENV/bin/python" -m pip install -q --disable-pip-version-check --no-cache-dir -r "$req" \
      || die "Could not install the speech packages. Check your connection, then run: hekaton update"
  else
    say "Fetching uv $UV_VERSION, which sets up a private Python for Hekaton (15 to 18 MB)"
    curl -fsSL -o "$WORK/uv.tar.gz" "https://github.com/astral-sh/uv/releases/download/$UV_VERSION/$UV_ASSET.tar.gz"
    [ "$(shasum -a 256 "$WORK/uv.tar.gz" | cut -d' ' -f1)" = "$UV_SHA" ] \
      || die "The uv download does not match its known hash; voice was not set up."
    tar -xzf "$WORK/uv.tar.gz" -C "$WORK"
    uv="$WORK/$UV_ASSET/uv"
    export UV_PYTHON_INSTALL_DIR="$SUPPORT/python" UV_CACHE_DIR="$WORK/uv-cache"
    say "Setting up voice with a private Python 3.12 (Python and packages, about 2 minutes)"
    "$uv" venv --quiet --clear --python 3.12 --python-preference only-managed "$VENV"
    "$uv" pip install --quiet --python "$VENV/bin/python" -r "$req" \
      || die "Could not install the speech packages. Check your connection, then run: hekaton update"
    grep -qx "python $SUPPORT/python" "$RECORD" || echo "python $SUPPORT/python" >>"$RECORD"
  fi
  printf 'ok\n%s\n' "$hash" >"$VENV/ready"
fi

# Only the readers this fetched are listed for the uninstaller: the speech cache can be shared
# with other programs.
say "Fetching the small speech readers (tiny and base, about 220 MB, once)"
cat >"$WORK/fetch.py" <<'EOF'
import os, sys
from huggingface_hub import constants
from faster_whisper.utils import _MODELS, download_model
for name in sys.argv[1:]:
    folder = os.path.join(constants.HF_HUB_CACHE, "models--" + _MODELS[name].replace("/", "--"))
    had = os.path.isdir(folder)
    download_model(name)
    if not had:
        print(folder)
EOF
"$VENV/bin/python" -I "$WORK/fetch.py" tiny base >"$WORK/fetched.txt" \
  || die "Could not fetch the speech readers. Check your connection, then run: hekaton update"
while IFS= read -r folder; do
  [ -n "$folder" ] && echo "model $folder" >>"$RECORD"
done <"$WORK/fetched.txt"

say "Starting the ear when you log in ($PLIST)"
mkdir -p "$(dirname "$PLIST")"
launchctl bootout "gui/$(id -u)/$LABEL" >/dev/null 2>&1 || true
# PYTHONDONTWRITEBYTECODE: the ear lives inside the signed app, which must not change.
cat >"$PLIST" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>$LABEL</string>
	<key>ProgramArguments</key>
	<array>
		<string>$VENV/bin/python</string>
		<string>-B</string>
		<string>$EAR/ear.py</string>
	</array>
	<key>EnvironmentVariables</key>
	<dict>
		<key>PYTHONDONTWRITEBYTECODE</key>
		<string>1</string>
	</dict>
	<key>RunAtLoad</key>
	<true/>
	<key>ProcessType</key>
	<string>Interactive</string>
	<key>StandardOutPath</key>
	<string>$LOG_DIR/ear.log</string>
	<key>StandardErrorPath</key>
	<string>$LOG_DIR/ear.log</string>
</dict>
</plist>
EOF
plutil -lint "$PLIST" >/dev/null || die "Wrote an invalid plist: $PLIST"
if [ "${HEKATON_INSTALL_NO_START:-0}" != 1 ]; then
  launchctl bootstrap "gui/$(id -u)" "$PLIST" || die "launchctl could not start the ear"
  say 'The ear is on. Say "hey Hekaton", then what you want. The Mac asks once for the microphone.'
fi
