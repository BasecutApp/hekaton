#!/bin/bash
# Install or update Hekaton on macOS from a GitHub release. No Rust, no build:
#
#   curl -fsSL https://github.com/basecutapp/hekaton/releases/latest/download/install-mac.sh | bash
#
# It downloads hekaton-macos.zip, checks it against SHA256SUMS.txt (and against HEKATON_SHA256
# when you set it to the hash published in the README), installs hekaton.app into
# ~/Applications with its LaunchAgent, adds the MCP server to the AI apps it finds
# (`hekaton connect`), and the first time shows the safety notice and 4 setup questions. If you
# say yes to voice it sets up the ear ("hey Hekaton"): hekaton.app/Contents/Resources/voice.sh.
#
# Run it again to update (settings and answers stay); `hekaton update` does the same.
# `hekaton uninstall` removes everything it added.
#
# HEKATON_VERSION=v0.5.1 picks a release (default: the latest).
# HEKATON_INSTALL_VOICE=1 / 0 sets up voice / skips it without asking.
# HEKATON_INSTALL_QUIET=1 asks nothing (the notice then waits for `hekaton acknowledge`).
# HEKATON_DRY_RUN=1 stops after the download is checked and unpacked (tests).
set -euo pipefail

REPO="basecutapp/hekaton"
VERSION="${HEKATON_VERSION:-latest}"
if [ "$VERSION" = latest ]; then
  BASE="https://github.com/$REPO/releases/latest/download"
else
  BASE="https://github.com/$REPO/releases/download/$VERSION"
fi

[ "$(uname -s)" = Darwin ] || { echo "install-mac.sh is for macOS. On Windows use install-windows.ps1." >&2; exit 1; }

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
echo "==> Downloading Hekaton ($VERSION)"
curl -fsSL -o "$WORK/hekaton-macos.zip" "$BASE/hekaton-macos.zip"
curl -fsSL -o "$WORK/SHA256SUMS.txt" "$BASE/SHA256SUMS.txt"

echo "==> Checking the download"
(cd "$WORK" && grep ' hekaton-macos.zip$' SHA256SUMS.txt | shasum -a 256 -c -) \
  || { echo "The download does not match SHA256SUMS.txt; nothing was installed." >&2; exit 1; }
# SHA256SUMS.txt comes from the same release as the zip, so it only catches a broken download.
# The README publishes each release's hash separately; HEKATON_SHA256 checks against that one.
GOT=$(shasum -a 256 "$WORK/hekaton-macos.zip" | cut -d' ' -f1)
if [ -n "${HEKATON_SHA256:-}" ]; then
  [ "$(echo "$HEKATON_SHA256" | tr 'A-F' 'a-f' | tr -d '[:space:]')" = "$GOT" ] \
    || { echo "The download does not match HEKATON_SHA256; nothing was installed." >&2; exit 1; }
  echo "==> The download matches HEKATON_SHA256"
else
  echo "==> SHA-256 of the download: $GOT"
  echo "    Compare it with the hash for this release in the README before you use it."
fi

ditto -x -k "$WORK/hekaton-macos.zip" "$WORK"
if [ "${HEKATON_DRY_RUN:-0}" = 1 ]; then
  ls "$WORK/hekaton-macos"
  codesign -dv "$WORK/hekaton-macos/hekaton.app" 2>&1 | grep -E "^(Identifier|Authority|Signature)=" || true
  echo "dry run: checked and unpacked, nothing installed"
  exit 0
fi
# Keep the signature the release was built with: a Developer ID build keeps its macOS permissions
# across updates, and re-signing here would change the app's identity.
bash "$WORK/hekaton-macos/install.sh" --app "$WORK/hekaton-macos/hekaton.app" --keep-signature --yes

APP="$HOME/Applications/hekaton.app"
BIN="$APP/Contents/MacOS/hekaton"
DATA="$HOME/Library/Application Support/hekaton"
echo "==> Adding Hekaton to the AI apps on this Mac (Claude Code, Claude Desktop, Codex, Hermes, Cursor)"
"$BIN" connect || true

# `curl | bash` reads the script from the pipe, so the questions read the keyboard (/dev/tty).
if [ "${HEKATON_INSTALL_QUIET:-0}" != 1 ] && [ ! -f "$DATA/acknowledged.json" ] && (: </dev/tty) 2>/dev/null; then
  echo
  HEKATON_INSTALL_RUNNING=1 "$BIN" acknowledge </dev/tty || true
fi

# Voice: asked for, answered yes in setup, or already set up (an update keeps it).
VOICE="${HEKATON_INSTALL_VOICE:-}"
if [ -z "$VOICE" ]; then
  VOICE=0
  if [ "$(plutil -extract voice raw -o - "$DATA/config.json" 2>/dev/null)" = true ] \
    || [ -f "$HOME/Library/Application Support/hekaton-ear/venv/ready" ]; then
    VOICE=1
  fi
fi
if [ "$VOICE" = 1 ]; then
  bash "$APP/Contents/Resources/voice.sh" || echo "Voice is not set up yet; run: hekaton update"
fi

cat <<EOF

Hekaton is installed: $BIN

Now open your AI app (Claude, ChatGPT, Codex, Cursor) and ask it to do something on this Mac.

Once, if you have not yet: in System Settings > Privacy & Security, switch Hekaton ON under
Accessibility and under Screen & System Audio Recording.

Later:  "$BIN" update   "$BIN" uninstall   "$BIN" setup (change your answers, turn voice on)
An AI app installed later:  "$BIN" connect
Any other MCP app: add this server   { "command": "$BIN", "args": ["mcp"] }
EOF
