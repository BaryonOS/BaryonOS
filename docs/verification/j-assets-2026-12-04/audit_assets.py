"""Locate exact font/atlas bytes in the selected published kernel image."""

from __future__ import annotations

import hashlib
import io
import json
import subprocess
import sys
import tarfile
from pathlib import Path
from zipfile import ZipFile


VERIFICATION = Path(__file__).parents[1]
sys.path.insert(0, str(VERIFICATION / "j-image-2026-12-03"))
from recheck_image import EMBEDDED, check  # noqa: E402

NOTO_TTF_SHA256 = "56134342e3d5137fbfcb25361039d4a98def7df75db7dd821ef47c3ae03127b6"
NOTO_ORIGINAL_OFL_SHA256 = "cee9892f9f0cc8fe882c9e9537ee6a89621d86ee7ceaf70b02e2b2b1c25c061a"


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def positions(haystack: bytes, needle: bytes) -> list[int]:
    found = []
    offset = 0
    while (offset := haystack.find(needle, offset)) != -1:
        found.append(offset)
        offset += 1
    return found


def role_for(offset: int) -> str | None:
    for role, begin, length, _ in EMBEDDED:
        if begin <= offset < begin + length:
            return role
    return None


def collect(source_root: Path, artifact: Path, cache: Path, noto_ttf: Path, original_ofl: Path) -> dict:
    legal = VERIFICATION.parent / "legal"
    identity = json.loads((legal / "j00-build-identity.json").read_text())
    source_commit = identity["source"]["source_commit"]["value"]
    head = subprocess.run(["git", "rev-parse", "HEAD"], cwd=source_root,
                          text=True, capture_output=True, check=True).stdout.strip()
    if head != source_commit:
        raise ValueError("source checkout does not match selected image commit")
    check(artifact)
    with ZipFile(artifact) as outer:
        with ZipFile(io.BytesIO(outer.read("NieuwOS-Testversie-Windows-QEMU.zip"))) as inner:
            kernel = inner.read("esp/kernel.elf")
            manifest = json.loads(inner.read("manifest.json"))
            packaged = {name: inner.read(name) for name in inner.namelist()}
    atlas_path = "ui/graphics/assets/open-sans-atlas.rle"
    atlas = (source_root / atlas_path).read_bytes()
    if sha256(atlas) != manifest["graphics"]["atlas_sha256"]:
        raise ValueError("Open Sans atlas differs from package manifest")
    provenance = (source_root / "ui/graphics/assets/font-provenance.json").read_bytes()
    if sha256(provenance) != sha256(packaged["licenses/OpenSans-font-provenance.json"]):
        raise ValueError("Open Sans provenance copy differs from source")
    opensans_positions = positions(kernel, atlas)
    inter_path = "ui/graphics/assets/inter-atlas.rle"
    inter = (source_root / inter_path).read_bytes()
    registry = json.loads((legal / "j10-registry-crates.json").read_text())
    noto_record = next(p for p in registry["packages"] if p["name"] == "noto-sans-mono-bitmap")
    archives = [
        path for path in cache.glob("*/noto-sans-mono-bitmap-0.4.0.crate")
        if sha256(path.read_bytes()) == noto_record["archive_sha256"]
    ]
    if len(archives) != 1:
        raise ValueError("Noto crate archive does not match lock checksum")
    glyphs = []
    with tarfile.open(archives[0], "r:gz") as tar:
        upstream_mit = tar.extractfile("noto-sans-mono-bitmap-0.4.0/LICENSE").read()
        vcs = json.load(tar.extractfile("noto-sans-mono-bitmap-0.4.0/.cargo_vcs_info.json"))
        for member in tar.getmembers():
            name = Path(member.name).name
            if not name.startswith(("regular_size_16_", "regular_size_32_")) or not name.endswith(".bin"):
                continue
            data = tar.extractfile(member).read()
            offsets = positions(kernel, data)
            glyphs.append({
                "archive_member": member.name,
                "sha256": sha256(data), "bytes": len(data),
                "exact_kernel_offsets": offsets,
                "embedded_roles": sorted({role_for(offset) for offset in offsets if role_for(offset)}),
                "classification": "bundled exact bytes" if offsets else "no full-byte match; retention unresolved",
            })
    if sha256(noto_ttf.read_bytes()) != NOTO_TTF_SHA256:
        raise ValueError("upstream Noto TTF hash differs from pinned source")
    if sha256(original_ofl.read_bytes()) != NOTO_ORIGINAL_OFL_SHA256:
        raise ValueError("upstream Noto OFL hash differs from recorded primary text")
    font_sources = {
        role: {key: record[key] for key in ("sha256", "version", "license", "copyright")}
        for role, record in json.loads(provenance)["sources"].items()
    }
    return {
        "schema": "baryonos.j20-assets.v1",
        "source_commit": source_commit,
        "artifact_sha256": identity["artefact"]["github_artifact"]["digest"].removeprefix("sha256:"),
        "open_sans": {
            "version": "1.10", "upstream_source": "Debian fonts-open-sans package (source provenance record)",
            "upstream_font_hashes": font_sources,
            "atlas_source": atlas_path, "atlas_sha256": sha256(atlas), "atlas_bytes": len(atlas),
            "exact_kernel_offsets": opensans_positions,
            "embedded_roles": sorted({role_for(offset) for offset in opensans_positions if role_for(offset)}),
            "classification": "bundled exact atlas bytes",
            "packaged_apache_text_matches_source": packaged["licenses/OpenSans-Apache-2.0.txt"] ==
                (source_root / "ui/graphics/licenses/Apache-2.0.txt").read_bytes(),
        },
        "inter": {
            "version": "4.001", "atlas_source": inter_path,
            "atlas_sha256": sha256(inter), "exact_kernel_offsets": positions(kernel, inter),
            "classification": "outside selected profile; inter-atlas feature not enabled",
        },
        "noto_sans_mono_bitmap": {
            "crate_version": "0.4.0", "crate_archive_sha256": noto_record["archive_sha256"],
            "crate_upstream_vcs": vcs, "glyph_resources": sorted(glyphs, key=lambda x: x["archive_member"]),
            "upstream_ttf_url": "https://raw.githubusercontent.com/phip1611/noto-sans-mono-bitmap-rs/d9c813ad50fdaf0d9cdefa22f9b7675292cefb58/codegen/src/res/NotoSansMono-Regular.ttf",
            "upstream_ttf_sha256": NOTO_TTF_SHA256,
            "upstream_ttf_version_from_prior_source_record": "2.014; independently hashed byte-identical source file at the 0.4.0 VCS commit",
            "packaged_mit_text_matches_archive": packaged["licenses/noto-sans-mono-bitmap-MIT.txt"] == upstream_mit,
            "original_ofl_url": "https://raw.githubusercontent.com/notofonts/latin-greek-cyrillic/ffaec0a756877220dbf718ce08b8479a0be82479/OFL.txt",
            "original_ofl_sha256": NOTO_ORIGINAL_OFL_SHA256,
            "packaged_ofl_sha256": sha256(packaged["licenses/NotoSansMono-OFL.txt"]),
            "packaged_ofl_byte_identical_to_original": packaged["licenses/NotoSansMono-OFL.txt"] == original_ofl.read_bytes(),
            "disposition": "carry original OFL bytes and correct 0.3.2 notices for the 0.4.0 crate before supported distribution",
        },
        "models": {
            "separate_package_entries": [name for name in packaged if name.lower().endswith((".onnx", ".gguf", ".safetensors", ".tflite"))],
            "embedded_model_status": "not yet determinable from package entry names or exact font-byte searches",
        },
        "evidence_limit": "Exact byte matches prove those bytes are present; missing full-byte matches do not prove absence of transformed or partly retained data.",
    }


if __name__ == "__main__":
    if len(sys.argv) != 7:
        print("usage: audit_assets.py SOURCE_CHECKOUT ARTIFACT_ZIP CARGO_CACHE NOTO_TTF ORIGINAL_OFL OUTPUT_JSON", file=sys.stderr)
        raise SystemExit(2)
    try:
        result = collect(Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3]), Path(sys.argv[4]), Path(sys.argv[5]))
    except (OSError, ValueError, KeyError, AssertionError, tarfile.TarError) as error:
        print(f"asset audit failed: {error}", file=sys.stderr)
        raise SystemExit(1) from error
    Path(sys.argv[6]).write_text(json.dumps(result, indent=2) + "\n")
    print(f"open_sans={len(result['open_sans']['exact_kernel_offsets'])} "
          f"noto_glyphs={sum(bool(x['exact_kernel_offsets']) for x in result['noto_sans_mono_bitmap']['glyph_resources'])} "
          f"inter={len(result['inter']['exact_kernel_offsets'])} "
          f"original_ofl={result['noto_sans_mono_bitmap']['packaged_ofl_byte_identical_to_original']}")
