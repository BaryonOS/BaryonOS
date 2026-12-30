"""main leaves out only what the queue passed on the same commit; the full round repeats it."""

import base64
import io
import pathlib
import sys
import tomllib
from contextlib import redirect_stdout
from unittest import TestCase, main, mock

import yaml

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))

import ci_impact  # noqa: E402
import main_repeat  # noqa: E402

REPO, SHA = "o/r", "a" * 40
FLOW = ".github/workflows/nas-core.yml"
WINDOW = ".github/workflows/native-window-session.yml"
ENV = {"GITHUB_EVENT_NAME": "push", "GITHUB_REF": "refs/heads/main", "GITHUB_RUN_ATTEMPT": "1",
       "GITHUB_REPOSITORY": REPO, "GITHUB_SHA": SHA, "WORKFLOW": FLOW, "GH_TOKEN": "t"}


def run(number=1, event="merge_group", path=FLOW, **changes):
    return {"id": number, "event": event, "path": path, "head_sha": SHA, "status": "completed",
            "conclusion": "success", "run_attempt": 1, "name": path, "html_url": f"https://x/{number}", **changes}


class Api:
    """Runs by event and job conclusions by run id; a restart finishes at once."""

    def __init__(self, runs, jobs, restarted="success"):
        self.runs, self.jobs, self.restarted, self.posts = runs, jobs, restarted, []

    def get(self, path):
        if "/jobs?" in path:
            jobs = self.jobs[int(path.split("/runs/")[1].split("/")[0])]
            return {"total_count": len(jobs) + 1, "jobs": [
                {"name": "nas-core merge-group gate", "conclusion": "success"},
                *({"name": f"job {index}", "conclusion": item} for index, item in enumerate(jobs))]}
        event = path.split("event=")[1].split("&")[0]
        found = [dict(item) for item in self.runs if item["event"] == event]
        return {"total_count": len(found), "workflow_runs": found}

    def post(self, path):
        number = int(path.split("/runs/")[1].split("/")[0])
        self.posts.append(number)
        item = next(item for item in self.runs if item["id"] == number)
        item.update(run_attempt=item["run_attempt"] + 1, conclusion=self.restarted)
        self.jobs[number] = [self.restarted]


class WindowApi(Api):
    """Expand a complete run using the catalogue and keep explicit omissions in short listings."""

    def get(self, path):
        if "/jobs?" not in path:
            return super().get(path)
        jobs = super().get(path)["jobs"]
        jobs[0]["name"] = "native-window-session merge-group gate"
        if len(jobs) > 1 and all(j["conclusion"] == "success" for j in jobs):
            catalogue = ci_impact.load_catalogue_text((ROOT / ci_impact.CATALOGUE_PATH).read_text())
            jobs = [{"name": x["check_name"], "conclusion": "success"}
                    for x in ci_impact.executions(catalogue) if x["workflow"]["path"] == WINDOW]
        return {"total_count": len(jobs), "jobs": jobs}


class GateTests(TestCase):
    def setUp(self):
        self.enterContext(mock.patch.dict(main_repeat.os.environ, GITHUB_SHA=SHA))

    def answer(self, runs, jobs, **env):
        return main_repeat.gate({**ENV, **env}, Api(runs, jobs).get)[0]

    def test_only_a_complete_pass_on_the_same_commit_leaves_the_jobs_out(self):
        self.assertEqual(self.answer([run()], {1: ["success", "skipped"]}), "false")
        for why, runs, jobs in (
                ("no queue run", [], {}),
                ("another workflow", [run(path=".github/workflows/native-rtc.yml")], {1: ["success"]}),
                ("another commit", [run(head_sha="b" * 40)], {1: ["success"]}),
                ("still running", [run(status="in_progress", conclusion=None)], {1: ["success", None]}),
                ("passed so far", [run(status="in_progress")], {1: ["success"]}),
                ("failed", [run(conclusion="failure")], {1: ["success", "failure"]}),
                ("cancelled", [run(conclusion="cancelled")], {1: ["success", "cancelled"]}),
                ("left out by the queue", [run()], {1: ["skipped", "skipped"]}),
                ("a job without a pass", [run()], {1: ["success", "neutral"]}),
                ("only the gate", [run()], {1: []}),
                ("a newer run failed", [run(1), run(2, conclusion="failure")], {1: ["success"], 2: ["failure"]})):
            with self.subTest(why=why):
                self.assertEqual(self.answer(runs, jobs), "true")

    def test_partial_window_run_cannot_replace_the_main_checks(self):
        runs = [run(path=WINDOW)]
        for jobs, expected in ((["success", "skipped"], "true"), (["success", "success"], "false")):
            api = WindowApi(runs, {1: jobs})
            self.assertEqual(main_repeat.gate(dict(ENV, WORKFLOW=WINDOW), api.get)[0], expected)

    def test_missing_or_duplicated_window_leg_with_a_matching_api_count(self):
        for duplicate in (True, False):
            api = WindowApi([run(path=WINDOW)], {1: ["success"]})

            def partial(path):
                result = api.get(path)
                if "/jobs?" in path:
                    jobs = result["jobs"]
                    jobs.remove({"name": "normal-and-package (2)", "conclusion": "success"})
                    if duplicate:
                        jobs.append({"name": "normal-and-package (1)", "conclusion": "success"})
                    result["total_count"] = len(jobs)
                return result

            self.assertEqual(main_repeat.gate(dict(ENV, WORKFLOW=WINDOW), partial)[0], "true")
            with self.assertRaisesRegex(ValueError, "window job"):
                main_repeat.left_out(partial, REPO, run(1, "push", WINDOW))

    def test_older_release_uses_its_own_window_matrix(self):
        api = WindowApi([], {1: ["success"]})
        old = (ROOT / ci_impact.CATALOGUE_PATH).read_bytes().replace(b"normal-and-package (2)",
                                                                    b"normal-and-package (old)")

        def get(path):
            if "/jobs?" in path:
                result = api.get(path)
                for job in result["jobs"]:
                    if job["name"] == "normal-and-package (2)":
                        job["name"] = "normal-and-package (old)"
                return result
            self.assertEqual(path, f"/repos/{REPO}/contents/.github/ci-impact.toml?ref={SHA}")
            return {"encoding": "base64", "content": base64.encodebytes(old).decode()}

        with self.assertRaisesRegex(ValueError, "window job"):
            main_repeat.left_out(get, REPO, run(1, "push", WINDOW))
        with mock.patch.dict(main_repeat.os.environ, GITHUB_SHA="b" * 40):
            self.assertFalse(main_repeat.left_out(get, REPO, run(1, "push", WINDOW)))

    def test_restarts_other_refs_and_errors_run_every_job(self):
        passed = ([run()], {1: ["success"]})
        self.assertEqual(self.answer(*passed, GITHUB_RUN_ATTEMPT="2"), "true")
        self.assertEqual(self.answer(*passed, GITHUB_REF="refs/heads/other"), "true")
        self.assertEqual(self.answer(*passed, GITHUB_EVENT_NAME="workflow_dispatch"), "true")

        def broken(path):
            raise OSError("no%0Aanswer\n")
        state, reason = main_repeat.gate(ENV, broken)
        self.assertEqual(state, "true")
        self.assertNotRegex(reason, r"\n|%(?!25)")

        for listing in ("/jobs?", "event=merge_group"):  # each listing alone
            def incomplete(path, listing=listing):
                answer = Api(*passed).get(path)
                return {**answer, "total_count": answer["total_count"] + (listing in path)}
            with self.subTest(listing=listing):
                self.assertEqual(main_repeat.gate(ENV, incomplete)[0], "true")


class RoundTests(TestCase):
    def setUp(self):
        self.enterContext(mock.patch.dict(main_repeat.os.environ, GITHUB_SHA=SHA))

    def full(self, api, expected=("nas-core.yml",), limit=10 ** 6):
        clock = iter(range(0, 10 ** 9, 600))
        with redirect_stdout(io.StringIO()), mock.patch.object(main_repeat, "ROUND_SECONDS", limit):
            return main_repeat.full_round(api.get, api.post, REPO, SHA, set(expected),
                                          sleep=lambda seconds: None, clock=lambda: next(clock))

    def test_restarts_exactly_what_was_left_out(self):
        real = ".github/workflows/codeql.yml"
        api = Api([run(1, "push"), run(2, "push", real)], {1: ["skipped"], 2: ["success", "skipped"]})
        self.assertEqual(self.full(api), [])
        self.assertEqual(api.posts, [1])

    def test_full_round_restarts_a_partial_window_run_once_and_checks_the_result(self):
        for still_partial in (False, True):
            with self.subTest(still_partial=still_partial):
                api = WindowApi([run(1, "push", WINDOW + "@refs/heads/main")], {1: ["success", "skipped"]})
                if still_partial:
                    def restart(path):
                        api.posts.append(path)
                        api.runs[0]["run_attempt"] += 1
                    api.post = restart
                failures = self.full(api, ("native-window-session.yml",))
                self.assertEqual(len(api.posts), 1)
                self.assertEqual([item["id"] for item in failures], [1] if still_partial else [])

    def test_window_replay_requires_an_omission_in_a_successful_run(self):
        for result, jobs in (("success", ["success"]), ("failure", ["failure", "skipped"])):
            api = WindowApi([run(1, "push", WINDOW, conclusion=result)], {1: jobs})
            self.assertEqual(bool(self.full(api, ("native-window-session.yml",))), result == "failure")
            self.assertEqual(api.posts, [])
        for jobs in ([], ["success", None], ["skipped", "failure"]):
            api = WindowApi([run(1, "push", WINDOW)], {1: jobs})
            with self.assertRaisesRegex(ValueError, "inconsistent window"):
                self.full(api, ("native-window-session.yml",))
            self.assertEqual(api.posts, [])

    def test_restarts_a_run_that_a_newer_landing_replaced_but_never_a_failure(self):
        ci = ".github/workflows/ci.yml"
        for jobs, restarted in (([], True), (["success", "cancelled"], True), (["failure", "cancelled"], False)):
            with self.subTest(jobs=jobs):
                api = Api([run(1, "push"), run(2, "push", ci, conclusion="cancelled")], {1: ["success"], 2: jobs})
                self.assertEqual([item["id"] for item in self.full(api)], [] if restarted else [2])
                self.assertEqual(api.posts, [2] if restarted else [])

    def test_an_error_around_the_round_is_reported_too(self):
        def broken(path):
            asked.append(path)
            if "main-round.yml" in path:
                return {"workflow_runs": []}
            raise OSError("HTTP 500")
        asked, bodies = [], []
        with (mock.patch.object(main_repeat, "client", return_value=(broken, None)),
              mock.patch.object(main_repeat, "publish", side_effect=lambda get, repo, token, body: bodies.append(body) or "url"),
              mock.patch.dict(main_repeat.os.environ, {"GH_TOKEN": "t", "GITHUB_REPOSITORY": REPO, "GITHUB_RUN_ID": "9"}),
              redirect_stdout(io.StringIO())):
            main_repeat.os.environ.pop("ROUND_SHA", None)
            self.assertEqual(main_repeat.main(["round"]), 1)
        self.assertIn("the newest commit did not pass", bodies[0])
        self.assertEqual(bodies[0].count("HTTP 500"), 2)
        self.assertNotIn("None", "".join(asked))

    def test_failures_are_returned_whether_restarted_or_not(self):
        api = Api([run(1, "push")], {1: ["skipped"]}, restarted="failure")
        self.assertEqual([item["id"] for item in self.full(api)], [1])
        api = Api([run(1, "push", conclusion="failure")], {1: ["failure"]})
        self.assertEqual([item["id"] for item in self.full(api)], [1])
        self.assertEqual(api.posts, [])
        # A restart that leaves its jobs out again has tested nothing.
        api = Api([run(1, "push")], {1: ["skipped"]})
        api.post = lambda path: api.runs[0].update(run_attempt=2)
        self.assertEqual([item["id"] for item in self.full(api)], [1])

    def test_a_missing_workflow_or_an_endless_run_never_passes(self):
        with self.assertRaisesRegex(ValueError, "native-rtc.yml"):
            self.full(Api([run(1, "push")], {1: ["success"]}), ("nas-core.yml", "native-rtc.yml"))
        api = Api([run(1, "push", status="in_progress", conclusion=None)], {1: [None]})
        self.assertEqual([item["id"] for item in self.full(api, limit=3000)], [1])
        api = Api([run(1, "push")], {1: ["skipped"]})
        api.post = lambda path: None
        self.assertEqual([item["id"] for item in self.full(api, limit=3000)], [1])

    def test_waits_while_github_still_lists_the_old_attempt(self):
        api, late = Api([run(1, "push")], {1: ["skipped"]}, restarted="failure"), []
        restart, listing = api.post, api.get
        api.post = late.append

        def get(path):
            answer = listing(path)
            if late and "/jobs?" not in path:  # this answer is still the old one
                restart(late.pop())
            return answer
        api.get = get
        self.assertEqual([item["conclusion"] for item in self.full(api)], ["failure"])

    def test_one_bad_answer_does_not_end_the_round(self):
        api = Api([run(1, "push")], {1: ["skipped"]})
        answers = iter([OSError("gone"), ValueError("incomplete")])
        good = api.get

        def get(path):
            problem = next(answers, None)
            if problem:
                raise problem
            return good(path)
        api.get = get
        self.assertEqual(self.full(api), [])

    def test_the_report_names_runs_and_landings_without_notifying_anyone(self):
        commits = [{"sha": "c" * 40, "commit": {"message": "fix: `x` for @someone (#12)\n\nbody"}}]
        text = main_repeat.report(SHA, [run(7, "push", conclusion="failure")], "2026-12-22T01:17:00Z", commits,
                                  "https://x/round", "OSError: `no` answer")
        self.assertIn("https://x/7), attempt 1: failure", text)
        self.assertIn(f"- {'c' * 40} `fix: 'x' for @someone (#12)`", text)
        self.assertIn("`OSError: 'no' answer`", text)
        self.assertNotIn("body", text)

    def test_a_cut_list_of_landings_says_so_also_before_the_first_good_round(self):
        def get(path):
            size = int(path.split("per_page=")[1])
            return {"workflow_runs": []} if "main-round.yml" in path else [
                {"sha": "c" * 40, "commit": {"message": "fix: x"}}] * size
        self.assertIn("older landings are not listed", main_repeat.report(
            SHA, [], *main_repeat.landings(get, REPO, SHA), "https://x/round"))


class WorkflowTests(TestCase):
    """What makes a queue run a proof for main, checked against the real workflows."""

    @classmethod
    def setUpClass(cls):
        cls.catalogue = tomllib.loads((ROOT / ".github/ci-impact.toml").read_text(encoding="utf-8"))
        cls.gated = main_repeat.gated_workflows()

    def load(self, name):
        return yaml.load((ROOT / ".github/workflows" / name).read_text(encoding="utf-8"), Loader=yaml.BaseLoader)

    def test_the_gated_workflows_are_found_and_start_on_the_same_landings(self):
        self.assertGreaterEqual(len(self.gated), 18)
        filters = {tuple(self.load(name)["on"]["push"]["paths-ignore"]) for name in self.gated}
        self.assertEqual(len(filters), 1)
        for name in self.gated:
            self.assertEqual(set(self.load(name)["on"]["push"]), {"branches", "paths-ignore"}, name)

    def test_each_job_starts_on_a_landing_exactly_when_it_starts_in_the_queue(self):
        for entry in self.catalogue["workflow"]:
            if entry["path"].split("/")[-1] not in self.gated:
                continue
            jobs = {job["id"]: job for job in entry["job"]}
            for job_id, job in jobs.items():
                if job["activation"] != "automatic":
                    continue
                with self.subTest(workflow=entry["path"], job=job_id):
                    starts = [ci_impact.job_runs(jobs, job_id, event) for event in ("merge_group", "push")]
                    self.assertIsNotNone(starts[0])
                    self.assertEqual(starts[0], starts[1])

    def test_every_window_job_is_expected_in_a_full_round(self):
        workflow = next(w for w in self.catalogue["workflow"] if w["path"] == WINDOW)
        jobs = {job["id"]: job for job in workflow["job"]}
        self.assertEqual(set(jobs), set(self.load("native-window-session.yml")["jobs"]))
        for job_id, job in jobs.items():
            self.assertEqual(job["activation"], "automatic", job_id)
            for event in ("push", "merge_group"):
                self.assertIs(ci_impact.job_runs(jobs, job_id, event), True, (event, job_id))

    def test_no_step_tests_less_in_the_queue_than_on_main(self):
        same = ("github.event_name == 'workflow_dispatch' && inputs.full_evidence", '"$GITHUB_EVENT_NAME" != pull_request ')
        for name in self.gated:
            for job_id, job in self.load(name)["jobs"].items():
                if job_id == ci_impact.GATE_JOB:
                    continue
                text = yaml.dump({key: value for key, value in job.items() if key != "if"}, width=10 ** 6)
                for known in same:
                    text = text.replace(known, "").replace(known.replace("'", "''"), "").replace(known.replace('"', '\\"'), "")
                with self.subTest(workflow=name, job=job_id):
                    self.assertNotRegex(text, r"(?i)event_name|merge_group|github\.event\b|github\.ref\b|GITHUB_REF\b")


if __name__ == "__main__":
    main()
