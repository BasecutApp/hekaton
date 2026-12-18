# Changelog

## Unreleased

**Hekaton Talk, a first version, for Windows.** Say what you want done, and Hekaton does it while you are still talking. Speak up while it works and it changes course. "Stop" stops the mouse and keyboard at once, without asking the model. It works with Claude through Claude Code, or with a model on your own PC. See [talk/README.md](talk/README.md).

**A glow instead of a label.** While Hekaton acts, a soft warm light runs along the edges of every screen, the way a room light tells you someone is in. It replaces the "Hekaton is driving" tag and the turning mark on the pointer. It fades in at the first step and stays steady for the whole job: Talk tells Hekaton when its job starts and ends (`hekaton job start|end`), so it no longer blinks off while the model thinks between steps. Without a job it stays up 6 s after the last step. Like the old sign, it never shows in Hekaton's own pictures and takes no clicks. `driving_sign = hands` brings the old look back.

## 0.6.0 (2026-12-16)

**Rules that run without the model.** A model spends most of a task waiting for its own next reply. `loop` and `if` let it write a rule once, and Hekaton then runs it with no reply in between.

```json
{"actions": [{
  "action": "loop",
  "when":  {"text": "Cue"},
  "steps": [{"action": "click_text", "text": "Cue"}],
  "until": {"text": "All done"},
  "repeat": 20,
  "timeout": 60
}]}
```

- `loop` runs `steps` each time `when` turns true. It fires once per change: the condition must have been false before it fires again. Without `when` the passes follow each other. It ends when `until` holds, after `repeat` passes (default 20, at most 100) or after `timeout` seconds (default 30, at most 110), and answers once: how often it fired, the reaction time of each pass, and why it stopped.
- `if` runs `steps` when `when` holds and `else` when it does not, on its own or inside a loop.
- A cue that is still there 3 s after its pass ends the loop at once, and the reply says why, instead of waiting in silence until its time runs out.
- Conditions: `text`, `gone_text`, `title`, a number next to a label (`"number": "Price", "above": 50`, also `below`), and in a loop `changed`, a box of the last picture whose colours change. `number` also works in `when` and `expect` of any other step. Only what the watched app shows counts, not other windows, the browser's tabs or hidden elements. A number that cannot be read is an error, never a no, and text must be missing at two looks in a row before it counts as gone.
- Every step of every pass goes through the same checks as a single step: `only_apps`, the check for Send, Buy and Delete buttons, the pause while a person uses the mouse or keyboard, the stop key, and the wait until the screen is calm. One approval never covers a loop: a step that needs one ends it. A loop watches only the app that was in front when it started; while another app is in front it waits.
- Measured on one Windows PC with [bench/fixtures/reflex.html](bench/fixtures/reflex.html), one call per run, 20 signals each, middle time from the signal being drawn to the click: a button with new text 202 ms, a number crossing a limit 214 ms, a box changing colour 238 ms, an `if` picking one of two buttons 238 ms. No stray or wrong clicks.
- A rule is checked whole before anything is sent. A misspelt key, a loop in a loop or a limit out of range is refused.

**The tool text says that no pause is needed after a step.** In a 44-task race a model ended 171 of its 186 calls with a pause of 0.6 to 1 s, 152 s in all, although every call already waits for the screen to settle.

**A failed call stops the rest of that reply.** A model may send several calls in one reply, written before it sees how any of them ended. When one failed, the rest still ran on a screen the model did not expect. Now an acting call that arrives within 250 ms of a failed one does nothing and says so. Looking still works, and scripts that name no session are not affected.

**Mac: a click after typed text no longer carries Shift.** After typing text that ends in a shifted character, such as `HOPPY_CROSSING`, the next clicks and scrolls could act as if Shift were held. In a browser, a Shift-click on a link opens a new window. Every mouse and scroll event now carries only the modifier keys that are held on purpose.

**Windows: a key press now says where the key sits on the keyboard.** Presses were sent without a scan code, so a web page that reads `event.code`, and a game that reads scan codes, ignored them. The arrow keys did nothing on play2048.co, for example. They work there now.

## 0.5.3 (2026-12-15)

**An allowed app is no longer painted over in its own screenshots.** Under an app allowlist (`only_apps`), pictures show the allowed apps and paint the others grey. The check for clicks and the check for pictures compared names in different ways, so some allowed apps took clicks but stayed grey in every picture. On a Mac this hit apps allowed by a display name such as "Brave Browser", and only the bundle id `com.brave.Browser` worked. On Windows it concerned Store apps, whose windows belong to a host program. Both checks now share one rule.

**A Mac is told the right stop key.** The safety notice, and the message shown when no stop key could be registered, named Shift+Esc, which works on Windows only. On a Mac the stop key is Control+Option+Shift+F12.

## 0.5.2 (2026-12-15)

A fix for Windows. macOS works as in 0.5.1.

**The check for Send, Buy and Delete buttons works again on a Windows PC where the point lookup has gone blind.** Under an app allowlist (`only_apps`), Hekaton refuses a click on a button that cannot be undone, such as Send, Buy or Delete, unless the call says it may. To do that it asks Windows for the name of what lies at the click. On a PC that had been up for days, Windows answered "Desktop 1" for every point of every window. Clicks still landed, but the check saw no button name and so refused nothing.

Where Windows names only the desktop behind a window, Hekaton now asks the older accessibility interface, and where that names nothing either, it answers with the window itself. Why Windows gets into this state is not known.

## 0.5.1 (2026-12-07)

The first public release. What is in it: the text of the [GitHub release](https://github.com/BasecutApp/hekaton/releases/tag/v0.5.1).

The development history before the first release, newest first, is in [docs/RELEASE-NOTES.md](docs/RELEASE-NOTES.md).
