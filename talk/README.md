# Hekaton Talk

Say what you want done, and Hekaton does it on your screen while you are still talking. Windows 10 and 11. This is a first version.

You can change your mind halfway. Speak up while it works and the newest words win: "No, wait. Make it Denver."

## Start

1. Install Hekaton 0.6.0 or later and run `hekaton acknowledge` once. See the [main page](../README.md#install).
2. Install Python 3.11, 3.12, 3.13 or 3.14 from python.org. One of the speech packages has no build for 3.15 yet. Having 3.15 next to one of these is fine.
3. Pick the AI. Claude works through [Claude Code](https://code.claude.com), signed in with your own plan. Talk looks for `claude.exe`, so use the Windows installer of Claude Code: a copy installed with npm may not be found. A model on your own PC works through any server that speaks the OpenAI chat format, such as llama.cpp, LM Studio or Ollama.
4. Get this folder: on the [main page](https://github.com/BasecutApp/hekaton) choose Code > Download ZIP and unzip it. It is not part of the release download.
5. Open `talk\Start-Talking.cmd`. The first start sets up its Python packages and downloads the speech reader: about 1.6 GB for a graphics card, about 150 MB for the processor.

A small bar rises at the bottom of the screen, with a Hekaton button on the taskbar. That button, or Ctrl+Alt+Space, shows and hides it. To use another key, pick "Key that shows and hides me..." in the bar's menu (for example ctrl+alt+h); it takes effect the next time Talk opens. Talk, or type in the bar. Hiding it, or closing it from the taskbar, leaves it listening for "hey Hekaton" (see below). To turn listening off, pick Stop listening in its menu: nothing listens until you open Talk again.

| Say | What happens |
| --- | --- |
| anything | it gets ready while you talk (the model starts, it looks at the screen) and acts once you have settled: half a second of quiet at Pace fast, 0.7 s at normal, 1 s at careful. A short whole request ("open Spotify", "scroll down") goes at once |
| anything, while it works | its hands wait from the first tenth of a second of your voice. A cough or a remark ("nice", "oh no"): they carry on about a second later. A correction or a new request: the steps it was taking are dropped and it changes course |
| "wait", "hold on", "hold up", "hang on", "actually", "not that", "not yet", "don't", "one sec", "never mind", "scratch that", "back up", "undo", "whoa", "no" | a correction, also after "oh", "uh", "um", "okay", "so", "well" or "hey", anywhere in your first four words ("oh, actually wait") |
| "Hekaton, ..." or "hey Hekaton, ..." (30 s after its last turn) | half a minute after your last request, its last step or its last reply, it takes words only with its name first, so talk in the room or a dictation into another app does not reach it. It stays open and ready, so the name works at once, in the same breath as the request. While another program records from the microphone (dictation, a call), it needs its name every time, and its hands do not wait for that voice. "Its name first after" in Listening changes the half minute |
| "go away", "ignore me" | the bar hides, and Talk only listens for its name |
| "hey Hekaton" (while hidden) | the bar comes back; say the rest in the same breath if you like: "hey Hekaton, show me where the settings are" |
| "stop" | the mouse and keyboard stop at once, without asking the model, even while it is hidden |
| "go on" | it may act again. If Hekaton is still paused after all (paused again at once), the bar says so, by what, and the key that lets it go |
| "yes" or "no" | answers a question on the bar |
| "where is ...? Show me." | it marks the exact button or word on your screen |
| "plan my weekend in Chicago: a flight, a hotel, the weather" | it opens a window for each part and works on all of them at the same time |
| "the second this says click, click it, five times" | it waits for your whole sentence, then reacts by itself in about a tenth of a second |

With several windows at work, what you say goes to all of them. "Make it Denver" changes every one.

Its hands wait for a voice that is clearly louder than the room and than what your speakers play just then (Windows reads its own speaker meter for that), so a game, a TV or music does not hold them. On a Mac there is no speaker meter, and only a voice 4 times louder than the room holds them. With an older Hekaton, one without its short hold, Talk pauses it instead: the glow and the pointer go down for that moment, and after a remark or a cough the rest of the list runs again from the step that stopped. A step that may have half happened (a click, a key, typing) is never sent twice; the model is told to look first. While that pause is on, Talk watches the stop key itself (Esc or Pause).

Shift+Esc stops it too, and so does touching the mouse or keyboard while it works: it gives them back at once. Say "go on" to let it continue; after you touched the mouse or keyboard, your next request does that too. Talk keeps to what Hekaton really does: opened while Hekaton is paused, or paused or let go from outside Talk (its keys, another program), the bar says so within 2 s, with what paused it and how long ago.

Hidden, Talk closes, and Hekaton's ear (`ear\ear.py`, beside it) listens for "hey Hekaton" and opens it again, with the rest of what you said as your first request. On Windows, Talk opened by hand is opened through the ear for that reason: one of the two listens at a time. Asleep, the ear costs about 0.2% of one processor core and 26 MB; Talk hidden but running held 1.9 GB. Nothing you say while it is asleep reaches the model, except a lone "stop". Over a TV or a game the ear looks for its name every 2 s, when a voice is clearly louder than the sound. Each look goes in `%LOCALAPPDATA%\hekaton-ear\ear.log` (its words only when they could be a wake, so the log is no record of the room).

The Listening part of the menu:

| Item | What it does |
|---|---|
| Wake name... | the names it wakes to, split by commas. Hekaton is the default and also answers to the ways it is said ("Hackathon"). A short or common name (Claude, ChatGPT, computer) wakes it more often when a TV or a podcast says it |
| Test the wake word (30 s) | the ear listens on your microphone for 30 s and shows each look on the bar: what it read and whether it would wake. Nothing opens, nothing is sent, nothing is kept, and Talk does not act on what you say meanwhile |
| Its name first after | 15 seconds, 30 seconds (the default), 1 minute or never: how long after its last turn it still takes words without its name |
| Hide after quiet | 5 minutes (the default), 15 minutes, 1 hour or never. The quiet counts from the last thing that happened (your words, its words, a step it took, a question on the bar), so it never hides while it works or right after |
| Start at login, asleep | the ear starts each time you log in, asleep, so "hey Hekaton" works with nothing open |

To turn the wake word off altogether, set `"wake": false` in `%LOCALAPPDATA%\hekaton-talk\settings.json`: then hiding only hides.

## On a Mac

The same bar, started a different way. It is new and has not been run on a real Mac yet.

1. Install Hekaton for the Mac. Talk looks for it in `~/Applications/hekaton.app`, then `/Applications/hekaton.app`, then on the PATH. Set `HEKATON_BIN` to point somewhere else.
2. Install Python 3.11, 3.12, 3.13 or 3.14, and Claude Code (or pick a model on your own Mac in the menu).
3. In this folder, run `./start-talking.sh`. The first start sets up its packages. Options go after it, for example `./start-talking.sh --brain opus --apps "Safari,TextEdit"`.

The key is Control+Option+Space, or the one set in the menu (Control+Option+H if that does not work). macOS asks for three grants for the terminal, or the Python, that Talk runs from. Allow all three in System Settings > Privacy & Security, then start Talk again:

- Accessibility: for the key, and for placing windows.
- Screen Recording: for the pictures and for finding words on the screen.
- Microphone: to hear you.

On a Mac, programs are named the way the Dock shows them: `Safari`, `Google Chrome`, `Brave Browser`, `Firefox`, `Microsoft Edge`, `TextEdit`. Speech is read on the processor, since there is no graphics card path. Its settings and log are in `~/Library/Application Support/hekaton-talk`. There is no Dock icon and no taskbar button: the key, or "hey Hekaton", shows and hides the bar.

## What it may touch

It may use any app on the screen, the same way you do. To keep it to some programs, pick "Web browsers only" (Edge, Chrome, Brave and Firefox) in the bar's menu, choose your own list there, or open it like this:

```bat
Start-Talking.cmd --apps mspaint.exe,msedge.exe
```

All of Hekaton's own checks stay on. When Hekaton needs your approval, the bar shows the question, and silence means no. On top of that, the bar waits 3 seconds before it presses a button named Send, Buy, Delete, Enroll, Drop, Confirm or the like, so that you can say "no". Silence means yes to that one. When it clicks a spot in the picture, it reads the name of what is there first. Some programs tell nothing about their buttons, and then there is no wait.

## Which Claude

The menu picks between a quick model and a strong one. The quick one, Sonnet, is the default and right for browsing and clicking. Pick Opus for making things: asked for a city in Blender, Sonnet made grey boxes, and Opus wrote about 300 lines and had a lit skyline growing about a minute and a half after the request.

```bat
Start-Talking.cmd --brain opus --apps blender.exe
```

Several windows at once uses one Claude session per window, so it uses up your plan faster.

## Use a model on your own PC

Start the model server, then:

```bat
Start-Talking.cmd --brain local --local-url http://127.0.0.1:8080/v1
```

The model needs tool calls, and pictures help. Tested with Qwen4 35B on an RTX 3090: "Find the most overdue bill, and open it" was done about 5 seconds after the last word, in an accounting app. Longer jobs are less sure. The same model twice failed to reach the 256 tile in 2048, and once said it had.

## Where your words go

Your voice is turned into words on your PC, and the sound is never saved. The words, and pictures of your screen, go to the AI you picked. With a model on your own PC, nothing leaves it.

On your PC, the words and the steps it took are kept in `%LOCALAPPDATA%\hekaton-talk\talk.log` until the next start. Your settings, and anything you asked it to remember, are in `settings.json` in the same folder.

## Limits

- The Mac version is new and has not been run on a real Mac yet. Windows 10 and 11 is the one that has been tested.
- Long jobs still take minutes. Three supplier invoices took 95 seconds.
- A timed rule, such as clicking the moment something turns green, stops by itself after 110 seconds at most.
- Tested so far with recordings of one person's voice, in English only. If your microphone gives you trouble, please open an issue.
- It does not know whose voice it hears. In a loud room, or with a video playing, it can act on words that are not yours, and that includes a "yes" to a question on the bar. Mute it with the microphone button.

Tests, with no model and no microphone: `python test_parts.py`.
