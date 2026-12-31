"""Merge-group priority (defer/resume of pull_request runs); fake API only, no network or native proof."""

import copy
import io
import sys
from collections import Counter
from datetime import datetime, timedelta, timezone
from pathlib import Path
from unittest import TestCase, main, mock
from urllib import error
from urllib.parse import parse_qs, urlsplit

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import merge_hold_recheck as cleanup

REPO = "o/r"
PREFIX = f"/repos/{REPO}"
CI = ".github/workflows/ci.yml"
GATE = ".github/workflows/native-system.yml"
NOW = datetime(2026, 12, 10, 10, 0, tzinfo=timezone.utc)
HEAD, OLD_HEAD = "1" * 40, "2" * 40
QUEUE_BRANCH = "gh-readonly-queue/main/pr-42-" + "a" * 40


def stamp(minutes_ago):
    return (NOW - timedelta(minutes=minutes_ago)).strftime("%Y-%m-%dT%H:%M:%SZ")


def queue_run(run_id=500):
    return {"id": run_id, "path": CI, "name": "CI", "event": "merge_group",
            "head_branch": QUEUE_BRANCH, "head_sha": "b" * 40, "created_at": stamp(20),
            "run_started_at": stamp(20), "run_attempt": 1, "status": "in_progress",
            "conclusion": None, "repository": {"full_name": REPO},
            "head_repository": {"full_name": REPO}}


def pr_run(run_id, *, minutes_ago=10, status="queued", conclusion=None, sha=HEAD, number=7,
           path=GATE, attempt=1, event="pull_request"):
    return {"id": run_id, "path": path, "name": "Native system", "event": event,
            "head_branch": "feature", "head_sha": sha, "created_at": stamp(minutes_ago + 1),
            "updated_at": stamp(minutes_ago), "run_started_at": stamp(minutes_ago + 1),
            "run_attempt": attempt, "status": status, "conclusion": conclusion,
            "pull_requests": [{"number": number}],
            "repository": {"full_name": REPO}, "head_repository": {"full_name": REPO}}


def job(status="queued", conclusion=None, minutes_ago=0, started=False):
    return {"status": status, "conclusion": conclusion, "created_at": stamp(minutes_ago),
            "runner_id": 9 if started else None, "runner_name": "r" if started else None,
            "steps": [{"name": "Set up job"}] if started else []}


def http_error(path, code):
    return error.HTTPError("https://api.github.com" + path, code, "API error", {}, io.BytesIO())


class FakeApi:
    def __init__(self, wait_minutes=0):
        self.queue = [queue_run()]
        self.jobs = {500: [job(minutes_ago=wait_minutes)] if wait_minutes else []}
        self.queued, self.cancelled, self.others = [], [], []
        self.pulls = {7: {"number": 7, "state": "open", "head": {"sha": HEAD},
                          "base": {"ref": "main", "repo": {"full_name": REPO}}}}
        self.overrides, self.counts = {}, Counter()
        self.trace, self.posts, self.deleted, self.markers = [], [], [], []

    def add(self, run, jobs, recorded=True):
        """A completed run is a deferral record unless `recorded` is False (a manual cancel)."""
        (self.cancelled if run["status"] == "completed" else self.queued).append(run)
        self.jobs[run["id"]] = jobs
        if run["status"] == "completed" and recorded:
            self.markers.append({"id": 1000 + run["id"], "key": f"merge-queue-deferred-{run['id']}",
                                 "ref": "refs/heads/main", "created_at": run["updated_at"]})

    def get(self, path):
        self.trace.append(("GET", path))
        self.counts[path] += 1
        answer = self.overrides.get(path)
        if callable(answer):
            answer = answer(path, self.counts[path])
        if answer is None:
            answer = self.answer(path)
        if isinstance(answer, BaseException):
            raise answer
        return copy.deepcopy(answer)

    def answer(self, path):
        parsed, query = urlsplit(path), parse_qs(urlsplit(path).query)
        if parsed.path == PREFIX + "/actions/caches":
            assert query["key"] == ["merge-queue-deferred-"] and query["ref"] == ["refs/heads/main"]
            return {"total_count": len(self.markers), "actions_caches": self.markers}
        if parsed.path == PREFIX + "/actions/runs":
            if "head_sha" in query:
                rows = [run for run in self.queued + self.cancelled + self.others
                        if run["head_sha"] == query["head_sha"][0]]
            elif query["event"] == ["merge_group"]:
                rows = [run for run in self.queue if run["status"] == query["status"][0]]
            elif query["status"] == ["queued"]:
                rows = self.queued
            else:
                raise AssertionError(path)  # resume reads recorded run ids, never a listing
            return {"total_count": len(rows), "workflow_runs": rows}
        if parsed.path.startswith(PREFIX + "/git/ref/heads/"):
            return {"ref": "refs/heads/" + QUEUE_BRANCH, "object": {"type": "commit", "sha": "c" * 40}}
        if parsed.path.startswith(PREFIX + "/pulls/"):
            return self.pulls[int(parsed.path.rsplit("/", 1)[1])]
        parts = parsed.path[len(PREFIX + "/actions/runs/"):].split("/")
        run_id = int(parts[0])
        if parts[1:] == ["jobs"]:
            return {"total_count": len(self.jobs[run_id]), "jobs": self.jobs[run_id]}
        run, = [run for run in self.queue + self.queued + self.cancelled if run["id"] == run_id]
        return run

    def post(self, path, method="POST"):
        self.trace.append((method, path))
        if method == "DELETE":
            assert path.startswith(PREFIX + "/actions/caches/"), path
            self.deleted.append(int(path.rsplit("/", 1)[1]))
            return {}
        self.posts.append(path)
        assert path.endswith(("/cancel", "/rerun")), path
        return {}


def activity():
    trigger = queue_run(600)
    trigger["status"] = "queued"
    return {"action": "requested", "repository": {"full_name": REPO}, "workflow_run": trigger}


def cancel(run_id):
    return f"{PREFIX}/actions/runs/{run_id}/cancel"


def jobs_path(run_id):
    return f"{PREFIX}/actions/runs/{run_id}/jobs?per_page=100&page=1"


def rerun(run_id):
    return f"{PREFIX}/actions/runs/{run_id}/rerun"


class MergeGroupPriorityTests(TestCase):
    def apply(self, api, apply=True):
        return cleanup.cleanup_retired_groups(activity(), REPO, api.get, api.post,
                                              apply=apply, priority=True, now=NOW)

    def test_partial_queue_only_defers_on_proven_pressure_and_resumes_overdue(self):
        for minutes, live, defer in ((0, True, False), (5, True, False), (6, False, False), (6, True, True)):
            with self.subTest(minutes=minutes, live=live), mock.patch.object(cleanup.time, "sleep"):
                api = FakeApi(minutes)
                listing = PREFIX + "/actions/runs?event=merge_group&status=in_progress&per_page=100&page=1"
                api.overrides[listing] = {"total_count": 2, "workflow_runs": api.queue}
                if live:
                    api.queue[0]["head_sha"] = "c" * 40
                api.add(pr_run(1, minutes_ago=31, status="completed", conclusion="cancelled"),
                        [job("completed", "cancelled")])
                api.add(pr_run(2, minutes_ago=10, path=CI, status="completed", conclusion="cancelled"),
                        [job("completed", "cancelled")])
                api.add(pr_run(3, path="other.yml"), [job()])
                api.add(pr_run(4, path="started.yml"), [job(started=True)])
                lines = self.apply(api)
                self.assertIn("listing stayed incomplete", "\n".join(lines))
                expected_wait = minutes if live else 0
                self.assertIn(f"observed merge-group job wait {expected_wait:.1f} min", lines[-1])
                self.assertEqual(api.posts, [rerun(1)] + ([cancel(3)] if defer else []))

    def test_small_pr_decisions_remain_runnable_under_pressure(self):
        api = FakeApi(10)
        for i, name in enumerate(("pr-metadata", "merge-hold"), start=1):
            api.add(pr_run(i, path=f".github/workflows/{name}.yml"), [job()])
        api.add(pr_run(3), [job()])
        self.apply(api)
        self.assertEqual(api.posts, [cancel(3)])

    def test_partial_pressure_read_cannot_starve_overdue_resume(self):
        api = FakeApi(10)
        api.add(pr_run(1, minutes_ago=31, status="completed", conclusion="cancelled"),
                [job("completed", "cancelled")])
        listing = PREFIX + "/actions/runs?event=merge_group&status=queued&per_page=100&page=1"
        api.overrides[listing] = {"total_count": 1, "workflow_runs": []}
        with mock.patch.object(cleanup.time, "sleep"), mock.patch.object(
                cleanup, "queue_ref_sha", side_effect=["b" * 40, cleanup.QueueBudgetExhausted()]):
            lines = self.apply(api)
        self.assertIn("budget reached", "\n".join(lines))
        self.assertEqual(api.posts, [rerun(1)])

    def test_scheduled_short_listing_only_resumes_overdue(self):
        api = FakeApi()
        api.add(pr_run(1, minutes_ago=31, status="completed", conclusion="cancelled"),
                [job("completed", "cancelled")])
        api.add(pr_run(2, minutes_ago=9, path=CI, status="completed", conclusion="cancelled"),
                [job("completed", "cancelled")])
        listing = PREFIX + "/actions/runs?event=merge_group&status=queued&per_page=100&page=1"
        api.overrides[listing] = {"total_count": 1, "workflow_runs": []}
        with mock.patch.object(cleanup.time, "sleep"):
            cleanup.cleanup_retired_groups({}, REPO, api.get, api.post, apply=True, priority=True,
                                          scheduled=True, now=NOW)
        self.assertEqual(api.posts, [rerun(1)])

    def test_no_defer_while_merge_group_wait_is_at_most_five_minutes(self):
        for wait in (0, 3, 5):
            with self.subTest(wait=wait):
                api = FakeApi(wait)
                api.add(pr_run(1), [job()])
                lines = self.apply(api)
                self.assertEqual(api.posts, [])
                self.assertIn("deferred 0", lines[-1])

    def test_waiting_merge_group_defers_queued_never_started_runs_oldest_first(self):
        api = FakeApi(6)
        api.add(pr_run(2, minutes_ago=3), [job()])
        api.add(pr_run(1, minutes_ago=8), [job(), job()])
        lines = self.apply(api)
        self.assertEqual(api.posts, [cancel(1), cancel(2)])
        self.assertIn("deferred 2", lines[-1])
        self.assertIn("6.0 min", lines[-1])

    def test_started_rerun_foreign_and_non_pull_request_runs_are_never_deferred(self):
        cases = {
            "one job started": ({}, [job(), job("in_progress", started=True)]),
            "runner assigned": ({}, [job(started=True)]),
            "no jobs yet": ({}, []),
            "explicit rerun": ({"run_attempt": 2}, [job()]),
            "fork": ({"head_repository": {"full_name": "fork/r"}}, [job()]),
            "no pull request": ({"pull_requests": []}, [job()]),
            "stale head": ({"head_sha": OLD_HEAD}, [job()]),
        }
        cases.update({f"event {event}": ({"event": event}, [job()])
                      for event in ("push", "workflow_dispatch", "schedule", "merge_group")})
        for name, (change, jobs) in cases.items():
            with self.subTest(name):
                api = FakeApi(10)
                api.add({**pr_run(1), **change}, jobs)
                self.apply(api)
                self.assertEqual(api.posts, [])

    def test_closed_pull_request_is_not_deferred(self):
        api = FakeApi(10)
        api.pulls[7]["state"] = "closed"
        api.add(pr_run(1), [job()])
        self.apply(api)
        self.assertEqual(api.posts, [])

    def test_at_most_twenty_mutations_per_pass(self):
        api = FakeApi(10)
        for run_id in range(1, 26):
            api.add(pr_run(run_id, minutes_ago=30 - run_id), [job()])
        lines = self.apply(api)
        self.assertEqual(api.posts, [cancel(run_id) for run_id in range(1, 21)])
        self.assertIn("budget reached", "\n".join(lines))
        self.assertIn("deferred 20", lines[-1])

    def test_mutation_cap_is_the_shared_cleanup_limit(self):
        api = FakeApi(10)
        for run_id in (1, 2, 3):
            api.add(pr_run(run_id, minutes_ago=10 - run_id), [job()])
        with mock.patch.object(cleanup, "QUEUE_CANCEL_LIMIT", 2):
            self.apply(api)
        self.assertEqual(api.posts, [cancel(1), cancel(2)])

    def test_recheck_before_cancel_catches_a_run_that_started_after_the_snapshot(self):
        started = {**pr_run(1), "status": "in_progress"}
        for name, path, answer in (
                ("run started", f"{PREFIX}/actions/runs/1", started),
                ("job started", jobs_path(1),
                 {"total_count": 1, "jobs": [job("in_progress", started=True)]}),
                ("attempt changed", f"{PREFIX}/actions/runs/1", {**pr_run(1), "run_attempt": 2}),
                ("head moved", f"{PREFIX}/pulls/7", {**FakeApi().pulls[7], "head": {"sha": OLD_HEAD}}),
                ("pull closed", f"{PREFIX}/pulls/7", {**FakeApi().pulls[7], "state": "closed"})):
            with self.subTest(name):
                api = FakeApi(10)
                api.add(pr_run(1), [job()])
                api.overrides[path] = answer
                self.apply(api)
                self.assertEqual(api.posts, [])

    def test_queued_listing_above_the_cap_still_fails_closed(self):
        api = FakeApi(10)
        api.add(pr_run(1), [job()])
        listing = f"{PREFIX}/actions/runs?event=pull_request&status=queued&per_page=100&page=1"
        api.overrides[listing] = {"total_count": 150, "workflow_runs": api.queued}
        with mock.patch.object(cleanup, "QUEUE_MAX_PAGES", 1):
            with self.assertRaises(ValueError):
                self.apply(api)
        self.assertEqual(api.posts, [])

    def test_only_recorded_deferrals_resume_never_a_manual_cancellation(self):
        api = FakeApi(0)
        api.add(pr_run(1, status="completed", conclusion="cancelled"), [job("completed", "cancelled")],
                recorded=False)
        api.add(pr_run(2, status="completed", conclusion="cancelled", path=CI),
                [job("completed", "cancelled")])
        self.apply(api)
        self.assertEqual(api.posts, [rerun(2)])
        self.assertNotIn(("GET", f"{PREFIX}/actions/runs/1"), api.trace)

    def test_a_job_started_by_the_cancel_race_is_still_resumed(self):
        api = FakeApi(0)
        api.add(pr_run(1, status="completed", conclusion="cancelled"),
                [job("completed", "cancelled", started=True), job("completed", "success", started=True)])
        self.apply(api)
        self.assertEqual(api.posts, [rerun(1)])

    def test_a_run_that_is_still_stopping_keeps_its_record_until_it_can_resume(self):
        for status in sorted(cleanup.ACTIVE_RUN_STATUS):
            with self.subTest(status=status):
                api = FakeApi(0)
                api.add(pr_run(1, status=status), [job("in_progress", started=True)])
                api.markers.append({"id": 1001, "key": "merge-queue-deferred-1", "ref": "refs/heads/main",
                                    "created_at": api.queued[0]["updated_at"]})
                lines = self.apply(api)
                self.assertEqual((api.posts, api.deleted), ([], []))
                self.assertIn("cancellation not finished 1", lines[-1])
        api = FakeApi(0)  # the same run at a later pass
        api.add(pr_run(1, status="completed", conclusion="cancelled"),
                [job("completed", "cancelled", started=True)])
        self.apply(api)
        self.assertEqual((api.posts, api.deleted), ([rerun(1)], [1001]))

    def test_settled_records_are_deleted_and_held_ones_kept(self):
        api = FakeApi(10)
        api.add(pr_run(1, minutes_ago=31, status="completed", conclusion="cancelled"),
                [job("completed", "cancelled")])
        api.add(pr_run(2, minutes_ago=5, status="completed", conclusion="cancelled", path=CI),
                [job("completed", "cancelled")])
        api.add(pr_run(3, minutes_ago=40, status="completed", conclusion="cancelled", sha=OLD_HEAD),
                [job("completed", "cancelled")])
        self.apply(api)
        self.assertEqual(api.posts, [rerun(1)])
        self.assertEqual(sorted(api.deleted), [1001, 1003])  # resumed, superseded; 2 is held

    def test_a_deleted_run_settles_its_record(self):
        api = FakeApi(0)
        api.add(pr_run(1, status="completed", conclusion="cancelled"), [job("completed", "cancelled")])
        api.overrides[f"{PREFIX}/actions/runs/1"] = http_error("/runs/1", 404)
        self.apply(api)
        self.assertEqual((api.posts, api.deleted), ([], [1001]))

    def test_applied_deferrals_are_recorded_at_once_and_dry_runs_never(self):
        for apply in (True, False):
            with self.subTest(apply=apply):
                api, recorded = FakeApi(10), []
                api.add(pr_run(1), [job()])
                api.add(pr_run(2, minutes_ago=3), [job()])
                api.overrides[jobs_path(2)] = http_error("/jobs", 500)

                def record(run_id):
                    recorded.append((run_id, list(api.posts)))
                with self.assertRaises(error.HTTPError):
                    cleanup.cleanup_retired_groups(activity(), REPO, api.get, api.post, apply=apply,
                                                   priority=True, now=NOW, record=record)
                # Recorded right after its POST, so a later error cannot lose it.
                self.assertEqual(recorded, [(1, [cancel(1)])] if apply else [])

    def test_an_ambiguous_cancel_failure_is_recorded_a_refusal_is_not(self):
        for failure, recorded_ids in ((http_error("/cancel", 502), [1]), (TimeoutError(), [1]),
                                      (http_error("/cancel", 409), [])):
            with self.subTest(failure=type(failure).__name__):
                api, recorded = FakeApi(10), []
                api.add(pr_run(1), [job()])

                def post(path, method="POST"):
                    raise failure
                with self.assertRaises(OSError):
                    cleanup.cleanup_retired_groups(activity(), REPO, api.get, post, apply=True,
                                                   priority=True, now=NOW, record=recorded.append)
                self.assertEqual(recorded, recorded_ids)

    def test_a_record_of_a_run_that_was_never_cancelled_settles_without_rerun(self):
        api = FakeApi(0)
        api.add(pr_run(1, status="completed", conclusion="success"), [job("completed", "success")])
        self.apply(api)
        self.assertEqual((api.posts, api.deleted), ([], [1001]))

    def test_records_off_main_or_with_malformed_keys_are_ignored(self):
        for change in ({"ref": "refs/pull/7/merge"}, {"key": "merge-queue-deferred-1-x"},
                       {"key": "merge-queue-deferred-01"}, {"key": "merge-queue-deferred-"}):
            with self.subTest(change=change):
                api = FakeApi(0)
                api.add(pr_run(1, status="completed", conclusion="cancelled"),
                        [job("completed", "cancelled")])
                api.markers[0].update(change)
                self.apply(api)
                self.assertEqual((api.posts, api.deleted), ([], []))
                self.assertNotIn(("GET", f"{PREFIX}/actions/runs/1"), api.trace)

    def test_scheduled_pass_without_records_reads_once_and_never_defers(self):
        api = FakeApi(10)
        api.add(pr_run(1), [job()])
        lines = cleanup.cleanup_retired_groups({}, REPO, api.get, api.post, apply=True,
                                               priority=True, now=NOW, scheduled=True)
        self.assertEqual(len(api.trace), 1)
        self.assertEqual(api.posts, [])
        self.assertIn("Scheduled resume check", lines[0])

    def test_scheduled_pass_resumes_records_but_never_defers(self):
        api = FakeApi(10)
        api.add(pr_run(1, minutes_ago=31, status="completed", conclusion="cancelled"),
                [job("completed", "cancelled")])
        api.add(pr_run(2, path=CI), [job()])
        cleanup.cleanup_retired_groups({}, REPO, api.get, api.post, apply=True,
                                       priority=True, now=NOW, scheduled=True)
        self.assertEqual(api.posts, [rerun(1)])

    def test_record_listing_above_two_pages_warns(self):
        api = FakeApi(0)
        api.add(pr_run(1, status="completed", conclusion="cancelled"), [job("completed", "cancelled")])
        listing = (f"{PREFIX}/actions/caches?key=merge-queue-deferred-&ref=refs%2Fheads%2Fmain"
                   "&sort=created_at&direction=desc&per_page=100&page=1")
        api.overrides[listing] = {"total_count": 150, "actions_caches": api.markers}
        with mock.patch.object(cleanup, "MARKER_PAGES", 1):
            lines = self.apply(api)
        self.assertEqual(api.posts, [rerun(1)])
        self.assertTrue(any(line.startswith("::warning::150 deferral records") for line in lines))

    def test_resume_after_the_merge_group_wait_clears(self):
        api = FakeApi(0)
        api.add(pr_run(1, minutes_ago=4, status="completed", conclusion="cancelled"),
                [job("completed", "cancelled")])
        lines = self.apply(api)
        self.assertEqual(api.posts, [rerun(1)])
        self.assertIn("resumed 1", lines[-1])
        self.assertIn("max defer age 4.0 min", lines[-1])

    def test_unconditional_resume_after_thirty_minutes_even_while_waiting(self):
        api = FakeApi(10)
        api.pulls[8] = {**api.pulls[7], "number": 8, "head": {"sha": OLD_HEAD}}
        api.add(pr_run(1, minutes_ago=31, status="completed", conclusion="cancelled"),
                [job("completed", "cancelled")])
        api.add(pr_run(2, minutes_ago=20, status="completed", conclusion="cancelled",
                       sha=OLD_HEAD, number=8), [job("completed", "cancelled")])
        api.add(pr_run(3, path=CI), [job()])
        lines = self.apply(api)
        # The starving run resumes first, the younger deferral is held, new work is deferred.
        self.assertEqual(api.posts, [rerun(1), cancel(3)])
        self.assertIn("held while merge-group jobs wait 1", lines[-1])

    def test_no_resume_when_the_head_already_has_a_deciding_run_or_moved(self):
        cases = {
            "active sibling": ([pr_run(9, status="in_progress")], None, None),
            "green sibling": ([pr_run(9, status="completed", conclusion="success")], None, None),
            "failed sibling": ([pr_run(9, status="completed", conclusion="failure")], None, None),
            "head moved": ([], {"head": {"sha": OLD_HEAD}}, None),
            "pull closed": ([], {"state": "closed"}, None),
            "a job failed": ([], None, [job("completed", "cancelled"), job("completed", "failure")]),
            "a job timed out": ([], None, [job("completed", "timed_out", started=True)]),
        }
        for name, (others, pull_change, jobs) in cases.items():
            with self.subTest(name):
                api = FakeApi(0)
                api.others = others
                api.pulls[7].update(pull_change or {})
                api.add(pr_run(1, status="completed", conclusion="cancelled"),
                        jobs or [job("completed", "cancelled")])
                self.apply(api)
                self.assertEqual(api.posts, [])

    def test_explicit_rerun_and_other_conclusions_are_not_resumed(self):
        for change in ({"run_attempt": 2}, {"conclusion": "failure"}, {"event": "push"}):
            with self.subTest(change=change):
                api = FakeApi(0)
                api.add({**pr_run(1, status="completed", conclusion="cancelled"), **change},
                        [job("completed", "cancelled")])
                self.apply(api)
                self.assertEqual(api.posts, [])

    def test_one_resume_per_workflow_and_head(self):
        api = FakeApi(0)
        for run_id in (1, 2):
            api.add(pr_run(run_id, minutes_ago=10 - run_id, status="completed", conclusion="cancelled"),
                    [job("completed", "cancelled")])
        self.apply(api)
        self.assertEqual(api.posts, [rerun(1)])

    def test_resume_rechecks_the_run_before_posting(self):
        api = FakeApi(0)
        api.add(pr_run(1, status="completed", conclusion="cancelled"), [job("completed", "cancelled")])
        api.overrides[f"{PREFIX}/actions/runs/1"] = {**api.cancelled[0], "run_attempt": 2}
        self.apply(api)
        self.assertEqual(api.posts, [])

    def test_api_error_mid_pass_stops_further_mutation(self):
        api = FakeApi(10)
        api.add(pr_run(1, minutes_ago=8), [job()])
        api.add(pr_run(2, minutes_ago=3), [job()])
        api.overrides[jobs_path(2)] = http_error("/jobs", 500)
        with self.assertRaises(error.HTTPError):
            self.apply(api)
        self.assertEqual(api.posts, [cancel(1)])
        self.assertEqual(api.trace[-1], ("GET", jobs_path(2)))

    def test_api_error_before_any_mutation_posts_nothing(self):
        for path in (jobs_path(500), f"{PREFIX}/pulls/7"):
            with self.subTest(path=path):
                api = FakeApi(10)
                api.add(pr_run(1), [job()])
                api.overrides[path] = http_error(path, 403)
                with self.assertRaises(error.HTTPError):
                    self.apply(api)
                self.assertEqual(api.posts, [])

    def test_read_budget_stops_mutation_and_still_reports_counts(self):
        api = FakeApi(10)
        for run_id in (1, 2, 3):
            api.add(pr_run(run_id, minutes_ago=10 - run_id), [job()])
        # Cleanup and wait reads, both priority listings, then one complete defer (3 reads).
        with mock.patch.object(cleanup, "QUEUE_READ_LIMIT", 9):
            lines = self.apply(api)
        self.assertEqual(api.posts, [cancel(1)])
        self.assertIn("budget reached", "\n".join(lines))
        self.assertIn("deferred 1", lines[-1])

    def test_dry_run_reports_planned_defers_and_resumes_without_posting(self):
        api = FakeApi(10)
        api.add(pr_run(1, minutes_ago=40, status="completed", conclusion="cancelled"),
                [job("completed", "cancelled")])
        api.add(pr_run(2, path=CI), [job()])
        lines = self.apply(api, apply=False)
        self.assertEqual(api.posts, [])
        text = "\n".join(lines)
        self.assertEqual(text.count("(dry run)"), 2)
        self.assertIn("deferred 1, resumed 1 (dry run, planned only)", lines[-1])

    def restart(self, api, run_ids=(900,)):
        self.sleeps = []
        return list(cleanup.restart_unrecorded(REPO, list(run_ids), api.get, api.post, sleep=self.sleeps.append))

    def test_an_unrecorded_deferral_is_restarted_and_reported(self):
        api = FakeApi()
        api.add(pr_run(900, status="completed", conclusion="cancelled"), [], recorded=False)
        line, = self.restart(api)
        self.assertRegex(line, r"^::error::.*run 900 was not recorded; restarted\.$")
        self.assertEqual(api.posts, [f"{PREFIX}/actions/runs/900/rerun"])

    def test_a_recorded_deferral_is_left_to_the_resume_pass(self):
        api = FakeApi()
        api.add(pr_run(900, status="completed", conclusion="cancelled"), [])
        self.assertEqual(self.restart(api), [])
        self.assertEqual(api.posts, [])

    def test_an_unrecorded_run_is_not_restarted_for_an_older_head_or_another_conclusion(self):
        for change in ({"sha": OLD_HEAD}, {"conclusion": "success"}, {"closed": True}):
            with self.subTest(change):
                api = FakeApi()
                if change.pop("closed", False):
                    api.pulls[7]["state"] = "closed"
                api.add(pr_run(900, **{"status": "completed", "conclusion": "cancelled", **change}),
                        [], recorded=False)
                line, = self.restart(api)
                self.assertIn("check it by hand", line)
                self.assertEqual(api.posts, [])

    def test_an_unrecorded_run_waits_for_its_cancellation(self):
        api = FakeApi()
        done = pr_run(900, status="completed", conclusion="cancelled")
        api.add(done, [], recorded=False)
        api.overrides[f"{PREFIX}/actions/runs/900"] = lambda _, count: (
            {**done, "status": "in_progress", "conclusion": None} if count == 1 else done)
        self.restart(api)
        self.assertEqual(api.posts, [f"{PREFIX}/actions/runs/900/rerun"])
        # Two late listings of the record, then one wait for the cancellation.
        self.assertEqual(self.sleeps, [cleanup.QUEUE_REREAD_SECONDS] * 3)

    def test_unfinished_cancellations_share_one_wait(self):
        api = FakeApi()
        for run_id in (900, 901, 902):
            api.add(pr_run(run_id, status="in_progress", conclusion=None), [], recorded=False)
        lines = self.restart(api, (900, 901, 902))
        self.assertEqual(len(lines), 3)
        self.assertEqual(api.posts, [])
        self.assertEqual(len(self.sleeps), 2 + cleanup.QUEUE_LISTING_READS)

    def test_priority_is_off_unless_requested(self):
        api = FakeApi(10)
        api.add(pr_run(1), [job()])
        cleanup.cleanup_retired_groups(activity(), REPO, api.get, api.post, apply=True)
        self.assertEqual(api.posts, [])
        self.assertFalse(any("pull_request" in path for _, path in api.trace))


if __name__ == "__main__":
    main()
