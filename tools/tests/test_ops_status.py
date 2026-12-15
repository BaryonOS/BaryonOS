import contextlib
import datetime
import io
import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))
import ops_status  # noqa: E402

NOW = datetime.datetime(2026, 12, 10, 16, 0, 0, tzinfo=datetime.timezone.utc)
PR = {"head": "abcdef0123456789", "draft": False, "mss": "CLEAN", "rollup": "SUCCESS", "pending": 0,
      "failing": [], "open_threads": 0, "queued": None, "qpos": None}


class OpsStatusTest(unittest.TestCase):
    def snap(self, observed="2026-12-10T15:58:00Z", **prs):
        f = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False)
        json.dump({"observed": observed, "main": "1234567890", "prs": prs or {"7": PR}}, f)
        f.close()
        self.addCleanup(os.unlink, f.name)
        return {ops_status.ENV: f.name}

    def run_(self, argv, env):
        out = io.StringIO()
        return ops_status.run(argv, env=env, out=out, now=NOW), out.getvalue()

    def test_fresh_pr_line(self):
        code, out = self.run_(["pr", "7"], self.snap())
        self.assertEqual(code, 0)
        self.assertIn("#7 head abcdef01 draft=False mss=CLEAN rollup=SUCCESS", out)

    def test_unset_and_invalid_fail_closed(self):
        self.assertEqual(self.run_(["pr", "7"], {})[0], 2)
        f = tempfile.NamedTemporaryFile("w", delete=False)
        f.write("{not json")
        f.close()
        self.addCleanup(os.unlink, f.name)
        self.assertEqual(self.run_(["pr", "7"], {ops_status.ENV: f.name})[0], 2)
        self.assertEqual(self.run_(["pr", "7"], {ops_status.ENV: f.name + ".missing"})[0], 2)

    def test_stale_and_future_snapshots_fail(self):
        self.assertEqual(self.run_(["pr", "7"], self.snap("2026-12-10T15:40:00Z"))[0], 3)
        self.assertEqual(self.run_(["pr", "7"], self.snap("2026-12-10T16:05:00Z"))[0], 3)
        self.assertEqual(self.run_(["--max-age", "60", "pr", "7"], self.snap())[0], 3)

    def test_options_after_subcommand(self):
        env = self.snap()
        code, out = self.run_(["pr", "7", "--json"], env)
        self.assertEqual((code, json.loads(out)["prs"]["7"]["mss"]), (0, "CLEAN"))
        self.assertEqual(self.run_(["queue", "--json"], env)[0], 0)
        self.assertEqual(self.run_(["pr", "7", "--max-age", "60"], env)[0], 3)

    def test_incomplete_pr_record_fails_closed(self):
        for bad in ({}, {**PR, "head": None}, {**PR, "failing": "x"}, {**PR, "failing": [1]},
                    {**PR, "queued": "QUEUED", "qpos": "2"}, "x"):
            self.assertEqual(self.run_(["--json", "pr", "7"], self.snap(**{"7": bad}))[0], 2)
            self.assertEqual(self.run_(["queue"], self.snap(**{"7": bad}))[0], 2)
            self.assertEqual(self.run_(["pr", "7"], self.snap(**{"7": bad}))[0], 2)

    def test_invalid_status_never_looks_like_an_empty_queue(self):
        missing_queue = {k: v for k, v in PR.items() if k != "queued"}
        invalid = [{"head": "not-a-sha"}, {"pending": -1}, {"pending": True},
                   {"open_threads": 1.5}, {"mss": []}, {"rollup": "YES"},
                   {"queued": False}, {"qpos": 1}, {"queued": "QUEUED", "qpos": 0},
                   {"failing": ["line\nbreak"]}]
        for bad in [missing_queue, *({**PR, **fields} for fields in invalid)]:
            with self.subTest(bad=bad):
                self.assertEqual(self.run_(["queue", "--json"], self.snap(**{"7": bad})), (2, ""))
        self.assertEqual(self.run_(["queue"], self.snap(**{"bad": PR})), (2, ""))

    def test_duplicate_keys_cannot_hide_queued_prs(self):
        queued = json.dumps({**PR, "queued": "QUEUED"})
        inactive = json.dumps(PR)
        records = '{"7": ' + queued + '}'
        for fields in ('"prs": ' + records + ', "prs": {}',
                       '"prs": {"7": ' + queued + ', "7": ' + inactive + '}',
                       '"prs": ' + records.replace('"QUEUED"', '"QUEUED", "queued": null')):
            with self.subTest(fields=fields), tempfile.NamedTemporaryFile("w") as f:
                f.write('{"observed": "2026-12-10T15:58:00Z", "main": "1234567890", ' + fields + '}')
                f.flush()
                self.assertEqual(self.run_(["queue", "--json"], {ops_status.ENV: f.name}), (2, ""))

    def test_legacy_draft_state_does_not_hide_other_prs(self):
        env = self.snap(**{"7": {**PR, "queued": "QUEUED", "qpos": 1},
                           "8": {**PR, "draft": True, "mss": "DRAFT"}})
        code, result = self.run_(["queue", "--json"], env)
        self.assertEqual(code, 0)
        self.assertEqual(list(json.loads(result)["prs"]), ["7"])
        self.assertEqual(self.run_(["pr", "8"], env)[0], 0)

    def test_only_status_fields_leave_the_snapshot(self):
        env = self.snap(**{"7": {**PR, "unrelated": "omit-this"}})
        code, result = self.run_(["--json", "pr", "7"], env)
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(result)["prs"]["7"], PR)
        for env in (self.snap("omit-this"), {ops_status.ENV: "omit-this/nonexistent.json"}):
            with contextlib.redirect_stderr(io.StringIO()) as err:
                self.assertEqual(self.run_(["pr", "7"], env), (2, ""))
            self.assertNotIn("omit-this", err.getvalue())

    def test_non_string_main_fails_closed(self):
        f = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False)
        json.dump({"observed": "2026-12-10T15:58:00Z", "main": 1, "prs": {"7": PR}}, f)
        f.close()
        self.addCleanup(os.unlink, f.name)
        self.assertEqual(self.run_(["pr", "7"], {ops_status.ENV: f.name})[0], 2)

    def test_review_round_four(self):
        env = self.snap()
        self.assertEqual(self.run_(["pr", "7", "--head", ""], env)[0], 64)  # empty --head must not skip the check
        self.assertEqual(self.run_(["bogus"], env)[0], 64)  # usage error is not "snapshot unavailable"
        late = NOW + datetime.timedelta(seconds=0.5)  # 600.5 s must not truncate to an accepted 600 s
        self.assertEqual(ops_status.run(["pr", "7"], env=self.snap("2026-12-10T15:50:00Z"), out=io.StringIO(), now=late), 3)
        q = lambda pos: {**PR, "queued": "QUEUED", "qpos": pos}  # noqa: E731
        code, out = self.run_(["queue"], self.snap(**{"1": q(None), "2": q(1)}))
        self.assertEqual(code, 0)
        self.assertLess(out.index("#2 "), out.index("#1 "))
        self.assertIn("@?", out)

    def test_missing_pr(self):
        self.assertEqual(self.run_(["pr", "7", "8"], self.snap())[0], 4)

    def test_exact_head(self):
        env = self.snap()
        self.assertEqual(self.run_(["pr", "7", "--head", "ABCDEF0"], env)[0], 0)
        self.assertEqual(self.run_(["pr", "7", "--head", "abcdef1"], env)[0], 5)
        self.assertEqual(self.run_(["pr", "7", "--head", "abc"], env)[0], 64)

    def test_head_usage_errors_precede_snapshot_lookup(self):
        for args in (["7", "8", "--head", "abcdef0"], ["7", "--head", "invalid"],
                     ["7", "--head", "a" * 41], ["7", "--head", "abcdef"]):
            with self.subTest(args=args):
                self.assertEqual(self.run_(["pr", *args], {}), (64, ""))

    def test_queue_sorted_by_position(self):
        q = lambda pos: {**PR, "queued": "QUEUED", "qpos": pos}  # noqa: E731
        code, out = self.run_(["--json", "queue"], self.snap(**{"1": q(2), "2": PR, "3": q(1)}))
        self.assertEqual(code, 0)
        self.assertEqual(list(json.loads(out)["prs"]), ["3", "1"])


if __name__ == "__main__":
    unittest.main()
