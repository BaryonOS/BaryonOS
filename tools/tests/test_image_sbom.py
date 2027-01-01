#!/usr/bin/env python3
"""Host tests for tools/image_sbom.py on a synthetic ESP and manifest; cargo tree and git are mocked."""
from __future__ import annotations

import hashlib
import io
import json
import struct
import subprocess
import sys
import tempfile
import unittest
import unittest.mock
from contextlib import redirect_stderr
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import crate_notices  # noqa: E402
import image_sbom  # noqa: E402
from common import ROOT  # noqa: E402

COMMIT = "a" * 40
SOURCE = "b" * 64
NOTICES = json.loads((ROOT / crate_notices.NOTICES).read_text(encoding="utf-8"))["crates"]
KNOWN = {(c["name"], c["version"]) for c in NOTICES[:3]}


def registry_lock(checksum):
    registry = "".join(
        f'[[package]]\nname = "{c["name"]}"\nversion = "{c["version"]}"\n'
        f'source = "{image_sbom.sbom.CRATES_IO}"\nchecksum = "{checksum}"\n'
        for c in NOTICES if c["source"] == "crates.io")
    return ("version = 4\n" + registry).encode()


class ImageSbomTests(unittest.TestCase):
    def setUp(self):
        self.dir = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.esp = self.dir / "esp"
        (self.esp / "EFI/BOOT").mkdir(parents=True)
        (self.esp / "EFI/BOOT/BOOTX64.EFI").write_bytes(b"MZ loader")
        (self.esp / "kernel.elf").write_bytes(b"\x7fELF kernel")
        self.manifest = {
            "schema_version": 1, "profile": "native-window-session-net",
            "kernel_feature": "native-window-session-net", "loader_feature": "desktop-mode",
            "source_sha256": SOURCE,
            "loader": {"sha256": hashlib.sha256(b"MZ loader").hexdigest()},
            "kernel": {"sha256": hashlib.sha256(b"\x7fELF kernel").hexdigest()},
            "materiaal": {"passed": True, "apps": [{"name": "keyring-service", "sha256": "c" * 64},
                                                   {"name": "calculator-app", "sha256": "d" * 64}],
                          "network_service": {"sha256": "e" * 64}, "settings_service": {"sha256": "f" * 64}},
        }
        self.calls = []
        self.linked = set(KNOWN)
        self.enterContext(unittest.mock.patch.object(image_sbom, "bound_commit", lambda root, source: COMMIT))
        self.enterContext(unittest.mock.patch.object(crate_notices, "tree",
                                            lambda args, root: self.calls.append(args) or set(self.linked)))
        tree = self.enterContext(unittest.mock.patch.object(image_sbom.sbom, "Tree")).return_value
        self.files = {"Cargo.lock": registry_lock("1" * 64),
                      "sdk/Cargo.lock": b"version = 4\n"}
        tree.files = self.files
        tree.named.side_effect = lambda name: [p for p in self.files if Path(p).name == name]
        tree.read.side_effect = self.files.__getitem__

    def run_build(self):
        path = self.dir / "manifest.json"
        path.write_text(json.dumps(self.manifest), encoding="utf-8")
        return image_sbom.build(path, self.esp)

    def test_the_sbom_is_bound_to_the_image_and_deterministic(self):
        first, second = self.run_build(), self.run_build()
        self.assertEqual(json.dumps(first, sort_keys=True), json.dumps(second, sort_keys=True))
        self.assertEqual(first["metadata"]["component"]["version"], COMMIT)
        self.assertEqual(first["metadata"]["component"]["name"], "Baryon OS")
        self.assertEqual(first["metadata"]["component"]["licenses"],
                         [{"expression": "LicenseRef-BaryonOS-Proprietary"}])
        first_party = next(p["value"] for p in first["metadata"]["properties"] if p["name"] == "baryonos:first-party")
        self.assertIn("not part of this expression", first_party)
        refs = [c["bom-ref"] for c in first["components"]]
        for ref in ("esp:kernel.elf", "esp:EFI/BOOT/BOOTX64.EFI", "elf:network_service", "elf:keyring-service"):
            self.assertIn(ref, refs)
        libraries = [c for c in first["components"] if c["type"] == "library"]
        self.assertEqual({(c["name"], c["version"]) for c in libraries}, KNOWN)
        for component in libraries:
            entry = next(c for c in NOTICES if (c["name"], c["version"]) == (component["name"], component["version"]))
            self.assertEqual(component["licenses"], [{"expression": entry["upstream_licence"]}])
            self.assertEqual(component["hashes"], [{"alg": "SHA-256", "content": "1" * 64}])
            self.assertEqual(component["purl"], component["bom-ref"])

    def test_vendored_library_retains_patch_identity_and_upstream_archive(self):
        crate = next(c for c in NOTICES if c["name"] == "hmac" and c["source"].startswith("vendored:"))
        version = crate["version"]
        self.linked.add(("hmac", version))
        directory = f"vendor/hmac-{version}"
        self.files[directory + "/Cargo.toml"] = (
            f'[package]\nname = "hmac"\nversion = "{version}"\nlicense = "{crate["upstream_licence"]}"\n').encode()
        self.files[f"vendor/upstream/hmac-{version}.crate"] = b"original archive"

        def linked_hmac():
            return next(c for c in self.run_build()["components"] if c.get("name") == "hmac")

        before = linked_hmac()
        self.assertEqual(before["bom-ref"], "vendored:" + directory)
        self.assertNotIn("purl", before)
        ancestor, = before["pedigree"]["ancestors"]
        self.assertEqual(ancestor["purl"], f"pkg:cargo/hmac@{version}")
        self.assertEqual(ancestor["hashes"][0]["content"], hashlib.sha256(b"original archive").hexdigest())
        self.files[directory + "/src/lib.rs"] = b"changed local source"
        self.assertNotEqual(before["hashes"], linked_hmac()["hashes"])

    def assert_registry_sources(self, checksum):
        libraries = [c for c in self.run_build()["components"] if c["type"] == "library"]
        self.assertCountEqual(((c["name"], c["version"]) for c in libraries), KNOWN)
        for component in libraries:
            purl = f'pkg:cargo/{component["name"]}@{component["version"]}'
            self.assertEqual(component["purl"], purl)
            self.assertEqual(component["bom-ref"], purl)
            self.assertEqual(component["hashes"], [{"alg": "SHA-256", "content": checksum}])

    def test_loader_and_kernel_use_root_lock_without_any_embedded_app(self):
        del self.manifest["materiaal"]
        self.files["sdk/Cargo.lock"] = registry_lock("2" * 64)
        self.assert_registry_sources("1" * 64)

    def test_only_linked_workspaces_can_supply_registry_sources(self):
        # With one embedded app its own lock takes precedence over the SDK workspace.
        self.manifest["materiaal"] = {"apps": [{"name": "calculator-app", "sha256": "d" * 64}]}
        self.files["services/image-codec/diagnostics/Cargo.lock"] = self.files["Cargo.lock"]
        self.files["Cargo.lock"] = b"version = 4\n"
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "found 0"):
            self.run_build()
        self.files["sdk/Cargo.lock"] = registry_lock("2" * 64)
        self.files["sdk/examples/calculator/Cargo.lock"] = registry_lock("3" * 64)
        self.assert_registry_sources("3" * 64)
        del self.files["sdk/examples/calculator/Cargo.lock"]
        self.assert_registry_sources("2" * 64)

    def test_missing_or_ambiguous_linked_source_refuses_the_inventory(self):
        lock = self.files["Cargo.lock"]
        self.files["Cargo.lock"] = b"version = 4\n"
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "found 0"):
            self.run_build()
        self.files["Cargo.lock"] = lock
        name, version = min(KNOWN)
        with unittest.mock.patch.object(image_sbom.sbom, "vendored", return_value=[{"name": name, "version": version}]):
            with self.assertRaisesRegex(image_sbom.ImageSbomError, "found 2"):
                self.run_build()

    def test_missing_licence_on_a_linked_component_stops_notice_generation(self):
        for field in ("elected", "upstream_licence"):
            records = [dict(c) for c in NOTICES]
            records[0][field] = " "
            inventory = self.dir / "incomplete.json"
            inventory.write_text(json.dumps({"crates": records}))
            with self.subTest(field=field), unittest.mock.patch.object(crate_notices, "NOTICES", inventory):
                with self.assertRaisesRegex(image_sbom.ImageSbomError, "incomplete licence record"):
                    self.run_build()

    def test_signed_desktop_records_are_private_and_bound_to_the_loader(self):
        crate = {"name": "extra", "version": "1.0", "sha256": "1" * 64,
                 "upstream_licence": "MIT", "elected": "MIT"}
        inventory = self.dir / "test.json"
        self.enterContext(unittest.mock.patch.object(image_sbom, "TEST_INVENTORY", inventory))
        lock = b'[[package]]\nname="extra"\nversion="1.0"\nchecksum="' + b"1" * 64 + b'"\n'
        lock += f'source="{image_sbom.sbom.CRATES_IO}"\n'.encode()
        (self.dir / "Cargo.lock").write_bytes(lock + lock.replace(b'extra', b'unused'))
        self.linked.add(("extra", "1.0"))
        self.manifest["loader_feature"] = "signed-desktop-test"
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "absent from the notice inventory"):
            image_sbom.third_party(self.manifest, [], {}, ROOT)
        profile = self.manifest["loader_feature"]
        for rows, reason in (([], "differs from linked"), ([crate, crate], "duplicate"),
                             ([dict(crate, sha256="2" * 64)], "differs from Cargo.lock"),
                             ([crate, dict(crate, name="unused")], "differs from linked")):
            inventory.write_text(json.dumps({"profile": profile, "crates": rows}))
            with self.subTest(reason=reason), self.assertRaisesRegex(image_sbom.ImageSbomError, reason):
                image_sbom.signed_test_entries(self.dir, KNOWN)
        inventory.write_text(json.dumps({"profile": profile, "crates": [crate]}))
        with (unittest.mock.patch.object(crate_notices, "NOTICES", ROOT / crate_notices.NOTICES),
              unittest.mock.patch.object(image_sbom, "fonts", return_value=[])):
            components = image_sbom.third_party(self.manifest, [], {}, self.dir, private_image=True)
            self.assertIn("extra", {item["name"] for item in components})
            self.manifest["loader_feature"] = "signed-boot"
            with self.assertRaisesRegex(image_sbom.ImageSbomError, "absent from the notice inventory"):
                image_sbom.third_party(self.manifest, [], {}, self.dir, private_image=True)
        extra = image_sbom.signed_test_entries(self.dir, KNOWN)
        self.assertEqual(extra[("extra", "1.0")]["profile"], profile)
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "duplicate"):
            image_sbom.signed_test_entries(self.dir, self.linked)

    def test_only_this_image_link_set_is_scanned(self):
        self.run_build()
        self.assertIn(["-p", "os-loader", "--target", crate_notices.LOADER_TARGET, "--features", "desktop-mode"],
                      self.calls)
        self.assertIn(["-p", "os-kernel", "--target", crate_notices.KERNEL_TARGET,
                       "--features", "native-window-session-net"], self.calls)
        scanned = sorted(args[args.index("--manifest-path") + 1].split("/")[2]
                         for args in self.calls if "--manifest-path" in args)
        # keyring-service -> keyring, calculator-app -> calculator, plus the two services; nothing else.
        self.assertEqual(scanned, ["calculator", "keyring", "network-service", "settings-volume"])

    def font_image(self, *assets):
        kernel = b"\x7fELF kernel" + b"".join((ROOT / image_sbom.ASSETS / a).read_bytes() for a in assets)
        (self.esp / "kernel.elf").write_bytes(kernel)
        self.manifest["kernel"] = {"sha256": hashlib.sha256(kernel).hexdigest()}
        return [c for c in self.run_build()["components"] if c["bom-ref"].startswith("font:")]

    def test_fonts_are_listed_only_when_their_exact_bytes_are_in_the_image(self):
        self.assertEqual(self.font_image(), [])
        inter, = self.font_image("inter-atlas.rle")
        self.assertEqual((inter["bom-ref"], inter["licenses"]), ("font:inter-atlas.rle", [{"expression": "OFL-1.1"}]))
        self.assertEqual(inter["hashes"][0]["content"],
                         hashlib.sha256((ROOT / image_sbom.ASSETS / "inter-atlas.rle").read_bytes()).hexdigest())
        self.assertIn({"name": "baryonos:embedded-in", "value": "kernel.elf"}, inter["properties"])
        both = self.font_image("open-sans-atlas.rle", "inter-atlas.rle")
        self.assertEqual({c["licenses"][0]["expression"] for c in both}, {"Apache-2.0", "OFL-1.1"})

    def test_every_build_says_whether_it_is_a_trial_and_has_an_sbom(self):
        plain = self.run_build()
        self.manifest |= {"trial": False, "trial_computer": False}
        self.assertEqual(self.run_build().keys(), plain.keys())

    def test_an_unclassified_asset_stops_the_sbom(self):
        listing = [ROOT / image_sbom.ASSETS / name for name in ["new-font.rle", *image_sbom.FIRST_PARTY_ASSETS]]
        with unittest.mock.patch.object(Path, "iterdir", lambda self: iter(listing)):
            with self.assertRaisesRegex(image_sbom.ImageSbomError, "new-font.rle"):
                self.run_build()

    def test_an_unclassified_json_asset_stops_the_sbom(self):
        listing = [ROOT / image_sbom.ASSETS / name for name in ["new-font.json", *image_sbom.FIRST_PARTY_ASSETS]]
        with unittest.mock.patch.object(Path, "iterdir", lambda self: iter(listing)):
            with self.assertRaisesRegex(image_sbom.ImageSbomError, "new-font.json"):
                self.run_build()

    def test_a_missing_listed_font_is_a_clean_error(self):
        fonts = {"absent-font.rle": ("Absent", "OFL-1.1", "ui/graphics/licenses/OFL-Inter.txt"),
                 **image_sbom.FONT_ASSETS}
        listing = [ROOT / image_sbom.ASSETS / name for name in [*fonts, *image_sbom.FIRST_PARTY_ASSETS]]
        with unittest.mock.patch.object(image_sbom, "FONT_ASSETS", fonts), \
                unittest.mock.patch.object(Path, "iterdir", lambda self: iter(listing)):
            with self.assertRaisesRegex(image_sbom.ImageSbomError, "cannot read absent-font.rle"):
                self.run_build()

    def test_a_font_whose_licence_text_is_not_distributed_stops_the_sbom(self):
        self.assertTrue(self.font_image("inter-atlas.rle")[0]["properties"][-1]["value"].startswith(
            "licenses/OFL-Inter.txt sha256:"))
        shipped = tuple(f for f in image_sbom.package_windows_qemu.GRAPHICS_FILES
                        if f[0] != "ui/graphics/licenses/OFL-Inter.txt")
        with unittest.mock.patch.object(image_sbom.package_windows_qemu, "GRAPHICS_FILES", shipped):
            self.assertEqual(self.font_image("open-sans-atlas.rle")[0]["licenses"], [{"expression": "Apache-2.0"}])
            with self.assertRaisesRegex(image_sbom.ImageSbomError, "OFL-Inter.txt is not in the distributed set"):
                self.font_image("inter-atlas.rle")

    def test_every_asset_file_is_classified_and_fonts_are_compiled_in_verbatim(self):
        present = {p.name for p in (ROOT / image_sbom.ASSETS).iterdir() if not p.name.endswith("-provenance.json")}
        self.assertEqual(present, set(image_sbom.FONT_ASSETS) | image_sbom.FIRST_PARTY_ASSETS)
        # The byte search finds a font only while its file is a verbatim static; a compile-time
        # transformation would hide it, so the include form is pinned.
        sources = "".join(p.read_text(encoding="utf-8") for p in (ROOT / "ui/graphics/src").glob("*.rs"))
        # A letter set is no part of an app; the resource that holds it takes the file unchanged.
        for asset in (name for name in image_sbom.FONT_ASSETS if name.endswith(".rle")):
            self.assertIn(f'pub static DATA: &[u8] = include_bytes!("../assets/{asset}");', sources)

    def test_a_font_data_crate_carries_its_glyph_licence(self):
        noto = next(c for c in NOTICES if c["name"] == "noto-sans-mono-bitmap")
        self.linked = set(KNOWN) | {(noto["name"], noto["version"])}
        crate, = [c for c in self.run_build()["components"] if c.get("name") == "noto-sans-mono-bitmap"]
        self.assertEqual(crate["licenses"], [{"expression": noto["upstream_licence"]}])
        self.assertIn({"name": "baryonos:font-data-licence", "value": "OFL-1.1"}, crate["properties"])
        self.assertIn({"name": "baryonos:licence-text", "value": "licenses/NotoSansMono-OFL.txt sha256:"
                       + hashlib.sha256((ROOT / "ui/native/licenses/NotoSansMono-OFL.txt").read_bytes()).hexdigest()},
                      crate["properties"])

    def test_the_licence_constants_match_the_repository_sbom(self):
        import sbom
        metadata = self.run_build()["metadata"]
        self.assertEqual(metadata["component"]["licenses"], [{"expression": sbom.PROJECT_LICENCE}])
        first_party = next(p["value"] for p in metadata["properties"] if p["name"] == "baryonos:first-party")
        self.assertIn(f"cut-off {sbom.MPL_CUT_OFF} of files", first_party)

    def test_the_default_profile_scans_default_features(self):
        # tools/build.py records null features for the default image and builds without --features.
        self.manifest.update(profile="normal", kernel_feature=None, loader_feature=None)
        sbom = self.run_build()
        self.assertIn(["-p", "os-loader", "--target", crate_notices.LOADER_TARGET], self.calls)
        self.assertIn(["-p", "os-kernel", "--target", crate_notices.KERNEL_TARGET], self.calls)
        properties = {p["name"]: p["value"] for p in sbom["metadata"]["properties"]}
        self.assertEqual(properties["baryonos:kernel-feature"], "default")
        self.manifest["kernel_feature"] = ""
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "kernel_feature"):
            self.run_build()

    def bundle_manifest(self, feature):
        package = image_sbom.package_windows_qemu
        files = {"OVMF_CODE.fd", "OVMF_VARS.template.fd", "boot.img", "volume.empty.img",
                 "licenses/OVMF-COPYRIGHT", "licenses/THIRD-PARTY-NOTICES.txt",
                 *("esp/" + name for name in image_sbom.ESP_FILES),
                 *(name for _, name in package.PACKAGE_FILES + package.LEGAL_NOTICES + package.graphics_files(feature))}
        return {"source_commit": COMMIT, "source_sha256": SOURCE, "kernel_feature": feature,
                "firmware": {"ovmf_package_version": "test-version"},
                "files": {name: {"size_bytes": 1, "sha256": SOURCE} for name in files}}

    def test_bundle_kernel_feature_is_a_string_even_for_the_default_profile(self):
        for feature, expected in ((None, "default"), ("native-window-session-net", "native-window-session-net")):
            bundle = image_sbom.bundle(self.bundle_manifest(feature), "c" * 64, "d" * 64, "e" * 64)
            properties = {p["name"]: p["value"] for p in bundle["metadata"]["properties"]}
            self.assertEqual(properties["baryonos:kernel-feature"], expected)

    def test_five_app_bundle_inventories_the_image_codec_notice(self):
        manifest = self.bundle_manifest("native-window-session-net")
        notice = "licenses/image-codec-NOTICE.md"
        manifest["files"][notice] = {"size_bytes": 42, "sha256": "f" * 64}
        bundle = image_sbom.bundle(manifest, "c" * 64, "d" * 64, "e" * 64)
        component = next(c for c in bundle["components"] if c["name"] == notice)
        self.assertEqual(component["hashes"], [{"alg": "SHA-256", "content": "f" * 64}])
        self.assertEqual({p["name"]: p["value"] for p in component["properties"]},
                         {"baryonos:role": "notice or provenance", "baryonos:size-bytes": "42"})

    def test_bundle_refuses_missing_extra_or_unclassified_notices(self):
        product = "native-window-session-net"
        notice = "licenses/image-codec-NOTICE.md"
        for feature, additions in ((product, ()), (product, (notice, notice + ".bak")),
                                   ("native-window-session", (notice,)), (None, (notice,))):
            manifest = self.bundle_manifest(feature)
            manifest["files"].pop(notice, None)
            for name in additions:
                manifest["files"][name] = {"size_bytes": 42, "sha256": "f" * 64}
            with self.subTest(feature=feature, additions=additions), self.assertRaisesRegex(
                    image_sbom.ImageSbomError, "Missing or unclassified"):
                image_sbom.bundle(manifest, "c" * 64, "d" * 64, "e" * 64)

    def test_a_crate_missing_from_the_notices_stops_the_sbom(self):
        self.linked.add(("not-a-recorded-crate", "0.0.1"))
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "not-a-recorded-crate@0.0.1"):
            self.run_build()

    def test_an_extra_or_changed_esp_file_stops_the_sbom(self):
        (self.esp / "extra.bin").write_bytes(b"x")
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "not exactly"):
            self.run_build()
        (self.esp / "extra.bin").unlink()
        (self.esp / "kernel.elf").write_bytes(b"\x7fELF other kernel")
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "kernel SHA-256"):
            self.run_build()

    def test_an_unattributed_embedded_elf_stops_the_sbom(self):
        self.manifest["materiaal"]["apps"].append({"name": "unknown-app", "sha256": "1" * 64})
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "unknown-app"):
            self.run_build()
        self.manifest["materiaal"]["apps"].pop()
        self.manifest["materiaal"]["mystery_service"] = {"sha256": "2" * 64}
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "mystery_service"):
            self.run_build()

    def test_an_elf_recorded_outside_the_mapped_places_stops_the_sbom(self):
        # tools/build.py files probe and test ELFs under other top-level keys (keyring, system, ...).
        for section in ("keyring", "system", "network_service"):
            self.manifest[section] = {"service": {"sha256": "3" * 64}}
            with self.assertRaisesRegex(image_sbom.ImageSbomError, section):
                self.run_build()
            del self.manifest[section]
        # A differently shaped record inside materiaal is not skipped either.
        self.manifest["materiaal"]["qsim_job"] = {"job": {"sha256": "4" * 64}}
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "qsim_job"):
            self.run_build()
        # The real qsim report names its hash binary_sha256; it is refused by key, not by hash.
        self.manifest["materiaal"]["qsim_job"] = {"binary_sha256": "4" * 64}
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "qsim_job"):
            self.run_build()
        del self.manifest["materiaal"]["qsim_job"]
        self.manifest["materiaal"]["hid_synthetic_probe"] = True
        self.run_build()

    def test_a_profile_with_unrecorded_elfs_is_refused(self):
        self.manifest.update(kernel_feature="milestone-m6c", profile="m6c")
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "does not record"):
            self.run_build()

    def test_the_format_app_is_described_or_refused(self):
        self.manifest["format_app"] = {"name": "calculator-app", "slot": "calculator", "sha256": "5" * 64}
        self.manifest["materiaal"]["apps"] = [a for a in self.manifest["materiaal"]["apps"]
                                              if a["name"] != "calculator-app"]
        refs = [c["bom-ref"] for c in self.run_build()["components"]]
        self.assertIn("elf:calculator-app", refs)
        self.manifest["format_app"]["name"] = "unknown-format-app"
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "unknown-format-app"):
            self.run_build()

    def test_an_elf_recorded_twice_is_refused(self):
        self.manifest["materiaal"]["apps"].append(dict(self.manifest["materiaal"]["apps"][0]))
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "twice"):
            self.run_build()

    def test_a_manifest_without_its_binding_fields_stops_the_sbom(self):
        for key in ("source_sha256", "loader_feature"):
            value = self.manifest.pop(key)
            with self.assertRaisesRegex(image_sbom.ImageSbomError, key):
                self.run_build()
            self.manifest[key] = value
        self.manifest["loader"] = {}
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "loader has no SHA-256"):
            self.run_build()

    def test_the_main_entry_reports_without_a_partial_sbom(self):
        path = self.dir / "manifest.json"
        path.write_text("{", encoding="utf-8")
        out = self.dir / "sbom.json"
        with redirect_stderr(io.StringIO()):
            self.assertEqual(image_sbom.main(["--manifest", str(path), "--esp", str(self.esp),
                                              "--output", str(out)]), 1)
        self.assertFalse(out.exists())
        # A failed run removes an earlier SBOM at the same path, so it is never mistaken for this image's.
        out.write_text("stale", encoding="utf-8")
        with redirect_stderr(io.StringIO()):
            self.assertEqual(image_sbom.main(["--manifest", str(path), "--esp", str(self.esp),
                                              "--output", str(out)]), 1)
        self.assertFalse(out.exists())

    def test_every_service_package_is_one_the_notice_check_scans(self):
        self.assertLessEqual(set(image_sbom.SERVICE_PACKAGES.values()), set(crate_notices.service_packages()))

    @staticmethod
    def account_elf(label):
        # Only the ELF64 identification and section table bounds are relevant here.
        header = bytearray(64)
        header[:7] = b"\x7fELF\x02\x01\x01"
        struct.pack_into("<Q", header, 40, 64 + len(label))
        struct.pack_into("<HH", header, 58, 64, 1)
        return bytes(header) + label + bytes(64)

    def account_fixture(self):
        import run_installer_service as service

        patch = unittest.mock.patch.object
        m = service.medium
        for module, attribute, value in ((m, "BUILD", self.dir), (m, "OUT", self.dir),
                                         (service.rpb, "OUT", self.dir)):
            self.enterContext(patch(module, attribute, value))
        self.enterContext(patch(image_sbom, "source_hash", return_value=SOURCE))
        self.enterContext(patch(image_sbom, "third_party", return_value=[]))
        self.enterContext(patch(service.install_disk, "check_medium"))
        check = self.enterContext(patch(service, "check_account_inputs"))
        (self.dir / "medium.img").write_bytes(b"synthetic medium")
        (self.dir / "build.json").write_text(json.dumps(dict(
            source_sha256=SOURCE, kernel_feature=service.FEATURE, release_feature=m.RELEASE_FEATURE)))
        self.esp.rename(self.dir / "esp-installer")
        (self.dir / "logs").mkdir()
        for role, name, feature in [("installer", "s2", service.FEATURE), ("release", "i2", m.RELEASE_FEATURE)]:
            section = json.loads(json.dumps(self.manifest["materiaal"]))
            data = self.account_elf(role.encode())
            for index, item in enumerate([*section["apps"], section["network_service"], section["settings_service"]]):
                child = self.account_elf(role.encode() + bytes([index]))
                item["sha256"] = hashlib.sha256(child).hexdigest()
                data += child
            (self.dir / (name + ".elf")).write_bytes(data)
            manifest = dict(self.manifest, profile="signed-" + role, materiaal=section, loader_feature="signed-desktop-test",
                            kernel_feature=feature, kernel={"sha256": hashlib.sha256(data).hexdigest()})
            (self.dir / "logs" / f"build-signed-{role}-manifest.json").write_text(json.dumps(manifest))
        (self.dir / "a2.elf").write_bytes((self.dir / "i2.elf").read_bytes())
        for name in ("s2", "i2", "a2"):
            (self.dir / f"{name}.bin").write_bytes(b"role")
        (self.dir / "copy-account.bin").write_bytes(b"copy proof")
        return check

    def test_account_inventory_binds_three_roles_and_the_medium(self):
        check = self.account_fixture()
        report = image_sbom.account_medium()
        check.assert_called_once_with(self.dir / "medium.img", product=unittest.mock.ANY)
        self.assertEqual(report["medium_sha256"], hashlib.sha256(b"synthetic medium").hexdigest())
        self.assertEqual(set(report["images"]), {"installer", "release", "recovery"})
        for role, doc in report["images"].items():
            kernel, = [c for c in doc["components"] if c["bom-ref"] == "esp:kernel.elf"]
            data = (self.dir / ("s2.elf" if role == "installer" else "i2.elf")).read_bytes()
            self.assertEqual(kernel["hashes"][0]["content"], hashlib.sha256(data).hexdigest())

    def test_account_checks_embedded_table_bounds_and_multiplicity(self):
        outer = self.account_elf(b"outer")
        app = self.account_elf(b"app")
        entry = {"bom-ref": "elf:app", "hashes": [{"content": hashlib.sha256(app).hexdigest()}]}
        image_sbom.check_account_elfs(outer + app, [entry])
        invalid = bytearray(app)
        struct.pack_into("<Q", invalid, 40, 2**64 - 1)
        for extra in (app[:7], app[:-1], invalid, app):
            with self.subTest(length=len(extra)), self.assertRaises(image_sbom.ImageSbomError):
                image_sbom.check_account_elfs(outer + app + extra, [entry])

    def test_account_checks_embedded_files_even_when_the_kernel_hash_matches(self):
        self.account_fixture()
        path = self.dir / "logs/build-signed-release-manifest.json"
        original = path.read_text()
        installer = json.loads((self.dir / "logs/build-signed-installer-manifest.json").read_text())
        for change in ("other profile", "missing app", "duplicate digest", "missing service"):
            with self.subTest(change=change):
                doc = json.loads(original)
                apps = doc["materiaal"]["apps"]
                if change == "other profile":
                    apps[0] = installer["materiaal"]["apps"][0]
                elif change == "missing app":
                    apps.pop()
                elif change == "duplicate digest":
                    apps[1]["sha256"] = apps[0]["sha256"]
                else:
                    del doc["materiaal"]["network_service"]
                path.write_text(json.dumps(doc))
                with self.assertRaisesRegex(image_sbom.ImageSbomError, "embedded"):
                    image_sbom.account_medium()

    def test_account_rejects_missing_copy_proof_without_stale_output(self):
        check = self.account_fixture()
        (self.dir / "copy-account.bin").unlink()
        out = self.dir / "old.json"
        out.write_text("stale")
        with redirect_stderr(io.StringIO()):
            self.assertEqual(image_sbom.main(["--account-medium", "--output", str(out)]), 1)
        check.assert_not_called()
        self.assertFalse(out.exists())

    def test_account_rejects_a_different_recovery_without_stale_output(self):
        self.account_fixture()
        (self.dir / "a2.elf").write_bytes((self.dir / "s2.elf").read_bytes())
        out = self.dir / "old.json"
        out.write_text("stale")
        with redirect_stderr(io.StringIO()) as errors:
            self.assertEqual(image_sbom.main(["--account-medium", "--output", str(out)]), 1)
        self.assertIn("kernel SHA-256", errors.getvalue())
        self.assertFalse(out.exists())

    def test_account_rejects_non_object_build_metadata_without_stale_output(self):
        self.account_fixture()
        (self.dir / "build.json").write_text("[]")
        out = self.dir / "old.json"
        out.write_text("stale")
        with redirect_stderr(io.StringIO()):
            self.assertEqual(image_sbom.main(["--account-medium", "--output", str(out)]), 1)
        self.assertFalse(out.exists())

    def test_account_inventory_does_not_mask_internal_build_errors(self):
        import run_installer_service as service

        self.account_fixture()
        with unittest.mock.patch.object(service.medium, "require_build", side_effect=AttributeError("internal")):
            with self.assertRaisesRegex(AttributeError, "internal"):
                image_sbom.account_medium()

    def test_account_inventory_uses_only_the_checked_payloads(self):
        check = self.account_fixture()

        def replace(path, *, product):
            self.assertEqual((product / "copy-account.bin").read_bytes(), b"copy proof")
            (self.dir / "i2.elf").write_bytes(b"later build")
            (self.dir / "esp-installer/EFI/BOOT/BOOTX64.EFI").write_bytes(b"later loader")

        check.side_effect = replace
        images = image_sbom.account_medium()["images"]
        self.assertEqual(images["release"], images["recovery"])

    def test_account_requires_the_signed_loader_in_every_manifest(self):
        self.account_fixture()
        path = self.dir / "logs/build-signed-release-manifest.json"
        doc = json.loads(path.read_text())
        doc["loader_feature"] = "desktop-mode"
        path.write_text(json.dumps(doc))
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "unexpected release"):
            image_sbom.account_medium()

    def test_account_rejects_medium_change_during_inventory(self):
        check = self.account_fixture()
        check.side_effect = lambda path, **kwargs: path.write_bytes(b"changed")
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "medium changed"):
            image_sbom.account_medium()


class BindingTests(unittest.TestCase):
    """bound_commit on a throwaway git repository: dirty trees and source drift fail."""

    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        def git(*args):
            subprocess.run(["git", "-C", str(self.root), *args], check=True, capture_output=True)
        git("init", "-q")
        (self.root / "tools").mkdir()
        (self.root / "tools/x.py").write_text("x = 1\n", encoding="utf-8")
        git("add", "-A")
        git("-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-qm", "t")
        self.source = image_sbom.source_hash(self.root)

    def test_a_clean_matching_checkout_binds_head(self):
        self.assertRegex(image_sbom.bound_commit(self.root, self.source), r"^[0-9a-f]{40}$")

    def test_a_dirty_checkout_or_a_different_source_fails(self):
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "source hash"):
            image_sbom.bound_commit(self.root, "0" * 64)
        (self.root / "tools/x.py").write_text("x = 2\n", encoding="utf-8")
        with self.assertRaisesRegex(image_sbom.ImageSbomError, "uncommitted"):
            image_sbom.bound_commit(self.root, self.source)


if __name__ == "__main__":
    unittest.main()
