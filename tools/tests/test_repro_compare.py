"""Cross-host comparison of repro_check reports; synthetic reports only."""
import contextlib
import copy
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import repro_compare

COMMIT = "a" * 40


def report(kernel="k1", loader="l1", payload="p1", **changes):
    run = {"sha256": {"kernel": kernel, "loader": loader, "image_payload": payload}}
    value = {"passed": True, "source_sha256": "s1",
             "build_source": {"commit": COMMIT, "status": ""},
             "runs": [copy.deepcopy(run), copy.deepcopy(run)]}
    value.update(changes)
    return value


class CompareTests(unittest.TestCase):
    def test_identical_hosts_pass(self):
        result = repro_compare.compare({"ubuntu-24.04": report(), "ubuntu-26.04": report()}, COMMIT)
        self.assertTrue(result["passed"], result["errors"])
        self.assertEqual(result["sha256"], {"kernel": "k1", "loader": "l1", "image_payload": "p1"})

    def test_each_failure_is_rejected(self):
        cases = {
            "digest": report(kernel="k2"),
            "same-host failure": report(passed=False),
            "wrong commit": report(build_source={"commit": "b" * 40, "status": ""}),
            "dirty checkout": report(build_source={"commit": COMMIT, "status": " M x"}),
            "fingerprint": report(source_sha256="s2"),
            "one build": report(runs=[{"sha256": {"kernel": "k1", "loader": "l1", "image_payload": "p1"}}]),
            "missing digest": report(runs=[{"sha256": {}}, {"sha256": {}}]),
            "loader only": report(loader="l2"),
            "payload only": report(payload="p2"),
            "drift within one host": report(runs=[{"sha256": {"kernel": "k1", "loader": "l1", "image_payload": "p1"}},
                                                  {"sha256": {"kernel": "k2", "loader": "l1", "image_payload": "p1"}}]),
            "extra artifact": report(runs=[{"sha256": {"kernel": "k1", "loader": "l1", "image_payload": "p1",
                                                       "extra": "x"}}] * 2),
            "no runs": report(runs=[]),
            "run not an object": report(runs=[None, None]),
            "not an object": None,
        }
        for name, other in cases.items():
            with self.subTest(name):
                result = repro_compare.compare({"a": report(), "b": other}, COMMIT)
                self.assertFalse(result["passed"])
                self.assertTrue(result["errors"])

    def test_a_single_host_is_not_cross_host_evidence(self):
        self.assertFalse(repro_compare.compare({"a": report()}, COMMIT)["passed"])

    def test_both_fingerprints_absent_fail(self):
        bare = report()
        del bare["source_sha256"]
        self.assertFalse(repro_compare.compare({"a": bare, "b": copy.deepcopy(bare)}, COMMIT)["passed"])


K, L, Z, DISK = "1" * 64, "2" * 64, "3" * 64, "8" * 64


def package(archive=Z, ovmf="4" * 64, **changes):
    entries = {"OVMF_CODE.fd": ovmf, "OVMF_VARS.template.fd": ovmf, "licenses/OVMF-COPYRIGHT": ovmf,
               "esp/kernel.elf": K, "esp/EFI/BOOT/BOOTX64.EFI": L, "volume.empty.img": "5" * 64, "boot.img": DISK}
    entries.update(changes)
    return {"sha256": archive, "source_commit": COMMIT,
            "files": {name: {"sha256": value, "size_bytes": 1} for name, value in entries.items() if value is not None}}


class PackageTests(unittest.TestCase):
    def compare(self, first, second, built=None):
        return repro_compare.compare_packages({"ubuntu-24.04": first, "ubuntu-26.04": second}, COMMIT,
                                              {"kernel": K, "loader": L, "boot_disk": DISK} if built is None else built)

    def test_only_host_firmware_may_differ_across_hosts(self):
        result = self.compare([package(), package()], [package(archive="6" * 64, ovmf="7" * 64)] * 2)
        self.assertTrue(result["passed"], result["errors"])
        self.assertEqual(result["runner_inputs"]["ubuntu-26.04/1"]["OVMF_CODE.fd"], "7" * 64)
        self.assertEqual(sorted(result["entries"]), ["ubuntu-24.04/0", "ubuntu-24.04/1", "ubuntu-26.04/0", "ubuntu-26.04/1"])
        for key, entries in result["entries"].items():
            for name in repro_compare.RUNNER_INPUTS:
                self.assertNotIn(name, entries, key)

    def test_entries_keep_one_shape_on_failure(self):
        result = self.compare([package()] * 2, [package(**{"volume.empty.img": "6" * 64})] * 2)
        self.assertFalse(result["passed"])
        self.assertEqual(result["entries"]["ubuntu-26.04/0"]["volume.empty.img"], "6" * 64)

    def test_a_missing_or_malformed_record_is_not_reported_as_differing_archives(self):
        for name, other in {"missing record": [package(), None], "malformed record": [package(), package(archive="x")],
                            "no records": []}.items():
            with self.subTest(name):
                errors = self.compare([package()] * 2, other)["errors"]
                self.assertTrue(errors)
                self.assertFalse([error for error in errors if "archives differ" in error], errors)

    def test_a_disputed_artifact_digest_is_reported_once_not_per_package(self):
        errors = self.compare([package()] * 2, [package()] * 2, {"loader": L, "boot_disk": DISK})["errors"]
        self.assertEqual(errors, ["no reproduced kernel digest to check packages against"])

    def test_each_failure_is_rejected(self):
        cases = {
            "archives differ on one host": [package(), package(archive="6" * 64)],
            "entry differs across hosts": [package(**{"volume.empty.img": "6" * 64})] * 2,
            "extra entry": [package(extra="6" * 64)] * 2,
            "missing firmware": [package(**{"OVMF_CODE.fd": None})] * 2,
            "wrong commit": [dict(package(), source_commit="b" * 40)] * 2,
            "malformed archive digest": [package(archive="x")] * 2,
            "malformed entry digest": [package(**{"volume.empty.img": ""})] * 2,
            "one package": [package()],
            "missing record": [package(), None],
        }
        for name, other in cases.items():
            with self.subTest(name):
                result = self.compare([package(), package()], other)
                self.assertFalse(result["passed"])
                self.assertTrue(result["errors"])

    def test_the_package_must_carry_the_reproduced_kernel_and_loader(self):
        self.assertFalse(self.compare([package()] * 2, [package()] * 2,
                                      {"kernel": "9" * 64, "loader": L, "boot_disk": DISK})["passed"])
        self.assertFalse(self.compare([package()] * 2, [package()] * 2, {})["passed"])

    def test_identical_packages_cannot_omit_or_substitute_the_reproduced_disk(self):
        for change in ({"boot.img": None}, {"boot.img": "9" * 64}, {"volume.empty.img": None}):
            records = [package(**change)] * 2
            self.assertFalse(self.compare(records, records)["passed"])

    def test_a_single_host_is_not_cross_host_evidence(self):
        self.assertFalse(repro_compare.compare_packages({"a": [package(), package()]}, COMMIT,
                                                        {"kernel": K, "loader": L})["passed"])


class MainTests(unittest.TestCase):
    def run_main(self, contents, packages=()):
        with tempfile.TemporaryDirectory() as tmp:
            args = ["--expected-commit", COMMIT]
            for index, (host, record) in enumerate(packages):
                path = Path(tmp) / f"package-{index}.json"
                path.write_text(json.dumps(record), encoding="utf-8")
                args += ["--package", f"{host}={path}"]
            for host, text in contents.items():
                path = Path(tmp) / f"{host}.json"
                if text is not None:
                    path.write_text(text, encoding="utf-8")
                args.append(f"{host}={path}")
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                code = repro_compare.main(args)
            return code, json.loads(out.getvalue())

    def test_exit_code_follows_the_result(self):
        good = json.dumps(report())
        self.assertEqual(self.run_main({"a": good, "b": good})[0], 0)
        for name, other in {"missing file": None, "empty file": "", "invalid json": "{", "list": "[]"}.items():
            with self.subTest(name):
                code, result = self.run_main({"a": good, "b": other})
                self.assertEqual(code, 1)
                self.assertFalse(result["passed"])

    def test_packages_join_the_result(self):
        product = report(kernel=K, loader=L, kernel_feature="native-window-session-net")
        for run in product["runs"]:
            run["sha256"]["boot_disk"] = DISK
        good = json.dumps(product)
        both = [(host, package()) for host in ("a", "b") for _ in range(2)]
        code, result = self.run_main({"a": good, "b": good}, both)
        self.assertEqual(code, 0, result["errors"])
        self.assertTrue(result["package"]["passed"])
        code, result = self.run_main({"a": good, "b": good}, both[:2])  # host b has no package
        self.assertEqual(code, 1)
        self.assertIn("package: b: fewer than two packages", result["errors"])
        product["runs"][1]["sha256"]["boot_disk"] = "9" * 64
        code, result = self.run_main({"a": good, "b": json.dumps(product)}, both)
        self.assertEqual(code, 1)
        self.assertIn("boot_disk", result["differences"])
        del product["runs"][1]["sha256"]["boot_disk"]
        self.assertEqual(self.run_main({"a": good, "b": json.dumps(product)}, both)[0], 1)

    def test_non_network_packages_require_their_own_reproduced_disk(self):
        profile = report(kernel=K, loader=L, kernel_feature="native-window-session")
        for run in profile["runs"]:
            run["sha256"]["boot_disk"] = DISK
        plain = json.dumps(profile)
        both = [(host, package()) for host in ("a", "b") for _ in range(2)]
        code, result = self.run_main({"a": plain, "b": plain}, both)
        self.assertEqual(code, 0, result["errors"])
        profile["kernel_feature"] = "native-window-session-apps"
        self.assertEqual(self.run_main({"a": plain, "b": json.dumps(profile)}, both)[0], 1)
        del profile["runs"][0]["sha256"]["boot_disk"]
        missing = json.dumps(profile)
        self.assertEqual(self.run_main({"a": missing, "b": missing}, both)[0], 1)

    def test_package_for_an_unreported_host_is_a_usage_error(self):
        with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
            repro_compare.main(["--expected-commit", COMMIT, "--package", "c=x", "a=y"])

    def test_duplicate_host_is_a_usage_error(self):
        with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
            repro_compare.main(["--expected-commit", COMMIT, "a=x", "a=y"])


if __name__ == "__main__":
    unittest.main()
