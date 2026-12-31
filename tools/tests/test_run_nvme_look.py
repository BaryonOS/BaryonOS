"""HOST_ONLY counterexamples for the oracles of tools/run_nvme_look.py; no native evidence."""
import os
from pathlib import Path
import subprocess
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_nvme_look as gate

QUESTION = "pci_nvme_admin_cmd cid 1 sqid 0 opc 0x6 opname 'NVME_ADM_CMD_IDENTIFY'"
WRITE = "pci_cfg_write nvme 01:00.0 @0x4 <- 0x402"


def output(last: str, *more: str, steps: int = 9) -> str:
    return "\n".join(["firmware", WRITE, "pci_nvme_create_sq by the firmware", *(f"STEP {n}: TEXT" for n in range(1, steps + 1)),
                      "SECTOR SIZE IN BYTES: 512", "SIZE IN GB: 0", "THE PORT CHECKS: YES", *more, last, ""])


def failed(case: str, text: str, shown: tuple | None = None) -> list[str]:
    last = gate.CASES[case][3]
    shown = shown or (["", gate.ENDS[last == gate.COMPLETE], ""], [last])
    return [name for name, passed in gate.check(case, text, shown)[0].items() if not passed]


class Look(unittest.TestCase):
    def test_a_command_that_writes_is_found(self):
        self.assertEqual(failed("port-512", output(gate.COMPLETE, QUESTION, WRITE)), [])
        for opcode in ("0x1", "0x9", "0x80"):
            self.assertEqual(failed("port-512", output(gate.COMPLETE, QUESTION, QUESTION.replace("0x6", opcode))),
                             ["only_questions"])
        for line in ("pci_nvme_create_sq create", "pci_nvme_io_cmd cid 1", "pci_nvme_write cid 1"):
            self.assertEqual(failed("port-512", output(gate.COMPLETE, QUESTION, line)), ["no_queue_for_data"])
        self.assertEqual(failed("port-512", output(gate.COMPLETE)), ["only_questions"])

    def test_a_trace_in_the_middle_of_a_line_hides_nothing(self):
        text = output(gate.COMPLETE, QUESTION)
        for at in ("STEP 1", "STEP 7", "SIZE IN"):
            self.assertEqual(failed("port-512", text.replace(at, f"{at}{QUESTION}\n{QUESTION}\n", 1)), [])
            self.assertEqual(failed("port-512", text.replace(at, f"{at}{QUESTION.replace('0x6', '0x1')}\n", 1)), ["only_questions"])
        self.assertEqual(failed("port-512", text.replace("STEP 7: TEXT\n", "")), ["every_step_named"])

    def test_another_computer_is_left_before_the_first_write(self):
        last = gate.CASES["other-disk"][3]
        self.assertEqual(failed("other-disk", output(last, steps=1)), [])
        self.assertEqual(failed("other-disk", output(last, WRITE, steps=1)), ["nothing_written"])

    def test_the_end_must_be_on_the_screen(self):
        text = output(gate.COMPLETE, QUESTION)
        self.assertEqual(failed("port-512", text, (["", gate.ENDS[False], ""], [gate.COMPLETE])), ["screen_end"])
        self.assertEqual(failed("port-512", text, (["", gate.ENDS[True], ""], ["STEP 9: TEXT"])), ["screen_end"])

    def test_it_builds_for_a_named_computer_and_alone_only(self):
        env = {name: value for name, value in os.environ.items() if name != "BARYON_LOOK_TARGET"}
        for feature, setting, why in ((gate.FEATURE, {}, "BARYON_LOOK_TARGET"),
                                      (gate.FEATURE + ",milestone-m3", {"BARYON_LOOK_TARGET": gate.PORT}, "")):
            result = subprocess.run([sys.executable, "-B", str(gate.ROOT / "tools/build.py"), "--kernel-feature", feature],
                                    env=env | setting, capture_output=True, text=True, timeout=60)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(why, result.stderr)


if __name__ == "__main__":
    unittest.main()
