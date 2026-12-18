# Hekaton's ear

Talk to any AI app that uses Hekaton, and interrupt it while it works. The Claude app, Claude Code, Codex, a local model: the same words reach each of them the same way.

## Start it

Open `Start-Ear.cmd`. The first time, it sets up Python packages for reading speech (it uses Hekaton Talk's when Talk is installed). Then it listens on the default microphone. `Start-Ear.cmd --mic "Headset"` picks another one.

Your voice is turned into words on this computer (Whisper) and sent only to the Hekaton daemon on this computer. The sound is never saved or sent anywhere.

## What happens when you talk

- While the AI is working through Hekaton, start talking and Hekaton stops before its next click or key. When your sentence ends, the AI gets your words in Hekaton's reply. The newest words win.
- Said something while the AI was thinking? Its next Hekaton call does not run until it has read your words.
- "stop" on its own pauses Hekaton, the same as Shift+Esc. "go on" resumes it.
- An AI can wait for you to speak (`listen`) and answer out loud (`say`). While Hekaton speaks, the ear's words are ignored, so it does not hear itself.

## What it cannot do

- It cannot tell your voice from a television or another person in the room. Anything the microphone hears as a sentence reaches the AI.
- English only.
- An AI only hears your words through Hekaton. When it is not working on something, nothing reads them until its next Hekaton call.

## For other programs

Anything that reads speech can be an ear. Post one JSON object per event to `http://127.0.0.1:47811/voice` with the daemon's token (the file `%LOCALAPPDATA%\hekaton\token`) in the `X-Hekaton-Token` header:

| Event | When |
|---|---|
| `{"event": "ready"}` | It starts listening, and every 30 seconds while it does |
| `{"event": "words", "text": "so far"}` | A sentence is being said (the first one stops a running call) |
| `{"event": "done", "text": "the whole sentence"}` | The sentence ended |
| `{"event": "cancel"}` | What started was not speech after all |
| `{"event": "bye"}` | It stops listening |
