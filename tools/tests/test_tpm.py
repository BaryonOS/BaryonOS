import contextlib
import hashlib
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import MagicMock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_tpm as probe
import tpm_seed
from tools.tests import test_ipc_wait


class NativeTpmTranscriptTests(unittest.TestCase):
    def test_comparison_state_is_disposable_even_on_snapshot_failure(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(probe, "ROOT", Path(tmp)), \
                patch.object(probe, "BUILD", Path(tmp)), patch.object(probe, "swtpm", return_value=("test", {})):
            retained = probe.fresh_state()
            sentinel = retained / "state" / "keep"
            sentinel.write_bytes(b"fixture")
            with patch.object(tpm_seed, "snapshot", side_effect=[{"new": True}, ValueError("fixture")]):
                self.assertEqual(probe.fresh_snapshot(), {"new": True})
                self.assertEqual(list(retained.parent.iterdir()), [retained])
                with self.assertRaisesRegex(ValueError, "fixture"):
                    probe.fresh_snapshot()
            self.assertEqual(list(retained.parent.iterdir()), [retained])
            self.assertEqual(sentinel.read_bytes(), b"fixture")

    def test_a_secret_in_clear_on_the_connection_is_found(self):
        def command(code, session, attributes, auth=b"", nonce=bytes(32)):
            body = (code.to_bytes(4) + bytes(8) + session.to_bytes(4) + len(nonce).to_bytes(2) + nonce
                    + bytes([attributes]) + len(auth).to_bytes(2) + auth)
            return b"\x80\x02" + (len(body) + 6).to_bytes(4) + body

        def log(*commands):
            lines = []
            for data in commands:
                lines.append(f" SWTPM_IO_Read: length {len(data)}")
                lines += [" " + data[at:at + 16].hex(" ").upper() + " " for at in range(0, len(data), 16)]
                lines += [" SWTPM_IO_Write: length 2", " 40 00 "]
            return "\n".join(lines) + "\n"

        def start(key, kind, algorithm):
            body = (b"\0\0\1\x76" + key.to_bytes(4) + b"\x40\0\0\7" + b"\0\x10" + bytes(16) + bytes(2)
                    + bytes([kind]) + algorithm.to_bytes(2) + b"\0\x0b")
            return b"\x80\x01" + (len(body) + 6).to_bytes(4) + body

        create, unseal, password, null = 0x153, 0x15e, 0x40000009, 0x40000007
        good = [command(create, 0x2000000, 0x21, bytes(32)), command(unseal, 0x3000000, 0x41, bytes(32)),
                command(0x131, password, 1, nonce=b""), start(0x80000000, 0, 0x0a), start(null, 1, 0x10)]
        self.assertEqual(list(probe.commands(log(*good))), good)
        self.assertEqual(probe.exposed(log(*good)), [])
        for bad, fault in ((command(0x151, password, 1, b"secret", b""), "a password in command 0x151"),
                           (command(create, 0x2000000, 1, bytes(32)), "command 0x153 without encryption"),
                           (command(unseal, 0x3000000, 1, bytes(32)), "command 0x15e without encryption"),
                           (start(null, 0, 0x10), "a session without a salt"),
                           (start(null, 1, 0x0a), "a session without a salt"),
                           (b"\x80\1\0\0\0\x0e\0\0\1\x8c\3\0\0\0", "PolicyPassword, so a password in a policy session")):
            self.assertEqual(probe.exposed(log(*good, bad)), [fault])
        self.assertEqual(probe.exposed(log(command(unseal, password, 1, b"secret", b"")))[0], "a password in command 0x15e")
        self.assertEqual(probe.exposed(""), ["no command 0x153", "no command 0x15e"])

    LOADER = ("LOADER-TPM:TCG2:PRESENT\nLOADER-TPM:BANKS:000000000000000f\n"
              "LOADER-TPM:PERMANENT:0000000000000400\nLOADER-TPM:PCR13:ZERO\n"
              "LOADER-TPM:PASS\nLOADER-TPM:RNG:ABSENT\n")

    HAUTH = ("LOADER-HAUTH:BEGIN\nLOADER-HAUTH:PERMANENT:{permanent:016x}\n{mode}\n"
             "LOADER-HAUTH:BOUND\n{first}\n{second}\nLOADER-HAUTH:PCR13:CLOSED\n"
             + "".join(f"{line}\n" for line in probe.closed_banks(0xF) + probe.closed_events(0xF)) +
             "LOADER-HAUTH:EVENTLOG:CLOSED\n"
             "LOADER-HAUTH:READ:REFUSED\nLOADER-HAUTH:OWNER:REFUSED\n"
             "LOADER-HAUTH:DA:{da:016x}:{da:016x}\n"
             "LOADER-HAUTH:RESIDUE:NONE\nLOADER-HAUTH:PASS\n")

    def transcript(self, case, boot=0):
        if (case, boot) in probe.HALT:
            bits, steps = probe.HALT[case, boot]
            return (self.LOADER.replace("RNG:ABSENT", f"RNG:{probe.LOADER_RNG[case]}")
                    + f"LOADER-HAUTH:BEGIN\nLOADER-HAUTH:PERMANENT:{0x400 | bits:016x}\n"
                    + "".join(f"{step}\n" for step in steps))
        if case in probe.PROVISIONED:
            mode, lockout, bits = probe.hauth_mode(case, boot)
            policy = probe.DA_KEPT if case == "loader-hauth-da-cut" else probe.DA_SET
            first, second = (policy, probe.SET) if lockout == probe.SET else (probe.DA_KEPT, probe.KEPT)
            hauth = self.HAUTH.format(permanent=0x400 | bits, mode=mode, first=first,
                                      second=second, da=int(case in probe.DA_SEEDED))
            return self.LOADER.replace("RNG:ABSENT", "RNG:PASS") + hauth + self.transcript("normal")
        if case == "loader-probe":
            return self.LOADER + self.transcript("normal")
        if case == "loader-rng":
            return self.LOADER.replace("RNG:ABSENT", "RNG:PASS") + self.transcript("normal")
        text = test_ipc_wait.NativeWaitTranscriptTests().transcript()
        values = {"WRITES": 12000 if case != "absent" else 0,
                  "BOUNDS_REJECTED": 7, "QUARANTINED": int(case == "absent")}
        if case != "absent":
            values["FAMILY"] = 0x322E3000
        extra = ["TPMCRB:BOUNDS:PASS", "TPMCRB:MAPPING:PASS"]
        if case in probe.ANCHOR_CASES:
            extra += [f"TPMCRB:ANCHOR_SERVED:{probe.ANCHOR_SERVED.get(case, 1):020d}",
                      f"TPMCRB:ANCHOR_RESULT:{probe.ANCHOR_CASES[case]:020d}",
                      "TPMCRB:ANCHOR_RESULT:00000000000000000003"]
            if case in probe.ANCHOR_AMBIGUOUS_CASES:
                extra.insert(0, probe.ANCHOR_UNKNOWN)
            if case in probe.ANCHOR_REVOKE_CASES:
                extra.insert(0, probe.ANCHOR_REVOKED)
        extra += (["TPMCRB:RELEASED:PASS", "TPMCRB:PASS"] if case != "absent"
                  else ["TPMCRB:ABSENT:PASS"])
        return text + "\n".join(extra + [f"TPMCRB:{k}:{v:020d}" for k, v in values.items()]) + "\n"

    def test_completed_and_missing_device_cases(self):
        for case in (case for case in probe.FEATURES if (case, 0) not in probe.HALT):
            self.assertEqual(probe.evaluate(self.transcript(case), case)["BOUNDS_REJECTED"], 7)

    def test_anchor_read_requires_one_service_and_distinct_granted_ungranted_results(self):
        for case in probe.ANCHOR_CASES:
            good = self.transcript(case)
            self.assertEqual(probe.evaluate(good, case)["ANCHOR_RESULT"], probe.ANCHOR_CASES[case])
            for bad in (
                good.replace(f"TPMCRB:ANCHOR_SERVED:{probe.ANCHOR_SERVED.get(case, 1):020d}\n", ""),
                good.replace(f"TPMCRB:ANCHOR_RESULT:{probe.ANCHOR_CASES[case]:020d}\n", ""),
                good.replace("TPMCRB:ANCHOR_RESULT:00000000000000000003\n", ""),
                good.replace(f"TPMCRB:ANCHOR_RESULT:{probe.ANCHOR_CASES[case]:020d}",
                             f"TPMCRB:ANCHOR_RESULT:{1 - probe.ANCHOR_CASES[case]:020d}"),
            ):
                with self.subTest(case=case, bad=bad), self.assertRaises(ValueError):
                    probe.evaluate(bad, case)
            with self.assertRaises(ValueError):
                probe.evaluate(good, "normal")

    def test_ambiguous_extend_requires_one_unknown_outcome_three_services_and_a_conflict(self):
        good = self.transcript("anchor-ambiguous")
        self.assertEqual(probe.FEATURES["anchor-ambiguous"], "test-tpm-s7-anchor-ambiguous")
        result = probe.evaluate(good, "anchor-ambiguous")
        self.assertEqual((result["ANCHOR_RESULT"], result["ANCHOR_SERVED"]), (3, 3))
        for bad in (
            good.replace(probe.ANCHOR_UNKNOWN + "\n", ""),
            good.replace(probe.ANCHOR_UNKNOWN, probe.ANCHOR_UNKNOWN + "\n" + probe.ANCHOR_UNKNOWN),
            good.replace("TPMCRB:ANCHOR_SERVED:00000000000000000003",
                         "TPMCRB:ANCHOR_SERVED:00000000000000000004"),
            good.replace("TPMCRB:ANCHOR_RESULT:00000000000000000003\n", "", 1),
        ):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                probe.evaluate(bad, "anchor-ambiguous")
        # The unknown-outcome marker is fault-injection evidence only.
        extend = self.transcript("anchor-extend")
        with self.assertRaises(ValueError):
            probe.evaluate(probe.ANCHOR_UNKNOWN + "\n" + extend, "anchor-extend")

    def test_revocation_requires_one_injected_close_one_service_and_no_delivery(self):
        good = self.transcript("anchor-revoke")
        self.assertEqual(probe.FEATURES["anchor-revoke"], "test-tpm-s7-anchor-revoke")
        result = probe.evaluate(good, "anchor-revoke")
        self.assertEqual((result["ANCHOR_RESULT"], result["ANCHOR_SERVED"]), (5, 1))
        for bad in (
            good.replace(probe.ANCHOR_REVOKED + "\n", ""),
            good.replace(probe.ANCHOR_REVOKED, probe.ANCHOR_REVOKED + "\n" + probe.ANCHOR_REVOKED),
            probe.ANCHOR_UNKNOWN + "\n" + good,
            # A delivered status (Unavailable) instead of the closed-handle refusal.
            good.replace("TPMCRB:ANCHOR_RESULT:00000000000000000005",
                         "TPMCRB:ANCHOR_RESULT:00000000000000000001"),
            good.replace("TPMCRB:ANCHOR_SERVED:00000000000000000001",
                         "TPMCRB:ANCHOR_SERVED:00000000000000000000"),
        ):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                probe.evaluate(bad, "anchor-revoke")
        # The revocation marker is fault-injection evidence only.
        for case in ("anchor-extend", "anchor-ambiguous", "normal"):
            with self.subTest(case=case), self.assertRaises(ValueError):
                probe.evaluate(probe.ANCHOR_REVOKED + "\n" + self.transcript(case), case)

    def test_extend_state_accepts_only_one_domain_zero_chain_step(self):
        seeded = {"anchor": {"attributes": tpm_seed.ATTR_ANCHOR | tpm_seed.WRITTEN,
                             "name": "frozen-name",
                             "sha256": hashlib.sha256(tpm_seed.GENESIS_CHAIN).hexdigest()},
                  "hauth": {"rc": 0x18B}, "permanent": 0}
        advanced = seeded | {"anchor": seeded["anchor"] | {
            "sha256": hashlib.sha256(tpm_seed.ANCHOR_NEXT).hexdigest()}}
        probe.check_state("anchor-extend", 0, {"seeded": seeded, "after": advanced})
        probe.check_state("anchor-conflict", 0, {"seeded": seeded, "after": seeded})
        probe.check_state("anchor-ambiguous", 0, {"seeded": seeded, "after": advanced})
        # A revoked extend never reaches the TPM: the chain must not move.
        probe.check_state("anchor-revoke", 0, {"seeded": seeded, "after": seeded})
        twice = seeded | {"anchor": seeded["anchor"] | {"sha256": hashlib.sha256(
            hashlib.sha256(tpm_seed.ANCHOR_NEXT + tpm_seed.ANCHOR_EVENT).digest()).hexdigest()}}
        for case, after in (("anchor-revoke", advanced), ("anchor-revoke", twice),
                            ("anchor-ambiguous", seeded), ("anchor-ambiguous", twice),
                            ("anchor-extend", seeded),
                            ("anchor-extend", advanced | {"hauth": {"rc": 0}}),
                            ("anchor-conflict", advanced)):
            with self.subTest(case=case, after=after), self.assertRaises(ValueError):
                probe.check_state(case, 0, {"seeded": seeded, "after": after})

    def test_loader_probe_records_firmware_facts_and_rejects_gaps(self):
        good = self.transcript("loader-probe")
        result = probe.evaluate(good, "loader-probe")
        self.assertEqual((result["LOADER_BANKS"], result["LOADER_PERMANENT"], result["LOADER_RNG"]),
                         (0xF, 0x400, "ABSENT"))
        self.assertEqual(probe.evaluate(self.transcript("loader-rng"), "loader-rng")["LOADER_RNG"],
                         "PASS")
        # U25 is pinned per case: no RNG without the device, a working RNG with it.
        with self.assertRaisesRegex(ValueError, "must be ABSENT"):
            probe.evaluate(good.replace("RNG:ABSENT", "RNG:PASS"), "loader-probe")
        for bad in (good, self.transcript("loader-rng").replace("RNG:PASS", "RNG:FAIL")):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                probe.evaluate(bad, "loader-rng")
        for bad in (
            self.transcript("normal"),
            good.replace("LOADER-TPM:TCG2:PRESENT", "LOADER-TPM:TCG2:ABSENT"),
            good.replace("PCR13:ZERO", "PCR13:NONZERO"),
            good.replace("LOADER-TPM:PASS\n", ""),
            good.replace("RNG:ABSENT", "RNG:FAIL"),
            good + "LOADER-TPM:RNG:PASS\n",
            good.replace("BANKS:000000000000000f", "BANKS:000000000000000d"),
            good.replace("PERMANENT:0000000000000400", "PERMANENT:400"),
            good.replace("TPMCRB:PASS\n", ""),
        ):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                probe.evaluate(bad, "loader-probe")
        with self.assertRaises(ValueError):
            probe.evaluate(good, "normal")

    def test_loader_hauth_pins_the_boot_mode_and_every_check(self):
        for boot, permanent in ((0, 0x400), (1, 0x405)):
            result = probe.evaluate(self.transcript("loader-hauth", boot), "loader-hauth", boot)
            self.assertEqual((result["HAUTH_PERMANENT"], result["LOADER_RNG"]), (permanent, "PASS"))
        good = self.transcript("loader-hauth")
        events = probe.closed_events(0xF)
        for bad, boot in (
            (good, 1),
            (self.transcript("loader-hauth", 1), 0),
            (good + "LOADER-HAUTH:MODE:EXISTING\n", 0),
            (good.replace("LOADER-HAUTH:RESIDUE:NONE\n", ""), 0),
            (good.replace("READ:REFUSED", "READ:ALLOWED"), 0),
            (good.replace("LOADER-HAUTH:PCR13:CLOSED\n", ""), 0),
            (good.replace("HAUTH:PERMANENT:0000000000000400", "HAUTH:PERMANENT:0000000000000401"), 0),
            (good.replace("RNG:PASS", "RNG:ABSENT"), 0),
            (good.replace("DA:0000000000000000:0000000000000000", "DA:0000000000000000:0000000000000001"), 0),
            (good.replace("LOADER-HAUTH:DA:0000000000000000:0000000000000000\n", ""), 0),
            (good + "LOADER-HAUTH:HALT:PCR13:CLOSED\n", 0),
            (good, 2),
            # Every active bank must hold H(0^n || H(CLOSED)), once and in order.
            (good.replace(":f6e96e2d", ":f6e96e2e"), 0),
            (good.replace(probe.closed_banks(0xF)[0] + "\n", ""), 0),
            (good.replace(probe.closed_banks(0xF)[3], probe.closed_banks(0x7)[3]), 0),
            (good.replace(probe.closed_banks(0xF)[1] + "\n", "") + probe.closed_banks(0xF)[1] + "\n", 0),
            (good + probe.closed_banks(0xF)[2] + "\n", 0),
            (good.replace("BANKS:000000000000000f", "BANKS:000000000000000b"), 0),
            # The log's last entry must hold H(CLOSED) for exactly the active banks, in order.
            (good.replace("LOADER-HAUTH:EVENTLOG:CLOSED\n", ""), 0),
            (good.replace(events[0] + "\n", ""), 0),
            (good.replace(events[1], events[1][:-4] + "0000"), 0),
            (good.replace(events[2], probe.closed_banks(0xF)[2].replace("PCR13:BANK", "EVENTLOG:DIGEST")), 0),
            (good.replace(events[0] + "\n" + events[1], events[1] + "\n" + events[0]), 0),
            (good.replace("EVENTLOG:CLOSED\n", f"EVENTLOG:CLOSED\n{events[3]}\n"), 0),
        ):
            with self.subTest(bad=bad, boot=boot), self.assertRaises(ValueError):
                probe.evaluate(bad, "loader-hauth", boot)
        for case in ("loader-rng", "normal"):
            with self.subTest(case=case), self.assertRaises(ValueError):
                probe.evaluate(good, case)
        # An inactive bank is reported, not read; the expected values follow trial_tpm.rs.
        inactive = good.replace("BANKS:000000000000000f", "BANKS:000000000000000b").replace(
            probe.closed_banks(0xF)[2], probe.closed_banks(0xB)[2])
        with self.assertRaises(ValueError):  # the log must not name the inactive bank
            probe.evaluate(inactive, "loader-hauth")
        inactive = inactive.replace(events[2] + "\n", "")
        self.assertEqual(probe.closed_events(0xB), [events[0], events[1], events[3]])
        self.assertEqual(probe.evaluate(inactive, "loader-hauth")["LOADER_BANKS"], 0xB)
        self.assertTrue(probe.closed_banks(0xB)[2].endswith(":INACTIVE"))
        source = (Path(__file__).resolve().parents[2] / "crates/update-core/src/trial_tpm.rs").read_text()
        self.assertIn(f'EVENT_CLOSED: &[u8] = b"{probe.EVENT_CLOSED.decode()}";', source)
        closed = re.search(r'P_CLOSED: \[u8; 32\] =\s*h\("([0-9a-f]{64})"\)', source)
        self.assertEqual(probe.closed_banks(0x2)[1].rsplit(":", 1)[1], closed.group(1))
        digest = re.search(r'DIGEST_CLOSED: \[u8; 32\] =\s*h\("([0-9a-f]{64})"\)', source)
        self.assertEqual(probe.closed_events(0x2), [f"LOADER-HAUTH:EVENTLOG:DIGEST:{0xB:016x}:{digest.group(1)}"])

    def test_loader_halt_stops_after_the_closed_extend_and_before_the_kernel(self):
        good = self.transcript("loader-hauth-no-rng")
        result = probe.evaluate(good, "loader-hauth-no-rng")
        self.assertEqual((result["HAUTH_PERMANENT"], result["LOADER_RNG"]), (0x400, "ABSENT"))
        self.assertEqual(probe.markers("loader-hauth-no-rng")[-1],
                         "LOADER-HAUTH:FAIL:RNG_ABSENT:0000000000000000")
        self.assertEqual((probe.HALT_EXIT, probe.LOADER_RNG["loader-hauth-no-rng"]), (35, "ABSENT"))
        for bad, boot in (
            (good + self.transcript("normal"), 0),
            (good + "KERNEL:ENTRY\n", 0),
            (good + "M1:PASS\n", 0),
            (good.replace("LOADER-HAUTH:MODE:PROVISION\n", "LOADER-HAUTH:MODE:PROVISION\nLOADER-HAUTH:BOUND\n"), 0),
            (good.replace("HALT:PCR13:CLOSED", "HALT:PCR13:OTHER"), 0),
            (good.replace("LOADER-HAUTH:HALT:PCR13:CLOSED\n", ""), 0),
            (good.replace("FAIL:RNG_ABSENT", "FAIL:RNG_ZERO"), 0),
            (good + "LOADER-HAUTH:PASS\n", 0),
            (good.replace("RNG:ABSENT", "RNG:PASS"), 0),
            (good.replace("HAUTH:PERMANENT:0000000000000400", "HAUTH:PERMANENT:0000000000000405"), 0),
            (good, 1),
        ):
            with self.subTest(bad=bad, boot=boot), self.assertRaises(ValueError):
                probe.evaluate(bad, "loader-hauth-no-rng", boot)
        for case in ("loader-hauth", "loader-probe", "normal"):
            with self.subTest(case=case), self.assertRaises(ValueError):
                probe.evaluate(good, case)
        with self.assertRaises(ValueError):
            probe.evaluate(self.transcript("loader-hauth"), "loader-hauth-no-rng")

    def test_pre_seeded_cases_pin_the_boot_that_halts_and_its_exact_failure(self):
        # Boots before the seed, the repaired cut and the replaced empty-ownerAuth squat behave
        # exactly like loader-hauth; the DA case differs only in its nonzero counter.
        for case, boot in (("loader-hauth-unbound", 0), *((cut, boot) for cut in probe.CUTS for boot in (0, 1)),
                           ("loader-hauth-owner-squat-empty", 0), ("loader-hauth-owner-squat-empty", 1),
                           ("loader-hauth-da-counted", 0)):
            result = probe.evaluate(self.transcript(case, boot), case, boot)
            self.assertEqual(result["HAUTH_PERMANENT"] & 0x5, 5 if boot else 0)
            self.assertEqual(result["HAUTH_DA_COUNTER"], int(case in probe.DA_SEEDED))
            self.assertEqual(probe.markers(case, boot), probe.markers("loader-hauth", boot))
        moved = self.transcript("loader-hauth-da-counted")
        for bad, case in ((self.transcript("loader-hauth"), "loader-hauth-da-counted"),
                          (moved, "loader-hauth"), (moved, "loader-hauth-owner-squat-empty"),
                          (moved.replace("0000000000000001\n", "0000000000000002\n"), "loader-hauth-da-counted")):
            with self.subTest(case=case, bad=bad), self.assertRaises(ValueError):
                probe.evaluate(bad, case)
        for case in ("loader-hauth-squat", "loader-hauth-foreign-owner", "loader-hauth-owner-squat",
                     "loader-hauth-da-counted"):
            with self.subTest(case=case), self.assertRaises(ValueError):
                probe.evaluate(self.transcript(case), case, 1)
        failures = {steps[-1] for _, steps in probe.HALT.values()}
        for (case, boot), (bits, steps) in probe.HALT.items():
            good = self.transcript(case, boot)
            self.assertEqual(probe.evaluate(good, case, boot)["HAUTH_PERMANENT"], 0x400 | bits)
            mode = probe.EXISTING if steps[0] == probe.PROVISION else probe.PROVISION
            for bad in (
                good.replace(steps[0], mode),
                good.replace(f"HAUTH:PERMANENT:{0x400 | bits:016x}", f"HAUTH:PERMANENT:{0x400 | bits ^ 1:016x}"),
                good.replace(f"{probe.CLOSED}\n", ""),
                good + "KERNEL:ENTRY\n",
                *(good.replace(steps[-1], other) for other in failures - {steps[-1]}),
            ):
                with self.subTest(case=case, bad=bad), self.assertRaises(ValueError):
                    probe.evaluate(bad, case, boot)
            # REL-05 §7.9: a cleared TPM and a never-provisioned one halt identically.
            for other in {key for key, value in probe.HALT.items() if value != probe.HALT[case, boot]}:
                with self.subTest(case=case, other=other), self.assertRaises(ValueError):
                    probe.evaluate(good, *other)
        self.assertEqual(probe.HALT["loader-hauth-cleared", 1], probe.HALT["loader-hauth-unenrolled", 0])
        self.assertEqual(probe.markers("loader-hauth-cleared", 1)[-2:], probe.UNENROLLED)
        self.assertEqual(probe.markers("loader-hauth-cleared", 0), probe.markers("loader-hauth", 0))
        self.assertEqual(probe.markers("loader-hauth-unbound", 1)[-1], "LOADER-HAUTH:FAIL:UNBOUND:0000000000000000")
        self.assertEqual(probe.markers("loader-hauth-unbound", 0), probe.markers("loader-hauth", 0))

    def test_only_provisioning_boots_run_the_enrollment_loader(self):
        # REL-05 §7.9: the verify-only loader runs on every HAUTH boot that does not pin PROVISION.
        provision = set()
        for case in (case for case in probe.FEATURES if probe.LOADER.get(case) == "tpm-hauth-provision-test"):
            for boot in range(probe.BOOTS.get(case, 1)):
                steps = probe.markers(case, boot)
                self.assertEqual(probe.loader(case, boot) == "tpm-hauth-provision-test", probe.PROVISION in steps)
                if probe.PROVISION not in steps:
                    self.assertEqual(probe.loader(case, boot), probe.VERIFY)
                    if probe.UNENROLLED[0] not in steps:
                        self.assertIn(probe.EXISTING, steps)
                else:
                    provision.add((case, boot))
        self.assertIn(("loader-hauth", 0), provision)
        self.assertNotIn(("loader-hauth", 1), provision)
        self.assertEqual([probe.loader(case) for case in ("normal", "loader-probe")], [None, "tpm-loader-probe-test"])

    def test_da_policy_is_verified_before_committing_lockout_auth(self):
        for case, policy in (("loader-hauth", probe.DA_SET),
                             ("loader-hauth-lockout-cut", probe.DA_SET),
                             ("loader-hauth-da-cut", probe.DA_KEPT)):
            with self.subTest(case=case):
                expected = probe.markers(case)
                self.assertLess(expected.index("LOADER-HAUTH:BOUND"), expected.index(policy))
                self.assertLess(expected.index(policy), expected.index(probe.SET))
                repaired = self.transcript(case)
                self.assertEqual(probe.evaluate(repaired, case)["HAUTH_DA_COUNTER"], 0)
                bad = repaired.replace(policy + "\n" + probe.SET, probe.SET + "\n" + policy)
                self.assertNotEqual(bad, repaired)
                with self.assertRaises(ValueError):
                    probe.evaluate(bad, case)
                self.assertEqual(probe.markers(case, 1), probe.markers("loader-hauth", 1))

    def test_existing_lockout_is_reported_only_after_policy_verification(self):
        case = "loader-hauth-foreign-lockout"
        refused = self.transcript(case)
        self.assertNotIn(probe.KEPT, refused.splitlines())
        with self.assertRaises(ValueError):
            probe.evaluate(refused.replace(probe.CLOSED, probe.KEPT + "\n" + probe.CLOSED), case)
        ok = self.transcript("loader-hauth", 1)
        self.assertLess(ok.index(probe.DA_KEPT), ok.index(probe.KEPT))
        with self.assertRaises(ValueError):
            probe.evaluate(ok.replace(probe.DA_KEPT + "\n" + probe.KEPT, probe.KEPT + "\n" + probe.DA_KEPT),
                           "loader-hauth", 1)

    def test_counted_seed_survives_verification_boot(self):
        case = "loader-hauth-da-counted"
        self.assertEqual(probe.BOOTS.get(case, 1), 2)
        self.assertEqual(probe.loader(case, 1), probe.VERIFY)
        self.assertEqual(probe.evaluate(self.transcript(case, 1), case, 1)["HAUTH_DA_COUNTER"], 1)
        with self.assertRaises(ValueError):
            probe.evaluate(self.transcript("loader-hauth", 1), case, 1)

    def test_lockout_cut_only_sets_lockout_auth_then_verifies_like_loader_hauth(self):
        case = "loader-hauth-lockout-cut"
        repaired = self.transcript(case)
        result = probe.evaluate(repaired, case)
        self.assertEqual((result["HAUTH_PERMANENT"], result["HAUTH_DA_COUNTER"]), (0x401, 0))
        self.assertEqual(probe.evaluate(self.transcript(case, 1), case, 1)["HAUTH_PERMANENT"], 0x405)
        self.assertEqual(probe.markers(case, 1), probe.markers("loader-hauth", 1))
        self.assertEqual(set(probe.markers(case)) - set(probe.markers("loader-hauth")), {probe.EXISTING})
        for bad, other, boot in (
            (self.transcript("loader-hauth"), case, 0),
            (self.transcript("loader-hauth", 1), case, 0),
            (repaired, "loader-hauth", 0), (repaired, "loader-hauth", 1), (repaired, case, 1),
            (repaired.replace(probe.SET, probe.KEPT), case, 0),
            (repaired + probe.KEPT + "\n", case, 0),
            # The DA parameters precede the lockoutAuth commit: one line, the matching one.
            (repaired.replace(probe.DA_SET, probe.DA_KEPT), case, 0),
            (repaired.replace(probe.DA_SET + "\n", ""), case, 0),
            (repaired + probe.DA_KEPT + "\n", case, 0),
            *((repaired.replace("HAUTH:PERMANENT:0000000000000401", f"HAUTH:PERMANENT:{value:016x}"), case, 0)
              for value in (0x400, 0x405)),
        ):
            with self.subTest(other=other, boot=boot, bad=bad), self.assertRaises(ValueError):
                probe.evaluate(bad, other, boot)

    def test_public_state_around_seeded_boots(self):
        public = {"hauth": {"attributes": 1, "name": "aa"}, "lrec": {"attributes": 2, "name": "bb", "sha256": "11"}}
        cut = {"permanent": 0x401, "lockout_counter": 0, **public}
        repaired = cut | {"permanent": 0x405}
        probe.check_state("loader-hauth-lockout-cut", 0, {"seeded": cut, "after": repaired})
        stale = cut | {"permanent": 0x400}
        fresh = stale | {"permanent": 0x405, "lrec": public["lrec"] | {"sha256": "22"}}
        probe.check_state("loader-hauth-cut-lrec-written", 0, {"seeded": stale, "after": fresh})
        probe.check_state("loader-hauth-cut-hauth-defined", 0, {"seeded": stale | {"lrec": {"rc": 0x18B}}, "after": fresh})
        probe.check_state("loader-hauth-squat", 0, {"seeded": stale, "after": stale})
        probe.check_state("loader-hauth-cut-lrec-written", 1, {"after": fresh})
        for case, boot, seeded, after in (
            ("loader-hauth-lockout-cut", 0, cut, cut),
            ("loader-hauth-lockout-cut", 0, cut, repaired | {"lockout_counter": 1}),
            ("loader-hauth-lockout-cut", 0, cut, fresh | {"permanent": 0x405}),
            ("loader-hauth-cut-lrec-written", 0, stale, stale | {"permanent": 0x405}),
            ("loader-hauth-cut-hauth-written", 0, stale, fresh | {"lrec": {"rc": 0x18B}}),
            ("loader-hauth-squat", 0, stale, fresh),
            ("loader-hauth-unbound", 1, repaired, fresh),
        ):
            with self.subTest(case=case, after=after), self.assertRaises(ValueError):
                probe.check_state(case, boot, {"seeded": seeded, "after": after})

    def test_virtio_rng_is_a_boolean_opt_in_of_the_tpm_fixture_only(self):
        import run
        for kwargs in ({"virtio_rng": True}, {"virtio_rng": 1, "tpm_socket": "x"},
                       {"virtio_rng": True, "tpm_socket": "x", "m5_case": "read"}):
            with self.subTest(kwargs=kwargs), self.assertRaisesRegex(ValueError, "virtio-rng"):
                run.run_guest(**kwargs)

    def test_probe_loader_pairs_only_with_the_native_tpm_kernel(self):
        import build
        with patch.object(build, "ensure_lockfile"), \
                patch.object(build, "source_hash", return_value="s"):
            for loader in ("tpm-loader-probe-test", "tpm-hauth-verify-test", "tpm-hauth-provision-test"):
                for kernel in (None, "milestone-m2", "test-tpm-crb-absent"):
                    with self.subTest(loader=loader, kernel=kernel), \
                            self.assertRaisesRegex(ValueError, loader):
                        build.build(loader, kernel)

    def test_case_substitution_and_malformed_evidence_are_rejected(self):
        for case in ("normal", "absent"):
            other = "absent" if case == "normal" else "normal"
            good = self.transcript(case)
            for bad in (
                self.transcript(other),
                good.replace("TPMCRB:MAPPING:PASS\n", ""),
                good + "TPMCRB:WRITES:00000000000000000000\n",
                good.replace("TPMCRB:BOUNDS_REJECTED:00000000000000000007",
                             "TPMCRB:BOUNDS_REJECTED:7"),
                good.replace("TPMCRB:BOUNDS_REJECTED:00000000000000000007",
                             "TPMCRB:BOUNDS_REJECTED:00000000000000000006"),
                good.replace(f"TPMCRB:WRITES:{12000 if case == 'normal' else 0:020d}",
                             f"TPMCRB:WRITES:{0 if case == 'normal' else 1:020d}"),
                good.replace("TPMCRB:QUARANTINED:00000000000000000001",
                             "TPMCRB:QUARANTINED:00000000000000000000") if case == "absent"
                else good.replace(f"TPMCRB:FAMILY:{0x322E3000:020d}", f"TPMCRB:FAMILY:{0:020d}"),
            ):
                with self.subTest(case=case, bad=bad), self.assertRaises(ValueError):
                    probe.evaluate(bad, case)


class NativeTpmBackendTests(unittest.TestCase):
    def test_refused_terminate_stops_the_child_through_its_control_channel(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            binary = root / "local/swtpm-native/usr/bin/swtpm"
            binary.parent.mkdir(parents=True)
            binary.write_bytes(b"test executable identity")
            report = {}
            with patch.object(probe, "ROOT", root), \
                    patch.object(probe, "LOCAL", root / "local"), \
                    patch.object(probe, "BUILD", root / "build"), \
                    patch.object(probe, "environment", return_value={"PATH": ""}), \
                    patch.object(probe.subprocess, "check_output", return_value="swtpm 0.7.3"), \
                    patch.object(probe.subprocess, "Popen") as start, \
                    patch.object(probe.tpm_seed, "shutdown") as shutdown, \
                    patch.object(Path, "is_socket", return_value=True):
                child = start.return_value
                child.poll.return_value = None
                child.terminate.side_effect = PermissionError(13, "Permission denied")
                child.wait.return_value = 0
                with probe.backend(report) as control:
                    pass
                shutdown.assert_called_once_with(control)
                self.assertEqual(report["backend"]["exit_status"], 0)

    def test_a_swtpm_that_forgot_the_signal_gets_it_again(self):
        late = subprocess.TimeoutExpired("swtpm", 0.5)
        for waits, signals, status in (([late, 0], 2, 0), ([late, late, -15], 3, -15), ([late] * 10 + [-9], 11, -9)):
            with self.subTest(waits=len(waits)), tempfile.TemporaryDirectory() as temporary:
                root, report = Path(temporary), {}
                binary = root / "swtpm"
                binary.write_bytes(b"test executable identity")
                with patch.object(probe, "ROOT", root), patch.object(probe, "BUILD", root / "build"), \
                        patch.object(probe, "swtpm", return_value=(binary, {})), \
                        patch.object(probe.subprocess, "check_output", return_value=""), \
                        patch.object(probe.subprocess, "Popen") as start, \
                        patch.object(Path, "is_socket", return_value=True):
                    child = start.return_value
                    child.poll.return_value = None
                    child.wait.side_effect = waits
                    # One that does not end at all is still a failure.
                    with self.assertRaises(RuntimeError) if status == -9 else contextlib.nullcontext():
                        with probe.backend(report):
                            pass
                    self.assertEqual(child.terminate.call_count, signals)
                    self.assertEqual(report["backend"]["signals_repeated"], signals - 1)
                    self.assertEqual(child.kill.call_count, status == -9)
                    self.assertEqual(report["backend"]["exit_status"], status)

    def test_a_swtpm_that_hides_power_cuts_is_told_not_to(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            binary = root / "swtpm"
            binary.write_bytes(b"test executable identity")
            known = "flags-opt-disable-auto-shutdown"
            for tpm2, known, flags in ((True, known, "startup-clear,disable-auto-shutdown"),
                                       (True, "", "startup-clear"), (False, known, "startup-clear")):
                with self.subTest(tpm2=tpm2, known=known), patch.object(probe, "ROOT", root), \
                        patch.object(probe, "BUILD", root / "build"), \
                        patch.object(probe, "swtpm", return_value=(binary, {})), \
                        patch.object(probe.subprocess, "check_output",
                                     return_value=known), \
                        patch.object(probe.subprocess, "Popen") as start, \
                        patch.object(Path, "is_socket", return_value=True):
                    start.return_value.poll.return_value = None
                    start.return_value.wait.return_value = 0
                    with probe.backend({}, tpm2=tpm2):
                        command = start.call_args.args[0]
                    self.assertEqual(command[command.index("--flags") + 1], flags)

    def test_private_state_uses_portable_options_and_terminates_its_child(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            binary = root / "local/swtpm-native/usr/bin/swtpm"
            binary.parent.mkdir(parents=True)
            binary.write_bytes(b"test executable identity")
            report = {}
            with patch.object(probe, "ROOT", root), \
                    patch.object(probe, "LOCAL", root / "local"), \
                    patch.object(probe, "BUILD", root / "build"), \
                    patch.object(probe, "environment", return_value={"PATH": ""}), \
                    patch.object(probe.subprocess, "check_output", return_value="swtpm 0.7.3"), \
                    patch.object(probe.subprocess, "Popen") as start, \
                    patch.object(Path, "is_socket", return_value=True):
                child = start.return_value
                child.poll.return_value = None
                child.wait.return_value = 0
                with probe.backend(report) as control:
                    command = start.call_args.args[0]
                    state_option = command[command.index("--tpmstate") + 1]
                    self.assertNotIn(",lock", state_option)
                    state = root / state_option.removeprefix("dir=")
                    self.assertEqual(state.stat().st_mode & 0o777, 0o700)
                    self.assertEqual(control.parent, state.parent)
                    self.assertIn(f"type=unixio,path={control.relative_to(root)},mode=0600", command)
                    self.assertEqual(start.call_args.kwargs["cwd"], root)
                child.terminate.assert_called_once_with()
                child.wait.assert_called_once_with(timeout=0.5)
                self.assertEqual(report["backend"]["exit_status"], 0)
                saved = report["backend"]
                self.assertEqual(saved["command"], [binary.name, *command[1:]])
                self.assertEqual(root / "build" / saved["log"], state.parent / "backend.log")
                self.assertEqual(saved["directory"], state.parent.relative_to(root / "build").as_posix())
                self.assertNotIn(str(root), str(saved))
                self.assertEqual(command[command.index("--flags") + 1], "startup-clear")
                # A second boot reuses exactly that state; nothing else is accepted.
                with probe.backend(report, state.parent):
                    command = start.call_args.args[0]
                    self.assertEqual(command[command.index("--tpmstate") + 1], state_option)
                for other in (root / "build/tpm/missing", root):
                    with self.subTest(other=other), self.assertRaisesRegex(ValueError, "Reused TPM state"):
                        with probe.backend(report, other):
                            pass


class TpmSeedRetryTests(unittest.TestCase):
    """TPM_RC_RETRY (libtpms 0.9 in CI) is resent, a bounded number of times."""

    def test_tpm_rc_retry_is_resent_and_bounded(self):
        class Socket:
            def __init__(self, codes):
                self.replies, self.sent = b"".join(struct.pack(">HII", 0x8001, 10, rc) for rc in codes), []

            def sendall(self, data):
                self.sent.append(data)

            def recv(self, size):
                chunk, self.replies = self.replies[:size], self.replies[size:]
                return chunk

        tpm = object.__new__(tpm_seed.Tpm)
        tpm.sock = Socket((tpm_seed.RC_RETRY, tpm_seed.RC_AUTH_FAIL))
        self.assertEqual(tpm.cmd("NV_Read")[0], tpm_seed.RC_AUTH_FAIL)
        self.assertEqual(len(tpm.sock.sent), 2)
        self.assertEqual(tpm.sock.sent[0], tpm.sock.sent[1])
        tpm.sock = Socket((tpm_seed.RC_RETRY,) * tpm_seed.RETRIES)
        self.assertEqual(tpm.cmd("NV_Read")[0], tpm_seed.RC_RETRY)
        self.assertEqual(len(tpm.sock.sent), tpm_seed.RETRIES)


class TpmAnchorTemplateTests(unittest.TestCase):
    """The anchor seed's chain and template are the Rust golden vectors and frozen Names (no swtpm needed)."""

    def setUp(self):
        self.root = Path(__file__).resolve().parents[2]

    def test_genesis_is_the_rust_golden_vector(self):
        source = (self.root / "crates/update-core/tests/anchor_chain_model.rs").read_text()
        body = source.split("fn golden_vectors()", 1)[1].split("\n}\n", 1)[0]
        self.assertEqual(re.findall(r'"([0-9a-f]{64})"', body)[:3],
                         [tpm_seed._INSTANCE.hex(), tpm_seed.GENESIS_EVENT.hex(), tpm_seed.GENESIS_CHAIN.hex()])

    def test_native_probe_expects_the_seeded_chain(self):
        source = (self.root / "sdk/examples/ipc-wait-probe/src/main.rs").read_text()
        body = source.split("const GENESIS_CHAIN: [u8; 32] = [", 1)[1].split("];", 1)[0]
        self.assertEqual(bytes(int(value, 16) for value in re.findall(r"0x([0-9a-f]{2})", body)),
                         tpm_seed.GENESIS_CHAIN)

    def test_provisioned_records_start_with_the_literal_rust_marks(self):
        tpm = MagicMock()
        tpm_seed.update_provisioned(tpm)
        written = {call.args[0]: call.args[1] for call in tpm.write_record.call_args_list}
        self.assertEqual(written[tpm_seed.TRIAL], b"BOSTRL01" + bytes(56))
        self.assertEqual(written[tpm_seed.FLOOR], b"BOSFLR01" + struct.pack("<QQQ", 0, 1, 0) + bytes(32))

    def test_domain_zero_extend_has_the_frozen_next_chain(self):
        self.assertEqual(tpm_seed.ANCHOR_NEXT.hex(),
                         "ba929ee819c99d8f0fb01bcec7e0ff999f4e8b3d651079ad127add6b75cd7d96")
        other_domain_event = hashlib.sha256(
            b"BARYON-ANCHOR-EXT-V1" + b"\x01" + tpm_seed.ANCHOR_STORE).digest()
        self.assertNotEqual(other_domain_event, tpm_seed.ANCHOR_EVENT)

    def test_anchor_names_before_and_after_written_are_the_frozen_rust_names(self):
        source = (self.root / "crates/update-core/tests/trial_tpm_constants.rs").read_text()
        block = source.split("anchor_domain(0).unwrap()", 1)[1].split("NV_HAUTH", 1)[0]
        self.assertEqual(re.findall(r'"(000b[0-9a-f]{64})"', block),
                         [tpm_seed.nv_name(tpm_seed.ANCHOR0, attributes, b"", 32).hex()
                          for attributes in (tpm_seed.ATTR_ANCHOR, tpm_seed.ATTR_ANCHOR | tpm_seed.WRITTEN)])


@unittest.skipUnless(shutil.which("swtpm"), "NOT RUN: swtpm absent")
class TpmSeedTests(unittest.TestCase):
    """The seeds build the frozen trial_tpm templates and read back only public state."""

    def setUp(self):
        source = (Path(__file__).resolve().parents[2] / "crates/update-core/src/trial_tpm.rs").read_text()
        self.names = {name: "000b" + digest for name, digest in re.findall(
            r'pub const (NAME_\w+): \[u8; 34\] = name\(h\(\s*"([0-9a-f]{64})"', source)}
        self.assertEqual(set(self.names), {"NAME_HAUTH", "NAME_HAUTH_WRITTEN", "NAME_LREC_WRITTEN"})
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.directory = Path(temporary.name)
        (self.directory / "state").mkdir()
        self.tool = (shutil.which("swtpm"), dict(os.environ))

    def test_each_seed_produces_the_documented_public_state(self):
        cut = tpm_seed.seed(*self.tool, self.directory, "cut")
        self.assertEqual((cut["permanent"] & 0x5, cut["hauth"]["name"]), (0, self.names["NAME_HAUTH_WRITTEN"]))
        self.assertFalse(cut["lrec"]["attributes"] & tpm_seed.WRITTEN)
        self.assertNotIn("sha256", cut["lrec"])
        with tpm_seed.server(*self.tool, self.directory) as tpm:
            tpm.write_record(tpm_seed.LREC, b"BOSLRC01" + bytes(40) + bytes(range(16)))
            before = tpm.lrec()
        flipped = tpm_seed.seed(*self.tool, self.directory, "unbound")
        self.assertEqual(flipped["lrec"]["name"], self.names["NAME_LREC_WRITTEN"])
        with tpm_seed.server(*self.tool, self.directory) as tpm:
            after = tpm.lrec()
        self.assertEqual([at for at in range(64) if before[at] != after[at]], [48])
        self.assertEqual(tpm_seed.snapshot(*self.tool, self.directory), flipped)
        fresh = self.directory / "fresh"
        squat = tpm_seed.AUTHWRITE | tpm_seed.AUTHREAD | tpm_seed.NO_DA
        for name, permanent, attributes in (("foreign-owner", 1, None),
                                            ("squat", 0, squat | tpm_seed.PLATFORMCREATE),
                                            ("owner-squat", 1, squat), ("owner-squat-empty", 0, squat),
                                            ("da-counted", 0, None)):
            with self.subTest(name=name):
                shutil.rmtree(fresh, ignore_errors=True)
                (fresh / "state").mkdir(parents=True)
                state = tpm_seed.seed(*self.tool, fresh, name)
                self.assertEqual((state["permanent"] & 0x5, state["lrec"]), (permanent, {"rc": 0x18B}))
                # Read on the seeding server itself: only the DA seed moves the counter, by one.
                self.assertEqual(state["lockout_counter"], int(name == "da-counted"))
                self.assertEqual(state["hauth"].get("attributes"), attributes)
                if attributes is None:
                    self.assertEqual(state["hauth"], {"rc": 0x18B})
                else:
                    self.assertNotIn(state["hauth"]["name"], self.names.values())

    def test_foreign_lockout_is_nonmatching_even_when_initial_policy_matches(self):
        with tpm_seed.server(*self.tool, self.directory) as tpm:
            tpm.ok("DictionaryAttackParameters", struct.pack(">I", tpm_seed.RH_LOCKOUT),
                   tpm_seed.password(), struct.pack(">III", 32, 600, 86400))
            tpm_seed.foreign_lockout(tpm)
            self.assertEqual(tuple(tpm.property(pt) for pt in (0x20F, 0x210, 0x211)), (32, 601, 86400))

    def test_da_cut_refuses_drift_during_policy_readback(self):
        with tpm_seed.server(*self.tool, self.directory) as tpm:
            read = tpm.property

            def changed_recovery_time(pt):
                value = read(pt)
                return value + 1 if pt == 0x210 else value

            with patch.object(tpm, "property", side_effect=changed_recovery_time):
                with self.assertRaisesRegex(RuntimeError, "DA policy"):
                    tpm_seed.da_cut(tpm)

    def test_clear_leaves_the_public_state_of_a_new_tpm(self):
        # REL-05 §7.9: after TPM2_Clear nothing the loader reads differs from a never-provisioned TPM.
        fresh, cleared = self.directory / "fresh", self.directory / "cleared"
        for directory in (fresh, cleared):
            (directory / "state").mkdir(parents=True)
        new = tpm_seed.seed(*self.tool, fresh, "fresh")
        self.assertEqual((new["permanent"] & 0x5, new["hauth"], new["lrec"]), (0, {"rc": 0x18B}, {"rc": 0x18B}))
        self.assertNotEqual(tpm_seed.seed(*self.tool, cleared, "lockout-cut"), new)
        self.assertEqual(tpm_seed.seed(*self.tool, cleared, "clear"), new)

    def test_cut_points_leave_the_documented_public_state(self):
        source = (Path(__file__).resolve().parents[2] / "crates/update-core/src/trial.rs").read_text()
        self.assertIn(f'LREC_MAGIC: [u8; 8] = *b"{tpm_seed.LREC_MAGIC.decode()}";', source)
        self.assertIn(f"LREC_BINDING_LEN: usize = {tpm_seed.LREC_BINDING_LEN};", source)
        self.assertIn("sha256(hauth)[..LREC_BINDING_LEN]", source)
        for name, permanent, hauth, lrec in (("hauth-defined", 0, "NAME_HAUTH", None),
                                             ("hauth-written", 0, "NAME_HAUTH_WRITTEN", None),
                                             ("lrec-written", 0, "NAME_HAUTH_WRITTEN", "NAME_LREC_WRITTEN"),
                                             ("foreign-lockout", 5, "NAME_HAUTH_WRITTEN", "NAME_LREC_WRITTEN"),
                                             ("da-cut", 1, "NAME_HAUTH_WRITTEN", "NAME_LREC_WRITTEN"),
                                             ("lockout-cut", 1, "NAME_HAUTH_WRITTEN", "NAME_LREC_WRITTEN"),
                                             # Publicly identical to lockout-cut: only PolicySecret tells them apart.
                                             ("foreign-planted", 1, "NAME_HAUTH_WRITTEN", "NAME_LREC_WRITTEN")):
            with self.subTest(name=name):
                directory = self.directory / name
                (directory / "state").mkdir(parents=True)
                state = tpm_seed.seed(*self.tool, directory, name)
                self.assertEqual((state["permanent"] & 0x5, state["lockout_counter"], state["hauth"]["name"]),
                                 (permanent, 0, self.names[hauth]))
                if lrec is None:
                    self.assertEqual(state["lrec"], {"rc": 0x18B})
                    continue
                self.assertEqual(state["lrec"]["name"], self.names[lrec])
                with tpm_seed.server(*self.tool, directory) as tpm:
                    record = tpm.lrec()
                self.assertEqual(record[:48], tpm_seed.LREC_MAGIC + bytes(40))
                self.assertEqual(state["lrec"]["sha256"], hashlib.sha256(record).hexdigest())

    def test_anchor_seeds_leave_the_golden_genesis_moved_chain_or_no_index(self):
        states = {}
        for name in ("fresh", "anchor-unseeded", "anchor-seeded", "anchor-moved"):
            (self.directory / name / "state").mkdir(parents=True)
            states[name] = tpm_seed.seed(*self.tool, self.directory / name, name)
        self.assertEqual(states["anchor-unseeded"], states["fresh"])
        self.assertEqual(states["fresh"]["anchor"], {"rc": 0x18B})
        written = tpm_seed.ATTR_ANCHOR | tpm_seed.WRITTEN
        self.assertEqual(states["anchor-seeded"]["anchor"],
                         {"attributes": written, "name": tpm_seed.nv_name(tpm_seed.ANCHOR0, written, b"", 32).hex(),
                          "sha256": hashlib.sha256(tpm_seed.GENESIS_CHAIN).hexdigest()})
        self.assertEqual(states["anchor-moved"], states["anchor-seeded"] | {
            "anchor": states["anchor-seeded"]["anchor"] | {
                "sha256": hashlib.sha256(tpm_seed.ANCHOR_NEXT).hexdigest()}})
        # Only the anchor index differs from a fresh TPM, and it survives a restart of the swtpm.
        self.assertEqual(states["anchor-seeded"] | {"anchor": states["fresh"]["anchor"]}, states["fresh"])
        self.assertEqual(tpm_seed.snapshot(*self.tool, self.directory / "anchor-seeded"), states["anchor-seeded"])


if __name__ == "__main__":
    unittest.main()
