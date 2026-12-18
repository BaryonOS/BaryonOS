"""Orbital Design Integrity Gate: synthetic trees only, plus the real tree against its baseline."""
from pathlib import Path
import hashlib
import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_orbital_integrity as gate

LEGACY = ":root { --accent: #0A5E55; --bg: #F4F5F1; --shared: #101010; }"
CANON = '{"color": {"bg": "#101010", "accent": "#6C7BFF"}}'


def tree(files):
    files = {gate.LEGACY_SOURCE: LEGACY, gate.CANONICAL_SOURCE: CANON, **files}
    return sorted(files), files.__getitem__


class Scan(unittest.TestCase):
    def found(self, files):
        paths, read = tree(files)
        return gate.scan(paths, read)

    def test_each_rule_finds_its_legacy_marker(self):
        found = self.found({
            "ui/native/src/design.rs": 'include_str!("../../prototype/tokens.css")',
            "ui/design/x.svg": '<rect fill="#0a5e55"/><text font-family="Segoe UI">',
            "ui/graphics/src/theme.rs": "pub const A: u32 = 0xf4f5f1; const B: u32 = 0xff_0a_5e_55;",
            "crates/ui-core/src/lib.rs": "Color::new(0xF4, 0xF5, 0xF1); Color::new(0x10, 0x10, 0x10)",
            "sdk/examples/app/src/lib.rs": "let p = theme::MATERIAAL; let h = theme::HIGH_CONTRAST; NOS_MATERIAAL_ELF",
            "sdk/examples/app/src/render.rs": "const BG: u32 = 0x0020_2020; const M: u32 = 0xff00_ff00;",
            "sdk/examples/app/Cargo.toml": 'g = { path = "../../../ui/graphics" }\n',
            "sdk/examples/ok/Cargo.toml": 'g = { path = "../../../ui/graphics", features = ["inter-atlas"] }\n',
        })
        self.assertEqual(found["prototype-consumer"], {"ui/native/src/design.rs": 1})
        self.assertEqual(found["legacy-palette"],
                         {"ui/design/x.svg": 1, "ui/graphics/src/theme.rs": 2, "crates/ui-core/src/lib.rs": 1})
        self.assertEqual(found["legacy-symbol"], {"sdk/examples/app/src/lib.rs": 2})
        self.assertEqual(found["font-fallback"], {"sdk/examples/app/Cargo.toml": 1})
        self.assertEqual(found["legacy-font"], {"ui/design/x.svg": 1})
        self.assertEqual(found["native-colour"], {"ui/graphics/src/theme.rs": 2, "sdk/examples/app/src/render.rs": 2})

    def test_shared_canonical_colours_records_and_generated_tokens_are_not_findings(self):
        found = self.found({
            "ui/graphics/src/tokens.rs": "pub const BG: u32 = 0x101010; // Segoe",
            "ui/design/system/tokens.css": "font-family: Segoe UI; color: #101010",
            "ui/prototype/app.js": "#0A5E55 Segoe ../prototype/tokens.css",
            "docs/design/old.md": "#0A5E55 Segoe",
            "ui/native/verification/archive-1/checks.json": "ui/prototype/tokens.css",
            "ui/graphics/src/orbit.rs": "let c = #101010; let n = 0x12_345; let tag = MATERIAAL_FEATURES; serial(b\"MATERIAAL:FAIL:\");",
        })
        self.assertEqual(found, {})


class Ratchet(unittest.TestCase):
    BASE = {"native-colour": {"a.rs": 3}, "legacy-font": {"b.svg": 1}}

    def test_equal_counts_pass(self):
        self.assertEqual(gate.compare({"native-colour": {"a.rs": 3}, "legacy-font": {"b.svg": 1}}, self.BASE), [])

    def test_a_new_file_or_a_higher_count_fails(self):
        errors = gate.compare({"native-colour": {"a.rs": 4, "c.rs": 1}, "legacy-font": {"b.svg": 1}}, self.BASE)
        self.assertEqual(len(errors), 2)
        self.assertTrue(all("baseline allows" in e for e in errors))

    def test_a_lower_count_fails_until_recorded_so_removed_legacy_cannot_return(self):
        found = {"native-colour": {"a.rs": 1}}
        self.assertEqual(len(gate.compare(found, self.BASE)), 2)
        lowered = gate.lowered(found, self.BASE)
        self.assertEqual(lowered, {"native-colour": {"a.rs": 1}})
        self.assertEqual(gate.compare(found, lowered), [])

    def test_update_never_raises_an_entry(self):
        self.assertEqual(gate.lowered({"native-colour": {"a.rs": 9, "new.rs": 2}}, self.BASE),
                         {"native-colour": {"a.rs": 3}})


class Release(unittest.TestCase):
    """--release-manifest: synthetic manifests and cargo dep-info, bound by SHA-256."""
    RAW = str(gate.ROOT / "sdk/examples/calculator/src/../../../../ui/native/src/../../prototype/tokens.css")

    def image(self, inputs, profile="native-window-session-net", bytes_on_disk=None):
        target = Path(self.enterContext(tempfile.TemporaryDirectory()))
        elves = {"loader": ("x86_64-unknown-uefi", "os-loader.efi", [str(gate.ROOT / "boot/loader/src/main.rs")]),
                 "kernel": ("x86_64-unknown-none", "os-kernel", [str(gate.ROOT / "kernel/src/main.rs")]),
                 **{name: (f"materiaal-x/x86_64-unknown-none", name, deps) for name, deps in inputs.items()}}
        manifest = {"schema_version": 1, "kernel_feature": profile, "materiaal": {"apps": []}}
        for name, (triple, output, deps) in elves.items():
            release = target / triple / "release"
            release.mkdir(parents=True, exist_ok=True)
            data = name.encode()
            (release / output).write_bytes(data if bytes_on_disk is None else bytes_on_disk)
            (release / output.removesuffix(".efi")).with_suffix(".d").write_text(
                f"{release / output}: {' '.join(deps)}\n", encoding="utf-8")
            record = {"sha256": hashlib.sha256(data).hexdigest()}
            if name in ("loader", "kernel"):
                manifest[name] = record
            else:
                manifest["materiaal"]["apps"].append({"name": name, **record})
        path = target / "manifest.json"
        path.write_text(json.dumps(manifest), encoding="utf-8")
        return path, target

    def test_a_legacy_input_is_found_through_an_unnormalised_dep_info_path(self):
        found = gate.release_scan(*self.image({"calculator-app": [self.RAW, str(gate.ROOT / "ui/graphics/src/lib.rs")]}))
        self.assertEqual(found, {"calculator-app": {"ui/prototype/tokens.css": 1}})
        self.assertEqual(len(gate.compare(found, {})), 1)  # not in the baseline: a reintroduction
        self.assertEqual(len(gate.compare({}, found)), 1)  # removed but still allowed: a stale baseline

    def test_a_new_legacy_input_fails_against_the_real_baseline(self):
        manifest, target = self.image({"materiaal-app": [self.RAW, str(gate.ROOT / "sdk/examples/compositor/src/lib.rs")]})
        with redirect_stdout(io.StringIO()) as out:
            self.assertEqual(gate.main(["--release-manifest", str(manifest), "--target-dir", str(target)]), 1)
        self.assertIn("materiaal-app: sdk/examples/compositor/src/lib.rs: 1 found, baseline allows 0", out.getvalue())

    def test_dep_info_parsing_unescapes_spaces_and_drops_paths_outside_the_repository(self):
        depinfo = Path(self.enterContext(tempfile.TemporaryDirectory())) / "a.d"
        depinfo.write_text(f"/out/a: {gate.ROOT}/ui/design/concepts/x\\ y.html /registry/serde/lib.rs\n"
                           f"{gate.ROOT}/kernel/src/lib.rs:\n", encoding="utf-8")
        self.assertEqual(gate.dep_inputs(depinfo), {"ui/design/concepts/x y.html"})

    def test_an_elf_without_bound_dep_info_fails_closed(self):
        with self.assertRaisesRegex(ValueError, "no cargo dep-info"):
            gate.release_scan(*self.image({"calculator-app": [self.RAW]}, bytes_on_disk=b"rebuilt"))

    def test_dep_info_from_another_checkout_fails_closed(self):
        with self.assertRaisesRegex(ValueError, "no file of this checkout"):
            gate.release_scan(*self.image({"calculator-app": ["/elsewhere/ui/prototype/tokens.css"]}))

    def test_a_test_only_profile_is_refused_not_judged(self):
        with self.assertRaisesRegex(ValueError, "not a product image"):
            gate.release_scan(*self.image({"calculator-app": []}, profile="native-system-materiaal"))


class RealTree(unittest.TestCase):
    def test_the_tree_matches_its_baseline(self):
        self.assertEqual(gate.main([]), 0)


if __name__ == "__main__":
    unittest.main()
