# Examples

| File | What it is |
|---|---|
| `holo4_agent.py` | A small agent loop in which a different computer-use model (H Company's Holo4) picks each step and Hekaton carries it out, safety gate included. macOS, Python standard library only. Needs an H Company API key in `HAI_API_KEY` (or the macOS Keychain item `hai-api-key`). Usage is at the top of the file. |
| `demo_overlay.py` | Turns a screen recording and the `events.jsonl` log that `holo4_agent.py` writes into a demo video with a step log and a timer beside the recording. Needs `ffmpeg`. |
