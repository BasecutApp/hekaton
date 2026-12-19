# Changelog

## Unreleased

**Install, update and remove in one step.** The install line now does everything: it puts Hekaton in place, adds it to the AI apps it finds, shows the safety notice and the four questions, and, when you want voice, sets up the ear and Talk with their Python and the two small speech readers (a private Python when the PC has none). On Windows the ear starts at sign-in and Hekaton shows in Settings > Apps > Installed apps. `hekaton update` updates in place, keeps settings and answers, and restarts the daemon and the ear; on Windows the AI apps can stay open (a program file in use is set aside, not overwritten). `hekaton uninstall` removes everything it added (AI app entries, sign-in entry, PATH, Installed apps entry, program, Python setup, the speech readers it fetched), stops what runs, and with `--remove-settings` deletes settings too. `hekaton disconnect [app]` takes Hekaton out of an AI app. A winget manifest (`packaging/winget`) and a Homebrew cask (`packaging/homebrew`) are ready but not published. `tests/install/windows-roundtrip.ps1` runs install, update and uninstall in a throwaway profile and checks 35 things.

**One step to start, four questions once.** `hekaton connect` adds Hekaton to Claude Code, Claude Desktop, Codex (and the ChatGPT desktop app), Hermes and Cursor, each the way that app documents it; `hekaton connect codex` does one. The installers run it for every app they find.

- The first time an AI app asks Hekaton to do something, Hekaton asks once: how it should work (ask only before risky steps, ask before each step, or on its own), speed or lower cost, voice, and which apps it may use. An app that can show a form gets one short form with the recommended answers picked; any other app's AI asks in chat and answers with a `setup` step that the MCP server keeps. Cancel or no answer changes nothing and the task goes on. `hekaton acknowledge` asks the same right after the notice, and `hekaton setup` can change any answer later.
- Answers from a form or a chat only fill settings the owner has not set, and a model can never switch the microphone on. "Ask before each step" puts every call that acts to the person as an Allow/Deny card, or as a one-line question in chat where the app has no cards. "Lower cost" sends 768-pixel pictures instead of 1024.

**Talk to it from any AI app, and interrupt it.** Hekaton can now hear the person, whichever app's model drives it: the Claude app, Claude Code, Codex, a local model. A program that reads speech (an "ear") sends what it hears to the daemon, and every app's calls get the same words the same way.

- When the person starts talking, the running call stops before its next input, waits for the end of the sentence, and its reply carries what they said. A call that would act after they spoke does not run until the model has heard them. The newest words win.
- A lone "stop" pauses Hekaton as the stop key does; "go on" resumes it. Shift+Esc still works.
- `listen(timeout)` waits for the next thing said, so a model can keep a voice loop going. `say(text)` answers aloud with the Windows voice, on this computer; what the ear hears while it speaks is ignored.
- With no ear running, nothing changes. An ear posts `{"event": "ready" | "words" | "done" | "cancel" | "bye", "text": ...}` to `/voice` with the daemon's token; the route has the control lane, so words arrive while a call runs.
- `ear/` is a standalone ear that can stay on all day. It starts asleep: "hey Hekaton" wakes it, "go away" or "ignore me" (or 5 quiet minutes) puts it back to sleep, with a short chime each way. Asleep, only the microphone and a loudness check run; the speech readers start in their own processes when a sentence starts or the ear wakes, and end when they are not needed, so their memory comes back whole. Nothing said while it sleeps is sent anywhere except a lone "stop". With Hekaton Talk beside it, the wake word opens Talk with the rest of the sentence as the first request.
- What the ear cannot do: tell the person from a television or someone else in the room. While it is awake, anything the microphone hears as a sentence reaches the model.

**Shortcuts first: open things by name, press a program's own keys by name.** A person who knows a computer does not click through menus to open the Downloads folder or start a new tab. A model driving Hekaton often did, at a picture and a turn per click.

```json
{"action": "shortcut", "text": "new tab"}
{"action": "open_app", "text": "budget.xlsx"}
```

- `shortcut` presses the keyboard shortcut the program in front uses for a named command: `new tab`, `reopen closed tab`, `reply all`, `new folder`, `next sheet`, `start slideshow`, `mute`. It knows File Explorer, Finder, the browsers, Gmail, Google Docs and Sheets, YouTube, Word, Excel, PowerPoint, Outlook, VS Code, Terminal, Slack, Discord, Teams, Zoom, Spotify and Notepad, plus the keys most programs share and the system's own (Windows and macOS). The program's own table wins over the general one, so in Windows Terminal "copy" is Ctrl+Shift+C, not the Ctrl+C that would stop the command. `window=` names another window, which comes to the front first. With no `text` it lists the window's commands and presses nothing.
- The keys go out as a `key` step, with every check a key has. A command that sends, deletes or leaves something (Outlook's Alt+S, Gmail's `#`, Zoom's leave meeting) is put to the person first when ask-first is on.
- With ask-first on, Delete on a selected file, message or row now asks too, and so does Shift+Delete (Cmd+Backspace and Cmd+Option+Backspace on a Mac), whether it came from `key` or `shortcut`. Delete in a text box does not ask.
- `open_app` takes more than program names. A known folder ("Downloads", "Documents", "Recycle Bin", "This PC") opens through the shell's own name for it, so a folder moved to OneDrive still opens. A Settings page ("Bluetooth settings", "dark mode settings", "Windows Update settings") opens that page directly on Windows. A file name with an extension ("budget.xlsx", "Q3 report.docx") is looked for in the person's own folders, newest first, then in the recently opened files, and opens in its default program; the reply says which file it found and whether others share the name. Programs and scripts are never opened by name, and the owner's command policy and installer refusal apply to the file found.
- The tool description and the server instructions now say the order: open by name, then a shortcut, then a click.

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

**A window that is not in front is still the window a call means.** With one allowed window, pictures already showed that window while another app was in front, most often the AI client the person had just typed into. Reads did not: `find_text` answered that nothing on screen matched, about the client's window, and `at=[fx, fy]` was measured on the client and refused. Two or three calls of a task were lost to it before the first click.

- `find_text`, `read`, `read_text`, `click_text` and the new text a reply reports now mean the window the call is scoped to while a window of another program is in front. A dialog or second window of the same program stays the one that is read.
- `at=[fx, fy]` is measured on that window too. When another window lies over the point, the step is refused with the way out (`window op=focus`) and nothing is clicked.
- What sends keys, and what watches for another app coming to the front, still go by the window that is really in front.

**The first look at a browser that has just opened finds the page.** A browser describes its page only after something has asked for it, and the answer arrives a moment later. The first `find_text` after a browser start missed a button that was on screen, and the same call a moment later found it. The first read of a browser window now waits for the page, up to 1.2 s and inside the read's own time limit. A browser's menus and bubbles have no page and do not wait.

**A call gets the time its waits ask for.** A `wait_for_text` of 75 s inside a call's 60 s ended as a deadline error at 60 s. A call's time now grows to what its `wait`, `wait_for_text`, `loop`, `chase` and `follow` steps ask for, up to 120 s. A wait that still runs into the end of its call stops in time and says so: `(asked 90s, but this call had only that long left; call again to keep waiting)`.

**A search over many points is not a repeat.** The guard that stops a list pressing one spot without progress also stopped a list that tried 36 different points one after another, and a pixel hunt took 48 s where it had taken 7. A run of presses in which no point comes twice is now left alone. Points a few pixels apart pressed in turn are still stopped.

**A step that did not do what was meant says more.**

- A `click_text` that finds nothing names the closest things on the page: `Closest names on the page: 'Submit order', 'Pick the emojis in order'`. Names come only from a window the call may read, and stand between the screen marks like any other text of a page.
- Several matches with one and the same label say what stands beside each in its row: `1: 'Unload'@[864, 373] near 'Wolf', 2: 'Unload'@[864, 425] near 'Goat'`. `near` takes that text, so the next call can pick the right one without another look. The neighbours stand between the screen marks.
- A `loop` or `chase` whose `until` was already true before the first press says so, and where it saw the words, so a rule that never ran does not read as a rule that finished.
- A step after which no text is new says `no new text`, with the number of lines that went away when some did.
- A key pressed several times says how many times.
- A wait inside `find_text` or `click_text` that the call's time cut short says so.

**Text lookups see as deep into a page as `read` does.** `click_text`, `find_text` and `wait_for_text` looked 12 levels below a window, and a browser's page starts about 9 levels down. Anything more than 3 or 4 levels into the page was not there for them, while `read` listed it. The words were then found in the name of a container further up, which holds the text of everything inside it, and the middle of that container was pressed. `click_text "Edit" near "<row>"` pressed Delete in a table whose cells held both buttons, and an entry of a fold-out menu pressed the entry that had opened it, in every run, with a reply that named the wrong thing as clicked. Lookups now go as deep as `read`, 25 levels, inside the same time limit.

- `near` now narrows its matches the way a click without `near` does: the exact words before a longer name that holds them, a control before plain text, the page before the browser's own bars.

**A thing that moved is pressed where it is.** A page can move its things between the look that found one and the press: buttons that change places, a list that loads above the target, a panel that slides in. Right before the press, the point is asked once more what is at it.

- When something else is there, or the match is still under the point but no longer with its middle on it, the page is read again and the match is pressed where it is now.
- A thing that is somewhere else at every look is on the move. It is looked for until it rests, for up to 1.2 s, and pressed there.
- One that never rests is not pressed: `'Catch 639M' keeps moving: it was at [397, 223], then at [401, 240], and at [404, 251] at the last of 12 looks. Nothing was pressed, a click would have missed it. chase presses a thing that moves: {"action": "chase", "text": "Catch 639M"}`. Such a click used to miss, and the reply said the thing had been clicked.
- When it has left the screen, nothing is pressed and the step says so: `'Calm Falcon' was at [101, 151] when the page was read and is not on screen any more`.

**`chase` does not follow one word of a pale button.** A button with a face as pale as the page has nothing that stands out but its label. When the keyboard got no answer, the mouse followed one word of that label: the place jumped about, the press missed, and the jump was counted as the page's answer. Now the reply says that the keyboard got no answer and that nothing distinct is drawn there to follow.

**A button inside a box that scrolls on its own is reached.** `click_text` on a match that is in the page but out of view turned the wheel over the middle of the window, which scrolls the page or nothing. A button in a list, a table body or a row of cards that scrolls sideways was never reached: `it exists but stayed off screen after 6 scroll steps`. The match is now asked to come into view by its own container, with no wheel and no pointer, and the wheel is the fallback.

**A browser's own question box takes the press.** A browser drops presses on its own boxes (a page's question, "Leave site?") for their first half second. `OK` pressed in the call after the one that opened the box did nothing, every time. A press on one of the browser's own buttons now waits until 650 ms have passed since Hekaton's last input.

**`fill` sets a date field and a slider.**

- A browser's date field is three boxes. A date typed as one text went into them in their own order (`2027-09-20` became month 02, day 02, year 70920) and was called a failure whatever went in, since the field itself holds no value to read back. Each box now gets its own digits and is read back.
- A slider was no field at all (`no option "11"`). It is now set by its own action, or steered there with the arrow keys and read back after every push. A number it cannot stand on is told with the number it stopped at.

**A text click under another window is refused.** A `click_text` or `replace_word` whose match lies under a window of another program was pressed into that window. It is now refused with the way out (`window op=focus`).

**A click on a thing that a small window lies over is refused.** A browser shows its own small windows over a page: after text is selected it puts a bar of buttons beside it. A `click_text` whose match was under that bar pressed the bar's "Search" button, and a search window opened. Before a press, Hekaton now asks which window is at the point. When it is not the window the step means, nothing is pressed, and the step says what covers it and the way out: `'Send' at [412, 300] is covered: another window lies on top of it there. Nothing was pressed, the click would have gone to that window. Close what covers it first (the escape key closes most menus and bubbles), then click again.` A press is refused only when the window on top names something else at the point: the open list of a drop-down, a small window of its own that names nothing there, is pressed as before.

**A browser's own small windows no longer turn a picture into the full screen.** With one window allowed, a picture shows that window, and the full screen when another window lies over it. The bar Edge shows over selected text is a small window the browser window owns, and where it lay on one of the points looked at, the next picture was the full screen, with every coordinate the model had read off the window picture. A window the scoped window owns (that bar, the open list of a drop-down, a menu) now counts as part of it.

**`chase` closes a browser's bar over selected text before its keyboard presses.** Edge's bar stays open until something closes it, and while it is open Space on a focused button presses nothing: on screen 0 of 4 chases were answered with it open, 4 of 4 with Escape first. Before the keyboard presses a control, `chase` presses Escape when the program has such a small window open (one without a title, so never a dialog) and the control is not in it. The reply says so. Typing into a field clicked after a selection was not affected (8 of 8).

**A double-click opens a folder in File Explorer.** With an app list set, Enter or a double-click on File Explorer's file list was refused, because it can open the selected file in another app. A double-click now goes ahead when the item under the pointer is, on disk, a folder inside the folder the window shows (Hekaton asks Windows which folder that is). A file, a name that could be a file with its extension hidden, and anything that cannot be told (This PC, a search, a library) are refused as before, and so is Enter.

**`fill` and `copy_text` work in the window the call means.** With a call scoped to a page while another app was in front (a sum had just been done in a calculator), `fill` looked for the page's field in the calculator: `no fields found in this window`. `fill` and `copy_text` that name no window now use the window a read means, as `find_text` and `read` do.

**A refused double click in a folder window names the way in.** Enter or a double click in a folder window stays refused, because it can open a file in another app. The refusal now also says how to go into a folder: the `folder` step with its path.

**A reply says when another window came to the front.** A press that brings up a window of another program now says `another window is in front now: 'Title'` where it used to say `no new text`, and a `read` later in the same call reads that window.

**`follow`: keep the pointer on a thing that moves.** `chase` presses a moving thing. `follow` only stays on it, for a bat that has to stay under a ball or a slider that tracks a marker.

```json
{"action": "follow", "coordinate": [412, 300], "axis": "x", "timeout": 20}
```

- `coordinate` is where the thing is in the last picture. With `axis` the pointer keeps its own row (`"x"`) or column (`"y"`) and follows along the other one. It ends when `until` turns true, the time is up, the thing is gone or another window comes to the front, and the reply says how long it stayed on and how fast the thing went.
- It presses nothing. The stop key ends it like any other step, and so does a person who takes the mouse: it stops at once and says so.
- `follow` and `chase` work in the window in front. A call scoped to a window that is behind another one is refused with the way out (`window op=focus`).

**A drag split over two calls is no longer refused.** With the mouse button held, a call's `scope` was refused even when its window was already in front. Only a scope that would have to bring another window to the front is refused now, and the message names the way out (`left_mouse_up`).

**The far edge of a picture is its last row and column.** A picture 745 high has rows 0 to 744; a model that means the very bottom writes 745, and the step was refused. 745 now means row 744. One past that is still refused.

**Hekaton Talk, a first version, for Windows.** Say what you want done, and Hekaton does it while you are still talking. Speak up while it works and it changes course. "Stop" stops the mouse and keyboard at once, without asking the model. It works with Claude through Claude Code, or with a model on your own PC. See [talk/README.md](talk/README.md).

**A glow instead of a label.** While Hekaton acts, a soft warm light runs along the edges of every screen, the way a room light tells you someone is in. It replaces the "Hekaton is driving" tag and the turning mark on the pointer. It fades in at the first step and stays steady for the whole job: Talk tells Hekaton when its job starts and ends (`hekaton job start|end`), so it no longer blinks off while the model thinks between steps. Without a job it stays up 6 s after the last step. Like the old sign, it never shows in Hekaton's own pictures and takes no clicks. `driving_sign = hands` brings the old look back.

**Your stop key stays yours.** A second Hekaton on another port (a test build, a benchmark) no longer takes Ctrl+Alt+Shift+F12. Before, your own Hekaton, started while a test one held that key, fell back to Ctrl+Alt+Shift+Pause and kept it, so the key you know did nothing. The second one still stops on Shift+Esc, and `hekaton daemon --hotkey` gives it the key anyway (`--no-hotkey` still wins). When another program holds your key, Hekaton says so: a WARNING line in the log, a `hotkey_warning` field in `/health`, a line in `hekaton status`, and a one-time note on the next reply to the AI. On Windows it tries your key again every 10 s and moves back to it once it is free. On a Mac it keeps the stand-in until Hekaton restarts.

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
