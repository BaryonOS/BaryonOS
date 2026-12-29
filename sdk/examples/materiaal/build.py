#!/usr/bin/env python3
"""Build only the isolated Materiaal executable; never boots or grants caps."""
from __future__ import annotations
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory

EXAMPLE = Path(__file__).resolve().parent
ROOT = EXAMPLE.parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from common import environment as toolchain_environment, source_hash
from run_fpu import private_path
from build_users import path_remaps


def sources(environment: dict, features: str) -> set[Path]:
    """Only copy the locked local packages, plus the shared source included by path."""
    command = ["cargo", "+1.100.0", "metadata", "--locked", "--offline", "--format-version", "1",
               "--manifest-path", str(EXAMPLE / "Cargo.toml"), "--features", features,
               "--filter-platform", "x86_64-unknown-none"]
    metadata = json.loads(subprocess.check_output(command, cwd=ROOT, env=environment))
    inputs = {Path("sdk/examples/system/src/support.rs"), Path("sdk/examples/materiaal/linker.ld")}
    for package in metadata["packages"]:
        if package["source"] is None:
            manifest = Path(package["manifest_path"]).relative_to(ROOT)
            inputs.add(manifest)
            for target in package["targets"]:
                # Cargo discovers tests, examples and benches even for --bin.
                if not {"test", "example", "bench"}.intersection(target["kind"]):
                    inputs.add(Path(target["src_path"]).relative_to(ROOT))
            inputs.update(p.relative_to(ROOT) for p in (ROOT / manifest.parent / "src").rglob("*.rs"))
    inputs.update(p.relative_to(ROOT) for p in (ROOT / "ui/graphics/assets").rglob("*") if p.is_file())
    return inputs


def stage(root: Path, inputs: set[Path]) -> None:
    """Anchor local crate identities inside one workspace without editing the checkout."""
    for name in inputs | {Path("sdk/examples/materiaal/Cargo.lock")}:
        if name.is_absolute() or ".." in name.parts:
            raise ValueError("Files input must stay inside the workspace")
        source = private_path(ROOT / name, regular=True)
        dest = root / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        if source == EXAMPLE / "Cargo.toml":
            shutil.copyfile(source, dest)
        else:
            shutil.copy2(source, dest)
    member = root / "sdk/examples/materiaal"
    manifest = member / "Cargo.toml"
    # Fail on a changed resolver or manifest layout instead of silently changing the build.
    package, rest = manifest.read_text(encoding="utf-8").split('[workspace]\nresolver = "2"\n')
    dependencies, profile = rest.split("[profile.release]")
    manifest.write_text(package + dependencies, encoding="utf-8")
    (root / "Cargo.toml").write_text(
        '[workspace]\nresolver = "2"\nmembers = ["sdk/examples/materiaal"]\n'
        'exclude = ["crates", "ui", "services", "sdk"]\n[profile.release]' + profile,
        encoding="utf-8")
    shutil.copyfile(member / "Cargo.lock", root / "Cargo.lock")


def main() -> int:
    features = "native"
    if "--test-save-conflict" in sys.argv:
        features += ",test-save-conflict"
    environment = toolchain_environment()
    parent = private_path(Path(os.environ.get("NOS_BUILD_DIR", ROOT / "build")))
    parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=parent) as tmp:
        staged = Path(tmp) / "workspace"
        stage(staged, sources(environment, features))
        # Rustflags include the linker path. Reuse it for identical inputs only.
        owner = parent / ("files-" + source_hash(staged))
        try:
            owner.mkdir(mode=0o700)
        except FileExistsError:
            # Never reuse or remove a concurrent or interrupted build's directory.
            return build(staged, environment, features)
        try:
            root = staged.rename(owner / "workspace")
            return build(root, environment, features)
        finally:
            shutil.rmtree(owner)


def build(root: Path, environment: dict, features: str) -> int:
    example = root / "sdk/examples/materiaal"
    # LTO needs the code model of the prebuilt core library. Both models are valid here:
    # linker.ld keeps every address below 2 GiB.
    flags = ["-C", "code-model=kernel", "-C", "relocation-model=static",
             "-C", "no-redzone=yes", "-C", "linker=rust-lld",
             "-C", f"link-arg=-T{example / 'linker.ld'}", "-C", "link-arg=--no-pie",
             "-C", "link-arg=--build-id=none", "-C", "link-arg=-zmax-page-size=0x1000",
             "-C", "target-feature=-sse,-sse2,-sse3,-ssse3,-sse4.1,-sse4.2,-avx,-avx2",
             *path_remaps(environment), f"--remap-path-prefix={root}=/baryon-os"]
    environment["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    environment.setdefault("CARGO_TARGET_DIR", str(ROOT / "build/sdk-materiaal"))
    # Share repeated machine sequences in the final Files binary. The pinned
    # compiler and linker still enforce the same 192 KiB executable limit.
    command = ["cargo", "+1.100.0", "rustc", "--offline", "--locked", "--release",
               "--manifest-path", str(example / "Cargo.toml"), "--features", features,
               "--bin", "materiaal-app", "--target", "x86_64-unknown-none",
               "--", "-C", "llvm-args=-enable-machine-outliner=always"]
    print(json.dumps({"command": command, "target_dir": environment["CARGO_TARGET_DIR"]}), flush=True)
    return subprocess.run(command, cwd=ROOT, env=environment, check=False).returncode

if __name__ == "__main__":
    sys.exit(main())
