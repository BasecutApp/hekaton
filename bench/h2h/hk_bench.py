"""Read-only Hekaton measurements. No input is sent (read_only=true on every call).

Usage: python hk_bench.py <hekaton.exe> <out_dir>
Prints one line per call: label, wall ms (median of n), result chars, image size and estimated image tokens.
"""
import json, re, statistics, struct, subprocess, sys, time
from pathlib import Path

EXE = sys.argv[1]
OUT = Path(sys.argv[2])
OUT.mkdir(parents=True, exist_ok=True)


def call(payload, n=1):
    payload = dict(payload)
    payload.setdefault("read_only", True)
    times, last = [], None
    for _ in range(n):
        t = time.perf_counter()
        p = subprocess.run([EXE, "hk", "computer", "--json", "-"], input=json.dumps(payload),
                           capture_output=True, text=True, encoding="utf-8", errors="replace")
        times.append((time.perf_counter() - t) * 1000)
        last = p
    return statistics.median(times), last.stdout, last.stderr, last.returncode


def png_size(path):
    try:
        with open(path, "rb") as f:
            head = f.read(32)
        if head[:8] == b"\x89PNG\r\n\x1a\n":
            w, h = struct.unpack(">II", head[16:24])
            return w, h
        # JPEG: scan for SOF marker
        data = Path(path).read_bytes()
        i = 2
        while i < len(data):
            if data[i] != 0xFF:
                i += 1
                continue
            m = data[i + 1]
            if m in (0xC0, 0xC1, 0xC2):
                h, w = struct.unpack(">HH", data[i + 5:i + 9])
                return w, h
            seg = struct.unpack(">H", data[i + 2:i + 4])[0]
            i += 2 + seg
    except Exception as e:  # noqa
        return None
    return None


def img_tokens(w, h):
    # Anthropic's published estimate: tokens ~= width * height / 750
    return round(w * h / 750)


def report(label, payload, n=3, show=0):
    ms, out, err, rc = call(payload, n)
    line = f"{label:<44} {ms:7.0f} ms  rc={rc}  chars={len(out):>6}"
    m = re.search(r"([A-Za-z]:[\\/][^\s\"']+\.(?:png|jpg|jpeg|webp))", out)
    if m:
        p = m.group(1)
        sz = png_size(p)
        try:
            b = Path(p).stat().st_size
        except OSError:
            b = -1
        if sz:
            line += f"  image={sz[0]}x{sz[1]} {b//1024} KB ~{img_tokens(*sz)} tok"
        else:
            line += f"  image=? {p}"
    print(line)
    if show:
        print("    | " + out[:show].replace("\n", "\n    | "))
    if rc != 0 and err:
        print("    ! " + err.strip()[:300])
    return out


if __name__ == "__main__":
    wins = report("list_windows", {"action": "list_windows"}, n=5, show=600)
    report("status", {"action": "status"}, n=5)
    report("cursor_position", {"action": "cursor_position"}, n=5, show=120)
    report("screenshot full (default)", {"action": "screenshot", "save_to": str(OUT / "full.png")}, show=300)
    report("screenshot full shot_long=1024", {"action": "screenshot", "shot_long": 1024, "save_to": str(OUT / "full1024.png")}, show=200)
    report("screenshot full shot_long=768", {"action": "screenshot", "shot_long": 768, "save_to": str(OUT / "full768.png")})
    for target in sys.argv[3:]:
        tag = re.sub(r"\W+", "_", target)
        report(f"screenshot scope={target}", {"action": "screenshot", "scope": target, "save_to": str(OUT / f"scope_{tag}.png")}, show=200)
        report(f"screenshot only_apps={target}", {"action": "screenshot", "only_apps": [target], "save_to": str(OUT / f"only_{tag}.png")}, show=200)
        r = report(f"read {target}", {"action": "read", "text": target, "shot": False}, show=1500)
        report(f"read {target} limit=20", {"action": "read", "text": target, "limit": 20, "shot": False})
        report(f"read {target} if_changed", {"action": "read", "text": target, "if_changed": True, "shot": False}, show=200)
        report(f"read {target} wake", {"action": "read", "text": target, "wake": True, "shot": False}, show=400)
        report(f"read {target} wake+chrome", {"action": "read", "text": target, "wake": True, "chrome": True, "shot": False})
        report(f"read_text {target}", {"action": "read_text", "scope": target, "shot": False}, show=400)
        report(f"find_text 'the' {target}", {"action": "find_text", "text": "the", "scope": target, "shot": False}, show=300)
