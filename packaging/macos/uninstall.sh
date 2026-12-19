#!/bin/bash
# Remove hekaton from this Mac: stop and unregister the LaunchAgent, delete the plist and the app.
# The Accessibility and Screen Recording entries and the signing certificate are left alone unless you ask.
# `hekaton uninstall` runs it (from hekaton.app/Contents/Resources) with --everything: also out of
# the AI apps, the ear stopped and its LaunchAgent, Python setup and fetched speech readers gone.
set -euo pipefail

# shellcheck source=lib.sh
. "$(dirname "$0")/lib.sh"

LABEL="$APP_ID"
UID_N=$(id -u)
DEST_DIR="$HOME/Applications"
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
LOG_DIR="$HOME/Library/Logs/hekaton"
EAR_LABEL="org.hekaton.ear"
EAR_PLIST="$HOME/Library/LaunchAgents/$EAR_LABEL.plist"
EAR_SUPPORT="$HOME/Library/Application Support/hekaton-ear"
DATA_DIR="$HOME/Library/Application Support/hekaton"

usage() {
  cat <<EOF
Usage: uninstall.sh [options]

Stops hekaton, removes ~/Library/LaunchAgents/$LABEL.plist and ~/Applications/hekaton.app.

Options:
  --dest DIR             The folder hekaton.app was installed into (default: ~/Applications).
  --reset-permissions    Also remove hekaton's Accessibility and Screen Recording entries (tccutil).
  --purge-logs           Also delete $LOG_DIR.
  --everything           Also take Hekaton out of the AI apps, stop the ear and remove its LaunchAgent,
                         its Python setup and the speech readers the installer fetched.
  --leave-app            With --everything: do all that but keep the app and its LaunchAgent
                         (Homebrew removes those itself).
  --purge-settings       Also delete your settings, answers and logs ($DATA_DIR, $EAR_SUPPORT, $LOG_DIR).
  --keep-settings        Keep them without asking.
  --yes                  Do not ask for confirmation.
  -h, --help             Show this text.

Left in place by default:
  - The permission entries. macOS keeps them after the app is gone. Remove them with --reset-permissions
    or by hand:  tccutil reset Accessibility $APP_ID
                 tccutil reset ScreenCapture $APP_ID
    (or System Settings > Privacy & Security > Accessibility / Screen Recording, select hekaton, click "-").
  - The signing certificate "$IDENTITY_NAME" in your login keychain. Delete it with:
                 security delete-identity -c $IDENTITY_NAME
EOF
}

RESET=0
PURGE=0
EVERYTHING=0
LEAVE_APP=0
SETTINGS=ask
while [ $# -gt 0 ]; do
  case $1 in
    --dest)
      [ $# -ge 2 ] || die "--dest needs a value"
      DEST_DIR=$2
      shift 2
      ;;
    --reset-permissions)
      RESET=1
      shift
      ;;
    --purge-logs)
      PURGE=1
      shift
      ;;
    --everything)
      EVERYTHING=1
      shift
      ;;
    --leave-app)
      LEAVE_APP=1
      shift
      ;;
    --purge-settings)
      SETTINGS=purge
      shift
      ;;
    --keep-settings)
      SETTINGS=keep
      shift
      ;;
    --yes)
      HK_YES=1
      shift
      ;;
    -h | --help)
      usage
      exit 0
      ;;
    *)
      usage >&2
      die "Unknown option: $1"
      ;;
  esac
done

require_macos
DEST_APP="$DEST_DIR/$BIN_NAME.app"

if [ "$LEAVE_APP" = 1 ]; then
  :
elif [ ! -e "$DEST_APP" ] && [ ! -e "$PLIST" ]; then
  info "hekaton does not appear to be installed (no $DEST_APP, no $PLIST)."
else
  confirm "Remove hekaton ($DEST_APP and its LaunchAgent)?" || die "Cancelled."
fi
if [ "$SETTINGS" = ask ] && [ "$EVERYTHING" = 1 ] && [ "$HK_YES" != 1 ] && [ -t 0 ]; then
  printf 'Also delete your Hekaton settings, answers and logs? [y/N] '
  read -r reply || reply=""
  case $reply in [yY]*) SETTINGS=purge ;; *) SETTINGS=keep ;; esac
fi

# Stop what runs from the app or the ear's Python, but not the `hekaton uninstall` that started this.
stop_own() {
  local pattern=$1 pid
  for pid in $(pgrep -f "$pattern" 2>/dev/null || true); do
    if [ "$pid" != "$$" ] && [ "$pid" != "$PPID" ]; then kill "$pid" 2>/dev/null || true; fi
  done
}

if [ "$EVERYTHING" = 1 ]; then
  BIN="$DEST_APP/Contents/MacOS/$BIN_NAME"
  if [ -x "$BIN" ]; then
    info "Taking Hekaton out of your AI apps"
    "$BIN" disconnect || true
  fi
  info "Stopping the ear and removing its LaunchAgent"
  launchctl bootout "gui/$UID_N/$EAR_LABEL" >/dev/null 2>&1 || true
  rm -f "$EAR_PLIST"
  stop_own "$EAR_SUPPORT/"
  stop_own "hekaton.app/Contents/Resources/ear/"
  info "Removing the Python setup for voice and the speech readers Hekaton fetched"
  if [ -f "$EAR_SUPPORT/installed.txt" ]; then
    while IFS= read -r line; do
      case $line in
        "model "*models--*)
          m=${line#model }
          rm -rf "$m" "$(dirname "$m")/.locks/$(basename "$m")"
          rmdir "$(dirname "$m")/.locks" 2>/dev/null || true
          ;;
      esac
    done <"$EAR_SUPPORT/installed.txt"
  fi
  rm -rf "$EAR_SUPPORT/venv" "$EAR_SUPPORT/python" "$EAR_SUPPORT/installed.txt"
fi

if [ "$LEAVE_APP" = 0 ]; then
  info "Stopping and unregistering the LaunchAgent"
  launchctl bootout "gui/$UID_N/$LABEL" >/dev/null 2>&1 || true
  rm -f "$PLIST"
  if [ "$EVERYTHING" = 1 ]; then stop_own "$DEST_APP/Contents/MacOS/"; fi

  info "Removing $DEST_APP"
  rm -rf "$DEST_APP"
fi

if [ "$SETTINGS" = purge ]; then
  info "Removing your settings, answers and logs"
  rm -rf "$DATA_DIR" "$EAR_SUPPORT"
  PURGE=1
fi

if [ "$PURGE" = 1 ]; then
  info "Removing $LOG_DIR"
  rm -rf "$LOG_DIR"
fi

if [ "$RESET" = 1 ]; then
  info "Removing the permission entries"
  tccutil reset Accessibility "$APP_ID" || true
  tccutil reset ScreenCapture "$APP_ID" || true
fi

TCC_NOTE=""
if [ "$RESET" = 0 ]; then
  TCC_NOTE="    - The Accessibility and Screen Recording entries for hekaton. They do no harm. To remove them:
          tccutil reset Accessibility $APP_ID
          tccutil reset ScreenCapture $APP_ID"
fi

echo
info "hekaton is removed."
echo "  Still on this Mac, on purpose:"
if [ -n "$TCC_NOTE" ]; then echo "$TCC_NOTE"; fi
cat <<EOF
    - The signing certificate "$IDENTITY_NAME" (keeps permissions stable if you install again). To delete it:
          security delete-identity -c $IDENTITY_NAME
EOF
if [ "$EVERYTHING" = 0 ]; then
  echo "    - Hekaton in your AI apps: run  hekaton disconnect  first next time, or use  hekaton uninstall."
fi
if [ "$SETTINGS" != purge ] && [ -d "$DATA_DIR" ]; then
  echo "    - Your settings and answers, in $DATA_DIR. Delete that folder to remove them too."
fi
