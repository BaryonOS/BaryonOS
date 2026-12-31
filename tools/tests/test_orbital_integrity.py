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

    def test_the_former_product_name_may_not_return_to_a_native_screen(self):
        old = "Nieuw" + " OS"  # joined here, because the gate also reads this file
        found = self.found({
            "kernel/src/m2/m3/desktop.rs": f'for byte in b"{old.lower()} werkt" {{}}',
            "tools/run_probe.py": f'TEXT = b"{old}"',
            "ui/prototype/app.js": old.replace(" ", "&nbsp;") + " " + old.replace(" ", "\u00a0"),
            "experiments/x/src/lib.rs": "//! for " + old.replace(" ", "\n//! "),
            "ui/native/tests/ok.rs": "use nieuw_os_graphics; // nieuw oscilloscoop, vernieuw os",
            "sdk/examples/app/verification/build.json": old,
            "services/pdf-render/vendor/x/lib.rs": old,
            "services/image-codec/fixtures/generate.py": old,
        })
        self.assertEqual(found, {"old-product-name": {
            "kernel/src/m2/m3/desktop.rs": 1, "tools/run_probe.py": 1, "ui/prototype/app.js": 2,
            "experiments/x/src/lib.rs": 1}})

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

    def test_prefixed_roles_and_imports_are_checked_without_matching_prose(self):
        found = self.found({
            "ui/native/src/home.rs": "HOME_BRAND_BLUE",
            "ui/native/src/imports.rs": "use crate::{ /* identity */ brand as b, x}; use brand as colours;",
            "ui/native/src/about.rs": "// We use brand as a visual identity.",
            "ui/graphics/src/mark.rs": "ALERT_STATUS_OK APP_PLACE_NAS P_NETWORK_ACTIVE",
            "ui/graphics/src/cursor.rs": "X_COLOR_DANGER X_MATERIAL_KERN_WARN_IC",
        })
        self.assertEqual(found, {
            "brand-colour": {"ui/native/src/home.rs": 1, "ui/native/src/imports.rs": 2},
            "brand-semantic": {"ui/graphics/src/mark.rs": 3, "ui/graphics/src/cursor.rs": 2},
        })

    def test_alias_prose_does_not_hide_a_real_import(self):
        found = self.found({
            "ui/native/src/about.rs": '// Same brand as before;\nlet copy = "brand as identity;";',
            "ui/native/src/group.rs": "use tokens::dark::{PLACE_NAS, brand as r#logo};",
            "ui/native/src/path.rs": "use tokens::light::brand /* identity */ as mark;",
            "ui/helpers.mjs": "import {brand as logo} from './tokens';",
            "ui/native/src/nested.rs": "use crate::tokens::dark::{/* outer /* note */ */ brand as b};",
            "ui/native/src/cast.rs": "let brand = 7u16; let data = [0, brand /* id */ as u8, 1];",
            "ui/native/src/comment.rs": '// use brand as b;\nlet note = "use brand as old;";',
        })
        self.assertEqual(found, {"brand-colour": {
            "ui/native/src/group.rs": 1, "ui/native/src/path.rs": 1, "ui/native/src/nested.rs": 1,
            "ui/helpers.mjs": 1}})

    def test_non_rust_aliases_require_an_import_or_reexport(self):
        found = self.found({
            "ui/imports.py": "import brand as logo\nfrom tokens import (brand as mark)\n",
            "ui/alias.mjs": "import x, {a, brand /* id */ as b} from 'm'; export {brand as c};",
            "ui/copy.txt": "Same brand as well, brand as u8;",
            "ui/notes.py": "# import brand as token\ntext = 'brand as mark;'",
            "ui/notes.js": "// import {brand as b} from 'm';\nlet name = 'brand as text;';",
        })
        self.assertEqual(found, {"brand-colour": {"ui/imports.py": 2, "ui/alias.mjs": 2}})

    def test_quotes_outside_a_binding_cannot_hide_a_brand_import(self):
        found = self.found({
            "ui/quote.mjs": "const apostrophe = /'/; import {brand as logo} from './tokens.js';",
            "ui/embed.html": """<p>Don't</p><script type="module">
                import {brand as logo} from './tokens.js';</script>""",
            "ui/example.html": "<pre>import {brand as logo} from './tokens.js';</pre>",
        })
        self.assertEqual(found, {"brand-colour": {"ui/quote.mjs": 1, "ui/embed.html": 1}})

    def test_inline_scripts_use_html_boundaries(self):
        binding = "import {brand as b} from 'm';"
        for end in ("</script\t\n bar>", "</SCRIPT/>", "</script>"):
            with self.subTest(end=end):
                opening = "<script data-x='>'>"
                self.assertEqual(self.found({"ui/file.html": f"{opening}{binding}{end}"}),
                                 {"brand-colour": {"ui/file.html": 1}})
                self.assertEqual(self.found({"ui/file.html": f"{opening}{end}<pre>{binding}</pre>"}), {})
                page = f"{opening}{end}<script>{binding}</script>"
                self.assertEqual(self.found({"ui/file.html": page}),
                                 {"brand-colour": {"ui/file.html": 1}})

        self.assertEqual(self.found({"ui/file.html": f"<!-- <script>{binding}</script> -->"}), {})

    def test_array_regexp_is_not_a_binding(self):
        prefix = "const r = [/import {brand as b}/];"
        self.assertEqual(self.found({"ui/file.mjs": prefix}), {})
        self.assertEqual(self.found({"ui/file.mjs": prefix + " import {brand as b} from 'm';"}),
                         {"brand-colour": {"ui/file.mjs": 1}})

    def test_regexp_literals_and_line_terminators_preserve_later_imports(self):
        for prefix in ("const re = /[/'a]/;", "const r = () => /'/;", "function r(){return /'/;}"):
            for end in ("\r", "\n", "\u2028", "\u2029"):
                with self.subTest(prefix=prefix, end=end):
                    statement = prefix + " import { // first" + end + "brand as b } from 'm';"
                    self.assertEqual(self.found({"ui/file.mjs": statement}),
                                     {"brand-colour": {"ui/file.mjs": 1}})

    def test_named_bindings_allow_trailing_line_comments(self):
        found = self.found({
            "ui/string.mjs": "import { 'x//y' as x, brand as b } from 'm';",
            "ui/source.js": """const copy = "import {brand as b} from 'm';";""",
            "ui/default.mjs": "import x // default\n, {brand as logo} from './tokens';",
            "ui/export.mjs": "export {brand as logo // {identity}\n} from './tokens';",
            "ui/line.mjs": "import { // first\n brand as logo } from './tokens';",
            "ui/multi.js": "export {x, // second\n brand as mark};",
            "ui/comment.js": "import {x, // brand as ignored,\n y} from './tokens';",
            "ui/url.js": "const url = 'https://example.invalid/x//y'; import {brand as b} from 'm';",
        })
        self.assertEqual(found, {"brand-colour": {
            "ui/string.mjs": 1, "ui/default.mjs": 1, "ui/export.mjs": 1,
            "ui/line.mjs": 1, "ui/multi.js": 1, "ui/url.js": 1}})

    def test_comments_are_whitespace_across_the_whole_binding(self):
        for prefix in (("import",), ("import", "x", ","), ("export",)):
            for gap in (" ", "/* } */", "// }\n", "/* id */ // }\n"):
                with self.subTest(prefix=prefix, gap=gap):
                    clause = gap.join((*prefix, "{", "brand", "as", "logo", "}", "from './tokens';"))
                    self.assertEqual(self.found({"ui/file.mjs": clause}),
                                     {"brand-colour": {"ui/file.mjs": 1}})

    def test_char_literals_and_precise_capture_are_not_imports(self):
        found = self.found({
            "ui/native/src/quote.rs": r"""const Q: char = '\"'; use dark::brand as b; const S: &str = "x";""",
            "ui/native/src/fn.rs": "fn f(brand: u16) -> impl Copy + use<> { [brand as u8] }",
        })
        self.assertEqual(found, {"brand-colour": {"ui/native/src/quote.rs": 1}})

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
            if name == "kernel":
                data += b"".join(b"\0" + app.encode() for app in inputs)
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

    def test_stale_app_with_matching_dep_info_is_not_in_the_bound_kernel(self):
        manifest, target = self.image({"materiaal-app": [self.RAW], "calculator-app": [self.RAW]})
        stale = b"stale-calculator-app"
        (target / "materiaal-x/x86_64-unknown-none/release/calculator-app").write_bytes(stale)
        record = json.loads(manifest.read_text(encoding="utf-8"))
        record["materiaal"]["apps"][1]["sha256"] = hashlib.sha256(stale).hexdigest()
        manifest.write_text(json.dumps(record), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "not embedded"):
            gate.release_scan(manifest, target)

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
