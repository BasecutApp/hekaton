"""The wake word: "hey Hekaton" wakes the ear, "go away" or "ignore me" puts it back to sleep.

While asleep the ear only looks for its name: a tiny speech reader on the processor reads the
first seconds of each sentence and keeps nothing. What is said while it sleeps is never sent
anywhere, except a lone "stop", which always pauses Hekaton.
"""
import re

# Said as "Hekaton", "Hackathon", "heck a ton"; read back as "Hikitan", "Heckoton", "Hikatan"...
NAME = re.compile(r"h?[aei](?:ck|k|c|kk)[aeiou]?r?t+h?[aeiou]+n+e?")
GREETINGS = {"hey", "hay", "hei", "hi", "high", "eh", "ey", "ay", "okay", "ok", "oh", "yo",
             "hello", "hallo", "hiya"}
FILLER = {"all", "right", "alright", "okay", "ok", "thanks", "thank", "you", "so", "now", "please",
          "just", "and", "hey", "hekaton"}
SLEEP_PHRASES = ["go away", "ignore me", "ignor me", "stop listening", "go to sleep", "go back to sleep",
                 "leave me alone", "thats all", "that's all", "that is all", "you can go", "dismissed", "sleep"]
SLEEP = re.compile(r"^(?:" + "|".join(re.escape(p) for p in SLEEP_PHRASES) + r")\b")
STOP = {"stop", "stop stop", "stop now", "stop it", "stop that", "pause"}
HINT = "Names: Hekaton, Hekaton Talk."  # leads the reader to write the name one way; "Hey Hekaton." made it skip the name when said


def words(text):
    return re.sub(r"[^a-z' ]+", " ", text.lower().replace("’", "'")).split()


def is_name(tokens):
    return bool(NAME.fullmatch("".join(t.replace("'", "") for t in tokens)))


def wake(text):
    """(woke, rest): whether `text` opens with a greeting and the name ("hey Hekaton, ..."), and
    what was said after the name, as said."""
    raw = text.split()
    low = [" ".join(words(t)) for t in raw]
    for start in range(min(3, len(raw))):
        if not all(t in GREETINGS for t in low[:start] if t) or not any(t in GREETINGS for t in low[:start] if t):
            continue
        for k in (1, 2, 3):
            got = [w for t in low[start:start + k] for w in t.split()]
            if got and start + k <= len(raw) and is_name(got):
                return True, " ".join(raw[start + k:]).lstrip(" ,.!?;:-")
    return False, ""


def rest(text):
    """`text` without "hey Hekaton" in front."""
    woke, after = wake(text)
    return after if woke else text


def dismissed(text):
    """True for "go away", "ignore me until I say hey Hekaton", "all right, go to sleep"..."""
    w = _after_filler(text)
    return len(w) <= 12 and bool(SLEEP.match(" ".join(w)))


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
