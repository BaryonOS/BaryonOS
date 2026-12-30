"""Retired merge-group cleanup boundaries; fake API only, no network or native proof."""

import contextlib
import copy
import io
import json
import sys
from collections import Counter
from pathlib import Path
from unittest import TestCase, main, mock
from urllib import error
from urllib.parse import parse_qs, unquote, urlsplit

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import merge_hold_recheck as cleanup

REPO = "o/r"
CI = ".github/workflows/ci.yml"
OLD_SHA, NEW_SHA, OTHER_SHA = "b" * 40, "d" * 40, "e" * 40
OLD_BRANCH = "gh-readonly-queue/main/pr-17-" + "a" * 40
NEW_BRANCH = "gh-readonly-queue/main/pr-17-" + "c" * 40
OLD_TIME, NEW_TIME = "2026-12-09T12:00:00Z", "2026-12-09T13:00:00Z"
PREFIX = f"/repos/{REPO}"
OLD_REF = PREFIX + "/git/ref/heads/" + OLD_BRANCH
NEW_REF = PREFIX + "/git/ref/heads/" + NEW_BRANCH
MATCHING = PREFIX + "/git/matching-refs/heads/gh-readonly-queue/main/pr-17-"
PULL = PREFIX + "/pulls/17"
DETAIL = PREFIX + "/actions/runs/101"
FAIL_CLOSED = (TypeError, ValueError, OSError, KeyError, AttributeError)


def run(run_id=101, *, branch=OLD_BRANCH, sha=OLD_SHA, created=OLD_TIME,
        status="queued", path=".github/workflows/native-window-session.yml"):
    return {"id": run_id, "path": path, "name": "CI" if path == CI else "Native test",
            "event": "merge_group", "head_branch": branch, "head_sha": sha,
            "created_at": created, "run_started_at": created, "run_attempt": 1,
            "status": status, "conclusion": None,
            "repository": {"full_name": REPO}, "head_repository": {"full_name": REPO}}


def ref(branch=NEW_BRANCH, sha=NEW_SHA):
    return {"ref": "refs/heads/" + branch, "object": {"type": "commit", "sha": sha}}


def activity(action="requested"):
    trigger = run(202, branch=NEW_BRANCH, sha=NEW_SHA, created=NEW_TIME, path=CI)
    if action == "completed":
        trigger.update(status="completed", conclusion="success")
    return {"action": action, "repository": {"full_name": REPO}, "workflow_run": trigger}


def http_error(path, code):
    return error.HTTPError("https://api.github.com" + path, code, "API error", {}, io.BytesIO())


class FakeApi:
    """Mutable server state, exact reads, and callbacks for races before cancellation."""

    def __init__(self):
        self.old = run()
        self.runs = {"queued": [copy.deepcopy(self.old)], "in_progress": []}
        self.refs = {OLD_BRANCH: None, NEW_BRANCH: NEW_SHA}
        self.matching = [ref()]
        self.witnesses = [run(202, branch=NEW_BRANCH, sha=NEW_SHA, created=NEW_TIME, path=CI)]
        self.pull = {"number": 17, "state": "open",
                     "base": {"ref": "main", "repo": {"full_name": REPO}}}
        self.overrides = {}
        self.counts = Counter()
        self.trace, self.posts = [], []
        self.finish_cancel = True

    def get(self, path):
        self.trace.append(("GET", path))
        self.counts[path] += 1
        if path in self.overrides:
            answer = self.overrides[path]
            answer = answer(path, self.counts[path]) if callable(answer) else answer
        else:
            answer = self.answer(path)
        if isinstance(answer, BaseException):
            raise answer
        return copy.deepcopy(answer)

    def answer(self, path):
        parsed, query = urlsplit(path), parse_qs(urlsplit(path).query)
        if parsed.path == PREFIX + "/actions/caches":
            return {"total_count": 0, "actions_caches": []}  # entrypoint priority pass only
        if parsed.path == DETAIL + "/jobs":
            return {"total_count": 0, "jobs": []}
        if parsed.path == PREFIX + "/actions/runs":
            assert query["event"] == ["merge_group"], path
            assert query["per_page"] == ["100"], path
            status, page = query["status"][0], int(query["page"][0])
            rows = self.runs[status]
            return {"total_count": len(rows), "workflow_runs": rows[(page - 1) * 100:page * 100]}
        if parsed.path == PREFIX + "/actions/workflows/ci.yml/runs":
            assert query["event"] == ["merge_group"], path
            assert query["branch"] == [NEW_BRANCH], path
            assert query["per_page"] == ["100"] and query["page"] == ["1"], path
            return {"total_count": len(self.witnesses), "workflow_runs": self.witnesses}
        if path == MATCHING:
            return self.matching
        if path.startswith(PREFIX + "/git/ref/heads/"):
            branch = unquote(path[len(PREFIX + "/git/ref/heads/"):])
            assert branch in self.refs, path
            sha = self.refs[branch]
            return ref(branch, sha) if sha is not None else http_error(path, 404)
        if path == PULL:
            return self.pull
        if path == DETAIL:
            current = copy.deepcopy(self.old)
            if self.posts and self.finish_cancel:
                current.update(status="completed", conclusion="cancelled")
            return current
        raise AssertionError("Unexpected API read: " + path)

    def post(self, path):
        self.trace.append(("POST", path))
        self.posts.append(path)
        assert path == DETAIL + "/cancel", path  # no force-cancel, rerun or check writes
        return {}


class RetiredQueueCleanupTests(TestCase):
    def setUp(self):
        patcher = mock.patch.object(cleanup, "QUEUE_REREAD_SECONDS", 0)
        patcher.start()
        self.addCleanup(patcher.stop)

    def apply(self, api, payload=None, **options):
        return cleanup.cleanup_retired_groups(payload or activity(), REPO, api.get, api.post, apply=True,
                                              **options)

    def assert_kept(self, api, payload=None):
        try:
            self.apply(api, payload)
        except FAIL_CLOSED:
            pass  # A refusal and a safe skip both preserve this candidate.
        self.assertEqual(api.posts, [])

    def test_only_a_proven_retired_group_is_cancelled_for_both_supported_activities(self):
        for action in ("requested", "completed"):
            with self.subTest(action=action):
                api = FakeApi()
                lines = self.apply(api, activity(action))
                self.assertEqual(api.posts, [DETAIL + "/cancel"])
                self.assertTrue(all(isinstance(line, str) for line in lines))
                self.assertIn("cancelled", "\n".join(lines))
                self.assertGreaterEqual(api.counts[OLD_REF], 2)
                self.assertGreaterEqual(api.counts[NEW_REF], 2)
                self.assertGreaterEqual(api.counts[PULL], 2)
                post_at = api.trace.index(("POST", DETAIL + "/cancel"))
                self.assertEqual(api.trace[post_at + 1:], [("GET", DETAIL)])

    def test_default_is_dry_run_and_does_not_mutate(self):
        api = FakeApi()
        lines = cleanup.cleanup_retired_groups(activity(), REPO, api.get, api.post)
        self.assertEqual(api.posts, [])
        self.assertIn("dry", "\n".join(lines).lower())

    def test_an_existing_old_ref_is_protected_even_if_its_sha_differs(self):
        for sha in (OLD_SHA, OTHER_SHA):
            with self.subTest(sha=sha):
                api = FakeApi()
                api.refs[OLD_BRANCH] = sha
                self.assert_kept(api)

    def test_foreign_or_unrelated_trigger_cannot_start_cancellation(self):
        cases = []
        for event_name in ("push", "pull_request", "workflow_dispatch"):
            payload = activity()
            payload["workflow_run"]["event"] = event_name
            cases.append(payload)
        payload = activity()
        payload["workflow_run"]["head_repository"]["full_name"] = "foreign/repo"
        cases.append(payload)
        payload = activity()
        payload["repository"]["full_name"] = "foreign/repo"
        cases.append(payload)
        for field, value in (("path", ".github/workflows/other.yml"), ("head_branch", "main")):
            payload = activity()
            payload["workflow_run"][field] = value
            cases.append(payload)
        payload = activity()
        payload["action"] = "in_progress"
        cases.append(payload)
        for index, payload in enumerate(cases):
            with self.subTest(case=index):
                self.assert_kept(FakeApi(), payload)

    def test_foreign_runs_other_events_and_non_queue_refs_are_preserved(self):
        for field, value in (("event", "push"), ("event", "workflow_dispatch"),
                             ("head_branch", "main"), ("head_branch", "feature/example"),
                             ("repository", {"full_name": "foreign/repo"}),
                             ("head_repository", {"full_name": "foreign/repo"})):
            with self.subTest(field=field, value=value):
                api = FakeApi()
                api.runs["queued"][0][field] = value
                self.assert_kept(api)

    def test_no_replacement_or_multiple_replacements_never_authorize_cancellation(self):
        second = "gh-readonly-queue/main/pr-17-" + "f" * 40
        for replacements in ([], [ref(), ref(second, OTHER_SHA)]):
            with self.subTest(replacements=replacements):
                api = FakeApi()
                api.matching = replacements
                self.assert_kept(api)

    def test_replacement_ref_must_exist_with_the_witnessed_sha(self):
        for sha in (None, OTHER_SHA):
            with self.subTest(sha=sha):
                api = FakeApi()
                api.refs[NEW_BRANCH] = sha
                self.assert_kept(api)

    def test_old_ref_reappearing_during_planning_prevents_post(self):
        api = FakeApi()
        api.overrides[OLD_REF] = lambda path, count: (
            http_error(path, 404) if count == 1 else ref(OLD_BRANCH, OLD_SHA))
        self.assert_kept(api)
        self.assertGreaterEqual(api.counts[OLD_REF], 2)

    def test_replacement_disappearing_or_moving_before_post_prevents_post(self):
        for replacement in (None, OTHER_SHA):
            with self.subTest(replacement=replacement):
                api = FakeApi()
                api.overrides[NEW_REF] = lambda path, count, replacement=replacement: (
                    ref() if count == 1 else
                    http_error(path, 404) if replacement is None else ref(NEW_BRANCH, replacement))
                self.assert_kept(api)
                self.assertGreaterEqual(api.counts[NEW_REF], 2)

    def test_only_404_is_absence_other_http_failures_propagate(self):
        for path in (OLD_REF, NEW_REF, MATCHING, PULL):
            for code in (403, 429, 500, 503):
                with self.subTest(path=path, code=code):
                    api = FakeApi()
                    api.overrides[path] = lambda endpoint, count, code=code: http_error(endpoint, code)
                    with self.assertRaises(error.HTTPError):
                        self.apply(api)
                    self.assertEqual(api.posts, [])

    def test_run_identity_attempt_or_completion_race_preserves_run(self):
        for field, value in (("id", 999), ("run_attempt", 2), ("head_sha", OTHER_SHA),
                             ("head_branch", NEW_BRANCH), ("event", "push"),
                             ("created_at", NEW_TIME), ("status", "completed")):
            with self.subTest(field=field):
                api = FakeApi()
                changed = copy.deepcopy(api.old)
                changed[field] = value
                if field == "status":
                    changed["conclusion"] = "success"
                api.overrides[DETAIL] = changed
                self.assert_kept(api)

    def test_explicit_manual_rerun_is_preserved_even_if_its_ref_was_replaced(self):
        api = FakeApi()
        api.old["run_attempt"] = 2
        api.runs["queued"] = [copy.deepcopy(api.old)]
        self.assert_kept(api)

    def test_closed_pull_or_pull_closing_before_post_is_preserved(self):
        for initially_closed in (False, True):
            with self.subTest(initially_closed=initially_closed):
                api = FakeApi()
                closed = {**api.pull, "state": "closed"}
                api.overrides[PULL] = lambda path, count, initially_closed=initially_closed, closed=closed, pull=api.pull: (
                    closed if initially_closed or count > 1 else pull)
                self.assert_kept(api)

    def test_absent_older_or_unrelated_ci_witness_is_not_supersession(self):
        cases = [[]]
        for field, value in (("created_at", OLD_TIME), ("created_at", "2026-12-09T11:00:00Z"),
                             ("head_sha", OTHER_SHA),
                             ("head_branch", OLD_BRANCH), ("path", ".github/workflows/other.yml"),
                             ("event", "pull_request"),
                             ("head_repository", {"full_name": "foreign/repo"})):
            witness = run(202, branch=NEW_BRANCH, sha=NEW_SHA, created=NEW_TIME, path=CI)
            witness[field] = value
            cases.append([witness])
        for index, witnesses in enumerate(cases):
            with self.subTest(case=index):
                api = FakeApi()
                api.witnesses = witnesses
                self.assert_kept(api)

    def test_malformed_ref_or_pull_identity_fails_without_post(self):
        malformed_ref = ref()
        malformed_ref["object"]["type"] = "tag"
        for path, response in ((MATCHING, {}), (MATCHING, [malformed_ref]),
                               (NEW_REF, {"ref": "refs/heads/" + NEW_BRANCH}),
                               (PULL, {"number": 18, "state": "open", "base": {
                                   "ref": "main", "repo": {"full_name": REPO}}})):
            with self.subTest(path=path, response=response):
                api = FakeApi()
                api.overrides[path] = response
                with self.assertRaises(FAIL_CLOSED):
                    self.apply(api)
                self.assertEqual(api.posts, [])

    def test_malformed_listing_fails_before_any_post(self):
        path = PREFIX + "/actions/runs?event=merge_group&status=queued&per_page=100&page=1"
        for response in ({}, {"workflow_runs": [], "total_count": True},
                         {"workflow_runs": {}, "total_count": 0},
                         {"workflow_runs": [run(), {**run(102), "head_sha": "bad"}],
                          "total_count": 2}):
            with self.subTest(response=response):
                api = FakeApi()
                api.overrides[path] = response
                with self.assertRaises(FAIL_CLOSED):
                    self.apply(api)
                self.assertEqual(api.posts, [])

    def test_a_short_listing_is_reread_and_then_cancels_only_proven_runs(self):
        path = PREFIX + "/actions/runs?event=merge_group&status=queued&per_page=100&page=1"
        api = FakeApi()
        api.runs["queued"] = [copy.deepcopy(api.old)]
        listing = {"workflow_runs": [copy.deepcopy(api.old)], "total_count": 1}
        answers = iter([{**listing, "total_count": 2}, listing])
        real_get = api.get
        api.get = lambda p: next(answers) if p == path else real_get(p)
        with mock.patch.object(cleanup.time, "sleep") as sleep:
            self.apply(api)
        sleep.assert_called_once_with(cleanup.QUEUE_REREAD_SECONDS)
        self.assertEqual(api.posts, [DETAIL + "/cancel"])
        for refs, posts in (({}, [DETAIL + "/cancel"]),
                            ({OLD_BRANCH: OLD_SHA}, []), ({NEW_BRANCH: None}, [])):
            with self.subTest(refs=refs):
                api = FakeApi()
                api.refs.update(refs)
                api.overrides[path] = {"workflow_runs": [run()], "total_count": 2}
                with (mock.patch.object(cleanup.time, "sleep") as sleep,
                      mock.patch.object(cleanup, "queue_wait", return_value=cleanup.timedelta(0)) as wait):
                    lines = self.apply(api, priority=True)
                self.assertEqual((sleep.call_count, api.posts), (cleanup.QUEUE_LISTING_READS - 1, posts))
                self.assertIn("listing stayed incomplete", "\n".join(lines))
                wait.assert_called_once()

    def test_snapshot_reads_over_100_runs_and_both_statuses_before_post(self):
        api = FakeApi()
        current_branch = "gh-readonly-queue/main/pr-42-" + "1" * 40
        api.refs[current_branch] = OTHER_SHA
        api.runs["queued"] = [run(1000 + n, branch=current_branch, sha=OTHER_SHA)
                              for n in range(100)] + [copy.deepcopy(api.old)]
        self.apply(api)
        self.assertEqual(api.posts, [DETAIL + "/cancel"])
        post_at = api.trace.index(("POST", DETAIL + "/cancel"))
        required = [("GET", PREFIX + "/actions/runs?event=merge_group&status=" + suffix)
                    for suffix in ("queued&per_page=100&page=1", "queued&per_page=100&page=2",
                                   "in_progress&per_page=100&page=1")]
        self.assertTrue(all(item in api.trace[:post_at] for item in required))
        self.assertEqual(api.counts[PREFIX + "/git/ref/heads/" + current_branch], 1)

    def test_missing_second_page_still_allows_a_proven_first_page_candidate(self):
        api = FakeApi()
        current_branch = "gh-readonly-queue/main/pr-42-" + "1" * 40
        api.refs[current_branch] = OTHER_SHA
        api.runs["queued"] = [copy.deepcopy(api.old)] + [
            run(1000 + n, branch=current_branch, sha=OTHER_SHA) for n in range(100)]
        second = PREFIX + "/actions/runs?event=merge_group&status=queued&per_page=100&page=2"
        api.overrides[second] = {"total_count": 101, "workflow_runs": []}
        with mock.patch.object(cleanup.time, "sleep"):
            self.apply(api)
        self.assertEqual(api.posts, [DETAIL + "/cancel"])

    def test_unconfirmed_cancel_is_reported_pending_without_polling_or_force_cancel(self):
        api = FakeApi()
        api.finish_cancel = False
        lines = self.apply(api)
        self.assertEqual(api.posts, [DETAIL + "/cancel"])
        post_at = api.trace.index(("POST", DETAIL + "/cancel"))
        self.assertEqual(api.trace[post_at + 1:], [("GET", DETAIL)])
        self.assertNotIn('"cancelled"', "\n".join(lines))
        self.assertTrue(any("requested" in line.lower() or "pending" in line.lower() for line in lines))


    def test_read_budget_defers_before_mutation_and_limits_api_reads(self):
        api = FakeApi()
        with mock.patch.object(cleanup, "QUEUE_READ_LIMIT", 1):
            lines = self.apply(api)
        self.assertEqual(api.posts, [])
        self.assertLessEqual(len(api.trace), 1)
        self.assertIn("deferred", "\n".join(lines).lower())

    def test_expired_time_budget_defers_without_api_mutation(self):
        api = FakeApi()
        with mock.patch.object(cleanup, "QUEUE_SECONDS", 0):
            lines = self.apply(api)
        self.assertEqual(api.posts, [])
        self.assertEqual(api.trace, [])
        self.assertIn("deferred", "\n".join(lines).lower())

    def test_running_work_across_groups_precedes_queued_work_under_one_budget(self):
        api = FakeApi()
        other = "gh-readonly-queue/main/pr-17-" + "f" * 40
        api.refs[other] = None
        api.runs["in_progress"] = [
            run(102, status="in_progress"),
            run(103, branch=other, sha=OTHER_SHA, status="in_progress"),
            run(104, branch=other, sha=OTHER_SHA, status="in_progress"),
        ]
        for item in api.runs["in_progress"]:
            api.overrides[f"{PREFIX}/actions/runs/{item['id']}"] = item
        api.post = api.posts.append
        with mock.patch.object(cleanup, "QUEUE_CANCEL_LIMIT", 3):
            self.apply(api)
        self.assertEqual(api.posts, [f"{PREFIX}/actions/runs/{i}/cancel" for i in (103, 104, 102)])

    def test_running_window_workflow_precedes_smaller_runs_only_after_retirement(self):
        other = "gh-readonly-queue/main/pr-17-" + "f" * 40
        for live in (True, False):
            with self.subTest(live=live):
                api = FakeApi()
                api.refs[other] = OTHER_SHA if live else None
                api.runs["in_progress"] = [
                    run(102, status="in_progress", path=CI),
                    run(103, branch=other, sha=OTHER_SHA, status="in_progress"),
                ]
                for item in api.runs["in_progress"]:
                    api.overrides[f"{PREFIX}/actions/runs/{item['id']}"] = item
                api.post = api.posts.append
                with mock.patch.object(cleanup, "QUEUE_CANCEL_LIMIT", 1):
                    self.apply(api)
                self.assertEqual(api.posts, [f"{PREFIX}/actions/runs/{102 if live else 103}/cancel"])

    def test_busy_matrices_precede_small_runs_only_after_retirement(self):
        for workflow in ("net-tls-quality", "milestone-acceptance", "net-broker-quality", "signed-updates"):
            for live in (False, True):
                with self.subTest(workflow=workflow, live=live):
                    api = FakeApi()
                    if live:
                        api.refs[OLD_BRANCH] = OLD_SHA
                    api.runs["queued"] = []
                    api.runs["in_progress"] = [
                        run(102, status="in_progress", path=CI),
                        run(103, status="in_progress", path=f".github/workflows/{workflow}.yml"),
                    ]
                    for item in api.runs["in_progress"]:
                        api.overrides[f"{PREFIX}/actions/runs/{item['id']}"] = item
                    api.post = api.posts.append
                    with mock.patch.object(cleanup, "QUEUE_CANCEL_LIMIT", 1):
                        self.apply(api)
                    self.assertEqual(api.posts, [] if live else [f"{PREFIX}/actions/runs/103/cancel"])

    def test_queued_window_with_busy_jobs_keeps_priority_without_bypassing_retirement(self):
        jobs = DETAIL + "/jobs?per_page=100&page=1"
        for busy, live, expected in ((True, False, [101, 102]), (False, False, [102, 101]), (True, True, [])):
            with self.subTest(busy=busy, live=live):
                api = FakeApi()
                if live:
                    api.refs[OLD_BRANCH] = OLD_SHA
                small = run(102, status="in_progress", path=CI)
                api.runs["in_progress"] = [small]
                api.overrides[PREFIX + "/actions/runs/102"] = small
                api.overrides[jobs] = {"total_count": 2, "jobs": [
                    {"status": "queued"}, {"status": "in_progress" if busy else "completed"}]}
                api.finish_cancel = False
                api.post = api.posts.append
                self.apply(api)
                self.assertEqual(api.posts, [f"{PREFIX}/actions/runs/{i}/cancel" for i in expected])
                self.assertEqual(api.counts[jobs], 0 if live else 1)

    def test_window_activity_hint_never_replaces_final_ref_check(self):
        api = FakeApi()
        api.runs["in_progress"] = [run(102, status="in_progress", path=CI)]
        api.overrides[PREFIX + "/actions/runs/102"] = api.runs["in_progress"][0]

        def reappear(path, count):
            api.refs[OLD_BRANCH] = OLD_SHA
            return {"total_count": 1, "jobs": [{"status": "in_progress"}]}

        key = DETAIL + "/jobs?per_page=100&page=1"
        api.overrides[key] = reappear
        self.apply(api)
        self.assertEqual(api.counts[key], 1)
        self.assertEqual(api.posts, [])

    def test_running_candidate_still_needs_a_witness_newer_than_queued_sibling(self):
        api = FakeApi()
        api.runs["in_progress"] = [run(102, status="in_progress")]
        api.overrides[PREFIX + "/actions/runs/102"] = api.runs["in_progress"][0]
        api.runs["queued"][0]["created_at"] = NEW_TIME
        self.assert_kept(api)

    def test_deadline_during_post_preserves_acceptance_but_never_masks_conflict(self):
        for conflict in (False, True):
            with self.subTest(conflict=conflict), mock.patch.object(cleanup.time, "monotonic", return_value=0) as clock:
                api = FakeApi()

                def post(path):
                    api.posts.append(path)
                    clock.return_value = cleanup.QUEUE_SECONDS
                    if conflict:
                        raise http_error(path, 409)

                api.post = post
                if conflict:
                    with self.assertRaisesRegex(ValueError, "409"):
                        self.apply(api)
                else:
                    lines = self.apply(api)
                    self.assertIn("cancellation requested", lines[0])
                    self.assertIn("budget reached", lines[1])
                self.assertEqual(api.posts, [DETAIL + "/cancel"])
                self.assertEqual(api.counts[DETAIL], 1)

    def test_unconfirmed_conflict_keeps_earlier_request_visible_and_fails(self):
        api = FakeApi()
        api.runs["queued"].append(run(102))
        second = PREFIX + "/actions/runs/102"
        api.overrides[second] = run(102)
        api.finish_cancel = False
        output = io.StringIO()
        with mock.patch.object(cleanup.time, "monotonic", return_value=0) as clock:
            def post(path):
                api.posts.append(path)
                if path == second + "/cancel":
                    clock.return_value = cleanup.QUEUE_SECONDS
                    raise http_error(path, 409)

            api.post = post
            with contextlib.redirect_stdout(output), self.assertRaisesRegex(ValueError, "409"):
                self.apply(api)
        self.assertEqual(api.posts, [DETAIL + "/cancel", second + "/cancel"])
        self.assertIn("run 101 attempt 1: cancellation requested", output.getvalue())
        self.assertNotIn("run 102", output.getvalue())

    def test_conflict_consumes_budget_and_continues_only_after_terminal_confirmation(self):
        for limit in (1, 2):
            with self.subTest(limit=limit):
                api = FakeApi()
                second = PREFIX + "/actions/runs/102"
                api.runs["queued"].append(run(102))
                api.overrides[second] = run(102)

                def post(path):
                    api.posts.append(path)
                    if path == DETAIL + "/cancel":
                        api.old.update(status="completed", conclusion="failure")
                        raise http_error(path, 409)

                api.post = post
                api.finish_cancel = False
                with mock.patch.object(cleanup, "QUEUE_CANCEL_LIMIT", limit):
                    lines = self.apply(api)
                self.assertEqual(api.posts, [DETAIL + "/cancel", second + "/cancel"][:limit])
                self.assertEqual(api.counts[DETAIL], 2)
                self.assertIn("failure", lines[0])
                self.assertNotIn("cancellation requested", lines[0])

    def test_conflict_does_not_hide_unconfirmed_or_changed_runs_or_other_errors(self):
        for code, change in ((409, {"status": "in_progress"}), (409, {"run_attempt": 2}),
                             (409, {"head_sha": OTHER_SHA}), (409, {"id": 102}),
                             (409, {"created_at": NEW_TIME}), (409, {"conclusion": None}),
                             (403, {}), (503, {})):
            with self.subTest(code=code, change=change):
                api = FakeApi()
                api.finish_cancel = False

                def post(path):
                    api.posts.append(path)
                    api.old.update(status="completed", conclusion="success")
                    api.old.update(change)
                    raise http_error(path, code)

                api.post = post
                with self.assertRaises(ValueError if code == 409 else error.HTTPError):
                    self.apply(api)
                self.assertEqual(api.posts, [DETAIL + "/cancel"])
                self.assertEqual(api.counts[DETAIL], 2 if code == 409 else 1)

    def test_priority_failure_reports_both_phases_and_propagates_the_error(self):
        for failure in (ValueError("identity changed"), OSError("read failed")):
            with self.subTest(failure=failure):
                api, output = FakeApi(), io.StringIO()

                def partial(get, post, repo, queue_runs, now, apply, limit, stats, lines, **options):
                    lines.append("priority request recorded")
                    raise failure

                with mock.patch.object(cleanup, "prioritise_pull_runs", partial), \
                        contextlib.redirect_stdout(output), self.assertRaises(type(failure)) as caught:
                    self.apply(api, priority=True)
                self.assertIs(caught.exception, failure)
                self.assertEqual(api.posts, [DETAIL + "/cancel"])
                self.assertIn("cancelled", output.getvalue())
                self.assertEqual(output.getvalue().splitlines()[-1], "priority request recorded")

    def test_cancel_budget_preserves_the_next_candidate_and_reports_partial_work(self):
        api = FakeApi()
        api.runs["queued"].append(run(102))
        api.overrides[PREFIX + "/actions/runs/102"] = run(102)
        with mock.patch.object(cleanup, "QUEUE_CANCEL_LIMIT", 1):
            lines = self.apply(api)
        self.assertEqual(api.posts, [DETAIL + "/cancel"])
        self.assertIn("cancelled", "\n".join(lines))
        self.assertIn("deferred", "\n".join(lines).lower())

    def test_entrypoint_requires_explicit_apply_for_mutation(self):
        for apply in (False, True):
            with self.subTest(apply=apply):
                api, output = FakeApi(), io.StringIO()
                argv = ["--cleanup-retired-groups"] + (["--apply"] if apply else [])
                with mock.patch.dict(cleanup.os.environ, {
                        "GITHUB_EVENT_NAME": "workflow_run", "GITHUB_EVENT_PATH": "cleanup-event.json",
                        "GH_TOKEN": "test-token", "REPO": REPO}, clear=True), \
                        mock.patch("builtins.open", mock.mock_open(read_data=json.dumps(activity()))), \
                        mock.patch.object(cleanup, "client", return_value=(api.get, api.post)), \
                        contextlib.redirect_stdout(output):
                    result = cleanup.main(argv)
                self.assertEqual(result, 0)
                self.assertEqual(api.posts, [DETAIL + "/cancel"] if apply else [])

    def test_entrypoint_rejects_apply_without_cleanup_mode(self):
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as raised:
            cleanup.main(["--apply"])
        self.assertEqual(raised.exception.code, 2)


if __name__ == "__main__":
    main()
