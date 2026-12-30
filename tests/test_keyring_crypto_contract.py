"""Static contract for the key service cryptography upgrade.

These checks inspect manifests, lockfiles, compile guards, and the three
freestanding build entry points. They do not claim runtime or object-code
evidence; those remain separate build and test gates.
"""

from pathlib import Path
import tomllib
import unittest


ROOT = Path(__file__).resolve().parents[1]
BUILDERS = (
    ".github/workflows/native-foundation.yml",
    "sdk/examples/keyring/build.py",
    "sdk/examples/system/build.py",
)
AEAD_CHECKSUM = "9b89e1c441e926b9c82a8d023f6e1b7ae0adcfaa7d621814e4d60789bac751cb"
CIPHER_CHECKSUM = "45b4c992923b8e9b6bbf40cbc26a6e531c07c128d8baf2ec9ff67fddbfaf88b5"
SHA2_CHECKSUM = "820083d430c52864bf834423fc988cbcf61685d6f9d22a765a64e3f6cfe3521c"
CHACHA_CHECKSUMS = {
    "0.9.1": "c3613f74bd2eac03dad61bd53dbe620703d4371614fe0bc3b9f04dd36fe4e818",
    "0.10.2": "65c35e4b699c7e15ccbe7ee35c005e4fc0a278d22238a2857e6ce2dadeda1b06",
}
CHACHA_VERSIONS_BY_LOCK = {
    "Cargo.lock": {"0.9.1", "0.10.2"},
    "sdk/Cargo.lock": {"0.10.2"},
    "sdk/examples/window-session/Cargo.lock": {"0.10.2"},
    "sdk/examples/project-service/Cargo.lock": {"0.10.2"},
    "sdk/examples/random-probe/Cargo.lock": {"0.10.2"},
    "sdk/keyring-client/Cargo.lock": {"0.10.2"},
    "experiments/byuf/guest/fixture/Cargo.lock": {"0.10.2"},
    "experiments/byuf/host/Cargo.lock": {"0.10.2"},
}


class KeyringCryptoContractTests(unittest.TestCase):
    """Keep every independently locked keyring consumer on one contract."""

    def test_manifest_pins_one_production_chacha_and_legacy_test_oracle(self):
        manifest = tomllib.loads(
            (ROOT / "services/keyring/Cargo.toml").read_text(encoding="utf-8")
        )
        dependencies = manifest["dependencies"]
        self.assertEqual(dependencies["chacha20poly1305"]["version"], "=0.11.0")
        self.assertEqual(dependencies["chacha20poly1305"]["features"], ["zeroize"])
        self.assertFalse(dependencies["chacha20poly1305"]["default-features"])
        self.assertEqual(dependencies["chacha20"]["version"], "=0.10.2")
        self.assertEqual(
            dependencies["chacha20"]["features"], ["cipher", "rng", "zeroize"]
        )
        self.assertFalse(dependencies["chacha20"]["default-features"])
        self.assertNotIn("chacha20-rng", dependencies)
        cipher = dependencies["cipher"]
        self.assertEqual(cipher["version"], "=0.5.3")
        self.assertEqual(cipher["features"], ["zeroize"])
        self.assertFalse(cipher["default-features"])
        legacy = manifest["dev-dependencies"]["chacha20-legacy"]
        self.assertEqual(legacy["package"], "chacha20")
        self.assertEqual(legacy["version"], "=0.9.1")
        self.assertEqual(legacy["features"], ["zeroize"])
        self.assertFalse(legacy["default-features"])

    def test_production_kdf_pin_requires_zeroize(self):
        manifest = tomllib.loads(
            (ROOT / "services/keyring/Cargo.toml").read_text(encoding="utf-8")
        )
        sha2 = manifest["dependencies"]["sha2-kdf"]
        self.assertEqual(sha2["package"], "sha2")
        self.assertEqual(sha2["version"], "=0.11.3")
        self.assertFalse(sha2["default-features"])
        self.assertEqual(sha2["features"], ["zeroize"])

    def test_all_locks_resolve_the_production_crypto_stack(self):
        expected = {
            "aead": "0.6.1",
            "chacha20poly1305": "0.11.0",
            "poly1305": "0.9.1",
        }
        for relative, versions in CHACHA_VERSIONS_BY_LOCK.items():
            with self.subTest(lock=relative):
                lock = tomllib.loads((ROOT / relative).read_text(encoding="utf-8"))
                packages = lock["package"]
                hashes = [p for p in packages if p["name"] == "sha2"]
                self.assertEqual(
                    [(p["version"], p["checksum"]) for p in hashes if p["version"].startswith("0.11.")],
                    [("0.11.3", SHA2_CHECKSUM)],
                )
                keyring = next(p for p in packages if p["name"] == "keyring-core")
                self.assertIn("sha2 0.11.3" if len(hashes) > 1 else "sha2", keyring["dependencies"])
                for name, version in expected.items():
                    matches = [package for package in packages if package["name"] == name]
                    self.assertEqual([package["version"] for package in matches], [version])
                aead = next(
                    package for package in packages
                    if package["name"] == "chacha20poly1305"
                )
                self.assertEqual(aead["checksum"], AEAD_CHECKSUM)
                chacha = [package for package in packages if package["name"] == "chacha20"]
                self.assertEqual(
                    {package["version"] for package in chacha},
                    versions,
                )
                self.assertEqual(len(chacha), len(versions))
                for package in chacha:
                    self.assertEqual(
                        package["checksum"], CHACHA_CHECKSUMS[package["version"]]
                    )
                cipher = next(
                    package
                    for package in packages
                    if package["name"] == "cipher" and package["version"] == "0.5.3"
                )
                self.assertEqual(cipher["checksum"], CIPHER_CHECKSUM)
                self.assertIn("zeroize", cipher["dependencies"])

    def test_freestanding_builders_select_only_portable_crypto_backends(self):
        required = (
            'chacha20_backend="soft"',
            'poly1305_backend="soft"',
        )
        for relative in BUILDERS:
            with self.subTest(builder=relative):
                text = (ROOT / relative).read_text(encoding="utf-8")
                for selector in required:
                    self.assertIn(selector, text)
                self.assertNotIn("chacha20_force_soft", text)
                self.assertNotIn("poly1305_force_soft", text)

    def test_poly1305_selector_is_declared_and_required_for_none(self):
        manifest = (ROOT / "services/keyring/Cargo.toml").read_text(encoding="utf-8")
        source = (ROOT / "services/keyring/src/lib.rs").read_text(encoding="utf-8")
        self.assertIn('cfg(poly1305_backend, values("soft"))', manifest)
        self.assertIn(
            'all(target_os = "none", not(poly1305_backend = "soft"))', source
        )
        self.assertIn("Key Service AEAD requires", source)


if __name__ == "__main__":
    unittest.main()
