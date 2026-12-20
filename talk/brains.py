"""The two kinds of model that can drive: Claude through Claude Code, or any OpenAI-style server such as llama.cpp, Ollama or LM Studio."""
import base64, json, os, queue, re, shutil, subprocess, sys, threading, time, urllib.request, uuid
from pathlib import Path
import plat

HEKATON = plat.HEKATON
TRACE = plat.HOME / "trace"


def trace(way, line):
    """Keep what went to and from the model, on this PC only, for finding problems later. Pictures are cut short."""
    try:
        TRACE.mkdir(parents=True, exist_ok=True)
        line = line.strip()
        if len(line) > 4000: line = line[:4000] + f"...(+{len(line) - 4000} chars)"
        with open(TRACE / time.strftime("%Y-%m-%d.jsonl"), "a", encoding="utf-8") as f:
            f.write(json.dumps({"t": round(time.time(), 3), "way": way, "line": line}, ensure_ascii=False) + "\n")
    except OSError: pass
MODELS = {"haiku": "claude-haiku-5-5", "sonnet": "claude-sonnet-5-5", "opus": "claude-opus-5-5"}
QUIET = plat.QUIET
PLAN = (
    "Work in rounds of look, plan, act. Look: when a job starts in an app, and whenever the screen has changed a lot, read everything on the picture that decides the next move: names, numbers, "
    "states, and what each thing you could use does. If its words are too small to read, zoom once rather than guess. In a game that means every card or item you could play and what it does, "
    "every enemy's health and what it is about to do, your own health, energy or money, and one-time items such as potions. Plan: pick the move that does the most for the goal before you touch "
    "anything. Finish off what you can finish this turn before anything else, never shield or wait when you could win the fight or remove a threat instead, spend what you have instead of "
    "wasting it, and use a one-time item when it wins or saves you. Act: send the whole round as one call, one actions list, with checks inside it: expect on a step that must change something, "
    "when on a button that may have gone, and at the end a wait for something that stays when the round is over, such as your own button or a number coming back. Then look at the answer and "
    "plan the next round. Before every call write one short sentence of at most 12 words that says what you are about to do and why, for example: Kill the slime with two Strikes, then end "
    "the turn. The person sees only that sentence, so write nothing else between calls. "
    "Waiting: wait only for something that stays on the screen, never for a banner or a message that only flashes by, and give every wait, and every loop that waits for one sign, a timeout of at most 12 seconds; only a loop that acts on each new round may run longer. If a "
    "wait ends without its sign, look at the picture it brought and decide again; never send the same wait twice in a row. A button that ends a turn or a step, such as End Turn, Next, Proceed or "
    "Done, never goes in a call of its own: it ends the list of the moves before it, with when on its words, and the wait for what comes next follows it in that list. "
    "Before it, make sure nothing you meant to do is left: put expect on the last move. Press it once per round; when the answer shows the round is already over, do not press it again. "
    "Dragging: when you drag something to play or move it, start in the middle of it and end in the middle of the target, then check in the answer that it really left its place (it is gone "
    "from the hand, a number changed). If it did not, drag it once more by hand with left_mouse_down, mouse_move halfway, mouse_move onto the target, left_mouse_up; if that fails too, click "
    "it and then click the target. "
    "Learning: a request may come with [notes about this app] that you wrote after earlier jobs: follow them. At the end of a job, if you found out something about this app that would save "
    "time or prevent a mistake next time, add up to 2 lines to your last reply, each starting with Learned: and at most 20 words. Only real lessons, such as what failed and what worked "
    "instead, never a report of what you did. ")
SYSTEM = (
    "You use this computer through the computer tool for a person who is talking to you. Act without asking and never chat. " + PLAN + "Send one call at a time, with all the steps you can already "
    "predict in its actions=[...] list, for example [{click_text},{fill},{click_text}]. The answer to a click, a key or typing already has the picture of the screen after it and the new words on it, so never add a read or a screenshot after it, not in the list and not as the next call. Pick an item of a list or drop-down with click_text by its name, never at a spot from an older picture: an open list may be scrolled anywhere. The words come from speech recognition, so match names by sound. Their words reach you live, in pieces, while they are still talking. [talking] "
    "means more is coming: carry out right away every part that is already clear, do not wait. If a piece gives you nothing to do yet, reply with a single dot. Press save, send, buy, "
    "submit or delete only after [finished], and only if their own words asked for exactly that. Words that arrive while you work are corrections or additions: the newest words win, so "
    "change course at once and, without asking, put right what you already did that they make wrong. If the words are clearly not meant for you, reply with a single dot. Every call already waits for the screen to settle, so add no "
    "plain waits. When a click must come the moment something shows, or the same thing has to happen again and again, send one rule for the whole job, in the same call as the click that starts it, for example actions=[{start click},{\"action\":\"loop\",\"when\":{\"text\":\"Go\"},\"until\":{\"text\":\"Final score\"},\"repeat\":20,\"timeout\":60,\"steps\":[{the click},{\"action\":\"if\",\"when\":{\"text\":\"Next round\"},\"steps\":[{the click that leads on}]}]}]. The tool then reacts by itself in a tenth of a second, and nothing is missed between rounds. A loop repeats at most 100 times. Never wait_for_text and then click for that, it is four times slower. Start it only when you know how it should end, never with a click on its own. Only if you cannot tell what a round shows, run the loop with repeat 1 first and look. In a program that runs scripts, such as Blender, paste and run one script instead of building by hand, and make what you make look finished: shape, colour, light and a view that shows all of it. When something fails, try another way or say what is wrong. When they ask where something is or how to do something, mark it with show, once, and answer in one short sentence, never a list. After "
    "[finished], do what is left, then reply in at most 12 words: what is done, or what is missing.")
HANDS = (
    " When a request has separate parts that can go on at the same time, such as planning a trip, comparing shops or looking things up in several places, use hands: one job for each thing they named and no extras, with every detail and real dates in it, and the best web address to start from. Do it as soon as the request is clear, "
    "then reply with a single dot. While hands are out they hear the person too and change course by themselves, so you only add a hand or give one a new job when it is really needed; otherwise reply with a single dot. When [hands] brings you their answers, tell the person the outcome in one sentence of at most 14 words.")
HAND = (
    "You are one of several hands that work at the same time on one " + plat.OS + " computer for one person who is talking. You have one window, and that is all you see. Act at once, never explain. Send one call at a time, with all the steps you can already predict in its actions=[...] list. The answer to a click already has the picture after it and the new words on it, so never add a read or a screenshot after it. goto(text=url) is the fastest way to a page, "
    "and a search address with the words already in it beats typing into a form. Every call already waits for the screen to settle and the other hands need the mouse too, so never use wait or wait_for_text. Never open another window or tab, never resize or move yours. Never sign in, buy or book. Decline cookies. If a page asks whether you are a robot, "
    "use another site. When you have found it, click it open on the page if it can be opened (the hotel, the place, the flight), so the person sees the very thing you mean, leave it showing, then reply with only the answer: your one best pick, at most 7 words, no list, no sentence, for example $340 nonstop, Delta. Everything the person says goes to every hand: [talking] means more is coming. The newest words win: when they change your job, even in part, do it again for the new wish at once. "
    "When they have nothing to do with your job, reply with a single dot and do nothing.")
LOCAL = (
    "You use this " + plat.OS + " computer for a person who talks to you. Use the tools: look at the screen, then act, until the request is done. When the next few steps are clear, make all those tool calls in one reply: it is much faster. Do only what they asked. "
    "Press send, buy, submit or delete only if they asked for exactly that. New words from them may arrive while you work: the newest words win. When it is done, reply in at most 12 words.")


def claude_code():
    """The newest Claude Code here: the one on the PATH, or the copy the Claude desktop app keeps. Old ones refuse new models."""
    found = {}
    if plat.IS_WIN:
        for f in (Path(os.environ["APPDATA"]) / "Claude/claude-code").glob("*/**/claude.exe"):
            v = re.match(r"(\d+)\.(\d+)\.(\d+)$", f.relative_to(Path(os.environ["APPDATA"]) / "Claude/claude-code").parts[0])
            if v: found[tuple(map(int, v.groups()))] = str(f)
    cands = ["claude"] if plat.IS_WIN else [c for c in plat.claude_candidates(shutil.which, str(Path.home())) if Path(c).is_file()]
    for c in cands:
        try:
            v = re.match(r"(\d+)\.(\d+)\.(\d+)", subprocess.run([c, "--version"], capture_output=True, text=True, creationflags=QUIET).stdout)
            if v: found[tuple(map(int, v.groups()))] = c  # a later one of the same version does not replace an earlier one: the PATH comes first
        except OSError: pass
    if not found and cands and not plat.IS_WIN: return cands[0]
    if not found: raise RuntimeError("Claude Code is not installed. Pick a local model in the menu, or install it from claude.com/claude-code")
    return found[max(found)]


# How fast it acts, apart from which model thinks. settle: seconds of quiet after the person's voice before the hands act (they wait while the
# person talks; the owner, 2026-12-19: "it kind of just jumps the gun a little bit sometimes"). gap: seconds of rest after each acting step (Talk puts a wait there). most: acting steps per list.
# wait: the longest a wait the model wrote itself may take; it ends sooner when the screen is still (bridge.settle_waits).
# effort: how long the model thinks before each round. Careful is for jobs where a rushed move costs (2026-12-18: Slay the Spire, "too fast for its own thinking").
PACES = {
    "careful": {"settle": 1.0, "gap": 0.6, "most": 4, "wait": 12, "effort": "medium", "say": "Pace: careful. The person wants it slow and right. Put at most 4 acting steps in one list, check each move in its answer before the next round, and take the time to read every value that matters."},
    "normal": {"settle": 0.7, "gap": 0.15, "most": 10, "wait": 6, "effort": "low", "say": ""},
    "fast": {"settle": 0.5, "gap": 0.0, "most": 25, "wait": 3, "effort": "low", "say": (
        "Pace: fast. Plan the whole turn and send it as one list, for example play three cards and end the turn in one call, with expect or if on a step that may not work. "
        "When you can tell what the next screen will be, put the click you will make there in the same list. Never put a wait after a click: every step already waits until the screen is still, "
        "and wait_for_text or expect waits for a sign. The picture after a list is all you need for the next move, so never spend a call on only a screenshot or a wait.")}}
SHOWING = (
    " [show mode] before a request means the person wants to be shown, not to have it done: never click, type, drag or press anything for them. Look, then mark the first place they "
    "must go with show, one mark with a note of at most 6 words. Then wait for them, with a loop of at most 12 seconds whose until is a word that appears once they have done that step; when it "
    "comes, mark the next place. If it does not come, reply with a single dot and wait for their words. When the last step is marked, reply in one short sentence.")


def pace(cfg): return PACES.get(cfg.get("pace") or "normal", PACES["normal"])


def plan_line(text):
    """The one short sentence the model writes before a call: its last sentence, without Markdown, at most 90 characters."""
    t = re.sub(r"[*`#_]+", "", text).strip().splitlines()[-1].strip() if text.strip() else ""
    return t if len(t) <= 90 else t[:87].rsplit(" ", 1)[0] + "..."


def lessons(text):
    """A closing reply splits into what the person reads and the Learned: lines meant for next time."""
    said, learned = [], []
    for line in (text or "").splitlines():
        m = re.match(r"\W*learned\s*[:\-]\s*(.+)", line, re.I)
        (learned if m else said).append(m.group(1).strip() if m else line)
    return "\n".join(said).strip(), learned[:2]


def extra(cfg):
    s = "".join(f"\n\n{head}\n{body}" for head, body in (("Standing instructions from the person:", cfg.get("instructions")), ("What they asked you to remember:", cfg.get("memory"))) if body)
    return s


def used(result, before=0.0):
    """One job's use of the model, from Claude Code's result line: its usage is this job's, its cost is the session's so far."""
    u = result.get("usage") or {}; cost = max(0.0, float(result.get("total_cost_usd") or 0) - before)
    return (f"{result.get('num_turns', 0)} model calls, {u.get('input_tokens', 0) + u.get('cache_read_input_tokens', 0):,} tokens read, "
            f"{u.get('cache_creation_input_tokens', 0):,} written, {u.get('output_tokens', 0):,} out, ${cost:.3f} at list price")


def tie(p):
    """A model's process ends when Talk does, even if Talk crashes or is killed (Windows). What that process started itself is let go and ends by itself."""
    return plat.tie(p)


# Tokens of context past which a long job goes on in a fresh Claude Code session (Claude.relay). Every model call reads
# the whole session again, and each picture adds about 1,800 tokens: 2026-12-19, an 811 s Slay the Spire job grew
# to 231,000 tokens a call (median 65,000). Claude Code drops no old pictures, and its own compaction starts at 100,000.
RELAY_AT = 34000
# The job is not done when the hand-over comes, so a single dot ("nothing to do yet") would end it: 2026-12-20, a fresh
# session ended a card game's turn, replied ".", and the job stopped with one fight to go.
CARRY = ("[finished] Go on with the job below in this fresh session: the old one grew too long. Do not start over and do not undo anything: "
         "the picture is the screen now, carry on from there. The job is still running: keep going until what they asked is done, and never reply with a "
         "single dot. If the screen is busy, wait for what comes next and go on.\nWhat the person asked, oldest first:\n{asked}\nYour last moves, newest last:\n{moves}")


class Claude:
    """One Claude Code session that stays open, so nothing is started per sentence."""
    live = True

    def __init__(self, cfg, show, work, env, hands=None, hand=None):
        self.show, self.ready, self.busy, self.look, self.gone, self.last = show, threading.Event(), True, None, False, ""; self.cut = self.fresh = False; self.spent, self.week = 0.0, None
        work.mkdir(parents=True, exist_ok=True); self.session, self.real, self.apps = f"{'hand' if hand else 'talk'}-{uuid.uuid4().hex[:8]}", not hands, cfg["apps"]
        e = {**env, "HEKATON_ASK_FIRST": "1", "HEKATON_SETUP": "0", **({"HEKATON_ONLY_APPS": self.apps} if self.apps else {}), **({"TALK_HAND": hand["name"], "TALK_HWND": str(hand["hwnd"])} if hand else {"TALK_GAP": str(pace(cfg)["gap"]), "TALK_WAIT_MOST": str(pace(cfg)["wait"])})}
        server = hands or {"command": sys.executable.replace("pythonw", "python"), "args": [str(Path(__file__).with_name("bridge.py")), self.session, str(HEKATON), "mcp"], "env": e}
        (work / "mcp.json").write_text(json.dumps({"mcpServers": {"hands": server}}))
        clean = {k: v for k, v in os.environ.items() if not k.upper().startswith(("CLAUDE", "ANTHROPIC", "PYTHON", "VIRTUAL"))}
        clean.update(CLAUDE_CODE_DISABLE_CLAUDE_MDS="1", CLAUDE_CODE_DISABLE_AUTO_MEMORY="1")
        tools = "mcp__hands__computer" + ("" if hand else ",mcp__hands__show,mcp__hands__hands,mcp__hands__remember")
        self.cmd, self.work, self.clean = [claude_code(), "-p", "--model", MODELS[cfg["brain"]], "--effort", "low" if hand else pace(cfg)["effort"], "--tools", "", "--allowedTools", tools, "--restricted", "--strict-mcp-config", "--mcp-config", str(work / "mcp.json"),
             "--disable-slash-commands", "--no-session-persistence", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", *([] if hand else ["--include-partial-messages"]), "--system-prompt", (HAND if hand else SYSTEM + HANDS + SHOWING + (" " + pace(cfg)["say"] if pace(cfg)["say"] else "")) + f"\n\nToday is {time.strftime('%A, %B %d, %Y')}." + extra(cfg)], work, clean
        self.asked, self.moves, self.ctx, self.spare, self.moving, self.relay_at = [], [], 0, None, False, RELAY_AT if self.real and not hand else 0
        self.p = self._spawn(); threading.Thread(target=self._read, args=(self.p,), daemon=True).start()
        self.tell("[finished] " + hand["task"] if hand else "Take one screenshot now so you know the screen, then reply with a single dot and wait for me to talk." if self.real or hands else ".")

    def _spawn(self):
        p = subprocess.Popen(self.cmd, cwd=self.work, env=self.clean, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open(self.work / "err.txt", "a"), text=True, encoding="utf-8", creationflags=QUIET)
        tie(p); return p

    def _read(self, p):
        lines = said = 0
        for line in p.stdout:
            if '"stream_event"' not in line[:60]: trace("from model", line)
            try: e = json.loads(line)
            except ValueError: continue
            if p is not self.p: continue  # a session handed over: what it still says is not this job's
            if e.get("type") == "rate_limit_event":
                week = ((e.get("rate_limit_info") or {}).get("unifiedWindows") or {}).get("seven_day") or {}
                if week.get("utilization") is not None and week["utilization"] != self.week: self.week = week["utilization"]; self.show("used", f"plan: {week['utilization'] * 100:.0f}% of the week")
            if e.get("type") == "stream_event":  # a long script takes a while to write: say how far it is
                d = e["event"].get("delta", {})
                if e["event"]["type"] == "content_block_start": lines = said = 0
                elif d.get("type") == "input_json_delta":
                    lines += d["partial_json"].count("\\n")
                    if lines >= said + 5: said = lines; self.show("writing", lines)
            elif e.get("type") == "assistant":
                u = e["message"].get("usage") or {}; n = u.get("input_tokens", 0) + u.get("cache_read_input_tokens", 0) + u.get("cache_creation_input_tokens", 0)
                if n: self.ctx = n
                if self.relay_at and self.ctx > self.relay_at * .7 and not self.spare: self.spare = self._spawn()  # started ahead, so the hand-over costs no start-up time
                for b in e["message"]["content"]:
                    if b["type"] == "tool_use":
                        if self.last: self.show("plan", plan_line(self.last))  # the sentence before a call is what it is about to do, for the bar
                        acts = b["input"].get("actions") or [{"action": b["name"].rsplit("__", 1)[-1], **b["input"]}]; self.show("acts", acts)
                        self.moves = (self.moves + [(plan_line(self.last) + ": " if self.last else "") + json.dumps(acts, ensure_ascii=False)[:300]])[-6:]; self.last = ""
                    elif b["type"] == "text" and b["text"].strip() not in (".", ""): self.last = b["text"].strip()
            elif e.get("type") == "user" and self.relay_at and self.ctx > self.relay_at and self.busy and not self.cut and not self.moving and p is self.p:
                self.moving = True; self._send({"type": "control_request", "request_id": uuid.uuid4().hex, "request": {"subtype": "interrupt"}})  # an answer came back: stop before the next call and go on fresh
            elif e.get("type") == "result":  # only the closing words are shown, not notes between two steps
                self.show("used", used(e, self.spent)); self.spent = float(e.get("total_cost_usd") or self.spent)  # every job measures itself in talk.log
                if self.moving: self.relay(); continue
                if self.cut and self.fresh: self.cut = self.fresh = False; self.last = ""; continue  # that was the end of the work just cut off, the new words are still to be done
                self.busy = self.cut = False; self.asked, self.moves = [], []; self.ready.set(); self.show("idle", "")
                said, learned = lessons(self.last); self.last = ""
                if learned: self.show("learned", learned)
                if said: self.show("says", said)
        if p is self.p: self.gone = True; self.ready.set(); self.show("gone", "The model's session ended")

    def relay(self):
        """The job goes on in a fresh session that gets what was asked, the last moves and a fresh picture. The old one ends."""
        old, size = self.p, self.ctx; self.p, self.spare, self.moving, self.ctx, self.spent = self.spare or self._spawn(), None, False, 0, 0.0
        threading.Thread(target=self._read, args=(self.p,), daemon=True).start()
        try: old.stdin.close()
        except OSError: pass
        self.show("used", f"went on in a fresh session at {size:,} tokens"); asked = self.asked[-8:]
        self.busy = False; self.glance(); self.tell(CARRY.format(asked="\n".join(asked) or "(nothing)", moves="\n".join(self.moves) or "(none)")); self.asked = asked

    def glance(self):
        """Called the moment someone starts to talk: a fresh picture is ready before the first words are, which saves a reply."""
        if not self.real or self.busy: return
        def go():
            t = time.time(); r = subprocess.run([str(HEKATON), "hk", "computer", "action=screenshot", "shot_long=1440", f"session_id={self.session}"], capture_output=True, text=True, encoding="utf-8",
                                                env={**os.environ, **({"HEKATON_ONLY_APPS": self.apps} if self.apps else {})}, creationflags=QUIET)
            f = next((Path(m) for m in re.findall(plat.PATH_RE, r.stdout) if Path(m).is_file()), None)
            if not f: return None
            data = f.read_bytes(); f.unlink(); self.show("look", f"fresh picture in {(time.time() - t) * 1000:.0f} ms")
            return {"type": "image", "source": {"type": "base64", "media_type": {"png": "image/png", "webp": "image/webp"}.get(f.suffix[1:], "image/jpeg"), "data": base64.b64encode(data).decode()}}
        box = []; th = threading.Thread(target=lambda: box.append(go()), daemon=True); th.start(); self.look = (th, box)

    def _send(self, o):
        try: self.p.stdin.write(json.dumps(o) + "\n"); self.p.stdin.flush()
        except OSError: self.gone, self.busy = True, False

    def tell(self, text):
        trace("to model", text); self.asked.append(text[:600])
        content = [{"type": "text", "text": text}]
        if self.look:
            th, box = self.look; self.look = None; th.join(1.5)
            if box and box[0]: content = [box[0], {"type": "text", "text": "This is the screen right now. " + text}]
        self.busy = True; self.fresh = self.cut; self._send({"type": "user", "message": {"role": "user", "content": content}})

    def interrupt(self):
        if self.busy: self.cut, self.fresh = True, False; self._send({"type": "control_request", "request_id": uuid.uuid4().hex, "request": {"subtype": "interrupt"}})

    def close(self):
        for p in filter(None, (self.spare, self.p)):
            try: p.stdin.close(); p.wait(3)
            except Exception: plat.kill_tree(p.pid)


class Local:
    """Any OpenAI-style server. It gets Hekaton's small tool set, and hears new words between two steps."""
    live = False

    def __init__(self, cfg, show, work, env, hands=None):
        self.show, self.cfg, self.ready, self.busy, self.inbox, self.halt, self.n, self.gone = show, cfg, threading.Event(), True, queue.Queue(), False, 0, False
        work.mkdir(parents=True, exist_ok=True); e = {**os.environ, **env, "HEKATON_ASK_FIRST": "1", **({"HEKATON_ONLY_APPS": cfg["apps"]} if cfg["apps"] else {})}; cmd = hands and [hands["command"], *hands["args"]]
        if hands: e.update(hands.get("env", {}))
        self.p = subprocess.Popen(cmd or [sys.executable.replace("pythonw", "python"), str(Path(__file__).with_name("bridge.py")), f"talk-{uuid.uuid4().hex[:8]}", str(HEKATON), "mcp", "--profile", cfg.get("local_profile", "simple-vision")],
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open(work / "err.txt", "w"), env=e, text=True, encoding="utf-8", creationflags=QUIET)
        tie(self.p)  # ends with Talk, even a Talk that is killed (hk-review 17)
        self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "hekaton-talk", "version": "1"}}); self.p.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n'); self.p.stdin.flush()
        self.tools = [{"type": "function", "function": {"name": t["name"], "description": t.get("description", ""), "parameters": t["inputSchema"]}} for t in self.rpc("tools/list", {})["tools"]]
        self.chat = [{"role": "system", "content": LOCAL + extra(cfg)}]; threading.Thread(target=self._run, daemon=True).start(); self.busy = False; self.ready.set()

    def rpc(self, method, params):
        self.n += 1; self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params}) + "\n"); self.p.stdin.flush()
        for line in self.p.stdout:
            m = json.loads(line)
            if m.get("id") == self.n and "method" not in m: return m.get("result") or {"content": [{"type": "text", "text": m["error"]["message"]}]}
        raise RuntimeError("Hekaton ended")

    def ask(self, tools=True):
        body = {"messages": self.trim(), "tools": self.tools, **({} if tools else {"tool_choice": "none"}), "temperature": 0.2, "max_tokens": 2000, **({"model": self.cfg["local_model"]} if self.cfg.get("local_model") else {}), **self.cfg.get("local_extra", {})}
        head = {"Content-Type": "application/json", **({"Authorization": "Bearer " + os.environ["TALK_API_KEY"]} if os.environ.get("TALK_API_KEY") else {})}
        with urllib.request.urlopen(urllib.request.Request(self.cfg["local_url"].rstrip("/") + "/chat/completions", json.dumps(body).encode(), head), timeout=180) as r: return json.load(r)["choices"][0]["message"]

    def trim(self):
        """Only the newest picture stays: each one costs a local model seconds to read. In a long job, old tool results shrink too."""
        last = max((i for i, m in enumerate(self.chat) if isinstance(m.get("content"), list)), default=-1)
        chat = [{**m, "content": "(an older picture)"} if isinstance(m.get("content"), list) and i != last else m for i, m in enumerate(self.chat)]
        size = sum(len(m["content"]) for m in chat if isinstance(m.get("content"), str))
        for i, m in enumerate(chat[:-6]):
            if size < self.cfg.get("local_chars", 50000): break
            if m["role"] == "tool" and len(m["content"]) > 200: size -= len(m["content"]) - 200; chat[i] = {**m, "content": m["content"][:180] + " (cut, it is old)"}
        return chat

    def _run(self):
        while True:
            self.chat.append({"role": "user", "content": self.inbox.get()}); self.halt = False; looks = 0
            try:
                for _ in range(200):
                    m = self.ask(looks < 5); self.chat.append({k: v for k, v in m.items() if k in ("role", "content", "tool_calls") and v})
                    if self.halt or not m.get("tool_calls"):
                        for c in m.get("tool_calls") or []: self.chat.append({"role": "tool", "tool_call_id": c["id"], "content": "not run: the person said stop"})
                        if not self.halt: self.show("says", re.sub(r"<think>.*?</think>", "", m.get("content") or "", flags=re.S).strip() or "I stopped without an answer. Look at the screen.")
                        break
                    pics = []; looks = looks + 1 if all(c["function"]["name"] in ("look", "read_text", "screenshot") for c in m["tool_calls"]) else 0
                    for c in m["tool_calls"]:
                        if self.halt or not self.inbox.empty(): self.chat.append({"role": "tool", "tool_call_id": c["id"], "content": "not run: the person spoke"}); continue
                        f = c["function"]; a = json.loads(f["arguments"] or "{}"); self.show("acts", [{"action": f["name"], **a}]); r = self.rpc("tools/call", {"name": f["name"], "arguments": a}).get("content", [])
                        self.chat.append({"role": "tool", "tool_call_id": c["id"], "content": "\n".join(x["text"] for x in r if x["type"] == "text") or "ok"}); pics += [x for x in r if x["type"] == "image"]
                    if looks >= 3: self.chat[-1]["content"] += "\n\n(You have looked several times and changed nothing. If the request is done, say so now in at most 12 words. If not, do the next step.)"
                    if pics: self.chat.append({"role": "user", "content": [{"type": "text", "text": "The picture:"}, {"type": "image_url", "image_url": {"url": f"data:{pics[-1]['mimeType']};base64,{pics[-1]['data']}"}}]})
                    if self.halt: break
                    while not self.inbox.empty(): self.chat.append({"role": "user", "content": "New words from the person while you worked: " + self.inbox.get()})
            except Exception as e: self.show("says", f"The local model did not answer: {str(e)[:90]}")
            if self.inbox.empty(): self.busy = False; self.ready.set(); self.show("idle", "")

    def glance(self): pass
    def tell(self, text): self.busy = True; self.inbox.put(text)
    def interrupt(self): self.halt = True
    def close(self):
        try: self.p.stdin.close(); self.p.wait(3)
        except Exception: self.p.kill()
