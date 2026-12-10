"""Unit tests for the GitHub App key broker; fake transport and signer, temporary files, no network."""

import hashlib
import json
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from unittest import TestCase, main, skipIf

TOOLS = Path(__file__).resolve().parents[1]
ROOT = TOOLS.parent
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

    def __call__(self, method, path, bearer, body=None):
        self.calls.append((method, path, bearer, body))
        if path == "/app/installations":
            return 200, [{"id": 7, "account": {"login": "BaryonOS"}, "permissions": dict(gat.INSTALLATION_CEILING)}]
        if path.endswith("/access_tokens"):
            return 201, {"token": SECRET, "expires_at": "2027-01-15T08:30:00Z",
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
    run = {"repository": {"full_name": gab.FULL_NAME}, "status": "completed", "conclusion": "failure",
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
        gab.check_run(good_run(event="push", head_branch="main", run_attempt=2))
        cases = {"rerun-repository": {"repository": {"full_name": "BaryonOS/Autoference"}},
                 "rerun-not-failed": {"conclusion": "cancelled"},
                 "rerun-workflow": {"path": ".github/workflows/ci.yml"},
                 "rerun-event": {"event": "workflow_dispatch"},
                 "rerun-attempt": {"run_attempt": 3}}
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
        return broker.handle(request, uid, 4242, "python3", frozenset({1000}))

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

    def test_failed_revoke_is_journaled(self):
        broker = self.broker(FakeGitHub(revoke_status=500))
        self.ask(broker, {"op": "label-add", "number": 5, "label": "bug"})
        self.assertEqual(json.loads(self.lines[-1])["result"], "revoke-failed")

    def test_rate_limit_fails_closed(self):
        broker = self.broker(FakeGitHub())
        for _ in range(30):
            self.assertTrue(self.ask(broker, {"op": "label-add", "number": 5, "label": "bug"})["ok"])
        self.assertEqual(self.ask(broker, {"op": "label-add", "number": 5, "label": "bug"})["code"], "rate-limited")
        self.clock += 3601
        self.assertTrue(self.ask(broker, {"op": "label-add", "number": 5, "label": "bug"})["ok"])

    def test_rerun_reads_the_run_before_writing(self):
        broker = self.broker(FakeGitHub(run=good_run(path=".github/workflows/ci.yml")))
        self.assertEqual(self.ask(broker, {"op": "rerun-failed", "run_id": 77})["code"], "rerun-workflow")
        self.assertEqual(self.github.writes(), [])
        broker = self.broker(FakeGitHub(run=good_run()))
        self.assertTrue(self.ask(broker, {"op": "rerun-failed", "run_id": 77})["ok"])
        self.assertEqual(self.github.writes()[0][1], "/repos/BaryonOS/BaryonOS/actions/runs/77/rerun-failed-jobs")

    def test_monitor_token_is_read_only_and_cached(self):
        broker = self.broker(FakeGitHub())
        first = self.ask(broker, {"op": "monitor-token"})
        self.assertEqual((first["token"], first["permissions"]), (SECRET, gat.ROLES["monitor"]))
        self.ask(broker, {"op": "monitor-token"})
        self.assertEqual(sum(c[1].endswith("/access_tokens") for c in self.github.calls), 1)

    def test_journal_never_holds_token_or_body(self):
        broker = self.broker(FakeGitHub())
        self.ask(broker, {"op": "monitor-token"})
        self.ask(broker, {"op": "comment", "number": 5, "body": BODY})
        self.ask(broker, "not json")
        for line in self.lines:
            self.assertNotIn(SECRET, line)
            self.assertNotIn("queue position", line)


class InstallTest(TestCase):
    def test_setup_hashes_match_the_reviewed_files(self):
        script = (TOOLS / "github_app_broker_setup.sh").read_text()
        files = {"github_app_broker.py": TOOLS / "github_app_broker.py",
                 "github_app_token.py": TOOLS / "github_app_token.py",
                 "baryonos-ghapp.service": TOOLS / "systemd" / "baryonos-ghapp.service"}
        for name, path in files.items():
            digest = hashlib.sha256(path.read_bytes()).hexdigest()
            self.assertIn(f'"{name} {digest}"', script, name)

    def test_unit_runs_the_root_owned_copy(self):
        unit = (TOOLS / "systemd" / "baryonos-ghapp.service").read_text()
        self.assertIn("ExecStart=/usr/bin/python3 -I -B /usr/local/lib/baryonos-ghapp/github_app_broker.py serve",
                      unit)
        for line in ("UMask=0077", "SupplementaryGroups=baryonos-ghapp-clients", "NoNewPrivileges=yes",
                     "CapabilityBoundingSet=", "SystemCallFilter=@system-service", "StandardOutput=journal"):
            self.assertIn(line + "\n", unit)

    def test_rerun_allowlist_matches_workflow_files(self):
        for entry in sorted(gab.RERUN_WORKFLOWS):
            text = (ROOT / entry).read_text()
            self.assertFalse(re.search(r"^\s+[a-z_-]+:\s*write\b", text, re.M), entry)
            self.assertFalse(re.search(r"^\s+environment:", text, re.M), entry)
            self.assertEqual(set(re.findall(r"secrets\.([A-Za-z_]+)", text)) - {"GITHUB_TOKEN"}, set(), entry)

    @skipIf(shutil.which("shellcheck") is None, "shellcheck not installed")
    def test_setup_script_passes_shellcheck(self):
        done = subprocess.run(["shellcheck", str(TOOLS / "github_app_broker_setup.sh")], capture_output=True,
                              text=True, check=False)
        self.assertEqual(done.returncode, 0, done.stdout)


if __name__ == "__main__":
    main()
