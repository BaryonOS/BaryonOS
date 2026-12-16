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
                         {"criterion": "K04", "check": "x"}, row("Z99")]}
        found = coverage.problems(table, ["K01", "K02", "K03", "K04", "K05"], FEATURES)
        self.assertEqual(found, ["K02: unknown kernel feature nope", "K03: unmapped needs a reason",
                                 *[f"K04: missing {key}" for key in coverage.ROW_FIELDS if key != "check"],
                                 "K04: unknown kernel feature ",
                                 "K05: no row", "Z99: row for a criterion that is not accepted"])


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
                for text in item.get("feature_text", item["kernel_feature"].split(",")):
                    self.assertIn(text, features)
                # The runner, or the module it delegates to, writes the QEMU arguments.
                machine = (ROOT / item["machine_source"]).read_text(encoding="utf-8")
                self.assertRegex(machine, rf'"-cpu",\s*"{re.escape(item["cpu"])}"')
                # A runner may pass a CPU count variable (run.py: str(cpus), default 1).
                smp = rf'(?:"{item["smp"]}"|str\()' if isinstance(item["smp"], int) else r"str\("
                self.assertRegex(machine, rf'"-smp",\s*{smp}')
                self.assertRegex(machine, rf'"-m",\s*(?:"{item["memory_mib"]}M"|f")')


if __name__ == "__main__":
    unittest.main()
