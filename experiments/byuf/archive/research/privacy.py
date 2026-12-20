"""Synthetic, disposable, single-writer privacy measurement. No real files or keys."""

import hashlib
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
from pathlib import Path
from time import perf_counter as clock

import cryptography
from cryptography.exceptions import InvalidTag
from cryptography.hazmat.primitives.ciphers.aead import ChaCha20Poly1305 as AEAD
from stream import BLOCK, ROOT, database, decode, encode, source

if not __debug__:
    raise SystemExit("Assertions required")
SUMMARY = b"private-issue-observations-8132"
INDEX = b"private-index-berth-9617"
OBJECT = b"lab-user/object-17/schema-1/ChaCha20Poly1305-v1/"
STAGE = Path("edition.stage")
DB = Path("local.db")
JOURNAL = Path("local.db-journal")


def binding(role, rev, count, position):
    return OBJECT + f"{role}/{rev}/{BLOCK * count}/{position}".encode("ascii")


def seal(cipher, number, plaintext, aad):
    # All writers use a fresh key per role and attempt. One pass, never resume a key.
    nonce = number.to_bytes(12, "big")
    return nonce + cipher.encrypt(nonce, plaintext, aad)


def unseal(cipher, packet, aad):
    if cipher is None:
        raise PermissionError("locked")
    return cipher.decrypt(packet[:12], packet[12:], aad)


def refuse(cipher, packet, aad, expected=InvalidTag):
    try:
        unseal(cipher, packet, aad)
    except expected:
        return
    raise AssertionError("unexpected acceptance")


def byuf(mode, data):
    return subprocess.check_output(["../privacy", mode], input=data)


def write(db, count, rev, root, audit=False):
    # The protected arm encrypts even the codec selector. No plaintext SQL bindings.
    protected = root is not None
    if protected:
        keys = [AEAD.generate_key() for _ in range(3)]
        data_key, summary_key, index_key = map(AEAD, keys)
        wrapped = seal(AEAD(root), 0, b"".join(keys), binding("keys", rev, count, 0))
    else:
        wrapped = b""
    total = 0
    check = hashlib.sha256()
    for i in range(count):
        raw = source(i, "text", rev)
        check.update(raw)
        mode, payload = encode(raw, True)
        total += len(payload)
        frame = bytes([mode]) + payload
        if protected:
            frame = seal(data_key, i, frame, binding("data", rev, count, i))
        db.execute("INSERT OR REPLACE INTO blocks VALUES(?,?)", (i, frame))
    summary = SUMMARY + check.digest()
    index = INDEX
    if protected:
        summary = byuf(
            "write", seal(summary_key, 0, summary, binding("summary", rev, count, 0))
        )
        index = seal(index_key, 0, INDEX, binding("index", rev, count, 0))
    if audit:
        with STAGE.open("xb") as staged:
            staged.write(summary)
            staged.flush()
            os.fsync(staged.fileno())
    db.execute(
        "INSERT OR REPLACE INTO issued VALUES(1,?,?,?)", (wrapped, summary, index)
    )
    return total, ([root, *keys] if protected else [])


def read(db, count, rev, root, audit=False):
    wrapped, summary, index = db.execute(
        "SELECT wrapped,summary,idx FROM issued WHERE id=1"
    ).fetchone()
    if root is not None:
        ctx = binding("keys", rev, count, 0)
        bundle = unseal(AEAD(root), wrapped, ctx)
        assert len(bundle) == 96
        data_key, summary_key, index_key = (
            AEAD(bundle[i : i + 32]) for i in (0, 32, 64)
        )
        ctx_index = binding("index", rev, count, 0)
        if audit:
            refuse(None, wrapped, ctx, PermissionError)
            refuse(AEAD(AEAD.generate_key()), wrapped, ctx)
            refuse(AEAD(root), wrapped, binding("keys", rev + 1, count, 0))
            refuse(data_key, index, ctx_index)
        summary = unseal(
            summary_key, byuf("read", summary), binding("summary", rev, count, 0)
        )
        index = unseal(index_key, index, ctx_index)
    assert index == INDEX
    check = hashlib.sha256()
    seen = 0
    for i, frame in db.execute("SELECT id,payload FROM blocks ORDER BY id"):
        assert i == seen and i < count
        if root is not None:
            if audit and not i:
                refuse(data_key, frame, binding("data", rev, count, 1))
                refuse(data_key, frame, binding("data", rev, count + 1, i))
            frame = unseal(data_key, frame, binding("data", rev, count, i))
        plain = decode(frame[0], frame[1:])
        assert len(plain) == BLOCK
        if audit:
            assert plain == source(i, "text", rev)
        check.update(plain)
        seen += 1
    assert seen == count and summary == SUMMARY + check.digest()


def create():
    db = database()
    db.execute("CREATE TABLE blocks(id INTEGER PRIMARY KEY,payload BLOB)")
    db.execute(
        "CREATE TABLE issued(id INTEGER PRIMARY KEY,wrapped BLOB,summary BLOB,idx BLOB)"
    )
    return db


def bench(protected):
    count = 16384
    db = create()
    begin = clock()
    root = AEAD.generate_key() if protected else None
    stored, _ = write(db, count, 0, root)
    db.commit()
    db.close()
    saved = clock() - begin
    db = database()
    begin = clock()
    read(db, count, 0, root)
    elapsed = clock() - begin
    read(db, count, 0, root, audit=True)
    db.close()
    peak = int(
        next(
            l
            for l in Path("/proc/self/status").read_text().splitlines()
            if l.startswith("VmHWM:")
        ).split()[1]
    )
    print(
        json.dumps(
            {
                "sealed": protected,
                "blocks": count,
                "compressed": stored,
                "db": DB.stat().st_size,
                "save_s": round(saved, 3),
                "read_s": round(elapsed, 3),
                "peak_KiB": peak,
            }
        ),
        flush=True,
    )
    assert peak < 65536


def interrupted(committed):
    count = 256
    db = create()
    old, new = AEAD.generate_key(), AEAD.generate_key()
    _, previous = write(db, count, 0, old)
    db.commit()
    token = db.execute("SELECT payload FROM blocks WHERE id=17").fetchone()[0][12:44]
    db.close()
    pid = os.fork()
    if pid == 0:
        try:
            db = database()
            _, current = write(db, count, 1, new, audit=True)
            assert JOURNAL.stat().st_size > 0 and token in JOURNAL.read_bytes()
            raw = source(17, "text", 1)
            markers = [
                SUMMARY,
                INDEX,
                raw[:32],
                encode(raw, True)[1],
                *previous,
                *current,
            ]
            for path in (DB, JOURNAL, STAGE):
                contents = path.read_bytes()
                assert contents and not any(marker in contents for marker in markers)
                print("observed", path, len(contents), "marker_hits=0", flush=True)
            if committed:
                db.commit()
            os.kill(os.getpid(), signal.SIGKILL)
        finally:
            os._exit(2)
    assert os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]) == -signal.SIGKILL
    db = database()
    read(db, count, int(committed), new if committed else old, audit=True)
    if committed:
        assert (
            STAGE.read_bytes() == db.execute("SELECT summary FROM issued").fetchone()[0]
        )
    db.close()
    print("SIGKILL committed", committed, "exact edition", int(committed), flush=True)


def control():
    db = create()
    write(db, 256, 1, None)
    db.commit()
    db.close()
    contents = DB.read_bytes()
    for marker in (SUMMARY, INDEX, encode(source(17, "text", 1), True)[1]):
        assert marker in contents
    print(
        "unsealed positive control: summary, index and compressed block present",
        flush=True,
    )


def run():
    print(
        "host",
        sys.version.split()[0],
        "cryptography",
        cryptography.__version__,
        flush=True,
    )
    env = dict(
        os.environ,
        CARGO_TARGET_DIR=str(ROOT / "evidence/cargo-target"),
        CARGO_NET_OFFLINE="true",
    )
    with tempfile.TemporaryDirectory(dir=ROOT / "evidence") as tmp:
        base = Path(tmp)
        crate = ROOT / "prototype/baryon-format"
        for item in ("Cargo.toml", "Cargo.lock"):
            shutil.copyfile(crate / item, base / item)
        shutil.copytree(crate / "src", base / "src")
        (base / "examples").mkdir()
        shutil.copyfile(ROOT / "prototype/privacy.rs", base / "examples/privacy.rs")
        subprocess.run(
            ["cargo", "build", "--offline", "--locked", "--example", "privacy"],
            cwd=base,
            env=env,
            check=True,
        )
        shutil.copyfile(
            Path(env["CARGO_TARGET_DIR"]) / "debug/examples/privacy", base / "privacy"
        )
        (base / "privacy").chmod(0o700)
        for task in ("control", "before", "after", "plain", "sealed"):
            with tempfile.TemporaryDirectory(dir=base) as wd:
                subprocess.run(
                    [sys.executable, "-B", __file__, task], cwd=wd, check=True
                )
        print("PASS both editions and both data paths", flush=True)


if __name__ == "__main__":
    if len(sys.argv) == 1:
        run()
    elif sys.argv[1] == "control":
        control()
    elif sys.argv[1] in ("before", "after"):
        interrupted(sys.argv[1] == "after")
    else:
        bench(sys.argv[1] == "sealed")
