#!/usr/bin/env python3
"""Host tests for tools/sbom.py on a fixture repository and on this checkout; no build or QEMU."""
from __future__ import annotations

import hashlib
import io
import json
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from common import ROOT  # noqa: E402
from sbom import (FONT_ATLASES, FONT_RECORD, LICENCE_RECORD, QUANTUM_DIR, QUANTUM_RECORD,  # noqa: E402
                  SbomError, build, bundle, record_licences, record_quantum)

A = "a" * 64
B = "b" * 64
CRATES_IO = 'source = "registry+https://github.com/rust-lang/crates.io-index"\n'


def lock(*packages: str) -> str:
    return "version = 4\n" + "".join(f"\n[[package]]\n{p}" for p in packages)


def reg(name: str, version: str, digest: str) -> str:
    return f'name = "{name}"\nversion = "{version}"\n{CRATES_IO}checksum = "{digest}"\n'


def crate(name: str, version: str, manifest: str, extra: dict[str, str] | None = None) -> bytes:
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz") as archive:
        for path, text in {"Cargo.toml": manifest, **(extra or {})}.items():
            data = text.encode()
            info = tarfile.TarInfo(f"{name}-{version}/{path}")
            info.size = len(data)
            archive.addfile(info, io.BytesIO(data))
    return buffer.getvalue()


def atlases(source: str = "fonts/F.ttf", digest: str = A) -> dict[str, str]:
    files = {}
    for atlas, record in FONT_ATLASES.items():
        files[atlas] = f"{atlas} rows\n"
        files[record] = json.dumps({"font": "F", "version": "1", "source": source, "sha256": digest,
                                    "license": "OFL-1.1",
                                    "data_sha256": hashlib.sha256(files[atlas].encode()).hexdigest()})
    return files


OFL = "This Font Software is licensed under the SIL Open Font License, Version 1.1.\n"


def fonts(**files: str) -> dict[str, str]:
    """Font files plus a FONT_RECORD row and an OFL notice for each, as the repository keeps them."""
    out, rows = {}, []
    for path, text in files.items():
        stem = Path(path).name.split("[")[0].rsplit(".", 1)[0]
        notice = f"{Path(path).parent.as_posix()}/OFL-{stem}.txt"
        out |= {path: text, notice: OFL}
        rows += [f"| `{Path(path).name}` | x | `{hashlib.sha256(text.encode()).hexdigest()}` |",
                 f"| `OFL-{stem}.txt` | `{hashlib.sha256(OFL.encode()).hexdigest()}` |"]
    return {**out, FONT_RECORD: "\n".join(rows) + "\n"}


class Fixture(unittest.TestCase):
    def repo(self, files: dict[str, str]) -> Path:
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        for path, text in {**atlases(), **files}.items():
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(text, encoding="utf-8")
        subprocess.run(["git", "init", "-q", str(root)], check=True)
        self.commit(root)
        return root

    @staticmethod
    def commit(root: Path) -> str:
        git = ["git", "-C", str(root), "-c", "user.name=t", "-c", "user.email=t@example.invalid",
               "-c", "commit.gpgsign=false"]
        subprocess.run([*git, "add", "."], check=True)
        subprocess.run([*git, "commit", "-q", "--allow-empty", "-m", "fixture"], check=True)
        return subprocess.run([*git, "rev-parse", "HEAD"], check=True, capture_output=True, text=True).stdout.strip()

    def test_components_dedupe_licences_and_vendor(self):
        vendor = "svc/vendor/hmac-0.13.0/"
        root = self.repo({
            "Cargo.lock": lock(reg("cc", "1.0.0", A), 'name = "kernel"\nversion = "0.1.0"\n'),
            "svc/Cargo.lock": lock(reg("cc", "1.0.0", A), reg("zz", "2.0.0", B)),
            vendor + "Cargo.toml": '[package]\nname = "hmac"\nversion = "0.13.0"\nlicense = "MIT OR Apache-2.0"\n',
            vendor + "Cargo.lock": lock(reg("upstream-only", "9.9.9", A)),
            vendor + "src/lib.rs": "// patched\n",
            "svc/vendor/upstream/hmac-0.13.0.crate": "upstream archive\n",
        })
        sbom = build(root)
        refs = [c["bom-ref"] for c in sbom["components"] if c["type"] != "file"]
        self.assertEqual(refs, ["pkg:cargo/cc@1.0.0", "pkg:cargo/zz@2.0.0", "vendored:svc/vendor/hmac-0.13.0"])
        cc = sbom["components"][0]
        self.assertEqual(cc["hashes"], [{"alg": "SHA-256", "content": A}])
        self.assertEqual([p["value"] for p in cc["properties"] if p["name"] == "baryon:lockfile"],
                         ["Cargo.lock", "svc/Cargo.lock"])
        self.assertNotIn("licenses", cc)
        hmac = sbom["components"][2]
        self.assertEqual(hmac["licenses"], [{"expression": "MIT OR Apache-2.0"}])
        # Patched code carries no upstream purl; the upstream release is its ancestor.
        self.assertNotIn("purl", hmac)
        upstream = hashlib.sha256(b"upstream archive\n").hexdigest()
        self.assertEqual(hmac["pedigree"]["ancestors"], [{
            "type": "library", "name": "hmac", "version": "0.13.0", "purl": "pkg:cargo/hmac@0.13.0",
            "hashes": [{"alg": "SHA-256", "content": upstream}]}])
        props = {p["name"]: p["value"] for p in sbom["metadata"]["properties"]}
        self.assertEqual((props["baryon:lockfiles"], props["baryon:first-party-crates"]), ("2", "1"))
        head = sbom["metadata"]["component"]["version"]
        # The recorded commit binds the bytes: a working-tree edit changes nothing, a commit does.
        before = hmac["hashes"][0]["content"]
        (root / vendor / "src/lib.rs").write_text("// patched again\n", encoding="utf-8")
        self.assertEqual(build(root), sbom)
        after = self.commit(root)
        moved = build(root)
        self.assertEqual(moved["metadata"]["component"]["version"], after)
        self.assertNotEqual(moved["components"][2]["hashes"][0]["content"], before)
        self.assertEqual(build(root, source_commit=head), sbom)

    def test_vendored_path_package_is_not_first_party(self):
        root = self.repo({
            "Cargo.lock": lock('name = "app"\nversion = "0.1.0"\n', 'name = "hmac"\nversion = "0.13.0"\n'),
            "v/vendor/hmac-0.13.0/Cargo.toml": '[package]\nname = "hmac"\nversion = "0.13.0"\nlicense = "MIT"\n',
            "v/vendor/upstream/hmac-0.13.0.crate": "x\n",
        })
        props = {p["name"]: p["value"] for p in build(root)["metadata"]["properties"]}
        self.assertEqual(props["baryon:first-party-crates"], "1")

    def test_rejects_unfaithful_records(self):
        cases = {
            "checksum differs": {"Cargo.lock": lock(reg("cc", "1.0.0", A)), "b/Cargo.lock": lock(reg("cc", "1.0.0", B))},
            "malformed checksum": {"Cargo.lock": lock(reg("cc", "1.0.0", "A" * 64))},
            "unsupported source": {"Cargo.lock": lock('name = "g"\nversion = "1.0.0"\nsource = "git+https://x/y#abc"\n')},
            "expected 4": {"Cargo.lock": "version = 3\n"},
            "needs package name": {"Cargo.lock": lock(), "v/vendor/x/Cargo.toml": '[package]\nname = "x"\nversion = "1.0.0"\n'},
            "no tracked Cargo.lock": {"README": "x\n"},
            "no upstream archive": {"Cargo.lock": lock(),
                                    "v/vendor/x/Cargo.toml": '[package]\nname = "x"\nversion = "1.0.0"\nlicense = "MIT"\n'},
        }
        for message, files in cases.items():
            with self.subTest(message), self.assertRaisesRegex(SbomError, message):
                build(self.repo(files))
        with self.assertRaisesRegex(SbomError, "unknown revision"):
            build(self.repo({"Cargo.lock": lock()}), source_commit="no-such-revision")

    def test_font_atlases_carry_hash_verified_sources(self):
        font = "font bytes\n"
        good = hashlib.sha256(font.encode()).hexdigest()
        files = {"Cargo.lock": lock(), **atlases(digest=good), **fonts(**{"fonts/F.ttf": font})}
        found = [c for c in build(self.repo(files))["components"]
                 if c["type"] == "file" and c["bom-ref"] != "file:fonts/F.ttf"]
        self.assertEqual(sorted(c["bom-ref"] for c in found), sorted(f"file:{a}" for a in FONT_ATLASES))
        for c in found:
            self.assertEqual(c["licenses"], [{"expression": "OFL-1.1"}])
            self.assertEqual(c["pedigree"]["ancestors"][0]["hashes"][0]["content"], good)
            self.assertIn({"name": "baryon:source-verified-in-tree", "value": "fonts/F.ttf"}, c["properties"])
        # An untracked (host-provided) source is recorded, not verified.
        props = build(self.repo({"Cargo.lock": lock()}))["components"][0]["properties"]
        self.assertIn({"name": "baryon:source-verified-in-tree", "value": "none"}, props)
        atlas = next(iter(FONT_ATLASES))
        for message, extra in {"differs from its recorded": {**fonts(**{"fonts/F.ttf": "other\n"})},
                               "differs from ui/": {atlas: "changed\n"}}.items():
            with self.subTest(message), self.assertRaisesRegex(SbomError, message):
                build(self.repo({**files, **extra}))


    def test_design_fonts_bind_to_the_record_and_their_notice(self):
        files = {"Cargo.lock": lock(), **fonts(**{"ui/design/fonts/A[wght].ttf": "a\n"})}
        files |= {"docs/pages/assets/A[wght].ttf": "a\n", "docs/pages/assets/OFL-A.txt": OFL + " \n"}
        found = {c["bom-ref"]: c for c in build(self.repo(files))["components"] if c["bom-ref"].endswith(".ttf")}
        self.assertEqual(sorted(found), ["file:docs/pages/assets/A[wght].ttf", "file:ui/design/fonts/A[wght].ttf"])
        match = {ref: {p["name"]: p["value"] for p in c["properties"]}["baryon:notice-matches-record"]
                 for ref, c in found.items()}
        # A copy elsewhere binds by identical bytes; its own notice is reported, not assumed identical.
        self.assertEqual(match, {"file:docs/pages/assets/A[wght].ttf": "no", "file:ui/design/fonts/A[wght].ttf": "yes"})
        self.assertTrue(all(c["licenses"] == [{"expression": "OFL-1.1"}] for c in found.values()))
        for message, extra in {"is not the one": {"ui/design/fonts/A[wght].ttf": "changed\n"},
                               "no OFL 1.1 notice": {"docs/pages/assets/OFL-A.txt": "Apache-2.0\n"},
                               "differs from ui/": {"ui/design/fonts/OFL-A.txt": OFL + "edited\n"},
                               "but no ui/": {FONT_RECORD: None}}.items():
            with self.subTest(message), self.assertRaisesRegex(SbomError, message):
                broken = {k: v for k, v in {**files, **extra}.items() if v is not None}
                build(self.repo(broken))

    def test_build_tools_are_exact_pins(self):
        req = "# note\nPyYAML==6.0.3 \\\n    --hash=sha256:" + A + " --hash=sha256:" + B + "\n"
        files = {"Cargo.lock": lock(), "rust-toolchain.toml": '[toolchain]\nchannel = "1.2.3"\n',
                 ".github/workflows/ci.yml": "x:\n  node-version: 24.0.1\n  run: cargo +1.2.3 test\n",
                 ".github/actions/py/requirements.txt": req, "docs/package.json": "{}"}
        refs = {c["bom-ref"]: c for c in build(self.repo(files))["components"]}
        self.assertEqual(refs["tool:rust@1.2.3"]["properties"][0]["value"], ".github/workflows/ci.yml, rust-toolchain.toml")
        self.assertIn("tool:node@24.0.1", refs)
        yaml = refs["pkg:pypi/pyyaml@6.0.3"]
        self.assertEqual([h["content"] for h in yaml["hashes"]], [A, B])
        self.assertNotIn("licenses", yaml)
        for message, extra in {"not an exact version": {"rust-toolchain.toml": '[toolchain]\nchannel = "stable"\n'},
                               "node pin '24'": {".github/workflows/ci.yml": "node-version: 24\n"},
                               "exact, hash-pinned": {".github/actions/py/requirements.txt": "PyYAML>=6\n"},
                               "hash-pinned requirement": {".github/actions/py/requirements.txt": "PyYAML==6.0.3\n"},
                               "declares Node": {"docs/package.json": '{"dependencies": {"x": "1"}}'}}.items():
            with self.subTest(message), self.assertRaisesRegex(SbomError, message):
                build(self.repo({**files, **extra}))

    def test_registry_licences_come_from_hash_verified_archives(self):
        cache = Path(self.enterContext(tempfile.TemporaryDirectory()))
        archives = {("cc", "1.0.0"): crate("cc", "1.0.0", '[package]\nlicense = "MIT/Apache-2.0"\n'),
                    ("zz", "2.0.0"): crate("zz", "2.0.0", '[package]\nlicense = "Zlib"\n')}
        for (name, version), data in archives.items():
            (cache / f"{name}-{version}.crate").write_bytes(data)
        cc, zz = (hashlib.sha256(data).hexdigest() for data in archives.values())
        root = self.repo({"Cargo.lock": lock(reg("cc", "1.0.0", cc), reg("zz", "2.0.0", zz))})
        record = record_licences(cache, root)
        self.assertEqual([(c["name"], c["license_declared"], c["license"], c["sha256"]) for c in record["crates"]],
                         [("cc", "MIT/Apache-2.0", "MIT OR Apache-2.0", cc), ("zz", "Zlib", "Zlib", zz)])
        # Without the record nothing is guessed; with it the licence is attached.
        self.assertNotIn("licenses", build(root)["components"][0])
        (root / LICENCE_RECORD).parent.mkdir(parents=True)
        (root / LICENCE_RECORD).write_text(json.dumps(record), encoding="utf-8")
        self.commit(root)
        sbom = build(root)
        self.assertEqual([c["licenses"] for c in sbom["components"] if c["type"] != "file"],
                         [[{"expression": "MIT OR Apache-2.0"}], [{"expression": "Zlib"}]])
        props = {p["name"]: p["value"] for p in sbom["metadata"]["properties"]}
        self.assertEqual(props["baryon:registry-licences-recorded"], "2/2")
        # A record that names other bytes than the lockfile is refused.
        record["crates"][1]["sha256"] = A
        (root / LICENCE_RECORD).write_text(json.dumps(record), encoding="utf-8")
        self.commit(root)
        with self.assertRaisesRegex(SbomError, "differs from the lockfile"):
            build(root)

    def test_licence_record_rejects_unverified_archives(self):
        good = crate("cc", "1.0.0", '[package]\nlicense = "MIT"\n')
        cases = {
            "no archive": None,
            "archive SHA-256 differs": crate("cc", "1.0.0", '[package]\nlicense = "GPL-3.0"\n'),
            "no license field": crate("cc", "1.0.0", '[package]\nlicense-file = "LICENSE"\n'),
            "ambiguous legacy": crate("cc", "1.0.0", '[package]\nlicense = "MIT/Apache-2.0 AND BSD-3-Clause"\n'),
            "has no cc-1.0.0/Cargo.toml": crate("other", "1.0.0", "[package]\n"),
        }
        for message, data in cases.items():
            with self.subTest(message):
                cache = Path(self.enterContext(tempfile.TemporaryDirectory()))
                if data is not None:
                    (cache / "cc-1.0.0.crate").write_bytes(data)
                digest = hashlib.sha256(good if message == "archive SHA-256 differs" else data or good).hexdigest()
                root = self.repo({"Cargo.lock": lock(reg("cc", "1.0.0", digest))})
                with self.assertRaisesRegex(SbomError, message):
                    record_licences(cache, root)


    def test_quantum_licence_texts_bind_to_the_registry_archive(self):
        texts = {"LICENSE-MIT": "MIT text\n", "LICENSE-APACHE": "Apache text\n"}
        data = crate("qq", "1.0.0", "[package]\n", texts)
        cache = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (cache / "qq-1.0.0.crate").write_bytes(data)
        tree = f"{QUANTUM_DIR}qq-1.0.0/"
        root = self.repo({"Cargo.lock": lock(reg("qq", "1.0.0", hashlib.sha256(data).hexdigest())),
                          **{tree + path: text for path, text in texts.items()}})
        with self.assertRaisesRegex(SbomError, f"no {QUANTUM_RECORD}"):
            build(root)
        record = record_quantum(cache, root)
        self.assertEqual(sorted(record["crates"][0]["files"]), ["LICENSE-APACHE", "LICENSE-MIT"])
        (root / QUANTUM_RECORD).parent.mkdir(parents=True)
        (root / QUANTUM_RECORD).write_text(json.dumps(record), encoding="utf-8")
        self.commit(root)
        props = {p["name"]: p["value"] for p in build(root)["components"][0]["properties"]}
        self.assertEqual((props["baryon:licence-texts"], props["baryon:licence-texts-identity"]),
                         (tree.rstrip("/"), QUANTUM_RECORD))
        # Any drift of the tracked texts from the record is refused, offline.
        (root / tree / "LICENSE-MIT").write_text("edited\n", encoding="utf-8")
        self.commit(root)
        with self.assertRaisesRegex(SbomError, "tracked files differ"):
            build(root)
        with self.assertRaisesRegex(SbomError, "differs from the registry archive"):
            record_quantum(cache, root)
        (root / tree / "NOTICE").write_text("extra\n", encoding="utf-8")
        (root / tree / "LICENSE-MIT").write_text(texts["LICENSE-MIT"], encoding="utf-8")
        self.commit(root)
        with self.assertRaisesRegex(SbomError, "not in the registry archive"):
            record_quantum(cache, root)
        (root / f"{QUANTUM_DIR}other-2.0.0").mkdir()
        (root / f"{QUANTUM_DIR}other-2.0.0/LICENSE").write_text("x\n", encoding="utf-8")
        self.commit(root)
        with self.assertRaisesRegex(SbomError, "not inside .* locked registry crate"):
            build(root)


class Checkout(unittest.TestCase):
    def test_this_checkout_is_complete_and_deterministic(self):
        first = build(ROOT)
        self.assertEqual(json.dumps(first, sort_keys=True), json.dumps(build(ROOT), sort_keys=True))
        vendored = [c for c in first["components"] if c["bom-ref"].startswith("vendored:")]
        self.assertGreaterEqual(len(vendored), 3)
        self.assertTrue(all(c.get("licenses") and c["pedigree"]["ancestors"] and "purl" not in c for c in vendored))
        refs = {c["bom-ref"] for c in first["components"]}
        self.assertTrue({"tool:rust@1.100.0", "tool:python@3.12.12", "tool:node@24.22.1",
                         "pkg:pypi/pyyaml@6.0.3"} <= refs)
        self.assertEqual(len([r for r in refs if r.startswith(("file:ui/design/fonts/", "file:docs/pages/assets/"))]), 7)
        registry = [c for c in first["components"] if c["bom-ref"].startswith("pkg:cargo/")]
        self.assertGreater(len(registry), 100)
        # New lockfile entries stay unrecorded until the record is regenerated; none is guessed.
        recorded = [c for c in registry if "licenses" in c]
        self.assertGreater(len(recorded), 100)
        atlas = {c["name"]: c["licenses"][0]["expression"] for c in first["components"] if c["name"].endswith(".rle")}
        self.assertEqual(atlas, {"open-sans-atlas.rle": "Apache-2.0", "inter-atlas.rle": "OFL-1.1"})
        bound = [c for c in registry if any(p["name"] == "baryon:licence-texts" for p in c["properties"])]
        self.assertEqual(len(bound), 11)


class Bundle(unittest.TestCase):
    FILES = {"OVMF_CODE.fd": b"code", "OVMF_VARS.template.fd": b"vars", "bios-256k.bin": b"bios",
             "VGA.rom": b"vga", "licenses/OVMF-COPYRIGHT": b"o", "licenses/SeaBIOS-COPYRIGHT": b"s",
             "esp/kernel.elf": b"k", "esp/EFI/BOOT/BOOTX64.EFI": b"l", "Start-NieuwOS.ps1": b"p"}

    def zip(self, files: dict[str, bytes], edit=lambda manifest: None) -> Path:
        manifest = {"source_commit": "c" * 40, "source_sha256": A, "kernel_feature": "f",
                    "firmware": {"ovmf_package_version": "2024.02-2ubuntu0.10", "seabios_package_version": "1.16.3-2"},
                    "files": {n: {"sha256": hashlib.sha256(d).hexdigest(), "size_bytes": len(d)} for n, d in files.items()}}
        edit(manifest)
        path = Path(self.enterContext(tempfile.TemporaryDirectory())) / "bundle.zip"
        with zipfile.ZipFile(path, "w") as archive:
            for name, data in {**files, "manifest.json": json.dumps(manifest).encode()}.items():
                archive.writestr(name, data)
        return path

    def test_full_and_ovmf_only_bundles(self):
        sbom = bundle(self.zip(self.FILES))
        firmware = {c["name"]: (c["group"], c["version"]) for c in sbom["components"] if c["type"] == "firmware"}
        self.assertEqual(firmware["OVMF_CODE.fd"], ("ovmf", "2024.02-2ubuntu0.10"))
        self.assertEqual(firmware["VGA.rom"], ("seabios", "1.16.3-2"))
        self.assertEqual(len(sbom["components"]), len(self.FILES))
        self.assertEqual(sbom["metadata"]["component"]["version"], "c" * 40)
        ovmf_only = {n: d for n, d in self.FILES.items() if "SeaBIOS" not in n and n not in ("bios-256k.bin", "VGA.rom")}
        sbom = bundle(self.zip(ovmf_only, lambda m: m["firmware"].pop("seabios_package_version")))
        self.assertEqual({c["group"] for c in sbom["components"] if c["type"] == "firmware"}, {"ovmf"})

    def test_fails_closed(self):
        cases = {
            "unclassified": self.zip({**self.FILES, "model.gguf": b"weights"}),
            "hash": self.zip(self.FILES, lambda m: m["files"]["VGA.rom"].update(sha256=B)),
            "unlisted": self.zip(self.FILES, lambda m: m["files"].pop("esp/kernel.elf")),
            "version": self.zip(self.FILES, lambda m: m["firmware"].pop("seabios_package_version")),
            "notice": self.zip({n: d for n, d in self.FILES.items() if n != "licenses/OVMF-COPYRIGHT"}),
            "commit": self.zip(self.FILES, lambda m: m.update(source_commit="HEAD")),
        }
        for case, path in cases.items():
            with self.subTest(case), self.assertRaises(SbomError):
                bundle(path)


if __name__ == "__main__":
    unittest.main()
