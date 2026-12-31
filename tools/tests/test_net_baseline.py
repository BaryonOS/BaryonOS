#!/usr/bin/env python3
"""Host tests for the FR-R02 baseline-marker parser; no QEMU or native evidence."""
from __future__ import annotations
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from net_baseline import LATE_AFTER, LEAK, MISSING, PASS, UNREADABLE, parse

N = lambda prefix, value: f"{prefix}:{value:020d}"
BASE = lambda h=6, s=0: [N("NETSVC:BASELINE:HANDLES", h), N("NETSVC:BASELINE:SOCKETS", s)]
AFTER = lambda h=6, s=0: [N("NETSVC:AFTER:HANDLES", h), N("NETSVC:AFTER:SOCKETS", s)]
SNAP = lambda role: [N(f"NETSVC:{role}:{offset}", 0) for offset in (400, 528, 552)]
EXIT = lambda role, tick: [N(f"NETSVC:{role}_EXIT_TICKS", tick)]


def body(a_after=AFTER(6, 1), b_after=AFTER(4, 0), verdict=()):
    """The order of a stored slice-2 revoke run: BASE, POLICY, APP_A, APP_B, SERVICE."""
    return [*BASE(7), N("NETSVC:REVOKE_TICKS", 57), *SNAP("POLICY"), *AFTER(7, 2),
            *SNAP("APP_A"), *EXIT("APP_A", 62), *a_after,
            *SNAP("APP_B"), *EXIT("APP_B", 468), *b_after, *verdict,
            *SNAP("SERVICE"), N("NETSVC:ENTROPY_BYTES", 32)]


def designated(after, verdict, base=BASE()):
    return [*base, *SNAP("APP_A"), *EXIT("APP_A", 62), *after, verdict, *SNAP("APP_B"), *EXIT("APP_B", 70),
            *AFTER(), *SNAP("SERVICE")]


class DiagnosticTest(unittest.TestCase):
    def test_accepts_the_real_stream_and_strips_only_baseline_lines(self):
        lines = body()
        rest, baseline = parse(lines)
        self.assertEqual(rest, [l for l in lines if not l.startswith(("NETSVC:BASELINE", "NETSVC:AFTER"))])
        self.assertEqual(baseline["base"], {"handles": 7, "sockets": 0})
        self.assertEqual([(a["follows"], a["handles"], a["sockets"]) for a in baseline["after"]],
                         [("POLICY", 7, 2), ("APP_A", 6, 1), ("APP_B", 4, 0)])
        self.assertIsNone(baseline["verdict"])

    def test_ai_persona_exit_takes_its_pair(self):
        # L01 R8: the AI persona exits before the apps are released.
        lines = [*BASE(), *SNAP("AI"), *EXIT("AI", 2), *AFTER(), *SNAP("APP_A"), *EXIT("APP_A", 470),
                 *AFTER(), *SNAP("APP_B"), *EXIT("APP_B", 472), *AFTER(5, 0), *SNAP("SERVICE")]
        self.assertEqual([a["follows"] for a in parse(lines)[1]["after"]], ["AI", "APP_A", "APP_B"])
        with self.assertRaises(ValueError):
            parse([*BASE(), *SNAP("AI"), *EXIT("AI", 2), *SNAP("APP_A")])

    def test_service_gone_means_no_pair(self):
        # Device reset: the service snapshot precedes both exits.
        lines = [*BASE(), *SNAP("SERVICE"), *SNAP("APP_B"), *EXIT("APP_B", 55), *SNAP("APP_A"), *EXIT("APP_A", 56)]
        self.assertEqual(parse(lines)[1]["after"], [])
        with self.assertRaises(ValueError):
            parse(lines[:-1] + EXIT("APP_A", 56) + AFTER())

    def test_rejects_malformed_streams(self):
        good = body()
        a_handles = good.index(AFTER(6, 1)[0])
        mutants = {
            "missing BASE": good[2:],
            "duplicate BASE": BASE(7) + good,
            "BASE not first": [good[2]] + good[:2] + good[3:],
            "AFTER before BASE": AFTER() + good,
            "SOCKETS before HANDLES": good[:a_handles] + good[a_handles:a_handles + 2][::-1] + good[a_handles + 2:],
            "missing SOCKETS half": good[:a_handles + 1] + good[a_handles + 2:],
            "missing HANDLES half": good[:a_handles] + good[a_handles + 1:],
            "missing AFTER pair": body(a_after=[]),
            "duplicate AFTER pair": body(a_after=AFTER() + AFTER()),
            "pair away from an exit": good[:3] + AFTER() + good[3:],
            "pair after the service exit": good + AFTER(),
            "BASE values unreadable": [*BASE(UNREADABLE), *good[2:]],
            "AFTER values unreadable": body(a_after=AFTER(UNREADABLE, 1)),
            "short number": body(a_after=["NETSVC:AFTER:HANDLES:6", AFTER()[1]]),
            "late BASE failure": ["NETSVC:FAIL:BASELINE_LATE"] + good,
            "unknown family line": body(a_after=AFTER() + ["NETSVC:AFTER:PIDS:" + "0" * 20]),
            "verdict in diagnostic mode": body(b_after=AFTER(4, 0), verdict=[PASS]),
        }
        for name, lines in mutants.items():
            with self.subTest(name), self.assertRaises(ValueError):
                parse(lines)

    def test_unreadable_never_compares_equal(self):
        with self.assertRaises(ValueError):
            parse(designated(AFTER(UNREADABLE, 0), PASS, base=BASE(UNREADABLE, 0)), "APP_A")


class DesignatedTest(unittest.TestCase):
    def test_equal_values_pass(self):
        rest, baseline = parse(designated(AFTER(6, 0), PASS), "APP_A")
        self.assertEqual(baseline["verdict"], PASS)
        self.assertNotIn(PASS, rest)

    def test_every_other_outcome_fails(self):
        mutants = {
            "unequal handles printed as PASS": (designated(AFTER(5, 0), PASS), "disagrees"),
            "unequal sockets printed as PASS": (designated(AFTER(6, 1), PASS), "disagrees"),
            "higher handle count printed as PASS": (designated(AFTER(7, 0), PASS), "disagrees"),
            "LEAK printed for equal values": (designated(AFTER(6, 0), LEAK), "disagrees"),
            "MISSING printed with a sample": (designated(AFTER(6, 0), MISSING), "disagrees"),
            "real LEAK": (designated(AFTER(5, 0), LEAK), "failed"),
            "LATE_AFTER is never a pass": (designated(AFTER(6, 0), LATE_AFTER), "failed"),
        }
        mutants["no verdict"] = ([l for l in designated(AFTER(), PASS) if l != PASS], "no baseline verdict")
        mutants["duplicate verdict"] = (designated(AFTER(), PASS)[:9] + [PASS] + designated(AFTER(), PASS)[9:], "misplaced")
        mutants["verdict after the wrong client"] = (designated(AFTER(), PASS), "misplaced")
        for name, (lines, message) in mutants.items():
            role = "APP_B" if name == "verdict after the wrong client" else "APP_A"
            with self.subTest(name), self.assertRaisesRegex(ValueError, message):
                parse(lines, role)

    def test_missing_sample_when_the_service_is_gone(self):
        lines = [*BASE(), *SNAP("SERVICE"), *SNAP("APP_A"), *EXIT("APP_A", 9)]
        with self.assertRaisesRegex(ValueError, "failed: " + MISSING):
            parse(lines + [MISSING], "APP_A")
        with self.assertRaisesRegex(ValueError, "disagrees"):
            parse(lines + [PASS], "APP_A")
        with self.assertRaisesRegex(ValueError, "disagrees"):
            parse(lines + [LATE_AFTER], "APP_A")

    def test_s2x_shaped_designated_run_fails_late_after(self):
        # Shape of the stored s2x revoke boot with APP_B designated (word 528 already set).
        with self.assertRaisesRegex(ValueError, "failed: " + LATE_AFTER):
            parse(body(a_after=AFTER(7, 1), b_after=AFTER(5, 0), verdict=[LATE_AFTER])[:-4], "APP_B")

    def test_unknown_designation(self):
        with self.assertRaises(ValueError):
            parse(designated(AFTER(), PASS), "SERVICE")



class AiLeakSequenceTest(unittest.TestCase):
    """L01 R8b red control: only the kernel fence may stop the boot."""

    @staticmethod
    def serial(fence=3, fail="NETSVC:FAIL:AI_SERVICE_EFFECT", ipc=6):
        from run_network_service import AI_FENCE, BOOT, OFFSETS
        words = dict.fromkeys(OFFSETS, 0)
        words.update({400: 1, 408: 9, 416: ipc, 424: 7, 528: 1, 544: 22, 552: 2})
        return "\n".join([*BOOT, "NETSVC:MANIFEST:PASS", *BASE(), *(N(f"NETSVC:AI:{k:020d}", v) for k, v in words.items()),
                          *EXIT("AI", 2), *AFTER(), *(f"NETSVC:AI_FENCE:{k:020d}:{0:020d}" for k in AI_FENCE[:fence]),
                          fail]) + "\n"

    def test_boot_must_be_followed_by_manifest(self):
        from run_network_service import BOOT, ai_leak_sequence, leak_sequence
        for parse_leak in (ai_leak_sequence, leak_sequence):
            with self.subTest(parser=parse_leak.__name__), self.assertRaisesRegex(
                    ValueError, "^Native boot or manifest order differs$"):
                parse_leak("\n".join(BOOT))

    def test_extra_counter_fails_the_report(self):
        from run_network_service import AI_COUNTERS, sequence
        counters = [N("NETSVC:AI_" + name, 0) for name in AI_COUNTERS]
        tail = "\n".join([*counters, counters[-1], "NETSVC:CLEANUP:PASS", "NETSVC:PASS", "M1:PASS"])
        with self.assertRaisesRegex(ValueError, "duplicate or early AI fence counter"):
            sequence(self.serial(fence=12, fail=tail), "ai-deny")

    def test_only_the_fence_stop_is_accepted(self):
        from run_network_service import ai_leak_sequence
        self.assertEqual(ai_leak_sequence(self.serial())["failed_fence_word"], 440)
        mutants = {
            "persona report stop": self.serial(fail="NETSVC:FAIL:USER_RESULT"),
            "queue stop": self.serial(fail="NETSVC:FAIL:AI_QUEUED"),
            "every fence word printed": self.serial(fence=12),
            "excess fence word": self.serial(fence=12, fail=(
                f"NETSVC:AI_FENCE:{416:020d}:{0:020d}\nNETSVC:FAIL:AI_SERVICE_EFFECT")),
            "earlier fence word failed": self.serial(fence=2),
            "later fence word failed": self.serial(fence=4),
            "persona skipped an attempt": self.serial(ipc=5),
            "app ran": self.serial().replace("NETSVC:MANIFEST:PASS\n", "NETSVC:MANIFEST:PASS\n" + N("NETSVC:APP_A_EXIT_TICKS", 1) + "\n"),
            "output after the stop": self.serial() + N("NETSVC:AI_RELEASE_TICKS", 3) + "\n",
            "panic": self.serial() + "PANIC\n",
        }
        for name, bad in mutants.items():
            with self.subTest(name), self.assertRaises(ValueError):
                ai_leak_sequence(bad)



class SubgrantSequenceTest(unittest.TestCase):
    """A malformed subgrant serial fails the report instead of crashing the runner."""

    def test_repeated_subgrant_marker_is_a_failed_report(self):
        from run_network_service import sequence
        serial = (Path(__file__).parent / "data/network-service-subgrant.serial").read_text()
        release = next(l for l in serial.splitlines() if l.startswith("NETSVC:SUBGRANT_RELEASE_TICKS:"))
        grant = next(l for l in serial.splitlines() if l.startswith("NETSVC:SUBGRANT_TICKS:"))
        for name, extra in (("release twice", release), ("grant after release", grant)):
            bad = serial.replace(release, release + "\n" + extra, 1)
            with self.subTest(name), self.assertRaisesRegex(ValueError, "Duplicate, reordered or late subgrant"):
                sequence(bad, "subgrant")


class AfterPairBoundsTest(unittest.TestCase):
    """ADR-K-SCHED-CONTINUE I4: the service runner bounds each case's AFTER count."""

    def test_min_and_max_accepted_max_plus_one_rejected(self):
        from run_network_service import check_after_pairs
        for case, low, high in (("normal", 0, 2), ("revoke", 0, 3), ("device-reset", 0, 0), ("baseline", 1, 2),
                               ("subgrant", 0, 3)):
            with self.subTest(case):
                check_after_pairs(case, low)
                check_after_pairs(case, high)
                with self.assertRaisesRegex(ValueError, "AFTER pair count"):
                    check_after_pairs(case, high + 1)
        with self.subTest("baseline needs APP_A's pair"), self.assertRaisesRegex(ValueError, "AFTER pair count"):
            check_after_pairs("baseline", 0)

if __name__ == "__main__":
    unittest.main()
