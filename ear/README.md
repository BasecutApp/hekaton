# Hekaton's ear

Talk to any AI app that uses Hekaton, and interrupt it while it works. The Claude app, Claude Code, Codex, a local model: the same words reach each of them the same way.

## Start it

Open `Start-Ear.cmd`. The first time, it sets up Python packages for reading speech (it uses Hekaton Talk's when Talk is installed). Then it listens on the default microphone. `Start-Ear.cmd --mic "Headset"` picks another one.

Your voice is turned into words on this computer (Whisper) and sent only to the Hekaton daemon on this computer. The sound is never saved or sent anywhere.

## Wake it, send it away

The ear starts asleep and can stay on all day.

- Say "hey Hekaton" to wake it. You hear a short rising chime. Say what you want in the same breath if you like: "hey Hekaton, show me where the settings are".
- Say "go away", "ignore me" or "go to sleep" when you are done. You hear a falling chime. It also falls asleep after 5 quiet minutes (`--awake-minutes 10` changes that).
- Asleep, it only listens for its name, with a tiny speech reader on the processor: about 12 MB of memory, well under 1% of one processor core, nothing on the graphics card. Nothing you say while it sleeps is sent anywhere, except a lone "stop", which always pauses Hekaton.
- Awake, it reads speech with the bigger reader (on the graphics card when there is room) and gives that memory back when it falls asleep.
- `Start-Ear.cmd --awake` skips the wake word: it listens from the start and never sleeps. `--no-sound` turns the chimes off.

## What happens when you talk

- While the AI is working through Hekaton, start talking and Hekaton stops before its next click or key. When your sentence ends, the AI gets your words in Hekaton's reply. The newest words win.
- Said something while the AI was thinking? Its next Hekaton call does not run until it has read your words.
- "stop" on its own pauses Hekaton, the same as Shift+Esc. "go on" resumes it.
- An AI can wait for you to speak (`listen`) and answer out loud (`say`). While Hekaton speaks, the ear's words are ignored, so it does not hear itself.

## What it cannot do

- It cannot tell your voice from a television or another person in the room. While it is awake, anything the microphone hears as a sentence reaches the AI.
- It wakes only on a greeting and its name at the start of a sentence ("hey Hekaton", "hi Hekaton"). "Hekaton" alone, or the name in the middle of a sentence, does not wake it.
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
