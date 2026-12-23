import hashlib
import json
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest
import uuid
import zipfile
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import build_materiaal
import image_sbom
import package_windows_qemu as package
import run_fpu
import release_image_gate


class WindowsQemuPackageTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.root = Path(self.temporary.name)
        self.build = self.root / "build"
        self.esp = self.build / "esp"
        self.esp_boot = self.esp / "EFI/BOOT"
        self.esp_boot.mkdir(parents=True)
        self.apps_dir = self.build / "users/materiaal"
        self.apps_dir.mkdir(parents=True)
        # Synthetic ELF fixtures have no Cargo build. Use a recorded font-data crate.
        record = json.loads((package.ROOT / image_sbom.crate_notices.NOTICES).read_bytes())
        noto = next(c for c in record["crates"] if c["name"] == "noto-sans-mono-bitmap")
        self.enterContext(patch.object(image_sbom, "link_set", return_value={(noto["name"], noto["version"])}))
        self.apps = {}
        kernel = bytearray(b"kernel")
        for name in package.APP_NAMES:
            data = ("app:" + name).encode()
            kernel.extend(data)
            path = self.apps_dir / (name + ".elf")
            path.write_bytes(data)
            self.apps[name] = {
                "name": name,
                "sha256": hashlib.sha256(data).hexdigest(),
                "elf": {"name": name},
            }
        (self.esp / "kernel.elf").write_bytes(kernel)
        (self.esp_boot / "BOOTX64.EFI").write_bytes(b"loader")
        self.manifest = {
            "profile": "normal",
            "kernel_feature": package.PROFILE,
            "loader_feature": "framebuffer",
            "source_fingerprint_version": 3,
            "source_sha256": "a" * 64,
            "kernel": {"sha256": hashlib.sha256(kernel).hexdigest()},
            "loader": {"sha256": hashlib.sha256(b"loader").hexdigest()},
            "materiaal": {
                "passed": True,
                "native_runtime_performed": False,
                "probe_controller": False,
                "apps": list(self.apps.values()),
            },
        }
        (self.build / "manifest.json").write_text(json.dumps(self.manifest))
        with patch.object(package, "inspect_user", side_effect=lambda path: {"name": path.stem}):
            self.validated = package.validate_build(self.build, verify_source=False)

    def tearDown(self):
        self.temporary.cleanup()

    def test_whpx_probe_disables_user_configuration(self):
        helper = package.ROOT / "tools/windows-qemu/Acceleration.ps1"
        assignments = [
            line.strip().split(" = ", 1)[1]
            for line in helper.read_text().splitlines()
            if line.strip().startswith("$start.Arguments = ")
        ]
        self.assertEqual(len(assignments), 1)
        arguments = assignments[0].strip('"').split()
        self.assertIn("-no-user-config", arguments)
        self.assertIn("-nodefaults", arguments)
        self.assertIn("-S", arguments)
        self.assertEqual(arguments[arguments.index("-nic") + 1], "none")

    def test_launcher_attaches_user_networking_only_for_network_profiles(self):
        launcher = (package.ROOT / "tools/windows-qemu/Start-BaryonOS.ps1").read_text()
        start = launcher.index("$arguments = @(")
        split = launcher.index("    if ($network) {", start)
        base = launcher[start:split]
        self.assertNotIn("-nic", base)
        self.assertNotIn("-netdev", base)
        self.assertIn('$network = $manifest.kernel_feature -cin @("native-window-session-net", "native-window-session-apps")', launcher)
        self.assertIn('$viewer = $manifest.kernel_feature -ceq "native-window-session-apps"', launcher)
        self.assertIn('$expectedProcesses = if ($viewer) { 12 } elseif ($network) { 9 } else { 8 }', launcher)
        branch = launcher[split:launcher.index("$configuration = [ordered]@{")]
        network, offline = branch.split("} else {")
        # Tested equals delivered: the exact argument list of the native runner's NETWORK.
        self.assertEqual(re.findall(r'"([^"]+)"', network[network.index("@("):]), [
            "-fw_cfg", "name=opt/org.tianocore/VirtioNetSupport,string=no",
            "-fw_cfg", "name=opt/org.tianocore/IPv4Support,string=no",
            "-fw_cfg", "name=opt/org.tianocore/IPv6Support,string=no",
            "-netdev", "user,id=net0,restrict=off,ipv6=off",
            "-device", "virtio-net-pci,netdev=net0,id=net,addr=0x7,disable-legacy=on,mac=02:00:00:00:00:07,romfile=",
        ])
        self.assertIn('@("-nic", "none")', offline)

    def test_interactive_launcher_allows_the_guest_restart_to_boot_again(self):
        launcher = (package.ROOT / "tools/windows-qemu/Start-BaryonOS.ps1").read_text()
        base = launcher[launcher.index("$arguments = @("):launcher.index("$configuration = [ordered]@{")]
        # The guest's successful reset must not be changed into host QEMU exit.
        self.assertNotIn('"-no-reboot"', base)
        self.assertNotIn('"-action", "reboot=shutdown"', base)
        self.assertIn('guest_restart = "reset-and-boot"', launcher)

    def window_profile(self, feature=None):
        kernel = bytearray(b"window-kernel")
        apps = []
        names = package.WINDOW_APP_NAMES
        if feature == "native-window-session-apps":
            names += ("image-viewer-app", "table-editor-app", "diagnostics-help-app")
        for name in names:
            data = ("app:" + name).encode()
            kernel.extend(data)
            (self.apps_dir / (name + ".elf")).write_bytes(data)
            apps.append({"name": name, "sha256": hashlib.sha256(data).hexdigest(), "elf": {"name": name}})
        if feature in (package.WINDOW_NET_PROFILE, "native-window-session-apps"):
            for key in package.NETWORK_SERVICES:
                name = key.replace("_", "-")
                service = name.encode()
                kernel.extend(service)
                (self.build / "users" / name).mkdir(parents=True, exist_ok=True)
                (self.build / "users" / name / f"{name}.elf").write_bytes(service)
                self.manifest["materiaal"][key] = {
                    "sha256": hashlib.sha256(service).hexdigest(), "elf": {"name": name}}
        (self.esp / "kernel.elf").write_bytes(kernel)
        profile = feature or package.WINDOW_PROFILE
        self.manifest.update(kernel_feature=profile,
                             loader_feature="desktop-product" if profile in package.NETWORK_PROFILES else "desktop-mode")
        self.manifest["kernel"] = {"sha256": hashlib.sha256(kernel).hexdigest()}
        self.manifest["materiaal"]["apps"] = apps
        self.save_manifest()

    def save_manifest(self):
        (self.build / "manifest.json").write_text(json.dumps(self.manifest))

    def graphics_fixture(self, repo):
        # The isolated roots exercise file and firmware checks without a source tree.
        self.enterContext(patch.object(image_sbom, "embedded", return_value=[]))
        self.enterContext(patch.object(image_sbom, "third_party", return_value=[]))
        graphics = repo / "ui/graphics"
        (graphics / "assets").mkdir(parents=True)
        (graphics / "licenses").mkdir()
        atlas = b"synthetic atlas, not a native font"
        (graphics / "assets/open-sans-atlas.rle").write_bytes(atlas)
        (graphics / "assets/font-provenance.json").write_text(json.dumps({
            "font": "Open Sans", "data_bytes": len(atlas), "data_sha256": hashlib.sha256(atlas).hexdigest(),
        }))
        for name in ("THIRD-PARTY.md", "README.md", "licenses/Apache-2.0.txt",
                     "licenses/OFL-Inter.txt"):
            (graphics / name).write_text("synthetic license fixture")
        native = repo / "ui/native"
        (native / "licenses").mkdir(parents=True)
        for name in ("THIRD-PARTY.md", "licenses/NotoSansMono-OFL.txt",
                     "licenses/noto-sans-mono-bitmap-MIT.txt"):
            (native / name).write_text("synthetic native notice: " + name)
        # The OVMF notices are hash-bound to the legal notice set, so copy the real files.
        (repo / "docs/legal").mkdir(parents=True)
        for name in (package.NOTICE_SET, *("docs/legal/" + key for key, _ in package.LEGAL_NOTICES)):
            (repo / name).write_bytes((package.ROOT / name).read_bytes())

    def test_window_profile_requires_eight_ordered_real_embedded_elves(self):
        self.window_profile()
        with patch.object(package, "inspect_user", side_effect=lambda path: {"name": path.stem}):
            _, result = package.validate_build(self.build, verify_source=False)
        self.assertEqual(result["kernel_feature"], package.WINDOW_PROFILE)
        self.assertEqual(result["loader_feature"], "desktop-mode")
        self.assertEqual([app["name"] for app in result["materiaal"]["apps"]], list(package.WINDOW_APP_NAMES))

    def test_network_window_profile_packages_with_its_service_and_limitation(self):
        self.window_profile(package.WINDOW_NET_PROFILE)
        output = self.root / "window-net.zip"
        self.package_to(output)
        with zipfile.ZipFile(output) as archive:
            manifest = json.loads(archive.read("manifest.json"))
        self.assertNotIn("licenses/image-codec-NOTICE.md", manifest["files"])
        self.assertEqual(manifest["kernel_feature"], package.WINDOW_NET_PROFILE)
        self.assertEqual(manifest["session"]["initial_processes"], len(package.WINDOW_APP_NAMES) + 1)
        self.assertTrue(any("libslirp" in item for item in manifest["limitations"]))

    def test_viewer_rejects_probes_and_other_desktop_profiles_before_building(self):
        for options in ({}, {"probe": True}, {"session_preview": True}, {"hid_probe": True},
                        {"fault_injection": True}):
            with self.subTest(options=options), self.assertRaisesRegex(ValueError, "Photos"):
                build_materiaal.build_users(window_session=bool(options), image_viewer=True, **options)

    def test_window_apps_keeps_calculator_viewer_and_network_service(self):
        self.window_profile("native-window-session-apps")
        output = self.root / "window-apps.zip"
        self.package_to(output)
        with zipfile.ZipFile(output) as archive:
            manifest = json.loads(archive.read("manifest.json"))
            notice = "licenses/image-codec-NOTICE.md"
            expected = (package.ROOT / "services/image-codec/THIRD-PARTY.md").read_bytes()
            self.assertEqual(archive.read(notice), expected)
            self.assertEqual(manifest["files"][notice], {
                "sha256": hashlib.sha256(expected).hexdigest(),
                "size_bytes": len(expected),
            })
        self.assertEqual(manifest["kernel_feature"], "native-window-session-apps")
        self.assertEqual(manifest["session"]["app_count"], 5)
        self.assertEqual(manifest["session"]["initial_processes"], 12)
        self.assertIs(manifest["session"]["authentication_integrated"], False)
        self.assertTrue(any("libslirp" in item for item in manifest["limitations"]))

    def test_window_apps_rejects_lost_or_substituted_processes(self):
        self.window_profile("native-window-session-apps")
        material = self.manifest["materiaal"]
        with patch.object(package, "inspect_user", side_effect=lambda path: {"name": path.stem}):
            for name in ("image-viewer-app", "table-editor-app", "diagnostics-help-app",
                         "calculator-app", "network-service"):
                with self.subTest(name=name):
                    kernel = self.esp / "kernel.elf"
                    data = kernel.read_bytes()
                    kernel.write_bytes(data.replace(name.encode(), b"removed"))
                    self.manifest["kernel"]["sha256"] = hashlib.sha256(kernel.read_bytes()).hexdigest()
                    self.save_manifest()
                    with self.assertRaisesRegex(ValueError, "not bound into the kernel"):
                        package.validate_build(self.build, verify_source=False)
                    kernel.write_bytes(data)
                    self.manifest["kernel"]["sha256"] = hashlib.sha256(data).hexdigest()
            material["apps"][-1] = material["apps"][-2]
            self.save_manifest()
            with self.assertRaisesRegex(ValueError, "reordered"):
                package.validate_build(self.build, verify_source=False)

    def test_extended_session_rejects_old_inventory_or_swapped_slots(self):
        self.window_profile("native-window-session-apps")
        material = self.manifest["materiaal"]
        apps = material["apps"]
        with patch.object(package, "inspect_user", side_effect=lambda path: {"name": path.stem}):
            for wrong, reason in ((apps[:-2], "exact non-probe"),
                                  (apps[:-2] + apps[-2:][::-1], "reordered")):
                with self.subTest(reason=reason):
                    material["apps"] = wrong
                    self.save_manifest()
                    with self.assertRaisesRegex(ValueError, reason):
                        package.validate_build(self.build, verify_source=False)

    def test_network_window_profile_requires_its_bound_services(self):
        cases = [(key, case) for key in package.NETWORK_SERVICES
                 for case in ("missing", "not-embedded", "foreign-profile")]
        for key, case in cases:
            name = key.replace("_", "-")
            expected = {"missing": "exact non-probe", "not-embedded": f"{name.replace('-', ' ').capitalize()} ELF",
                        "foreign-profile": "exact non-probe"}
            with self.subTest(service=key, case=case):
                for other in package.NETWORK_SERVICES:
                    self.manifest["materiaal"].pop(other, None)
                    service_dir = self.build / "users" / other.replace("_", "-")
                    if service_dir.exists():
                        for child in service_dir.iterdir():
                            child.unlink()
                        service_dir.rmdir()
                self.window_profile(package.WINDOW_NET_PROFILE)
                if case == "missing":
                    del self.manifest["materiaal"][key]
                elif case == "not-embedded":
                    kernel = (self.esp / "kernel.elf").read_bytes().replace(name.encode(), b"")
                    (self.esp / "kernel.elf").write_bytes(kernel)
                    self.manifest["kernel"] = {"sha256": hashlib.sha256(kernel).hexdigest()}
                else:
                    # Keep the loader consistent so the service check, not the loader check, refuses it.
                    self.manifest.update(kernel_feature=package.WINDOW_PROFILE, loader_feature="desktop-mode")
                self.save_manifest()
                with patch.object(package, "inspect_user", side_effect=lambda path: {"name": path.stem}):
                    with self.assertRaisesRegex(ValueError, expected[case]):
                        package.validate_build(self.build, verify_source=False)

    def test_actual_builder_metadata_remains_compatible_with_ordinary_packages(self):
        # Exercise the producer and consumer together: an extra false-valued
        # HID field previously made both ordinary profile manifests invalid.
        packages = {
            "desktop-init": "desktop-init",
            "keyring-service": "keyring",
            "volume-service": "volume-docs",
            "materiaal-app": "materiaal",
            "native-compositor": "compositor",
            "input-source": "input-service",
            "input-policy": "input-service",
            "window-init": "window-session",
            "window-compositor": "window-session",
            "calculator-app": "calculator",
        }
        target = self.root / "target"
        for window_session in (False, True):
            with self.subTest(window_session=window_session):
                if window_session:
                    self.window_profile()
                names = package.WINDOW_APP_NAMES if window_session else package.APP_NAMES
                for name in names:
                    source = (target / ("materiaal-" + packages[name])
                              / "x86_64-unknown-none/release" / name)
                    source.parent.mkdir(parents=True, exist_ok=True)
                    source.write_bytes(("app:" + name).encode())
                with (patch.object(build_materiaal, "ROOT", self.root),
                      patch.object(build_materiaal, "BUILD", self.build),
                      patch.object(build_materiaal, "TARGET", target),
                      patch.object(run_fpu, "ROOT", self.root),
                      patch.object(build_materiaal, "run_logged"),
                      patch.object(build_materiaal, "inspect_user",
                                   side_effect=lambda path: {"name": path.stem})):
                    _, report = build_materiaal.build_users(window_session=window_session)
                self.manifest["materiaal"] = report
                self.save_manifest()
                with patch.object(package, "inspect_user", side_effect=lambda path: {"name": path.stem}):
                    _, result = package.validate_build(self.build, verify_source=False)
                self.assertEqual(result["materiaal"], report)
                published = json.loads((self.apps_dir / "build-report.json").read_text())
                self.assertEqual(published, report)

    def test_window_profile_rejects_old_loader_missing_app_and_wrong_order(self):
        for mutation in ("loader", "missing", "order"):
            with self.subTest(mutation=mutation):
                self.window_profile()
                if mutation == "loader":
                    self.manifest["loader_feature"] = "framebuffer"
                elif mutation == "missing":
                    self.manifest["materiaal"]["apps"].pop()
                else:
                    self.manifest["materiaal"]["apps"].reverse()
                self.save_manifest()
                with patch.object(package, "inspect_user", side_effect=lambda path: {"name": path.stem}):
                    with self.assertRaises(ValueError):
                        package.validate_build(self.build, verify_source=False)

    def test_window_probe_and_hidpi_are_not_interactive_packages(self):
        for feature in ("native-window-session-probe", "native-window-session-hidpi", "native-window-session-hidpi-probe"):
            self.window_profile()
            self.manifest["kernel_feature"] = feature
            self.save_manifest()
            with self.assertRaisesRegex(ValueError, "supported interactive"):
                package.validate_build(self.build, verify_source=False)

    def test_window_probe_controller_or_changed_calculator_is_rejected(self):
        self.window_profile()
        self.manifest["materiaal"]["probe_controller"] = True
        self.save_manifest()
        with self.assertRaisesRegex(ValueError, "non-probe"):
            package.validate_build(self.build, verify_source=False)
        self.manifest["materiaal"]["probe_controller"] = False
        self.save_manifest()
        (self.apps_dir / "calculator-app.elf").write_bytes(b"different calculator")
        with patch.object(package, "inspect_user", side_effect=lambda path: {"name": path.stem}):
            with self.assertRaisesRegex(ValueError, "not bound"):
                package.validate_build(self.build, verify_source=False)

    def test_window_bundle_labels_public_research_and_carries_font_provenance(self):
        self.window_profile()
        output = self.root / "window.zip"
        self.package_to(output)
        with zipfile.ZipFile(output) as archive:
            manifest = json.loads(archive.read("manifest.json"))
            self.assertEqual(manifest["kernel_feature"], package.WINDOW_PROFILE)
            disk = archive.read("boot.img")
            self.assertEqual(len(disk), 64 * 1024 * 1024)
            self.assertEqual(disk[512:520], b"EFI PART")
            self.assertEqual(disk[-512:-504], b"EFI PART")
            self.assertEqual(disk[1080:1098], "Baryon OS".encode("utf-16-le"))
            self.assertEqual(hashlib.sha256(disk).hexdigest(), manifest["files"]["boot.img"]["sha256"])
            self.assertEqual(manifest["loader_feature"], "desktop-mode")
            self.assertEqual(manifest["session"], {
                "classification": "public-workspace-research", "authentication_integrated": False,
                "initial_processes": 8, "app_count": 2, "width": 1280, "height": 720,
            })
            for source, name in package.GRAPHICS_FILES:
                data = archive.read(name)
                self.assertEqual(data, (package.ROOT / source).read_bytes())
                self.assertEqual(hashlib.sha256(data).hexdigest(), manifest["files"][name]["sha256"])
            font = json.loads(archive.read("licenses/OpenSans-font-provenance.json"))
            self.assertEqual(font["data_sha256"], manifest["graphics"]["atlas_sha256"])

    def test_both_desktop_bundles_include_the_original_font_notices_and_hashes(self):
        # Keep this required set independent of GRAPHICS_FILES: removing an
        # entry from the packager must not silently change the test's contract.
        notices = (
            ("ui/native/THIRD-PARTY.md", "licenses/NotoSansMono-NOTICE.md"),
            ("ui/native/licenses/NotoSansMono-OFL.txt", "licenses/NotoSansMono-OFL.txt"),
            ("ui/native/licenses/noto-sans-mono-bitmap-MIT.txt", "licenses/noto-sans-mono-bitmap-MIT.txt"),
            # Each path named in the packaged Open Sans/Inter notice must exist.
            ("ui/graphics/licenses/Apache-2.0.txt", "licenses/OpenSans-Apache-2.0.txt"),
            ("ui/graphics/licenses/OFL-Inter.txt", "licenses/OFL-Inter.txt"),
        )
        for profile in (package.PROFILE, package.WINDOW_PROFILE):
            with self.subTest(profile=profile):
                if profile == package.WINDOW_PROFILE:
                    self.window_profile()
                output = self.root / (profile + ".zip")
                self.package_to(output)
                with zipfile.ZipFile(output) as archive:
                    manifest = json.loads(archive.read("manifest.json"))
                    for source, name in notices:
                        expected = (package.ROOT / source).read_bytes()
                        self.assertEqual(archive.read(name), expected)
                        self.assertEqual(manifest["files"][name], {
                            "sha256": hashlib.sha256(expected).hexdigest(),
                            "size_bytes": len(expected),
                        })

    def test_noto_notice_links_or_missing_files_refuse_the_entire_bundle(self):
        repo = self.root / "notice-fixture"
        self.graphics_fixture(repo)
        for source, _ in package.PACKAGE_FILES:
            target = repo / source
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes((package.ROOT / source).read_bytes())
        notice = repo / "ui/native/licenses/NotoSansMono-OFL.txt"
        original = self.root / "outside-notice"
        notice.rename(original)
        notice.symlink_to(original)
        with patch.object(package, "ROOT", repo):
            linked_output = self.root / "linked-notice.zip"
            with self.assertRaisesRegex(ValueError, "regular, single-link"):
                self.package_to(linked_output)
            self.assertFalse(linked_output.exists())
            notice.unlink()
            missing_output = self.root / "missing-notice.zip"
            with self.assertRaises(FileNotFoundError):
                self.package_to(missing_output)
            self.assertFalse(missing_output.exists())

    def test_rejects_changed_or_linked_font_atlas_before_creating_package(self):
        repo = self.root / "font-fixture"
        self.graphics_fixture(repo)
        atlas = repo / "ui/graphics/assets/open-sans-atlas.rle"
        with patch.object(package, "ROOT", repo):
            package.validate_font_provenance()
            original = atlas.read_bytes()
            atlas.write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "provenance"):
                package.validate_font_provenance()
            atlas.write_bytes(original)
            linked = self.root / "atlas-source"
            atlas.rename(linked)
            atlas.symlink_to(linked)
            with self.assertRaisesRegex(ValueError, "regular, single-link"):
                package.validate_font_provenance()

    def test_validates_exact_seven_app_esp_and_embedded_images(self):
        self.assertEqual(self.validated[1]["kernel_feature"], package.PROFILE)

    def test_accepts_session_preview_only_with_the_same_exact_app_and_esp_binding(self):
        self.manifest["kernel_feature"] = package.SESSION_PROFILE
        (self.build / "manifest.json").write_text(json.dumps(self.manifest))
        with patch.object(package, "inspect_user", side_effect=lambda path: {"name": path.stem}):
            _, result = package.validate_build(self.build, verify_source=False)
        self.assertEqual(result["kernel_feature"], package.SESSION_PROFILE)

    def test_package_preserves_the_exact_session_preview_profile(self):
        self.manifest["kernel_feature"] = package.SESSION_PROFILE
        (self.build / "manifest.json").write_text(json.dumps(self.manifest))
        output = self.root / "session-preview.zip"
        self.package_to(output)
        with zipfile.ZipFile(output) as archive:
            manifest = json.loads(archive.read("manifest.json"))
        self.assertEqual(manifest["kernel_feature"], package.SESSION_PROFILE)
        self.assertIn(package.SESSION_PROFILE, manifest["scope"])

    def test_rejects_extra_esp_payload(self):
        (self.esp / "unexpected.txt").write_text("extra")
        with patch.object(package, "inspect_user", side_effect=lambda path: {"name": path.stem}):
            with self.assertRaisesRegex(ValueError, "exactly"):
                package.validate_build(self.build, verify_source=False)

    def test_rejects_changed_userspace_elf(self):
        (self.apps_dir / (package.APP_NAMES[0] + ".elf")).write_bytes(b"changed")
        with patch.object(package, "inspect_user", side_effect=lambda path: {"name": path.stem}):
            with self.assertRaisesRegex(ValueError, "not bound"):
                package.validate_build(self.build, verify_source=False)

    def test_rejects_ambiguous_duplicate_manifest_keys(self):
        (self.build / "manifest.json").write_text('{"kernel_feature":"native-system-materiaal","kernel_feature":"other"}')
        with self.assertRaisesRegex(ValueError, "duplicate JSON key"):
            package.validate_build(self.build, verify_source=False)

    def test_rejects_stale_source(self):
        with patch.object(package, "source_hash", return_value="b" * 64):
            with self.assertRaisesRegex(ValueError, "source fingerprint"):
                package.validate_build(self.build)

    def test_rejects_symlink_in_esp(self):
        target = self.esp / "kernel.elf"
        target.unlink()
        target.symlink_to(self.apps_dir / (package.APP_NAMES[0] + ".elf"))
        with self.assertRaisesRegex(ValueError, "regular"):
            package.validate_build(self.build, verify_source=False)

    def package_to(self, output):
        firmware = self.root / "test-firmware"
        firmware.write_bytes(b"synthetic firmware and license")
        with (
            patch.object(package, "git_commit", return_value="1" * 40),
            patch.object(package, "inspect_user", side_effect=lambda path: {"name": path.stem}),
        ):
            return package.package_bundle(
            build_directory=self.build,
            output=output,
            ovmf_code=firmware,
            ovmf_vars=firmware,
            ovmf_license=firmware,
            ovmf_version="test-ovmf",
            verify_source=False,
            )

    def test_release_notices_cover_the_shipped_components_without_a_private_sbom(self):
        output = self.root / "product.zip"
        self.package_to(output)
        self.assertEqual(release_image_gate.check_package(output), [])
        with zipfile.ZipFile(output) as archive:
            notices = archive.read("licenses/THIRD-PARTY-NOTICES.txt")
            record = json.loads(archive.read("manifest.json"))["files"]["licenses/THIRD-PARTY-NOTICES.txt"]
            self.assertEqual(record["sha256"], hashlib.sha256(notices).hexdigest())
            self.assertIn(b"noto-sans-mono-bitmap", notices)
            self.assertIn(b"licenses/NotoSansMono-OFL.txt", notices)
            self.assertNotIn(b"baryonos:embedded-in", notices)
            self.assertFalse(any(name.endswith(".cdx.json") for name in archive.namelist()))

    def test_changed_font_licence_cannot_be_packaged_against_the_image_record(self):
        output = self.root / "wrong-font.zip"
        original = package.file_record

        def changed(path, label, limit):
            if label == "ui/native/licenses/NotoSansMono-OFL.txt":
                return b"other", {"size_bytes": 5, "sha256": hashlib.sha256(b"other").hexdigest()}
            return original(path, label, limit)

        with patch.object(package, "file_record", side_effect=changed):
            with self.assertRaisesRegex(ValueError, "Packaged font licence"):
                self.package_to(output)
        self.assertFalse(output.exists())

    def test_normalizes_parent_components_before_creating_output(self):
        output = self.root / "unused" / ".." / "packages" / "bundle.zip"
        result = self.package_to(output)
        expected = self.root / "packages" / "bundle.zip"
        self.assertEqual(result["output"], expected.name)
        self.assertTrue(expected.is_file())
        self.assertFalse((self.root / "unused").exists())

    def test_rejects_symlink_before_creating_missing_output_parent(self):
        target = self.root / "target"
        target.mkdir()
        link = self.root / "linked"
        link.symlink_to(target, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "must not traverse symlinks"):
            self.package_to(link / "missing" / "bundle.zip")
        self.assertFalse((target / "missing").exists())

    def test_rechecks_output_parent_after_mkdir(self):
        target = self.root / "target"
        target.mkdir()
        parent = self.root / "packages"
        original_mkdir = Path.mkdir

        def redirected_mkdir(path, *args, **kwargs):
            original_mkdir(path, *args, **kwargs)
            if path == parent:
                path.rmdir()
                path.symlink_to(target, target_is_directory=True)

        with patch.object(Path, "mkdir", autospec=True, side_effect=redirected_mkdir):
            with self.assertRaisesRegex(ValueError, "must not traverse symlinks"):
                self.package_to(parent / "bundle.zip")
        self.assertEqual(list(target.iterdir()), [])

    def test_creates_hash_bound_bundle_and_refuses_overwrite(self):
        source = self.root / "firmware"
        source.mkdir()
        inputs = {}
        for name, data in {
            "ovmf-code.fd": b"ovmf-code",
            "ovmf-vars.fd": b"ovmf-vars",
            "ovmf-license": b"ovmf license",
        }.items():
            path = source / name
            path.write_bytes(data)
            inputs[name] = path
        repo = self.root / "repo"
        (repo / "tools/windows-qemu").mkdir(parents=True)
        (repo / "tools/windows-qemu/Start-BaryonOS.ps1").write_text("launcher")
        (repo / "tools/windows-qemu/Acceleration.ps1").write_text("acceleration helper")
        (repo / "tools/windows-qemu/VarStore.ps1").write_text("variable store helper")
        (repo / "tools/windows-qemu/README.md").write_text("instructions")
        self.graphics_fixture(repo)
        output = self.root / "bundle.zip"
        with (
            patch.object(package, "ROOT", repo),
            patch.object(package, "git_commit", return_value="1" * 40),
            patch.object(package, "inspect_user", side_effect=lambda path: {"name": path.stem}),
        ):
            result = package.package_bundle(
                build_directory=self.build,
                output=output,
                ovmf_code=inputs["ovmf-code.fd"],
                ovmf_vars=inputs["ovmf-vars.fd"],
                ovmf_license=inputs["ovmf-license"],
                ovmf_version="test-ovmf",
                verify_source=False,
            )
            with zipfile.ZipFile(output) as archive:
                manifest = json.loads(archive.read("manifest.json"))
                self.assertEqual(manifest["qemu"]["interactive_acceleration"], "auto-whpx-then-tcg")
                self.assertEqual(manifest["qemu"]["acceptance_acceleration"], "tcg,thread=single")
                self.assertIn("Acceleration.ps1", manifest["files"])
                for name, record in manifest["files"].items():
                    payload = archive.read(name)
                    self.assertEqual(len(payload), record["size_bytes"])
                    self.assertEqual(hashlib.sha256(payload).hexdigest(), record["sha256"])
            self.assertEqual(result["source_commit"], "1" * 40)
            with self.assertRaises(FileExistsError):
                package.package_bundle(
                    build_directory=self.build,
                    output=output,
                    ovmf_code=inputs["ovmf-code.fd"],
                    ovmf_vars=inputs["ovmf-vars.fd"],
                    ovmf_license=inputs["ovmf-license"],
                    ovmf_version="test-ovmf",
                    verify_source=False,
                )
            raced_output = self.root / "raced.zip"
            original_record = package.file_record

            def changed_record(path, label, limit):
                if label == "esp/kernel.elf":
                    path.write_bytes(b"Changed after initial validation")
                return original_record(path, label, limit)

            with patch.object(package, "file_record", side_effect=changed_record):
                with self.assertRaisesRegex(ValueError, "changed while packaging"):
                    package.package_bundle(
                        build_directory=self.build,
                        output=raced_output,
                        ovmf_code=inputs["ovmf-code.fd"],
                        ovmf_vars=inputs["ovmf-vars.fd"],
                        ovmf_license=inputs["ovmf-license"],
                        ovmf_version="test-ovmf",
                        verify_source=False,
                    )
            self.assertFalse(raced_output.exists())

    def test_bundle_is_ovmf_only_and_carries_the_notice_set_licence_texts(self):
        output = self.root / "ovmf-only.zip"
        self.package_to(output)
        notices = json.loads((package.ROOT / package.NOTICE_SET).read_text())["notices"]
        with zipfile.ZipFile(output) as archive:
            names = set(archive.namelist())
            manifest = json.loads(archive.read("manifest.json"))
            for key, name in package.LEGAL_NOTICES:
                with self.subTest(notice=name):
                    digest = hashlib.sha256(archive.read(name)).hexdigest()
                    self.assertEqual(digest, notices[key]["sha256"])
                    self.assertEqual(manifest["files"][name]["sha256"], digest)
        for name in names:
            with self.subTest(name=name):
                self.assertNotIn(name, ("bios-256k.bin", "VGA.rom"))
                self.assertNotIn("seabios", name.casefold())
                self.assertFalse(name.casefold().endswith((".rom", ".bin")))
        self.assertNotIn("seabios", json.dumps(manifest).casefold())
        self.assertEqual(set(manifest["firmware"]), {"ovmf_package_version"})

    def test_changed_or_missing_ovmf_notice_refuses_the_entire_bundle(self):
        repo = self.root / "ovmf-notice-fixture"
        self.graphics_fixture(repo)
        for source, _ in package.PACKAGE_FILES:
            (repo / source).parent.mkdir(parents=True, exist_ok=True)
            (repo / source).write_bytes((package.ROOT / source).read_bytes())
        notice = repo / "docs/legal" / package.LEGAL_NOTICES[1][0]
        original = notice.read_bytes()
        with patch.object(package, "ROOT", repo):
            self.package_to(self.root / "accepted.zip")
            for changed in (original + b"\n", original.replace(b"Apache", b"Apachx", 1)):
                notice.write_bytes(changed)
                output = self.root / "changed-notice.zip"
                with self.subTest(size=len(changed)), self.assertRaisesRegex(ValueError, "notice set"):
                    self.package_to(output)
                self.assertFalse(output.exists())
            notice.write_bytes(original)
            notice_set = repo / package.NOTICE_SET
            recorded = json.loads(notice_set.read_text())
            recorded["notices"][package.LEGAL_NOTICES[0][0]]["sha256"] = "0" * 64
            notice_set.write_text(json.dumps(recorded))
            with self.assertRaisesRegex(ValueError, "notice set"):
                self.package_to(self.root / "changed-set.zip")
            notice_set.unlink()
            with self.assertRaises(FileNotFoundError):
                self.package_to(self.root / "missing-set.zip")
            self.assertFalse((self.root / "missing-set.zip").exists())

    def test_launchers_require_no_seabios_file_and_load_no_vga_option_rom(self):
        for name in ("Start-BaryonOS.ps1", "Test-Launcher.ps1"):
            text = (package.ROOT / "tools/windows-qemu" / name).read_text()
            with self.subTest(launcher=name):
                self.assertNotIn("bios-256k.bin", text)
                self.assertNotIn("VGA.rom", text)
                self.assertNotIn("SeaBIOS", text)
                for _, notice in package.LEGAL_NOTICES:
                    self.assertIn(f'"{notice}"', text)
        launcher = (package.ROOT / "tools/windows-qemu/Start-BaryonOS.ps1").read_text()
        base = launcher[launcher.index("$arguments = @("):launcher.index("$configuration = [ordered]@{")]
        self.assertNotIn('"-bios"', base)
        # 4 MiB keeps the adaptive product loader at the packaged 1280x720 desktop (#1209 slice 1).
        self.assertIn('"-device", "VGA,vgamem_mb=4,romfile=",', base)
        self.assertIn('"-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",', base)


GLOBAL = "8be4df61-93ca-11d2-aa0d-00e098032b8c"
FLOOR = "50402e54-a387-47bc-8f75-dcd79cd0a603"  # boot/loader/src/signed.rs FLOOR_GUID


def var_store(records, size=0x40000):
    """A synthetic authenticated OVMF store: (state, guid, name, data) records, then erased flash."""
    fv = bytearray(0x48)
    fv[0x20:0x28] = struct.pack("<Q", 0x48 + size)
    fv[0x28:0x2C] = b"_FVH"
    fv[0x30:0x32] = struct.pack("<H", 0x48)
    body = bytearray(uuid.UUID("aaf32c78-947b-439a-a180-2e144ec37792").bytes_le
                     + struct.pack("<IBBHI", size, 0x5A, 0xFE, 0, 0))
    for state, guid, name, data in records:
        encoded = (name + "\0").encode("utf-16-le")
        body += (struct.pack("<HBBI8s16sIII", 0x55AA, state, 0, 7, bytes(8), bytes(16), 0, len(encoded), len(data))
                 + uuid.UUID(guid).bytes_le + encoded + data)
        body += b"\xff" * (-len(body) % 4)
    return bytes(fv + body + b"\xff" * (size - len(body)))


def load_option(attributes, description, path, optional=b""):
    """An EFI_LOAD_OPTION: attributes, path length, UCS-2 description, device path, optional data."""
    return struct.pack("<IH", attributes, len(path)) + (description + "\0").encode("utf-16-le") + path + optional


def firmware_app(file_guid):
    """Fv(FvMain)/FvFile(app)/End: how OVMF points a boot entry at one of its own applications."""
    return (b"\x04\x07\x14\x00" + uuid.UUID("7cb8bdc9-f8eb-4f34-aaea-3ee4af6516a1").bytes_le
            + b"\x04\x06\x14\x00" + uuid.UUID(file_guid).bytes_le + b"\x7f\xff\x04\x00")


AUTO_CREATED = uuid.UUID("8108ac4e-9f11-4d59-850e-e21a522c59b2").bytes_le  # EDK2 mBmAutoCreateBootOptionGuid
DISK = b"\x02\x01\x0c\x00\xd0\x41\x03\x0a\x00\x00\x00\x00\x01\x01\x06\x00\x00\x05\x7f\xff\x04\x00"  # PciRoot/Pci(5,0)
SHELL = firmware_app("7c04a583-9e3e-4f1c-ad65-e05268d0b4d1")
BOOT = [  # the live boot entries of the C4 end-state store, as decoded from it
    (0x3F, GLOBAL, "Boot0000", load_option(0x109, "BootManagerMenuApp", firmware_app("eec25bdc-67f2-4d95-b1d5-f81b2039d11d"))),
    (0x3F, GLOBAL, "Boot0001", load_option(0x101, "EFI Firmware Setup", firmware_app("462caa21-7614-4503-836e-8ab6f4662331"))),
    (0x3F, GLOBAL, "Boot0002", load_option(0x1, "UEFI Misc Device", DISK, AUTO_CREATED)),
    (0x3F, GLOBAL, "Boot0004", load_option(0x101, "EFI Internal Shell", SHELL)),
]
BOOT_ORDER = (0x3F, GLOBAL, "BootOrder", struct.pack("<4H", 0, 1, 2, 4))
HELPER = Path(__file__).resolve().parents[1] / "windows-qemu/VarStore.ps1"


def ps_literal(value):
    return "'" + str(value).replace("'", "''") + "'"  # a PowerShell literal string


@unittest.skipUnless(shutil.which("pwsh"), "PowerShell (pwsh) is not installed")
class VarStoreResetTests(unittest.TestCase):
    """#1072: the launcher resets a full store only when the firmware owns every live variable."""

    CHURN = [(0x3C, GLOBAL, "ConOut", bytes(200))] * 700  # deleted records, about 60 % of the store
    # Live device paths sampled from disposable TCG and KVM stores with the bundled OVMF.
    SERIAL = bytes.fromhex("02010c00d041030a0000000001010600001f02010c00d041010500000000030e130000000000"
                           "00c2010000000000080101030a1400d6a015adec8bcf4aa073d01de77e2d88")
    CONSOLES = {
        "ConOut": bytes.fromhex("02010c00d041030a0000000001010600000102030800000101807f010400") + SERIAL + bytes.fromhex("7fff0400"),
        "ConIn": (bytes.fromhex("02010c00d041030a0000000001010600001f02010c00d0410303000000007f010400")
                  + SERIAL + bytes.fromhex("7f010400030f0b00ffffffff0301017fff0400")),
        "ErrOut": SERIAL + bytes.fromhex("7fff0400"),
    }
    LIVE = [(0x3F, GLOBAL, name, data) for name, data in CONSOLES.items()] + [
        (0x3F, "eb704011-1402-11d3-8e77-00a0c969723b", "MTC", bytes(4))]
    LIVE += BOOT + [BOOT_ORDER]

    def decide(self, stores, prelude=""):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            template = root / "template.fd"
            template.write_bytes(var_store([]))
            paths = []
            for index, data in enumerate(stores):
                paths.append(root / f"{index}.fd")
                paths[-1].write_bytes(data)
            setup = f"{prelude}; " if prelude else ""
            command = (f". {ps_literal(HELPER)}; {setup}foreach ($p in @({', '.join(map(ps_literal, paths))})) "
                       f"{{ Update-BaryonOSVarStore -Path $p -Template {ps_literal(template)} | ConvertTo-Json -Compress }}")
            output = subprocess.run(["pwsh", "-NoProfile", "-NonInteractive", "-Command", command],
                                    check=True, capture_output=True, text=True, timeout=120).stdout
            results = [json.loads(line) for line in output.splitlines() if line.strip()]
            self.assertEqual(len(results), len(stores))
            for result, path, data in zip(results, paths, stores):
                after = path.read_bytes()
                self.assertEqual(after, template.read_bytes() if result["Reset"] else data)
            self.assertEqual(sorted(p.name for p in root.iterdir()),
                             sorted(["template.fd"] + [p.name for p in paths]))  # no temporary file left
            return results

    def test_full_firmware_only_store_is_reset(self):
        reordered = (0x3F, GLOBAL, "BootOrder", struct.pack("<4H", 4, 0, 1, 2))  # B: a firmware-only order counts
        results = self.decide([var_store(self.CHURN + self.LIVE), var_store(self.CHURN + self.LIVE[:-1] + [reordered])])
        self.assertEqual([r["Reset"] for r in results], [True, True])

    def test_three_app_ovmf_store_with_both_virtio_devices(self):
        # OVMF generated the same pair on the three-app TCG and KVM boots.
        esp = DISK[:-5] + b"\x02" + DISK[-4:]
        devices = [
            (0x3F, GLOBAL, "Boot0002", load_option(1, "UEFI Misc Device", esp, AUTO_CREATED)),
            (0x3F, GLOBAL, "Boot0003", load_option(1, "UEFI Misc Device 2", DISK, AUTO_CREATED)),
        ]
        order = (0x3F, GLOBAL, "BootOrder", struct.pack("<5H", 0, 1, 2, 3, 4))
        result, = self.decide([var_store(self.CHURN + BOOT[:2] + devices + BOOT[3:] + [order])])
        self.assertTrue(result["Reset"])

    def test_a_runtime_error_during_the_check_keeps_the_store(self):
        # #1072 c7588134435: under the caller's default Continue, PowerShell would skip the failing name check
        # and reset the store; an invalid pattern forces that error on every global variable.
        result, = self.decide([var_store(self.CHURN + self.LIVE)],
                              prelude=f"$ErrorActionPreference = 'Continue'; $BaryonOSFirmwareOwned['{GLOBAL}'] = '('")
        self.assertFalse(result["Reset"])
        self.assertIn("could not be checked", result["Message"])

    def test_boot_entries_the_firmware_did_not_make_keep_the_store(self):
        kept = [
            (0x3F, "Boot0002", load_option(1, "My disk", DISK, AUTO_CREATED)),
            (0x3F, "Boot0002", load_option(1, "UEFI Misc Device", SHELL, AUTO_CREATED)),
            (0x3F, "Boot0002", load_option(0x101, "UEFI Misc Device", DISK, AUTO_CREATED)),
            (0x3F, "Boot0005", load_option(1, "UEFI Misc Device", DISK, AUTO_CREATED)),
            (0x3F, "Boot0005", load_option(0x1, "My disk", DISK)),  # added by hand: no auto-created marker
            (0x3E, "Boot0005", load_option(0x1, "My disk", DISK)),  # in deleted transition, may still be valid
            (0x3F, "Boot0004", load_option(0x101, "Shell", SHELL)),  # firmware application, other description
            (0x3F, "Boot0004", load_option(0x1, "EFI Internal Shell", SHELL)),  # other attributes
            (0x3F, "Boot0002", load_option(0x1, "UEFI Misc Device", DISK, AUTO_CREATED + b"\0\0")),  # more data
            (0x3F, "Boot0002", load_option(0x1, "UEFI Misc Device", DISK, AUTO_CREATED[:15])),  # cut marker
            (0x3F, "Boot0003", struct.pack("<IH", 1, 0) + "AB".encode("utf-16-le")),  # no end of description
            (0x3F, "Boot0003", b"\x01\x00\x00\x00\x00"),  # too short for a load option
        ]
        results = self.decide([var_store(self.CHURN + self.LIVE + [(state, GLOBAL, name, value)])
                               for state, name, value in kept])
        for result, (_, name, _) in zip(results, kept):
            self.assertFalse(result["Reset"])
            self.assertIn(f"'{name}'", result["Message"])

    def test_boot_order_listing_other_entries_keeps_the_store(self):
        order = struct.pack("<5H", 0, 1, 2, 4, 5)
        stores = [
            [(0x3F, GLOBAL, "BootOrder", order)],  # Boot0005 does not exist
            [(0x3C, GLOBAL, "Boot0005", load_option(0x1, "My disk", DISK)), (0x3F, GLOBAL, "BootOrder", order)],
            [(0x3E, GLOBAL, "BootOrder", struct.pack("<4H", 0, 1, 2, 4) + b"\0")],  # odd length
        ]
        results = self.decide([var_store(self.CHURN + self.LIVE[:-1] + extra) for extra in stores])
        for result in results:
            self.assertFalse(result["Reset"])
            self.assertIn("'BootOrder'", result["Message"])

    def test_a_second_launcher_in_the_same_folder_is_refused(self):
        with tempfile.TemporaryDirectory() as folder:
            lock = f"Lock-BaryonOSState -Path {ps_literal(folder)}"
            command = (f". {ps_literal(HELPER)}; $first = {lock}; "
                       f"try {{ ({lock}).Dispose(); 'second lock taken' }} catch {{ $_.Exception.Message }}; "
                       f"$first.Dispose(); ({lock}).Dispose(); 'free again'")
            output = subprocess.run(["pwsh", "-NoProfile", "-NonInteractive", "-Command", command],
                                    check=True, capture_output=True, text=True, timeout=120).stdout
        self.assertEqual(output.splitlines(), [
            "Baryon OS is already running from this folder. Close its QEMU window, then start again.", "free again"])

    def test_store_below_threshold_is_kept_silently(self):
        result, = self.decide([var_store(self.CHURN[:100] + self.LIVE)])
        self.assertEqual(result, {"Reset": False, "Message": None})

    def test_rollback_floor_secure_boot_and_unknown_data_keep_the_store(self):
        kept = [
            [(0x3F, FLOOR, "BaryonOsMinVersion", bytes(8))],
            [(0x3C, FLOOR, "BaryonOsMinVersion", bytes(8))],  # deleted records count too
            [(0x3F, GLOBAL, "PK", bytes(40))],
            [(0x3E, GLOBAL, "conout", bytes(8))],  # names are case-sensitive
            [(0x3F, GLOBAL, "ConOut\n", bytes(8))],  # a trailing newline is not the name (\z, not $)
            [(0x3F, "d719b2cb-3d3a-4596-a3bc-dad00e67656f", "db", bytes(40))],
        ]
        results = self.decide([var_store(self.CHURN + self.LIVE + extra) for extra in kept])
        for result, extra in zip(results, kept):
            self.assertFalse(result["Reset"])
            self.assertIn(extra[0][2], result["Message"])

    def test_custom_console_paths_prevent_reset(self):
        for name, data in self.CONSOLES.items():
            changed = bytearray(data)
            changed[17] ^= 1  # another PCI device on the same bus
            stores = [var_store(self.CHURN + [(state, GLOBAL, name, value)])
                      for state in (0x3F, 0x3E) for value in (changed, data[:-1], b"")]
            for result in self.decide(stores):
                self.assertFalse(result["Reset"], name)
                self.assertIn(name, result["Message"])

    def test_custom_ovmf_settings_are_not_discarded(self):
        changes = [("Timeout", b"\x05\0"), ("Lang", b"nld\0"), ("PlatformLang", b"nl\0"),
                   ("Key0000", bytes(14)), ("Key0002", bytes(14))]
        results = self.decide([var_store(self.CHURN + self.LIVE + [(state, GLOBAL, name, data)])
                               for state in (0x3F, 0x3E) for name, data in changes])
        self.assertTrue(all(not result["Reset"] for result in results))

    def test_unreadable_stores_are_kept(self):
        good = var_store(self.CHURN + self.LIVE)
        truncated = bytearray(good)
        truncated[0x64 + 36:0x64 + 40] = struct.pack("<I", 0x7FFFFFFF)  # name runs past the store
        trailing = bytearray(good)
        trailing[-16] = 0  # bytes after the last record are not erased flash
        odd_state = bytearray(good)
        odd_state[0x64 + 2] = 0x12
        bad_start = bytearray(good)
        last = good.rindex(b"\xaa\x55")  # the final live record, past the threshold
        bad_start[last:last + 2] = b"\x00\x00"
        # A plausible positive length ending exactly before a protected record.
        hidden = bytearray(var_store(self.CHURN + self.LIVE + [(0x3F, FLOOR, "BaryonOsMinVersion", bytes(8))]))
        hidden[0x58:0x5C] = struct.pack("<I", hidden.rindex(b"\xaa\x55") - 0x48)
        roomless = [bytes(hidden)]
        for size in (28, 0):  # 28 once divided by zero and then reset a store holding a floor variable
            store = bytearray(var_store(self.CHURN + self.LIVE + [(0x3F, FLOOR, "BaryonOsMinVersion", bytes(8))]))
            store[0x48 + 16:0x48 + 20] = struct.pack("<I", size)
            roomless.append(bytes(store))
        stores = [bytes(truncated), bytes(trailing), bytes(odd_state), bytes(bad_start), *roomless,
                  good[:0x30000], good[:0x40], b"\x00" * 4096]
        results = self.decide(stores)
        self.assertEqual([r["Reset"] for r in results], [False] * len(stores))
        self.assertTrue(all(r["Message"] for r in results))


if __name__ == "__main__":
    unittest.main()
