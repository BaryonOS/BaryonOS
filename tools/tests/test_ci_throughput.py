"""Unit tests for the read-only merge-queue and TCG/KVM measurement; no network access."""

import contextlib
import datetime as dt
import io
import json
import sys
from pathlib import Path
from unittest import TestCase, main

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import ci_throughput as ct  # noqa: E402

UTC = dt.timezone.utc
SINCE = dt.datetime(2026, 12, 10, 8, tzinfo=UTC)
UNTIL = dt.datetime(2026, 12, 10, 12, tzinfo=UTC)


def job(name, conclusion="success", created="2026-12-10T09:00:00Z",
        started="2026-12-10T09:01:00Z", completed="2026-12-10T09:11:00Z"):
    return {"name": name, "conclusion": conclusion, "created_at": created,
            "started_at": started, "completed_at": completed}


def run(run_id, sha, path=".github/workflows/native-window-session.yml", conclusion="success",
        started="2026-12-10T09:00:00Z", attempt=1):
    return {"id": run_id, "head_sha": sha, "path": path, "conclusion": conclusion,
            "run_started_at": started, "run_attempt": attempt}


class PercentileTest(TestCase):
    def test_nearest_rank(self):
        self.assertIsNone(ct.percentile([], 0.5))
        self.assertEqual(ct.percentile([3.0], 0.95), 3.0)
        self.assertEqual(ct.percentile([4, 1, 3, 2], 0.5), 2)
        self.assertEqual(ct.percentile(range(1, 21), 0.95), 19)

    def test_minutes_rejects_missing_or_reversed_times(self):
        self.assertIsNone(ct.minutes(None, "2026-12-10T09:00:00Z"))
        self.assertIsNone(ct.minutes("2026-12-10T09:10:00Z", "2026-12-10T09:00:00Z"))
        self.assertEqual(ct.minutes("2026-12-10T09:00:00Z", "2026-12-10T09:30:00Z"), 30)


class KvmReportTest(TestCase):
    PAIR = (("tcg", "kvm"),)

    def test_pairs_only_identical_commits_and_counts_agreement(self):
        runs = [run(1, "a"), run(2, "b"), run(3, "c")]
        jobs = {
            1: [job("tcg", completed="2026-12-10T09:21:00Z"), job("kvm", completed="2026-12-10T09:05:00Z")],
            2: [job("tcg", "success"), job("kvm", "failure")],
            3: [job("tcg")],  # no KVM counterpart on this commit
        }
        report = ct.kvm_report(runs, jobs, self.PAIR)["tcg vs kvm"]
        self.assertEqual(report["outcomes"], {"tcg_success/kvm_failure": 1, "tcg_success/kvm_success": 1})
        self.assertEqual(report["disagreeing_commits"], ["b"])
        self.assertEqual(report["tcg_duration_min"]["n"], 2)
        self.assertEqual(report["kvm_duration_min"]["p50"], 4.0)

    def test_cancelled_pairs_are_not_compared(self):
        runs = [run(1, "a")]
        jobs = {1: [job("tcg", "cancelled"), job("kvm", "success")]}
        report = ct.kvm_report(runs, jobs, self.PAIR)["tcg vs kvm"]
        self.assertEqual(report["outcomes"], {"unfinished_or_cancelled": 1})
        self.assertEqual(report["disagreeing_commits"], [])
        self.assertEqual(report["kvm_duration_min"]["n"], 0)

    def test_latest_attempt_wins_across_runs_of_one_commit(self):
        runs = [run(1, "a", attempt=1), run(2, "a", path=".github/workflows/kvm-pilot.yml"),
                run(3, "a", attempt=2)]
        jobs = {1: [job("tcg", "failure")], 2: [job("kvm")], 3: [job("tcg")]}
        report = ct.kvm_report(runs, jobs, self.PAIR)["tcg vs kvm"]
        self.assertEqual(report["outcomes"], {"tcg_success/kvm_success": 1})


class QueueReportTest(TestCase):
    def test_first_entry_must_fall_within_the_pr_lifetime(self):
        prs = [{"created_at": "2026-12-10T09:00:00Z", "merged_at": "2026-12-10T10:00:00Z",
                "queue_entries": [f"2026-12-10T{at}Z"]} for at in ("08:59:59", "09:00:00", "10:00:00", "10:00:01")]
        report = ct.queue_report(prs, [], {}, SINCE, UNTIL, False)
        self.assertEqual(report["created_to_first_entry_min"], ct.summary([0, 60]))
        self.assertEqual(report["created_to_merge_min"]["n"], 4)

    def test_wait_requires_a_runner_and_duration_requires_completion(self):
        jobs = {1: [job("skipped", "skipped"), dict(job("queued", None), status="queued"),
                    dict(job("not assigned", "cancelled"), runner_id=None),
                    job("unknown assignment", "cancelled"), dict(job("interrupted", "cancelled"), runner_id=9),
                    dict(job("waiting", None), status="waiting"), job("failed", "failure"),
                    dict(job("active", None, completed=None), status="in_progress")]}
        report = ct.queue_report([], [run(1, "g1")], jobs, SINCE, UNTIL, runs_capped=False)
        self.assertEqual(report["runner_wait_min"]["n"], 3)
        self.assertEqual(report["job_duration_min"]["n"], 2)
        self.assertEqual(report["job_duration_min"]["p90"], 10.0)
        self.assertEqual(ct.summary(list(range(1, 21)))["p90"], 18.0)

    def test_baseline_fields(self):
        prs = [
            {"merged_at": "2026-12-10T09:30:00Z", "queue_entries": ["2026-12-10T09:00:00Z"]},
            {"merged_at": "2026-12-10T09:50:00Z",
             "queue_entries": ["2026-12-10T08:30:00Z", "2026-12-10T09:10:00Z"]},
        ]
        runs = [run(1, "g1", conclusion="success"), run(2, "g1", conclusion="failure"),
                run(3, "g2", conclusion="success"), run(4, "g2", conclusion=None)]
        jobs = {1: [job("x")], 3: [job("y", created="2026-12-10T09:00:00Z", started="2026-12-10T09:05:00Z",
                     completed="2026-12-10T09:15:00Z")]}
        report = ct.queue_report(prs, runs, jobs, SINCE, UNTIL, runs_capped=False)
        self.assertEqual(report["merged_prs"], 2)
        self.assertEqual(report["merges_per_hour"], 0.5)
        self.assertEqual(report["merges_per_busy_hour"], 2.0)
        self.assertEqual(report["requeued_prs"], 1)
        self.assertEqual(report["last_entry_to_merge_min"], {"n": 2, "p50": 30.0, "p90": 40.0, "p95": 40.0})
        self.assertEqual(report["first_entry_to_merge_min"]["p90"], 80.0)
        self.assertEqual(report["merge_groups"], 2)
        self.assertEqual(report["merge_groups_with_failure"], 1)
        # Two sampled runs of 10 job-minutes each, four runs in all, two merged pull requests.
        self.assertEqual(report["merge_group_job_minutes_per_merged_pr"], 20.0)
        self.assertEqual(report["runner_wait_min"]["p95"], 5.0)
        self.assertFalse(report["runs_capped"])


class CliTest(TestCase):
    def fake_fetch(self, calls):
        def fetch(path):
            calls.append(path)
            if "/jobs?" in path:
                run_id = int(path.split("/runs/")[1].split("/")[0])
                return {"jobs": {1: [job("tcg"), job("kvm")], 2: [job("other")], 3: [job("tcg")]}[run_id]}
            if "/actions/workflows/native-window-session.yml/" in path:
                return {"workflow_runs": [run(1, "a"), run(2, "b")]}
            if "/actions/workflows/native-system.yml/" in path:
                return {"workflow_runs": [run(3, "z", path=".github/workflows/native-system.yml")]}
            if "/actions/workflows/" in path:
                return {"workflow_runs": []}
            raise AssertionError(path)
        return fetch

    def test_kvm_reads_other_workflows_only_on_kvm_commits(self):
        calls, out = [], io.StringIO()
        with contextlib.redirect_stdout(out):
            code = ct.main(["kvm", "--since", "2026-12-08T00:00:00Z", "--until", "2026-12-10T00:00:00Z",
                            "--pair", "tcg=kvm"], fetch=self.fake_fetch(calls))
        self.assertEqual(code, 0)
        report = json.loads(out.getvalue())
        self.assertEqual(report["pairs"]["tcg vs kvm"]["outcomes"], {"tcg_success/kvm_success": 1})
        self.assertFalse(any("/runs/3/jobs" in call for call in calls))
        # The comparison keeps the latest attempt only.
        self.assertFalse(any("filter=all" in call for call in calls))
        self.assertTrue(all("created=2026-12-08T00:00:00Z..2026-12-10T00:00:00Z" in call
                            for call in calls if "/jobs?" not in call))

    def test_kvm_workflow_option_finds_a_kvm_job_elsewhere_and_unmatched_pairs_warn(self):
        def fetch(path):
            if "/jobs?" in path:
                run_id = int(path.split("/runs/")[1].split("/")[0])
                return {"jobs": {5: [job("tcg")], 6: [job("kvm-x")]}[run_id]}
            if "/actions/workflows/gate.yml/" in path:
                return {"workflow_runs": [run(5, "s", path=".github/workflows/gate.yml")]}
            if "/actions/workflows/twin.yml/" in path:
                return {"workflow_runs": [run(6, "s", path=".github/workflows/twin.yml")]}
            raise AssertionError(path)

        base = ["kvm", "--since", "2026-12-08T00:00:00Z", "--until", "2026-12-10T00:00:00Z",
                "--workflow", "gate.yml", "--workflow", "twin.yml", "--pair", "tcg=kvm-x"]
        # An explicit --workflow list is read in full; --kvm-workflow can narrow it, here wrongly.
        for extra, matched in (([], True), (["--kvm-workflow", "twin.yml"], True),
                               (["--kvm-workflow", "gate.yml"], False)):
            out, err = io.StringIO(), io.StringIO()
            with self.subTest(extra=extra), contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                self.assertEqual(ct.main(base + extra, fetch=fetch), 0)
                report = json.loads(out.getvalue())
                outcomes = report["pairs"]["tcg vs kvm-x"]["outcomes"]
                if matched:
                    self.assertEqual(outcomes, {"tcg_success/kvm_success": 1})
                    self.assertNotIn("unmatched_pairs", report)
                    self.assertEqual(err.getvalue(), "")
                else:
                    self.assertEqual(outcomes, {})
                    self.assertEqual(report["unmatched_pairs"], ["tcg vs kvm-x"])
                    self.assertIn("warning", err.getvalue())

    def test_queue_reports_when_the_pull_request_listing_hits_its_page_limit(self):
        full_page = [{"number": n, "merged_at": None, "updated_at": "2026-12-10T11:00:00Z"} for n in range(100)]

        def fetch(path):
            if "/pulls?" in path:
                return full_page
            if "runs?event=merge_group" in path:
                return {"workflow_runs": []}
            raise AssertionError(path)

        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            ct.main(["queue", "--since", "2026-12-10T08:00:00Z", "--until", "2026-12-10T12:00:00Z"], fetch=fetch)
        self.assertTrue(json.loads(out.getvalue())["prs_capped"])

    def test_queue_gaps_across_pages_without_job_requests(self):
        def fetch(path):
            if "/pulls?" in path:
                return [{"number": 1, "created_at": "2026-12-10T08:00:00Z",
                         "merged_at": "2026-12-10T11:00:00Z"}]
            if "runs?event=merge_group" in path:
                return {"workflow_runs": [run(7, "g")]}
            if "/timeline?" in path:
                events = [{"event": action + "_merge_queue", "created_at": f"2026-12-10T{clock}:00Z"}
                          for action, clock in zip(["added_to", "removed_from"] * 3,
                                                   ["08:20", "09:00", "09:15", "09:30", "10:00", "11:00"])]
                return [{}] * 98 + events[:2] if path.endswith("page=1") else events[2:]
            raise AssertionError(path)

        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            ct.main(["queue", "--since", SINCE.isoformat(), "--until", UNTIL.isoformat(),
                     "--max-job-runs", "0"], fetch=fetch)
        report = json.loads(out.getvalue())
        self.assertEqual(report["job_runs_sampled"], 0)
        self.assertIsNone(report["merge_group_job_minutes_per_merged_pr"])
        self.assertEqual(report["created_to_merge_min"]["p50"], 180)
        self.assertEqual(report["created_to_first_entry_min"]["p50"], 20)
        self.assertEqual(report["first_entry_to_merge_min"]["p50"], 160)
        self.assertEqual(report["outside_queue_after_first_entry_min"]["p50"], 45)
        self.assertEqual(report["in_queue_min"]["p50"], 115)
        self.assertEqual(report["last_entry_to_merge_min"]["p50"], 60)

    def test_incomplete_queue_timelines_never_supply_false_zeroes(self):
        entered = {"event": "added_to_merge_queue", "created_at": "2026-12-10T09:00:00Z"}
        removed = {"event": "removed_from_merge_queue", "created_at": "2026-12-10T09:10:00Z"}
        timelines = {1: [entered], 2: [entered, entered], 3: [entered, removed, entered],
                     4: [entered, removed], 5: [entered] + [{}] * 99, 6: []}

        def fetch(path):
            if "/pulls?" in path:
                return [{"number": n, "merged_at": "2026-12-10T09:30:00Z"} for n in timelines]
            return timelines[int(path.split("/issues/")[1].split("/")[0])]

        prs, capped = ct.fetch_merged_prs(fetch, SINCE, UNTIL)
        self.assertFalse(capped)
        report = ct.queue_report(prs, [], {}, SINCE, UNTIL, False)
        self.assertEqual(report["merged_prs"], 6)
        self.assertEqual(report["timelines_capped"], 1)
        self.assertEqual(report["last_entry_to_merge_min"]["n"], 4)
        self.assertEqual(report["in_queue_min"]["n"], 2)
        self.assertEqual(report["in_queue_min"]["p50"], 10)
        self.assertEqual(report["in_queue_min"]["p90"], 30)
        self.assertEqual(report["outside_queue_after_first_entry_min"]["n"], 2)
        self.assertEqual(report["outside_queue_after_first_entry_min"]["p50"], 0)
        self.assertEqual(report["outside_queue_after_first_entry_min"]["p90"], 20)

    def test_queue_job_minutes_include_earlier_attempts(self):
        calls = []

        def fetch(path):
            calls.append(path)
            if "/pulls?" in path:
                return [{"number": 1, "merged_at": "2026-12-10T09:30:00Z", "updated_at": "2026-12-10T09:30:00Z"}]
            if "/timeline?" in path:
                return []
            if "runs?event=merge_group" in path:
                return {"workflow_runs": [run(7, "g", path=".github/workflows/ci.yml", attempt=2)]}
            if "/runs/7/jobs?" in path:
                # A failed first attempt and a successful re-run, ten job-minutes each.
                return {"jobs": [job("x", conclusion="failure"), job("x")] if "filter=all" in path else [job("x")]}
            raise AssertionError(path)

        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            ct.main(["queue", "--since", "2026-12-10T08:00:00Z", "--until", "2026-12-10T12:00:00Z"], fetch=fetch)
        self.assertTrue(any("/runs/7/jobs?" in call and "filter=all" in call for call in calls))
        self.assertEqual(json.loads(out.getvalue())["merge_group_job_minutes_per_merged_pr"], 20.0)

    def test_job_list_page_limit_warns(self):
        def fetch(path):
            return {"jobs": [job("x")] * 100}

        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            jobs = ct.fetch_jobs(fetch, 9, all_attempts=True)
        self.assertEqual(len(jobs), 1000)
        self.assertIn("run 9 stopped at its page limit", err.getvalue())

    def test_rejects_bad_arguments(self):
        for argv in (["kvm", "--since", "2026-12-08"],
                     ["kvm", "--since", "2026-12-10T00:00:00Z", "--until", "2026-12-09T00:00:00Z"],
                     ["kvm", "--since", "2026-12-08T00:00:00Z", "--pair", "no-separator"]):
            with self.subTest(argv=argv), contextlib.redirect_stderr(io.StringIO()):
                with self.assertRaises(SystemExit):
                    ct.main(argv, fetch=self.fake_fetch([]))


if __name__ == "__main__":
    main()
