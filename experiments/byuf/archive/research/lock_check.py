"""Disposable process-bound read sessions. Only run with this study's own fixtures."""

import hashlib
import multiprocessing as mp
import os
import shutil
import sqlite3
import subprocess
import tempfile
from contextlib import chdir, closing
from pathlib import Path

import privacy as lab
from stream import BLOCK, ROOT, decode, source

if not __debug__:
    raise SystemExit("Assertions required")

N, CURRENT, WAIT = 32, 1, 10
CTX = mp.get_context("spawn")


def receive(channel, limit=BLOCK):
    if not channel.poll(WAIT):
        raise TimeoutError("reader deadline")
    return channel.recv_bytes(limit)


def worker(pipe, sent, scope, path, issued):
    """No wrapping key, shared result cache or old session in a fresh process."""
    try:
        with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
            db.execute("BEGIN")
            wrapped, summary, index = db.execute(
                "SELECT wrapped,summary,idx FROM issued"
            ).fetchone()
            if (wrapped, summary) != issued:
                pipe.send_bytes(b"denied")
                return
            pipe.send_bytes(b"bound")
            granted = receive(pipe, 64)
            if scope == "content":
                data_key, meta_key = lab.AEAD(granted[:32]), lab.AEAD(granted[32:])
                summary = lab.unseal(
                    meta_key,
                    lab.byuf("read", summary),
                    lab.binding("summary", CURRENT, N, 0),
                )
            else:
                index_key = lab.AEAD(granted)
            del granted
            pipe.send_bytes(b"ready")
            while True:
                request = receive(pipe, 1)[0]
                if scope == "content" and request < N:
                    (packet,) = db.execute(
                        "SELECT payload FROM blocks WHERE id=?", (request,)
                    ).fetchone()
                    raw = lab.unseal(
                        data_key, packet, lab.binding("data", CURRENT, N, request)
                    )
                    result = decode(raw[0], raw[1:])
                    del raw
                elif scope == "content" and request == N:
                    result = summary
                elif scope == "search" and request == N + 1:
                    result = lab.unseal(
                        index_key, index, lab.binding("index", CURRENT, N, 0)
                    )
                else:
                    pipe.send_bytes(b"denied")
                    continue
                pipe.send_bytes(b"prepared")
                if receive(pipe, 1) != b"+":
                    return
                pipe.send_bytes(result)
                del result
                sent.set()
    except (EOFError, BrokenPipeError, ConnectionResetError):
        # Revoking the test session closes the peer while a reply may be pending.
        pass
    finally:
        pipe.close()


class Access:
    """One trusted approval interval. The test operator keeps the wrapping key."""

    def __init__(self, path, byuf, root, *scopes):
        if not scopes or not set(scopes) <= {"content", "search"} or root is None:
            raise PermissionError
        with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
            wrapped, stored = db.execute(
                "SELECT wrapped,summary FROM issued"
            ).fetchone()
        if stored != byuf.read_bytes():
            raise PermissionError
        try:
            keys = lab.unseal(
                lab.AEAD(root), wrapped, lab.binding("keys", CURRENT, N, 0)
            )
        except lab.InvalidTag:
            raise PermissionError from None
        if len(keys) != 96:
            raise PermissionError
        self.path, self.issued = path, (wrapped, stored)
        roles = {"content": keys[:64], "search": keys[64:]}
        self.remaining = {name: roles[name] for name in scopes}
        self.sessions = []

    def grant(self, scope):
        if scope not in self.remaining:
            raise PermissionError
        session = Session(self.path, self.issued, scope, self.remaining.pop(scope))
        self.sessions.append(session)
        return session

    def close(self):
        self.remaining.clear()
        for session in self.sessions:
            session.pipe.close()
        for session in self.sessions:
            session.close()


class Session:
    def __init__(self, path, issued, scope, grant):
        self.pipe, remote = CTX.Pipe()
        self.sent = CTX.Event()
        self.process = CTX.Process(
            target=worker, args=(remote, self.sent, scope, path, issued)
        )
        self.process.start()
        remote.close()
        try:
            if receive(self.pipe, 8) != b"bound":
                raise PermissionError("edition changed")
            self.pipe.send_bytes(grant)
            if self.take() != b"ready":
                raise PermissionError
        except BaseException:
            self.close()
            raise

    def close(self):
        # Cut off delivery first. Never reuse the connection after a lock or exit.
        self.pipe.close()
        self.process.join(WAIT)
        if self.process.is_alive():
            self.process.kill()
            self.process.join(WAIT)
            raise TimeoutError("reader did not stop gracefully")

    def check(self):
        if self.pipe.closed or not self.process.is_alive():
            raise PermissionError

    def begin(self, request):
        self.check()
        self.pipe.send_bytes(bytes([request]))
        if self.take() != b"prepared":
            raise PermissionError

    def release(self):
        self.check()
        self.pipe.send_bytes(b"+")

    def take(self):
        self.check()
        return receive(self.pipe)

    def read(self, request):
        self.begin(request)
        self.release()
        return self.take()


def denied(call, *args):
    try:
        value = call(*args)
    except PermissionError:
        return
    if isinstance(value, (Access, Session)):
        value.close()
    raise AssertionError("unexpected grant")


def fixture(rev):
    key = lab.AEAD.generate_key()
    with closing(lab.create()) as db:
        lab.write(db, N, rev, key)
        db.commit()
        (summary,) = db.execute("SELECT summary FROM issued").fetchone()
    path = Path(f"data-{rev}.db").resolve()
    lab.DB.rename(path)
    issue = Path(f"issue-{rev}.byuf")
    issue.write_bytes(summary)
    return path, issue, key


def exercise():
    old, previous, old_key = fixture(0)
    path, issue, key = fixture(CURRENT)

    def fingerprints():
        return {
            p.name: hashlib.sha256(p.read_bytes()).digest()
            for p in (old, previous, path, issue)
        }

    before = fingerprints()
    denied(Access, path, issue, None, "content")
    denied(Access, path, issue, old_key, "content")
    denied(Access, old, previous, old_key, "content")
    denied(Access, path, previous, key, "content")
    print("ClosedByDefault + ExactEdition: missing, wrong, stale, mixed denied")
    copy = Path("selected.db").resolve()
    shutil.copyfile(path, copy)
    with closing(Access(copy, issue, key, "content")) as changed:
        shutil.copyfile(old, copy)
        denied(changed.grant, "content")
        denied(changed.grant, "content")
    print("ChangedStore: changed edition denied before working key release")
    with closing(Access(path, issue, key, "content", "search")) as access:
        reading = access.grant("content")
        searching = access.grant("search")
        denied(reading.read, N + 1)
        h = hashlib.sha256()
        for i in range(N):
            block = reading.read(i)
            assert block == source(i, "text", CURRENT)
            h.update(block)
        assert reading.read(N) == lab.SUMMARY + h.digest()
        reading.begin(17)
        denied(searching.read, 17)
        denied(searching.read, N)
        searching.begin(N + 1)
        searching.release()
        assert searching.sent.wait(WAIT) and searching.pipe.poll(WAIT)
    assert reading.process.exitcode == 0
    assert searching.process.exitcode == 0
    denied(access.grant, "content")
    denied(access.grant, "search")
    denied(reading.release)
    denied(reading.take)
    denied(reading.read, 18)
    denied(reading.read, N)
    access.close()
    print(
        "InFlightLock: 32 exact blocks, summary verified, pending + next + summary denied"
    )
    denied(searching.take)
    denied(searching.read, N + 1)
    print(
        "QueuedSearchLock: complete reply queued, discarded, subsequent search denied"
    )
    with closing(Access(path, issue, key, "search")) as unused:
        pass
    denied(unused.grant, "search")
    print("JointLock: both channels closed, unused authority cancelled")
    stale = [reading, searching]
    checked = 0
    for i in range(10):
        content = i % 2 == 0
        allowed, other = ("content", "search") if content else ("search", "content")
        with closing(Access(path, issue, key, allowed)) as reopened:
            denied(reopened.grant, other)
            denied(unused.grant, "search")
            fresh = reopened.grant(allowed)
            for prior in stale:
                denied(prior.take)
                checked += 1
            if content:
                assert fresh.read(17) == source(17, "text", CURRENT)
                denied(fresh.read, N + 1)
            else:
                assert fresh.read(N + 1) == lab.INDEX
                denied(fresh.read, 17)
        assert fresh.process.exitcode == 0
        stale.append(fresh)
    print(
        f"FreshSession + SeparateScopes: 10 reopens, {checked} stale requests denied, 10 cross-scope denials"
    )
    with closing(Access(path, issue, key, "content")) as failure:
        failed = failure.grant("content")
        failed.process.kill()
        failed.process.join(WAIT)
        assert failed.process.exitcode is not None and failed.process.exitcode != 0
        denied(failed.read, N)
        denied(failure.grant, "content")
    assert not mp.active_children() and fingerprints() == before
    print("UnexpectedExit: denied, no live child, four inputs unchanged")


def run():
    env = dict(
        os.environ,
        CARGO_TARGET_DIR=str(ROOT / "evidence/cargo-target"),
        CARGO_NET_OFFLINE="true",
    )
    with tempfile.TemporaryDirectory(dir=ROOT / "evidence", prefix="lock-") as tmp:
        base = Path(tmp)
        crate = ROOT / "prototype/baryon-format"
        for name in ("Cargo.toml", "Cargo.lock"):
            shutil.copyfile(crate / name, base / name)
        shutil.copytree(crate / "src", base / "src")
        (base / "examples").mkdir()
        shutil.copyfile(ROOT / "prototype/privacy.rs", base / "examples/privacy.rs")
        subprocess.run(
            ["cargo", "build", "--offline", "--locked", "--example", "privacy"],
            cwd=base,
            env=env,
            check=True,
            timeout=120,
        )
        shutil.copyfile(
            Path(env["CARGO_TARGET_DIR"]) / "debug/examples/privacy", base / "privacy"
        )
        (base / "privacy").chmod(0o700)
        with tempfile.TemporaryDirectory(dir=base) as wd, chdir(wd):
            exercise()


if __name__ == "__main__":
    run()
