"""Unit tests for conservative GitHub Projects classification (no network)."""

import contextlib
import io
import os
import sys
import unittest
from pathlib import Path
import unittest.mock as mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import project_classification as pc  # noqa: E402


class ClassificationTests(unittest.TestCase):
    def test_trusted_prefixes(self):
        self.assertEqual(
            pc.classify("feat(veld): integrate workspace", []),
            {"Work Type": "Feature", "Subsystem": "UI"},
        )
        self.assertEqual(
            pc.classify("docs: update README", []),
            {"Work Type": "Documentation", "Subsystem": "Documentation"},
        )
        self.assertEqual(
            pc.classify("fix(memory): reject invalid mapping", []),
            {"Work Type": "Bug", "Subsystem": "Memory"},
        )

    def test_priority_effort_and_dates_remain_specialist_owned(self):
        for priority in ("p0", "p1", "p2", "p3", "urgent", "high", "medium", "low"):
            with self.subTest(priority=priority):
                self.assertEqual(
                    pc.classify("fix(kernel): critical issue", [f"priority:{priority}"]),
                    {"Work Type": "Bug", "Subsystem": "Kernel"},
                )
        suggestions = pc.classify("feat(kernel): complex rewrite", [])
        for field in ("Priority", "Effort", "Start date", "Target date"):
            self.assertNotIn(field, suggestions)

    def test_legacy_priority_project_field_is_not_written(self):
        entry = item(issue(labels=["priority:p0"]))
        fields = {"Priority": {"id": "fp", "options": [
            {"id": "p0", "name": "P0 Critical"},
            {"id": "urgent", "name": "Urgent"},
        ]}}
        self.assertEqual(pc.proposed_updates(entry, fields), [])

    def test_hardware_and_networking_require_exact_scopes(self):
        for expected, scopes in (
            ("Hardware", ("hw", "hardware", "drivers")),
            ("Networking", ("net", "network", "networking")),
        ):
            for scope in scopes:
                with self.subTest(scope=scope):
                    self.assertEqual(pc.classify(f"fix({scope}): work", []),
                                     {"Work Type": "Bug", "Subsystem": expected})
                    self.assertEqual(pc.classify("Untyped issue", [f"area:{scope}"]),
                                     {"Subsystem": expected})
        for scope in ("hw-ish", "drivers-extra", "networking-extra", "internet"):
            with self.subTest(scope=scope):
                self.assertNotIn("Subsystem", pc.classify(f"feat({scope}): work", []))
        self.assertNotIn("Subsystem", pc.classify("fix(hw): work", ["area:net"]))

    def test_conflicting_signals_are_not_guessed(self):
        self.assertNotIn(
            "Subsystem",
            pc.classify("feat(kernel): work", ["subsystem:storage"]),
        )
        self.assertNotIn(
            "Work Type",
            pc.classify("feat(ui): work", ["type:bug"]),
        )

    def test_do_not_overwrite_existing_values(self):
        item = {
            "content": {"title": "feat(veld): create shell", "number": 42,
                        "labels": {"nodes": []}},
            "fieldValues": {"pageInfo": {"hasNextPage": False}, "nodes": [
                {"name": "Bug", "field": {"name": "Work Type"}}
            ]},
        }
        fields = {
            "Work Type": {"id": "f1", "options": [{"id": "o1", "name": "Feature"}]},
            "Subsystem": {"id": "f2", "options": [{"id": "o2", "name": "UI"}]},
        }
        self.assertEqual(
            pc.proposed_updates(item, fields),
            [("Subsystem", "UI", "f2", "o2")],
        )

    def test_missing_field_or_option_remains_unmodified(self):
        item = {
            "content": {"title": "feat(kernel): work", "number": 7,
                        "labels": {"nodes": []}},
            "fieldValues": {"pageInfo": {"hasNextPage": False}, "nodes": []},
        }
        self.assertEqual(pc.proposed_updates(item, {}), [])

    def test_subsystem_updates_require_a_blank_field_and_existing_option(self):
        for scope, expected in (("hw", "Hardware"), ("net", "Networking")):
            with self.subTest(scope=scope):
                content = issue()
                content["title"] = f"feat({scope}): work"
                entry = item(content)
                field = {"id": "fsub", "options": [{"id": "osub", "name": expected}]}
                self.assertEqual(pc.proposed_updates(entry, {"Subsystem": field}),
                                 [("Subsystem", expected, "fsub", "osub")])
                self.assertEqual(pc.proposed_updates(entry, {"Subsystem": {
                    "id": "fsub", "options": [{"id": "old", "name": "Kernel"}],
                }}), [])
                entry["fieldValues"]["nodes"].append(
                    {"name": "Kernel", "field": {"name": "Subsystem"}})
                self.assertEqual(pc.proposed_updates(entry, {"Subsystem": field}), [])


STATUS = {"id": "fs", "options": [
    {"id": "s-back", "name": "Backlog"},
    {"id": "s-ready", "name": "Ready"},
    {"id": "s-prog", "name": "In Progress"},
    {"id": "s-rev", "name": "In Review"},
    {"id": "s-block", "name": "Blocked"},
    {"id": "s-done", "name": "Done"},
    {"id": "s-closed", "name": "Closed"},
]}


def pr(state="OPEN", draft=False, labels=(), number=1):
    return {"__typename": "PullRequest", "id": f"PR{number}", "number": number,
            "title": "chore: work", "state": state, "isDraft": draft,
            "repository": {"nameWithOwner": "BaryonOS/BaryonOS"},
            "labels": {"nodes": [{"name": n} for n in labels]}}


def issue(state="OPEN", reason=None, labels=(), number=2):
    return {"__typename": "Issue", "id": f"I{number}", "number": number,
            "title": "Untyped issue", "state": state, "stateReason": reason,
            "repository": {"nameWithOwner": "BaryonOS/BaryonOS"},
            "labels": {"nodes": [{"name": n} for n in labels]}}


def item(content, status=None, item_id="item"):
    values = [{"name": status, "field": {"name": "Status"}}] if status else []
    return {"id": item_id, "content": content, "fieldValues": {"nodes": values, "pageInfo": {"hasNextPage": False}}}


def status_update(entry, fields=None):
    updates = pc.proposed_updates(entry, {"Status": STATUS} if fields is None else fields)
    return [u[1] for u in updates if u[0] == "Status"]


class StatusDerivationTests(unittest.TestCase):
    def test_empty_status_is_initialised_from_observed_facts(self):
        self.assertEqual(status_update(item(pr(draft=True))), ["In Progress"])
        self.assertEqual(status_update(item(pr())), ["In Review"])
        self.assertEqual(status_update(item(issue())), ["Backlog"])
        self.assertEqual(status_update(item(pr(labels=["blocked"]))),
                         ["Blocked"])
        self.assertEqual(status_update(item(issue(labels=["status:blocked"]))),
                         ["Blocked"])

    def test_nonterminal_statuses_are_preserved_across_draft_and_label_changes(self):
        for status in ("Backlog", "Todo", "Ready", "In Progress", "In Review",
                       "Blocked", "Parked"):
            for labels in ([], ["blocked"], ["status:blocked"]):
                for content in (pr(draft=True, labels=labels), pr(labels=labels),
                                issue(labels=labels)):
                    with self.subTest(status=status, content=content):
                        self.assertEqual(status_update(item(content, status)), [])

    def test_confirmed_completion_overrides_every_previous_status(self):
        for status in (None, "Backlog", "Ready", "In Progress", "In Review",
                       "Blocked", "Parked", "Closed"):
            for content in (pr("MERGED", labels=["blocked"]),
                            issue("CLOSED", "COMPLETED", labels=["blocked"])):
                with self.subTest(status=status, content=content):
                    self.assertEqual(status_update(item(content, status)), ["Done"])

    def test_other_closures_never_claim_completion(self):
        missing_reason = issue("CLOSED")
        del missing_reason["stateReason"]
        contents = [pr("CLOSED"), missing_reason]
        contents += [issue("CLOSED", reason) for reason in
                     (None, "", "NOT_PLANNED", "DUPLICATE", "UNKNOWN")]
        for status in (None, "Backlog", "Ready", "In Progress", "In Review",
                       "Blocked", "Parked", "Done"):
            for content in contents:
                with self.subTest(status=status, content=content):
                    self.assertEqual(status_update(item(content, status)), ["Closed"])

    def test_reopened_items_reset_only_terminal_statuses(self):
        for status in ("Done", "Closed", "done", "closed"):
            for content, expected in ((pr(), "In Review"),
                                      (pr(draft=True), "In Progress"),
                                      (issue(), "Backlog"),
                                      (pr(labels=["blocked"]), "Blocked"),
                                      (issue(labels=["status:blocked"]), "Blocked")):
                with self.subTest(status=status, content=content):
                    self.assertEqual(status_update(item(content, status)), [expected])

    def test_no_change_when_status_already_matches(self):
        self.assertEqual(status_update(item(pr("MERGED"), "Done")), [])
        self.assertEqual(status_update(item(issue("CLOSED", "COMPLETED"), "Done")), [])
        self.assertEqual(status_update(item(pr("CLOSED"), "Closed")), [])
        self.assertEqual(status_update(item(issue("CLOSED"), "closed")), [])
        self.assertEqual(status_update(item(pr(), "in review")), [])

    def test_missing_option_falls_back_or_skips(self):
        default = {"id": "fs", "options": [
            {"id": "a", "name": "Todo"}, {"id": "b", "name": "In Progress"},
            {"id": "c", "name": "Done"}]}
        self.assertEqual(status_update(item(pr()), {"Status": default}), ["In Progress"])
        self.assertEqual(status_update(item(pr(labels=["blocked"])), {"Status": default}),
                         [])
        self.assertEqual(status_update(item(issue()), {"Status": default}), ["Todo"])
        self.assertEqual(status_update(item(pr("CLOSED"), "Done"), {"Status": default}),
                         [])
        self.assertEqual(status_update(item(issue("CLOSED"), "Done"), {"Status": default}),
                         [])
        self.assertEqual(status_update(item(pr()), {}), [])

    def test_unknown_content_is_ignored(self):
        self.assertIsNone(pc.derive_status({"__typename": "DraftIssue"}, [], ""))
        self.assertEqual(pc.proposed_updates({"content": None}, {"Status": STATUS}), [])
        self.assertEqual(status_update(item(pr(state="UNKNOWN"), "Done")), [])
        self.assertEqual(status_update(item(issue(state=None), "Done")), [])


class FakeGitHub:
    """In-memory Projects V2 endpoint that counts mutations."""

    def __init__(self, items, open_issues, open_prs, page_size=2, project=True):
        self.items, self.page_size, self.project = list(items), page_size, project
        self.open = {"issues": open_issues, "pullRequests": open_prs}
        self.mutations = []

    def __call__(self, token, query, variables):
        if query is pc.PROJECT_QUERY:
            if not self.project:
                return {"organization": {"projectV2": None}}
            start = int(variables["cursor"] or 0)
            page = self.items[start:start + self.page_size]
            more = start + self.page_size < len(self.items)
            return {"organization": {"projectV2": {
                "id": "P",
                "fields": {"nodes": [{"name": "Status", **STATUS}, {}]},
                "items": {"totalCount": len(self.items), "nodes": page, "pageInfo": {
                    "hasNextPage": more,
                    "endCursor": str(start + self.page_size) if more else None}},
            }}}
        if query is pc.CONTENT_QUERY:
            return {"node": next((row for group in self.open.values() for row in group
                                  if row["id"] == variables["content"]), None)}
        if query is pc.ITEM_QUERY:
            return {"node": next((row for row in self.items if row["id"] == variables["item"]), None)}
        if query is pc.UPDATE_QUERY:
            self.mutations.append(("update", variables["item"], variables["option"]))
            for entry in self.items:
                if entry["id"] == variables["item"]:
                    name = next(o["name"] for o in STATUS["options"]
                                if o["id"] == variables["option"])
                    entry["fieldValues"]["nodes"] = [
                        {"name": name, "field": {"name": "Status"}}]
            return {}
        if query is pc.ADD_QUERY:
            self.mutations.append(("add", variables["content"]))
            if not any((e["content"] or {}).get("id") == variables["content"]
                       for e in self.items):
                content = next(n for group in self.open.values() for n in group
                               if n["id"] == variables["content"])
                self.items.append(item(content, item_id="new-" + content["id"]))
            return {}
        connection = "issues" if "issues(" in query else "pullRequests"
        rows = self.open[connection]
        start = int(variables["cursor"] or 0)
        end = start + self.page_size
        return {"repository": {connection: {
            "totalCount": len(rows), "nodes": rows[start:end],
            "pageInfo": {"hasNextPage": end < len(rows),
                         "endCursor": str(end) if end < len(rows) else None}}}}


def run_quietly(fake, **kwargs):
    out = io.StringIO()
    with mock.patch.object(pc, "graphql", fake), contextlib.redirect_stdout(out):
        pc.run("token", "BaryonOS", "BaryonOS/BaryonOS", 5,
               kwargs.pop("limit", None), **kwargs)
    return out.getvalue()


class SynchronisationTests(unittest.TestCase):
    def fixture(self):
        return FakeGitHub(
            items=[item(pr("MERGED", number=1), "In Review", "i1"),
                   item(issue(number=2), None, "i2"),
                   item(None, None, "redacted")],
            open_issues=[issue(number=2), issue(number=3)],
            open_prs=[pr(number=4)],
        )

    def test_dry_run_reports_without_mutating(self):
        fake = self.fixture()
        output = run_quietly(fake, apply=False)
        self.assertEqual(fake.mutations, [])
        self.assertIn("DRY-RUN #1: Status = Done", output)
        self.assertIn("DRY-RUN #3: add to project", output)
        self.assertIn("DRY-RUN #4: add to project", output)
        self.assertNotIn("#2: add", output)

    def test_apply_is_idempotent_across_repeated_runs(self):
        fake = self.fixture()
        run_quietly(fake, apply=True)
        self.assertEqual(sorted(m[1] for m in fake.mutations if m[0] == "add"),
                         ["I3", "PR4"])
        first = len(fake.mutations)
        run_quietly(fake, apply=True)  # adds statuses for the two new items
        run_quietly(fake, apply=True)
        settled = len(fake.mutations)
        run_quietly(fake, apply=True)
        self.assertEqual(len(fake.mutations), settled)
        self.assertGreater(settled, first)
        added = [e for e in fake.items if e["id"].startswith("new-")]
        self.assertEqual(len(added), 2)

    def test_recurring_sync_does_not_take_over_specialist_statuses(self):
        fake = FakeGitHub(
            items=[item(pr(), "In Progress", "i1"),
                   item(pr(draft=True), "In Review", "i2"),
                   item(issue(), "Blocked", "i3"),
                   item(issue(labels=["blocked"]), "Ready", "i4")],
            open_issues=[], open_prs=[],
        )
        run_quietly(fake, apply=True, add_missing=False)
        fake.items[0]["content"]["isDraft"] = True
        fake.items[1]["content"]["labels"]["nodes"] = [{"name": "blocked"}]
        run_quietly(fake, apply=True, add_missing=False)
        self.assertEqual(fake.mutations, [])

    def test_default_scan_reconciles_membership_beyond_1000_items(self):
        issues = [issue(number=n) for n in range(1, 1002)]
        prs = [pr(number=n) for n in range(1002, 2003)]
        items = [item(node, "Blocked", node["id"]) for node in issues[:-1] + prs[:-1]]
        items.append(item(pr("MERGED", number=2003), "In Review", "merged"))
        fake = FakeGitHub(items, issues, prs, page_size=50)
        with mock.patch.dict(os.environ, {"BARYON_PROJECTS_TOKEN": "x"}, clear=True), \
                mock.patch.object(sys, "argv", ["project_classification.py", "--apply"]), \
                mock.patch.object(pc, "graphql", fake), mock.patch.object(pc, "report_hygiene"), \
                contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(pc.main(), 0)
        self.assertCountEqual(fake.mutations, [
            ("update", "merged", "s-done"), ("add", "I1001"), ("add", "PR2002")])

    def test_specialist_change_during_membership_scan_wins(self):
        fake = FakeGitHub([item(pr(), None, "pending")], [], [pr()])

        def changing(token, query, variables):
            if "pullRequests(" in query:
                fake.items[0] = item(pr(), "Blocked", "pending")
            return fake(token, query, variables)

        run_quietly(changing, apply=True)
        self.assertEqual(fake.mutations, [])
        self.assertEqual(fake.items[0]["fieldValues"]["nodes"][0]["name"], "Blocked")

    def test_transferred_item_and_closed_or_transferred_additions_are_skipped(self):
        fake = FakeGitHub([item(issue(number=1), None, "pending")],
                          [issue(number=1), issue(number=2), issue(number=3)], [pr(number=4)])

        def changing(token, query, variables):
            if "pullRequests(" in query:
                fake.items[0]["content"]["repository"]["nameWithOwner"] = "other/repository"
                fake.open["issues"][1]["state"] = "CLOSED"
                fake.open["issues"][2]["repository"]["nameWithOwner"] = "other/repository"
            return fake(token, query, variables)

        run_quietly(changing, apply=True)
        self.assertEqual(fake.mutations, [("add", "PR4")])

    def test_incomplete_field_values_cannot_authorise_an_update(self):
        entry = item(pr(), None)
        entry["fieldValues"]["pageInfo"]["hasNextPage"] = True
        fake = FakeGitHub([entry], [], [pr()])
        with self.assertRaises(RuntimeError):
            run_quietly(fake, apply=True)
        self.assertEqual(fake.mutations, [])

    def test_count_change_restarts_membership_before_writing(self):
        fake = self.fixture()
        fake.open["issues"].append(issue(number=5))
        starts = 0

        def changing(token, query, variables):
            nonlocal starts
            if query is pc.PROJECT_QUERY and variables["cursor"] is None:
                starts += 1
                self.assertEqual(fake.mutations, [])
            if "issues(" in query and variables["cursor"] == "2" and starts == 1:
                # The board also changed. Retrying just the last page would
                # apply an obsolete update and add an existing item again.
                fake.items[0] = item(issue(number=3), "In Review", "i3")
                fake.open["issues"].append(issue(number=6))
            return fake(token, query, variables)

        run_quietly(changing, apply=True)
        self.assertEqual(starts, 2)
        self.assertEqual([m for m in fake.mutations if m[0] == "add"],
                         [("add", "I5"), ("add", "I6"), ("add", "PR4")])
        self.assertFalse(any(m[1] == "i1" for m in fake.mutations))

    def test_invalid_count_is_not_retried(self):
        fake = self.fixture()
        calls = 0

        def invalid(token, query, variables):
            nonlocal calls
            calls += 1
            data = fake(token, query, variables)
            data["organization"]["projectV2"]["items"]["totalCount"] = True
            return data

        with self.assertRaises(RuntimeError):
            run_quietly(invalid, apply=True)
        self.assertEqual(calls, 1)
        self.assertEqual(fake.mutations, [])

    def test_incomplete_pages_never_add_items(self):
        for connection in ("items", "issues", "pullRequests"):
            for problem in ("short", "missing", "repeat", "null", "duplicate", "changed"):
                with self.subTest(connection=connection, problem=problem):
                    fake = FakeGitHub([item(pr("MERGED"), "In Review", "early")] +
                                      [item(None, item_id=str(n)) for n in range(4)],
                                      [issue(number=n) for n in range(1, 6)],
                                      [pr(number=n) for n in range(6, 11)])

                    def incomplete(token, query, variables):
                        data = fake(token, query, variables)
                        root = data.get("repository") or data["organization"]["projectV2"]
                        if connection in root and variables["cursor"] == "2":
                            page = root[connection]
                            if problem == "short":
                                page["pageInfo"]["hasNextPage"] = False
                            elif problem == "missing":
                                page["pageInfo"]["endCursor"] = None
                            elif problem == "repeat":
                                page["pageInfo"]["endCursor"] = "2"
                            elif problem == "null":
                                page["nodes"][0] = None
                            elif problem == "duplicate":
                                page["nodes"][0] = page["nodes"][1]
                            else:
                                page["totalCount"] += 1
                        return data

                    with self.assertRaises(RuntimeError):
                        run_quietly(incomplete, apply=True)
                    self.assertEqual(fake.mutations, [])

    def test_full_scan_keeps_per_run_addition_cap(self):
        fake = FakeGitHub([], [issue(number=n) for n in range(1, 1002)], [], page_size=100)
        run_quietly(fake, apply=True)
        self.assertEqual(fake.mutations, [("add", f"I{n}") for n in range(1, 51)])

    def test_truncated_scan_never_adds(self):
        fake = self.fixture()
        with self.assertRaisesRegex(RuntimeError, "truncated"):
            run_quietly(fake, apply=True, limit=1)
        self.assertEqual(fake.mutations, [])

    def test_add_missing_can_be_disabled(self):
        fake = self.fixture()
        run_quietly(fake, apply=True, add_missing=False)
        self.assertFalse([m for m in fake.mutations if m[0] == "add"])

    def test_missing_project_access_fails_closed(self):
        fake = FakeGitHub([], [], [], project=False)
        with self.assertRaises(RuntimeError):
            run_quietly(fake, apply=True)
        self.assertEqual(fake.mutations, [])

    def test_missing_content_deduplicates(self):
        nodes = [{"id": "A", "number": 1}, {"id": "B", "number": 2},
                 {"id": "B", "number": 2}]
        self.assertEqual(pc.missing_content({"A"}, nodes), [{"id": "B", "number": 2}])


class TokenHandlingTests(unittest.TestCase):
    def call_main(self, *args):
        env = {k: v for k, v in os.environ.items() if k != "BARYON_PROJECTS_TOKEN"}
        out, err = io.StringIO(), io.StringIO()
        with mock.patch.dict(os.environ, env, clear=True), \
                mock.patch.object(sys, "argv", ["project_classification.py", *args]), \
                contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            try:
                return pc.main(), out.getvalue()
            except SystemExit as exc:
                return exc.code, err.getvalue()

    def test_scheduled_run_without_token_is_skipped_with_warning(self):
        code, output = self.call_main("--skip-without-token")
        self.assertEqual(code, 0)
        self.assertIn("::warning::", output)

    def test_manual_run_without_token_fails(self):
        code, output = self.call_main()
        self.assertEqual(code, 2)
        self.assertIn("BARYON_PROJECTS_TOKEN is required", output)

    def test_rejected_token_returns_failure(self):
        def denied(token, query, variables):
            raise RuntimeError("GitHub GraphQL HTTP 401")
        out = io.StringIO()
        with mock.patch.dict(os.environ, {"BARYON_PROJECTS_TOKEN": "x"}), \
                mock.patch.object(pc, "graphql", denied), \
                mock.patch.object(sys, "argv", ["project_classification.py"]), \
                contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(pc.main(), 1)
        # The hygiene report still runs, and its own failure is one warning without PR text.
        self.assertIn("::warning::PR hygiene report skipped (RuntimeError).", out.getvalue())


def pull(number=7, title="docs(handoffs): refresh", body="Refs #494", labels=("documentation",),
         milestone=True, paths=("docs/progress/assessments/2026-11-27-x.json",), total=None,
         bot=False, draft=False):
    return {"id": f"PR{number}", "number": number, "title": title, "isDraft": draft, "body": body,
            "author": {"__typename": "Bot" if bot else "User"},
            "milestone": {"number": 1} if milestone else None,
            "labels": {"totalCount": len(labels), "nodes": [{"name": n} for n in labels]},
            "files": {"totalCount": len(paths) if total is None else total,
                      "nodes": [{"path": p} for p in paths]}}


class HygieneTests(unittest.TestCase):
    def test_complete_pull_request_passes(self):
        self.assertEqual(pc.pr_hygiene(pull()), ([], []))

    def test_each_missing_duty_is_named(self):
        node = pull(body="See the plan.", labels=(), milestone=False, paths=("tools/x.py",))
        self.assertEqual(pc.pr_hygiene(node),
                         (["labels", "milestone", "link", "assessment"], []))

    def test_bot_pull_requests_are_exempt(self):
        self.assertEqual(pc.pr_hygiene(pull(body="", labels=(), milestone=False, bot=True)),
                         ([], []))

    def test_ci_pull_requests_need_no_milestone(self):
        for title, labels in (("ci(merge-group): skip", ()), ("fix(ci): pin", ()),
                              ("chore: tidy", ("area:ci",))):
            node = pull(title=title, labels=labels or ("maintenance",), milestone=False)
            self.assertEqual(pc.pr_hygiene(node), ([], []), title)
        self.assertEqual(pc.pr_hygiene(pull(milestone=False)), (["milestone"], []))

    def test_issue_link_forms(self):
        for body in ("Refs #494", "Part of #12.", "Closes BaryonOS/BaryonOS#3", "fixes #9"):
            self.assertNotIn("link", pc.pr_hygiene(pull(body=body))[0], body)
        self.assertNotIn("link", pc.pr_hygiene(pull(body="Refs Other/repo#1, refs #2"))[0])
        for body in ("#494", "Refs 494", "", None, "Refs Other/repo#7", "Closes baryonos/other#3"):
            self.assertIn("link", pc.pr_hygiene(pull(body=body))[0], body)

    def test_cut_off_file_list_leaves_the_assessment_unknown(self):
        self.assertEqual(pc.pr_hygiene(pull(paths=("a.py",), total=101)), ([], ["assessment"]))
        node = pull()
        node["files"] = None
        self.assertEqual(pc.pr_hygiene(node), ([], ["assessment"]))
        nested = pull(paths=("docs/progress/assessments/old/x.json",))
        self.assertEqual(pc.pr_hygiene(nested), (["assessment"], []))

    def test_report_prints_numbers_and_rule_names_only(self):
        hostile = "::error::injected %0A title"
        fake = FakeGitHub([], [], [pull(number=9, title=hostile, body=hostile, labels=(),
                                        draft=True),
                                   pull(number=3, paths=("a.py",), total=500),
                                   pull(number=4)])
        out = io.StringIO()
        with mock.patch.object(pc, "graphql", fake), contextlib.redirect_stdout(out):
            pc.report_hygiene("token", "BaryonOS/BaryonOS")
        summary = ("::warning::PR hygiene: 1 of 3 open pull requests miss a per-PR duty "
                   "(report only; docs/handoffs/README.md).")
        self.assertEqual(out.getvalue().splitlines(), [
            "PR hygiene #3: unknown assessment",
            "PR hygiene #9 (draft): missing labels, link",
            summary,
        ])
        self.assertEqual(fake.mutations, [])


def on_board(node, project=5, fields=("Status", "Subsystem", "Work Type"), assignees=1,
             extra_items=0, owner="BaryonOS"):
    values = [{"name": "x", "field": {"name": f}} for f in fields]
    nodes = [{"project": {"number": project, "owner": {"login": owner}},
              "fieldValues": {"nodes": values}}]
    node["assignees"] = {"totalCount": assignees}
    node["projectItems"] = {"totalCount": len(nodes) + extra_items, "nodes": nodes}
    return node


def open_issue(number=11, labels=("enhancement",), milestone=True, priority="Medium", bot=False):
    return {"id": f"I{number}", "number": number, "title": "x",
            "author": {"__typename": "Bot" if bot else "User"},
            "milestone": {"number": 1} if milestone else None,
            "labels": {"totalCount": len(labels), "nodes": [{"name": n} for n in labels]},
            "issueFieldValues": {"nodes": [{"name": priority, "field": {"name": "Priority"}}]
                                 if priority else []}}


class BoardHygieneTests(unittest.TestCase):
    """Owner governance decision of 17 December 2026: Project #5 metadata duties."""

    def test_complete_items_pass(self):
        self.assertEqual(pc.pr_hygiene(on_board(pull()), 5), ([], []))
        self.assertEqual(pc.issue_hygiene(on_board(open_issue()), 5), ([], []))

    def test_each_board_duty_is_named(self):
        node = on_board(pull(), fields=("Status",), assignees=0)
        self.assertEqual(pc.pr_hygiene(node, 5), (["assignee", "subsystem", "work-type"], []))

    def test_item_in_another_project_is_missing_and_a_cut_list_is_unknown(self):
        self.assertEqual(pc.board_hygiene(on_board(pull(), project=4), 5), (["project"], []))
        self.assertEqual(pc.board_hygiene(on_board(pull(), project=4, extra_items=20), 5),
                         ([], ["project"]))
        self.assertEqual(pc.board_hygiene(pull(), 5), (["assignee", "project"], []))

    def test_cut_field_value_lists_are_unknown(self):
        node = on_board(pull(), fields=("Status",))
        node["projectItems"]["nodes"][0]["fieldValues"]["totalCount"] = 40
        self.assertEqual(pc.board_hygiene(node, 5), ([], ["subsystem", "work-type"]))
        node = on_board(open_issue(priority=None))
        node["issueFieldValues"]["totalCount"] = 25
        self.assertEqual(pc.issue_hygiene(node, 5), ([], ["priority"]))

    def test_other_value_types_do_not_make_a_list_look_cut(self):
        # A date or text value comes back as {} from the single-select fragment.
        node = on_board(pull(), fields=())
        node["projectItems"]["nodes"][0]["fieldValues"] = {"totalCount": 1, "nodes": [{}]}
        self.assertEqual(pc.board_hygiene(node, 5), (["status", "subsystem", "work-type"], []))
        node = on_board(open_issue(priority=None))
        node["issueFieldValues"] = {"totalCount": 1, "nodes": [{}]}
        self.assertEqual(pc.issue_hygiene(node, 5), (["priority"], []))

    def test_another_organisations_project_five_does_not_count(self):
        node = on_board(pull(), owner="SomeoneElse")
        self.assertEqual(pc.board_hygiene(node, 5), (["project"], []))
        self.assertEqual(pc.board_hygiene(node, 5, "SomeoneElse"), ([], []))

    def test_a_failing_issue_pass_keeps_the_pull_request_pass(self):
        fake = FakeGitHub([], [], [on_board(pull(number=4))])
        calls = []

        def flaky(token, query, variables):
            calls.append(query)
            if "issues(" in query:
                raise RuntimeError("no access")
            return fake(token, query, variables)
        out = io.StringIO()
        with mock.patch.object(pc, "graphql", flaky), contextlib.redirect_stdout(out):
            pc.report_hygiene("token", "BaryonOS/BaryonOS", 5)
        self.assertEqual(out.getvalue().splitlines()[-1],
                         "::warning::Issue hygiene report skipped (RuntimeError).")
        self.assertIn("PR hygiene: 0 of 1", out.getvalue())

    def test_issue_duties(self):
        node = on_board(open_issue(labels=(), milestone=False, priority=None))
        self.assertEqual(pc.issue_hygiene(node, 5), (["labels", "milestone", "priority"], []))
        self.assertEqual(pc.issue_hygiene(open_issue(labels=(), bot=True), 5), ([], []))

    def test_without_a_project_the_board_duties_are_not_checked(self):
        self.assertEqual(pc.pr_hygiene(pull()), ([], []))

    def test_report_covers_issues_with_numbers_only(self):
        hostile = "::error::injected %0A title"
        bad = on_board(open_issue(number=8, priority=None), fields=())
        bad["title"] = hostile
        fake = FakeGitHub([], [on_board(open_issue(number=12)), bad], [on_board(pull(number=4))])
        out = io.StringIO()
        with mock.patch.object(pc, "graphql", fake), contextlib.redirect_stdout(out):
            pc.report_hygiene("token", "BaryonOS/BaryonOS", 5)
        self.assertEqual(out.getvalue().splitlines(), [
            "::warning::PR hygiene: 0 of 1 open pull requests miss a per-PR duty "
            "(report only; docs/handoffs/README.md).",
            "Issue hygiene #8: missing priority, status, subsystem, work-type",
            "::warning::Issue hygiene: 1 of 2 open issues miss a metadata duty "
            "(report only; Project governance of 17 December 2026).",
        ])
        self.assertEqual(fake.mutations, [])


if __name__ == "__main__":
    unittest.main()
