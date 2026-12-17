import copy
import sys
import tomllib
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import licence_acceptance as la  # noqa: E402


class LicenceAcceptanceCatalogueTests(unittest.TestCase):
    def setUp(self):
        self.data = tomllib.loads(la.CATALOGUE.read_text(encoding="utf-8"))

    def test_committed_catalogue_is_complete(self):
        self.assertEqual(la.problems(self.data), [])

    def test_owner_t1b_parameters_are_pinned(self):
        self.assertEqual(self.data["parameters"],
                         {"max_degraded_boots": 100, "max_degraded_days": 30})
        changed = copy.deepcopy(self.data)
        changed["parameters"]["max_degraded_days"] = 31
        self.assertTrue(la.problems(changed))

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
        self.assertTrue(la.problems(changed))
        changed = copy.deepcopy(self.data)
        changed["case"][0], changed["case"][1] = changed["case"][1], changed["case"][0]
        self.assertTrue(la.problems(changed))

    def test_condition_on_unknown_row_is_refused(self):
        changed = copy.deepcopy(self.data)
        changed["conditions"]["free_recovery"] = ["LIC-99"]
        self.assertTrue(la.problems(changed))

    def test_every_owner_condition_is_covered(self):
        self.assertEqual(set(self.data["conditions"]), {
            "first_limit_wins", "prior_valid_and_technical_only", "invalid_never_eligible",
            "survives_reboot_and_rollback", "survives_reinstallation",
            "no_extension_by_clock_or_failures", "recovery_only_until_restored",
            "perpetual_no_expiry", "no_mandatory_online", "free_recovery"})


if __name__ == "__main__":
    unittest.main()
