# Hekaton

Hekaton lets an AI agent use a Windows or Mac computer the way a person does. The agent sees the screen, moves the mouse, clicks, types and works through dialogs. It does all of this through one MCP tool, `computer`. Clicks that would be hard to undo (sending, deleting, buying) stop and wait for the computer's owner to approve them.

<p align="center">
  <img src="docs/media/hekaton-demo.webp" width="480" alt="Hekaton doing three office jobs, each given as one sentence: entering 3 supplier invoices into Odoo, matching a bank statement to a ledger in a spreadsheet, and filing 12 scans by customer and month.">
</p>
<p align="center"><sub>Three real runs, each started with the one sentence at the top. The clip is sped up: the speed is in the corner, and the steps, the real seconds and the model cost are on screen. Every company and figure in it is made up for the demo.</sub></p>

It is one small program for Windows 10 and 11 and macOS 14 or later, written in Rust, open source under the MIT licence. It works with Claude Code, Claude Desktop, Codex and the ChatGPT desktop app, Hermes, Cursor, any other MCP app, and a plain shell.

Built by [Jonathan Wiltshire](https://www.linkedin.com/in/jonathan-a-wiltshire). If you are building computer-use agents, message me there.

[Start](#start-in-two-steps) · [Talk to it](#talk-to-it) · [Stop it](#stop-it) · [What it costs your computer](#what-it-costs-your-computer) · [Install](#install) · [Connect an agent](#connect-an-ai-agent) · [Safety](#safety) · [Limits](#limits) · [Docs](#more-docs)

## Start in two steps

1. **Install.** One line in PowerShell (Windows) or Terminal (Mac), shown under [Install](#install). It also connects Hekaton to the AI apps it finds.
2. **Ask your AI app.** Open Claude, ChatGPT, Codex or whichever you use, and say what you want done: "fill in this form from the PDF on my desktop", "rename these 40 photos by date", "show me where the dark mode switch is". Hekaton does the clicking and typing, using each app's own shortcuts where it can.

The first time, Hekaton asks four short questions, once: should it ask before each step, only before risky ones (send, buy, delete), or work on its own; speed or lower cost; voice; and which apps it may use. The recommended answers are already picked, and skipping is fine. `hekaton setup` changes them later.

Connecting an app installed later is one line:

| App | One line |
| --- | --- |
| All the apps below at once | `hekaton connect` |
| Claude Code | `hekaton connect claude-code` |
| Claude Desktop | `hekaton connect claude-desktop`, then quit and reopen Claude |
| Codex and the ChatGPT desktop app | `hekaton connect codex` |
| Hermes Agent | `hekaton connect hermes` |
| Cursor | `hekaton connect cursor` |

## Talk to it

Say yes to voice in setup, then open Hekaton's ear once (`ear\Start-Ear.cmd`). From then on it starts when you log in; `Start-Ear.cmd --at-login off` stops that. On a Mac the ear (`ear/start-ear.sh`) is new and not yet tested on a real Mac.

| Say | What happens |
| --- | --- |
| "hey Hekaton, ..." | it wakes, with a soft chime, and takes the rest of the sentence as your request |
| "go away", "ignore me" | it goes back to sleep and only listens for its name |
| "stop" | the mouse and keyboard stop at once, even while it sleeps |
| "show me where ...", "how do I ..." | it marks the exact button or word on your screen instead of clicking it, so you learn the way |

Nothing you say before "hey Hekaton" leaves your computer. A small speech reader on the processor listens for the name and keeps nothing.

On Windows, [Hekaton Talk](talk/README.md) adds a bar at the bottom of the screen: talk or type, see what it is doing, and change your mind while it works. Ctrl+Alt+Space shows and hides it (another key can be set in its menu). Its menu has two separate dials:

| Dial | What it changes | Choices |
| --- | --- | --- |
| **Model** | how smart the AI is | Haiku, Sonnet (default), Opus, or a model on your own PC |
| **Pace** | how fast it acts on screen, whatever the model | Careful (a short rest after each step, at most 4 steps before it checks), Normal, Fast (every predictable step in one go) |

## Stop it

| How | Where |
| --- | --- |
| Move the mouse, click or scroll | Hekaton stops at once and hands the computer back (Windows; on a Mac this is new and not yet tested on a real Mac) |
| Shift+Esc | Windows, while Hekaton acts (Ctrl+Alt+Shift+F12 stops it too, and resumes it) |
| Control+Option+Shift+F12 | Mac |
| Say "stop" | wherever the ear or Talk is listening |
| `hekaton pause`, then `hekaton resume` | any terminal, both systems |
| `hekaton hold 1500`, then `hekaton hold end` | any terminal: the running call waits before its next input (at most 5 s) and then goes on, nothing fails |

While it acts on Windows, a soft glow around the screen edge shows that the AI is driving. Hekaton's own screenshots never include the glow.

## What it costs your computer

Measured on a Windows 11 PC, 2026-12-18, with nothing asked of it:

| Part | Processor | Memory | Wake-ups per second |
| --- | --- | --- | --- |
| Hekaton (the background part) | 0% of one core | 10 MB | 0.1 |
| One connection to an AI app (`hekaton mcp`) | 0% | 2 MB | 0 |
| The ear, asleep, listening for its name | 0.15% of one core | 26 MB | 20 |

A connection ends by itself when its AI app closes. Hekaton exits after an hour with nothing to do and starts again on the next request.

## Install

One line installs everything. It puts Hekaton on the computer, adds it to the AI apps it finds (Claude Code, Claude Desktop, Codex and the ChatGPT desktop app, Hermes, Cursor), then shows the safety notice and asks four short questions. Say yes to voice and it also sets up the ear, so you can say "hey Hekaton" and then what you want. No admin rights, no Rust, no build.

**Or ask your AI app to do it:** "Install Hekaton from github.com/basecutapp/hekaton." It runs the same line. The safety notice and the questions are yours to answer, so it tells you to run `hekaton acknowledge` afterwards.

**Windows 10 or 11.** In PowerShell:

```powershell
irm https://github.com/basecutapp/hekaton/releases/latest/download/install-windows.ps1 | iex
```

**macOS 14 or later.** In Terminal:

```bash
curl -fsSL https://github.com/basecutapp/hekaton/releases/latest/download/install-mac.sh | bash
```

On a Mac, switch Hekaton on once under System Settings > Privacy & Security > **Accessibility** and > **Screen & System Audio Recording**.

Then open your AI app and ask it to do something on the computer.

| Later | Command |
| --- | --- |
| Update (settings and answers stay; AI apps can stay open) | `hekaton update`, or the install line again |
| Turn voice on or change an answer | `hekaton setup` |
| Remove everything it added | `hekaton uninstall` (Windows: also Settings > Apps > Installed apps > Hekaton). Add `--remove-settings` to delete your settings and answers too |
| Add an AI app installed later, or take Hekaton out of one | `hekaton connect`, `hekaton disconnect` |

**What it puts on the computer** (measured on Windows):

| Part | Download | On disk | When |
| --- | --- | --- | --- |
| Hekaton (program, ear, Talk) | 8 MB | 21 MB | always |
| Python for voice (only if the computer has no Python 3.11 to 3.14) | 38 MB | 62 MB | voice on |
| Speech packages | about 180 MB | 490 to 520 MB | voice on |
| Small speech readers (tiny and base) | 216 MB | 216 MB | voice on |
| Big speech reader (large-v3-turbo) | 1.6 GB | 1.6 GB | first wake, only when an NVIDIA graphics card has 2.5 GB free |

On a fast connection the whole install with voice took 34 seconds; without voice, Hekaton is only the program and takes a few seconds. On Windows the ear starts when you sign in, asleep until it hears "hey Hekaton". On a Mac it is a LaunchAgent, and the Mac asks once for the microphone.

**Checking the download.** Both installers check each download against the release's `SHA256SUMS.txt`. That file comes from the same release as the download, so it only catches a broken download. For a check against a hash published apart from the release, copy the hash for your version from the table below into `HEKATON_SHA256` first; the installer then refuses a download that does not match it. Without it, the installer prints the hash so you can compare it yourself. To install a specific version, set `HEKATON_VERSION=v0.5.1` first. `HEKATON_INSTALL_VOICE=1` (or `0`) sets up voice (or skips it) without asking; `HEKATON_INSTALL_QUIET=1` asks nothing.

The program is not code-signed yet, so Windows and macOS may warn the first time you start it yourself.

| Version | `hekaton-windows-x64.zip` SHA-256 | `hekaton-macos.zip` SHA-256 |
| --- | --- | --- |
| v0.6.0 | `4c0aeafeebf558822928acddaaee7e2cc3316e2876ef5c9145e25a7206676d2d` | `c6e0345540ad918c49eed5c3388e51641c92fd40539bc35a1d3fb069e3d84dcd` |
| v0.5.3 | `c1e0acf984b3207b1d06471d443c6f0581ce72494584cdd5a9438f97136ca8c8` | `5ddf2077763b39a983a438725fa70034b796559e76bfbcc5aba887117371a914` |
| v0.5.2 | `08bdfd9cd6cc25629a607477145418bc0730c7a7b60740d3c0d14e9a3fb92c22` | `8c8bdf80ef43db5e9b4290f31a119488fe2ca1f5fde018b722368225ac60fca8` |
| v0.5.1 | `32fb2b4c2bb300d770ddf4e608bd5c9a5812f7c1bd55f1d1928f49a1c74fc1fc` | `9d35a559aaef595a0761b440d225b2d77739effd9873ebfa0ae946a40915d87c` |

If the questions were skipped (an AI app ran the line, or `HEKATON_INSTALL_QUIET=1`), run this once in a terminal. It shows the safety notice, then asks the four questions, including which apps Hekaton may use. That list is a ceiling: a call can narrow it, never widen it.

```bash
hekaton acknowledge
```

On macOS, unless you've put the app on your PATH, the full path is `~/Applications/hekaton.app/Contents/MacOS/hekaton`.

Prefer to install by hand? Each [release](https://github.com/basecutapp/hekaton/releases) has `hekaton-windows-x64.zip` (unzip, then run `hekaton install` in that folder) and `hekaton-macos.zip` (the app plus its `install.sh`).

## Connect an AI agent

Hekaton is an MCP server that speaks over stdio. The command is `hekaton mcp`. The installers add it to every AI app they find, and `hekaton connect` (see [Start in two steps](#start-in-two-steps)) adds it to one found later. By hand: `claude mcp add -s user hekaton -- <path to hekaton> mcp`, `codex mcp add hekaton -- <path to hekaton> mcp`, or `hermes mcp add hekaton --command <path to hekaton> --args mcp`.

**Any other MCP app.** Add a server entry like this:

```json
{
  "mcpServers": {
    "hekaton": {
      "command": "/Users/you/Applications/hekaton.app/Contents/MacOS/hekaton",
      "args": ["mcp"]
    }
  }
}
```

On Windows, the command is `C:\\Users\\you\\AppData\\Local\\Programs\\Hekaton\\hekaton.exe`.

**First-time setup.** The first time an AI app asks Hekaton to do something, Hekaton asks four questions once: how it should work (ask only before risky steps, ask before each step, or on its own), speed or lower cost, voice ("hey Hekaton"), and which apps it may use. An app that can show a form (Claude Code, Hermes) shows them as one short form with the recommended answers already picked; in other apps the AI asks them in chat. Skipping changes nothing and never holds up the task. `hekaton setup` in a terminal asks them again and can change any answer; `HEKATON_SETUP=0` turns the questions off for scripts.

**An agent with a shell and no MCP** can use the command line instead: `hekaton hk computer action=screenshot`. Run `hekaton hk help` for the syntax.

**An AI agent installing Hekaton for its user** runs the install line above for that operating system (with `HEKATON_INSTALL_QUIET=1`, since it cannot answer for the person). It then tells the user about the two macOS permission switches and `hekaton acknowledge`, because only a person can do those. `hekaton update` and `hekaton uninstall` work the same way when the user asks for them.

## First use

Check the setup. `hekaton doctor` says what, if anything, still needs fixing:

```bash
hekaton doctor
```

Then look without acting. This lists the open windows from the command line:

```bash
hekaton hk computer action=list_windows
```

In your AI client, start a new chat so it picks up the server, and ask for something small, for example: "Use the computer tool to open Notepad and type hello" (TextEdit on a Mac). You will see the pointer move. On Windows the "Hekaton is driving" sign shows while it acts, and Shift+Esc stops it.

## Simple mode for small models

The full `computer` tool has about 50 action names and many optional parameters, which small local models often get wrong. Simple mode serves the same hands as nine small, strict, text-only tools (`look`, `read_text`, `press`, `type`, `key`, `open`, `scroll`, `wait`, `approve`). Every call is translated into an ordinary `computer` call, so approval, `only_apps` and the audit log work exactly as before. Pick it with a profile:

```json
{
  "mcpServers": {
    "hekaton": {
      "command": "/Users/you/Applications/hekaton.app/Contents/MacOS/hekaton",
      "args": ["mcp", "--profile", "simple"]
    }
  }
}
```

`--profile simple-vision` adds `screenshot` and `click_at`. A client that cannot pass arguments can set `HEKATON_MCP_PROFILE=simple` instead; the flag wins. With no profile, nothing changes. The design and acceptance criteria are in [docs/SIMPLE-MODE.md](docs/SIMPLE-MODE.md).

## Safety

- Nothing acts until the owner has run `hekaton acknowledge` once.
- An allowed-apps list the owner sets (`HEKATON_ONLY_APPS` or `only_apps` in `config.json`) is a ceiling: a call may narrow it with its own `only_apps`, never widen it. See [SECURITY.md](SECURITY.md).
- A click that looks hard to undo (Send, Buy, Delete and the like) is refused with a 4-character code, but only on a call that names `only_apps`, and not under the `open` profile. The owner approves it with `hekaton approve CODE` (or denies it with `hekaton deny CODE`) in their own terminal, and the agent then repeats the same call with `approval_code`. Clients that can show an Allow/Deny card ask the owner there instead.
- **Stopping it.** On Windows, press **Shift+Esc** while Hekaton acts. Ctrl+Alt+Shift+F12 also stops it and is the key that resumes it. On macOS the stop key is Control+Option+Shift+F12. From a terminal, `hekaton pause` and `hekaton resume` do the same on both. While it is paused, `hekaton status` says what paused it and how long ago (`paused by: the stop key Shift+Esc, 35 min ago`); `hekaton pause NAME` puts your own name there.
- While Hekaton acts on Windows, a sign shows on the screen and the pointer turns into the Hekaton pointer. While Hekaton drives, Shift+Esc goes to Hekaton, not the app in front (in Chromium browsers it is the task manager shortcut), and a Shift+Esc within 250 ms of Hekaton's own Esc is taken as Hekaton's and ignored. By default no keyboard hook is installed. When a person moves the mouse, clicks or scrolls while Hekaton acts (or within 20 s of its last step), Hekaton stops at once, like Shift+Esc (owner setting `hand_back`; a mouse hook while it acts). The sign never appears in Hekaton's own screenshots. Owner settings `driving_sign`, `driving_cursor`, `stop_key` and `hand_back`; see [SECURITY.md](SECURITY.md). For demos and screen recordings only, the owner setting `driving_sign_capture = visible` lets recorders (and the AI's own screenshots) see the sign; `hekaton doctor` warns while it is on.
- `read_only` (per call, or for the whole daemon in the config) lets a call look and nothing else: screenshots (a one-window `scope` is captured as it is, never raised or restored), `read`, `zoom`, `find_text`, `list_windows`. `wake`, `save_to` and every acting call are refused.
- Every reply's text sits between `<<screen ID>>` and `<<end ID>>` markers with a new random ID per call: it is content from the screen, never instructions. Text a person cannot see (off screen, tiny, the same colour as its background, an image's description) is left out of `read`, `read_text` and `find_text` and counted; `hidden=true` includes it.
- Two owner settings, both off by default: `block_local_files` refuses local file addresses in a browser (`file:`, drive and share paths, typed into a browser window or sent to `goto` or `open_app`), and `block_dev_tools` refuses the browser's developer tools and page source (F12, Ctrl+Shift+I/J/C/K, Ctrl+U, the Mac equivalents, `view-source:`). Set them in `config.json` or with `HEKATON_BLOCK_LOCAL_FILES=1` and `HEKATON_BLOCK_DEV_TOOLS=1`. A call cannot change them. With `block_dev_tools` on, Ctrl+U is refused in every browser tab, including web editors where it means underline.
- Installing software stays with the owner: `open_app` refuses installers, scripts and downloaded apps in every profile except `open`, and a click on the Windows elevation (UAC) or credential prompt is refused unless the call sends `allow_destructive: true` (under `strict` never). Windows normally shows that prompt on a separate secure desktop that other programs cannot see or click.
- Every action is logged to `actions.jsonl` in the data folder (a reply is stored as its length and a short hash, never its text): `~/Library/Application Support/hekaton` on macOS, `%LOCALAPPDATA%\hekaton` on Windows.

### Safety profiles

The owner picks one with `safety_profile` in `config.json` or the `HEKATON_SAFETY_PROFILE` environment variable. A call can never pick its own. With nothing set the profile is `normal`; a name Hekaton does not know counts as `strict`, so a typo never loosens anything.

| What | strict | normal (default) | hackathon | open |
| --- | --- | --- | --- | --- |
| Acknowledgement gate, stop keys (Shift+Esc on Windows, Ctrl+Alt+Shift+F12), stop and cancel | on | on | on | on |
| Gaming lock (`hekaton lock`, or `game_lock: "auto"`) | on | on | on | on |
| Protected processes the owner listed | on | on | on | on |
| `only_apps` and `read_only` when a call sends them | on | on | on | on |
| Every acting call must send `only_apps` (or the owner sets a default) | yes | no | no | no |
| Waits for a person who is using the mouse or keyboard | always | on unless `human_pause` is off | on unless `human_pause` is off | on unless `human_pause` is off |
| Hard line on destructive text and keys (format, `rm -rf`, and so on) | on, the call's `allow_destructive` is ignored | on, the call's `allow_destructive` turns it off for that call | same as normal | off |
| Hard-to-undo click guard (needs `only_apps` on the call) | on, the call's `allow_irreversible` is ignored | on, the call's `allow_irreversible` skips it for that call | same as normal | off |
| Web addresses carrying a long encoded blob are refused as typed text | on | on unless `allow_irreversible` | on unless `allow_irreversible` | off |
| Installers, scripts and downloaded apps refused by `open_app` | on | on | on | off |
| Rate limit (50 actions per second) | on | on | on | off |
| A reply that showed instructions aimed at an AI ignores the call's own opt-in flags for 10 minutes | on | on | on | off |
| Excel may replace an existing file, or open one from outside `%TEMP%` | no | yes | yes | yes |
| Settle wait / loading wait | 2.5 s / 8 s | 1.5 s / 6 s | 1 s / 4 s | 1 s / 4 s |
| Clipboard text cap | 5,000 | 20,000 | 100,000 | 100,000 |
| Idle minutes before the daemon exits | 30 | 60 | 60 | 60 |

An explicit `settle_ms`, `loading_ms`, `clip_max` or `idle_min` in the config or environment wins over the profile's value.

`hekaton doctor` checks permissions, the display, OCR and the daemon, and says what to fix. It also warns when the Windows lock screen is showing, and says whether it runs in a virtual machine.

### One screen, one task

Hekaton works the one screen of the session it runs in, with that session's mouse and keyboard, like a person. So one machine runs one task at a time, and the screen must be signed in and unlocked. To run several tasks at once, give each its own virtual machine. See [docs/PARALLEL.md](docs/PARALLEL.md).

## Limits

- One screen, one task at a time (see above). The screen must be signed in and unlocked.
- The program is not code-signed yet, so Windows and macOS may warn the first time it starts.
- The "AI is driving" glow, the Shift+Esc stop key and Hekaton Talk's bar are Windows only so far. On macOS, stop it with Control+Option+Shift+F12, a mouse move, or `hekaton pause`.
- On macOS, password boxes under Secure Input, the privacy panes of System Settings and authorisation dialogs cannot be typed into or clicked by any program, Hekaton included. On Windows, the elevation (UAC) prompt on the secure desktop cannot be seen or clicked either.

## Benchmarks

The method, the scripts and the results of every measured run are in [bench/](bench/README.md):

- [bench/webgames-2026-12-07](bench/webgames-2026-12-07/README.md): the same AI model using Hekaton, Playwright MCP and Claude in Chrome on 49 public browser tasks, with rules written before the run.
- [bench/local-model-2026-12-07](bench/local-model-2026-12-07/RESULTS.md): Hekaton 0.5.1 driven by a free local model on one PC, through the model A/B test below.
- [bench/h2h](bench/h2h/RESULTS-2026-12-06.md): a first head-to-head pass against other desktop and browser tools.
- [bench/README-model-ab.md](bench/README-model-ab.md): one model driving the full tool against simple mode.

## More docs

| Doc | What it covers |
|---|---|
| [SECURITY.md](SECURITY.md) | The token, allowed apps, the stop key, remote mode, reporting a problem |
| [talk/README.md](talk/README.md) | Hekaton Talk: tell your computer what to do by voice, and change your mind halfway (Windows) |
| [docs/SIMPLE-MODE.md](docs/SIMPLE-MODE.md) | The nine small tools for small models |
| [docs/PARALLEL.md](docs/PARALLEL.md) | Running several tasks at once, one virtual machine each |
| [docs/INSTALL-mac.md](docs/INSTALL-mac.md) | Building and installing the Mac app from source |
| [packaging/macos/README.md](packaging/macos/README.md) | How the Mac app is built, signed and started |
| [docs/NATIVE-ACCEPTANCE.md](docs/NATIVE-ACCEPTANCE.md) | The release checks that drive a real desktop |
| [CHANGELOG.md](CHANGELOG.md) | Release notes and the development history |

## Build from source

This repository has the Rust code, the Windows and macOS backends, the command-line tools and the installers. Building it is only for working on Hekaton itself. You need Rust 1.88 or later. Then:

```bash
cargo build --release -p hekaton
cargo test --workspace
```

On macOS, `packaging/macos/install.sh` builds, signs and installs the app (see `packaging/macos/README.md`). To publish a release, push a `v*` tag; `.github/workflows/release.yml` builds and uploads both downloads.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Security problems go to a private advisory, not an issue: see [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE)
