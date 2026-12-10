"""Unit tests for the GitHub App token helper; temporary directories, fake transport and signer, no network."""

import base64
import contextlib
import io
import json
import os
import sys
import tempfile
from pathlib import Path
from unittest import TestCase, main, mock

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))
import github_app_token as gat  # noqa: E402

SECRET = "ghs_FAKEtokenFAKEtokenFAKEtoken0123456789"
NOW = 1_800_000_000
REAL_SOURCE = gat.TokenSource


def fake_signer(data, key):
    return b"signature"


class FakeGitHub:
    """Records calls; grants exactly what is requested unless told otherwise."""

    def __init__(self, grant=None, expires="2027-01-15T08:30:00Z", installs=None):
        self.grant = grant
        self.expires = expires
        self.installs = installs if installs is not None else [
            {"id": 7, "account": {"login": "BaryonOS"}, "permissions": dict(gat.INSTALLATION_CEILING)}]
        self.calls = []
        self.next_status = None

    def __call__(self, method, path, bearer, body=None):
        self.calls.append((method, path, bearer, body))
        if path == "/app/installations":
            return 200, self.installs
        if path.endswith("/access_tokens"):
            granted = self.grant if self.grant is not None else body["permissions"]
            return 201, {"token": SECRET, "expires_at": self.expires, "permissions": granted,
                         "repositories": [{"full_name": "BaryonOS/BaryonOS"}]}
        if self.next_status is not None:
            return self.next_status, {"message": "Bad credentials"}
        return 200, {"resources": {"core": {"limit": 15000, "used": 1, "remaining": 14999, "reset": 1},
                                   "graphql": {"limit": 10000, "used": 0, "remaining": 10000, "reset": 1}}}

    def mints(self):
        return sum(1 for call in self.calls if call[1].endswith("/access_tokens"))


class HelperTest(TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        root = Path(self.tmp.name)
        self.runtime = root / "run"
        self.runtime.mkdir(mode=0o700)
        keydir = root / "keys"
        keydir.mkdir(mode=0o700)
        self.key = keydir / "app.pem"
        self.key.write_text("not a real key")
        self.key.chmod(0o600)
        self.env = {"XDG_RUNTIME_DIR": str(self.runtime), gat.CLIENT_ID_ENV: "Iv1.test"}
        self.github = FakeGitHub()

    def tearDown(self):
        self.tmp.cleanup()

    def source(self, role="monitor", now=NOW):
        return REAL_SOURCE(role, env=self.env, transport=self.github, signer=fake_signer, key=self.key,
                               now=lambda: now, broker=self.runtime / "absent.sock")

    def broker_source(self, reply, role="monitor"):
        sock = self.runtime / "broker.sock"
        sock.touch()
        self.broker_calls = []

        def call(request, path):
            self.broker_calls.append((request, path))
            if isinstance(reply, Exception):
                raise reply
            return reply
        return REAL_SOURCE(role, env=self.env, transport=self.github, signer=fake_signer, key=self.key,
                               now=lambda: NOW, broker=sock, broker_call=call)

    def test_broker_supplies_monitor_token_without_key(self):
        self.key.unlink()
        reply = {"ok": True, "token": SECRET, "expires_at": "2027-01-15T08:30:00Z",
                 "permissions": dict(gat.ROLES["monitor"])}
        self.assertEqual(self.broker_source(reply).token(), SECRET)
        self.assertEqual(self.broker_calls[0][0], {"op": "monitor-token"})
        self.assertEqual(self.github.calls, [])

    def test_broker_reply_with_other_permissions_is_refused(self):
        reply = {"ok": True, "token": SECRET, "expires_at": "2027-01-15T08:30:00Z",
                 "permissions": {"issues": "write", "metadata": "read"}}
        with self.assertRaises(gat.Fail) as ctx:
            self.broker_source(reply).token()
        self.assertEqual(ctx.exception.code, "permission-mismatch")

    def test_broker_refusal_has_no_key_fallback(self):
        with self.assertRaises(gat.Fail) as ctx:
            self.broker_source(gat.Fail("broker-refused", "uid")).token()
        self.assertEqual(ctx.exception.code, "broker-refused")
        self.assertEqual(self.github.calls, [])

    def test_broker_request_fails_closed_without_socket(self):
        with self.assertRaises(gat.Fail) as ctx:
            gat.broker_request({"op": "status"}, self.runtime / "absent.sock", timeout=1)
        self.assertEqual(ctx.exception.code, "broker-unreachable")

    def test_unknown_role_is_refused(self):
        with self.assertRaises(gat.Fail) as ctx:
            self.source(role="admin")
        self.assertEqual(ctx.exception.code, "unknown-role")

    def test_roles_fit_installation_ceiling(self):
        for permissions in gat.ROLES.values():
            for name, level in permissions.items():
                self.assertIn(name, gat.INSTALLATION_CEILING)
                self.assertLessEqual(gat._LEVEL[level], gat._LEVEL[gat.INSTALLATION_CEILING[name]])

    def test_role_table_is_read_only(self):
        for role, permissions in gat.ROLES.items():
            self.assertEqual(set(permissions.values()), {"read"}, role)

    def test_missing_runtime_dir_fails_closed(self):
        for env in ({}, {"XDG_RUNTIME_DIR": str(self.runtime / "absent")}):
            with self.assertRaises(gat.Fail) as ctx:
                gat.TokenSource("monitor", env=env, transport=self.github, signer=fake_signer, key=self.key)
            self.assertEqual(ctx.exception.code, "no-runtime-dir")

    def test_key_permissions_are_enforced(self):
        self.key.chmod(0o644)
        with self.assertRaises(gat.Fail) as ctx:
            self.source().token()
        self.assertEqual(ctx.exception.code, "key-permissions")
        self.assertEqual(self.github.calls, [])

    def test_symlinked_key_is_refused(self):
        link = self.key.with_name("link.pem")
        link.symlink_to(self.key)
        with self.assertRaises(gat.Fail) as ctx:
            gat.check_key(link)
        self.assertEqual(ctx.exception.code, "key-permissions")

    def test_request_is_scoped_to_role_and_repository(self):
        self.assertEqual(self.source().token(), SECRET)
        body = self.github.calls[-1][3]
        self.assertEqual(body, {"repositories": ["BaryonOS"], "permissions": gat.ROLES["monitor"]})

    def test_jwt_carries_client_id_and_short_lifetime(self):
        self.source().token()
        jwt = self.github.calls[0][2]
        payload = json.loads(base64.urlsafe_b64decode(jwt.split(".")[1] + "=="))
        self.assertEqual(payload, {"iat": NOW - 60, "exp": NOW + 540, "iss": "Iv1.test"})

    def test_cache_is_private_and_reused(self):
        self.source().token()
        cached = self.runtime / "baryonos-github-app" / "monitor.json"
        self.assertEqual(cached.stat().st_mode & 0o777, 0o600)
        self.assertEqual((self.runtime / "baryonos-github-app").stat().st_mode & 0o777, 0o700)
        self.assertEqual((self.runtime / "baryonos-github-app" / "monitor.lock").stat().st_mode & 0o777, 0o600)
        self.source().token()
        self.assertEqual(self.github.mints(), 1)

    def test_token_near_expiry_is_renewed(self):
        self.github.expires = "2027-01-15T08:30:00Z"
        self.source().token()
        expiry = json.loads((self.runtime / "baryonos-github-app" / "monitor.json").read_text())["expires_epoch"]
        self.source(now=expiry - gat.RENEW_MARGIN_SECONDS + 1).token()
        self.assertEqual(self.github.mints(), 2)

    def test_permission_mismatch_fails_and_leaves_no_cache(self):
        self.github.grant = {**gat.ROLES["monitor"], "issues": "write"}
        with self.assertRaises(gat.Fail) as ctx:
            self.source().token()
        self.assertEqual(ctx.exception.code, "permission-mismatch")
        self.assertFalse((self.runtime / "baryonos-github-app" / "monitor.json").exists())
        self.assertNotIn(SECRET, str(ctx.exception))

    def test_tampered_cache_permissions_are_discarded(self):
        self.source().token()
        cached = self.runtime / "baryonos-github-app" / "monitor.json"
        data = json.loads(cached.read_text())
        data["permissions"] = {**data["permissions"], "contents": "write"}
        cached.write_text(json.dumps(data))
        self.source().token()
        self.assertEqual(self.github.mints(), 2)

    def test_auth_rejection_deletes_cache(self):
        source = self.source()
        source.token()
        self.github.next_status = 401
        with self.assertRaises(gat.Fail) as ctx:
            source.call("GET", "/rate_limit")
        self.assertEqual(ctx.exception.code, "auth-rejected")
        self.assertFalse(source.path.exists())

    def test_missing_installation_fails_closed(self):
        self.github.installs = [{"id": 9, "account": {"login": "Other"}}]
        with self.assertRaises(gat.Fail) as ctx:
            self.source().token()
        self.assertEqual(ctx.exception.code, "installation-missing")

    def test_installation_beyond_ceiling_fails_closed(self):
        for extra in ({"contents": "write"}, {"administration": "read"}, {"checks": "write"},
                      {"merge_queues": "write"}, {"security_events": "write"}, {"workflows": "write"}):
            self.github.installs[0]["permissions"] = {**gat.INSTALLATION_CEILING, **extra}
            with self.assertRaises(gat.Fail) as ctx:
                self.source().token()
            self.assertEqual(ctx.exception.code, "installation-permissions-exceeded")
        self.assertEqual(self.github.mints(), 0)

    def test_installation_below_ceiling_is_accepted(self):
        self.github.installs[0]["permissions"] = {name: "read" for name in gat.ROLES["monitor"]}
        self.assertEqual(self.source().token(), SECRET)

    def test_exec_refuses_write_roles(self):
        with mock.patch.dict(gat.ROLES, {"writer": {"metadata": "read", "issues": "write"}}):
            with self.assertRaises(gat.Fail) as ctx:
                gat.child_env(self.source(role="writer"), {})
        self.assertEqual(ctx.exception.code, "exec-write-role")

    def test_child_env_isolates_personal_login(self):
        base = {"GH_TOKEN": "personal", "GITHUB_TOKEN": "personal2", "PATH": "/bin"}
        env = gat.child_env(self.source(), base)
        self.assertEqual(env["GH_TOKEN"], SECRET)
        self.assertNotIn("GITHUB_TOKEN", env)
        self.assertTrue(env["GH_CONFIG_DIR"].startswith(str(self.runtime)))
        self.assertEqual(Path(env["GH_CONFIG_DIR"]).stat().st_mode & 0o777, 0o700)

    def test_exec_passes_token_by_environment_only(self):
        with mock.patch.object(gat, "TokenSource", lambda role: self.source(role)), \
                mock.patch.object(gat.os, "execvpe") as execvpe:
            gat.main(["exec", "--role", "monitor", "--", "gh", "api", "rate_limit"])
        file, argv, env = execvpe.call_args.args
        self.assertEqual((file, argv), ("gh", ["gh", "api", "rate_limit"]))
        self.assertNotIn(SECRET, " ".join(argv))
        self.assertEqual(env["GH_TOKEN"], SECRET)

    def test_status_never_prints_token(self):
        out, err = io.StringIO(), io.StringIO()
        with mock.patch.object(gat, "TokenSource", lambda role: self.source(role)), \
                contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            self.assertEqual(gat.main(["status", "--role", "monitor"]), 0)
        report = json.loads(out.getvalue())
        self.assertEqual(report["budget"]["core"]["limit"], 15000)
        self.assertNotIn(SECRET, out.getvalue() + err.getvalue())

    def test_failure_exits_non_zero_without_fallback(self):
        err = io.StringIO()
        with mock.patch.dict(os.environ, {"XDG_RUNTIME_DIR": ""}), contextlib.redirect_stderr(err), \
                mock.patch.object(gat.os, "execvpe") as execvpe:
            self.assertEqual(gat.main(["exec", "--role", "monitor", "--", "gh", "auth", "status"]), 2)
        execvpe.assert_not_called()
        self.assertIn("no-runtime-dir", err.getvalue())


if __name__ == "__main__":
    main()
