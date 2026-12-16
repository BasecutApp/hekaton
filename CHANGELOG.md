# Changelog

## 0.5.3 (2026-12-15)

**An allowed app is no longer painted over in its own screenshots.** Under an app allowlist (`only_apps`), pictures show the allowed apps and paint the others grey. The check for clicks and the check for pictures compared names in different ways, so some allowed apps took clicks but stayed grey in every picture. On a Mac this hit apps allowed by a display name such as "Brave Browser", and only the bundle id `com.brave.Browser` worked. On Windows it concerned Store apps, whose windows belong to a host program. Both checks now share one rule.

**A Mac is told the right stop key.** The safety notice, and the message shown when no stop key could be registered, named Shift+Esc, which works on Windows only. On a Mac the stop key is Control+Option+Shift+F12.

## 0.5.2 (2026-12-15)

A fix for Windows. macOS works as in 0.5.1.

**The check for Send, Buy and Delete buttons works again on a Windows PC where the point lookup has gone blind.** Under an app allowlist (`only_apps`), Hekaton refuses a click on a button that cannot be undone, such as Send, Buy or Delete, unless the call says it may. To do that it asks Windows for the name of what lies at the click. On a PC that had been up for days, Windows answered "Desktop 1" for every point of every window. Clicks still landed, but the check saw no button name and so refused nothing.

Where Windows names only the desktop behind a window, Hekaton now asks the older accessibility interface, and where that names nothing either, it answers with the window itself. Why Windows gets into this state is not known.

## 0.5.1 (2026-12-07)

The first public release. What is in it: [install/RELEASE_NOTES.md](install/RELEASE_NOTES.md), which is also the text of the [GitHub release](https://github.com/BasecutApp/hekaton/releases/tag/v0.5.1).

The development history before the first release, newest first, is in [docs/RELEASE-NOTES.md](docs/RELEASE-NOTES.md).
