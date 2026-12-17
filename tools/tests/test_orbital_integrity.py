"""Orbital Design Integrity Gate: synthetic trees only, plus the real tree against its baseline."""
from pathlib import Path
import sys
import unittest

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


class RealTree(unittest.TestCase):
    def test_the_tree_matches_its_baseline(self):
        self.assertEqual(gate.main([]), 0)


if __name__ == "__main__":
    unittest.main()
