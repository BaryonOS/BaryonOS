#!/usr/bin/env python3
"""Inventory compile-time embedded data in the J-20 selected Cargo packages.

Reads project and vendored sources from Git objects at the source commit and
registry sources from cached .crate archives, each verified against the
checksum in the Cargo.lock that the candidate register names.

Then checks the nine published executables (hash-pinned in j20-linked-symbols.json)
byte for byte: embedded user ELFs inside kernel.elf, linked asset bytes, and a
model-format magic scan over every allocated ELF section and the whole PE loader.

  python3 -I audit_includes.py --registry ~/.cargo/registry/cache/index.crates.io-1949cf8c6b5b557f \
      --published FILE... --write|--check
"""
import argparse, hashlib, io, json, re, struct, subprocess, sys, tarfile, tomllib
from pathlib import PurePosixPath as P, Path

REPO = Path(__file__).resolve().parents[3]
CANDIDATES = REPO / "docs/legal/j10-cargo-candidates.json"
RESULT = REPO / "docs/legal/j20-embedded-includes.json"
SOURCES = (".rs", ".S", ".s", ".asm")
MODEL_SUFFIXES = (".safetensors", ".gguf", ".ggml", ".onnx", ".pt", ".pth", ".tflite", ".npy", ".npz", ".h5")
LARGE = 1 << 20
LINKED = REPO / "docs/legal/j20-linked-symbols.json"
# Container signatures of common model formats; a hit is a lead to inspect, not a verdict.
MODEL_MAGIC = {"gguf": b"GGUF", "ggml": b"ggml", "safetensors-header": b'"data_offsets"', "zip/pytorch": b"PK\x03\x04",
               "numpy": b"\x93NUMPY", "tflite": b"TFL3", "hdf5": b"\x89HDF\r\n\x1a\n", "onnx-producer": b"onnx"}
MACRO = re.compile(r'\b(include_bytes|include_str|include)!\s*\(\s*("([^"\\]*)"|[^)]*\))')
ENV_ELF = re.compile(r'\benv!\s*\(\s*"(NOS_[A-Z0-9_]*_ELF)"')
INCBIN = re.compile(r'^\s*\.incbin\s+"([^"]+)"')
TESTY = {"tests", "benches", "examples", "fuzz", "test", "testdata"}
# Registry hits outside doc attributes: (package:file prefix) -> (check, disposition).
# "dev-gated" is verified mechanically in verify_dev_gate(); "licensed" checks the record exists.
REGISTRY_DISPOSITIONS = {
    "aead:src/dev": ("dev-gated", "test-vector macro module behind #[cfg(feature = \"dev\")]; no selected manifest enables the feature"),
    "cipher:src/dev": ("dev-gated", "test-vector macro module behind #[cfg(feature = \"dev\")]; no selected manifest enables the feature"),
    "digest:src/dev": ("dev-gated", "test-vector macro module behind #[cfg(feature = \"dev\")]; no selected manifest enables the feature"),
    "poly1305:src/fuzz": ("cfg-gated", "AVX2 fuzz corpus behind #[cfg(any(fuzzing, test))]; not compiled when poly1305 is built as a dependency"),
    "noto-sans-mono-bitmap:src/": ("licensed", "pre-rasterised Noto Sans Mono glyph bitmaps; licence record docs/legal/j10-copying-noto.md"),
}


def git(*args):
    return subprocess.run(["git", "-C", str(REPO), *args], check=True, capture_output=True).stdout


def context(path, line):
    if re.search(r'doc\s*=\s*include_str', line):
        return "doc-attribute"
    parts = set(P(path).parts[:-1]) | {P(path).stem}
    return "test-or-example" if parts & TESTY else "code"


def normalise(path):
    out = []
    for part in P(path).parts:
        if part == ".." and out and out[-1] != "..":
            out.pop()
        elif part != ".":
            out.append(part)
    return "/".join(out)


def scan(files, read, pkg, outside=None):
    """files: {relpath: size}; read(relpath) -> bytes; outside(path) -> bytes|None for project files beyond the package."""
    hits = []
    for rel in sorted(f for f in files if f.endswith(SOURCES)):
        text = read(rel).decode("utf-8", "replace")
        lines = text.splitlines()
        # Macros are matched across the whole text so that multiline invocations are inventoried.
        by_line = {}
        for m in MACRO.finditer(text):
            by_line.setdefault(text.count("\n", 0, m.start()) + 1, []).append(
                (m.group(1), m.group(3), " ".join(m.group(2).split())))
        for n, line in enumerate(lines, 1):
            found = by_line.get(n, [])
            if not found:
                found = [("env-elf", None, m.group(1)) for m in ENV_ELF.finditer(line)]
            found += [(".incbin", m.group(1), m.group(1)) for m in INCBIN.finditer(line)]
            for macro, lit, raw in found:
                hit = {"package": pkg, "file": rel, "line": n, "macro": macro, "context": context(rel, line)}
                env = ENV_ELF.search(raw)
                if env:
                    hit.update(target=env.group(1), resolution="kernel build environment payload (executable ELF built by tools/build.py)")
                elif lit is None:
                    hit.update(target=raw.strip(), resolution="non-literal path: unresolved")
                else:
                    tgt = normalise(str(P(rel).parent / lit))
                    if tgt in files:
                        data = read(tgt)
                        hit.update(target=tgt, size_bytes=len(data), sha256=hashlib.sha256(data).hexdigest(),
                                   resolution="resolved in package source")
                    elif outside and (data := outside(tgt)) is not None:
                        hit.update(target=tgt, size_bytes=len(data), sha256=hashlib.sha256(data).hexdigest(),
                                   resolution="resolved in repository at source commit (outside package root)")
                    else:
                        hit.update(target=tgt, resolution="target outside package tree: unresolved")
                hits.append(hit)
    return hits


def project_tree(commit, root):
    rows = git("ls-tree", "-r", "-l", "-z", commit, "--", root).decode().split("\0")
    files = {}
    for r in filter(None, rows):
        meta, path = r.split("\t", 1)
        files[path[len(root) + 1:]] = int(meta.split()[3])
    # A nested Cargo.toml is a separate package with its own register entry.
    nested = {str(P(f).parent) for f in files if f.endswith("/Cargo.toml")}
    files = {f: s for f, s in files.items() if not any(f.startswith(d + "/") for d in nested)}
    def outside(rel):
        path = normalise(f"{root}/{rel}")
        r = subprocess.run(["git", "-C", str(REPO), "show", f"{commit}:{path}"], capture_output=True)
        return r.stdout if r.returncode == 0 else None
    return files, lambda rel: git("show", f"{commit}:{root}/{rel}"), outside


def lock_checksum(commit, lock, name, version):
    data = tomllib.loads(git("show", f"{commit}:{lock}").decode())
    for p in data["package"]:
        if p["name"] == name and p["version"] == version:
            return p.get("checksum")
    raise SystemExit(f"{name} {version} not in {lock}")


def crate_tree(registry, commit, pkg):
    path = Path(registry) / f"{pkg['name']}-{pkg['version']}.crate"
    raw = path.read_bytes()
    digest = hashlib.sha256(raw).hexdigest()
    for lock in pkg["evidence_locks"]:
        want = lock_checksum(commit, lock, pkg["name"], pkg["version"])
        if want != digest:
            raise SystemExit(f"{path.name}: sha256 {digest} != {lock} checksum {want}")
    tar = tarfile.open(fileobj=io.BytesIO(raw), mode="r:gz")
    members = {m.name.split("/", 1)[1]: m for m in tar.getmembers() if m.isfile() and "/" in m.name}
    return {k: m.size for k, m in members.items()}, lambda rel: tar.extractfile(members[rel]).read(), digest


def enables_dev(manifest_text):
    """True when any dependency table in a Cargo.toml requests a feature named "dev"."""
    data = tomllib.loads(manifest_text)
    tables = [data.get("dependencies", {})] + [t.get("dependencies", {}) for t in data.get("target", {}).values()]
    return any(isinstance(d, dict) and "dev" in d.get("features", []) for t in tables for d in t.values())


def verify_dev_gate(name, read):
    lib = read("src/lib.rs").decode()
    if not re.search(r'#\[cfg\(feature = "dev"\)\]\s*pub mod dev;', lib):
        raise SystemExit(f"{name}: dev module is not gated by feature \"dev\"")


def alloc_sections(data):
    """(name, bytes) of SHF_ALLOC PROGBITS sections of a little-endian ELF64."""
    shoff, = struct.unpack_from("<Q", data, 0x28)
    shentsize, shnum, shstrndx = struct.unpack_from("<HHH", data, 0x3a)
    hdr = [struct.unpack_from("<IIQQQQ", data, shoff + i * shentsize) for i in range(shnum)]
    strtab = hdr[shstrndx][4]
    out = []
    for name, typ, flags, _addr, off, size in hdr:
        if flags & 2 and typ == 1:
            label = data[strtab + name:data.index(b"\0", strtab + name)].decode()
            out.append((label, data[off:off + size]))
    return out


def binaries(paths, hits):
    pinned = {e["sha256"]: e for e in json.loads(LINKED.read_text())["executables"]}
    files = {}
    for path in paths:
        data = Path(path).read_bytes()
        digest = hashlib.sha256(data).hexdigest()
        if digest not in pinned:
            raise SystemExit(f"{path}: sha256 {digest} is not a pinned published executable")
        files[pinned[digest]["role"]] = (pinned[digest], data)
    if missing := sorted({e["role"] for e in pinned.values()} - set(files)):
        raise SystemExit(f"published executables missing: {missing}")
    regions = {role: (alloc_sections(data) if e["format"] == "ELF64" else [("whole-file", data)])
               for role, (e, data) in files.items()}
    kernel = b"".join(b for _, b in regions["kernel"])
    embedded = []
    for role, (e, data) in sorted(files.items()):
        if role not in ("kernel", "loader-uefi"):
            embedded.append({"role": role, "sha256": e["sha256"], "size_bytes": len(data),
                             "occurrences_in_kernel_alloc_sections": kernel.count(data)})
    assets = []
    for h in hits:
        if h["context"] == "code" and "sha256" in h and h["package"] not in ("os-loader",):
            blob = read_target(h)
            found = sorted(r for r, secs in regions.items() if any(blob in b for _, b in secs))
            assets.append({"package": h["package"], "target": h["target"], "size_bytes": h["size_bytes"],
                           "byte_exact_in": found})
    magic = []
    for role, secs in sorted(regions.items()):
        for sec, b in secs:
            for label, sig in MODEL_MAGIC.items():
                if n := b.count(sig):
                    magic.append({"role": role, "section": sec, "signature": label, "count": n})
    sections = {role: [{"name": n, "size_bytes": len(b)} for n, b in secs]
                for role, secs in sorted(regions.items()) if role != "loader-uefi"}
    return {"embedded_user_elfs": embedded, "linked_assets": assets, "model_magic_hits": magic,
            "alloc_sections": sections}


READERS = {}


def read_target(h):
    return READERS[h["package"]](h["target"])


def audit(registry, published):
    cand = json.loads(CANDIDATES.read_text())
    commit = cand["source_commit"]
    hits, pkgs, total, largest, outside = [], [], 0, (0, None), None
    dev_enablers = []
    for pkg in sorted(cand["packages"], key=lambda p: (p["name"], p["version"])):
        if pkg["kind"] == "registry":
            files, read, digest = crate_tree(registry, commit, pkg)
            entry = {"crate_sha256": digest, "checksum_verified_against": pkg["evidence_locks"]}
        else:
            root = str(P(pkg["manifest"]).parent)
            files, read, outside = project_tree(commit, root)
            entry = {"root": root}
            for f, s in files.items():
                if f.endswith(".rs"):
                    total += s
                    largest = max(largest, (s, f"{root}/{f}"))
        if "Cargo.toml" in files and enables_dev(read("Cargo.toml").decode()):
            dev_enablers.append(pkg["name"])
        READERS[pkg["name"]] = (lambda rd, out: lambda t: rd(t) if not t.startswith("..") else out(t))(read, outside)
        found = scan(files, read, pkg["name"], None if pkg["kind"] == "registry" else outside)
        pkgs.append({"name": pkg["name"], "version": pkg["version"], "kind": pkg["kind"], **entry,
                     "source_files_scanned": sum(f.endswith(SOURCES) for f in files),
                     "rust_bytes": sum(s for f, s in files.items() if f.endswith(".rs")), "hits": len(found)})
        for h in found:
            if pkg["kind"] == "registry" and h["context"] != "doc-attribute":
                key = next((k for k in REGISTRY_DISPOSITIONS if f"{pkg['name']}:{h['file']}".startswith(k)), None)
                h["disposition"] = REGISTRY_DISPOSITIONS[key][1] if key else "UNCLASSIFIED"
                if key and REGISTRY_DISPOSITIONS[key][0] == "dev-gated":
                    verify_dev_gate(pkg["name"], read)
                    h["resolution"] = "feature-gated test-vector path (not resolved: module excluded)"
                elif key and REGISTRY_DISPOSITIONS[key][0] == "cfg-gated":
                    if not re.search(r'any\(fuzzing, test\)\s*\)\)\]\s*mod fuzz;', read("src/lib.rs").decode()):
                        raise SystemExit(f"{pkg['name']}: fuzz module is not gated by cfg(any(fuzzing, test))")
                    h["resolution"] = "cfg-gated fuzz corpus (resolved, but the module is excluded from dependency builds)"
                elif key and not (REPO / "docs/legal/j10-copying-noto.md").is_file():
                    raise SystemExit("licence record docs/legal/j10-copying-noto.md missing")
        hits += found
    if dev_enablers:
        raise SystemExit(f"feature \"dev\" requested by selected package manifests: {dev_enablers}")
    for h in hits:
        h["model_format_suspect"] = h["target"].lower().endswith(MODEL_SUFFIXES) or h.get("size_bytes", 0) >= LARGE
    bins = binaries(published, hits)
    return {
        "schema": "baryonos.j20-embedded-includes.v1",
        "source_commit": commit,
        "profile": cand["profile"],
        "candidate_register": "docs/legal/j10-cargo-candidates.json",
        "patterns": ["include_bytes!", "include_str!", "include!", 'env!("NOS_*_ELF")', ".incbin"],
        "dev_feature_check": "no Cargo.toml among the selected packages requests feature \"dev\" in a normal or target dependency table",
        "packages": pkgs,
        "hits": hits,
        "published_binaries": bins,
        "summary": {
            "packages": len(pkgs),
            "hits": len(hits),
            "code_hits": sum(h["context"] == "code" for h in hits),
            "model_format_suspects": sum(h["model_format_suspect"] for h in hits),
            "model_magic_hits": len(bins["model_magic_hits"]),
            "embedded_user_elfs_not_found_once": sum(e["occurrences_in_kernel_alloc_sections"] != 1
                                                     for e in bins["embedded_user_elfs"]),
            "unclassified_registry_hits": sum(h.get("disposition") == "UNCLASSIFIED" for h in hits),
            "unresolved_code_hits": sum("unresolved" in h["resolution"] and h["context"] == "code"
                                        and not h.get("disposition") for h in hits),
            "project_rust_bytes": total,
            "largest_project_rust_file": {"path": largest[1], "size_bytes": largest[0]},
        },
        "evidence_limit": (
            "Static source inventory of the package trees named by the J-10 candidate register; it does not "
            "prove which hits are compiled or linked, does not inspect build-script OUT_DIR outputs or "
            "toolchain (core/alloc/compiler_builtins) sources, and does not decode the exact linked ELF "
            "sections. A zero model-format count rules out literal model-file includes only, not model data "
            "encoded as source-level constants."),
    }


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--registry", required=True)
    a.add_argument("--published", nargs="+", required=True)
    g = a.add_mutually_exclusive_group(required=True)
    g.add_argument("--write", action="store_true")
    g.add_argument("--check", action="store_true")
    args = a.parse_args()
    out = json.dumps(audit(args.registry, args.published), indent=1) + "\n"
    if args.write:
        RESULT.write_text(out)
    elif RESULT.read_text() != out:
        print("j20-embedded-includes.json differs from regeneration", file=sys.stderr)
        return 1
    s = json.loads(out)["summary"]
    print(json.dumps(s))
    return 1 if any(s[k] for k in ("unclassified_registry_hits", "unresolved_code_hits", "model_format_suspects",
                                   "model_magic_hits", "embedded_user_elfs_not_found_once")) else 0


if __name__ == "__main__":
    sys.exit(main())
