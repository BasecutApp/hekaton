## 0.5.3

Two fixes, mostly for the Mac.

- **An allowed app is no longer painted over in its own screenshots.** Under an app allowlist (`only_apps`), pictures show the allowed apps and paint the others grey. On a Mac, an app allowed by a display name such as "Brave Browser" took clicks but stayed grey in every picture. Only its bundle id, `com.brave.Browser`, worked. Now any name that allows clicks also shows the app. The same rule now covers Windows Store apps, such as Calculator.
- **A Mac is told the right stop key.** The safety notice told everyone to press Shift+Esc, which works on Windows only. **On a Mac, press Control+Option+Shift+F12 to stop Hekaton.** The same key resumes it.

Version [0.5.2](https://github.com/BasecutApp/hekaton/releases/tag/v0.5.2) fixed the check for Send, Buy and Delete buttons on Windows. That fix is included here.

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
