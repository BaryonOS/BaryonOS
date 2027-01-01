#!/usr/bin/env python3
"""Build the real ring-3 compositor executable with its explicitly pinned app compiler."""
from __future__ import annotations
import json
import os
from pathlib import Path
import subprocess
import sys

EXAMPLE = Path(__file__).resolve().parent
ROOT = EXAMPLE.parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from common import environment as toolchain_environment, sha256
from build_materiaal import run_native
from build_users import path_remaps

TOOLCHAIN = "1.101.0"


def main() -> int:
    env = toolchain_environment()
    # Use the matching app linker explicitly, without changing the shell/default.
    version = subprocess.run(["rustc", f"+{TOOLCHAIN}", "-vV"], cwd=ROOT, env=env,
                             text=True, capture_output=True, check=True, timeout=15)
    if not version.stdout.startswith(f"rustc {TOOLCHAIN} "):
        raise ValueError("Unexpected compositor app compiler")
    host = next(line.removeprefix("host: ") for line in version.stdout.splitlines()
                if line.startswith("host: "))
    sysroot = subprocess.run(["rustc", f"+{TOOLCHAIN}", "--print", "sysroot"], cwd=ROOT,
                             env=env, text=True, capture_output=True, check=True, timeout=15)
    linker = Path(sysroot.stdout.strip()) / "lib/rustlib" / host / "bin/rust-lld"
    if os.name == "nt":
        linker = linker.with_suffix(".exe")
    if not linker.is_file():
        raise ValueError("Matching pinned compositor linker is missing")
    # Match the existing Cargo feature closure for every AUTH caller.
    auth_principal = any(flag in sys.argv for flag in ("--auth-principal", "--sign-in", "--auth-tpm-test"))
    flags = ["-C", "code-model=small", "-C", "relocation-model=static",
             "-C", "no-redzone=yes", "-C", f"linker={linker}",
             "-C", f"link-arg=-T{EXAMPLE / 'linker.ld'}", "-C", "link-arg=--no-pie",
             "-C", "link-arg=--build-id=none", "-C", "link-arg=-zmax-page-size=0x1000",
             "-C", "target-feature=-sse,-sse2,-sse3,-ssse3,-sse4.1,-sse4.2,-avx,-avx2", *path_remaps(env)]
    if auth_principal or "--project-keys" in sys.argv:
        # The key-state wire brings in the cipher crates; no SIMD in this kernel's processes.
        for name in ("chacha20", "poly1305", "sha2"): flags += ["--cfg", f'{name}_backend="soft"']
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    env.setdefault("CARGO_TARGET_DIR", str(ROOT / "build/sdk-window-session-rust190"))
    target = (ROOT / env["CARGO_TARGET_DIR"]).resolve()
    env["CARGO_TARGET_DIR"] = str(target)
    features = ["native", "dutch-from-file"]
    if "--auth-principal" in sys.argv: features.append("auth-principal")
    if "--auth-tpm-test" in sys.argv: features.append("auth-tpm-test")
    if "--sign-in" in sys.argv: features.append("sign-in")
    if "--assist-broker" in sys.argv: features.append("assist-broker")
    if "--installer-test" in sys.argv: features.append("installer-test")
    if "--try-session" in sys.argv: features.append("try-session")
    if "--trial-installation" in sys.argv: features.append("trial-installation")
    if "--console" in sys.argv: features.append("console")
    if "--project-keys" in sys.argv: features.append("project-keys")
    if "--document-apps" in sys.argv: features.append("document-apps")
    if "--test-document-close" in sys.argv: features.append("test-document-close")
    if "--fault-injection" in sys.argv: features.append("fault-injection")
    if "--app-trees" in sys.argv: features.append("app-trees")
    if "--session-preview" in sys.argv: features.append("session-preview")
    command = ["cargo", f"+{TOOLCHAIN}", "build", "--offline", "--locked", "--release",
               "--manifest-path", str(EXAMPLE / "Cargo.toml"), "--features", ",".join(features),
               "--bins", "--target", "x86_64-unknown-none"]
    result = run_native(EXAMPLE, command, env, app_toolchain=TOOLCHAIN, linker=str(linker))
    if result.returncode:
        return result.returncode
    from build_users import inspect_user
    binaries = {name: target / "x86_64-unknown-none/release" / name for name in ("window-compositor", "window-init")}
    extra_env = {"NOS_WINDOW_COMPOSITOR_ELF": str(binaries["window-compositor"]),
                 "NOS_WINDOW_INIT_ELF": str(binaries["window-init"])}
    if auth_principal:
        binaries["window-auth"] = target / "x86_64-unknown-none/release/window-auth"
        extra_env["NOS_WINDOW_AUTH_ELF"] = str(binaries["window-auth"])
    if "--installer-test" in sys.argv:
        binaries["installer-probe"] = target / "x86_64-unknown-none/release/installer-probe"
        extra_env["NOS_INSTALLER_SERVICE_ELF"] = str(binaries["installer-probe"])
    if "--assist-broker" in sys.argv or "--sign-in" in sys.argv:
        binaries["window-assist"] = target / "x86_64-unknown-none/release/window-assist"
        extra_env["NOS_WINDOW_ASSIST_ELF"] = str(binaries["window-assist"])
    if "--console" in sys.argv:
        binaries["window-entry"] = target / "x86_64-unknown-none/release/window-entry"
        # What reads the messages of apps, their documents, the clipboard and the network stays out of the
        # program that asks for secrets: it has no symbols of those modules. The desktop has them,
        # so the search sees them. Code that was inlined whole, or that got another name, escapes it.
        entry, desktop = (binaries[name].read_bytes() for name in ("window-entry", "window-compositor"))
        for name in ("nieuw_os_surface_protocol", "byuf_client", "notification_core", "clipboard", "recent_documents", "surface",
                     "network::parse"):
            symbol = "".join(f"{len(part)}{part}" for part in name.split("::")).encode()
            if symbol in entry or symbol not in desktop:
                print(json.dumps({"passed": False, "error": f"{name} in window-entry, or not in the desktop"}), flush=True)
                return 1
        extra_env["NOS_WINDOW_ENTRY_ELF"] = str(binaries["window-entry"])
    print(json.dumps({"passed": True, "native_runtime_performed": False,
                      "extra_env": extra_env,
                      "apps": [{"name": name, "sha256": sha256(binary), "elf": inspect_user(binary)}
                               for name, binary in binaries.items()]}), flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
