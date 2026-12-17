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


class BrandColour(unittest.TestCase):
    """Brand identity colours stay on brand surfaces; semantic colours stay off them."""

    def found(self, files):
        paths, read = tree(files)
        return gate.scan(paths, read)

    def test_a_brand_token_outside_the_brand_surfaces_fails(self):
        found = self.found({
            "ui/native/src/shell.rs": "let c = tokens::dark::brand::NODE_RED;",
            "ui/design/system/components.css": ".ok { color: var(--brand-node-green); }",
            "ui/graphics/src/cursor_theme.rs": "BRAND_NODE_BLUE",  # exact paths: not cursor*
            "ui/design/brandx/a.svg": "var(--brand-bond-hi)",  # a directory entry is not a prefix match
            "ui/native/src/lock.rs": "use crate::tokens::light::brand as b;",  # an alias is still a brand use
        })
        self.assertEqual(found, {"brand-colour": {
            "ui/native/src/shell.rs": 1, "ui/design/system/components.css": 1,
            "ui/graphics/src/cursor_theme.rs": 1, "ui/design/brandx/a.svg": 1, "ui/native/src/lock.rs": 1}})
        self.assertEqual(len(gate.compare(found, {})), 5)

    def test_a_brand_token_on_a_brand_surface_or_in_the_generated_tokens_passes(self):
        self.assertEqual(self.found({
            "ui/graphics/src/cursor.rs": "use crate::tokens::dark::brand; let r = brand::NODE_RED;",
            "ui/graphics/src/cursor_geometry.rs": "// brand::BOND_HI",
            "ui/graphics/src/mark.rs": "brand::NODE_GREEN",
            "ui/design/cursor/generate_cursor.py": "fill = 'var(--brand-node-blue)'",
            "ui/design/brand/mark.svg": "var(--brand-bond-lo)",
            "ui/graphics/src/tokens.rs": "pub mod brand { pub const NODE_RED: u32 = 0; } PLACE_NAS",
            "ui/design/system/tokens.css": "--brand-node-red: x; --place-nas: y;",
        }), {})

    def test_a_place_token_where_a_brand_token_would_go_is_not_a_brand_finding(self):
        self.assertEqual(self.found({
            "ui/native/src/files.rs": "let c = tokens::dark::PLACE_NAS; let d = COLOR_SUCCESS;",
            "ui/design/system/components.css": ".nas { color: var(--place-nas); }",
        }), {})

    def test_a_semantic_token_on_a_brand_surface_fails_so_the_cursor_cannot_imply_place_or_status(self):
        found = self.found({
            "ui/graphics/src/cursor.rs": "let c = tokens::dark::PLACE_INTERNET; let s = COLOR_SUCCESS;",
            "ui/graphics/src/mark.rs": "STATUS_BUSY NETWORK_ACTIVE",
            "ui/design/cursor/a.svg": "var(--place-device) var(--color-danger) var(--network-line)",
            "ui/graphics/src/cursor_geometry.rs": "tokens::dark::MATERIAL_KERN_WARN_IC",
            "ui/design/brand/x.svg": "var(--material-kern-warn-line)",
        })
        self.assertEqual(found, {"brand-semantic": {
            "ui/graphics/src/cursor.rs": 2, "ui/graphics/src/mark.rs": 2, "ui/design/cursor/a.svg": 3,
            "ui/graphics/src/cursor_geometry.rs": 1, "ui/design/brand/x.svg": 1}})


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
