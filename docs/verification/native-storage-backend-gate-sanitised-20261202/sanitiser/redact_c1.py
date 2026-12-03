"""Deterministic removal-only redaction R for C1 files (in place).
R: replace the local account's home prefixes and bare account/host tokens with
placeholders; no other byte changes. Rerun guard: refuses files without findings.
Self-check before write: no finding remains, JSON stays valid, only placeholder
substitutions differ. Prints per-file replacement counts only, never values."""
import json, os, re, sys
U = os.environ["USER"]; H = os.uname().nodename
u = re.escape(U)
RULES = [  # order matters; each is (pattern, placeholder)
    (re.compile(r"/home/" + u + r"/"), "<home>/"),
    (re.compile(r"(?<![A-Za-z0-9_])" + u + r"(?![A-Za-z0-9_])"), "<user>"),
    (re.compile(re.escape(H)), "<host>"),
]
FIND = re.compile(r"/home/" + u + r"\b|(?<![A-Za-z0-9_])" + u + r"(?![A-Za-z0-9_])|" + re.escape(H))
def R(text):
    counts = {}
    for pat, ph in RULES:
        text, n = pat.subn(ph, text); counts[ph] = counts.get(ph, 0) + n
    return text, counts
def check(old, new):
    # Every differing span must be a placeholder replacing a removed value.
    rebuilt = new
    for ph in ("<home>/", "<user>", "<host>"):
        rebuilt = rebuilt.replace(ph, "\0")
    pieces = rebuilt.split("\0")
    pos = 0
    for p in pieces:
        i = old.find(p, pos)
        assert i >= pos, "non-placeholder byte changed"
        pos = i + len(p)
    assert pos == len(old) or pieces[-1] == "", "trailing change"
if __name__ == "__main__":
    total = {}
    for path in sys.argv[1:]:
        old = open(path, encoding="utf-8", newline="").read()
        if not FIND.search(old):
            sys.exit(f"rerun guard: no finding in {path}")
        new, counts = R(old)
        assert not FIND.search(new), f"finding remains in {path}"
        assert R(new)[0] == new, "R is not idempotent"
        if path.endswith(".json"): json.loads(new)
        check(old, new)
        with open(path, "w", encoding="utf-8", newline="") as f: f.write(new)
        print(path, {k: v for k, v in counts.items() if v})
