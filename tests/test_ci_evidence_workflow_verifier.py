"""CI-EVIDENCE: preservation must fail closed when its baseline is incomplete.

These fixtures execute the verifier and its bounded reporting simulations in
temporary Git repositories. They do not execute workflow jobs or upload data.
"""

from collections import Counter
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import yaml


ROOT = Path(__file__).resolve().parents[1]
VERIFIER_PATH = ROOT / "docs/verification/ci-artifact-storage-20261108/verify_workflows.py"
SPEC = importlib.util.spec_from_file_location("ci_evidence_workflow_verifier", VERIFIER_PATH)
VERIFIER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(VERIFIER)


# Independent record of the preservation calls that must exist: (workflow file, job id,
# step name). It replaces a total count that every new gate had to bump, which made
# parallel pull requests conflict. A recorded call that disappears, is renamed or
# moves fails the test; a new call needs no edit here, but the verifier still checks
# it, and duplicates are rejected. Add a call here when it becomes mandatory evidence.
REQUIRED_PRESERVATION_CALLS = frozenset({
    ("ci.yml", "ci-impact-shadow", "Preserve the CI impact plan"),
    ("ci.yml", "host-quality", "Preserve JavaScript coverage artifact"),
    ("ci.yml", "host-quality", "Preserve Python coverage artifact"),
    ("ci.yml", "host-quality", "Preserve Rust coverage artifact"),
    ("ci.yml", "qemu-smoke", "Preserve compact QEMU diagnostics"),
    ("entropy-keys.yml", "b01-native-supervisor", "Preserve compact evidence and report archive availability"),
    ("kvm-pilot.yml", "kvm-pilot", "Preserve pilot evidence"),
    ("materiaal-probe.yml", "materiaal-probe", "Preserve compact evidence and report archive availability"),
    ("nas-core.yml", "nas-native-normal-cold", "Preserve compact evidence and report archive availability"),
    ("nas-core.yml", "task-grant-volume", "Preserve compact QEMU diagnostics"),
    ("native-display-input.yml", "native-display-input", "Preserve compact evidence and report archive availability"),
    ("native-foundation.yml", "native-ai-artifact", "Preserve compact evidence and report archive availability"),
    ("native-foundation.yml", "native-ai-artifact", "Preserve fill-load compact evidence and report archive availability"),
    ("native-foundation.yml", "native-ai-artifact", "Preserve weight-pool compact evidence and report archive availability"),
    ("native-foundation.yml", "native-foundation", "Preserve compact evidence and report archive availability"),
    ("native-hid-input.yml", "native-hid-input", "Preserve compact source-bound reports only"),
    ("native-hw-inventory.yml", "native-hw-inventory", "Preserve compact evidence and report archive availability"),
    ("native-power.yml", "native-power", "Preserve compact evidence and report archive availability"),
    ("native-power.yml", "power-system-gate", "Preserve POWER-system gate report"),
    ("native-rtc.yml", "native-rtc", "Preserve compact evidence and report archive availability"),
    ("native-smp.yml", "diagnostic-clock", "Preserve ALL diagnostic evidence, including failures"),
    ("native-smp.yml", "diagnostic-gate-rehearsal", "Preserve rehearsal evidence"),
    ("native-smp.yml", "diagnostic-margin", "Preserve diagnostic evidence"),
    ("native-smp.yml", "experimental-m3-m4-smp", "Preserve bounded legacy SMP evidence"),
    ("native-smp.yml", "native-smp", "Preserve compact evidence and report archive availability"),
    ("native-smp.yml", "smp-case-50", "Preserve case evidence"),
    ("native-smp.yml", "smp-environment-probe", "Preserve environment probe"),
    ("native-smp.yml", "smp-final-gate", "Preserve final gate evidence"),
    ("native-smp.yml", "smp-matrix-aggregate", "Preserve aggregate report"),
    ("native-smp.yml", "smp-soak-50", "Preserve soak evidence"),
    ("native-system.yml", "native-system", "Preserve compact evidence and report archive availability"),
    ("native-system.yml", "net-link-txdown", "Preserve compact evidence and report archive availability"),
    ("native-window-session.yml", "host-checks", "Preserve compact evidence and report archive availability"),
    ("native-window-session.yml", "native-window-session", "Preserve compact evidence and report archive availability"),
    ("native-window-session.yml", "native-window-session", "Preserve complete base native proof"),
    ("native-window-session.yml", "native-window-session", "Preserve complete library cold proof"),
    ("native-window-session.yml", "native-window-session", "Preserve complete library read-only mode proof"),
    ("native-window-session.yml", "native-window-session", "Preserve complete library read-only proof"),
    ("native-window-session.yml", "native-window-session-kvm", "Preserve compact KVM evidence"),
    ("native-window-session.yml", "normal-and-package", "Preserve compact evidence and report archive availability"),
    ("native-window-session.yml", "readonly-compile", "Preserve compact evidence and report archive availability"),
    ("native-window-session.yml", "window-files-projects", "Preserve compact evidence and report archive availability"),
    ("native-xhci.yml", "native-xhci", "Preserve source-bound compact reports"),
    ("net-broker-quality.yml", "native-network-extensions", "Preserve compact evidence and report archive availability"),
    ("net-broker-quality.yml", "native-network-internet", "Preserve compact evidence and report archive availability"),
    ("net-broker-quality.yml", "native-network-service", "Preserve compact evidence and report archive availability"),
    ("net-broker-quality.yml", "native-network-slirp", "Preserve compact evidence and report archive availability"),
    ("net-broker-quality.yml", "native-network-slirp-faults", "Preserve compact evidence and report archive availability"),
    ("net-tls-quality.yml", "tls1-native", "Preserve compact evidence and report archive availability"),
    ("process-management.yml", "k05-native-supervisor", "Preserve compact evidence and report archive availability"),
    ("signed-updates.yml", "b03-native-update", "Preserve compact evidence and report archive availability"),
    ("signed-updates.yml", "b03-product-boot", "Preserve product boot reports"),
    ("signed-updates.yml", "b03-signed-desktop", "Preserve signed desktop reports"),
    ("signed-updates.yml", "b04-secure-boot-test", "Preserve B04 secure-boot reports"),
    ("storage-resilience.yml", "s08", "Preserve compact evidence and report archive availability"),
    ("volume-acceptance.yml", "m6e", "Preserve compact evidence and report archive availability"),
    ("volume-acceptance.yml", "m6e-mutants", "Preserve compact evidence and report archive availability"),
    ("windows-qemu-test-version.yml", "package-and-verify", "Preserve compact evidence and report archive availability"),
})


def record_problems(calls):
    """Report recorded calls that are missing, and duplicate or unnamed calls."""
    problems = [f"duplicate: {call}" for call, count in sorted(Counter(calls).items(), key=str) if count > 1]
    problems += [f"unnamed: {call}" for call in calls if not call[2]]
    problems += [f"missing: {call}" for call in sorted(REQUIRED_PRESERVATION_CALLS - set(calls))]
    return problems


class GitFixtureIsolationTests(unittest.TestCase):
    def test_baseline_leaves_inherited_checkout_and_index_untouched(self):
        """A caller's Git environment must never redirect fixture writes."""
        foreign = Path(self.enterContext(tempfile.TemporaryDirectory()))
        inherited = {"GIT_DIR": str(foreign / ".git"), "GIT_WORK_TREE": str(foreign),
                     "GIT_INDEX_FILE": str(foreign / "index")}
        with patch.dict(os.environ, inherited):
            fixture = WorkflowVerifierTests()
            try:
                fixture.setUp()
                self.assertEqual(Path(fixture.git("rev-parse", "--show-toplevel").strip()),
                                 fixture.repo.resolve())
                self.assertEqual(list(foreign.iterdir()), [])
            finally:
                fixture.doCleanups()
            self.assertEqual(os.environ["GIT_DIR"], inherited["GIT_DIR"])


class WorkflowVerifierTests(unittest.TestCase):
    """Require real comparisons and reject workflow/collector regressions."""

    def setUp(self):
        """Copy the real workflow inputs into an isolated, disposable Git history."""
        # Both the writer and the verifier must discover this fixture's repository.
        env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull, GIT_TERMINAL_PROMPT="0")
        self.enterContext(patch.dict(os.environ, env, clear=True))
        self.temp = tempfile.TemporaryDirectory(prefix="ci-workflow-baseline-test-")
        self.addCleanup(self.temp.cleanup)
        self.repo = Path(self.temp.name)
        shutil.copytree(ROOT / ".github", self.repo / ".github")
        self.git("init", "--quiet")
        self.git("add", ".github")
        self.git("-c", "user.name=CI fixture", "-c", "user.email=fixture@example.invalid",
                 "commit", "--quiet", "-m", "Synthetic baseline for verifier host tests")
        self.baseline = self.git("rev-parse", "HEAD").strip()

    def git(self, *args):
        """Run fixed Git fixture operations without a shell or remote access."""
        return subprocess.check_output(["git", *args], cwd=self.repo, text=True,
                                       stderr=subprocess.STDOUT)

    def report(self):
        """Inspect the isolated workflow bytes against their committed baseline."""
        return VERIFIER.run(self.repo, self.baseline)

    def manual_compact(self, name):
        """Observe the specific policy check independently of baseline edits."""
        key = "manual-default-compact:.github/workflows/" + name
        return next(check["passed"] for check in self.report()["checks"]
                    if check["name"] == key)

    def preservation_calls(self):
        """List every preserve-evidence step from the workflow YAML, independently of the verifier."""
        calls = []
        for path in sorted((self.repo / ".github/workflows").glob("*.y*ml")):
            workflow = yaml.safe_load(path.read_text(encoding="utf-8"))
            for job_id, job in workflow["jobs"].items():
                calls.extend((path.name, job_id, step.get("name"))
                             for step in job.get("steps", [])
                             if step.get("uses") == "./.github/actions/preserve-evidence")
        return calls

    def test_integrated_workflows_preserve_all_reporting_cases(self):
        """Every recorded preservation call exists once and the verifier judged every call."""
        report = self.report()
        # The frozen 8 Nov verifier compares against v4.6.2 and one-day
        # retention. Check the reviewed replacement independently here.
        # test_ci_workflows pins the current retention for each upload.
        action = self.repo / ".github/actions/preserve-evidence/action.yml"
        steps = yaml.load(action.read_text(encoding="utf-8"), Loader=yaml.BaseLoader)["runs"]["steps"]
        uploads = [step["uses"] for step in steps
                   if step.get("uses", "").startswith("actions/upload-artifact@")]
        self.assertEqual(uploads, [
            "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9"
        ] * 3)
        self.assertEqual(report["failed_checks"], ["immutable-action-version", "retention"])
        calls = self.preservation_calls()
        self.assertEqual(record_problems(calls), [])
        workflows = sorted({".github/workflows/" + workflow for workflow, _job, _name in calls})
        self.assertEqual(report["archive_workflows"], workflows)
        self.assertEqual(report["archive_workflow_count"], len(workflows))
        for name in ("native-xhci.yml", "native-hid-input.yml", "native-hw-inventory.yml"):
            self.assertIn(".github/workflows/" + name, report["archive_workflows"])
        self.assertEqual(report["local_snapshot_baseline"], self.baseline)
        self.assertEqual(report["repository_path"], ".")
        self.assertTrue(all(comparison["status"] == "compared"
                            and comparison["remaining_configuration_preserved"]
                            for comparison in report["baseline_comparisons"].values()))
        expected = Counter(".github/workflows/" + workflow for workflow, _job, _name in calls)
        for prefix in ("preservation-invocation:", "existing-preservation-step-unchanged:"):
            # The verifier records one check per call under each prefix; it must have
            # judged exactly the calls the workflow YAML contains, per workflow.
            observed = Counter(check["name"].removeprefix(prefix) for check in report["checks"]
                               if check["name"].startswith(prefix))
            self.assertEqual(observed, expected, prefix)
        self.assertEqual(sum(check["name"].startswith("report-shell:")
                             for check in report["checks"]), 28)
        self.assertEqual(sum(check["name"].startswith("package-check:")
                             for check in report["checks"]), 6)

    def test_preservation_record_rejects_missing_duplicate_and_unnamed_calls(self):
        """The explicit record still catches what the former exact count caught."""
        calls = sorted(REQUIRED_PRESERVATION_CALLS)
        self.assertEqual(record_problems(calls), [])
        self.assertEqual(record_problems(calls + [("new.yml", "new-job", "Preserve new evidence")]), [])
        self.assertEqual(record_problems(calls[1:]), [f"missing: {calls[0]}"])
        self.assertEqual(record_problems(calls + calls[:1]), [f"duplicate: {calls[0]}"])
        renamed = [(calls[0][0], calls[0][1], "Renamed step")] + calls[1:]
        self.assertEqual(record_problems(renamed), [f"missing: {calls[0]}"])
        unnamed = ("ci.yml", "host-quality", None)
        self.assertEqual(record_problems(calls + [unnamed]), [f"unnamed: {unnamed}"])

    def test_only_the_library_cold_proof_may_be_leg_conditional(self):
        """The exact exception cannot suppress base, final, other legs' or another job's evidence."""
        workflow = ".github/workflows/native-window-session.yml"
        step = {"id": "window-library-cold-proof", "name": "Preserve complete library cold proof",
                "if": "${{ always() && matrix.mode == 'library' }}"}
        self.assertTrue(VERIFIER.preservation_condition(workflow, "native-window-session", step))
        readonly = dict(step, id="window-library-readonly-proof", name="Preserve complete library read-only proof")
        self.assertTrue(VERIFIER.preservation_condition(workflow, "native-window-session", readonly))
        mode = dict(step, id="window-library-readonly-mode-proof", name="Preserve complete library read-only mode proof")
        self.assertTrue(VERIFIER.preservation_condition(workflow, "native-window-session", mode))
        self.assertFalse(VERIFIER.preservation_condition(workflow, "native-window-session",
                                                         dict(readonly, name="Preserve complete library cold proof")))
        for path, job, changed in (
            (".github/workflows/native-display-input.yml", "native-window-session", step),
            (workflow, "another-job", step),
            (workflow, "normal-and-package", step),
            (workflow, "native-window-session", dict(step, name="Different step")),
            (workflow, "native-window-session", dict(step, id="window-native-proof")),
            (workflow, "native-window-session", dict(step, id="window-library-write-proof")),
            (workflow, "native-window-session", dict(step, id="window-switcher-scale2-proof")),
            (workflow, "native-window-session", dict(step, id="final")),
            (workflow, "native-window-session", dict(step, **{"if": "${{ success() && matrix.mode == 'library' }}"})),
            (workflow, "native-window-session", dict(step, **{"if": "${{ always() && matrix.mode == 'native' }}"})),
            (workflow, "native-window-session", dict(step, **{"if": "${{ always() && matrix.scale == 1 }}"})),
        ):
            with self.subTest(path=path, job=job, step=changed):
                self.assertFalse(VERIFIER.preservation_condition(path, job, changed))

    def test_unconditional_window_collections_cannot_be_restricted(self):
        """Run the actual verifier on attempts to restrict either unconditional caller."""
        path = self.repo / ".github/workflows/native-window-session.yml"
        original = path.read_text()
        for name, occurrence in (("Preserve complete base native proof", 1),
                                 # Host, native-leg, protected-files, read-only and packaging collections.
                                 ("Preserve compact evidence and report archive availability", 1),
                                 ("Preserve compact evidence and report archive availability", 2),
                                 ("Preserve compact evidence and report archive availability", 3),
                                 ("Preserve compact evidence and report archive availability", 4),
                                 ("Preserve compact evidence and report archive availability", 5)):
            with self.subTest(name=name, occurrence=occurrence):
                parts = original.split("      - name: " + name)
                self.assertEqual(len(parts), 2 if "base" in name else 6)
                before = ("      - name: " + name).join(parts[:occurrence])
                block = ("      - name: " + name).join(parts[occurrence:])
                # Mutate only this step's own condition, never a later step's.
                step, marker, rest = block.partition("\n      - name: ")
                self.assertIn("if: ${{ always() }}", step)
                step = step.replace("if: ${{ always() }}", "if: ${{ always() && matrix.mode == 'library' }}", 1)
                path.write_text(before + "      - name: " + name + step + marker + rest)
                report = self.report()
                self.assertFalse(report["passed"])
                self.assertIn("preservation-invocation:.github/workflows/native-window-session.yml",
                              report["failed_checks"])
        path.write_text(original)

    def test_compact_only_accepts_empty_or_absent_manual_trigger(self):
        """No full-evidence selector is needed when every call fixes it false."""
        name = "native-hid-input.yml"
        path = self.repo / ".github/workflows" / name
        original = path.read_text()
        for trigger in ("  workflow_dispatch: {}\n", "  workflow_dispatch:\n", ""):
            with self.subTest(trigger=trigger):
                path.write_text(original.replace("  workflow_dispatch: {}\n", trigger, 1))
                self.assertTrue(self.manual_compact(name))

    def test_compact_only_rejects_implicit_dynamic_or_true_full_evidence(self):
        """Action defaults and expressions cannot stand in for fixed false."""
        name = "native-hid-input.yml"
        path = self.repo / ".github/workflows" / name
        original = path.read_text()
        for value in ("", "          full-evidence: 'true'\n",
                      "          full-evidence: ${{ false }}\n"):
            with self.subTest(value=value):
                path.write_text(original.replace("          full-evidence: 'false'\n", value, 1))
                self.assertFalse(self.manual_compact(name))

    def test_compact_only_requires_every_preservation_invocation_to_be_fixed(self):
        """A second call cannot silently enable the full archive."""
        name = "native-hid-input.yml"
        path = self.repo / ".github/workflows" / name
        original = path.read_text()
        extra = original[original.index("      - name: Preserve compact source-bound reports only\n"):]
        path.write_text(original + extra)
        self.assertTrue(self.manual_compact(name))
        path.write_text(original + extra.replace("full-evidence: 'false'", "full-evidence: 'true'", 1))
        self.assertFalse(self.manual_compact(name))

    def test_explicit_selector_still_requires_false_default_even_for_fixed_calls(self):
        """Fixed calls must not bypass an explicitly unsafe or missing default."""
        name = "native-hid-input.yml"
        path = self.repo / ".github/workflows" / name
        original = path.read_text()
        header = ("  workflow_dispatch:\n    inputs:\n      full_evidence:\n"
                  "        description: Full artifact selector\n        type: boolean\n")
        for default, expected in (("        default: false\n", True),
                                  ("        default: true\n", False), ("", False)):
            with self.subTest(default=default):
                path.write_text(original.replace("  workflow_dispatch: {}\n", header + default, 1))
                self.assertEqual(self.manual_compact(name), expected)

    def test_new_workflow_without_baseline_is_not_reported_as_preserved(self):
        """A newly added workflow cannot inherit an absent comparison as a pass."""
        path = ".github/workflows/new-workflow.yml"
        shutil.copyfile(self.repo / ".github/workflows/copilot-setup-steps.yml", self.repo / path)
        report = self.report()
        self.assertFalse(report["passed"])
        self.assertIn("workflow-inventory-preserved", report["failed_checks"])
        self.assertIn("original-tests-runners-gates-preserved:" + path, report["failed_checks"])
        self.assertEqual(report["baseline_comparisons"][path]["status"], "not-compared")

    def test_deleted_workflow_is_not_silently_ignored(self):
        """Comparing only surviving files must not hide deletion of a CI job."""
        (self.repo / ".github/workflows/copilot-setup-steps.yml").unlink()
        report = self.report()
        self.assertFalse(report["passed"])
        inventory = next(check for check in report["checks"]
                         if check["name"] == "workflow-inventory-preserved")
        self.assertIn(".github/workflows/copilot-setup-steps.yml", inventory["removed"])
        self.assertEqual(report["baseline_comparisons"][".github/workflows/copilot-setup-steps.yml"]["status"],
                         "missing-from-checkout")

    def test_runner_change_is_not_hidden_by_evidence_normalization(self):
        """The artifact comparison does not authorize a change back to self-hosting."""
        path = self.repo / ".github/workflows/ci.yml"
        text = path.read_text()
        self.assertIn("runs-on: ubuntu-24.04", text)
        path.write_text(text.replace("runs-on: ubuntu-24.04", "runs-on: self-hosted", 1))
        report = self.report()
        self.assertFalse(report["passed"])
        self.assertIn("original-tests-runners-gates-preserved:.github/workflows/ci.yml",
                      report["failed_checks"])

    def test_collector_error_cannot_become_optional(self):
        """Only upload failures may be tolerated; collection remains required."""
        path = self.repo / ".github/actions/preserve-evidence/action.yml"
        text = path.read_text()
        self.assertIn("      id: collect\n", text)
        path.write_text(text.replace("      id: collect\n",
                                     "      id: collect\n      continue-on-error: true\n", 1))
        report = self.report()
        self.assertFalse(report["passed"])
        self.assertIn("only-uploads-continue-on-error", report["failed_checks"])

    def test_default_missing_evidence_policy_cannot_be_weakened(self):
        """Already migrated calls still enforce the action's default error policy."""
        path = self.repo / ".github/actions/preserve-evidence/action.yml"
        text = path.read_text()
        self.assertIn("    default: 'error'\n", text)
        path.write_text(text.replace("    default: 'error'\n", "    default: 'warn'\n", 1))
        report = self.report()
        self.assertFalse(report["passed"])
        self.assertIn("default-required-evidence-policy", report["failed_checks"])

    def test_migrated_evidence_selection_must_remain_unchanged(self):
        """Removing already migrated action steps must not hide changed selections."""
        path = self.repo / ".github/workflows/ci.yml"
        text = path.read_text()
        self.assertIn("            build/ci-toolchain/emulator.txt\n", text)
        path.write_text(text.replace("            build/ci-toolchain/emulator.txt\n", "", 1))
        report = self.report()
        self.assertFalse(report["passed"])
        self.assertIn("preservation-calls-unchanged:.github/workflows/ci.yml",
                      report["failed_checks"])

    def test_invalid_baseline_writes_failed_report_and_exits_nonzero(self):
        """A missing ref yields inspectable failure evidence instead of a traceback."""
        output = self.repo / "failed-report.json"
        result = subprocess.run(
            [sys.executable, "-B", str(VERIFIER_PATH), "--repo", str(self.repo),
             "--baseline", "missing-baseline-ref", "--output", str(output)],
            text=True, capture_output=True, check=False,
        )
        self.assertEqual(result.returncode, 1, result.stderr)
        report = json.loads(output.read_text())
        self.assertFalse(report["passed"])
        self.assertIsNone(report["local_snapshot_baseline"])
        self.assertIn("baseline-resolves-to-commit", report["failed_checks"])
        self.assertNotIn("Traceback", result.stderr)


if __name__ == "__main__":
    unittest.main()
