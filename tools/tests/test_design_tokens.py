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

PINNED_SHA256 = "d4198e2202f6585c6a2bd01c5296392e10f5e298d3140f75eb218f345ebe2231"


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
        self.assertIn("    pub const ELEV_WINDOW: &[super::Shadow] = &[];", text)  # contrast: none
        self.assertNotIn("--elev-window", text.split("Skipped:", 1)[-1])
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


    def component(self, source, name):
        return next(item for item in source["components"]["items"] if item["name"] == name)

    def test_type_roles_and_fonts_reach_native_tokens(self):
        text = gen.render_rust(self.source)
        self.assertIn("pub const SPACE_1: u32 = 4;", text)
        self.assertIn("pub const TYPE_BODY_SIZE: u32 = 15;", text)
        self.assertIn("pub const TYPE_BODY_STRONG_WEIGHT: u32 = 600;", text)
        self.assertIn("pub const FONT_WEIGHT_REGULAR: u32 = 400;", text)
        self.assertIn('pub const FONT_FAMILY_UI: &[&str] = &["Inter", "system-ui", "sans-serif"];', text)
        self.assertIn('pub const FONT_NUMERIC_DIGITS: &str = "tabular-nums";', text)
        self.assertIn("pub const RADIUS_ROUND_PERCENT: u32 = 50;", text)

    def test_font_tokens_that_are_not_a_font_stack_fall_through_and_escapes_fail_closed(self):
        self.assertIsNone(gen.font_items("--font-size-x", "14px"))
        self.assertIsNone(gen.font_items("--font-leading-x", "1.5"))
        self.assertEqual(gen.font_items("--font-family-x", '"Inter", sans-serif'), ["Inter", "sans-serif"])
        source = copy.deepcopy(self.source)
        root = source["base_css"]
        index = next(i for i, line in enumerate(root) if "--font-weight-regular:" in line)
        root.insert(index + 1, "  --font-size-probe: 14px;")
        self.assertIn("pub const FONT_SIZE_PROBE: u32 = 14;", gen.render_rust(source))
        with self.assertRaises(gen.SourceError):
            gen.font_items("--font-family-x", '"In\\"ter", sans-serif')

    def test_motion_durations_easings_and_reduced_motion_are_derived(self):
        text = gen.render_rust(self.source)
        self.assertIn("pub const MOTION_DURATION_FAST_MS: u32 = 140;", text)
        self.assertIn("pub const MOTION_EASE_ORBITAL_OUT: [u16; 4] = [160, 840, 240, 1000];", text)
        self.assertIn("pub const MOTION_EASE_IN_OUT: [u16; 4] = [420, 0, 580, 1000];", text)  # CSS keyword
        reduced = text.split("pub mod motion_reduce {", 1)[1].split("\n}", 1)[0]
        durations = [n for n in gen.base_blocks("\n".join(self.source["base_css"]))[":root"]
                     if n.startswith(gen.MOTION_PREFIX)]
        self.assertEqual(reduced.count(": u32 = 0;"), len(durations))
        source = copy.deepcopy(self.source)
        root = source["base_css"]
        index = next(i for i, line in enumerate(root) if "--motion-duration-fast:" in line)
        root[index] = root[index].replace("140ms", "150ms")
        changed = gen.render_rust(source)
        self.assertIn("pub const MOTION_DURATION_FAST_MS: u32 = 150;", changed)
        self.assertIn("    pub const MOTION_DURATION_FAST_MS: u32 = 0;", changed)
        with self.assertRaises(gen.SourceError):
            gen.bezier("--motion-ease-x", "cubic-bezier(.1234, 0, 1, 1)")  # not exact thousandths
        with self.assertRaises(gen.SourceError):
            gen.bezier("--motion-ease-x", "cubic-bezier(.2, -.5, .2, 1)")  # negative

    def test_elevation_layers_parse_and_unparsed_shadows_fail_closed(self):
        layers = gen.shadows("--elev-window", "22px 36px 64px rgba(0,0,0,.58),6px 12px 28px rgba(0,0,0,.42)")
        self.assertEqual([dict(layer)["x"] for layer in layers], ["22", "6"])
        self.assertEqual(dict(layers[0])["color"], "0x94000000")
        inset = gen.shadows("--elev-orbit", "0 1px 0 rgba(255,255,255,.9) inset")
        self.assertEqual(dict(inset[0]), {"x": "0", "y": "1", "blur": "0", "spread": "0",
                                          "color": "0xE6FFFFFF", "inset": "true"})
        self.assertEqual(dict(gen.shadows("--elev-inspector", "-14px 18px 40px #000")[0])["x"], "-14")
        self.assertEqual(gen.shadows("--elev-plate", "none"), [])
        with self.assertRaises(gen.SourceError):
            gen.shadows("--elev-window", "var(--elev-neutral-window)")
        text = gen.render_rust(self.source)
        self.assertIn("    pub const ELEV_PLATE: &[super::Shadow] = &[super::Shadow {", text)

    def test_component_geometry_is_emitted_and_validated(self):
        text = gen.render_rust(self.source)
        self.assertIn("    pub mod button {\n        pub const HEIGHT: u32 = 36;", text)
        self.assertIn("        pub const RADIUS: u32 = super::super::RADIUS_CONTROL;", text)
        self.assertIn("    pub mod orbit {\n        pub const HEIGHT: u32 = 64;", text)
        # One control height: the board's button and field equal --space-control-height.
        self.assertIn("pub const SPACE_CONTROL_HEIGHT: u32 = 36;", text)
        for name in ("button", "field"):
            self.assertEqual(self.component(self.source, name)["geometry"]["height"], 36)
        self.assertIn("pub const CAPTION_BUTTON_HEIGHT: u32 = 32;", text)
        source = copy.deepcopy(self.source)
        self.component(source, "button")["geometry"]["radius"]["px"] = 12
        self.assert_rejected(source, "does not equal :root --radius-control")
        source = copy.deepcopy(self.source)
        self.component(source, "row")["geometry"]["height"] = "44px"
        self.assert_rejected(source, "is not a px length")
        source = copy.deepcopy(self.source)
        self.component(source, "row")["board"] = ""
        self.assert_rejected(source, "must cite a board selector")
        source = copy.deepcopy(self.source)
        self.component(source, "field")["geometry"]["height"] = 40
        self.assertNotEqual(gen.render_rust(source), gen.RUST_OUTPUT.read_text(encoding="utf-8"))


    def component(self, source, name):
        return next(item for item in source["components"]["items"] if item["name"] == name)

    def test_type_roles_and_fonts_reach_native_tokens(self):
        text = gen.render_rust(self.source)
        self.assertIn("pub const SPACE_1: u32 = 4;", text)
        self.assertIn("pub const TYPE_BODY_SIZE: u32 = 15;", text)
        self.assertIn("pub const TYPE_BODY_STRONG_WEIGHT: u32 = 600;", text)
        self.assertIn("pub const FONT_WEIGHT_REGULAR: u32 = 400;", text)
        self.assertIn('pub const FONT_FAMILY_UI: &[&str] = &["Inter", "system-ui", "sans-serif"];', text)
        self.assertIn('pub const FONT_NUMERIC_DIGITS: &str = "tabular-nums";', text)
        self.assertIn("pub const RADIUS_ROUND_PERCENT: u32 = 50;", text)

    def test_font_tokens_that_are_not_a_font_stack_fall_through_and_escapes_fail_closed(self):
        self.assertIsNone(gen.font_items("--font-size-x", "14px"))
        self.assertIsNone(gen.font_items("--font-leading-x", "1.5"))
        self.assertEqual(gen.font_items("--font-family-x", '"Inter", sans-serif'), ["Inter", "sans-serif"])
        source = copy.deepcopy(self.source)
        root = source["base_css"]
        index = next(i for i, line in enumerate(root) if "--font-weight-regular:" in line)
        root.insert(index + 1, "  --font-size-probe: 14px;")
        self.assertIn("pub const FONT_SIZE_PROBE: u32 = 14;", gen.render_rust(source))
        with self.assertRaises(gen.SourceError):
            gen.font_items("--font-family-x", '"In\\"ter", sans-serif')

    def test_motion_durations_easings_and_reduced_motion_are_derived(self):
        text = gen.render_rust(self.source)
        self.assertIn("pub const MOTION_DURATION_FAST_MS: u32 = 140;", text)
        self.assertIn("pub const MOTION_EASE_ORBITAL_OUT: [u16; 4] = [160, 840, 240, 1000];", text)
        self.assertIn("pub const MOTION_EASE_IN_OUT: [u16; 4] = [420, 0, 580, 1000];", text)  # CSS keyword
        reduced = text.split("pub mod motion_reduce {", 1)[1].split("\n}", 1)[0]
        durations = [n for n in gen.base_blocks("\n".join(self.source["base_css"]))[":root"]
                     if n.startswith(gen.MOTION_PREFIX)]
        self.assertEqual(reduced.count(": u32 = 0;"), len(durations))
        source = copy.deepcopy(self.source)
        root = source["base_css"]
        index = next(i for i, line in enumerate(root) if "--motion-duration-fast:" in line)
        root[index] = root[index].replace("140ms", "150ms")
        changed = gen.render_rust(source)
        self.assertIn("pub const MOTION_DURATION_FAST_MS: u32 = 150;", changed)
        self.assertIn("    pub const MOTION_DURATION_FAST_MS: u32 = 0;", changed)
        with self.assertRaises(gen.SourceError):
            gen.bezier("--motion-ease-x", "cubic-bezier(.1234, 0, 1, 1)")  # not exact thousandths
        with self.assertRaises(gen.SourceError):
            gen.bezier("--motion-ease-x", "cubic-bezier(.2, -.5, .2, 1)")  # negative

    def test_elevation_layers_parse_and_unparsed_shadows_fail_closed(self):
        layers = gen.shadows("--elev-window", "22px 36px 64px rgba(0,0,0,.58),6px 12px 28px rgba(0,0,0,.42)")
        self.assertEqual([dict(layer)["x"] for layer in layers], ["22", "6"])
        self.assertEqual(dict(layers[0])["color"], "0x94000000")
        inset = gen.shadows("--elev-orbit", "0 1px 0 rgba(255,255,255,.9) inset")
        self.assertEqual(dict(inset[0]), {"x": "0", "y": "1", "blur": "0", "spread": "0",
                                          "color": "0xE6FFFFFF", "inset": "true"})
        self.assertEqual(dict(gen.shadows("--elev-inspector", "-14px 18px 40px #000")[0])["x"], "-14")
        self.assertEqual(gen.shadows("--elev-plate", "none"), [])
        with self.assertRaises(gen.SourceError):
            gen.shadows("--elev-window", "var(--elev-neutral-window)")
        text = gen.render_rust(self.source)
        self.assertIn("    pub const ELEV_PLATE: &[super::Shadow] = &[super::Shadow {", text)

    def test_component_geometry_is_emitted_and_validated(self):
        text = gen.render_rust(self.source)
        self.assertIn("    pub mod button {\n        pub const HEIGHT: u32 = 36;", text)
        self.assertIn("        pub const RADIUS: u32 = super::super::RADIUS_CONTROL;", text)
        self.assertIn("    pub mod orbit {\n        pub const HEIGHT: u32 = 64;", text)
        # One control height: the board's button and field equal --space-control-height.
        self.assertIn("pub const SPACE_CONTROL_HEIGHT: u32 = 36;", text)
        for name in ("button", "field"):
            self.assertEqual(self.component(self.source, name)["geometry"]["height"], 36)
        self.assertIn("pub const CAPTION_BUTTON_HEIGHT: u32 = 32;", text)
        source = copy.deepcopy(self.source)
        self.component(source, "button")["geometry"]["radius"]["px"] = 12
        self.assert_rejected(source, "does not equal :root --radius-control")
        source = copy.deepcopy(self.source)
        self.component(source, "row")["geometry"]["height"] = "44px"
        self.assert_rejected(source, "is not a px length")
        source = copy.deepcopy(self.source)
        self.component(source, "row")["board"] = ""
        self.assert_rejected(source, "must cite a board selector")
        source = copy.deepcopy(self.source)
        self.component(source, "field")["geometry"]["height"] = 40
        self.assertNotEqual(gen.render_rust(source), gen.RUST_OUTPUT.read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
