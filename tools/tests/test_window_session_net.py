#!/usr/bin/env python3
"""Host tests for the window-session network smoke verdict; no QEMU or native evidence."""
from __future__ import annotations
import io
import json
import os
import re
import socket
import sys
import unittest
import tempfile
import threading
import time
from contextlib import ExitStack, redirect_stdout
from copy import deepcopy
from pathlib import Path
from unittest import mock
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import incident_log  # noqa: E402
import run_window_session_net as runner  # noqa: E402


def record(**fields: int) -> bytes:
    values = {**runner.EXPECTED, **fields}
    body = b"".join(b"NET:STATUS:%s:%020d\n" % (key.encode(), value) for key, value in values.items())
    return b"NET:STATUS:BEGIN\n" + body + b"NET:STATUS:END\n"


TPM_CHECKS = b"TPMCRB:BOUNDS:PASS\nTPMCRB:MAPPING:PASS\n"
TPM_ABSENT = TPM_CHECKS + b"TPMCRB:ABSENT\n"
# Every product fixture boots without a TPM unless a test attaches one.
DESKTOP_MODE = (b"WINDOW:DISPLAY:WIDTH:00000000000000001280\nWINDOW:DISPLAY:HEIGHT:00000000000000000720\n"
                b"WINDOW:SCALE:00000000000000000001\n")
STARTED = b"NET:MANIFEST:PASS\nWINDOW:MANIFEST:PASS\n" + DESKTOP_MODE + TPM_ABSENT
# The product starts Photos, Sheets and Diagnostics too: eight ready roles.
ROLES = b"WINDOW:INIT:SNAPSHOT:BEGIN\nWINDOW:INITMASK:00000000000000000255\nWINDOW:INIT:SNAPSHOT:END\n"
MANIFESTS = STARTED + ROLES
STARTING = record(IPV4=0, GATEWAY=0, PREFIX=0, LEASES=0)
SERVED = (b"WINDOW:SETTINGS:SERVING:%020d\nWINDOW:SETTINGS:SERVED:%020d\n"
          b"WINDOW:SETTINGS:DROPPED:%020d\n" % (1, 1, 0))


class Verdict(unittest.TestCase):
    def test_expected_lease_after_startup_record_passes(self):
        transcript = MANIFESTS + STARTING + record()
        self.assertEqual(runner.evaluate(transcript), (True, None))
        self.assertEqual(runner.records(transcript)[-1]["IPV4"], 0x0A00020F)

    def test_guest_failure_takes_precedence_over_incomplete_app_startup(self):
        for case in ("default", "product-link", "no-nic"):
            with self.subTest(case=case):
                self.assertEqual(runner.evaluate_product(
                    case, b"KEYRING:FAIL:UNLOCK\n", feature="native-window-session-net"),
                    (False, "KEYRING:FAIL:UNLOCK"))

    def test_network_snapshot_must_follow_current_boot(self):
        snapshot = (b"WINDOW:INIT:SNAPSHOT:BEGIN\n"
                    b"WINDOW:INITMASK:00000000000000000255\n"
                    b"WINDOW:INIT:SNAPSHOT:END\n")
        startup = STARTED + record()
        for transcript in (snapshot + startup, startup + snapshot + b"BOOT:EBS_OK\n",
                           startup + snapshot + STARTED, startup + snapshot + STARTED + snapshot):
            with self.subTest(transcript=transcript):
                self.assertFalse(runner.evaluate_product(
                    "default", transcript, feature="native-window-session-net")[0])

    def test_default_requires_a_served_settings_request(self):
        base = MANIFESTS + record()
        for markers in (b"", b"WINDOW:SETTINGS:SERVING:%020d\nWINDOW:SETTINGS:SERVED:%020d\n" % (0, 0),
                        b"WINDOW:SETTINGS:SERVING:%020d\nWINDOW:SETTINGS:SERVED:%020d\n" % (1, 0)):
            with self.subTest(markers=markers):
                self.assertFalse(runner.evaluate_product("default", base + markers)[0])
        self.assertEqual(runner.evaluate_product("default", base + SERVED), (True, None))

    def test_product_requires_exactly_the_desktop_display_mode(self):
        tail = b"WINDOW:SCALE:00000000000000000001\nNET:MANIFEST:PASS\nWINDOW:MANIFEST:PASS\n" + TPM_ABSENT + ROLES + record() + SERVED
        for modes in (b"", b"WINDOW:DISPLAY:WIDTH:00000000000000000800\nWINDOW:DISPLAY:HEIGHT:00000000000000000600\n", b"WINDOW:DISPLAY:WIDTH:00000000000000001920\nWINDOW:DISPLAY:HEIGHT:00000000000000001080\n",
                      DESKTOP_MODE * 2, b"WINDOW:DISPLAY:WIDTH:00000000000000001280\n",
                      DESKTOP_MODE + b"WINDOW:DISPLAY:HEIGHT:00000000000000000720\n"):
            with self.subTest(modes=modes):
                self.assertFalse(runner.evaluate_product("default", modes + tail)[0])
        self.assertEqual(runner.evaluate_product("default", b"WINDOW:DISPLAY:WIDTH:00000000000000001280\r\nWINDOW:DISPLAY:HEIGHT:00000000000000000720\r\n" + tail),
                         (True, None))
        interleaved = b"WINDOW:DISPLAY:WIDTH:00000000000000001280\nCPU1:LINE\nWINDOW:DISPLAY:HEIGHT:00000000000000000720\n"
        self.assertEqual(runner.evaluate_product("default", interleaved + tail), (True, None))

    def test_display_memory_pins_the_one_mode_and_never_the_scale(self):
        # #1209 slice 1: each VGA memory size admits exactly its own mode, always at scale 1.
        tail = b"NET:MANIFEST:PASS\nWINDOW:MANIFEST:PASS\n" + TPM_ABSENT + ROLES + record() + SERVED
        lines = {mode: b"WINDOW:DISPLAY:WIDTH:%020d\nWINDOW:DISPLAY:HEIGHT:%020d\n" % mode
                 for mode in runner.DISPLAY_MEMORY.values()}
        one, two = b"WINDOW:SCALE:%020d\n" % 1, b"WINDOW:SCALE:%020d\n" % 2
        self.assertEqual(sorted(runner.DISPLAY_MEMORY), [2, 4, 16])
        for memory, expected in runner.DISPLAY_MEMORY.items():
            for mode, line in lines.items():
                with self.subTest(memory=memory, mode=mode):
                    verdict = runner.evaluate_product("default", line + one + tail, display_memory=memory)
                    self.assertEqual(verdict[0], mode == expected, verdict)
            self.assertFalse(runner.evaluate_product("default", lines[expected] + two + tail, display_memory=memory)[0])
            self.assertFalse(runner.evaluate_product("default", lines[expected] + tail, display_memory=memory)[0])
            # A compositor restart prints the scale again; every value must stay 1.
            self.assertEqual(runner.evaluate_product("default", lines[expected] + one * 2 + tail, display_memory=memory),
                             (True, None))
            self.assertFalse(runner.evaluate_product("default", lines[expected] + one + two + tail, display_memory=memory)[0])

    def test_display_memory_names_its_own_report(self):
        self.assertEqual(runner.report_name("default"), "window-session-net-report.json")
        self.assertEqual(runner.report_name("default", display_memory=16), "window-session-net-vgamem16-report.json")
        self.assertEqual(runner.report_name("no-nic", "vm-fr", "swtpm-crb", 2),
                         "window-session-net-no-nic-vm-fr-swtpm-crb-vgamem2-report.json")

    def test_mixed_serial_records_keep_line_boundaries(self):
        snapshot = (b"WINDOW:INIT:SNAPSHOT:BEGIN\r"
                    b"WINDOW:INITMASK:00000000000000000255\r"
                    b"WINDOW:INIT:SNAPSHOT:END\r\n")
        transcript = STARTED + record() + snapshot
        self.assertTrue(runner.apps_ready(transcript))
        self.assertFalse(runner.apps_ready(transcript[:-1]))

    def test_complete_serial_snapshot_suffix_verdict(self):
        snapshot = (
            b"WINDOW:INIT:SNAPSHOT:BEGIN\n"
            b"WINDOW:INITMASK:00000000000000000255\n"
            b"WINDOW:INIT:SNAPSHOT:END\n"
        )
        transcript = STARTED + record() + SERVED + snapshot
        self.assertEqual(runner.evaluate_product(
            "default", STARTED + record() + snapshot, feature="native-window-session-net"),
            (False, "settings service never served the compositor"))
        for newline in (b"\r\n", b"\r"):
            with self.subTest(newline=newline):
                wire = transcript.replace(b"\n", newline)
                self.assertEqual(runner.evaluate_product(
                    "default", wire, feature="native-window-session-net"), (True, None))
                self.assertFalse(runner.evaluate_product(
                    "default", wire[:-len(newline)], feature="native-window-session-net")[0])
        incomplete = transcript.replace(b"\n", b"\r\n")[:-1]
        self.assertFalse(runner.apps_ready(incomplete))
        for case in ("default", "product-link", "no-nic"):
            with self.subTest(case=case):
                passed, reason = runner.evaluate_product(
                    case, incomplete, feature="native-window-session-net")
                self.assertFalse(passed)
                self.assertIn("snapshot", reason)
        self.assertTrue(
            runner.evaluate_product(
                "default", transcript, feature="native-window-session-net"
            )[0]
        )
        for suffix in (
            b"",  # missing snapshot
            snapshot + b"WINDOW:EXIT_SLOT:00000000000000000010\n",
            snapshot + b"WINDOW:FAULT_SLOT:00000000000000000011\n",
            snapshot + b"WINDOW:INVALID_RETURN_SLOT:00000000000000000009\n",
            snapshot.replace(b"255", b"063"),  # old three-app profile
            snapshot[:-1],  # truncated final line: no exact trailing newline
            b"WINDOW:INIT:SNAPSHOT:BEGIN\n"
            b"WINDOW:INITMASK:00000000000000000031\n"
            b"WINDOW:INIT:SNAPSHOT:END\n",  # mask 31
            b"WINDOW:INIT:SNAPSHOT:BEGIN\n"
            b"WINDOW:INITMASK:00000000000000000255\n"
            b"WINDOW:INITMASK:00000000000000000255\n"
            b"WINDOW:INIT:SNAPSHOT:END\n",  # duplicate mask
            snapshot
            + b"WINDOW:INIT:SNAPSHOT:BEGIN\n"
            b"WINDOW:INITMASK:00000000000000000031\n"
            b"WINDOW:INIT:SNAPSHOT:END\n",  # complete 255 then new 31 snapshot
        ):
            self.assertFalse(
                runner.evaluate_product(
                    "default",
                    STARTED + record() + suffix,
                    feature="native-window-session-net",
                )[0]
            )

    def test_missing_manifest_marker_fails(self):
        for missing in (b"NET:MANIFEST:PASS\n", b"WINDOW:MANIFEST:PASS\n"):
            transcript = MANIFESTS.replace(missing, b"") + record()
            self.assertFalse(runner.evaluate(transcript)[0])

    def test_failure_marker_wins_over_a_good_record(self):
        # B C1: any subsystem's failure marker after the lease, not only the network ones.
        for marker in (b"WINDOW:FAIL:CRITICAL_SERVICE_EXIT\n", b"NET:FAIL:X\n", b"NETSVC:FAIL:TIMEOUT\n",
                       b"KEYRING:FAIL:UNLOCK\n", b"M5:FAIL\n", b"M1:FAIL:\n"):
            passed, error = runner.evaluate(MANIFESTS + record() + marker)
            self.assertFalse(passed)
            self.assertIn("FAIL", error)

    def test_words_containing_fail_are_not_markers(self):
        self.assertEqual(runner.evaluate(MANIFESTS + record() + b"NET:FAILOVER:0\nM1:FAILSAFE\n"), (True, None))

    def test_no_lease_fails(self):
        self.assertEqual(runner.evaluate(MANIFESTS + STARTING), (False, "no lease record"))

    def test_first_lease_must_match_exactly(self):
        for wrong in (dict(GATEWAY=0), dict(IPV4=0x0A000210), dict(PREFIX=16), dict(NIC=0), dict(WITHDRAWALS=1)):
            self.assertFalse(runner.evaluate(MANIFESTS + record(**wrong) + record())[0], wrong)

    def test_a_later_withdrawal_or_lease_change_fails(self):
        withdrawn = record(IPV4=0, GATEWAY=0, PREFIX=0, WITHDRAWALS=1)
        for later in (withdrawn, record(GATEWAY=0x0A000201), record(LEASES=2)):
            passed, error = runner.evaluate(MANIFESTS + STARTING + record() + later)
            self.assertFalse(passed, later)
            self.assertIn("unexpected lease records", error)

    def test_serial_head_accepts_the_exact_bound_but_rejects_overflow(self):
        import tempfile
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "serial.txt"
            self.assertEqual(runner.serial_head(path), b"")
            path.write_bytes(b"x" * runner.SERIAL_LIMIT)
            self.assertEqual(len(runner.serial_head(path)), runner.SERIAL_LIMIT)
            path.write_bytes(b"x" * (runner.SERIAL_LIMIT + 1))
            with self.assertRaisesRegex(ValueError, "serial.*limit|Oversized"):
                runner.serial_head(path)

    def test_valid_prefix_cannot_hide_a_late_failure_beyond_the_serial_bound(self):
        import tempfile
        prefix = MANIFESTS + record()
        raw = prefix + b"\n" * (runner.SERIAL_LIMIT - len(prefix)) + b"WINDOW:FAIL:CRITICAL_SERVICE_EXIT\n"
        self.assertFalse(runner.evaluate(raw)[0])
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "serial.txt"
            path.write_bytes(raw)
            with self.assertRaisesRegex(ValueError, "serial.*limit|Oversized"):
                runner.serial_head(path)

    def test_truncated_record_is_ignored(self):
        transcript = MANIFESTS + record()[:-len(b"NET:STATUS:END\n")]
        self.assertEqual(runner.records(transcript), [])
        self.assertFalse(runner.evaluate(transcript)[0])

    def test_only_the_net_apps_and_release_profiles_are_accepted(self):
        good = {"loader_feature": runner.LOADER, "source_sha256": "s", "source_fingerprint_version": 3}
        for feature in ("native-window-session-net", "native-window-session-release"):
            self.assertEqual(runner.mismatches({**good, "kernel_feature": feature}, "s"), [])
        for feature in ("native-window-session", "native-window-session-release-x", None):
            self.assertEqual(runner.mismatches({**good, "kernel_feature": feature}, "s"), ["kernel_feature"])
        self.assertEqual(runner.mismatches({**good, "kernel_feature": "native-window-session-release"}, "t"),
                         ["source_sha256"])

    def test_network_stays_inside_qemu_user_networking(self):
        netdevs = [runner.NETWORK[i + 1] for i, item in enumerate(runner.NETWORK) if item == "-netdev"]
        self.assertEqual(netdevs, ["user,id=net0,restrict=off,ipv6=off"])
        self.assertNotIn("hostfwd", " ".join(runner.NETWORK))


def control(toggles=(False, True), phase="done") -> dict:
    trace = [dict(request={"execute": "qmp_capabilities"}, response={"return": {}})]
    trace += [dict(request={"execute": "set_link", "arguments": {"name": "net0", "up": up}},
                   response={"return": {}}) for up in toggles]
    return dict(phase=phase, trace=trace, actions=[])


EVENT = b"NETLINK:EVENT:%s:%020d\n"
WITHDRAWN = record(IPV4=0, GATEWAY=0, PREFIX=0, WITHDRAWALS=1)
RELEASED = record(LEASES=2, WITHDRAWALS=1)
SEEN = b"NET:SHOWN:%020d\n"
CYCLE = (MANIFESTS + SERVED + STARTING + SEEN % 5 + EVENT % (b"UP", 1) + record() + SEEN % 6
         + EVENT % (b"DOWN", 2) + WITHDRAWN + SEEN % 4 + EVENT % (b"UP", 3) + SEEN % 5 + RELEASED + SEEN % 6)
NO_NIC = record(NIC=0, IPV4=0, GATEWAY=0, PREFIX=0, LEASES=0)


class ClientModeContract(unittest.TestCase):
    def test_window_resolver_and_native_subgrant_have_disjoint_dispatch(self):
        """The earlier diverging slirp branch must not consume the subgrant mode."""
        root = Path(__file__).resolve().parents[2]
        client = (root / "sdk/examples/network-service/src/client.rs").read_text()
        window = (root / "kernel/src/m2/m3/window_net.rs").read_text()
        resolve_mode = re.search(r"const WINDOW_RESOLVE_MODE: u64 = (\d+);", client)
        slirp = re.search(r"if matches!\(mode, (\d+)\.\.=(\d+) \| WINDOW_RESOLVE_MODE\)", client)
        subgrant = re.search(
            r"if support::word\(104\) == (\d+) \{\s*check\(slot == 1, 221\);\s*subgranted\(",
            client,
        )
        modes = re.search(r"const MODE: u64 = if LINK \{ (\d+) \} else \{ (\d+) \};", window)
        self.assertIsNotNone(slirp, "missing native slirp dispatch")
        self.assertIsNotNone(resolve_mode, "missing named window resolver mode")
        self.assertIsNotNone(subgrant, "missing native subgrant dispatch")
        self.assertIsNotNone(modes, "missing window client bootstrap modes")
        first, last = map(int, slirp.groups())
        resolve = int(resolve_mode[1])
        link, bootstrap_resolve = map(int, modes.groups())
        slirp_modes = set(range(first, last + 1)) | {resolve}
        self.assertEqual((first, last, link), (7, 12, 12))
        self.assertEqual(int(subgrant[1]), 15)
        self.assertNotIn(15, slirp_modes, "slirp would exit before the subgrant helper runs")
        self.assertEqual(bootstrap_resolve, resolve)
        self.assertEqual(runner.MODES["resolve"], resolve)
        self.assertEqual(runner.MODES["link"], link)
        self.assertRegex(client, r"if mode == WINDOW_RESOLVE_MODE \{\s*// Without an SOA")
        self.assertRegex(client, r"else if mode != WINDOW_RESOLVE_MODE \{\s*exercise\(")


class ProductCases(unittest.TestCase):
    def test_product_link_cycle_passes(self):
        self.assertEqual(runner.evaluate_product("product-link", CYCLE, control()), (True, None))

    def link_trace(self, epochs):
        parts = [MANIFESTS + SERVED + STARTING]
        for epoch in range(1, epochs + 1):
            event = EVENT % (b"UP" if epoch % 2 else b"DOWN", epoch)
            parts.extend((event, event.replace(b"EVENT", b"QUERY")))
            if epoch == 1:
                parts.append(record())
            elif epoch == 2:
                parts.append(WITHDRAWN)
        return parts

    def test_burst_needs_a_full_budget_then_exhaustion_and_no_stale_route(self):
        def evidence(attempts):
            serial = b"".join(self.link_trace(attempts))
            marker = b"NETLINK:EXHAUSTED:%020d\n" % attempts
            offline = record(NIC=0, IPV4=0, GATEWAY=0, PREFIX=0, WITHDRAWALS=1)
            return serial + marker + offline + SEEN % 2, control([bool(i % 2) for i in range(attempts)])

        case = "product-link-burst"
        serial, trace = evidence(1300)
        check = runner.evaluate_product
        self.assertEqual(check(case, serial, trace), (True, None))
        self.assertFalse(check(case, *evidence(1024))[0])
        self.assertFalse(check(case, *evidence(2049))[0])
        self.assertFalse(check(case, serial.replace(b"EXHAUSTED", b"OTHER"), trace)[0])
        self.assertFalse(check(case, serial.replace(b"NIC:00000000000000000000",
                                                   b"NIC:00000000000000000001"), trace)[0])
        self.assertFalse(check(case, serial + RELEASED, trace)[0])
        self.assertIn("display", check(case, serial + SEEN % 3, trace)[1])
        self.assertFalse(check(case, serial, control([False, True] * 649))[0])

    def test_sustained_link_needs_all_1026_edges_and_the_last_lease(self):
        parts = self.link_trace(1027)
        serial = b"".join(parts)
        trace = control([False, True] * 513)
        check = runner.evaluate_product
        case = "product-link-sustained"
        self.assertEqual(check(case, serial + RELEASED, trace), (True, None))
        self.assertFalse(check(case, serial + RELEASED, control([False, True] * 512))[0])
        self.assertFalse(check(case, serial, trace)[0])
        self.assertFalse(check(case, serial.replace(parts[-3], b"") + RELEASED, trace)[0])
        self.assertFalse(check(case, serial.replace(parts[-2], RELEASED + parts[-2]), trace)[0])
        self.assertFalse(check(case, serial + RELEASED + NO_NIC, trace)[0])
        self.assertFalse(check(case, serial.replace(parts[-1], RELEASED + parts[-1]), trace)[0])
        for i, status in ((2, record()), (5, WITHDRAWN)):
            early = serial.replace(parts[i] + status, status + parts[i])
            self.assertFalse(check(case, early + RELEASED, trace)[0])
        self.assertFalse(check("product-link", serial + RELEASED, trace)[0])

    def test_only_the_first_end_of_a_display_group_counts(self):
        def lines(*parts):
            return b"".join(b"WINDOW:%s:%020d\n" % part for part in parts)
        new = (b"RESTART_GENERATION", 2)
        for parts, ends in (
                (((b"FAULT_SLOT", 5), new, (b"FAULT_SLOT", 6), (b"EXIT_SLOT", 5)), [5, 6]),
                (((b"EXIT_SLOT", 5), (b"FAULT_SLOT", 6)), [5, 6]),
                (((b"EXIT_SLOT", 5), new, (b"EXIT_SLOT", 5)), [5, 5]),
                (((b"FAULT_SLOT", 8), (b"EXIT_SLOT", 5)), [8, 5]),
                (((b"FAULT_SLOT", 4), (b"EXIT_SLOT", 3)), [4, 3])):
            self.assertEqual(runner.first_ends(lines(*parts)), ends, parts)

    def test_the_display_limit_needs_three_replacements_and_the_end_of_init(self):
        fault = b"WINDOW:FAULT_SLOT:%020d\n" % 5
        replaced = [fault + b"WINDOW:RESTART_GENERATION:%020d\n" % generation for generation in (2, 3, 4)]
        end = b"WINDOW:EXIT_SLOT:%020d\nWINDOW:EXIT_CODE:%020d\nWINDOW:FAIL:INIT_EXIT\n"
        full = b"".join(replaced) + fault
        self.assertEqual(runner.evaluate_product("display-limit", full + end % (0, 11)), (True, None))
        for transcript in (full, b"".join(replaced[:2]) + fault + end % (0, 11), end % (0, 11),
                           full + end % (0, 15), full + end % (7, 11), b"".join(replaced) + end % (0, 11),
                           full + b"WINDOW:FAIL:CRITICAL_SERVICE_EXIT\n"):
            self.assertFalse(runner.evaluate_product("display-limit", transcript)[0], transcript)

    def test_product_link_needs_withdrawal_and_release(self):
        for transcript in (CYCLE.replace(WITHDRAWN, b""), CYCLE.replace(RELEASED, b""),
                           CYCLE + record(LEASES=3, WITHDRAWALS=2),
                           CYCLE.replace(RELEASED, record(LEASES=2, WITHDRAWALS=0))):
            self.assertFalse(runner.evaluate_product("product-link", transcript, control())[0])

    def test_product_link_order_and_events(self):
        early = CYCLE.replace(EVENT % (b"DOWN", 2) + WITHDRAWN, WITHDRAWN + EVENT % (b"DOWN", 2))
        self.assertFalse(runner.evaluate_product("product-link", early, control())[0])
        extra = CYCLE + EVENT % (b"DOWN", 4)
        self.assertFalse(runner.evaluate_product("product-link", extra, control())[0])

    def test_the_display_names_the_reason(self):
        for case, serial, evidence in (
                ("product-link", CYCLE.replace(SEEN % 4, b""), control()),
                ("product-link", CYCLE.replace(SEEN % 4, SEEN % 3), control()),
                ("product-link", CYCLE + SEEN % 5, control())):
            passed, error = runner.evaluate_product(case, serial, evidence)
            self.assertFalse(passed)
            self.assertIn("display", error)

    def test_product_link_requires_the_qmp_cycle(self):
        for evidence in (None, control(phase="wait-release"), control(toggles=(False,)),
                         control(toggles=(False, True, False))):
            self.assertFalse(runner.evaluate_product("product-link", CYCLE, evidence)[0], evidence)

    def test_product_link_failure_marker_fails(self):
        passed, error = runner.evaluate_product("product-link", CYCLE + b"WINDOW:FAIL:CRITICAL_SERVICE_EXIT\n",
                                                control())
        self.assertFalse(passed)
        self.assertIn("FAIL", error)

    def test_a_recovery_case_needs_exactly_its_replacements_and_a_new_lease(self):
        down = record(**runner.NO_NIC)
        def served(epoch: int) -> bytes:
            return b"SERVICE:RESTART_SLOT:%020d\nSERVICE:RESTART_EPOCH:%020d\n" % (8, epoch)
        start = SERVED + MANIFESTS + STARTING + record()
        def stored(count: int, lost: int = 0) -> bytes:
            return b"WINDOW:INCIDENTS:STORED:%020d\nWINDOW:INCIDENTS:LOST:%020d\n" % (count, lost)
        silent = start + down + served(2) + STARTING + record()
        once = silent + stored(1)
        def shown(apps: int, incidents: int, *slots: int) -> bytes:
            return (b"".join(b"WINDOW:FAULT_SLOT:%020d\n" % slot for slot in slots) + b"WINDOW:RESTART_GENERATION:%020d\nWINDOW:RECOVERIES:%020d\nWINDOW:REBIND_ACKS:%020d\n"
                    % (2, 1, apps) + stored(incidents))
        display = shown(31, 2, 4, 8)
        limit = b"SERVICE:LIMIT:%020d\n" % 8
        off = start + down + served(2) + served(3) + served(4) + limit + SEEN % 2 + stored(4)
        loops = b"RECOVERY:T0:%020d\nRECOVERY:T0:%020d\nRECOVERY:SILENT:8:100\n" % (8, 3)
        hang = start + loops + b"RECOVERY:SILENT:3:100\nSERVICE:SILENT:%020d\n" % 8
        alone = start + shown(29, 1, 4)
        early = SERVED + MANIFESTS + STARTING + down + served(2) + STARTING + record() + stored(1)
        for case, transcript in (("service-random", early), ("service-fault", once), ("service-exit", once), ("service-device", once),
                                 ("service-limit", off), ("service-hang", hang),
                                 ("service-and-display", once + display), ("display-app-hang", alone),
                                 ("start-app-hang", start + shown(30, 1, 4)),
                                 ("source-fault", start + shown(31, 1, 5)),
                                 ("source-exit", start + shown(31, 1, 5).replace(b"FAULT", b"EXIT")),
                                 ("policy-fault", start + shown(31, 1, 6)),
                                 ("policy-exit", start + shown(31, 1, 6).replace(b"FAULT", b"EXIT")),
                                 ("source-and-policy", start + b"WINDOW:RESTART_GENERATION:%020d\n" % 2
                                  + shown(31, 2, 5, 6).replace(b"GENERATION:%020d" % 2, b"GENERATION:%020d" % 3)
                                  .replace(b"RECOVERIES:%020d" % 1, b"RECOVERIES:%020d" % 2))):
            self.assertEqual(runner.evaluate_product(case, transcript, feature=runner.CASES[case][0]), (True, None), case)
        for case, transcript in (
                ("service-random", once), ("service-random", early + down), ("service-random", start + stored(1)),
                ("service-fault", early), ("service-fault", silent), ("service-fault", silent + stored(0, 1)), ("service-fault", once + stored(1, 1)),
                ("service-fault", start), ("service-fault", once + display), ("service-fault", once + down),
                ("service-fault", start + served(2) + record()), ("service-fault", start + down + served(1) + record()),
                ("service-fault", once + b"WINDOW:FAIL:CRITICAL_SERVICE_EXIT\n"), ("service-and-display", once),
                ("service-hang", start + loops), ("service-hang", hang + b"SERVICE:SILENT:%020d\n" % 3),
                ("service-hang", hang + stored(1)), ("service-hang", hang.replace(b"SILENT:3:100", b"SILENT:3:50")),
                ("service-hang", hang.replace(b"RECOVERY:T0:%020d\n" % 3, b"")),
                ("service-hang", hang + served(2)), ("service-fault", once + b"SERVICE:SILENT:%020d\n" % 8),
                ("display-app-hang", start), ("display-app-hang", once), ("display-app-hang", alone + down),
                ("display-app-hang", start + shown(0, 1, 4)), ("source-fault", start + shown(31, 1, 4)),
                ("source-fault", start + shown(31, 1, 4, 5)), ("source-and-policy", start + shown(31, 1, 5)), ("source-and-policy", start + shown(31, 1, 5, 6)), ("start-app-hang", alone),
                ("source-fault", alone), ("policy-exit", start + b"WINDOW:FAIL:CRITICAL_SERVICE_EXIT\n"),
                ("display-app-hang", start + b"WINDOW:RESTART_GENERATION:%020d\n" % 2 + stored(1)),
                ("service-limit", off.replace(limit, b"")), ("service-limit", off.replace(SEEN % 2, b"")), ("service-limit", off + record())):
            self.assertFalse(runner.evaluate_product(case, transcript, feature=runner.CASES[case][0])[0], (case, transcript[-200:]))

    def test_the_incident_log_reader_refuses_damage(self):
        entry = bytearray(incident_log.ENTRY)
        entry[0:4], entry[8:12], entry[16] = b"\x05\0\0\0", b"\x09\0\0\0", 2
        entry[24:27], entry[28], entry[32] = bytes((3, 6, 1)), 1, 20
        def sealed(count: int, body: bytes) -> bytes:
            data = b"BARYINCI" + bytes((1, count, 0, 0, 0, 0, 0, 0)) + body
            data = data.ljust(incident_log.SIZE - 8, b"\0")
            return data + incident_log.fnv(data).to_bytes(8, "little")
        good = sealed(1, bytes(entry))
        self.assertEqual(incident_log.decode(good), [{
            "first": 5, "last": 9, "count": 2, "fault": "InvalidInstruction", "service": "Network",
            "outcome": "Restarted", "attempt": 1, "seconds": 20, "image": 0, "code": ""}])
        for bad in (good[:-1], good[:40] + b"\x01" + good[41:], sealed(0, bytes(entry)), sealed(41, b"")):
            with self.assertRaises(ValueError):
                incident_log.decode(bad)
        # A run without any incident: the volume has no place for the log yet.
        for objects in ([], [{"object": incident_log.OBJECT, "present": False}]):
            with patch.object(incident_log.volume_disk, "analyse", return_value={"objects": objects}):
                self.assertEqual(incident_log.read(b""), [])

    def test_a_replacement_asks_for_the_previous_address_and_never_searches(self):
        def message(kind: int, requested: bool, server: bool, source: bytes = b"\x00\x44") -> bytes:
            options = bytes([53, 1, kind]) + (bytes([50, 4, 10, 0, 2, 15]) if requested else b"")
            options += (bytes([54, 4, 10, 0, 2, 2]) if server else b"") + b"\xff"
            frame = (bytes(12) + b"\x08\x00\x45" + bytes(19) + source + b"\x00\x43" + bytes(4)
                     + bytes(236) + b"\x63\x82\x53\x63" + options)
            return bytes(8) + len(frame).to_bytes(4, "little") * 2 + frame
        search, select, again = message(1, False, False), message(3, True, True), message(3, True, False)
        with tempfile.TemporaryDirectory() as directory:
            capture = Path(directory) / "net.pcap"
            # A frame from another port is not a message of the DHCP client.
            capture.write_bytes(bytes(24) + search + select + message(3, True, False, b"\x00\x45") + again)
            sent = runner.guest_dhcp(capture)
        self.assertEqual(sent, [(1, None, False), (3, "10.0.2.15", True), (3, "10.0.2.15", False)])
        runner.resumed("service-exit", sent)
        runner.resumed("service-limit", sent[:2])
        runner.resumed("service-random", sent[:2])
        for case, wrong in (("service-exit", sent[:2]), ("service-exit", sent[:2] + sent[:2]),
                            ("service-exit", sent[:2] + [(3, "10.0.2.16", False)]), ("service-limit", sent), ("service-random", sent)):
            with self.assertRaises(ValueError, msg=(case, wrong)):
                runner.resumed(case, wrong)

    def test_the_held_random_source_answers_after_the_fault(self):
        plan, chosen, fault = (b"%s:%020d\n" % (name, 8) for name in (b"RECOVERY:PLAN", b"RECOVERY:T0",
                                                                     b"WINDOW:FAULT_SLOT"))
        with tempfile.TemporaryDirectory() as root:
            # Longer than a socket address may be.
            directory = Path(root) / ("d" * 60) / ("e" * 60)
            directory.mkdir(parents=True)
            serial, source = directory / "serial.txt", runner.HeldRandom(directory)
            self.addCleanup(source.close)
            handle = os.open(directory, os.O_PATH)
            self.addCleanup(os.close, handle)
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as guest:
                guest.connect(f"/proc/self/fd/{handle}/rng.sock")
                guest.settimeout(5)
                def receive(count: int) -> bytes:
                    # A socket with a timeout ignores MSG_WAITALL, and the parts of an answer can arrive apart.
                    data = b""
                    while len(data) < count and (part := guest.recv(count - len(data))):
                        data += part
                    return data
                def ask() -> bytes:
                    guest.sendall(b"\x02\x08")
                    return receive(8)
                def last() -> tuple[bool, bool]:
                    # The source writes it down just after its answer.
                    for _ in range(500):
                        if len(source.answered) == asked:
                            return source.answered[-1]["chosen"], source.answered[-1]["ended"]
                        time.sleep(0.01)
                    self.fail("the answer was not written down")
                self.assertEqual((len(ask()), source.answered), (8, []))  # the firmware: no serial output yet
                serial.write_bytes(plan)
                with patch.object(runner, "RANDOM_HOLD_S", 0.05):
                    self.assertEqual(len(ask()), 8)
                    asked = 1
                    self.assertEqual(last(), (False, False))  # an earlier request; the process is not chosen yet
                with patch.object(runner, "RANDOM_HOLD_S", 1):
                    # Both parts of one guest request share one hold.
                    started = time.monotonic()
                    guest.sendall(b"\x02\xff\x02\x01")
                    self.assertEqual(len(receive(256)), 256)
                    self.assertTrue(1 <= time.monotonic() - started < 2)
                held, seen = threading.Event(), source._seen
                def watch(line: bytes) -> bool:
                    found = seen(line)
                    if b"FAULT_SLOT" in line and not found:
                        held.set()
                    return found
                with patch.object(runner, "RANDOM_HOLD_S", 60), patch.object(source, "_seen", watch):
                    guest.sendall(b"\x02\x08")
                    self.assertTrue(held.wait(5))
                    guest.settimeout(0.1)
                    with self.assertRaises(TimeoutError):
                        guest.recv(1)
                    self.assertFalse(source.ended_first())
                    serial.write_bytes(plan + chosen + fault)
                    guest.settimeout(5)
                    self.assertEqual(len(receive(8)), 8)
                asked = 4
                self.assertEqual((last(), source.ended_first()), ((True, True), True))
                # On a quick computer the fault is there before the source has read the request.
                source.answered.clear()
                serial.write_bytes(plan + fault)
                self.assertFalse(source.ended_first())  # an end that the plan did not choose
                serial.write_bytes(plan + chosen + fault)
                self.assertEqual(len(ask()), 8)
                asked = 1
                self.assertEqual((last(), source.ended_first()), ((True, True), True))
                # An answer after the choice and before the end proves nothing, also when the end follows.
                serial.write_bytes(plan + chosen)
                with patch.object(runner, "RANDOM_HOLD_S", 0.05):
                    self.assertEqual(len(ask()), 8)
                asked = 2
                self.assertEqual(last(), (True, False))
                serial.write_bytes(plan + chosen + fault)
                self.assertFalse(source.ended_first())

    def test_no_nic_down_record_passes(self):
        self.assertEqual(runner.evaluate_product("no-nic", MANIFESTS + SERVED + NO_NIC), (True, None))

    def test_every_product_case_requires_the_settings_service(self):
        unserved = (False, "settings service never served the compositor")
        self.assertEqual(runner.evaluate_product("no-nic", MANIFESTS + NO_NIC), unserved)
        self.assertEqual(runner.evaluate_product("product-link", CYCLE.replace(SERVED, b""),
                                                 control()), unserved)

    def test_tpm_outcome_must_match_the_attached_device(self):
        family = b"TPMCRB:FAMILY:%020d\n" % 0x322E3000
        ready = TPM_CHECKS + family + b"TPMCRB:READY\n"
        unusable = TPM_CHECKS + b"TPMCRB:EFFECT:00000000000000000001\nTPMCRB:UNAVAILABLE:FAULT\n"
        boot = b"NET:MANIFEST:PASS\nWINDOW:MANIFEST:PASS\n" + DESKTOP_MODE + b"%s" + ROLES + SERVED + NO_NIC

        def verdict(tpm, option):
            return runner.evaluate_product("no-nic", boot % tpm, tpm_option=option)[0]

        # Accepted: the outcome the attached device implies, desktop still up.
        self.assertTrue(verdict(TPM_ABSENT, "none"))
        self.assertTrue(verdict(ready, "swtpm-crb"))
        self.assertTrue(verdict(unusable, "swtpm12-crb"))
        self.assertTrue(verdict(TPM_CHECKS + b"TPMCRB:UNAVAILABLE:TPM12\n", "swtpm12-crb"))
        self.assertTrue(verdict(TPM_ABSENT + b"TPMCRB:MAPPING:PASS\n", "none"))  # restart check
        for tpm, option in (
                (ready, "none"),                                     # a TPM where none is attached
                (TPM_CHECKS + family + b"TPMCRB:ABSENT\n", "none"),  # a family without a TPM
                (TPM_ABSENT, "swtpm-crb"),                           # silent loss of the TPM
                (unusable, "swtpm-crb"),                             # a working TPM refused
                (TPM_CHECKS + b"TPMCRB:READY\n", "swtpm-crb"),       # READY without its family
                (TPM_CHECKS + b"TPMCRB:READY\n" + family, "swtpm-crb"),
                (ready, "swtpm12-crb"),                              # a TPM 1.2 used as ready
                (TPM_ABSENT, "swtpm12-crb"),
                (TPM_CHECKS, "none"),                                # the probe never decided
                (TPM_ABSENT + b"TPMCRB:READY\n", "none"),            # two outcomes
                (b"TPMCRB:MAPPING:PASS\nTPMCRB:ABSENT\n", "none"),   # no bounds check
                (b"TPMCRB:BOUNDS:PASS\nTPMCRB:ABSENT\n", "none"),    # no mapping check
                (TPM_ABSENT + b"TPMCRB:FAIL:USER_MAPPING\n", "none"),
                (TPM_CHECKS + family + unusable[len(TPM_CHECKS):], "swtpm12-crb"),  # a refused TPM 2.0
                (TPM_CHECKS + family + family + b"TPMCRB:READY\n", "swtpm-crb"),
                (TPM_CHECKS + b"TPMCRB:FAMILY:00000000000000000001\nTPMCRB:READY\n", "swtpm-crb"),
                (TPM_ABSENT, "swtpm-tis")):                         # an option this gate does not know
            self.assertFalse(verdict(tpm, option), (tpm, option))

    def test_no_nic_rejects_leases_links_and_failures(self):
        for transcript in (MANIFESTS, MANIFESTS + NO_NIC + STARTING, MANIFESTS + NO_NIC + record(),
                           MANIFESTS + NO_NIC + b"NETLINK:ATTACH:STATUS\n",
                           MANIFESTS + NO_NIC + b"WINDOW:FAIL:CRITICAL_SERVICE_EXIT\n",
                           NO_NIC + b"WINDOW:MANIFEST:PASS\n"):
            self.assertFalse(runner.evaluate_product("no-nic", transcript)[0], transcript)

    def test_product_cases_accept_only_product_features(self):
        good = {"loader_feature": runner.LOADER, "source_sha256": "s", "source_fingerprint_version": 3}
        for case in ("product-link", "no-nic"):
            for feature in runner.FEATURES:
                self.assertEqual(runner.mismatches({**good, "kernel_feature": feature}, "s", case), [])
            for feature in ("test-window-session-net-link", "test-window-session-net-resolve", None):
                self.assertEqual(runner.mismatches({**good, "kernel_feature": feature}, "s", case),
                                 ["kernel_feature"])

    def test_the_product_is_rejected_for_resolve_and_link(self):
        good = {"loader_feature": runner.TEST_LOADER, "source_sha256": "s", "source_fingerprint_version": 3}
        for case in ("resolve", "link"):
            self.assertEqual(runner.mismatches({**good, "kernel_feature": "native-window-session-net"}, "s", case),
                             ["kernel_feature"])

    def test_handshake_toggles_only_on_status_records(self):
        hook = runner.ProductLinkHandshake(Path("."), 0.0)
        toggles = []
        hook.toggle = lambda up, process: toggles.append(up)
        steps = [(MANIFESTS + STARTING, [], "wait-lease"),
                 (MANIFESTS + STARTING + record(), [False], "wait-withdrawn"),
                 (MANIFESTS + STARTING + record(), [False], "wait-withdrawn"),
                 (MANIFESTS + record() + WITHDRAWN, [False, True], "wait-release"),
                 (MANIFESTS + record() + WITHDRAWN + RELEASED, [False, True], "done"),
                 (CYCLE, [False, True], "done")]
        for eol in (b"\n", b"\r\n", b"\r"):
            with self.subTest(eol=eol):
                hook.phase = "wait-lease"
                toggles.clear()
                for serial, expected, phase in steps:
                    hook(serial.replace(b"\n", eol), None)
                    self.assertEqual((toggles, hook.phase), (expected, phase))



class TimedLinkCases(unittest.TestCase):
    """Host clock and transcript fixtures only. No duration evidence."""

    @staticmethod
    def trace(cycles):
        serial = [MANIFESTS, SERVED, STARTING]
        evidence = control([False, True] * cycles)
        for i in range(2 * cycles + 1):
            event = EVENT % (b"DOWN" if i % 2 else b"UP", i + 1)
            serial.extend((event, event.replace(b"EVENT", b"QUERY")))
            if i % 2:
                serial.append(record(IPV4=0, GATEWAY=0, PREFIX=0, LEASES=i // 2 + 1, WITHDRAWALS=i // 2 + 1))
            else:
                serial.append(record(LEASES=i // 2 + 1, WITHDRAWALS=i // 2))
            if i < 2 * cycles:
                evidence["actions"].append({"up": bool(i % 2), "completed_s": 5.0 + i // 2 * 1800 + i % 2 * 60})
        return b"".join(serial), evidence

    def test_pilot_cannot_count_as_cadence_and_needs_both_service_observations(self):
        serial, evidence = self.trace(1)
        case = "product-link-outage"
        self.assertEqual(runner.evaluate_product(case, serial, evidence), (True, None))
        self.assertFalse(runner.evaluate_product("product-link-cadence", serial, evidence)[0])
        for bad in (serial.replace(b"NETLINK:QUERY:DOWN", b"ignored"),
                    serial.replace(WITHDRAWN, b"").replace(RELEASED, WITHDRAWN + RELEASED),
                    serial + b"WINDOW:RESTART_GENERATION:00000000000000000002\n",
                    serial + STARTING, serial + b"NET:MANIFEST:PASS\n"):
            self.assertFalse(runner.evaluate_product(case, bad, evidence)[0])
        for when in (64.999, 66.001, float("nan"), True):
            evidence["actions"][1]["completed_s"] = when
            self.assertFalse(runner.evaluate_product(case, serial, evidence)[0])

    def test_513_slots_need_each_released_lease_and_the_elapsed_schedule(self):
        case = "product-link-cadence"
        serial, evidence = self.trace(513)
        self.assertEqual(runner.evaluate_product(case, serial, evidence), (True, None))
        self.assertFalse(runner.evaluate_product(case, *self.trace(512))[0])
        self.assertFalse(runner.evaluate_product(case, serial.replace(RELEASED, b""), evidence)[0])
        self.assertFalse(runner.evaluate_product(case, serial.replace(WITHDRAWN, STARTING), evidence)[0])
        for when in (1804.999, 1806.001):
            evidence["actions"][2]["completed_s"] = when
            evidence["actions"][3]["completed_s"] = when + 60
            self.assertFalse(runner.evaluate_product(case, serial, evidence)[0])

    def test_real_time_hook_waits_for_status_and_slot_without_catching_up(self):
        with patch.object(runner.time, "monotonic", return_value=0.0) as clock:
            with self.assertRaisesRegex(ValueError, "insufficient time"):
                runner.TimedLinkHandshake(Path("."), 240, 513)(STARTING, None)
            hook = runner.TimedLinkHandshake(Path("."), 4000, 2)
            hook.toggle = lambda up, _: hook.actions.append(up)
            hook(STARTING, None)
            self.assertEqual(hook.actions, [])
            hook(record(), None)
            clock.return_value = 59.999
            hook(record() + WITHDRAWN, None)
            clock.return_value = 60.0
            hook(record(), None)
            self.assertEqual(hook.actions, [False])
            hook(record() + WITHDRAWN, None)
            clock.return_value = 1799.999
            hook(CYCLE, None)
            clock.return_value = 1800.0
            hook(record() + WITHDRAWN, None)
            self.assertEqual(hook.actions, [False, True])
            hook(CYCLE, None)
            self.assertEqual(hook.actions, [False, True, False])
            clock.return_value = 1861.001
            with self.assertRaisesRegex(ValueError, "missed"):
                hook(CYCLE, None)

    def test_timed_reader_skips_only_complete_numeric_resource_lines(self):
        with tempfile.TemporaryDirectory() as temporary, patch.object(runner, "SERIAL_LIMIT", 64):
            path = Path(temporary) / "serial.txt"
            sample = b"RES:1000:45405:20131:0:1:2:16\n"
            fail = b"RES:1000:45405:20131:0:1:2:FAIL\n"
            path.write_bytes(sample * 3 + sample[:8])
            read = runner.TimedSerial()
            self.assertEqual(read(path), sample[:8])
            with path.open("ab") as stream:
                stream.write(sample[8:] + fail)
            self.assertEqual(read(path), fail)
            self.assertEqual(runner.TimedSerial()(path), fail)
            with (patch.object(runner.TimedSerial, "raw_limit", path.stat().st_size - 1),
                  self.assertRaisesRegex(ValueError, "oversized")):
                runner.TimedSerial()(path)
            with self.assertRaises(ValueError):
                runner.serial_head(path)
            with path.open("ab") as stream:
                stream.write(b"x" * 65)
            with self.assertRaises(ValueError):
                read(path)
            path.write_bytes(b"")
            with self.assertRaises(ValueError):
                read(path)


class ProductSettleLifecycle(unittest.TestCase):
    """Fake-clock/process tests of the host verdict, never guest evidence."""

    def run_clock_case(self, *, timeout=2.0, settle=1.0, cleanup=0.0,
                       ready_at=0.0, exit_at=None, late_failure=False, serial_error=None, link_eol=None):
        with tempfile.TemporaryDirectory() as temporary, ExitStack() as stack:
            root = Path(temporary).resolve()
            stack.enter_context(patch("run_fpu.ROOT", root))
            (root / "esp").mkdir()
            for name in ("qemu", "code", "vars", "bios", "vga"):
                (root / name).write_bytes(b"mock host input, never executed")
            clock = [0.0]

            class Process:
                returncode = None

                def poll(self):
                    if self.returncode is None and exit_at is not None and clock[0] >= exit_at:
                        self.returncode = 7
                    return self.returncode

                def terminate(self):
                    self.returncode = -15

                def wait(self, **_):
                    clock[0] += cleanup
                    return self.returncode

            process = Process()

            toggles = []
            if link_eol is not None:
                stack.enter_context(patch.object(runner.ProductLinkHandshake, "toggle",
                                                 lambda _, up, process: toggles.append(up)))
                stack.enter_context(patch.object(runner.ProductLinkHandshake, "evidence",
                                                 lambda hook: control(toggles, hook.phase)))

            def serial(_):
                if serial_error == "always" or serial_error == "after-stop" and process.returncode is not None:
                    raise ValueError(f"serial log exceeds size limit: {root / 'serial.txt'}")
                if link_eol is not None:
                    return CYCLE.replace(b"\n", link_eol)
                result = MANIFESTS + STARTING
                if clock[0] >= ready_at:
                    result += record() + SERVED
                if late_failure and process.returncode is not None:
                    result += b"WINDOW:FAIL:CRITICAL_SERVICE_EXIT\n"
                return result

            mocks = (
                (runner, "BUILD", root),
                (runner, "require_isolation", lambda _: None),
                (runner, "source_hash", lambda: "f" * 64),
                (runner, "validate_build", lambda *a: {"kernel_feature": "native-window-session-net"}),
                (runner, "environment", lambda: {"PATH": "mock-path"}),
                (runner, "firmware", lambda: (root / "code", root / "vars")),
                (runner, "check_image", lambda _: None),
                (runner, "qemu_machine", lambda: "pc-q35-10.0"),
                (runner, "qemu_accel", lambda: "tcg"),
                (runner, "serial_head", serial),
                (runner, "SETTLE_S", settle),
                (runner.shutil, "which", lambda *a, **k: str(root / "qemu")),
                (runner.volume_disk, "create_image", lambda *a: None),
                (runner.time, "monotonic", lambda: clock[0]),
                (runner.time, "sleep", lambda seconds: clock.__setitem__(0, clock[0] + seconds)),
                (runner.subprocess, "Popen", lambda *a, **k: process),
            )
            for owner, name, value in mocks:
                stack.enter_context(patch.object(owner, name, value))
            case = "default" if link_eol is None else "product-link"
            report = runner.run(timeout, root / "bios", root / "vga", [], case)
            import json
            suffix = "" if case == "default" else "-product-link"
            self.assertEqual(json.loads((root / f"window-session-net{suffix}-report.json").read_text()), report)
            self.assertNotIn(str(root), json.dumps(report))
            return report

    def test_link_report_retains_all_records_for_every_line_ending(self):
        for eol in (b"\n", b"\r\n", b"\r"):
            with self.subTest(eol=eol):
                report = self.run_clock_case(link_eol=eol)
                self.assertEqual(report["records"], runner.records(CYCLE))
                self.assertTrue(report["passed"], report["error"])
                self.assertEqual(report["link_control"], control())

    def test_slow_cleanup_cannot_complete_an_unfinished_guest_settle(self):
        for delay in (0.0, 0.4, 10.0):
            with self.subTest(cleanup=delay):
                report = self.run_clock_case(settle=2.0, cleanup=delay)
                self.assertFalse(report["passed"])
                self.assertTrue(report["alive_at_stop"])

    def test_completion_exactly_at_deadline_is_not_before_deadline(self):
        report = self.run_clock_case(settle=1.75)
        self.assertFalse(report["passed"])

    def test_completed_live_settle_survives_slow_cleanup(self):
        report = self.run_clock_case(cleanup=10.0)
        self.assertTrue(report["passed"])
        self.assertTrue(report["alive_at_stop"])

    def test_late_ready_record_cannot_borrow_cleanup_time(self):
        report = self.run_clock_case(ready_at=1.25, cleanup=10.0)
        self.assertFalse(report["passed"])

    def test_guest_exit_before_settle_cannot_pass(self):
        report = self.run_clock_case(exit_at=1.0, cleanup=10.0)
        self.assertFalse(report["passed"])
        self.assertFalse(report["alive_at_stop"])

    def test_failure_after_settle_is_still_seen_in_final_serial(self):
        report = self.run_clock_case(late_failure=True)
        self.assertFalse(report["passed"])
        self.assertIn("CRITICAL_SERVICE_EXIT", report["error"])

    def test_oversized_serial_replaces_success_with_a_failed_report(self):
        for moment in ("always", "after-stop"):
            with self.subTest(moment=moment):
                report = self.run_clock_case(serial_error=moment)
                self.assertFalse(report["passed"])
                self.assertIn("serial log exceeds size limit", report["error"])
                self.assertIn("serial.txt", report["error"])

    def test_failed_final_read_preserves_the_handshake_error_first(self):
        with patch.object(runner.ProductLinkHandshake, "__call__", side_effect=RuntimeError("QMP closed")):
            report = self.run_clock_case(link_eol=b"\n", serial_error="after-stop")
        self.assertFalse(report["passed"])
        self.assertTrue(report["control_error"].startswith("RuntimeError: QMP closed"))
        self.assertIn("serial log exceeds size limit", report["control_error"])
        self.assertEqual(report["error"], report["control_error"])

class SmokeLifecycle(unittest.TestCase):
    def run_smoke(self, timeout, *, shutdown_delay=0, exit_at=None, shutdown_suffix=b"",
                  feature=runner.FEATURES[0], during=b"", snapshots=(), rewrite=None):
        """Exercise the runner with a simulated QEMU lifecycle and monotonic clock."""
        with tempfile.TemporaryDirectory() as temporary, ExitStack() as stack:
            root = Path(temporary)
            build = root / "build"
            (build / "esp").mkdir(parents=True)
            firmware = []
            for name in ("code.fd", "vars.fd", "bios.bin", "vga.rom", "qemu"):
                path = root / name
                path.write_bytes(b"host-only fixture")
                firmware.append(path)
            now = [0.0]
            stopped = [False]
            process = mock.Mock()
            process.returncode = None

            def poll():
                if exit_at is not None and now[0] >= exit_at and process.returncode is None:
                    process.returncode = 35
                return process.returncode

            def advance(seconds):
                now[0] += seconds

            def wait(**_kwargs):
                advance(shutdown_delay)
                stopped[0] = True
                process.returncode = -15
                return process.returncode

            def serial(_path):
                transcript = MANIFESTS + STARTING + (rewrite(now[0]) if rewrite else during)
                transcript += b"".join(data for at, data in snapshots if now[0] >= at)
                if now[0] >= 0.25:
                    transcript += record() + SERVED
                return transcript + (shutdown_suffix if stopped[0] else b"")

            process.poll.side_effect = poll
            process.wait.side_effect = wait
            patches = (
                mock.patch("run_fpu.ROOT", root),
                mock.patch.object(runner, "BUILD", build),
                mock.patch.object(runner, "require_isolation"),
                mock.patch.object(runner, "source_hash", return_value="source"),
                mock.patch.object(runner, "validate_build", return_value={"kernel_feature": feature}),
                mock.patch.object(runner, "environment", return_value={"PATH": str(root)}),
                mock.patch.object(runner.shutil, "which", return_value=str(firmware[4])),
                mock.patch.object(runner, "firmware", return_value=firmware[:2]),
                mock.patch.object(runner.volume_disk, "create_image"),
                mock.patch.object(runner, "check_image"),
                mock.patch.object(runner, "qemu_machine", return_value="pc-q35-8.2"),
                mock.patch.object(runner, "qemu_accel", return_value="tcg"),
                mock.patch.object(runner.time, "monotonic", side_effect=lambda: now[0]),
                mock.patch.object(runner.time, "sleep", side_effect=advance),
                mock.patch.object(runner, "serial_head", side_effect=serial),
                mock.patch.object(runner.subprocess, "Popen", return_value=process),
            )
            for patch in patches:
                stack.enter_context(patch)
            with redirect_stdout(io.StringIO()):
                report = runner.run(timeout, firmware[2], firmware[3], [])
            self.assertEqual(json.loads((build / "window-session-net-report.json").read_text()), report)
            return report

    def test_identical_snapshots_reuse_only_the_live_verdict(self):
        apps = "native-window-session-net"
        complete = (b"WINDOW:INIT:SNAPSHOT:BEGIN\nWINDOW:INITMASK:00000000000000000255\n"
                    b"WINDOW:INIT:SNAPSHOT:END\n")
        with mock.patch.object(runner, "apps_ready", wraps=runner.apps_ready) as check:
            self.assertTrue(self.run_smoke(10, feature=apps, during=complete)["passed"])
            self.assertEqual(check.call_count, 2)  # One live parse and an independent final read.

        def rewrite(now):
            return complete.replace(b"255", b"031") if 1 <= now < 4 else complete

        report = self.run_smoke(8, feature=apps, rewrite=rewrite)
        self.assertFalse(report["settled_while_running"])
        self.assertFalse(report["passed"])

    def test_apps_must_be_ready_before_settle_and_still_ready_at_shutdown(self):
        apps = "native-window-session-net"
        complete = (b"WINDOW:INIT:SNAPSHOT:BEGIN\nWINDOW:INITMASK:00000000000000000255\n"
                    b"WINDOW:INIT:SNAPSHOT:END\n")
        partial = complete.replace(b"255", b"031")
        self.assertTrue(self.run_smoke(10, feature=apps, during=complete)["passed"])
        late = self.run_smoke(10, feature=apps, during=partial, shutdown_suffix=complete)
        self.assertFalse(late["settled_while_running"])
        self.assertFalse(late["passed"])
        lost = self.run_smoke(10, feature=apps, during=complete, shutdown_suffix=partial)
        self.assertTrue(lost["settled_while_running"])
        self.assertFalse(lost["passed"])

    def test_late_app_crash_after_complete_settle_is_rejected(self):
        apps = "native-window-session-net"
        complete = (b"WINDOW:INIT:SNAPSHOT:BEGIN\nWINDOW:INITMASK:00000000000000000255\n"
                    b"WINDOW:INIT:SNAPSHOT:END\n")
        for suffix in (b"WINDOW:EXIT_SLOT:00000000000000000010\n",
                       b"WINDOW:FAULT_SLOT:00000000000000000011\n",
                       b"WINDOW:INVALID_RETURN_SLOT:00000000000000000009\n"):
            report = self.run_smoke(10, feature=apps, during=complete, shutdown_suffix=suffix)
            self.assertTrue(report["settled_while_running"])
            self.assertFalse(report["passed"])

    def test_restored_app_readiness_requires_a_fresh_settle_interval(self):
        apps = "native-window-session-net"
        complete = (b"WINDOW:INIT:SNAPSHOT:BEGIN\nWINDOW:INITMASK:00000000000000000255\n"
                    b"WINDOW:INIT:SNAPSHOT:END\n")
        changes = ((0.5, complete.replace(b"255", b"031")), (5.0, complete))
        short = self.run_smoke(9, feature=apps, during=complete, snapshots=changes)
        self.assertFalse(short["settled_while_running"])
        self.assertFalse(short["passed"])
        recovered = self.run_smoke(11, feature=apps, during=complete, snapshots=changes)
        self.assertTrue(recovered["passed"])
        self.assertGreaterEqual(recovered["duration_s"], 5.0 + runner.SETTLE_S)

    def test_completed_live_settle_passes(self):
        report = self.run_smoke(10, shutdown_delay=2)
        self.assertTrue(report["passed"])
        self.assertTrue(report["settled_while_running"])
        self.assertTrue(report["alive_at_stop"])
        self.assertFalse(report["native_gate"])

    def test_shutdown_time_cannot_complete_settle(self):
        report = self.run_smoke(1, shutdown_delay=10)
        self.assertGreater(report["duration_s"], runner.SETTLE_S)
        self.assertTrue(report["alive_at_stop"])
        self.assertFalse(report["settled_while_running"])
        self.assertFalse(report["passed"])
        self.assertEqual(report["error"], "The run ended before the lease settled")

    def test_poll_sleep_cannot_cross_the_run_deadline_and_pass(self):
        # The first lease is at 0.25 s; its settle deadline is at 5.25 s.
        report = self.run_smoke(5.2)
        self.assertFalse(report["settled_while_running"])
        self.assertFalse(report["passed"])

    def test_exit_during_last_poll_sleep_fails(self):
        report = self.run_smoke(10, exit_at=5.25)
        self.assertFalse(report["alive_at_stop"])
        self.assertFalse(report["settled_while_running"])
        self.assertFalse(report["passed"])
        self.assertEqual(report["error"], "QEMU exited by itself (35)")
        self.assertEqual(report["raw_qemu_exit"], 35)

    def test_final_serial_still_overrides_a_completed_settle(self):
        for suffix in (b"KEYRING:FAIL:UNLOCK\n", record(GATEWAY=0x0A000201)):
            with self.subTest(suffix=suffix):
                report = self.run_smoke(10, shutdown_suffix=suffix)
                self.assertTrue(report["settled_while_running"])
                self.assertFalse(report["passed"])


def window(name: str, value: int) -> bytes:
    return b"WINDOW:%s:%020d\n" % (name.encode(), value)


def trio(served: int) -> bytes:
    return window("SETTINGS:SERVING", 1) + window("SETTINGS:SERVED", served) + window("SETTINGS:DROPPED", 0)


SHOWN = runner.RELINK_SHOWN
FAULT = (window("FAULT_SLOT", 4) + window("FAULT_PID", 30) + window("FAULT_VECTOR", 6)
         + window("FAULT_RIP", 4096) + window("PRESENTATION_RETIRED", 1))
RESTART = window("RESTART_GENERATION", 2) + window("COMPOSITOR_PID", 40)
BEFORE = MANIFESTS + record() + window("SETTINGS:SHOWN", 0) + trio(1) + window("SETTINGS:SHOWN", SHOWN)
AFTER = window("SETTINGS:SHOWN", 0) + trio(2) + window("SETTINGS:SHOWN", SHOWN)
F12 = {"keys": [{"type": "qcode", "data": "f12"}], "hold-time": 1}
CONTROL = {"actions": [{"key": "f12"}], "trace": [
    {"request": {"execute": "qmp_capabilities", "id": 1}, "response": {"return": {}, "id": 1}},
    {"request": {"execute": "send-key", "arguments": F12, "id": 2}, "response": {"return": {}, "id": 2}}]}


class Relink(unittest.TestCase):
    """#1198 part D relink verdict: host tests only, no native evidence."""

    def verdict(self, serial, control=CONTROL):
        return runner.evaluate_product("relink", serial, control, feature="test-window-session-net-relink")

    def test_the_relinked_shell_shows_the_service_record_again(self):
        self.assertEqual(SHOWN, 0x300000000640100)
        self.assertEqual(self.verdict(BEFORE + FAULT + RESTART + AFTER), (True, None))
        # The kernel may print no 0 for the new compositor before its reply.
        self.assertEqual(self.verdict(BEFORE + FAULT + RESTART + trio(2) + window("SETTINGS:SHOWN", SHOWN)),
                         (True, None))

    def test_no_restart_fails(self):
        self.assertFalse(self.verdict(BEFORE + FAULT + AFTER)[0])
        self.assertFalse(self.verdict(BEFORE + AFTER + RESTART)[0])

    def test_a_record_shown_only_before_the_restart_fails(self):
        for log in (BEFORE + FAULT + RESTART + trio(2),
                       BEFORE + FAULT + window("SETTINGS:SHOWN", SHOWN) + RESTART + trio(2),
                       BEFORE + FAULT + RESTART + trio(2) + window("SETTINGS:SHOWN", 0)):
            with self.subTest(log=log):
                self.assertFalse(self.verdict(log)[0])

    def test_the_settings_slot_must_never_end(self):
        for end in (window("SETTINGS:ENDED", 7), window("EXIT_SLOT", 12), window("FAULT_SLOT", 12),
                    window("INVALID_RETURN_SLOT", 12)):
            with self.subTest(end=end):
                self.assertFalse(self.verdict(BEFORE + FAULT + RESTART + end + AFTER)[0])

    def test_two_restarts_or_faults_fail(self):
        self.assertFalse(self.verdict(BEFORE + FAULT + RESTART + AFTER + FAULT
                                      + window("RESTART_GENERATION", 3) + AFTER)[0])
        self.assertFalse(self.verdict(BEFORE + FAULT + RESTART + window("RESTART_GENERATION", 2) + AFTER)[0])

    def test_served_must_increase_after_the_restart(self):
        self.assertFalse(self.verdict(BEFORE + FAULT + RESTART + window("SETTINGS:SHOWN", SHOWN))[0])
        self.assertFalse(self.verdict(BEFORE + FAULT + RESTART + trio(1) + window("SETTINGS:SHOWN", SHOWN))[0])

    def test_serving_must_stay_one(self):
        restarted = window("SETTINGS:SERVING", 0) + window("SETTINGS:SERVED", 2) + window("SETTINGS:DROPPED", 0)
        self.assertFalse(self.verdict(BEFORE + FAULT + RESTART + restarted + window("SETTINGS:SHOWN", SHOWN))[0])

    def test_defaults_other_than_the_service_record_or_a_premature_fault_fail(self):
        other = runner.run_settings.settings_value(2, False, 100) | runner.SHOWN
        self.assertFalse(self.verdict(BEFORE + FAULT + RESTART + AFTER + window("SETTINGS:SHOWN", other))[0])
        early = MANIFESTS + record() + trio(1) + FAULT + window("SETTINGS:SHOWN", SHOWN) + RESTART + AFTER
        self.assertFalse(self.verdict(early)[0])

    def test_qmp_evidence_is_exactly_one_f12(self):
        log = BEFORE + FAULT + RESTART + AFTER
        twice = dict(CONTROL, actions=[{}, {}])
        other = deepcopy(CONTROL)
        other["trace"][1]["request"]["arguments"] = {"keys": [{"type": "qcode", "data": "f11"}], "hold-time": 1}
        for control in (None, {}, twice, other):
            with self.subTest(control=control):
                self.assertFalse(self.verdict(log, control)[0])

    def test_the_hook_sends_one_f12_only_after_the_service_record_is_shown(self):
        sent = []

        class Fake:
            trace = []

            def command(self, name, arguments):
                sent.append((name, arguments))
                return {}

            def close(self):
                pass

        with tempfile.TemporaryDirectory() as temporary:
            hook = runner.RelinkFault(Path(temporary), 0, connect=lambda *_: (Fake(), None))
            hook(MANIFESTS + window("SETTINGS:SHOWN", 0), None)
            self.assertEqual(sent, [])
            hook(BEFORE, None)
            hook(BEFORE + FAULT, None)
            hook.close()
        self.assertEqual(sent, [("send-key", F12)])
        self.assertEqual(len(hook.evidence()["actions"]), 1)

    def test_the_default_case_ignores_relink_markers(self):
        self.assertEqual(runner.evaluate_product("default", BEFORE), (True, None))




class DrawingGuest:
    """A QMP peer whose screen needs `draws` pictures to show each key."""
    trace = []

    def __init__(self, directory, sent, draws=1, answers=10_000):
        self.directory, self.sent, self.draws, self.answers = directory, sent, draws, answers
        self.waiting = self.drawn = 0

    def command(self, name, arguments):
        self.answers -= 1
        if self.answers < 0:  # as run_graphics does for every command after the deadline
            raise TimeoutError("G0 QMP exceeded the shared deadline before send")
        if name == "send-key":
            if self.waiting:
                raise AssertionError("a key before the last one was drawn")
            self.sent.append(arguments)
            self.waiting += self.draws
        else:
            step = min(self.waiting, 1)
            self.waiting -= step
            self.drawn += step
            (self.directory / arguments["filename"]).write_bytes(b"P6 1 2 255 %03d" % self.drawn)
        return {}

    def close(self):
        pass


MOTION = [{"type": "qcode", "data": key} for key in runner.run_settings.MOTION_KEYS]
MOTION_CONTROL = {"actions": [{"keys": list(runner.run_settings.MOTION_KEYS)}], "trace": [
    {"request": {"execute": "qmp_capabilities", "id": 1}, "response": {"return": {}, "id": 1}},
    {"request": {"execute": "screendump", "arguments": {"filename": "key.ppm"}}, "response": {"return": {}}},
    *({"request": {"execute": "send-key", "arguments": {"keys": [key], "hold-time": 30}, "id": index},
       "response": {"return": {}, "id": index}} for index, key in enumerate(MOTION, 2))]}
NOT_SAVED = SHOWN | runner.NOT_SAVED
REFUSED = BEFORE + trio(2) + window("SETTINGS:SHOWN", NOT_SAVED) + trio(3)
OLDER = runner.SETTINGS_OLDER | runner.SHOWN


class SettingsRecovery(unittest.TestCase):
    """#1198 recovery verdicts and seeds: host tests only, no native evidence."""

    def verdict(self, case, serial, control=None):
        return runner.evaluate_product(case, serial, control)

    def test_recovery_rejects_lost_state_or_regressing_service_counters(self):
        fallback = MANIFESTS + record() + trio(2) + window("SETTINGS:SHOWN", OLDER)
        for case, log, control in (("settings-corrupt", REFUSED, MOTION_CONTROL),
                                   ("settings-fallback", fallback, None)):
            for event in (window("SETTINGS:SHOWN", 0), window("SETTINGS:SERVING", 0),
                          trio(1) + trio(5)):
                with self.subTest(case=case, event=event):
                    self.assertFalse(self.verdict(case, log + event, control)[0])

    def test_the_seeds_are_valid_v4_volumes_with_damaged_settings_records(self):
        settings, disk = runner.run_settings, runner.volume_disk
        for case, status, kinds in (("settings-corrupt", (0, 0, settings.CORRUPT), ["bad", "blank"]),
                                    ("settings-fallback", (1, runner.SETTINGS_OLDER, 0), ["good", "bad"])):
            with self.subTest(case=case):
                oracle = disk.analyse(runner.settings_seed(case), settings.OPAQUE | set(settings.SLOT_OBJECTS_SYSTEM),
                                      disk.VOLUME_SECTORS_V4)
                slots = [settings.slot_bytes(oracle, obj) for obj in settings.SLOT_OBJECTS_SYSTEM]
                self.assertEqual(settings.expected_recovery(slots), status)
                self.assertEqual([settings.decode_record(raw)[0] for raw in slots], kinds)
                self.assertFalse(any(item["present"] for item in oracle["objects"][:disk.OBJECTS]))

    def test_a_refused_change_is_reported_and_answered_twice(self):
        self.assertEqual(self.verdict("settings-corrupt", REFUSED, MOTION_CONTROL), (True, None))

    def test_a_saved_or_unreported_change_fails(self):
        saved = BEFORE + trio(2) + window("SETTINGS:SHOWN", runner.run_settings.settings_value(2, False, 100) | runner.SHOWN)
        for log in (BEFORE + trio(3), saved, REFUSED + window("SETTINGS:SHOWN", SHOWN),
                    BEFORE + window("SETTINGS:SHOWN", NOT_SAVED) + trio(2)):
            with self.subTest(log=log):
                self.assertFalse(self.verdict("settings-corrupt", log, MOTION_CONTROL)[0])

    def test_the_change_needs_the_exact_qmp_motion_path(self):
        other = deepcopy(MOTION_CONTROL)
        other["trace"][-1]["request"]["arguments"]["keys"] = [{"type": "qcode", "data": "spc"}]
        for control in (None, {}, dict(MOTION_CONTROL, actions=[]), other):
            with self.subTest(control=control):
                self.assertFalse(self.verdict("settings-corrupt", REFUSED, control)[0])

    def test_the_fallback_shows_the_older_record_without_input(self):
        log = MANIFESTS + record() + trio(1) + window("SETTINGS:SHOWN", OLDER)
        self.assertEqual(self.verdict("settings-fallback", log), (True, None))
        for bad in (BEFORE, log + window("SETTINGS:SHOWN", SHOWN), log + window("SETTINGS:ENDED", 7)):
            with self.subTest(bad=bad):
                self.assertFalse(self.verdict("settings-fallback", bad)[0])
        self.assertFalse(self.verdict("settings-fallback", log, MOTION_CONTROL)[0])

    def test_the_hook_sends_the_motion_path_once_after_the_defaults(self):
        sent = []

        with tempfile.TemporaryDirectory() as temporary, patch.object(runner.time, "sleep"):
            hook = runner.SettingsInput(Path(temporary), float("inf"),
                                        connect=lambda directory, *_: (DrawingGuest(directory, sent, 40), None))
            hook(MANIFESTS + window("SETTINGS:SHOWN", 0), None)
            self.assertEqual(sent, [])
            hook(BEFORE, None)
            hook(REFUSED, None)
            hook.close()
        self.assertEqual([arguments["keys"] for arguments in sent], [[key] for key in MOTION])
        action, = hook.evidence()["actions"]
        self.assertEqual(action["changed_rows"], [[1, 1]] * len(MOTION))

    def test_the_changed_rows_name_the_place_of_a_change(self):
        before = b"P6 2 4 255\n" + bytes(24)
        after = bytearray(before)
        after[12] = after[-1] = 1
        self.assertEqual(runner.changed_rows(before, bytes(after)), [0, 3])

    def test_a_key_that_draws_nothing_keeps_the_rows_of_the_earlier_keys(self):
        with tempfile.TemporaryDirectory() as temporary, patch.object(runner.time, "sleep"):
            hook = runner.SettingsInput(Path(temporary), float("inf"),
                                        connect=lambda directory, *_: (DrawingGuest(directory, [], 1, 9), None))
            with self.assertRaises(TimeoutError):
                hook(BEFORE, None)
            hook.close()
        action, = hook.evidence()["actions"]
        self.assertEqual(action["changed_rows"], [[1, 1]] * 2)

    def test_the_next_key_waits_until_a_slow_guest_has_drawn_the_last_one(self):
        for draws in (1, 40):  # 40 pictures: far longer than the 16 events that the input service holds
            with self.subTest(draws=draws), tempfile.TemporaryDirectory() as temporary, \
                    patch.object(runner.time, "sleep"):
                guest = DrawingGuest(Path(temporary), [], draws)
                for key in runner.run_settings.MOTION_KEYS:
                    runner.press_drawn(guest, Path(temporary), key)
                self.assertEqual([arguments["keys"] for arguments in guest.sent], [[key] for key in MOTION])

    def test_a_chord_goes_down_as_one_press(self):
        with tempfile.TemporaryDirectory() as temporary, patch.object(runner.time, "sleep"):
            guest = DrawingGuest(Path(temporary), [], 1)
            runner.press_drawn(guest, Path(temporary), "meta_l+a")
        self.assertEqual([arguments["keys"] for arguments in guest.sent],
                         [[{"type": "qcode", "data": "meta_l"}, {"type": "qcode", "data": "a"}]])

    def test_the_deadline_names_the_key_and_the_failure_of_the_guest(self):
        for answers in (0, 1, 2, 50):  # at the first picture, at the key, and during the wait
            with self.subTest(answers=answers), tempfile.TemporaryDirectory() as temporary, \
                    patch.object(runner.time, "sleep"), \
                    self.assertRaisesRegex(TimeoutError, "after the key f3.*KERNEL:FAIL:PAGE.*shared deadline"):
                (Path(temporary) / "serial.txt").write_bytes(b"KERNEL:FAIL:PAGE\n")
                runner.press_drawn(DrawingGuest(Path(temporary), [], 0, answers), Path(temporary), "f3")


def served(serving: int, count: int) -> bytes:
    return window("SETTINGS:SERVING", serving) + window("SETTINGS:SERVED", count) + window("SETTINGS:DROPPED", 0)


FAILED_FLAGGED = OLDER | runner.NOT_SAVED
# settings-write-fail boot 1: the seeded record, the injected COMMIT fault (SERVING 2) and its resync.
WRITE_FAIL = (MANIFESTS + record() + window("SETTINGS:SHOWN", 0) + trio(1) + window("SETTINGS:SHOWN", OLDER)
              + served(2, 2) + window("SETTINGS:SHOWN", FAILED_FLAGGED) + served(2, 3))
REOPEN = MANIFESTS + record() + trio(1) + window("SETTINGS:SHOWN", OLDER)
FULL = REOPEN + trio(2) + window("SETTINGS:SHOWN", FAILED_FLAGGED) + trio(3)
UNAVAILABLE_LOG = MANIFESTS + record() + trio(1) + window("SETTINGS:SHOWN", runner.UNAVAILABLE)


class SettingsFailurePaths(unittest.TestCase):
    """#1198 write-failure and unavailable verdicts, seeds and build checks: host tests only."""

    def verdict(self, case, serial, control=None):
        return runner.evaluate_product(case, serial, control, feature="test-window-session-net-settings-fault")

    def test_full_private_pool_holds_two_valid_settings_records(self):
        settings, disk = runner.run_settings, runner.volume_disk
        image = runner.settings_seed("settings-full")
        state = disk.analyse(image, settings.SLOT_OBJECTS_SYSTEM, disk.VOLUME_SECTORS_V4)
        self.assertEqual(state["chunks_used"], disk.SYSTEM_CHUNKS)
        self.assertEqual(state["clocks"], [0, 0, disk.SYSTEM_CHUNKS])
        slots = runner.settings_slots(image)
        self.assertEqual([settings.decode_record(raw)[0] for raw in slots], ["good", "good"])
        self.assertEqual(settings.expected_recovery(slots), (2, runner.SETTINGS_OLDER, 0))

    def test_full_requires_a_refusal_and_resync_without_injected_fault(self):
        saved = runner.run_settings.settings_value(1, True, 100) | runner.SHOWN
        for log in (WRITE_FAIL, REOPEN, FULL[:-len(trio(3))], FULL + window("SETTINGS:SHOWN", saved)):
            with self.subTest(log=log):
                self.assertFalse(runner.evaluate_product("settings-full", log, MOTION_CONTROL)[0])

    def test_the_seeds_hold_one_valid_record_and_an_unreadable_copy_of_it(self):
        settings, disk = runner.run_settings, runner.volume_disk
        valid = runner.settings_seed("settings-write-fail")
        self.assertTrue(all(valid[runner.LEFTOVER]) and all(valid[runner.UNREADABLE]))
        slots = runner.settings_slots(valid)
        self.assertEqual(settings.expected_recovery(slots), (1, runner.SETTINGS_OLDER, 0))
        self.assertEqual([settings.decode_record(raw)[0] for raw in slots], ["good", "blank"])
        broken = runner.settings_seed("settings-unavailable")
        # One byte of the record chunk differs and no checksum was repaired: the volume refuses it.
        self.assertEqual(sum(a != b for a, b in zip(valid[:runner.UNREADABLE.start], broken)), 1)
        with self.assertRaises(ValueError):
            runner.settings_slots(broken)
        with self.assertRaises(ValueError):
            runner.unreadable(disk.empty_image_bytes(disk.VOLUME_SECTORS_V4))

    def test_unavailable_is_reported_without_input(self):
        self.assertEqual(runner.evaluate_product("settings-unavailable", UNAVAILABLE_LOG), (True, None))
        defaults = MANIFESTS + record() + trio(1) + window("SETTINGS:SHOWN", SHOWN)
        silent = MANIFESTS + record() + trio(1)
        for bad, control in ((defaults, None), (silent, None), (UNAVAILABLE_LOG, MOTION_CONTROL),
                             (UNAVAILABLE_LOG + served(2, 1), None),
                             (UNAVAILABLE_LOG + window("SETTINGS:SHOWN", runner.UNAVAILABLE | runner.SHOWN), None)):
            with self.subTest(bad=bad, control=control):
                self.assertFalse(runner.evaluate_product("settings-unavailable", bad, control)[0])

    def test_fault_evidence_requires_the_initial_get_then_failure_then_warning_then_resync(self):
        initial = window("SETTINGS:SHOWN", OLDER)
        warning = window("SETTINGS:SHOWN", FAILED_FLAGGED)
        for log in (
            WRITE_FAIL.replace(initial, served(2, 1) + initial),
            WRITE_FAIL.replace(served(2, 2) + warning, warning + served(2, 2)),
            WRITE_FAIL.replace(trio(1) + initial, initial + trio(1)).replace(served(2, 3), b""),
        ):
            with self.subTest(log=log):
                self.assertFalse(self.verdict("settings-write-fail", log, MOTION_CONTROL)[0])
        early = REOPEN.replace(trio(1) + initial, initial + trio(1))
        self.assertFalse(self.verdict("settings-reopen", early)[0])

    def test_the_injected_failure_is_refused_reported_and_resynced(self):
        self.assertEqual(self.verdict("settings-write-fail", WRITE_FAIL, MOTION_CONTROL), (True, None))
        # The kernel reports SERVING 0 until the service first serves; a later 0 is a stop.
        early = window("SETTINGS:SERVING", 0)
        self.assertEqual(self.verdict("settings-write-fail", MANIFESTS + early + WRITE_FAIL[len(MANIFESTS):],
                                      MOTION_CONTROL), (True, None))
        self.assertFalse(self.verdict("settings-write-fail", WRITE_FAIL + served(0, 3), MOTION_CONTROL)[0])
        unmarked = WRITE_FAIL.replace(served(2, 2), trio(2)).replace(served(2, 3), trio(3))
        saved = WRITE_FAIL.replace(window("SETTINGS:SHOWN", FAILED_FLAGGED),
                                   window("SETTINGS:SHOWN", runner.run_settings.settings_value(1, True, 100) | runner.SHOWN))
        for bad, control in ((WRITE_FAIL, None), (unmarked, MOTION_CONTROL), (saved, MOTION_CONTROL),
                             (WRITE_FAIL.replace(served(2, 3), b""), MOTION_CONTROL),
                             (WRITE_FAIL + served(2, 1) + served(2, 5), MOTION_CONTROL),
                             (WRITE_FAIL + window("SETTINGS:SHOWN", 0), MOTION_CONTROL),
                             (WRITE_FAIL + served(1, 4), MOTION_CONTROL)):
            with self.subTest(bad=bad):
                self.assertFalse(self.verdict("settings-write-fail", bad, control)[0])

    def test_the_reopen_shows_the_old_record_without_a_fault(self):
        self.assertEqual(self.verdict("settings-reopen", REOPEN), (True, None))
        for bad, control in ((REOPEN + window("SETTINGS:SHOWN", FAILED_FLAGGED), None),
                             (REOPEN + served(2, 2), None), (REOPEN, MOTION_CONTROL)):
            with self.subTest(bad=bad):
                self.assertFalse(self.verdict("settings-reopen", bad, control)[0])

    def test_only_the_fault_case_takes_the_test_feature_and_loader(self):
        product = {"loader_feature": runner.LOADER, "source_sha256": "s", "source_fingerprint_version": 3}
        test = dict(product, loader_feature=runner.TEST_LOADER)
        fault = "test-window-session-net-settings-fault"
        self.assertEqual(runner.mismatches({**test, "kernel_feature": fault}, "s", "settings-write-fail"), [])
        for feature in runner.FEATURES:
            self.assertEqual(runner.mismatches({**product, "kernel_feature": feature}, "s", "settings-full"), [])
            self.assertEqual(runner.mismatches({**product, "kernel_feature": feature}, "s", "settings-unavailable"), [])
            self.assertEqual(runner.mismatches({**test, "kernel_feature": feature}, "s", "settings-write-fail"),
                             ["kernel_feature"])
        for case in (*runner.PRODUCT, *runner.PRODUCT_SETTINGS):
            self.assertIn("kernel_feature", runner.mismatches({**product, "kernel_feature": fault}, "s", case))

    def test_the_fault_service_is_refused_outside_its_case_and_required_in_it(self):
        with tempfile.TemporaryDirectory() as temporary, patch.object(runner, "BUILD", Path(temporary)), \
                patch.object(runner, "private_path", lambda path, regular=False: path):
            elf = Path(temporary) / "users/settings-service/settings-service.elf"
            elf.parent.mkdir(parents=True)
            elf.write_bytes(b"settings service ELF")
            kernel = b"kernel " + elf.read_bytes()
            digest = runner.hashlib.sha256(elf.read_bytes()).hexdigest()

            def manifest(features, sha=digest):
                record = {"sha256": sha, **({} if features is None else {"test_features": features})}
                return {"materiaal": {"settings_service": record}}

            plain, faulty = None, ["test-write-fault"]
            runner.check_settings_service(manifest(plain), "settings-unavailable", kernel)
            runner.check_settings_service(manifest(faulty), "settings-write-fail", kernel)
            for features, case in ((faulty, "default"), (faulty, "settings-corrupt"), (plain, "settings-write-fail"),
                                   ([], "default"), (["other"], "settings-write-fail")):
                with self.subTest(features=features, case=case), self.assertRaises(ValueError):
                    runner.check_settings_service(manifest(features), case, kernel)
            with self.assertRaises(ValueError):
                runner.check_settings_service(manifest(plain, "0" * 64), "default", kernel)
            with self.assertRaises(ValueError):
                runner.check_settings_service(manifest(plain), "default", b"another kernel")

    def test_the_write_fail_hook_waits_for_the_seeded_record(self):
        sent = []

        with tempfile.TemporaryDirectory() as temporary, patch.object(runner.time, "sleep"):
            hook = runner.SettingsInput(Path(temporary), float("inf"),
                                        connect=lambda directory, *_: (DrawingGuest(directory, sent, 40), None),
                                        case="settings-write-fail")
            hook(BEFORE, None)
            self.assertEqual(sent, [])
            hook(WRITE_FAIL, None)
            hook(WRITE_FAIL, None)
            hook.close()
        self.assertEqual([arguments["keys"] for arguments in sent], [[key] for key in MOTION])

    def run_two_boots(self, second=REOPEN, boot_one_disk=None, case="settings-write-fail"):
        """A refused write through run() with QEMU mocked, then a cold reopen."""
        with tempfile.TemporaryDirectory() as temporary, ExitStack() as stack:
            root = Path(temporary).resolve()
            stack.enter_context(patch("run_fpu.ROOT", root))
            (root / "esp").mkdir()
            for name in ("qemu", "code", "vars", "bios", "vga"):
                (root / name).write_bytes(b"mock host input, never executed")
            clock, boots, commands = [0.0], [], []

            class Process:
                returncode = None

                def poll(self):
                    return self.returncode

                def terminate(self):
                    self.returncode = -15

                def wait(self, **_):
                    return self.returncode

            def popen(command, cwd, **_):
                boots.append(Path(cwd))
                commands.append(command)
                (Path(cwd) / "serial.txt").touch()  # QEMU's -serial file
                volume = Path(cwd) / "volume.img"
                if len(boots) == 1 and boot_one_disk is not None:
                    volume.write_bytes(boot_one_disk)
                elif case == "settings-write-fail":  # the start wipes the free chunks
                    disk = bytearray(volume.read_bytes())
                    disk[runner.LEFTOVER] = bytes(runner.volume_disk.CHUNK)
                    start = runner.UNREADABLE.start
                    disk[start:start + runner.UNREADABLE_AT] = bytes(runner.UNREADABLE_AT)
                    volume.write_bytes(disk)
                return Process()

            first = FULL if case == "settings-full" else WRITE_FAIL

            def serial(path):
                return first if len(boots) == 1 else second

            mocks = (
                (runner, "BUILD", root), (runner, "require_isolation", lambda _: None),
                (runner, "source_hash", lambda: "f" * 64),
                (runner, "validate_build", lambda *a: {"kernel_feature": runner.CASES[case][0]}),
                (runner, "environment", lambda: {"PATH": "mock-path"}),
                (runner, "firmware", lambda: (root / "code", root / "vars")),
                (runner, "qemu_machine", lambda: "pc-q35-10.0"), (runner, "qemu_accel", lambda: "tcg"),
                (runner, "serial_head", serial), (runner, "SETTLE_S", 1.0),
                (runner.shutil, "which", lambda *a, **k: str(root / "qemu")),
                (runner.time, "monotonic", lambda: clock[0]),
                (runner.time, "sleep", lambda seconds: clock.__setitem__(0, clock[0] + seconds)),
                (runner.subprocess, "Popen", popen),
                (runner.SettingsInput, "__call__", lambda *a: None),
                (runner.SettingsInput, "evidence", lambda _: MOTION_CONTROL),
            )
            for owner, name, value in mocks:
                stack.enter_context(patch.object(owner, name, value))
            with redirect_stdout(io.StringIO()):
                report = runner.run(60, root / "bios", root / "vga", [], case)
            self.assertNotIn(str(root), json.dumps(report))
            self.assertEqual(Path(report["run_directory"]).parent, Path("run"))
            self.assertEqual(report["command"], ["qemu", *commands[0][1:]])
            self.assertEqual(commands[0][0], str(root / "qemu"))
            if "reopen" in report:
                self.assertEqual(report["reopen"]["command"], ["qemu", *commands[1][1:]])
            directory = root / report["run_directory"]
            return report, commands, directory.joinpath("boot-1").is_dir()

    def test_two_boots_pass_and_the_reopen_has_no_qmp(self):
        report, commands, moved = self.run_two_boots()
        self.assertEqual((report["passed"], report["error"]), (True, None))
        self.assertTrue(report["reopen"]["passed"] and report["reopen"]["disk_unchanged"])
        self.assertEqual(len(commands), 2)
        self.assertIn("-qmp", commands[0])
        self.assertNotIn("-qmp", commands[1])
        self.assertEqual([a for a in commands[0] if a != "-qmp" and "qmp.sock" not in a], commands[1])
        self.assertTrue(moved)

    def test_full_requires_the_whole_disk_unchanged_and_a_cold_reopen(self):
        report, commands, moved = self.run_two_boots(case="settings-full")
        self.assertEqual((report["passed"], report["error"]), (True, None))
        self.assertTrue(report["disk_unchanged"] and moved and report["reopen"]["disk_unchanged"])
        self.assertIn("-qmp", commands[0])
        self.assertNotIn("-qmp", commands[1])
        disk = runner.volume_disk
        original = runner.settings_seed("settings-full")
        changed = bytearray(original)
        # Padding inside the last private chunk escapes both the slot and canary checks.
        changed[(disk.FIRST + disk.EXTENSION_START) * disk.SECTOR - 1] ^= 1
        self.assertEqual(runner.settings_slots(changed), runner.settings_slots(original))
        report, commands, _ = self.run_two_boots(case="settings-full", boot_one_disk=changed)
        self.assertFalse(report["passed"])
        self.assertEqual(len(commands), 1)

    def test_a_failed_reopen_or_a_changed_record_fails(self):
        report, _, _ = self.run_two_boots(second=REOPEN + window("SETTINGS:SHOWN", FAILED_FLAGGED))
        self.assertFalse(report["passed"])
        self.assertTrue(report["error"].startswith("reopen: "))
        settings = runner.run_settings
        first, second = settings.SLOT_OBJECTS_SYSTEM
        written = settings.system_image((first, settings.encode_record(1, runner.SETTINGS_OLDER, None)),
                                        (second, settings.encode_record(2, runner.run_settings.settings_value(1, True, 100),
                                                                        runner.SETTINGS_OLDER)))
        report, commands, _ = self.run_two_boots(boot_one_disk=written)
        self.assertFalse(report["passed"])
        self.assertIn("slots changed", report["error"])
        self.assertEqual(len(commands), 1)
        report, commands, _ = self.run_two_boots(boot_one_disk=runner.settings_seed("settings-write-fail"))
        self.assertIn("kept its old content", report["error"])
        self.assertEqual(len(commands), 1)


class NamespaceWrapper(unittest.TestCase):
    def test_timeout_writes_a_failed_report_for_each_case(self):
        with tempfile.TemporaryDirectory() as temporary, ExitStack() as stack:
            build = Path(temporary)
            stack.enter_context(mock.patch("run_fpu.ROOT", build))
            stack.enter_context(mock.patch.object(runner, "BUILD", build))
            stack.enter_context(mock.patch.object(runner, "require_user_namespace"))
            stack.enter_context(mock.patch.object(runner.slirp, "namespace_ids", return_value=["user", "net", "mount", "pid"]))
            child = stack.enter_context(mock.patch.object(
                runner.subprocess, "run", side_effect=runner.subprocess.TimeoutExpired("unshare", 61)))
            for case in runner.CASES:
                with self.subTest(case=case):
                    suffix = "" if case == "default" else f"-{case}"
                    path = build / f"window-session-net{suffix}-report.json"
                    path.write_text(json.dumps({"passed": True, "native_gate": True, "raw_qemu_exit": 33}))
                    with redirect_stdout(io.StringIO()):
                        code = runner.main(["--timeout", "1", "--bios-rom", str(build / "bios.bin"),
                                            "--vga-rom", str(build / "vga.rom"), "--case", case])
                    report = json.loads(path.read_text())
                    self.assertEqual(code, 1)
                    self.assertEqual(report["case"], case)
                    self.assertFalse(report["passed"])
                    self.assertFalse(report["native_gate"])
                    self.assertIsNone(report["raw_qemu_exit"])
                    self.assertEqual(report["records"], [])
                    self.assertEqual(report["error"], "namespace wrapper timed out after 61s")
                    command = child.call_args.args[0]
                    self.assertNotIn(str(build), json.dumps(report))
                    self.assertEqual(report["command"], [Path(arg).name if Path(arg).is_absolute() else arg
                                                         for arg in command])
                    self.assertEqual(command[command.index("--bios-rom") + 1], str((build / "bios.bin").resolve()))
                    self.assertEqual(command[-5:], ["--inside", "user", "net", "mount", "pid"])
                    self.assertIn("--kill-child", command)
                    self.assertEqual(child.call_args.kwargs["timeout"], 61)



class MachineShape(unittest.TestCase):
    def test_default_shape_is_the_existing_gate_shape(self):
        with mock.patch.object(runner, "qemu_machine", return_value="pc-q35-8.2"), \
                mock.patch.object(runner, "qemu_accel", return_value="tcg,thread=single"):
            self.assertEqual(runner.machine_args("default"),
                             ["-machine", "pc-q35-8.2", "-accel", "tcg,thread=single", "-cpu", "qemu64,+smep,+smap,+umip",
                              "-smp", "1", "-m", "256M"])
            # VM-FR names its machine type explicitly instead of following NOS_QEMU_MACHINE.
            with mock.patch.object(runner, "qemu_machine", return_value="pc-q35-10.0"):
                self.assertEqual(runner.machine_args("vm-fr"),
                                 ["-machine", "pc-q35-8.2", "-accel", "tcg,thread=single", "-cpu", "Nehalem-v1",
                                  "-smp", "1", "-m", "2048M"])

    def test_tpm_socket_is_relative_to_the_run_directory_and_bounded(self):
        run = Path("/b/run/window-net-x")
        self.assertEqual(runner.tpm_args(Path("/b/tpm/abc/ctrl.sock"), run),
                         ["-chardev", "socket,id=tpmsock,path=../../tpm/abc/ctrl.sock",
                          "-tpmdev", "emulator,id=tpm0,chardev=tpmsock", "-device", "tpm-crb,tpmdev=tpm0",
                          "-qmp", "unix:../../tpm/abc/wake.sock,server=on,wait=off"])
        with self.assertRaisesRegex(ValueError, "socket"):
            runner.tpm_args(Path("/b/" + "x" * 120 + "/ctrl.sock"), run)

    def test_report_name_keeps_default_names_and_separates_shapes(self):
        self.assertEqual(runner.report_name("default"), "window-session-net-report.json")
        self.assertEqual(runner.report_name("no-nic"), "window-session-net-no-nic-report.json")
        self.assertEqual(runner.report_name("default", "vm-fr", "swtpm-crb"),
                         "window-session-net-vm-fr-swtpm-crb-report.json")
        self.assertEqual(runner.report_name("default", "vm-fr", "swtpm12-crb"),
                         "window-session-net-vm-fr-swtpm12-crb-report.json")

    def test_tpm_option_selects_the_swtpm_family(self):
        import run_tpm
        for option, tpm2 in (("swtpm-crb", True), ("swtpm12-crb", False)):
            with self.subTest(option=option), \
                    mock.patch.object(run_tpm, "backend") as backend, \
                    mock.patch.object(runner, "require_isolation") as isolated, \
                    mock.patch.object(runner, "publish_json") as published, \
                    mock.patch.object(runner, "run_shaped", return_value={"passed": True}):
                runner.run(1, Path("b"), Path("v"), [], tpm=option)
                self.assertEqual(backend.call_args.kwargs, {"tpm2": tpm2})
                isolated.assert_called_once_with([])
                # Republished after swtpm stopped, under the shape-specific name.
                self.assertEqual(published.call_args.args[0].name, f"window-session-net-{option}-report.json")

    def test_swtpm_teardown_failure_republishes_a_failed_report(self):
        import run_tpm
        from contextlib import contextmanager

        # Any exception type at teardown fails the report; a guest error already set stays first.
        for failure, guest_error in ((RuntimeError("swtpm failed with exit 1"), None),
                                     (OSError("control socket gone"), None),
                                     (OSError("control socket gone"), "guest marker missing")):
            with self.subTest(failure=type(failure).__name__, guest_error=guest_error):
                @contextmanager
                def failing_backend(record, tpm2, failure=failure):
                    state = runner.BUILD / "tpm" / "example"
                    record["backend"] = dict(directory=str(state), log=str(state / "backend.log"),
                                             command=["/usr/bin/swtpm", "socket", "--tpm2"])
                    yield Path("ctrl.sock")
                    record["backend"]["exit_status"] = 1
                    raise failure

                guest = {"passed": guest_error is None, "error": guest_error}
                with mock.patch.object(run_tpm, "backend", failing_backend), \
                        mock.patch.object(runner, "require_isolation"), \
                        mock.patch.object(runner, "publish_json") as published, \
                        mock.patch.object(runner, "run_shaped", side_effect=lambda *a: dict(guest, tpm=a[6][1])):
                    report = runner.run(1, Path("b"), Path("v"), [], tpm="swtpm-crb")
                self.assertEqual(published.call_args.args[1]["tpm"]["backend"],
                                 dict(directory="tpm/example", log="tpm/example/backend.log",
                                      command=["swtpm", "socket", "--tpm2"], exit_status=1))
                self.assertFalse(report["passed"])
                self.assertIn(f"swtpm teardown: {type(failure).__name__}", report["error"])
                if guest_error:
                    self.assertTrue(report["error"].startswith(guest_error + "; "), report["error"])
                self.assertFalse(published.call_args.args[1]["passed"])

    def test_wrapper_passes_only_non_default_options(self):
        with tempfile.TemporaryDirectory() as temporary, ExitStack() as stack:
            build = Path(temporary)
            stack.enter_context(mock.patch.object(runner, "require_user_namespace"))
            stack.enter_context(mock.patch.object(runner.slirp, "namespace_ids", return_value=["u", "n", "m", "p"]))
            child = stack.enter_context(mock.patch.object(
                runner.subprocess, "run", return_value=runner.subprocess.CompletedProcess([], 0)))
            roms = ["--bios-rom", str(build / "bios.bin"), "--vga-rom", str(build / "vga.rom")]
            runner.main(roms)
            default = child.call_args.args[0]
            self.assertNotIn("--machine-shape", default)
            self.assertNotIn("--tpm", default)
            runner.main([*roms, "--machine-shape", "vm-fr", "--tpm", "swtpm-crb"])
            shaped = child.call_args.args[0]
            inside = shaped.index("--inside")
            self.assertEqual(shaped[inside - 4:inside], ["--machine-shape", "vm-fr", "--tpm", "swtpm-crb"])
            self.assertEqual(shaped[:inside - 4], default[:default.index("--inside")])




class StorageStartupHang(unittest.TestCase):
    """#2085: local startup is independent of the still-unpublished storage service."""
    def test_display_memory_cli_admits_only_product_and_the_startup_hang_case(self):
        roms = ['--bios-rom', 'bios.bin', '--vga-rom', 'vga.bin', '--inside', 'private']
        for case in runner.CASES:
            for memory in (2, 16):
                with self.subTest(case=case, memory=memory), mock.patch.object(runner, 'run', return_value={'passed': True}) as run:
                    args = ['--case', case, '--display-memory', str(memory), *roms]
                    if case in (*runner.PRODUCT, 'storage-start-hang'):
                        self.assertEqual(runner.main(args), 0)
                        self.assertEqual(run.call_args.args[-1], memory)
                        if case == 'storage-start-hang':
                            self.assertEqual(run.call_args.args[0], 240)
                    else:
                        with mock.patch('sys.stderr', io.StringIO()), self.assertRaises(SystemExit) as stopped:
                            runner.main(args)
                        self.assertEqual(stopped.exception.code, 2)
                        run.assert_not_called()

    @staticmethod
    def snapshot(started=1, state=1, mask=255):
        fields = dict(INIT_PID=1, INITMASK=mask, INIT_STARTED=started, STORAGE_STATE=state,
                      GENERATION=1, RECOVERIES=0, REBIND_ACKS=0)
        return (b'WINDOW:INIT:SNAPSHOT:BEGIN\n' + b''.join(
            b'WINDOW:%s:%020d\n' % (key.encode(), value) for key, value in fields.items())
            + b'WINDOW:INIT:SNAPSHOT:END\n')

    def fixture(self):
        raw = (STARTED + b'RECOVERY:PLAN:%020d\nRECOVERY:T0:%020d\n' % (2, 2)
               + self.snapshot() + b'SERVICE:SILENT:%020d\n' % 2 + record() + SERVED
               + b'RECOVERY:INPUT:%020d\nRECOVERY:DISPLAY_READY:%020d\nRECOVERY:INPUT:%020d\n' % (0, 1, 1))
        control = dict(responsive=True, input_before=0, input_after=1, dimensions=(1280, 720),
                       before_sha256='before', after_sha256='after', trace=[
            {'request': {'execute': 'send-key', 'arguments': runner.StartHangInput.KEY}, 'response': {'return': {}}}])
        return raw, control

    def verdict(self, raw, control):
        return runner.evaluate_product('storage-start-hang', raw, control,
                                       feature='test-window-session-net-recovery')

    def test_group_can_start_before_all_apps_acknowledge(self):
        raw, control = self.fixture()
        # Exact INIT sequence retained by the failed merge-group native case.
        progress = b''.join(self.snapshot(started=started, mask=mask) for started, mask in
                            ((0, 0), (0, 128), (0, 192), (1, 224), (1, 239), (1, 255)))
        self.assertEqual(self.verdict(raw.replace(self.snapshot(), progress), control), (True, None))

    def test_latest_frame_and_all_historical_frames_must_remain_consistent(self):
        raw, control = self.fixture()
        complete = self.snapshot()
        invalid = [self.snapshot(mask=224), self.snapshot(mask=239),
                   self.snapshot(started=0), self.snapshot(state=2),
                   complete[:-1], b'WINDOW:INIT:SNAPSHOT:BEGIN',
                   complete.replace(b'INIT_PID:00000000000000000001', b'INIT_PID:00000000000000000002'),
                   complete.replace(b'GENERATION:00000000000000000001', b'GENERATION:00000000000000000002'),
                   complete.replace(b'STORAGE_STATE:00000000000000000001', b'STORAGE_STATE:not-a-number'),
                   complete.replace(b'STORAGE_STATE:00000000000000000001', b'STORAGE_STATE:18446744073709551616'),
                   complete.replace(b'WINDOW:STORAGE_STATE:', b'WINDOW:STORAGE_STATE:00000000000000000001\nWINDOW:STORAGE_STATE:'),
                   complete.replace(b'WINDOW:INITMASK:', b'\x00WINDOW:INITMASK:')]
        for last in invalid:
            with self.subTest(last=last):
                self.assertFalse(self.verdict(raw + last, control)[0])
        for prior in (self.snapshot(mask=256), self.snapshot(mask=223),
                      self.snapshot(mask=239) + self.snapshot(mask=224),
                      complete.replace(b'WINDOW:STORAGE_STATE:', b'WINDOW:STORAGE_STATE:bad\nWINDOW:STORAGE_STATE:')):
            with self.subTest(prior=prior):
                self.assertFalse(self.verdict(raw.replace(complete, prior + complete), control)[0])

    def test_exact_pending_started_snapshot_and_local_input_are_required(self):
        raw, control = self.fixture()
        self.assertEqual(self.verdict(raw, control), (True, None))
        invalid = [raw.replace(b'WINDOW:STORAGE_STATE:00000000000000000001\n', b''),
                   raw.replace(b'WINDOW:STORAGE_STATE:00000000000000000001\n',
                               b'WINDOW:STORAGE_STATE:00000000000000000001\n' * 2),
                   raw.replace(self.snapshot(), self.snapshot(state=2)),
                   raw.replace(self.snapshot(), self.snapshot(state=0)),
                   raw.replace(self.snapshot(), self.snapshot(started=0)),
                   raw + self.snapshot(started=0), raw + self.snapshot(state=2),
                   raw + b'WINDOW:STORAGE_STATE:00000000000000000001\n',
                   raw + b'WINDOW:INIT:SNAPSHOT:BEGIN\n',
                   raw.replace(b'RECOVERY:T0:%020d\n' % 2, b'') + b'RECOVERY:T0:%020d\n' % 2]
        for marker in (b'SERVICE:RESTART_SLOT:', b'SERVICE:LIMIT:', b'WINDOW:FAULT_SLOT:',
                       b'WINDOW:FAIL:', b'KERNEL:PANIC:', b'WINDOW:VOLUME:HEAD:'):
            invalid.append(raw + marker + b'00000000000000000002\n')
        invalid += [raw.replace(b'SERVICE:SILENT:%020d\n' % 2, b''), raw + b'RECOVERY:T0:%020d\n' % 2]
        invalid += [raw.replace(b'RECOVERY:DISPLAY_READY:%020d\n' % 1, b''),
                    raw + b'RECOVERY:DISPLAY_READY:%020d\n' % 0,
                    raw + b'RECOVERY:DISPLAY_READY:%020d\n' % 2,
                    raw + b'RECOVERY:INPUT:%020d\n' % 0,
                    raw + b'RECOVERY:INPUT:not-a-number\n']
        for text in invalid:
            with self.subTest(text=text): self.assertFalse(self.verdict(text, control)[0])
        for change in (dict(responsive=False), dict(input_after=0), dict(after_sha256='before'),
                       dict(trace=[]), dict(dimensions=(1, 1))):
            with self.subTest(change=change): self.assertFalse(self.verdict(raw, dict(control, **change))[0])
        self.assertFalse(self.verdict(raw, None)[0])

    def test_complete_volume_and_canaries_must_remain_exactly_empty(self):
        feature = 'test-window-session-net-recovery'
        image = runner.volume_disk.empty_image_bytes(runner.volume_disk.scope_for(feature))
        runner.storage_start_image(image, feature)
        for at in (0, len(image) // 2, len(image) - 1):
            changed = bytearray(image); changed[at] ^= 1
            with self.subTest(at=at), self.assertRaises(ValueError):
                runner.storage_start_image(bytes(changed), feature)

    def test_hook_waits_for_closed_startup_and_stable_changed_nonempty_frame(self):
        raw, _ = self.fixture()
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder)
            before = b'P6\n2 1\n255\n' + b'\x00\x00\x00\xff\xff\xff'
            after = b'P6\n2 1\n255\n' + b'\xff\xff\xff\x00\x00\x00'
            class Qmp:
                trace = []
                def command(self, name, arguments):
                    self.trace.append({'request': {'execute': name, 'arguments': arguments}, 'response': {'return': {}}})
                    if name == 'screendump':
                        (path / arguments['filename']).write_bytes(before if 'before' in arguments['filename'] else after)
                    return {}
            qmp = Qmp()
            hook = runner.StartHangInput(path, 100, connect=lambda *_: (qmp, None))
            initial = raw.removesuffix(b'RECOVERY:INPUT:%020d\n' % 1)
            hook(initial.replace(self.snapshot(), self.snapshot(started=0)), None)
            hook(initial.replace(b'RECOVERY:DISPLAY_READY:%020d\n' % 1, b''), None)
            self.assertEqual(qmp.trace, [])
            hook(initial, None); hook(raw, None)
            self.assertFalse(hook.evidence()['responsive'])
            hook(raw, None)
            self.assertTrue(hook.evidence()['responsive'])
            self.assertEqual([x['request']['execute'] for x in qmp.trace].count('send-key'), 1)

    def test_hook_waits_for_all_apps_after_group_go_then_sends_only_one_key(self):
        raw, _ = self.fixture()
        progress = self.snapshot(mask=224) + self.snapshot(mask=239)
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder)
            qmp = mock.Mock()
            def command(name, arguments):
                if name == 'screendump':
                    (path / arguments['filename']).write_bytes(b'P6\n2 1\n255\n' + b'\x00\x00\x00\xff\xff\xff')
                return {}
            qmp.command.side_effect = command
            hook = runner.StartHangInput(path, 100, connect=lambda *_: (qmp, None))
            partial = raw.replace(self.snapshot(), progress)
            hook(partial, None)
            qmp.command.assert_not_called()
            hook(partial + self.snapshot(), None)
            hook(partial + self.snapshot(), None)
            keys = [c for c in qmp.command.call_args_list if c.args[0] == 'send-key']
            self.assertEqual(len(keys), 1)
            self.assertEqual(keys[0].args[1], runner.StartHangInput.KEY)

    def test_numeric_ui_observations_require_complete_lines_and_both_fields(self):
        first = b'RECOVERY:INPUT:%020d\n' % 0
        ready = b'RECOVERY:DISPLAY_READY:%020d\n' % 1
        self.assertIsNone(runner.recovery_ui(first))
        self.assertIsNone(runner.recovery_ui(first + ready[:-1]))
        self.assertEqual(runner.recovery_ui(first + ready), (0, 1))
        self.assertEqual(runner.recovery_ui(first + ready + b'RECOVERY:INPUT:%020d\n' % 3), (3, 1))
        with self.assertRaises(ValueError):
            runner.recovery_ui(first + ready + b'RECOVERY:INPUT:18446744073709551616\n')


if __name__ == "__main__":
    unittest.main()
