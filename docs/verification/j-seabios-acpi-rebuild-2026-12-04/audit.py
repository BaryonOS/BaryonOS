"""Rebuild the selected SeaBIOS ACPI DSDT with the historical Ubuntu iasl."""

from __future__ import annotations

import hashlib
import io
import json
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path
from zipfile import ZipFile

VERIFICATION = Path(__file__).parents[1]
sys.path.insert(0, str(VERIFICATION / "j-image-2026-12-03"))
from recheck_image import check  # noqa: E402

LEGAL = VERIFICATION.parent / "legal"
OUTPUT = LEGAL / "j20-seabios-acpi-rebuild.json"
IASL_SHA256 = "1282c3e0f5f3e53759350e98e68b96bf31d1f381aaf1e0abdbd750f7a131841c"
IASL_URL = "https://archive.ubuntu.com/ubuntu/pool/universe/a/acpica-unix/acpica-tools_20230628-1_amd64.deb"


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def member_bytes(tar: tarfile.TarFile, name: str) -> bytes:
    member = tar.getmember(name)
    if not member.isfile() or member.issym() or member.islnk():
        raise ValueError(f"unsafe archive member: {name}")
    stream = tar.extractfile(member)
    if stream is None:
        raise ValueError(f"missing archive member: {name}")
    return stream.read()


def run(command: list[str], cwd: Path | None, log: list[bytes]) -> bytes:
    result = subprocess.run(command, cwd=cwd, capture_output=True)
    log.append(b"$ " + " ".join(command).encode() + b"\n")
    log.append(result.stdout)
    log.append(result.stderr)
    log.append(f"exit={result.returncode}\n".encode())
    if result.returncode:
        raise ValueError(f"command failed: {command[0]} exit {result.returncode}")
    return result.stdout + result.stderr


def collect(source: Path, artifact: Path, dsc: Path, orig: Path,
            debian: Path, deb: Path, iasl_deb: Path, log_path: Path) -> dict:
    source_commit = json.loads((LEGAL / "j00-build-identity.json").read_text())["source"]["source_commit"]["value"]
    head = subprocess.run(["git", "rev-parse", "HEAD"], cwd=source,
                          capture_output=True, text=True, check=True).stdout.strip()
    if head != source_commit:
        raise ValueError("source checkout does not match selected image")
    check(artifact)
    source_record = json.loads((LEGAL / "j20-seabios-original-texts.json").read_text())
    spec = source_record["versions"]["1.16.3-2"]["source_files"]
    package_files = json.loads((LEGAL / "j20-package-files.json").read_text())
    expected = {
        "dsc": spec["dsc"]["sha256"],
        "orig": spec["orig"]["sha256"],
        "debian": spec["debian"]["sha256"],
        "deb": package_files["upstream_deb_sha256"]["seabios"],
        "iasl": IASL_SHA256,
    }
    supplied = {"dsc": dsc, "orig": orig, "debian": debian,
                "deb": deb, "iasl": iasl_deb}
    for role, path in supplied.items():
        if sha256(path.read_bytes()) != expected[role]:
            raise ValueError(f"wrong {role} source/tool bytes")
    original = json.loads((LEGAL / "j20-seabios-acpi-dsdt.json").read_text())
    with ZipFile(artifact) as outer:
        with ZipFile(io.BytesIO(outer.read("NieuwOS-Testversie-Windows-QEMU.zip"))) as inner:
            rom = inner.read("bios-256k.bin")
    if sha256(rom) != original["published_rom_sha256"]:
        raise ValueError("published ROM hash differs")
    deb_tar_bytes = subprocess.run(["dpkg-deb", "--fsys-tarfile", str(deb)],
                                   capture_output=True, check=True).stdout
    with tarfile.open(fileobj=io.BytesIO(deb_tar_bytes), mode="r:") as tar:
        package_aml = member_bytes(tar, "./usr/share/seabios/acpi-dsdt.aml")
    if sha256(package_aml) != original["debian_package_aml_sha256"]:
        raise ValueError("pinned package AML differs")
    log: list[bytes] = []
    try:
        with tempfile.TemporaryDirectory(prefix="j-seabios-acpi-") as temp:
            root = Path(temp)
            inputs = root / "inputs"
            inputs.mkdir()
            for role, filename in (("dsc", "seabios_1.16.3-2.dsc"),
                                   ("orig", "seabios_1.16.3.orig.tar.gz"),
                                   ("debian", "seabios_1.16.3-2.debian.tar.xz")):
                shutil.copyfile(supplied[role], inputs / filename)
            tree = root / "source"
            run(["dpkg-source", "-x", str(inputs / "seabios_1.16.3-2.dsc"), str(tree)], None, log)
            tools = root / "tools"
            run(["dpkg-deb", "-x", str(iasl_deb), str(tools)], None, log)
            iasl = tools / "usr/bin/iasl"
            version_output = run([str(iasl), "-v"], None, log)
            if b"version 20230628" not in version_output:
                raise ValueError("historical iasl version differs")
            generated_hex = tree / "src/fw/acpi-dsdt.hex"
            if not generated_hex.is_file():
                raise ValueError("expected upstream generated hex missing")
            generated_hex.unlink()
            command = ["make", "PYTHON=python3 -B", f"IASL={iasl}",
                       "OUT=build/", f"KCONFIG_CONFIG={tree / 'build/.fakeconfig'}", "iasl"]
            run(command, tree, log)
            rebuilt_aml = (tree / "build/src/fw/acpi-dsdt.aml").read_bytes()
    finally:
        log_path.parent.mkdir(parents=True, exist_ok=True)
        log_path.write_bytes(b"".join(log))
    if rebuilt_aml != package_aml:
        raise ValueError("historical iasl rebuild does not match Debian package AML")
    offset = rom.find(rebuilt_aml)
    if offset != original["aml_offset_in_published_rom"] or rom.find(rebuilt_aml, offset + 1) != -1:
        raise ValueError("rebuilt AML not unique at recorded ROM offset")
    return {
        "schema": "baryonos.j20-seabios-acpi-rebuild.v1",
        "selected_source_commit": source_commit,
        "selected_artifact_sha256": source_record["selected_artifact_sha256"],
        "sea_bios_debian_source_hashes": {k: expected[k] for k in ("dsc", "orig", "debian")},
        "sea_bios_binary_deb_sha256": expected["deb"],
        "iasl_package_url": IASL_URL,
        "iasl_package_sha256": IASL_SHA256,
        "iasl_version": "20230628",
        "upstream_generated_hex_removed_before_build": True,
        "rebuilt_aml_sha256": sha256(rebuilt_aml),
        "debian_package_aml_sha256": sha256(package_aml),
        "rebuilt_aml_matches_package_exactly": True,
        "aml_size_bytes": len(rebuilt_aml),
        "selected_rom_sha256": sha256(rom),
        "rebuilt_aml_offset_in_selected_rom": offset,
        "evidence_limit": "A fresh extraction of pinned SeaBIOS 1.16.3-2 source, with its shipped generated DSDT hex removed, regenerated acpi-dsdt.aml using hash-pinned Ubuntu iasl 20230628. The AML exactly matches the pinned Debian binary package and occurs once in the selected ROM. The DSC OpenPGP signature was not validated; the whole ROM was not rebuilt. This does not deliver licence texts or corresponding source to recipients or establish full firmware licence coverage.",
    }


def main() -> int:
    if len(sys.argv) != 10 or sys.argv[9] not in {"--write", "--check"}:
        print("usage: audit.py SOURCE_CHECKOUT ARTIFACT_ZIP DSC ORIG DEBIAN_TAR SEABIOS_DEB IASL_DEB BUILD_LOG --write|--check", file=sys.stderr)
        return 2
    try:
        result = collect(*(Path(x) for x in sys.argv[1:9]))
        content = json.dumps(result, indent=2) + "\n"
        if sys.argv[9] == "--write":
            OUTPUT.write_text(content)
        elif OUTPUT.read_text() != content:
            raise ValueError("SeaBIOS ACPI rebuild record differs")
        print(f"iasl={result['iasl_version']} aml={result['rebuilt_aml_sha256']} offset={result['rebuilt_aml_offset_in_selected_rom']}")
        return 0
    except (AssertionError, KeyError, OSError, UnicodeError, ValueError,
            tarfile.TarError, subprocess.CalledProcessError) as error:
        print(f"SeaBIOS ACPI rebuild audit failed: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
