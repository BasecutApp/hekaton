## 0.5.1

The first public release of Hekaton: one MCP tool, `computer`, that lets an AI agent use a Windows or Mac computer the way a person does. It reads the screen through the accessibility layer and pictures, and acts with clicks, typing and the apps' own accessibility actions.

You can see when the AI is driving, and stop it (Windows):

- While Hekaton acts, and for 1.5 s after, a sign shows on the monitor it acts on: a turning mark on the AI's pointer that ripples on each click, and a tag in the bottom-right corner reading "HEKATON IS DRIVING" with the stop key. The mouse pointer becomes the Hekaton pointer. The sign is click-through, never takes focus, and is kept out of screen captures, Hekaton's own included.
- Press Shift+Esc to stop it while it acts. Ctrl+Alt+Shift+F12 also stops it, and is the key that resumes. By default no keyboard hook is installed: Shift+Esc is a hotkey held only while the sign is up.
- Two limits: while Hekaton drives, Shift+Esc goes to Hekaton and does not reach the app in front (in Chrome and Edge that shortcut opens the task manager). And a Shift+Esc within 250 ms of Hekaton's own Esc press is taken as Hekaton's and ignored, so an AI cannot stop itself that way.
- Owner settings `driving_sign`, `driving_cursor` and `stop_key` (`shift_esc` by default; `esc3`, `esc_hold`, `pause` or `off`) change this. A call cannot.

Also for owners:

- `hekaton acknowledge` asks which apps Hekaton may use. That list is a ceiling: a call can narrow it, never widen it.
- Two owner settings, off by default: `block_local_files` (no `file:` or disk paths in a browser) and `block_dev_tools` (no browser developer tools or page source).
- `hekaton doctor` warns when the Windows lock screen is showing and says whether it runs in a virtual machine.
- The installers print the download's SHA-256 and check it against `HEKATON_SHA256` when you set it to the hash published in the README.
- docs/PARALLEL.md explains how to run several tasks at once, one virtual machine per task.

The program is not code-signed yet, so Windows and macOS may warn the first time you start it.

Ready-to-run Hekaton for Windows and macOS. You don't need Rust or a build.

**macOS** (Terminal):

```bash
curl -fsSL https://github.com/basecutapp/hekaton/releases/latest/download/install-mac.sh | bash
```

**Windows** (PowerShell):

```powershell
irm https://github.com/basecutapp/hekaton/releases/latest/download/install-windows.ps1 | iex
```

The installers check each download against `SHA256SUMS.txt`, and they register Hekaton with Claude Code if it's installed. Any other MCP client needs the server command `hekaton mcp`. See the README for the full steps.
