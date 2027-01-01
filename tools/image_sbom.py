#!/usr/bin/env python3
"""Generate a CycloneDX 1.5 SBOM of one built OS image (R03 item 3; owner decision A-R6).

Input is the build manifest tools/build.py writes ($NOS_BUILD_DIR/manifest.json) and the
ESP it describes. The SBOM is bound to that build, fail-closed:
- the checkout is clean and its source hash equals the manifest's source_sha256, so the
  recorded HEAD commit is the source of the image;
- the ESP holds exactly the loader and the kernel, each with the manifest's SHA-256;
- every user ELF the manifest records as embedded maps to the SDK package that builds it.
The third-party crates are the per-image link set: `cargo tree -e normal` (as
tools/crate_notices.py runs it) of the loader with the manifest's loader feature, the kernel
with its kernel feature, and each embedded SDK package with the features its build passes.
Each linked library needs a unique registry or vendored source at the image commit.
The package inventory uses docs/legal/j20-crate-notices.json. Private signed-desktop-test
images also require the exact additional loader inventory in signed-desktop-test-crates.json.
A missing crate name or version stops the SBOM. Compiled font data is listed.
The private bundle inventory adds the packaged OVMF files and
notices after the cold runner validates the ZIP. It does not enumerate firmware internals.

Per A-R6 the output is kept in private local storage: this tool writes a file or stdout,
never uploads, and CI does not publish it.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tomllib
from pathlib import Path
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parent))

import crate_notices  # noqa: E402
import package_windows_qemu  # noqa: E402
import sbom_sources as sbom  # noqa: E402
from common import ROOT, sha256, source_hash  # noqa: E402

ESP_FILES = {"EFI/BOOT/BOOTX64.EFI": "loader", "kernel.elf": "kernel"}
# Embedded ELFs tools/build.py records outside materiaal.apps, and the SDK package that builds each.
SERVICE_PACKAGES = {"network_service": "network-service", "network_client": "network-service",
                    "settings_service": "settings-volume"}
HEX64 = re.compile(r"[0-9a-f]{64}")


class ImageSbomError(ValueError):
    """The image cannot be described faithfully; never emit a partial SBOM."""


def elf_packages(root: Path = ROOT) -> dict[str, str]:
    """ELF name -> SDK package, from the ("package", "elf", "NOS_..._ELF") specifications."""
    text = (root / "tools/build_materiaal.py").read_text(encoding="utf-8")
    pairs = re.findall(r'\(\s*"([a-z0-9-]+)",\s*"([a-z0-9-]+)",\s*"NOS_[A-Z0-9_]+_ELF"\s*\)', text)
    return {elf: package for package, elf in pairs}


def bound_commit(root: Path, source_sha256: str) -> str:
    """HEAD, when the checkout is clean and still hashes to the image's source."""
    def git(*args: str) -> str:
        return subprocess.run(["git", "-C", str(root), *args], check=True, capture_output=True, text=True).stdout
    if git("status", "--porcelain"):
        raise ImageSbomError("the checkout has uncommitted or untracked changes")
    if source_hash(root) != source_sha256:
        raise ImageSbomError("the checkout's source hash differs from the manifest's source_sha256")
    head = git("rev-parse", "HEAD").strip()
    if not re.fullmatch(r"[0-9a-f]{40}", head):
        raise ImageSbomError("git returned an invalid commit")
    return head


def digest(record: object, what: str) -> str:
    value = record.get("sha256") if isinstance(record, dict) else None
    if not isinstance(value, str) or not HEX64.fullmatch(value):
        raise ImageSbomError(f"{what} has no SHA-256 in the manifest")
    return value


# Manifest keys that carry no embedded ELF. Any other top-level key is a probe or test report whose ELFs
# this tool does not map, so such an image is refused rather than described without them.
METADATA_KEYS = {"schema_version", "profile", "kernel_feature", "loader_feature", "source_fingerprint_version",
                 "source_sha256", "loader", "kernel", "sdk_runtime", "document_session", "image_version", "trial",
                 "trial_computer"}
# materiaal keys that are not ELF records; every other key must be a SERVICE_PACKAGES entry. An allowlist,
# because some reports carry their hash under another name (qsim_job: binary_sha256).
MATERIAAL_REPORT_KEYS = {"passed", "native_runtime_performed", "probe_controller", "hid_synthetic_probe"}
# Kernel-feature families whose user ELFs tools/build.py embeds without recording them in the manifest.
UNRECORDED_ELF_FAMILIES = ("m3", "m4", "m5", "m6a", "m6b", "m6c")
# Font data compiled in verbatim (include_bytes! statics): listed when its exact bytes are in an ESP file.
ASSETS = "ui/graphics/assets"
# (name, licence, licence text the distributed package must carry: tools/package_windows_qemu.py)
FONT_ASSETS = {"open-sans-atlas.rle": ("Open Sans 1.10 coverage atlas", "Apache-2.0",
                                       "ui/graphics/licenses/Apache-2.0.txt"),
               "inter-atlas.rle": ("Inter 4.001 coverage atlas", "OFL-1.1", "ui/graphics/licenses/OFL-Inter.txt"),
               **{f"letters-{name}.bnls": (f"Inter 4.001 letter set, {name}", "OFL-1.1",
                                           "ui/graphics/licenses/OFL-Inter.txt")
                  for name in ("latin", "greek", "cyrillic")}}
FIRST_PARTY_ASSETS = {"orbital-icons.a8", "orbital-mark.rgba", "orbital-particles.a8", "orbital-shadow.a8"}
# Crates whose glyph data carries a licence other than the crate's code licence.
FONT_DATA_CRATES = {"noto-sans-mono-bitmap": ("OFL-1.1", "ui/native/licenses/NotoSansMono-OFL.txt")}


def licence_text(source: str, root: Path) -> tuple[str, str]:
    """(packaged path, SHA-256) of a font licence text; refuses one the package does not ship."""
    shipped = dict(package_windows_qemu.GRAPHICS_FILES)
    if source not in shipped or not (root / source).is_file():
        raise ImageSbomError(f"font licence text {source} is not in the distributed set")
    return shipped[source], sha256(root / source)


def hashed_paths(value: object, path: tuple = ()):
    """Every manifest path whose record carries a sha256: each one is an image part to account for."""
    if isinstance(value, dict):
        if "sha256" in value:
            yield path
        for key, item in value.items():
            yield from hashed_paths(item, path + (key,))
    elif isinstance(value, list):
        for index, item in enumerate(value):
            yield from hashed_paths(item, path + (index,))


def embedded(manifest: dict, root: Path) -> list[tuple[str, str, str]]:
    """(ELF name, SHA-256, SDK package) for every user ELF the manifest records; refuses an image with
    an embedded ELF that is unrecorded, recorded where this tool does not look, or mapped to no package."""
    feature = manifest.get("kernel_feature") or ""
    if any(family in feature for family in UNRECORDED_ELF_FAMILIES):
        raise ImageSbomError(f"profile {feature!r} embeds user ELFs the manifest does not record")
    unknown = sorted(set(manifest) - METADATA_KEYS - {"materiaal", "format_app"})
    if unknown:
        raise ImageSbomError(f"manifest sections {unknown} are not covered by the image SBOM")
    section = manifest.get("materiaal") or {}
    if not isinstance(section, dict) or not isinstance(section.get("apps", []), list):
        raise ImageSbomError("manifest materiaal is not an object with an apps list")
    extra = sorted(set(section) - MATERIAAL_REPORT_KEYS - {"apps"} - set(SERVICE_PACKAGES))
    if extra:
        raise ImageSbomError(f"materiaal entries {extra} are not covered by the image SBOM")
    packages = elf_packages(root)
    found, accounted = [], {("loader",), ("kernel",)}
    for index, app in enumerate(section.get("apps", [])):
        name = app.get("name") if isinstance(app, dict) else None
        if name not in packages:
            raise ImageSbomError(f"embedded app {name!r} maps to no SDK package")
        found.append((name, digest(app, f"app {name}"), packages[name]))
        accounted.add(("materiaal", "apps", index))
    for key in SERVICE_PACKAGES:
        if key in section:
            found.append((key, digest(section[key], key), SERVICE_PACKAGES[key]))
            accounted.add(("materiaal", key))
    if "format_app" in manifest:  # A-FMT-1: replaces the calculator in the image
        app = manifest["format_app"]
        name = app.get("name") if isinstance(app, dict) else None
        if name not in packages:
            raise ImageSbomError(f"format app {name!r} maps to no SDK package")
        found.append((name, digest(app, "format_app"), packages[name]))
        accounted.add(("format_app",))
    stray = [path for path in hashed_paths(manifest) if path not in accounted]
    if stray:
        raise ImageSbomError(f"embedded ELF at {'.'.join(map(str, stray[0]))} maps to no SDK package")
    names = [name for name, _, _ in found]
    if len(names) != len(set(names)):
        raise ImageSbomError("an embedded ELF is recorded twice")
    return sorted(found)


def read(path: Path) -> bytes:
    try:
        return path.read_bytes()
    except OSError as error:
        raise ImageSbomError(f"cannot read {path.name}: {error.strerror}") from error


def fonts(blobs: dict[str, bytes], root: Path) -> list[tuple]:
    """(asset, name, licence, SHA-256, ESP files holding its exact bytes, licence text) per font in this image;
    refuses an asset file it cannot classify, so new font data cannot ship unlisted."""
    # Only provenance metadata is exempt; any other file, JSON included, must be classified.
    present = sorted(p.name for p in (root / ASSETS).iterdir() if not p.name.endswith("-provenance.json"))
    unknown = sorted(set(present) - set(FONT_ASSETS) - FIRST_PARTY_ASSETS)
    if unknown:
        raise ImageSbomError(f"assets {unknown} are neither a listed font nor first-party artwork")
    found = []
    for asset, (name, licence, text) in sorted(FONT_ASSETS.items()):
        data = read(root / ASSETS / asset)
        hosts = [path for path, blob in blobs.items() if data in blob]
        if hosts:
            found.append((asset, name, licence, sha256(root / ASSETS / asset), hosts, licence_text(text, root)))
    return found


def link_set(manifest: dict, packages: set[str], root: Path) -> set[tuple[str, str]]:
    def features(key):  # null: tools/build.py builds the default features, without --features
        return ["--features", manifest[key]] if manifest[key] else []
    linked = crate_notices.tree(["-p", "os-loader", "--target", crate_notices.LOADER_TARGET,
                                 *features("loader_feature")], root)
    linked |= crate_notices.tree(["-p", "os-kernel", "--target", crate_notices.KERNEL_TARGET,
                                  *features("kernel_feature")], root)
    for package in sorted(packages):
        features = crate_notices.build_features(package, root)
        linked |= crate_notices.tree(["--manifest-path", f"sdk/examples/{package}/Cargo.toml",
                                      "--target", crate_notices.KERNEL_TARGET,
                                      *(["--features", features] if features else [])], root)
    return linked


TEST_INVENTORY = "docs/legal/signed-desktop-test-crates.json"


def signed_test_entries(root: Path, packaged: set[tuple[str, str]]) -> dict:
    """Bind the additional TEST-only records to the loader tree and the locked archives."""
    data = json.loads((root / TEST_INVENTORY).read_text(encoding="utf-8"))
    profile = "signed-desktop-test"
    if data["profile"] != profile:
        raise ImageSbomError("wrong TEST loader inventory profile")
    loader = crate_notices.tree(["-p", "os-loader", "--target", crate_notices.LOADER_TARGET,
                                 "--features", profile], root)
    lock = tomllib.loads((root / "Cargo.lock").read_text(encoding="utf-8"))
    checksums = {(p["name"], p["version"]): p["checksum"] for p in lock["package"]
                 if p.get("source") == sbom.CRATES_IO}
    extra = {}
    for entry in data["crates"]:
        key = entry["name"], entry["version"]
        if key in extra or key in packaged:
            raise ImageSbomError("duplicate TEST loader licence record")
        if not HEX64.fullmatch(entry["sha256"]) or checksums.get(key) != entry["sha256"]:
            raise ImageSbomError("TEST loader archive differs from Cargo.lock")
        extra[key] = dict(entry, profile=profile)
    if extra.keys() != loader - packaged:
        raise ImageSbomError("TEST loader inventory differs from linked dependencies")
    return extra


def third_party(manifest: dict, elves: list[tuple[str, str, str]], blobs: dict[str, bytes], root: Path,
                *, private_image: bool = False) -> list[dict]:
    """The licence-bearing image components shared by the private SBOM and public package."""
    font_data = fonts(blobs, root)
    notices = json.loads((root / crate_notices.NOTICES).read_text(encoding="utf-8"))
    licences = {(c["name"], c["version"]): c for c in notices["crates"]}
    if private_image and manifest["loader_feature"] == "signed-desktop-test":
        licences.update(signed_test_entries(root, set(licences)))
    linked = link_set(manifest, {package for _, _, package in elves}, root)
    missing = sorted(linked - set(licences))
    if missing:
        raise ImageSbomError("linked crates absent from the notice inventory: "
                             + ", ".join(f"{n}@{v}" for n, v in missing))

    components = [{"type": "data", "bom-ref": f"font:{asset}", "name": name,
                    "hashes": [{"alg": "SHA-256", "content": value}],
                    "licenses": [{"expression": licence}],
                    "properties": [{"name": "baryonos:source", "value": f"{ASSETS}/{asset}"}]
                    + [{"name": "baryonos:embedded-in", "value": host} for host in hosts]
                    + [{"name": "baryonos:licence-text", "value": f"{text[0]} sha256:{text[1]}"}]}
                   for asset, name, licence, value, hosts, text in font_data]
    for name, version in sorted(linked):
        entry = licences[(name, version)]
        if not all(isinstance(entry.get(key), str) and entry[key].strip() for key in ("elected", "upstream_licence")):
            raise ImageSbomError(f"incomplete licence record for {name}@{version}")
        font_licence = []
        if name in FONT_DATA_CRATES:
            licence, text = FONT_DATA_CRATES[name][0], licence_text(FONT_DATA_CRATES[name][1], root)
            font_licence = [{"name": "baryonos:font-data-licence", "value": licence},
                            {"name": "baryonos:licence-text", "value": f"{text[0]} sha256:{text[1]}"}]
        components.append({
            "type": "library", "name": name, "version": version,
            # The offered licence, as upstream declares it; the election is a separate J record.
            "licenses": [{"expression": entry["upstream_licence"]}],
            "properties": [{"name": "baryonos:elected-licence", "value": entry["elected"]},
                           {"name": "baryonos:notice-profile", "value": entry["profile"]}] + font_licence,
        })
    return components


def bind_sources(components: list[dict], root: Path, commit: str, packages: set[str]) -> None:
    # Resolve only the workspaces in link_set. Diagnostics can use an upstream
    # release whose patched counterpart is the only one linked into the image.
    tree = sbom.Tree(root, commit)
    locks = {"Cargo.lock"}  # link_set always includes os-loader and os-kernel from the root workspace.
    for package in packages:
        lock = f"sdk/examples/{package}/Cargo.lock"
        locks.add(lock if lock in tree.files else "sdk/Cargo.lock")
    registry, _ = sbom.crates(tree, sorted(locks))
    sources = registry + sbom.vendored(tree)
    for component in components:
        if component["type"] != "library":
            continue
        name, version = component["name"], component["version"]
        matches = [s for s in sources if s["name"] == name and s["version"] == version]
        if len(matches) != 1:
            raise ImageSbomError(f"{name}@{version}: expected one package source, found {len(matches)}")
        source = matches[0]
        # A patched crate has the upstream purl only on its ancestor.
        component.update({k: source[k] for k in ("bom-ref", "hashes", "purl", "pedigree") if k in source})


def build(manifest_path: Path, esp: Path, root: Path = ROOT) -> dict:
    try:
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise ImageSbomError(f"unreadable manifest ({type(error).__name__})") from None
    if not isinstance(manifest, dict) or manifest.get("schema_version") != 1:
        raise ImageSbomError("manifest is not schema_version 1")
    for key in ("profile", "source_sha256"):
        if not isinstance(manifest.get(key), str) or not manifest[key]:
            raise ImageSbomError(f"manifest has no {key}")
    for key in ("kernel_feature", "loader_feature"):  # null is the default profile
        if key not in manifest or not (manifest[key] is None or isinstance(manifest[key], str) and manifest[key]):
            raise ImageSbomError(f"manifest has no {key}")
    commit = bound_commit(root, manifest["source_sha256"])

    if not esp.is_dir():
        raise ImageSbomError("--esp is not a directory")
    files = sorted(p.relative_to(esp).as_posix() for p in esp.rglob("*") if p.is_file() or p.is_symlink())
    if files != sorted(ESP_FILES):
        raise ImageSbomError(f"ESP files {files} are not exactly {sorted(ESP_FILES)}")
    image = []
    for path, role in sorted(ESP_FILES.items()):
        expected = digest(manifest.get(role), role)
        if (esp / path).is_symlink() or sha256(esp / path) != expected:
            raise ImageSbomError(f"esp/{path} does not match the manifest's {role} SHA-256")
        image.append((path, expected))

    elves = embedded(manifest, root)
    components = [{"type": "file", "bom-ref": f"esp:{path}", "name": path,
                   "hashes": [{"alg": "SHA-256", "content": value}]} for path, value in image]
    components += [{"type": "file", "bom-ref": f"elf:{name}", "name": name,
                    "hashes": [{"alg": "SHA-256", "content": value}],
                    "properties": [{"name": "baryonos:sdk-package", "value": package},
                                   {"name": "baryonos:embedded-in", "value": "kernel.elf"}]}
                   for name, value, package in elves]
    blobs = {path: read(esp / path) for path in sorted(ESP_FILES)}
    components += third_party(manifest, elves, blobs, root, private_image=True)
    bind_sources(components, root, commit, {package for _, _, package in elves})
    return {
        "bomFormat": "CycloneDX", "specVersion": "1.5", "version": 1,
        "metadata": {
            "component": {"type": "operating-system", "bom-ref": "baryonos", "name": "Baryon OS",
                          "version": commit, "licenses": [{"expression": sbom.PROJECT_LICENCE}]},
            "properties": [
                {"name": "baryonos:scope", "value": "per-image link set of one built image"},
                {"name": "baryonos:profile", "value": manifest["profile"]},
                {"name": "baryonos:kernel-feature", "value": manifest["kernel_feature"] or "default"},
                {"name": "baryonos:loader-feature", "value": manifest["loader_feature"] or "default"},
                {"name": "baryonos:source-sha256", "value": manifest["source_sha256"]},
                {"name": "baryonos:first-party", "value": "first-party code (not listed): the project licence; versions up to cut-off "
                                                          f"{sbom.MPL_CUT_OFF} of files in the repository's MPL-2.0 file register keep their "
                                                          "earlier MPL-2.0 grant; that grant is not part of this expression"},
                {"name": "baryonos:not-covered", "value": "firmware, model data (R03 item 2)"},
            ],
        },
        "components": components,
    }


def bundle(manifest: dict, archive_sha256: str, manifest_sha256: str, image_sha256: str) -> dict:
    """Inventory the exact records returned by validate_product_bundle, after checking every ZIP member."""
    # Adapt the archived bundle inventory to the current OVMF-only product. Classify
    # by exact name so an unrelated payload cannot enter under the licences prefix.
    roles = {
        "OVMF_CODE.fd": "firmware", "OVMF_VARS.template.fd": "firmware template",
        "boot.img": "read-only boot disk", "volume.empty.img": "generated empty volume",
        "licenses/OVMF-COPYRIGHT": "licence notice", "licenses/THIRD-PARTY-NOTICES.txt": "notice index",
        **{"esp/" + name: role for name, role in ESP_FILES.items()},
        **{name: "launcher" if name.endswith(".ps1") else "documentation"
           for _, name in package_windows_qemu.PACKAGE_FILES},
        **{name: "notice or provenance" for _, name in
           package_windows_qemu.LEGAL_NOTICES + package_windows_qemu.graphics_files(manifest["kernel_feature"])},
    }
    files = manifest["files"]
    if set(files) != set(roles):
        raise ImageSbomError("Missing or unclassified product bundle file")
    firmware = manifest.get("firmware")
    version = firmware.get("ovmf_package_version") if isinstance(firmware, dict) else None
    if not isinstance(version, str) or not version.strip():
        raise ImageSbomError("Missing OVMF package version")

    components = []
    for name, role in sorted(roles.items()):
        record = files[name]
        props = [{"name": "baryonos:role", "value": role},
                 {"name": "baryonos:size-bytes", "value": str(record["size_bytes"])}]
        component = {"type": "file", "bom-ref": f"bundle:{name}", "name": name,
                     "hashes": [{"alg": "SHA-256", "content": digest(record, name)}], "properties": props}
        if name in ("OVMF_CODE.fd", "OVMF_VARS.template.fd"):
            component.update(group="ovmf", version=version)
            if name == "OVMF_CODE.fd":
                component["type"] = "firmware"
            props.append({"name": "baryonos:licence-notice", "value": "licenses/OVMF-COPYRIGHT"})
        components.append(component)
    return {
        "bomFormat": "CycloneDX", "specVersion": "1.5", "version": 1,
        "metadata": {
            "component": {"type": "application", "bom-ref": "bundle", "name": "Baryon OS QEMU bundle",
                          "version": manifest["source_commit"],
                          "hashes": [{"alg": "SHA-256", "content": archive_sha256}]},
            "properties": [
                {"name": "baryonos:source-sha256", "value": manifest["source_sha256"]},
                {"name": "baryonos:manifest-sha256", "value": manifest_sha256},
                {"name": "baryonos:image-sbom-sha256", "value": image_sha256},
                {"name": "baryonos:kernel-feature", "value": manifest["kernel_feature"] or "default"},
                {"name": "baryonos:scope", "value": "Packaged files only. Firmware internals and host QEMU excluded."},
            ],
        },
        "components": components,
    }


def check_account_elfs(kernel: bytes, components: list[dict]) -> None:
    """Compare the multiset of embedded bytes with the private TEST inventory.

    In this profile each included ELF64 file ends with its section header table.
    The outer kernel starts at zero. Never use a later build's loose app files.
    This checks contents, not which process ran or how app names were assigned.
    """
    magic = b"\x7fELF\x02\x01\x01"
    expected = [c["hashes"][0]["content"] for c in components if c["bom-ref"].startswith("elf:")]
    if not kernel.startswith(magic) or not expected:
        raise ImageSbomError("missing account kernel or embedded ELF inventory")
    pos = 1
    actual = []
    while (start := kernel.find(magic, pos)) != -1:
        if len(kernel) - start < 64:
            raise ImageSbomError("truncated embedded ELF header")
        offset, = struct.unpack_from("<Q", kernel, start + 40)
        size, count = struct.unpack_from("<HH", kernel, start + 58)
        pos = start + offset + size * count
        if offset < 64 or size != 64 or not count or pos > len(kernel):
            raise ImageSbomError("invalid embedded ELF section table")
        actual.append(hashlib.sha256(memoryview(kernel)[start:pos]).hexdigest())
    if sorted(actual) != sorted(expected):
        raise ImageSbomError("embedded ELF contents do not match the account inventory")


def account_medium() -> dict:
    """Inventory the three TEST payloads produced by run_installer_service.py --account --build.

    This private report describes the build inputs checked against the USB image.
    It does not attest a successful boot or verify the production signing chain.
    """
    import run_installer_service as service

    medium = service.medium
    frozen = source_hash()
    medium.require_build(frozen, service.FEATURE, account=True)
    usb = medium.OUT / "medium.img"
    digest_before = sha256(usb)
    service.install_disk.check_medium(usb, medium.MEDIUM)
    images = {}
    with TemporaryDirectory() as directory:
        # Validate and inventory the same snapshot even if a later build replaces the inputs.
        product = Path(directory)
        esp = product / "esp-installer"
        (esp / "EFI/BOOT").mkdir(parents=True)
        for name in ("esp-installer/EFI/BOOT/BOOTX64.EFI", "s2.elf", "s2.bin", "i2.elf", "i2.bin",
                     "a2.elf", "a2.bin", "copy-account.bin"):
            shutil.copyfile(service.rpb.OUT / name, product / name)
        service.check_account_inputs(usb, product=product)
        # Recovery has its own role manifest but must carry the same account kernel.
        for role, name in (("installer", "s2"), ("release", "i2"), ("recovery", "a2")):
            profile = "signed-installer" if role == "installer" else "signed-release"
            feature = service.FEATURE if role == "installer" else medium.RELEASE_FEATURE
            shutil.copyfile(product / f"{name}.elf", esp / "kernel.elf")
            doc = build(medium.BUILD / "logs" / f"build-{profile}-manifest.json", esp)
            props = {p["name"]: p["value"] for p in doc["metadata"]["properties"]}
            if (props["baryonos:loader-feature"] != "signed-desktop-test"
                    or props["baryonos:kernel-feature"] != feature or props["baryonos:profile"] != profile
                    or props["baryonos:source-sha256"] != frozen):
                raise ImageSbomError(f"unexpected {role} build profile or source")
            check_account_elfs((esp / "kernel.elf").read_bytes(), doc["components"])
            images[role] = doc
    if sha256(usb) != digest_before:
        raise ImageSbomError("account medium changed during inventory")
    return {"schema_version": 1, "medium_sha256": digest_before, "images": images}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--account-medium", action="store_true",
                        help="inventory the TEST --account build under NOS_BUILD_DIR instead of one ESP")
    parser.add_argument("--manifest", type=Path, help="the build manifest.json of the image")
    parser.add_argument("--esp", type=Path, help="the ESP directory the manifest describes")
    parser.add_argument("--output", type=Path, help="write the SBOM here (private local storage) instead of stdout")
    args = parser.parse_args(argv)
    if args.account_medium:
        if args.manifest or args.esp:
            parser.error("--account-medium cannot be combined with --manifest or --esp")
    elif not (args.manifest and args.esp):
        parser.error("supply --manifest and --esp, or --account-medium")
    try:
        report = account_medium() if args.account_medium else build(args.manifest, args.esp)
        text = json.dumps(report, indent=2, sort_keys=True) + "\n"
    except (ValueError, RuntimeError, subprocess.CalledProcessError, OSError) as error:
        print(f"image-sbom: {error}", file=sys.stderr)
        if args.output:  # never leave an earlier SBOM where this image's was asked for
            args.output.unlink(missing_ok=True)
        return 1
    if args.output:
        partial = args.output.with_name(args.output.name + ".partial")
        partial.write_text(text, encoding="utf-8")
        os.replace(partial, args.output)
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
