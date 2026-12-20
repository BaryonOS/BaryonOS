"""Repeatable local experiment, only synthetic inputs in private temporary folders."""
import hashlib
import json
import os
import platform
import random
import shutil
import signal
import sqlite3
import statistics
import subprocess
import sys
import tempfile
from compression import zstd
from pathlib import Path
from time import perf_counter_ns as now

ROOT = Path(__file__).resolve().parents[1]
BLOCK = 65536
if not __debug__:
    raise SystemExit("Assertions required")


def source(i, kind, revision):
    if kind == "packed":
        return zstd.compress(random.Random(i).randbytes(BLOCK - 64), level=3)
    # 1,024 separate measurements in each block. One changed character in block 17.
    prefix = f"Site {i:05d} | coast | units ".encode()
    records = b"".join((prefix + str(n).encode()).ljust(63) + b"\n" for n in range(1024))
    return records[:-2] + b"1\n" if revision and i == 17 else records


def encode(data, adaptive):
    assert 0 < len(data) <= BLOCK
    if adaptive:
        packed = zstd.compress(data, level=3)
        if len(packed) < len(data):
            return 1, packed
    return 0, data


def decode(mode, data):
    assert mode in (0, 1) and 0 < len(data) <= BLOCK
    if not mode:
        return data
    dec = zstd.ZstdDecompressor(options={zstd.DecompressionParameter.window_log_max: 16})
    plain = dec.decompress(data, max_length=BLOCK)
    assert dec.eof and not dec.unused_data and plain
    return plain


def database():
    db = sqlite3.connect("local.db")
    for option in ("mmap_size=0", "cache_size=-2048", "journal_mode=DELETE", "synchronous=FULL"):
        db.execute("PRAGMA " + option).fetchall()
    return db


def edition(digest, revision, existing=b""):
    title = f"Local observations | edition {revision} | {digest[0]} bytes"
    return subprocess.check_output(["../edition", title], input=digest[1] + existing)


def validate(db, count, kind, revision):
    total = 0
    check = hashlib.sha256()
    seen = 0
    rows = db.execute("SELECT id,mode,payload FROM blocks ORDER BY id")
    for i, mode, payload in rows:
        assert i == seen
        data = decode(mode, payload)
        assert data == source(i, kind, revision)
        total += len(data)
        check.update(data)
        seen += 1
    assert seen == count
    manifest, = db.execute("SELECT data FROM edition").fetchone()
    assert manifest and edition((total, check.digest()), revision, manifest) == manifest
    return manifest


def interrupt(stage, new):
    # No open parent connection crosses fork. The child never runs a cleanup handler.
    pid = os.fork()
    if pid == 0:
        try:
            db = database()
            db.execute("UPDATE blocks SET mode=?,payload=? WHERE id=17", encode(source(17, "text", 1), True))
            if stage != "block":
                db.execute("UPDATE edition SET data=?", (new,))
            if stage == "committed":
                db.commit()
            os.kill(os.getpid(), signal.SIGKILL)
        finally:
            os._exit(2)
    assert os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]) == -signal.SIGKILL


def worker(kind, count, adaptive):
    db = database()
    db.execute("CREATE TABLE blocks(id INTEGER PRIMARY KEY,mode INTEGER,payload BLOB)")
    db.execute("CREATE TABLE edition(data BLOB)")
    checksum = hashlib.sha256()
    total = stored = compressed = 0
    start = now()
    for i in range(count):
        raw = source(i, kind, 0)
        checksum.update(raw)
        mode, payload = encode(raw, adaptive)
        db.execute("INSERT INTO blocks VALUES(?,?,?)", (i, mode, payload))
        compressed += mode
        stored += len(payload)
        total += len(raw)
    old = edition((total, checksum.digest()), 0)
    db.execute("INSERT INTO edition VALUES(?)", (old,))
    db.commit()
    elapsed = (now() - start) / 1e9
    db.close()
    stat = Path("local.db").stat()
    db = database()
    start = now()
    check = hashlib.sha256()
    for mode, payload in db.execute("SELECT mode,payload FROM blocks ORDER BY id"):
        check.update(decode(mode, payload))
    sequential = (now() - start) / 1e9
    assert check.digest() == checksum.digest()
    positions = random.Random(26).sample(range(count), 101)
    for _ in range(2):
        times = []
        for i in positions:
            mark = now()
            data = decode(*db.execute("SELECT mode,payload FROM blocks WHERE id=?", (i,)).fetchone())
            times.append((now()-mark)/1000)
            assert data == source(i, kind, 0)
    assert validate(db, count, kind, 0) == old
    db.close()
    report = dict(kind=kind, adaptive=adaptive, blocks=count, compressed=compressed,
                  raw=total, stored=stored, db=stat.st_size, allocated=stat.st_blocks*512,
                  generate_save_s=round(elapsed,3), read_hash_s=round(sequential,3),
                  p50_us=statistics.median(times), p95_us=sorted(times)[95])
    if count == 16384 and adaptive:
        Path("before.byuf").write_bytes(old)
        new_hash = hashlib.sha256()
        for i in range(count):
            new_hash.update(source(i, kind, 1))
        new = edition((total, new_hash.digest()), 1)
        assert new != old
        for stage in ("block", "edition", "committed"):
            interrupt(stage, new)
            rev = int(stage == "committed")
            db = database()
            actual = validate(db, count, kind, rev)
            assert actual == (new if rev else old)
            db.close()
            report[stage] = rev
        assert Path("before.byuf").read_bytes() == old
        Path("after.byuf").write_bytes(actual)
    report["peak_KiB"] = int(next(l for l in Path("/proc/self/status").read_text().splitlines() if l.startswith("VmHWM:")).split()[1])
    print(json.dumps(report), flush=True)


def run():
    print(platform.platform(), sys.version.split()[0], sqlite3.sqlite_version, zstd.zstd_version, flush=True)
    env = dict(os.environ, CARGO_TARGET_DIR=str(ROOT/"evidence/cargo-target"), CARGO_NET_OFFLINE="true")
    with tempfile.TemporaryDirectory(dir=ROOT/"evidence") as tmp:
        base = Path(tmp)
        crate = ROOT/"prototype/baryon-format"
        # Compile as a temporary example alongside the unchanged locked sources.
        for item in ("Cargo.toml", "Cargo.lock"):
            shutil.copyfile(crate/item, base/item)
        shutil.copytree(crate/"src", base/"src")
        (base/"examples").mkdir()
        shutil.copyfile(ROOT/"prototype/edition.rs", base/"examples/edition.rs")
        subprocess.run(["cargo","build","--offline","--locked","--example","edition"],cwd=base,env=env,check=True)
        shutil.copyfile(Path(env["CARGO_TARGET_DIR"])/"debug/examples/edition",base/"edition")
        (base/"edition").chmod(0o700)
        reports = []
        for kind,count,adaptive in [("text",1024,1),("text",16384,0),("text",16384,1),("packed",1024,0),("packed",1024,1)]:
            with tempfile.TemporaryDirectory(dir=base) as wd:
                result = subprocess.check_output([sys.executable,"-B",__file__,kind,str(count),str(adaptive)],cwd=wd)
                print(result.decode().strip(),flush=True)
                reports.append(json.loads(result))
                if count==16384 and adaptive:
                    for name in ("before.byuf","after.byuf"):
                        path = ROOT/"evidence"/("stream-"+name)
                        data = (Path(wd)/name).read_bytes()
                        if not path.exists():
                            with path.open("xb") as file:
                                file.write(data)
                        assert path.read_bytes() == data
        assert reports[1]["raw"] == reports[2]["raw"] == 2**30
        assert reports[3]["raw"] == reports[4]["raw"]
        assert reports[2]["peak_KiB"] < 65536
        assert reports[2]["peak_KiB"] <= reports[0]["peak_KiB"] + 16384
        print("PASS exact bytes, bounded worker memory, three interrupted saves",flush=True)


if __name__ == "__main__":
    if len(sys.argv)==1:
        run()
    else:
        worker(sys.argv[1],int(sys.argv[2]),bool(int(sys.argv[3])))
