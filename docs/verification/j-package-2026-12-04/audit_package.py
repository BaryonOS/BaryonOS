"""Verify the selected package's exact entry origins against its source commit."""

from __future__ import annotations

import ast
import hashlib
import importlib.util
import io
import json
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path
from zipfile import ZipFile


SOURCE_COMMIT = "7c42143e63d06b5487a0a48542f97f59f6082bb0"
ROOT = Path(__file__).parents[2]
OUTER_NAME = "NieuwOS-Testversie-Windows-QEMU.zip"
DEBS = {
    "ovmf": "78a6a3a4ffa666f1cb25e9069e4ec9270b5ceac7987b6eefc2674bd3f58a1473",
    "seabios": "cac4e59a66c834d19cae751c22ab3a0391c22f78010fd11aa2e3fe630e6bc0e0",
}
EXTERNAL = {
    "OVMF_CODE.fd": ("ovmf", "2024.02-2ubuntu0.10", "usr/share/OVMF/OVMF_CODE_4M.fd"),
    "OVMF_VARS.template.fd": ("ovmf", "2024.02-2ubuntu0.10", "usr/share/OVMF/OVMF_VARS_4M.fd"),
    "bios-256k.bin": ("seabios", "1.16.3-2", "usr/share/seabios/bios-256k.bin"),
    "VGA.rom": ("seabios", "1.16.3-2", "usr/share/seabios/vgabios-stdvga.bin"),
    "licenses/OVMF-COPYRIGHT": ("ovmf", "2024.02-2ubuntu0.10", "usr/share/doc/ovmf/copyright"),
    "licenses/SeaBIOS-COPYRIGHT": ("seabios", "1.16.3-2", "usr/share/doc/seabios/copyright"),
}
GENERATED = {
    "manifest.json": "tools/package_windows_qemu.py:package_bundle",
    "volume.empty.img": "tools/volume_disk.py:create_image(empty)",
    "esp/kernel.elf": "tools/build.py --kernel-feature native-system-materiaal",
    "esp/EFI/BOOT/BOOTX64.EFI": "tools/build.py --kernel-feature native-system-materiaal",
}


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def source_pairs(packager: Path) -> dict[str, str]:
    tree = ast.parse(packager.read_text(encoding="utf-8"))
    result: dict[str, str] = {}
    for node in tree.body:
        if not isinstance(node, ast.Assign):
            continue
        if len(node.targets) != 1 or not isinstance(node.targets[0], ast.Name):
            continue
        if node.targets[0].id not in {"PACKAGE_FILES", "GRAPHICS_FILES"}:
            continue
        for source, packaged in ast.literal_eval(node.value):
            if packaged in result:
                raise ValueError(f"duplicate source mapping: {packaged}")
            result[packaged] = source
    if len(result) != 10:
        raise ValueError("packager source mapping has changed")
    return result


def deb_members(path: Path, expected_digest: str, needed: set[str]) -> dict[str, bytes]:
    if sha256(path.read_bytes()) != expected_digest:
        raise ValueError(f"Ubuntu package digest differs: {path.name}")
    result = subprocess.run(["dpkg-deb", "--fsys-tarfile", str(path)],
                            capture_output=True, check=True)
    members = {}
    with tarfile.open(fileobj=io.BytesIO(result.stdout), mode="r:") as archive:
        for item in archive:
            name = item.name.removeprefix("./")
            if name in needed:
                if name in members or not item.isfile():
                    raise ValueError(f"duplicate or non-file Ubuntu package member: {name}")
                members[name] = archive.extractfile(item).read()
    if set(members) != needed:
        raise ValueError("required Ubuntu package member missing")
    return members


def collect(source_root: Path, artifact: Path, ovmf_deb: Path, seabios_deb: Path) -> dict:
    from_dir = subprocess.run(
        ["git", "rev-parse", "HEAD"], cwd=source_root,
        text=True, capture_output=True, check=True,
    ).stdout.strip()
    if from_dir != SOURCE_COMMIT:
        raise ValueError("source checkout differs from the selected build")
    dirty = subprocess.run(
        ["git", "status", "--porcelain", "--untracked-files=no"], cwd=source_root,
        text=True, capture_output=True, check=True,
    ).stdout
    if dirty:
        raise ValueError("source checkout has tracked changes")
    identity = json.loads((ROOT / "legal/j00-build-identity.json").read_text())
    outer = artifact.read_bytes()
    if sha256(outer) != identity["artefact"]["github_artifact"]["digest"].removeprefix("sha256:"):
        raise ValueError("outer archive digest differs")
    with ZipFile(io.BytesIO(outer)) as container:
        if container.namelist() != [OUTER_NAME]:
            raise ValueError("outer archive entry differs")
        inner = container.read(OUTER_NAME)
    if sha256(inner) != identity["artefact"]["package_zip_sha256"]["value"]:
        raise ValueError("package digest differs")

    static = source_pairs(source_root / "tools/package_windows_qemu.py")
    package_members = {
        kind: deb_members(path, DEBS[kind], {member for mapped_kind, _, member in EXTERNAL.values()
                                            if mapped_kind == kind})
        for kind, path in {"ovmf": ovmf_deb, "seabios": seabios_deb}.items()
    }
    volume_spec = importlib.util.spec_from_file_location("selected_volume_disk", source_root / "tools/volume_disk.py")
    if volume_spec is None or volume_spec.loader is None:
        raise ValueError("selected source volume generator unavailable")
    volume_module = importlib.util.module_from_spec(volume_spec)
    volume_spec.loader.exec_module(volume_module)
    with tempfile.TemporaryDirectory(prefix="j-volume-") as temporary:
        volume_path = Path(temporary) / "volume.empty.img"
        volume_module.create_image(volume_path, "empty")
        reproduced_volume_sha256 = sha256(volume_path.read_bytes())
    expected_names = set(static) | set(EXTERNAL) | set(GENERATED)
    entries: list[dict] = []
    with ZipFile(io.BytesIO(inner)) as package:
        names = package.namelist()
        if len(names) != 20 or len(set(names)) != 20 or set(names) != expected_names:
            raise ValueError("package file set differs from packager routes")
        manifest = json.loads(package.read("manifest.json"))
        if manifest["source_commit"] != SOURCE_COMMIT or set(manifest["files"]) != expected_names - {"manifest.json"}:
            raise ValueError("package manifest source or file set differs")
        for name in sorted(names):
            data = package.read(name)
            digest = sha256(data)
            if name == "manifest.json":
                expected = ("f72bd4e78f77ae19da0b7980a3725bac620d89c96f837e76c1ebcbe98ec23d80", 4393)
            else:
                item = manifest["files"][name]
                expected = (item["sha256"], item["size_bytes"])
            if (digest, len(data)) != expected:
                raise ValueError(f"package entry differs from manifest: {name}")
            item = {"package_path": name, "sha256": digest, "size_bytes": len(data), "classification": "bundled"}
            if name in static:
                source = static[name]
                if sha256((source_root / source).read_bytes()) != digest:
                    raise ValueError(f"source file differs from package: {name}")
                item.update({"origin": "source checkout; exact bytes", "source_path": source, "evidence": "source commit and package bytes"})
            elif name in EXTERNAL:
                package_name, version, member = EXTERNAL[name]
                if sha256(package_members[package_name][member]) != digest:
                    raise ValueError(f"Ubuntu package member differs from image: {name}")
                item.update({"origin": f"Ubuntu {package_name}; exact bytes", "package_version": version,
                             "source_member": member, "evidence": "hash-pinned Ubuntu package payload"})
            elif name == "volume.empty.img":
                if reproduced_volume_sha256 != digest:
                    raise ValueError("generated empty volume differs from image")
                item.update({"origin": "generated by selected source; exact bytes",
                             "route": GENERATED[name], "evidence": "fresh deterministic empty-volume generation"})
            else:
                item.update({"origin": "generated by selected build or packager", "route": GENERATED[name], "evidence": "j00-build-identity.json and package manifest"})
            entries.append(item)
    return {
        "schema": "baryonos.j20-package-files.v1",
        "source_commit": SOURCE_COMMIT,
        "outer_artifact_sha256": sha256(outer),
        "package_sha256": sha256(inner),
        "entry_count": len(entries),
        "upstream_deb_sha256": DEBS,
        "entries": entries,
        "evidence_limit": "The file-level origin map does not prove complete component retention, firmware module composition, legal compliance, or independent package reproduction.",
    }


def main() -> int:
    if len(sys.argv) != 5:
        print("usage: audit_package.py SOURCE_CHECKOUT ARTIFACT_ZIP OVMF_DEB SEABIOS_DEB", file=sys.stderr)
        return 2
    try:
        record = collect(Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3]), Path(sys.argv[4]))
        committed = json.loads((ROOT / "legal/j20-package-files.json").read_text())
        if record != committed:
            raise ValueError("committed package record differs from audit")
    except (OSError, KeyError, ValueError, AssertionError, subprocess.CalledProcessError) as error:
        print(f"package audit failed: {error}", file=sys.stderr)
        return 1
    print(f"package={record['package_sha256']} entries={record['entry_count']}/20 source_matches=17/17")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
