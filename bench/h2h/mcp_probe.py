"""List the tools an MCP stdio server exposes and measure how big the definitions are.

Usage: python mcp_probe.py <label> <command> [args...]
"""
import json, subprocess, sys, threading

label, cmd = sys.argv[1], sys.argv[2:]
p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                     text=True, encoding="utf-8", errors="replace", bufsize=1)


def send(obj):
    p.stdin.write(json.dumps(obj) + "\n")
    p.stdin.flush()


def recv(want_id):
    while True:
        line = p.stdout.readline()
        if not line:
            raise SystemExit(f"{label}: server closed the pipe")
        line = line.strip()
        if not line.startswith("{"):
            continue
        msg = json.loads(line)
        if msg.get("id") == want_id:
            return msg


timer = threading.Timer(20, p.kill)
timer.start()
try:
    send({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "probe", "version": "0"}}})
    init = recv(1)
    send({"jsonrpc": "2.0", "method": "notifications/initialized"})
    send({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})
    tools = recv(2)["result"]["tools"]
finally:
    timer.cancel()
    p.kill()

blob = json.dumps(tools, separators=(",", ":"))
desc = sum(len(t.get("description", "")) for t in tools)
params = sum(len(t.get("inputSchema", {}).get("properties", {})) for t in tools)
try:
    import tiktoken
    tok = len(tiktoken.get_encoding("o200k_base").encode(blob))
    how = "tiktoken o200k (proxy, Claude counts differ)"
except Exception:
    tok = round(len(blob) / 3.5)
    how = "chars/3.5 estimate"
instr = len((init.get("result", {}).get("instructions") or ""))
print(f"{label}: tools={len(tools)} params={params} json_chars={len(blob)} desc_chars={desc} "
      f"server_instructions_chars={instr} tokens~{tok} ({how})")
print("   names: " + ", ".join(t["name"] for t in tools))
