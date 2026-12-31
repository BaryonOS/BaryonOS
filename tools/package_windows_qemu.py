#!/usr/bin/env python3
"""Package the inspected native desktop profiles for QEMU on Windows."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import tempfile
import zipfile

import volume_disk
from build_users import inspect_user
from common import BUILD, ROOT, sha256, source_hash
from hw_inventory_image import product_image

PROFILE = "native-system-materiaal"
WINDOW_PROFILE = "native-window-session"
# FR-N01 Friday candidate: the same window session plus the resident DHCP network service.
WINDOW_NET_PROFILE = "native-window-session-net"
EXTRA_APP_NAMES = ("image-viewer-app", "table-editor-app", "diagnostics-help-app")
NETWORK_PROFILES = (WINDOW_NET_PROFILE,)
# Resident services every network window profile binds (#1198 part D adds the settings service).
NETWORK_SERVICES = ("network_service", "settings_service")
WINDOW_PROFILES = (WINDOW_PROFILE, *NETWORK_PROFILES)
APP_NAMES = (
    "desktop-init",
    "keyring-service",
    "volume-service",
    "materiaal-app",
    "native-compositor",
    "input-source",
    "input-policy",
)
WINDOW_APP_NAMES = (
    "keyring-service", "volume-service", "materiaal-app", "input-source",
    "input-policy", "window-init", "window-compositor", "calculator-app",
)
HEX = re.compile(r"[0-9a-f]{64}")
MAX_FIRMWARE_BYTES = 32 * 1024 * 1024
MAX_LICENSE_BYTES = 1024 * 1024
PACKAGE_FILES = (
    ("tools/windows-qemu/Start-BaryonOS.ps1", "Start-BaryonOS.ps1"),
    ("tools/windows-qemu/Acceleration.ps1", "Acceleration.ps1"),
    ("tools/windows-qemu/VarStore.ps1", "VarStore.ps1"),
    ("tools/windows-qemu/README.md", "README.md"),
)
# OVMF-only bundle (docs/legal/j20-d2-distribution-repair.md): no SeaBIOS bytes, so the
# edk2 and OpenSSL licence texts are the firmware notices. The crate notices cover every third-party
# Rust crate linked into the loader, kernel and embedded user ELFs (tools/crate_notices.py checks
# that inventory against the link sets). Each text must match its sha256 in the notice set.
NOTICE_SET = "docs/legal/j20-d2-notice-set.json"
LEGAL_NOTICES = (
    ("j20-ovmf-edk2-License.txt", "licenses/OVMF-edk2-License.txt"),
    ("j20-ovmf-openssl-LICENSE.txt", "licenses/OVMF-OpenSSL-LICENSE.txt"),
    ("j20-crate-notices.txt", "licenses/THIRD-PARTY-CRATES.txt"),
)
GRAPHICS_FILES = (
    ("ui/graphics/THIRD-PARTY.md", "licenses/OpenSans-NOTICE.md"),
    ("ui/graphics/licenses/Apache-2.0.txt", "licenses/OpenSans-Apache-2.0.txt"),
    # The notice also covers the opt-in Inter atlas and names this exact path.
    ("ui/graphics/licenses/OFL-Inter.txt", "licenses/OFL-Inter.txt"),
    ("ui/locales/LICENSE-Unicode-3.0.txt", "licenses/CLDR-Unicode-3.0.txt"),
    ("docs/third-party/licenses/xkeyboard-config.txt", "licenses/xkeyboard-config.txt"),
    ("ui/graphics/README.md", "licenses/Native-graphics-README.md"),
    ("ui/graphics/assets/font-provenance.json", "licenses/OpenSans-font-provenance.json"),
    # Both native apps also retain the fixed Noto Mono document/calculator
    # raster. Ship its original font and crate notices alongside Open Sans.
    ("ui/native/THIRD-PARTY.md", "licenses/NotoSansMono-NOTICE.md"),
    ("ui/native/licenses/NotoSansMono-OFL.txt", "licenses/NotoSansMono-OFL.txt"),
    ("ui/native/licenses/noto-sans-mono-bitmap-MIT.txt", "licenses/noto-sans-mono-bitmap-MIT.txt"),
)


def graphics_files(kernel_feature: str | None) -> tuple[tuple[str, str], ...]:
    if kernel_feature == WINDOW_NET_PROFILE:
        return GRAPHICS_FILES + (("services/image-codec/THIRD-PARTY.md", "licenses/image-codec-NOTICE.md"),)
    return GRAPHICS_FILES


def regular_file(path: Path, label: str, limit: int) -> Path:
    details = path.lstat()
    if not stat.S_ISREG(details.st_mode) or details.st_nlink != 1:
        raise ValueError(f"{label} must be a regular, single-link file")
    if not 0 < details.st_size <= limit:
        raise ValueError(f"{label} has an invalid size")
    return path


def load_json(path: Path, label: str, limit: int = 4 * 1024 * 1024) -> dict:
    def unique_object(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError(f"{label} contains a duplicate JSON key")
            result[key] = value
        return result

    regular_file(path, label, limit)
    value = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_object)
    if not isinstance(value, dict):
        raise ValueError(f"{label} must contain a JSON object")
    return value


def check_esp(build: Path, manifest: dict) -> dict[str, str]:
    esp = build / "esp"
    if not stat.S_ISDIR(esp.lstat().st_mode):
        raise ValueError("ESP must be a real directory")
    expected = {
        "kernel.elf": manifest["kernel"]["sha256"],
        "EFI/BOOT/BOOTX64.EFI": manifest["loader"]["sha256"],
    }
    files = set()
    for path in esp.rglob("*"):
        details = path.lstat()
        relative = path.relative_to(esp).as_posix()
        if stat.S_ISDIR(details.st_mode):
            if relative not in {"EFI", "EFI/BOOT"}:
                raise ValueError(f"Unexpected ESP directory: {relative}")
        elif stat.S_ISREG(details.st_mode) and details.st_nlink == 1:
            files.add(relative)
        else:
            raise ValueError(f"Linked or special ESP entry: {relative}")
    if files != set(expected):
        raise ValueError("ESP must contain exactly the inspected loader and kernel")
    for relative, digest in expected.items():
        path = regular_file(esp / relative, f"ESP {relative}", MAX_FIRMWARE_BYTES)
        if not isinstance(digest, str) or not HEX.fullmatch(digest) or sha256(path) != digest:
            raise ValueError(f"ESP artifact differs from its manifest: {relative}")
    return expected


def validate_build(build_directory: Path, *, verify_source: bool = True) -> tuple[Path, dict]:
    build = build_directory.resolve(strict=True)
    if not stat.S_ISDIR(build.lstat().st_mode):
        raise ValueError("Build path must be a real directory")
    manifest = load_json(build / "manifest.json", "build manifest")
    window_session = manifest.get("kernel_feature") in WINDOW_PROFILES
    # #1209 slice 1: the product profiles (net, apps) carry the adaptive loader.
    expected_loader = (("desktop-product" if manifest.get("kernel_feature") in NETWORK_PROFILES else "desktop-mode")
                       if window_session else "framebuffer")
    names = WINDOW_APP_NAMES if window_session else APP_NAMES
    if manifest.get("kernel_feature") == WINDOW_NET_PROFILE:
        # Embedded, but only a start from the installation medium runs it.
        names += ("installer-service", *EXTRA_APP_NAMES)
    if (manifest.get("kernel_feature") not in (PROFILE, *WINDOW_PROFILES)
            or manifest.get("loader_feature") != expected_loader
            or manifest.get("source_fingerprint_version") != 3
            or type(manifest.get("source_fingerprint_version")) is not int
            or not isinstance(manifest.get("source_sha256"), str)
            or not HEX.fullmatch(manifest["source_sha256"])):
        raise ValueError("Build manifest is not a supported interactive native desktop profile")
    if verify_source and manifest["source_sha256"] != source_hash():
        raise ValueError("Build source fingerprint differs from the current checkout")

    materiaal = manifest.get("materiaal")
    network = manifest.get("kernel_feature") in NETWORK_PROFILES
    if (not isinstance(materiaal, dict)
            or set(materiaal) != {"passed", "native_runtime_performed", "probe_controller", "apps",
                                  *(NETWORK_SERVICES if network else ())}
            or materiaal.get("passed") is not True
            or materiaal.get("native_runtime_performed") is not False
            or materiaal.get("probe_controller") is not False
            or not isinstance(materiaal.get("apps"), list)
            or len(materiaal["apps"]) != len(names)):
        raise ValueError("Build must contain the exact non-probe native desktop process manifest")

    kernel_path = regular_file(build / "esp/kernel.elf", "kernel", MAX_FIRMWARE_BYTES)
    kernel = kernel_path.read_bytes()
    for expected_name, item in zip(names, materiaal["apps"], strict=True):
        if (not isinstance(item, dict) or set(item) != {"name", "sha256", "elf"}
                or item.get("name") != expected_name
                or not isinstance(item.get("sha256"), str)
                or not HEX.fullmatch(item["sha256"])):
            raise ValueError("Userspace manifest is missing, changed, or reordered")
        app = regular_file(build / "users/materiaal" / f"{expected_name}.elf",
                           f"userspace ELF {expected_name}", MAX_FIRMWARE_BYTES)
        if (sha256(app) != item["sha256"] or inspect_user(app) != item["elf"]
                or app.read_bytes() not in kernel):
            raise ValueError(f"Userspace ELF is not bound into the kernel: {expected_name}")
    for key in NETWORK_SERVICES if network else ():
        record = materiaal[key]
        name = key.replace("_", "-")
        label = key.replace("_", " ").capitalize()
        service = regular_file(build / "users" / name / f"{name}.elf", f"{label} ELF", MAX_FIRMWARE_BYTES)
        if (not isinstance(record, dict) or set(record) != {"sha256", "elf"}
                or sha256(service) != record["sha256"] or inspect_user(service) != record["elf"]
                or service.read_bytes() not in kernel):
            raise ValueError(f"{label} ELF is not bound into the kernel")
    check_esp(build, manifest)
    return build, manifest


def validate_font_provenance() -> dict:
    provenance = load_json(ROOT / "ui/graphics/assets/font-provenance.json", "font provenance")
    atlas = regular_file(ROOT / "ui/graphics/assets/open-sans-atlas.rle", "font atlas", 4 * 1024 * 1024)
    if (provenance.get("font") != "Open Sans"
            or type(provenance.get("data_bytes")) is not int
            or provenance["data_bytes"] != atlas.stat().st_size
            or not isinstance(provenance.get("data_sha256"), str)
            or not HEX.fullmatch(provenance["data_sha256"])
            or sha256(atlas) != provenance["data_sha256"]):
        raise ValueError("Font atlas differs from its recorded provenance")
    return provenance


def legal_notices() -> tuple[dict[str, bytes], list[str]]:
    """The legal notice texts, each bound to its sha256 in the legal notice set (fail closed)."""
    notices = load_json(ROOT / NOTICE_SET, "notice set").get("notices")
    if not isinstance(notices, dict):
        raise ValueError("Notice set has no notices object")
    result = {}
    index = ["Baryon OS — Third-party notices", "", "Firmware and bundled licence texts"]
    for key, package_name in LEGAL_NOTICES:
        record = notices.get(key)
        expected = record.get("sha256") if isinstance(record, dict) else None
        data = regular_file(ROOT / "docs/legal" / key, f"Legal notice {key}", MAX_LICENSE_BYTES).read_bytes()
        if not isinstance(expected, str) or not HEX.fullmatch(expected) or hashlib.sha256(data).hexdigest() != expected:
            raise ValueError(f"Legal notice differs from the notice set: {key}")
        licence = record.get("spdx")
        if not isinstance(licence, str) or not licence.strip():
            raise ValueError(f"Missing licence identifier for {key}")
        index.append(f"{package_name} — {licence}")
        result[package_name] = data
    return result, index


def file_record(path: Path, label: str, limit: int) -> tuple[bytes, dict]:
    regular_file(path, label, limit)
    data = path.read_bytes()
    return data, {"sha256": hashlib.sha256(data).hexdigest(), "size_bytes": len(data)}


def git_commit() -> str:
    return subprocess.check_output(
        ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True, timeout=10
    ).strip()


def add_entry(archive: zipfile.ZipFile, name: str, data: bytes) -> None:
    entry = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
    entry.compress_type = zipfile.ZIP_DEFLATED
    entry.external_attr = 0o100644 << 16
    archive.writestr(entry, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)


def package_bundle(
    *,
    build_directory: Path,
    output: Path,
    ovmf_code: Path,
    ovmf_vars: Path,
    ovmf_license: Path,
    ovmf_version: str,
    verify_source: bool = True,
) -> dict:
    build, manifest = validate_build(build_directory, verify_source=verify_source)
    font = validate_font_provenance()
    notices, index = legal_notices()
    if output.exists():
        raise FileExistsError(f"Refusing to overwrite existing package: {output}")
    parent = Path(os.path.abspath(output.parent))
    if parent.resolve() != parent:
        raise ValueError("Package output parent must not traverse symlinks")
    parent.mkdir(parents=True, exist_ok=True)
    if parent.resolve() != parent:
        raise ValueError("Package output parent must not traverse symlinks")
    output = parent / output.name

    payload: dict[str, bytes] = {}
    hashes: dict[str, dict] = {}
    for source, name, limit, label in (
        (ovmf_code, "OVMF_CODE.fd", MAX_FIRMWARE_BYTES, "OVMF code"),
        (ovmf_vars, "OVMF_VARS.template.fd", MAX_FIRMWARE_BYTES, "OVMF variables template"),
        (ovmf_license, "licenses/OVMF-COPYRIGHT", MAX_LICENSE_BYTES, "OVMF license notice"),
    ):
        data, record = file_record(source, label, limit)
        payload[name] = data
        hashes[name] = record
    for name, data in notices.items():
        payload[name] = data
        hashes[name] = {"sha256": hashlib.sha256(data).hexdigest(), "size_bytes": len(data)}

    package_files = PACKAGE_FILES + graphics_files(manifest["kernel_feature"])
    for source_name, package_name in package_files:
        path = ROOT / source_name
        data, record = file_record(path, source_name, MAX_LICENSE_BYTES)
        payload[package_name] = data
        hashes[package_name] = record

    with tempfile.TemporaryDirectory(prefix="nieuw-os-qemu-package-") as temporary:
        image = Path(temporary) / "volume.empty.img"
        volume_disk.create_image(image, "empty", volume_disk.scope_for(manifest["kernel_feature"]))
        data, record = file_record(image, "generated synthetic volume", volume_disk.IMAGE_SECTORS * volume_disk.SECTOR)
        payload["volume.empty.img"] = data
        hashes["volume.empty.img"] = record

    for relative in ("esp/kernel.elf", "esp/EFI/BOOT/BOOTX64.EFI"):
        path = build / relative
        data, record = file_record(path, relative, MAX_FIRMWARE_BYTES)
        expected = manifest["kernel" if relative == "esp/kernel.elf" else "loader"]["sha256"]
        if record["sha256"] != expected:
            raise ValueError(f"Build artifact changed while packaging: {relative}")
        payload[relative] = data
        hashes[relative] = record

    # Keep the inspectable ESP entries and boot exactly those bytes on a read-only disk.
    disk = product_image(payload["esp/kernel.elf"], payload["esp/EFI/BOOT/BOOTX64.EFI"])
    payload["boot.img"] = disk
    hashes["boot.img"] = {"sha256": hashlib.sha256(disk).hexdigest(), "size_bytes": len(disk)}

    # The SBOM collector imports this module for the profile and font tables.
    import image_sbom

    # Only public credits derived from the image components go into the ZIP.
    blobs = {name: payload["esp/" + name] for name in image_sbom.ESP_FILES}
    components = image_sbom.third_party(manifest, image_sbom.embedded(manifest, ROOT), blobs, ROOT)
    index.extend(["", "Linked crates and fonts", "Crate terms and copyright notices are in licenses/THIRD-PARTY-CRATES.txt."])
    for component in components:
        props = {p["name"]: p["value"] for p in component["properties"]}
        if component["type"] == "library":
            index.append(f"{component['name']} {component['version']} — {props['baryonos:elected-licence']}")
            if "baryonos:font-data-licence" not in props:
                continue
            licence = props["baryonos:font-data-licence"]
        else:
            licence = component["licenses"][0]["expression"]
        text, digest = props["baryonos:licence-text"].rsplit(" sha256:", 1)
        if hashes.get(text, {}).get("sha256") != digest:
            raise ValueError(f"Packaged font licence differs from image SBOM: {text}")
        index.append(f"{component['name']} font data — {licence} — {text}")
    name = "licenses/THIRD-PARTY-NOTICES.txt"
    data = ("\n".join(index) + "\n").encode()
    payload[name] = data
    hashes[name] = {"sha256": hashlib.sha256(data).hexdigest(), "size_bytes": len(data)}

    if verify_source and source_hash() != manifest["source_sha256"]:
        raise ValueError("Source changed while packaging")

    package_manifest = {
        "schema_version": 1,
        "kind": "Baryon OS native desktop research QEMU test version",
        "scope": (
            f"Own x86_64 UEFI kernel; {manifest['kernel_feature']}; one q35-8.2 CPU, "
            "automatic WHPX initialization probe with explicit TCG fallback, 256 MiB RAM; "
            + ("QEMU user networking for the resident service; "
               if manifest["kernel_feature"] in NETWORK_PROFILES else "network disabled; ")
            + "read-only GPT/FAT32 boot.img and a writable synthetic volume. No host disk or directory passthrough."
        ),
        "source_commit": git_commit(),
        "source_fingerprint_version": manifest["source_fingerprint_version"],
        "source_sha256": manifest["source_sha256"],
        "kernel_feature": manifest["kernel_feature"],
        "loader_feature": manifest["loader_feature"],
        "graphics": {
            "font": font["font"],
            "atlas_sha256": font["data_sha256"],
            "provenance": "licenses/OpenSans-font-provenance.json",
            "license": "licenses/OpenSans-Apache-2.0.txt",
            "notice": "licenses/OpenSans-NOTICE.md",
        },
        "qemu": {
            "minimum_version": "10.2.1",
            "required_rng_backend": "rng-builtin",
            "machine": "pc-q35-8.2",
            "interactive_acceleration": "auto-whpx-then-tcg",
            "acceptance_acceleration": "tcg,thread=single",
        },
        "firmware": {
            "ovmf_package_version": ovmf_version,
        },
        "files": hashes,
        "limitations": [
            "Not an installer or full release.",
            "Windows validation is specific to the tested source and bundle; packaging does not run a VM acceptance test.",
            "The 256 MiB VM profile is a development test profile, not a supported-hardware claim.",
        ],
    }
    if manifest["kernel_feature"] in WINDOW_PROFILES:
        network = manifest["kernel_feature"] in NETWORK_PROFILES
        extras = len(EXTRA_APP_NAMES) if manifest["kernel_feature"] == WINDOW_NET_PROFILE else 0
        package_manifest["session"] = {
            "classification": "public-workspace-research",
            "authentication_integrated": False,
            "initial_processes": len(WINDOW_APP_NAMES) + network + extras,
            "app_count": 2 + extras,
            "width": 1280,
            "height": 720,
        }
        applications = "Files, Calculator, Photos, Spreadsheets and Diagnostics" if extras else "Files and Calculator"
        package_manifest["limitations"].append(
            f"Public research workspace with {applications}. No account/password/biometric/FIDO2 authentication is integrated."
        )
        if network:
            package_manifest["limitations"].append(
                "Networking is QEMU user networking (libslirp NAT) and needs a launcher that attaches a user-networking NIC: "
                "the network service then obtains a DHCP lease and the kernel keeps a read-only status record; "
                "no app has a network path yet."
            )
    payload["manifest.json"] = (json.dumps(package_manifest, indent=2, sort_keys=True) + "\n").encode()

    temporary_output = None
    try:
        with tempfile.NamedTemporaryFile(dir=output.parent, prefix=output.name + ".", delete=False) as temp:
            temporary_output = Path(temp.name)
        with zipfile.ZipFile(temporary_output, "w", allowZip64=False) as archive:
            for name in sorted(payload):
                add_entry(archive, name, payload[name])
        os.link(temporary_output, output)
    except FileExistsError:
        raise FileExistsError(f"Refusing to overwrite existing package: {output}") from None
    finally:
        if temporary_output is not None:
            temporary_output.unlink(missing_ok=True)

    return {
        "output": output.name,
        "sha256": sha256(output),
        "source_commit": package_manifest["source_commit"],
        "source_sha256": package_manifest["source_sha256"],
        "files": hashes,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--build-dir", type=Path, default=BUILD)
    parser.add_argument("--output", type=Path, default=BUILD / "BaryonOS-Testversie-Windows-QEMU.zip")
    parser.add_argument("--ovmf-code", type=Path, required=True)
    parser.add_argument("--ovmf-vars", type=Path, required=True)
    parser.add_argument("--ovmf-license", type=Path, required=True)
    parser.add_argument("--ovmf-version", required=True)
    args = parser.parse_args()
    result = package_bundle(
        build_directory=args.build_dir,
        output=args.output,
        ovmf_code=args.ovmf_code,
        ovmf_vars=args.ovmf_vars,
        ovmf_license=args.ovmf_license,
        ovmf_version=args.ovmf_version,
    )
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
