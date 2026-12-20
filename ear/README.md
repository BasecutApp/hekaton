# Hekaton's ear

Talk to any AI app that uses Hekaton, and interrupt it while it works. The Claude app, Claude Code, Codex, a local model: the same words reach each of them the same way.

## Start it

Open `Start-Ear.cmd` (on a Mac, run `ear/start-ear.sh` in Terminal; the Mac asks once for the microphone). The first time, it sets up Python packages for reading speech (it uses Hekaton Talk's when Talk is installed). Then it listens on the default microphone. `Start-Ear.cmd --mic "Headset"` picks another one.

**Start at login.** If you said yes to voice in Hekaton's first-time setup, the ear's first start also makes it start each time you log in (only for you: a Run entry on Windows, a LaunchAgent on a Mac). `Start-Ear.cmd --at-login off` stops that and it stays off; `--at-login on` turns it back on. Remove it this way before you delete the ear's folder.

Your voice is turned into words on this computer (Whisper) and sent only to the Hekaton daemon on this computer. The sound is never saved or sent anywhere.

## Wake it, send it away

The ear starts asleep and can stay on all day.

- Say "hey Hekaton" to wake it. You hear a short rising chime. Say what you want in the same breath if you like: "hey Hekaton, show me where the settings are".
- Say "go away", "ignore me" or "go to sleep" when you are done. You hear a falling chime. It also falls asleep after 5 quiet minutes (`--awake-minutes 10` changes that).
- Asleep, all that runs is the microphone and a check for loudness. When a voice is clearly louder than the room has been, a small speech reader starts in its own process and reads the first seconds of the sentence for the name, again after a pause ("hey... Hekaton"), and the last 3 s of every 2 s while sound goes on and on. Over a TV, music or a game it reads only when something is clearly louder than that sound, a voice nearer the microphone. The reader ends after a quiet minute. Nothing you say while the ear sleeps is sent anywhere, except a lone "stop", which always pauses Hekaton.
- Awake, the bigger reader starts in its own process (on the graphics card when there is room), and the small one reads your words until it is ready. Falling asleep ends that process, which is the only way to give all of its memory back.
- `Start-Ear.cmd --awake` skips the wake word: it listens from the start and never sleeps. `--no-sound` turns the chimes off.

## What it costs

Measured over 5 minutes each with recordings instead of a microphone, in percent of one processor core:

| Around it | Processor | Memory |
|---|---|---|
| A quiet room | 0.2 to 0.4% | 26 MB, plus 156 MB while the reader is open |
| A TV, podcast or game playing nonstop | 0.8 to 1.4% | 30 MB, plus about 210 MB for the reader |

No graphics card while asleep. How it was measured, and how well it wakes, is in `wakebench/README.md`.

## With Hekaton Talk

When Talk sits beside the ear (`talk\talk.py` next to `ear\`), "hey Hekaton" opens Talk instead, and the rest of the sentence is your first request: "hey Hekaton, show me where the settings are". Ctrl+Alt+Space (or the key set in Talk's menu) opens it too. While Talk is open it has the microphone and the key; "go away", "ignore me" or 5 quiet minutes close it, and the ear listens for its name again. Talk opened by hand starts the ear if it does not run (`--open`) or asks the one that runs, so one of the two listens at a time; a second ear started by mistake ends at once. Stop listening in Talk's menu ends both. `--talk off` keeps the ear on its own.

- `--names "Hekaton, Claude"` sets the names it wakes to; without it, Talk's "Wake name..." setting.
- `--test 30` is the wake test in Talk's menu: 30 s on the microphone, each look printed with what it read and whether it would wake. It opens nothing, sends nothing and keeps nothing.
- Each look while asleep goes in `ear.log` in the ear's folder, with the time and what came of it. The words read are kept only when they could be a try at waking it ("hey", or a name), so the log is no record of what is said near the computer. Each time Talk opens, a line says why: what the looks read and where the request began.

## What happens when you talk

- While the AI is working through Hekaton, start talking and Hekaton stops before its next click or key. When your sentence ends, the AI gets your words in Hekaton's reply. The newest words win.
- Said something while the AI was thinking? Its next Hekaton call does not run until it has read your words.
- "stop" on its own pauses Hekaton, the same as Shift+Esc. "go on" resumes it.
- An AI can wait for you to speak (`listen`) and answer out loud (`say`). While Hekaton speaks, the ear's words are ignored, so it does not hear itself.

## What it cannot do

- It cannot tell your voice from a television or another person in the room. While it is awake, anything the microphone hears as a sentence reaches the AI.
- It wakes on a greeting and its name ("hey Hekaton", "hi Hekaton", "so, hey Hekaton"), at the start of a sentence or in the middle of sound that goes on. The name said alone can wake it too, since a fast "hey" is often lost, but only when a second read with no hint hears it too and it begins the sentence. Led by its hint, the small reader writes a lone "Hekaton." over a short reply ("Thank you.", "How are you doing?"): on one real evening that opened Talk four times while its owner talked to someone else. The name inside another sentence ("we went to a hackathon", "I paid for Hekaton") does not wake it.
- Over sound as loud as your voice it mostly misses you: say it nearer the microphone than the TV is.
- English only.
- An AI only hears your words through Hekaton. When it is not working on something, nothing reads them until its next Hekaton call.

## For other programs

Anything that reads speech can be an ear. Post one JSON object per event to `http://127.0.0.1:47811/voice` with the daemon's token (the file `%LOCALAPPDATA%\hekaton\token`) in the `X-Hekaton-Token` header:

| Event | When |
|---|---|
| `{"event": "ready"}` | It starts listening (or wakes), and every 30 seconds while it does |
| `{"event": "words", "text": "so far"}` | A sentence is being said (the first one stops a running call) |
| `{"event": "done", "text": "the whole sentence"}` | The sentence ended |
| `{"event": "cancel"}` | What started was not speech after all |
| `{"event": "bye"}` | It stops listening (or falls asleep) |
