# Changelog

## Unreleased

**`chase`: press a thing that moves.** A click goes where the last picture showed the thing, and by the time the reply arrives it is somewhere else. A model that keeps clicking where it was wastes many presses on empty ground.

```json
{"action": "chase", "coordinate": [412, 300], "repeat": 3, "until": "You win"}
```

- The model names the thing once, by a point on it in the last picture or by its words. Hekaton then finds it again many times a second, aims where it will be when the press arrives, and looks after each press whether the thing jumped or vanished, or the page said something new. The reply counts presses sent and presses answered, and quotes the last thing the page said.
- A control that takes the keyboard is pressed with it, as a person with Tab and Space would: it cannot run away from that. The reply says "with the keyboard" or "with the mouse", so a number from a game about aiming can say how it was reached.
- It stops by itself: enough presses answered, `until` met, the thing gone for 1.5 s, another window in front, or `timeout` (15 s unless set, 60 at most). Without `repeat` it sends 3 presses and stops if nothing answered. A ball that bounces is aimed at behind the wall it has been seen to turn at.
- A button that cannot be undone (Delete, Send, Buy, Submit and the like) is never pressed this way, by name or because the thing flies over it, and the person is not asked to approve one inside a chase. The person at the mouse, the stop key and `only_apps` hold for every press, as for a click.
- Nothing is trained and no model is asked while it runs: it compares colours in places, on this computer.

**`copy_text`: type a value the page shows, in the same call as the click that shows it.** A model often spends a whole reply only to copy a code, an order number or a total it was just shown.

```json
{"actions": [
  {"action": "click_text", "text": "Place order"},
  {"action": "copy_text", "text": "order number", "into": "Order no"}
]}
```

- It waits briefly for a value after the given words and types it into the one box that is named. Text that came up during the call goes before text that was already there.
- It types nothing when no value, or more than one different value, follows the words. It takes one line of at most 200 characters, never fills a password field and never presses Enter.
- A value that replies hide as a secret is refused, as it is for `type`. Text a person cannot see on the page does not count. The typing is an ordinary `type` step, so the allowlist and every other rule apply.

**Plan once, act once.** The instructions Hekaton sends with its tool now ask for the whole task in one list, with a worked example: `expect` on a step that may go wrong, `if` where it can go two ways, `copy_text` for a value the page will show. Steps that cannot be undone are not to be queued behind a page the model has not seen.

**`if` gives the page a moment.** After a step that acted, `when` gets 1 s to turn true before `else` runs. It used to be asked once, about 60 ms after the click, so a slower page sent the list down the wrong side. `timeout` sets another wait, 0 to 15 s. Inside a loop it still asks once. `copy_text` can be used inside an `if`, not inside a loop.

**A hover says what it opened.** `mouse_move` now names the menu entries or the tooltip that came up and where they are, step by step, so one call can walk along a whole menu bar. Two moves in a row that open nothing end this for the rest of the call.

**A click on a button inside a table or list row names the button.** It used to name the row, so a click on the bin read as `on data item 'Edit Delete'`.

**Windows: 40 ms less per click in a list.** On a page of buttons a click took 162 ms and now takes 121 ms. The checks before each click are unchanged.

**Typing: no pause and no false warning when the page moves the focus on.** A code field that submits itself left the check of the typed text looking at another element for 0.4 s, and the reply then said that the box did not show the text.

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
