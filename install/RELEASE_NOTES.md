## 0.6.0

Fewer waits for the AI model, one new safety rule, and a fix each for Windows and the Mac.

- **Rules that run without the model.** An AI model can now hand Hekaton a rule such as "when this text shows, click that, up to 20 times, stop when the page says done". Hekaton runs it without asking the model at each step. On one Windows PC it clicked about 0.2 seconds after the signal appeared. The two new actions are `loop` and `if`. The [change log](https://github.com/BasecutApp/hekaton/blob/v0.6.0/CHANGELOG.md) shows an example.
- **Same safety checks on every step of a rule.** That covers the app allowlist, the check for Send, Buy and Delete buttons, the pause while you use the mouse or keyboard, and the stop key. One approval never covers a whole loop.
- **No needless pauses.** Hekaton already waits for the screen to settle after each step, but models did not know and added pauses of their own. The tool text now says so. In two runs of a 44-task test, one before and one after, the pauses at the end of calls fell from 152 to 25 seconds.
- **A failed call stops the rest of that reply.** If a model sends several steps at once and one fails, the others no longer act on a screen the model did not expect.
- **Mac: a click after typed text no longer carries Shift.** After typing text that ends in a capital letter or a symbol, the next clicks could act as Shift-clicks, which open new windows in a browser.
- **Windows: key presses work in more games and web pages.** Some ignored them, because Hekaton did not say where the key sits on the keyboard. The arrow keys on play2048.co are one example.

The new rules were tried by hand on Windows only. On the Mac they have passed the automated tests.

To update, run the install line for your system again. On Windows, first close Claude Code or any other client that uses Hekaton, so that the program file is not in use.

On a Mac, an update turns off Hekaton's two permissions, because the program is not code-signed yet. Switch Hekaton on again under Accessibility and under Screen & System Audio Recording.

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
