import json
import sys
import tempfile
import re
import unittest
import unittest.mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import crate_notices  # noqa: E402

TREE = """\
os-loader v0.1.0 (/work/boot/loader) |
r-efi v7.2.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later
hkdf v0.13.0 (/work/services/keyring/vendor/hkdf-0.13.0) | MIT OR Apache-2.0
ui-core v0.1.0 (/work/crates/ui-core) |
curve25519-dalek-derive v0.1.1 (proc-macro) | MIT/Apache-2.0
sha2 v0.10.9 | MIT OR Apache-2.0
sha2 v0.10.9 (*) | MIT OR Apache-2.0
"""


def notices(*entries):
    return {"crates": [{"name": n, "version": v, "profile": p} for n, v, p in entries]}


class CrateNoticeTests(unittest.TestCase):
    def test_registry_and_vendored_crates_count_first_party_and_proc_macros_do_not(self):
        self.assertEqual(crate_notices.third_party(TREE, Path("/work")),
                         {("r-efi", "7.2.0"), ("hkdf", "0.13.0"), ("sha2", "0.10.9")})

    def test_only_a_vendor_directory_inside_the_repository_counts(self):
        tree = "ui-core v0.1.0 (/vendor/work/crates/ui-core) |\n"
        self.assertEqual(crate_notices.third_party(tree, Path("/vendor/work")), set())
        self.assertEqual(crate_notices.third_party(tree, Path("/elsewhere")), {("ui-core", "0.1.0")})
        sibling = "smoltcp v0.14.0 (/work/services/net-stack-vendor/smoltcp-0.14.0) |\n"
        self.assertEqual(crate_notices.third_party(sibling, Path("/work")),
                         {("smoltcp", "0.14.0")})
        first_party = "helper v0.1.0 (/work/services/build-vendor/helper) |\n"
        self.assertEqual(crate_notices.third_party(first_party, Path("/work")), set())
        nested = "helper v0.1.0 (/work/app/net-stack-vendor/helper) |\n"
        self.assertEqual(crate_notices.third_party(nested, Path("/work")), set())

    def test_a_linked_crate_missing_from_the_notices_fails(self):
        missing, stale = crate_notices.compare({"A": {("r-efi", "7.2.0"), ("zeroize", "1.9.2")}, "B": set()},
                                               notices(("r-efi", "7.2.0", "A")))
        self.assertEqual(missing, [f"zeroize@1.9.2 (profile A) is linked but not in {crate_notices.NOTICES}"])
        self.assertEqual(stale, [])

    def test_a_new_version_is_a_new_crate(self):
        missing, _ = crate_notices.compare({"A": {("r-efi", "7.3.0")}, "B": set()}, notices(("r-efi", "7.2.0", "A")))
        self.assertEqual(len(missing), 1)

    def test_signed_boot_may_use_a_package_entry_but_not_the_reverse(self):
        listed = notices(("sha2", "0.10.9", "A"), ("ml-dsa", "0.1.3", "B"))
        missing, _ = crate_notices.compare({"A": {("sha2", "0.10.9")}, "B": {("sha2", "0.10.9"), ("ml-dsa", "0.1.3")}},
                                           listed)
        self.assertEqual(missing, [])
        missing, stale = crate_notices.compare({"A": {("sha2", "0.10.9"), ("ml-dsa", "0.1.3")}, "B": set()}, listed)
        self.assertEqual(missing, [f"ml-dsa@0.1.3 (profile A) is linked but not in {crate_notices.NOTICES}"])
        self.assertIn("ml-dsa@0.1.3 is listed as profile B but the package (A) links it", stale)

    def test_entries_no_build_links_are_stale_not_failures(self):
        missing, stale = crate_notices.compare({"A": set(), "B": set()}, notices(("old", "1.0.0", "A")))
        self.assertEqual((missing, stale), ([], ["old@1.0.0 (profile A) is listed but no build links it"]))

    def test_every_embedded_sdk_package_is_scanned(self):
        packages = crate_notices.sdk_packages()
        for package in ("window-session", "image-viewer", "keyring", "volume-docs"):
            self.assertIn(package, packages)
        for package in packages:
            self.assertTrue((crate_notices.ROOT / "sdk/examples" / package / "Cargo.toml").is_file(), package)

    def test_the_window_net_services_are_scanned(self):
        # native-window-session-net (packaged) embeds the network and settings services through tools/build.py.
        self.assertEqual(crate_notices.service_packages(), ["network-service", "settings-volume"])
        # settings-volume's build.py also names its TEST-only test-write-fault (#1198), which adds
        # no crate; the over-approximate scan covers it too.
        for package, features in (("network-service", "native"), ("settings-volume", "native,test-write-fault")):
            self.assertIn(package, crate_notices.sdk_packages())
            self.assertEqual(crate_notices.build_features(package), features)
        # The WINDOW_NET_FEATURES block of tools/build.py must embed nothing beyond these two builders.
        source = (crate_notices.ROOT / "tools/build.py").read_text(encoding="utf-8")
        start = source.index("        if kernel_feature in WINDOW_NET_FEATURES:\n")
        block = source[start:].splitlines()[1:]
        body = "\n".join(next(iter([block[:i] for i, line in enumerate(block)
                                     if line.strip() and len(line) - len(line.lstrip()) <= 8]), block))
        self.assertEqual(sorted(set(re.findall(r"\b(build_[a-z_]+)\(", body))),
                         ["build_network_service", "build_settings_service"])

    def test_sdk_elves_are_scanned_with_the_features_their_build_passes(self):
        # image-viewer links its heap allocator only under `native`; without it a crate escapes the check.
        self.assertIn("native", crate_notices.build_features("image-viewer").split(","))
        self.assertIn("auth-principal", crate_notices.build_features("window-session").split(","))
        calls = []
        with unittest.mock.patch.object(crate_notices, "tree", lambda args, root: calls.append(args) or set()):
            crate_notices.link_sets()
        sdk = [args for args in calls if "--manifest-path" in args]
        self.assertEqual(len(sdk), len(crate_notices.sdk_packages()))
        for args in sdk:
            self.assertIn("native", args[args.index("--features") + 1].split(","), args)

    def test_an_empty_sdk_list_stops_the_scan(self):
        with unittest.mock.patch.object(crate_notices, "sdk_packages", lambda root: []), \
                unittest.mock.patch.object(crate_notices, "tree", lambda args, root: set()), \
                self.assertRaises(SystemExit):
            crate_notices.link_sets()

    def test_the_shipped_text_must_name_every_crate_and_copyright_line(self):
        listed = {"crates": [{"name": "subtle", "version": "2.6.1", "copyright": ["Copyright (c) 2016-2017 A"]},
                             {"name": "r-efi", "version": "7.2.0", "copyright": ["Copyright (C) 2017 B"]}]}
        text = "subtle 2.6.1\nCopyright (c) 2016-2017 A\nr-efi 7.2.1\n"
        self.assertEqual(crate_notices.text_gaps(listed, text), [
            f"r-efi@7.2.0 has no 'r-efi 7.2.0' line in {crate_notices.TEXT}",
            f"r-efi@7.2.0 copyright line missing from {crate_notices.TEXT}: Copyright (C) 2017 B"])

    def test_a_copyright_line_must_be_a_whole_line_in_the_crates_own_section(self):
        listed = {"crates": [{"name": "subtle", "version": "2.6.1", "copyright": ["Copyright (c) 2016 A"]},
                             {"name": "r-efi", "version": "7.2.0", "copyright": ["Copyright (C) 2017 B"]}]}
        text = "subtle 2.6.1\n  Copyright (C) 2017 B\nr-efi 7.2.0\n  Copyright (c) 2016 A and others\n"
        self.assertEqual(crate_notices.text_gaps(listed, text), [
            f"subtle@2.6.1 copyright line missing from {crate_notices.TEXT}: Copyright (c) 2016 A",
            f"r-efi@7.2.0 copyright line missing from {crate_notices.TEXT}: Copyright (C) 2017 B"])

    def test_features_with_underscores_are_read_from_build_py(self):
        with tempfile.TemporaryDirectory() as tmp:
            example = Path(tmp) / "sdk/examples/demo"
            example.mkdir(parents=True)
            (example / "Cargo.toml").write_text('[package]\nname = "demo"\n[features]\nnet_stack = []\nother = []\n')
            (example / "build.py").write_text('FEATURES = "net_stack"\n')
            self.assertEqual(crate_notices.build_features("demo", Path(tmp)), "net_stack")

    def test_the_sign_in_kernel_links_only_crates_with_a_notice(self):
        # Issue 1832: this profile alone reached a procedural macro through `update-core`.
        linked = crate_notices.tree(["-p", "os-kernel", "--target", crate_notices.KERNEL_TARGET,
                                     "--features", "native-sign-in"])
        listed = json.loads((crate_notices.ROOT / crate_notices.NOTICES).read_text(encoding="utf-8"))["crates"]
        self.assertIn("ed25519-dalek", {name for name, _ in linked})
        self.assertLessEqual(linked, {(c["name"], c["version"]) for c in listed})

    def test_the_committed_notice_text_covers_the_committed_inventory(self):
        root = crate_notices.ROOT
        listed = json.loads((root / crate_notices.NOTICES).read_text(encoding="utf-8"))
        self.assertEqual(crate_notices.text_gaps(listed, (root / crate_notices.TEXT).read_text(encoding="utf-8")), [])


if __name__ == "__main__":
    unittest.main()
