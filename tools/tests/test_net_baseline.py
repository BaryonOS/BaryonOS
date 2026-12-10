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
            *SNAP("SERVICE"), N("NETSVC:ENTROPY_BYTES", 8)]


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


if __name__ == "__main__":
    unittest.main()
