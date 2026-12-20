#!/usr/bin/env python3
"""Host tests for tools/sbom.py on a fixture repository and on this checkout; no build or QEMU."""
from __future__ import annotations

import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
from unittest import mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from common import ROOT  # noqa: E402
import sbom  # noqa: E402
from sbom import MPL_CUT_OFF, SbomError, build  # noqa: E402

A = "a" * 64
B = "b" * 64
CRATES_IO = 'source = "registry+https://github.com/rust-lang/crates.io-index"\n'


def lock(*packages: str) -> str:
    return "version = 4\n" + "".join(f"\n[[package]]\n{p}" for p in packages)


def reg(name: str, version: str, digest: str) -> str:
    return f'name = "{name}"\nversion = "{version}"\n{CRATES_IO}checksum = "{digest}"\n'


class Fixture(unittest.TestCase):
    def repo(self, files: dict[str, str], cut_off_register: str | None = None) -> Path:
        """A fixture repository whose first commit plays the licensing cut-off: it holds only the
        MPL register (by default the fixture's own register), and the second commit holds the files."""
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        subprocess.run(["git", "init", "-q", str(root)], check=True)
        register = files.get(sbom.MPL_REGISTER) if cut_off_register is None else cut_off_register
        if register is not None:
            (root / sbom.MPL_REGISTER).write_text(register, encoding="utf-8")
        self.cut_off = self.commit(root)
        self.enterContext(mock.patch.object(sbom, "MPL_CUT_OFF", self.cut_off))
        for path, text in files.items():
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(text, encoding="utf-8")
        self.commit(root)
        return root

    @staticmethod
    def commit(root: Path) -> str:
        git = ["git", "-C", str(root), "-c", "user.name=t", "-c", "user.email=t@example.invalid",
               "-c", "commit.gpgsign=false"]
        subprocess.run([*git, "add", "."], check=True)
        subprocess.run([*git, "commit", "-q", "--allow-empty", "-m", "fixture"], check=True)
        return subprocess.run([*git, "rev-parse", "HEAD"], check=True, capture_output=True, text=True).stdout.strip()

    def test_components_dedupe_licences_and_vendor(self):
        vendor = "svc/vendor/hmac-0.13.0/"
        root = self.repo({
            "Cargo.lock": lock(reg("cc", "1.0.0", A), 'name = "kernel"\nversion = "0.1.0"\n'),
            "kernel/Cargo.toml": '[package]\nname = "kernel"\nversion = "0.1.0"\n',
            "svc/Cargo.lock": lock(reg("cc", "1.0.0", A), reg("zz", "2.0.0", B)),
            vendor + "Cargo.toml": '[package]\nname = "hmac"\nversion = "0.13.0"\nlicense = "MIT OR Apache-2.0"\n',
            vendor + "Cargo.lock": lock(reg("upstream-only", "9.9.9", A)),
            vendor + "src/lib.rs": "// patched\n",
            "svc/vendor/upstream/hmac-0.13.0.crate": "upstream archive\n",
        })
        sbom = build(root)
        refs = [c["bom-ref"] for c in sbom["components"]]
        self.assertEqual(refs, ["pkg:cargo/cc@1.0.0", "pkg:cargo/zz@2.0.0", "vendored:svc/vendor/hmac-0.13.0",
                                "first-party:kernel@0.1.0"])
        cc = sbom["components"][0]
        self.assertEqual(cc["hashes"], [{"alg": "SHA-256", "content": A}])
        self.assertEqual([p["value"] for p in cc["properties"] if p["name"] == "baryon:lockfile"],
                         ["Cargo.lock", "svc/Cargo.lock"])
        self.assertNotIn("licenses", cc)
        hmac = sbom["components"][2]
        self.assertEqual(hmac["licenses"], [{"expression": "MIT OR Apache-2.0"}])
        # Patched code carries no upstream purl; the upstream release is its ancestor.
        self.assertNotIn("purl", hmac)
        upstream = hashlib.sha256(b"upstream archive\n").hexdigest()
        self.assertEqual(hmac["pedigree"]["ancestors"], [{
            "type": "library", "name": "hmac", "version": "0.13.0", "purl": "pkg:cargo/hmac@0.13.0",
            "hashes": [{"alg": "SHA-256", "content": upstream}]}])
        props = {p["name"]: p["value"] for p in sbom["metadata"]["properties"]}
        self.assertEqual((props["baryon:lockfiles"], props["baryon:first-party-crates"]), ("2", "1"))
        head = sbom["metadata"]["component"]["version"]
        # The recorded commit binds the bytes: a working-tree edit changes nothing, a commit does.
        before = hmac["hashes"][0]["content"]
        (root / vendor / "src/lib.rs").write_text("// patched again\n", encoding="utf-8")
        self.assertEqual(build(root), sbom)
        after = self.commit(root)
        moved = build(root)
        self.assertEqual(moved["metadata"]["component"]["version"], after)
        self.assertNotEqual(moved["components"][2]["hashes"][0]["content"], before)
        self.assertEqual(build(root, source_commit=head), sbom)

    def test_first_party_crates_carry_the_project_licence_and_mpl_history_only(self):
        root = self.repo({
            "Cargo.lock": lock('name = "app"\nversion = "0.1.0"\n', 'name = "core"\nversion = "0.2.0"\n'),
            "app/Cargo.toml": '[package]\nname = "app"\nversion = "0.1.0"\n',
            "app/src/main.rs": "fn main() {}\n",
            "crates/core/Cargo.toml": '[package]\nname = "core"\nversion = "0.2.0"\n',
            "crates/core/src/lib.rs": "\n",
            "MPL-2.0-FILES.txt": "crates/core/src/lib.rs\n",
        })
        parts = {c["name"]: c for c in build(root)["components"] if c["bom-ref"].startswith("first-party:")}
        # J, 16 Dec: the current version is offered under the project licence only; the earlier MPL grant is history.
        for name in ("app", "core"):
            self.assertEqual(parts[name]["licenses"], [{"expression": "LicenseRef-BaryonOS-Proprietary"}])
        history = {c: [p["value"] for p in parts[c]["properties"] if p["name"] == "baryonos:historical-mpl-2.0-grant"]
                   for c in parts}
        self.assertEqual(history["app"], [])
        self.assertEqual(history["core"], [f"cut-off {self.cut_off}; crates/core/src/lib.rs"])
        self.assertNotIn("purl", parts["app"])

    def test_mpl_register_marks_only_the_deepest_existing_owner(self):
        vendor = "vendor/hmac-0.13.0/"
        root = self.repo({
            "Cargo.lock": lock('name = "app"\nversion = "0.1.0"\n', 'name = "core"\nversion = "0.1.0"\n',
                               'name = "old"\nversion = "0.1.0"\n', 'name = "ws-member"\nversion = "0.3.0"\n'),
            "b/Cargo.lock": lock('name = "core"\nversion = "0.2.0"\n'),
            "Cargo.toml": '[package]\nname = "app"\nversion = "0.1.0"\n',
            vendor + "Cargo.toml": '[package]\nname = "hmac"\nversion = "0.13.0"\nlicense = "MIT"\n',
            vendor + "src/lib.rs": "\n",
            "vendor/upstream/hmac-0.13.0.crate": "x\n",
            "a/core/Cargo.toml": '[package]\nname = "core"\nversion = "0.1.0"\n',
            "a/core/src/lib.rs": "\n",
            "b/core/Cargo.toml": '[package]\nname = "core"\nversion = "0.2.0"\n',
            "old/Cargo.toml": '[package]\nname = "old"\nversion = "0.1.0"\n',
            "ws/Cargo.toml": '[workspace]\nmembers = ["m"]\n[workspace.package]\nversion = "0.3.0"\n',
            "ws/m/Cargo.toml": '[package]\nname = "ws-member"\nversion.workspace = true\n',
            # A vendored file, a same-named crate's file and a file that no longer exists.
            "MPL-2.0-FILES.txt": f"{vendor}src/lib.rs\na/core/src/lib.rs\nold/src/removed.rs\n",
        })
        parts = [c for c in build(root)["components"] if c["bom-ref"].startswith("first-party:")]
        self.assertEqual({c["licenses"][0]["expression"] for c in parts}, {"LicenseRef-BaryonOS-Proprietary"})
        marked = {c["bom-ref"]: p["value"] for c in parts for p in c["properties"]
                  if p["name"] == "baryonos:historical-mpl-2.0-grant"}
        self.assertEqual(marked, {"first-party:core@0.1.0": f"cut-off {self.cut_off}; a/core/src/lib.rs"})

    def test_only_the_cut_off_register_counts_and_paths_may_hold_spaces(self):
        files = {
            "Cargo.lock": lock('name = "core"\nversion = "0.1.0"\n', 'name = "later"\nversion = "0.1.0"\n'),
            "my core/Cargo.toml": '[package]\nname = "core"\nversion = "0.1.0"\n',
            "my core/src/lib.rs": "\n",
            "later/Cargo.toml": '[package]\nname = "later"\nversion = "0.1.0"\n',
            "later/src/lib.rs": "\n",
            # A line added after the cut-off grants nothing (LICENSING.md).
            "MPL-2.0-FILES.txt": "my core/src/lib.rs\nlater/src/lib.rs\n",
        }
        root = self.repo(files, cut_off_register="my core/src/lib.rs\n")
        marked = {c["bom-ref"]: p["value"] for c in build(root)["components"] for p in c.get("properties", [])
                  if p["name"] == "baryonos:historical-mpl-2.0-grant"}
        self.assertEqual(marked, {"first-party:core@0.1.0": f"cut-off {self.cut_off}; my core/src/lib.rs"})

    def test_revisions_up_to_the_cut_off_and_clones_without_it_are_refused(self):
        root = self.repo({"Cargo.lock": lock()})
        with self.assertRaisesRegex(SbomError, "at or before the licensing cut-off"):
            build(root, source_commit=self.cut_off)
        with mock.patch.object(sbom, "MPL_CUT_OFF", "f" * 40), self.assertRaisesRegex(SbomError, "not in this clone"):
            build(root)

    def test_first_party_crate_without_manifest_is_rejected(self):
        root = self.repo({"Cargo.lock": lock('name = "ghost"\nversion = "0.1.0"\n')})
        with self.assertRaisesRegex(SbomError, "ghost"):
            build(root)

    def test_vendored_path_package_is_not_first_party(self):
        root = self.repo({
            "Cargo.lock": lock('name = "app"\nversion = "0.1.0"\n', 'name = "hmac"\nversion = "0.13.0"\n'),
            "services/net-stack-vendor/Cargo.toml": '[workspace]\nmembers = ["hmac-0.13.0"]\n',
            "services/net-stack-vendor/hmac-0.13.0/Cargo.toml": '[package]\nname = "hmac"\nversion = "0.13.0"\nlicense = "MIT"\n',
            "services/net-stack-vendor/upstream/hmac-0.13.0.crate": "x\n",
            "app/Cargo.toml": '[package]\nname = "app"\nversion = "0.1.0"\n',
        })
        result = build(root)
        self.assertIn("vendored:services/net-stack-vendor/hmac-0.13.0",
                      [component["bom-ref"] for component in result["components"]])
        props = {p["name"]: p["value"] for p in result["metadata"]["properties"]}
        self.assertEqual(props["baryon:first-party-crates"], "1")

    def test_nested_manifest_in_vendored_crate_is_not_a_separate_component(self):
        root = self.repo({
            "Cargo.lock": lock('name = "app"\nversion = "0.1.0"\n', 'name = "hmac"\nversion = "0.13.0"\n'),
            "services/net-stack-vendor/hmac-0.13.0/Cargo.toml": '[package]\nname = "hmac"\nversion = "0.13.0"\nlicense = "MIT"\n',
            "services/net-stack-vendor/hmac-0.13.0/macros/Cargo.toml": '[package]\nname = "hmac-macros"\nversion = "0.1.0"\nlicense = "MIT"\n',
            "services/net-stack-vendor/upstream/hmac-0.13.0.crate": "x\n",
            "app/Cargo.toml": '[package]\nname = "app"\nversion = "0.1.0"\n',
        })
        vendored = [component["name"] for component in build(root)["components"]
                    if component["bom-ref"].startswith("vendored:")]
        self.assertEqual(vendored, ["hmac"])

    def test_vendor_gitlink_is_not_a_readable_blob(self):
        root = self.repo({
            "Cargo.lock": lock(),
            "vendor/x/Cargo.toml": '[package]\nname = "x"\nversion = "1.0.0"\nlicense = "MIT"\n',
            "vendor/upstream/x-1.0.0.crate": "x",
        })
        git = ["git", "-C", str(root)]
        subprocess.run([*git, "update-index", "--add", "--cacheinfo", "160000", self.cut_off,
                        "vendor/x/nested"], check=True)
        subprocess.run([*git, "-c", "user.name=t", "-c", "user.email=t@example.invalid",
                        "-c", "commit.gpgsign=false", "commit", "-qm", "gitlink"], check=True)
        with self.assertRaisesRegex(SbomError, "vendor/x/nested"):
            build(root)

    def test_only_established_vendor_roots_are_vendored(self):
        self.assertTrue(sbom.in_vendor("services/net-stack-vendor/smoltcp/Cargo.toml"))
        self.assertTrue(sbom.in_vendor("services/keyring/vendor/chacha/Cargo.toml"))
        self.assertFalse(sbom.in_vendor("services/build-vendor/helper/Cargo.toml"))
        self.assertFalse(sbom.in_vendor("app/net-stack-vendor/helper/Cargo.toml"))

    def test_rejects_unfaithful_records(self):
        cases = {
            "checksum differs": {"Cargo.lock": lock(reg("cc", "1.0.0", A)), "b/Cargo.lock": lock(reg("cc", "1.0.0", B))},
            "malformed checksum": {"Cargo.lock": lock(reg("cc", "1.0.0", "A" * 64))},
            "unsupported source": {"Cargo.lock": lock('name = "g"\nversion = "1.0.0"\nsource = "git+https://x/y#abc"\n')},
            "expected 4": {"Cargo.lock": "version = 3\n"},
            "needs package name": {"Cargo.lock": lock(), "v/vendor/x/Cargo.toml": '[package]\nname = "x"\nversion = "1.0.0"\n'},
            "no tracked Cargo.lock": {"README": "x\n"},
            "no upstream archive": {"Cargo.lock": lock(),
                                    "v/vendor/x/Cargo.toml": '[package]\nname = "x"\nversion = "1.0.0"\nlicense = "MIT"\n'},
        }
        for message, files in cases.items():
            with self.subTest(message), self.assertRaisesRegex(SbomError, message):
                build(self.repo(files))
        with self.assertRaisesRegex(SbomError, "unknown revision"):
            build(self.repo({"Cargo.lock": lock()}), source_commit="no-such-revision")


class Checkout(unittest.TestCase):
    def test_this_checkout_is_complete_and_deterministic(self):
        if subprocess.run(["git", "-C", str(ROOT), "cat-file", "-e", f"{MPL_CUT_OFF}^{{commit}}"]).returncode:
            self.skipTest("shallow clone without the licensing cut-off commit")
        first = build(ROOT)
        self.assertEqual(json.dumps(first, sort_keys=True), json.dumps(build(ROOT), sort_keys=True))
        vendored = [c for c in first["components"] if c["bom-ref"].startswith("vendored:")]
        self.assertGreaterEqual(len(vendored), 3)
        self.assertTrue(all(c.get("licenses") and c["pedigree"]["ancestors"] and "purl" not in c for c in vendored))
        registry = [c for c in first["components"] if c["bom-ref"].startswith("pkg:cargo/")]
        self.assertGreater(len(registry), 100)
        own = [c for c in first["components"] if c["bom-ref"].startswith("first-party:")]
        self.assertTrue(own)
        self.assertEqual({c["licenses"][0]["expression"] for c in own}, {"LicenseRef-BaryonOS-Proprietary"})


if __name__ == "__main__":
    unittest.main()
