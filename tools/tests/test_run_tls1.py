#!/usr/bin/env python3
"""Host tests for the N03 TLS1 TEST runner verdict and the principal's
product-image TEST-material check; no QEMU or native evidence."""
from __future__ import annotations
import importlib.util
import json
import os
import subprocess
import tempfile
from unittest.mock import Mock, patch
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))

import run_tls1 as runner


def principal_build():
    spec = importlib.util.spec_from_file_location("tls_principal_build", ROOT / "sdk/examples/tls-principal/build.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def serial(case, **overrides):
    time = {"no-time": 2, "bad-time-signature": 3}.get(case, 1)
    values = {"ERROR_CODE": 0, "FIXTURE": 1, "TIME": time, "PROBE": 1,
              "REFUSED": runner.REFUSED[case], "STACK_PEAK": 47048, "STACK_MAPPED": 524288}
    values.update(overrides)
    lines = list(runner.required(case)[:-2])
    lines.append(f"TLS1:NETSVC:OPENED:{int(time == 1):020d}")
    lines += [f"TLS1:PRINCIPAL:{name}:{value:020d}" for name, value in values.items()]
    lines += ["TLS1:PASS", "M1:PASS"]
    return "\n".join(lines) + "\n"


PEERS = {
    "positive": dict(case="genuine", connections=1, client_leaf_exact=True, alpn=True, request_exact=True,
                     close_notify=True, suite="Some(TLS13_AES_256_GCM_SHA384)", group="Some(X25519MLKEM768)",
                     probe_connections=0, exchange=True),
    "wrong-cert": dict(case="other-ca", connections=1, probe_connections=0, exchange=False),
    "wrong-name": dict(case="genuine", connections=1, probe_connections=0, exchange=False),
    "wrong-pin": dict(case="genuine", connections=1, probe_connections=0, exchange=False),
    "no-time": dict(case="genuine", connections=0, probe_connections=0, exchange=False),
    "bad-time-signature": dict(case="genuine", connections=0, probe_connections=0, exchange=False),
}


class Verdict(unittest.TestCase):
    def test_each_case_passes_only_with_its_own_evidence(self):
        for case in runner.CASES:
            with self.subTest(case=case):
                observed = runner.evaluate(case, 33, False, serial(case), PEERS[case])
                self.assertEqual(observed["principal"]["REFUSED"], runner.REFUSED[case])
                for other in runner.CASES:
                    if other != case:
                        with self.assertRaises(ValueError):
                            runner.evaluate(other, 33, False, serial(case), PEERS[case])

    def test_other_ca_needs_an_issuer_rejection_and_the_expected_peer(self):
        for reason in (5, 6, 7):
            with self.assertRaises(ValueError):
                runner.evaluate("wrong-cert", 33, False, serial("wrong-cert", REFUSED=reason),
                                PEERS["wrong-cert"])
        with self.assertRaises(ValueError):
            runner.evaluate("wrong-cert", 33, False, serial("wrong-cert"),
                            dict(PEERS["wrong-cert"], case="genuine"))

    def test_peer_identity_refusals_require_the_exact_reason_before_plaintext(self):
        for case, reason in (("wrong-cert", 8), ("wrong-name", 9), ("wrong-pin", 10)):
            with self.subTest(case=case):
                runner.evaluate(case, 33, False, serial(case, REFUSED=reason), PEERS[case])
                for other in (0, 7, 8, 9, 10):
                    if other != reason:
                        with self.assertRaises(ValueError):
                            runner.evaluate(case, 33, False, serial(case, REFUSED=other), PEERS[case])
                for change in (dict(client_leaf_exact=False), dict(request_exact=True), dict(exchange=True),
                               dict(connections=0), dict(probe_connections=1)):
                    with self.assertRaises(ValueError):
                        runner.evaluate(case, 33, False, serial(case), dict(PEERS[case], **change))

    def test_invalid_signature_is_distinct_from_missing_time_and_prevents_connect(self):
        case = "bad-time-signature"
        runner.evaluate(case, 33, False, serial(case, TIME=3, REFUSED=2), PEERS[case])
        for change in (dict(TIME=1), dict(TIME=2), dict(REFUSED=0), dict(FIXTURE=2)):
            with self.assertRaises(ValueError):
                runner.evaluate(case, 33, False, serial(case, **change), PEERS[case])
        with self.assertRaises(ValueError):
            runner.evaluate(case, 33, False, serial(case), dict(PEERS[case], connections=1))

    def test_network_open_counter_must_match_the_case_even_when_peer_matches(self):
        for case in runner.CASES:
            with self.subTest(case=case):
                count = PEERS[case]["connections"]
                marker = f"TLS1:NETSVC:OPENED:{count:020d}\n"
                for replacement in ("", f"TLS1:NETSVC:OPENED:{1 - count:020d}\n"):
                    with self.assertRaises(ValueError):
                        runner.evaluate(case, 33, False, serial(case).replace(marker, replacement), PEERS[case])

    def test_time_and_zero_write_measurement_are_required(self):
        for change in (dict(TIME=1), dict(STACK_PEAK=524288 - 8), dict(ERROR_CODE=1)):
            with self.assertRaises(ValueError):
                runner.evaluate("no-time", 33, False, serial("no-time", **change), PEERS["no-time"])
        absent = serial("positive").replace("TLS1:STACK:ZERO_WRITE:PASS\n", "")
        with self.assertRaises(ValueError):
            runner.evaluate("positive", 33, False, absent, PEERS["positive"])

    def test_raw_exit_timeout_and_forbidden_lines_fail(self):
        text = serial("positive")
        for raw, timed_out in ((35, False), (0, False), (33, True)):
            with self.assertRaises(ValueError):
                runner.evaluate("positive", raw, timed_out, text, PEERS["positive"])
        with self.assertRaises(ValueError):
            runner.evaluate("positive", 33, False, text + "TLS1:FAIL:TIMEOUT\n", PEERS["positive"])
        with self.assertRaises(ValueError):
            runner.evaluate("positive", 33, False, text.replace("TLS1:PASS\n", ""), PEERS["positive"])

    def test_probe_connection_missing_measurement_and_duplicates_fail(self):
        with self.assertRaises(ValueError):
            runner.evaluate("positive", 33, False, serial("positive"), dict(PEERS["positive"], probe_connections=1))
        with self.assertRaises(ValueError):
            runner.evaluate("positive", 33, False, serial("positive", STACK_PEAK=0), PEERS["positive"])
        with self.assertRaises(ValueError):
            runner.evaluate("positive", 33, False, serial("positive", PROBE=3), PEERS["positive"])
        duplicate = serial("positive") + "TLS1:PRINCIPAL:PROBE:00000000000000000001\n"
        with self.assertRaises(ValueError):
            runner.evaluate("positive", 33, False, duplicate, PEERS["positive"])

    def test_positive_requires_the_exact_exchange_and_hybrid_group(self):
        for change in (dict(close_notify=False), dict(client_leaf_exact=False), dict(group="Some(X25519)"),
                       dict(exchange=False)):
            with self.subTest(change=change), self.assertRaises(ValueError):
                runner.evaluate("positive", 33, False, serial("positive"), dict(PEERS["positive"], **change))


class FailedRun(unittest.TestCase):
    def exercise(self, stage):
        parent = ROOT / "build"
        parent.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=parent) as tmp:
            root = Path(tmp)
            (root / "esp").mkdir()
            (root / "code").write_bytes(b"fixture")
            peer = Mock()
            peer.poll.return_value = None
            slow_shutdown = stage in ("shutdown", "both")
            peer.wait.side_effect = [subprocess.TimeoutExpired("peer", 30), -9] if slow_shutdown else [-9]
            summary = root / "tls1-positive-report.json"
            summary.write_text('{"passed":true}', encoding="utf-8")
            with (patch.object(runner, "BUILD", root),
                  patch.object(runner, "isolate"),
                  patch.object(runner, "validate_build", return_value={}),
                  patch.object(runner, "environment", return_value={"PATH": ""}),
                  patch.object(runner, "firmware", return_value=(root / "code", root / "code")),
                  patch.object(runner.shutil, "which", return_value=sys.executable),
                  patch.object(runner.subprocess, "check_output", return_value="fixture") as meta,
                  patch.object(runner.subprocess, "Popen", return_value=peer) as launch,
                  patch.object(runner, "await_peer", create=True) as ready,
                  patch.object(runner, "execute_native", return_value=(33, b"", b"", False, False)) as vm):
                if stage == "spawn":
                    launch.side_effect = OSError("private-path")
                elif stage == "ready":
                    ready.side_effect = RuntimeError("no response")
                elif stage == "cleanup":
                    vm.side_effect = OSError("private-path")
                    peer.wait.side_effect = subprocess.TimeoutExpired("private-path", 5)
                elif stage == "ready-timeout":
                    ready.side_effect = TimeoutError("private-path")
                elif stage == "guest":
                    vm.side_effect = subprocess.TimeoutExpired("qemu", 1)
                elif stage == "both":
                    vm.return_value = (None, b"", b"", True, False)
                elif stage == "git-metadata":
                    meta.side_effect = [OSError("private-path")]
                elif stage == "qemu-metadata":
                    meta.side_effect = ["fixture", subprocess.TimeoutExpired("private-path", 10)]
                result = runner.run_tls1("positive", 1, "source", "peer", [])
            self.assertFalse(result["passed"])
            self.assertIn("error", result)
            self.assertNotIn("private-path", result["error"])
            self.assertNotIn("private-path", json.dumps(result))
            self.assertEqual(json.loads(summary.read_text()), result)
            self.assertNotIn(str(ROOT), json.dumps(result))
            self.assertNotIn(sys.executable, json.dumps(result))
            if "command" in result:
                self.assertEqual(vm.call_args.args[0][0], sys.executable)
                self.assertEqual(result["command"][0], Path(sys.executable).name)
            run = ROOT / result["run_directory"]
            self.assertEqual(run.parent, root / "run")
            self.assertEqual(json.loads((run / "result.json").read_text()), result)
            if stage == "cleanup":
                self.assertEqual(result["error"], "guest execution: OSError")
                self.assertEqual(result["cleanup_error"], "peer cleanup: TimeoutExpired")
                peer.stdout.close.assert_called_once()
            self.assertIs(result["timed_out"], stage in ("guest", "both"))
            self.assertEqual(result.get("timeout_stage"),
                             {"guest": "guest execution", "both": "guest execution",
                              "shutdown": "peer shutdown", "cleanup": "peer cleanup",
                              "ready-timeout": "peer readiness",
                              "qemu-metadata": "qemu metadata"}.get(stage))
            if stage not in ("spawn", "git-metadata", "qemu-metadata"):
                peer.kill.assert_called_once()
                self.assertEqual(peer.wait.call_count, 2 if slow_shutdown else 1)
            if stage in ("spawn", "ready", "ready-timeout", "git-metadata", "qemu-metadata"):
                vm.assert_not_called()
            if stage in ("git-metadata", "qemu-metadata"):
                launch.assert_not_called()

    def test_guest_and_peer_errors_replace_both_verdicts(self):
        for stage in ("spawn", "ready", "ready-timeout", "cleanup", "guest", "shutdown", "both", "git-metadata", "qemu-metadata"):
            with self.subTest(stage=stage):
                self.exercise(stage)

    def test_partial_readiness_line_has_a_deadline(self):
        read, write = os.pipe()
        with os.fdopen(read, "rb") as stream, os.fdopen(write, "wb", buffering=0) as writer:
            writer.write(b'{"ready":')
            with self.assertRaises(TimeoutError):
                runner.await_peer(stream, 0.02)

    def test_ready_line_must_match_exactly(self):
        for line in (b'{"ready":true}\n', b'{"ready":false}\n', b'{"ready":true}'):
            read, write = os.pipe()
            with os.fdopen(read, "rb") as stream:
                with os.fdopen(write, "wb") as writer:
                    writer.write(line)
                if line == b'{"ready":true}\n':
                    runner.await_peer(stream, 1)
                else:
                    with self.assertRaises(RuntimeError):
                        runner.await_peer(stream, 1)


class ProductImage(unittest.TestCase):
    def test_profile_outputs_are_disjoint_under_a_shared_cargo_root(self):
        module = principal_build()
        for env in ({}, {"CARGO_TARGET_DIR": "target"}, {"CARGO_TARGET_DIR": str(ROOT / "shared")}):
            with self.subTest(env=env):
                paths = {module.target_dir(profile, env) for profile in module.PROFILES}
                self.assertEqual(len(paths), 6)
                if env:
                    root = (ROOT / env["CARGO_TARGET_DIR"]).resolve()
                    self.assertEqual(paths, {root / f"tls-principal-{p}" for p in module.PROFILES})


    def test_product_check_covers_every_test_fixture_regardless_of_suffix(self):
        build = principal_build()
        fixtures = sorted(build.FIXTURES.glob("TEST-tls1-*"))
        self.assertTrue(fixtures)
        for fixture in fixtures:
            with self.subTest(name=fixture.name):
                self.assertIn(fixture.name, build.test_material(fixture.read_bytes()))
        with tempfile.TemporaryDirectory() as tmp, patch.object(build, "FIXTURES", Path(tmp)):
            with self.assertRaises(ValueError):
                build.test_material(b"ordinary image")
            with patch.object(build, "FIXTURES", Path(tmp) / "missing"):
                with self.assertRaisesRegex(ValueError, "Missing TLS1 TEST fixtures"):
                    build.test_material(b"ordinary image")
            fixture = Path(tmp) / "TEST-tls1-additional.sample"
            fixture.write_bytes(b"synthetic fixture bytes only")
            self.assertEqual(build.test_material(b"ordinary image"), [])
            self.assertEqual(build.test_material(b"prefix" + fixture.read_bytes()), [fixture.name])
            fixture.write_bytes(b"")
            with self.assertRaises(ValueError):
                build.test_material(b"ordinary image")
            fixture.unlink()
            fixture.mkdir()
            with self.assertRaises(ValueError):
                build.test_material(b"ordinary image")

    def test_test_material_is_detected_and_a_clean_image_is_not(self):
        build = principal_build()
        fixtures = ROOT / "sdk/examples/tls-principal/fixtures"
        self.assertEqual(build.test_material(b"\0" * 4096), [])
        for name in ("TEST-tls1-ca.crt", "TEST-tls1-time-ed25519.pub", "TEST-tls1-principal.crt"):
            with self.subTest(name=name):
                image = b"\0" * 64 + (fixtures / name).read_bytes() + b"\0" * 64
                self.assertEqual(build.test_material(image), [name])
        self.assertEqual(build.test_material(b"..BTLS1FX1.."), ["BTLS1FX1"])


if __name__ == "__main__":
    unittest.main()
