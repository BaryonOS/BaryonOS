"""Bound the pinned Qwen model against one selected Windows QEMU image profile."""

from __future__ import annotations

import ast
import hashlib
import json
import re
import subprocess
import sys
import tomllib
from pathlib import Path


DOCS = Path(__file__).resolve().parents[2]
PACKAGE_MAP = DOCS / "legal/j20-package-files.json"
OUTPUT = DOCS / "legal/j20-model-profile.json"
MODEL_REVISION = "7ae557604adf67be50417f59c2c2f167def9a775"
MODEL_SHA256 = "fdf756fa7fcbe7404d5c60e26bff1a0c8b8aa1f72ced49e7dd0210fe288fb7fe"
MODEL_BYTES = 988_097_824


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def git(checkout: Path, *args: str) -> str:
    return subprocess.run(["git", "-C", str(checkout), *args],
                          capture_output=True, text=True, check=True).stdout.strip()


def feature_closure(features: dict, root: str) -> list[str]:
    found = set()
    pending = [root]
    while pending:
        feature = pending.pop()
        if feature in found:
            continue
        found.add(feature)
        for value in features.get(feature, []):
            if value in features:
                pending.append(value)
    return sorted(found)


def selected_users(source: str) -> list[dict]:
    tree = ast.parse(source)
    for node in tree.body:
        if isinstance(node, ast.FunctionDef) and node.name == "build_users":
            for child in node.body:
                if isinstance(child, ast.Assign) and any(
                    isinstance(target, ast.Name) and target.id == "specifications"
                    for target in child.targets
                ):
                    rows = ast.literal_eval(child.value)
                    if len(rows) != 7 or len({row[2] for row in rows}) != 7:
                        raise ValueError("selected desktop user-executable specification changed")
                    return [{"package": package, "binary": binary, "kernel_env": variable}
                            for package, binary, variable in rows]
    raise ValueError("desktop user-executable specification not found")


def build(checkout: Path) -> dict:
    package_map = json.loads(PACKAGE_MAP.read_text())
    source_commit = package_map["source_commit"]
    if git(checkout, "rev-parse", "HEAD") != source_commit:
        raise ValueError("source checkout is not the selected commit")
    if git(checkout, "status", "--porcelain", "--untracked-files=no"):
        raise ValueError("source checkout has tracked changes")

    model_record = checkout / "experiments/ai/model-store-contract/README.md"
    model_text = model_record.read_text()
    if (MODEL_REVISION not in model_text or MODEL_SHA256 not in model_text
            or "988,097,824 bytes" not in model_text or "Apache-2.0" not in model_text):
        raise ValueError("pinned model source record changed")
    features_file = checkout / "kernel/Cargo.toml"
    features = tomllib.loads(features_file.read_text())["features"]
    closure = feature_closure(features, "native-system-materiaal")
    excluded = ["native-ai-job", "native-ai-artifact", "native-ai-artifact-load"]
    if any(feature in closure for feature in excluded):
        raise ValueError("selected profile now enables native AI model features")
    builder_file = checkout / "tools/build_materiaal.py"
    users = selected_users(builder_file.read_text())
    dispatcher_file = checkout / "tools/build.py"
    dispatcher = dispatcher_file.read_text()
    if ("elif kernel_feature in MATERIAAL_FEATURES:" not in dispatcher
            or 'elif kernel_feature == "native-ai-job":' not in dispatcher
            or "elif kernel_feature in ARTIFACT_FEATURES:" not in dispatcher):
        raise ValueError("selected and AI build dispatchers changed")

    entries = package_map["entries"]
    if len(entries) != 20:
        raise ValueError("selected package entry count changed")
    total_bytes = sum(item["size_bytes"] for item in entries)
    model_entries = [item["package_path"] for item in entries
                     if re.search(r"(?i)(?:model\.safetensors|\.gguf$|\.onnx$|\.tflite$)", item["package_path"])]
    if model_entries or total_bytes >= MODEL_BYTES:
        raise ValueError("selected package no longer supports pinned-model exclusion")
    return {
        "schema": "baryonos.j20-model-profile.v1",
        "source_commit": source_commit,
        "profile": "native-system-materiaal",
        "package_sha256": package_map["package_sha256"],
        "package_entries": len(entries),
        "total_uncompressed_package_file_bytes": total_bytes,
        "recognized_model_file_entries": model_entries,
        "selected_feature_closure": closure,
        "excluded_native_ai_features": excluded,
        "selected_user_executables": users,
        "source_checksums": {
            "kernel_cargo_toml_sha256": sha256(features_file.read_bytes()),
            "desktop_builder_sha256": sha256(builder_file.read_bytes()),
            "build_dispatcher_sha256": sha256(dispatcher_file.read_bytes()),
            "pinned_model_record_sha256": sha256(model_record.read_bytes()),
        },
        "pinned_model": {
            "name": "Qwen2.5-0.5B-Instruct",
            "upstream_revision": MODEL_REVISION,
            "source": f"https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct/tree/{MODEL_REVISION}",
            "file": "model.safetensors",
            "sha256": MODEL_SHA256,
            "size_bytes": MODEL_BYTES,
            "declared_license": "Apache-2.0",
            "local_modifications": "none in this image: pinned weight file is outside the selected profile",
            "image_classification": "outside selected profile: the pinned original weight file is not a package entry and the native AI build features are excluded",
        },
        "other_model_disposition": "No other model asset has been identified in the package entries or selected build specifications. Arbitrary compressed, transformed or embedded model data has not been ruled out; inspect exact linked sections and source asset includes before claiming a zero-model inventory.",
        "evidence_limit": "The size bound excludes an exact 988,097,824-byte uncompressed file among 8,563,603 bytes of package entries; it does not exclude compressed/transformed weights. Source profile routing and entry names do not constitute a complete binary-content proof.",
    }


def main() -> int:
    if len(sys.argv) != 3 or sys.argv[2] not in {"--write", "--check"}:
        print("usage: audit_model.py SOURCE_CHECKOUT --write|--check", file=sys.stderr)
        return 2
    try:
        record = build(Path(sys.argv[1]))
        if sys.argv[2] == "--write":
            OUTPUT.write_text(json.dumps(record, indent=2) + "\n")
        elif json.loads(OUTPUT.read_text()) != record:
            raise ValueError("model profile record differs from selected source and package map")
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError, SyntaxError) as error:
        print(f"model profile audit failed: {error}", file=sys.stderr)
        return 1
    print(f"selected package: {record['package_entries']} entries, {record['total_uncompressed_package_file_bytes']} bytes; {len(record['selected_user_executables'])} user ELFs; pinned Qwen file outside profile")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
