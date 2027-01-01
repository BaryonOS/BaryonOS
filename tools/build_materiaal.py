"""Build and snapshot the actual isolated desktop executables; never emulate UI."""
import json
import os
import shutil
import subprocess
import sys
import tomllib
from contextlib import contextmanager
from pathlib import Path
from tempfile import TemporaryDirectory

from build_users import inspect_user
from common import BUILD, ROOT, TARGET, run_logged, sha256, sha256_bytes, source_hash
from run_fpu import private_path, publish, publish_json

SDK_MEMBERS = {"keyring", "volume-docs"}
DOCUMENT_APPS = {"diagnostics-help", "table-editor", "image-viewer"}


def sdk_packages(packages: list, environment: dict):
    """Follow only path dependencies, without resolving unrelated registry packages."""
    known = {Path(p["manifest_path"]): p for p in packages}
    members = set(known)
    pending = members.copy()
    seen = set()
    while pending:
        manifest = pending.pop()
        if manifest in seen:
            continue
        seen.add(manifest)
        if manifest not in known:
            manifest.relative_to(ROOT)
            private_path(manifest, regular=True)
            command = ["cargo", "+1.101.0", "metadata", "--locked", "--offline", "--no-deps",
                       "--format-version", "1", "--manifest-path", str(manifest)]
            workspace = json.loads(subprocess.check_output(command, cwd=ROOT, env=environment))
            known.update((Path(p["manifest_path"]), p) for p in workspace["packages"])
        package = known[manifest]
        yield package
        # Cargo ignores dev-dependencies of non-members in the SDK build.
        for dep in package["dependencies"]:
            if "path" in dep and (manifest in members or dep["kind"] != "dev"):
                pending.add(Path(dep["path"]) / "Cargo.toml")


def sources(example: Path, environment: dict, features: str) -> set[Path]:
    """Only copy the locked local packages, plus the shared source included by path."""
    command = ["cargo", "+1.101.0", "metadata", "--locked", "--offline", "--format-version", "1",
               "--manifest-path", str(example / "Cargo.toml"), "--features", features,
               "--filter-platform", "x86_64-unknown-none"]
    if example.name in SDK_MEMBERS:
        command.append("--no-deps")
        package = tomllib.loads((example / "Cargo.toml").read_text(encoding="utf-8"))["package"]["name"]
        command[command.index("--features") + 1] = ",".join(f"{package}/{f}" for f in features.split(","))
    clean = {k: v for k, v in environment.items() if k not in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS")}
    metadata = json.loads(subprocess.check_output(command, cwd=ROOT, env=clean))
    linker = example.parent / "volume-docs" if example.name == "installer-service" else example
    inputs = {Path("sdk/examples/system/src/support.rs"), (linker / "linker.ld").relative_to(ROOT)}
    if example.name == "calculator":
        inputs.add(Path("sdk/examples/window-session/src/probe.rs"))
    if example.name == "window-session":
        inputs.add(Path("ui/native/src/session.rs"))
    if example.name in SDK_MEMBERS:
        inputs.add(Path("sdk/examples/window-session/src/init_link.rs"))
    if example.name in DOCUMENT_APPS:
        inputs.add(Path("sdk/examples/calculator/src/bootstrap.rs"))
    if "test-picture" in features.split(","):
        inputs.add(Path("services/image-codec/fixtures/alpha.png"))
    packages = metadata["packages"]
    if example.name in SDK_MEMBERS:
        packages = sdk_packages(packages, clean)
    for package in packages:
        if package["source"] is None:
            manifest = Path(package["manifest_path"]).relative_to(ROOT)
            inputs.add(manifest)
            # Local dependencies can embed their README as crate documentation.
            readme = manifest.with_name("README.md")
            if (ROOT / readme).is_file():
                inputs.add(readme)
            for target in package["targets"]:
                # Cargo discovers tests, examples and benches even for --bin.
                if not {"test", "example", "bench"}.intersection(target["kind"]):
                    inputs.add(Path(target["src_path"]).relative_to(ROOT))
            inputs.update(p.relative_to(ROOT) for p in (ROOT / manifest.parent / "src").rglob("*.rs"))
            # Text that a crate shows, such as the agreement of the installer.
            inputs.update(p.relative_to(ROOT) for p in (ROOT / manifest.parent / "licence").glob("*.txt"))
    inputs.update(p.relative_to(ROOT) for p in (ROOT / "ui/graphics/assets").rglob("*") if p.is_file())
    return inputs


def stage(root: Path, example: Path, inputs: set[Path]) -> None:
    """Anchor local crate identities inside one workspace without editing the checkout."""
    relative = example.relative_to(ROOT)
    sdk = example.name in SDK_MEMBERS
    workspace = Path("sdk") if sdk else relative
    for name in inputs | {workspace / "Cargo.lock"}:
        if name.is_absolute() or ".." in name.parts:
            raise ValueError("Application input must stay inside the workspace")
        source = private_path(ROOT / name, regular=True)
        dest = root / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        if not sdk and source == example / "Cargo.toml":
            shutil.copyfile(source, dest)
        else:
            shutil.copy2(source, dest)
    manifest = private_path(ROOT / workspace / "Cargo.toml", regular=True)
    raw = manifest.read_text(encoding="utf-8")
    original = tomllib.loads(raw)
    options = original.pop("workspace")
    profiles = original.pop("profile")
    resolver = options.get("resolver")
    if resolver is None and not sdk and original["package"]["edition"] == "2021":
        resolver = "2"
    if resolver not in ("2", "3") or options.keys() - {"resolver", "members", "exclude"}:
        raise ValueError("Unsupported native workspace")
    if sdk:
        members = ["sdk/" + item for item in options["members"]]
        if original:
            raise ValueError("Unexpected SDK configuration")
    else:
        if options.get("members", ["."]) != ["."] or "exclude" in options:
            raise ValueError("Unexpected standalone workspace")
        members = [relative.as_posix()]
        package, rest = raw.split("[workspace]\n")
        package += ("[" + rest.split("\n[", 1)[1]).split("[profile.", 1)[0]
        if tomllib.loads(package) != original:
            raise ValueError("Native package changed during staging")
        (root / relative / "Cargo.toml").write_text(package, encoding="utf-8")
    config = (f'[workspace]\nresolver = "{resolver}"\nmembers = {json.dumps(members)}\n'
              'exclude = ["crates", "ui", "services", "sdk", "drivers"]\n[profile.'
              + raw.split("[profile.", 1)[1])
    staged = tomllib.loads(config)
    if staged.keys() != {"workspace", "profile"} or staged["profile"] != profiles:
        raise ValueError("Native profiles changed during staging")
    (root / "Cargo.toml").write_text(config, encoding="utf-8")
    shutil.copyfile(root / workspace / "Cargo.lock", root / "Cargo.lock")


def run_native(example: Path, command: list[str], environment: dict, **details):
    """Keep package selection, target directory and link flags from the calling builder."""
    features = command[command.index("--features") + 1]
    with native_workspace(example, environment, features) as root:
        command = command.copy()
        manifest = root if example.name in SDK_MEMBERS else root / example.relative_to(ROOT)
        command[command.index("--manifest-path") + 1] = str(manifest / "Cargo.toml")
        env = environment.copy()
        env["CARGO_ENCODED_RUSTFLAGS"] += f"\x1f--remap-path-prefix={root}=/baryon-os"
        print(json.dumps({"command": command, "target_dir": env["CARGO_TARGET_DIR"], **details}), flush=True)
        return subprocess.run(command, cwd=ROOT, env=env, check=False)


@contextmanager
def native_workspace(example: Path, environment: dict, features: str):
    """Keep local crate identities relative to a private, locked workspace."""
    parent = private_path(Path(os.environ.get("NOS_BUILD_DIR", ROOT / "build")))
    # Serial profiles keep separate evidence directories. Anchor the remap
    # path to their explicit private target so Cargo can reuse dependencies.
    if "NOS_TARGET_DIR" in environment:
        parent = private_path(Path(environment["NOS_TARGET_DIR"]))
    parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=parent) as tmp:
        staged = Path(tmp) / "workspace"
        stage(staged, example, sources(example, environment, features))
        if example.name in DOCUMENT_APPS:
            owner = parent / ("document-apps-" + source_hash(ROOT))
        elif example.name == "materiaal":
            owner = parent / ("files-" + source_hash(staged))
        else:
            # Cargo runs from ROOT, outside the staged source and lockfile.
            inputs = [source_hash(staged)]
            for name in (".cargo/config.toml", ".cargo/config", "rust-toolchain.toml"):
                path = private_path(ROOT / name)
                if path.exists():
                    inputs.append(name + sha256(private_path(path, regular=True)))
            owner = parent / ("native-" + sha256_bytes("".join(inputs).encode()))
        try:
            owner.mkdir(mode=0o700)
        except FileExistsError:
            # Never reuse or remove a concurrent or interrupted build's directory.
            yield staged
            return
        try:
            root = staged.rename(owner / "workspace")
            yield root
        finally:
            shutil.rmtree(owner)


def build_users(*, probe=False, window_session=False, fault_injection=False, session_preview=False,
                image_viewer=False, auth=False, assist=False, project_keys=False,
                document_close=False, auth_tpm_test=False, installer=False, installer_test=False, sign_in=False,
                try_session=False, trial=False, console=False, app_trees=False, asking=False):
    if auth and (not window_session or probe or fault_injection or session_preview):
        raise ValueError("AUTH requires its separate window-session build profile")
    if assist and (not window_session or auth or probe or fault_injection or session_preview
                   or image_viewer):
        raise ValueError("The ASSIST broker requires its separate window-session TEST profile")
    if image_viewer and (not window_session or probe or session_preview):
        raise ValueError("Photos requires the interactive networked app profile")
    # A second writer inside the probe app, for run_materiaal_probe.py --case conflict.
    save_conflict = os.environ.get("NOS_TEST_SAVE_CONFLICT") == "1"
    if save_conflict and not probe:
        raise ValueError("The save conflict fixture requires the diagnostic probe profile")
    private_path(BUILD)
    private_path(TARGET)
    output = private_path(BUILD / "users/materiaal")
    specifications = [
        ("desktop-init", "desktop-init", "NOS_DESKTOP_INIT_ELF"),
        ("keyring", "keyring-service", "NOS_KEYRING_SERVICE_ELF"),
        ("volume-docs", "volume-service", "NOS_VOLUME_SERVICE_ELF"),
        ("materiaal", "materiaal-app", "NOS_MATERIAAL_ELF"),
        ("compositor", "native-compositor", "NOS_COMPOSITOR_ELF"),
        ("input-service", "input-source", "NOS_INPUT_SOURCE_ELF"),
        ("input-service", "input-policy", "NOS_INPUT_POLICY_ELF"),
    ]
    if window_session:
        specifications=[item for item in specifications if item[0] not in ("desktop-init","compositor")]
        specifications += [("window-session","window-init","NOS_WINDOW_INIT_ELF"),
                           ("window-session","window-compositor","NOS_WINDOW_COMPOSITOR_ELF"),
                           ("calculator","calculator-app","NOS_CALCULATOR_ELF")]
    if auth:
        specifications.append(("window-session", "window-auth", "NOS_WINDOW_AUTH_ELF"))
    if assist or sign_in:
        specifications.append(("window-session", "window-assist", "NOS_WINDOW_ASSIST_ELF"))
    if console:
        specifications.append(("window-session", "window-entry", "NOS_WINDOW_ENTRY_ELF"))
    if installer:
        specifications.append(("installer-service", "installer-service", "NOS_INSTALLER_SERVICE_ELF"))
    if installer_test:
        specifications.append(("window-session", "installer-probe", "NOS_INSTALLER_SERVICE_ELF"))
    targets = {}
    if image_viewer:
        document_apps = [
            ("image-viewer", "image-viewer-app", "NOS_IMAGE_VIEWER_ELF"),
            ("table-editor", "table-editor-app", "NOS_TABLE_EDITOR_ELF"),
            ("diagnostics-help", "diagnostics-help-app", "NOS_DIAGNOSTICS_HELP_ELF"),
        ]
        specifications += document_apps
        # Cargo fingerprints the -T path but not the contents of the linker script.
        scripts = "".join(sha256(private_path(ROOT / "sdk/examples" / app / "linker.ld", regular=True))
                          for app, _, _ in document_apps)
        shared = TARGET / ("materiaal-document-apps-" + sha256_bytes(scripts.encode()))
        targets = {app: shared for app, _, _ in document_apps}
    if probe:
        specifications.append(("desktop-init", "desktop-controller", "NOS_DESKTOP_CONTROLLER_ELF"))
    # Check all destinations before the first external command. In particular,
    # run_logged writes its three files on both success and failure; a later
    # per-component check would already be too late for an earlier linked log.
    private_path(output / "build-report.json")
    for package, name, _variable in specifications:
        if package not in targets:
            # The installer occupies the volume service's address range and uses its script.
            owner = "volume-docs" if package == "installer-service" else package
            script = private_path(ROOT / "sdk/examples" / owner / "linker.ld", regular=True)
            targets[package] = TARGET / f"materiaal-{package}-{sha256(script)}"
        private_path(targets[package])
        private_path(output / (name + ".elf"))
        for suffix in ("stdout.txt", "stderr.txt", "json"):
            private_path(BUILD / ("logs/build-materiaal-" + package + "." + suffix))
    output.mkdir(parents=True, exist_ok=True)
    parallel = False
    if window_session and not {"CARGO_BUILD_JOBS", "CARGO_MAKEFLAGS", "MAKEFLAGS"}.intersection(os.environ):
        try:
            parallel = hasattr(os, "sched_getaffinity") and len(os.sched_getaffinity(0)) >= 4
        except OSError:
            pass  # Keep the serial build if the CPU allowance is unknown.

    def compile_packages(packages):
        for package in packages:
            target = private_path(targets[package])
            command=[sys.executable, "-B", str(ROOT / "sdk/examples" / package / "build.py")]
            if package == "window-session" and auth: command.append("--auth-principal")
            if package == "window-session" and auth_tpm_test: command.append("--auth-tpm-test")
            if package == "window-session" and sign_in: command.append("--sign-in")
            if package in ("window-session", "materiaal", "table-editor") and try_session: command.append("--try-session")
            if package == "window-session" and trial: command.append("--trial-installation")
            if package == "window-session" and assist: command.append("--assist-broker")
            if package in ("window-session", "input-service") and console: command.append("--console")
            if package == "window-session" and installer_test: command.append("--installer-test")
            if package == "window-session" and project_keys: command.append("--project-keys")
            if package == "window-session" and image_viewer: command.append("--document-apps")
            if package == "window-session" and document_close: command.append("--test-document-close")
            if package=="window-session" and fault_injection: command.append("--fault-injection")
            if package == "window-session" and app_trees: command.append("--app-trees")
            if package == "table-editor" and app_trees: command += ["--sample", "--send-trees"]
            if package == "window-session" and session_preview: command.append("--session-preview")
            if asking and package == "table-editor": command.append("--test-asking")
            if save_conflict and package == "materiaal": command.append("--test-save-conflict")
            # The kernel of these profiles asks for the probe; the product has none.
            if fault_injection and package == "materiaal": command.append("--window-probe")
            env = {"CARGO_TARGET_DIR": str(target)}
            if parallel:
                env["CARGO_BUILD_JOBS"] = "2"
            run_logged(command, "build-materiaal-" + package, extra_env=env)

    if parallel:
        from concurrent.futures import ThreadPoolExecutor
        # Start the compositor alongside the services. If present, build
        # the document apps first on its worker because they share a target.
        # Join both workers before publishing any ELF.
        together = DOCUMENT_APPS | {"window-session"}
        with ThreadPoolExecutor(1) as pool:
            other = pool.submit(compile_packages, [p for p in targets if p in together])
            try:
                compile_packages(p for p in targets if p not in together)
            finally:
                # Chain simultaneous failures so both build errors reach the log.
                other.result()
    else:
        compile_packages(dict.fromkeys(package for package, _, _ in specifications))
    applications = []
    extra_env = {}
    for package, name, variable in specifications:
        target = private_path(targets[package])
        source = private_path(target / "x86_64-unknown-none/release" / name,
                              regular=True, cargo_output=True)
        destination = private_path(output / (name + ".elf"))
        publish(destination, source.read_bytes())
        applications.append({"name": name, "sha256": sha256(destination), "elf": inspect_user(destination)})
        extra_env[variable] = str(destination)
    report = {"passed": True, "native_runtime_performed": False,
              "probe_controller": probe, "apps": applications}
    if save_conflict:
        report["save_conflict_fixture"] = True
    if asking:
        report["asking_fixture"] = True
    publish_json(output / "build-report.json", report)
    return extra_env, report
