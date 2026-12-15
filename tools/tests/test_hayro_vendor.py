"""FR-A04: host-only integrity checks of the vendored Hayro sources; no render evidence."""
import hashlib
import importlib.util
import json
from pathlib import Path
import shutil
import tempfile
import tomllib
import unittest

BASE = Path(__file__).resolve().parents[2] / "services/pdf-render"
spec = importlib.util.spec_from_file_location("hayro_vendor", BASE / "verify_vendor.py")
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


def copy() -> tuple:
    directory = tempfile.TemporaryDirectory()
    base = Path(directory.name)
    shutil.copytree(BASE / "vendor", base / "vendor")
    return directory, base


class HayroVendor(unittest.TestCase):
    def test_vendored_tree_matches_the_ledger_and_patch(self):
        result = module.verify()
        self.assertEqual(result["upstream_commit"], "3edadef18b22fa36c9e836306beac99282fa1ff7")
        patch = (BASE / "vendor/upstream/fork.patch").read_bytes()
        self.assertEqual(bool(result["changed_files"]), bool(patch))

    def test_an_unrecorded_source_change_is_refused(self):
        directory, base = copy()
        with directory:
            source = base / "vendor/hayro-interpret-0.10.0/src/lib.rs"
            source.write_bytes(source.read_bytes() + b"\n")
            with self.assertRaisesRegex(ValueError, "source changed"):
                module.verify(base)

    def test_a_changed_archive_is_refused(self):
        directory, base = copy()
        with directory:
            archive = base / "vendor/upstream/hayro-0.10.0.crate"
            archive.write_bytes(archive.read_bytes() + b"\x00")
            with self.assertRaisesRegex(ValueError, "archive checksum mismatch"):
                module.verify(base)

    def test_an_added_file_is_refused(self):
        directory, base = copy()
        with directory:
            (base / "vendor/hayro-font-0.6.0/build.rs").write_text("fn main() {}\n")
            with self.assertRaisesRegex(ValueError, "file set changed"):
                module.verify(base)

    def test_the_patch_must_be_the_exact_source_delta(self):
        directory, base = copy()
        with directory:
            patch = base / "vendor/upstream/fork.patch"
            patch.write_bytes(patch.read_bytes() + b"\n")
            with self.assertRaisesRegex(ValueError, "fork patch checksum"):
                module.verify(base)
            ledger = base / "vendor/upstream/source-verification.json"
            proof = json.loads(ledger.read_text())
            proof["fork_patch_sha256"] = hashlib.sha256(patch.read_bytes()).hexdigest()
            ledger.write_text(json.dumps(proof))
            with self.assertRaisesRegex(ValueError, "exact source delta"):
                module.verify(base)

    def test_record_captures_a_deliberate_change_but_not_an_added_file(self):
        directory, base = copy()
        with directory:
            source = base / "vendor/hayro-font-0.6.0/src/lib.rs"
            source.write_bytes(source.read_bytes() + b"// fork\n")
            result = module.record(base)
            self.assertIn("hayro-font-0.6.0/src/lib.rs", result["changed_files"])
            self.assertIn(b"+// fork", (base / "vendor/upstream/fork.patch").read_bytes())
            (base / "vendor/hayro-font-0.6.0/build.rs").write_text("fn main() {}\n")
            with self.assertRaisesRegex(ValueError, "file set changed"):
                module.record(base)

    def test_record_does_not_launder_a_changed_archive(self):
        directory, base = copy()
        with directory:
            archive = base / "vendor/upstream/hayro-0.10.0.crate"
            archive.write_bytes(archive.read_bytes() + b"\x00")
            with self.assertRaisesRegex(ValueError, "archive checksum mismatch"):
                module.record(base)

    def test_hayro_syntax_is_requested_without_std_and_unsafe(self):
        # B C1: Cargo features are additive, so only the fork can drop them.
        for crate in ("hayro-interpret-0.10.0", "hayro-font-0.6.0"):
            manifest = (BASE / "vendor" / crate / "Cargo.toml").read_text()
            section = manifest.split("[dependencies.hayro-syntax]")[1].split("\n[")[0]
            self.assertNotIn('"std"', section, crate)
            self.assertNotIn('"unsafe"', section, crate)
            self.assertIn("default-features = false", section, crate)

    def test_hayro_interpret_requests_std_and_moxcms_only_through_its_std_feature(self):
        # Fork commit 3: without `std`, neither hayro-font/std nor moxcms enters the graph.
        manifest = (BASE / "vendor/hayro-interpret-0.10.0/Cargo.toml").read_text()
        font = manifest.split("[dependencies.hayro-font]")[1].split("\n[")[0]
        self.assertNotIn('"std"', font)
        self.assertIn("default-features = false", font)
        moxcms = manifest.split("[dependencies.moxcms]")[1].split("\n[")[0]
        self.assertIn("optional = true", moxcms)
        features = manifest.split("[features]")[1].split("\n[")[0]
        default = features.split("default = [")[1].split("]")[0]
        self.assertIn('"std"', default)
        std = features.split("std = [")[1].split("]")[0]
        self.assertIn('"dep:moxcms"', std)
        self.assertIn('"hayro-font/std"', std)

    def test_hayro_requests_std_and_pic_scale_only_through_its_std_feature(self):
        # Fork commit 4: without `std`, neither pic-scale nor a std or png feature enters the graph.
        manifest = (BASE / "vendor/hayro-0.10.0/Cargo.toml").read_text()
        for dependency in ("hayro-interpret", "vello_cpu", "ab_glyph_rasterizer", "fearless_simd"):
            section = manifest.split(f"[dependencies.{dependency}]")[1].split("\n[")[0]
            self.assertNotIn('"std"', section, dependency)
            self.assertNotIn('"png"', section, dependency)
            self.assertIn("default-features = false", section, dependency)
        pic_scale = manifest.split("[dependencies.pic-scale]")[1].split("\n[")[0]
        self.assertIn("optional = true", pic_scale)
        features = manifest.split("[features]")[1].split("\n[")[0]
        self.assertIn('"std"', features.split("default = [")[1].split("]")[0])
        std = features.split("std = [")[1].split("]")[0]
        for feature in ('"dep:pic-scale"', '"hayro-interpret/std"', '"vello_cpu/std"', '"vello_cpu/png"'):
            self.assertIn(feature, std)


    def test_the_consumer_lockfile_takes_hayro_only_from_the_fork(self):
        # B condition C2: no hayro crate may come from a registry.
        lock = tomllib.loads((BASE / "Cargo.lock").read_text())
        packages = {package["name"]: package for package in lock["package"]}
        for name in ("hayro", "hayro-interpret", "hayro-font", "hayro-syntax"):
            self.assertIn(name, packages)
            self.assertNotIn("source", packages[name], name)
        for name in ("pic-scale", "pxfm", "moxcms", "png", "rayon", "zlib-rs", "memchr"):
            self.assertNotIn(name, packages, name)
        manifest = tomllib.loads((BASE / "Cargo.toml").read_text())
        self.assertIs(manifest["dependencies"]["hayro"]["default-features"], False)
        self.assertEqual(
            {name: entry["path"] for name, entry in manifest["patch"]["crates-io"].items()},
            {
                "hayro": "vendor/hayro-0.10.0",
                "hayro-interpret": "vendor/hayro-interpret-0.10.0",
                "hayro-font": "vendor/hayro-font-0.6.0",
                "hayro-syntax": "vendor/hayro-syntax-0.10.0",
            },
        )

    def test_the_consumer_turns_off_every_simd_dispatch_on_the_soft_float_target(self):
        # B condition C3: fearless_simd must not reach an SSE path on x86_64-unknown-none.
        config = tomllib.loads((BASE / ".cargo/config.toml").read_text())
        flags = config["target"]["x86_64-unknown-none"]["rustflags"]
        for level in ("sse2", "sse4_2", "avx2", "avx512"):
            self.assertIn(f"disable_dispatch_{level}", flags)


if __name__ == "__main__":
    unittest.main()
