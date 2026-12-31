"""The spoiled answers of a virtual TPM, for the refusals of a computer without two good sources."""
import sys
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_tpm
import run_window_session_net as net

ASK = bytes.fromhex("80010000000c0000017b0020")
GOOD = bytes.fromhex("80010000002c000000000020") + bytes(range(32))


class BadRandom(unittest.TestCase):
    def test_only_the_answer_to_the_random_command_is_spoiled(self):
        for kind in run_tpm.BadRandom.KINDS:
            fault = run_tpm.BadRandom(kind)
            other = bytes.fromhex("80010000000c0000014400")
            self.assertEqual((fault.request(other), fault.answer(GOOD)), (other, GOOD))
            self.assertEqual(fault.request(ASK), ASK)
            first = fault.answer(GOOD)
            self.assertEqual(first == GOOD, kind == "halfway")
            fault.request(ASK)
            self.assertNotEqual(fault.answer(GOOD), GOOD)
            self.assertEqual(int.from_bytes(first[2:6], "big"), len(first))
            self.assertEqual(fault.spoiled, 1 if kind == "halfway" else 2)
        with self.assertRaises(ValueError):
            run_tpm.BadRandom("other")

    def test_a_slow_tpm_is_testing_itself_first_and_answers_after_that(self):
        slow = run_tpm.SlowRandom()
        self.assertEqual(slow.answer(GOOD), GOOD)  # another command
        for slow.done, expected in ((False, "80010000000a0000090a"),) * 2 + ((True, GOOD.hex()),):
            slow.request(ASK)
            self.assertEqual(slow.answer(GOOD).hex(), expected)
        self.assertEqual((slow.spoiled, slow.given), (2, 1))

    def test_only_an_extend_of_the_phase_register_is_slow(self):
        slow = run_tpm.SlowExtend()
        for register, count in ((7, 0), (13, 1)):
            ask = bytes.fromhex("80020000004100000182") + register.to_bytes(4, "big")
            self.assertEqual(slow.request(ask), ask)
            with mock.patch.object(run_tpm.time, "sleep") as sleep:
                self.assertEqual(slow.answer(GOOD), GOOD)
            self.assertEqual((sleep.call_count, slow.spoiled), (count, count))

    def test_only_the_endorsement_keys_of_a_changed_tpm_differ(self):
        def ask(kind):
            return bytes.fromhex("80020000004100000131") + bytes(25) + kind.to_bytes(2) + b"\0\x0c" + bytes(18)
        key = bytes.fromhex("80020000020000000000") + bytes(400)
        for kind in run_tpm.OlderTpm.KINDS:
            older = run_tpm.OlderTpm(kind)
            self.assertEqual((older.request(ASK), older.answer(GOOD)), (ASK, GOOD))
            older.request(ask(0x23))
            self.assertEqual(older.answer(key).hex(), "80010000000a000002e6")
            older.request(ask(1))
            weak = key[:78] + older.MODULUS + key[334:]
            self.assertEqual(older.answer(key), weak if kind == "weak" else key)
            self.assertEqual((len(weak), older.spoiled, older.good), (len(key), 1, kind == "weak"))
            older.request(ask(0x23).replace(b"\0\x0c", b"\0\x0b"))
            self.assertEqual(older.answer(key) == key, kind == "sha384")

    def test_a_computer_has_no_random_device_and_the_kernel_must_say_so(self):
        command = ["qemu", "-cpu", "qemu64", "-object", "rng-random,id=rng0,filename=x", "-device", "virtio-rng-pci,rng=rng0", "-m", "1"]
        net.as_computer(command)
        self.assertEqual(command, ["qemu", "-cpu", "qemu64,-rdrand,+rdseed,enforce", "-m", "1"])
        mark = b"WINDOW:START\r\nENTROPY:SOURCES:PROCESSOR,TPM\r\n"
        net.check_sources(mark, True)
        net.check_sources(b"WINDOW:START\r\n", False)
        net.check_sources(b"BOOT:FAIL:X\r\n", True)
        for serial, computer in ((mark, False), (b"WINDOW:START\r\n", True), (mark + mark, True)):
            with self.assertRaises(ValueError):
                net.check_sources(serial, computer)


if __name__ == "__main__":
    unittest.main()
