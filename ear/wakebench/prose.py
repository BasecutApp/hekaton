"""Plain English sentences for hours of ordinary talk: the description text of the Python packages
installed beside this Python, and the Python library's own documentation. Writes prose.json.

    python prose.py
"""
import ast, glob, json, os, random, re, sys
from pathlib import Path

texts = []
for root in sorted({p for p in sys.path if p.endswith("site-packages")}):
    for f in glob.glob(os.path.join(root, "*.dist-info", "METADATA")):
        body = open(f, encoding="utf-8", errors="ignore").read().split("\n\n", 1)[-1]
        texts.append(re.sub(r"```.*?```", " ", body, flags=re.S))
lib = os.path.realpath(os.path.join(sys.base_prefix, "Lib"))
for f in glob.glob(os.path.join(lib, "*.py")) + glob.glob(os.path.join(lib, "*", "*.py")):
    try:
        tree = ast.parse(open(f, encoding="utf-8", errors="ignore").read())
    except Exception:
        continue
    for n in ast.walk(tree):
        if isinstance(n, (ast.Module, ast.FunctionDef, ast.ClassDef)) and ast.get_docstring(n):
            texts.append(ast.get_docstring(n))
bad = re.compile(r"[_=(){}\[\]<>/\\|`*#@$%^~;]|http|\.py|\d{4,}|\.\.")
seen, out = set(), []
for body in texts:
    for s in re.split(r"(?<=[.!?])\s+", re.sub(r"\s+", " ", body)):
        s = s.strip()
        if 6 <= len(s.split()) <= 30 and not bad.search(s) and s[0].isupper() and s[-1] in ".!?" and s not in seen:
            seen.add(s); out.append(s)
random.Random(7).shuffle(out)
json.dump(out, open(Path(__file__).with_name("prose.json"), "w"))
print(len(out), "sentences,", sum(len(s.split()) for s in out), "words")
