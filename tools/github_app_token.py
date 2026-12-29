#!/usr/bin/env python3
"""Scoped GitHub App installation tokens for local automation (ADR-GITHUB-APP-TOKENS-20261210).

The "BaryonOS Monitor" App gives local automation its own API budget instead of the
shared personal quota. Security invariants:

* Only an ``openssl`` subprocess opens the private key. The key must be a regular
  file with mode 0600 in a 0700 directory, owned by the current user.
* JWTs and tokens travel only in-process (urllib headers) or in a child process's
  environment. They never appear in argv, stdout, stderr or logs, and no command prints them.
* Each role requests a fixed, explicit permission set for this repository only. A
  token whose granted permissions differ from the request is refused.
* Tokens are cached only under ``$XDG_RUNTIME_DIR``, a per-user tmpfs; when it is
  unset, the helper fails closed. A cached token is deleted on a permission mismatch
  or an authentication failure.
* There is never a fallback to a personal token: every failure exits non-zero with a reason code.

Usage:
  python3 -B tools/github_app_token.py codeql-structure       # private, presence flags only
  python3 -B tools/github_app_token.py codeql-status NUMBER   # private, direct client only
  python3 -B tools/github_app_token.py exec --role monitor -- gh api graphql -f query=...
  python3 -B tools/github_app_token.py status --role monitor
  python3 -B tools/github_app_token.py verify --role monitor   # the App cannot bypass any ruleset (ADR item 6)
"""

from __future__ import annotations

import argparse
import base64
import calendar
import contextlib
import fcntl
import json
import os
import re
import socket
import stat
import subprocess
import sys
import time
import urllib.error
import urllib.request
from http.client import HTTPException
from pathlib import Path

API = "https://api.github.com"
OWNER = "BaryonOS"
REPOSITORY = "BaryonOS"
KEY_PATH = Path.home() / ".config" / "github-apps" / "baryonos-monitor.pem"
CLIENT_ID_PATH = KEY_PATH.with_name("baryonos-monitor.client-id")
CLIENT_ID_ENV = "MONITOR_APP_CLIENT_ID"
RENEW_MARGIN_SECONDS = 600
# Key broker under a separate OS user (#494 c7587658686, B review c7587811356). The installer
# creates the configuration directory before service startup. Until that first
# installation the CLI retains the #1090 monitor. Never infer mode from socket availability.
BROKER_CONFIG = Path("/etc/baryonos-ghapp")
BROKER_SOCKET = Path("/run/baryonos-ghapp/broker.sock")

# Highest permission set the installation may hold (verified on #494 c7586517669). More than this
# fails closed: a new write scope must be reviewed (B, #494 c7587133409 R3) before tokens are minted again.
INSTALLATION_CEILING: dict[str, str] = {
    "actions": "write",
    "checks": "read",
    "code_quality": "read",
    "contents": "read",
    "dependabot_alerts": "read",
    "issues": "write",
    "merge_queues": "read",
    "metadata": "read",
    "pull_requests": "write",
    "repository_projects": "read",
    "secret_scanning_alerts": "read",
    "security_events": "read",
    "statuses": "read",
}
_LEVEL = {"read": 1, "write": 2, "admin": 3}

# Fixed role table. Write roles are added only after B's GO (ADR-GITHUB-APP-TOKENS-20261210).
ROLES: dict[str, dict[str, str]] = {
    "monitor": {
        "actions": "read",
        "checks": "read",
        "contents": "read",
        "metadata": "read",
        "pull_requests": "read",
        "statuses": "read",
    },
}


# Separate from ROLES: exec, status and verify cannot request this grant.
_CODEQL_READ = {"metadata": "read", "security_events": "read"}


class Fail(Exception):
    """A fail-closed error with a stable reason ``code``. Its message never holds a secret."""

    def __init__(self, code: str, detail: str = "") -> None:
        super().__init__(f"{code}: {detail}" if detail else code)
        self.code = code


def _b64url(data: bytes) -> bytes:
    return base64.urlsafe_b64encode(data).rstrip(b"=")


def _check_private(path: Path, mode: int, want_dir: bool) -> None:
    try:
        st = os.lstat(path)
    except FileNotFoundError as exc:
        raise Fail("key-missing", path.name) from exc
    kind_ok = stat.S_ISDIR(st.st_mode) if want_dir else stat.S_ISREG(st.st_mode)
    if not kind_ok or st.st_uid != os.getuid() or stat.S_IMODE(st.st_mode) != mode:
        kind = "a directory" if want_dir else "a regular file"
        raise Fail("key-permissions", f"{path.name} must be {kind} with mode {mode:o} owned by the current user")


def check_key(key: Path = KEY_PATH) -> None:
    _check_private(key.parent, 0o700, want_dir=True)
    _check_private(key, 0o600, want_dir=False)


def client_id(env: dict[str, str] | None = None, path: Path = CLIENT_ID_PATH) -> str:
    value = (os.environ if env is None else env).get(CLIENT_ID_ENV, "").strip()
    if not value and path.exists():
        _check_private(path, 0o600, want_dir=False)
        value = path.read_text(encoding="ascii").strip()
    if not value:
        raise Fail("client-id-missing", f"set {CLIENT_ID_ENV} or create {path.name}")
    return value


def sign(signing_input: bytes, key: Path = KEY_PATH) -> bytes:
    """RS256 signature from openssl; only this subprocess opens the key."""
    try:
        done = subprocess.run(["openssl", "dgst", "-sha256", "-sign", str(key)], input=signing_input,
                              capture_output=True, check=False, timeout=30)
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise Fail("sign-failed", type(exc).__name__) from exc
    if done.returncode != 0 or not done.stdout:
        raise Fail("sign-failed", f"openssl exit {done.returncode}")
    return done.stdout


def app_jwt(cid: str, now: int, signer) -> str:
    head = _b64url(json.dumps({"alg": "RS256", "typ": "JWT"}, separators=(",", ":")).encode())
    body = _b64url(json.dumps({"iat": now - 60, "exp": now + 540, "iss": cid}, separators=(",", ":")).encode())
    signing_input = head + b"." + body
    return (signing_input + b"." + _b64url(signer(signing_input))).decode("ascii")


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    """The broker must receive the result of the original method and endpoint."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def http(method: str, path: str, bearer: str, body: dict | None = None, *,
         sarif: bool = False) -> tuple[int, object]:
    """One GitHub API call. The bearer value stays in this process's request headers."""
    request = urllib.request.Request(API + path, method=method,
                                     data=None if body is None else json.dumps(body).encode())
    request.add_header("Authorization", f"Bearer {bearer}")
    request.add_header("Accept", "application/sarif+json" if sarif else "application/vnd.github+json")
    request.add_header("X-GitHub-Api-Version", "2022-11-28")
    try:
        try:
            with urllib.request.build_opener(_NoRedirect()).open(request, timeout=30) as response:
                if sarif:
                    raw = response.read(32 * 1024**2 + 1)
                    if len(raw) > 32 * 1024**2:
                        raise Fail("analysis-too-large")
                else:
                    raw = response.read()
                try:
                    return response.status, json.loads(raw) if raw else {}
                except (ValueError, RecursionError) as exc:
                    raise Fail("invalid-json") from exc
        except urllib.error.HTTPError as exc:
            with exc:
                if 300 <= exc.code < 400 or sarif or path.startswith(f"/repos/{OWNER}/{REPOSITORY}/code-scanning/analyses"):
                    return exc.code, {}
                try:
                    payload = json.loads(exc.read() or b"{}")
                except (ValueError, RecursionError):
                    payload = {}
                message = payload.get("message", "") if isinstance(payload, dict) else ""
                return exc.code, {"message": str(message)[:200]}
    except (urllib.error.URLError, TimeoutError, OSError, HTTPException) as exc:
        raise Fail("network", type(exc).__name__) from exc


def cache_dir(env: dict[str, str] | None = None) -> Path:
    runtime = (os.environ if env is None else env).get("XDG_RUNTIME_DIR", "")
    if not runtime or not Path(runtime).is_dir():
        raise Fail("no-runtime-dir", "XDG_RUNTIME_DIR must be a per-user tmpfs; no disk fallback")
    directory = Path(runtime) / "baryonos-github-app"
    directory.mkdir(mode=0o700, exist_ok=True)
    _check_private(directory, 0o700, want_dir=True)
    return directory


def _write_private(path: Path, data: dict) -> None:
    tmp = path.with_suffix(".tmp")
    with contextlib.suppress(FileNotFoundError):
        tmp.unlink()
    fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as handle:
        json.dump(data, handle)
    os.replace(tmp, path)


def find_installation(jwt: str, transport) -> int:
    """The single installation on OWNER; fails closed above INSTALLATION_CEILING."""
    match = []
    seen = set()
    for page in range(1, 101):
        status, installs = transport("GET", f"/app/installations?per_page=100&page={page}", jwt)
        if status != 200 or not isinstance(installs, list) or len(installs) > 100:
            raise Fail("app-auth", f"installations HTTP {status}")
        for item in installs:
            if (not isinstance(item, dict) or type(item.get("id")) is not int or item["id"] <= 0
                    or item["id"] in seen or not isinstance(item.get("account"), dict)):
                raise Fail("installation-list")
            seen.add(item["id"])
            if item["account"].get("login") == OWNER:
                match.append(item)
        if len(installs) < 100:
            break
    else:
        raise Fail("installation-list")
    if len(match) != 1:
        raise Fail("installation-missing", OWNER)
    if not isinstance(match[0].get("permissions"), dict):
        raise Fail("installation-permissions")
    excess = sorted(name for name, level in match[0].get("permissions", {}).items()
                    if not isinstance(level, str)
                    or _LEVEL.get(level, 99) > _LEVEL.get(INSTALLATION_CEILING.get(name, ""), 0))
    if excess:
        raise Fail("installation-permissions-exceeded", ",".join(excess))
    return int(match[0]["id"])


def valid_grant(token) -> bool:
    return isinstance(token, str) and re.fullmatch(r"[!-~]+", token) is not None


def grant_expiry(token, expires, now: float) -> int:
    """Reject malformed or stale grants before caching or reporting readiness."""
    if not valid_grant(token):
        raise Fail("invalid-grant")
    fmt = "%Y-%m-%dT%H:%M:%SZ"
    try:
        stamp = time.strptime(expires, fmt)
        epoch = calendar.timegm(stamp)
        if time.strftime(fmt, time.gmtime(epoch)) != expires or epoch - now < RENEW_MARGIN_SECONDS:
            raise Fail("invalid-expiry")
    except (TypeError, ValueError, OverflowError, OSError) as exc:
        raise Fail("invalid-expiry") from exc
    return epoch


def monitor_socket(required: bool, config: Path = BROKER_CONFIG) -> Path | None:
    if required:
        return BROKER_SOCKET
    try:
        info = config.lstat()
    except FileNotFoundError:
        return None  # The unprovisioned #1090 client, with its own separate cache.
    except OSError as exc:
        raise Fail("broker-config") from exc
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != 0 or info.st_mode & 0o022:
        raise Fail("broker-config")
    return BROKER_SOCKET


def broker_request(request: dict, socket_path: Path = BROKER_SOCKET, timeout: float = 60) -> dict:
    """One JSON line to the key broker and one JSON line back; fails closed on any refusal."""
    raw = b""
    mutation = isinstance(request, dict) and request.get("op") in ("comment", "label-add", "label-remove", "rerun-failed")
    sending = False
    unknown = Fail("write-outcome-unknown", "do not retry automatically")
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as conn:
            conn.settimeout(timeout)
            conn.connect(str(socket_path))
            sending = True
            conn.sendall(json.dumps(request).encode() + b"\n")
            while not raw.endswith(b"\n") and len(raw) < 65536:
                chunk = conn.recv(4096)
                if not chunk:
                    break
                raw += chunk
    except OSError as exc:
        # Even a failed send can have delivered the request. Never replay it.
        if mutation and sending:
            raise unknown from exc
        raise Fail("broker-unreachable", type(exc).__name__) from exc
    malformed = unknown if mutation else Fail("broker-reply")
    if len(raw) > 65536 or not raw.endswith(b"\n"):
        raise malformed
    try:
        reply = json.loads(raw)
    except (ValueError, RecursionError) as exc:
        raise malformed from exc
    if not isinstance(reply, dict) or type(reply.get("ok")) is not bool:
        raise malformed
    status = reply.get("http")
    if not reply["ok"]:
        code = reply.get("code")
        if not isinstance(code, str) or not re.fullmatch("[a-z0-9-]{1,64}", code):
            raise malformed
        if code in ("write-outcome-unknown", "write-outcome-unknown-and-revoke-failed"):
            raise Fail(code, "do not retry automatically")
        if code in ("revoke-failed", "http-error") and type(status) is int and 100 <= status <= 599:
            raise Fail(code, f"operation HTTP {status}, do not retry automatically")
        raise Fail("broker-refused", code)
    if mutation:
        if type(status) is not int or not 200 <= status < 300:
            raise unknown
        return {"ok": True, "http": status}
    return reply


def _ordered_locations(result: dict) -> list:
    """Keep only ordered [Rust file, line] pairs, nested by code flow and thread."""
    def items(node, field):
        values = node.get(field) if isinstance(node, dict) else None
        if not isinstance(values, list) or not values:
            raise Fail("analysis-locations")
        return values

    flows = []
    remaining = 1024
    for flow in items(result, "codeFlows"):
        threads = []
        for thread in items(flow, "threadFlows"):
            positions = []
            for step in items(thread, "locations"):
                remaining -= 1
                try:
                    location = step["location"]["physicalLocation"]
                    path = location["artifactLocation"]["uri"]
                    line = location["region"]["startLine"]
                except (KeyError, TypeError):
                    raise Fail("analysis-locations") from None
                if (remaining < 0 or not isinstance(path, str) or len(path) > 256
                        or not re.fullmatch(r"(?:boot|crates|sdk)/(?:[A-Za-z0-9_-]+/)*[A-Za-z0-9_-]+[.]rs", path)
                        or type(line) is not int or not 1 <= line <= 2**31 - 1):
                    raise Fail("analysis-locations")
                positions.append([path, line])
            threads.append(positions)
        flows.append(threads)
    return flows


class TokenSource:
    """Mints, caches and renews one role's installation token. Never puts the token in output."""

    def __init__(self, role: str, env: dict[str, str] | None = None, transport=http, signer=sign,
                 key: Path = KEY_PATH, now=time.time, broker: Path | None = BROKER_SOCKET,
                 broker_call=None) -> None:
        if role not in ROLES:
            raise Fail("unknown-role", role)
        self.role = role
        self.permissions = ROLES[role]
        self.env = env
        self.transport = transport
        self.signer = signer
        self.key = key
        self.now = now
        self.broker = broker
        self.broker_call = broker_call or broker_request
        self.directory = cache_dir(env)
        self.path = self.directory / (f"{role}.json" if broker is None else f"{role}-broker.json")
        self.generation = None

    def _discard(self) -> None:
        with contextlib.suppress(FileNotFoundError):
            self.path.unlink()

    def _cached(self) -> dict | None:
        if not self.path.exists():
            return None
        try:
            _check_private(self.path, 0o600, want_dir=False)
            data = json.loads(self.path.read_text(encoding="utf-8"))
        except (Fail, ValueError, RecursionError, OSError):
            self._discard()
            return None
        if not isinstance(data, dict) or data.get("permissions") != self.permissions:
            self._discard()
            return None
        try:
            expires = grant_expiry(data.get("token"), data.get("expires_at"), self.now())
        except Fail:
            return None
        if expires != data.get("expires_epoch"):
            return None
        return data

    def _from_broker(self) -> dict:
        if self.role != "monitor":
            raise Fail("broker-role", self.role)
        reply = self.broker_call({"op": "monitor-token"}, self.broker)
        token, expires = reply.get("token"), reply.get("expires_at", "")
        if not isinstance(token, str) or not token or reply.get("permissions") != self.permissions:
            raise Fail("permission-mismatch", "broker reply")
        epoch = grant_expiry(token, expires, self.now())
        generation = reply.get("generation")
        if not isinstance(generation, str) or not re.fullmatch("[0-9a-f]{32}", generation):
            raise Fail("broker-reply")
        return {"token": token, "expires_at": expires, "expires_epoch": epoch,
                "permissions": self.permissions, "generation": generation}

    def _request_grant(self, *, codeql: bool = False) -> dict:
        permissions = _CODEQL_READ if codeql else self.permissions
        if self.broker is not None:
            raise Fail("broker-required")
        check_key(self.key)
        jwt = app_jwt(client_id(self.env), int(self.now()), lambda data: self.signer(data, self.key))
        installation = find_installation(jwt, self.transport)
        status, token = self.transport("POST", f"/app/installations/{installation}/access_tokens", jwt,
                                       {"repositories": [REPOSITORY], "permissions": permissions})
        if status != 201 or not isinstance(token, dict) or "token" not in token:
            raise Fail("token-request", f"HTTP {status}")
        return token

    def _validated_grant(self, token: dict, permissions: dict) -> dict:
        repos = token.get("repositories")
        if (token.get("permissions") != permissions or not isinstance(repos, list) or len(repos) != 1
                or not isinstance(repos[0], dict) or repos[0].get("full_name") != f"{OWNER}/{REPOSITORY}"):
            raise Fail("permission-mismatch")
        expires = grant_expiry(token["token"], token.get("expires_at"), self.now())
        return {"token": token["token"], "expires_at": token["expires_at"], "expires_epoch": expires,
                "permissions": token["permissions"]}

    def _mint(self) -> dict:
        return self._validated_grant(self._request_grant(), self.permissions)

    def codeql_status(self, number: int) -> dict:
        """One private main-branch status. No alert payload or grant enters the monitor cache."""
        if type(number) is not int or number <= 0 or self.broker is not None or os.environ.get("GITHUB_ACTIONS"):
            raise Fail("bad-request")
        # As with the direct key, the local operator is trusted. Never publish the approved
        # numbers in the repository. The operator removes the temporary list after the review.
        approval = self.directory / "reviewed-codeql"
        _check_private(approval, 0o600, want_dir=False)
        with approval.open("rb") as handle:
            raw = handle.read(89)
        numbers = raw.splitlines()
        if (len(raw) > 88 or not 1 <= len(numbers) <= 8 or len(set(numbers)) != len(numbers)
                or any(not re.fullmatch(rb"[1-9][0-9]{0,9}", item) for item in numbers)
                or str(number).encode("ascii") not in numbers):
            raise Fail("alert-not-approved")
        with self._private_codeql() as token:
            path = f"/repos/{OWNER}/{REPOSITORY}/code-scanning/alerts/{number}"
            status, alert = self.transport("GET", path, token)
            if status != 200 or not isinstance(alert, dict):
                raise Fail("codeql-status", f"HTTP {status}")
            instance = alert.get("most_recent_instance")
            tool = alert.get("tool")
            if (type(alert.get("number")) is not int or alert["number"] != number
                    or alert.get("state") not in ("open", "fixed", "dismissed")
                    or not isinstance(tool, dict) or tool.get("name") != "CodeQL"
                    or not isinstance(instance, dict) or instance.get("ref") != "refs/heads/main"
                    or not isinstance(instance.get("commit_sha"), str)
                    or not re.fullmatch("[0-9a-f]{40}", instance["commit_sha"])):
                raise Fail("codeql-response")
            # Route existing Rust findings privately. Never copy descriptions, messages or snippets.
            location, rule = instance.get("location"), alert.get("rule")
            if not isinstance(location, dict) or not isinstance(rule, dict):
                raise Fail("codeql-response")
            path, line, rule_id = location.get("path"), location.get("start_line"), rule.get("id")
            if (not isinstance(path, str) or len(path) > 256
                    or not re.fullmatch(r"(?:boot|crates|sdk)/(?:[A-Za-z0-9_-]+/)*[A-Za-z0-9_-]+[.]rs", path)
                    or type(line) is not int or line <= 0
                    or not isinstance(rule_id, str) or not re.fullmatch(r"rust/[a-z0-9-]{1,100}", rule_id)):
                raise Fail("codeql-response")
            return {"number": number, "state": alert["state"], "ref": instance["ref"],
                    "commit_sha": instance["commit_sha"], "path": path, "start_line": line, "rule_id": rule_id}

    def codeql_structure(self, *, locations: bool = False) -> dict:
        """A separate approval pins one previously reviewed main SHA and exactly three approved numbers."""
        if self.broker is not None or os.environ.get("GITHUB_ACTIONS"):
            raise Fail("private-direct-only")
        approval = self.directory / ("reviewed-codeql-locations" if locations else "reviewed-codeql-structure")
        _check_private(approval, 0o600, want_dir=False)
        with approval.open("rb") as handle:
            raw = handle.read(75)
        lines = raw.splitlines()
        if (len(raw) > 74 or len(lines) != 4 or not re.fullmatch(rb"[0-9a-f]{40}", lines[0])
                or any(not re.fullmatch(rb"[1-9][0-9]{0,9}", n) for n in lines[1:])
                or len(set(lines[1:])) != len(lines) - 1):
            raise Fail("analysis-not-approved")
        sha = lines[0].decode("ascii")
        approved = {n.decode("ascii") for n in lines[1:]}
        root = f"/repos/{OWNER}/{REPOSITORY}/code-scanning/analyses"
        with self._private_codeql() as token:
            status, rows = self.transport("GET", root + "?tool_name=CodeQL&ref=refs%2Fheads%2Fmain&per_page=100", token)
            if status != 200 or not isinstance(rows, list):
                raise Fail("analysis-list", f"HTTP {status}")
            matches = [row for row in rows if isinstance(row, dict) and row.get("commit_sha") == sha
                       and row.get("ref") == "refs/heads/main" and row.get("category") == "/language:rust"
                       and isinstance(row.get("tool"), dict) and row["tool"].get("name") == "CodeQL"]
            if (len(matches) != 1 or matches[0].get("error") != ""
                    or type(matches[0].get("id")) is not int or matches[0]["id"] <= 0):
                raise Fail("analysis-unavailable")
            status, data = self.transport("GET", f"{root}/{matches[0]['id']}", token, sarif=True)
            if status != 200 or not isinstance(data, dict) or not isinstance(data.get("runs"), list):
                raise Fail("analysis-response", f"HTTP {status}")
            records = {}
            for run in data["runs"]:
                if not isinstance(run, dict) or not isinstance(run.get("results"), list):
                    raise Fail("analysis-response")
                for result in run["results"]:
                    props = result.get("properties") if isinstance(result, dict) else None
                    number = props.get("github/alertNumber") if isinstance(props, dict) else None
                    if type(number) not in (int, str) or str(number) not in approved:
                        continue
                    key = str(number)
                    if key in records:
                        raise Fail("analysis-ambiguous")
                    if locations:
                        records[key] = _ordered_locations(result)
                        continue
                    records[key] = {}
                    for field in ("codeFlows", "relatedLocations"):
                        items = result.get(field, [])
                        if not isinstance(items, list) or not all(isinstance(item, dict) for item in items):
                            raise Fail("analysis-response")
                        records[key][field] = bool(items)
            if records.keys() != approved:
                raise Fail("analysis-incomplete")
            return records

    @contextlib.contextmanager
    def _private_codeql(self):
        grant = self._request_grant(codeql=True)
        token = grant["token"]
        if not valid_grant(token):
            raise Fail("invalid-grant")
        failure = None
        try:
            self._validated_grant(grant, _CODEQL_READ)
            yield token
        except Fail as exc:
            failure = exc.code
            raise
        finally:
            # A failed cleanup takes precedence. Keep only the original safe reason code.
            try:
                revoked, _ = self.transport("DELETE", "/installation/token", token)
            except Exception:
                # As in the broker, never expose transport details on cleanup failure.
                revoked = None
            if revoked != 204:
                raise Fail("revoke-failed", failure or "no result released")

    def _grant(self) -> dict:
        if self.broker is not None:
            # The broker owns the only cache for this mode, entirely in memory.
            return self._from_broker()
        fd = os.open(self.directory / f"{self.role}.lock", os.O_WRONLY | os.O_CREAT, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            data = self._cached()
            if data is None:
                self._discard()
                data = self._mint()
                _write_private(self.path, data)
            return data

    def token(self) -> str:
        data = self._grant()
        self.generation = data.get("generation")
        return data["token"]

    def info(self) -> dict:
        """Non-secret view of the role's token after making sure it is fresh."""
        data = self._grant()
        return {"role": self.role, "expires_at": data["expires_at"], "permissions": data["permissions"]}

    def reject_cached_grant(self) -> None:
        """Invalidate the grant used by this client without replaying the operation."""
        if self.broker is None:
            self._discard()
        elif self.generation:
            self.broker_call({"op": "monitor-token", "rejected_generation": self.generation}, self.broker)

    def call(self, method: str, path: str, body: dict | None = None) -> tuple[int, object]:
        status, payload = self.transport(method, path, self.token(), body)
        message = payload.get("message", "") if isinstance(payload, dict) else ""
        if status == 401 or (status == 403 and "credential" in message.lower()):
            self.reject_cached_grant()
            raise Fail("auth-rejected", f"HTTP {status}")
        return status, payload


def child_env(source: TokenSource, base: dict[str, str] | None = None) -> dict[str, str]:
    """Environment for one child process: only the App token, with no reach to a stored personal login.

    Only read-only roles may hand a token to a child: a child can call any endpoint its token
    allows, so write actions must be helper subcommands instead (B review, #494 c7587133409 R1).
    """
    if any(level != "read" for level in source.permissions.values()):
        raise Fail("exec-write-role", source.role)
    env = dict(os.environ if base is None else base)
    for name in ("GH_TOKEN", "GITHUB_TOKEN", "GH_ENTERPRISE_TOKEN", "GITHUB_ENTERPRISE_TOKEN"):
        env.pop(name, None)
    config = source.directory / "gh-config"
    config.mkdir(mode=0o700, exist_ok=True)
    env["GH_CONFIG_DIR"] = str(config)
    env["GH_PROMPT_DISABLED"] = "1"
    env["GH_TOKEN"] = source.token()
    return env


def budget(source: TokenSource) -> dict:
    status, payload = source.call("GET", "/rate_limit")
    if status != 200 or not isinstance(payload, dict):
        raise Fail("rate-limit", f"HTTP {status}")
    resources = payload.get("resources", {})
    return {name: {key: resources.get(name, {}).get(key) for key in ("limit", "used", "remaining", "reset")}
            for name in ("core", "graphql")}


def verify_rulesets(source: TokenSource) -> dict:
    """Ruleset count and ids the App could bypass (ADR item 6); fails closed when any ruleset is unreadable."""
    base = f"/repos/{OWNER}/{REPOSITORY}/rulesets"

    def listing() -> list[int]:
        ids: list[int] = []
        for page in range(1, 101):
            status, items = source.call("GET", f"{base}?per_page=100&page={page}")
            if status != 200 or not isinstance(items, list) or len(items) > 100:
                raise Fail("ruleset-unreadable", f"list HTTP {status}")
            for item in items:
                if (not isinstance(item, dict) or type(item.get("id")) is not int or item["id"] <= 0
                        or item["id"] in ids):
                    raise Fail("ruleset-unreadable", "list entry")
                ids.append(item["id"])
            if len(items) < 100:
                return ids
        raise Fail("ruleset-unreadable", "list too long")

    ids = listing()
    if not ids:
        raise Fail("ruleset-none")
    bypassable = []
    for ruleset_id in ids:
        status, ruleset = source.call("GET", f"{base}/{ruleset_id}")
        # A read-only token never sees bypass_actors; GitHub reports the caller's own bypass status instead.
        mode = ruleset.get("current_user_can_bypass") if isinstance(ruleset, dict) else None
        if status != 200 or mode not in ("never", "always", "pull_requests_only", "exempt") \
                or ruleset.get("id") != ruleset_id:
            raise Fail("ruleset-unreadable", f"ruleset {ruleset_id} HTTP {status}")
        if mode != "never" or ruleset.get("bypass_actors"):
            bypassable.append(ruleset_id)
    # Page-number listing shifts when a ruleset is added or removed mid-walk and can skip one, so a second
    # walk must return the same set or nothing is claimed.
    if sorted(listing()) != sorted(ids):
        raise Fail("ruleset-unreadable", "list changed during verify")
    return {"rulesets": len(ids), "bypassable_ruleset_ids": bypassable}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Scoped GitHub App installation tokens; never prints a token.")
    parser.add_argument("--broker", action="store_true", help="require the broker even before installation")
    sub = parser.add_subparsers(dest="command", required=True)
    run = sub.add_parser("exec", help="run a command with the role's token in its environment only")
    run.add_argument("--role", required=True)
    run.add_argument("argv", nargs=argparse.REMAINDER)
    show = sub.add_parser("status", help="print expiry, permissions and API budget (never the token)")
    show.add_argument("--role", required=True)
    check = sub.add_parser("verify", help="fail unless every repository ruleset is readable and the App cannot bypass it")
    check.add_argument("--role", required=True)
    scan = sub.add_parser("codeql-status", help="private status of one known CodeQL alert on main")
    scan.add_argument("number")
    structure = sub.add_parser("codeql-structure", help="private presence flags for a reviewed main analysis")
    structure.add_argument("--locations", action="store_true", help="separately approved ordered file and line pairs")
    args = parser.parse_args(argv)
    try:
        broker = monitor_socket(args.broker)
        if args.command in ("codeql-status", "codeql-structure"):
            if broker is not None or os.environ.get("GITHUB_ACTIONS"):
                raise Fail("private-direct-only")
            if args.command == "codeql-structure":
                source = TokenSource("monitor", broker=broker)
                print(json.dumps(source.codeql_structure(locations=args.locations), sort_keys=True))
                return 0
            if not re.fullmatch("[1-9][0-9]{0,9}", args.number):
                raise Fail("bad-number")
            source = TokenSource("monitor", broker=broker)
            print(json.dumps(source.codeql_status(int(args.number)), sort_keys=True))
            return 0
        source = TokenSource(args.role, broker=broker)
        if args.command == "status":
            print(json.dumps({**source.info(), "budget": budget(source)}, sort_keys=True))
            return 0
        if args.command == "verify":
            report = verify_rulesets(source)
            print(json.dumps(report, sort_keys=True))
            if report["bypassable_ruleset_ids"]:
                raise Fail("ruleset-bypassable", ",".join(map(str, report["bypassable_ruleset_ids"])))
            return 0
        command = args.argv[1:] if args.argv[:1] == ["--"] else args.argv
        if not command:
            raise Fail("no-command")
        # A child exposes only its exit status. Never inspect its output or
        # replay the command, even when the failure might be unrelated to auth.
        status = subprocess.run(command, env=child_env(source), check=False).returncode
        if status:
            try:
                source.reject_cached_grant()
            except (Fail, OSError):
                print("github_app_token: cache-invalidation-failed", file=sys.stderr)
        return status if status >= 0 else 128 - status
    except Fail as exc:
        print(f"github_app_token: {exc}", file=sys.stderr)
        return 2
    except OSError as exc:
        print(f"github_app_token: exec-failed: {type(exc).__name__}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
