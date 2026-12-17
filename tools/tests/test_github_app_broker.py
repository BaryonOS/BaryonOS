"""Unit tests for the GitHub App key broker; fake transport and signer, temporary files, no network."""

import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from unittest import TestCase, main, mock, skipIf

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))
import github_app_broker as gab  # noqa: E402
import github_app_token as gat  # noqa: E402

SECRET = "ghs_FAKEbrokerTOKEN0123456789abcdef"
NOW = 1_800_000_000
BODY = gab.MARKER + "\nCI status: queue position 2."


class FakeGitHub:
    def __init__(self, run=None, revoke_status=204, grant=None):
        self.calls = []
        self.run = run or {}
        self.revoke_status = revoke_status
        self.grant = grant
        self.expiry = "2027-01-15T08:30:00Z"

    def __call__(self, method, path, bearer, body=None):
        self.calls.append((method, path, bearer, body))
        if path.startswith("/app/installations?"):
            return 200, [{"id": 7, "account": {"login": "BaryonOS"}, "permissions": dict(gat.INSTALLATION_CEILING)}]
        if path.endswith("/access_tokens"):
            return 201, {"token": SECRET, "expires_at": self.expiry,
                         "permissions": self.grant or body["permissions"],
                         "repositories": [{"id": gab.REPOSITORY_ID, "full_name": gab.FULL_NAME}]}
        if path == "/installation/token":
            return self.revoke_status, {}
        if "/actions/runs/" in path and method == "GET":
            return 200, self.run
        return 201, {}

    def writes(self):
        return [c for c in self.calls if c[1].startswith("/repos/") and c[0] != "GET"]


def good_run(**changes):
    run = {"id": 77, "head_sha": "a" * 40, "repository": {"full_name": gab.FULL_NAME}, "status": "completed", "conclusion": "failure",
           "path": ".github/workflows/nas-core.yml", "event": "pull_request", "head_branch": "x", "run_attempt": 1}
    run.update(changes)
    return run


class ValidationTest(TestCase):
    def refused(self, request, code):
        with self.assertRaises(gat.Fail) as ctx:
            gab.plan(request)
        self.assertEqual(ctx.exception.code, code)

    def test_comment_rules(self):
        self.assertEqual(gab.plan({"op": "comment", "number": 5, "body": BODY}).path,
                         "/repos/BaryonOS/BaryonOS/issues/5/comments")
        self.refused({"op": "comment", "number": 5, "body": "no marker"}, "comment-marker")
        for mention in ("@codex review", "ping @dependabot", "@graphify", "x @github-actions"):
            self.refused({"op": "comment", "number": 5, "body": BODY + "\n" + mention}, "comment-mention")
        self.refused({"op": "comment", "number": 5, "body": BODY + "\n  /merge"}, "comment-slash-command")
        self.refused({"op": "comment", "number": 5, "body": BODY + "\nAcceptance-Released: FR-1"},
                     "comment-forbidden-text")
        self.refused({"op": "comment", "number": 5, "body": BODY + "x" * gab.COMMENT_MAX_BYTES}, "comment-size")

    def test_label_rules(self):
        step = gab.plan({"op": "label-remove", "number": 9, "label": "bug"})
        self.assertEqual((step.method, step.path), ("DELETE", "/repos/BaryonOS/BaryonOS/issues/9/labels/bug"))
        for label in ("acceptance-pending", "acceptance-materiaal-probe", "pipeline:serial", "merge-hold",
                      "run-native", "Bug", "wontfix", 3):
            for op in ("label-add", "label-remove"):
                self.refused({"op": op, "number": 9, "label": label}, "label-not-allowed")

    def test_label_allowlist_avoids_keyed_labels(self):
        self.assertFalse([name for name in gab.LABELS if gab.DENIED_LABEL.match(name)])

    def test_numbers_fields_and_ops(self):
        for number in (True, 0, -1, "5", 1.0, 10**12):
            self.refused({"op": "comment", "number": number, "body": BODY}, "bad-number")
        self.refused({"op": "comment", "number": 5, "body": BODY, "method": "PATCH"}, "bad-fields")
        self.refused({"op": "rerun-failed", "run_id": 1, "path": "/x"}, "bad-fields")
        for op in ("merge", "enqueue", "review", "dispatch", "cancel", "graphql", None):
            self.refused({"op": op}, "unknown-op")

    def test_rerun_run_checks(self):
        gab.check_run(good_run())
        gab.check_run(good_run(event="push", head_branch="main"))
        cases = {"rerun-repository": {"repository": {"full_name": "BaryonOS/Autoference"}},
                 "rerun-not-failed": {"conclusion": "cancelled"},
                 "rerun-workflow": {"path": ".github/workflows/ci.yml"},
                 "rerun-event": {"event": "workflow_dispatch"},
                 "rerun-attempt": {"run_attempt": 2}}
        for code, change in cases.items():
            with self.assertRaises(gat.Fail) as ctx:
                gab.check_run(good_run(**change))
            self.assertEqual(ctx.exception.code, code)
        with self.assertRaises(gat.Fail):
            gab.check_run(good_run(event="push", head_branch="release/1"))


class BrokerTest(TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        keydir = Path(self.tmp.name) / "state"
        keydir.mkdir(mode=0o700)
        self.key = keydir / "app.pem"
        self.key.write_text("not a real key")
        self.key.chmod(0o600)
        self.cid = keydir / "client-id"
        self.cid.write_text("Iv1.test\n")
        self.cid.chmod(0o600)
        self.lines = []
        self.enabled = True
        self.clock = NOW

    def tearDown(self):
        self.tmp.cleanup()

    def broker(self, github):
        self.github = github
        return gab.Broker(transport=github, signer=lambda data, key: b"sig", now=lambda: self.clock,
                          key=self.key, client_id_path=self.cid, write_enabled=lambda: self.enabled,
                          journal=lambda line, flush=True: self.lines.append(line))

    def ask(self, broker, request, uid=1000):
        return broker.handle(request, uid, frozenset({1000}))

    def test_unlisted_peer_is_refused(self):
        broker = self.broker(FakeGitHub())
        self.assertEqual(self.ask(broker, {"op": "monitor-token"}, uid=1001)["code"], "peer-not-allowed")
        self.assertEqual(self.github.calls, [])

    def test_write_is_scoped_used_once_and_revoked(self):
        broker = self.broker(FakeGitHub())
        self.assertEqual(self.ask(broker, {"op": "comment", "number": 5, "body": BODY}), {"ok": True, "http": 201})
        mint = [c for c in self.github.calls if c[1].endswith("/access_tokens")]
        self.assertEqual(mint[0][3], {"repository_ids": [gab.REPOSITORY_ID], "permissions": gab.ISSUES_WRITE})
        self.assertEqual(self.github.calls[-1][:3], ("DELETE", "/installation/token", SECRET))
        self.assertEqual(json.loads(self.lines[-1])["result"], "ok")

    def test_writes_are_off_until_enabled(self):
        self.enabled = False
        broker = self.broker(FakeGitHub())
        reply = self.ask(broker, {"op": "label-add", "number": 5, "label": "bug"})
        self.assertEqual(reply["code"], "write-roles-disabled")
        self.assertEqual(self.github.calls, [])

    def test_forbidden_request_is_journaled_before_the_switch(self):
        self.enabled = False
        broker = self.broker(FakeGitHub())
        reply = self.ask(broker, {"op": "label-add", "number": 5, "label": "merge-hold"})
        self.assertEqual(reply["code"], "label-not-allowed")
        self.assertEqual(json.loads(self.lines[-1])["result"], "refused:label-not-allowed")

    def test_granted_permission_mismatch_is_revoked_and_refused(self):
        broker = self.broker(FakeGitHub(grant={"issues": "write", "contents": "write", "metadata": "read"}))
        self.assertEqual(self.ask(broker, {"op": "comment", "number": 5, "body": BODY})["code"],
                         "permission-mismatch")
        self.assertIn(("DELETE", "/installation/token", SECRET, None), self.github.calls)
        self.assertEqual(self.github.writes(), [])

    def test_provisioning_never_commits_on_an_unusable_monitor_grant(self):
        for field, value in (("token", ""), ("token", " "), ("token", None),
                             ("expires_at", "2027-01-15T07:59:59Z"), ("expires_at", None),
                             ("expires_at", "2027-01-15T08:09:59Z"), ("expires_at", "invalid")):
            class Unusable(FakeGitHub):
                def __call__(self, method, path, bearer, body=None):
                    status, payload = super().__call__(method, path, bearer, body)
                    if path.endswith("/access_tokens"):
                        payload[field] = value
                    return status, payload

            with self.subTest(field=field, value=value):
                broker = self.broker(Unusable())
                result = self.ask(broker, {"op": "status"})
                self.assertFalse(result["ok"])
                self.assertIsNone(broker.monitor)
                self.assertEqual(self.github.writes(), [])
                self.assertEqual(self.github.calls[-1][1] == "/installation/token", field == "expires_at")

    def test_valid_grant_is_revoked_on_any_expiry_refusal(self):
        for status in (204, 500):
            broker = self.broker(FakeGitHub(revoke_status=status))
            with mock.patch.object(gat, "grant_expiry", side_effect=gat.Fail("clock-error")):
                reply = self.ask(broker, {"op": "comment", "number": 5, "body": BODY})
            self.assertEqual(reply["code"], "clock-error" if status == 204 else "clock-error-and-revoke-failed")
            self.assertEqual(self.github.calls[-1][:3], ("DELETE", "/installation/token", SECRET))
            self.assertEqual(self.github.writes(), [])

    def test_http_refusal_retains_status_and_code(self):
        class Refused(FakeGitHub):
            def __call__(self, method, path, bearer, body=None):
                response = super().__call__(method, path, bearer, body)
                return (403, {"message": SECRET}) if path.endswith("/labels") else response

        reply = self.ask(self.broker(Refused()), {"op": "label-add", "number": 5, "label": "bug"})
        self.assertEqual(reply, {"ok": False, "code": "http-error", "http": 403})
        self.assertEqual(json.loads(self.lines[-1])["result"], "http-error")
        self.assertNotIn(SECRET, self.lines[-1])

    def test_invalid_unicode_is_refused_and_next_request_works(self):
        broker = self.broker(FakeGitHub())
        result = self.ask(broker, {"op": "comment", "number": 5, "body": BODY + chr(0xd800)})
        self.assertEqual(result, {"ok": False, "code": "comment-encoding"})
        self.assertEqual(self.github.calls, [])
        self.assertTrue(self.ask(broker, {"op": "status"})["ok"])
        self.assertEqual(len(self.lines), 2)

    def test_unexpected_error_is_sanitized_and_journaled_once(self):
        broker = self.broker(FakeGitHub())
        def unavailable():
            raise RuntimeError(SECRET)
        broker.write_enabled = unavailable
        result = self.ask(broker, {"op": "comment", "number": 5, "body": BODY})
        self.assertEqual(result, {"ok": False, "code": "internal-error"})
        self.assertEqual(len(self.lines), 1)
        self.assertNotIn(SECRET, self.lines[0])
        self.assertEqual(json.loads(self.lines[0])["result"], "refused:internal-error")
        self.ask(broker, {"op": SECRET})
        self.assertNotIn(SECRET, self.lines[1])

    def test_failed_revoke_is_journaled(self):
        broker = self.broker(FakeGitHub(revoke_status=500))
        reply = self.ask(broker, {"op": "label-add", "number": 5, "label": "bug"})
        self.assertEqual(reply, {"ok": False, "code": "revoke-failed", "http": 201})
        self.assertEqual(len(self.github.writes()), 1)
        self.assertEqual(json.loads(self.lines[-1])["result"], "revoke-failed")

    def test_unknown_write_outcome_and_revocation_are_both_retained(self):
        class LostReply(FakeGitHub):
            def __call__(self, method, path, bearer, body=None):
                response = super().__call__(method, path, bearer, body)
                if method == "POST" and path.endswith("/labels"):
                    raise OSError(SECRET)
                return response

        for status, code in ((204, "write-outcome-unknown"), (500, "write-outcome-unknown-and-revoke-failed")):
            broker = self.broker(LostReply(revoke_status=status))
            reply = self.ask(broker, {"op": "label-add", "number": 5, "label": "bug"})
            self.assertEqual(reply, {"ok": False, "code": code})
            self.assertEqual(len(self.github.writes()), 1)
            self.assertEqual(self.github.calls[-1][:2], ("DELETE", "/installation/token"))
            self.assertEqual(json.loads(self.lines[-1])["result"], "refused:" + code)
            self.assertNotIn(SECRET, self.lines[-1])

    def test_rate_limit_fails_closed(self):
        broker = self.broker(FakeGitHub())
        for _ in range(30):
            self.assertTrue(self.ask(broker, {"op": "label-add", "number": 5, "label": "bug"})["ok"])
        self.assertEqual(self.ask(broker, {"op": "label-add", "number": 5, "label": "bug"})["code"], "rate-limited")
        self.clock += 3601
        self.github.expiry = "2027-01-15T09:30:00Z"
        self.assertTrue(self.ask(broker, {"op": "label-add", "number": 5, "label": "bug"})["ok"])

    def test_rerun_reads_the_run_before_writing(self):
        broker = self.broker(FakeGitHub(run=good_run(path=".github/workflows/ci.yml")))
        self.assertEqual(self.ask(broker, {"op": "rerun-failed", "run_id": 77})["code"], "rerun-workflow")
        self.assertEqual(self.github.writes(), [])
        self.assertEqual(len(broker.writes), 0)
        broker = self.broker(FakeGitHub(run=good_run()))
        with mock.patch.object(gab, "root_owned_file", return_value=False):
            self.assertEqual(self.ask(broker, {"op": "rerun-failed", "run_id": 77})["code"], "rerun-unverified")
        self.assertFalse(self.github.writes())
        directory = Path(self.tmp.name)
        record = directory / "reviewed-rerun"
        record.write_text("77 1 pull_request " + "a" * 40 + " .github/workflows/nas-core.yml\n")
        broker.reviewed = lambda run: gab.reviewed_run(run, directory)
        with mock.patch.object(gab, "root_owned_file", return_value=True):
            for change in ({"head_sha": "b" * 40}, {"id": 78}, {"event": "merge_group"},
                           {"path": ".github/workflows/native-system.yml"}):
                self.github.run = good_run(**change)
                self.assertEqual(self.ask(broker, {"op": "rerun-failed", "run_id": 77})["code"], "rerun-unverified")
            self.assertFalse(self.github.writes())
            # The record binds the attempt: one naming attempt 2 never authorizes attempt 1.
            record.write_text("77 2 pull_request " + "a" * 40 + " .github/workflows/nas-core.yml\n")
            self.github.run = good_run()
            self.assertEqual(self.ask(broker, {"op": "rerun-failed", "run_id": 77})["code"], "rerun-unverified")
            # One rerun per original failed run: attempt 2 is refused before any review lookup or write.
            self.github.run = good_run(run_attempt=2)
            self.assertEqual(self.ask(broker, {"op": "rerun-failed", "run_id": 77})["code"], "rerun-attempt")
            self.assertFalse(self.github.writes())
            record.write_text("77 1 pull_request " + "a" * 40 + " .github/workflows/nas-core.yml\n")
            self.github.run = good_run()
            self.assertTrue(self.ask(broker, {"op": "rerun-failed", "run_id": 77})["ok"])
        self.assertEqual(self.github.writes()[0][1], "/repos/BaryonOS/BaryonOS/actions/runs/77/rerun-failed-jobs")

    def test_monitor_token_is_read_only_and_cached(self):
        broker = self.broker(FakeGitHub())
        first = self.ask(broker, {"op": "monitor-token"})
        self.assertEqual((first["token"], first["permissions"]), (SECRET, gat.ROLES["monitor"]))
        self.ask(broker, {"op": "monitor-token"})
        self.assertEqual(sum(c[1].endswith("/access_tokens") for c in self.github.calls), 1)

    def test_rejection_discards_only_the_matching_monitor_generation(self):
        broker = self.broker(FakeGitHub())
        first = self.ask(broker, {"op": "monitor-token"})
        reject = {"op": "monitor-token", "rejected_generation": first["generation"]}
        self.assertEqual(self.ask(broker, reject), {"ok": True})
        self.assertIsNone(broker.monitor)
        second = self.ask(broker, {"op": "monitor-token"})
        self.assertNotEqual(first["generation"], second["generation"])
        self.assertEqual(self.ask(broker, reject), {"ok": True})
        self.assertEqual(self.ask(broker, {"op": "monitor-token"}), second)
        self.assertEqual(sum(c[1].endswith("/access_tokens") for c in self.github.calls), 2)

    def test_journal_never_holds_token_or_body(self):
        broker = self.broker(FakeGitHub())
        self.ask(broker, {"op": "monitor-token"})
        self.ask(broker, {"op": "comment", "number": 5, "body": BODY})
        self.ask(broker, "not json")
        for line in self.lines:
            self.assertEqual(set(json.loads(line)), {"role", "result"})
            self.assertNotIn(SECRET, line)
            self.assertNotIn("queue position", line)


class InstallTest(TestCase):
    def test_first_install_input_boundary_in_private_fixture(self):
        # Only the read-only input predicate runs. No setup, service, key or privilege change.
        script = (TOOLS / "github_app_broker_setup.sh").read_text()
        start = script.index("check_inputs() {")
        predicate = script[start:script.index("\n}", start) + 2]
        with tempfile.TemporaryDirectory() as tmp:
            private = Path(tmp)
            state = private / "state"
            key = private / "test.pem"
            key.write_text("fixture")
            key.chmod(0o600)

            def accepted(path):
                return subprocess.run(["bash", "-eu", "-c", predicate + '\ncheck_inputs "$@"',
                                       "test", path, state, private], check=False).returncode == 0

            self.assertTrue(accepted(key))
            key.chmod(0o640)
            self.assertFalse(accepted(key))
            key.chmod(0o600)
            alias = private / "alias.pem"
            alias.symlink_to(key)
            self.assertFalse(accepted(alias))
            alias.unlink()
            alias.hardlink_to(key)
            self.assertFalse(accepted(key))
            alias.unlink()
            state.mkdir()
            existing = state / "app.pem"
            existing.write_text("keep")
            self.assertFalse(accepted(key))
            self.assertEqual(existing.read_text(), "keep")
            self.assertEqual(key.read_text(), "fixture")

    def test_setup_hashes_match_the_reviewed_files(self):
        script = (TOOLS / "github_app_broker_setup.sh").read_text()
        files = {"github_app_broker.py": TOOLS / "github_app_broker.py",
                 "github_app_token.py": TOOLS / "github_app_token.py",
                 "baryonos-ghapp.service": TOOLS / "systemd" / "baryonos-ghapp.service"}
        for name, path in files.items():
            digest = hashlib.sha256(path.read_bytes()).hexdigest()
            self.assertIn(f'"{name} {digest}"', script, name)

    def test_uncommitted_first_install_can_be_retried(self):
        script = (TOOLS / "github_app_broker_setup.sh").read_text()
        start = script.index("rollback_install() {")
        rollback = script[start:script.index("\n}", start) + 2]
        # Private fixture only, no service management. Fail if the service cannot stop.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name in ("config/clients", "lib/github_app_broker.py", "lib/github_app_token.py",
                         "unit", "state/app.pem", "state/client-id", "original", "replacement"):
                fixture = root / name
                fixture.parent.mkdir(exist_ok=True)
                fixture.write_text("fixture")
            body = """
STATE=state LIB=lib CONF=config UNIT=unit
made_state=1 made_conf=1 made_lib=1 made_unit=1 started=1 enabling=0 committed=$1
stop_result=$2
systemctl() { echo "$1" >>calls; return "$stop_result"; }
rollback_install
"""
            def attempt(committed, stop_result):
                return subprocess.run(["bash", "-eu", "-c", rollback + body, "fixture",
                                       str(committed), str(stop_result)], cwd=root, check=False).returncode

            self.assertEqual(attempt(1, 0), 0)
            self.assertFalse((root / "calls").exists())
            self.assertNotEqual(attempt(0, 1), 0)
            self.assertTrue((root / "state/app.pem").exists())
            self.assertEqual(attempt(0, 0), 0)
            self.assertEqual(sorted(p.name for p in root.iterdir()), ["calls", "original", "replacement"])
            self.assertEqual((root / "calls").read_text().splitlines(), ["stop", "stop", "daemon-reload"])

    def test_failed_rollback_names_the_recovery_and_this_runs_paths(self):
        script = (TOOLS / "github_app_broker_setup.sh").read_text()
        start = script.index("rollback_install() {")
        functions = script[start:script.index("\ntrap cleanup EXIT", start)]
        body = """
STATE=s LIB=l CONF=c UNIT=u stage=$(mktemp -d)
made_state=1 made_conf=0 made_lib=1 made_unit=1 started=1 enabling=0 committed=0
systemctl() { [ "$1" = daemon-reload ] && return "$reload"; return "$stop"; }
stop=$1 reload=$2
cleanup
"""
        def attempt(stop, reload, make_paths=True):
            with tempfile.TemporaryDirectory() as tmp:
                for name in ("u", "l", "s", "c"):
                    if make_paths:
                        (Path(tmp) / name).mkdir()
                done = subprocess.run(["bash", "-eu", "-c", functions + body, "t", str(stop), str(reload)],
                                      cwd=tmp, capture_output=True, text=True, check=False)
                done.kept_conf = (Path(tmp) / "c").is_dir()
                return done
        # A failed stop leaves everything this run created; c was not created by this run.
        done = attempt(1, 0)
        self.assertNotEqual(done.returncode, 0)
        self.assertTrue(done.kept_conf)
        self.assertIn("rollback incomplete", done.stderr)
        self.assertIn("remove only these paths from this run: u l s;", done.stderr)
        self.assertIn("input keys were left untouched", done.stderr)
        # Removal succeeded but daemon-reload failed: still reported, with no stale paths listed.
        done = attempt(0, 1, make_paths=False)
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("remove only these paths from this run: none;", done.stderr)
        # A failed rmdir (non-empty directory) is no longer reported as success.
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / "l").mkdir()
            (Path(tmp) / "l" / "extra").write_text("x")
            done = subprocess.run(["bash", "-u", "-c", functions + body, "t", "0", "0"], cwd=tmp,
                                  capture_output=True, text=True, check=False)
            self.assertNotEqual(done.returncode, 0)
            self.assertIn("remove only these paths from this run: l;", done.stderr)
        self.assertEqual(attempt(0, 0, make_paths=False).returncode, 0)
        # A committed install keeps its paths and is reported as success, not as a leftover.
        with tempfile.TemporaryDirectory() as tmp:
            for name in ("u", "l", "s"):
                (Path(tmp) / name).mkdir()
            done = subprocess.run(["bash", "-eu", "-c", functions + body.replace("committed=0", "committed=1"),
                                   "t", "1", "1"], cwd=tmp, capture_output=True, text=True, check=False)
            self.assertEqual((done.returncode, done.stderr), (0, ""))
            self.assertTrue((Path(tmp) / "u").is_dir())

    def test_partial_cleanup_reports_remaining_steps_without_reinstall(self):
        script = (TOOLS / "github_app_broker_setup.sh").read_text()
        start = script.index("finish_install() {")
        finish = script[start:script.index("\n}", start) + 2]
        stub = """
new_key=fixture-new old_key=fixture-old
shred() { echo new; return "$new_status"; }
as_operator() { echo old; return "$old_status"; }
new_status=$1 old_status=$2
finish_install
"""
        for new, old in ((0, 0), (0, 1), (1, 0), (1, 1)):
            done = subprocess.run(["bash", "-eu", "-c", finish + stub, "test", str(new), str(old)],
                                  capture_output=True, text=True, check=False)
            self.assertEqual(done.returncode, new or old)
            self.assertEqual(done.stdout.splitlines()[:2], ["new", "old"])
            self.assertIn("Remaining owner steps", done.stdout)
            self.assertEqual("Do not repeat setup" in done.stderr, bool(new or old))

    def test_unit_runs_the_root_owned_copy(self):
        unit = (TOOLS / "systemd" / "baryonos-ghapp.service").read_text()
        self.assertIn("ExecStart=/usr/bin/python3 -I -B /usr/local/lib/baryonos-ghapp/github_app_broker.py serve",
                      unit)
        for line in ("UMask=0077", "SupplementaryGroups=baryonos-ghapp-clients", "NoNewPrivileges=yes",
                     "CapabilityBoundingSet=", "SystemCallFilter=@system-service", "StandardOutput=journal"):
            self.assertIn(line + "\n", unit)

    @skipIf(shutil.which("shellcheck") is None, "shellcheck not installed")
    def test_setup_script_passes_shellcheck(self):
        done = subprocess.run(["shellcheck", str(TOOLS / "github_app_broker_setup.sh")], capture_output=True,
                              text=True, check=False)
        self.assertEqual(done.returncode, 0, done.stdout)


if __name__ == "__main__":
    main()
