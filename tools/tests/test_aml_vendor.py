"""The interpreter for the tables of a computer maker contains `unsafe` code of others: only its own process may link it."""
import hashlib
import re
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HOME = "drivers/aml"
VENDOR = ROOT / HOME / "vendor/rust-osdev-acpi"
# The process that reads battery and lid comes here once it exists; never the kernel or the loader.
ALLOWED = {f"{HOME}/Cargo.toml", f"{HOME}/vendor/rust-osdev-acpi/Cargo.toml"}
NAMES = {"acpi", "aml-reader"}


def links_it(manifest: Path, text: str) -> bool:
    """Whether any dependency or patch table of the manifest, renamed or not, reaches drivers/aml."""
    def tables(node):
        for key, value in node.items():
            if isinstance(value, dict):
                if key.endswith("dependencies"):
                    yield value
                elif key == "patch":
                    yield from value.values()
                yield from tables(value)
    for table in tables(tomllib.loads(text)):
        for name, value in table.items():
            value = value if isinstance(value, dict) else {}
            path = (manifest.parent / value.get("path", ".")).resolve()
            if value.get("package", name) in NAMES or ("path" in value and path.is_relative_to(ROOT / HOME)):
                return True
    return False


class AmlVendor(unittest.TestCase):
    def test_only_its_own_process_links_it(self):
        found = {path.relative_to(ROOT).as_posix() for path in ROOT.rglob("Cargo.toml")
                 if not re.search(r"/(target|build)/", path.as_posix())
                 and links_it(path, path.read_text(encoding="utf-8"))}
        self.assertLessEqual(found, ALLOWED)
        self.assertIn(f"{HOME}/Cargo.toml", found, "the search finds the one that is allowed")

    def test_no_other_lockfile_names_it(self):
        found = {path.relative_to(ROOT).as_posix() for path in ROOT.rglob("Cargo.lock")
                 if not re.search(r"/(target|build)/", path.as_posix())
                 and NAMES & {package["name"] for package in
                              tomllib.loads(path.read_text(encoding="utf-8")).get("package", [])}}
        self.assertEqual(found, {f"{HOME}/Cargo.lock"})

    def test_a_renamed_dependency_is_found(self):
        kernel = ROOT / "kernel/Cargo.toml"
        for text in ('[dependencies]\nx = { package = "aml-reader", path = "../drivers/aml" }',
                     '[target.x86_64-unknown-none.dependencies]\nx = { path = "../drivers/aml/vendor/rust-osdev-acpi" }',
                     '[patch.crates-io]\nacpi = { path = "../drivers/aml/vendor/rust-osdev-acpi" }',
                     '[workspace.dependencies]\naml-reader = { path = "../drivers/aml" }'):
            self.assertTrue(links_it(kernel, text), text)
        self.assertFalse(links_it(kernel, '[dependencies]\nacpi-power = { path = "../drivers/acpi-power" }'))

    def test_the_licences_are_the_recorded_ones(self):
        readme = (VENDOR / "README.md").read_text(encoding="utf-8")
        for name in ("LICENCE-MIT", "LICENCE-APACHE"):
            digest = hashlib.sha256((VENDOR / name).read_bytes()).hexdigest()
            self.assertIn(f"| `{name}` | `{digest}` |", readme)

    def test_the_archive_of_the_source_is_the_recorded_one(self):
        digest = hashlib.sha256((VENDOR.parent / "upstream/acpi-7.0.0-pre2.crate").read_bytes()).hexdigest()
        self.assertIn(digest, (VENDOR / "README.md").read_text(encoding="utf-8"))

    def test_our_own_part_forbids_unsafe(self):
        self.assertIn("#![forbid(unsafe_code)]", (ROOT / HOME / "src/lib.rs").read_text(encoding="utf-8").splitlines())


if __name__ == "__main__":
    unittest.main()
