"""The DMA oracle must reject wrong-mode and incomplete native evidence."""
import unittest
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from run import xhci_bridges
from run_xhci import AMD, BOOT, FEATURES, LEVELS, REFUSED, evaluate, markers


def transcript(case):
    return "\n".join((*BOOT, "ACPI:UNAVAILABLE:NO_DMAR" if case in (*AMD, "no-dmar")
                      else "ACPI:DISCOVERY:MCFG_DMAR", *LEVELS.get(case, ()), *markers(case),
                      *(["USB:STOPPED:0000000000000007"] if case in ("amd-port", "amd-switch") else ()))) + "\n"


class XhciOracleTests(unittest.TestCase):
    def test_all_distinct_cases(self):
        for case in FEATURES:
            self.assertEqual(evaluate(case, transcript(case), 33, False)["dma"],
                             case not in (*REFUSED, "no-dmar"))

    def test_a_refusal_and_a_start_behind_a_bridge_are_different_evidence(self):
        for wanted, shown in (("port", "old-bridge"), ("old-bridge", "port"), ("beside", "switch"),
                              ("amd-port", "port"), ("amd-port", "amd-fault"),
                              ("amd-port", "amd-old-bridge"),
                              ("amd-old-bridge", "old-bridge"), ("old-bridge", "amd-port")):
            with self.subTest(wanted=wanted), self.assertRaises(ValueError):
                evaluate(wanted, transcript(shown), 33, False)

    def test_only_the_bridge_cases_have_devices_above_the_controller(self):
        above = {case: len(xhci_bridges(case)[0]) // 2 for case in FEATURES}
        self.assertEqual({case: count for case, count in above.items() if count},
                         {"port": 1, "switch": 3, "old-bridge": 2, "beside": 2, "amd-port": 1,
                          "amd-switch": 3, "amd-old-bridge": 2})

    def test_a_run_without_an_iommu_does_not_substitute_for_a_fault(self):
        for case, other in (("fault", "no-dmar"), ("no-dmar", "fault")):
            with self.subTest(case=case), self.assertRaises(ValueError):
                evaluate(case, transcript(other), 33, False)

    def test_evidence_cannot_come_from_the_other_iommu(self):
        for case in ("fault", "readonly"):
            for wanted, shown in ((case, "amd-" + case), ("amd-" + case, case)):
                with self.subTest(wanted=wanted), self.assertRaises(ValueError):
                    evaluate(wanted, transcript(shown), 33, False)

    def test_complete_guard_and_quiesce_evidence_required(self):
        for missing in ("XHCI:DMA_FAULT:WRITE_DENIED", "XHCI:GUARD:UNCHANGED", "XHCI:QUIESCE:PASS", "XHCI:PAGES:RETAINED"):
            with self.subTest(missing=missing), self.assertRaises(ValueError):
                evaluate("fault", transcript("fault").replace(missing + "\n", ""), 33, False)

    def test_each_case_shows_its_own_depth_of_the_tables(self):
        for change in ({"0003": "0004"}, {LEVELS["fault"][0] + "\n": ""}, {LEVELS["fault"][1] + "\n": ""}, {"CLOSED": "OPEN"}):
            (old, new), = change.items()
            with self.assertRaises(ValueError):
                evaluate("fault", transcript("fault").replace(old, new), 33, False)

    def test_duplicate_unknown_and_reordered_markers(self):
        valid = transcript("fault")
        for invalid in (valid + "XHCI:PASS\n", valid + "XHCI:EXTRA\n",
                        valid.replace("XHCI:PAGING:PASS\nXHCI:DOMAIN:PASS", "XHCI:DOMAIN:PASS\nXHCI:PAGING:PASS")):
            with self.assertRaises(ValueError):
                evaluate("fault", invalid, 33, False)

    def test_timeout_exit_failure_and_firmware_absence(self):
        for status, timeout in ((35, False), (33, True), (None, False)):
            with self.assertRaises(ValueError):
                evaluate("fault", transcript("fault"), status, timeout)
        with self.assertRaises(ValueError):
            evaluate("no-dmar", transcript("no-dmar").replace("NO_DMAR", "DMAR_PRESENT"), 33, False)


if __name__ == "__main__":
    unittest.main()
