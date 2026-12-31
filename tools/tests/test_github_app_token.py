"""Unit tests for the GitHub App token helper; temporary directories, fake transport and signer, no network."""

import base64
import contextlib
import http.client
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
        if path.startswith("/app/installations?"):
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
                               now=lambda: now, broker=None)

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
        reply = {"ok": True, "token": SECRET, "generation": "a" * 32, "expires_at": "2027-01-15T08:30:00Z",
                 "permissions": dict(gat.ROLES["monitor"])}
        self.assertEqual(self.broker_source(reply).token(), SECRET)
        self.assertEqual(self.broker_calls[0][0], {"op": "monitor-token"})
        self.assertEqual(self.github.calls, [])

    def test_broker_reply_with_other_permissions_is_refused(self):
        reply = {"ok": True, "token": SECRET, "generation": "a" * 32, "expires_at": "2027-01-15T08:30:00Z",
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
        self.github.expires = "2027-01-15T09:30:00Z"
        self.source(now=expiry - gat.RENEW_MARGIN_SECONDS + 1).token()
        self.assertEqual(self.github.mints(), 2)
        refreshed = json.loads((self.runtime / "baryonos-github-app" / "monitor.json").read_text())
        self.assertEqual(refreshed["expires_epoch"], expiry + 3600)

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

    def test_monitor_rollout_is_independent_of_socket_availability(self):
        config = self.runtime / "config"
        self.assertIsNone(gat.monitor_socket(False, config))
        self.assertEqual(gat.monitor_socket(True, config), gat.BROKER_SOCKET)
        config.mkdir()
        with mock.patch.object(Path, "lstat", return_value=mock.Mock(st_mode=0o40755, st_uid=0)):
            self.assertEqual(gat.monitor_socket(False, config), gat.BROKER_SOCKET)
        with mock.patch.object(Path, "lstat", side_effect=PermissionError()):
            with self.assertRaises(gat.Fail):
                gat.monitor_socket(False, config)
        config.chmod(0o777)
        with self.assertRaises(gat.Fail):
            gat.monitor_socket(False, config)

    def test_incomplete_http_error_body_has_a_bounded_failure(self):
        for fault in (http.client.IncompleteRead(SECRET.encode()), OSError(SECRET)):
            with mock.patch.object(gat.urllib.request, "build_opener") as build:
                error = gat.urllib.error.HTTPError(gat.API, 403, SECRET, {}, io.BytesIO())
                error.read = mock.Mock(side_effect=fault)
                build.return_value.open.side_effect = error
                with self.assertRaises(gat.Fail) as failure:
                    gat.http("GET", "/fixture", SECRET)
                self.assertEqual(failure.exception.code, "network")
                self.assertNotIn(SECRET, str(failure.exception))

    def test_malformed_success_response_has_a_bounded_failure(self):
        for raw in (SECRET.encode(), b"\xff"):
            with mock.patch.object(gat.urllib.request, "build_opener") as build:
                response = build.return_value.open.return_value.__enter__.return_value
                response.status = 200
                response.read.return_value = raw
                with self.assertRaises(gat.Fail) as error:
                    gat.http("GET", "/fixture", SECRET)
                self.assertEqual(error.exception.code, "invalid-json")
                self.assertNotIn(SECRET, str(error.exception))

    def test_json_decoder_recursion_failure_has_a_bounded_failure(self):
        with mock.patch.object(gat.urllib.request, "build_opener") as build, \
                mock.patch.object(gat.json, "loads", side_effect=RecursionError(SECRET)):
            build.return_value.open.return_value.__enter__.return_value.read.return_value = b"[]"
            with self.assertRaises(gat.Fail) as error:
                gat.http("GET", "/fixture", SECRET)
        self.assertEqual(error.exception.code, "invalid-json")
        self.assertNotIn(SECRET, str(error.exception))

    def test_invalid_direct_grants_are_never_cached(self):
        for field, value, code in (("expires_at", None, "invalid-expiry"),
                                   ("expires_at", "invalid", "invalid-expiry"),
                                   ("expires_at", "2027-01-15T08:09:59Z", "invalid-expiry"),
                                   ("token", "", "invalid-grant"),
                                   ("permissions", None, "permission-mismatch"),
                                   ("repositories", [None], "permission-mismatch")):
            def transport(*args):
                status, payload = self.github(*args)
                if status == 201:
                    if value is None:
                        del payload[field]
                    else:
                        payload[field] = value
                return status, payload

            with self.subTest(field=field, value=value):
                source = self.source()
                source.transport = transport
                with self.assertRaises(gat.Fail) as error:
                    source.token()
                self.assertEqual(error.exception.code, code)
                self.assertFalse(source.path.exists())
                self.assertNotIn(SECRET, str(error.exception))

    def test_http_does_not_follow_redirects_or_change_method(self):
        for method in ("GET", "POST", "DELETE"):
            for status in (301, 302, 303, 307, 308):
                with self.subTest(method=method, status=status), \
                        mock.patch.object(gat.urllib.request.HTTPSHandler, "https_open") as send:
                    response = mock.Mock(code=status, status=status, msg="redirect", closed=False)
                    response.info.return_value = {"location": "https://example.invalid/elsewhere"}
                    response.read.return_value = b"{}"
                    send.side_effect = [response, AssertionError("unexpected second request")]
                    self.assertEqual(gat.http(method, "/fixture", SECRET), (status, {}))
                    send.assert_called_once()
                    self.assertEqual(send.call_args.args[0].get_method(), method)

    def test_client_reports_uncertain_delivery_without_replay(self):
        for stage, response, code in (
                ("connect", TimeoutError(SECRET), "broker-unreachable"),
                ("sendall", TimeoutError(SECRET), "write-outcome-unknown"),
                ("recv", TimeoutError(SECRET), "write-outcome-unknown"),
                ("recv", b"", "write-outcome-unknown"),
                ("recv", b'{"ok":true,"http":201}', "write-outcome-unknown"),
                ("recv", b'{"ok":true}\n', "write-outcome-unknown"),
                ("recv", b'{"ok":true,"http":403}\n', "write-outcome-unknown"),
                ("recv", b'{"ok":false,"code":"write-outcome-unknown-and-revoke-failed"}\n',
                 "write-outcome-unknown-and-revoke-failed")):
            with self.subTest(stage=stage, code=code), mock.patch.object(gat.socket, "socket") as socket:
                channel = socket.return_value.__enter__.return_value
                getattr(channel, stage).side_effect = [response, b""]
                with self.assertRaises(gat.Fail) as error:
                    gat.broker_request({"op": "comment"}, self.runtime / "fixture")
                self.assertEqual(error.exception.code, code)
                self.assertNotIn(SECRET, str(error.exception))
                self.assertEqual(channel.sendall.call_count, int(stage != "connect"))

    def test_client_reports_rejected_http_operation(self):
        with mock.patch.object(gat.socket, "socket") as socket:
            channel = socket.return_value.__enter__.return_value
            channel.recv.return_value = b'{"ok":false,"code":"http-error","http":403}\n'
            with self.assertRaises(gat.Fail) as error:
                gat.broker_request({"op": "label-add"}, self.runtime / "fixture")
            self.assertEqual(error.exception.code, "http-error")
            self.assertIn("HTTP 403", str(error.exception))

    def test_client_retains_success_status_if_cleanup_failed(self):
        with mock.patch.object(gat.socket, "socket") as socket:
            channel = socket.return_value.__enter__.return_value
            channel.recv.return_value = b'{"ok":false,"code":"revoke-failed","http":201}\n'
            with self.assertRaises(gat.Fail) as error:
                gat.broker_request({"op": "label-add"}, self.runtime / "fixture")
            self.assertEqual(error.exception.code, "revoke-failed")
            self.assertIn("HTTP 201", str(error.exception))
            self.assertEqual(channel.sendall.call_count, 1)

    def test_absent_socket_never_falls_back_to_private_key(self):
        source = REAL_SOURCE("monitor", env=self.env, transport=self.github, signer=fake_signer,
                             key=self.key, broker=self.runtime / "absent.sock")
        with self.assertRaises(gat.Fail) as ctx:
            source.token()
        self.assertEqual(ctx.exception.code, "broker-unreachable")
        self.assertEqual(self.github.calls, [])

    def test_broker_token_never_uses_client_cache(self):
        source = self.broker_source({"ok": True, "token": SECRET, "generation": "a" * 32,
                                     "expires_at": "2027-01-15T08:30:00Z",
                                     "permissions": dict(gat.ROLES["monitor"])})
        with mock.patch.object(gat, "_write_private", side_effect=AssertionError):
            self.assertEqual(source.token(), SECRET)
            self.assertNotIn(SECRET, str(source.info()))
        self.assertEqual(list(source.directory.iterdir()), [])
        self.assertEqual(len(self.broker_calls), 2)

    def test_rejected_broker_token_invalidates_generation(self):
        source = self.broker_source({"ok": True, "token": SECRET, "generation": "a" * 32,
                                     "expires_at": "2027-01-15T08:30:00Z",
                                     "permissions": dict(gat.ROLES["monitor"])})
        source.token()
        self.github.next_status = 401
        with self.assertRaises(gat.Fail) as ctx:
            source.call("GET", "/rate_limit")
        self.assertEqual(ctx.exception.code, "auth-rejected")
        self.assertFalse(source.path.exists())
        self.assertEqual(self.broker_calls[-1][0], {"op": "monitor-token", "rejected_generation": "a" * 32})

    def test_complete_installation_listing_required(self):
        other = [{"id": n, "account": {"login": "Other"}} for n in range(10, 110)]
        wanted = self.github.installs
        for pages in ([other, wanted], [other[:-1] + wanted, wanted], [other, None]):
            def transport(method, path, jwt):
                page = int(path.rsplit("=", 1)[1])
                return 200, pages[page - 1]
            if pages[0] == other and pages[1] == wanted:
                self.assertEqual(gat.find_installation("fixture", transport), 7)
            else:
                with self.assertRaises(gat.Fail):
                    gat.find_installation("fixture", transport)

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
        with mock.patch.object(gat, "TokenSource", lambda role, **kwargs: self.source(role)), \
                mock.patch.object(gat.subprocess, "run") as child:
            child.return_value.returncode = 0
            self.assertEqual(gat.main(["exec", "--role", "monitor", "--", "gh", "api", "rate_limit"]), 0)
        child.assert_called_once()
        argv, = child.call_args.args
        env = child.call_args.kwargs["env"]
        self.assertEqual(argv, ["gh", "api", "rate_limit"])
        self.assertNotIn(SECRET, " ".join(argv))
        self.assertEqual(env["GH_TOKEN"], SECRET)

    def test_exec_invalidates_only_failed_broker_generation_without_retry(self):
        for status, expected in ((0, 0), (4, 4), (-15, 143)):
            source = self.broker_source({"ok": True, "token": SECRET, "generation": "a" * 32,
                                         "expires_at": "2027-01-15T08:30:00Z",
                                         "permissions": dict(gat.ROLES["monitor"])})
            with self.subTest(status=status), mock.patch.object(gat, "TokenSource", return_value=source), \
                    mock.patch.object(gat, "monitor_socket", return_value=None), \
                    mock.patch.object(gat.subprocess, "run") as child:
                child.return_value.returncode = status
                self.assertEqual(gat.main(["--broker", "exec", "--role", "monitor", "--", "gh"]), expected)
                child.assert_called_once()
                requests = [{"op": "monitor-token"}]
                if status:
                    requests.append({"op": "monitor-token", "rejected_generation": "a" * 32})
                self.assertEqual([request for request, _ in self.broker_calls], requests)
                self.assertFalse(source.path.exists())
                self.assertEqual(self.github.calls, [])

    def test_exec_preserves_failure_when_invalidation_fails(self):
        source = self.source()
        for failure in (gat.Fail("broker-unreachable", SECRET), OSError(SECRET)):
            err = io.StringIO()
            with mock.patch.object(gat, "TokenSource", return_value=source), \
                    mock.patch.object(gat, "monitor_socket", return_value=None), \
                    mock.patch.object(gat.subprocess, "run") as child, contextlib.redirect_stderr(err), \
                    mock.patch.object(source, "reject_cached_grant", side_effect=failure):
                child.return_value.returncode = 4
                self.assertEqual(gat.main(["exec", "--role", "monitor", "--", "gh"]), 4)
                child.assert_called_once()
            self.assertIn("cache-invalidation-failed", err.getvalue())
            self.assertNotIn(SECRET, err.getvalue())

    def test_exec_failed_direct_grant_is_not_reused(self):
        source = self.source()
        with mock.patch.object(gat, "TokenSource", return_value=source), \
                mock.patch.object(gat.subprocess, "run") as child:
            child.return_value.returncode = 4
            self.assertEqual(gat.main(["exec", "--role", "monitor", "--", "gh"]), 4)
        child.assert_called_once()
        self.assertEqual(self.github.mints(), 1)
        self.assertFalse(source.path.exists())

    def test_codeql_status_requires_private_reviewed_numbers_before_mint(self):
        source = self.source()
        approval = source.directory / "reviewed-codeql"
        with mock.patch.dict(os.environ, {"GITHUB_ACTIONS": ""}):
            for content in (None, "", "1\n2", "7\n7", "7\nx", "07", "7\n8\n9\n10\n11\n12\n13\n14\n15"):
                if content is not None:
                    approval.write_text(content)
                    approval.chmod(0o600)
                with self.subTest(content=content), self.assertRaises(gat.Fail):
                    source.codeql_status(7)
            approval.write_text("7")
            approval.chmod(0o644)
            with self.assertRaises(gat.Fail):
                source.codeql_status(7)
        self.assertEqual(self.github.calls, [])

    def test_codeql_status_is_private_and_never_uses_exec_or_cache(self):
        approval = self.source().directory / "reviewed-codeql"
        approval.write_text("1\n2\n3\n4\n5\n6\n7\n8\n")
        approval.chmod(0o600)
        location = {"path": "crates/example/src/lib.rs", "start_line": 12, "snippet": SECRET}
        alert = {"number": 7, "state": "open", "tool": {"name": "CodeQL"},
                 "rule": {"id": "rust/test-rule", "description": SECRET},
                 "most_recent_instance": {"ref": "refs/heads/main", "commit_sha": "a" * 40,
                                          "location": location, "message": {"text": SECRET}}, "other": SECRET}

        def check(data, expected, *, status=200, revoke=204, grant=None):
            api = FakeGitHub(grant=grant)
            source = self.source()

            def transport(method, path, bearer, body=None):
                if path == "/installation/token":
                    self.assertEqual(method, "DELETE")
                    if isinstance(revoke, Exception):
                        raise revoke
                    return revoke, {}
                if path == "/repos/BaryonOS/BaryonOS/code-scanning/alerts/7":
                    self.assertEqual(method, "GET")
                    if status is None:
                        raise gat.Fail("network")
                    return status, data
                return api(method, path, bearer, body)

            source.transport = mock.Mock(side_effect=transport)
            out, err = io.StringIO(), io.StringIO()
            with mock.patch.object(gat, "TokenSource", return_value=source), \
                    mock.patch.object(gat, "monitor_socket", return_value=None), \
                    mock.patch.object(gat.subprocess, "run") as child, \
                    mock.patch.dict(os.environ, {"GITHUB_ACTIONS": ""}), \
                    contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                self.assertEqual(gat.main(["codeql-status", "7"]), expected)
            child.assert_not_called()
            self.assertFalse(source.path.exists())
            self.assertNotIn(SECRET, out.getvalue() + err.getvalue())
            mint, = (body for method, path, _, body in api.calls
                     if method == "POST" and path.endswith("/access_tokens"))
            self.assertEqual(mint, {"repositories": ["BaryonOS"],
                                    "permissions": {"metadata": "read", "security_events": "read"}})
            operations = [c.args[:2] for c in source.transport.call_args_list
                          if not c.args[1].startswith("/app/installations")]
            expected_reads = [] if grant else [("GET", "/repos/BaryonOS/BaryonOS/code-scanning/alerts/7")]
            self.assertEqual(operations, expected_reads + [("DELETE", "/installation/token")])
            if revoke != 204:
                self.assertIn("revoke-failed", err.getvalue())
                if status == 403:
                    self.assertIn("codeql-status", err.getvalue())
            if expected:
                self.assertEqual(out.getvalue(), "")
            else:
                self.assertEqual(json.loads(out.getvalue()), {"number": 7, "state": "open",
                                 "ref": "refs/heads/main", "commit_sha": "a" * 40,
                                 "path": location["path"], "start_line": 12, "rule_id": "rust/test-rule"})

        check(alert, 0)
        check(alert, 2, status=403)
        check(alert, 2, status=None)
        check(alert, 2, revoke=403)
        for fault in (OSError(SECRET), gat.Fail("network"), http.client.BadStatusLine(SECRET),
                      http.client.IncompleteRead(b"partial")):
            check(alert, 2, revoke=fault)
            check(alert, 2, status=403, revoke=fault)
        check(alert, 2, grant={"metadata": "read", "security_events": "write"})
        for bad in ({"path": "../outside.rs"}, {"path": "crates/../file.rs"},
                    {"path": "/tmp/file.rs"}, {"path": "sdk/line\nbreak.rs"},
                    {"path": "sdk/file.txt"}, {"start_line": True}, {"start_line": 0}):
            instance = {**alert["most_recent_instance"], "location": {**location, **bad}}
            check({**alert, "most_recent_instance": instance}, 2)
        for change in ({"rule": {"id": "../other"}}, {"rule": None}, {"rule": {"id": SECRET}},
                       {"number": 9}, {"state": SECRET}, {"tool": {"name": "other"}},
                       {"most_recent_instance": None}, {"most_recent_instance": {
                           "ref": "refs/heads/other", "commit_sha": "a" * 40}},
                       {"most_recent_instance": {"ref": "refs/heads/main", "commit_sha": SECRET}}):
            with self.subTest(field=next(iter(change))):
                check({**alert, **change}, 2)

    def test_codeql_structure_requires_separate_private_approval(self):
        source = self.source()
        other = source.directory / "reviewed-codeql"
        other.write_text("7\n")
        other.chmod(0o600)
        path = source.directory / "reviewed-codeql-structure"
        with mock.patch.dict(os.environ, {"GITHUB_ACTIONS": ""}):
            with self.assertRaises(gat.Fail):
                source.codeql_structure()
            for data in ("", "7", "a" * 40 + "\n7\n9", "a" * 40 + "\n7\n7\n9", "a" * 40 + "\n1\n2\n3\n4",
                         "a" * 40 + "\n01", "a" * 40 + "\n7\n" + "1" * 60):
                path.write_text(data)
                path.chmod(0o600)
                with self.assertRaises(gat.Fail):
                    source.codeql_structure()
            path.write_text("a" * 40 + "\n7\n9\n11\n")
            path.chmod(0o644)
            with self.assertRaises(gat.Fail):
                source.codeql_structure()
            path.chmod(0o600)
            with self.assertRaises(gat.Fail):
                source.codeql_structure(locations=True)
            with self.assertRaises(gat.Fail):
                self.broker_source({}).codeql_structure()
            with mock.patch.dict(os.environ, {"GITHUB_ACTIONS": "true"}), self.assertRaises(gat.Fail):
                source.codeql_structure()
        self.assertEqual(self.github.calls, [])

    def test_codeql_structure_filters_in_memory_and_revokes_before_output(self):
        source = self.source()
        path = source.directory / "reviewed-codeql-structure"
        sha = "a" * 40
        path.write_text(sha + "\n7\n9\n11\n")
        path.chmod(0o600)
        analysis = {"id": 31, "ref": "refs/heads/main", "tool": {"name": "CodeQL"},
                    "category": "/language:rust", "commit_sha": sha, "error": ""}
        one = {"properties": {"github/alertNumber": 7}, "codeFlows": [{"message": SECRET}]}
        two = {"properties": {"github/alertNumber": "9"}, "relatedLocations": [{"uri": SECRET}]}
        three = {"properties": {"github/alertNumber": 11}}
        other = {"properties": {"github/alertNumber": 8}, "codeFlows": SECRET}
        root = "/repos/BaryonOS/BaryonOS/code-scanning/analyses"

        def check(rows, results, expected=2, *, status=200, revoke=204, locations=False):
            calls = []
            def transport(method, url, token, body=None, *, sarif=False):
                if url.startswith("/app/installations"):
                    return self.github(method, url, token, body)
                calls.append((method, url, sarif))
                if url == "/installation/token":
                    return revoke, {}
                if url == root + "?tool_name=CodeQL&ref=refs%2Fheads%2Fmain&per_page=100":
                    return 200, rows
                self.assertEqual(url, root + "/31")
                self.assertTrue(sarif)
                return status, {"runs": [{"results": results, "secret": SECRET}]}

            source.transport = transport
            out, err = io.StringIO(), io.StringIO()
            with mock.patch.object(gat, "TokenSource", return_value=source), \
                    mock.patch.object(gat, "monitor_socket", return_value=None), \
                    mock.patch.dict(os.environ, {"GITHUB_ACTIONS": ""}), \
                    contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                self.assertEqual(gat.main(["codeql-structure"] + (["--locations"] if locations else [])), expected)
            self.assertEqual(calls[-1], ("DELETE", "/installation/token", False))
            self.assertTrue(all(method == "GET" for method, _, _ in calls[:-1]))
            self.assertNotIn(SECRET, out.getvalue() + err.getvalue())
            self.assertFalse(source.path.exists())
            if expected:
                self.assertEqual(out.getvalue(), "")
            elif locations:
                self.assertEqual(json.loads(out.getvalue()), {
                    n: [[[["boot/example.rs", 9]]]] for n in ("7", "9", "11")})
            else:
                self.assertEqual(json.loads(out.getvalue()), {
                    "7": {"codeFlows": True, "relatedLocations": False},
                    "9": {"codeFlows": False, "relatedLocations": True},
                    "11": {"codeFlows": False, "relatedLocations": False}})
            return len(calls)

        self.assertEqual(check([analysis], [one, other, two, three], 0), 3)
        for bad in ({"ref": "refs/heads/other"}, {"tool": {}}, {"category": "/language:python"},
                    {"commit_sha": "b" * 40}, {"id": True}, {"error": SECRET}):
            self.assertEqual(check([{**analysis, **bad}], [one, two, three]), 2)
        self.assertEqual(check([analysis, analysis], [one, two, three]), 2)
        for rows in ([one], [one, two, two, three], [one, three, {**two, "relatedLocations": SECRET}], None):
            check([analysis], rows)
        check([analysis], [one, two, three], status=403)
        check([analysis], [one, two, three], revoke=500)

        path.rename(source.directory / "reviewed-codeql-locations")
        step = {"location": {"physicalLocation": {"artifactLocation": {"uri": "boot/example.rs"},
                                                  "region": {"startLine": 9, "snippet": SECRET}}}}
        rows = [{**item, "codeFlows": [{"threadFlows": [{"locations": [step]}]}]}
                for item in (one, two, three)]
        check([analysis], rows + [other], 0, locations=True)
        check([analysis], rows, revoke=500, locations=True)
        check([analysis], [one, two, three], locations=True)

    def test_ordered_locations_preserve_flow_and_thread_boundaries_only(self):
        def step(path, line):
            return {"location": {"message": {"text": SECRET}, "physicalLocation": {
                "artifactLocation": {"uri": path}, "region": {"startLine": line, "snippet": SECRET}}}}

        def flow(*steps):
            return {"threadFlows": [{"locations": list(steps)}]}

        path = "boot/loader/src/test.rs"
        first, second = step(path, 13), step(path, 7)
        data = {"codeFlows": [flow(first, second, first), flow(second)], "relatedLocations": [SECRET]}
        self.assertEqual(gat._ordered_locations(data), [[[[path, 13], [path, 7], [path, 13]]], [[[path, 7]]]])
        for bad in (None, [], [{}], [flow()], [flow({})], [flow(step("../file.rs", 1))],
                    [flow(step("file:///private/file.rs", 1))], [flow(step("boot/../file.rs", 1))],
                    [flow(step("boot/bad.txt", 1))], [flow(step(path, True))], [flow(step(path, 0))]):
            with self.assertRaises(gat.Fail):
                gat._ordered_locations({"codeFlows": bad})

    def test_analysis_http_errors_discard_the_body(self):
        for sarif in (False, True):
            with mock.patch.object(gat.urllib.request, "build_opener") as build:
                error = gat.urllib.error.HTTPError(gat.API, 403, SECRET, {}, io.BytesIO())
                error.read = mock.Mock(side_effect=AssertionError("unexpected body read"))
                opener = build.return_value
                opener.open.side_effect = error
                root = "/repos/BaryonOS/BaryonOS/code-scanning/analyses"
                status, payload = gat.http("GET", root + ("/31" if sarif else "?page=1"), SECRET, sarif=sarif)
                self.assertEqual((status, payload), (403, {}))
                error.read.assert_not_called()
                accept = opener.open.call_args.args[0].get_header("Accept")
                self.assertEqual(accept, "application/sarif+json" if sarif else "application/vnd.github+json")

    def test_codeql_status_has_no_fallback_or_general_role(self):
        self.assertNotIn("security_events", gat.ROLES["monitor"])
        with self.assertRaises(gat.Fail):
            self.source("codeql-status")
        with mock.patch.object(gat, "TokenSource") as source, contextlib.redirect_stderr(io.StringIO()):
            with mock.patch.dict(os.environ, {"GITHUB_ACTIONS": "true"}):
                self.assertEqual(gat.main(["codeql-status", "7"]), 2)
            with mock.patch.dict(os.environ, {"GITHUB_ACTIONS": ""}):
                self.assertEqual(gat.main(["--broker", "codeql-status", "7"]), 2)
                with mock.patch.object(gat, "monitor_socket", return_value=gat.BROKER_SOCKET):
                    self.assertEqual(gat.main(["codeql-status", "7"]), 2)
                with mock.patch.object(gat, "monitor_socket", return_value=None):
                    for invalid in ("0", "7/instances", "7?x", "1.5", "+7"):
                        self.assertEqual(gat.main(["codeql-status", invalid]), 2)
            source.assert_not_called()

    def test_status_never_prints_token(self):
        out, err = io.StringIO(), io.StringIO()
        with mock.patch.object(gat, "TokenSource", lambda role, **kwargs: self.source(role)), \
                contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            self.assertEqual(gat.main(["status", "--role", "monitor"]), 0)
        report = json.loads(out.getvalue())
        self.assertEqual(report["budget"]["core"]["limit"], 15000)
        self.assertNotIn(SECRET, out.getvalue() + err.getvalue())

    def verify(self, rulesets, list_status=200, later=None):
        """Runs ``verify`` against ``rulesets``: id -> (status, detail payload); ``later`` lists ids after the first walk."""
        base = FakeGitHub.__call__
        walks = []

        def transport(fake, method, path, bearer, body=None):
            prefix = "/repos/BaryonOS/BaryonOS/rulesets"
            if path.startswith(prefix + "?"):
                fake.calls.append((method, path, bearer, body))
                walks.append(path)
                shown = rulesets if later is None or len(walks) == 1 else later
                return list_status, [{"id": rid} for rid in shown] if list_status == 200 else {"message": SECRET}
            if path.startswith(prefix + "/"):
                fake.calls.append((method, path, bearer, body))
                return rulesets[int(path.rsplit("/", 1)[1])]
            return base(fake, method, path, bearer, body)
        out, err = io.StringIO(), io.StringIO()
        with mock.patch.object(FakeGitHub, "__call__", transport), \
                mock.patch.object(gat, "TokenSource", lambda role, **kwargs: self.source(role)), \
                contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = gat.main(["verify", "--role", "monitor"])
        self.assertNotIn(SECRET, out.getvalue() + err.getvalue())
        return code, out.getvalue(), err.getvalue()

    def test_verify_passes_when_the_app_can_never_bypass(self):
        # A read-only token sees no bypass_actors field, only its own bypass status.
        code, out, _ = self.verify({3: (200, {"id": 3, "current_user_can_bypass": "never"}),
                                    9: (200, {"id": 9, "current_user_can_bypass": "never"})})
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(out), {"rulesets": 2, "bypassable_ruleset_ids": []})

    def test_verify_fails_on_bypass_and_prints_ids_only(self):
        actor = {"actor_id": 424242, "actor_type": "Integration", "bypass_mode": "always"}
        for mode in ("always", "pull_requests_only", "exempt"):
            with self.subTest(mode=mode):
                code, out, err = self.verify({3: (200, {"id": 3, "current_user_can_bypass": "never"}),
                                              9: (200, {"id": 9, "current_user_can_bypass": mode})})
                self.assertEqual(code, 2)
                self.assertEqual(json.loads(out), {"rulesets": 2, "bypassable_ruleset_ids": [9]})
                self.assertIn("ruleset-bypassable: 9", err)
        code, out, err = self.verify({9: (200, {"id": 9, "current_user_can_bypass": "never",
                                               "bypass_actors": [actor]})})
        self.assertEqual((code, json.loads(out)["bypassable_ruleset_ids"]), (2, [9]))
        self.assertNotIn("424242", out + err)
        self.assertNotIn("Integration", out + err)

    def test_verify_fails_closed_when_the_bypass_status_is_unknown(self):
        for detail in ({"id": 3}, {"id": 3, "current_user_can_bypass": None},
                       {"id": 3, "current_user_can_bypass": "sometimes"},
                       {"id": 4, "current_user_can_bypass": "never"}, []):
            with self.subTest(detail=detail):
                code, out, err = self.verify({3: (200, detail)})
                self.assertEqual((code, out), (2, ""))
                self.assertIn("ruleset-unreadable", err)

    def test_verify_fails_closed_when_the_list_changes_mid_walk(self):
        # A ruleset added or removed between pages can shift page-number listing past another one.
        never = {3: (200, {"id": 3, "current_user_can_bypass": "never"}),
                 9: (200, {"id": 9, "current_user_can_bypass": "never"})}
        for later in ([3], [3, 9, 11]):
            with self.subTest(later=later):
                code, out, err = self.verify(never, later=later)
                self.assertEqual((code, out), (2, ""))
                self.assertIn("ruleset-unreadable", err)
        self.assertEqual(self.verify(never, later=[9, 3])[0], 0)

    def test_verify_fails_closed_on_http_error(self):
        for list_status, detail in ((404, None), (500, None), (200, (404, {"message": SECRET}))):
            with self.subTest(list_status=list_status, detail=detail):
                code, out, err = self.verify({3: detail}, list_status)
                self.assertEqual((code, out), (2, ""))
                self.assertIn("ruleset-unreadable", err)

    def test_verify_fails_closed_without_rulesets(self):
        code, out, err = self.verify({})
        self.assertEqual((code, out), (2, ""))
        self.assertIn("ruleset-none", err)

    def test_failure_exits_non_zero_without_fallback(self):
        err = io.StringIO()
        with mock.patch.dict(os.environ, {"XDG_RUNTIME_DIR": ""}), contextlib.redirect_stderr(err), \
                mock.patch.object(gat.subprocess, "run") as child:
            self.assertEqual(gat.main(["exec", "--role", "monitor", "--", "gh", "auth", "status"]), 2)
        child.assert_not_called()
        self.assertIn("no-runtime-dir", err.getvalue())


if __name__ == "__main__":
    main()
