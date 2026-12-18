# Changelog

## Unreleased

**The live view: Hekaton keeps watching between looks.** A model sees the screen only when it asks: one picture, then nothing until the next call. What happened in between it had to guess, or pay another reply to find out.

- One watcher inside Hekaton now looks at the screen about 20 times a second while a call runs and for 20 seconds after it, and keeps two minutes of history: which parts of the screen changed and for how long, and which window came to the front. The wait for a calm screen, a rule that watches (`loop`) and `chase` write their own looks into the same history, so nothing is looked at twice.
- It keeps no pictures. A look is a small copy of the screen compared with the one before it; what stays is which of 1,296 cells changed, and the title of the window in front. A title is told only to a call that may read that window, and what a call's pictures paint over (a password manager always, any other app under `only_apps`) is left out of the story too. Nothing leaves the computer, no model is asked and nothing is trained.
- It does not look while Hekaton is paused, and it stops by itself when no call has come for 20 seconds. `status` shows how many looks it took and what share of one processor they cost. Where a look is dear (no fast capture, a remote session) it looks less often, so that looking takes at most a tenth of one processor. The watcher thread is on by default on Windows; on macOS it is off until it has run on a real desktop there (`HEKATON_LIVE_VIEW=1` turns it on, `=0` off). Without it the waits below work from their own looks.

**`wait` with `until`: hand the waiting over.** A model that waits for an export, an install or a page that loads used to poll: wait, look, think, wait again.

```json
{"action": "wait", "until": "Export complete", "duration": 90}
```

- It comes back for one of four things, and says which: what it waits for is there; something else came to the front or the window went to another page (a new title with a page that changed with it; a title that only counts, like `45% - Export`, is progress); nothing on the screen has changed for 5 seconds, so waiting longer is pointless; or the time is up (30 s unless `duration` says more, 115 s at most).
- The reply adds what the screen did meanwhile in a few words, for example `a part at the bottom has been changing for 12.4 s`, and the usual picture shows the screen as it is now. A plain `wait` of 2 s or more and a `wait_for_text` that ran out add the same line.
- `until` takes text, `gone_text`, `title` or `number`, as in `loop`.

**`copy_text` with `name`: read a value once, use it in later steps.** `copy_text` could type a value into one box in the same step. Now it can keep the value, and later steps of this call or the next ones use it.

```json
{"actions": [
  {"action": "copy_text", "text": "order number", "name": "order"},
  {"action": "click_text", "text": "Search orders"},
  {"action": "type", "text": "{order}"}
]}
```

- `type`, `fill`, `click_text`, `wait_for_text`, `find_text` and `read_text` take `{name}`. A value stays for 10 minutes and a session keeps 8 names.
- The value is text from the page that the model may not have read, so it goes only where text is typed into a box or looked for on the page. A step that would use it as an address, an app, a file path, a key or the clipboard is refused. It is never typed into a password field, and a step that uses one loses its `allow_irreversible`: a page cannot name the button that gets pressed past the Send, Buy and Delete check. In every profile a step that uses one never presses a button that cannot be undone, and a value that holds `\t` or `\n` as text is typed as it stands, never as the Tab and Enter keys.
- Everything that held for `copy_text` still holds: one line of at most 200 characters, a value the replies hide as a secret is refused, and nothing is kept when no value or more than one follows the words.

**Ask first: the person sees a press that is hard to take back before it happens.** With `HEKATON_ASK_FIRST=1` (the owner's setting, for a program that can put a question in front of the person; a call cannot switch it on or off) Hekaton looks at the button at the moment of each press, in every safety profile: a click by place, by text or by number, a click inside a `loop`, Enter or Space on a button that has the focus, Enter in a message box, and Ctrl+Enter.

- It asks for Send, Delete, Buy, Pay, Submit and the like, and for Enroll, Drop, Swap, Withdraw, Register, Confirm and Finish. The question carries the name of the button and its place on the screen, so the program can show which one.
- A key is checked where the focus is when its turn comes. In `key "tab enter"`, in a repeated Enter and in typed text with an Enter after a Tab, the keys before it may have moved the focus onto such a button: the step then stops, says how far it got, and the key is sent as a step of its own.
- A program that cannot ask gets a refusal, never a silent press.

**The sign and the pointer stay up for the whole job.** The "AI is driving" sign and the pointer used to go down 1.5 s after a step and come back at the next one, so they flickered while the model thought. They now stay for 10 s after a step, go down sooner when the person goes back to work, and at once after a stop. A program that runs a longer job can say so with `hekaton job start` and `hekaton job end`. The check of a button's name before a click is unchanged.

**A list that keeps pressing one spot without progress is stopped.** From the fourth press of the same spot in one list, Hekaton checks whether the presses do anything: new words, a number that counts, the state of the control, or a change where it matters. Three presses without progress cancel the rest of the list; the reply says why and how many were sent, and brings a fresh picture. The same plan is not sent again until the page has changed. A declared `repeat`, and steps with `expect`, `until` or `when`, are left alone.

**`chase`: press a thing that moves.** A click goes where the last picture showed the thing, and by the time the reply arrives it is somewhere else. A model that keeps clicking where it was wastes many presses on empty ground.

```json
{"action": "chase", "coordinate": [412, 300], "repeat": 3, "until": "You win"}
```

- The model names the thing once, by a point on it in the last picture or by its words. Hekaton then finds it again many times a second, aims where it will be when the press arrives, and looks after each press whether the thing jumped or vanished, or the page said something new. The reply counts presses sent and presses answered, and quotes the last thing the page said.
- A control that takes the keyboard is pressed with it, as a person with Tab and Space would: it cannot run away from that. The reply says "with the keyboard" or "with the mouse", so a number from a game about aiming can say how it was reached.
- It stops by itself: enough presses answered, `until` met, the thing gone for 1.5 s, another window in front, or `timeout` (15 s unless set, 60 at most). Without `repeat` it sends 3 presses and stops if nothing answered. A ball that bounces is aimed at behind the wall it has been seen to turn at.
- A button that cannot be undone (Delete, Send, Buy, Submit and the like) is never pressed this way, by name, because the thing flies over it, or because one came up after the chase began: the point a press goes to is looked at right before each press, and the person is not asked to approve one inside a chase. The person at the mouse, the stop key and `only_apps` hold for every press, as for a click.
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
