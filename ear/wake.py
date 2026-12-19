"""The wake word: "hey Hekaton" wakes the ear, "go away" or "ignore me" puts it back to sleep.

While asleep the ear only looks for its name: a small speech reader on the processor reads a few
seconds at a time and keeps nothing. What is said while it sleeps is never sent
anywhere, except a lone "stop", which always pauses Hekaton.
"""
import re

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
HINT = "Names: Hekaton, Hekaton Talk."  # leads the reader to write the name one way; "Hey Hekaton." made it skip the name when said
# The sleeping ear's looks: with these words before it, the small reader wrote "hey Hekaton" whole for
# 216 of 240 test wakes over noise, music and talk, against 157 with HINT. It also writes it into a game
# shout or a talk now and then (5 of 360 windows), so a second read with HINT must hear the name too.
LOOK_HINT = "Hekaton is an app. Hey Hekaton, open it."
ECHO = re.compile(r"\bopen it\b|\bis an app\b", re.I)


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


def is_name(tokens):
    s = "".join(t.replace("'", "") for t in tokens)
    # "Acton" and "Akton" are names of their own: without the h, a vowel must follow the k sound
    return bool(NAME.fullmatch(s)) and (s[0] == "h" or bool(re.match(r"[aei]y?(?:ck|k|c|kk)[aeiou]", s)))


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
    """Hands the sleeping ear's memory pages back to Windows (they come back when it next reads)."""
    try:
        import ctypes
        k32, psapi = ctypes.windll.kernel32, ctypes.windll.psapi
        k32.GetCurrentProcess.restype = ctypes.c_void_p
        psapi.EmptyWorkingSet.argtypes = [ctypes.c_void_p]
        psapi.EmptyWorkingSet(k32.GetCurrentProcess())
    except Exception:
        pass
