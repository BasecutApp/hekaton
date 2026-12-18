"""The two kinds of model that can drive: Claude through Claude Code, or any OpenAI-style server such as llama.cpp, Ollama or LM Studio."""
import base64, json, os, queue, re, subprocess, sys, threading, time, urllib.request, uuid
from pathlib import Path

HEKATON = Path(os.environ["LOCALAPPDATA"]) / "Programs/Hekaton/hekaton.exe"
TRACE = Path(os.environ["LOCALAPPDATA"]) / "hekaton-talk" / "trace"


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
QUIET = 0x08000000
SYSTEM = (
    "You use this computer through the computer tool for a person who is talking to you. Act at once, never explain, never narrate. Send one call at a time, with all the steps you can already "
    "predict in its actions=[...] list, for example [{click_text},{fill},{click_text}]. The answer to a click, a key or typing already has the picture of the screen after it and the new words on it, so never add a read or a screenshot after it, not in the list and not as the next call. The words come from speech recognition, so match names by sound. Their words reach you live, in pieces, while they are still talking. [talking] "
    "means more is coming: carry out right away every part that is already clear, do not wait. If a piece gives you nothing to do yet, reply with a single dot. Press save, send, buy, "
    "submit or delete only after [finished], and only if their own words asked for exactly that. Words that arrive while you work are corrections or additions: the newest words win, so "
    "change course at once and, without asking, put right what you already did that they make wrong. If the words are clearly not meant for you, reply with a single dot. Every call already waits for the screen to settle, so add no "
    "waits. When a click must come the moment something shows, or the same thing has to happen again and again, send one rule for the whole job, in the same call as the click that starts it, for example actions=[{start click},{\"action\":\"loop\",\"when\":{\"text\":\"Go\"},\"until\":{\"text\":\"Final score\"},\"repeat\":20,\"timeout\":60,\"steps\":[{the click},{\"action\":\"if\",\"when\":{\"text\":\"Next round\"},\"steps\":[{the click that leads on}]}]}]. The tool then reacts by itself in a tenth of a second, and nothing is missed between rounds. A loop repeats at most 100 times. Never wait_for_text and then click for that, it is four times slower. Start it only when you know how it should end, never with a click on its own. Only if you cannot tell what a round shows, run the loop with repeat 1 first and look. In a program that runs scripts, such as Blender, paste and run one script instead of building by hand, and make what you make look finished: shape, colour, light and a view that shows all of it. When something fails, try another way or say what is wrong. When they ask where something is or how to do something, mark it with show, once, and answer in one short sentence, never a list. After "
    "[finished], do what is left, then reply in at most 12 words: what is done, or what is missing.")
HANDS = (
    " When a request has separate parts that can go on at the same time, such as planning a trip, comparing shops or looking things up in several places, use hands: one job for each thing they named and no extras, with every detail and real dates in it, and the best web address to start from. Do it as soon as the request is clear, "
    "then reply with a single dot. While hands are out they hear the person too and change course by themselves, so you only add a hand or give one a new job when it is really needed; otherwise reply with a single dot. When [hands] brings you their answers, tell the person the outcome in one sentence of at most 14 words.")
HAND = (
    "You are one of several hands that work at the same time on one Windows computer for one person who is talking. You have one window, and that is all you see. Act at once, never explain. Send one call at a time, with all the steps you can already predict in its actions=[...] list. The answer to a click already has the picture after it and the new words on it, so never add a read or a screenshot after it. goto(text=url) is the fastest way to a page, "
    "and a search address with the words already in it beats typing into a form. Every call already waits for the screen to settle and the other hands need the mouse too, so never use wait or wait_for_text. Never open another window or tab, never resize or move yours. Never sign in, buy or book. Decline cookies. If a page asks whether you are a robot, "
    "use another site. When you have found it, click it open on the page if it can be opened (the hotel, the place, the flight), so the person sees the very thing you mean, leave it showing, then reply with only the answer: your one best pick, at most 7 words, no list, no sentence, for example $340 nonstop, Delta. Everything the person says goes to every hand: [talking] means more is coming. The newest words win: when they change your job, even in part, do it again for the new wish at once. "
    "When they have nothing to do with your job, reply with a single dot and do nothing.")
LOCAL = (
    "You use this Windows computer for a person who talks to you. Use the tools: look at the screen, then act, until the request is done. When the next few steps are clear, make all those tool calls in one reply: it is much faster. Do only what they asked. "
    "Press send, buy, submit or delete only if they asked for exactly that. New words from them may arrive while you work: the newest words win. When it is done, reply in at most 12 words.")


def claude_code():
    """The newest Claude Code here: the one on the PATH, or the copy the Claude desktop app keeps. Old ones refuse new models."""
    found = {}
    for f in (Path(os.environ["APPDATA"]) / "Claude/claude-code").glob("*/**/claude.exe"):
        v = re.match(r"(\d+)\.(\d+)\.(\d+)$", f.relative_to(Path(os.environ["APPDATA"]) / "Claude/claude-code").parts[0])
        if v: found[tuple(map(int, v.groups()))] = str(f)
    try:
        v = re.match(r"(\d+)\.(\d+)\.(\d+)", subprocess.run(["claude", "--version"], capture_output=True, text=True, creationflags=QUIET).stdout)
        if v: found[tuple(map(int, v.groups()))] = "claude"
    except OSError: pass
    if not found: raise RuntimeError("Claude Code is not installed. Pick a local model in the menu, or install it from claude.com/claude-code")
    return found[max(found)]


def extra(cfg):
    s = "".join(f"\n\n{head}\n{body}" for head, body in (("Standing instructions from the person:", cfg.get("instructions")), ("What they asked you to remember:", cfg.get("memory"))) if body)
    return s


def tie(p, made=[]):
    """A model's process ends when Talk does, even if Talk crashes or is killed. What that process started itself is let go and ends by itself."""
    import ctypes; K = ctypes.windll.kernel32; K.CreateJobObjectW.restype = ctypes.c_void_p
    if not made: made.append(K.CreateJobObjectW(None, None)); info = (ctypes.c_uint32 * 36)(); info[4] = 0x2000 | 0x1000; K.SetInformationJobObject(ctypes.c_void_p(made[0]), 9, info, 144)  # kill when closed, children break away
    return bool(K.AssignProcessToJobObject(ctypes.c_void_p(made[0]), ctypes.c_void_p(int(p._handle))))


class Claude:
    """One Claude Code session that stays open, so nothing is started per sentence."""
    live = True

    def __init__(self, cfg, show, work, env, hands=None, hand=None):
        self.show, self.ready, self.busy, self.look, self.gone, self.last = show, threading.Event(), True, None, False, ""; self.cut = self.fresh = False
        work.mkdir(parents=True, exist_ok=True); self.session, self.real, self.apps = f"{'hand' if hand else 'talk'}-{uuid.uuid4().hex[:8]}", not hands, cfg["apps"]
        e = {**env, "HEKATON_ASK_FIRST": "1", **({"HEKATON_ONLY_APPS": self.apps} if self.apps else {}), **({"TALK_HAND": hand["name"], "TALK_HWND": str(hand["hwnd"])} if hand else {})}
        server = hands or {"command": sys.executable.replace("pythonw", "python"), "args": [str(Path(__file__).with_name("bridge.py")), self.session, str(HEKATON), "mcp"], "env": e}
        (work / "mcp.json").write_text(json.dumps({"mcpServers": {"hands": server}}))
        clean = {k: v for k, v in os.environ.items() if not k.upper().startswith(("CLAUDE", "ANTHROPIC", "PYTHON", "VIRTUAL"))}
        clean.update(CLAUDE_CODE_DISABLE_CLAUDE_MDS="1", CLAUDE_CODE_DISABLE_AUTO_MEMORY="1")
        tools = "mcp__hands__computer" + ("" if hand else ",mcp__hands__show,mcp__hands__hands,mcp__hands__remember")
        self.p = subprocess.Popen(
            [claude_code(), "-p", "--model", MODELS[cfg["brain"]], "--effort", "low", "--tools", "", "--allowedTools", tools, "--restricted", "--strict-mcp-config", "--mcp-config", str(work / "mcp.json"),
             "--disable-slash-commands", "--no-session-persistence", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", *([] if hand else ["--include-partial-messages"]), "--system-prompt", (HAND if hand else SYSTEM + HANDS) + f"\n\nToday is {time.strftime('%A, %B %d, %Y')}." + extra(cfg)],
            cwd=work, env=clean, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open(work / "err.txt", "w"), text=True, encoding="utf-8", creationflags=QUIET)
        tie(self.p); threading.Thread(target=self._read, daemon=True).start()
        self.tell("[finished] " + hand["task"] if hand else "Take one screenshot now so you know the screen, then reply with a single dot and wait for me to talk." if self.real or hands else ".")

    def _read(self):
        lines = said = 0
        for line in self.p.stdout:
            if '"stream_event"' not in line[:60]: trace("from model", line)
            try: e = json.loads(line)
            except ValueError: continue
            if e.get("type") == "stream_event":  # a long script takes a while to write: say how far it is
                d = e["event"].get("delta", {})
                if e["event"]["type"] == "content_block_start": lines = said = 0
                elif d.get("type") == "input_json_delta":
                    lines += d["partial_json"].count("\\n")
                    if lines >= said + 5: said = lines; self.show("writing", lines)
            elif e.get("type") == "assistant":
                for b in e["message"]["content"]:
                    if b["type"] == "tool_use": self.show("acts", b["input"].get("actions") or [{"action": b["name"].rsplit("__", 1)[-1], **b["input"]}]); self.last = ""
                    elif b["type"] == "text" and b["text"].strip() not in (".", ""): self.last = b["text"].strip()
            elif e.get("type") == "result":  # only the closing words are shown, not notes between two steps
                if self.cut and self.fresh: self.cut = self.fresh = False; self.last = ""; continue  # that was the end of the work just cut off, the new words are still to be done
                self.busy = self.cut = False; self.ready.set(); self.show("idle", "")
                if self.last: self.show("says", self.last); self.last = ""
        self.gone = True; self.ready.set(); self.show("gone", "The model's session ended")

    def glance(self):
        """Called the moment someone starts to talk: a fresh picture is ready before the first words are, which saves a reply."""
        if not self.real or self.busy: return
        def go():
            t = time.time(); r = subprocess.run([str(HEKATON), "hk", "computer", "action=screenshot", "shot_long=1440", f"session_id={self.session}"], capture_output=True, text=True, encoding="utf-8",
                                                env={**os.environ, **({"HEKATON_ONLY_APPS": self.apps} if self.apps else {})}, creationflags=QUIET)
            f = next((Path(m) for m in re.findall(r"[A-Za-z]:[^\n\"]+?\.(?:png|jpe?g|webp)", r.stdout) if Path(m).is_file()), None)
            if not f: return None
            data = f.read_bytes(); f.unlink(); self.show("look", f"fresh picture in {(time.time() - t) * 1000:.0f} ms")
            return {"type": "image", "source": {"type": "base64", "media_type": {"png": "image/png", "webp": "image/webp"}.get(f.suffix[1:], "image/jpeg"), "data": base64.b64encode(data).decode()}}
        box = []; th = threading.Thread(target=lambda: box.append(go()), daemon=True); th.start(); self.look = (th, box)

    def _send(self, o):
        try: self.p.stdin.write(json.dumps(o) + "\n"); self.p.stdin.flush()
        except OSError: self.gone, self.busy = True, False

    def tell(self, text):
        trace("to model", text)
        content = [{"type": "text", "text": text}]
        if self.look:
            th, box = self.look; self.look = None; th.join(1.5)
            if box and box[0]: content = [box[0], {"type": "text", "text": "This is the screen right now. " + text}]
        self.busy = True; self.fresh = self.cut; self._send({"type": "user", "message": {"role": "user", "content": content}})

    def interrupt(self):
        if self.busy: self.cut, self.fresh = True, False; self._send({"type": "control_request", "request_id": uuid.uuid4().hex, "request": {"subtype": "interrupt"}})

    def close(self):
        try: self.p.stdin.close(); self.p.wait(3)
        except Exception: subprocess.run(["taskkill", "/F", "/T", "/PID", str(self.p.pid)], capture_output=True, creationflags=QUIET)


class Local:
    """Any OpenAI-style server. It gets Hekaton's small tool set, and hears new words between two steps."""
    live = False

    def __init__(self, cfg, show, work, env, hands=None):
        self.show, self.cfg, self.ready, self.busy, self.inbox, self.halt, self.n, self.gone = show, cfg, threading.Event(), True, queue.Queue(), False, 0, False
        work.mkdir(parents=True, exist_ok=True); e = {**os.environ, **env, "HEKATON_ASK_FIRST": "1", **({"HEKATON_ONLY_APPS": cfg["apps"]} if cfg["apps"] else {})}; cmd = hands and [hands["command"], *hands["args"]]
        if hands: e.update(hands.get("env", {}))
        self.p = subprocess.Popen(cmd or [sys.executable.replace("pythonw", "python"), str(Path(__file__).with_name("bridge.py")), f"talk-{uuid.uuid4().hex[:8]}", str(HEKATON), "mcp", "--profile", cfg.get("local_profile", "simple-vision")],
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open(work / "err.txt", "w"), env=e, text=True, encoding="utf-8", creationflags=QUIET)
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
