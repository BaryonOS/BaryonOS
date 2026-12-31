"""Progress reporting invariants: no partial points, false evidence or stale views."""
import contextlib
import copy
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import progress


class ProgressReviewTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        (self.root / "docs").mkdir()
        (self.root / "evidence.txt").write_text("Synthetic host-test fixture only.\n")
        (self.root / "README.md").write_text("\n".join(progress.README_MARKERS) + "\n")
        (self.root / "docs/PROGRESS.md").write_text("\n".join(progress.RUBRIC_MARKERS) + "\n")
        self.path = self.root / "docs/progress.json"
        root_patch = patch.object(progress, "ROOT", self.root)
        data_patch = patch.object(progress, "DATA", self.path)
        root_patch.start()
        data_patch.start()
        self.addCleanup(root_patch.stop)
        self.addCleanup(data_patch.stop)
        self.data = {
            "schema_version": 1, "rubric_version": 1,
            "assessment": {"date": "2026-11-24", "source_commit": "a" * 40,
                           "branch": "test", "task": "Test report", "summary": "Synthetic fixture",
                           "previous_score": 0},
            "tracks": [{"id": "B", "title": "Test track", "points": 100,
                        "gates": [{"id": "B01", "title": "Test criterion", "points": 100,
                                   "acceptance": "All clauses must pass.", "status": "open", "evidence": []}]}],
            "delivery_review": {
                "method_version": 1, "date": "2026-11-23", "source_commit": "b" * 40,
                "scope": "One originally open synthetic criterion.",
                "criteria": [{"id": "B01", "remaining": "Native operation remains unproved.",
                              "requirements": [{"description": "Bounded host core", "implementation": "partial",
                                                "verification": ["host"], "observation": "Host fixture only.",
                                                "remaining": "Native integration.", "evidence": ["evidence.txt"]}]}],
            },
        }

    def load(self):
        self.path.write_text(json.dumps(self.data))
        return progress.load_progress()

    def item(self):
        return self.data["delivery_review"]["criteria"][0]["requirements"][0]

    def run_main(self, mode):
        output = io.StringIO()
        with patch.object(sys, "argv", ["progress.py", mode]), \
                contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            result = progress.main()
        return result, output.getvalue()

    def test_only_open_criteria_without_a_recent_review_warn(self):
        row = {"id": "B01", "remaining": "Open.", "requirements": []}
        data = {"delivery_review": {"date": "2026-12-01", "criteria": [row]},
                "tracks": [{"gates": [{"id": "B01", "status": "open"}]}]}
        day = progress.dt.date
        self.assertEqual("", progress.age_warning(data, day(2026, 12, 15)))
        self.assertIn("B01", progress.age_warning(data, day(2026, 12, 16)))
        row["remaining"] = "updated 2026-12-10 @abcdef0: Open."
        self.assertEqual("", progress.age_warning(data, day(2026, 12, 16)))
        self.assertIn("B01", progress.age_warning(data, day(2026, 12, 25)))
        data["tracks"][0]["gates"][0]["status"] = "accepted"
        self.assertEqual("", progress.age_warning(data, day(2026, 12, 25)))

    def test_implemented_and_native_inventory_never_awards_points(self):
        self.item().update(implementation="implemented", verification=["host", "native"])
        data = self.load()
        self.assertEqual(progress.total_score(data), 0)
        implemented, evidence = progress.delivery_counts(data)
        self.assertEqual(implemented["implemented"], 1)
        self.assertEqual(evidence["native"], 1)
        self.assertEqual(evidence["host"], 1)
        self.assertEqual(evidence["hardware"], 0)
        self.assertIn("**0/100 weighted points**", progress.delivery_summary(data))

    def test_acceptance_requires_its_own_evidence(self):
        self.data["tracks"][0]["gates"][0]["status"] = "accepted"
        with self.assertRaisesRegex(ValueError, "no points without an evidence reference"):
            self.load()

    def test_missing_unknown_and_absent_evidence_stay_visible(self):
        for state in ("missing", "unknown"):
            with self.subTest(state=state):
                self.item().update(implementation=state, verification=[], evidence=[])
                data = self.load()
                implementation, verification = progress.delivery_counts(data)
                self.assertEqual(implementation[state], 1)
                self.assertEqual(sum(verification.values()), 0)
                self.assertIn("No execution evidence", progress.delivery_block(data))

    def test_claims_require_references_and_evidence_levels_are_explicit(self):
        original = copy.deepcopy(self.item())
        invalid = (
            {"verification": ["native"], "evidence": []},
            {"verification": [], "evidence": [], "implementation": "implemented"},
            {"verification": ["host", "host"]},
            {"verification": ["passed"]},
            {"implementation": "almost_done"},
        )
        for changes in invalid:
            with self.subTest(changes=changes):
                self.item().clear()
                self.item().update(original, **changes)
                with self.assertRaises(ValueError):
                    self.load()

    def test_review_must_cover_each_open_criterion_without_duplicates(self):
        criteria = self.data["delivery_review"]["criteria"]
        duplicate = copy.deepcopy(criteria[0])
        criteria.append(duplicate)
        with self.assertRaisesRegex(ValueError, "duplicate reviewed criterion"):
            self.load()
        duplicate["id"] = "B02"
        with self.assertRaisesRegex(ValueError, "Unknown or duplicate"):
            self.load()
        criteria.pop()
        self.data["tracks"][0]["gates"].append({"id": "B02", "title": "Other", "points": 50,
                                               "status": "open", "acceptance": "Needs evidence.", "evidence": []})
        self.data["tracks"][0]["gates"][0]["points"] = 50
        with self.assertRaisesRegex(ValueError, "open criterion is missing"):
            self.load()

    def test_duplicate_requirements_and_table_breaks_rejected(self):
        criterion = self.data["delivery_review"]["criteria"][0]
        criterion["requirements"].append(copy.deepcopy(self.item()))
        with self.assertRaisesRegex(ValueError, "duplicate requirement"):
            self.load()
        criterion["requirements"].pop()
        for value in ("unsafe|cell", "unsafe\nrow", "<img>"):
            self.item()["observation"] = value
            with self.assertRaisesRegex(ValueError, "invalid requirement observation"):
                self.load()

    def test_paths_reject_absolute_traversal_noncanonical_and_symlink_escape(self):
        for value in (str(self.root / "evidence.txt"), "docs/../evidence.txt", "./evidence.txt",
                      "docs//file.txt", "../outside.txt", "missing.txt"):
            with self.subTest(value=value):
                self.assertFalse(progress.evidence_path(value))
        with tempfile.TemporaryDirectory() as outside:
            target = Path(outside) / "outside.txt"
            target.write_text("Outside repository")
            (self.root / "escape.txt").symlink_to(target)
            self.assertFalse(progress.evidence_path("escape.txt"))
        self.assertTrue(progress.evidence_path("evidence.txt"))

    def test_remote_references_cannot_escape_the_explicit_repository(self):
        prefix = "https://github.com/BaryonOS/BaryonOS/"
        for suffix in ("actions/runs/123/job/456", "pull/480#issuecomment-123",
                       "blob/" + "a" * 40 + "/src/lib.rs"):
            self.assertTrue(progress.review_reference(prefix + suffix))
        for value in ("https://example.com/proof", prefix + "blob/main/src/lib.rs",
                      prefix + "blob/" + "a" * 40 + "/../../other/repo/file",
                      prefix + "blob/" + "a" * 40 + "//file", prefix + "pull/1)![x](url"):
            with self.subTest(value=value):
                self.assertFalse(progress.review_reference(value))

    def test_snapshot_keeps_its_own_date_and_immutable_source_links(self):
        data = self.load()
        rendered = progress.delivery_block(data)
        self.assertIn("2026-11-23", rendered)
        self.assertNotIn("2026-11-24", rendered)
        self.assertIn("/blob/" + "b" * 40 + "/evidence.txt", rendered)
        self.assertNotIn("(../evidence.txt)", rendered)
        self.assertNotIn("/blob/" + "a" * 40, rendered)

    def test_review_prose_cannot_inject_markdown_links_or_images(self):
        self.item()["observation"] = "![proof](https://example.com) [other](file) **native**"
        rendered = progress.delivery_block(self.load())
        self.assertNotIn("![proof](", rendered)
        self.assertNotIn("[other](", rendered)
        self.assertIn(r"\*\*native\*\*", rendered)

    def test_write_check_roundtrip_and_stale_view_detection(self):
        self.load()
        self.assertEqual(self.run_main("--check")[0], 1)
        self.assertEqual(self.run_main("--write")[0], 0)
        self.assertEqual(self.run_main("--check")[0], 0)
        self.item()["observation"] = "A newer scoped observation."
        self.load()
        status, message = self.run_main("--check")
        self.assertEqual(status, 1)
        self.assertIn("docs/PROGRESS.md", message)
        self.assertEqual(self.run_main("--write")[0], 0)
        self.assertEqual(self.run_main("--check")[0], 0)

    def task_file(self, name="2026-11-25-pr-1-test.json", **over):
        record = {"date": "2026-11-25", "source_commit": "c" * 40, "assessment_basis": "parent_commit",
                  "branch": "topic", "task": "Unchanged-score task", "previous_score": 0,
                  "summary": "0/100 unchanged; host fixture only."}
        record.update(over)
        folder = self.root / progress.ASSESSMENTS
        folder.mkdir(parents=True, exist_ok=True)
        (folder / name).write_text(json.dumps(record))
        return folder / name

    def test_task_assessment_files_get_the_header_rules_and_change_no_view(self):
        """ADR-PROGRESS-ASSESSMENTS-20261125: per-PR files, full validation, central register untouched."""
        self.load()
        self.assertEqual(self.run_main("--write")[0], 0)
        views = {p: p.read_bytes() for p in (self.root / "README.md", self.root / "docs/PROGRESS.md")}
        self.task_file()
        self.task_file("2026-11-25-pr-2-other.json", task="A parallel task")
        status, message = self.run_main("--check")
        self.assertEqual(status, 0, message)
        self.assertIn("2 task assessment file(s)", message)
        self.assertEqual(views, {p: p.read_bytes() for p in views})
        self.assertEqual(len(self.load()["task_assessments"]), 2)

    def test_invalid_task_assessment_files_are_rejected(self):
        self.load()
        bad = [
            ({"date": "2026-11-5"}, "Invalid isoformat|Date must use YYYY-MM-DD"),
            ({"source_commit": "abc"}, "Full source commit is missing"),
            ({"branch": "a|b"}, "Invalid assessment field: branch"),
            ({"task": ""}, "Invalid assessment field: task"),
            ({"summary": "x\ny"}, "Invalid assessment field: summary"),
            ({"assessment_basis": ""}, "Invalid assessment field: assessment_basis"),
            ({"previous_score": None}, "records the unchanged score"),
            ({"previous_score": 101}, "Invalid previous score"),
            ({"previous_score": True}, "Invalid previous score"),
            ({"date": "2026-11-26"}, "file name date differs"),
            ({"extra": 1}, "fields must be exactly"),
        ]
        for over, fragment in bad:
            with self.subTest(over=over):
                path = self.task_file(**over)
                with self.assertRaisesRegex(ValueError, fragment):
                    progress.load_progress()
                path.unlink()
        for name in ("pr-1.json", "2026-11-25-PR.json", "2026-11-25-x.txt"):
            with self.subTest(name=name):
                path = self.task_file(name)
                with self.assertRaisesRegex(ValueError, "name must be"):
                    progress.load_progress()
                path.unlink()
        folder = self.root / progress.ASSESSMENTS
        for name, content, fragment in (("2026-11-25-list.json", "[]", "fields must be exactly"),
                                        ("2026-11-25-dup.json", '{"date": "2026-11-25", "date": "2026-11-25"}',
                                         "Duplicate key"),
                                        ("2026-11-25-big.json", " " * (progress.ASSESSMENT_MAX_BYTES + 1), "larger than")):
            with self.subTest(name=name):
                (folder / name).write_text(content)
                with self.assertRaisesRegex(ValueError, fragment):
                    progress.load_progress()
                (folder / name).unlink()
        (folder / "2026-11-25-dir.json").mkdir()
        with self.assertRaisesRegex(ValueError, "regular file"):
            progress.load_progress()
        (folder / "2026-11-25-dir.json").rmdir()
        target = self.task_file("2026-11-25-real.json")
        (target.parent / "2026-11-25-link.json").symlink_to(target)
        with self.assertRaisesRegex(ValueError, "regular file"):
            progress.load_progress()

    def test_a_later_score_change_never_turns_older_or_newer_task_files_red(self):
        """Review of #519: a score change merged after a newer task file must keep main green."""
        self.task_file("2026-11-26-newer.json", date="2026-11-26", previous_score=0)
        self.task_file("2026-11-20-old.json", date="2026-11-20", previous_score=7)
        self.data["tracks"][0]["gates"][0].update(status="accepted", evidence=["evidence.txt"])
        self.data["assessment"].update(previous_score=0)
        self.assertEqual(len(self.load()["task_assessments"]), 2)

    def test_header_keeps_its_rules_and_assessment_basis_is_checked_when_present(self):
        self.data["assessment"]["assessment_basis"] = "a|b"
        with self.assertRaisesRegex(ValueError, "^Invalid assessment field: assessment_basis$"):
            self.load()
        for key, value, message in (("date", "2026/11/24", None), ("source_commit", "a" * 39, "Full source commit is missing"),
                                    ("task", " ", "Invalid assessment field: task"), ("previous_score", -1, "Invalid previous score")):
            with self.subTest(key=key):
                self.data["assessment"] = {"date": "2026-11-24", "source_commit": "a" * 40, "branch": "test",
                                           "task": "Test report", "summary": "Synthetic fixture", "previous_score": 0,
                                           key: value}
                with self.assertRaises(ValueError) as caught:
                    self.load()
                if message:
                    self.assertEqual(str(caught.exception), message)

    def test_zero_svg_means_no_acceptance_not_no_implementation(self):
        rendered = progress.svg(self.load())
        self.assertIn("No criteria accepted", rendered)
        self.assertNotIn("Not started", rendered)


class RowReportTests(unittest.TestCase):
    """CI-PROG-1 (owner, 27 Nov 2026): P1 advisory --check-rows report and the P2 optional criteria field."""
    load = ProgressReviewTests.load
    item = ProgressReviewTests.item
    task_file = ProgressReviewTests.task_file

    def setUp(self):
        ProgressReviewTests.setUp(self)
        env = patch.dict(os.environ, {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}, clear=True)
        env.start()
        self.addCleanup(env.stop)
        self.git("init", "-q")
        self.data["delivery_review"]["source_commit"] = self.commit("evidence at the header source commit")
        self.base = self.commit("base register")

    def git(self, *args):
        return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", *args],
                              cwd=self.root, capture_output=True, text=True, check=True).stdout.strip()

    def commit(self, message):
        self.path.write_text(json.dumps(self.data, indent=2))
        self.git("add", "-A")
        self.git("commit", "-q", "--no-gpg-sign", "--allow-empty", "-m", message)
        return self.git("rev-parse", "HEAD")

    def report(self, base=None):
        self.path.write_text(json.dumps(self.data, indent=2))
        output = io.StringIO()
        with patch.object(sys, "argv", ["progress.py", "--check-rows", "--base", base or self.base]), \
                contextlib.redirect_stdout(output):
            status = progress.main()
        return status, output.getvalue()

    def test_unchanged_register_reports_nothing(self):
        status, out = self.report()
        self.assertEqual(status, 0, out)
        self.assertIn("changed criteria: none; 0 finding(s)", out)

    def test_marked_and_named_row_edit_with_pinned_evidence_is_clean(self):
        self.item()["observation"] += " updated 2026-11-27 @abcdef1: native rerun."
        self.item()["evidence"].append("https://github.com/BaryonOS/BaryonOS/blob/" + "d" * 40 + "/x.md")
        self.item()["evidence"].append("README.md")  # exists at the header source commit
        self.task_file(criteria=["B01"])
        status, out = self.report()
        self.assertEqual(status, 0, out)
        self.assertIn("changed criteria: B01; 0 finding(s)", out)

    def test_unmarked_or_unnamed_row_edits_are_reported_without_row_text(self):
        self.item()["observation"] += " secret-ish prose updated 2026-13-01 @abcdef1"  # invalid date
        status, out = self.report()
        self.assertEqual(status, 1)
        self.assertIn("- row-without-new-updated-marker: B01 row 1", out)
        self.assertIn("- criterion-not-named-in-added-assessment: B01", out)
        self.assertNotIn("secret-ish", out)
        # A marker already present at base is not a new update.
        self.item()["observation"] = "Host fixture only. updated 2026-11-26 @abcdef2: old."
        self.base = self.commit("marker at base")
        self.item()["remaining"] = "Native integration, reworded."
        self.task_file(criteria=["B01"])
        self.assertIn("row-without-new-updated-marker: B01 row 1", self.report()[1])

    def test_renamed_row_cannot_reuse_a_base_marker(self):
        # CI follow-up (i): a description edit leaves no description-keyed predecessor.
        self.item()["observation"] += " updated 2026-11-26 @abcdef2: old."
        self.base = self.commit("marker at base")
        self.item()["description"] += " Reworded."
        self.task_file(criteria=["B01"])
        self.assertIn("- row-without-new-updated-marker: B01 row 1", self.report()[1])
        self.item()["observation"] += " updated 2026-11-27 @abcdef3: reworded."
        self.assertNotIn("row-without-new-updated-marker", self.report()[1])

    def test_added_local_evidence_must_exist_at_the_header_source_commit(self):
        (self.root / "later.txt").write_text("Added after the header source commit.\n")
        self.base = self.commit("later evidence")
        self.item()["observation"] += " updated 2026-11-27 @abcdef1: rerun."
        self.item()["evidence"].append("later.txt")
        self.task_file(criteria=["B01"])
        self.assertIn("- evidence-not-at-source-commit: B01 row 1", self.report()[1])
        # A header commit missing from the clone is unknown, never reported as missing.
        self.data["delivery_review"]["source_commit"] = "f" * 40
        self.item()["evidence"].remove("later.txt")
        self.base = self.commit("unknown header commit")
        self.item()["evidence"].append("later.txt")
        out = self.report()[1]
        self.assertIn("- evidence-source-commit-unknown: B01 row 1", out)
        self.assertNotIn("evidence-not-at-source-commit", out)

    def test_header_and_score_changes_are_reported_for_the_guard(self):
        self.data["delivery_review"]["date"] = "2026-11-27"
        self.data["tracks"][0]["gates"][0].update(status="accepted", evidence=["evidence.txt"])
        status, out = self.report()
        self.assertEqual(status, 1)
        self.assertIn("- header-changed: delivery_review.date", out)
        self.assertIn("- guard-only-change: tracks", out)

    def test_report_failures_are_skipped_never_raised(self):
        for base in ("not-hex", "0" * 40):
            with self.subTest(base=base):
                self.assertEqual(self.report(base), (0, "Progress row report skipped (ValueError).\n"))
        with patch.object(sys, "argv", ["progress.py", "--check-rows"]), \
                contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            progress.main()

    def test_assessment_criteria_field_is_optional_and_validated(self):
        self.task_file(criteria=["B01"])
        self.assertEqual(len(self.load()["task_assessments"]), 1)
        for bad in (["Z99"], [], ["B01", "B01"], "B01"):
            with self.subTest(criteria=bad):
                path = self.task_file(criteria=bad)
                with self.assertRaisesRegex(ValueError, "criteria must list distinct criterion IDs"):
                    progress.load_progress()
                path.unlink()


if __name__ == "__main__":
    unittest.main()
