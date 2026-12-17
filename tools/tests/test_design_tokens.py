"""Design-token generator regressions (O-P1): tokens.css and the native tokens.rs are
reproducible from tracked source."""
import copy
import hashlib
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import gen_design_tokens as gen

PINNED_SHA256 = "c4513523d43435c64691749d7d8b9771c3657fa8db9cdcb01835aa08fe96ee39"


class DesignTokenGenerator(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.source = gen.load()

    def first_rule(self, source, axis):
        for section in source["sections"]:
            for group in section["groups"]:
                for item in group:
                    if item.get("axis") == axis:
                        return item
        raise AssertionError(axis)

    def assert_rejected(self, source, fragment):
        with self.assertRaises(gen.SourceError) as caught:
            gen.render(source)
        self.assertIn(fragment, str(caught.exception))

    def test_generated_output_is_byte_identical_to_pinned_tokens_css(self):
        text = gen.render(self.source)
        self.assertEqual(text, gen.OUTPUT.read_text(encoding="utf-8"))
        self.assertEqual(hashlib.sha256(text.encode("utf-8")).hexdigest(), PINNED_SHA256)
        self.assertEqual(gen.main(["--check"]), 0)

    def test_device_mirror_and_reduced_motion_are_derived(self):
        source = copy.deepcopy(self.source)
        rule = self.first_rule(source, "contrast")
        rule["decls"][0][0][1] = "#FEFEFE"
        text = gen.render(source)
        self.assertEqual(text.count("--color-text: #FEFEFE;"), 2)
        root = source["base_css"]
        index = next(i for i, line in enumerate(root) if "--motion-duration-fast:" in line)
        root[index] = root[index].replace("140ms", "150ms")
        self.assertIn('[data-motion="full"] { --motion-duration-fast: 150ms;', gen.render(source))

    def test_unknown_token_in_axis_is_rejected(self):
        source = copy.deepcopy(self.source)
        self.first_rule(source, "stimulus")["decls"][0].append(["--color-invented", "#000"])
        self.assert_rejected(source, "unknown token --color-invented")

    def test_invalid_token_name_and_value_are_rejected(self):
        source = copy.deepcopy(self.source)
        self.first_rule(source, "targets")["decls"][0][0][0] = "--Space_Target"
        self.assert_rejected(source, "invalid token name")
        source = copy.deepcopy(self.source)
        self.first_rule(source, "targets")["decls"][0][0][1] = "1px} :root{--x:0"
        self.assert_rejected(source, "invalid value")

    def test_theme_token_sets_must_match(self):
        source = copy.deepcopy(self.source)
        index = next(i for i, line in enumerate(source["base_css"]) if line.startswith('[data-theme="light"] {'))
        while "--color-text:" not in source["base_css"][index]:
            index += 1
        del source["base_css"][index]
        self.assert_rejected(source, "base light: token set differs")

    def test_unknown_scope_and_orphan_device_mirror_are_rejected(self):
        source = copy.deepcopy(self.source)
        self.first_rule(source, "transparency")["scope"] = "sepia"
        self.assert_rejected(source, "unknown scope")
        source = copy.deepcopy(self.source)
        source["sections"][0]["groups"][0].insert(0, {"device": {"media": "(x)", "axis": "contrast", "value": "increased"}})
        self.assert_rejected(source, "no preceding rules")


    def test_native_rust_tokens_are_in_sync_and_drift_fails_check(self):
        text = gen.render_rust(self.source)
        self.assertEqual(text, gen.RUST_OUTPUT.read_text(encoding="utf-8"))
        self.assertIn("    pub const COLOR_BG: u32 = 0xFF070912;", text)
        self.assertIn("pub const RADIUS_WINDOW: u32 = 16;", text)
        with tempfile.TemporaryDirectory() as tmp:
            stale = Path(tmp) / "tokens.rs"
            stale.write_text(text.replace("0xFF070912", "0xFF070913"), encoding="utf-8")
            with mock.patch.object(gen, "RUST_OUTPUT", stale):
                self.assertEqual(gen.main(["--check"]), 1)

    def test_rust_colour_conversion_rounds_alpha_half_up_and_skips_non_colours(self):
        self.assertEqual(gen.argb("#000"), 0xFF000000)
        self.assertEqual(gen.argb("rgba(255,93,80,.5)"), 0x80FF5D50)  # 127.5 -> 128
        self.assertEqual(gen.argb("rgba(220,230,245,.085)"), 0x16DCE6F5)  # 21.675 -> 22
        self.assertEqual(gen.argb("transparent"), 0)
        self.assertIsNone(gen.argb("var(--material-launch-opaque)"))
        with self.assertRaises(gen.SourceError):
            gen.argb("rgba(256,0,0,1)")
        text = gen.render_rust(self.source)
        self.assertIn("    pub const COLOR_BUTTON_PRIMARY_BG_START: u32 = 0xFFF4F6FA;", text)
        self.assertIn("    pub const COLOR_BUTTON_PRIMARY_BG_END: u32 = 0xFFFFFFFF;", text)  # contrast solid
        self.assertNotIn("ELEV_WINDOW", text)
        self.assertIn("--elev-window,", text)
        self.assertIn("pub mod contrast_increased {", text)
        self.assertIn("pub mod transparency_opaque {", text)

    def test_svg_illustrations_take_every_colour_and_font_from_the_dark_theme(self):
        for path, template in gen.SVG_TEMPLATES.items():
            text = gen.render_svg(self.source, template.read_text(encoding="utf-8"))
            self.assertEqual(text, path.read_text(encoding="utf-8"))
            self.assertIn("ui/design/system/tokens.source.json", text)
            self.assertIn("fill: #EEF1F8;", text)  # --color-text, dark
            self.assertIn('stop-color="#F4F6FA"', text)  # gradient stop 0
            for legacy in ("prototype/tokens.css", "Segoe", "#0A5E55", "#F4F5F1", "{{"):
                self.assertNotIn(legacy, text)
        with self.assertRaises(gen.SourceError):
            gen.render_svg(self.source, "{{--color-invented}}")
        with self.assertRaises(gen.SourceError):
            gen.render_svg(self.source, "{{--color-text/0}}")
        with self.assertRaises(gen.SourceError):
            gen.render_svg(self.source, "{{--Color-text}}")


if __name__ == "__main__":
    unittest.main()
