#!/usr/bin/env python3
"""Host tests for tools/sbom.py on a fixture repository and on this checkout; no build or QEMU."""
from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from common import ROOT  # noqa: E402
from sbom import SbomError, build  # noqa: E402

A = "a" * 64
B = "b" * 64
CRATES_IO = 'source = "registry+https://github.com/rust-lang/crates.io-index"\n'


def lock(*packages: str) -> str:
    return "version = 4\n" + "".join(f"\n[[package]]\n{p}" for p in packages)


def reg(name: str, version: str, digest: str) -> str:
    return f'name = "{name}"\nversion = "{version}"\n{CRATES_IO}checksum = "{digest}"\n'


class Fixture(unittest.TestCase):
    def repo(self, files: dict[str, str]) -> Path:
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        for path, text in files.items():
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(text, encoding="utf-8")
        subprocess.run(["git", "init", "-q", str(root)], check=True)
        subprocess.run(["git", "-C", str(root), "add", "."], check=True)
        return root

    def test_components_dedupe_licences_and_vendor(self):
        vendor = "svc/vendor/hmac-0.13.0/"
        root = self.repo({
            "Cargo.lock": lock(reg("cc", "1.0.0", A), 'name = "kernel"\nversion = "0.1.0"\n'),
            "svc/Cargo.lock": lock(reg("cc", "1.0.0", A), reg("zz", "2.0.0", B)),
            vendor + "Cargo.toml": '[package]\nname = "hmac"\nversion = "0.13.0"\nlicense = "MIT OR Apache-2.0"\n',
            vendor + "Cargo.lock": lock(reg("upstream-only", "9.9.9", A)),
            vendor + "src/lib.rs": "// patched\n",
        })
        sbom = build(root, source_commit="c0ffee")
        refs = [c["bom-ref"] for c in sbom["components"]]
        self.assertEqual(refs, ["pkg:cargo/cc@1.0.0", "pkg:cargo/zz@2.0.0", "vendored:svc/vendor/hmac-0.13.0"])
        cc = sbom["components"][0]
        self.assertEqual(cc["hashes"], [{"alg": "SHA-256", "content": A}])
        self.assertEqual([p["value"] for p in cc["properties"] if p["name"] == "baryon:lockfile"],
                         ["Cargo.lock", "svc/Cargo.lock"])
        self.assertNotIn("licenses", cc)
        hmac = sbom["components"][2]
        self.assertEqual(hmac["licenses"], [{"expression": "MIT OR Apache-2.0"}])
        self.assertEqual(hmac["pedigree"], {"patches": [{"type": "unofficial"}]})
        props = {p["name"]: p["value"] for p in sbom["metadata"]["properties"]}
        self.assertEqual((props["baryon:lockfiles"], props["baryon:first-party-crates"]), ("2", "1"))
        self.assertEqual(sbom["metadata"]["component"]["version"], "c0ffee")
        # The vendored digest follows the tracked bytes.
        before = hmac["hashes"][0]["content"]
        (root / vendor / "src/lib.rs").write_text("// patched again\n", encoding="utf-8")
        self.assertNotEqual(build(root, source_commit="c0ffee")["components"][2]["hashes"][0]["content"], before)

    def test_rejects_unfaithful_records(self):
        cases = {
            "checksum differs": {"Cargo.lock": lock(reg("cc", "1.0.0", A)), "b/Cargo.lock": lock(reg("cc", "1.0.0", B))},
            "malformed checksum": {"Cargo.lock": lock(reg("cc", "1.0.0", "A" * 64))},
            "unsupported source": {"Cargo.lock": lock('name = "g"\nversion = "1.0.0"\nsource = "git+https://x/y#abc"\n')},
            "expected 4": {"Cargo.lock": "version = 3\n"},
            "needs package name": {"Cargo.lock": lock(), "v/vendor/x/Cargo.toml": '[package]\nname = "x"\nversion = "1.0.0"\n'},
            "no tracked Cargo.lock": {"README": "x\n"},
        }
        for message, files in cases.items():
            with self.subTest(message), self.assertRaisesRegex(SbomError, message):
                build(self.repo(files), source_commit="c0ffee")


class Checkout(unittest.TestCase):
    def test_this_checkout_is_complete_and_deterministic(self):
        first = build(ROOT, source_commit="fixed")
        self.assertEqual(json.dumps(first, sort_keys=True), json.dumps(build(ROOT, source_commit="fixed"), sort_keys=True))
        vendored = [c for c in first["components"] if c["bom-ref"].startswith("vendored:")]
        self.assertGreaterEqual(len(vendored), 3)
        self.assertTrue(all(c.get("licenses") for c in vendored))
        registry = [c for c in first["components"] if c["bom-ref"].startswith("pkg:cargo/")]
        self.assertGreater(len(registry), 100)


if __name__ == "__main__":
    unittest.main()
