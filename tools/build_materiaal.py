"""Build and snapshot the actual isolated desktop executables; never emulate UI."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
import sys

from common import ROOT, BUILD, TARGET, run_logged, sha256, sha256_bytes, source_hash
from build_users import inspect_user
from run_fpu import private_path, publish, publish_json


def sources(example: Path, environment: dict, features: str) -> set[Path]:
    """Only copy the locked local packages, plus the shared source included by path."""
    command = ["cargo", "+1.100.0", "metadata", "--locked", "--offline", "--format-version", "1",
               "--manifest-path", str(example / "Cargo.toml"), "--features", features,
               "--filter-platform", "x86_64-unknown-none"]
    clean = {k: v for k, v in environment.items() if k not in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS")}
    metadata = json.loads(subprocess.check_output(command, cwd=ROOT, env=clean))
    inputs = {Path("sdk/examples/system/src/support.rs"), (example / "linker.ld").relative_to(ROOT)}
    if example.name != "materiaal":
        inputs.add(Path("sdk/examples/calculator/src/bootstrap.rs"))
    if "test-picture" in features.split(","):
        inputs.add(Path("services/image-codec/fixtures/alpha.png"))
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


def stage(root: Path, example: Path, inputs: set[Path]) -> None:
    """Anchor local crate identities inside one workspace without editing the checkout."""
    relative = example.relative_to(ROOT)
    for name in inputs | {relative / "Cargo.lock"}:
        if name.is_absolute() or ".." in name.parts:
            raise ValueError("Application input must stay inside the workspace")
        source = private_path(ROOT / name, regular=True)
        dest = root / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        if source == example / "Cargo.toml":
            shutil.copyfile(source, dest)
        else:
            shutil.copy2(source, dest)
    member = root / relative
    manifest = member / "Cargo.toml"
    # Fail on a changed resolver or manifest layout instead of silently changing the build.
    package, rest = manifest.read_text(encoding="utf-8").split('[workspace]\nresolver = "2"\n')
    dependencies, profile = rest.split("[profile.", 1)
    manifest.write_text(package + dependencies, encoding="utf-8")
    (root / "Cargo.toml").write_text(
        f'[workspace]\nresolver = "2"\nmembers = ["{relative.as_posix()}"]\n'
        'exclude = ["crates", "ui", "services", "sdk"]\n[profile.' + profile,
        encoding="utf-8")
    shutil.copyfile(member / "Cargo.lock", root / "Cargo.lock")


@contextmanager
def native_workspace(example: Path, environment: dict, features: str):
    """Keep local crate identities relative to a private, locked workspace."""
    parent = private_path(Path(os.environ.get("NOS_BUILD_DIR", ROOT / "build")))
    parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=parent) as tmp:
        staged = Path(tmp) / "workspace"
        stage(staged, example, sources(example, environment, features))
        # Files passes its linker path globally. The other three apps share
        # dependency flags and pass the script only to the final executable.
        owner = parent / ("files-" + source_hash(staged) if example.name == "materiaal"
                          else "document-apps-" + source_hash(ROOT))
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
                document_close=False, auth_tpm_test=False, installer=False, installer_test=False, sign_in=False):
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
    if assist:
        specifications.append(("window-session", "window-assist", "NOS_WINDOW_ASSIST_ELF"))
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
    built = set()
    applications = []
    extra_env = {}
    for package, name, variable in specifications:
        target = private_path(targets[package])
        if package not in built:
            command=[sys.executable, "-B", str(ROOT / "sdk/examples" / package / "build.py")]
            if package == "window-session" and auth: command.append("--auth-principal")
            if package == "window-session" and auth_tpm_test: command.append("--auth-tpm-test")
            if package == "window-session" and sign_in: command.append("--sign-in")
            if package == "window-session" and assist: command.append("--assist-broker")
            if package == "window-session" and installer_test: command.append("--installer-test")
            if package == "window-session" and project_keys: command.append("--project-keys")
            if package == "window-session" and image_viewer: command.append("--document-apps")
            if package == "window-session" and document_close: command.append("--test-document-close")
            if package=="window-session" and fault_injection: command.append("--fault-injection")
            if package == "window-session" and session_preview: command.append("--session-preview")
            if save_conflict and package == "materiaal": command.append("--test-save-conflict")
            run_logged(command,
                       "build-materiaal-" + package,
                       extra_env={"CARGO_TARGET_DIR": str(target)})
            built.add(package)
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
    publish_json(output / "build-report.json", report)
    return extra_env, report
