"""The prepared device-licence acceptance catalogue, docs/release/licence-acceptance.toml.

Preparation only: this checks that the catalogue is complete and keeps the owner's T-1b
parameters (100 degraded boots, 30 calendar days). It runs nothing against a licence
service and proves no licence behaviour.
"""
import copy
import tomllib
import unittest
from pathlib import Path

CATALOGUE = Path(__file__).resolve().parents[2] / "docs/release/licence-acceptance.toml"
IDS = [f"LIC-{n}" for n in range(17, 35)]
PARAMETERS = {"max_degraded_boots": 100, "max_degraded_days": 30}
OUTCOMES = {"VALID", "TEMPORARILY_UNVERIFIABLE", "INVALID", "RECOVERY", "SEPARATED",
            "FLOOR_HOLDS", "LIMIT_RECORDED"}
# Owner T-1b conditions; each must be present and name at least one existing row.
CONDITIONS = {"first_limit_wins", "prior_valid_and_technical_only", "invalid_never_eligible",
              "survives_reboot_and_rollback", "survives_reinstallation",
              "no_extension_by_clock_or_failures", "recovery_only_until_restored",
              "perpetual_no_expiry", "no_mandatory_online", "free_recovery"}


def problems(data):
    found = []
    if data.get("parameters") != PARAMETERS:
        found.append(f"parameters must be {PARAMETERS} (owner decision T-1b)")
    ids = [c.get("id") for c in data.get("case", [])]
    if ids != IDS:
        found.append(f"cases must be {IDS[0]}..{IDS[-1]} in order, once each")
    for case in data.get("case", []):
        if case.get("outcome") not in OUTCOMES:
            found.append(f"{case.get('id')}: unknown outcome {case.get('outcome')!r}")
        if not case.get("fault"):
            found.append(f"{case.get('id')}: no fault")
    conditions = data.get("conditions") or {}
    if set(conditions) != CONDITIONS:
        found.append(f"conditions must be exactly the owner's T-1b set {sorted(CONDITIONS)}")
    for name, rows in conditions.items():
        if not rows or any(r not in IDS for r in rows):
            found.append(f"condition {name}: must name existing rows")
    return found


class LicenceAcceptanceCatalogueTests(unittest.TestCase):
    def setUp(self):
        self.data = tomllib.loads(CATALOGUE.read_text(encoding="utf-8"))

    def test_committed_catalogue_is_complete(self):
        self.assertEqual(problems(self.data), [])

    def test_owner_t1b_parameters_are_pinned(self):
        self.assertEqual(self.data["parameters"],
                         {"max_degraded_boots": 100, "max_degraded_days": 30})
        changed = copy.deepcopy(self.data)
        changed["parameters"]["max_degraded_days"] = 31
        self.assertTrue(problems(changed))

    def test_lic29_repeats_the_reset_instead_of_assuming_one_renewal(self):
        """Owner T-1c: the ADR claims no one-time bound; LIC-29 measures repeated resets."""
        lic29 = next(case for case in self.data["case"] if case["id"] == "LIC-29")
        self.assertIn("at least three times", lic29["fault"])
        self.assertIn("at most one full period each", lic29["fault"])
        self.assertIn("control run with the current disk image", lic29["fault"])
        self.assertEqual(lic29["outcome"], "LIMIT_RECORDED")

    def test_missing_or_reordered_case_is_refused(self):
        changed = copy.deepcopy(self.data)
        del changed["case"][5]
        self.assertTrue(problems(changed))
        changed = copy.deepcopy(self.data)
        changed["case"][0], changed["case"][1] = changed["case"][1], changed["case"][0]
        self.assertTrue(problems(changed))

    def test_condition_on_unknown_row_is_refused(self):
        changed = copy.deepcopy(self.data)
        changed["conditions"]["free_recovery"] = ["LIC-99"]
        self.assertTrue(problems(changed))

    def test_a_missing_or_extra_owner_condition_is_refused(self):
        changed = copy.deepcopy(self.data)
        del changed["conditions"]["free_recovery"]
        self.assertTrue(problems(changed))
        changed = copy.deepcopy(self.data)
        changed["conditions"]["invented"] = ["LIC-17"]
        self.assertTrue(problems(changed))


if __name__ == "__main__":
    unittest.main()
