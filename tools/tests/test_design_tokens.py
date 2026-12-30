"""Design-token generator regressions (O-P1): tokens.css and the native tokens.rs are
reproducible from tracked source."""
import copy
import hashlib
import re
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import gen_design_tokens as gen

# The four pins moved on 22 December 2026 with the motion block only (ADR-MOTION-PROFILES-20261222):
# Reduced fades for at most 140 ms instead of 0 ms, and None is new. No other declaration changed.
PINNED_SHA256 = "1612ddbd18569061c6812c231c7130b87847be130e6747d3df1ef2caf281d33f"


HORIZON_SHA256 = "9f6cec5d4f323718e77da9feb4c26a7062c769e852f122ede618cce310c8fdaa"
ENTRY_SHA256 = "4847cf644b0c825dcccd7110310976a9c9c19e62795fe545d4a5f6d4c631df70"
KEYBOARD_SHA256 = "d0ef2ee78a0bb2abdcc0b3b59cdb23da68e3cb2e3be2bd0737b609733f519c97"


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
        # Check the complete sheet before projecting each earlier release.
        self.assertEqual(hashlib.sha256(text.encode("utf-8")).hexdigest(), KEYBOARD_SHA256)
        entry = "".join(line for line in text.splitlines(keepends=True)
                        if not line.startswith("  --horizon-keys-"))
        self.assertEqual(hashlib.sha256(entry.encode("utf-8")).hexdigest(), ENTRY_SHA256)
        horizon = "".join(line for line in entry.splitlines(keepends=True)
                          if not line.startswith("  --horizon-entry-"))
        self.assertEqual(hashlib.sha256(horizon.encode("utf-8")).hexdigest(), HORIZON_SHA256)
        # Horizon adds roles. Every pre-existing declaration stays byte-identical.
        previous = "".join(line for line in text.splitlines(keepends=True)
                           if not line.startswith(("  --horizon-", "  /* Orbital v2 Horizon 1.2 ·")))
        self.assertEqual(hashlib.sha256(previous.encode("utf-8")).hexdigest(), PINNED_SHA256)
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

    def test_reduced_motion_fades_and_none_is_at_once(self):
        text = gen.render(copy.deepcopy(self.source))
        reduce = next(line for line in text.splitlines() if line.startswith('[data-motion="reduce"]'))
        none = next(line for line in text.splitlines() if line.startswith('[data-motion="none"]'))
        # Reduced: an opacity fade of at most 140 ms, a loop rests, and nothing moves.
        for name in ("fast", "selection", "base", "ask", "focus", "slow"):
            self.assertIn(f"--motion-duration-{name}: 140ms;", reduce)
        for name in ("boot", "loader", "halo", "loader-pulse", "stagger"):
            self.assertIn(f"--motion-duration-{name}: 0ms;", reduce)
        self.assertIn("--motion-move: 0;", reduce)
        self.assertNotRegex(reduce.replace("140ms", ""), r"[1-9]\d*ms")
        self.assertNotRegex(none, r"[1-9]\d*ms")
        self.assertIn("--motion-move: 0;", none)
        self.assertIn(':root:not([data-motion="full"]):not([data-motion="none"]) { --motion-duration-fast: 140ms;', text)
        rust = gen.render_rust(copy.deepcopy(self.source))
        self.assertIn("pub mod motion_reduce {\n    pub const MOTION_DURATION_FAST_MS: u32 = 140;", rust)
        self.assertIn("pub mod motion_none {\n    pub const MOTION_DURATION_FAST_MS: u32 = 0;", rust)

    def test_reduced_fade_has_a_ceiling_and_bad_values_are_rejected(self):
        source = copy.deepcopy(self.source)
        source["motion"]["reduce_fade"] = "100ms"
        reduce = next(line for line in gen.render(source).splitlines() if line.startswith('[data-motion="reduce"]'))
        self.assertIn("--motion-duration-fast: 100ms;", reduce)
        self.assertIn("--motion-duration-slow: 100ms;", reduce)
        source["motion"]["reduce_fade"] = "141ms"  # the owner decision allows 140 ms at most
        self.assert_rejected(source, "reduce_fade")
        source["motion"]["reduce_fade"] = "fast"
        self.assert_rejected(source, "reduce_fade")
        source = copy.deepcopy(self.source)
        source["motion"]["reduce_still"] = ["invented"]
        self.assert_rejected(source, "unknown duration invented")

    def test_components_keep_the_three_motion_profiles(self):
        """Acceptance at source level (DESIGN-SYSTEM section 12): under Reduced nothing moves and no loop runs."""
        css = (gen.ROOT / "ui/design/system/components.css").read_text(encoding="utf-8")
        timed = set(re.findall(r"([\w-]+) (?:calc\()?var\(--motion-duration-", css))
        # Only opacity may take a motion time bare: under Reduced nothing else has a transition (ADR-MOTION-PROFILES-20261222, item 2).
        bare = set(re.findall(r"([\w-]+) var\(--motion-duration-", css)) - {"ds-halo", "ds-orbit", "ds-rise", "ds-spin", "ds-sweep"}
        self.assertEqual(bare, {"opacity"})
        self.assertEqual(timed - bare, {"background-color", "border-color", "transform", "width",
                                        "ds-halo", "ds-orbit", "ds-rise", "ds-spin", "ds-sweep"})
        for moving in ("background-color", "border-color", "transform", "width"):
            self.assertIn(f"{moving} calc(var(--motion-duration-", css)
        # Every animated component is named in the Reduced and None rules.
        animated = {m[1] for m in re.finditer(r"(\.ds-[\w-]+)(?:\[[^\]]*\])?(?:::before)? \{[^{}]*animation: ds-", css)}
        self.assertEqual(animated, {".ds-spinner", ".ds-node", ".ds-ask", ".ds-menu", ".ds-toast", ".ds-dialog",
                                    ".ds-progress-bar", ".ds-empty-sat"})
        rules = [line for line in css.splitlines() if line.lstrip().startswith(("[data-motion=", ":is(.ds-"))]
        reduce = " ".join(line for line in rules if 'data-motion="none"' not in line)
        none = " ".join(line for line in rules if 'data-motion="none"' in line)
        for name in animated:
            self.assertIn(name, reduce)
            self.assertIn(name, none)
        self.assertIn("@keyframes ds-fade { from { opacity: 0; } }", css)
        self.assertNotIn("ds-fade !important", css)  # the contrast theme must still be able to remove the fade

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

    def test_brand_colours_form_a_separate_group_per_theme_and_match_the_brand_mark(self):
        text = gen.render_rust(self.source)
        blocks = gen.validate(self.source)
        for theme, selector in gen.THEME_SELECTORS.items():
            module = text.split(f"pub mod {theme} {{", 1)[1].split("\n}\n", 1)[0]
            semantic, brand = module.split("    pub mod brand {", 1)
            self.assertNotIn("BRAND", semantic)  # no flat brand names beside the semantic roles
            red = gen.argb(blocks[selector]["--brand-node-red"].strip())
            self.assertIn(f"        pub const NODE_RED: u32 = 0x{red:08X};", brand)
            self.assertNotIn("PLACE_", brand.split("    }", 1)[0])
        # The tokens are the mark's own colours: the generated SVGs and the token source agree.
        brand = {theme: {v.upper() for n, v in blocks[sel].items() if n.startswith(gen.BRAND_PREFIX)}
                 for theme, sel in gen.THEME_SELECTORS.items()}
        svg = gen.ROOT / "ui/design/brand"
        hexes = lambda name: {h.upper() for h in re.findall(r"#[0-9A-Fa-f]{6}", (svg / name).read_text())}
        self.assertEqual(brand["dark"], hexes("mark-primary.svg"))
        # mark-light.svg also holds its ground and an unused silver gradient; its bond is the ink.
        self.assertEqual(brand["light"], hexes("mark-light.svg") - {"#F3F5F8", "#F4F6F9", "#D7DCE3", "#A7B0BC"})

    def test_brand_gradient_keeps_its_paired_names_in_solid_themes(self):
        source = copy.deepcopy(self.source)
        css = source["base_css"]
        i = next(i for i, line in enumerate(css) if "--brand-node-red:" in line)
        css[i] = "  --brand-node-red: linear-gradient(180deg,#FF4A3D,#D9342A);"
        text = gen.render_rust(source)
        for theme in gen.THEME_SELECTORS:
            module = text.split(f"pub mod {theme} {{", 1)[1].split("\n}\n", 1)[0]
            brand = module.split("    pub mod brand {", 1)[1].split("    }", 1)[0]
            self.assertIn("pub const NODE_RED_START:", brand)
            self.assertIn("pub const NODE_RED_END:", brand)
            self.assertNotIn("pub const NODE_RED:", brand)

    def test_brand_override_outside_the_brand_module_keeps_the_prefix(self):
        source = copy.deepcopy(self.source)
        rule = self.first_rule(source, "contrast")
        rule["decls"][0].append(["--brand-node-red", "#FF4A3D"])
        self.assertIn("pub const BRAND_NODE_RED: u32 = 0xFFFF4A3D;", gen.render_rust(source))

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

    def test_website_themes_flow_from_the_sheet_without_changing_other_outputs(self):
        css = gen.SITE_OUTPUT.read_text(encoding="utf-8")
        self.assertEqual(gen.render_site(self.source, css), css)
        source = copy.deepcopy(self.source)
        act = source["website"]["light"]["--act"]
        ink = source["website"]["dark"]["--on-act"]
        source["website"]["light"]["--act"] = "#123456"
        source["website"]["dark"]["--on-act"] = "#abcdef"
        changed = gen.render_site(source, css)
        before, start, light = css.partition(gen.SITE_BLOCKS["light"][0])
        expected = before + start + light.replace(f"--act: {act}", "--act: #123456", 1)
        self.assertEqual(changed, expected.replace(f"--on-act: {ink}", "--on-act: #abcdef", 1))
        self.assertEqual(gen.render(source), gen.render(self.source))
        self.assertEqual(gen.render_rust(source), gen.render_rust(self.source))
        source["website"]["dark"]["--s1"] = "--horizon-bg"
        source["base_css"] = [s.replace("--horizon-bg: #11141D", "--horizon-bg: #123ABC")
                              for s in source["base_css"]]
        self.assertEqual(gen.render_site(source, changed), changed.replace("--s1: #121727", "--s1: #123abc"))

    def test_website_colour_block_accepts_blank_lines_and_comments(self):
        css = gen.SITE_OUTPUT.read_text(encoding="utf-8")
        for start, _ in gen.SITE_BLOCKS.values():
            spaced = css.replace(start, start + "\n  /* hand\n  note */\n\n", 1)
            self.assertNotEqual(spaced, css)
            self.assertEqual(gen.render_site(self.source, spaced), css)

    def test_website_rejects_bad_roles_colours_and_ambiguous_theme_boundaries(self):
        css = gen.SITE_OUTPUT.read_text(encoding="utf-8")
        for update in (
            lambda site: site.pop("dark"),
            lambda site: site["light"].pop("--act"),
            lambda site: site["light"].update({"--other": "#123456"}),
            lambda site: site["dark"].update({"--s1": "--unknown"}),
            lambda site: site["dark"].update({"--act": "#123456; color: red"}),
            lambda site: site["light"].update({"--on-act": "#ff000000"}),
            lambda site: site["dark"].update({"--hair": "#invalid!"}),
            lambda site: site["dark"].update({"--may": 42}),
        ):
            source = copy.deepcopy(self.source)
            update(source["website"])
            with self.assertRaises(gen.SourceError):
                gen.render_site(source, css)
        for broken in (css + css, css.replace("color-scheme: light;", ""),
                       css.replace("--s1:", "background: blue; --s1:")):
            with self.assertRaises(gen.SourceError):
                gen.render_site(self.source, broken)

    def test_website_drift_fails_check_and_regeneration_is_idempotent(self):
        expected = gen.SITE_OUTPUT.read_bytes()
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "site-4.css"
            path.write_bytes(expected.replace(b"--may: #fac585;", b"--may: #eeeeee;"))
            with mock.patch.object(gen, "SITE_OUTPUT", path):
                self.assertEqual(gen.main(["--check"]), 1)
                repaired = gen.render_site(self.source, path.read_text(encoding="utf-8"))
                self.assertEqual(repaired.encode(), expected)
                self.assertEqual(gen.render_site(self.source, repaired), repaired)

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
        self.assertEqual(reduced.count(": u32 = 140;"), 6)
        self.assertEqual(reduced.count(": u32 = 0;"), len(durations) - 6)
        none = text.split("pub mod motion_none {", 1)[1].split("\n}", 1)[0]
        self.assertEqual(none.count(": u32 = 0;"), len(durations))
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

    def test_dawn_board_colours_are_native_only_and_keep_their_alpha(self):
        rust = gen.render_rust(self.source)
        dawn = rust.split("    pub mod dawn {", 1)[1].split("    }", 1)[0]
        self.assertEqual(dict(re.findall(r"pub const (\w+): u32 = (\w+);", dawn)), {
            "WIDTH": "1440", "HEIGHT": "900",
            "SKY_TOP": "0xFFAFC4EC", "SKY_HIGH": "0xFFCEDBF3",
            "SKY_LOW": "0xFFE7EDF8", "SKY_BOTTOM": "0xFFF5F7FB",
            "HAZE": "0xE6FFFFFF", "WARM": "0x4DFF9E70", "BLUE": "0x3D408CFF",
            "GREEN": "0x2638C878", "AIR": "0x7378A0EB", "WHITE": "0xFFFFFFFF",
            "RED_BOND": "0x8CE0523F", "BLUE_BOND": "0x8C2D77E6", "GREEN_BOND": "0x801E9A57",
            "RED_GLOW": "0xB3FF8A70", "BLUE_GLOW": "0x994C93FF", "GREEN_GLOW": "0x8C3CC47D",
        })
        source = copy.deepcopy(self.source)
        self.component(source, "dawn")["colours"]["warm"] = "#abc"
        self.assertIn("pub const WARM: u32 = 0xFFAABBCC;", gen.render_rust(source))
        self.assertEqual(gen.render(source), gen.render(self.source))

    def test_dawn_rejects_missing_extra_colliding_or_invalid_colours(self):
        colours = self.component(self.source, "dawn")["colours"]
        missing = dict(colours)
        del missing["haze"]
        for value in (None, [], {}, missing, {**colours, "extra": "#fff"}):
            source = copy.deepcopy(self.source)
            self.component(source, "dawn")["colours"] = value
            self.assert_rejected(source, "colours")
        for value in (42, "1px", "var(--color-bg)", "rgba(0, 0, 0, 2)"):
            source = copy.deepcopy(self.source)
            self.component(source, "dawn")["colours"]["blue"] = value
            self.assert_rejected(source, "colour")
        source = copy.deepcopy(self.source)
        self.component(source, "dawn")["geometry"]["blue"] = 1
        self.assert_rejected(source, "colour")
        source = copy.deepcopy(self.source)
        self.component(source, "button")["colours"] = colours
        self.assert_rejected(source, "colours")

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
