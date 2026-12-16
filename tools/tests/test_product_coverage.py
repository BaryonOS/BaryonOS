"""Tests for tools/product_coverage.py and its declared criterion table."""
from pathlib import Path
import re
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import product_coverage as coverage

ROOT = coverage.ROOT
FEATURES = {"base": [], "product": ["base"], "apps": ["product"], "probe": ["base"], "default": []}
PRODUCT = {"kernel_feature": "product", "loader_feature": "desktop-mode"}
VM_FR = {"machine": "pc-q35-8.2", "cpu": "Nehalem-v1", "smp": 1, "memory_mib": 8192}
# Rows whose declared gate fields disagree with the sources; delete an entry once its row is corrected.
# K03 declares native-smp-m3 at 1-8 vCPUs (run_smp.py in job native-smp), but job, runner and
# feature_source name experimental-m3-m4-smp / test_smp.py, which never builds that feature.
KNOWN_MISMATCH = {"K03": {"feature", "smp"}}


def has_feature(name: str, text: str) -> bool:
    """Whole feature name only: a word character or hyphen on either side makes it a longer name."""
    return re.search(rf"(?<![\w-]){re.escape(name)}(?![\w-])", text) is not None


def launched(flag: str, machine: str, runner: str = "", features=(), unit: str = ""):
    """The value a runner passes to QEMU for flag: an int, "low-high" when callers vary it, else None."""
    arg = re.search(rf'"{flag}",\s*(?:"(\d+){unit}"|str\((\w+)(?: if \w+ else (\d+))?\)|f"\{{(\w+)\}}{unit}")',
                    machine)
    if arg is None:
        return None
    literal, name, default_branch, formatted = arg.groups()
    if literal or default_branch:
        return int(literal or default_branch)
    name = name or formatted
    # Callers that choose the value per feature: run_smp.py CASES, test_smp.py stages.
    values = {int(v) for part in features for v in re.findall(rf'"{re.escape(part)}",\s*(\d+),', runner)}
    if not values:
        # shortcut: a conditional binding pins only its default (else) branch; the other branch is undeclared.
        values = {int(v) for v in re.findall(rf"\b{name}\s*=\s*(?:[^\n]*? else\s+)?(\d+)\b", machine)}
    if not values:
        return None
    return values.pop() if len(values) == 1 else f"{min(values)}-{max(values)}"


def row(criterion="K01", **values):
    base = {"criterion": criterion, "scope": "full", "manifest_checked": True, "workflow": ".github/workflows/ci.yml", "job": "qemu-smoke",
            "check": "qemu-smoke", "runner": "tools/run.py", "kernel_feature": "product",
            "loader_feature": "desktop-mode", "machine": "pc-q35-8.2", "cpu": "qemu64", "smp": 1,
            "memory_mib": 256}
    base.update(values)
    return base


class RelationTests(unittest.TestCase):
    def test_profile_is_exact_superset_or_other(self):
        cases = {("product", "desktop-mode"): "product", ("apps", "desktop-mode"): "product-superset",
                 ("apps", "framebuffer"): "other", ("probe", "desktop-mode"): "other",
                 ("probe,apps", "desktop-mode"): "product-superset"}
        for (kernel, loader), expected in cases.items():
            with self.subTest(kernel=kernel, loader=loader):
                self.assertEqual(coverage.profile_relation(
                    row(kernel_feature=kernel, loader_feature=loader), PRODUCT, FEATURES), expected)
        self.assertEqual(coverage.profile_relation({"criterion": "K01", "unmapped": "local run only"},
                                                   PRODUCT, FEATURES), "unmapped")

    def test_machine_compares_every_field(self):
        self.assertEqual(coverage.machine_relation(row(), VM_FR),
                         {"machine": True, "cpu": False, "smp": True, "memory_mib": False})
        self.assertTrue(all(coverage.machine_relation(row(cpu="Nehalem-v1", memory_mib=8192), VM_FR).values()))
        self.assertIsNone(coverage.machine_relation({"criterion": "K01", "unmapped": "x"}, VM_FR))

    def test_structural_problems_are_reported(self):
        table = {"row": [row("K01"), row("K02", kernel_feature="nope"), {"criterion": "K03", "unmapped": " "},
                         {"criterion": "K04", "check": "x"}, row("Z99"), row("K01")]}
        found = coverage.problems(table, ["K01", "K02", "K03", "K04", "K05"], FEATURES)
        self.assertEqual(found, ["K02: unknown kernel feature nope", "K03: unmapped needs a reason",
                                 *[f"K04: missing {key}" for key in coverage.ROW_FIELDS if key != "check"],
                                 "K04: unknown kernel feature ", "K01: duplicate row",
                                 "K05: no row", "Z99: row for a criterion that is not accepted"])


class MatchingTests(unittest.TestCase):
    def test_feature_names_match_whole_names_only(self):
        self.assertFalse(has_feature("base", "database"))
        self.assertFalse(has_feature("native-smp-m3", '("m3-exit", "native-smp-m3-exit", 2)'))
        self.assertFalse(has_feature("native-smp", "native-smp-m3"))
        self.assertTrue(has_feature("native-smp", "--kernel-feature native-smp\n"))
        self.assertTrue(has_feature("native-smp-m4", '("m4-two", "native-smp-m4", 2, "m4-smp")'))

    def test_launched_values_are_resolved_not_wildcarded(self):
        self.assertEqual(launched("-smp", '"-smp", "1", "-m", "256M"'), 1)
        self.assertEqual(launched("-m", '"-smp", "1", "-m", "256M"', unit="M"), 256)
        signature = 'def run(cpus=1, memory_mib=256):\n    args = ["-smp", str(cpus), "-m", f"{memory_mib}M"]'
        self.assertEqual(launched("-smp", signature), 1)  # a declared 4 no longer passes
        self.assertEqual(launched("-m", signature, unit="M"), 256)
        stages = '("two", "feat", 2, "x"),\n("four", "feat", 4, "x"),\n("other", "feat-b", 8, "x"),'
        self.assertEqual(launched("-smp", signature, stages, ["feat"]), "2-4")
        self.assertEqual(launched("-smp", '"-smp", str(N if smp else 1)'), 1)
        self.assertEqual(launched("-m", 'ram = 128 if case == "oom" else 256\n"-m", f"{ram}M"', unit="M"), 256)
        self.assertIsNone(launched("-smp", '"-smp", str(cpus)'))


class DeclaredTableTests(unittest.TestCase):
    """The committed table must cover every accepted criterion and match the workflows and runners."""

    @classmethod
    def setUpClass(cls):
        cls.table = coverage.load()
        cls.features = coverage.kernel_features()

    def test_table_is_complete_and_well_formed(self):
        self.assertEqual(coverage.problems(self.table, coverage.accepted_criteria(), self.features), [])
        criteria = [item["criterion"] for item in self.table["row"]]
        self.assertEqual(len(criteria), len(set(criteria)))

    def test_product_is_a_real_profile(self):
        self.assertIn(self.table["product"]["kernel_feature"], self.features)

    def test_each_row_matches_its_workflow_and_runner(self):
        for item in self.table["row"]:
            if "unmapped" in item:
                continue
            with self.subTest(criterion=item["criterion"]):
                workflow = (ROOT / item["workflow"]).read_text(encoding="utf-8")
                self.assertRegex(workflow, rf"(?m)^  {re.escape(item['job'])}:\s*$")
                self.assertIn(Path(item["runner"]).name, workflow)
                self.assertIn(item["scope"], ("full", "partial"))
                self.assertEqual(item["machine"], "pc-q35-8.2")
                self.assertIn(f"NOS_QEMU_MACHINE: {item['machine']}", workflow)
                features = (ROOT / item.get("feature_source", item["workflow"])).read_text(encoding="utf-8")
                # feature_text holds literal source snippets where the source composes the feature name.
                for text in item.get("feature_text", []):
                    self.assertIn(text, features)
                # The runner, or the module it delegates to, writes the QEMU arguments.
                machine = (ROOT / item["machine_source"]).read_text(encoding="utf-8")
                self.assertRegex(machine, rf'"-cpu",\s*"{re.escape(item["cpu"])}"')
                parts = item["kernel_feature"].split(",")
                caller = (ROOT / item["runner"]).read_text(encoding="utf-8")
                checks = {
                    "feature": "feature_text" in item or all(has_feature(part, features) for part in parts),
                    "smp": launched("-smp", machine, caller, parts) == item["smp"],
                    "memory": launched("-m", machine, unit="M") == item["memory_mib"],
                }
                self.assertEqual({name for name, ok in checks.items() if not ok},
                                 KNOWN_MISMATCH.get(item["criterion"], set()))


if __name__ == "__main__":
    unittest.main()
