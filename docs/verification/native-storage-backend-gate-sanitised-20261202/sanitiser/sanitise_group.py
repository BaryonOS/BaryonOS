"""Sanitised-copy builder for one hash-bound evidence group (new-directory route).

Usage: sanitise_group.py <repo> <old-group-rel> <new-group-rel> <outside.json> [--dry-run]

R (reused from redact_c1.py, plus the evidence host): `/home/<acct>/` -> `<home>/`,
word-bounded account -> `<user>`, word-bounded host -> `<host>`. The host values are
this machine's nodename and the nodename field of the group's own captured
`uname -a` output (btrfs/logs/uname.stdout.txt). Values are never printed.
Fixpoint: start from R(original) for every file, substitute original-hash -> current
hash for every file whose bytes differ, fix `bytes` fields bound to those hashes,
re-hash, repeat until stable (cycle -> fail). No intermediate hash is ever written.
Rerun guard: refuses when <new>/PROVENANCE.json exists.
"""
import hashlib, json, os, re, subprocess, sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from redact_c1 import check as placeholder_check  # removal-only span check

HEX = re.compile(r"(?<![0-9a-f])[0-9a-f]{64}(?![0-9a-f])")
BYTES = re.compile(r'"bytes": (\d+)(,\s*"sha256": ")([0-9a-f]{64})"')


def sha(b):
    return hashlib.sha256(b).hexdigest()


def rules(group):
    acct = re.escape(os.environ["USER"])
    hosts = {os.uname().nodename, (group / "btrfs/logs/uname.stdout.txt").read_text().split()[1]}
    out = [(re.compile(r"/home/" + acct + r"/"), "<home>/"),
           (re.compile(r"(?<![A-Za-z0-9_])" + acct + r"(?![A-Za-z0-9_])"), "<user>")]
    for h in sorted(hosts):
        out.append((re.compile(r"(?<![A-Za-z0-9_])" + re.escape(h) + r"(?![A-Za-z0-9_])"), "<host>"))
    return out


def R(text, rl):
    counts = {}
    for pat, ph in rl:
        text, n = pat.subn(ph, text)
        counts[ph] = counts.get(ph, 0) + n
    return text, {k: v for k, v in counts.items() if v}


def git(repo, *args, binary=False):
    r = subprocess.run(["git", "-C", str(repo), *args], capture_output=True, check=True)
    return r.stdout if binary else r.stdout.decode()


def main():
    repo, old_rel, new_rel, outside_path = sys.argv[1:5]
    dry = "--dry-run" in sys.argv
    repo = Path(repo)
    old, new = repo / old_rel, repo / new_rel
    if (new / "PROVENANCE.json").exists():
        sys.exit("rerun guard: PROVENANCE.json already exists")
    if new.exists() and any(new.iterdir()):
        sys.exit("target directory not empty")
    commit = git(repo, "log", "-1", "--format=%H", "origin/main", "--", old_rel).strip()
    blobs = {}
    for line in git(repo, "ls-tree", "-r", commit, "--", old_rel + "/").splitlines():
        meta, path = line.split("\t")
        blobs[path[len(old_rel) + 1:]] = meta.split()[2]
    orig = {p: git(repo, "cat-file", "blob", b, binary=True) for p, b in blobs.items()}
    for p, b in orig.items():  # working tree must equal the committed blob
        assert (old / p).read_bytes() == b, f"worktree differs from commit: {p}"
    rl = rules(old)
    text = {p: b.decode("utf-8") for p, b in orig.items()}  # no compressed/binary members
    oh = {p: sha(b) for p, b in orig.items()}
    red, counts = {}, {}
    for p, t in text.items():
        r, c = R(t, rl)
        red[p], counts[p] = r, c
        if c:
            placeholder_check(t, r)
            assert R(r, rl)[0] == r
    cur = dict(red)
    for _ in range(50):
        newhash = {p: sha(cur[p].encode()) for p in cur}
        mp = {oh[p]: newhash[p] for p in cur if newhash[p] != oh[p]}
        size_of = {newhash[p]: len(cur[p].encode()) for p in cur}
        nxt = {}
        for p, t in red.items():
            t = HEX.sub(lambda m: mp.get(m.group(0), m.group(0)), t)
            t = BYTES.sub(lambda m: f'"bytes": {size_of.get(m.group(3), int(m.group(1)))}{m.group(2)}{m.group(3)}"'
                          if m.group(3) in mp.values() else m.group(0), t)
            nxt[p] = t
        if nxt == cur:
            break
        cur = nxt
    else:
        sys.exit("no fixpoint (hash cycle)")
    final = {p: t.encode() for p, t in cur.items()}
    fh = {p: sha(b) for p, b in final.items()}
    mp = {oh[p]: fh[p] for p in final if fh[p] != oh[p]}
    # Self-check 1: final differs from R(original) only by mapped hashes and bound byte counts.
    norm = lambda t: BYTES.sub(lambda m: '"bytes": B' + m.group(2) + m.group(3) + '"', t)
    for p in final:
        a, b = HEX.findall(red[p]), HEX.findall(cur[p])
        assert len(a) == len(b) and all(x == y or mp.get(x) == y for x, y in zip(a, b)), f"hash diff: {p}"
        assert HEX.sub("H", norm(red[p])) == HEX.sub("H", norm(cur[p])), f"non-binder diff: {p}"
    # Self-check 2: no earlier hash (or 16-char prefix) of any changed file remains in the group.
    for p, t in cur.items():
        for o in mp:
            assert o not in t and o[:16] not in t, f"old hash remains in {p}"
    # Self-check 3: every hash in the group that names a group file is that file's final hash;
    # every bound byte count matches.
    for p, t in cur.items():
        for m in BYTES.finditer(t):
            hit = [q for q in final if fh[q] == m.group(3)]
            if hit and m.group(3) in mp.values():
                assert int(m.group(1)) == len(final[hit[0]]), f"bytes mismatch in {p}"
    # Self-check 4: no account or host token remains.
    for p, t in cur.items():
        assert R(t, rl)[1] == {}, f"finding remains: {p}"
    changed = sorted(p for p in final if fh[p] != oh[p])
    klass = {p: ("redacted+rebound" if counts[p] and red[p] != cur[p] else "redacted" if counts[p]
                 else "rebound" if fh[p] != oh[p] else "unchanged") for p in final}
    totals = {}
    for c in counts.values():
        for k, v in c.items():
            totals[k] = totals.get(k, 0) + v
    print(json.dumps({"files": len(final), "changed": len(changed), "totals": totals,
                      "classes": {k: list(klass.values()).count(k) for k in set(klass.values())}}))
    if dry:
        json.dump({"changed": {p: {"sha256": oh[p], "blob": blobs[p]} for p in changed}},
                  open(Path(outside_path).with_suffix(".changed.json"), "w"), indent=2)
        return
    outside = json.load(open(outside_path))
    tool = Path(__file__)
    manifests = ["archive-manifest.json", "archive-manifest.json.historical.txt",
                 "btrfs/sha256-manifest.json.historical.txt", "btrfs/metadata/sha256-manifest.json.historical.txt",
                 "openzfs/artifact-sha256.json", "replay-source-manifest.json", "verify_evidence.py"]
    prov = {
        "kind": "sanitised-copy",
        "statement": "sanitised copy, not the original",
        "original_directory": old_rel,
        "original_last_commit": commit,
        "manifests": [{"path": m, "original_sha256": oh[m], "new_sha256": fh[m]} for m in manifests],
        "redaction": {
            "tool": tool.name, "tool_sha256": sha(tool.read_bytes()),
            "helper": "redact_c1.py", "helper_sha256": sha((tool.parent / "redact_c1.py").read_bytes()),
            "property": "sanitised = R(original)",
            "rules": ["/home/<account>/ -> <home>/", "word-bounded account name -> <user>",
                      "word-bounded host name (this host and the nodename in btrfs/logs/uname.stdout.txt) -> <host>"],
            "placeholder_classes": sorted(totals),
            "placeholder_totals": totals,
            "rebinding": "Every in-group hash of a changed file is replaced by its final hash (fixpoint); "
                         "openzfs/artifact-sha256.json `bytes` fields of changed files are recomputed. "
                         "For 'redacted' files sanitised = R(original) holds byte for byte; for 'rebound' "
                         "and 'redacted+rebound' files sanitised = rebind(R(original)) with the old-to-new map below.",
            "verifier_constants": "verify_evidence.py: only the two BTRFS_MANIFESTS SHA-256 literals are rebound.",
            "compressed_members": "none (group holds only .json, .md, .py, .txt and .gitattributes)",
            "local_payload_mode": "--evidence-root mode compares against original local payload bytes; "
                                  "rebound manifest hashes no longer match unredacted local copies of redacted files.",
        },
        "old_to_new_sha256": mp,
        "files": [{"path": p, "class": klass[p], "original_sha256": oh[p], "original_blob": blobs[p],
                   "new_sha256": fh[p], "replacements": counts[p]} for p in sorted(final)],
        "outside_records": outside,
    }
    new.mkdir(parents=True, exist_ok=True)
    for p, b in final.items():
        (new / p).parent.mkdir(parents=True, exist_ok=True)
        (new / p).write_bytes(b)
    with open(new / "PROVENANCE.json", "x", encoding="utf-8") as f:
        f.write(json.dumps(prov, indent=2) + "\n")
    assert R((new / "PROVENANCE.json").read_text(), rl)[1] == {}


if __name__ == "__main__":
    main()
