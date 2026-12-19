"""A stand-in for Claude Code's stream-json mode, for test_parts (Claude.relay). A job's context grows 15,000 tokens
a call from 8,000; after the third call it waits for the interrupt Talk sends past RELAY_AT. A job carried into a
fresh session takes one call and ends."""
import json, sys
n, cost = 0, 0.0
def out(o): print(json.dumps(o), flush=True)
def call(ctx):
    global n; n += 1
    out({"type": "assistant", "message": {"id": f"m{n}", "usage": {"cache_read_input_tokens": ctx}, "content": [{"type": "tool_use", "name": "mcp__hands__computer", "input": {"actions": [{"action": "left_click", "coordinate": [n, n]}]}}]}})
    out({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": f"m{n}"}]}})
def end(text, ctx):
    global n, cost; n += 1; cost += .02
    out({"type": "assistant", "message": {"id": f"m{n}", "usage": {"cache_read_input_tokens": ctx}, "content": [{"type": "text", "text": text}]}})
    out({"type": "result", "num_turns": 1, "total_cost_usd": cost, "usage": {"cache_read_input_tokens": ctx}})
for line in sys.stdin:
    m = json.loads(line)
    if m.get("type") != "user": continue
    text = " ".join(c.get("text", "") for c in m["message"]["content"] if c.get("type") == "text")
    if "single dot" in text: end(".", 8000); continue
    if "fresh session" in text: print(json.dumps({"carried": text}), file=sys.stderr, flush=True); call(8000); end("Done.", 23000); continue
    for ctx in (8000, 23000, 38000): call(ctx)
    stop = json.loads(sys.stdin.readline())
    cost += .01; out({"type": "result", "num_turns": 3, "total_cost_usd": cost, "usage": {"cache_read_input_tokens": 69000}, "stopped": stop.get("request", {}).get("subtype")})
