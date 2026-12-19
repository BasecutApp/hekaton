# Screen tests in Windows Sandbox

These tests drive a real Windows desktop: the one inside Windows Sandbox, a throwaway copy of Windows that is wiped when it closes. The real desktop is never touched, so they can run while someone uses the PC.

```powershell
powershell -ExecutionPolicy Bypass -File bench\sandbox\run-sandbox.ps1 -Bin <folder with hekaton.exe> -Results <results folder>
```

Each run writes `results.md` (a pass or fail table), `results.json`, `run.log` (every call and its answer), `testapp.jsonl` (what the test window saw) and proof pictures into its own new folder under `-Results`.

## What it checks

| Check | How |
| --- | --- |
| First-run setup | A real MCP session (`hekaton mcp`) asks its first question: the 4 setup questions must come as one form, and the recommended answers must be saved |
| Ask-first | Pressing Send in the test window must bring a card; a no must leave Send unpressed; Save must go through with no card |
| A bridge that is left | Closing the MCP session's input must end the bridge |
| A small job | Fill the name box, press Save, read the window back |
| Hand-back | A second process moves the mouse 2 s into a 60-click loop: the loop must stop at once |
| Stop key | The same, with Shift+Esc |
| Shortcuts by name (hk-skydive) | Explorer's list, new folder, delete asks first, up one folder, back |
| Opening by name (hk-skydive) | A picture by file name, Downloads, the Bluetooth Settings page (informational: a sandbox may have no Settings) |
| Cost | The daemon's CPU, private memory and wake-ups, 60 s idle and 20 s working |

Not here: voice (no microphone), Talk's show-me and pace, and jobs through Claude Code or Codex (no Python, no model, no network). Those run on the real desktop.

## Files

| File | What |
| --- | --- |
| `run-sandbox.ps1` | On the PC: writes the sandbox config, starts it, waits for `done.flag`, closes it |
| `run-desktop.ps1` | The same tests on the real desktop: only after 180 s with no input, with Talk closed and no game running; takes the shared screen lock and always gives it back; `guard.ps1` ends the run at the first real mouse or key event |
| `inside.ps1` | In the sandbox: runs the checks. Also runs on any throwaway desktop: `inside.ps1 -Bin <folder> -Results <folder>` |
| `testapp.ps1` | The test window, "HK Test Form": a name box, Save, Send, and a log of every click and change |

The sandbox config maps three folders: the build (read only, as `C:\hk\bin`), this folder (read only, as `C:\hk\harness`) and the run's results folder (writable, as `C:\hk\results`). Networking, microphone, camera, clipboard and printer are off.

Needs: Windows 10 or 11 Pro or Enterprise with Windows Sandbox turned on in Windows Features, and one restart after that. The sandbox window must stay open, not minimized, while the tests run: a minimized sandbox stops drawing its screen.

## Browsers on the real desktop

The tests above open no browser. A test that needs one (an AI app's job, hk-think's kit) starts its own Edge with a throwaway profile and closes it after:

```powershell
$p = Join-Path $env:TEMP "hk-edge-$([guid]::NewGuid().ToString('N').Substring(0,6))"
$edge = Start-Process msedge -ArgumentList "--user-data-dir=$p", '--no-first-run', '--no-default-browser-check', '--new-window', 'about:blank' -PassThru
```

Never the owner's own profile, never a signed-in one. Afterwards close that window and send the profile folder to the Recycle Bin.
