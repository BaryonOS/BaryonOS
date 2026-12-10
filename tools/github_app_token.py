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
  python3 -B tools/github_app_token.py exec --role monitor -- gh api graphql -f query=...
  python3 -B tools/github_app_token.py status --role monitor
"""

from __future__ import annotations

import argparse
import base64
import calendar
import contextlib
import fcntl
import json
import os
import socket
import stat
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

API = "https://api.github.com"
OWNER = "BaryonOS"
REPOSITORY = "BaryonOS"
KEY_PATH = Path.home() / ".config" / "github-apps" / "baryonos-monitor.pem"
CLIENT_ID_PATH = KEY_PATH.with_name("baryonos-monitor.client-id")
CLIENT_ID_ENV = "MONITOR_APP_CLIENT_ID"
RENEW_MARGIN_SECONDS = 600
# Key broker under a separate OS user (#494 c7587658686, B review c7587811356). When its socket
# exists, the monitor role takes its read-only token from the broker and never opens a key.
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


def http(method: str, path: str, bearer: str, body: dict | None = None) -> tuple[int, object]:
    """One GitHub API call. The bearer value stays in this process's request headers."""
    request = urllib.request.Request(API + path, method=method,
                                     data=None if body is None else json.dumps(body).encode())
    request.add_header("Authorization", f"Bearer {bearer}")
    request.add_header("Accept", "application/vnd.github+json")
    request.add_header("X-GitHub-Api-Version", "2022-11-28")
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            raw = response.read()
            return response.status, json.loads(raw) if raw else {}
    except urllib.error.HTTPError as exc:
        try:
            message = json.loads(exc.read() or b"{}").get("message", "")
        except ValueError:
            message = ""
        return exc.code, {"message": str(message)[:200]}
    except (urllib.error.URLError, TimeoutError, OSError) as exc:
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
    status, installs = transport("GET", "/app/installations", jwt)
    if status != 200 or not isinstance(installs, list):
        raise Fail("app-auth", f"installations HTTP {status}")
    match = [i for i in installs if i.get("account", {}).get("login") == OWNER]
    if len(match) != 1:
        raise Fail("installation-missing", OWNER)
    excess = sorted(name for name, level in match[0].get("permissions", {}).items()
                    if _LEVEL.get(level, 99) > _LEVEL.get(INSTALLATION_CEILING.get(name, ""), 0))
    if excess:
        raise Fail("installation-permissions-exceeded", ",".join(excess))
    return int(match[0]["id"])


def broker_request(request: dict, socket_path: Path = BROKER_SOCKET, timeout: float = 60) -> dict:
    """One JSON line to the key broker and one JSON line back; fails closed on any refusal."""
    raw = b""
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as conn:
        conn.settimeout(timeout)
        try:
            conn.connect(str(socket_path))
            conn.sendall(json.dumps(request).encode() + b"\n")
            while not raw.endswith(b"\n") and len(raw) < 65536:
                chunk = conn.recv(4096)
                if not chunk:
                    break
                raw += chunk
        except OSError as exc:
            raise Fail("broker-unreachable", type(exc).__name__) from exc
    try:
        reply = json.loads(raw)
    except ValueError as exc:
        raise Fail("broker-reply") from exc
    if not isinstance(reply, dict) or not reply.get("ok"):
        raise Fail("broker-refused", str(reply.get("code", "?")) if isinstance(reply, dict) else "?")
    return reply


class TokenSource:
    """Mints, caches and renews one role's installation token. Never puts the token in output."""

    def __init__(self, role: str, env: dict[str, str] | None = None, transport=http, signer=sign,
                 key: Path = KEY_PATH, now=time.time, broker: Path = BROKER_SOCKET,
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
        self.path = self.directory / f"{role}.json"

    def _discard(self) -> None:
        with contextlib.suppress(FileNotFoundError):
            self.path.unlink()

    def _cached(self) -> dict | None:
        if not self.path.exists():
            return None
        try:
            _check_private(self.path, 0o600, want_dir=False)
            data = json.loads(self.path.read_text(encoding="utf-8"))
        except (Fail, ValueError, OSError):
            self._discard()
            return None
        if data.get("permissions") != self.permissions:
            self._discard()
            return None
        if data.get("expires_epoch", 0) - self.now() < RENEW_MARGIN_SECONDS:
            return None
        return data

    def _from_broker(self) -> dict:
        if self.role != "monitor":
            raise Fail("broker-role", self.role)
        reply = self.broker_call({"op": "monitor-token"}, self.broker)
        token, expires = reply.get("token"), reply.get("expires_at", "")
        if not isinstance(token, str) or not token or reply.get("permissions") != self.permissions:
            raise Fail("permission-mismatch", "broker reply")
        epoch = calendar.timegm(time.strptime(expires, "%Y-%m-%dT%H:%M:%SZ"))
        return {"token": token, "expires_at": expires, "expires_epoch": epoch, "permissions": self.permissions}

    def _mint(self) -> dict:
        if self.broker.exists():
            return self._from_broker()
        check_key(self.key)
        jwt = app_jwt(client_id(self.env), int(self.now()), lambda data: self.signer(data, self.key))
        installation = find_installation(jwt, self.transport)
        status, token = self.transport("POST", f"/app/installations/{installation}/access_tokens", jwt,
                                       {"repositories": [REPOSITORY], "permissions": self.permissions})
        if status != 201 or "token" not in token:
            raise Fail("token-request", f"HTTP {status} {token.get('message', '')}")
        repos = [r.get("full_name") for r in token.get("repositories", [])]
        if token.get("permissions") != self.permissions or repos != [f"{OWNER}/{REPOSITORY}"]:
            raise Fail("permission-mismatch", f"granted {sorted(token.get('permissions', {}).items())}")
        expires = calendar.timegm(time.strptime(token["expires_at"], "%Y-%m-%dT%H:%M:%SZ"))
        return {"token": token["token"], "expires_at": token["expires_at"], "expires_epoch": expires,
                "permissions": token["permissions"]}

    def token(self) -> str:
        fd = os.open(self.directory / f"{self.role}.lock", os.O_WRONLY | os.O_CREAT, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            data = self._cached()
            if data is None:
                self._discard()
                data = self._mint()
                _write_private(self.path, data)
            return data["token"]

    def info(self) -> dict:
        """Non-secret view of the role's token after making sure it is fresh."""
        self.token()
        data = json.loads(self.path.read_text(encoding="utf-8"))
        return {"role": self.role, "expires_at": data["expires_at"], "permissions": data["permissions"]}

    def call(self, method: str, path: str, body: dict | None = None) -> tuple[int, object]:
        status, payload = self.transport(method, path, self.token(), body)
        message = payload.get("message", "") if isinstance(payload, dict) else ""
        if status == 401 or (status == 403 and "credential" in message.lower()):
            self._discard()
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


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Scoped GitHub App installation tokens; never prints a token.")
    sub = parser.add_subparsers(dest="command", required=True)
    run = sub.add_parser("exec", help="run a command with the role's token in its environment only")
    run.add_argument("--role", required=True)
    run.add_argument("argv", nargs=argparse.REMAINDER)
    show = sub.add_parser("status", help="print expiry, permissions and API budget (never the token)")
    show.add_argument("--role", required=True)
    args = parser.parse_args(argv)
    try:
        source = TokenSource(args.role)
        if args.command == "status":
            print(json.dumps({**source.info(), "budget": budget(source)}, sort_keys=True))
            return 0
        command = args.argv[1:] if args.argv[:1] == ["--"] else args.argv
        if not command:
            raise Fail("no-command")
        os.execvpe(command[0], command, child_env(source))
    except Fail as exc:
        print(f"github_app_token: {exc}", file=sys.stderr)
        return 2
    except OSError as exc:
        print(f"github_app_token: exec-failed: {type(exc).__name__}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
