# Wake word bench

Measures how well "hey Hekaton" wakes the ear and how often other sound wakes it by mistake, with
no microphone and no person: the PC's own voices say every line, mixed over other sound. The voices
are used to test, never to train anything.

## What it builds

`build.py` speaks the lines in `texts.py` with the Windows voices (David, Zira, Mark and the newer
David and Zira) at three speeds and three pitches, then lays them out as long recordings:

| Recording | What is in it |
|---|---|
| `P_quiet` | 990 "hey Hekaton" lines alone in a quiet room, some with an echoey room, some pitched up or down |
| `P_<sound>_<dB>` | "hey Hekaton" said every 10 to 18 s over room noise, music, TV-like talk, podcast-like talk or game sound, 10, 5 or 0 dB louder than it |
| `N_hard` | 780 sound-alikes ("hey Kate", "a cotton", "hey Hekate", "we went to a hackathon") |
| `N_talk`, `N_podcast`, `N_tv`, `N_game`, `N_music`, `N_room` | 7 hours of sound with no wake word in it |
| `D_dismiss`, `D_keep` | "go away" and "ignore me", and ordinary requests that must not put it to sleep |
| `N_chat` | one side of a conversation with someone in the room: 1,350 short replies with no name ("Thank you.", "How are you doing?"), near the microphone, across the room or turned away (`chat.py`) |

Talk is read aloud from the description text of the Python packages installed on the PC and the
Python library's own documentation. Music comes from a folder you name (`--music`); without one,
shaped noise stands in. Game sound is made in code: shots, bursts, explosions, steps and beeps under
the music, with voice callouts.

## Running it

```
python build.py D:\wakebench --music <folder of mp3s> --hours-talk 3
bash run_pool.sh D:\wakebench now 2 P_quiet P_tv_10 N_tv ...     (sim.py per recording, 2 at a time)
python chat.py D:\wakebench                                  (N_chat, after build.py)
python score.py D:\wakebench D:\wakebench\res\now\*.json
python opens.py D:\wakebench D:\wakebench\res\now\*.json    (the times Talk would open, and why)
python gate.py D:\wakebench D:\wakebench\res\now
python hint_exp.py D:\wakebench D:\wakebench\res\hint.json
python dismiss_check.py ..\ D:\wakebench D:\wakebench\res\dismiss.json
python realtime.py ..\ D:\wakebench D:\wakebench\res\delay.json
powershell -File cpu_meter.ps1 -Ear ..\ -Clip tv.wav -Out tv.json -Python <venv python>
```

`sim.py` runs the ear's own listening loop over a recording as fast as the reader allows, with the
reader the sleeping ear uses, at idle priority. Reads are cached by their exact sound, so a change to
the rules or the gates re-scores in minutes. `gate.py` shows how many looks a loudness gate would
skip. `hint_exp.py` reads the same 600 windows with six reader hints. `realtime.py` plays clips at
the speed they were spoken, with the ear's real reader processes, and times the end of each sentence
to the moment the ear hands Talk the words.

`WAKE_NAMES="Claude"` before `sim.py` tries another wake name on recordings built with it (the
positive lines say that name instead of Hekaton). `../test_asleep.py D:\wakebench` plays the first
10 lines of P_game_10 in real time to the ear in its wake-test mode and to Talk's old in-process
sleep, and passes when the ear wakes for at least 6 and twice as many.

## Results (December 2026)

| Measure | Before | Now |
|---|---|---|
| Wakes, quiet room | 733/990 (74%) | 937/990 (94.6%) |
| "hey Hackathon", quiet room | not measured alone | 175/180 (97%) |
| Wakes said 10 dB over TV, podcast, music, game, room noise | 105/204 | 160/204 (78%) |
| Same, 5 dB over | 50/201 | 94/201 |
| Same, 0 dB (as loud as the sound) | 17/198 | 20/198 |
| False wakes, 7 hours with no wake word | 0.5 per hour (4 hours) | 0 |
| Sound-alikes that woke it | 44/780 | 44/780 ("okay, hack it on" 11, "hey Hekate" 8) |
| False opens, 2.3 hours of one side of a conversation with no name (`N_chat`, `N_chat_hard`) | 4 (1.75 per hour) | 0 |
| False opens, 300 sentences that only mention Hekaton ("I paid for Hekaton") | 8 | 4 |
| Ordinary requests taken as "go away" | 87/570 | 0/570 |
| Talk opened, after the last word (real time, quiet room) | not measured | 1.56 s median, 20 of 20 |
| Talk opened over a TV, after the last word (simulated) | about 4.5 s | 1.1 s |
| Looks per hour of nonstop TV | every sentence | 125 |

What changed, in the order it mattered:

1. The reader hint. With "Hekaton is an app. Hey Hekaton, open it." in front of it, the small reader
   wrote "hey Hekaton" whole for 216 of 240 test windows, against 157 with the old hint. It also
   writes it into other sound now and then, so a second read with the old hint must hear the name
   too, and a read that copies the hint's own words ("open it") does not count. Looser second reads
   were tried: each extra wake they gave cost 2 to 3 sound-alike wakes.
2. Words before "hey" ("so", "um", "uh", "well") are allowed, the ear looks again after a pause, so
   "hey... Hekaton" is not lost to a read of "hey" alone, and a read of the name alone counts.
3. Over sound that goes on and on, the ear reads its last 3 s every 2 s, but only when something in
   them is clearly louder than the sound has been, and only when there is at least 0.4 s of voice.
   A TV left on gets 125 looks an hour instead of 1,675; a room's knocks and clicks get none.
4. The ear's sense of "the sound before" now includes the quiet it skips, so a sentence after a
   pause is judged against the quiet, not against the last sentence.
5. Over a TV the sentence never goes quiet, so Talk opens when the nearer voice stops.
6. Looks read 3 s plus 3 s of quiet instead of padding to 30 s, a fifth of the work per look.
7. The name alone. Led by its hint, the small reader writes a lone "Hekaton." over a short reply said
   quietly, muffled or through a narrow band ("Thank you.", "It's fine."); on one real evening that opened
   Talk four times while its owner talked to someone else, with the rest of the sentence as a request
   ("you.", "are you doing?"). Now a look that reads only the name is read again with no hint, and only
   a name heard then counts; and such a wake opens Talk only when the whole sentence begins with the
   name. The cost, on the 1,274 wakes of the quiet room, the five 10 dB recordings and TV and podcast at
   5 dB: 16 fewer (1,139 to 1,123; quiet
   room 936 to 926 of 990): 18 lost and 3 gained. 17 of the 18 were a short "hey Hekaton" whose "hey" the
   look lost, and whose name the read with no hint did not write as the name.

## What it costs

`cpu_meter.ps1` runs the ear on a 5 minute recording in real time and adds up the processor time of
the ear and every reader process it starts, in percent of one core:

| Sound | First measure | Now | Memory now |
|---|---|---|---|
| Quiet hiss | 0.17% | 0.21% | 25.5 MB |
| Room noise | 4.6% | 0.39% | 27 MB + 156 MB reader |
| TV | 7.9% | 1.11% | 30 MB + 203 MB reader |
| Game | 4.5% | 0.82% | 28 MB + 254 MB reader |
| Podcast | 7.0% | 1.39% | 30 MB + 210 MB reader |

Where the first measure went, and the fix for each:

- The reader started at every sentence, even when no look would follow. It now starts only for a
  voice a look will read, and stays while sound goes on.
- Intel's maths library kept a packed copy of the model: 1 GB of memory. The ear turns it off
  (`CT2_USE_MKL=0`); reads take the same time.
- After each read the reader's threads kept spinning: 0.8 s of processor time for a 0.06 s read.
  `KMP_BLOCKTIME=0` puts them to sleep at once, and the reader uses 2 threads, not 4.
- A 30 s practice read at each start is gone; the first real read is only 0.02 s slower.

## Limits

The voices are synthetic. Real voices slur, trail off and speak over each other more, so real wake
rates will be lower than these. The no-wake hours are read-aloud text, not real conversation.
A voice that is not clearly louder than the TV or music it is said over is mostly missed; that is
the price of reading next to nothing while a TV plays.
