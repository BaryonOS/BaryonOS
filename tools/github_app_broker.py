#!/usr/bin/env python3
"""GitHub App key broker under a separate OS user (#494 c7587658686; B review c7587811356).

Security invariants:

* The App key lives only in the broker's state directory (user ``baryonos-ghapp``, 0700/0600).
  Agent sessions run as the operator user and reach the broker only through a Unix socket
  whose group is ``baryonos-ghapp-clients`` (M3); the operator is never in the key owner's group.
* The code, unit and client list are root-owned copies outside every checkout (M2), checked by the
  reviewed setup script's sha256 values. The operation table and the label and workflow allowlists
  are constants in this file, so they are covered by the same hash (S2).
* Fixed operations only. There is no code path for PATCH or DELETE of content, reviews, threads,
  enqueue, merge, dispatch, cancel, deletion of runs, logs or artifacts, GraphQL under a write
  token or Project writes (R3). Write tokens are minted per operation, scoped by ``repository_ids``
  and minimal ``permissions`` (S3), used once, revoked and never returned or cached.
* Write operations are refused until a root-owned ``write-enabled`` file exists, which the owner
  creates only after B has verified the installed boundary. Validation runs first, so every
  forbidden request is refused and journaled even then.
* One journal line per request with an allowlisted role and result code only.
  Peer credentials authorize the request but are never logged. A rerun also
  needs a root-controlled review of the workflow actually executed by that run.

Usage (systemd unit): python3 -I -B /usr/local/lib/baryonos-ghapp/github_app_broker.py serve
Client: python3 -B tools/github_app_broker.py request '{"op": "status"}'
"""

from __future__ import annotations

import collections
import json
import os
import re
import secrets
import socket
import stat
import struct
import sys
import time
import urllib.parse
from pathlib import Path

# -I drops the script directory from sys.path; this directory is root-owned (M2).
sys.path.insert(0, str(Path(__file__).resolve().parent))
import github_app_token as gat  # noqa: E402

REPOSITORY_ID = 1435549142  # BaryonOS/BaryonOS
FULL_NAME = f"{gat.OWNER}/{gat.REPOSITORY}"
STATE_DIR = Path("/var/lib/baryonos-ghapp")
KEY_PATH = STATE_DIR / "app.pem"
CLIENT_ID_PATH = STATE_DIR / "client-id"
CONFIG_DIR = Path("/etc/baryonos-ghapp")
CLIENTS_PATH = CONFIG_DIR / "clients"
WRITE_ENABLED_PATH = CONFIG_DIR / "write-enabled"
SOCKET_PATH = gat.BROKER_SOCKET
CLIENT_GROUP = "baryonos-ghapp-clients"

MARKER = "<!-- baryonos-ghapp -->"
COMMENT_MAX_BYTES = 16 * 1024
MENTION = re.compile(r"@[A-Za-z0-9-]")  # S1: any mention can start a bot command
FORBIDDEN_TEXT = ("acceptance-released",)

# S2: labels no workflow or tool keys on; DENIED_LABEL is a second barrier.
LABELS = frozenset({"accessibility", "bug", "documentation", "enhancement", "maintenance", "security"})
DENIED_LABEL = re.compile(r"^(acceptance|pipeline:|merge-hold|run-)", re.IGNORECASE)

# M4: gate and test workflows without write permissions, secrets beyond GITHUB_TOKEN or environments.
# ci.yml (code-quality: write) and codeql.yml (security-events: write) are excluded; a test re-checks
# this list against the workflow files.
RERUN_WORKFLOWS = frozenset(f".github/workflows/{name}.yml" for name in (
    "app-management-quality", "artifact-store-quality", "component-leaves", "entropy-keys", "nas-core",
    "native-display-input", "native-foundation", "native-hid-input", "native-hw-inventory", "native-power",
    "native-rtc", "native-smp", "native-system", "native-window-session", "native-xhci",
    "net-broker-quality", "net-tls-quality", "process-management", "resource-pressure", "signed-updates",
    "storage-resilience", "volume-acceptance", "windows-qemu-test-version"))
RERUN_EVENTS = frozenset({"pull_request", "merge_group"})
RERUN_PUSH_BRANCH = "main"
# Owner decision of 16 December 2026: at most one rerun per original failed run, so only attempt 1
# may be rerun; a failed rerun is a result to investigate, never a reason for another attempt.
MAX_RUN_ATTEMPT = 1

WRITE_LIMITS = ((3600, 30), (86400, 300))
READ_ACTIONS = {"actions": "read", "metadata": "read"}
ISSUES_WRITE = {"issues": "write", "metadata": "read"}
ACTIONS_WRITE = {"actions": "write", "metadata": "read"}
REQUEST_MAX_BYTES = 64 * 1024


class Plan:
    """A validated write: one method and path under minimal permissions."""

    def __init__(self, op: str, target: int, permissions: dict, method: str, path: str,
                 body: dict | None = None, run_id: int | None = None) -> None:
        self.op, self.target, self.permissions = op, target, permissions
        self.method, self.path, self.body, self.run_id = method, path, body, run_id


def _number(value) -> int:
    if type(value) is not int or not 0 < value < 10**12:
        raise gat.Fail("bad-number")
    return value


def check_comment(body) -> None:
    if not isinstance(body, str) or not body.startswith(MARKER):
        raise gat.Fail("comment-marker")
    try:
        size = len(body.encode("utf-8"))
    except UnicodeEncodeError as exc:
        raise gat.Fail("comment-encoding") from exc
    if size > COMMENT_MAX_BYTES:
        raise gat.Fail("comment-size")
    if MENTION.search(body):
        raise gat.Fail("comment-mention")
    if any(text in body.lower() for text in FORBIDDEN_TEXT):
        raise gat.Fail("comment-forbidden-text")
    if any(line.lstrip().startswith("/") for line in body.splitlines()):
        raise gat.Fail("comment-slash-command")


def check_label(name) -> str:
    if not isinstance(name, str) or name not in LABELS or DENIED_LABEL.match(name):
        raise gat.Fail("label-not-allowed")
    return name


def plan(request: dict) -> Plan:
    """Validate a write request. Unknown ops and fields have no code path."""
    op = request.get("op")
    base = f"/repos/{FULL_NAME}"
    if op == "comment":
        if set(request) != {"op", "number", "body"}:
            raise gat.Fail("bad-fields")
        number = _number(request["number"])
        check_comment(request["body"])
        return Plan(op, number, ISSUES_WRITE, "POST", f"{base}/issues/{number}/comments",
                    {"body": request["body"]})
    if op in ("label-add", "label-remove"):
        if set(request) != {"op", "number", "label"}:
            raise gat.Fail("bad-fields")
        number, label = _number(request["number"]), check_label(request["label"])
        if op == "label-add":
            return Plan(op, number, ISSUES_WRITE, "POST", f"{base}/issues/{number}/labels", {"labels": [label]})
        return Plan(op, number, ISSUES_WRITE, "DELETE",
                    f"{base}/issues/{number}/labels/{urllib.parse.quote(label, safe='')}")
    if op == "rerun-failed":
        if set(request) != {"op", "run_id"}:
            raise gat.Fail("bad-fields")
        run_id = _number(request["run_id"])
        return Plan(op, run_id, ACTIONS_WRITE, "POST", f"{base}/actions/runs/{run_id}/rerun-failed-jobs",
                    run_id=run_id)
    raise gat.Fail("unknown-op")


def check_run(run: dict) -> None:
    """M4: rerun only failed, allowlisted gate runs with a bounded attempt."""
    if run.get("repository", {}).get("full_name") != FULL_NAME:
        raise gat.Fail("rerun-repository")
    if run.get("status") != "completed" or run.get("conclusion") != "failure":
        raise gat.Fail("rerun-not-failed")
    if run.get("path") not in RERUN_WORKFLOWS:
        raise gat.Fail("rerun-workflow")
    event = run.get("event")
    if not (event in RERUN_EVENTS or (event == "push" and run.get("head_branch") == RERUN_PUSH_BRANCH)):
        raise gat.Fail("rerun-event")
    attempt = run.get("run_attempt")
    if type(attempt) is not int or not 1 <= attempt <= MAX_RUN_ATTEMPT:
        raise gat.Fail("rerun-attempt")


def root_owned_file(path: Path) -> bool:
    try:
        st = os.lstat(path)
    except FileNotFoundError:
        return False
    return stat.S_ISREG(st.st_mode) and st.st_uid == 0 and not st.st_mode & 0o022


def reviewed_run(run: dict, directory: Path = CONFIG_DIR) -> bool:
    """Bind the workflow review to the actual hosted run, including its attempt.

    The reviewer must inspect the workflow executed by this run, including the
    tested merge for PR events. A checkout or head SHA alone cannot establish
    that. No record is created by a client or by the installer.
    """
    path = directory / "reviewed-rerun"
    if not root_owned_file(path):
        return False
    expected = f"{run['id']} {run['run_attempt']} {run['event']} {run['head_sha']} {run['path']}\n"
    return path.read_bytes() == expected.encode("ascii")


def allowed_uids(path: Path = CLIENTS_PATH) -> frozenset[int]:
    if not root_owned_file(path):
        raise gat.Fail("clients-file")
    return frozenset(int(line) for line in path.read_text(encoding="ascii").split() if line.isdigit())


class Broker:
    def __init__(self, transport=gat.http, signer=gat.sign, now=time.time, key: Path = KEY_PATH,
                 client_id_path: Path = CLIENT_ID_PATH,
                 write_enabled=lambda: root_owned_file(WRITE_ENABLED_PATH), journal=print,
                 reviewed=reviewed_run) -> None:
        self.transport, self.signer, self.now = transport, signer, now
        self.key, self.client_id_path = key, client_id_path
        self.write_enabled, self.journal = write_enabled, journal
        self.reviewed = reviewed
        self.monitor: dict | None = None
        self.writes: collections.deque[float] = collections.deque()

    def _mint(self, permissions: dict) -> dict:
        gat.check_key(self.key)
        jwt = gat.app_jwt(gat.client_id({}, self.client_id_path), int(self.now()),
                          lambda data: self.signer(data, self.key))
        installation = gat.find_installation(jwt, self.transport)
        status, token = self.transport("POST", f"/app/installations/{installation}/access_tokens", jwt,
                                       {"repository_ids": [REPOSITORY_ID], "permissions": permissions})
        if status != 201 or not isinstance(token, dict) or "token" not in token:
            raise gat.Fail("token-request", f"HTTP {status}")
        try:
            token["epoch"] = gat.grant_expiry(token["token"], token.get("expires_at"), self.now())
        except gat.Fail as exc:
            # Never forward a malformed header value, even during cleanup.
            if gat.valid_grant(token["token"]) and not self._revoke(token["token"]):
                raise gat.Fail(f"{exc.code}-and-revoke-failed") from exc
            raise
        repos = token.get("repositories")
        if (token.get("permissions") != permissions or not isinstance(repos, list) or len(repos) != 1
                or not isinstance(repos[0], dict) or repos[0].get("id") != REPOSITORY_ID
                or repos[0].get("full_name") != FULL_NAME):
            if not self._revoke(token["token"]):
                raise gat.Fail("permission-mismatch-and-revoke-failed")
            raise gat.Fail("permission-mismatch")
        return token

    def _revoke(self, token: str) -> bool:
        try:
            status, _ = self.transport("DELETE", "/installation/token", token)
        except Exception:
            # Never include transport data in the result. A failed cleanup is a failed operation.
            status = 0
        return status == 204

    def monitor_token(self) -> dict:
        role = gat.ROLES["monitor"]
        if self.monitor is None or self.monitor["epoch"] - self.now() < gat.RENEW_MARGIN_SECONDS:
            token = self._mint(role)
            self.monitor = {"token": token["token"], "expires_at": token["expires_at"], "epoch": token["epoch"],
                            "generation": secrets.token_hex(16)}
        return {"token": self.monitor["token"], "expires_at": self.monitor["expires_at"], "permissions": role,
                "generation": self.monitor["generation"]}

    def _rate_ok(self) -> bool:
        now = self.now()
        while self.writes and now - self.writes[0] > WRITE_LIMITS[-1][0]:
            self.writes.popleft()
        return all(sum(1 for t in self.writes if now - t <= window) < limit for window, limit in WRITE_LIMITS)

    def write(self, step: Plan) -> dict:
        if not self.write_enabled():
            raise gat.Fail("write-roles-disabled")
        if not self._rate_ok():
            raise gat.Fail("rate-limited")
        if step.run_id is not None:
            reader = self._mint(READ_ACTIONS)
            try:
                status, run = self.transport("GET", f"/repos/{FULL_NAME}/actions/runs/{step.run_id}",
                                             reader["token"])
            except Exception:
                status, run = None, None
            finally:
                read_revoked = self._revoke(reader["token"])
            if status != 200 or not isinstance(run, dict):
                raise gat.Fail("rerun-lookup" if read_revoked else "rerun-lookup-and-revoke-failed")
            if not read_revoked:
                raise gat.Fail("revoke-failed")
            check_run(run)
            if (type(run.get("id")) is not int or run["id"] != step.run_id
                    or not isinstance(run.get("head_sha"), str)
                    or not re.fullmatch("[0-9a-f]{40}", run["head_sha"]) or not self.reviewed(run)):
                raise gat.Fail("rerun-unverified")
        token = self._mint(step.permissions)
        try:
            self.writes.append(self.now())
            status, _ = self.transport(step.method, step.path, token["token"], step.body)
        except Exception:
            # The request may have reached GitHub. Keep cleanup and delivery
            # outcomes distinct without exposing any transport details.
            status = None
        finally:
            revoked = self._revoke(token["token"])
        if type(status) is not int or not 100 <= status <= 599:
            raise gat.Fail("write-outcome-unknown" if revoked else "write-outcome-unknown-and-revoke-failed")
        return {"http": status, "revoked": revoked}

    def handle(self, request, uid: int, uids: frozenset[int]) -> dict:
        op = request.get("op") if isinstance(request, dict) else None
        known = ("status", "monitor-token", "comment", "label-add", "label-remove", "rerun-failed")
        entry = {"role": op if op in known else "unknown"}
        try:
            if uid not in uids:
                raise gat.Fail("peer-not-allowed")
            if not isinstance(op, str):
                raise gat.Fail("bad-request")
            if op == "monitor-token" and set(request) == {"op", "rejected_generation"}:
                # A delayed rejection must not evict a newer read-only grant.
                generation = request["rejected_generation"]
                if not isinstance(generation, str) or not re.fullmatch("[0-9a-f]{32}", generation):
                    raise gat.Fail("bad-fields")
                if self.monitor is not None and generation == self.monitor["generation"]:
                    self.monitor = None
                reply = {"ok": True}
            elif op in ("status", "monitor-token"):
                if set(request) != {"op"}:
                    raise gat.Fail("bad-fields")
                token = self.monitor_token()
                reply = ({"ok": True, "write_enabled": bool(self.write_enabled())} if op == "status"
                         else {"ok": True, **token})
            else:
                step = plan(request)
                result = self.write(step)
                reply = {"ok": 200 <= result["http"] < 300, "http": result["http"]}
                if not reply["ok"]:
                    reply["code"] = "http-error"
                if not result["revoked"]:
                    entry["result"] = "revoke-failed"
                    reply = {"ok": False, "code": "revoke-failed", "http": result["http"]}
            entry.setdefault("result", "ok" if reply["ok"] else "http-error")
        except gat.Fail as exc:
            entry["result"] = f"refused:{exc.code}"
            reply = {"ok": False, "code": exc.code}
        except Exception:
            # One request cannot disclose exception text or terminate the service.
            entry["result"] = "refused:internal-error"
            reply = {"ok": False, "code": "internal-error"}
        self.journal(json.dumps(entry, sort_keys=True), flush=True)
        return reply


def peer_uid(conn: socket.socket) -> int:
    creds = conn.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, struct.calcsize("3i"))
    return struct.unpack("3i", creds)[1]


def read_request(conn: socket.socket):
    raw = b""
    try:
        while not raw.endswith(b"\n") and len(raw) <= REQUEST_MAX_BYTES:
            chunk = conn.recv(4096)
            if not chunk:
                break
            raw += chunk
        return json.loads(raw) if len(raw) <= REQUEST_MAX_BYTES else None
    except (OSError, ValueError, RecursionError):
        return None


def serve(broker: Broker, path: Path = SOCKET_PATH) -> None:
    import grp
    gid = grp.getgrnam(CLIENT_GROUP).gr_gid
    os.chown(path.parent, -1, gid)  # RuntimeDirectory: the clients group may traverse, nobody else (M3)
    os.chmod(path.parent, 0o750)
    if path.exists():
        path.unlink()
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as server:
        server.bind(str(path))
        os.chown(path, -1, gid)
        os.chmod(path, 0o660)
        server.listen(8)
        while True:
            conn, _ = server.accept()
            with conn:
                conn.settimeout(10)
                uid = peer_uid(conn)
                try:
                    uids = allowed_uids()
                except (gat.Fail, OSError, ValueError):
                    uids = frozenset()
                reply = broker.handle(read_request(conn), uid, uids)
                try:
                    conn.sendall(json.dumps(reply).encode() + b"\n")
                except OSError:
                    # The operation was journaled. Close this peer without replaying it.
                    pass


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    if args == ["serve"]:
        serve(Broker())
        return 0
    if len(args) == 2 and args[0] == "request":
        try:
            reply = gat.broker_request(json.loads(args[1]))
        except (gat.Fail, ValueError) as exc:
            print(f"github_app_broker: {exc}", file=sys.stderr)
            return 2
        reply.pop("token", None)  # the client CLI never prints a token
        print(json.dumps(reply, sort_keys=True))
        return 0
    print("usage: github_app_broker.py serve | request '<json>'", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main())
