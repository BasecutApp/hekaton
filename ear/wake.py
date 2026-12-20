"""The wake word: "hey Hekaton" wakes the ear, "go away" or "ignore me" puts it back to sleep.

While asleep the ear only looks for its name: a small speech reader on the processor reads a few
seconds at a time and keeps nothing. What is said while it sleeps is never sent
anywhere, except a lone "stop", which always pauses Hekaton.

The names it wakes to are a setting ("names" in Talk's settings): Hekaton by default, with the ways
it is said and read back ("Hackathon"), and any other name as written ("Claude", "ChatGPT").
"""
import json
import re
import socket
from pathlib import Path

# Said as "Hekaton", "Hackathon", "heck a ton"; read back as "Hikitan", "Heckoton", "Hikatan"...
NAME = re.compile(r"h?[aei]y?(?:ck|k|c|kk)[aeiou]?r?t+h?[aeiou]+n+e?")
GREETINGS = {"hey", "hay", "hei", "hi", "high", "eh", "ey", "ay", "okay", "ok", "oh", "yo",
             "hello", "hallo", "hiya"}
BEFORE = {"so", "um", "uh", "umm", "uhh", "er", "erm", "well", "and", "alright", "all", "right", "hmm", "now"}  # may come before "hey"
FILLER = {"all", "right", "alright", "okay", "ok", "thanks", "thank", "you", "so", "now", "please",
          "just", "and", "hey", "hekaton"}
SLEEP_PHRASES = ["go away", "ignore me", "ignor me", "stop listening", "go to sleep", "go back to sleep",
                 "leave me alone", "thats all", "that's all", "that is all", "you can go", "dismissed", "sleep"]
SLEEP_WORDS = sorted((p.split() for p in SLEEP_PHRASES), key=len, reverse=True)
TAIL = {"for", "now", "a", "bit", "while", "minute", "second", "please", "thanks", "thank", "you", "again", "then",
        "okay", "ok", "so", "just", "right", "away"}  # what may follow "go away": "for now", "for a bit, thanks"
LEAD = re.compile(r"^\s*[\w'-]+(?:\s+[\w'-]+)?\s*[,.!?]+\s*(.+)$")
STOP = {"stop", "stop stop", "stop now", "stop it", "stop that", "pause"}
HINT = "Names: Hekaton, Hekaton Talk."  # for other names see use(); leads the reader to write the name one way; "Hey Hekaton." made it skip the name when said
# The sleeping ear's looks: with these words before it, the small reader wrote "hey Hekaton" whole for
# 216 of 240 test wakes over noise, music and talk, against 157 with HINT. It also writes it into a game
# shout or a talk now and then (5 of 360 windows), so a second read with HINT must hear the name too.
LOOK_HINT = "Hekaton is an app. Hey Hekaton, open it."
ECHO = re.compile(r"\bopen it\b|\bis an app\b|\bare apps\b", re.I)
DEFAULT_NAMES = ["Hekaton"]
NAMES, OTHER = list(DEFAULT_NAMES), []  # the names it wakes to; the ones besides Hekaton as letters only ("chatgpt")


def letters_of(text):
    return re.sub(r"[^a-z]", "", str(text).lower())


def hints(names):
    """The reader's hints for these names: HINT for the second read, LOOK_HINT for the looks.
    For Hekaton alone they are the two above, which the bench tuned."""
    first, talk = names[0], ["Hekaton Talk"] if "Hekaton" in names else []
    look = (f"{first} is an app. " if len(names) == 1 else f"{' and '.join(names)} are apps. ") + f"Hey {first}, open it."
    return f"Names: {', '.join(names + talk)}.", look


def use(names):
    """Wake to these names: a list, or one text with commas ("Hekaton, Claude"). Hekaton is heard
    with its sound-alikes ("Hackathon" is Hekaton); any other name must be read as written, or one
    letter off when it is 6 letters or longer. Nothing given: Hekaton. Returns the names in use."""
    global NAMES, OTHER, HINT, LOOK_HINT
    if isinstance(names, str):
        names = names.split(",")
    got = []
    for n in names or []:
        n = " ".join(str(n).split())
        if not letters_of(n):
            continue
        n = "Hekaton" if _hekaton(letters_of(n)) else n
        if n.lower() not in (g.lower() for g in got):
            got.append(n)
    NAMES = got or list(DEFAULT_NAMES)
    OTHER = [letters_of(n) for n in NAMES if n != "Hekaton"]
    HINT, LOOK_HINT = hints(NAMES)
    return NAMES


def echoed(text):
    """True when a read under LOOK_HINT has the hint's own words in it: the reader copied the hint
    rather than heard it (1 hour each of TV and podcast sound: 7 false wakes, all with these words)."""
    return bool(ECHO.search(text))


def words(text):
    return re.sub(r"[^a-z' ]+", " ", text.lower().replace("’", "'")).split()


def once(text):
    """Given little sound, the reader sometimes says it over and over to its word limit ("Stop. Stop.
    Stop. Stop."): a sentence said again right after itself counts once."""
    out = []
    for part in re.findall(r"[^.!?]+[.!?]*\s*", text):
        if not out or words(part) != words(out[-1]):
            out.append(part)
    return "".join(out).strip()


def _hekaton(s):
    # "Acton" and "Akton" are names of their own: without the h, a vowel must follow the k sound
    return bool(NAME.fullmatch(s)) and (s[0] == "h" or bool(re.match(r"[aei]y?(?:ck|k|c|kk)[aeiou]", s)))


def _one_off(a, b):
    """One letter added, left out or changed."""
    if abs(len(a) - len(b)) > 1:
        return False
    i = 0
    while i < min(len(a), len(b)) and a[i] == b[i]:
        i += 1
    return a[i + 1:] == b[i + 1:] or a[i:] == b[i + 1:] or a[i + 1:] == b[i:]


def is_name(tokens):
    s = "".join(t.replace("'", "") for t in tokens)
    if not s:
        return False
    if "Hekaton" in NAMES and _hekaton(s):
        return True
    return any(s == o or (len(o) >= 6 and _one_off(s, o)) for o in OTHER)


def wake(text):
    """(woke, rest): whether `text` opens with a greeting and the name ("hey Hekaton, ..."), and
    what was said after the name, as said."""
    raw = text.split()
    low = [" ".join(words(t)) for t in raw]
    for start in range(min(4, len(raw))):
        before = [w for t in low[:start] for w in t.split()]
        if not all(w in GREETINGS or w in BEFORE for w in before) or not any(w in GREETINGS for w in before):
            continue
        for k in (1, 2, 3):
            got = [w for t in low[start:start + k] for w in t.split()]
            if got and start + k <= len(raw) and is_name(got):
                return True, " ".join(raw[start + k:]).lstrip(" ,.!?;:-")
    return False, ""


def find(text):
    """(woke, rest) like wake(), but "hey Hekaton" may come anywhere in `text`: for a few seconds
    cut out of the middle of longer sound, where other words come before it."""
    raw = text.split()
    low = [" ".join(words(t)) for t in raw]
    for i, t in enumerate(low):
        if t in GREETINGS:
            for k in (1, 2, 3):
                got = [w for t2 in low[i + 1:i + 1 + k] for w in t2.split()]
                if got and i + 1 + k <= len(raw) and is_name(got):
                    return True, " ".join(raw[i + 1 + k:]).lstrip(" ,.!?;:-")
    return False, ""


def alone(text):
    """True when all that was read is the name ("Hekaton."): a fast "hey" the reader dropped. In the
    bench 29 missed wakes read like this, 1 sound-alike and none of 7 hours of other sound."""
    w = [x for t in text.split() for x in words(t)]
    return 0 < len(w) <= 3 and is_name(w)


def after_name(text):
    """What was said after the first name-like word in `text`, or None when no word is the name."""
    raw = text.split()
    low = [" ".join(words(t)) for t in raw]
    for i in range(len(raw)):
        for k in (1, 2, 3):
            got = [w for t in low[i:i + k] for w in t.split()]
            if got and i + k <= len(raw) and is_name(got):
                return " ".join(raw[i + k:]).lstrip(" ,.!?;:-")
    return None


NAME_END = re.compile(r"t+h?[aeiou]+n+e?$")


def after_end(text, within):
    """What was said after the last of the first `within` words that ends like the name does ("Take
    your katon." for "hey Hekaton"); with no such word, after the first `within - 1` words."""
    raw = text.split()
    cut = within - 1
    for i, t in enumerate(raw[:within]):
        if NAME_END.search("".join(words(t))):
            cut = i + 1
    return " ".join(raw[cut:]).lstrip(" ,.!?;:-")


def leads(text):
    """What was said after the name when the name begins a sentence ("Hekaton, open mail." or "the
    news. Hekaton, open mail."), with only "so", "um" and the like before it; None when the name is
    not there or sits inside a sentence ("I paid for Hekaton.": said about it, not to it)."""
    parts = re.split(r"(?<=[.!?])\s+", text.strip())
    for n, part in enumerate(parts):
        raw = part.split()
        low = [" ".join(words(t)) for t in raw]
        i = 0
        while i < len(raw) and low[i] and all(w in BEFORE for w in low[i].split()):
            i += 1
        for k in (1, 2, 3):
            got = [w for t in low[i:i + k] for w in t.split()]
            if got and i + k <= len(raw) and is_name(got):
                return " ".join(raw[i + k:] + parts[n + 1:]).lstrip(" ,.!?;:-")
    return None


def rest(text):
    """`text` without "hey Hekaton" in front."""
    woke, after = wake(text)
    return after if woke else text


def dismissed(text):
    """True for "go away", "ignore me until I say hey Hekaton", "all right, go to sleep"... but not
    for a request that starts the same way ("go away from this page and open mail", "sleep timer
    for ten minutes"). A name the reader got wrong before a comma ("Hykaton, go away") is let go."""
    for _ in range(3):
        w = _after_filler(re.split(r"[.!?]", text)[0])  # its first sentence: a TV read on after it does not count
        for p in SLEEP_WORDS:
            if w[:len(p)] == p:
                tail = w[len(p):]
                if "until" in tail:  # "ignore me until I say hey Hekaton again"
                    tail = tail[:tail.index("until")]
                if all(t in TAIL or is_name([t]) for t in tail):
                    return True
        lead = LEAD.match(text)  # "Hykaton, go away": one or two words and a comma, then try again
        if not lead:
            return False
        text = lead.group(1)
    return False


def _after_filler(text):
    w = words(text)
    while w and (w[0] in FILLER or is_name(w[:1])):
        w = w[1:]
    return w


def may_dismiss(text):
    """While a sentence is still being said: could it become "go away" or "ignore me"? Its words
    so far are then held back, so they do not stop the work Hekaton is doing."""
    said = " ".join(_after_filler(text))
    if not said or said in STOP:  # "stop" must reach Hekaton at once
        return False
    return any(p.startswith(said) or said.startswith(p) for p in SLEEP_PHRASES)


def is_stop(text):
    w = [t for t in words(text) if not is_name([t]) and t not in GREETINGS]
    return " ".join(w) in STOP


class Spotter:
    """The sleeping ear: a tiny reader on two processor threads that only reads the first seconds
    of a sentence, to hear its name."""

    def __init__(self):
        from faster_whisper import WhisperModel
        self.model = WhisperModel("tiny", device="cpu", compute_type="int8", cpu_threads=2)

    def __call__(self, audio):
        parts, _info = self.model.transcribe(
            audio[:3 * 16000], language="en", beam_size=1, without_timestamps=True,
            condition_on_previous_text=False, vad_filter=False, initial_prompt=HINT,
            max_new_tokens=24)
        return " ".join(p.text.strip() for p in parts if p.no_speech_prob < 0.6).strip()


def trim():
    """Hands the sleeping ear's memory pages back to the system (they come back when it next reads). A Mac does that by itself."""
    try:
        import plat  # Talk's; the ear has its own trim
        plat.trim_memory()
    except Exception:
        pass

# The key that opens and hides Talk. Ctrl+Shift+Space is ChatGPT's own key on Windows, so Talk
# keeps off it. Saved as text in Talk's settings ("key"), read by Talk and the ear alike.
KEY = "ctrl+alt+space"
MODS = {"ctrl": 0x2, "control": 0x2, "alt": 0x1, "opt": 0x1, "option": 0x1, "shift": 0x4,
        "win": 0x8, "cmd": 0x8}
NAMED = {"space": 0x20, "enter": 0x0D, "tab": 0x09, "esc": 0x1B, "home": 0x24, "end": 0x23,
         "insert": 0x2D, "pause": 0x13, **{f"f{n}": 0x6F + n for n in range(1, 13)}}


def chord(text):
    """'ctrl+alt+space' as (modifier flags, key code, 'Ctrl+Alt+Space'), or None when it is not
    one key with at least one of Ctrl, Alt or Win (Shift alone would take a typed letter)."""
    parts = [p.strip().lower() for p in str(text or "").replace("-", "+").split("+") if p.strip()]
    if len(parts) < 2 or any(p not in MODS for p in parts[:-1]):
        return None
    last = parts[-1]
    key = NAMED.get(last) or (ord(last.upper()) if len(last) == 1 and last.isalnum() else None)
    mods = 0
    for p in parts[:-1]:
        mods |= MODS[p]
    if key is None or not mods & 0xB:
        return None
    name = "+".join(p.capitalize() if len(p) > 1 else p.upper() for p in parts)
    return mods, key, name


# How Talk, or the ear started a second time, reaches the ear that already runs: a port on this
# computer only, with a key, in ear.json in the ear's folder. "open" opens Talk as its key does,
# "stop" ends the ear (Stop listening in Talk's menu), "ping" only asks if one is there.
DOOR = "ear.json"


def knock(home, what="ping"):
    """True when an ear runs and did `what`."""
    try:
        d = json.loads((Path(home) / DOOR).read_text(encoding="utf-8"))
        with socket.create_connection(("127.0.0.1", int(d["port"])), timeout=1) as c:
            c.settimeout(3)
            c.sendall(json.dumps({"key": d["key"], what: True}).encode() + b"\n")
            return c.makefile("rb").readline().strip() == b"ok"
    except (OSError, ValueError, KeyError, TypeError):
        return False


use(DEFAULT_NAMES)
