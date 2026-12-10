"""Regenerate the selected image's Open Sans atlas in a disposable directory."""

from __future__ import annotations

import hashlib
import io
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from zipfile import ZipFile

import PIL
from PIL import features

VERIFICATION = Path(__file__).parents[1]
sys.path.insert(0, str(VERIFICATION / "j-image-2026-12-03"))
from recheck_image import check  # noqa: E402

LEGAL = VERIFICATION.parent / "legal"
OUTPUT = LEGAL / "j20-open-sans-regeneration.json"
FONT_INPUTS = {
    "regular": (
        "OpenSans-Regular.ttf",
        "e64e508b2aa2880f907e470c4550980ec4c0694d103a43f36150ac3f93189bee",
        "https://sources.debian.org/data/main/f/fonts-open-sans/1.11-2/OpenSans-Regular.ttf",
    ),
    "semibold": (
        "OpenSans-Semibold.ttf",
        "aa3b0ef53db12e3d45094030cac0e69d384e44cc5978643dd4390041cad546e2",
        "https://sources.debian.org/data/main/f/fonts-open-sans/1.11-2/OpenSans-Semibold.ttf",
    ),
}
ORIGINAL_FONT_DIR = "/usr/share/fonts/truetype/open-sans"


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def tracked_bytes(root: Path, relative: str) -> bytes:
    disk = (root / relative).read_bytes()
    committed = subprocess.run(
        ["git", "show", f"HEAD:{relative}"], cwd=root,
        capture_output=True, check=True,
    ).stdout
    if disk != committed:
        raise ValueError(f"tracked source differs: {relative}")
    return disk


def normalized_provenance(data: bytes) -> dict:
    result = json.loads(data)
    for source in result["sources"].values():
        source.pop("source", None)
    return result


def collect(source_root: Path, artifact: Path, font_paths: dict[str, Path], rustfmt: Path) -> dict:
    identity = json.loads((LEGAL / "j00-build-identity.json").read_text())
    head = subprocess.run(
        ["git", "rev-parse", "HEAD"], cwd=source_root,
        text=True, capture_output=True, check=True,
    ).stdout.strip()
    expected_head = identity["source"]["source_commit"]["value"]
    if head != expected_head:
        raise ValueError("source checkout does not match selected image")
    check(artifact)

    script_path = "ui/graphics/scripts/generate_font.py"
    atlas_path = "ui/graphics/assets/open-sans-atlas.rle"
    table_path = "ui/graphics/src/atlas.rs"
    provenance_path = "ui/graphics/assets/font-provenance.json"
    script_bytes = tracked_bytes(source_root, script_path)
    expected_atlas = tracked_bytes(source_root, atlas_path)
    expected_table = tracked_bytes(source_root, table_path)
    expected_provenance = tracked_bytes(source_root, provenance_path)
    source_script = script_bytes.decode("utf-8")
    if source_script.count(ORIGINAL_FONT_DIR) != 2:
        raise ValueError("unexpected generator font-path shape")

    for weight, path in font_paths.items():
        if sha256(path.read_bytes()) != FONT_INPUTS[weight][1]:
            raise ValueError(f"wrong {weight} font bytes")

    with tempfile.TemporaryDirectory(prefix="j-open-sans-") as temporary:
        graphics = Path(temporary) / "graphics"
        for directory in ("scripts", "fonts", "assets", "src"):
            (graphics / directory).mkdir(parents=True)
        font_dir = graphics / "fonts"
        for weight, (name, _, _) in FONT_INPUTS.items():
            shutil.copyfile(font_paths[weight], font_dir / name)
        modified = source_script.replace(ORIGINAL_FONT_DIR, str(font_dir))
        generated_script = graphics / "scripts" / "generate_font.py"
        generated_script.write_text(modified)
        generated = subprocess.run(
            [sys.executable, "-B", str(generated_script)],
            text=True, capture_output=True, check=True,
        )
        summary = json.loads(generated.stdout)
        atlas = (graphics / "assets" / "open-sans-atlas.rle").read_bytes()
        table = graphics / "src" / "atlas.rs"
        rustfmt_version = subprocess.run(
            [str(rustfmt), "--version"], text=True,
            capture_output=True, check=True,
        ).stdout.strip()
        subprocess.run(
            [str(rustfmt), "--edition", "2021", str(table)],
            capture_output=True, check=True,
        )
        formatted_table = table.read_bytes()
        generated_provenance = (graphics / "assets" / "font-provenance.json").read_bytes()

    if atlas != expected_atlas or formatted_table != expected_table:
        raise ValueError("regenerated atlas or formatted table differs from selected source")
    if normalized_provenance(generated_provenance) != normalized_provenance(expected_provenance):
        raise ValueError("regenerated font metadata differs beyond temporary paths")
    if summary["data_sha256"] != sha256(atlas):
        raise ValueError("generator report differs from output")

    with ZipFile(artifact) as outer:
        with ZipFile(io.BytesIO(outer.read("NieuwOS-Testversie-Windows-QEMU.zip"))) as inner:
            kernel = inner.read("esp/kernel.elf")
    offsets = []
    offset = 0
    while (offset := kernel.find(atlas, offset)) != -1:
        offsets.append(offset)
        offset += 1
    assets = json.loads((LEGAL / "j20-assets.json").read_text())
    if offsets != assets["open_sans"]["exact_kernel_offsets"]:
        raise ValueError("regenerated atlas offsets differ from selected image")

    return {
        "schema": "baryonos.j20-open-sans-regeneration.v1",
        "source_commit": expected_head,
        "artifact_sha256": identity["artefact"]["github_artifact"]["digest"].removeprefix("sha256:"),
        "package_sha256": identity["artefact"]["package_zip_sha256"]["value"],
        "font_inputs": {
            weight: {"source_url": url, "sha256": digest, "bytes": font_paths[weight].stat().st_size}
            for weight, (_, digest, url) in FONT_INPUTS.items()
        },
        "generator_path": script_path,
        "generator_sha256": sha256(script_bytes),
        "generator_change": "temporary copy only: replace both fixed font-directory literals with the disposable directory; repository source is unchanged",
        "pillow_version": PIL.__version__,
        "freetype_version": features.version_module("freetype2"),
        "rustfmt_version": rustfmt_version,
        "generated_atlas_sha256": sha256(atlas),
        "generated_atlas_bytes": len(atlas),
        "generated_formatted_table_sha256": sha256(formatted_table),
        "provenance_equal_excluding_font_source_paths": True,
        "exact_published_kernel_offsets": offsets,
        "evidence_limit": "The selected Open Sans atlas and formatted Rust table reproduce from these pinned font bytes and tool versions. This does not reproduce the whole image, clear notice defects, or prove future toolchain equivalence.",
    }


def main() -> int:
    if len(sys.argv) != 7 or sys.argv[6] not in {"--write", "--check"}:
        print("usage: audit_atlas.py SOURCE_CHECKOUT ARTIFACT_ZIP REGULAR_TTF SEMIBOLD_TTF RUSTFMT --write|--check", file=sys.stderr)
        return 2
    try:
        record = collect(
            Path(sys.argv[1]), Path(sys.argv[2]),
            {"regular": Path(sys.argv[3]), "semibold": Path(sys.argv[4])},
            Path(sys.argv[5]),
        )
        content = json.dumps(record, indent=2, ensure_ascii=False) + "\n"
        if sys.argv[6] == "--write":
            OUTPUT.write_text(content)
        elif OUTPUT.read_text() != content:
            raise ValueError("regeneration record differs")
        print(
            f"atlas={record['generated_atlas_sha256']} "
            f"table={record['generated_formatted_table_sha256']} "
            f"offsets={record['exact_published_kernel_offsets']}"
        )
        return 0
    except (AssertionError, KeyError, OSError, UnicodeError, ValueError,
            subprocess.CalledProcessError) as error:
        print(f"atlas audit failed: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
