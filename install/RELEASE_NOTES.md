## 0.5.2

A fix for Windows. If you use Hekaton on Windows with an app allowlist, please update. macOS works as in 0.5.1.

- **What went wrong:** under an app allowlist (`only_apps`), Hekaton refuses a click on a button that cannot be undone, such as Send, Buy or Delete, unless the call says it may. To do that it asks Windows for the name of what lies at the click. On one PC that had been up for days, Windows answered "Desktop 1" for every point of every window. Clicks still landed, but the check saw no button name and so refused nothing.
- **What changed:** where Windows names only the desktop, Hekaton now asks the older accessibility interface for the button.
- **Who is affected:** version 0.5.1 on Windows, in the `strict`, `normal` and `hackathon` profiles. The `open` profile has this check off. Other protections did not depend on this lookup.
- **What stays the same:** a window that names nothing inside it, such as a remote desktop or a game, has no button names to check.

Why Windows gets into this state is not known. Nothing else changed since [0.5.1](https://github.com/BasecutApp/hekaton/releases/tag/v0.5.1).

To update, run the install line for your system again. On Windows, first close Claude Code or any other client that uses Hekaton, so that the program file is not in use.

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
