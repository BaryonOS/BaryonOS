#!/usr/bin/env python3
"""Join the Cargo packages of a disposable checkout into one workspace for CodeQL.

CodeQL loads every Cargo workspace from scratch, one after another. This repository has over 80,
which took most of the Rust scan. The script rewrites manifests, so run it only on a checkout that
is thrown away. It never adds a dependency version: every registry package must already be in one
of the committed lockfiles, with the same checksum. If that fails, the original files are put back
and CodeQL analyses the separate workspaces as before.
"""

import json
import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path

# Needs a zune-jpeg version that conflicts with services/pdf-render, so it stays separate.
SEPARATE = ("services/image-codec/diagnostics",)


def tracked(root, pattern):
    listing = subprocess.run(["git", "ls-files", "-z", pattern], cwd=root, check=True, capture_output=True, text=True)
    return sorted(path for path in listing.stdout.split("\0") if path)


def without_tables(text, names):
    """Drop whole top-level tables from a manifest."""
    kept, skip = [], False
    for line in text.splitlines(True):
        header = re.match(r"\s*\[\[?\s*([^\]]+?)\s*\]", line)
        if header:
            skip = header[1].split(".")[0].strip("\"' ") in names
        if not skip:
            kept.append(line)
    return "".join(kept)


def join_manifests(texts):
    """Return the rewritten manifests, keyed by path; "Cargo.toml" is the one workspace."""
    data = {path: tomllib.loads(text) for path, text in texts.items()}
    shared = {os.path.dirname(path): entry["workspace"]["package"]
              for path, entry in data.items() if "package" in entry.get("workspace", {})}
    result, members, patches, names = {}, [], [], set()
    # Archived copies come last, so they are the ones renamed when a package name repeats.
    for path in sorted(texts, key=lambda item: ("/archive/" in item, item)):
        folder, entry = os.path.dirname(path), data[path]
        for name, source in entry.get("patch", {}).get("crates-io", {}).items():
            patches.append(f"{name} = {{ path = {json.dumps(os.path.normpath(os.path.join(folder, source['path'])))} }}")
        if "package" not in entry:
            continue
        inherited = next((values for top, values in shared.items() if path.startswith(top + "/")), {})
        text = re.sub(r"(?m)^([\w-]+)\.workspace\s*=\s*true\s*$",
                      lambda match: f"{match[1]} = {json.dumps(inherited[match[1]])}", texts[path])
        name = entry["package"]["name"]
        if name in names:
            text = re.sub(rf'(?m)^name\s*=\s*"{re.escape(name)}"', f'name = "{name}-{len(members)}"', text, count=1)
        names.add(name)
        members.append(folder)
        result[path] = without_tables(text, {"workspace", "patch", "profile"})
    result["Cargo.toml"] = (f'[workspace]\nresolver = "2"\nmembers = {json.dumps(sorted(members))}\n'
                            f"exclude = {json.dumps(list(SEPARATE))}\n\n[patch.crates-io]\n" + "\n".join(patches) + "\n")
    return result


def registry_packages(lock_text):
    return {(package["name"], package["version"], package["source"], package.get("checksum"))
            for package in tomllib.loads(lock_text).get("package", []) if "source" in package}


def seed_lock(packages):
    """A lockfile that only makes Cargo prefer versions that are already committed."""
    lines = ["version = 4\n"]
    for name, version, source, checksum in sorted(packages, key=str):
        lines.append(f'[[package]]\nname = "{name}"\nversion = "{version}"\nsource = "{source}"\n'
                     + (f'checksum = "{checksum}"\n' if checksum else ""))
    return "\n".join(lines)


def main(root):
    root = Path(root).resolve()
    manifests = [path for path in tracked(root, "*Cargo.toml") if not path.startswith(SEPARATE)]
    original = {path: (root / path).read_text() for path in {*manifests, "Cargo.toml", "Cargo.lock"}}
    try:
        committed = set().union(*(registry_packages((root / path).read_text()) for path in tracked(root, "*Cargo.lock")))
        joined = join_manifests({path: original[path] for path in manifests})
        for path, text in joined.items():
            (root / path).write_text(text)
        # A nested workspace manifest without a package would claim the same members and fail to load.
        for path in set(manifests) - set(joined):
            (root / path).unlink()
        (root / "Cargo.lock").write_text(seed_lock(committed))
        subprocess.run(["cargo", "metadata", "--format-version", "1"], cwd=root, check=True, stdout=subprocess.DEVNULL)
        added = registry_packages((root / "Cargo.lock").read_text()) - committed
        if added:
            raise ValueError(f"not in a committed lockfile: {sorted((item[0], item[1]) for item in added)}")
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        for path, text in original.items():
            (root / path).write_text(text)
        print(f"::warning::CodeQL analyses the separate Cargo workspaces, which is slower: {error}")
        return
    print(f"Joined {len(joined) - 1} packages into one Cargo workspace for CodeQL.")


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else ".")
