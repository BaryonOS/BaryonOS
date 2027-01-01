"""CI-HOSTED: guard public-runner isolation and mandatory workflow coverage.

These checks inspect the checked-in configuration. The supply-chain fixture
executes one workflow shell fragment against isolated local fakes; it does not
execute GitHub's expression engine, download from the network, or provide
native QEMU acceptance.
"""

import ast
import contextlib
import fnmatch
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import re
import shlex
import signal
import stat
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import unicodedata
import unittest
from unittest import mock
import zipfile

import yaml


ROOT = Path(__file__).resolve().parents[1]
EVIDENCE_ACTION = ".github/actions/preserve-evidence/action.yml"
PAGES_PUBLISH = ".github/workflows/pages-publish.yml"
TRUSTED_BASE_ACTION = ".github/actions/trusted-base/action.yml"
CACHE_ACTION_VERSION = "v6.1.0"
CACHE_ACTION_SHA = "55cc8345863c7cc4c66a329aec7e433d2d1c52a9"
ACTIONLINT_VERSION = "1.7.12"
ACTIONLINT_SHA256 = "8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8"
ACTIONLINT_TAG_COMMIT = "914e7df21a07ef503a81201c76d2b11c789d3fca"
CHECKED_HOST_PROFILE = {
    "CARGO_PROFILE_TEST_OPT_LEVEL": "1",
    "CARGO_PROFILE_TEST_DEBUG_ASSERTIONS": "true",
    "CARGO_PROFILE_TEST_OVERFLOW_CHECKS": "true",
}
CARGO_NEXTEST_VERSION = "0.9.155"
CARGO_NEXTEST_SHA256 = "57a03a92e0777006803c182d1008645f63970ee1a6ccba205f06ae9971d3ded3"
CARGO_LLVM_COV_VERSION = "0.9.4"
CARGO_LLVM_COV_SHA256 = "d01fe75620737e7319bedcee93cd3a44d312ed0c0702cff6d4ea3e1a1f98b482"
CARGO_LLVM_COV_TAG_COMMIT = "72dbaf99c6db8ca85e6f85bf01796a679a3f6d23"
HOST_PYTHON_STEP = "Root Rust host tests"
# #494: the step's serial commands before it ran lanes; lanes may only regroup them. tools/tests is
# split by first letter, and test_host_python_tools_lanes_cover_every_file proves that covers all of it.
HOST_PYTHON_COMMANDS = (
    "mkdir -p build/coverage-raw/python",
    "python3 -m compileall -q tools tests userspace/tests experiments/quantum/native "
    "experiments/quantum/native/job experiments/ai/native-job .agents/skills/os-dev",
    "python3 -B -m unittest discover -s experiments/ai/native-job/tests",
    "python3 -B -m unittest discover -s experiments/quantum/native/tests",
    "python3 -B -m unittest discover -s tests -p 'test_ci_evidence*.py'",
    "coverage run --parallel-mode -m unittest discover -s tests -p 'test_ci_workflows.py'",
    "python3 -B -m unittest discover -s tests -p 'test_security_alerts_summary.py'",
    "python3 -B docs/pages-source/build_docs.py --check",
    "python3 -B -m unittest discover -s tests -p 'test_pages_site.py'",
    "python3 -B -m unittest discover -s tests -p 'test_tokenguard*.py'",
    "python3 -B tools/package_token_guard.py",
    "coverage run --parallel-mode -m unittest discover -s tests -p 'test_document_session_*.py'",
    "coverage run --parallel-mode -m unittest discover -s tests -p 'test_volume_*.py'",
    "coverage run --parallel-mode -m unittest discover -s tests -p 'test_system_*.py'",
    "coverage run --parallel-mode -m unittest discover -s tools/tests -p 'test_[a-m]*.py'",
    "coverage run --parallel-mode -m unittest discover -s tools/tests -p 'test_[n-z]*.py'",
    "python3 .agents/skills/os-dev/scripts/validate_skill.py",
    "coverage run --parallel-mode -m unittest discover -s .agents/skills/os-dev/tests -p 'test_*.py'",
)
# test_roadmap_runner needs default SIGINT/SIGQUIT, which a `&` job of a non-interactive shell loses.
HOST_PYTHON_FOREGROUND = "coverage run --parallel-mode -m unittest discover -s tools/tests -p 'test_[n-z]*.py'"
# Stands in for coverage and python3: records argv and ignored signals, fails on FAKE_FAIL.
HOST_PYTHON_FAKE = f"""#!{sys.executable} -I
import json, os, shlex, signal, sys
argv = [os.path.basename(sys.argv[0])] + sys.argv[1:]
ignored = [s.name for s in (signal.SIGINT, signal.SIGQUIT) if signal.getsignal(s) == signal.SIG_IGN]
record = os.open(os.environ["FAKE_RECORD"], os.O_WRONLY | os.O_APPEND | os.O_CREAT)
os.write(record, (json.dumps({{"argv": argv, "ignored": ignored}}) + "\\n").encode())
print("ran:", shlex.join(argv))
sys.exit(1 if shlex.join(argv) == os.environ["FAKE_FAIL"] else 0)
"""


def default_entry_signals():
    """Enter the step shell as a runner does, with SIGINT and SIGQUIT at their defaults."""
    for number in (signal.SIGINT, signal.SIGQUIT):
        signal.signal(number, signal.SIG_DFL)


# Non-required workflows skip only documentation and project metadata. The
# required ci.yml gates stay unfiltered (see test_required_gates_...).
METADATA_PATHS_IGNORE = [
    "docs/**",
    "**.md",
    ".github/ISSUE_TEMPLATE/**",
    ".github/DISCUSSION_TEMPLATE/**",
    ".github/workflows/project-classification.yml",
    "tools/project_classification.py",
    "tests/test_project_classification.py",
]
# "@nonnative" (#494 phase 5 C2): the pull_request trigger of these native workflows also
# skips the catalogue's core_only tooling metadata; their @metadata push run on main is the
# backstop. native-hid-input and native-xhci run plugins/** and stay on METADATA.
NONNATIVE_PATHS_IGNORE = METADATA_PATHS_IGNORE + [
    ".agents/**",
    ".claude/**",
    ".claude-plugin/**",
    ".codex/**",
    "plugins/**",
    ".c8rc.json",
    ".coveragerc",
    ".coderabbit.yaml",
    "deny.toml",
    "LICENSE",
    "MPL-2.0-FILES.txt",
]
NONNATIVE_WORKFLOWS = {
    "entropy-keys", "milestone-acceptance", "nas-core", "native-display-input", "native-foundation",
    "native-hw-inventory", "native-power", "native-rtc", "native-smp", "native-system",
    "native-window-session", "net-broker-quality", "process-management", "signed-updates",
}
# nas-core stays out: `cargo fmt --all` there also reads desktop crates.
DESKTOP_SKIPPING_WORKFLOWS = NONNATIVE_WORKFLOWS - {
    "nas-core", "native-display-input", "native-window-session", "signed-updates"} | {"native-xhci"}


def github_path_filter_matches(pattern, path):
    """Match GitHub path-filter globs: '*' stays within a segment, '**' spans."""
    regex, i = "", 0
    while i < len(pattern):
        if pattern.startswith("**", i):
            regex += ".*"
            i += 2
        elif pattern[i] == "*":
            regex += "[^/]*"
            i += 1
        else:
            regex += re.escape(pattern[i])
            i += 1
    return re.fullmatch(regex, path) is not None


def uses_reference_is_pinned(reference):
    """Accept immutable external references and checkout-contained local actions."""
    if not isinstance(reference, str) or not reference:
        return False
    if reference.startswith("./"):
        relative = reference[2:]
        if not relative or "\\" in relative or "@" in relative:
            return False
        path = Path(relative)
        if path.is_absolute() or ".." in path.parts:
            return False
        resolved = (ROOT / path).resolve()
        return resolved.is_relative_to(ROOT.resolve()) and resolved.exists()
    if reference.startswith("docker://"):
        return re.fullmatch(
            r"docker://[^\s@]+@sha256:[0-9a-f]{64}", reference
        ) is not None
    source, separator, revision = reference.rpartition("@")
    if not separator or re.fullmatch(r"[0-9a-f]{40}", revision) is None:
        return False
    parts = source.split("/")
    return len(parts) >= 2 and all(
        part not in {"", ".", ".."}
        and re.fullmatch(r"[A-Za-z0-9_.-]+", part) is not None
        for part in parts
    )


MILESTONE_DOCUMENT = ROOT / "docs/GITHUB-MILESTONES.md"
ROADMAP_DOCUMENT = ROOT / "docs/ROADMAP.md"
CANONICAL_MILESTONE_TITLES = (
    "M6 — Storage and Recovery",
    "M7 — Native Product Integration",
    "M8 — Networking and Security Hardening",
    "M9 — First Reference PC",
    "M10 — Second Architecture",
    "M11 — Experimental Community Release",
)
MILESTONE_FIELDS = (
    "Required outcome",
    "Acceptance evidence",
    "Decision gate",
    "Canonical sources",
)
CANONICAL_MILESTONE_LINKS = (
    "https://github.com/simonvanieperen/BaryonOS/blob/main/"
    "docs/ROADMAP.md#technical-milestones",
    "https://github.com/simonvanieperen/BaryonOS/blob/main/docs/PROGRESS.md",
)
LEGACY_MILESTONE_DESTINATIONS = {
    "K06 — Multicore and process isolation": "M7",
    "B02 / S09 — Encrypted storage and backups": "M6",
    "U02–U06 — A native desktop for everyday use": "M7",
    "N02–N04 — Internet, TLS and network permissions": "M8",
    "A02–A04 — Installing apps and using them daily": "M7",
    "P01–P04 — NAS, synchronisation and multiple devices": "M8",
    "L01 — Local system AI": "M7",
    "H02–H06 — Hardware, drivers and power": "M9",
    "B04–B06 — Chain of trust and security review": "M8",
    "R01–R03 — Full test release and maintenance": "M11",
}


# The one step whose failure may be tolerated outside evidence storage: without its answer the scan runs.
RUST_SCAN_DECISION = {
    "name": "Decide whether this merge group needs the Rust scan",
    "id": "scope",
    "if": "github.event_name == 'merge_group' && matrix.language == 'rust'",
    "continue-on-error": "true",
    "uses": "./.github/actions/merge-group-gate",
    "with": {"workflow": ".github/workflows/codeql.yml#rust"},
}


class GitHubMilestoneDocumentContractTests(unittest.TestCase):
    """Validate checked-in governance, not the live GitHub metadata state."""

    @classmethod
    def setUpClass(cls):
        """Decode the actual tracked bytes and load the canonical roadmap."""
        cls.raw = MILESTONE_DOCUMENT.read_bytes()
        cls.text = cls.raw.decode("utf-8", errors="strict")
        cls.roadmap = ROADMAP_DOCUMENT.read_text(encoding="utf-8")

    def milestone_section(self, title):
        """Return one exact milestone body without including later sections."""
        heading = f"## {title}\n"
        self.assertEqual(self.text.count(heading), 1, title)
        body = self.text.split(heading, 1)[1]
        return body.split("\n## ", 1)[0]

    def test_document_is_normalized_utf8_without_mojibake(self):
        """Copy-ready titles must retain their intended Unicode punctuation."""
        self.assertFalse(self.raw.startswith(b"\xef\xbb\xbf"), "unexpected UTF-8 BOM")
        self.assertEqual(self.text, unicodedata.normalize("NFC", self.text))
        for marker in ("\ufffd", "Ã", "Â", "â€"):
            with self.subTest(marker=marker):
                self.assertNotIn(marker, self.text)

    def test_exact_titles_match_the_canonical_roadmap(self):
        """Keep one ordered M6–M11 title family in both active documents."""
        titles = re.findall(r"^## (M(?:6|7|8|9|10|11)\b[^\n]*)$", self.text, re.MULTILINE)
        self.assertEqual(titles, list(CANONICAL_MILESTONE_TITLES))
        for title in CANONICAL_MILESTONE_TITLES:
            with self.subTest(title=title):
                self.assertEqual(self.roadmap.count(f"**{title}**"), 1)

    def test_each_description_has_four_fields_and_both_sources(self):
        """Every copyable description keeps the complete governance contract."""
        for title in CANONICAL_MILESTONE_TITLES:
            section = self.milestone_section(title)
            fields = re.findall(r"^\*\*([^*:\n]+):\*\*", section, re.MULTILINE)
            with self.subTest(title=title):
                self.assertEqual(fields, list(MILESTONE_FIELDS))
                for link in CANONICAL_MILESTONE_LINKS:
                    self.assertEqual(section.count(link), 1, link)

                roadmap_row = re.search(
                    rf"^\| \*\*{re.escape(title)}\*\* \| ([^|]+) \| ([^|]+) \| ([^|]+) \|$",
                    self.roadmap,
                    re.MULTILINE,
                )
                self.assertIsNotNone(roadmap_row)
                for field, expected in zip(MILESTONE_FIELDS[:3], roadmap_row.groups()):
                    value = re.search(
                        rf"^\*\*{re.escape(field)}:\*\*\s*(.*?)(?=^\*\*|\Z)",
                        section,
                        re.MULTILINE | re.DOTALL,
                    )
                    self.assertIsNotNone(value)
                    self.assertEqual(
                        " ".join(value.group(1).split()),
                        " ".join(expected.split()),
                        field,
                    )

    def test_legacy_objects_have_one_closing_migration_route(self):
        """Ten rubric objects map once, close after migration, and retain history."""
        rows = re.findall(
            r"^\| `([^`]+)` \| (M(?:6|7|8|9|10|11)) \|",
            self.text,
            re.MULTILINE,
        )
        self.assertEqual(len(rows), len(LEGACY_MILESTONE_DESTINATIONS))
        self.assertEqual(dict(rows), LEGACY_MILESTONE_DESTINATIONS)

        compact = " ".join(self.text.split())
        for invariant in (
            "Re-query every issue assigned to a legacy object",
            "at most one primary GitHub Milestone",
            "close rather than delete all ten legacy objects",
            "descriptions and closed history remain available",
            "no parallel active taxonomy remains",
        ):
            with self.subTest(invariant=invariant):
                self.assertIn(invariant, compact)

    def test_accepted_criteria_are_not_presented_as_unfinished(self):
        """Assignments #39 and #41 cover only their current residual scope."""
        rows = {
            number: (destination.strip(), scope.strip())
            for number, destination, scope in re.findall(
                r"^\| \[#(39|41)\]\([^)]*\)[^|]*\| ([^|]+) \| ([^|]+) \|$",
                self.text,
                re.MULTILINE,
            )
        }
        self.assertEqual(set(rows), {"39", "41"})
        self.assertTrue(rows["39"][0].startswith("M8"))
        self.assertIn("N01 is accepted", rows["39"][1])
        self.assertTrue(rows["41"][0].startswith("M8"))
        self.assertIn("B03 is accepted", rows["41"][1])


class UniqueKeyLoader(yaml.BaseLoader):
    """Keep `on` and boolean scalars as text and reject overwritten YAML keys."""

    def construct_mapping(self, node, deep=False):
        """Fail instead of silently accepting a duplicate workflow setting."""
        result = {}
        for key_node, value_node in node.value:
            key = self.construct_object(key_node, deep=deep)
            if key in result:
                raise yaml.constructor.ConstructorError(
                    None, None, f"duplicate YAML key: {key}", key_node.start_mark,
                )
            result[key] = self.construct_object(value_node, deep=deep)
        return result


class BrokerWorkflowTests(unittest.TestCase):
    """ADR-GITHUB-APP-TOKENS-20261210. Check rerun targets in the pinned YAML suite."""

    def check_workflow(self, text):
        workflow = yaml.load(text, Loader=UniqueKeyLoader)
        jobs = workflow["jobs"]
        self.assertTrue(jobs)
        # Each job needs an explicit read-only ceiling, locally or at workflow scope.
        for node in [workflow, *jobs.values()]:
            self.assertNotIn("environment", node)
            self.assertNotIn("secrets", node)
            if node is workflow and "permissions" not in workflow:
                continue
            permissions = node.get("permissions", workflow.get("permissions"))
            self.assertIsInstance(permissions, dict)
            self.assertLessEqual(set(permissions.values()), {"read", "none"})

        def inspect(value):
            if isinstance(value, dict):
                for key, child in value.items():
                    inspect(key)
                    inspect(child)
            elif isinstance(value, list):
                for child in value:
                    inspect(child)
            else:
                remaining = re.sub(r"(?i)\bsecrets\s*(?:\.\s*github_token\b|\[\s*'github_token'\s*\])", "", value)
                self.assertNotRegex(remaining, r"(?i)\bsecrets\b")

        inspect(workflow)

    def test_rerun_allowlist_matches_workflow_files(self):
        with mock.patch.object(sys, "path", [str(ROOT / "tools"), *sys.path]):
            from github_app_broker import RERUN_WORKFLOWS

        self.assertTrue(RERUN_WORKFLOWS)
        for entry in sorted(RERUN_WORKFLOWS):
            with self.subTest(workflow=entry):
                self.check_workflow((ROOT / entry).read_text())

    def test_rerun_guard_rejects_privilege_and_indirect_secret_access(self):
        safe = "permissions: {contents: read}\njobs:\n  build:\n    "
        for text in ("permissions: write-all\njobs: {build: {runs-on: linux}}",
                     safe + 'permissions: {contents: "write"}',
                     safe + 'environment: release',
                     safe + "secrets: inherit",
                     safe + "env: {X: \"${{ secrets['OTHER'] }}\"}",
                     safe + "env: {X: \"${{ secrets[key] }}\"}",
                     safe + "env: {X: \"${{ secrets.OTHER }}\"}",
                     "jobs: {build: {runs-on: linux}}"):
            with self.subTest(text=text), self.assertRaises(AssertionError):
                self.check_workflow(text)

    def test_rerun_guard_refuses_duplicate_permission_declarations(self):
        with self.assertRaises(yaml.constructor.ConstructorError):
            self.check_workflow("permissions: write-all\npermissions: {contents: read}\njobs: {build: {}}")


class DependabotContractTests(unittest.TestCase):
    """Cover independent build inputs without multiplying update PRs."""

    def setUp(self):
        self.config = yaml.load(
            (ROOT / ".github/dependabot.yml").read_text(encoding="utf-8"),
            Loader=UniqueKeyLoader,
        )

    def test_javascript_coverage_has_a_locked_weekly_update_path(self):
        """Keep host tooling out of product workspaces and verify every registry pin."""
        directory = ".github/tools/coverage"
        entry, = [update for update in self.config["updates"]
                  if update["package-ecosystem"] == "npm" and update.get("directory") == "/" + directory]
        self.assertEqual(entry["schedule"]["interval"], "weekly")
        self.assertEqual(entry["open-pull-requests-limit"], "1")
        manifest = json.loads((ROOT / directory / "package.json").read_text(encoding="utf-8"))
        self.assertIs(manifest["private"], True)
        version = manifest["dependencies"]["c8"]
        self.assertRegex(version, r"^[0-9]+[.][0-9]+[.][0-9]+$")
        packages = json.loads((ROOT / directory / "package-lock.json").read_text(encoding="utf-8"))["packages"]
        self.assertEqual(packages[""]["dependencies"], manifest["dependencies"])
        self.assertEqual(packages["node_modules/c8"]["version"], version)
        for path, package in packages.items():
            if path:
                with self.subTest(path=path):
                    self.assertTrue(package["resolved"].startswith("https://registry.npmjs.org/"))
                    self.assertRegex(package["integrity"], r"^sha512-[A-Za-z0-9+/]{86}==$")

    def test_every_update_uses_the_repository_maintenance_label(self):
        """Unrecognised labels leave dependency PRs unclassified (#494)."""
        for update in self.config["updates"]:
            with self.subTest(ecosystem=update["package-ecosystem"],
                              directory=update.get("directory", "multiple")):
                self.assertEqual(update["labels"], ["maintenance"])

    def test_pip_covers_each_ci_requirements_directory_once(self):
        """Propose updates for nested CI pins without duplicate PR streams."""
        files = subprocess.check_output(
            ["git", "ls-files", "-z", "--", ".github/requirements.txt",
             ".github/**/requirements.txt"], cwd=ROOT,
        ).decode().split("\0")
        expected = {"/" + Path(path).parent.as_posix() for path in files if path}
        self.assertIn("/.github/actions/setup-python", expected)
        configured = []
        for update in self.config["updates"]:
            if update["package-ecosystem"] != "pip":
                continue
            self.assertNotEqual("directory" in update, "directories" in update)
            directories = (update["directories"] if "directories" in update
                           else [update["directory"]])
            for path in directories:
                if path == "/.github" or path.startswith("/.github/"):
                    self.assertEqual(update["open-pull-requests-limit"], "1")
                    self.assertEqual(update["schedule"]["interval"], "weekly")
                    configured.append(path)
        self.assertCountEqual(configured, expected)

    def test_ci_yaml_parser_has_one_exact_binary_pin(self):
        """A proposed update still needs one approved wheel digest."""
        setup = ROOT / ".github/actions/setup-python"
        requirements = (setup / "requirements.txt").read_text(encoding="utf-8")
        pins = [line.strip() for line in requirements.splitlines()
                if line.strip() and not line.lstrip().startswith("#")]
        self.assertEqual(len(pins), 1)
        pin = re.fullmatch(r"PyYAML==(\d+\.\d+\.\d+) --hash=sha256:[0-9a-f]{64}", pins[0])
        self.assertIsNotNone(pin)
        workflow = (ROOT / ".github/workflows/native-smp.yml").read_text(encoding="utf-8")
        aggregate = yaml.load(workflow, Loader=UniqueKeyLoader)["jobs"]["smp-matrix-aggregate"]
        scripts = [step["run"] for step in aggregate["steps"] if "run" in step]
        assertions = [line.strip() for script in scripts for line in script.splitlines()
                      if line.strip().startswith("python3 -c ") and "yaml.__version__" in line]
        self.assertEqual(assertions, [
            f"""python3 -c 'import yaml; assert yaml.__version__ == "{pin.group(1)}", yaml.__version__'"""
        ])

    def test_each_owned_cargo_workspace_is_covered_once(self):
        """Find workspace boundaries, excluding members and vendored packages."""
        manifests = subprocess.check_output(
            ["git", "ls-files", "-z", "--", "Cargo.toml", "**/Cargo.toml"],
            cwd=ROOT,
        ).decode().split("\0")
        expected = set()
        for manifest in filter(None, manifests):
            data = tomllib.loads((ROOT / manifest).read_text(encoding="utf-8"))
            if "workspace" in data:
                directory = Path(manifest).parent.as_posix()
                expected.add("/" if directory == "." else "/" + directory)
        self.assertTrue(expected)
        # Its README: this host helper keeps one old decoder version to reproduce a counterexample.
        expected.remove("/services/image-codec/diagnostics")
        configured = []
        for update in self.config["updates"]:
            if update["package-ecosystem"] == "cargo":
                self.assertNotEqual("directory" in update, "directories" in update)
                configured.extend(
                    update["directories"] if "directories" in update
                    else [update["directory"]]
                )
        self.assertEqual(len(configured), len(set(configured)), "duplicate workspace")
        self.assertEqual(set(configured), expected)

    def test_multi_directory_updates_are_monthly_and_grouped(self):
        """Keep same-dependency updates together across independent roots."""
        for update in self.config["updates"]:
            if update["package-ecosystem"] != "cargo" or "directories" not in update:
                continue
            with self.subTest(directories=update["directories"]):
                self.assertEqual(update["schedule"]["interval"], "monthly")
                self.assertEqual(update["open-pull-requests-limit"], "2")
                self.assertEqual(update["groups"], {
                    "cargo-independent": {
                        "patterns": ["*"], "group-by": "dependency-name",
                    },
                })

    def test_codeql_action_steps_update_together(self):
        """CodeQL init and analyze refuse to run different releases in one job."""
        updates = [
            update for update in self.config["updates"]
            if update["package-ecosystem"] == "github-actions"
        ]
        self.assertEqual(len(updates), 1)
        self.assertEqual(updates[0]["groups"], {
            "codeql-action": {"patterns": ["github/codeql-action*"]},
        })
        workflow = (ROOT / ".github/workflows/codeql.yml").read_text(encoding="utf-8")
        pins = set(re.findall(r"uses: github/codeql-action/\w+@([0-9a-f]{40})", workflow))
        self.assertEqual(len(pins), 1, "every codeql-action step must use one release")

    def test_rust_toolchain_updates_are_bounded_and_active_launchers_stay_pinned(self):
        """Propose one compiler update and reject drift in active literal launchers."""
        updates = [
            update for update in self.config["updates"]
            if update["package-ecosystem"] == "rust-toolchain"
        ]
        self.assertEqual(len(updates), 1)
        update = updates[0]
        self.assertEqual(update["directory"], "/")
        self.assertEqual(update["schedule"], {
            "interval": "weekly",
            "day": "wednesday",
            "time": "06:00",
            "timezone": "Europe/Amsterdam",
        })
        self.assertEqual(update["open-pull-requests-limit"], "1")
        self.assertEqual(update["commit-message"]["prefix"], "chore(toolchain)")

        channel = tomllib.loads(
            (ROOT / "rust-toolchain.toml").read_text(encoding="utf-8")
        )["toolchain"]["channel"]
        self.assertRegex(channel, r"^\d+\.\d+\.\d+$")

        toolchain = (
            r"((?:\d+\.\d+(?:\.\d+)?|stable|beta|nightly)"
            r"(?:-[A-Za-z0-9_.]+)*)(?![A-Za-z0-9_.-])"
        )
        delimiter = r"(?=$|[\s\"',;)\]}\x60])"
        pin_patterns = {
            "launcher_command": re.compile(
                r"\b(?:cargo|rustc)\b[^\n]{0,80}?\+" + toolchain + delimiter
            ),
            "launcher_literal": re.compile(
                r"[\"']\+" + toolchain + r"(?=[\"'])"
            ),
            "rustup_install": re.compile(
                r"\brustup\s+toolchain\s+install\s+[\"']?"
                + toolchain + delimiter
            ),
            "toolchain_flag": re.compile(
                r"--toolchain(?:(?:=|\s+)\s*[\"']?|[\"']\s*,\s*[\"'])"
                + toolchain + delimiter
            ),
            "toolchain_constant": re.compile(
                rf"\b(?:RUST_)?TOOLCHAIN\s*=\s*[\"']{toolchain}[\"']"
            ),
            "matrix_value": re.compile(
                rf"\btoolchain\s*=\s*[\"']{toolchain}[\"']"
            ),
            "action_ref": re.compile(r"\brust-toolchain@" + toolchain + delimiter),
            "rustc_output": re.compile(
                r"\brustc\s+(\d+(?:\\?\.)\d+(?:(?:\\?\.)\d+)?"
                r"(?:-[A-Za-z0-9_.]+)*)(?![A-Za-z0-9_.-])" + delimiter
            ),
        }
        plain_toolchain = re.compile(toolchain + delimiter)
        source_suffixes = {".py", ".rs", ".sh", ".toml", ".yaml", ".yml"}
        excluded_prefixes = (
            ".agents/skills/os-dev/references/",
            "docs/",
            "experiments/quantum/third-party/",
            "services/image-codec/vendor/",
            "services/keyring/vendor/",
            "services/net-stack-vendor/",
        )
        # Keep legacy evidence and synthetic parser input explicit and bounded;
        # neither selects a compiler for normal work in this checkout.
        allowed_legacy_pins = {
            (
                "drivers/virtio-snd/verification/model-mutants.py",
                "launcher_command",
                "1.90.0",
            ): 1,
            (
                "drivers/virtio-snd/verification/model-mutants.py",
                "launcher_literal",
                "1.90.0",
            ): 1,
            ("tests/test_preflight.py", "rustc_output", "1.89.0"): 1,
            ("tests/test_preflight.py", "rustc_output", "1.101.0-nightly"): 1,
            ("tests/test_preflight.py", "rustc_output", "1.102.0"): 1,
            ("tools/tests/test_agent_pipeline.py", "rustup_install", "1.90.0"): 2,
        }
        observed_legacy_pins = {}
        drift = []
        pin_count = 0

        def record_pin(relative, line_number, label, found):
            nonlocal pin_count
            pin_count += 1
            found = found.replace(r"\.", ".")
            if found == channel:
                return
            key = (relative, label, found)
            if key in allowed_legacy_pins:
                observed_legacy_pins[key] = observed_legacy_pins.get(key, 0) + 1
            else:
                drift.append(f"{relative}:{line_number}:{label}={found}")

        tracked = subprocess.check_output(
            ["git", "ls-files", "-z"], cwd=ROOT
        ).decode().split("\0")
        for relative in filter(None, tracked):
            path = Path(relative)
            if relative.startswith(excluded_prefixes) and path.name != "AGENTS.md":
                continue
            if (
                path.suffix not in source_suffixes
                and path.name != "AGENTS.md"
                and relative != "CODEX-WORKFLOW.md"
            ):
                continue
            try:
                lines = (ROOT / path).read_text(encoding="utf-8").splitlines()
            except UnicodeDecodeError:
                continue
            for line_number, line in enumerate(lines, 1):
                if line.lstrip().startswith("#"):
                    continue
                for label, pattern in pin_patterns.items():
                    for match in pattern.finditer(line):
                        record_pin(relative, line_number, label, match.group(1))
                if re.search(r"\bfor\s+toolchain\s+in\b", line):
                    for match in plain_toolchain.finditer(line):
                        record_pin(
                            relative, line_number, "shell_toolchain_list", match.group(1)
                        )

        self.assertGreater(pin_count, 0)
        self.assertEqual(drift, [], "active Rust toolchain pins differ from " + channel)
        self.assertEqual(observed_legacy_pins, allowed_legacy_pins)


class WorkflowContractTests(unittest.TestCase):
    """Detect runner, credential, gate and deduplication regressions."""

    @classmethod
    def setUpClass(cls):
        """Read the actual workflows and local composite actions once per run."""
        cls.workflows = {}
        cls.actions = {}
        for directory, pattern, destination in [
            (ROOT / ".github/workflows", "*.y*ml", cls.workflows),
            (ROOT / ".github/actions", "**/action.y*ml", cls.actions),
        ]:
            for path in sorted(directory.glob(pattern)):
                destination[path.relative_to(ROOT).as_posix()] = yaml.load(
                    path.read_text(encoding="utf-8"), Loader=UniqueKeyLoader,
                )

    def jobs(self):
        """Yield every job, including manual and private-only maintenance jobs."""
        for path, workflow in self.workflows.items():
            for job_id, job in workflow["jobs"].items():
                yield path, job_id, job

    def test_only_main_keeps_the_python_download(self):
        restore = self.actions[".github/actions/setup-python/action.yml"]["runs"]["steps"][0]
        steps = self.workflows[".github/workflows/emulators.yml"]["jobs"]["build"]["steps"]
        save = next(step for step in steps if step["name"] == "Keep the Python download")
        self.assertIn("actions/cache/restore@", restore["uses"])
        self.assertEqual(save["with"], restore["with"])

    def test_python_cold_cache_rejects_bad_download_before_extraction(self):
        steps = self.actions[".github/actions/setup-python/action.yml"]["runs"]["steps"]
        setup = next(i for i, step in enumerate(steps) if step.get("uses", "").startswith("actions/setup-python@"))
        self.assertGreater(setup, 0)
        warm = steps[setup - 1]
        self.assertEqual(warm["if"], steps[setup]["if"])
        with tempfile.TemporaryDirectory() as root:
            env = dict(os.environ, RUNNER_TEMP=root, RUNNER_TOOL_CACHE=root, ImageOS="ubuntu24", RUNNER_ARCH="X64")
            env.pop("AGENT_TOOLSDIRECTORY", None)
            version = steps[setup]["with"]["python-version"]
            cache = Path(root) / "Python" / version
            # Keep the actual checksum command. No network or extraction.
            script = """curl() { echo fetch; printf broken > python.tar.gz; }
tar() { echo extracted; exit 99; }
""" + warm["run"]
            def run():
                return subprocess.run(["bash", "-eo", "pipefail", "-c", script],
                                      env=env, text=True, capture_output=True)
            cold = run()
            self.assertEqual(cold.returncode, 1, cold.stderr)
            self.assertIn("fetch", cold.stdout)
            self.assertNotIn("extracted", cold.stdout)
            self.assertFalse(cache.exists())
            # A cached copy with another hash is replaced by a download, never extracted.
            stored = Path(root) / "python-download/python.tar.gz"
            stored.write_text("changed")
            bad = run()
            self.assertEqual(bad.returncode, 1, bad.stderr)
            self.assertIn("fetch", bad.stdout)
            self.assertNotIn("extracted", bad.stdout)
            stored.write_text("good")
            pinned = re.search(r"[0-9a-f]{64}", script).group()
            good = subprocess.run(["bash", "-eo", "pipefail", "-c", script.replace(pinned, hashlib.sha256(b"good").hexdigest())],
                                  env=env, text=True, capture_output=True)
            self.assertNotIn("fetch", good.stdout)
            self.assertIn("extracted", good.stdout)
            (cache / "x64").mkdir(parents=True)
            partial = run()
            self.assertNotEqual(partial.returncode, 0)
            self.assertNotIn("fetch", partial.stdout)
            (cache / "x64.complete").touch()
            hit = run()
            self.assertEqual(hit.returncode, 0, hit.stderr)
            self.assertNotIn("fetch", hit.stdout)

    def test_rust_coverage_report_survives_the_actual_collection_step(self):
        # #730 (run 46891930968) exceeded the old 4 MiB cap (main was already 4,168,034 bytes);
        # one byte over it must now be retained.
        self.assert_coverage_report_retained("Rust", 4 * 1024 * 1024 + 1, 6 * 1024 * 1024)
        # The report leaves the step without indentation and without the methods, whose lines are
        # also in their class. Every line of a class stays (#1837).
        python, = (step["run"] for step in self.workflows[".github/workflows/ci.yml"]["jobs"]["host-quality"]["steps"]
                   if "coverage xml" in step.get("run", ""))
        self.assertEqual([line for line in python.splitlines() if not line.startswith("#")], [
            "coverage combine", "coverage xml",
            "sed -i 's/^[[:space:]]*//' build/coverage-raw/python/cobertura.xml"])
        report = "build/coverage-raw/rust-cobertura.xml"
        run, = (step["run"] for step in self.workflows[".github/workflows/ci.yml"]["jobs"]["host-quality"]["steps"]
                if f"--output-path {report}" in step.get("run", ""))
        shorten, = (line.strip() for line in run.splitlines() if line.strip().startswith("sed -i"))
        self.assertTrue(shorten.endswith(f" {report}"))
        self.assertLess(run.index(f"--output-path {report}"), run.index(shorten))
        full = """<class filename="a.rs">
                    <methods>
                        <method name="one">
                            <lines>
                                <line hits="1" number="2"/>
                            </lines>
                        </method>
                        <method name="two">
                            <lines>
                            </lines>
                        </method>
                        <method name="three"/>
                    </methods>
                    <lines>
                        <line hits="1" number="2"/>
                        <line hits="0" number="3"/>
                    </lines>
                </class>
"""
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory, report)
            path.parent.mkdir(parents=True)
            path.write_text(full)
            subprocess.run(["bash", "-euc", shorten], cwd=directory, check=True)
            self.assertEqual(path.read_text().split("\n"), [
                '<class filename="a.rs">', "<methods>", '<method name="three"/>', "</methods>", "<lines>", '<line hits="1" number="2"/>',
                '<line hits="0" number="3"/>', "</lines>", "</class>", ""])

    def test_net_tls_feature_suites_run_in_the_hosted_gate(self):
        """p3-test suites (loopback, TLS1) exist only behind the feature; without these steps no gate runs them."""
        runs = [step.get("run", "") for step in
                self.workflows[".github/workflows/net-tls-quality.yml"]["jobs"]["net-tls-quality"]["steps"]]
        manifest = "--manifest-path services/net-tls/Cargo.toml"
        for feature in ("b1-provider", "p3-test"):
            self.assertIn(f"cargo +1.101.0 test --locked {manifest} --features {feature}", runs)
            self.assertIn(f"cargo +1.101.0 clippy --locked {manifest} --all-targets --features {feature} -- -D warnings",
                          runs)

    def test_python_coverage_report_survives_the_actual_collection_step(self):
        self.assert_coverage_report_retained("Python", 2 * 1024 * 1024 + 1, 4 * 1024 * 1024)

    def test_the_release_registry_runs_the_base_copy_on_the_tested_commit(self):
        """#1269 option A: append-only against the trusted base, on PR and merge-queue commits."""
        steps = self.workflows[".github/workflows/ci.yml"]["jobs"]["privacy-commits"]["steps"]
        names = [step.get("name", "") for step in steps]
        check = steps[names.index("Check the release version registry with the base copy of the checker")]
        self.assertLess(names.index("Identify the trusted base"), names.index(check["name"]))
        self.assertEqual(check["env"], {"BASE_SHA": "${{ steps.base.outputs.base-sha }}",
                                        "TESTED_SHA": "${{ steps.base.outputs.tested-sha }}",
                                        "GIT_DIR": "${{ github.workspace }}/.git"})
        self.assertNotIn("continue-on-error", check)
        self.assertNotIn("${{", check["run"])
        self.assertIn('git cat-file blob "$BASE_SHA:tools/release_registry.py" > "$checker"', check["run"])
        lines = [line.strip() for line in check["run"].splitlines()]
        guard = lines.index('if ! git cat-file blob "$BASE_SHA:tools/release_registry.py" > "$checker"; then')
        # An unreadable base checker must stop the step, not just print a message.
        self.assertIn("exit 1", lines[guard + 1:lines.index("fi", guard)])
        self.assertEqual(check["if"], "${{ !cancelled() && steps.base.outcome == 'success' }}")
        # Exact last line: an appended "|| true" or second command must fail the test.
        self.assertEqual(check["run"].strip().splitlines()[-1],
                         'python3 -B -I "$checker" check --base "$BASE_SHA" --head "$TESTED_SHA"')
        checkout = steps[names.index("Checkout")]
        self.assertEqual(checkout["with"]["fetch-depth"], "0")

    def test_ci_rust_install_clears_a_partial_toolchain_first(self):
        # A partial preinstalled 1.100.0 broke rustup recovery on hosted VMs (bin/cargo-clippy conflict).
        for job_id, job in self.workflows[".github/workflows/ci.yml"]["jobs"].items():
            for step in job.get("steps", []):
                run = step.get("run", "")
                if "rustup toolchain install 1.101.0" in run:
                    lines = [line.strip() for line in run.splitlines()]
                    with self.subTest(job=job_id):
                        self.assertLess(lines.index("rustup toolchain uninstall 1.101.0 || true"),
                                        lines.index("rustup toolchain install 1.101.0 --profile minimal"))

    def assert_coverage_report_retained(self, language, observed_size, file_limit):
        """Archive an observed failing XML size through the actual caller and shell step."""
        steps = self.workflows[".github/workflows/ci.yml"]["jobs"]["host-quality"]["steps"]
        caller = next(step for step in steps
                      if step.get("name") == f"Preserve {language} coverage artifact")
        action = self.actions[EVIDENCE_ACTION]
        inputs = {name: spec.get("default", "") for name, spec in action["inputs"].items()}
        inputs.update(caller["with"])
        inputs["job-status"] = "success"
        collect = next(step for step in action["runs"]["steps"] if step.get("id") == "collect")
        header, footer = b'<coverage><packages/>', b'</coverage>\n'
        original = header + b" " * (observed_size - len(header) - len(footer)) + footer
        with tempfile.TemporaryDirectory(prefix="coverage-evidence-") as directory:
            root = Path(directory)
            workspace, runner = root / "workspace", root / "runner"
            (workspace / "tools").mkdir(parents=True)
            runner.mkdir()
            (workspace / "tools/ci_evidence.py").write_bytes((ROOT / "tools/ci_evidence.py").read_bytes())
            report = workspace / inputs["path"]
            report.parent.mkdir(parents=True)
            report.write_bytes(original)
            env = dict(os.environ, GITHUB_WORKSPACE=str(workspace), RUNNER_TEMP=str(runner),
                       GITHUB_OUTPUT=str(root / "outputs"), GITHUB_STEP_SUMMARY=str(root / "summary"))
            for name, expression in collect["env"].items():
                match = re.fullmatch(r"\$\{\{ inputs\.([\w-]+) \}\}", expression)
                self.assertIsNotNone(match)
                env[name] = str(inputs[match.group(1)])
            result = subprocess.run(["bash", "-e", "-o", "pipefail", "-c", collect["run"]],
                                    cwd=workspace, env=env, capture_output=True, text=True, check=False)
            self.assertEqual(result.returncode, 0, result.stderr)
            outputs = dict(line.split("=", 1) for line in (root / "outputs").read_text().splitlines())
            retained = Path(outputs["path"]) / inputs["path"]
            self.assertTrue(retained.is_file(), f"The {language} XML was omitted from compact evidence")
            self.assertEqual(retained.read_bytes(), original)
            receipt = json.loads((Path(outputs["path"]) / "_meta/receipt.json").read_text())
            self.assertEqual(receipt["retained"][0]["sha256"], hashlib.sha256(original).hexdigest())
            self.assertEqual(receipt["limits"]["file_bytes"], file_limit)
            self.assertEqual(receipt["limits"]["total_bytes_including_receipt"], 8 * 1024 * 1024)
            self.assertEqual(receipt["required_paths"], [inputs["path"]])
            self.assertEqual(outputs["required-files"], "true")

    def window_job(self):
        """Return the six-leg native window matrix job."""
        return self.workflows[WINDOW_WORKFLOW]["jobs"]["native-window-session"]

    def window_evidence_fixture(self, leg, *, serial_size=4 * 1024 * 1024):
        """Make synthetic archive inputs for one leg, never a native execution or acceptance report."""
        temporary = tempfile.TemporaryDirectory(prefix="window-evidence-")
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        workspace, runner = root / "workspace", root / "runner"
        (workspace / "tools").mkdir(parents=True)
        runner.mkdir()
        (workspace / "tools/ci_evidence.py").write_bytes((ROOT / "tools/ci_evidence.py").read_bytes())
        source = "a" * 40
        combination, = [entry for entry in matrix_combinations(self.window_job()) if entry["leg"] == leg]
        scale = int(combination["scale"])
        env = dict(os.environ, GITHUB_WORKSPACE=str(workspace), RUNNER_TEMP=str(runner),
                   GITHUB_SHA=source, NOS_WINDOW_LEG=leg, NOS_WINDOW_SCALE=combination["scale"],
                   CI_JOB_STATUS="success", GITHUB_OUTPUT=str(root / "index-output"))
        roles = {"native": ["native"], "library": ["library-write", "library-cold", "library-readonly",
                                                    "library-readonly-mode"],
                 "switcher": ["switcher"], "leaf-loss": ["leaf-loss"], "qsim": ["qsim"],
                 "session-route": ["session-route"]}[combination["mode"]]
        fingerprint = "b" * 64
        expected = {}
        reports = {}
        serial_line = b"Synthetic archive-size fixture; not QEMU evidence.\n"
        serial = (serial_line * (serial_size // len(serial_line) + 1))[:serial_size]
        self.assertEqual(len(serial), serial_size)
        for number, role in enumerate(roles, 1):
            # The read-only profile runs in its own build directory next to the leg's.
            directory = leg + "-" + role.removeprefix("library-") if role.startswith("library-readonly") else leg
            # run_window_qsim.py names its attempts window-qsim-<uuid hex>.
            prefix = "window-qsim-" if role == "qsim" else "window-"
            run = workspace / f"build/window-session-ci/{directory}/run/{prefix}{number:032x}"
            run.mkdir(parents=True)
            report = dict(source_commit=source, run_directory=str(run), scale=scale,
                          workspace_requested=role in ("native", "leaf-loss"),
                          clipboard_requested=role in ("native", "leaf-loss"),
                          leaf_loss_requested=role == "leaf-loss",
                          library_requested=role in ("library-write", "library-cold"),
                          library_cold=role == "library-cold", readonly_requested=role.startswith("library-readonly"),
                          readonly_mode_requested=role == "library-readonly-mode",
                          switcher_requested=role == "switcher", passed=True,
                          session_route_requested=role == "session-route",
                          source_sha256=fingerprint,
                          **({"kernel_feature": "native-window-session-qsim"} if role == "qsim" else {}),
                          serial_sha256=hashlib.sha256(serial).hexdigest(),
                          qmp_trace=[{"synthetic_archive_fixture": role}])
            data = json.dumps(report).encode()
            # Exact failed scale-2 report size from hosted artifact 14884099633.
            data += b" " * (1553981 - len(data))
            for name, content in (("result.json", data), ("serial.txt", serial)):
                path = run / name
                path.write_bytes(content)
                expected[path.relative_to(workspace).as_posix()] = content
            reports[role] = run / "result.json"
            # Existing summary/copy paths deliberately duplicate complete reports.
            (workspace / f"build/window-session-ci/{directory}/window-session-report.json").write_bytes(data)
            if role not in ("native", "leaf-loss", "qsim", "session-route"):
                name = f"switcher-native-scale{scale}.json" if role == "switcher" else role + "-report.json"
                copy = workspace / "build/window-session-ci/evidence" / name
                copy.parent.mkdir(parents=True, exist_ok=True)
                copy.write_bytes(data)
        for relative in ("evidence/source.json", leg + "/manifest.json"):
            path = workspace / "build/window-session-ci" / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            data = b'{"synthetic_archive_metadata": true, "source_commit": "%s", "source_sha256": "%s"}\n' % (
                source.encode(), fingerprint.encode())
            path.write_bytes(data)
            expected[path.relative_to(workspace).as_posix()] = data
        if leg == "qsim":
            for relative in ("build/window-session-ci/evidence/run_window_key_gates.txt",
                             "build/run/key/test-window-session-key-gates-report.json"):
                path = workspace / relative
                path.parent.mkdir(parents=True, exist_ok=True)
                expected[relative] = b'{"synthetic_archive_metadata": true}\n'
                path.write_bytes(expected[relative])
        return workspace, env, reports, expected, combination

    @staticmethod
    def action_outputs(path):
        """Read the runner's single-line and delimited output-file formats."""
        result = {}
        lines = iter(path.read_text().splitlines())
        for line in lines:
            if "<<" in line:
                key, delimiter = line.split("<<", 1)
                value = []
                for item in lines:
                    if item == delimiter:
                        break
                    value.append(item)
                result[key] = "\n".join(value)
            else:
                key, value = line.split("=", 1)
                result[key] = value
        return result

    def window_index(self, workspace, env):
        """Run the real proof-locator step of the native window matrix."""
        index, = [step for step in self.window_job()["steps"] if step.get("id") == "window-proof-paths"]
        return subprocess.run(["bash", "-e", "-o", "pipefail", "-c", index["run"]],
                              cwd=workspace, env=env, capture_output=True, text=True, check=False)

    def test_xhci_and_audio_join_isolated_builds_before_hda(self):
        """CI-EVIDENCE: neither worker can overwrite the other or hide its failure."""
        steps = self.workflows[".github/workflows/native-xhci.yml"]["jobs"]["native-xhci"]["steps"]
        script, = (s["run"] for s in steps if "tools/run_usb_hid.py --case" in s.get("run", ""))
        stub = """
        cargo() { touch fetched; }
        python3() {
          if [[ "$*" == *test-h03-audio-* && ! -f fetched ]]; then return 43; fi
          printf '%s %s %s %s\n' "$NOS_TARGET_DIR" "$CARGO_TARGET_DIR" "$NOS_BUILD_DIR" "${!#}" >> calls
          if [[ "${!#}" == "$FAIL" ]]; then return 42; fi
        }
        """
        for failure in ("", "test-xhci-no-dmar", "reports", "normal", "test-h03-audio-bootstrap", "pcm-absent"):
            with self.subTest(failure=failure), tempfile.TemporaryDirectory() as tmp:
                result = subprocess.run(
                    ["bash", "-eo", "pipefail", "-c", stub + script], cwd=tmp,
                    env={"PATH": os.defpath, "GITHUB_WORKSPACE": tmp, "FAIL": failure,
                         "NOS_TARGET_DIR": "native", "CARGO_TARGET_DIR": "host"},
                    capture_output=True, text=True, timeout=30, check=False,
                )
                self.assertEqual(result.returncode, 42 if failure else 0, result.stderr)
                calls = (Path(tmp) / "calls").read_text().splitlines()
                usb, audio = [], []
                for line in calls:
                    native, host, path, case = line.split()
                    image = Path(path).name
                    lane = audio if image.startswith(("snd", "audio-")) else usb
                    lane.append((native, host, case))
                self.assertTrue(usb and audio)
                for i in (0, 1):
                    self.assertTrue({row[i] for row in usb}.isdisjoint(row[i] for row in audio))
                self.assertEqual(usb[-1][2], failure if failure in ("test-xhci-no-dmar", "reports") else "neighbour")
                self.assertEqual(audio[-1][2], failure if failure in ("normal", "test-h03-audio-bootstrap") else "pcm-absent")

    def test_nvme_look_and_default_cases_join_before_usb_off_and_sound(self):
        """CI-EVIDENCE: isolated disks and targets, and either failure blocks the next builds."""
        steps = self.workflows[".github/workflows/native-xhci.yml"]["jobs"]["native-xhci"]["steps"]
        index, = (i for i, step in enumerate(steps) if "tools/run_nvme_look.py" in step.get("run", ""))
        script = steps[index]["run"]
        stub = r"""
        python3() {
          local task=${!#}
          case "$*" in
            *" cargo "*" clippy "*) task=clippy ;;
            *" cargo "*" test "*) task=test ;;
          esac
          printf '%s %s %s %s\n' "$NOS_TARGET_DIR" "$CARGO_TARGET_DIR" "${NOS_BUILD_DIR##*/}" "$task" >> calls
          if [[ "$task" == "$FAIL" ]]; then return 42; fi
        }
        """
        probe, look = "tools/run_nvme.py", "tools/run_nvme_look.py"
        for failure in ("", "native-nvme-probe", probe, "clippy", "test", look):
            with self.subTest(failure=failure), tempfile.TemporaryDirectory() as tmp:
                result = subprocess.run(
                    ["bash", "-eo", "pipefail", "-c", stub + script], cwd=tmp,
                    env={"PATH": os.defpath, "GITHUB_WORKSPACE": tmp, "FAIL": failure,
                         "NOS_TARGET_DIR": "native", "CARGO_TARGET_DIR": "host"},
                    capture_output=True, text=True, timeout=30, check=False,
                )
                self.assertEqual(result.returncode, 42 if failure else 0, result.stderr)
                calls = (Path(tmp) / "calls").read_text().splitlines()
                self.assertEqual(calls[0], "native host nvme native-nvme-probe")
                expected = [] if failure == "native-nvme-probe" else [f"native host nvme {probe}"]
                if expected:
                    for command in ("clippy", "test", look):
                        expected.append(f"native-usb host-usb look {command}")
                        if failure == command:
                            break
                self.assertCountEqual(calls[1:], expected)
        following = steps[index + 1]
        self.assertNotIn("if", following)
        self.assertIn("native-nvme-probe-usb-off", following["run"])
        self.assertIn("native-hda-beside", following["run"])

    def test_native_audio_fetches_sdk_before_offline_catalog_build(self):
        steps = self.workflows[".github/workflows/native-xhci.yml"]["jobs"]["native-xhci"]["steps"]
        commands = "\n".join(step.get("run", "") for step in steps)
        self.assertLess(commands.index("cargo +1.101.0 fetch --locked --manifest-path sdk/Cargo.toml"),
                        commands.index("--kernel-feature \"test-h03-audio-"))

    def test_hid_report_tracks_the_current_run_on_failure(self):
        steps = self.workflows[".github/workflows/native-hid-input.yml"]["jobs"]["native-hid-input"]["steps"]
        script, = (step["run"] for step in steps if "--xhci-session" in step.get("run", ""))
        stub = """
        python3() {
          [[ "$*" == *tools/build.py* ]] && return 0
          echo "$name" >> calls
          if [[ "$name" != usb-only || "$MODE" == report ]]; then
            echo "$name" > window-session-report.json
          fi
          if [[ "$name" == usb-only && "$MODE" != missing ]]; then return 42; fi
        }
        """
        for mode, status in (("report", 42), ("no-report", 42), ("missing", 1), ("stale", 1)):
            with self.subTest(mode=mode), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                if mode == "stale":
                    (root / "window-session-report.json").write_text("stale")
                result = subprocess.run(
                    ["bash", "-eo", "pipefail", "-c", stub + script], cwd=tmp,
                    env={"PATH": os.defpath, "NOS_BUILD_DIR": tmp, "MODE": mode},
                    capture_output=True, text=True, timeout=10, check=False,
                )
                self.assertEqual(result.returncode, status, result.stderr)
                if mode == "stale":
                    self.assertFalse((root / "calls").exists())
                    continue
                self.assertEqual((root / "calls").read_text().splitlines(), ["no-usb", "usb-only"])
                self.assertEqual((root / "session-no-usb-report.json").read_text().strip(), "no-usb")
                failed = root / "session-usb-only-report.json"
                if mode == "report":
                    self.assertEqual(failed.read_text().strip(), "usb-only")
                else:
                    self.assertFalse(failed.exists())

    def test_native_audio_reports_are_required_individually(self):
        """#1853: the absent-device case shares the PCM build but has its own report."""
        steps = self.workflows[".github/workflows/native-xhci.yml"]["jobs"]["native-xhci"]["steps"]
        preserve, = [step for step in steps if step.get("uses") == "./.github/actions/preserve-evidence"]
        required = preserve["with"]["required-paths"].splitlines()
        for case in ("bootstrap", "ipc", "full", "right", "pcm", "pcm-absent"):
            build = case.removesuffix("-absent")
            self.assertIn(f"build/xhci-native/audio-{build}/h03-audio-{case}.json", required)

    def test_d1_allows_only_compact_evidence_and_download_contract_fixtures(self):
        """Check every upload route, including dispatch with full evidence requested."""
        active = []
        for path, _, step in self.steps():
            if not step.get("uses", "").startswith("actions/upload-artifact@"):
                continue
            if path == EVIDENCE_ACTION and step["id"] in {"package", "full"}:
                # The pause must be unconditional even on a successful manual run.
                self.assertTrue(step["if"].startswith("${{ false && "))
                self.assertNotIn("||", step["if"])
                continue
            active.append((path, step["with"]["path"]))
        contract = ".github/actions/artifact-download-contract/action.yml"
        self.assertCountEqual(active, [
            (EVIDENCE_ACTION, "${{ steps.collect.outputs.path }}"),
            (contract, "build/action-contract-input/a/"),
            (contract, "build/action-contract-input/b/"),
            (contract, "build/action-contract-input/unrelated/"),
        ])

    def test_package_retention_covers_manual_test_versions_only(self):
        """Retain the configured periods even while D1 pauses distribution."""
        by_id = {step.get("id"): step for step in self.actions[EVIDENCE_ACTION]["runs"]["steps"]}
        self.assertEqual({name: by_id[name]["with"]["retention-days"]
                          for name in ("reports", "full", "package")},
                         {"reports": "3", "full": "1",
                          "package": "${{ github.event_name == 'workflow_dispatch' && 14 || 1 }}"})

    def preserve_inputs(self, step, combination, env, outputs=None):
        """Render one preserve-evidence call for a matrix combination and step outputs."""
        action = self.actions[EVIDENCE_ACTION]
        inputs = {name: spec.get("default", "") for name, spec in action["inputs"].items()}
        inputs.update(step["with"])
        inputs["job-status"] = env["CI_JOB_STATUS"]
        inputs["full-evidence"] = "false"  # Ordinary PR fixture; no uploads are executed.
        for key in ("path", "required-paths", "name", "package-path"):
            value = render_matrix(inputs[key], combination)
            value = re.sub(r"\$\{\{ matrix\.scale == (\d) && '([^']+)' \|\| '' \}\}",
                           lambda match: match.group(2) if combination["scale"] == match.group(1) else "", value)
            value = re.sub(r"\$\{\{ steps\.window-proof-paths\.outputs\.([\w-]+) \}\}",
                           lambda match: outputs[match.group(1)], value)
            # A skipped step has no outputs, as on the first scale.
            value = value.replace("${{ steps.net-recovery.outputs.reports }}", (outputs or {}).get("reports", ""))
            self.assertNotIn("${{", value)
            inputs[key] = value
        return inputs

    def window_evidence_callers(self, workspace, env, combination):
        """Run the real path-index step and render this leg's preservation inputs."""
        result = self.window_index(workspace, env)
        self.assertEqual(result.returncode, 0, result.stderr)
        outputs = self.action_outputs(Path(env["GITHUB_OUTPUT"]))
        callers = []
        for step in self.window_job()["steps"]:
            if step.get("uses") != "./.github/actions/preserve-evidence":
                continue
            if step.get("if") == "${{ always() && matrix.mode == 'library' }}" and combination["mode"] != "library":
                continue
            callers.append((step.get("id", "final"), self.preserve_inputs(step, combination, env, outputs)))
        return callers

    def collect_window_fixture(self, workspace, base_env, inputs, name):
        """Execute the actual composite collector shell, with its unchanged bounds."""
        collect = next(step for step in self.actions[EVIDENCE_ACTION]["runs"]["steps"]
                       if step.get("id") == "collect")
        output = workspace.parent / (name + ".outputs")
        env = dict(base_env, GITHUB_OUTPUT=str(output),
                   GITHUB_STEP_SUMMARY=str(workspace.parent / (name + ".summary")))
        for key, expression in collect["env"].items():
            match = re.fullmatch(r"\$\{\{ inputs\.([\w-]+) \}\}", expression)
            self.assertIsNotNone(match)
            env[key] = str(inputs[match.group(1)])
        result = subprocess.run(["bash", "-e", "-o", "pipefail", "-c", collect["run"]],
                                cwd=workspace, env=env, capture_output=True, text=True, check=False)
        outputs = self.action_outputs(output)
        directory = Path(outputs["path"])
        receipt = json.loads((directory / "_meta/receipt.json").read_text())
        return result, directory, receipt, outputs

    def test_window_every_leg_retains_its_original_proof_pairs(self):
        for leg in WINDOW_LEGS:
            with self.subTest(leg=leg):
                self.assert_window_evidence_plan(leg)

    def test_window_observed_scale2_report_and_serial_are_not_omitted(self):
        self.assert_window_evidence_plan("native-scale2", serial_size=1556536)

    def assert_window_evidence_plan(self, leg, **options):
        """Large independent runs must not compete with duplicates in one 7 MiB payload."""
        workspace, env, reports, expected, combination = self.window_evidence_fixture(leg, **options)
        retained = {}
        proof_count = 0
        for name, inputs in self.window_evidence_callers(workspace, env, combination):
            result, directory, receipt, outputs = self.collect_window_fixture(workspace, env, inputs, name)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(receipt["limits"]["total_bytes_including_receipt"], 8 * 1024 * 1024)
            self.assertLessEqual(sum(item["size_bytes"] for item in receipt["retained"]), 7 * 1024 * 1024)
            self.assertEqual(receipt["unretained_required_paths"], [])
            for item in receipt["retained"]:
                data = (directory / item["path"]).read_bytes()
                self.assertEqual(hashlib.sha256(data).hexdigest(), item["sha256"])
                retained[item["path"]] = data
            if name != "final":
                proof_count += 1
                self.assertEqual(len(receipt["required_paths"]), 2)
                self.assertEqual(set(receipt["required_paths"]),
                                 {item["path"] for item in receipt["retained"]})
                self.assertEqual(receipt["limits"]["file_bytes"], 4 * 1024 * 1024)
                self.assertEqual(outputs["required-files"], "true")
                self.assertEqual(inputs["full-evidence"], "false")
                self.assertEqual(inputs["package-path"], "")
        for path, content in expected.items():
            self.assertIn(path, retained, "Required native proof was omitted: " + path)
            self.assertEqual(retained[path], content)
        self.assertEqual(proof_count, len(reports))

    def test_window_required_proof_omissions_fail_the_actual_collector(self):
        """Missing, oversized and aggregate-excess evidence must fail a successful job."""
        for cause in ("missing", "per-file", "aggregate"):
            with self.subTest(cause=cause):
                workspace, env, reports, _, combination = self.window_evidence_fixture("native-scale2")
                callers = dict(self.window_evidence_callers(workspace, env, combination))
                inputs = callers["window-native-proof"]
                serial_log = reports["native"].with_name("serial.txt")
                if cause == "missing":
                    serial_log.unlink()
                elif cause == "per-file":
                    serial_log.write_bytes(b"x" * (4 * 1024 * 1024 + 1))
                else:
                    report = reports["native"]
                    report.write_bytes(report.read_bytes().ljust(4 * 1024 * 1024, b" "))
                result, _, receipt, outputs = self.collect_window_fixture(workspace, env, inputs, cause)
                self.assertEqual(result.returncode, 2, result.stderr)
                self.assertEqual(outputs["required-files"], "false")
                self.assertIn(serial_log.relative_to(workspace).as_posix(), receipt["unretained_required_paths"])

    def test_window_failed_run_and_first_library_run_remain_diagnostic_evidence(self):
        """A later failed case does not discard earlier proof or invent a job pass."""
        workspace, env, reports, _, combination = self.window_evidence_fixture("library")
        env["CI_JOB_STATUS"] = "failure"
        raw = json.loads(reports["library-cold"].read_text())
        raw["passed"] = False
        reports["library-cold"].write_text(json.dumps(raw))
        callers = dict(self.window_evidence_callers(workspace, env, combination))
        for identifier, role in (("window-native-proof", "library-write"),
                                 ("window-library-cold-proof", "library-cold")):
            result, _, receipt, _ = self.collect_window_fixture(workspace, env, callers[identifier], role)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(receipt["job_status_before_archive"], "failure")
            self.assertEqual(receipt["unretained_required_paths"], [])
            self.assertIn(reports[role].relative_to(workspace).as_posix(),
                          {item["path"] for item in receipt["retained"]})
        # A failed leg without any run keeps its index (and failure) instead of crashing.
        workspace, env, reports, _, combination = self.window_evidence_fixture("switcher-scale2")
        env["CI_JOB_STATUS"] = "failure"
        reports["switcher"].unlink()
        self.window_evidence_callers(workspace, env, combination)

    def test_window_missing_normal_manifest_fails_despite_other_retained_proof(self):
        """The packaging job's collection binds the normal build it packaged."""
        workspace, env, _, _, _ = self.window_evidence_fixture("native-scale2")
        job = self.workflows[WINDOW_WORKFLOW]["jobs"]["normal-and-package"]
        preserve, = [step for step in job["steps"] if step.get("uses") == "./.github/actions/preserve-evidence"]
        prefix = "build/window-session-ci/"
        self.assertEqual(set(self.preserve_inputs(preserve, {"scale": "1"}, env)["required-paths"].split()), {
            prefix + "evidence/source.json", prefix + "normal/manifest.json",
            prefix + "evidence/package.json", prefix + "evidence/package.sha256",
            prefix + "normal/window-session-net-report.json",
            prefix + "normal/window-session-net-vm-fr-swtpm-crb-report.json",
            prefix + "normal/window-session-net-vgamem16-report.json",
            prefix + "normal/window-session-net-vgamem2-report.json",
            prefix + "net-resolve/manifest.json",
            prefix + "net-resolve/window-session-net-resolve-report.json",
            prefix + "net-relink/manifest.json",
            prefix + "net-relink/window-session-net-relink-report.json",
            prefix + "net-settings-fault/manifest.json",
            prefix + "net-settings-fault/window-session-net-settings-write-fail-report.json",
            prefix + "normal/window-session-net-settings-unavailable-report.json",
            prefix + "normal/window-session-net-settings-full-report.json",
            prefix + "normal/session-stop-no-disk.json", prefix + "normal/session-stop-write-fail.json",
            prefix + "evidence/image-sbom-digest.txt", prefix + "evidence/bundle-sbom-digest.json",
            prefix + "evidence/product-cold-pins.json", prefix + "evidence/product-cold.txt",
            prefix + "normal/product-cold/product-cold-result.json"})
        # The step itself lists the cases of the runner, runs exactly that list, and requires every report.
        recovery, = [step for step in job["steps"] if step.get("id") == "net-recovery"]
        listing, rest = recovery["run"].split("export CARGO_NET_OFFLINE", 1)
        self.assertIn('< "$RUNNER_TEMP/net-recovery-cases"', rest)
        listed = workspace / "listed.txt"
        subprocess.run(["bash", "-e", "-c", listing], cwd=ROOT, check=True,
                       env={**env, "RUNNER_TEMP": str(workspace), "GITHUB_OUTPUT": str(listed)})
        inputs = self.preserve_inputs(preserve, {"scale": "2"}, env, self.action_outputs(listed))
        missing = prefix + "normal/manifest.json"
        projects = {f"{prefix}{case}/{name}" for case in ("projects", "projects-end")
                    for name in ("manifest.json", f"test-window-session-{case}-report.json")}
        with mock.patch.object(sys, "path", [str(ROOT / "tools"), *sys.path]):
            import run_window_session_net as net_runner
        projects |= {f"{prefix}net-recovery/{name}" for name in
                     ("manifest.json", *(f"window-session-net-{case}-report.json" for case in net_runner.RECOVERY))}
        self.assertEqual(set(inputs["required-paths"].split()),
                         {prefix + "evidence/source.json", missing} | projects)
        for path in projects:
            (workspace / path).parent.mkdir(parents=True, exist_ok=True)
            (workspace / path).write_bytes(b'{"synthetic_archive_metadata": true}\n')
        result, _, receipt, _ = self.collect_window_fixture(workspace, env, inputs, "missing-normal")
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertEqual(receipt["unretained_required_paths"], [missing])
        (workspace / missing).parent.mkdir(parents=True)
        (workspace / missing).write_bytes(b'{"synthetic_archive_metadata": true}\n')
        result, _, receipt, _ = self.collect_window_fixture(workspace, env, inputs, "present-normal")
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_window_packaged_cold_result_is_required_beyond_build_and_network_evidence(self):
        """CI-COLD retention: build/network proof cannot hide a missing product cold result."""
        workspace, env, _, _, _ = self.window_evidence_fixture("native-scale1")
        job = self.workflows[WINDOW_WORKFLOW]["jobs"]["normal-and-package"]
        preserve, = [step for step in job["steps"] if step.get("uses") == "./.github/actions/preserve-evidence"]
        inputs = self.preserve_inputs(preserve, {"scale": "1"}, env)
        for name in inputs["required-paths"].split():
            target = workspace / name
            target.parent.mkdir(parents=True, exist_ok=True)
            if not target.exists():
                target.write_bytes(b'{"synthetic_archive_metadata": true}\n')
        missing = "build/window-session-ci/normal/product-cold/product-cold-result.json"
        (workspace / missing).unlink()
        result, _, receipt, _ = self.collect_window_fixture(workspace, env, inputs, "missing-product-cold")
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertEqual(receipt["unretained_required_paths"], [missing])
        (workspace / missing).write_bytes(b'{"synthetic_archive_metadata": true}\n')
        result, _, receipt, _ = self.collect_window_fixture(workspace, env, inputs, "present-product-cold")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(receipt["unretained_required_paths"], [])

    def test_window_proof_index_rejects_stale_or_ambiguous_source(self):
        """A previous head or two matching run directories cannot supply current proof."""
        for cause in ("stale", "ambiguous", "missing"):
            with self.subTest(cause=cause):
                workspace, env, reports, _, _ = self.window_evidence_fixture("native-scale2")
                self.assertEqual(self.window_index(workspace, env).returncode, 0)
                report = reports["native"]
                if cause == "stale":
                    data = json.loads(report.read_text())
                    data["source_commit"] = "b" * 40
                    report.write_text(json.dumps(data))
                elif cause == "ambiguous":
                    other = report.parent.with_name("window-" + "f" * 32)
                    other.mkdir()
                    data = json.loads(report.read_text())
                    data["run_directory"] = str(other)
                    (other / "result.json").write_text(json.dumps(data))
                else:
                    report.unlink()
                result = self.window_index(workspace, env)
                self.assertNotEqual(result.returncode, 0, result.stdout)
                expected = {"stale": "source or run directory differs", "ambiguous": "Ambiguous native proof",
                            "missing": "Missing native proof"}[cause]
                self.assertIn(expected, result.stderr)

    def test_qsim_proof_index_rejects_a_report_from_other_source(self):
        """The qsim report has no commit: a foreign report, manifest or source record cannot supply proof."""
        for target in ("report", "manifest", "source-commit", "source-hash"):
            with self.subTest(target=target):
                workspace, env, reports, _, _ = self.window_evidence_fixture("qsim")
                self.assertEqual(self.window_index(workspace, env).returncode, 0)
                path, key, value = {
                    "report": (reports["qsim"], "source_sha256", "c" * 64),
                    "manifest": (workspace / "build/window-session-ci/qsim/manifest.json", "source_sha256", "c" * 64),
                    "source-commit": (workspace / "build/window-session-ci/evidence/source.json",
                                      "source_commit", "d" * 40),
                    "source-hash": (workspace / "build/window-session-ci/evidence/source.json",
                                    "source_sha256", "c" * 64)}[target]
                data = json.loads(path.read_text())
                data[key] = value
                path.write_text(json.dumps(data))
                result = self.window_index(workspace, env)
                self.assertNotEqual(result.returncode, 0, result.stdout)
                self.assertIn("source or run directory differs", result.stderr)

    def steps(self):
        """Include nested local-action steps in supply-chain and error checks."""
        for path, job_id, job in self.jobs():
            for step in job.get("steps", []):
                yield path, job_id, step
        for path, action in self.actions.items():
            for step in action.get("runs", {}).get("steps", []):
                yield path, "composite", step

    def uses_references(self):
        """Yield job, workflow-step and composite-action executable references."""
        for path, job_id, job in self.jobs():
            self.assertIsInstance(
                job, dict, f"{path} job {job_id} must be a mapping"
            )
            if "uses" in job:
                yield path, f"job:{job_id}", job["uses"]
            steps = job.get("steps", [])
            self.assertIsInstance(
                steps, list, f"{path} job {job_id} steps must be a list"
            )
            for index, step in enumerate(steps):
                self.assertIsInstance(
                    step, dict, f"{path} job {job_id} step {index} must be a mapping"
                )
                if "uses" in step:
                    yield path, f"job:{job_id}:step:{index}", step["uses"]
        for path, action in self.actions.items():
            runs = action.get("runs", {})
            self.assertIsInstance(runs, dict, f"{path} runs must be a mapping")
            steps = runs.get("steps", [])
            self.assertIsInstance(steps, list, f"{path} composite steps must be a list")
            for index, step in enumerate(steps):
                self.assertIsInstance(
                    step, dict, f"{path} composite step {index} must be a mapping"
                )
                if "uses" in step:
                    yield path, f"composite:step:{index}", step["uses"]

    def test_all_jobs_use_standard_hosted_ubuntu(self):
        """No custom label, dynamic selector or persistent runner can return."""
        # ubuntu-26.04 pins QEMU 10.2.1 for K06; ubuntu-slim (1 vCPU, hard 15-minute cap) only for short jobs.
        self.assertTrue(self.workflows)
        for path, job_id, job in self.jobs():
            with self.subTest(path=path, job=job_id):
                self.assertIn(job.get("runs-on"), HOSTED_RUNNER_LABELS)
                if job["runs-on"] == "ubuntu-slim":
                    self.assertLessEqual(int(job.get("timeout-minutes", 360)), 15)

    def test_volume_gate_stage_counts_match_plan(self):
        """Pin the volume report count and step label to the real gate PLAN."""
        # Parse rather than import: importing pulls in the build and QEMU runner chain.
        source = (ROOT / "tools/test_volume.py").read_text(encoding="utf-8")
        plan = next(node.value for node in ast.parse(source).body
                    if isinstance(node, ast.Assign)
                    and [getattr(target, "id", None) for target in node.targets] == ["PLAN"])
        stages = len(ast.literal_eval(plan))
        pilot = "\n".join(step.get("run", "") for step in
                          self.workflows[".github/workflows/kvm-pilot.yml"]["jobs"]["kvm-pilot"]["steps"])
        self.assertEqual(re.findall(r'"volume": \("run/volume-\*/result\.json", (\d+),', pilot),
                         [str(stages)])
        names = [step.get("name", "") for step in
                 self.workflows[".github/workflows/volume-acceptance.yml"]["jobs"]["m6e"]["steps"]
                 if step.get("run") == "python3 -B -u tools/test_volume.py"]
        self.assertEqual(names, [f"M6e/S06 native volume gate ({stages} QEMU runs)"])

    def test_three_parts_run_every_product_boot_step(self):
        """A step whose part does not exist, or a part without its step, would not run."""
        job = self.workflows[".github/workflows/signed-updates.yml"]["jobs"]["b03-product-boot"]
        self.assertEqual({part["part"]: part["check"] for part in job["strategy"]["matrix"]["include"]},
                         {"modes": "b03-product-boot", "modes-2": "b03-product-boot-2", "start": "b03-product-boot-start"})
        self.assertEqual(job["name"], "${{ matrix.check }}")
        runs = [(step["run"], step["if"]) for step in job["steps"] if "| tee" in step.get("run", "")]
        for (run, condition), (tool, part) in zip(runs, (("run_product_boot", "!= 'start'"), (
                "run_first_start", "== 'start'"), ("run_window_session", "== 'start'")), strict=True):
            self.assertIn(f"tools/{tool}.py", run)
            self.assertIn("pipefail", run)
            self.assertEqual(condition, f"${{{{ matrix.part {part} }}}}")
        modes = next(step for step in job["steps"] if "run_product_boot" in step.get("run", ""))
        self.assertEqual(modes["env"], {"HALF": "${{ matrix.part == 'modes' && '1' || '2' }}"})
        self.assertIn('run_product_boot.py --half "$HALF"', modes["run"])
        self.assertEqual(modes["timeout-minutes"], "15")

    def test_two_parts_run_every_signed_desktop_case(self):
        """A new case that no part names would not run. The disk tests use what the case `release` leaves."""
        job = self.workflows[".github/workflows/signed-updates.yml"]["jobs"]["b03-signed-desktop"]
        parts = {part["part"]: part["cases"].split() for part in job["strategy"]["matrix"]["include"]}
        source = (ROOT / "tools/run_signed_desktop.py").read_text(encoding="utf-8")
        self.assertEqual(sorted(sum(parts.values(), [])), sorted(re.findall(r'"([\w-]+)": lambda report:', source)))
        self.assertIn("ThreadPoolExecutor(2)", source)
        self.assertEqual(parts["disks"], ["release"])
        self.assertEqual(job["name"], "${{ matrix.check }}")
        self.assertEqual([part["check"] for part in job["strategy"]["matrix"]["include"]],
                         ["b03-signed-desktop", "b03-signed-desktop-disks"])
        runs = [(step["run"], step.get("if")) for step in job["steps"] if "--bios-rom" in step.get("run", "")]
        for (run, condition), (tool, expected) in zip(runs, (
                ("run_signed_desktop", None), ("run_install", "${{ matrix.part == 'disks' }}"),
                ("run_disk_layouts", "${{ matrix.part == 'disks' }}")), strict=True):
            self.assertIn(f"tools/{tool}.py", run)
            self.assertIn("set -o pipefail", run)
            self.assertEqual(condition, expected)
        self.assertIn("$(printf -- '--case %s ' $CASES)", runs[0][0])

    def test_the_nightly_report_keeps_one_issue(self):
        """Runs the real step as GitHub does, with a stand-in for gh."""
        step, = self.workflows[".github/workflows/desktop-nightly.yml"]["jobs"]["report"]["steps"]
        good = "success success"
        for event, results, open_issues, expected in (
            ("schedule 2", good, "7", []),
            ("schedule", "success failure", "", ["issue create"]),
            ("schedule", "success failure", "7", ["issue comment 7"]),
            ("workflow_dispatch", "cancelled success", "9\n7", ["issue comment 9"]),
            ("schedule", "skipped success", "7", ["issue comment 7"]),
            ("schedule", good, "9\n7", ["issue close 9", "issue close 7"]),
            ("schedule", good, "", []),
            ("workflow_dispatch", good, "7", []),
        ):
            with self.subTest(event=event, results=results, issues=open_issues), tempfile.TemporaryDirectory() as tmp:
                gh = Path(tmp) / "gh"
                # Only the creator of the API finds an issue that a workflow opened.
                gh.write_text('#!/bin/sh\necho "$1 $2 $3" >> calls\n'
                              'case "$*" in "api -X GET repos/a/b/issues "*"creator=github-actions[bot]"*)'
                              f" printf '{open_issues}';; esac\n", encoding="utf-8")
                gh.chmod(0o755)
                result = subprocess.run(
                    ["bash", "-e", "-c", step["run"]], cwd=tmp, capture_output=True, text=True, timeout=30, check=False,
                    env={"PATH": f"{tmp}:{os.defpath}", "GITHUB_REPOSITORY": "a/b", "BODY": "run", "EVENT": event.split()[0],
                         "GITHUB_RUN_ATTEMPT": (event + " 1").split()[1],
                         "RESULTS": results, "TITLE": step["env"]["TITLE"]})
                self.assertEqual(result.returncode, 0, result.stderr)
                calls = (Path(tmp) / "calls").read_text(encoding="utf-8").splitlines()[1:]
                self.assertEqual([call.replace(" -R", "") for call in calls], expected)

    def test_nightly_installs_the_signed_desktop_before_detached_restarts(self):
        job = self.workflows[".github/workflows/desktop-nightly.yml"]["jobs"]["signed-desktop"]
        steps = job["steps"]
        install, = (step for step in steps if "tools/run_install.py" in step.get("run", ""))
        self.assertEqual(install["env"]["NOS_QEMU_ACCEL"], "kvm")
        self.assertEqual(install["env"]["NOS_BUILD_DIR"], "${{ github.workspace }}/build/p")
        self.assertEqual(install["if"], "${{ !cancelled() }}")
        self.assertFalse(install.get("continue-on-error"))
        self.assertEqual(install["run"].splitlines(), [
            'python3 -B -u tools/run_signed_desktop.py --case release --bios-rom "$BIOS_ROM" --vga-rom "$VGA_ROM"',
            'python3 -B -u tools/run_install.py --case empty --case usb-nvme --check-recovery --bios-rom "$BIOS_ROM" --vga-rom "$VGA_ROM"',
            'product="$NOS_BUILD_DIR/run/product-boot"',
            'scan=$(mktemp -d "$RUNNER_TEMP/signed-image.XXXXXXXX")',
            'cp -R "$product/esp-desktop/." "$scan/"',
            'cp "$product/d1.elf" "$scan/kernel.elf"',
            'python3 -B tools/release_image_gate.py --esp "$scan" --enforce',
            'python3 -B -u tools/run_vm_fr_install.py --cancel',
            'python3 -B -u tools/run_vm_fr_install.py',
            'python3 -B -u tools/run_vm_fr_install.py --full-hd',
        ])
        upload, = (step for step in steps if step.get("uses") == "./.github/actions/preserve-evidence")
        for case in ("desktop-release", "install-empty", "install-usb-nvme",
                     "vm-fr-cancel", "vm-fr-720", "vm-fr-1080"):
            for selection in ("path", "required-paths"):
                self.assertIn(f"build/p/run/product-boot/{case}.json", upload["with"][selection].splitlines())

    def test_nightly_signs_in_on_the_installed_usb_to_nvme_image(self):
        job = self.workflows[".github/workflows/desktop-nightly.yml"]["jobs"]["desktop"]
        steps = job["steps"]
        setup, = (step for step in steps if step.get("uses") == "./.github/actions/setup-qemu")
        self.assertEqual(setup["with"]["swtpm"], "true")
        account, = (step for step in steps if "run_installer_service.py --account" in step.get("run", ""))
        self.assertEqual(job["env"]["NOS_QEMU_ACCEL"], "kvm")
        self.assertEqual(account["if"], "${{ !cancelled() }}")
        self.assertFalse(account.get("continue-on-error"))
        self.assertEqual(account["env"]["NOS_BUILD_DIR"], "${{ github.workspace }}/build/a")
        self.assertEqual(account["env"]["CARGO_NET_OFFLINE"], "true")
        command = ('python3 -B -u tools/run_installer_service.py --account --target nvme '
                   '--bios-rom "$BIOS_ROM" --vga-rom "$VGA_ROM"')
        scan = ('python3 -B tools/release_image_gate.py --esp "$scan" --enforce '
                '--account-evidence "$sbom" "$NOS_BUILD_DIR/run/installer-kernel/account.json"')
        self.assertEqual(account["run"].splitlines(), [
            command + " --build",
            'sbom=$(mktemp -d "$RUNNER_TEMP/account-sbom.XXXXXXXX")/inventory.json',
            'python3 -B tools/image_sbom.py --account-medium --output "$sbom"',
            'digest=$(sha256sum < "$sbom")',
            'echo "account SBOM sha256 ${digest%% *}"',
            command,
            'product="$NOS_BUILD_DIR/run/product-boot"',
            'scan=$(mktemp -d "$RUNNER_TEMP/account-image.XXXXXXXX")',
            'cp -R "$product/esp-installer/." "$scan/"',
            'test -s "$scan/EFI/BOOT/BOOTX64.EFI"',
            'cp "$product/s2.elf" "$product/i2.elf" "$product/a2.elf" "$scan/"',
            scan,
        ])
        upload, = (step for step in steps if step.get("uses") == "./.github/actions/preserve-evidence")
        self.assertLess(steps.index(account), steps.index(upload))
        # One day of use on that same installation, with its own report.
        day = steps[steps.index(account) + 1]
        self.assertEqual(day["run"], "python3 -B -u tools/run_installed_day.py")
        self.assertEqual(day["if"], "${{ !cancelled() && steps.account.outcome == 'success' }}")
        self.assertFalse(day.get("continue-on-error"))
        self.assertEqual(day["env"], {"NOS_BUILD_DIR": account["env"]["NOS_BUILD_DIR"]})
        # The same installation with the random sources of a computer comes after it.
        computer = steps[steps.index(day) + 1]
        self.assertEqual(computer["run"], command.replace("--account --target nvme", "--computer --account --target nvme --timeout 500"))
        self.assertEqual((computer["if"], computer["env"]), (day["if"], account["env"]))
        self.assertFalse(computer.get("continue-on-error"))
        reports = [f"build/a/run/installer-kernel/{name}.json" for name in ("account", "account-computer", "day")]
        for key in ("path", "required-paths"):
            self.assertEqual([path for path in upload["with"][key].splitlines()
                              if path.startswith("build/a/")], reports)

    def test_nightly_account_inventory_failure_stops_before_boot(self):
        job = self.workflows[".github/workflows/desktop-nightly.yml"]["jobs"]["desktop"]
        account, = (step for step in job["steps"] if "run_installer_service.py --account" in step.get("run", ""))
        script = """python3() {
    case "$*" in
        *--build) return 0 ;;
        *--account-medium*) return 42 ;;
        *) echo unexpected-boot; return 99 ;;
    esac
}
""" + account["run"]
        with tempfile.TemporaryDirectory() as root:
            result = subprocess.run(["bash", "-eo", "pipefail", "-c", script],
                                    env=dict(os.environ, RUNNER_TEMP=root), capture_output=True)
        self.assertEqual(result.returncode, 42, result.stderr)
        self.assertEqual(result.stdout, b"")

    def test_nightly_repeats_the_nvme_refusals_and_a_part_of_the_power_cuts(self):
        job = self.workflows[".github/workflows/desktop-nightly.yml"]["jobs"]["desktop"]
        trial, = (step for step in job["steps"] if "--night" in step.get("run", ""))
        self.assertEqual(trial["if"], "${{ !cancelled() }}")
        self.assertFalse(trial.get("continue-on-error"))
        # Not the directory of the account image: that is another build.
        self.assertEqual(trial["env"]["NOS_BUILD_DIR"], "${{ github.workspace }}/build/n")
        roms = '--bios-rom "$BIOS_ROM" --vga-rom "$VGA_ROM"'
        self.assertEqual(trial["run"].splitlines(), [
            f"python3 -B -u tools/run_installer_service.py --build {roms}",
            "python3 -B -u tools/run_installer_service.py --target nvme-bridge "
            f'--night "$GITHUB_RUN_NUMBER" --timeout 900 {roms}'])
        upload, = (step for step in job["steps"] if step.get("uses") == "./.github/actions/preserve-evidence")
        self.assertLess(job["steps"].index(trial), job["steps"].index(upload))
        for key in ("path", "required-paths"):
            self.assertIn("build/n/run/installer-kernel/service.json", upload["with"][key].splitlines())
        # service-<id>/<case>/start-<name>-serial.txt
        self.assertIn("build/n/run/installer-kernel/*/*/*serial.txt", upload["with"]["path"].splitlines())

    def test_nightly_unlock_and_digest_preserve_their_reports(self):
        apps = self.workflows[".github/workflows/desktop-nightly.yml"]["jobs"]["apps"]
        steps = apps["steps"]
        upload, = (step for step in steps if step.get("uses") == "./.github/actions/preserve-evidence")
        patterns = upload["with"]["path"].splitlines()
        for runner, feature, report in (
            ("run_cap_bench", "native-cap-digest-bench", "cap-bench-report.json"),
            ("run_window_key_gates", "test-window-session-key-gates", "test-window-session-key-gates-report.json"),
        ):
            with self.subTest(runner=runner):
                script = f"tools/{runner}.py"
                step, = (step for step in steps if script in step.get("run", ""))
                self.assertLess(step["run"].index(f"--kernel-feature {feature}"), step["run"].index(script))
                self.assertNotIn("continue-on-error", step)
                self.assertLess(steps.index(step), steps.index(upload))
                directory = step["env"]["NOS_BUILD_DIR"].removeprefix("${{ github.workspace }}/")
                path = Path(directory) / report
                self.assertIn(path.as_posix(), upload["with"]["required-paths"].splitlines())
                self.assertTrue(any(path.match(pattern) for pattern in patterns))

    def test_kvm_pilot_system_reports_match_the_gate_cases(self):
        """Pin the pilot's system report count to the cases tools/test_system.py boots."""
        source = (ROOT / "tools/run_system.py").read_text(encoding="utf-8")
        cases = {node.targets[0].id: len(ast.literal_eval(node.value)) for node in ast.parse(source).body
                 if isinstance(node, ast.Assign) and getattr(node.targets[0], "id", None)
                 in {"FEATURE", "RELAY_FEATURE", "RELAY_RED"}}
        self.assertEqual(len(cases), 3)
        pilot = "\n".join(step.get("run", "") for step in
                          self.workflows[".github/workflows/kvm-pilot.yml"]["jobs"]["kvm-pilot"]["steps"])
        self.assertEqual(re.findall(r'"system": \("run/system-\*/result\.json", (\d+),', pilot),
                         [str(sum(cases.values()))])

    def test_kvm_pilot_is_manual_hosted_and_cannot_replace_tcg_acceptance(self):
        """Keep KVM opt-in, fail-closed, narrow, and outside required checks."""
        path = ".github/workflows/kvm-pilot.yml"
        workflow = self.workflows[path]
        self.assertEqual(set(workflow["on"]), {"workflow_dispatch"})
        self.assertEqual(workflow["permissions"], {"contents": "read"})
        self.assertEqual(set(workflow["jobs"]), {"kvm-pilot"})
        job = workflow["jobs"]["kvm-pilot"]
        self.assertEqual(job["runs-on"], "ubuntu-24.04")
        self.assertEqual(job["env"]["NOS_QEMU_ACCEL"], "kvm")
        self.assertEqual(job["strategy"]["matrix"]["gate"], ["system", "volume", "window"])

        report_steps = [
            step for step in job["steps"]
            if step.get("name") == "Require passing reports bound to KVM"
        ]
        self.assertEqual(len(report_steps), 1)
        self.assertEqual(report_steps[0].get("if"), "${{ always() }}")

        commands = "\n".join(step.get("run", "") for step in job["steps"])
        for required in (
            "test -c /dev/kvm", "test -r /dev/kvm", "test -w /dev/kvm",
            "qemu-system-x86_64 -accel help", "tools/test_system.py",
            "tools/test_volume.py", "native-window-session-probe",
            "tools/run_window_session.py", 'acceleration != "kvm"',
        ):
            self.assertIn(required, commands)
        for excluded in (
            "tools/test_net_system.py", "tools/test_tcp_system.py",
            "tools/run_smp.py", "tools/test_memory_system.py",
        ):
            self.assertNotIn(excluded, commands)

        # The only automatic KVM use in a gate is the native-scale2 twin (PDCA cycle 2, #494): exactly one
        # occurrence, in that job's env, never a needs of another job. Since the owner decision of
        # 16 December 2026 it is required (rwa) beside the TCG leg, which stays rwa too, so it adds
        # a gate and can never replace the TCG acceptance leg.
        # The nightly desktop checks also use it. They have no TCG leg to replace: no pull request, push
        # or merge group starts them, and their class can never be required.
        nightly_path = ".github/workflows/desktop-nightly.yml"
        self.assertEqual(set(self.workflows[nightly_path]["on"]), {"schedule", "workflow_dispatch"})
        self.assertEqual({job["class"] for row in tomllib.loads(
            (ROOT / ".github/ci-impact.toml").read_text(encoding="utf-8"))["workflow"]
            if row["path"] == nightly_path for job in row["job"]}, {"operational"})
        # The endurance series is started by hand only.
        series_path = ".github/workflows/endurance.yml"
        self.assertEqual(set(self.workflows[series_path]["on"]), {"workflow_dispatch"})
        twin_path = ".github/workflows/native-window-session.yml"
        for other_path in self.workflows:
            if other_path in (path, nightly_path, series_path):
                continue
            with self.subTest(path=other_path):
                text = (ROOT / other_path).read_text(encoding="utf-8")
                if other_path != twin_path:
                    self.assertNotIn("NOS_QEMU_ACCEL", text)
                    continue
                self.assertEqual(text.count("NOS_QEMU_ACCEL"), 1)
                jobs = self.workflows[twin_path]["jobs"]
                self.assertEqual(jobs[KVM_TWIN_JOB]["env"]["NOS_QEMU_ACCEL"], "kvm")
                for job_id, job in jobs.items():
                    needs = job.get("needs", [])
                    self.assertNotIn(KVM_TWIN_JOB, [needs] if isinstance(needs, str) else needs, job_id)
                catalogue = tomllib.loads((ROOT / ".github/ci-impact.toml").read_text(encoding="utf-8"))
                classes = [job["class"] for workflow in catalogue["workflow"] if workflow["path"] == twin_path
                           for job in workflow["job"] if job["id"] == KVM_TWIN_JOB]
                self.assertEqual(classes, ["rwa"])
                tcg = [job["class"] for workflow in catalogue["workflow"] if workflow["path"] == twin_path
                       for job in workflow["job"] if job["id"] == "native-window-session"]
                self.assertEqual(tcg, ["rwa"])

    def test_internet_egress_is_confined_to_one_non_required_job(self):
        """N02 box 5 (#692): only native-network-internet opens the egress namespace, always tears it down."""
        users = [(path, job_id) for path, workflow in self.workflows.items()
                 for job_id, job in (workflow.get("jobs") or {}).items()
                 if "n02_internet_netns.sh" in json.dumps(job)]
        self.assertEqual(users, [(".github/workflows/net-broker-quality.yml", "native-network-internet")])
        job = self.workflows[users[0][0]]["jobs"]["native-network-internet"]
        self.assertEqual(job["runs-on"], "ubuntu-24.04")
        calls = {step["run"].split("n02_internet_netns.sh ", 1)[1].split()[0]: step for step in job["steps"]
                 if "n02_internet_netns.sh" in step.get("run", "")}
        self.assertEqual(list(calls), ["setup", "run", "dump", "teardown"])
        for action in ("dump", "teardown"):
            self.assertEqual(calls[action].get("if"), "${{ always() }}")
        self.assertIn("--case slirp-internet", calls["run"]["run"])
        catalogue = (ROOT / ".github/ci-impact.toml").read_text(encoding="utf-8")
        self.assertIn('id = "native-network-internet"\nclass = "advisory"', catalogue)

    def test_resolver_install_uses_only_signed_ubuntu_indexes(self):
        job = self.workflows[".github/workflows/net-broker-quality.yml"]["jobs"]["native-network-slirp-faults"]
        step, = [s for s in job["steps"] if "dnsmasq-base" in s.get("run", "")]
        self.assertNotIn("continue-on-error", step)
        self.assertNotIn("if", step)
        version = step["env"]["DNSMASQ_VERSION"]
        self.assertRegex(version, r"^[0-9][0-9a-z.+~-]+$")
        # Exercise only this step with a private temporary directory and fake package commands.
        shell = r"""
umask 077
sudo() {
    echo "$*"
    if [[ "$1" == -u ]]; then return "$ACCESS_STATUS"; fi
    [[ "$*" != *" update" ]] || return "$UPDATE_STATUS"
}
dpkg-query() { echo "$INSTALLED"; }
dnsmasq() { :; }
"""
        for access, status, installed, expected in ((0, 0, version, 0), (1, 0, version, 1),
                                                     (0, 100, version, 100), (0, 0, "wrong", 1)):
            with self.subTest(access=access, status=status, installed=installed), tempfile.TemporaryDirectory() as temp:
                result = subprocess.run(["bash", "-c", shell + step["run"]], capture_output=True, text=True,
                                        env={"PATH": os.defpath, "TMPDIR": temp, "RUNNER_TEMP": temp,
                                             "ACCESS_STATUS": str(access), "UPDATE_STATUS": str(status),
                                             "INSTALLED": installed, "DNSMASQ_VERSION": version}, check=False)
                self.assertEqual(result.returncode, expected, result.stderr)
                source, = Path(temp).glob("*/ubuntu.sources")
                self.assertEqual(source.parent.stat().st_mode & 0o777, 0o711)
                self.assertEqual((source.parent / "lists").stat().st_mode & 0o777, 0o755)
                self.assertEqual(source.stat().st_mode & 0o777, 0o644)
                self.assertEqual(source.read_text().splitlines(), [
                    "Types: deb", "Targets: Packages", "URIs: https://archive.ubuntu.com/ubuntu",
                    "Suites: noble noble-updates noble-security", "Components: main", "Architectures: amd64",
                    "Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg",
                ])
                apt = (f"apt-get -o Dir::Etc::sourcelist={source} -o Dir::Etc::sourceparts=- "
                       f"-o Dir::State::lists={source.parent}/lists -o APT::Update::Error-Mode=any -o Acquire::Retries=5")
                calls = [f"-u _apt test -x {source.parent}/lists"]
                if not access:
                    calls.append(apt + " update")
                if not access and not status:
                    calls.append(apt + " install -y --no-install-recommends --no-remove dnsmasq-base=" + version)
                self.assertEqual(result.stdout.splitlines(), calls)

    def test_native_network_slirp_fault_modes_run_with_separate_build_dirs(self):
        """N02 modes 8-10 and the mode-12 link down/up case run in order, each in its own build dir."""
        job = self.workflows[".github/workflows/net-broker-quality.yml"]["jobs"]["native-network-slirp-faults"]
        cases = []
        for step in job["steps"]:
            tokens = shlex.split(step.get("run", "").replace("\\\n", " "))
            if "tools/run_network_dhcp.py" in tokens:
                self.assertNotIn("if", step)
                self.assertNotIn("continue-on-error", step)
                self.assertEqual(step["env"], {"CARGO_NET_OFFLINE": "true"})
                case = tokens[tokens.index("--case") + 1]
                self.assertEqual(tokens[0], f'NOS_BUILD_DIR=$GITHUB_WORKSPACE/build/n02-ci-{case}')
                cases.append(case)
        self.assertEqual(cases, ["slirp-timeout", "slirp-truncated", "slirp-stale", "slirp-link"])
        preserve, = [step for step in job["steps"]
                     if step.get("uses") == "./.github/actions/preserve-evidence"]
        required = preserve["with"]["required-paths"].split()
        paths = preserve["with"]["path"].split()
        for case in cases:
            report = f"build/n02-ci-{case}/network-dhcp-{case}-report.json"
            self.assertIn(report, required)
            self.assertIn(report, paths)
            self.assertIn(f"build/n02-ci-{case}/run/network-dhcp-*/serial.txt", paths)

    def test_native_network_fault_scenarios_preserve_separate_required_reports(self):
        """Merged revocation and backpressure probes must run without overwriting evidence."""
        service = self.workflows[".github/workflows/net-broker-quality.yml"]["jobs"]["native-network-service"]
        packet_step, = [step for step in service["steps"]
                       if "tools/run_network_service.py" in step.get("run", "")]
        self.assertNotIn("if", packet_step)
        commands = packet_step["run"].replace("\\\n", " ").splitlines()
        observed = {}
        for command in commands:
            tokens = shlex.split(command)
            if tokens:
                self.assertEqual(tokens[1:-1], ["python3", "-B", "-u", "tools/run_network_service.py", "--case"])
                self.assertNotIn(tokens[-1], observed)
                observed[tokens[-1]] = tokens[0]
        self.assertEqual(observed, {
            case: f"NOS_BUILD_DIR=$GITHUB_WORKSPACE/build/n01-ci-{case}"
            for case in ("normal", "client-exit", "revoke", "subgrant", "helper", "device-reset", "exhaustion", "baseline",
                         "baseline-leak", "ai-deny", "ai-deny-leak")
        })
        preserve, = [step for step in service["steps"]
                     if step.get("uses") == "./.github/actions/preserve-evidence"]
        self.assertEqual(set(preserve["with"]["required-paths"].splitlines()), {
            f"build/n01-ci-{case}/network-service-{case}-report.json" for case in observed
        })
        self.assertIn("build/n01-ci-*/run/network-service-*/network-discard.bin",
                      preserve["with"]["path"].splitlines())

        system = self.workflows[".github/workflows/native-system.yml"]["jobs"]["native-system"]
        # Hosted TPM cases: CRB normal/absent plus the three B02 S7 anchor cases (#891).
        tpm, = [step for step in system["steps"] if "tools/run_tpm.py" in step.get("run", "")]
        self.assertEqual(re.findall(r"tools/run_tpm\.py --case (\S+)", tpm["run"]),
                         ["normal", "absent", "anchor-extend", "anchor-conflict", "anchor-ambiguous"])
        self.assertTrue(tpm["env"]["NOS_BUILD_DIR"].endswith("/build/tpm-ci"))
        preserve_tpm, = [step for step in system["steps"]
                         if step.get("uses") == "./.github/actions/preserve-evidence"]
        self.assertIn("build/tpm-ci/tpm-*-report.json", preserve_tpm["with"]["path"].splitlines())
        preserve, = [step for step in system["steps"]
                     if step.get("uses") == "./.github/actions/preserve-evidence"]
        required = {"build/tcp-ci/tcp-system-gate.json", "build/tcp-loss-ci/tcp-system-gate.json"}
        self.assertLessEqual(required, set(preserve["with"]["required-paths"].splitlines()))
        self.assertLessEqual(required, set(preserve["with"]["path"].splitlines()))

    def test_system_and_tcp_guests_join_with_separate_evidence(self):
        job = self.workflows[".github/workflows/native-system.yml"]["jobs"]["native-system"]
        pair, = (step for step in job["steps"] if "tools/test_tcp_system.py" in step.get("run", ""))
        self.assertNotIn("if", pair)
        fixture = r'''
python3() {
    case "$*" in
        "-B -u tools/test_system.py") role=system ;;
        "-B tools/capture_system.py --destination docs/verification/full-release-system-ci") role=capture ;;
        "-B -u tools/test_tcp_system.py") role=tcp ;;
        "-B tools/capture_system.py --tcp --destination docs/verification/full-release-tcp-ci") role=verify ;;
        "-B -u tools/test_tcp_system.py --scenario loss-backpressure") role=loss ;;
        *) return 42 ;;
    esac
    printf '%s %s %s %s\n' "$role" "$NOS_BUILD_DIR" "$NOS_TARGET_DIR" "$CARGO_TARGET_DIR" >> calls
    if [[ "$FAIL" == both && "$role" == tcp ]]; then return 23; fi
    if [[ "$FAIL" == both && "$role" == system ]]; then return 19; fi
    if [[ "$role" == "$FAIL" ]]; then return 19; fi
}
'''
        lanes = (["system", "capture"], ["tcp", "verify", "loss"])
        for fail in ("none", "both", *lanes[0], *lanes[1]):
            with self.subTest(fail=fail), tempfile.TemporaryDirectory() as tmp:
                env = {key: value.replace("${{ github.workspace }}", tmp) for key, value in job["env"].items()}
                result = subprocess.run(
                    ["bash", "-eo", "pipefail", "-c", fixture + pair["run"]], cwd=tmp,
                    env={**env, "PATH": os.defpath, "GITHUB_WORKSPACE": tmp, "FAIL": fail},
                    capture_output=True, text=True, timeout=10, check=False,
                )
                self.assertEqual(result.returncode, 0 if fail == "none" else 19, result.stderr)
                if fail == "both":
                    self.assertIn("Joint service exit 19, TCP exit 23", result.stdout)
                calls = (Path(tmp) / "calls").read_text().splitlines()
                for lane in lanes:
                    expected = lane[:lane.index(fail) + 1] if fail in lane else lane
                    if fail == "both":
                        expected = lane[:1]
                    self.assertEqual([line.split()[0] for line in calls if line.split()[0] in lane], expected)
                for call in calls:
                    role, *paths = call.split()
                    folder = "system-ci" if role in lanes[0] else "tcp-loss-ci" if role == "loss" else "tcp-ci"
                    native = "tcp-ci" if role == "loss" else folder
                    self.assertEqual(paths, [f"{tmp}/build/{folder}", f"{tmp}/target/{native}",
                                             f"{tmp}/target/{folder}"])

    def test_native_system_fetches_independent_manifests_before_offline_tests(self):
        steps = self.workflows[".github/workflows/native-system.yml"]["jobs"]["native-system"]["steps"]
        for manifest in ("drivers/tpm-crb/Cargo.toml", "sdk/examples/input-service/Cargo.toml"):
            with self.subTest(manifest=manifest):
                fetch = f"cargo +1.101.0 fetch --locked --manifest-path {manifest}"
                test = f"cargo +1.101.0 test --offline --locked --manifest-path {manifest}"
                prepare, = [i for i, step in enumerate(steps) if fetch in step.get("run", "").splitlines()]
                verify, = [i for i, step in enumerate(steps) if test in step.get("run", "").splitlines()]
                self.assertLess(prepare, verify)
                for i in (prepare, verify):
                    self.assertNotIn("if", steps[i])
                    self.assertNotIn("continue-on-error", steps[i])

    def test_native_system_joins_independent_network_suites_before_capture(self):
        # CI-HOSTED: simulate each failure in the actual shell step, without running a guest.
        job = self.workflows[".github/workflows/native-system.yml"]["jobs"]["native-system"]
        steps = job["steps"]
        pair, = [s for s in steps if "tools/test_net_system.py" in s.get("run", "")]
        tcp, = [s for s in steps if "tools/test_tcp_system.py" in s.get("run", "")]
        self.assertLess(steps.index(tcp), steps.index(pair))
        self.assertNotIn("if", pair)
        fixture = r'''
python3() {
    case "$*" in
        "-B -u tools/test_net_system.py") role=net ;;
        "-B -m unittest tools.tests.test_net_link") role=unit ;;
        "-B tools/build.py --kernel-feature test-system-net-link") role=build ;;
        "-B -u tools/run_net_link.py --case normal") role=normal ;;
        "-B -u tools/run_net_link.py --case nostatus") role=nostatus ;;
        "-B tools/build.py --kernel-feature test-system-net-link-storm") role=rebuild ;;
        "-B -u tools/run_net_link.py --case storm") role=storm ;;
        "-B tools/capture_system.py --network --destination docs/verification/full-release-network-ci") role=capture ;;
        *) return 42 ;;
    esac
    printf '%s\n' "$NOS_BUILD_DIR" "$NOS_TARGET_DIR" "$CARGO_TARGET_DIR" > "$role"
    if [[ "$role" != net ]]; then echo "$role" >> order; fi
    if [[ "$role" == "$FAIL" ]]; then return 19; fi
}
'''
        roles = ["unit", "build", "normal", "nostatus", "rebuild", "storm"]
        for fail in ("none", "net", "capture", *roles):
            with self.subTest(fail=fail), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                settings = {**job["env"], **pair["env"]}
                env = {k: v.replace("${{ github.workspace }}", directory) for k, v in settings.items()}
                env.update(PATH=os.environ["PATH"], GITHUB_WORKSPACE=directory, FAIL=fail)
                result = subprocess.run(["bash", "-eo", "pipefail", "-c", fixture + pair["run"]],
                                        cwd=root, env=env, capture_output=True, timeout=10)
                self.assertEqual(result.returncode, 0 if fail == "none" else 19, result.stderr)
                expected = roles[:roles.index(fail) + 1] if fail in roles else roles
                if fail != "net":
                    expected = [*expected, "capture"]
                self.assertEqual((root / "order").read_text().splitlines(), expected)
                for role in ["net", *expected]:
                    network = role in ("net", "capture")
                    native = "system-ci" if network else "tcp-ci"
                    host = "system-net-ci" if network else "net-link-ci"
                    build = "net-link-storm-ci" if role in ("rebuild", "storm") else host
                    self.assertEqual((root / role).read_text().splitlines(), [
                        str(root / "build" / build), str(root / "target" / native), str(root / "target" / host)])

    def test_public_prs_keep_minimal_token_permissions(self):
        """Allow narrowly scoped writes only for CodeQL, orphan-run cleanup, coverage uploads,
        the merge-hold re-check and retired-group cleanup, the full round on main and the tool version issue."""
        for path, workflow in self.workflows.items():
            with self.subTest(path=path):
                self.assertNotIn("pull_request_target", workflow["on"])
                permissions = workflow.get("permissions")
                self.assertIsInstance(permissions, dict)
                self.assertEqual(permissions.get("contents"), "read")
                self.assertLessEqual(set(permissions.values()), {"read", "none"})

        for path, job_id, job in self.jobs():
            with self.subTest(path=path, job=job_id):
                permissions = job.get("permissions", {})
                self.assertIsInstance(permissions, dict)

                if (path, job_id) == (".github/workflows/codeql.yml", "analyze"):
                    self.assertEqual(
                        permissions,
                        {
                            "actions": "read",
                            "contents": "read",
                            "security-events": "write",
                        },
                    )
                elif (path, job_id) == (
                    ".github/workflows/clear-stale-actions.yml", "cancel-orphans"
                ):
                    self.assertEqual(permissions, {"actions": "write"})
                elif (path, job_id) == (".github/workflows/merge-hold-recheck.yml", "recheck"):
                    # #494 B9: actions write only to re-run merge-hold.
                    self.assertEqual(
                        permissions,
                        {"actions": "write", "contents": "read", "pull-requests": "read"},
                    )
                elif (path, job_id) == (".github/workflows/merge-queue-cleanup.yml", "cleanup"):
                    # Default-branch code cancels only independently confirmed retired groups.
                    self.assertEqual(
                        permissions,
                        {"actions": "write", "contents": "read", "pull-requests": "read"},
                    )
                elif (path, job_id) == (".github/workflows/main-round.yml", "round"):
                    # Never on a pull request: restarts main's own runs and reports a failure.
                    self.assertEqual(set(self.workflows[path]["on"]), {"schedule", "workflow_dispatch"})
                    self.assertEqual(job["if"], "github.ref == 'refs/heads/main'")
                    self.assertEqual(permissions, {"actions": "write", "contents": "read", "issues": "write"})
                elif (path, job_id) == (".github/workflows/desktop-nightly.yml", "report"):
                    # Never on a pull request, and it runs no repository code: only names the failed run.
                    self.assertEqual(set(self.workflows[path]["on"]), {"schedule", "workflow_dispatch"})
                    self.assertEqual(job["if"], "${{ !cancelled() && github.ref == 'refs/heads/main' }}")
                    self.assertFalse([step for step in job["steps"] if "uses" in step])
                    self.assertEqual(permissions, {"issues": "write"})
                elif (path, job_id) == (".github/workflows/tool-versions.yml", "compare"):
                    # Never on a pull request: keeps one issue about outdated tools.
                    self.assertEqual(set(self.workflows[path]["on"]), {"schedule", "workflow_dispatch"})
                    self.assertEqual(job["if"], "github.ref == 'refs/heads/main'")
                    self.assertEqual(permissions, {"contents": "read", "issues": "write"})
                elif (path, job_id) in (
                    (".github/workflows/ci.yml", "upload-coverage-rust"),
                    (".github/workflows/ci.yml", "upload-coverage-python"),
                    (".github/workflows/ci.yml", "upload-coverage-javascript"),
                ):
                    self.assertEqual(
                        permissions, {"contents": "read", "code-quality": "write"}
                    )
                elif (path, job_id) == (PAGES_PUBLISH, "deploy"):
                    self.assertEqual(permissions, {"pages": "write", "id-token": "write"})
                else:
                    self.assertLessEqual(
                        set(permissions.values()), {"read", "none"}
                    )

    def test_the_site_is_published_from_main_by_one_job_that_runs_no_repository_code(self):
        """ADR-CI-PAGES-PUBLISH-20261222: rights only in deploy, and only the checked package goes out."""
        workflow = self.workflows[PAGES_PUBLISH]
        self.assertEqual(set(workflow["on"]), {"push", "workflow_dispatch"})
        self.assertEqual(workflow["on"]["push"], {"branches": ["main"], "paths": ["docs/pages/**"]})
        self.assertEqual(workflow["permissions"], {"contents": "read"})
        self.assertEqual(workflow["concurrency"]["cancel-in-progress"], "false")
        package, deploy, verify = (workflow["jobs"][name] for name in ("package", "deploy", "verify"))
        self.assertEqual(set(workflow["jobs"]), {"package", "deploy", "verify"})
        self.assertEqual(deploy["if"], "github.ref == 'refs/heads/main'")
        self.assertEqual(deploy["needs"], "package")
        self.assertEqual(deploy["environment"]["name"], "github-pages")
        self.assertEqual([step.get("uses", "").partition("@")[0] for step in deploy["steps"]], ["actions/deploy-pages"])
        self.assertEqual(verify["needs"], ["package", "deploy"])
        names = [step["name"] for step in package["steps"]]
        self.assertEqual(names[-1], "Pack the site")
        choose, check, take = (step["run"] for step in package["steps"][1:4])
        self.assertIn('git merge-base --is-ancestor "$commit" refs/remotes/origin/main', choose)
        # The requested commit reaches the shell only as a variable, never as text of the script.
        self.assertNotIn("${{", choose + take + check)
        # The scanner of the starting commit runs last, so what is packed is what was scanned.
        self.assertLess(take.index('--detach "$GITHUB_SHA"'), take.index("tools/privacy_artifact_scan.py"))
        self.assertIn("docs/pages-source/build_docs.py --check", check)
        self.assertIn("test_pages_site.py", check)

    def test_the_site_package_takes_only_a_commit_of_main(self):
        """Execute the choice in a real repository: a foreign, short or injected commit is refused."""
        script = next(step["run"] for step in self.workflows[PAGES_PUBLISH]["jobs"]["package"]["steps"]
                      if step.get("id") == "choose")
        with tempfile.TemporaryDirectory() as directory:
            def git(*args):
                return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c",
                                       "commit.gpgsign=false", *args], cwd=directory, check=True,
                                      capture_output=True, text=True).stdout.strip()

            git("init", "-q")
            commits = []
            for name in ("old", "main", "branch"):
                git("commit", "-q", "--allow-empty", "-m", name)
                commits.append(git("rev-parse", "HEAD"))
            old, main, branch = commits
            git("update-ref", "refs/remotes/origin/main", main)
            output = Path(directory, "output")
            for ref, sha, requested, chosen in (
                ("refs/heads/main", main, "", main), ("refs/heads/main", main, old, old),
                ("refs/heads/site", branch, "", branch), ("refs/heads/site", branch, old, old),
                ("refs/heads/main", main, branch, None), ("refs/heads/site", branch, branch, None),
                ("refs/heads/main", main, main[:12], None), ("refs/heads/main", main, "main", None),
                ("refs/heads/main", main, main + "\nx=1", None), ("refs/heads/main", main, "$(touch x)", None),
            ):
                with self.subTest(ref=ref, requested=requested):
                    output.write_text("")
                    done = subprocess.run(["bash", "-c", script], cwd=directory, capture_output=True, text=True, env={
                        "PATH": os.environ["PATH"], "GITHUB_REF": ref, "GITHUB_SHA": sha, "REQUESTED": requested,
                        "GITHUB_OUTPUT": str(output), "GITHUB_STEP_SUMMARY": os.devnull})
                    self.assertEqual(done.returncode == 0, chosen is not None, done.stderr)
                    self.assertEqual(output.read_text(), f"commit={chosen}\n" if chosen else "")

    def test_transfer_budget_keeps_codeql_history(self):
        scan = self.workflows[".github/workflows/codeql.yml"]["jobs"]["analyze"]["steps"][0]
        self.assertEqual(scan["with"]["fetch-depth"],
                         "${{ github.event_name == 'merge_group' && matrix.language == 'rust' && '0' || '1' }}")
        self.assertNotIn("sparse-checkout", scan["with"])
        self.assertEqual(scan["env"]["GIT_HTTP_LOW_SPEED_TIME"], "120")
        self.assertEqual(scan["env"]["GIT_HTTP_LOW_SPEED_LIMIT"], "262144")

    def test_codeql_main_scans_are_not_cancelled_by_later_merges(self):
        """A later main push must not cancel a running main scan; only superseded PR heads are."""
        concurrency = self.workflows[".github/workflows/codeql.yml"]["concurrency"]
        self.assertEqual(concurrency["cancel-in-progress"], "${{ github.event_name == 'pull_request' }}")
        # One pending run per group: a shared main group would still drop queued main scans.
        # The queue can reuse a ref for a different commit while the old scan still runs.
        self.assertEqual(concurrency["group"],
                         "${{ github.workflow }}-${{ github.event_name }}-${{ github.event.pull_request.number || "
                         "(github.event_name == 'push' && github.sha) || "
                         "github.ref }}${{ github.event_name == 'merge_group' && github.sha || '' }}")

    def test_codeql_premerge_filter_leaves_out_only_consistency_counts(self):
        """Pre-merge scans may skip CodeQL's own counts, never a security query; main skips nothing."""
        steps = {step.get("name"): step
                 for step in self.workflows[".github/workflows/codeql.yml"]["jobs"]["analyze"]["steps"]}
        config = yaml.safe_load(steps["Initialize CodeQL for pre-merge analysis"]["with"]["config"])
        self.assertEqual(config, {"query-filters": [{"exclude": {"id": [
            "rust/diagnostics/ast-consistency-counts",
            "rust/diagnostics/cfg-consistency-counts",
            "rust/diagnostics/data-flow-consistency-counts",
            "rust/diagnostics/ssa-consistency-counts",
            "rust/diagnostics/type-inference-consistency-counts",
            "rust/summary/summary-statistics",
        ]}}]})
        self.assertNotIn("config", steps["Initialize CodeQL with extended queries"]["with"])

    def test_a_later_merge_never_cancels_a_main_push_run(self):
        """Every workflow with a push trigger and a concurrency group gives each pushed commit its own group.

        GitHub keeps one pending run per group, so a shared main group drops a queued main run even
        without cancel-in-progress (#494). ci.yml documents that choice for host checks. The site has one
        address, so its publications wait for each other, and the newest waiting one holds all the others.
        """
        checked = []
        for path, workflow in self.workflows.items():
            concurrency = workflow.get("concurrency")
            if not isinstance(concurrency, dict) or "push" not in workflow["on"]:
                continue
            if path in (".github/workflows/ci.yml", PAGES_PUBLISH):
                continue
            branches = (workflow["on"]["push"] or {}).get("branches", ["main"])
            if "main" not in branches:
                continue
            with self.subTest(path=path):
                self.assertIn("github.sha", concurrency["group"])
            checked.append(path)
        self.assertIn(".github/workflows/native-window-session.yml", checked)
        self.assertIn(".github/workflows/native-smp.yml", checked)
        self.assertGreaterEqual(len(checked), 21)

    def test_only_a_merge_group_can_leave_out_the_rust_scan_and_doubt_runs_it(self):
        """ADR-CI-RUST-SCAN-20261222: pull requests, main and the schedule never reach the decision."""
        job = self.workflows[".github/workflows/codeql.yml"]["jobs"]["analyze"]
        self.assertNotIn("if", job)  # the job always runs and reports, so the required gate cannot hang
        deciders = [step for step in job["steps"] if step.get("uses") == "./.github/actions/merge-group-gate"]
        self.assertEqual(deciders, [RUST_SCAN_DECISION])
        # The scan stops only on an explicit "false"; a failed or skipped decision leaves the output empty.
        for step in job["steps"]:
            if "scope" in step.get("if", ""):
                self.assertIn("steps.scope.outputs.run != 'false'", step["if"])
        analyses = [step for step in job["steps"] if "codeql-action/analyze@" in step.get("uses", "")]
        self.assertEqual([step["if"] for step in analyses], ["steps.scope.outputs.run != 'false'"])

    def test_codeql_uses_fast_pre_merge_and_extended_main_analysis(self):
        """Keep all languages pre-merge while deferring only extra lower-precision queries."""
        job = self.workflows[".github/workflows/codeql.yml"]["jobs"]["analyze"]
        self.assertEqual(job["strategy"]["matrix"]["language"], [
            "actions", "javascript-typescript", "python", "rust",
        ])
        init = [step for step in job["steps"]
                if step.get("uses", "").startswith("github/codeql-action/init@")]
        self.assertEqual(len(init), 2)
        fast, extended = init
        self.assertEqual(
            fast["if"],
            "github.event_name == 'pull_request' || "
            "(github.event_name == 'merge_group' && steps.scope.outputs.run != 'false')",
        )
        self.assertNotIn("queries", fast["with"])
        self.assertEqual(
            extended["if"],
            "github.event_name != 'pull_request' && github.event_name != 'merge_group'",
        )
        self.assertEqual(extended["with"]["queries"], "security-extended")
        for step in init:
            self.assertEqual(step["with"]["build-mode"], "none")
            self.assertEqual(step["with"]["languages"], "${{ matrix.language }}")
        # Every Rust scan sees the same joined workspace, so alerts do not differ per event.
        join = [step for step in job["steps"] if "codeql_one_workspace.py" in step.get("run", "")]
        self.assertEqual([step["if"] for step in join],
                         ["matrix.language == 'rust' && steps.scope.outputs.run != 'false'"])
        self.assertLess(job["steps"].index(join[0]), job["steps"].index(fast))

    def test_node_consumers_share_one_exact_runtime(self):
        """Keep UI, NAS, TLS peer and hosted development on the same release."""
        setups = [(path, step) for path, _, step in self.steps()
                  if step.get("uses", "").startswith("actions/setup-node@")]
        self.assertTrue({
            ".github/workflows/ci.yml",
            ".github/workflows/copilot-setup-steps.yml",
            ".github/workflows/net-tls-quality.yml",
        }.issubset({path for path, _ in setups}))
        versions = set()
        for path, step in setups:
            with self.subTest(path=path):
                inputs = step["with"]
                self.assertEqual(inputs["package-manager-cache"], "false")
                version = inputs["node-version"]
                self.assertRegex(version, r"^[0-9]+[.][0-9]+[.][0-9]+$")
                versions.add(version)
        self.assertEqual(versions, {"26.15.1"})

    def test_external_actions_are_pinned_to_full_commits(self):
        """All executable references are immutable or safe checkout-local paths."""
        references = list(self.uses_references())
        self.assertTrue(references, "no executable Actions references found")
        for path, scope, reference in references:
            with self.subTest(path=path, scope=scope, uses=reference):
                self.assertTrue(
                    uses_reference_is_pinned(reference),
                    f"mutable, invalid or checkout-escaping uses reference: {reference!r}",
                )

        fixtures = {
            "actions/checkout@" + "a" * 40: True,
            "owner/repository/.github/workflows/reuse.yml@" + "b" * 40: True,
            "./.github/actions/setup-python": True,
            "docker://ghcr.io/example/tool@sha256:" + "c" * 64: True,
            "actions/checkout@v7": False,
            "https://github.com/actions/checkout@" + "d" * 40: False,
            "owner/repository/../reuse.yml@" + "e" * 40: False,
            "./../outside": False,
            "../outside": False,
            "docker://ghcr.io/example/tool:latest": False,
            "docker://ghcr.io/example/tool@sha256:short": False,
        }
        for reference, expected in fixtures.items():
            with self.subTest(fixture=reference):
                self.assertEqual(uses_reference_is_pinned(reference), expected)

    def test_python_coverage_installs_only_the_pinned_binary(self):
        """Keep coverage installation separate from the shared parser setup."""
        steps = self.workflows[".github/workflows/ci.yml"]["jobs"]["host-quality"]["steps"]
        commands = [step["run"] for step in steps if "python3 -m pip install" in step.get("run", "")]
        command, = commands
        install, = [line for line in command.replace("\\\n", " ").splitlines()
                    if line.strip().startswith("python3 -m pip install")]
        requirement = ".github/actions/setup-python/coverage/requirements.txt"
        self.assertEqual(shlex.split(install), [
            "python3", "-m", "pip", "install", "--disable-pip-version-check", "--no-deps",
            "--only-binary=:all:", "--require-hashes", "--requirement", requirement,
        ])
        pins = [line.strip() for line in (ROOT / requirement).read_text(encoding="utf-8").splitlines()
                if line.strip() and not line.lstrip().startswith("#")]
        self.assertEqual(len(pins), 1)
        self.assertRegex(pins[0], r"^coverage==\d+\.\d+\.\d+ --hash=sha256:[0-9a-f]{64}$")

    def test_coverage_uses_the_local_locked_reporter(self):
        steps = self.workflows[".github/workflows/ci.yml"]["jobs"]["host-quality"]["steps"]
        lines = [line.strip() for step in steps for line in step.get("run", "").splitlines()]
        self.assertEqual([line for line in lines if line.startswith("npm ")], [
            'npm ci --prefix "${RUNNER_TEMP}/ci-coverage" --ignore-scripts --no-audit --no-fund',
        ])
        self.assertEqual([line for line in lines if "--temp-directory build/coverage-raw/node/raw" in line], [
            '"${RUNNER_TEMP}/ci-coverage/node_modules/.bin/c8" report --temp-directory build/coverage-raw/node/raw '
            '--reporter cobertura --report-dir build/coverage-raw/node/report',
        ])

    def test_cargo_llvm_cov_is_a_checksum_pinned_release_binary(self):
        """#494 B3: the required host gate verifies the upstream archive before extracting it."""
        steps = self.workflows[".github/workflows/ci.yml"]["jobs"]["host-quality"]["steps"]
        step, = [step for step in steps if step.get("name") == "Coverage tooling (cargo-llvm-cov, coverage.py, c8)"]
        self.assertNotIn("if", step)
        self.assertEqual(step.get("continue-on-error", "false"), "false")
        self.assertEqual(step["env"], {"CARGO_LLVM_COV_VERSION": CARGO_LLVM_COV_VERSION,
                                       "CARGO_LLVM_COV_SHA256": CARGO_LLVM_COV_SHA256})
        command = step["run"]
        self.assertTrue(command.startswith("set -euo pipefail\n"))
        self.assertNotIn("install cargo-llvm-cov", command)
        self.assertNotIn("|| true", command)
        self.assertIn("https://github.com/taiki-e/cargo-llvm-cov/releases/download/"
                      "v${CARGO_LLVM_COV_VERSION}/cargo-llvm-cov-x86_64-unknown-linux-gnu.tar.gz", command)
        checksum = command.index("sha256sum --check --strict")
        extraction = command.index("tar --extract")
        self.assertLess(checksum, extraction)
        self.assertIn("${CARGO_LLVM_COV_SHA256}", command[:checksum])
        self.assertLess(extraction, command.index('llvm-cov --version | grep -F "${CARGO_LLVM_COV_VERSION}"'))
        self.assertLess(steps.index(step), min(index for index, candidate in enumerate(steps)
                                               if "llvm-cov nextest --locked" in candidate.get("run", "")))
        evidence = (ROOT / "docs/CI-EVIDENCE.md").read_text(encoding="utf-8")
        for fact in (CARGO_LLVM_COV_SHA256, CARGO_LLVM_COV_TAG_COMMIT, f"v{CARGO_LLVM_COV_VERSION}"):
            self.assertIn(fact, evidence)
        restore, = [step for step in steps if step.get("id") == "host-build-cache"]
        self.assertIn("target/llvm-cov-target", restore["with"]["path"].split())
        self.assertTrue(restore["with"]["key"].startswith("host-rust-v5-"))

    def test_newest_emulators_are_built_only_on_main_and_from_the_pins_of_the_gate(self):
        """ADR-CI-EMULATORS-20261223: a pull request can read the build of main and never supply one."""
        workflow = self.workflows[".github/workflows/emulators.yml"]
        job, = workflow["jobs"].values()
        self.assertEqual((workflow["permissions"], job.get("permissions")), ({"contents": "read"}, None))
        self.assertEqual(set(workflow["on"]), {"workflow_dispatch", "schedule", "push"})
        self.assertEqual(workflow["on"]["push"]["branches"], ["main"])
        self.assertEqual(job["if"], "github.ref == 'refs/heads/main'")
        save, = [step for step in job["steps"] if step.get("id") == "cache"]
        self.assertTrue(save["uses"].startswith("actions/cache@"))
        action = yaml.safe_load((ROOT / ".github/actions/setup-qemu/action.yml").read_text(encoding="utf-8"))
        self.assertEqual(f"tools/ci/emulators/{action['inputs']['emulators']['default']}.env", job["env"]["PINS"])
        # The weekly version check reads the same pins.
        self.assertIn(f'EMULATORS = "{job["env"]["PINS"]}"', (ROOT / "tools/tool_versions.py").read_text(encoding="utf-8"))
        for path, name, gate in self.jobs():
            for step in gate.get("steps", ()):
                if step.get("uses") == "./.github/actions/setup-qemu":
                    with self.subTest(workflow=path, job=name):
                        packages = step.get("with", {}).get("emulators") == ""
                        self.assertEqual(packages, gate["runs-on"] == "ubuntu-26.04")
        # The packages are only the way back; the libraries come from the same bundle.
        packages, firmware, prepare, *newest = [step for step in action["runs"]["steps"] if "inputs.emulators" in step.get("if", "")]
        self.assertEqual(packages["if"], "${{ inputs.emulators == '' }}")
        self.assertEqual({step["if"] for step in (firmware, prepare, *newest)}, {"${{ inputs.emulators != '' }}"})
        helper = "tools/ci/emulators/libraries.sh"
        command = f'bash {helper} "$RUNNER_TEMP/firmware"'
        self.assertIn(command + " --install", prepare["run"])
        self.assertIn(command, [step.get("run") for step in job["steps"]])
        self.assertIn(helper, firmware["with"]["key"])
        bundle_sum, = re.findall(r"echo '([0-9a-f]{64})  bundle\.tar' \| sha256sum --check", (ROOT / helper).read_text())
        self.assertIn(f"bundle_sum='{bundle_sum}'", packages["run"])
        first, restore = [step for step in action["runs"]["steps"] if "actions/cache" in step.get("uses", "")]
        self.assertEqual(first, firmware)
        for step in restore, firmware:
            self.assertTrue(step["uses"].startswith("actions/cache/restore@"))
        kept, = [step for step in job["steps"] if step["name"] == "Keep the firmware packages"]
        self.assertEqual(kept["with"], firmware["with"])
        self.assertEqual(save["with"]["path"], restore["with"]["path"])
        pins = "format('tools/ci/emulators/{0}.env', inputs.emulators)"
        self.assertIn(pins, restore["with"]["key"])
        self.assertEqual(save["with"]["key"], restore["with"]["key"].replace(pins, "env.PINS"))
        pinned = (ROOT / job["env"]["PINS"]).read_text(encoding="utf-8")
        for tool in ("QEMU", "SWTPM", "LIBTPMS"):
            self.assertRegex(pinned, rf"(?m)^{tool}=\d+(\.\d+)+$")
            self.assertRegex(pinned, rf"(?m)^{tool}_SHA256=[0-9a-f]{{64}}$")

    def test_emulator_library_fallback_rejects_bad_bytes_before_install(self):
        """#1919: an unavailable bundle must never admit unchecked archive packages."""
        script = (ROOT / "tools/ci/emulators/libraries.sh").read_text()
        fake = """
curl() {
    [[ " $* " == *" --connect-timeout 10 "* && " $* " == *" --max-time "* && " $* " == *" --retry-max-time "* ]] || exit 91
    [[ ${!#} == https://archive.ubuntu.com/ubuntu/* ]] || return 22
    echo fallback
    while [[ $# -gt 0 && $1 != -o ]]; do shift; done
    mkdir -p "$(dirname "$2")"
    if [[ $fixture == valid ]]; then printf %s "$2" > "$2"; else echo corrupt > "$2"; fi
}
sudo() { echo install; }
"""
        with tempfile.TemporaryDirectory() as root:
            result = subprocess.run(["bash", "-euo", "pipefail", "-c", fake + script, "bash", root, "--install"],
                                    env=dict(os.environ, LC_ALL="C", fixture="invalid"),
                                    cwd=root, text=True, capture_output=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout.splitlines().count("fallback"), 2)
        self.assertIn("FAILED", result.stdout)
        self.assertNotIn("install", result.stdout.splitlines())

        # A warm restore must need no network. Use small fixture bytes with their own real hashes.
        with tempfile.TemporaryDirectory() as root:
            packages = re.findall(r"^(?:fdt|uring)=(.+)$", script, re.MULTILINE)
            self.assertEqual(len(packages), 2)
            for package in packages:
                path = Path(root) / package
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(package.encode())
            hashes = iter(hashlib.sha256(p.encode()).hexdigest() for p in packages)
            warm = re.sub(r'(?<=echo ")[0-9a-f]{64}', lambda _: next(hashes), script)
            for damaged in (None, *packages):
                with self.subTest(damaged=damaged):
                    if damaged:
                        (Path(root) / damaged).write_bytes(b"bad cache")
                    result = subprocess.run(["bash", "-c", fake + warm, "bash", root, "--install"],
                                            env=dict(os.environ, LC_ALL="C", fixture="valid"),
                                            text=True, capture_output=True)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertEqual(result.stdout.splitlines().count("fallback"), 2 if damaged else 0)
                    self.assertIn("install", result.stdout.splitlines())
                    for package in packages:
                        self.assertEqual((Path(root) / package).read_bytes(), package.encode())

    def test_unlock_and_sheet_images_share_the_verified_memory_mount(self):
        """The unlock verdict must not wait on four Sheets boots or lose its evidence."""
        jobs = self.workflows[".github/workflows/native-window-session.yml"]["jobs"]
        matrix, readonly = jobs["native-window-session"], jobs["readonly-compile"]
        self.assertEqual((matrix["needs"], matrix["if"]), (readonly["needs"], readonly["if"]))
        self.assertEqual(matrix["strategy"]["fail-fast"], "false")
        for job, mounted in ((readonly, "true"), (matrix, "${{ matrix.mode == 'qsim' }}")):
            setup, = [s for s in job["steps"] if s.get("uses") == "./.github/actions/setup-qemu"]
            self.assertEqual(setup["with"]["run-in-memory"], mounted)
            self.assertEqual(setup["env"]["NOS_BUILD_DIR"], "${{ github.workspace }}/build")
        step, = [s for s in matrix["steps"] if "tools/run_window_key_gates.py" in s.get("run", "")]
        self.assertEqual(step["if"], "${{ !cancelled() && matrix.mode == 'qsim' && steps.locked.outcome == 'success' }}")
        self.assertIn("tools/build.py --kernel-feature test-window-session-key-gates", step["run"])
        self.assertEqual(step["env"]["KEY_DIR"], "${{ github.workspace }}/build/run/key")
        self.assertNotIn("run_window_key_gates", str(readonly))
        script, = [s["run"] for s in readonly["steps"] if "run run_window_documents" in s.get("run", "")]
        self.assertIn('export NOS_BUILD_DIR="$GITHUB_WORKSPACE/build/$2"', script)
        for runner in ("documents", "sheets"):
            self.assertIn(f"run run_window_{runner} run/window_{runner} ", script)
        self.assertIn("run run_installer_kernel i ", script)
        evidence, = [s["with"] for s in readonly["steps"] if s.get("uses") == "./.github/actions/preserve-evidence"]
        self.assertIn("build/run/window_*/*-report.json", evidence["path"].splitlines())
        screen = "build/run/window_sheets/run/window-sheets-*/failed-screen.png"
        self.assertIn(screen, evidence["path"].splitlines())
        self.assertNotIn(screen, evidence["required-paths"].splitlines())
        workspace, env, _, _, combination = self.window_evidence_fixture("qsim")
        inputs = dict(self.window_evidence_callers(workspace, env, combination))["final"]
        report = "build/run/key/test-window-session-key-gates-report.json"
        self.assertIn("build/window-session-ci/evidence/run_window_key_gates.txt", inputs["required-paths"].splitlines())
        self.assertIn(report, inputs["path"].splitlines())
        (workspace / report).unlink()
        result, _, receipt, _ = self.collect_window_fixture(workspace, env, inputs, "missing-key")
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn(report, receipt["unretained_required_paths"])

    def test_window_and_installer_join_failures(self):
        jobs = self.workflows[".github/workflows/native-window-session.yml"]["jobs"]
        script, = [s["run"] for s in jobs["readonly-compile"]["steps"] if "run run_window_documents" in s.get("run", "")]
        unlock, = [s for s in jobs["native-window-session"]["steps"] if "tools/run_window_key_gates.py" in s.get("run", "")]
        for fail in ("", "i-build", "i-run", "key-build", "key-run", "i-run key-run",
                     "window_documents-build", "window_documents-run", "window_sheets-build", "window_sheets-run",
                     "i-run window_documents-run window_sheets-run",
                     "qsim-build", "qsim-run", "qsim-check", "qsim-run key-run"):
            with self.subTest(fail=fail), tempfile.TemporaryDirectory() as tmp:
                fake = Path(tmp, "python3")
                fake.write_text("""#!/bin/bash
set -eu
lane=$(basename "$NOS_BUILD_DIR")
case "$*" in *--build*|*tools/build.py*) phase=build ;; "-B -") phase=check ;; *) phase=run ;; esac
if [[ -z "$FAIL" && "$phase" == run && ( "$lane" == key || "$lane" == qsim ) ]]; then
  touch "$lane"
  for ((n=0; n<200; n++)); do
    if [[ -f key && -f qsim ]]; then break; fi
    sleep 0.01
  done
  [[ -f key && -f qsim ]] || exit 9
fi
echo "$lane-$phase $NOS_TARGET_DIR $CARGO_TARGET_DIR $CARGO_BUILD_JOBS" >> "$GITHUB_WORKSPACE/records"
if [[ " $FAIL " == *" $lane-$phase "* ]]; then exit 7; fi
""", encoding="utf-8")
                fake.chmod(0o700)
                env = dict(os.environ, PATH=tmp + os.pathsep + os.environ["PATH"], FAIL=fail,
                           GITHUB_WORKSPACE=tmp, CI_EVIDENCE_DIR=tmp, NOS_TARGET_DIR="native", CARGO_TARGET_DIR="host")
                result = subprocess.run(["bash", "-c", script], env=env, cwd=tmp, capture_output=True, timeout=10)
                self.assertEqual(result.returncode, int(any(f.startswith(("i-", "window_")) for f in fail.split())),
                                 result.stderr)
                env.update(NOS_BUILD_DIR=tmp + "/qsim", KEY_DIR=tmp + "/build/run/key",
                           PROBE_BUILD="failure" if "qsim-build" in fail else "success",
                           CARGO_BUILD_JOBS=unlock["env"]["CARGO_BUILD_JOBS"])
                key = subprocess.run(["bash", "-eo", "pipefail", "-c", unlock["run"]], env=env, cwd=tmp,
                                     capture_output=True, timeout=10)
                self.assertEqual(key.returncode, 1 if "qsim-build" in fail else
                                 7 if "key-" in fail or "qsim-" in fail else 0, key.stderr)
                expected = []
                if "qsim-build" not in fail:
                    expected.append("qsim-run native host 2")
                    if "qsim-run" not in fail:
                        expected.append("qsim-check native host 2")
                for lane in ("key", "window_documents", "window_sheets", "i"):
                    suffix = "-installer" if lane == "i" else ""
                    for phase in ("build", "run"):
                        expected.append(f"{lane}-{phase} native{suffix} host{suffix} 2")
                        if f"{lane}-{phase}" in fail:
                            break
                self.assertCountEqual(Path(tmp, "records").read_text(encoding="utf-8").splitlines(), expected)

    def test_io_uring_is_off_before_any_guest_starts(self):
        """#2312: with io_uring the main loop of QEMU can sleep on, whichever QEMU the gate uses."""
        action = yaml.safe_load((ROOT / ".github/actions/setup-qemu/action.yml").read_text(encoding="utf-8"))
        # Only the packages of Ubuntu are installed before it.
        step = action["runs"]["steps"][1]
        self.assertEqual(set(step), {"name", "shell", "run"})
        self.assertEqual(step["run"].splitlines(), [
            "set -euo pipefail", "sudo sysctl -w kernel.io_uring_disabled=2",
            'test "$(cat /proc/sys/kernel/io_uring_disabled)" = 2'])

    def test_disk_gates_keep_their_images_in_memory(self):
        """#1271: a slow sync on the runner's disk must not look like a guest flush timeout."""
        action = yaml.safe_load((ROOT / ".github/actions/setup-qemu/action.yml").read_text(encoding="utf-8"))
        mount = action["runs"]["steps"][-1]
        self.assertEqual(mount["if"], "${{ inputs.run-in-memory == 'true' }}")
        self.assertIn('tmpfs "$NOS_BUILD_DIR/run"', mount["run"])
        for name, job in (("milestone-acceptance", "milestone-acceptance"),
                          ("storage-resilience", "s08"), ("volume-acceptance", "m6e"),
                          ("native-window-session", "window-files-projects"),
                          ("native-system", "native-system")):
            job = self.workflows[f".github/workflows/{name}.yml"]["jobs"][job]
            setup, = (step for step in job["steps"] if step.get("uses") == "./.github/actions/setup-qemu")
            self.assertEqual(setup["with"]["run-in-memory"], "true")
            self.assertIn("NOS_BUILD_DIR", job["env"])
        # The network and TCP steps attach a volume in a build folder of their own.
        jobs = self.workflows[".github/workflows/native-system.yml"]["jobs"]
        steps = jobs["native-system"]["steps"]
        mounted, = (step["run"] for step in steps if "mount -t tmpfs" in step.get("run", ""))
        used = {folder for step in steps if re.search(r"tools/(run_net_link|test_net_system|test_tcp_system)\.py", step.get("run", ""))
                for folder in re.findall(r"/build/([a-z0-9-]+-ci)\b", step["run"] + step.get("env", {}).get("NOS_BUILD_DIR", ""))}
        self.assertEqual(set(re.search(r"for name in ([a-z0-9 -]+);", mounted)[1].split()), used)
        steps = jobs["net-link-txdown"]["steps"]
        mounted, = (step["run"] for step in steps if "mount -t tmpfs" in step.get("run", ""))
        cases, = (re.findall(r"(\w+):test-system", step["run"]) for step in steps if "run_net_link.py" in step.get("run", ""))
        self.assertEqual(re.search(r"for name in ([a-z0-9 -]+);", mounted)[1].split(), [f"net-link-{case}-ci" for case in cases])

    def test_every_native_runner_is_started_by_a_workflow(self):
        """#1853: some runners were started by nobody, and three of them no longer worked."""
        # An exception: who owns it, and why no workflow starts it.
        not_named = {
            "run_fr_r02_cold": "Builder: needs the release package and reserved processor cores",
            "run_graphics": "CI: used as a library",
            "run_smp_matrix": "CI: native-smp.yml starts its cases one by one",
            **dict.fromkeys(("run_keyring", "run_m6b", "run_m6", "run_memory", "run_net_system", "run_qsim",
                             "run_smp_legacy", "run_supervisor", "run_system", "run_tcp_system", "run_update",
                             "run_volume"), "CI: started by another tool that a workflow names"),
        }
        text = "\n".join(re.sub(r"(^|\s)#.*|^\s*(- )?name:.*", "", line) for path in self.workflows
                         for line in (ROOT / path).read_text(encoding="utf-8").splitlines())
        runners = {path.stem for path in (ROOT / "tools").glob("run_*.py")}
        self.assertEqual({name for name in runners if not re.search(rf"\b{name}\b", text)}, set(not_named))

    def test_every_workspace_crate_has_a_hosted_test(self):
        """Name a new crate in "Root Rust host tests" of ci.yml, or in a component suite of the catalogue."""
        members = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["members"]
        tests = [line for workflow in self.workflows.values() for job in workflow["jobs"].values()
                 for step in job.get("steps", ()) for line in step.get("run", "").splitlines()
                 if re.search(r"^\s*(?:\w+=\S+ )*cargo (?:\+\S+ )?(?:test|llvm-cov)\s", line)]
        named = set(re.findall(r"-p ([\w-]+)", "\n".join(tests)))
        catalogue = tomllib.loads((ROOT / ".github/ci-impact.toml").read_text(encoding="utf-8"))
        suites = {manifest for workflow in catalogue["workflow"] for job in workflow.get("job", ())
                  for variant in job.get("variant", ()) for manifest in variant["matrix"].get("manifest", "").split()}
        for member in members:
            if member in ("boot/loader", "kernel"):  # Freestanding: the native gates build and start these.
                continue
            name = tomllib.loads((ROOT / member / "Cargo.toml").read_text(encoding="utf-8"))["package"]["name"]
            with self.subTest(member):
                self.assertTrue(name in named or f"{member}/Cargo.toml" in suites, "no hosted step tests this crate")

    def test_host_quality_rejects_source_errors_before_build_setup(self):
        steps = self.workflows[".github/workflows/ci.yml"]["jobs"]["host-quality"]["steps"]
        python, = [i for i, step in enumerate(steps) if step.get("uses") == "./.github/actions/setup-python"]
        node, = [i for i, step in enumerate(steps) if step.get("uses", "").startswith("actions/setup-node@")]
        checks = ("tools/check_orbital_integrity.py", "tools/privacy_diff_scan.py",
                  "tools/check_product_name.py", "compare/$BASE_BRANCH...$HEAD_SHA")
        positions = {}
        for check in checks:
            index, = [i for i, step in enumerate(steps) if check in step.get("run", "")]
            self.assertLess(python, index)
            self.assertLess(index, node)
            self.assertNotIn("continue-on-error", steps[index])
            positions[check] = index
        # The privacy scan fetches the exact base used by the product name check.
        self.assertLess(positions["tools/privacy_diff_scan.py"], positions["tools/check_product_name.py"])

    def test_commit_identity_check_reads_every_page(self):
        steps = self.workflows[".github/workflows/ci.yml"]["jobs"]["host-quality"]["steps"]
        step, = [step for step in steps if step.get("name") == "Commit identities use the noreply or a bot form"]
        good, bad = "1+someone@users.noreply.github.com", "someone@example.invalid"
        for last, listed, status in ((good, 253, 0), (bad, 253, 1), (good, 250, 1)):
            with self.subTest(last=last, listed=listed), tempfile.TemporaryDirectory() as directory:
                work = Path(directory)
                commits = [{"sha": f"{n:040x}", "commit": {key: {"email": last if n == 252 else good}
                                                           for key in ("author", "committer")}} for n in range(253)]
                for page in range(3):
                    (work / f"page-{page}.json").write_text(json.dumps(
                        {"total_commits": 253, "commits": commits[:listed][page * 100:page * 100 + 100]}), encoding="utf-8")
                gh = work / "gh"
                gh.write_text('#!/bin/bash\n[ "$2" = --paginate ] && pages=(page-*.json) || pages=(page-0.json)\n'
                              'exec jq -r "${@: -1}" "${pages[@]}"\n', encoding="utf-8")
                gh.chmod(0o755)
                result = subprocess.run(["bash", "-c", step["run"]], cwd=work, capture_output=True, text=True,
                                        env={"PATH": f"{work}:{os.environ['PATH']}", "REPO": "o/r", "BASE_BRANCH": "main",
                                             "HEAD_SHA": "0" * 40})
                self.assertEqual(result.returncode, status, result.stdout + result.stderr)
                self.assertNotIn(bad, result.stdout + result.stderr)

    def test_checked_profile_is_local_to_rust_coverage(self):
        ci = self.workflows[".github/workflows/ci.yml"]
        steps = ci["jobs"]["host-quality"]["steps"]
        step, = [s for s in steps if s.get("name") == "Root Rust host tests"]
        lines = step["run"].replace("\\\n", " ").splitlines()
        command, = (shlex.split(line) for line in lines if "llvm-cov nextest --locked" in line)
        cargo = command.index("cargo")
        self.assertEqual(dict(arg.split("=", 1) for arg in command[:cargo]), CHECKED_HOST_PROFILE)
        self.assertEqual(command[cargo:cargo + 5], ["cargo", "+1.101.0", "llvm-cov", "nextest", "--locked"])
        # The only override changes order. All packages still run without default filters or retries.
        packages = command[cargo + 5:command.index("--cobertura")]
        self.assertEqual(packages[::2], ["-p"] * len(packages[1::2]))
        clippy, = (shlex.split(line) for line in lines if "clippy --locked -p boot-protocol" in line)
        self.assertEqual(packages, clippy[clippy.index("--locked") + 1:clippy.index("--all-targets")])
        self.assertIn("config=$(mktemp --suffix=.toml)", step["run"])
        marker = """cat >"$config" <<'PRIORITY'"""
        self.assertIn(marker, step["run"])
        config = step["run"].split(marker, 1)[1].split("\nPRIORITY", 1)[0]
        self.assertEqual(tomllib.loads(config), {"profile": {"default": {"overrides": [
            {"filter": "package(=update-core) | package(=volume-core)", "priority": 1},
        ]}}})
        self.assertEqual(command[command.index("--cobertura"):], [
            "--cobertura", "--output-path", "build/coverage-raw/rust-cobertura.xml",
            "--config-file", "$config", "--user-config-file", "none", "--ignore-default-filter",
            "--test-threads=4", "--retries", "0", "--no-fail-fast", "--status-level", "skip", "--no-tests=fail",
        ])
        # tests/crash.rs is compiled out of the coverage run, so this step must run it with the same checks.
        crash, = (shlex.split(line) for line in lines if "--test crash" in line)
        cargo = crash.index("cargo")
        self.assertEqual(dict(arg.split("=", 1) for arg in crash[:cargo]), CHECKED_HOST_PROFILE)
        self.assertEqual(crash[cargo:], ["cargo", "+1.101.0", "test", "--locked", "-p", "volume-core", "--test", "crash"])
        self.assertEqual(json.dumps(ci).count("CARGO_PROFILE_TEST_"), 2 * len(CHECKED_HOST_PROFILE))

    def test_pinned_nextest_installer(self):
        steps = self.workflows[".github/workflows/ci.yml"]["jobs"]["host-quality"]["steps"]
        step, = [s for s in steps if s.get("name") == "Install pinned cargo-nextest"]
        self.assertLess(steps.index(step), steps.index(self.host_python_step()))
        self.assertEqual(step["env"], {"CARGO_NEXTEST_VERSION": CARGO_NEXTEST_VERSION,
                                       "CARGO_NEXTEST_SHA256": CARGO_NEXTEST_SHA256})
        self.assertIn("https://github.com/nextest-rs/nextest/releases/download/", step["run"])
        self.assertIn(CARGO_NEXTEST_SHA256, (ROOT / "docs/CI-EVIDENCE.md").read_text(encoding="utf-8"))
        self.check_coverage_installer(step, "cargo-nextest", CARGO_NEXTEST_VERSION, "CARGO_NEXTEST")

    def test_cargo_llvm_cov_step_fails_closed(self):
        """#494 B3: a bad checksum installs nothing and a wrong version fails the step."""
        steps = self.workflows[".github/workflows/ci.yml"]["jobs"]["host-quality"]["steps"]
        step, = [step for step in steps if step.get("name") == "Coverage tooling (cargo-llvm-cov, coverage.py, c8)"]
        self.check_coverage_installer(step, "cargo-llvm-cov", CARGO_LLVM_COV_VERSION, "CARGO_LLVM_COV")

    def check_coverage_installer(self, step, tool, expected, prefix):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            archive_path = root / "fixture.tar.gz"
            binary = b'#!/usr/bin/env bash\necho "release: ${FAKE_VERSION}"\n'
            with tarfile.open(archive_path, "w:gz") as archive:
                entry = tarfile.TarInfo(tool)
                entry.mode = 0o755
                entry.size = len(binary)
                archive.addfile(entry, io.BytesIO(binary))
            fake_bin = root / "bin"
            fake_bin.mkdir()
            fakes = {
                "curl": 'while (( $# )); do [[ "$1" == --output ]] && output="$2"; shift; done\n'
                        'cp -- "$TOOL_FIXTURE" "$output"\n',
                # cargo +toolchain <tool> --version runs the extracted subcommand binary.
                "cargo": 'exec "$HOME/.cargo/bin/cargo-$2" "${@:3}"\n',
                "python3": "exit 0\n",
                "npm": "exit 0\n",
            }
            for name, body in fakes.items():
                (fake_bin / name).write_text("#!/usr/bin/env bash\nset -euo pipefail\n" + body, encoding="utf-8")
                (fake_bin / name).chmod(0o755)
            good_hash = hashlib.sha256(archive_path.read_bytes()).hexdigest()

            def run(label, checksum, version):
                home = root / label
                (home / "temp").mkdir(parents=True)
                environment = dict(os.environ, PATH=f"{fake_bin}{os.pathsep}{os.environ['PATH']}", HOME=str(home),
                                   RUNNER_TEMP=str(home / "temp"), TOOL_FIXTURE=str(archive_path),
                                   FAKE_VERSION=version)
                environment.update(step["env"])
                environment[prefix + "_SHA256"] = checksum
                result = subprocess.run(["bash", "-c", step["run"]], cwd=ROOT, env=environment,
                                        capture_output=True, text=True, check=False)
                return result.returncode, (home / ".cargo/bin" / tool).exists()

            self.assertEqual(run("success", good_hash, expected), (0, True))
            code, installed = run("bad-checksum", "0" * 64, expected)
            self.assertNotEqual(code, 0)
            self.assertFalse(installed)
            self.assertNotEqual(run("wrong-version", good_hash, "0.0.1")[0], 0)

    def host_python_step(self):
        steps = self.workflows[".github/workflows/ci.yml"]["jobs"]["host-quality"]["steps"]
        step, = [step for step in steps if step.get("name") == HOST_PYTHON_STEP]
        return step

    def python_lane_script(self):
        run = self.host_python_step()["run"]
        start = "timeout --kill-after=30s 15m bash -eo pipefail <<'PYTHON_LANES' || python_status=$?\n"
        self.assertEqual(run.count(start), 1)
        return run.split(start)[1].split("\nPYTHON_LANES\n")[0] + "\n"

    def test_host_quality_joins_both_suites_and_propagates_failures(self):
        run = self.host_python_step()["run"]
        with tempfile.TemporaryDirectory() as directory:
            for python_rc, rust_rc in [(0, 0), (1, 0), (0, 42), (1, 42)]:
                with self.subTest(python=python_rc, rust=rust_rc):
                    body = run.replace(self.python_lane_script(), f"exit {python_rc}\n")
                    first = body.index("  # Keep expensive")
                    last = body.index(") &\nrust_pid=")
                    body = body[:first] + f"  sleep 0.05\n  exit {rust_rc}\n" + body[last:]
                    result = subprocess.run(["bash", "-eo", "pipefail", "-c", body],
                                            cwd=directory, text=True, capture_output=True, timeout=5)
                    self.assertIn(f"Python exit {python_rc}, Rust exit {rust_rc}", result.stdout)
                    self.assertEqual(result.returncode == 0, not (python_rc or rust_rc))

    def run_with_host_python_fakes(self, script, work, shell=("bash", "-e"), failing=""):
        """Run step text in work, with coverage and python3 replaced by HOST_PYTHON_FAKE."""
        fake_bin = work.parent / "bin"
        if not fake_bin.is_dir():
            fake_bin.mkdir()
            for name in ("coverage", "python3"):
                (fake_bin / name).write_text(HOST_PYTHON_FAKE, encoding="utf-8")
                (fake_bin / name).chmod(0o755)
        (work / "temp").mkdir(parents=True, exist_ok=True)
        record = work / "record.jsonl"
        environment = dict(os.environ, PATH=f"{fake_bin}{os.pathsep}{os.environ['PATH']}",
                           RUNNER_TEMP=str(work / "temp"), FAKE_RECORD=str(record),
                           FAKE_FAIL=shlex.join(shlex.split(failing)))
        result = subprocess.run([*shell, "-c", script], cwd=work, env=environment,
                                preexec_fn=default_entry_signals, capture_output=True,
                                text=True, timeout=60, check=False)
        records = [json.loads(line) for line in record.read_text().splitlines()] if record.exists() else []
        return result, records

    def assert_host_python_lanes(self, run):
        """Run the step against fakes: every command once, tools/tests in front, any failing lane fails."""
        lines = [line.strip() for line in run.splitlines()]
        commands = [line.removesuffix(" || rc=1") for line in lines
                    if line.startswith(("mkdir ", "python3 ", "coverage "))]
        self.assertEqual(sorted(commands), sorted(HOST_PYTHON_COMMANDS))
        self.assertEqual(lines[:2], list(HOST_PYTHON_COMMANDS[:2]))
        self.assertIn(HOST_PYTHON_FOREGROUND + " || rc=1", lines)
        # Only a printed log is removed: a failed print keeps it for the leftover-log step.
        self.assertIn('cat "$RUNNER_TEMP/python-lane-$lane.log" && rm -f "$RUNNER_TEMP/python-lane-$lane.log" || rc=1',
                      lines)
        launches =[line for line in lines if re.search(r"(^|[^&])&$", line)]
        pids = [match.group(1) for line in lines if (match := re.fullmatch(r"(\w+)=\$!", line))]
        waits = [line for line in lines if re.match(r"wait\b", line)]
        self.assertEqual(len(pids), len(launches))
        self.assertEqual(waits, [f'wait "${pid}" || rc=1' for pid in pids])
        self.assertEqual(lines[-1], 'exit "$rc"')
        with tempfile.TemporaryDirectory(prefix="host-python-lanes-") as directory:
            root = Path(directory)

            def run_step(label, failing=""):
                work = root / label
                result, records = self.run_with_host_python_fakes(run, work, failing=failing)
                self.assertEqual(result.stdout.count("::group::"), len(launches), result.stdout)
                for entry in records:  # also the output of the background lanes
                    self.assertIn("ran: " + shlex.join(entry["argv"]), result.stdout)
                # A printed lane log is removed, so the leftover-log step shows only unprinted ones.
                self.assertEqual(list((work / "temp").iterdir()), [], "printed lane logs stay behind")
                return work, result, [entry["argv"] for entry in records], records

            work, result, ran, records = run_step("success")
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertTrue((work / "build/coverage-raw/python").is_dir())
            self.assertEqual(sorted(ran), sorted(shlex.split(command) for command in HOST_PYTHON_COMMANDS[1:]))
            self.assertEqual(ran[0], shlex.split(HOST_PYTHON_COMMANDS[1]))
            serial = (shlex.split(HOST_PYTHON_COMMANDS[1]), shlex.split(HOST_PYTHON_FOREGROUND))
            self.assertEqual(sorted(entry["argv"] for entry in records if entry["argv"] in serial), sorted(serial))
            for entry in records:
                if entry["argv"] in serial:
                    self.assertEqual(entry["ignored"], [], entry["argv"])
            # Lane commands are not pinned: inside a `( ... ) &` subshell, bash 5.2 (ubuntu-24.04) runs
            # them with SIGINT/SIGQUIT restored and bash 5.3 keeps them ignored. The probe itself is
            # shown to see ignored signals, so the serial [] above is not vacuous.
            _, probe = self.run_with_host_python_fakes("trap '' INT QUIT\npython3 probe\n", root / "probe")
            self.assertEqual(probe, [{"argv": ["python3", "probe"], "ignored": ["SIGINT", "SIGQUIT"]}])
            for index, command in enumerate(HOST_PYTHON_COMMANDS[2:]):  # no subTest: callers expect a raise
                _, result, ran, _ = run_step(f"fail-{index}", command)
                self.assertNotEqual(result.returncode, 0, command)
                self.assertIn(shlex.split(command), ran)

    def test_host_python_suites_run_in_waited_lanes_with_tools_tests_in_front(self):
        """#494: concurrent lanes keep every command; the step fails when any lane fails."""
        step = self.host_python_step()
        for key in ("if", "continue-on-error", "shell"):
            self.assertNotIn(key, step)
        self.assertEqual(step["env"], {"PYTHONDONTWRITEBYTECODE": "1", "COVERAGE_CORE": "sysmon"})
        self.assert_host_python_lanes(self.python_lane_script())

    def test_host_python_tools_lanes_cover_every_file(self):
        """Each tools/tests file runs in exactly one lane, so a new file name cannot drop out."""
        patterns = [shlex.split(command)[-1] for command in HOST_PYTHON_COMMANDS if "-s tools/tests " in command]
        self.assertEqual(len(patterns), 2)
        files = [path.name for path in (ROOT / "tools/tests").rglob("test*.py")]
        self.assertGreater(len(files), 100)
        for name in files:
            with self.subTest(file=name):
                self.assertEqual(sum(fnmatch.fnmatchcase(name, pattern) for pattern in patterns), 1)

    def test_every_host_test_file_runs(self):
        """A file in tests/ that no workflow names goes stale unseen (#2293)."""
        # Only what a step runs counts: not a path filter, a comment or the tests/ of another directory.
        scripts = [step["run"] for path in (ROOT / ".github/workflows").glob("*.yml")
                   for job in yaml.safe_load(path.read_text(encoding="utf-8"))["jobs"].values()
                   for step in job.get("steps", []) if "run" in step]
        patterns = set()
        for script in scripts:
            text = re.sub(r"(?m)^\s*#.*$", "", script)
            patterns.update(re.findall(r"(?<![\w./-])tests[./](test_\w+)", text))
            patterns.update(re.findall(r"-s tests -p ['\"]?(test_[^\s'\"]+)\.py", text))
            for names in re.findall(r"for pattern in(.*?); do\n\s*coverage run [^\n]* -s tests ", text, re.DOTALL):
                patterns.update(re.findall(r"(test_[^\s'\"]+)\.py", names))
        self.assertGreater(len(patterns), 40)
        forgotten = [path.name for path in sorted((ROOT / "tests").glob("test*.py"))
                     if not any(fnmatch.fnmatchcase(path.stem, pattern) for pattern in patterns)]
        self.assertEqual(forgotten, [])

    @staticmethod
    def forgotten_rust_tests(scripts, listed):
        """Rust tests under ROOT that no command in scripts (path, step text) or listed manifest runs."""
        crates = {path.parent: tomllib.loads(path.read_text(encoding="utf-8"))
                  for top in ("boot", "crates", "drivers", "experiments", "kernel", "sdk", "services", "ui", "userspace")
                  for path in (ROOT / top).rglob("Cargo.toml") if not re.search(r"vendor|/target/|/archive/", path.as_posix())}
        crates[ROOT] = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
        names = {data["package"]["name"]: crate for crate, data in crates.items() if "package" in data}
        runs = [(ROOT / path, "", features) for path, features in listed]
        for text in scripts:
            text = re.sub(r"(?m)^\s*#.*$", "", text).replace("\\\n", " ")
            for line in text.splitlines():
                command = re.search(r"\bcargo \S+ (?:test|llvm-cov nextest) .*", line)
                if not command:
                    continue
                line = command[0]
                features = set(re.split(r"[ ,]", " ".join(re.findall(r"--features[ =](\S+)", line))))
                packages = re.findall(r"-p (\S+)", line)
                manifest = re.search(r'--manifest-path "?([^\s"]+)', line)
                if packages:
                    crate_dirs = [names[name] for name in packages if name in names]
                else:
                    # A manifest in a variable: the words of its loop, or its assignment.
                    paths = [manifest[1]] if manifest else ["Cargo.toml"]
                    values = {}
                    for variable, words in re.findall(r"for (\w+) in (.*?)(?:;|\n)\s*do\b", text) + re.findall(r'(\w+)="([^"\s]+)"', text):
                        values.setdefault(variable, []).extend(words.split())
                    for variable, words in values.items():
                        paths = [path.replace(f"${variable}", word) for path in paths for word in words]
                    crate_dirs = [(ROOT / path).parent for path in dict.fromkeys(paths) if "$" not in path]
                for crate in crate_dirs:
                    data = crates.get(crate, {})
                    members = [crate] if "package" in data else [crate / name for name in data.get("workspace", {}).get("members", [])]
                    runs += [(member, line, features) for member in members]
        ran = {crate for crate, _, _ in runs}
        forgotten = []
        for crate, data in crates.items():
            if "package" not in data:
                continue
            sources = [path for path in crate.rglob("*.rs") if "vendor" not in path.as_posix()
                       and next(parent for parent in path.parents if parent in crates) == crate]
            texts = {path: path.read_text(encoding="utf-8") for path in sources}
            if crate not in ran and any(re.search(r"(?m)^\s*#\[test\]", text) for text in texts.values()):
                forgotten.append(crate.relative_to(ROOT).as_posix())
                continue
            table = data.get("features", {})
            # Cargo skips a target without its required features, and says nothing.
            required = {crate / target.get("path", f"tests/{target['name']}.rs"): target.get("required-features", [])
                        for target in data.get("test", [])}

            def enabled(features):
                found, queue = set(), ["default", *(name.split("/")[-1] for name in features)]
                while queue:
                    if (name := queue.pop()) not in found:
                        found.add(name)
                        queue += table.get(name, [])
                return found
            for path, text in texts.items():
                gate = re.search(r"(?m)^#!\[cfg\((.*)\)\]$", text)
                condition = gate[1] if gate else ""
                names_in_gate = set(re.findall(r'feature = "([^"]+)"', condition))
                needed = set(required.get(path, []))

                def matches(active):
                    if not needed <= active:
                        return False
                    if re.fullmatch(r'not\(feature = "[^"]+"\)', condition):
                        return names_in_gate.isdisjoint(active)
                    # Only flat feature alternatives. Keep the conservative check for mixed gates.
                    if re.fullmatch(r'any\(\s*feature = "[^"]+"(?:,\s*feature = "[^"]+")*,?\s*\)', condition):
                        return not names_in_gate.isdisjoint(active)
                    return names_in_gate <= active

                def selected(line):
                    # An explicit --test can enable the right features for a sibling only.
                    targets = re.findall(r"--test[ =](\S+)", line)
                    return not targets or path.stem in targets

                if (needed or names_in_gate) and not any(
                    matches(enabled(features))
                    for owner, line, features in runs if owner == crate and (path.parent != crate / "tests" or selected(line))
                ):
                    forgotten.append(path.relative_to(ROOT).as_posix())
                ignored = re.findall(r"(?m)^[ \t]*#\[ignore[^\n]*\n(?:[ \t]*#\[[^\n]*\n)*[ \t]*fn (\w+)", text)
                assert len(ignored) == len(re.findall(r"(?m)^\s*#\[ignore", text)), path
                if not any(owner == crate and re.search(r"--(?:include-)?ignored", line)
                           and selected(line) for owner, line, _ in runs):
                    forgotten += [f"{path.relative_to(ROOT).as_posix()}::{name}" for name in ignored]
        return sorted(forgotten)

    # What no workflow runs, with the reason. Remove a line when its test gets a place.
    UNRUN_RUST_TESTS = {
        "crates/capability-core/src/lib.rs::host_microbenchmark_reference_and_optimized": "ignored cost measurement",
        "crates/fat-reader/tests/tools.rs::reads_what_the_usual_tools_wrote": "needs mkfs.fat, mtools and sgdisk, which the jobs do not install; the other tests of the crate need no tools",
        "crates/fat-reader/tests/tools.rs::the_writer_of_the_tests_makes_disks_that_a_tool_accepts": "needs fsck.fat, which the jobs do not install",
        "drivers/acpi-power/src/lib.rs::validates_external_qemu_tables_and_rejects_mutations": "needs firmware snapshots that are made by hand",
        "kernel": "test = false; each file with tests is compiled into a host test by its path",
        "sdk/examples/materiaal/tests/elf.rs": "needs the program that verify.py builds",
        "sdk/examples/window-session/tests/dock_launcher.rs::bench_frost_refresh_and_cached_dock_frame": "ignored benchmark",
        "sdk/settings-core/tests/zones.rs::the_table_equals_an_independent_reader": "needs a release of the time zone database; see tools/gen_time_zones.py",
        "ui/graphics/tests/blur.rs::bench": "ignored benchmark",
    }

    def test_rust_gate_alternatives_still_require_the_manifest_features(self):
        with tempfile.TemporaryDirectory() as tmp, mock.patch.dict(globals(), ROOT=Path(tmp)):
            (ROOT / "tests").mkdir()
            (ROOT / "Cargo.toml").write_text(
                '[package]\nname = "sample"\n[[test]]\nname = "layout"\nrequired-features = ["base"]\n',
                encoding="utf-8",
            )
            target = ROOT / "tests/layout.rs"
            for op in ("any", "all"):
                target.write_text(f'#![cfg({op}(feature = "a", feature = "b"))]\n', encoding="utf-8")
                for features in ({"base"}, {"a", "b"}, {"base", "a"}, {"base", "b"}, {"base", "a", "b"}):
                    run = "base" in features and (len(features) >= 2 if op == "any" else len(features) == 3)
                    self.assertEqual(self.forgotten_rust_tests([], [(Path("."), features)]),
                                     [] if run else ["tests/layout.rs"], (op, features))

    def test_every_rust_test_runs(self):
        """A crate, a test file behind a feature or an ignored test that no workflow runs goes stale unseen."""
        scripts = []
        for path in (ROOT / ".github/workflows").glob("*.yml"):
            for job in yaml.safe_load(path.read_text(encoding="utf-8"))["jobs"].values():
                matrix = job.get("strategy", {}).get("matrix", {})
                crates = matrix.get("crate", []) if isinstance(matrix, dict) else []
                for step in job.get("steps", []):
                    text = step.get("run", "")
                    scripts += [text.replace("${{ matrix.crate }}", crate) for crate in crates] or [text]
        catalogue = tomllib.loads((ROOT / ".github/ci-impact.toml").read_text(encoding="utf-8"))
        listed = [(Path(manifest).parent, set(re.split(r"[ ,]", variant["matrix"].get("features", ""))))
                  for workflow in catalogue["workflow"] for job in workflow.get("job", []) if job["id"] == "component-quality"
                  for variant in job["variant"] for manifest in variant["matrix"]["manifest"].split()]
        self.assertGreater(len(listed), 20)
        self.assertEqual(self.forgotten_rust_tests(scripts, listed), sorted(self.UNRUN_RUST_TESTS),
                         "run the test in a workflow, or give the reason in UNRUN_RUST_TESTS")
        # Each kind of omission is seen.
        for removed, expected in (("sdk/Cargo.toml", "sdk/settings-core"), ("text-scale,compact-atlas", "ui/graphics/tests/text_size.rs"),
                                  ("ui/graphics/Cargo.toml 2>&1", "ui/graphics/tests/letter_drawing.rs"),
                                  ("test-policy-envelope-probe", "crates/update-core/tests/key_policy.rs"),
                                  ("baryon-os-ahci --test qemu", "drivers/ahci/tests/qemu.rs::owned_reader_reads_and_quiesces")):
            with self.subTest(removed=removed):
                self.assertIn(expected, self.forgotten_rust_tests(
                    [text.replace(removed, "removed") for text in scripts], listed))

    def test_host_python_lane_contract_rejects_weakened_steps(self):
        """The lane pin fails for a dropped command, a backgrounded tools/tests run, a bare wait, a
        tools/tests failure that skips the lane waits and logs, a kept printed log or a lane that continues."""
        run = self.python_lane_script()
        foreground = HOST_PYTHON_FOREGROUND + " || rc=1\n"
        mutations = {
            "dropped command": run.replace("  python3 .agents/skills/os-dev/scripts/validate_skill.py\n", "", 1),
            "background tools/tests": run.replace(foreground, "", 1).replace(
                "  set -e\n", f"  set -e\n  {foreground}", 1),
            "bare wait": run.replace(
                'wait "$lane_b" || rc=1\nwait "$lane_c" || rc=1\nwait "$lane_d" || rc=1\n', "wait\n", 1),
            "tools/tests failure skips lane waits and logs": run.replace(
                foreground, HOST_PYTHON_FOREGROUND + "\n", 1),
            "printed lane log kept": run.replace(' && rm -f "$RUNNER_TEMP/python-lane-$lane.log"', "", 1),
            "lane continues after a failure": run.replace("  set -e\n", "  set +e\n", 1),
        }
        for label, mutated in mutations.items():
            with self.subTest(mutation=label):
                self.assertNotEqual(mutated, run)
                with self.assertRaises(AssertionError):
                    self.assert_host_python_lanes(mutated)

    def test_host_python_lane_logs_left_by_an_interrupted_run_are_printed(self):
        """#494: after a step timeout or cancellation an always() step prints only the unprinted lane logs."""
        job = self.workflows[".github/workflows/ci.yml"]["jobs"]["host-quality"]
        step = self.host_python_step()
        leftover = job["steps"][job["steps"].index(step) + 1]
        self.assertEqual(leftover["name"], "Python lane logs left by an interrupted run")
        self.assertEqual(leftover["if"], "${{ always() }}")  # a step condition; the job has none
        self.assertNotIn("if", job)
        # A hung lane hits the step timeout first, so the job still reaches the leftover step;
        # 15 is over twice the slowest measured serial step (363 s).
        self.assertIn("timeout --kill-after=30s 15m bash -eo pipefail", step["run"])
        self.assertLess(15, int(job["timeout-minutes"]))
        shell = ("bash", "--noprofile", "--norc", "-eo", "pipefail")  # `shell: bash` on a runner
        self.assertEqual(leftover["shell"], "bash")
        script = self.python_lane_script()
        interrupted = script[:script.index("for lane in b c d")]  # stopped before printing
        with tempfile.TemporaryDirectory(prefix="host-python-leftover-") as directory:
            root = Path(directory)
            for label, script in (("interrupted", interrupted), ("complete", script)):
                with self.subTest(run=label):
                    work = root / label
                    result, records = self.run_with_host_python_fakes(script, work)
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                    (work / "temp/unrelated.log").write_text("not a lane log\n", encoding="utf-8")
                    printed, _ = self.run_with_host_python_fakes(leftover["run"], work, shell=shell)
                    self.assertEqual(printed.returncode, 0, printed.stderr)
                    self.assertNotIn("not a lane log", printed.stdout)
                    if label == "complete":
                        self.assertEqual(printed.stdout, "")
                        continue
                    self.assertEqual(printed.stdout.count("::group::"), 3, printed.stdout)
                    serial = (shlex.split(HOST_PYTHON_COMMANDS[1]), shlex.split(HOST_PYTHON_FOREGROUND))
                    lanes = [entry["argv"] for entry in records if entry["argv"] not in serial]
                    self.assertEqual(len(lanes), len(HOST_PYTHON_COMMANDS) - 3)
                    for argv in lanes:
                        self.assertIn("ran: " + shlex.join(argv), printed.stdout)
                    self.assertNotIn("ran: " + shlex.join(serial[1]), printed.stdout)

    def test_actionlint_is_pinned_in_required_host_gate(self):
        """Workflow validation is required, checksum-pinned and narrowly scoped."""
        workflow = self.workflows[".github/workflows/ci.yml"]
        steps = workflow["jobs"]["host-quality"]["steps"]
        matches = [
            (index, step)
            for index, step in enumerate(steps)
            if step.get("name") == f"Validate workflows with actionlint {ACTIONLINT_VERSION}"
        ]
        self.assertEqual(len(matches), 1)
        index, step = matches[0]
        checkout = next(
            position
            for position, candidate in enumerate(steps)
            if candidate.get("name") == "Checkout"
        )
        self.assertEqual(index, checkout + 1)
        self.assertNotIn("if", step)
        self.assertEqual(step.get("continue-on-error", "false"), "false")
        self.assertEqual(step.get("shell"), "bash")
        self.assertEqual(
            step.get("env"),
            {
                "ACTIONLINT_VERSION": ACTIONLINT_VERSION,
                "ACTIONLINT_SHA256": ACTIONLINT_SHA256,
            },
        )
        command = step["run"]
        self.assertIn(
            "https://github.com/rhysd/actionlint/releases/download/"
            "v${ACTIONLINT_VERSION}/actionlint_${ACTIONLINT_VERSION}_linux_amd64.tar.gz",
            command,
        )
        self.assertNotIn("|| true", command)
        checksum = command.index("sha256sum --check --strict")
        extraction = command.index("tar --extract")
        self.assertLess(checksum, extraction)
        self.assertIn('${ACTIONLINT_SHA256}', command[:checksum])
        self.assertIn('${actionlint_archive}', command[:checksum])
        self.assertIn('${actionlint_archive}', command[extraction:])
        self.assertRegex(
            command,
            r'tar[^\n]*--extract[^\n]*\\\n[^\n]*--directory "\$\{actionlint_dir\}" actionlint',
        )
        self.assertIn(
            '"${actionlint_dir}/actionlint" -shellcheck= -pyflakes=',
            [line.strip() for line in command.splitlines()],
        )

        policy = (ROOT / "docs/CI-EVIDENCE.md").read_text(encoding="utf-8")
        section_match = re.search(
            r"^## Workflow syntax validation\n(?P<section>.*?)(?=^## )",
            policy,
            re.MULTILINE | re.DOTALL,
        )
        self.assertIsNotNone(section_match)
        section = section_match.group("section")
        for fact in (
            f"actionlint v{ACTIONLINT_VERSION}",
            ACTIONLINT_SHA256,
            ACTIONLINT_TAG_COMMIT,
            "unsigned",
        ):
            self.assertIn(fact, section)

    def test_actionlint_step_fails_closed(self):
        """The verified archive and linter result are both mandatory (CI-HOSTED)."""
        workflow = self.workflows[".github/workflows/ci.yml"]
        expected_name = f"Validate workflows with actionlint {ACTIONLINT_VERSION}"
        step = next(
            candidate
            for candidate in workflow["jobs"]["host-quality"]["steps"]
            if candidate.get("name") == expected_name
        )

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            archive_path = root / "actionlint-fixture.tar.gz"
            actionlint = b'#!/usr/bin/env bash\nexit "${FAKE_ACTIONLINT_EXIT:-0}"\n'
            with tarfile.open(archive_path, "w:gz") as archive:
                entry = tarfile.TarInfo("actionlint")
                entry.mode = 0o755
                entry.size = len(actionlint)
                archive.addfile(entry, io.BytesIO(actionlint))

            fake_bin = root / "bin"
            fake_bin.mkdir()
            fake_curl = fake_bin / "curl"
            fake_curl.write_text(
                """#!/usr/bin/env bash
set -euo pipefail
output=''
while (( $# )); do
  case "$1" in
    --output) output="$2"; shift 2 ;;
    *) shift ;;
  esac
done
test -n "$output"
cp -- "$ACTIONLINT_FIXTURE" "$output"
""",
                encoding="utf-8",
            )
            fake_curl.chmod(0o755)
            expected_hash = hashlib.sha256(archive_path.read_bytes()).hexdigest()

            def run(label, checksum, actionlint_exit):
                runner_temp = root / label
                runner_temp.mkdir()
                environment = os.environ.copy()
                environment.update(
                    {
                        "PATH": f"{fake_bin}{os.pathsep}{environment['PATH']}",
                        "RUNNER_TEMP": str(runner_temp),
                        "ACTIONLINT_VERSION": ACTIONLINT_VERSION,
                        "ACTIONLINT_SHA256": checksum,
                        "ACTIONLINT_FIXTURE": str(archive_path),
                        "FAKE_ACTIONLINT_EXIT": str(actionlint_exit),
                    }
                )
                return subprocess.run(
                    ["bash", "-c", step["run"]],
                    cwd=ROOT,
                    env=environment,
                    capture_output=True,
                    text=True,
                    check=False,
                )

            self.assertEqual(run("success", expected_hash, 0).returncode, 0)

            checksum_failure = run("bad-checksum", "0" * 64, 0)
            self.assertNotEqual(checksum_failure.returncode, 0)
            self.assertFalse(
                (root / "bad-checksum" / f"actionlint-{ACTIONLINT_VERSION}").exists()
            )

            actionlint_failure = run("bad-actionlint", expected_hash, 23)
            self.assertEqual(actionlint_failure.returncode, 23)

    def test_host_build_cache_is_saved_only_by_a_successful_push_to_main(self):
        """#494 B2: PR and merge-queue saves are unreadable by other PRs and only evict main's entries."""
        for job, prefix in (("host-quality", "host-rust-"), ("host-components", "host-components-")):
            with self.subTest(job=job):
                steps = self.workflows[".github/workflows/ci.yml"]["jobs"][job]["steps"]
                self.assertFalse([step for step in steps if step.get("uses", "").startswith("actions/cache@")
                                  and prefix in json.dumps(step)])
                restore, = [step for step in steps if step.get("id") == "host-build-cache"]
                self.assertTrue(restore["uses"].startswith("actions/cache/restore@"))
                self.assertNotIn("if", restore)
                save, = [step for step in steps if step.get("uses", "").startswith("actions/cache/save@")]
                self.assertEqual(save["if"], "${{ github.event_name == 'push' && github.ref == 'refs/heads/main' "
                                             "&& steps.host-build-cache.outputs.cache-hit != 'true' }}")
                self.assertNotIn("always()", save["if"])
                self.assertEqual(save["with"]["path"], restore["with"]["path"])
                self.assertEqual(save["with"]["key"], "${{ steps.host-build-cache.outputs.cache-primary-key }}")
                self.assertIn("${{ github.sha }}", restore["with"]["key"])
                self.assertLess(max(index for index, step in enumerate(steps) if "run" in step
                                    and "cargo" in step["run"]), steps.index(save))
        steps = self.workflows[".github/workflows/ci.yml"]["jobs"]["host-quality"]["steps"]
        diagnostics, = [step for step in steps if step.get("name") == "Cache diagnostics (not test evidence)"]
        self.assertEqual(diagnostics["if"], "${{ always() }}")
        self.assertEqual(diagnostics["env"]["HOST_BUILD_HIT"], "${{ steps.host-build-cache.outputs.cache-hit }}")
        # #494 B1: a later merge must not cancel main's running push run, or the save never happens.
        self.assertEqual(self.workflows[".github/workflows/ci.yml"]["concurrency"], {
            "cancel-in-progress": "${{ github.event_name == 'pull_request' }}",
            # A landing cannot replace a run that the full round restarted (ADR-CI-MAIN-REPEATS-20261223).
            "group": "ci-${{ github.workflow }}-${{ github.ref }}-"
                     "${{ github.event_name == 'push' && github.run_attempt > 1 && github.sha || '' }}"})

    def test_native_jobs_leave_shared_format_and_clippy_to_host_quality(self):
        """#494 B5: host-quality runs on every pull request, merge group and main push with the same
        toolchain, so native jobs do not repeat its root format check or clippy of these packages."""
        ci = self.workflows[".github/workflows/ci.yml"]
        for event in ("pull_request", "merge_group"):
            self.assertFalse({"paths", "paths-ignore", "branches", "branches-ignore"} & set(ci["on"][event]), event)
        self.assertFalse({"paths", "paths-ignore"} & set(ci["on"]["push"]))
        jobs = [ci["jobs"][name] for name in ("host-quality", "host-components")]
        for job in jobs:
            self.assertFalse({"if", "needs", "continue-on-error"} & set(job))
        covering = [step for job in jobs for step in job["steps"] if step.get("name") in
                    ("Root Rust host tests", "SDK tests and lint", "User allocator and RTC core")]
        self.assertEqual(len(covering), 3)
        for step in covering:
            self.assertFalse({"if", "continue-on-error"} & set(step), step["name"])
        host = "\n".join(step["run"] for step in covering)
        clippy, = [line for line in host.splitlines() if "cargo +1.101.0 clippy --locked -p boot-protocol " in line]
        self.assertTrue(clippy.rstrip().endswith(" --all-targets -- -D warnings"))
        for package in ("boot-protocol", "kernel-core", "pci-core", "keyring-core"):
            self.assertIn(f" -p {package} ", clippy)
        for covered in ("cargo +1.101.0 fmt --all -- --check",
                        "cargo +1.101.0 fmt --manifest-path sdk/Cargo.toml --all -- --check",
                        "cargo +1.101.0 clippy --locked --manifest-path drivers/rtc/Cargo.toml "
                        "--all-targets -- -D warnings"):
            self.assertIn(covered, host)
        for name in ("native-foundation", "native-hw-inventory", "native-power", "native-rtc",
                     "native-smp", "native-xhci"):
            text = (ROOT / ".github/workflows" / f"{name}.yml").read_text(encoding="utf-8")
            self.assertIsNone(re.search(r"fmt --all -- --check|fmt --manifest-path sdk/Cargo\.toml|clippy [^\n]*"
                                        r"(-p (boot-protocol|kernel-core|pci-core|keyring-core)\b|drivers/rtc/Cargo\.toml)",
                                        text), name)

    def test_cache_action_matches_documented_provenance(self):
        """Every cache use must match its reviewed pin, version and policy source."""
        references = [
            (path, job_id, step["uses"])
            for path, job_id, step in self.steps()
            if re.fullmatch(
                r"actions/cache(?:/(?:restore|save))?@[0-9a-f]{40}",
                step.get("uses", ""),
            )
        ]
        self.assertTrue(references, "no actions/cache use found")
        for path, job_id, reference in references:
            with self.subTest(path=path, job=job_id):
                self.assertEqual(reference.rsplit("@", 1)[1], CACHE_ACTION_SHA)

        labelled_reference = re.compile(
            rf"^\s*uses:\s*actions/cache(?:/(?:restore|save))?@"
            rf"{re.escape(CACHE_ACTION_SHA)}\s+"
            rf"#\s*{re.escape(CACHE_ACTION_VERSION)}\s*$",
            re.MULTILINE,
        )
        labelled_uses = sum(
            len(labelled_reference.findall((ROOT / path).read_text(encoding="utf-8")))
            for path in (*self.workflows, *self.actions)
        )
        self.assertEqual(labelled_uses, len(references))

        policy = (ROOT / "CODEX-WORKFLOW.md").read_text(encoding="utf-8")
        self.assertIn(f"reviewed {CACHE_ACTION_VERSION} commit", policy)
        self.assertIn(
            f"*actions/cache*, version {CACHE_ACTION_VERSION.removeprefix('v')}.",
            policy,
        )
        self.assertIn(f"`{CACHE_ACTION_SHA}`", policy)
        self.assertIn(
            f"https://github.com/actions/cache/tree/{CACHE_ACTION_SHA}",
            policy,
        )

    def test_queue_transfers_leave_time_for_the_gate(self):
        """#494: shallow fetches must detect sustained slow transfers before the job expires."""
        for workflow, jobs in {
            "app-management-quality": ("app-package-quality",),
            "entropy-keys": ("b01-native-supervisor",),
            "milestone-acceptance": ("milestone-acceptance",),
            "nas-core": ("nas-native-normal-cold", "task-grant-volume"),
            "native-foundation": ("native-foundation", "native-ai-artifact"),
            "native-hid-input": ("native-hid-input",),
            "native-hw-inventory": ("native-hw-inventory",),
            "native-power": ("power-system-gate",),
            "native-system": ("net-link-txdown",),
            "native-window-session": ("host-checks", "native-window-session-kvm", "window-files-projects", "readonly-compile", "normal-and-package"),
            "native-xhci": ("native-xhci",),
            "net-tls-quality": ("net-tls-quality",),
            "process-management": ("k05-native-supervisor",),
            "reproducibility": ("build-ubuntu-24-04", "build-ubuntu-26-04", "compare"),
            "resource-pressure": ("k07-native",),
            "signed-updates": ("b03-native-update", "b03-product-boot", "b03-signed-desktop", "b04-secure-boot-test"),
            "storage-resilience": ("s08",),
            "volume-acceptance": ("m6e", "m6e-mutants"),
        }.items():
            for job in jobs:
                with self.subTest(workflow=workflow, job=job):
                    steps = self.workflows[f".github/workflows/{workflow}.yml"]["jobs"][job]["steps"]
                    checkout, = (s for s in steps if s.get("uses", "").startswith("actions/checkout@"))
                    self.assertEqual(checkout["with"], {"persist-credentials": "false"})
                    self.assertEqual(checkout["env"]["GIT_HTTP_LOW_SPEED_LIMIT"], "262144")
                    self.assertEqual(checkout["env"]["GIT_HTTP_LOW_SPEED_TIME"], "120")
                    self.assertEqual(checkout.get("continue-on-error", "false"), "false")

    def test_checkout_does_not_persist_credentials(self):
        """Builds and public PR scripts do not inherit checkout credentials."""
        for path, job_id, step in self.steps():
            if step.get("uses", "").startswith("actions/checkout@"):
                with self.subTest(path=path, job=job_id):
                    self.assertEqual(step.get("with", {}).get("persist-credentials"), "false")

    def test_slow_native_checkouts_leave_time_for_retries(self):
        """#494: a trickle must not consume the native test and evidence budget."""
        for job in ("native-system", "native-window-session", "native-smp", "native-display-input",
                    "tls1-native", "net-broker-quality", "native-network-service", "native-network-extensions",
                    "native-network-slirp", "native-network-slirp-faults", "native-network-internet"):
            with self.subTest(job=job):
                workflow = "net-broker-quality" if job.startswith("native-network-") else job
                if job == "tls1-native":
                    workflow = "net-tls-quality"
                steps = self.workflows[f".github/workflows/{workflow}.yml"]["jobs"][job]["steps"]
                checkout, = (s for s in steps if s.get("uses", "").startswith("actions/checkout@"))
                self.assertEqual(checkout["with"], {"persist-credentials": "false"})
                env = checkout["env"]
                # A 160 MiB pack trickling for 20 minutes must trigger the low-speed guard.
                self.assertGreater(int(env["GIT_HTTP_LOW_SPEED_LIMIT"]), 160 * 1024**2 / 1200)
                self.assertIn(int(env["GIT_HTTP_LOW_SPEED_TIME"]), range(1, 121))
                self.assertEqual(checkout.get("continue-on-error", "false"), "false")

    def test_required_gates_are_unfiltered_and_independent(self):
        """Keep the CI core jobs and CodeQL variants identifiable on both pre-merge events."""
        workflow = self.workflows[".github/workflows/ci.yml"]
        for event in ("pull_request", "merge_group", "push"):
            trigger = workflow["on"][event]
            with self.subTest(event=event):
                self.assertNotIn("paths", trigger)
                self.assertNotIn("paths-ignore", trigger)
        pull = workflow["on"]["pull_request"]
        self.assertLessEqual({"opened", "synchronize", "reopened"}, set(pull["types"]))
        self.assertNotIn("branches-ignore", pull)
        self.assertIn("main", pull.get("branches", ["main"]))
        self.assertEqual(workflow["on"]["merge_group"], {"types": ["checks_requested"]})
        self.assertIn("main", workflow["on"]["push"]["branches"])
        # Merge groups have unique refs, so concurrent groups never cancel each other.
        self.assertIn("${{ github.ref }}", workflow["concurrency"]["group"])
        for job_id in ("upload-coverage-rust", "upload-coverage-python",
                       "upload-coverage-javascript"):
            with self.subTest(job=job_id):
                self.assertIn("github.event_name != 'merge_group'", workflow["jobs"][job_id]["if"])
                self.assertEqual(workflow["jobs"][job_id]["timeout-minutes"], "10")
        # A second workflow can publish a check with the same Actions app ID.
        names = [job.get("name", key) for path, key, job in self.jobs()
                 if {"pull_request", "merge_group"}.intersection(self.workflows[path]["on"])]
        core = ("host-quality", "qemu-smoke", "privacy-commits", "host-components")
        codeql = self.workflows[".github/workflows/codeql.yml"]
        languages = codeql["jobs"]["analyze"]["strategy"]["matrix"]["language"]
        expanded = [(language, f"CodeQL Advanced ({language})") for language in languages]
        # A literal job name can collide with a matrix result even if the templates differ.
        for _, check in expanded:
            self.assertNotIn(check, names)
        # A visible check can still lose enforcement if the plan treats it as advisory.
        for name in ("ci-impact.toml", "ci-impact.candidate.toml"):
            with self.subTest(catalogue=name):
                catalogue = tomllib.loads((ROOT / ".github" / name).read_text(encoding="utf-8"))
                ci, = [entry for entry in catalogue["workflow"] if entry["path"] == ".github/workflows/ci.yml"]
                self.assertLessEqual({"pull_request", "merge_group"}, set(ci["events"]))
                mandatory = {job["id"] for job in ci["job"]
                             if job["class"] == "core" and job["activation"] == "automatic"}
                self.assertLessEqual(set(core), mandatory)
                required = {job["id"] for job in ci["job"] if job.get("ruleset_required")}
                self.assertEqual(required, set(core))
                scan, = [entry for entry in catalogue["workflow"] if entry["path"] == ".github/workflows/codeql.yml"]
                self.assertLessEqual({"pull_request", "merge_group"}, set(scan["events"]))
                analyze, = [job for job in scan["job"] if job["id"] == "analyze"]
                self.assertEqual((analyze["class"], analyze["activation"]), ("core", "automatic"))
                self.assertCountEqual([(v["id"], v["check_name"]) for v in analyze["variant"]], expanded)
        self.assertEqual(codeql["on"]["pull_request"], {"branches": ["main"]})
        self.assertEqual(codeql["on"]["merge_group"], {"types": ["checks_requested"]})
        self.assertEqual(codeql["jobs"]["analyze"]["strategy"].get("fail-fast"), "false")
        contexts = [(workflow, name, name) for name in core]
        contexts.append((codeql, "analyze", "CodeQL Advanced (${{ matrix.language }})"))
        for owner, job_id, name in contexts:
            job = owner["jobs"][job_id]
            with self.subTest(job=job_id):
                self.assertEqual(job.get("name", job_id), name)
                self.assertEqual(names.count(name), 1)
                if owner is workflow:
                    self.assertNotIn("matrix", job.get("strategy", {}))
                self.assertNotIn("if", job)
                self.assertFalse(job.get("needs"))
                self.assertEqual(job.get("continue-on-error", "false"), "false")
                self.assertTrue(any("run" in step for step in job["steps"]))

    def test_core_checkout_retries_leave_time_for_required_checks(self):
        """#494: core transfers must detect stalls without losing the tested parents."""
        jobs = self.workflows[".github/workflows/ci.yml"]["jobs"]
        for name, depth in (("host-quality", "2"), ("host-components", "1"),
                            ("qemu-smoke", "${{ github.event_name == 'pull_request' && '2' || '1' }}")):
            with self.subTest(job=name):
                checkout, = (s for s in jobs[name]["steps"] if s.get("uses", "").startswith("actions/checkout@"))
                self.assertEqual(checkout["with"].get("fetch-depth", "1"), depth)
                self.assertEqual(checkout.get("continue-on-error", "false"), "false")
                env = checkout.get("env", {})
                self.assertEqual(env.get("GIT_HTTP_LOW_SPEED_LIMIT"), "262144")
                self.assertEqual(env.get("GIT_HTTP_LOW_SPEED_TIME"), "120")

    def test_every_automatic_gate_workflow_reports_on_the_queue_commit(self):
        """A merge-queue commit starts every automatic gate unfiltered (#494 D1 step 1)."""
        catalogue = tomllib.loads((ROOT / ".github/ci-impact.toml").read_text(encoding="utf-8"))
        gated = [workflow["path"] for workflow in catalogue["workflow"]
                 if any(job["class"] in ("core", "rwa") and job["activation"] == "automatic"
                        for job in workflow.get("job", []))]
        # #494: exact, so adding or removing a gated workflow is a deliberate edit; no other
        # workflow runs on the queue commit.
        self.assertEqual(len(gated), 27)
        self.assertEqual({path for path, workflow in self.workflows.items()
                          if isinstance(workflow.get("on"), dict) and "merge_group" in workflow["on"]},
                         set(gated))
        for path in gated:
            with self.subTest(path=path):
                # Exactly this mapping: no paths, paths-ignore or branches filter.
                self.assertEqual(self.workflows[path]["on"]["merge_group"],
                                 {"types": ["checks_requested"]})
                # A queue ref is refs/heads/gh-readonly-queue/..., so its group never cancels a
                # pull_request or main run. The fallback form resolves to github.ref on a queue commit.
                group = self.workflows[path]["concurrency"]["group"]
                # The per-commit main form (CodeQL) also resolves to github.ref on a queue commit.
                self.assertTrue("${{ github.ref }}" in group or (
                    "${{ github.event_name }}" in group
                    and ("${{ github.event.pull_request.number || github.ref }}" in group
                         or "${{ github.event.pull_request.number || (github.event_name == 'push' && github.sha)"
                         " || github.ref }}" in group)), group)

    def test_select_steps_plan_a_queue_commit_from_its_own_head_and_base(self):
        """#494: every select-ci step and BASE_REF use ci.yml's exact pull_request, merge_group and push values."""
        head = "${{ github.event.pull_request.head.sha || github.event.merge_group.head_sha || github.sha }}"
        base = "${{ github.event.merge_group.base_sha || (github.event_name == 'push' && github.event.before) || '' }}"
        # PR B (ADR-CI-MERGE-GROUP-SELECT-20261126): the three select jobs plan merge_group from T.
        trusted = "${{ steps.trusted.outputs.base-sha || (github.event_name == 'push' && github.event.before) || '' }}"
        ref = "${{ github.event.pull_request.base.ref || github.event.merge_group.base_ref || github.ref_name }}"
        steps = [(path, job_id, step) for path, job_id, step in self.steps() if path in self.workflows]
        selects = [(path, job_id, step) for path, job_id, step in steps
                   if step.get("uses") == "./.github/actions/select-ci"]
        base_refs = [(path, job_id, step["env"]["BASE_REF"]) for path, job_id, step in steps
                     if "BASE_REF" in step.get("env", {})]
        # ci.yml has two select steps (enforced and candidate); the three select jobs one each.
        self.assertEqual((len(selects), len(base_refs)), (5, 3))
        for path, job_id, step in selects:
            with self.subTest(path=path, job=job_id, step=step.get("name")):
                self.assertEqual((step["with"]["head-sha"], step["with"]["base-sha"]),
                                 (head, base if path == ".github/workflows/ci.yml" else trusted))
                # ci.yml passes no base-ref; where one is passed it is exactly this.
                self.assertEqual(step["with"].get("base-ref", ref), ref)
        for path, job_id, value in base_refs:
            with self.subTest(path=path, job=job_id):
                self.assertEqual(value, ref)

    def test_waited_queue_check_names_are_unique_on_the_queue_commit(self):
        """merge-hold keys queue-commit check runs by name, so each waited name has one producer."""
        names = [job.get("name", job_id) for workflow in self.workflows.values()
                 if isinstance(workflow.get("on"), dict) and "merge_group" in workflow["on"]
                 for job_id, job in workflow["jobs"].items()]
        for name in ("host-quality", "qemu-smoke", "merge-hold"):
            with self.subTest(name=name):
                self.assertEqual(names.count(name), 1)

    def test_paths_ignore_skips_only_metadata_or_tooling_metadata_with_a_main_backstop(self):
        """Metadata-only changes must not start native matrices; code still must.

        #494 phase 5 C2 (N12): a pull_request filter is METADATA or, for exactly the
        backstopped native workflows, NONNATIVE; a push filter is always METADATA."""
        filtered, nonnative, skipping = 0, set(), set()
        site_workflows = NONNATIVE_WORKFLOWS - {"nas-core", "native-system"}
        site = ["tests/test_pages_site.py"]
        desktop = tomllib.loads((ROOT / ".github/ci-impact.toml").read_text(encoding="utf-8"))["policy"]["unrelated"]["desktop"]
        for path, workflow in self.workflows.items():
            for event in ("pull_request", "push"):
                trigger = workflow["on"].get(event)
                if isinstance(trigger, dict) and "paths-ignore" in trigger:
                    filtered += 1
                    with self.subTest(path=path, event=event):
                        if event == "pull_request" and Path(path).stem in site_workflows:
                            self.assertEqual(trigger["paths-ignore"][-1:], site)
                            trigger = {"paths-ignore": trigger["paths-ignore"][:-1]}
                        if event == "pull_request" and trigger["paths-ignore"][-len(desktop):] == desktop:
                            skipping.add(Path(path).stem)
                            trigger = {"paths-ignore": trigger["paths-ignore"][:-len(desktop)]}
                        if event == "pull_request" and trigger["paths-ignore"] == NONNATIVE_PATHS_IGNORE:
                            nonnative.add(Path(path).stem)
                            push = workflow["on"]["push"]
                            self.assertEqual(push["paths-ignore"], METADATA_PATHS_IGNORE)
                            self.assertIn("main", push["branches"])
                        else:
                            self.assertEqual(trigger["paths-ignore"], METADATA_PATHS_IGNORE)
        self.assertGreater(filtered, 0)
        self.assertEqual(nonnative, NONNATIVE_WORKFLOWS)

        # A job of a workflow that skips the desktop checks its own build output for it
        # (ADR-CI-PR-SELECTION-20261223); only jobs that build nothing are left out.
        self.assertEqual(skipping, DESKTOP_SKIPPING_WORKFLOWS)
        for stem in sorted(skipping | site_workflows):
            for job_id, job in self.workflows[f".github/workflows/{stem}.yml"]["jobs"].items():
                with self.subTest(workflow=stem, job=job_id):
                    steps = yaml.safe_dump(job["steps"])
                    self.assertTrue("./.github/actions/preserve-evidence" in steps
                                    or "tools/ci_impact.py built" in steps
                                    or (stem, job_id) == ("native-smp", "artifact-download-contract")
                                    or job_id == "merge-group-gate")

        # Every native workflow keeps a metadata-only filter, except the three documented
        # allowlists (#494 C1, #1262; their coverage of the native input set is pinned in
        # tools/tests/test_ci_impact.py). Only storage-resilience does not run on main.
        catalogue = tomllib.loads((ROOT / ".github/ci-impact.toml").read_text(encoding="utf-8"))
        allowlists, backstopped = set(), set()
        for entry in catalogue["workflow"]:
            if not any("native" in job.get("input_sets", []) for job in entry["job"]):
                continue
            trigger = self.workflows[entry["path"]]["on"]["pull_request"]
            with self.subTest(native=entry["path"]):
                if "paths" in trigger:
                    allowlists.add(Path(entry["path"]).stem)
                    push = self.workflows[entry["path"]]["on"].get("push")
                    if push is not None:
                        backstopped.add(Path(entry["path"]).stem)
                        self.assertEqual(push, {"branches": ["main"], "paths-ignore": METADATA_PATHS_IGNORE})
                else:
                    stem = Path(entry["path"]).stem
                    skipped = (desktop if stem in skipping else []) + (site if stem in site_workflows else [])
                    self.assertIn(trigger["paths-ignore"],
                                  (METADATA_PATHS_IGNORE + skipped, NONNATIVE_PATHS_IGNORE + skipped))
        self.assertEqual(allowlists, {"reproducibility", "storage-resilience", "volume-acceptance"})
        self.assertEqual(backstopped, {"reproducibility", "volume-acceptance"})

        def ignored(changed, patterns):
            return any(github_path_filter_matches(p, changed) for p in patterns)

        for changed in ("README.md", "docs/PROJECT-STATE.md", "sdk/README.md",
                        ".github/pull_request_template.md",
                        ".github/ISSUE_TEMPLATE/bug.yml",
                        "tools/project_classification.py"):
            with self.subTest(ignored=changed):
                self.assertTrue(ignored(changed, METADATA_PATHS_IGNORE))
                self.assertTrue(ignored(changed, NONNATIVE_PATHS_IGNORE))
        for changed in (".agents/skills/os-dev/SKILL.json", "plugins/token-guard/x.py", "LICENSE",
                        ".coderabbit.yaml", ".codex/config.toml", "deny.toml"):
            with self.subTest(tooling=changed):
                self.assertFalse(ignored(changed, METADATA_PATHS_IGNORE))
                self.assertTrue(ignored(changed, NONNATIVE_PATHS_IGNORE))
        for changed in ("kernel/src/main.rs", "Cargo.lock", "tools/build.py",
                        "tools/ci_evidence.py", "tests/test_ci_workflows.py",
                        "tools/ci_impact.py", "tools/merge_hold.py", "tools/tokenguard.py",
                        ".github/ci-impact.toml", ".github/ci-impact.candidate.toml",
                        ".github/workflows/ci.yml",
                        ".github/workflows/native-smp.yml",
                        ".github/actions/setup-qemu/action.yml",
                        "sdk/examples/window-session/src/main.rs",
                        "docs.rs", "tools/project_classification.py.orig",
                        "plugins.rs", "kernel/plugins/mod.rs", "LICENSE.rs"):
            with self.subTest(built=changed):
                self.assertFalse(ignored(changed, METADATA_PATHS_IGNORE))
                self.assertFalse(ignored(changed, NONNATIVE_PATHS_IGNORE))

    def test_merge_hold_is_an_unfiltered_live_read_required_gate(self):
        """The hold must always report, read live state and never be skipped."""
        path = ".github/workflows/merge-hold.yml"
        workflow = self.workflows[path]
        trigger = workflow["on"]["pull_request"]
        self.assertEqual(set(workflow["on"]), {"pull_request", "merge_group"})
        self.assertEqual(workflow["on"]["merge_group"], {"types": ["checks_requested"]})
        self.assertEqual(
            workflow["concurrency"]["group"],
            "merge-hold-${{ github.event_name }}-"
            "${{ github.event.pull_request.number || github.ref }}",
        )
        self.assertEqual(
            set(trigger["types"]),
            {"opened", "synchronize", "reopened", "labeled", "unlabeled"},
        )
        for key in ("paths", "paths-ignore", "branches", "branches-ignore"):
            self.assertNotIn(key, trigger)
        self.assertNotIn("defaults", workflow)
        self.assertEqual(list(workflow["jobs"]), ["merge-hold"])
        job = workflow["jobs"]["merge-hold"]
        self.assertEqual(job["name"], "merge-hold")
        self.assertEqual(
            job["permissions"],
            {"actions": "read", "checks": "read", "contents": "read", "issues": "read",
             "pull-requests": "read"},
        )
        for key in ("if", "needs", "continue-on-error", "strategy", "defaults",
                    "container", "services"):
            self.assertNotIn(key, job)
        # On merge_group the hold waits for these ci.yml checks, then decides.
        # A rename would make every queue group time out, so pin the names.
        source = (ROOT / "tools/merge_hold.py").read_text(encoding="utf-8")
        waited = ast.literal_eval(re.search(r"^WAIT_CHECKS = (.+)$", source, re.M).group(1))
        minutes = re.search(r"^WAIT_SECONDS = ([0-9]+) \* 60$", source, re.M)
        wait_seconds = int(minutes.group(1)) * 60
        # Phase 3: catalogue budgets are capped by MAX_WAIT_SECONDS, which equals the fixed wait.
        cap = re.search(r"^MAX_WAIT_SECONDS = ([0-9]+) \* 60$", source, re.M)
        self.assertEqual(int(cap.group(1)) * 60, wait_seconds)
        ci = self.workflows[".github/workflows/ci.yml"]
        self.assertEqual(set(waited), {"host-quality", "qemu-smoke"})
        for name in waited:
            with self.subTest(waited=name):
                self.assertEqual(ci["jobs"][name].get("name", name), name)
                self.assertNotIn("if", ci["jobs"][name])
                # The wait budget outlasts each waited job and stays below our own timeout.
                self.assertGreater(wait_seconds, int(ci["jobs"][name]["timeout-minutes"]) * 60)
        self.assertLess(wait_seconds, int(job["timeout-minutes"]) * 60)
        # Entries ahead count as finished once this job's own name completed on them;
        # the walk ahead stops only at one that succeeded (tools/tests/test_merge_hold.py).
        self.assertRegex(source, r'(?m)^AHEAD_CHECKS = WAIT_CHECKS \+ \("merge-hold",\)$')
        self.assertLess(int(job["timeout-minutes"]), 100)  # the planned queue check timeout
        checkout, load, decide = job["steps"]
        self.assertTrue(checkout["uses"].startswith("actions/checkout@"))
        self.assertEqual(checkout["with"], {
            "persist-credentials": "false", "fetch-depth": "0",
            "sparse-checkout-cone-mode": "false", "sparse-checkout": SELECTOR_PATHS,
        })
        for step in (checkout, load, decide):
            for key in ("if", "continue-on-error", "working-directory"):
                self.assertNotIn(key, step)
        # Phase 3 (#494): the decision runs the base commit's copies, never the PR's. The
        # derivation is the one shared action the merge-group gates use too (PR B).
        self.assertEqual(load["id"], "base")
        self.assertEqual(load["uses"], "./.github/actions/trusted-base")
        self.assertEqual(load["with"], {
            "event-name": "${{ github.event_name }}",
            "head-sha": "${{ github.event.pull_request.head.sha }}",
            "merge-group-base-sha": "${{ github.event.merge_group.base_sha }}",
        })
        self.assert_trusted_base_action()
        self.assertNotIn("uses", decide)
        self.assertEqual(decide["shell"], "bash")
        self.assertEqual(decide["run"].strip(), 'python3 -B -I "$RUNNER_TEMP/merge-hold-base/merge_hold.py"')
        # The workflow may add variables but must keep every one an older base copy reads.
        self.assertEqual(decide["env"], {
            "GH_TOKEN": "${{ github.token }}",
            "REPO": "${{ github.repository }}",
            "EVENT_NAME": "${{ github.event_name }}",
            "PR_NUMBER": "${{ github.event.pull_request.number }}",
            "HEAD_SHA": "${{ github.event.pull_request.head.sha }}",
            "BASE_SHA": "${{ steps.base.outputs.base-sha }}",
            "TESTED_SHA": "${{ steps.base.outputs.tested-sha }}",
            "MERGE_GROUP_HEAD_SHA": "${{ github.event.merge_group.head_sha }}",
            "MERGE_GROUP_HEAD_REF": "${{ github.event.merge_group.head_ref }}",
            "MERGE_GROUP_BASE_REF": "${{ github.event.merge_group.base_ref }}",
            "MERGE_GROUP_BASE_SHA": "${{ github.event.merge_group.base_sha }}",
        })
        read = set(re.findall(r'os\.environ(?:\.get)?[\[(]"([A-Z_]+)"', source))
        self.assertLessEqual(read - {"GITHUB_RUN_ID", "GITHUB_STEP_SUMMARY"}, set(decide["env"]))

    def assert_trusted_base_action(self):
        """The one T derivation (ADR-CI-MERGE-GROUP-SELECT-20261126), pinned by its needles."""
        action = self.actions[TRUSTED_BASE_ACTION]
        self.assertEqual(action["runs"]["using"], "composite")
        self.assertEqual(set(action["inputs"]), {"event-name", "head-sha", "merge-group-base-sha"})
        self.assertEqual(action["outputs"], {
            "base-sha": {"description": action["outputs"]["base-sha"]["description"],
                         "value": "${{ steps.base.outputs.base-sha }}"},
            "tested-sha": {"description": action["outputs"]["tested-sha"]["description"],
                           "value": "${{ steps.base.outputs.tested-sha }}"}})
        load, = action["runs"]["steps"]
        for key in ("if", "continue-on-error", "working-directory", "uses"):
            self.assertNotIn(key, load)
        self.assertEqual((load["id"], load["shell"]), ("base", "bash"))
        self.assertNotIn("${{", load["run"])
        for needle in ('git rev-list --parents -n 1 HEAD', '"$second" != "$HEAD_SHA"',
                       'git cat-file blob "$base:tools/merge_hold.py"',
                       'git cat-file blob "$base:tools/ci_impact.py"', 'set -euo pipefail'):
            self.assertIn(needle.replace('"$second"', '"${second:-}"'), load["run"])
        # merge_group (ADR-CI-MERGE-GROUP-SELECT-20261126): the base files come from T, the merge base of
        # the queue commit and freshly fetched main, never from merge_group.base_sha (an unlanded entry ahead).
        for needle in ('git fetch --no-tags --quiet origin "+refs/heads/main:$main"',
                       'base="$(git merge-base "$tested" "$main")" || base=""',
                       'git merge-base --is-ancestor "$base" "$main"',
                       'git merge-base --is-ancestor "$base" "$MERGE_GROUP_BASE_SHA"',
                       'git merge-base --is-ancestor "$MERGE_GROUP_BASE_SHA" "$tested"'):
            self.assertIn(needle, load["run"])
        self.assertNotIn('base="$MERGE_GROUP_BASE_SHA"', load["run"])
        # merge_hold.py reads the same ref this step fetches (D2 N1).
        main_ref = re.search(r'^MAIN_REF = "([^"]+)"$', (ROOT / "tools/merge_hold.py").read_text(), re.M)
        self.assertIsNotNone(main_ref)
        self.assertIn(f"main={main_ref.group(1)}\n", load["run"])
        self.assertEqual(load["env"], {
            "EVENT_NAME": "${{ inputs.event-name }}",
            "HEAD_SHA": "${{ inputs.head-sha }}",
            "MERGE_GROUP_BASE_SHA": "${{ inputs.merge-group-base-sha }}",
        })
        # No inline copy elsewhere: every T derivation goes through this action.
        for path, job_id, step in self.steps():
            # The publishing workflow asks whether a commit is on main; it derives no base.
            if path not in (TRUSTED_BASE_ACTION, PAGES_PUBLISH):
                with self.subTest(path=path, job=job_id, step=step.get("name")):
                    self.assertNotIn("merge-base --is-ancestor", step.get("run", ""))

    def test_trusted_base_action_takes_t_from_main_never_from_the_queue_base(self):
        """Execute the shared action: T is the merge base with fetched main; any doubt fails before a copy."""
        action = self.actions[TRUSTED_BASE_ACTION]
        script = action["runs"]["steps"][0]["run"]
        environment = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
        environment.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)

        def git(cwd, *args):
            return subprocess.run(["git", "-c", "user.name=fixture", "-c", "user.email=fixture@example.invalid",
                                   "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main", *args],
                                  cwd=cwd, check=True, capture_output=True, text=True, env=environment).stdout.strip()

        def commit(repo, label):
            (repo / "tools").mkdir(exist_ok=True)
            (repo / "tools/merge_hold.py").write_text(f"# {label}\n", encoding="utf-8")
            (repo / "tools/ci_impact.py").write_text(f"# {label} selector\n", encoding="utf-8")
            git(repo, "add", "-A")
            git(repo, "commit", "-q", "-m", label)
            return git(repo, "rev-parse", "HEAD")

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            origin, repo = root / "origin.git", root / "repo"
            repo.mkdir()
            git(repo, "init", "-q")
            main = commit(repo, "main")
            ahead = commit(repo, "ahead")  # the unlanded queue commit of the entry ahead
            queue = commit(repo, "queue")
            git(root, "init", "-q", "--bare", str(origin))
            git(repo, "push", "-q", str(origin), f"{main}:refs/heads/main")
            git(repo, "remote", "add", "origin", str(origin))

            def run(label, **env):
                temp = root / label
                temp.mkdir()
                out = temp / "output.txt"
                out.write_text("", encoding="utf-8")
                result = subprocess.run(["bash", "-c", script], cwd=repo, capture_output=True, text=True,
                                        check=False, env={**environment, "RUNNER_TEMP": str(temp),
                                                          "GITHUB_OUTPUT": str(out), **env})
                outputs = dict(line.split("=", 1) for line in out.read_text(encoding="utf-8").splitlines())
                copied = temp / "merge-hold-base/merge_hold.py"
                return result, outputs, copied.read_text(encoding="utf-8") if copied.exists() else None

            result, outputs, copied = run("stacked", EVENT_NAME="merge_group", MERGE_GROUP_BASE_SHA=ahead)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(outputs, {"base-sha": main, "tested-sha": queue})
            self.assertEqual(copied, "# main\n")  # protected main's copy, not the entry ahead's
            for label, base in (("not-an-ancestor", git(repo, "rev-parse", "HEAD^{tree}")),
                                ("empty-base", ""), ("ahead-of-queue", "f" * 40)):
                with self.subTest(case=label):
                    result, outputs, copied = run(label, EVENT_NAME="merge_group", MERGE_GROUP_BASE_SHA=base)
                    self.assertEqual(result.returncode, 1, result.stdout)
                    self.assertEqual((outputs, copied), ({}, None))
            git(repo, "remote", "set-url", "origin", str(root / "missing.git"))
            result, outputs, copied = run("no-main", EVENT_NAME="merge_group", MERGE_GROUP_BASE_SHA=ahead)
            self.assertEqual(result.returncode, 1)
            self.assertIn("Could not fetch main", result.stdout)
            self.assertEqual((outputs, copied), ({}, None))

    def test_merge_hold_recheck_reruns_from_the_default_branch_after_every_gate_workflow(self):
        """#494 B9: merge-hold decides at once on pull_request; an event-driven re-check re-runs it."""
        with open(ROOT / ".github/ci-impact.toml", "rb") as handle:
            catalogue = tomllib.load(handle)
        self.assertEqual(catalogue["policy"]["budgets"],
                         {"pull_request_wait_minutes": 0, "merge_group_wait_minutes": 80})
        spec = importlib.util.spec_from_file_location("merge_hold_recheck", ROOT / "tools/merge_hold_recheck.py")
        recheck = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(recheck)
        gates = recheck.gate_workflows(catalogue)
        self.assertIn(".github/workflows/ci.yml", gates)
        self.assertNotIn(".github/workflows/merge-hold.yml", gates)
        path = ".github/workflows/merge-hold-recheck.yml"
        workflow = self.workflows[path]
        # The trigger list is exactly the name of every gate workflow, so each gate run that
        # the script waits for starts another re-check when it completes, plus every other
        # catalogue workflow with a pull_request trigger: merge-hold counts their runs too, so
        # one that ends after the last gate can leave it Pending (#494 B10).
        others = {row["path"] for row in catalogue["workflow"] if "pull_request" in row["events"]}
        triggers = (gates | others) - {".github/workflows/merge-hold.yml"}
        self.assertIn(".github/workflows/windows-qemu-test-version.yml", triggers)
        self.assertNotIn(path, triggers)
        self.assertEqual(list(workflow["on"]), ["workflow_run"])
        trigger = workflow["on"]["workflow_run"]
        self.assertEqual(set(trigger), {"workflows", "types", "branches-ignore"})
        self.assertEqual(trigger["types"], ["in_progress", "completed"])
        self.assertEqual(trigger["branches-ignore"], ["main", "gh-readonly-queue/**"])
        self.assertEqual(sorted(trigger["workflows"]), sorted({self.workflows[item]["name"] for item in triggers}))
        self.assertEqual(len(trigger["workflows"]), len(triggers))
        self.assertNotIn(workflow["name"], trigger["workflows"])
        self.assertNotIn(self.workflows[".github/workflows/merge-hold.yml"]["name"], trigger["workflows"])
        self.assertEqual(workflow["permissions"], {"contents": "read"})
        self.assertEqual(workflow["concurrency"], {
            "group": "merge-hold-recheck-${{ github.event.workflow_run.event }}-"
                     "${{ github.event.workflow_run.head_repository.full_name }}-"
                     "${{ github.event.workflow_run.head_sha }}-"
                     "${{ github.event.workflow_run.run_attempt > 1 && "
                     "format('{0}-{1}-{2}', github.event.workflow_run.id, "
                     "github.event.workflow_run.run_attempt, github.event.action) || "
                     "github.event.action }}",
            "cancel-in-progress": "false"})
        self.assertEqual(list(workflow["jobs"]), ["recheck"])
        job = workflow["jobs"]["recheck"]
        self.assertEqual(job["if"], "github.event.workflow_run.event == 'pull_request' && "
                                    "github.event.workflow_run.head_repository.full_name == github.repository && "
                                    "(github.event.action == 'completed' || "
                                    "github.event.workflow_run.run_attempt > 1)")
        self.assertEqual(job["timeout-minutes"], "5")
        # Either lifecycle path, including conflict confirmation, stays below the timeout.
        rerun_budget = (recheck.RERUN_POST_LIMIT * (recheck.RERUN_CONFIRM_POLLS - 1)
                        * recheck.RERUN_CONFIRM_SECONDS)
        completed_budget = recheck.WAIT_POLLS * recheck.POLL_SECONDS + rerun_budget
        cancel_budget = ((recheck.CANCEL_CONFIRM_POLLS
                          + recheck.FORCE_CANCEL_CONFIRM_POLLS - 2)
                         * recheck.RERUN_CONFIRM_SECONDS + rerun_budget)
        wait_budget = max(completed_budget, cancel_budget)
        self.assertLessEqual(wait_budget, 5 * 60)
        self.assertEqual(job["permissions"],
                         {"actions": "write", "contents": "read", "pull-requests": "read"})
        for key in ("needs", "continue-on-error", "strategy", "defaults", "container", "services", "env"):
            self.assertNotIn(key, job)
        checkout, run = job["steps"]
        self.assertTrue(checkout["uses"].startswith("actions/checkout@"))
        # No ref: workflow_run checks out the default branch, never pull request code.
        self.assertEqual(checkout["with"], {
            "persist-credentials": "false",
            "sparse-checkout": "tools/merge_hold_recheck.py\n.github/ci-impact.toml\n",
            "sparse-checkout-cone-mode": "false"})
        self.assertNotIn("uses", run)
        self.assertEqual(run["run"], "python3 -B tools/merge_hold_recheck.py")
        self.assertEqual(run["env"], {"GH_TOKEN": "${{ github.token }}", "REPO": "${{ github.repository }}"})
        for step in (checkout, run):
            for key in ("if", "continue-on-error", "working-directory"):
                self.assertNotIn(key, step)

    def test_retired_merge_group_cleanup_runs_only_trusted_default_branch_code(self):
        """Write authority is confined to the reviewed cleanup entrypoint and queue events."""
        path = ".github/workflows/merge-queue-cleanup.yml"
        workflow = self.workflows[path]
        self.assertEqual(set(workflow), {"name", "on", "permissions", "concurrency", "jobs"})
        self.assertEqual(workflow["name"], "Retired merge group cleanup")
        self.assertEqual(workflow["on"], {"workflow_run": {
            "workflows": ["CI"], "types": ["requested", "completed"],
            "branches": ["gh-readonly-queue/main/**"],
        }, "schedule": [{"cron": "4,24,44 * * * *"}]})  # resume-only pass (#1040 Q1)
        self.assertEqual(workflow["permissions"], {"contents": "read"})
        self.assertEqual(workflow["concurrency"], {
            "group": "retired-merge-group-cleanup", "cancel-in-progress": "false",
        })
        self.assertEqual(list(workflow["jobs"]), ["cleanup"])
        job = workflow["jobs"]["cleanup"]
        condition = ("github.event_name == 'schedule' || "
                     "(github.event.workflow_run.event == 'merge_group' && "
                     "github.event.workflow_run.head_repository.full_name == github.repository)")
        self.assertEqual(job["if"], condition)
        self.assertEqual(job["runs-on"], "ubuntu-slim")
        self.assertEqual(job["timeout-minutes"], "5")
        self.assertEqual(job["permissions"],
                         {"actions": "write", "contents": "read", "pull-requests": "read"})
        for key in ("needs", "continue-on-error", "strategy", "defaults", "container", "services", "env"):
            self.assertNotIn(key, job)
        # workflow_run jobs may not save a cache by default; without the record no run resumes.
        self.assertEqual(job["cache-mode"], "write-only")
        checkout, cleanup, name_record, save_record, restart = job["steps"]
        self.assertEqual(checkout["uses"], "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1")
        # No ref, repository or persisted credentials: workflow_run uses the default branch.
        self.assertEqual(checkout["with"], {
            "persist-credentials": "false", "sparse-checkout": "tools/merge_hold_recheck.py\n",
            "sparse-checkout-cone-mode": "false",
        })
        self.assertNotIn("run", checkout)
        self.assertNotIn("uses", cleanup)
        self.assertEqual(cleanup["run"],
                         "python3 -B tools/merge_hold_recheck.py --cleanup-retired-groups --apply")
        self.assertEqual(cleanup["env"],
                         {"GH_TOKEN": "${{ github.token }}", "REPO": "${{ github.repository }}",
                          "DEFERRED_FILE": "deferred-runs.txt"})
        # The deferral record: run ids only, saved on main, even after a failed pass (#1040 Q2).
        self.assertEqual(name_record["if"], "always() && hashFiles('deferred-runs.txt') != ''")
        self.assertEqual(name_record["run"], 'echo "key=merge-queue-deferred-$(paste -sd- '
                                             'deferred-runs.txt)" >> "$GITHUB_OUTPUT"')
        self.assertNotIn("env", name_record)
        self.assertEqual(save_record["if"], "always() && steps.record.outputs.key != ''")
        self.assertEqual(save_record["uses"],
                         "actions/cache/save@55cc8345863c7cc4c66a329aec7e433d2d1c52a9")
        self.assertEqual(save_record["with"], {"path": "deferred-runs.txt",
                                               "key": "${{ steps.record.outputs.key }}"})
        self.assertEqual(restart["if"], save_record["if"])
        self.assertEqual(restart["env"], cleanup["env"])
        self.assertEqual(restart["run"],
                         "python3 -B tools/merge_hold_recheck.py --restart-unrecorded")
        for step in (checkout, cleanup):
            for key in ("if", "continue-on-error", "working-directory"):
                self.assertNotIn(key, step)
        with open(ROOT / ".github/ci-impact.toml", "rb") as handle:
            catalogue = tomllib.load(handle)
        entry, = [row for row in catalogue["workflow"] if row["path"] == path]
        self.assertEqual(entry["events"], ["workflow_run", "schedule"])
        self.assertEqual(entry["job"], [{
            "id": "cleanup", "class": "operational", "activation": "workflow-run",
            "condition": condition, "timeout_minutes": 5, "evidence": [],
        }])

    def test_only_artifact_uploads_can_tolerate_errors(self):
        """Storage failure may be optional; failed builds, tests and collectors are not."""
        for path, job_id, job in self.jobs():
            with self.subTest(path=path, job=job_id):
                self.assertEqual(job.get("continue-on-error", "false"), "false")
        for path, job_id, step in self.steps():
            if step.get("continue-on-error", "false") != "false":
                with self.subTest(path=path, job=job_id, step=step.get("name")):
                    self.assertEqual(step["continue-on-error"], "true")
                    if (path, job_id) == (".github/workflows/codeql.yml", "analyze"):
                        self.assertEqual(step, RUST_SCAN_DECISION)  # a failed decision runs the full scan
                        continue
                    self.assertEqual(path, EVIDENCE_ACTION)
                    self.assertTrue(step.get("uses", "").startswith("actions/upload-artifact@"))

    def test_product_display_legs_pin_1080p_and_the_fallback_beside_the_vm_fr_smoke(self):
        """#1209 slice 1: the VM-FR smoke stays at the default 4 MiB; 16 and 2 MiB run as their own legs."""
        steps = self.workflows[".github/workflows/native-window-session.yml"]["jobs"]["normal-and-package"]["steps"]
        names = [step.get("name", "") for step in steps]
        legs = steps[names.index("Product display modes at 1920x1080 and the 800x600 fallback (#1209 slice 1)")]
        smoke = steps[names.index("Check packaged network boot and the independent C4 resolve profile")]
        vm_fr = steps[names.index("Boot the same product image on the VM-FR machine shape with a swTPM")]
        # After packaging and the VM-FR boot, so a 1080p flake cannot skip them.
        self.assertLess(names.index(vm_fr["name"]), names.index(legs["name"]))
        self.assertEqual(legs["if"], "${{ success() && matrix.scale == 1 }}")
        self.assertNotIn("continue-on-error", legs)
        self.assertIn("for memory in 16 2; do", legs["run"])
        self.assertIn('--display-memory "$memory"', legs["run"])
        for keep in (smoke, vm_fr):  # both keep the 720p default
            self.assertNotIn("--display-memory", keep["run"])
        upload = next(step for step in steps if step.get("uses", "").endswith("preserve-evidence"))
        for size in (16, 2):
            report = f"build/window-session-ci/normal/window-session-net-vgamem{size}-report.json"
            self.assertIn(report, upload["with"]["path"])
            self.assertIn(report, upload["with"]["required-paths"])

    def test_project_keys_run_in_the_shorter_packaging_leg(self):
        """#1529: both Projects TEST profiles boot in the scale 2 leg and keep their reports."""
        steps = self.workflows[".github/workflows/native-window-session.yml"]["jobs"]["normal-and-package"]["steps"]
        step = next(step for step in steps if step.get("name", "").startswith("Project keys through power cuts"))
        self.assertEqual(step["if"], "${{ success() && matrix.scale == 2 }}")
        self.assertNotIn("continue-on-error", step)
        self.assertIn("set -eo pipefail", step["run"])
        self.assertIn("for case in projects projects-end; do", step["run"])
        self.assertIn('tools/build.py --kernel-feature "test-window-session-$case"', step["run"])
        self.assertIn("tools/run_window_projects.py", step["run"])
        upload = next(step for step in steps if step.get("uses", "").endswith("preserve-evidence"))
        for case in ("projects", "projects-end"):
            report = f"build/window-session-ci/{case}/test-window-session-{case}-report.json"
            self.assertIn(report, upload["with"]["path"])
            self.assertIn(report, upload["with"]["required-paths"])

    def test_project_builds_overlap_but_both_must_pass_before_the_first_boot(self):
        steps = self.workflows[".github/workflows/native-window-session.yml"]["jobs"]["normal-and-package"]["steps"]
        step = next(s for s in steps if "tools/run_window_projects.py" in s.get("run", ""))
        fixture = r'''
python3() {
    local profile="${NOS_BUILD_DIR##*/}"
    [[ "$NOS_BUILD_DIR" == "$GITHUB_WORKSPACE/build/window-session-ci/$profile" &&
       "$NOS_TARGET_DIR" == "$GITHUB_WORKSPACE/target/window-session-ci-$profile" &&
       "$CARGO_TARGET_DIR" == "$NOS_TARGET_DIR-host" && "$CARGO_NET_OFFLINE" == true ]] || return 41
    if [[ "$*" == *"tools/build.py --kernel-feature test-window-session-$profile" ]]; then
        [[ "$CARGO_BUILD_JOBS" == 2 ]] || return 42
        touch "$profile.build"
        for i in {1..100}; do [[ -f projects.build && -f projects-end.build ]] && break; sleep 0.02; done
        [[ -f projects.build && -f projects-end.build ]] || return 43
        [[ "$FAIL" != "$profile" ]] || return 19
        touch "$profile.done"
    else
        [[ "$*" == *tools/run_window_projects.py* && -f projects.done && -f projects-end.done ]] || return 44
        echo "$profile" >> boots
        [[ "$FAIL" != "boot-$profile" ]] || return 20
    fi
}
'''
        for fail in ("none", "projects", "projects-end", "boot-projects", "boot-projects-end"):
            with self.subTest(fail=fail), tempfile.TemporaryDirectory() as root:
                env = dict(PATH=os.environ["PATH"], GITHUB_WORKSPACE=root, CI_EVIDENCE_DIR=root, FAIL=fail)
                result = subprocess.run(["bash", "-eo", "pipefail", "-c", fixture + step["run"]],
                                        cwd=root, env=env, capture_output=True, timeout=10)
                self.assertEqual(result.returncode, 0 if fail == "none" else 20 if fail.startswith("boot-") else 19,
                                 result.stderr)
                boots = Path(root) / "boots"
                if fail in ("projects", "projects-end"):
                    self.assertFalse(boots.exists())
                else:
                    expected = ["projects"] if fail == "boot-projects" else ["projects", "projects-end"]
                    self.assertEqual(boots.read_text().splitlines(), expected)

    def test_the_image_sbom_runs_on_the_product_image_and_stays_private(self):
        """R03 item 3 and A-R6: the product image gets an SBOM; only its digest is published."""
        steps = self.workflows[".github/workflows/native-window-session.yml"]["jobs"]["normal-and-package"]["steps"]
        names = [step.get("name", "") for step in steps]
        sbom = steps[names.index("Per-image SBOM of the product image (R03 item 3)")]
        self.assertGreater(names.index(sbom["name"]),
                           names.index("Release-image gate R-1, R-2 and R-4 on the product ESP"))
        self.assertEqual(sbom["if"], "${{ success() && matrix.scale == 1 }}")
        self.assertNotIn("continue-on-error", sbom)  # fail-closed in every event
        self.assertIn('--output "$sbom"', sbom["run"])
        self.assertIn('sbom="$RUNNER_TEMP/', sbom["run"])
        # A-R6: only the digest reaches the uploaded evidence, never the SBOM itself.
        self.assertNotIn("CI_EVIDENCE_DIR/image-sbom.cdx", sbom["run"])
        self.assertNotIn("upload", sbom["run"])

    def test_reproducibility_rebuilds_and_packages_the_product_image_on_both_runners(self):
        """R03: the packaged product image is built twice per runner and compared within and across runners."""
        workflow = self.workflows[".github/workflows/reproducibility.yml"]
        product_env = self.workflows[".github/workflows/native-window-session.yml"]["jobs"]["normal-and-package"]["env"]
        self.assertIn("'native-window-session-net'", product_env["NOS_WINDOW_NORMAL_FEATURE"])  # same profile as packaged
        for host in ("24-04", "26-04"):
            with self.subTest(host=host):
                steps = workflow["jobs"][f"build-ubuntu-{host}"]["steps"]
                names = [step.get("name", "") for step in steps]
                firmware = names.index("Pinned OVMF for the product package")
                self.assertEqual(steps[firmware]["uses"], "./.github/actions/setup-qemu")
                # The app builders run offline, so the locked dependencies are fetched first.
                self.assertEqual(steps[firmware + 1]["uses"], "./.github/actions/fetch-locked-deps")
                product = steps[firmware + 2]
                self.assertEqual(product["name"], "Two isolated product-image builds and packages")
                self.assertIn("repro-build.log", product["run"])  # a failed build keeps its log tail
                self.assertNotIn("continue-on-error", product)
                self.assertNotIn("if", product)
                self.assertIn("--kernel-feature native-window-session-net", product["run"])
                self.assertIn('--canonical-source "$GITHUB_WORKSPACE" --expected-source "$GITHUB_SHA"', product["run"])
                self.assertIn("tools/package_windows_qemu.py", product["run"])
                self.assertTrue(product["run"].rstrip().endswith(
                    'cmp "$RUNNER_TEMP/product-0.zip" "$RUNNER_TEMP/product-1.zip"'))
        compare = workflow["jobs"]["compare"]
        # #1262: merge-hold waits for both builds and the verdict. A failed build skips compare, and
        # merge-hold fails on both, because each is an expected gate.
        gates = ["build-ubuntu-24-04", "build-ubuntu-26-04", "compare"]
        self.assertEqual(as_needs(compare), gates[:2])
        self.assertEqual(compare["if"], below_gate_condition(gates[:2]))
        for name in ("ci-impact.toml", "ci-impact.candidate.toml"):
            with self.subTest(catalogue=name):
                catalogue = tomllib.loads((ROOT / ".github" / name).read_text(encoding="utf-8"))
                entry, = [entry for entry in catalogue["workflow"]
                          if entry["path"] == ".github/workflows/reproducibility.yml"]
                self.assertEqual([job["id"] for job in entry["job"]
                                  if job["class"] == "rwa" and job["input_sets"] == ["native"]], gates)
        run = next(step["run"] for step in compare["steps"] if step.get("name") == "Compare builds across runners")
        for host in ("24-04", "26-04"):
            label = "ubuntu-" + host.replace("-", ".")
            self.assertIn(f"{label}=build/reproducibility-ubuntu-{host}/product-report.json", run)
            for index in (0, 1):
                self.assertIn(f"--package {label}=build/reproducibility-ubuntu-{host}/package-{index}.json", run)
        self.assertTrue(run.rstrip().endswith('exit "$status"'))  # both comparisons are written, either fails
        # A pull request that changes a local action or packaging import of these jobs must run this check.
        paths = workflow["on"]["pull_request"]["paths"]
        actions = {step["uses"][2:] for job in workflow["jobs"].values() for step in job["steps"]
                   if step.get("uses", "").startswith("./.github/actions/")}
        self.assertTrue(actions)
        for action in sorted(actions):
            self.assertIn(f"{action}/**", paths)
        for tool in ("tools/volume_disk.py", "tools/build_users.py", "tools/common.py"):
            self.assertIn(tool, paths)

    def test_release_image_gate_blocks_the_product_esp_outside_pull_requests(self):
        """A-GATE (owner, 17 Dec 2026): R-1, R-2 and R-4 block the release image; pull requests only report."""
        job = self.workflows[".github/workflows/native-window-session.yml"]["jobs"]["normal-and-package"]
        names = [step.get("name", "") for step in job["steps"]]
        build = names.index("Build the normal window session after the host and read-only gates")
        gate = names.index("Release-image gate R-1, R-2 and R-4 on the product ESP")
        self.assertEqual(gate, build + 1)
        step = job["steps"][gate]
        self.assertEqual(step["if"], "${{ success() && matrix.scale == 1 }}")
        self.assertNotIn("continue-on-error", step)
        self.assertNotIn("shell", step)  # the job default (bash: -e -o pipefail) keeps the tee pipe failing
        self.assertEqual(step["run"], (
            "enforce=()\n"
            'if [ "$GITHUB_EVENT_NAME" != pull_request ]; then enforce=(--enforce); fi\n'
            'python3 -B tools/release_image_gate.py --esp "$NOS_BUILD_DIR/esp" "${enforce[@]}"'
            ' | tee "$CI_EVIDENCE_DIR/release-image-gate.md"\n'))
        self.assertEqual(self.workflows[".github/workflows/native-window-session.yml"]["defaults"],
                         {"run": {"shell": "bash"}})
        self.assertEqual(job["env"]["NOS_WINDOW_NORMAL_FEATURE"],
                         "${{ matrix.scale == 2 && 'native-window-session-hidpi' || 'native-window-session-net' }}")

    def test_release_package_gate_checks_the_uploaded_zip_before_cold_reopen(self):
        job = self.workflows[".github/workflows/native-window-session.yml"]["jobs"]["normal-and-package"]
        names = [step.get("name", "") for step in job["steps"]]
        index = names.index("Package the reviewable Windows QEMU bundle")
        step = job["steps"][index]
        self.assertEqual(step["if"], "${{ success() && matrix.scale == 1 }}")
        self.assertNotIn("continue-on-error", step)
        self.assertNotIn("shell", step)
        self.assertTrue(step["run"].endswith((
            'enforce=()\n'
            'if [ "$GITHUB_EVENT_NAME" != pull_request ]; then enforce=(--enforce); fi\n'
            'python3 -B tools/release_image_gate.py --package "$CI_EVIDENCE_DIR/BaryonOS-Venstersessie-Windows-QEMU.zip" '
            '"${enforce[@]}" | tee "$CI_EVIDENCE_DIR/release-package-gate.md"\n')))

    def test_window_matrix_requires_package_only_for_scale_one(self):
        """Scale two must retain evidence without requiring or colliding on a scale-one bundle."""
        workflow = self.workflows[".github/workflows/native-window-session.yml"]
        job = workflow["jobs"]["normal-and-package"]
        preserve, = (
            step for step in job["steps"]
            if step.get("uses") == "./.github/actions/preserve-evidence"
            and step.get("with", {}).get("package-path")
        )
        inputs = preserve["with"]
        self.assertEqual(
            inputs["package-path"],
            "${{ matrix.scale == 1 && "
            "'build/window-session-ci/evidence/BaryonOS-Venstersessie-Windows-QEMU.zip' || '' }}",
        )
        self.assertIn("${{ matrix.scale }}", inputs["name"])

        package = next(
            step for step in job["steps"]
            if step.get("name") == "Package the reviewable Windows QEMU bundle"
        )
        self.assertIn("matrix.scale == 1", package["if"])

    def test_materiaal_measurement_is_opt_in_without_weaker_native_bounds(self):
        """A selected PR head can run the real gate without enabling it globally."""
        workflow = self.workflows[".github/workflows/materiaal-probe.yml"]
        self.assertEqual(set(workflow["on"]), {"workflow_dispatch", "pull_request"})
        self.assertEqual(workflow["on"]["pull_request"], {
            "branches": ["main"],
            "types": ["opened", "reopened", "synchronize", "labeled", "ready_for_review"],
        })
        self.assertEqual(workflow["on"]["workflow_dispatch"]["inputs"]["full_evidence"]["default"],
                         "false")
        self.assertEqual(workflow["permissions"], {"contents": "read"})
        self.assertEqual(set(workflow["jobs"]), {"materiaal-probe"})
        job = workflow["jobs"]["materiaal-probe"]
        # Pin the guard as configuration; actionlint checks GitHub expression syntax.
        # This test does not emulate GitHub's event delivery or expression engine.
        self.assertEqual(" ".join(job["if"].split()),
                         "${{ github.event_name == 'workflow_dispatch' || "
                         "contains(github.event.pull_request.labels.*.name, 'acceptance-materiaal-probe') }}")
        self.assertEqual(int(job["timeout-minutes"]), 40)
        self.assertNotIn("continue-on-error", job)
        for step in job["steps"]:
            self.assertNotIn("continue-on-error", step)
        native, = [step for step in job["steps"]
                   if step.get("name") == "Actual QMP keys, mouse and exact pixels for the Materiaal chain"]
        self.assertNotIn("if", native)
        self.assertEqual(int(native["timeout-minutes"]), 10)
        self.assertIn("--case normal", native["run"])
        self.assertIn("--timeout 240", native["run"])
        self.assertNotIn("||", native["run"])
        preserve, = [step for step in job["steps"]
                     if step.get("uses") == "./.github/actions/preserve-evidence"]
        self.assertEqual(preserve["with"]["full-evidence"],
                         "${{ github.event_name == 'workflow_dispatch' && inputs.full_evidence }}")

    def test_pr_lifecycle_runs_once_without_skipping_drafts(self):
        """Automatic gates test drafts; explicit measurement has its own lifecycle."""
        for path, workflow in self.workflows.items():
            if "pull_request" not in workflow["on"]:
                continue
            trigger = workflow["on"]["pull_request"] or {}
            types = trigger.get("types", ["opened", "synchronize", "reopened"])
            with self.subTest(path=path):
                self.assertLessEqual({"opened", "synchronize", "reopened"}, set(types))
                if path == ".github/workflows/materiaal-probe.yml":
                    # The opt-in measurement is separately guarded above; ready
                    # is an explicit opportunity to measure a selected final head.
                    self.assertIn("ready_for_review", types)
                else:
                    self.assertNotIn("ready_for_review", types)
                for job in workflow["jobs"].values():
                    self.assertNotIn("draft", job.get("if", ""))

    def test_deduplication_keeps_host_and_scalar_component_coverage(self):
        """Dedicated gates retain existing and new standalone component coverage."""
        # Phase 4 (#494): the leaves matrix comes from the catalogue through the select job.
        catalogue = tomllib.loads((ROOT / ".github/ci-impact.toml").read_text(encoding="utf-8"))
        leaves = next(wf for wf in catalogue["workflow"] if wf["path"] == ".github/workflows/component-leaves.yml")
        matrix = [variant["matrix"] for job in leaves["job"] if job["id"] == "component-quality"
                  for variant in job["variant"]]
        components = [entry["component"] for entry in matrix]
        self.assertEqual(sorted(c for c in set(components) if components.count(c) > 1), [],
                         "duplicate component-leaves entries")
        # A combined job still owes every original manifest with its feature set.
        for group, members in LEAF_GROUPS.items():
            entry, = [item for item in matrix if item["component"] == group]
            self.assertEqual(entry["manifest"].split(), [path for _, path, _ in members])
            self.assertEqual(entry.get("scalar", entry["manifest"]), entry["manifest"])
            self.assertEqual(entry["toolchain"], "1.101.0")
            for component, _, features in members:
                self.assertEqual(entry.get("features", ""), features)
                components.append(component)
        self.assertEqual(sorted(REQUIRED_LEAF_COMPONENTS - set(components)), [],
                         "recorded component-leaves entries are missing")
        self.assertTrue({"artifact-store", "materiaal-ui"}.isdisjoint(
            entry["component"] for entry in matrix
        ))
        for filename, job_id, component in [
            ("artifact-store-quality.yml", "artifact-store-core", "artifact-store-core"),
            ("native-display-input.yml", "native-display-input", "ui/native/Cargo.toml"),
            ("native-display-input.yml", "native-display-input", "sdk/examples/settings-volume/Cargo.toml"),
            ("native-display-input.yml", "native-display-input", "sdk/examples/search-volume/Cargo.toml"),
        ]:
            job = self.workflows[f".github/workflows/{filename}"]["jobs"][job_id]
            relevant = [step for step in job["steps"] if component in step.get("run", "")]
            commands = "\n".join(step["run"] for step in relevant)
            with self.subTest(component=component):
                for operation in ("test", "clippy", "fmt"):
                    self.assertRegex(commands, rf"\bcargo\b[^\n]*\b{operation}\b")
                scalar = [step for step in relevant if re.search(
                    r"\bcargo\b[^\n]*\bbuild\b", step["run"],
                ) and "x86_64-unknown-none" in step["run"]]
                self.assertTrue(scalar, "missing freestanding component build")
                for step in scalar:
                    flags = {**job.get("env", {}), **step.get("env", {})}.get("RUSTFLAGS", "")
                    if filename == "artifact-store-quality.yml":
                        args = shlex.split(step["run"])
                        extra = tomllib.loads(args[args.index("--config") + 1])
                        target = "x86_64-unknown-none"
                        base = tomllib.loads((ROOT / ".cargo/config.toml").read_text())
                        flags = " ".join(base["target"][target]["rustflags"] +
                                         extra["target"][target]["rustflags"])
                    self.assertIn("no-redzone=yes", flags)
                    self.assertIn("-sse2", flags)
                    self.assertIn("-avx2", flags)

    def test_settings_and_search_oracles_run_in_display_gate(self):
        """Standalone adapters need independent oracle checks beside Rust coverage."""
        job = self.workflows[".github/workflows/native-display-input.yml"]["jobs"][
            "native-display-input"
        ]
        commands = "\n".join(step.get("run", "") for step in job["steps"])
        for module in ("tests.test_settings_oracle", "tests.test_search_oracle",
                       "tools.tests.test_run_search"):
            with self.subTest(module=module):
                self.assertRegex(commands, rf"python3 -B -m unittest[^\n]*\b{re.escape(module)}\b")

    def test_settings_native_gate_and_search_compile_keep_separate_evidence(self):
        """Settings has a six-boot gate; search case 37 boots natively from its own build."""
        job = self.workflows[".github/workflows/native-display-input.yml"]["jobs"][
            "native-display-input"
        ]
        commands = "\n".join(step.get("run", "") for step in job["steps"])
        self.assertIn("for case in settings settings-recover", commands)
        self.assertIn('tools/build.py --kernel-feature "test-volume-$case"', commands)
        self.assertIn('tools/run_settings.py', commands)
        self.assertIn('--settings-build "$NOS_BUILD_DIR/settings"', commands)
        self.assertIn('--recover-build "$NOS_BUILD_DIR/settings-recover"', commands)
        self.assertIn('"--bin", "search-app"', commands)
        self.assertIn('"--target", "x86_64-unknown-none"', commands)
        self.assertIn('sdk/examples/volume-docs/linker.ld', commands)
        self.assertIn('NOS_BUILD_DIR="$NOS_BUILD_DIR/search" python3 -B -u tools/build.py --kernel-feature test-volume-search', commands)
        self.assertIn('tools/run_search.py --build "$NOS_BUILD_DIR/search"', commands)
        self.assertIn('logs/search-native.txt', commands)

    def test_readonly_window_profile_has_a_separate_compile_only_step(self):
        """The new cfg path compiles without claiming a service-refusal run."""
        job = self.workflows[".github/workflows/native-window-session.yml"]["jobs"][
            "readonly-compile"
        ]
        step = next(step for step in job["steps"]
                    if "--kernel-feature test-window-session-readonly" in step.get("run", ""))
        self.assertNotIn("if", step)
        self.assertIn("readonly-compile", job["env"]["NOS_BUILD_DIR"])
        self.assertIn("readonly-compile", job["env"]["NOS_TARGET_DIR"])
        self.assertNotIn("run_window_session.py", step["run"])

    def test_artifact_build_preserves_target_rustflags(self):
        """Scalar CI additions must merge with the mandatory target contract."""
        workflow = self.workflows[".github/workflows/artifact-store-quality.yml"]
        job = workflow["jobs"]["artifact-store-core"]
        step = next(s for s in job["steps"] if s.get("name") == "Freestanding library build")
        for scope in (workflow, job, step):
            env = scope.get("env", {})
            for key in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS",
                        "CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS"):
                self.assertNotIn(key, env)
        args = shlex.split(step["run"])
        self.assertEqual(args[:3], ["cargo", "+1.101.0", "build"])
        self.assertEqual(args.count("--config"), 1)
        additions = tomllib.loads(args[args.index("--config") + 1])
        self.assertEqual(additions, {"target": {"x86_64-unknown-none": {
            "rustflags": ["-C", "target-feature=-sse,-sse2,-sse3,-ssse3,-sse4.1,-sse4.2,-avx,-avx2"],
        }}})

    def test_short_shallow_checkouts_detect_trickling_transfers(self):
        """#494: one byte per second allowed a fetch to consume an entire 15-minute job."""
        for workflow, job in (("component-leaves", "component-quality"), ("component-leaves", "nvme-qemu"),
                              ("native-rtc", "native-rtc"), ("native-power", "native-power"),
                              ("artifact-store-quality", "artifact-store-core"), ("nas-core", "nas-workspace")):
            with self.subTest(job=job):
                steps = self.workflows[f".github/workflows/{workflow}.yml"]["jobs"][job]["steps"]
                checkout, = (s for s in steps if s.get("uses", "").startswith("actions/checkout@"))
                self.assertEqual(checkout["with"], {"persist-credentials": "false"})
                self.assertEqual(checkout["env"]["GIT_HTTP_LOW_SPEED_LIMIT"], "262144")
                self.assertEqual(checkout["env"]["GIT_HTTP_LOW_SPEED_TIME"], "120")
                self.assertEqual(checkout.get("continue-on-error", "false"), "false")

    def test_artifact_component_filter_includes_shared_build_inputs(self):
        """The dedicated gate replaces its broad matrix entry for shared changes too."""
        workflow = self.workflows[".github/workflows/artifact-store-quality.yml"]
        self.assertLessEqual({
            "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/**",
            ".github/actions/**", "crates/artifact-store-core/**",
        }, set(workflow["on"]["pull_request"]["paths"]))
        self.assertEqual(workflow["on"]["push"], {"branches": ["main"], "paths-ignore": METADATA_PATHS_IGNORE})

    def test_task_grant_volume_cases_run_in_their_own_gate(self):
        """A03-T2c-2 and slice K: the three volume cases run isolated in one rwa nas-core job, never in ci.yml."""
        job = self.workflows[".github/workflows/nas-core.yml"]["jobs"]["task-grant-volume"]
        self.assertEqual(job["name"], "task-grant-volume")
        self.assertEqual(job["timeout-minutes"], "20")
        # Only the merge-group gate's wiring (PR B, MergeGroupGateTests); no other condition or dependency.
        self.assertEqual((job["needs"], job["if"]), (GATE_JOB, "${{ " + GATE_RUNS + " }}"))
        for key in ("continue-on-error", "strategy"):
            self.assertNotIn(key, job)
        runs = "\n".join(step.get("run", "") for step in job["steps"])
        for feature, case in (("native-task-grant-volume", "volume"),
                              ("test-task-grant-volume-denied", "volume-denied"),
                              ("test-task-grant-volume-session-observe", "volume-session-observe"),
                              ("test-task-grant-volume-ask-unowned", "volume-ask-unowned"),
                              ("test-task-grant-volume-helper-same-session", "volume-helper-same-session")):
            with self.subTest(case=case):
                step, = [step for step in job["steps"] if f"--case {case}\n" in step.get("run", "")]
                build_dir = f'NOS_BUILD_DIR="$PWD/build/ci-task-grant-{case}"'
                self.assertEqual(step["run"].count(build_dir), 2)
                self.assertLess(step["run"].index(f"tools/build.py --kernel-feature {feature}\n"),
                                step["run"].index(f"tools/run_task_grant.py --case {case}\n"))
        self.assertIn("git diff --exit-code", runs)
        self.assertIn('test -z "$(git status --porcelain)"', runs)
        self.assertNotIn("task-grant-volume", json.dumps(self.workflows[".github/workflows/ci.yml"]))
        catalogue = tomllib.loads((ROOT / ".github/ci-impact.toml").read_text(encoding="utf-8"))
        nas, = [entry for entry in catalogue["workflow"] if entry["path"] == ".github/workflows/nas-core.yml"]
        row, = [row for row in nas["job"] if row["id"] == "task-grant-volume"]
        preserve, = [step for step in job["steps"] if step.get("uses") == "./.github/actions/preserve-evidence"]
        self.assertEqual((row["class"], row["input_sets"], row["evidence"]),
                         ("rwa", ["native"], [preserve["with"]["name"]]))

    def test_task_grant_broker_cases_run_in_qemu_smoke(self):
        """A03: the normal, denied and client-fault broker cases each build their own profile and keep evidence."""
        job = self.workflows[".github/workflows/ci.yml"]["jobs"]["qemu-smoke"]
        preserve, = [step for step in job["steps"] if step.get("uses") == "./.github/actions/preserve-evidence"]
        for feature, case in (("native-task-grant", "normal"), ("test-task-grant-denied", "denied"),
                              ("test-task-grant-fault", "fault")):
            with self.subTest(case=case):
                step, = [step for step in job["steps"] if f"run_task_grant.py --case {case}\n" in step.get("run", "")]
                self.assertEqual(step["run"].count(f'NOS_BUILD_DIR="$PWD/build/ci-task-grant-{case}"'), 2)
                self.assertLess(step["run"].index(f"tools/build.py --kernel-feature {feature}\n"),
                                step["run"].index(f"tools/run_task_grant.py --case {case}\n"))
                self.assertIn(f"build/ci-task-grant-{case}/native-task-grant-{case}.json",
                              preserve["with"]["path"])

    def test_orbital_release_input_check_runs_on_both_product_images(self):
        """ADR-ORBITAL-V2-DESIGN-INTEGRITY: the release-input check follows the SBOM on every normal leg."""
        job = self.workflows[".github/workflows/native-window-session.yml"]["jobs"]["normal-and-package"]
        names = [step.get("name", "") for step in job["steps"]]
        check = job["steps"][names.index("Orbital release-input check of the product image")]
        self.assertEqual(names.index(check["name"]), names.index("Per-image SBOM of the product image (R03 item 3)") + 1)
        self.assertEqual(check["if"], "${{ success() }}")  # both scales, not only the SBOM leg
        self.assertNotIn("continue-on-error", check)
        self.assertIn('--release-manifest "$NOS_BUILD_DIR/manifest.json" --target-dir "$NOS_TARGET_DIR"', check["run"])
        # The tool refuses any profile it does not know as a product image; keep both lists equal.
        spec = importlib.util.spec_from_file_location("check_orbital_integrity", ROOT / "tools/check_orbital_integrity.py")
        gate = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(gate)
        features = set(re.findall(r"'(native-window-session-[a-z]+)'", job["env"]["NOS_WINDOW_NORMAL_FEATURE"]))
        self.assertEqual(features, set(gate.RELEASE_PROFILES))


class QemuScope(unittest.TestCase):
    """An isolated Git fixture is not native QEMU evidence."""

    def test_only_regular_documentation_on_an_exact_pr_merge_can_defer(self):
        workflow = Path(__file__).resolve().parents[1] / ".github/workflows/ci.yml"
        job = yaml.safe_load(workflow.read_text(encoding="utf-8"))["jobs"]["qemu-smoke"]
        checkout, scope, *native = job["steps"]
        self.assertNotIn("if", job)
        self.assertEqual(checkout["with"]["fetch-depth"], "${{ github.event_name == 'pull_request' && '2' || '1' }}")
        self.assertEqual(scope["if"], "github.event_name == 'pull_request' && github.event.pull_request.base.ref == 'main'")
        self.assertEqual(scope["env"], {"BASE": "${{ github.event.pull_request.base.sha }}",
                                        "TIP": "${{ github.event.pull_request.head.sha }}"})
        evidence = native.pop()
        self.assertEqual(evidence["name"], "Preserve compact QEMU diagnostics")
        self.assertEqual(evidence["if"], "${{ always() }}")
        self.assertEqual(evidence["with"]["if-no-files-found"], "warn")
        for step in native:
            self.assertIn("steps.scope.outputs.docs != 'true'", step["if"])
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(os.environ, GIT_AUTHOR_NAME="Fixture", GIT_COMMITTER_NAME="Fixture",
                       GIT_AUTHOR_EMAIL="test@example.invalid", GIT_COMMITTER_EMAIL="test@example.invalid",
                       GITHUB_OUTPUT=str(root / "output"), GITHUB_STEP_SUMMARY=str(root / "summary"))
            for key in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"):
                env.pop(key, None)

            def git(*args):
                return subprocess.check_output(["git", *args], cwd=root, env=env, text=True).strip()

            git("init", "-q")
            (root / "kernel").mkdir()
            (root / "kernel/a.rs").write_text("data")
            git("add", "kernel")
            base = git("commit-tree", git("write-tree"), "-m", "base")
            for case in ("page", "prose", "assessment", "mixed", "rename", "symlink", "empty",
                         "wrong-base", "wrong-tip", "wrong-merge", "unknown", "executable"):
                with self.subTest(case=case):
                    git("reset", "-q", "--hard", base)
                    path = root / {"prose": "docs/guide.md", "assessment": "docs/progress/assessments/x.json",
                                   "unknown": "docs/pages/new.rs"}.get(case, "docs/pages/index.html")
                    path.parent.mkdir(parents=True, exist_ok=True)
                    if case == "symlink":
                        path.symlink_to("../../kernel/a.rs")
                    elif case == "rename":
                        (root / "kernel/a.rs").rename(path)
                    elif case != "empty":
                        path.write_text("test")
                    if case == "executable":
                        path.chmod(0o755)
                    if case == "mixed":
                        (root / "kernel/a.rs").write_text("other")
                    git("add", "docs", "kernel")
                    tree = git("write-tree")
                    tip = git("commit-tree", tree, "-p", base, "-m", "tip")
                    merge = git("commit-tree", tree, "-p", base, "-p", tip, "-m", "merge")
                    git("reset", "-q", "--hard", merge)
                    env.update(BASE=base, TIP=tip, GITHUB_SHA=merge)
                    if case.startswith("wrong-"):
                        env[{"wrong-base": "BASE", "wrong-tip": "TIP", "wrong-merge": "GITHUB_SHA"}[case]] = "0" * 40
                    output = root / "output"
                    output.write_text("")
                    subprocess.run(["bash", "-eo", "pipefail", "-c", scope["run"]], env=env, cwd=root, check=True)
                    self.assertEqual(output.read_text(), "docs=true\n" if case in {"page", "prose", "assessment"} else "")


class SessionPrincipalGateTests(unittest.TestCase):
    """A03 session principal (K, #687): the native fixture builds its own profile in qemu-smoke and keeps evidence."""

    def test_session_principal_fixture_runs_in_qemu_smoke(self):
        job = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8"))["jobs"]["qemu-smoke"]
        preserve, = [step for step in job["steps"] if step.get("uses") == "./.github/actions/preserve-evidence"]
        step, = [step for step in job["steps"] if "run_session_principal.py --case normal\n" in step.get("run", "")]
        self.assertEqual(step["run"].count('NOS_BUILD_DIR="$PWD/build/ci-session-principal-normal"'), 2)
        self.assertLess(step["run"].index("tools/build.py --kernel-feature test-session-principal\n"),
                        step["run"].index("tools/run_session_principal.py --case normal\n"))
        self.assertNotIn("continue-on-error", step)
        self.assertIn("build/ci-session-principal-normal/session-principal-normal.json", preserve["with"]["path"])


class MilestoneAcceptanceLegTests(unittest.TestCase):
    """CI-PCOV (#494, #1209): each accepted criterion's original gate driver keeps its own leg."""

    def test_each_leg_runs_its_unchanged_driver(self):
        job = yaml.safe_load((ROOT / ".github/workflows/milestone-acceptance.yml").read_text(
            encoding="utf-8"))["jobs"]["milestone-acceptance"]
        self.assertEqual(job["strategy"]["matrix"]["gate"],
                         ["kernel", "device", "journal", "catalog", "isolation", "writable"])
        self.assertFalse(job["strategy"]["fail-fast"])
        driver, args = job["env"]["GATE_DRIVER"], job["env"]["GATE_ARGS"]
        for gate, script in (("kernel", "tools/test.py"), ("device", "tools/test_m5.py"),
                             ("journal", "tools/test_m6b.py"), ("isolation", "tools/test_milestones.py"),
                             ("writable", "tools/test_m6.py")):
            self.assertIn(f"matrix.gate == '{gate}' && '{script}'", driver)
        self.assertTrue(driver.endswith("|| 'tools/test_m6c.py' }}"))
        # --through=m4 runs the M2, M3 and M4 suites in order: K02-K04.
        self.assertEqual(args, "${{ matrix.gate == 'isolation' && '--through=m4' || '' }}")
        step, = [step for step in job["steps"] if '"$GATE_DRIVER"' in step.get("run", "")]
        self.assertIn('"$GATE_DRIVER" ${GATE_ARGS:+"$GATE_ARGS"} 2>&1 | tee', step["run"])
        self.assertNotIn("continue-on-error", step)


WINDOW_WORKFLOW = ".github/workflows/native-window-session.yml"
KVM_TWIN_JOB = "native-window-session-kvm"
# Every report assertion of the native window gates (CI-EVIDENCE, U02-U06),
# keyed by the run content that selects its own step. Parallel legs may move
# steps between jobs but must not drop or exchange an assertion.
WINDOW_STEP_ASSERTS = {
    "gate_timeout=1800": {
        'assert report["passed"] is True and report["native_gate"] is True',
        'assert report["clipboard_requested"] is True and report["clipboard_gate"] is True',
        'assert report["workspace_requested"] is True and report["workspace_gate"] is True',
        'assert report["document_tools_gate"] is True',
        'assert report["document_menu_gate"] is True',
        'assert report["pointer_leave_gate"] is True',
        'assert report["app_high_contrast_gate"] is True',
        'assert report["window_states_gate"] is True',
        'assert report["keyboard_window_move_gate"] is True',
        'assert report["notification_panel_gate"] is True',
        'assert report["trusted_lock_gate"] is True',
        'assert report["locked_f7_gate"] is True',
        'assert report["smoke_only"] is False and report["raw_qemu_exit"] == 33',
        'assert report["kernel_feature"] == os.environ["NOS_WINDOW_PROBE_FEATURE"]',
        'assert report["scale"] == int(os.environ["NOS_WINDOW_SCALE"])',
        'assert report["native_scale200_gate"] is (report["scale"] == 2)',
    },
    "library-write.txt": {
        'assert report["passed"] is True and report["library_gate"] is True',
        'assert report["library_cold"] is False and report["native_gate"] is False',
        'assert report["raw_qemu_exit"] == 33 and len(report["phases"]) == 12',
    },
    "--library-cold-parent": {
        'assert report["passed"] is True and report["library_gate"] is True',
        'assert report["library_cold"] is True and report["native_gate"] is False',
        'assert report["raw_qemu_exit"] == 33 and len(report["phases"]) == 6',
        'assert report["volume_sha256"] == report["library_parent"]["volume_sha256"]',
    },
    "--readonly --readonly-parent": {
        'assert report["passed"] is True and report["readonly_gate"] is True',
        'assert report["library_gate"] is False and report["native_gate"] is False',
        'assert report["raw_qemu_exit"] == 33 and len(report["phases"]) == 9',
        'assert report["kernel_feature"] == "test-window-session-readonly"',
        'assert report["readonly_oracle"]["counters"]["WINDOW:VOLUME:REJECTED"] == 3',
        'assert report["readonly_parent"]["volume_sha256"] == write["volume_sha256"]',
        'assert report["volume_sha256"] == report["readonly_oracle"]["disk_sha256"] == write["volume_sha256"]',
        'assert cold["volume_sha256"] == write["volume_sha256"]',
    },
    "--readonly-mode": {
        'assert report["passed"] is True and report["readonly_gate"] is True',
        'assert report["readonly_mode_requested"] is True',
        'assert report["library_gate"] is False and report["native_gate"] is False',
        'assert report["raw_qemu_exit"] == 33 and len(report["phases"]) == 6',
        'assert report["kernel_feature"] == "test-window-session-readonly-mode"',
        'assert counters["WINDOW:VOLUME:REJECTED"] == 0, counters',
        'assert counters["WINDOW:BLOCK:READS"] > 0, counters',
        'assert report["readonly_parent"]["volume_sha256"] == write["volume_sha256"]',
        'assert report["volume_sha256"] == report["readonly_oracle"]["disk_sha256"] == write["volume_sha256"]',
        'assert set(digests.values()) == {write["volume_sha256"]}, digests',
    },
    "--leaf-loss": {
        'assert report["passed"] is True and report["native_gate"] is True',
        'assert report["leaf_loss_requested"] is True and report["leaf_loss_gate"] is True',
        'assert report["clipboard_requested"] is True and report["workspace_requested"] is True',
        'assert report["trusted_lock_gate"] is True',
        'assert report["smoke_only"] is False and report["raw_qemu_exit"] == 33',
        'assert report["kernel_feature"] == os.environ["NOS_WINDOW_PROBE_FEATURE"]',
        'assert report["scale"] == 1',
    },
    "--session-route --timeout 1800": {
        'assert report["passed"] is True and report["session_route_requested"] is True',
        'assert report["session_route_gate"] is True and report["keyboard_only_task_gate"] is True',
        'assert report["raw_qemu_exit"] == 33',
        'assert report["kernel_feature"] == os.environ["NOS_WINDOW_PROBE_FEATURE"]',
    },
    "run_window_qsim.py --timeout 900": {
        'assert report["passed"] is True and report["raw_qemu_exit"] == 0',
        'assert report["kernel_feature"] == os.environ["NOS_WINDOW_PROBE_FEATURE"] == "native-window-session-qsim"',
        'assert len(report["observed"]) == 2',
    },
    "--switcher": {
        'assert report["passed"] is True and report["switcher_gate"] is True',
        'assert report["native_gate"] is False and report["scale"] == scale',
        'assert report["raw_qemu_exit"] == 33 and len(report["phases"]) == 18',
        'assert report["source_commit"] == os.environ["GITHUB_SHA"]',
    },
}
# Fail-closed rules, keyed like WINDOW_STEP_ASSERTS: the immutable proof
# locator and the full gate's volume digest record.
WINDOW_STEP_RULES = {
    "Unsafe or oversized native proof path": (
        "path.is_symlink() or path.parent.is_symlink()",
        'not re.fullmatch(r"window-(qsim-)?[0-9a-f]{32}", path.parent.name)',
        "not path.resolve().is_relative_to(root)",
        "path.stat().st_size > 4 * 1024 * 1024",
        'bound = report.get("source_commit") == os.environ["GITHUB_SHA"]',
        'bound = (source["source_commit"] == os.environ["GITHUB_SHA"]',
        'and report.get("source_sha256") == manifest["source_sha256"] == source["source_sha256"])',
        "if not bound or",
        'Path(report["run_directory"]).resolve() != path.parent.resolve()',
        "if len(matches) > 1:",
        'if missing and os.environ["CI_JOB_STATUS"] == "success":',
        'directory = (leg + "-" + expected_mode.removeprefix("library-")',
        'if report.get("readonly_requested") is True:',
        'if report.get("readonly_mode_requested") is True:',
        'if report.get("leaf_loss_requested") is True:',
        '"leaf-loss": {"primary": (1, "leaf-loss")}',
        '"qsim": {"primary": (1, "qsim")}',
    ),
    "gate_timeout=1800": ('volume.relative_to(Path.cwd()).as_posix()',),
}


class CrateNoticeGateTests(unittest.TestCase):
    """The package's crate notices are checked against the real link sets before packaging."""

    def test_the_check_runs_before_packaging_and_can_fail_it(self):
        workflow = yaml.safe_load((ROOT / ".github/workflows/windows-qemu-test-version.yml").read_text())
        (job,) = workflow["jobs"].values()
        names = [step.get("name") for step in job["steps"]]
        check = names.index("Crate notices cover every linked third-party crate")
        self.assertLess(check, names.index("Package the Windows QEMU test version"))
        step = job["steps"][check]
        self.assertNotIn("continue-on-error", step)
        self.assertNotIn("if", step)
        self.assertIn('cargo +1.101.0 fetch --locked --manifest-path "sdk/examples/$package/Cargo.toml"', step["run"])
        self.assertTrue(step["run"].rstrip().endswith("python3 -B tools/crate_notices.py"))
        tests = job["steps"][names.index("Packager and preview verifier host tests")]["run"]
        self.assertIn("tools.tests.test_crate_notices", tests)


def window_step_problems(jobs):
    """List assertions or rules missing from the single step that owns them."""
    problems = []
    for needle, required in list(WINDOW_STEP_ASSERTS.items()) + list(WINDOW_STEP_RULES.items()):
        # The required KVM twin repeats the native-scale2 invocation on purpose; the TCG contract
        # stays owned by exactly one step of the acceptance jobs.
        found = [step for job_id, job in jobs.items() if job_id != KVM_TWIN_JOB
                 for step in job["steps"] if needle in step.get("run", "")]
        if len(found) != 1:
            problems.append(f"{needle}: {len(found)} owning steps")
            continue
        run = found[0]["run"]
        lines = {line.strip() for line in run.splitlines()}
        for item in required:
            if (item not in lines) if item.startswith("assert ") else (item not in run):
                problems.append(f"{needle}: {item}")
    return problems


WINDOW_PROOF_NAMES = {
    "native-window-scale-1-proof", "native-window-scale-2-proof",
    "native-window-library-write-proof", "native-window-library-cold-proof",
    "native-window-library-readonly-proof", "native-window-library-readonly-mode-proof",
    "native-window-switcher-scale1-proof", "native-window-switcher-scale2-proof",
    "native-window-leaf-loss-proof", "native-window-qsim-proof",
    "native-window-session-route-proof",
}
ROMS = {"--bios-rom", "--vga-rom", "--timeout"}
# Harness flag sets per mode (U02-U06 window gates).
WINDOW_INVOCATIONS = {
    frozenset({"--smoke-only", "--foreign-disk"} | ROMS),
    frozenset({"--smoke-only", "--foreign-disk", "--foreign-marked"} | ROMS),
    frozenset({"--session-route"} | ROMS),
    frozenset({"--clipboard", "--workspace", "--scale"} | ROMS),
    frozenset({"--library"} | ROMS),
    frozenset({"--library", "--library-cold-parent"} | ROMS),
    frozenset({"--readonly", "--readonly-parent"} | ROMS),
    frozenset({"--readonly", "--readonly-mode", "--readonly-parent"} | ROMS),
    frozenset({"--switcher", "--scale"} | ROMS),
    frozenset({"--clipboard", "--workspace", "--leaf-loss", "--scale"} | ROMS),
}
# leg: (mode, scale, probe feature, primary proof artifact, harness seconds).
WINDOW_LEGS = {
    "native-scale1": ("native", "1", "native-window-session-probe", "native-window-scale-1-proof", 1800),
    "native-scale2": ("native", "2", "native-window-session-hidpi-probe", "native-window-scale-2-proof", 2700),
    "library": ("library", "1", "native-window-session-probe", "native-window-library-write-proof", 3 * 900),
    "switcher-scale1": ("switcher", "1", "native-window-session-probe", "native-window-switcher-scale1-proof", 1800),
    "switcher-scale2": ("switcher", "2", "native-window-session-hidpi-probe", "native-window-switcher-scale2-proof", 1800),
    "leaf-loss": ("leaf-loss", "1", "native-window-session-probe", "native-window-leaf-loss-proof", 1800 + 6 * 90),
    "qsim": ("qsim", "1", "native-window-session-qsim", "native-window-qsim-proof", max(900, 180)),
    "session-route": ("session-route", "1", "native-session-route", "native-window-session-route-proof", 1800),
}
# Setup, locked fetch, probe build and evidence took about two minutes on run
# 45424451804, and fixture generation runs cargo tests (timeout 180 s each) before
# the harness deadline starts; 15 minutes is the smallest accepted allowance.
WINDOW_SETUP_MINUTES = 15


def matrix_combinations(job):
    """Expand a job's static matrix (include-only or list product) into combinations."""
    matrix = job.get("strategy", {}).get("matrix")
    if not matrix:
        return [{}]
    if set(matrix) == {"include"}:
        return [dict(entry) for entry in matrix["include"]]
    combinations = [{}]
    for key, values in matrix.items():
        combinations = [dict(combo, **{key: value}) for combo in combinations for value in values]
    return combinations


def render_matrix(text, combination):
    """Replace plain `${{ matrix.key }}` references with one combination's values."""
    return re.sub(r"\$\{\{ matrix\.(\w+) \}\}", lambda match: combination[match.group(1)], text)


# PR B of ADR-CI-MERGE-GROUP-SELECT-20261126: the merge-group gate and the two forms below it.
GATE_JOB = "merge-group-gate"
SELECTOR_PATHS = (
    "/.github/actions/\n"
    "/.github/workflows/\n"
    "/.github/ci-impact.toml\n"
    "/tools/ci_impact.py\n"
    "/tools/merge_hold.py\n"
    "/tools/main_repeat.py\n"
    "/tools/merge_hold_recheck.py\n"
    "Cargo.toml\n"
)
GATE_CONDITION = "${{ github.event_name == 'merge_group' || github.event_name == 'push' }}"
GATE_RUNS = ("!cancelled() && (needs.merge-group-gate.result != 'success' "
             "|| needs.merge-group-gate.outputs.run != 'false')")
GATE_ACTION = ".github/actions/merge-group-gate/action.yml"


def below_gate_condition(needs):
    """The `if` of a job below a gated root: the success of each need, nothing implicit."""
    return "${{ " + " && ".join(["!cancelled()"] + [f"needs.{need}.result == 'success'" for need in needs]) + " }}"


def packaging_gate_problems(jobs):
    """Packaging runs beside the read-only gate, the host checks and the native legs (#494).

    It uses no output of them, and all of them block the merge themselves. Its `needs` and `if`
    are those of every other root below the merge-group gate, with no other override."""
    job = jobs["normal-and-package"]
    problems = [] if job.get("needs") == GATE_JOB else [f"needs: {job.get('needs')}"]
    if job.get("if") != "${{ " + GATE_RUNS + " }}":
        problems.append(f"job-level if: {job.get('if')}")
    return problems


FETCH_ACTION = ".github/actions/fetch-locked-deps/action.yml"
FETCH_MANIFESTS = {
    "sdk/Cargo.toml", "sdk/examples/materiaal/Cargo.toml", "sdk/examples/input-service/Cargo.toml",
    "sdk/examples/window-session/Cargo.toml", "sdk/examples/calculator/Cargo.toml",
    "ui/graphics/Cargo.toml", "ui/native/Cargo.toml", "ui/surface-protocol/Cargo.toml",
    # native-window-session-net (scale-1 leg, #1014) also needs the network-service closures.
    "sdk/examples/system/Cargo.toml", "sdk/examples/keyring/Cargo.toml",
    "sdk/examples/volume-docs/Cargo.toml", "services/network-service/protocol/Cargo.toml",
    "sdk/net-client/Cargo.toml", "sdk/examples/network-service/Cargo.toml",
    # The FR-L04 job user (build_qsim_job_user) builds offline from its own lockfile.
    "experiments/quantum/native/job/Cargo.toml",
    # The app profiles (build_materiaal image_viewer=True) add these three apps.
    "sdk/examples/image-viewer/Cargo.toml", "sdk/examples/table-editor/Cargo.toml",
    "sdk/examples/diagnostics-help/Cargo.toml",
}


class NativeWindowSessionLayoutTests(unittest.TestCase):
    """CI-EVIDENCE: parallel window legs keep every gate, proof and isolation rule."""

    @classmethod
    def setUpClass(cls):
        """Load the actual workflow once."""
        cls.text = (ROOT / WINDOW_WORKFLOW).read_text(encoding="utf-8")
        cls.workflow = yaml.load(cls.text, Loader=UniqueKeyLoader)
        cls.jobs = cls.workflow["jobs"]

    def work_jobs(self):
        """Every job but the merge-group gate, whose shape MergeGroupGateTests pins."""
        return {job_id: job for job_id, job in self.jobs.items() if job_id != GATE_JOB}

    def assert_gated_root(self, job):
        """A root job waits only for the merge-group gate, which never blocks it off merge_group."""
        self.assertEqual((job["needs"], job["if"]), (GATE_JOB, "${{ " + GATE_RUNS + " }}"))

    def runs(self, job=None):
        """Join the run scripts of one job, or of the whole workflow."""
        jobs = [self.jobs[job]] if job else self.jobs.values()
        return "\n".join(step.get("run", "") for item in jobs for step in item["steps"])

    def step(self, job, needle):
        """Return the single step whose run script contains the needle."""
        found = [step for step in self.jobs[job]["steps"] if needle in step.get("run", "")]
        self.assertEqual(len(found), 1, needle)
        return found[0]

    def test_the_pages_before_a_session_are_built_for_every_pull_request(self):
        """#1717: only this build sees app code in the program that asks for secrets; the nightly round comes too late."""
        step = self.step("native-window-session", "test-window-session-console")
        self.assertIn("matrix.mode == 'session-route'", step["if"])
        self.assertIn('NOS_BUILD_DIR="$NOS_BUILD_DIR/console" python3', step["run"])
        self.assertNotIn("continue-on-error", step)

    def test_every_report_assertion_and_locator_rule_stays_in_its_step(self):
        self.assertEqual(window_step_problems(self.jobs), [])

    def test_assertion_moved_between_steps_is_rejected(self):
        """Swapping the library write and cold phase counts must fail."""
        write = 'len(report["phases"]) == 12'
        six = 'len(report["phases"]) == 6'
        # Anchored on the cold step's own preceding line: other steps may also pin six phases.
        cold = ('assert report["library_cold"] is True and report["native_gate"] is False\n'
                '          assert report["raw_qemu_exit"] == 33 and ')
        self.assertEqual((self.text.count(write), self.text.count(cold + six)), (1, 1))
        swapped = (self.text.replace(write, "@@WRITE@@").replace(cold + six, cold + write)
                   .replace("@@WRITE@@", six))
        jobs = yaml.load(swapped, Loader=UniqueKeyLoader)["jobs"]
        problems = window_step_problems(jobs)
        self.assertIn("library-write.txt: assert report[\"raw_qemu_exit\"] == 33 and " + write, problems)
        self.assertIn("--library-cold-parent: assert report[\"raw_qemu_exit\"] == 33 and " + six, problems)

    def test_foreign_media_runs_on_the_existing_probe_before_leaf_loss(self):
        """#1209: every device head state and the marked control keep separate evidence."""
        job = "native-window-session"
        smoke = self.step(job, "--foreign-disk")
        leaf = self.step(job, "--leaf-loss")
        self.assertEqual(smoke["if"], leaf["if"])
        steps = self.jobs[job]["steps"]
        self.assertLess(steps.index(smoke), steps.index(leaf))
        run = smoke["run"]
        self.assertIn("for variant in gpt gpt-corrupt unknown unreadable unclaimed-btrfs", run)
        self.assertIn('--foreign-disk "$variant"', run)
        self.assertIn("--foreign-disk gpt --foreign-marked", run)
        self.assertEqual(run.count("--timeout 90"), 2)
        for label in ("$variant", "marked"):
            self.assertIn(f'"$CI_EVIDENCE_DIR/foreign-{label}.json"', run)

    def test_harness_flag_sets_are_unchanged(self):
        invocations = set()
        for segment in self.runs().replace("\\\n", " ").split("tools/run_window_session.py")[1:]:
            command = segment.split("2>&1", 1)[0]
            invocations.add(frozenset(token for token in shlex.split(command) if token.startswith("--")))
        self.assertEqual(invocations, WINDOW_INVOCATIONS)

    def test_kvm_twin_mirrors_native_scale2_without_replacing_it(self):
        """The KVM twin runs the native-scale2 invocation unchanged and fails closed without KVM."""
        job = self.jobs[KVM_TWIN_JOB]
        self.assert_gated_root(job)
        self.assertEqual(job["runs-on"], "ubuntu-24.04")
        self.assertNotIn("strategy", job)
        self.assertEqual(job["env"]["NOS_WINDOW_SCALE"], "2")
        self.assertEqual(job["env"]["NOS_WINDOW_PROBE_FEATURE"], "native-window-session-hidpi-probe")
        self.assertEqual(job["env"]["NOS_QEMU_MACHINE"], "pc-q35-8.2")
        own = {job["env"][key] for key in ("NOS_BUILD_DIR", "NOS_TARGET_DIR", "CARGO_TARGET_DIR")}
        self.assertEqual(len(own), 3)
        self.assertTrue(all("native-scale2-kvm" in path for path in own))
        self.assertGreaterEqual(int(job["timeout-minutes"]), 2700 // 60 + WINDOW_SETUP_MINUTES)
        commands = "\n".join(step.get("run", "") for step in job["steps"])
        segment = commands.replace("\\\n", " ").split("tools/run_window_session.py")[1].split("2>&1", 1)[0]
        self.assertEqual(frozenset(token for token in shlex.split(segment) if token.startswith("--")),
                         frozenset({"--clipboard", "--workspace", "--scale", "--timeout",
                                    "--bios-rom", "--vga-rom"}))
        self.assertIn("--timeout 2700", segment.replace("  ", " "))
        for required in ("test -c /dev/kvm", "test -r /dev/kvm", "test -w /dev/kvm",
                         "qemu-system-x86_64 -accel help | awk '{print $1}' | grep -Fx kvm", "kvm-unavailable",
                         "assert qemu_accel() == \"kvm\"", "non-KVM report"):
            self.assertIn(required, commands)
        report = [step for step in job["steps"] if step.get("name") == "Require a passing report bound to KVM"]
        self.assertEqual([step.get("if") for step in report], ["${{ always() }}"])
        lines = {line.strip() for line in report[0]["run"].splitlines()}
        for required in ('assert report["passed"] is True and report["native_gate"] is True',
                         'assert report["smoke_only"] is False and report["raw_qemu_exit"] == 33',
                         'assert report["scale"] == 2 and report["native_scale200_gate"] is True'):
            self.assertIn(required, lines)
        self.assertNotIn(KVM_TWIN_JOB, self.jobs["normal-and-package"]["needs"])

    def test_protected_files_have_their_own_job(self):
        """#1539: the case keeps its report, a hung start ends within the job and no other job waits."""
        job = self.jobs["window-files-projects"]
        self.assert_gated_root(job)
        self.assertNotIn("continue-on-error", json.dumps(job))
        steps = {step.get("name"): step for step in job["steps"]}
        run = steps["Protected files in Files (TEST profile)"]["run"]
        self.assertIn("set -eo pipefail", run)
        self.assertIn("tools/build.py --kernel-feature test-window-session-projects-files", run)
        self.assertIn("tools/run_window_files_projects.py", run)
        seconds = int(re.search(r"--timeout (\d+)", run).group(1))
        self.assertGreaterEqual(int(job["timeout-minutes"]), 2 * seconds // 60 + WINDOW_SETUP_MINUTES)
        report = "projects-files/test-window-session-projects-files-report.json"
        upload = steps["Preserve compact evidence and report archive availability"]["with"]
        self.assertIn(report, upload["required-paths"])
        self.assertIn("projects-files/run/*/failed-screen.png", upload["path"])
        self.assertNotIn("window-files-projects", self.jobs["normal-and-package"]["needs"])

    def test_sign_in_examples_use_separate_state_and_report_every_exit(self):
        """CI-EVIDENCE: one build, three isolated examples and no lost failure at the join."""
        script = self.step("window-files-projects", "sign_in_swtpm")["run"]
        stub = r"""
        swtpm() { return 1; }
        cargo() {
          echo "$*" >> calls
          if [[ $2 == test ]]; then return 0; fi
          [[ $2 == build && $FAIL != build ]] || return 42
        }
        """
        for failure in ("", "build", "keyed", "sha256", "rsa"):
            with self.subTest(failure=failure), tempfile.TemporaryDirectory() as tmp:
                example = Path(tmp) / "release/examples/sign_in_swtpm"
                example.parent.mkdir(parents=True)
                example.write_text("""#!/bin/bash
[[ $1 == swtpm && $2 == "$RUNNER_TEMP/sign-in-$3" && -d $2 ]] || exit 77
mkdir "$2/used" || exit 78
echo "ran $3"
if [[ $FAIL == "$3" ]]; then exit 42; fi
""", encoding="utf-8")
                example.chmod(0o700)
                result = subprocess.run(
                    ["bash", "-c", stub + script], cwd=tmp,
                    env={**os.environ, "RUNNER_TEMP": tmp, "CI_EVIDENCE_DIR": tmp,
                         "CARGO_TARGET_DIR": tmp, "FAIL": failure},
                    capture_output=True, text=True, timeout=15, check=False,
                )
                self.assertEqual(result.returncode, 42 if failure else 0, result.stderr)
                self.assertEqual((Path(tmp) / "calls").read_text().splitlines(), [
                    "+1.101.0 test --offline --locked --manifest-path sdk/examples/window-session/Cargo.toml --test auth_service -- --ignored",
                    "+1.101.0 build --offline --locked --release -p auth-core --example sign_in_swtpm",
                ])
                evidence = (Path(tmp) / "sign-in-tpm.txt").read_text().splitlines()
                expected = [line for kind in ("keyed", "sha256", "rsa")
                            for line in (f"sign_in_swtpm {kind}", f"ran {kind}")]
                self.assertEqual(evidence, [] if failure == "build" else expected)

    def test_six_proof_artifacts_keep_unique_names(self):
        names = []
        for job in self.jobs.values():
            for combination in matrix_combinations(job):
                for step in job["steps"]:
                    guard = re.search(r"matrix\.(\w+) == '?([\w-]+)'?", step.get("if", ""))
                    if guard and combination[guard.group(1)] != guard.group(2):
                        continue
                    if step.get("uses") == "./.github/actions/preserve-evidence":
                        names.append(render_matrix(step["with"]["name"], combination))
        self.assertLessEqual(WINDOW_PROOF_NAMES, set(names))
        self.assertEqual(len(names), len(set(names)), "artifact names must be unique per run")

    def test_every_job_checks_tracked_source_integrity(self):
        for job_id, job in self.work_jobs().items():
            with self.subTest(job=job_id):
                commands = "\n".join(step.get("run", "") for step in job["steps"])
                self.assertIn("git diff --exit-code", commands)
                self.assertIn('test -z "$(git status --porcelain)"', commands)

    def test_layout_is_host_native_readonly_and_packaging(self):
        self.assertEqual(set(self.jobs), {GATE_JOB, "host-checks", "native-window-session",
                                          "native-window-session-kvm", "window-files-projects",
                                          "readonly-compile", "normal-and-package"})
        self.assertNotIn("actions/download-artifact", self.text)
        self.assertNotIn("actions/upload-artifact", self.text)

    def test_host_checks_run_once_without_scale_variants(self):
        job = self.jobs["host-checks"]
        self.assertNotIn("strategy", job)
        self.assert_gated_root(job)
        self.assertNotIn("NOS_WINDOW", json.dumps(job))
        commands = self.runs("host-checks")
        for required in ("tools/test_window_session.py", "tools.tests.test_package_windows_qemu",
                         "tools/test_image_viewer.py",
                         "tools/preflight.py --strict", "sdk/examples/window-session/Cargo.toml",
                         "ui/surface-protocol/Cargo.toml", "ui/graphics/Cargo.toml",
                         "for crate in materiaal calculator", "qemu-system-x86_64 --version; dpkg-query -W ovmf seabios;"):
            with self.subTest(required=required):
                self.assertIn(required, commands)
        for operation in ("test", "clippy", "fmt"):
            self.assertRegex(commands, rf"cargo \+1\.101\.0 {operation}\b")
        self.assertNotIn("run_window_session.py", commands)
        self.assertNotIn("tools/build.py", commands)

    def test_update_host_tests_are_optimised_with_their_checks_on(self):
        workflow = (Path(__file__).resolve().parents[1] / ".github/workflows/signed-updates.yml").read_text(encoding="utf-8")
        line, = (line for line in workflow.replace("\\\n", " ").splitlines() if "test-policy-envelope-probe" in line)
        command = shlex.split(line)
        cargo = command.index("cargo")
        self.assertEqual(dict(arg.split("=", 1) for arg in command[:cargo]),
                         {**CHECKED_HOST_PROFILE, "CARGO_PROFILE_TEST_OPT_LEVEL": "3"})
        self.assertEqual(command[cargo:], [
            "cargo", "+1.101.0", "test", "--offline", "--locked", "-p", "update-core", "-p", "update-tool",
            "--features", "update-core/test-policy-envelope-probe",
        ])

    def test_parallel_host_checks_propagate_each_cargo_failure(self):
        """CI-EVIDENCE: exercise Bash joins and pipefail with a local Cargo stand-in."""
        script = self.step("host-checks", "scene-host.txt")["run"]
        stub = """
        cargo() {
          printf '%s %s\\n' "$CARGO_TARGET_DIR" "$*" >> calls
          if [[ -n "$FAIL_MANIFEST" && "$*" == *"$FAIL_MANIFEST"* ]]; then
            return 42
          fi
        }
        """
        for failure in ("", "calculator/", "materiaal/", "window-session/", "graphics/", "--features assist-link",
                        "--features sign-in", "--features try-session", "--features trial-installation", "--features inter-atlas,", "--features dutch-from-file",
                        "--features compact-atlas,dutch-from-file", "ui/native/"):
            with self.subTest(failure=failure), tempfile.TemporaryDirectory() as tmp:
                result = subprocess.run(
                    ["bash", "-eo", "pipefail", "-c", stub + script], cwd=tmp,
                    env={"PATH": os.defpath, "CI_EVIDENCE_DIR": tmp,
                         "CARGO_TARGET_DIR": "target", "FAIL_MANIFEST": failure},
                    capture_output=True, text=True, timeout=30, check=False,
                )
                self.assertEqual(result.returncode, 42 if failure else 0, result.stderr)
                calls = (Path(tmp) / "calls").read_text().splitlines()
                self.assertTrue(any("materiaal/" in line for line in calls))
                self.assertTrue(any("window-session/" in line for line in calls))
                self.assertTrue(any("--features assist-link" in line for line in calls))
                self.assertTrue(any("window-session/" in line and "--features" not in line for line in calls))
                for flags in ("--features trial-installation", "--features sign-in,project-keys", "--features try-session"):
                    self.assertEqual(sum(flags in line for line in calls), 1)
                for line in calls:
                    app = ("materiaal/" in line or "calculator/" in line
                           or "--features trial-installation" in line or "--features sign-in," in line
                           or "--features try-session" in line)
                    target = "target-apps" if app else "target"
                    feature = re.search("--features (assist-link|inter-atlas|dutch-from-file|compact-atlas,dutch-from-file)", line)
                    self.assertEqual(line.split()[0], "target-assist" if feature else target)

    def test_scene_optimisation_is_local_to_checked_host_tests(self):
        step = self.step("host-checks", "scene-host.txt")
        cold = {"CARGO_PROFILE_TEST_DEBUG": "1", "CARGO_PROFILE_TEST_INCREMENTAL": "false"}
        self.assertEqual(step.get("env"), cold)
        script = step["run"]
        lines = script.replace("\\\n", " ").splitlines()
        # The U04 assist link decode is tested with its feature on, under the same profile.
        scene = "sdk/examples/window-session/Cargo.toml"
        for evidence, manifest, features in (
            ("scene-host.txt", scene, []),
            ("scene-host-assist.txt", scene, ["--features", "assist-link"]),
            ("scene-host-sign-in.txt", scene, ["--lib", "--features", "sign-in,project-keys"]),
            ("scene-host-try.txt", scene, ["--lib", "--features", "try-session"]),
            ("scene-host-trial.txt", scene, ["--lib", "--features", "trial-installation"]),
            ("graphics-host-atlas.txt", "ui/graphics/Cargo.toml", ["--lib", "--test", "text_size", "--features", "inter-atlas,text-scale,compact-atlas"]),
            ("graphics-host-dutch.txt", "ui/graphics/Cargo.toml", ["--test", "language_file", "--features", "dutch-from-file"]),
            ("graphics-host-dutch-compact.txt", "ui/graphics/Cargo.toml", ["--test", "language_file", "--features", "compact-atlas,dutch-from-file"]),
            ("ui-host-atlas.txt", "ui/native/Cargo.toml", ["--test", "library_contract", "--features", "inter-atlas"]),
            ("graphics-host.txt", "ui/graphics/Cargo.toml", []),
            ("$crate-host.txt", "sdk/examples/$crate/Cargo.toml", []),
        ):
            command, = (shlex.split(line.split("|")[0]) for line in lines if evidence in line)
            cargo = command.index("cargo")
            settings = dict(arg.split("=", 1) for arg in command[:cargo])
            self.assertEqual(settings, {**CHECKED_HOST_PROFILE, "CARGO_PROFILE_TEST_OPT_LEVEL": "3"})
            self.assertEqual(command[cargo:], [
                "cargo", "+1.101.0", "test", "--offline", "--locked", "--manifest-path",
                manifest, *features, "2>&1",
            ])
        tcg = self.step("native-window-session", "gate_timeout=1800")
        kvm = self.step(KVM_TWIN_JOB, "tools/run_window_session.py")
        leaf = self.step("native-window-session", "--leaf-loss")
        for step in (tcg, kvm, leaf):
            self.assertEqual(step["env"], CHECKED_HOST_PROFILE)
            self.assertIn("tools/run_window_session.py", step["run"])
            self.assertNotIn("tools/build.py", step["run"])
        self.assertEqual(self.text.count("CARGO_PROFILE_TEST_"), 14 * len(CHECKED_HOST_PROFILE) + len(cold))

    def test_native_legs_are_independent_isolated_and_bounded(self):
        job = self.jobs["native-window-session"]
        self.assert_gated_root(job)
        # Every leg starts at once (#567); a queued leg would extend the merge-group critical path.
        self.assertEqual(job["strategy"]["max-parallel"], str(len(WINDOW_LEGS)))
        self.assertEqual(job["strategy"]["fail-fast"], "false")
        self.assertEqual(job["timeout-minutes"], "${{ matrix.timeout }}")
        legs = {entry["leg"]: entry for entry in matrix_combinations(job)}
        self.assertEqual(set(legs), set(WINDOW_LEGS))
        directories = {key: set() for key in ("NOS_BUILD_DIR", "NOS_TARGET_DIR", "CARGO_TARGET_DIR")}
        for leg, (mode, scale, feature, proof, harness) in WINDOW_LEGS.items():
            entry = legs[leg]
            with self.subTest(leg=leg):
                self.assertEqual((entry["mode"], entry["scale"], entry["probe_feature"], entry["proof"]),
                                 (mode, scale, feature, proof))
                self.assertGreaterEqual(int(entry["timeout"]), harness // 60 + WINDOW_SETUP_MINUTES)
                for key, seen in directories.items():
                    seen.add(render_matrix(job["env"][key], entry))
        for key, seen in directories.items():
            self.assertEqual(len(seen), len(WINDOW_LEGS), key)
        self.assertEqual(len(set().union(*directories.values())), 3 * len(WINDOW_LEGS))
        self.assertEqual(job["env"]["NOS_WINDOW_SCALE"], "${{ matrix.scale }}")
        self.assertEqual(job["env"]["NOS_WINDOW_PROBE_FEATURE"], "${{ matrix.probe_feature }}")
        build = self.step("native-window-session", '--kernel-feature "$NOS_WINDOW_PROBE_FEATURE"')
        self.assertNotIn("if", build)
        self.assertIn("actions/cache@", json.dumps(job["steps"]))
        native = self.step("native-window-session", "gate_timeout=1800")
        self.assertEqual(native["if"], "${{ matrix.mode == 'native' }}")
        self.assertIn("--clipboard \\\n", native["run"])
        self.assertNotIn("--leaf-loss", native["run"])
        self.assertIn('if [ "$NOS_WINDOW_SCALE" = 2 ]; then gate_timeout=2700; fi', native["run"])
        switcher = self.step("native-window-session", "--switcher")
        self.assertEqual(switcher["if"], "${{ matrix.mode == 'switcher' }}")
        self.assertIn("--timeout 1800", switcher["run"])

    def test_leaf_loss_leg_runs_its_own_step_and_is_classified_apart_from_native(self):
        """#589 lost-reply gate: own mode, 1800 s harness, locator checked before the native rule."""
        steps = self.jobs["native-window-session"]["steps"]
        leaf = self.step("native-window-session", "--leaf-loss")
        native = self.step("native-window-session", "gate_timeout=1800")
        self.assertEqual(leaf["id"], "leaf-loss-gate")
        self.assertEqual(leaf["if"], "${{ matrix.mode == 'leaf-loss' }}")
        self.assertIn("--timeout 1800", leaf["run"])
        self.assertEqual(steps.index(leaf), steps.index(native) + 1)
        locator = self.step("native-window-session", "Unsafe or oversized native proof path")["run"]
        self.assertLess(locator.index('report.get("leaf_loss_requested") is True'),
                        locator.index('report.get("workspace_requested") is True'))

    def test_qsim_leg_runs_the_launcher_harness_and_binds_its_own_report(self):
        """FR-L04 (#1197): own mode, 900 s harness, S5 exit 0, located by kernel feature first."""
        qsim = self.step("native-window-session", "tools/run_window_qsim.py")
        self.assertEqual(qsim["id"], "qsim-gate")
        self.assertEqual(qsim["if"], "${{ !cancelled() && matrix.mode == 'qsim' && steps.locked.outcome == 'success' }}")
        self.assertIn("run_window_key_gates.py --timeout 180", qsim["run"])
        self.assertIn("--timeout 900", qsim["run"])
        self.assertIn('report["raw_qemu_exit"] == 0', qsim["run"])
        locator = self.step("native-window-session", "Unsafe or oversized native proof path")["run"]
        self.assertLess(locator.index('report.get("kernel_feature") == "native-window-session-qsim"'),
                        locator.index('report.get("leaf_loss_requested") is True'))
        # Every other leg still binds its report to the exact commit.
        self.assertIn('bound = report.get("source_commit") == os.environ["GITHUB_SHA"]', locator)
        self.assertIn('and report.get("source_sha256") == manifest["source_sha256"] == source["source_sha256"])',
                      locator)
        for item in ('assert report["passed"] is True and report["raw_qemu_exit"] == 0',
                     'assert len(report["observed"]) == 2'):
            self.assertIn(item, {line.strip() for line in qsim["run"].splitlines()})

    def test_library_cold_reopens_the_parent_written_in_the_same_leg(self):
        steps = self.jobs["native-window-session"]["steps"]
        write = self.step("native-window-session", "library-write.txt")
        cold = self.step("native-window-session", "--library-cold-parent")
        self.assertLess(steps.index(write), steps.index(cold))
        for step in (write, cold):
            self.assertEqual(step["if"], "${{ matrix.mode == 'library' }}")
            self.assertIn("--timeout 900", step["run"])
            self.assertNotIn("env", step)
        self.assertIn('(output / "library-parent.txt").write_text(report["run_directory"] + "\\n")', write["run"])
        self.assertIn('read -r library_parent < "$CI_EVIDENCE_DIR/library-parent.txt"', cold["run"])
        between = steps[steps.index(write) + 1:steps.index(cold)]
        self.assertEqual(between, [])

    def test_library_readonly_refuses_writes_on_the_parent_of_the_same_leg(self):
        """U03-4: the read-only run boots this leg's writable parent in its own build directory."""
        steps = self.jobs["native-window-session"]["steps"]
        cold = self.step("native-window-session", "--library-cold-parent")
        readonly = self.step("native-window-session", "--readonly --readonly-parent")
        self.assertEqual(steps.index(readonly), steps.index(cold) + 1)
        self.assertEqual(readonly["if"], "${{ matrix.mode == 'library' }}")
        self.assertIn("--timeout 900", readonly["run"])
        self.assertIn("--kernel-feature test-window-session-readonly", readonly["run"])
        self.assertIn('read -r library_parent < "$CI_EVIDENCE_DIR/library-parent.txt"', readonly["run"])
        self.assertTrue(readonly["env"]["NOS_BUILD_DIR"].endswith("/build/window-session-ci/library-readonly"))
        self.assertTrue(readonly["env"]["NOS_TARGET_DIR"].endswith("/target/window-session-ci-library-readonly-native"))
        job_env = self.jobs["native-window-session"]["env"]
        for key in ("NOS_BUILD_DIR", "NOS_TARGET_DIR"):
            self.assertNotEqual(readonly["env"][key], job_env[key])

    def test_library_readonly_mode_boots_the_same_parent_after_the_refusal(self):
        """U03 client mode (#902): same parent, own build directory, right after the refusal leaf."""
        steps = self.jobs["native-window-session"]["steps"]
        refusal = self.step("native-window-session", "--readonly --readonly-parent")
        mode = self.step("native-window-session", "--readonly-mode")
        self.assertEqual(steps.index(mode), steps.index(refusal) + 1)
        self.assertEqual(mode["if"], "${{ matrix.mode == 'library' }}")
        self.assertIn("--timeout 900", mode["run"])
        self.assertIn("--kernel-feature test-window-session-readonly-mode", mode["run"])
        self.assertIn('read -r library_parent < "$CI_EVIDENCE_DIR/library-parent.txt"', mode["run"])
        self.assertTrue(mode["env"]["NOS_BUILD_DIR"].endswith("/build/window-session-ci/library-readonly-mode"))
        self.assertTrue(mode["env"]["NOS_TARGET_DIR"].endswith("/target/window-session-ci-library-readonly-mode-native"))
        for key in ("NOS_BUILD_DIR", "NOS_TARGET_DIR"):
            self.assertNotIn(mode["env"][key], {refusal["env"][key], self.jobs["native-window-session"]["env"][key]})

    def test_packaging_waits_for_its_gates_and_uses_only_the_normal_build(self):
        job = self.jobs["normal-and-package"]
        self.assertEqual(packaging_gate_problems(self.jobs), [])
        self.assertEqual(job["strategy"]["matrix"]["scale"], ["1", "2"])
        self.assertEqual(job["env"]["NOS_WINDOW_NORMAL_FEATURE"],
                         "${{ matrix.scale == 2 && 'native-window-session-hidpi' || 'native-window-session-net' }}")
        self.assertTrue(job["env"]["NOS_BUILD_DIR"].endswith("/build/window-session-ci/normal"))
        commands = self.runs("normal-and-package")
        self.assertNotIn("probe", commands)
        self.assertNotIn("run_window_session.py", commands)
        build = self.step("normal-and-package", '--kernel-feature "$NOS_WINDOW_NORMAL_FEATURE"')
        package = self.step("normal-and-package", "tools/package_windows_qemu.py")
        self.assertIn("matrix.scale == 1", package["if"])
        self.assertNotIn("--build-dir", package["run"])
        self.assertLess(job["steps"].index(build), job["steps"].index(package))
        self.assertGreaterEqual(int(job["timeout-minutes"]), WINDOW_SETUP_MINUTES)

    def test_settings_full_reuses_the_normal_product_and_fails_before_packaging(self):
        job = "normal-and-package"
        steps = self.jobs[job]["steps"]
        step = self.step(job, "--case settings-full")
        self.assertIs(step, self.step(job, "--case relink"))
        self.assertEqual(step["timeout-minutes"], "12")
        self.assertIn("matrix.scale == 1", step["if"])
        self.assertLess(steps.index(self.step(job, "--case settings-unavailable")), steps.index(step))
        self.assertLess(steps.index(step), steps.index(self.step(job, "tools/package_windows_qemu.py")))
        self.assertNotIn("continue-on-error", step)
        fixture = r'''
nice() {
    [[ "$1 $2 $3" == "-n 10 python3" && "$CARGO_BUILD_JOBS" == 2 ]] || return 43
    shift 2
    BACKGROUND_BUILD=1 "$@"
}
python3() {
    case "$*" in
        *"--kernel-feature test-window-session-net-relink"*) role=relink_build ;;
        *"--case relink"*) role=relink ;;
        *"--case settings-full"*) role=full ;;
        *tools/run_session_stop.py*) role=stop ;;
        *"--case settings-write-fail"*) role=fault ;;
        *"--kernel-feature test-window-session-net-settings-fault"*) role=build ;;
        *) return 42 ;;
    esac
    case "$role" in
        build|relink_build) [[ "$BACKGROUND_BUILD" == 1 ]] || return 44 ;;
        *) [[ -z "$BACKGROUND_BUILD" ]] || return 45 ;;
    esac
    printf '%s\n' "$NOS_BUILD_DIR" "$NOS_TARGET_DIR" "$CARGO_TARGET_DIR" > "$role"
    # The relink build must overlap the product checks, and its status must be joined.
    if [[ "$role" == relink_build || "$role" == full ]]; then
        for i in {1..100}; do [[ -e full && -e relink_build ]] && break; sleep 0.02; done
        [[ -e full && -e relink_build ]] || return 41
    fi
    if [[ "$FAIL" == both && "$role" == fault ]]; then return 20; fi
    if [[ "$role" == "$FAIL" || ( "$FAIL" == both && "$role" == full ) ]]; then return 19; fi
}
'''
        for fail in ("none", "full", "stop", "build", "fault", "relink_build", "relink", "both"):
            with self.subTest(fail=fail), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                env = dict(PATH=os.environ["PATH"], GITHUB_WORKSPACE=directory, CI_EVIDENCE_DIR=directory,
                           FAIL=fail, NOS_BUILD_DIR="normal", NOS_TARGET_DIR="target", CARGO_TARGET_DIR="host")
                result = subprocess.run(["bash", "-eo", "pipefail", "-c", fixture + step["run"]],
                                        cwd=root, env=env, capture_output=True, timeout=10)
                self.assertEqual(result.returncode, 0 if fail == "none" else 19, result.stderr)
                if fail == "both":
                    self.assertIn(b"settings-full=19 settings-write-fail=20", result.stdout)
                for role in ("full", "stop"):
                    self.assertEqual((root / role).read_text().splitlines(), ["normal", "target", "host"])
                relink = (root / "relink_build").read_text().splitlines()
                self.assertEqual(relink, [str(root / name) for name in (
                    "build/window-session-ci/net-relink", "target/window-session-ci-net-resolve",
                    "target/window-session-ci-net-relink-host")])
                if fail == "relink_build":
                    self.assertFalse((root / "relink").exists())
                else:
                    self.assertEqual((root / "relink").read_text().splitlines(), relink)
                paths = (root / "build").read_text().splitlines()
                self.assertTrue(all("net-settings-fault" in p for p in paths))
                if fail == "build":
                    self.assertFalse((root / "fault").exists())
                else:
                    self.assertEqual((root / "fault").read_text().splitlines(), paths)

    def test_recovery_reuses_only_the_finished_projects_target_and_requires_a_new_build(self):
        job = "normal-and-package"
        steps = self.jobs[job]["steps"]
        recovery = self.step(job, "--kernel-feature test-window-session-net-recovery")
        projects = self.step(job, "tools/run_window_projects.py")
        self.assertEqual(recovery["if"], "${{ success() && matrix.scale == 2 }}")
        self.assertLess(steps.index(projects), steps.index(recovery))
        # A previous kernel in the target cannot make a failed build bootable.
        fixture = r'''
python3() {
    if [[ "$*" == *"import run_window_session_net"* ]]; then echo probe; return; fi
    [[ "$*" == *"tools/build.py --kernel-feature test-window-session-net-recovery" ]] || return 42
    printf '%s\n' "$NOS_BUILD_DIR" "$NOS_TARGET_DIR" "$CARGO_TARGET_DIR" > paths
    return 19
}
xargs() { touch booted; return 43; }
'''
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            env = dict(PATH=os.environ["PATH"], GITHUB_WORKSPACE=directory, CI_EVIDENCE_DIR=directory,
                       RUNNER_TEMP=directory, GITHUB_OUTPUT=str(root / "output"))
            result = subprocess.run(["bash", "-eo", "pipefail", "-c", fixture + recovery["run"]],
                                    cwd=root, env=env, capture_output=True, timeout=10)
            self.assertEqual(result.returncode, 19, result.stderr)
            self.assertFalse((root / "booted").exists())
            self.assertEqual((root / "paths").read_text().splitlines(), [str(root / name) for name in (
                "build/window-session-ci/net-recovery", "target/window-session-ci-projects",
                "target/window-session-ci-net-recovery-host")])

    def test_scale_one_network_checks_join_before_packaging(self):
        # CI-HOSTED: exercise the Bash join and build isolation with fake exit codes only.
        job = "normal-and-package"
        steps = self.jobs[job]["steps"]
        step = self.step(job, "--kernel-feature test-window-session-net-resolve")
        self.assertIn("matrix.scale == 1", step["if"])
        self.assertLess(steps.index(step), steps.index(self.step(job, "tools/package_windows_qemu.py")))
        fixture = r'''
python3() {
    case "$*" in
        *tools/build.py*) role=build ;;
        *"--case resolve"*) role=resolve ;;
        *"--case settings-unavailable"*) role=unavailable ;;
        *tools/run_window_session_net.py*) role=smoke ;;
        *) return 42 ;;
    esac
    printf '%s\n' "$NOS_BUILD_DIR" "$NOS_TARGET_DIR" "$CARGO_TARGET_DIR" > "$role"
    if [[ "$role" == "$FAIL" ]]; then return 19; fi
}
'''
        for fail in ("none", "smoke", "build", "resolve", "unavailable"):
            with self.subTest(fail=fail), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                env = dict(PATH=os.environ["PATH"], GITHUB_WORKSPACE=directory, CI_EVIDENCE_DIR=directory,
                           FAIL=fail, NOS_BUILD_DIR="normal", NOS_TARGET_DIR="target", CARGO_TARGET_DIR="host")
                result = subprocess.run(["bash", "-eo", "pipefail", "-c", fixture + step["run"]],
                                        cwd=root, env=env, capture_output=True, timeout=10)
                self.assertEqual(result.returncode, 0 if fail == "none" else 19, result.stderr)
                self.assertEqual((root / "smoke").read_text().splitlines(), ["normal", "target", "host"])
                unavailable = root / "unavailable"
                if fail in ("none", "unavailable"):
                    self.assertEqual(unavailable.read_text().splitlines(), ["normal", "target", "host"])
                else:
                    self.assertFalse(unavailable.exists())
                paths = (root / "build").read_text().splitlines()
                self.assertEqual(paths, [str(root / name) for name in (
                    "build/window-session-ci/net-resolve", "target/window-session-ci-net-resolve",
                    "target/window-session-ci-net-resolve-host")])
                if fail == "build":
                    self.assertFalse((root / "resolve").exists())
                else:
                    self.assertEqual((root / "resolve").read_text().splitlines(), paths)

    def test_packaging_condition_override_is_rejected(self):
        """An `always()` job condition would package although the merge-group gate left the round out."""
        head, start, body = self.text.partition("  normal-and-package:\n")
        line = "    if: ${{ " + GATE_RUNS + " }}\n"
        self.assertEqual(body.count(line), 1)
        for replacement, problem in (("    if: ${{ always() }}\n", "job-level if: ${{ always() }}"),
                                     ("    if: ${{ !cancelled() }}\n", "job-level if: ${{ !cancelled() }}"),
                                     ("", "job-level if: None")):
            with self.subTest(problem=problem):
                jobs = yaml.load(head + start + body.replace(line, replacement), Loader=UniqueKeyLoader)["jobs"]
                self.assertEqual(packaging_gate_problems(jobs), [problem])

    def test_every_offline_job_fetches_through_the_one_shared_action(self):
        """The locked manifest list exists once; each job fetches before offline work."""
        action = yaml.load((ROOT / FETCH_ACTION).read_text(encoding="utf-8"), Loader=UniqueKeyLoader)
        step, = action["runs"]["steps"]
        self.assertEqual(step["shell"], "bash")
        lines = [line.strip().rstrip("\\").strip() for line in step["run"].splitlines()]
        self.assertEqual(lines[0], "cargo +1.101.0 fetch --locked")
        manifests = lines[lines.index("for manifest in") + 1:lines.index("do")]
        self.assertEqual(len(manifests), len(set(manifests)))
        self.assertEqual(set(manifests), FETCH_MANIFESTS)
        self.assertIn('cargo +1.101.0 fetch --locked --manifest-path "$manifest"', lines)
        self.assertNotIn("fetch --locked", self.text)
        for job_id, job in self.work_jobs().items():
            with self.subTest(job=job_id):
                steps = job["steps"]
                uses = [item.get("uses") for item in steps]
                self.assertEqual(uses.count("./.github/actions/fetch-locked-deps"), 1)
                fetch = uses.index("./.github/actions/fetch-locked-deps")
                rust = next(index for index, item in enumerate(steps)
                            if "rustup toolchain install 1.101.0" in item.get("run", ""))
                offline = [index for index, item in enumerate(steps)
                           if "--offline" in item.get("run", "")
                           or item.get("env", {}).get("CARGO_NET_OFFLINE") == "true"]
                self.assertTrue(offline)
                self.assertLess(rust, fetch)
                self.assertLess(fetch, min(offline))

    def test_readonly_compile_is_standalone(self):
        job = self.jobs["readonly-compile"]
        self.assert_gated_root(job)
        self.assertIn("readonly-compile", job["env"]["NOS_BUILD_DIR"])
        self.assertNotIn("run_window_session.py", self.runs("readonly-compile"))
        self.step("readonly-compile", "--kernel-feature test-window-session-readonly")
        self.assertGreaterEqual(int(job["timeout-minutes"]), WINDOW_SETUP_MINUTES)



class NativeProductColdWorkflowTests(unittest.TestCase):
    """CI-COLD: execute the real packaging driver with a mocked child process.

    ZIP parsing, safe extraction, source/executable pins and the existing bundle
    validator are real. Child reports below are explicitly host fixtures: no VM,
    kernel boot, native acceptance or GitHub Actions run is represented.
    """

    @classmethod
    def setUpClass(cls):
        workflow = yaml.load((ROOT / WINDOW_WORKFLOW).read_text(), Loader=UniqueKeyLoader)
        cls.job = workflow["jobs"]["normal-and-package"]
        cls.step = next(step for step in cls.job["steps"] if "--product-bundle" in step.get("run", ""))
        cls.driver = cls.step["run"].split("<<'PY_PRODUCT_COLD'\n", 1)[1].rsplit("\nPY_PRODUCT_COLD", 1)[0]
        compile(cls.driver, "native-window-session product cold driver", "exec")
        sys.path.insert(0, str(ROOT / "tools"))
        import volume_disk
        import hw_inventory_image
        import package_windows_qemu as pack
        cls.kernel = b"host-only kernel fixture; never executed"
        cls.loader = b"host-only loader fixture; never executed"
        cls.boot = hw_inventory_image.product_image(cls.kernel, cls.loader)
        cls.members = pack.PACKAGE_FILES + pack.LEGAL_NOTICES + pack.graphics_files("native-window-session-net")
        cls.empty = volume_disk.empty_image_bytes(volume_disk.scope_for("native-window-session-net"))

    def setUp(self):
        (ROOT / "build").mkdir(exist_ok=True)
        self.temporary = tempfile.TemporaryDirectory(prefix="ci-product-cold-", dir=ROOT / "build")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.build = self.root / "normal"
        self.evidence = self.root / "evidence"
        self.build.mkdir()
        self.evidence.mkdir()
        self.source = "1" * 40
        self.source_sha = "2" * 64
        self.payload = {
            **{name: name.encode() for _, name in self.members},
            "esp/kernel.elf": self.kernel, "esp/EFI/BOOT/BOOTX64.EFI": self.loader,
            "boot.img": self.boot,
            "licenses/OVMF-COPYRIGHT": b"host firmware notice fixture",
            "licenses/THIRD-PARTY-NOTICES.txt": b"host notice index fixture",
            "OVMF_CODE.fd": b"host firmware fixture",
            "OVMF_VARS.template.fd": b"host variables fixture",
            "licenses/OVMF-edk2-License.txt": b"host edk2 licence fixture",
            "licenses/OVMF-OpenSSL-LICENSE.txt": b"host OpenSSL licence fixture",
            "volume.empty.img": self.empty,
        }
        self.manifest = {
            "schema_version": 1, "source_commit": self.source,
            "source_fingerprint_version": 3, "source_sha256": self.source_sha,
            "kernel_feature": "native-window-session-net", "loader_feature": "desktop-mode",
            "firmware": {"ovmf_package_version": "test-version"},
            "session": {"width": 1280, "height": 720, "initial_processes": 12, "app_count": 5,
                        "classification": "public-workspace-research", "authentication_integrated": False},
            "qemu": {"acceptance_acceleration": "tcg,thread=single", "required_rng_backend": "rng-builtin",
                     "machine": "pc-q35-8.2", "minimum_version": "10.2.1"},
            "files": {name: {"sha256": hashlib.sha256(data).hexdigest(), "size_bytes": len(data)}
                      for name, data in self.payload.items()},
        }
        self.build_manifest = {
            "source_sha256": self.source_sha, "kernel_feature": "native-window-session-net",
            "kernel": {"sha256": self.manifest["files"]["esp/kernel.elf"]["sha256"]},
            "loader": {"sha256": self.manifest["files"]["esp/EFI/BOOT/BOOTX64.EFI"]["sha256"]},
        }
        self.archive = self.evidence / "BaryonOS-Venstersessie-Windows-QEMU.zip"
        self.private = self.root / "private"
        self.private.mkdir(mode=0o700)
        self.inventory = self.private / "image-sbom.cdx.json"
        self.inventory.write_bytes(b"synthetic private image inventory")
        self.image_hash = hashlib.sha256(self.inventory.read_bytes()).hexdigest()
        (self.evidence / "image-sbom-digest.txt").write_text(f"image SBOM sha256 {self.image_hash}\n")
        self.child_calls = []
        self.report_overrides = {}
        self.child_exit = 0
        self.write_inputs()

    def write_inputs(self, extra=(), mode=None):
        """Create bounded host inputs in the packager's documented ZIP format."""
        self.manifest_bytes = (json.dumps(self.manifest, sort_keys=True) + "\n").encode()
        with zipfile.ZipFile(self.archive, "w", allowZip64=False) as archive:
            entries = [*self.payload.items(), ("manifest.json", self.manifest_bytes), *extra]
            for name, data in entries:
                info = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
                info.external_attr = (mode if mode is not None and name == "esp/kernel.elf" else 0o100644) << 16
                info.compress_type = zipfile.ZIP_DEFLATED
                archive.writestr(info, data)
        (self.evidence / "source.json").write_text(json.dumps({
            "source_commit": self.source, "source_sha256": self.source_sha, "source_fingerprint_version": 3,
        }))
        (self.build / "manifest.json").write_text(json.dumps(self.build_manifest))
        self.write_receipt()

    def write_receipt(self):
        (self.evidence / "package.json").write_text(json.dumps({
            "output": str(self.archive), "sha256": hashlib.sha256(self.archive.read_bytes()).hexdigest(),
            "source_commit": self.source, "source_sha256": self.source_sha,
        }))

    def child(self, command, **options):
        """Record argv and bytes at the handoff; do not execute guest or firmware bytes."""
        if command == ["git", "rev-parse", "HEAD"]:
            return subprocess.CompletedProcess(command, 0, stdout=self.source + "\n")
        self.assertEqual(command[:4], [sys.executable, "-B", "-u", "tools/run_materiaal_cold.py"])
        self.assertTrue(options["check"])
        self.assertNotIn("shell", options)
        self.assertEqual(options["timeout"], 630)
        values = dict(zip(command[4::2], command[5::2]))
        self.assertEqual(set(values), {"--build-dir", "--product-bundle", "--expected-source",
                                     "--manifest-sha256", "--kernel-sha256", "--loader-sha256", "--timeout"})
        self.assertEqual(values["--timeout"], "600")
        bundle = Path(values["--product-bundle"])
        self.assertEqual(bundle.parent, self.build)
        self.assertEqual(stat.S_IMODE(bundle.stat().st_mode), 0o700)
        self.assertEqual((bundle / "esp/kernel.elf").read_bytes(), self.payload["esp/kernel.elf"])
        self.assertEqual((bundle / "manifest.json").read_bytes(), self.manifest_bytes)
        self.assertEqual({p.relative_to(bundle).as_posix() for p in bundle.rglob("*") if p.is_file()},
                         {*self.payload, "manifest.json"})
        self.child_calls.append(values)
        options["stdout"].write(b"HOST FIXTURE: child process was not run\n")
        if self.child_exit:
            raise subprocess.CalledProcessError(self.child_exit, command)
        report = {
            "passed": True, "expected_source_commit": values["--expected-source"],
            "expected_manifest_sha256": values["--manifest-sha256"],
            "expected_kernel_sha256": values["--kernel-sha256"],
            "expected_loader_sha256": values["--loader-sha256"],
            "ordinary_ui_reopen_verified": True, "independent_disk_verification": True,
            "settings_domain2_verified": True, "boots": [{"boot": n} for n in (1, 2, 3)],
            "guest_network": "no NIC or network backend", **self.report_overrides,
        }
        (Path(values["--build-dir"]) / "product-cold-result.json").write_text(json.dumps(report))
        return subprocess.CompletedProcess(command, 0)

    def run_driver(self):
        env = {"NOS_BUILD_DIR": str(self.build), "CI_EVIDENCE_DIR": str(self.evidence), "RUNNER_TEMP": str(self.private),
               "NOS_WINDOW_NORMAL_FEATURE": "native-window-session-net"}
        with mock.patch.dict(os.environ, env), mock.patch("subprocess.run", side_effect=self.child), \
                mock.patch.object(sys, "path", list(sys.path)), contextlib.redirect_stdout(io.StringIO()):
            exec(compile(self.driver, "native-window-session product cold driver", "exec"), {"__name__": "__main__"})

    def test_driver_hands_exact_product_bytes_and_independent_pins_to_the_existing_runner(self):
        self.run_driver()
        self.assertEqual(len(self.child_calls), 1)
        arguments = self.child_calls[0]
        self.assertEqual(arguments["--expected-source"], self.source)
        self.assertEqual(arguments["--manifest-sha256"], hashlib.sha256(self.manifest_bytes).hexdigest())
        self.assertEqual(arguments["--kernel-sha256"], self.build_manifest["kernel"]["sha256"])
        self.assertEqual(arguments["--loader-sha256"], self.build_manifest["loader"]["sha256"])
        self.assertEqual(Path(arguments["--build-dir"]), self.build / "product-cold")
        self.assertFalse(Path(arguments["--product-bundle"]).exists(), "private extraction must be cleaned")
        pins = json.loads((self.evidence / "product-cold-pins.json").read_text())
        self.assertEqual(pins["package_sha256"], hashlib.sha256(self.archive.read_bytes()).hexdigest())
        self.assertEqual(pins["app_count"], 5)
        path = self.private / "bundle-sbom.cdx.json"
        self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o600)
        self.assertFalse(list(self.evidence.glob("*.cdx.json")))
        self.assertEqual(json.loads((self.evidence / "bundle-sbom-digest.json").read_text()),
                         {"sha256": hashlib.sha256(path.read_bytes()).hexdigest()})
        inventory = json.loads(path.read_bytes())
        meta = inventory["metadata"]
        self.assertEqual(meta["component"]["hashes"][0]["content"], pins["package_sha256"])
        props = {p["name"]: p["value"] for p in meta["properties"]}
        self.assertEqual(props["baryonos:image-sbom-sha256"], self.image_hash)
        self.assertEqual(props["baryonos:manifest-sha256"], pins["manifest_sha256"])
        files = {f["name"]: f for f in inventory["components"]}
        self.assertEqual({k: f["hashes"][0]["content"] for k, f in files.items()},
                         {k: hashlib.sha256(data).hexdigest() for k, data in self.payload.items()})
        self.assertEqual(files["OVMF_CODE.fd"]["type"], "firmware")
        self.assertEqual(files["OVMF_VARS.template.fd"]["version"], "test-version")

    def test_inventory_refuses_replaced_private_record_before_boot(self):
        self.inventory.write_bytes(b"replacement")
        with self.assertRaisesRegex(ValueError, "inventory changed"):
            self.run_driver()
        self.assertFalse(self.child_calls)

    def test_inventory_refuses_unclassified_payload_even_under_licenses(self):
        name, data = "licenses/unknown.bin", b"unclassified bytes"
        self.payload[name] = data
        self.manifest["files"][name] = {"size_bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}
        self.write_inputs()
        with self.assertRaisesRegex(ValueError, "unclassified"):
            self.run_driver()
        self.assertFalse(self.child_calls)

    def test_inventory_requires_ovmf_version(self):
        del self.manifest["firmware"]
        self.write_inputs()
        with self.assertRaisesRegex(ValueError, "OVMF package version"):
            self.run_driver()
        self.assertFalse(self.child_calls)

    def test_inventory_requires_ovmf_copyright(self):
        del self.payload["licenses/OVMF-COPYRIGHT"], self.manifest["files"]["licenses/OVMF-COPYRIGHT"]
        self.write_inputs()
        with self.assertRaisesRegex(ValueError, "Missing or unclassified"):
            self.run_driver()
        self.assertFalse(self.child_calls)

    def test_step_is_after_packaging_fail_closed_and_uses_existing_evidence_preservation(self):
        steps = self.job["steps"]
        package = next(step for step in steps if "tools/package_windows_qemu.py" in step.get("run", ""))
        self.assertEqual(steps.index(self.step), steps.index(package) + 1)
        self.assertEqual(self.step["if"], "${{ success() && matrix.scale == 1 }}")
        self.assertNotIn("continue-on-error", self.step)
        self.assertNotIn("${{", self.step["run"])
        self.assertEqual(self.step["timeout-minutes"], "12")
        self.assertEqual(self.job["timeout-minutes"], "82")
        for scale, other in ((1, 2), (2, 1)):  # each leg runs its own steps only
            timed_steps = sum(int(step.get("timeout-minutes", 0)) for step in steps
                              if step.get("if") != "${{ success() && matrix.scale == %d }}" % other)
            self.assertGreaterEqual(int(self.job["timeout-minutes"]), timed_steps + 5, scale)
        preserve = next(step for step in reversed(steps) if step.get("uses") == "./.github/actions/preserve-evidence")
        for path in ("evidence/image-sbom-digest.txt", "evidence/bundle-sbom-digest.json",
                     "evidence/product-cold-pins.json", "evidence/product-cold.txt",
                     "normal/product-cold/product-cold-result.json"):
            self.assertIn("build/window-session-ci/" + path, preserve["with"]["required-paths"])
        self.assertIn("build/window-session-ci/normal/product-cold/", preserve["with"]["path"])
        self.assertEqual(preserve["if"], "${{ always() }}")
        self.assertEqual(preserve["with"]["full-evidence"],
                         "${{ github.event_name == 'workflow_dispatch' && inputs.full_evidence }}")
        network = next(step for step in steps if "tools/run_window_session_net.py" in step.get("run", ""))
        self.assertLess(steps.index(network), steps.index(package))
        self.assertIn("--timeout 600", network["run"])
        self.assertIn("--case settings-unavailable --timeout 240", network["run"])
        self.assertEqual(network["timeout-minutes"], "18")

    def test_archive_path_traversal_and_aliases_are_rejected_before_child_execution(self):
        for name in ("../outside.txt", "/absolute.txt", "a/../outside.txt", "a//b", "a\\b", "ESP/kernel.elf"):
            with self.subTest(name=name):
                self.write_inputs(extra=[(name, b"host fixture")])
                with self.assertRaisesRegex(ValueError, "Noncanonical, duplicate or linked"):
                    self.run_driver()
                self.assertEqual(self.child_calls, [])
                self.assertFalse((self.root / "outside.txt").exists())
                (self.build / "product-cold").rmdir()
                self.assertEqual(list(self.build.glob("product-cold-bundle-*")), [])

    def test_link_member_is_rejected_before_extraction(self):
        self.write_inputs(mode=0o120777)
        with self.assertRaisesRegex(ValueError, "Noncanonical, duplicate or linked"):
            self.run_driver()
        self.assertEqual(self.child_calls, [])

    def test_member_count_bound_is_checked_before_extracting_any_member(self):
        self.write_inputs(extra=[(f"extra-{i}.txt", b"x") for i in range(250)])
        with self.assertRaisesRegex(ValueError, "member count"):
            self.run_driver()
        self.assertEqual(self.child_calls, [])
        self.assertEqual(list(self.build.glob("product-cold-bundle-*")), [])

    def test_declared_member_size_bound_is_checked_before_decompression(self):
        data = bytearray(self.archive.read_bytes())
        # Modify only a central-directory size field in this synthetic ZIP;
        # the early size guard must reject it without trying to inflate bytes.
        offset = data.index(b"PK\x01\x02")
        data[offset + 24:offset + 28] = (128 * 1024 * 1024 + 1).to_bytes(4, "little")
        self.archive.write_bytes(data)
        self.write_receipt()
        with self.assertRaisesRegex(ValueError, "member size"):
            self.run_driver()
        self.assertEqual(self.child_calls, [])

    def test_undeclared_file_is_rejected_by_the_existing_complete_inventory_validator(self):
        self.write_inputs(extra=[("extra.txt", b"not declared by this host fixture")])
        with self.assertRaisesRegex(ValueError, "undeclared or missing"):
            self.run_driver()
        self.assertEqual(self.child_calls, [])

    def test_source_and_executable_pins_cannot_be_chosen_only_from_the_zip(self):
        self.build_manifest["kernel"]["sha256"] = "f" * 64
        self.write_inputs()
        with self.assertRaisesRegex(ValueError, "executable differs"):
            self.run_driver()
        self.assertEqual(self.child_calls, [])

    def test_cold_ui_contract_rejects_a_product_without_all_apps_before_execution(self):
        self.manifest["session"].update(app_count=2, initial_processes=9)  # a bundle from before the five apps
        self.write_inputs()
        with self.assertRaisesRegex(ValueError, "five-app session contract"):
            self.run_driver()
        self.assertEqual(self.child_calls, [])

    def test_packaging_receipt_hash_is_checked_before_extraction(self):
        self.archive.write_bytes(self.archive.read_bytes() + b"changed after packaging")
        with self.assertRaisesRegex(ValueError, "differs from the packaging receipt"):
            self.run_driver()
        self.assertEqual(self.child_calls, [])
        self.assertFalse((self.build / "product-cold").exists())

    def test_runner_failure_remains_failure_and_keeps_its_log_and_pins(self):
        self.child_exit = 23
        with self.assertRaises(subprocess.CalledProcessError) as failed:
            self.run_driver()
        self.assertEqual(failed.exception.returncode, 23)
        self.assertTrue((self.evidence / "product-cold-pins.json").is_file())
        self.assertIn(b"HOST FIXTURE", (self.evidence / "product-cold.txt").read_bytes())
        self.assertEqual(list(self.build.glob("product-cold-bundle-*")), [])

    def test_packaged_product_requires_the_settings_service(self):
        self.report_overrides = {"settings_domain2_verified": False}
        with self.assertRaisesRegex(ValueError, "unbound or failed"):
            self.run_driver()

    def test_packaged_product_requires_the_light_restart(self):
        self.report_overrides = {"boots": [{"boot": 1}, {"boot": 3}]}
        with self.assertRaisesRegex(ValueError, "unbound or failed"):
            self.run_driver()

    def test_exit_zero_cannot_replace_the_source_bound_passing_result(self):
        self.report_overrides = {"passed": False}
        with self.assertRaisesRegex(ValueError, "unbound or failed"):
            self.run_driver()
        self.assertEqual(len(self.child_calls), 1)


class NativeCoreOnlyClosureTests(unittest.TestCase):
    """#494 phase 5 C2 (N13): an @nonnative filter may hide only what native gates never run.

    From every pull-request job of a native workflow, follow an over-approximate execution
    closure over the tracked Python and shell files: imports (a package's imported names
    too), `-m` and `import_module` names, every `<name>.py`/`<name>.sh` token (subprocess,
    runpy, path joins) and named discovery globs, each matched by file name in any
    directory. No reached file may be a core_only path, or name a core_only top-level
    component as a path component, unless the catalogue registers it as an input of that
    job. A tool that reads a configuration file by convention (`git status` reads
    `.gitignore`, `coverage` `.coveragerc`, `c8` `.c8rc.json`) counts as naming that file.
    Limits: a bare `*`/`**` walk is a data read, not an execution edge; a `*.ext` glob
    is resolved below its caller's directory; Rust compile inputs are covered by the
    `include_*!`/`path` scan, not by the closure; other implicit readers are not modelled."""

    WORD = r"(?<![\w.-])({})(?![\w-])"
    IMPORT = re.compile(r"^\s*(?:from\s+([\w.]+)\s+import\s+([\w, ()]+)|import\s+([\w., ]+))", re.M)
    MODULE = re.compile(r"(?:-m\s+|import_module\(\s*[\'\"]|spec_from_file_location\(\s*[\'\"])([\w.]+)")
    FILE = re.compile(r"[\w.-]+\.(?:py|sh)\b")
    GLOB = re.compile(r"(?<![^\s\'\"=])([\w./-]*\*[\w.*/-]*)(?![^\s\'\"])")
    LOCAL_ACTION = re.compile(r"\./(\.github/actions/[\w-]+)")
    IMPLICIT = {".gitignore": re.compile(r"\bgit\W+(?:status|clean|ls-files|check-ignore|add)\b"),
                ".coveragerc": re.compile(r"\bcoverage\W+(?:run|combine|report|xml|html|json)\b"),
                ".c8rc.json": re.compile(r"\bc8\b")}

    @classmethod
    def setUpClass(cls):
        cls.catalogue = tomllib.loads((ROOT / ".github/ci-impact.toml").read_text(encoding="utf-8"))
        cls.core_only = cls.catalogue["policy"]["core_only"]
        components = sorted({pattern.split("/")[0] for pattern in cls.core_only})
        cls.mention = re.compile(cls.WORD.format("|".join(map(re.escape, components))))
        tracked = subprocess.run(["git", "-C", str(ROOT), "ls-files", "-z"], capture_output=True,
                                 check=True).stdout.decode("utf-8").split("\0")
        cls.tracked = [path for path in tracked if path]
        cls.pool = [path for path in cls.tracked if path.endswith((".py", ".sh"))]
        cls.by_name, cls.by_stem = {}, {}
        for path in cls.pool:
            cls.by_name.setdefault(Path(path).name, []).append(path)
            if path.endswith(".py"):
                cls.by_stem.setdefault(Path(path).stem, []).append(path)
        cls.edge_cache = {}

    def modules(self, name):
        return {path for part in name.split(".") for path in self.by_stem.get(part, [])}

    def edges(self, text, here):
        found = set()
        for source, names, plain in self.IMPORT.findall(text):
            wanted = [source] if source else [name.split(" as ")[0].strip() for name in plain.split(",")]
            if source and not self.by_stem.get(source.rsplit(".", 1)[-1]):
                # `from package import module`: the names may be modules.
                wanted += [name.split(" as ")[0].strip()
                           for name in names.replace("(", "").replace(")", "").split(",")]
            for name in wanted:
                found |= self.modules(name)
        for name in self.MODULE.findall(text):
            found |= self.modules(name)
        for name in set(self.FILE.findall(text)):
            found.update(self.by_name.get(name, []))
        for pattern in set(self.GLOB.findall(text)):
            pattern = pattern.rsplit("/", 1)[-1]
            if not re.search(r"\w", pattern):
                continue  # a bare directory walk executes nothing by name
            scope = here if pattern.startswith("*") else ""
            found.update(path for path in self.pool if path.startswith(scope) and (
                fnmatch.fnmatchcase(Path(path).name, pattern) or fnmatch.fnmatchcase(Path(path).stem, pattern)))
        return found

    def mentions(self, text):
        return set(self.mention.findall(text)) | {path for path, reader in self.IMPLICIT.items()
                                                  if reader.search(text)}

    def file_edges(self, path):
        if path not in self.edge_cache:
            text = (ROOT / path).read_text(encoding="utf-8", errors="replace")
            self.edge_cache[path] = (self.edges(text, Path(path).parent.as_posix() + "/"),
                                     self.mentions(text))
        return self.edge_cache[path]

    @staticmethod
    def strings(node):
        if isinstance(node, dict):
            return [text for key, value in node.items() for text in [str(key), *NativeCoreOnlyClosureTests.strings(value)]]
        if isinstance(node, list):
            return [text for value in node for text in NativeCoreOnlyClosureTests.strings(value)]
        return [str(node)]

    def closure(self, workflow, job_id):
        """Return {reached path: core_only components it names} for one job."""
        doc = yaml.load((ROOT / workflow).read_text(encoding="utf-8"), Loader=UniqueKeyLoader)
        text = "\n".join(self.strings(doc["jobs"][job_id]))
        actions, pending = set(), self.LOCAL_ACTION.findall(text)
        while pending:  # composite actions may use further local actions
            action = pending.pop()
            if action not in actions:
                actions.add(action)
                body = (ROOT / action / "action.yml").read_text(encoding="utf-8")
                text += "\n" + body
                pending += self.LOCAL_ACTION.findall(body)
        seeds = self.edges(text, ".github/") | {"tools/build.py"}
        reached = {workflow: self.mentions(text)}
        todo = list(seeds)
        while todo:
            path = todo.pop()
            if path in reached:
                continue
            successors, mentioned = self.file_edges(path)
            reached[path] = mentioned
            todo += successors - set(reached)
        return reached

    def native_jobs(self):
        for entry in self.catalogue["workflow"]:
            nonnative = entry.get("trigger", {}).get("pull_request", {}).get("paths_ignore") == "@nonnative"
            for job in entry["job"]:
                if job.get("condition") == GATE_CONDITION:
                    continue  # the merge-group gate never runs on pull_request
                # @nonnative skips the whole workflow, so its host jobs count as well.
                if job["activation"] == "automatic" and ("native" in job.get("input_sets", []) or nonnative):
                    yield entry, job

    def violations(self, reached, inputs):
        found = []
        for path, components in sorted(reached.items()):
            if any(github_path_filter_matches(pattern, path) for pattern in self.core_only) and \
                    not any(github_path_filter_matches(pattern, path) for pattern in inputs):
                found.append((path, "core_only file"))
            for component in sorted(components):
                if component in self.IMPLICIT:  # a convention read matters only for a core_only file
                    hidden = any(github_path_filter_matches(pattern, component) for pattern in self.core_only)
                    covered = any(github_path_filter_matches(pattern, component) for pattern in inputs)
                else:
                    hidden, covered = True, any(pattern.startswith(component + "/") for pattern in inputs)
                if hidden and not covered:
                    found.append((path, component))
        return found

    def test_native_pull_request_jobs_reach_core_only_paths_only_through_registered_inputs(self):
        users, checked = set(), set()
        for entry, job in self.native_jobs():
            reached = self.closure(entry["path"], job["id"])
            stem = Path(entry["path"]).stem
            checked.add(f"{stem}#{job['id']}")
            with self.subTest(job=f"{stem}#{job['id']}"):
                self.assertEqual(self.violations(reached, job.get("inputs", [])), [])
                if "site" in entry["trigger"]["pull_request"].get("unrelated", []):
                    self.assertNotIn("tests/test_pages_site.py", reached)
                if self.violations(reached, []):
                    users.add(stem)
                    self.assertNotIn(stem, NONNATIVE_WORKFLOWS)
                # Control: import edges work, so a broken pattern cannot pass vacuously.
                self.assertIn("tools/common.py", reached)
        # Control: the closure finds tools/tokenguard.py -> plugins/** (#494 C1, D-2), and
        # with the registered inputs removed those two jobs would fail.
        self.assertEqual(users, {"native-hid-input", "native-xhci"})
        for stem in users:
            reached = self.closure(f".github/workflows/{stem}.yml", stem)
            self.assertIn("plugins", reached["tools/tokenguard.py"])
        # Control: the host jobs of an @nonnative workflow are covered too.
        self.assertIn("net-broker-quality#net-broker-quality", checked)
        # Control: the convention scan sees the tree-cleanliness check, so .gitignore must stay
        # central; were it core_only, @nonnative would hide an input of these jobs.
        workflow = ".github/workflows/native-foundation.yml"
        self.assertIn(".gitignore", self.closure(workflow, "native-foundation")[workflow])
        self.assertIn(".gitignore", self.catalogue["policy"]["always_full"])
        self.assertNotIn(".gitignore", self.core_only)

    def test_closure_follows_harness_discovery_and_imports(self):
        """The design's under-approximation counterexample (CI-P5-A section 6.3) is reached."""
        reached = self.closure(".github/workflows/signed-updates.yml", "b03-native-update")
        for path in ("tools/test_update.py", "tests/test_update_floor_characterization.py",
                     "tools/characterize_update_floor.py"):
            self.assertIn(path, reached)
        reached = self.closure(".github/workflows/entropy-keys.yml", "b01-native-supervisor")
        self.assertTrue(any(fnmatch.fnmatchcase(path, "tests/test_keyring_*.py") for path in reached))

    def test_no_compiled_source_includes_a_core_only_path(self):
        include = re.compile(r"(?:include_(?:str|bytes)!\s*\(\s*|#\[path\s*=\s*|\bpath\s*=\s*)\"([^\"]*)\"")
        checked = 0
        for path in self.tracked:
            if path.endswith((".rs", "Cargo.toml")):
                checked += 1
                text = (ROOT / path).read_text(encoding="utf-8", errors="replace")
                with self.subTest(path=path):
                    self.assertEqual([value for value in include.findall(text) if self.mention.search(value)], [])
        self.assertGreater(checked, 100)


SHADOW_SELECTOR = ROOT / "tools/ci_impact.py"
SELECT_ACTION = ".github/actions/select-ci/action.yml"
CANDIDATE_INCREMENT = "# Candidate increment:"


def candidate_drift(candidate, catalogue):
    """Why the candidate breaks its declared increment state (#494 C3), or None.

    Its leading comment block declares `# Candidate increment: <none or a name>` once.
    With none, the candidate is that comment header plus a verbatim copy of the catalogue.
    """
    leading = []
    for line in candidate.splitlines():
        if not line.startswith("#"):
            break
        leading.append(line)
    declared = [line[len(CANDIDATE_INCREMENT):].strip() for line in leading
                if line.startswith(CANDIDATE_INCREMENT)]
    if len(declared) != 1 or not declared[0]:
        return f"the header must declare '{CANDIDATE_INCREMENT} <none or a name>' exactly once"
    if declared[0] != "none":
        # A declared increment names its issue, so a look-alike such as "None" cannot switch the check off.
        return None if re.search(r"#[0-9]+", declared[0]) else "a declared increment names its issue (#<number>)"
    header = candidate[:len(candidate) - len(catalogue)]
    if not candidate.endswith(catalogue) or not header.endswith("\n") \
            or any(not line.startswith("#") for line in header.splitlines()):
        return "with no declared increment the candidate must be its header plus a verbatim catalogue copy"
    return None


SHADOW_CATALOGUE = """\
schema_version = 1
revision = 1

[policy]
mode = "shadow"
always_full = [".github/**", "tools/ci_impact.py",
               "rustfmt.toml", "**/rustfmt.toml", ".rustfmt.toml", "**/.rustfmt.toml",
               "clippy.toml", "**/clippy.toml", ".clippy.toml", "**/.clippy.toml",
               "rust-toolchain*", "**/rust-toolchain*", ".cargo/**", "**/.cargo/**"]
inert = ["docs/**", "README.md"]
core_only = []

[policy.events]
pull_request = "select"
merge_group = "full"
push = "full"
schedule = "full"
workflow_dispatch = "manual"

[policy.budgets]
pull_request_wait_minutes = 0
merge_group_wait_minutes = 45

[[workflow]]
path = ".github/workflows/ci.yml"
owner = "ci-owner"
granularity = "job"
events = ["workflow_dispatch", "pull_request", "merge_group", "push"]
obligation = [{ cite = "README.md:1", anchor = "fixture readme" }]

[[workflow.job]]
id = "host-quality"
class = "core"
activation = "automatic"
"""


class CiImpactShadowTests(unittest.TestCase):
    """CI-IMPACT phase 2b: the shadow plan is independent, read-only and base-trusted."""

    @classmethod
    def setUpClass(cls):
        load = lambda path: yaml.load((ROOT / path).read_text(encoding="utf-8"),
                                      Loader=UniqueKeyLoader)
        cls.load = staticmethod(load)
        cls.ci = load(".github/workflows/ci.yml")
        cls.action = load(SELECT_ACTION)

    def assert_selector_checkout(self, job, checkout, *, sparse=False):
        expected = {"persist-credentials": "false", "fetch-depth": "0"}
        if sparse:
            expected.update({"sparse-checkout-cone-mode": "false", "sparse-checkout": SELECTOR_PATHS})
        self.assertEqual(checkout["with"], expected)
        env = checkout.get("env", {})
        self.assertEqual(env.get("GIT_HTTP_LOW_SPEED_LIMIT"), "1")
        seconds = int(env["GIT_HTTP_LOW_SPEED_TIME"])
        self.assertGreaterEqual(seconds, 60)
        # Preserve 200 s for setup, planning and evidence after three immediate stalls
        # and two checkout backoffs of up to 20 s. A late stall can still exhaust the job.
        self.assertGreaterEqual(60 * int(job["timeout-minutes"]) - 3 * seconds - 40, 200)

    def test_shadow_job_is_independent_read_only_and_preserves_its_plan(self):
        jobs = self.ci["jobs"]
        job = jobs["ci-impact-shadow"]
        self.assertEqual(job["name"], "ci-impact-shadow")
        self.assertEqual(job["runs-on"], "ubuntu-24.04")
        self.assertEqual(job["timeout-minutes"], "10")
        self.assertEqual(job["permissions"], {"contents": "read"})
        for key in ("needs", "if", "continue-on-error", "strategy"):
            self.assertNotIn(key, job)
        for job_id, other in jobs.items():
            with self.subTest(consumer=job_id):
                needs = other.get("needs", [])
                self.assertNotIn("ci-impact-shadow", [needs] if isinstance(needs, str) else needs)
        steps = job["steps"]
        checkout = steps[0]
        host_checkout = next(step for step in jobs["host-quality"]["steps"]
                             if step.get("uses", "").startswith("actions/checkout@"))
        self.assertEqual(checkout["uses"], host_checkout["uses"])
        self.assert_selector_checkout(job, checkout)
        select, candidate = [step for step in steps if step.get("uses") == "./.github/actions/select-ci"]
        self.assertEqual(set(select["with"]), {"event-name", "tested-sha", "head-sha", "base-sha"})
        self.assertNotIn("pull_request.base.sha", select["with"]["base-sha"])
        # #494 phase 5 C3: the same base selector plans the base copy of the candidate catalogue.
        self.assertEqual(candidate["with"], {**select["with"],
                                             "catalogue": ".github/ci-impact.candidate.toml",
                                             "out": "build/ci-impact/plan-candidate.json"})
        self.assertNotIn("id", candidate)
        self.assertEqual(select["id"], "select")
        for key in ("if", "continue-on-error"):  # a failed candidate step stays a failed job
            self.assertNotIn(key, candidate)
            self.assertNotIn(key, select)
        preserve, = [step for step in steps if step.get("uses") == "./.github/actions/preserve-evidence"]
        self.assertEqual(preserve["if"], "${{ always() }}")
        self.assertEqual(preserve["with"], {
            "name": "ci-impact-plan", "job-status": "${{ job.status }}",
            "if-no-files-found": "error",
            "path": "build/ci-impact/plan.json\nbuild/ci-impact/plan-candidate.json\n"
                    "build/ci-impact/coverage.json\n",
            "required-paths": "build/ci-impact/plan.json"})
        # The shadow job keeps a report-only coverage step; host-quality asserts it (phase 3).
        coverage, = [step for step in steps if "ci_impact.py coverage" in step.get("run", "")]
        self.assertNotIn("${{", coverage["run"])
        self.assertNotIn("--strict", coverage["run"])
        self.assertNotIn("continue-on-error", coverage)
        # It depends on the enforced plan only: a failed advisory candidate step does not skip it.
        self.assertEqual(coverage["if"], "${{ !cancelled() && steps.select.outcome == 'success' }}")
        self.assertLess(steps.index(candidate), steps.index(coverage))
        self.assertEqual(steps[1]["with"], {"host-dependencies": "true"})

    def test_s09_destination_cross_check_runs_both_directions_fail_closed(self):
        """S09 R3: the Rust/oracle differential must never pass vacuously in host-quality."""
        steps = self.ci["jobs"]["host-quality"]["steps"]
        step, = [s for s in steps if s.get("name", "").startswith("S09 R3 destination oracle")]
        root = "${{ github.workspace }}/build/"
        self.assertEqual(step["env"], {
            "DEST_ORACLE_OUT": root + "dest-oracle",
            "DEST_REVERSE_OUT": root + "dest-reverse",
            "DEST_REVERSE_IN": root + "dest-reverse",
        })
        self.assertNotIn("continue-on-error", step)
        self.assertNotIn("if", step)
        run = step["run"].splitlines()
        order = [
            "--test oracle_images",
            'test "$forward" -ge 30',
            "for check in RustCrossCheck ReverseDifferential ReverseDifferentialV2; do",
            '"tests.test_volume_destination_disk.$check"',
            "grep -q 'skipped'",
            'test "$reverse" -ge 185',
            "--test reverse_differential",
            'test "$reverse_v2" -ge 190',
            "--test reverse_differential_v2",
        ]
        positions = [next(i for i, line in enumerate(run) if marker in line) for marker in order]
        self.assertEqual(positions, sorted(positions))
        names = [s.get("name", "") for s in steps]
        self.assertLess(names.index("Root Rust host tests"), names.index(step["name"]))

    def test_s09_destination_core_lints_as_no_std_library(self):
        """S09 C3 (P10): host-quality lints destination-core as the native profile links it."""
        steps = self.ci["jobs"]["host-quality"]["steps"]
        runs = "\n".join(s.get("run", "") for s in steps)
        self.assertIn("cargo +1.101.0 clippy --locked -p destination-core --lib --no-default-features "
                      "--target x86_64-unknown-none -- -D warnings", runs)

    def test_adr_file_report_is_advisory_in_host_quality(self):
        steps = self.ci["jobs"]["host-quality"]["steps"]
        report, = [step for step in steps if "tools/validate_adrs.py" in step.get("run", "")]
        self.assertIn("if ! python3 -B -I tools/validate_adrs.py; then", report["run"])
        self.assertIn("::warning title=ADR files (advisory)::", report["run"])
        self.assertNotIn("continue-on-error", report)

    def test_privacy_scan_gates_pull_requests_and_merge_groups(self):
        """Owner decision of 2 December 2026: the added-line privacy scan blocks, it is not advisory."""
        steps = self.ci["jobs"]["host-quality"]["steps"]
        step, = [s for s in steps if "tools/privacy_diff_scan.py" in s.get("run", "")]
        self.assertEqual(step["if"], "${{ github.event_name == 'pull_request' || github.event_name == 'merge_group' }}")
        self.assertNotIn("continue-on-error", step)
        self.assertNotIn("|| true", step["run"])
        self.assertNotIn("${{", step["run"])  # the base reaches the script only through env
        self.assertIn('--base "$SCAN_BASE" --head HEAD', step["run"])
        self.assertNotIn("PRIVACY_SCAN_DENYLIST", str(step))  # the denylist stays local

    def test_per_commit_privacy_scan_runs_the_base_copy_on_this_repository(self):
        """The base copy of the scanner must read this checkout's Git objects, never a planted repository."""
        steps = self.ci["jobs"]["privacy-commits"]["steps"]
        checkout, = (s for s in steps if s.get("uses", "").startswith("actions/checkout@"))
        self.assertEqual(checkout["with"], {"fetch-depth": "0", "persist-credentials": "false"})
        self.assertEqual(checkout["env"], {"GIT_HTTP_LOW_SPEED_LIMIT": "262144", "GIT_HTTP_LOW_SPEED_TIME": "120"})
        self.assertNotIn("continue-on-error", checkout)
        step, = [s for s in steps if "build/privacy-base/" in s.get("run", "")]
        self.assertEqual(step["env"]["GIT_DIR"], "${{ github.workspace }}/.git")
        self.assertNotIn("continue-on-error", step)
        self.assertNotIn("${{", step["run"])
        self.assertEqual(step["run"].strip().splitlines()[-1],
                         'python3 -B -I "$scanner" --each-commit --base "$BASE_SHA" --head "$HEAD_SHA"')
        self.assertIn('git cat-file blob "$BASE_SHA:tools/privacy_diff_scan.py" > "$scanner"', step["run"])

    def test_shadow_job_reports_progress_rows_without_gating(self):
        """CI-PROG-1 P1 (owner, 27 Nov 2026): advisory row report, pull_request only, never fails the job."""
        steps = self.ci["jobs"]["ci-impact-shadow"]["steps"]
        report, = [step for step in steps if "progress.py --check-rows" in step.get("run", "")]
        self.assertEqual(report["if"], "${{ !cancelled() && github.event_name == 'pull_request' }}")
        self.assertNotIn("${{", report["run"])
        self.assertNotIn("continue-on-error", report)
        self.assertIn('base="$(git rev-parse HEAD^1)" || exit 0', report["run"])
        self.assertIn('if ! python3 -B -I tools/progress.py --check-rows --base "$base"', report["run"])
        self.assertIn("::warning title=Progress rows (advisory)::", report["run"])
        coverage, = [step for step in steps if "ci_impact.py coverage" in step.get("run", "")]
        preserve, = [step for step in steps if step.get("uses") == "./.github/actions/preserve-evidence"]
        self.assertLess(steps.index(coverage), steps.index(report))
        self.assertLess(steps.index(report), steps.index(preserve))

    def test_only_the_shadow_job_reads_the_candidate_catalogue(self):
        """#494 phase 5 C3: no selection or enforcement step consumes the candidate; host-quality only validates it."""
        users = {}
        for path in [*(ROOT / ".github").rglob("*.y*ml"), *(ROOT / "tools").glob("*.py")]:
            text = path.read_text(encoding="utf-8")
            for marker in ("ci-impact.candidate.toml", "plan-candidate.json"):
                if marker in text:
                    users.setdefault(marker, set()).add(path.relative_to(ROOT).as_posix())
        self.assertEqual(users, {"ci-impact.candidate.toml": {".github/workflows/ci.yml"},
                                 "plan-candidate.json": {".github/workflows/ci.yml"}})
        for job_id, job in self.ci["jobs"].items():
            if job_id != "ci-impact-shadow":
                with self.subTest(job=job_id):
                    self.assertNotIn("candidate", json.dumps(job))
        with (ROOT / ".github/ci-impact.candidate.toml").open("rb") as handle:
            candidate = tomllib.load(handle)
        self.assertEqual(subprocess.run(
            ["python3", "-B", "-I", str(SHADOW_SELECTOR), "validate", str(ROOT / ".github/ci-impact.candidate.toml")],
            capture_output=True, text=True, check=False).returncode, 0)
        self.assertEqual(candidate["schema_version"], 1)

    def test_the_candidate_copies_the_catalogue_until_an_increment_is_declared(self):
        """#494 C3: the candidate never drifts silently; an intentional increment is declared in its header."""
        catalogue = (ROOT / ".github/ci-impact.toml").read_text(encoding="utf-8")
        candidate = (ROOT / ".github/ci-impact.candidate.toml").read_text(encoding="utf-8")
        self.assertIsNone(candidate_drift(candidate, catalogue))
        # The rule itself, on a synthetic candidate around the real catalogue.
        marker = CANDIDATE_INCREMENT + " none\n"
        copy = "# CI impact CANDIDATE catalogue (fixture)\n" + marker + "#\n" + catalogue
        self.assertIsNone(candidate_drift(copy, catalogue))
        drifted = copy.replace("\nrevision = ", "\nrevision = 1", 1)
        self.assertNotEqual(tomllib.loads(drifted), tomllib.loads(catalogue))
        cases = {"candidate data drift": (drifted, catalogue),
                 "catalogue change not copied": (copy, catalogue.replace("\nrevision = ", "\nrevision = 1", 1)),
                 "data in the header": (copy.replace(marker, marker + "revision = 1\n", 1), catalogue),
                 "comment drift in the copy": (copy + "# extra\n", catalogue),
                 "no declaration": (copy.replace(marker, "", 1), catalogue),
                 "empty declaration": (copy.replace(marker, CANDIDATE_INCREMENT + "\n", 1), catalogue),
                 "two declarations": (copy.replace(marker, marker + marker, 1), catalogue),
                 "look-alike of none": (copy.replace(marker, CANDIDATE_INCREMENT + " None\n", 1), catalogue),
                 "increment without an issue": (drifted.replace(marker, CANDIDATE_INCREMENT + " C4\n", 1),
                                                catalogue)}
        for label, (text, base) in cases.items():
            with self.subTest(case=label):
                self.assertIsNotNone(candidate_drift(text, base))
        # A declared increment may differ from the catalogue (validate still checks its data).
        increment = drifted.replace(marker, CANDIDATE_INCREMENT + " C4 example (#494)\n", 1)
        self.assertIsNone(candidate_drift(increment, catalogue))

    def test_host_quality_fails_on_an_invalid_or_drifted_catalogue(self):
        """Phase 3 (#494): merge-hold enforces plans, so catalogue drift must fail a required gate."""
        steps = self.ci["jobs"]["host-quality"]["steps"]
        names = [step.get("name", step.get("uses", "")) for step in steps]
        gate = steps[names.index("CI impact catalogue is valid and matches the workflows")]
        self.assertLess(names.index("Pinned Python"), names.index(gate["name"]))
        self.assertEqual(steps[names.index("Pinned Python")]["with"], {"host-dependencies": "true"})
        lines = [line.strip() for line in gate["run"].strip().splitlines()]
        self.assertEqual(lines, ["python3 -B tools/ci_impact.py validate .github/ci-impact.toml",
                                 "python3 -B tools/ci_impact.py coverage --strict"])
        for key in ("if", "continue-on-error"):
            self.assertNotIn(key, gate)

    def test_phase4_select_jobs_render_the_base_plan_and_gate_their_workflow(self):
        """Phase 4 (#494): a select job per selected workflow; no gate needs merge-hold."""
        cases = {"component-leaves": ["component-quality", "nvme-qemu"], "app-management-quality": ["app-package-quality"],
                 "net-tls-quality": ["net-tls-quality"]}
        host_checkout = next(step for step in self.ci["jobs"]["host-quality"]["steps"]
                             if step.get("uses", "").startswith("actions/checkout@"))
        for stem, gated in cases.items():
            workflow = self.load(f".github/workflows/{stem}.yml")
            jobs = workflow["jobs"]
            select = jobs["select"]
            with self.subTest(workflow=stem):
                self.assertEqual(select["name"], f"{stem} select")
                self.assertEqual(select["permissions"], {"contents": "read"})
                for key in ("needs", "if", "continue-on-error", "strategy"):
                    self.assertNotIn(key, select)
                checkout, python, trusted, plan, render = select["steps"]
                self.assertEqual({key: value for key, value in trusted.items() if key != "name"}, {
                    "if": "${{ github.event_name == 'merge_group' }}", "id": "trusted",
                    "uses": "./.github/actions/trusted-base",
                    "with": {"event-name": "${{ github.event_name }}",
                             "merge-group-base-sha": "${{ github.event.merge_group.base_sha }}"}})
                self.assertTrue(plan["with"]["base-sha"].startswith("${{ steps.trusted.outputs.base-sha || "))
                self.assertEqual(checkout["uses"], host_checkout["uses"])
                self.assert_selector_checkout(select, checkout, sparse=True)
                self.assertEqual(plan["uses"], "./.github/actions/select-ci")
                self.assertEqual(set(plan["with"]), {"event-name", "tested-sha", "head-sha", "base-sha", "base-ref"})
                # Only a select-mode plan from select-ci narrows.
                self.assertEqual(render["env"]["PLAN_MODE"], "${{ steps.plan.outputs.mode }}")
                self.assertEqual(render["env"]["BASE_REF"], plan["with"]["base-ref"])
                self.assertIn('--mode="$PLAN_MODE" --base-ref="$BASE_REF"', render["run"])
                self.assertNotIn("${{", render["run"])
                self.assertIn(f"--workflow=.github/workflows/{stem}.yml", render["run"])
                self.assertIn('| tee -a "$GITHUB_OUTPUT"', render["run"])
                for job_id in gated:
                    job = jobs[job_id]
                    self.assertEqual(job["needs"], "select")
                    self.assertEqual(job["if"], f"${{{{ needs.select.outputs.run-{job_id} == 'true' }}}}")
                    self.assertEqual(select["outputs"][f"run-{job_id}"],
                                     f"${{{{ steps.jobs.outputs.run-{job_id} }}}}")
                for job_id, job in jobs.items():
                    needs = job.get("needs", [])
                    self.assertNotIn("merge-hold", [needs] if isinstance(needs, str) else needs)
        leaves = self.load(".github/workflows/component-leaves.yml")["jobs"]["component-quality"]
        self.assertEqual(leaves["strategy"]["matrix"],
                         "${{ fromJSON(needs.select.outputs.matrix-component-quality) }}")
        # A limit makes each round of these short jobs wait for a runner again, with the merge queue behind it.
        self.assertNotIn("max-parallel", leaves["strategy"])

    def test_select_action_passes_expressions_only_through_env(self):
        steps = self.action["runs"]["steps"]
        self.assertEqual(self.action["runs"]["using"], "composite")
        self.assertEqual(set(self.action["inputs"]),
                         {"event-name", "tested-sha", "head-sha", "base-sha", "base-ref", "catalogue", "out"})
        # Defaults keep the enforced catalogue and plan path (#494 phase 5 C3).
        self.assertEqual((self.action["inputs"]["catalogue"]["default"], self.action["inputs"]["out"]["default"]),
                         ("", ""))
        self.assertEqual(set(self.action["outputs"]), {"plan-id", "mode", "plan-path"})
        for step in steps:
            with self.subTest(step=step.get("name")):
                self.assertNotIn("${{", step.get("run", ""))
                self.assertNotIn("continue-on-error", step)
                for value in step.get("env", {}).values():
                    self.assertRegex(value, r"^\$\{\{ inputs\.[a-z-]+ \}\}$")
        run = steps[0]["run"]
        self.assertIn('git cat-file blob "${BASE_SHA}:tools/ci_impact.py"', run)
        self.assertIn('python3 -B -I "$selector" plan', run)
        self.assertIn('--summary "$GITHUB_STEP_SUMMARY"', run)
        self.assertIn("set -euo pipefail", run)

    def run_action(self, repo, env, label):
        """Execute the action's script as a composite step would, against `repo`."""
        temp = Path(repo).parent / label
        temp.mkdir()
        files = {name: temp / name for name in ("summary.md", "output.txt")}
        for path in files.values():
            path.write_text("", encoding="utf-8")
        environment = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
        environment.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull,
                           GITHUB_WORKSPACE=str(repo), RUNNER_TEMP=str(temp),
                           GITHUB_STEP_SUMMARY=str(files["summary.md"]),
                           GITHUB_OUTPUT=str(files["output.txt"]), **env)
        result = subprocess.run(["bash", "-c", self.action["runs"]["steps"][0]["run"]], cwd=repo,
                                env=environment, capture_output=True, text=True, check=False)
        outputs = dict(line.split("=", 1) for line in
                       files["output.txt"].read_text(encoding="utf-8").splitlines())
        return result, outputs

    def test_select_action_runs_the_base_selector_and_never_narrows_without_one(self):
        def git(*args):
            return subprocess.run(
                ["git", "-c", "user.name=fixture", "-c", "user.email=fixture@example.invalid",
                 "-c", "commit.gpgsign=false", *args], cwd=repo, check=True, capture_output=True,
                text=True, env={**{k: v for k, v in os.environ.items() if not k.startswith("GIT_")},
                                "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull},
            ).stdout.strip()

        with tempfile.TemporaryDirectory() as directory:
            repo = Path(directory) / "repo"
            (repo / "tools").mkdir(parents=True)
            (repo / ".github/workflows").mkdir(parents=True)
            (repo / "docs").mkdir()
            (repo / "README.md").write_text("fixture readme\n", encoding="utf-8")
            (repo / ".github/workflows/ci.yml").write_text("name: ci\n", encoding="utf-8")
            (repo / ".github/ci-impact.toml").write_text(SHADOW_CATALOGUE, encoding="utf-8")
            (repo / "tools/ci_impact.py").write_bytes(SHADOW_SELECTOR.read_bytes())
            git("init", "-q", "-b", "main")
            git("add", "-A")
            git("commit", "-q", "-m", "base")
            base = git("rev-parse", "HEAD")
            git("checkout", "-q", "-b", "topic")
            (repo / "docs/note.md").write_text("note\n", encoding="utf-8")
            git("add", "-A")
            git("commit", "-q", "-m", "head")
            head = git("rev-parse", "HEAD")
            git("checkout", "-q", "main")
            git("merge", "-q", "--no-ff", "-m", "merge", "topic")
            tested = git("rev-parse", "HEAD")
            # A hostile checkout copy must not run when the base has a selector.
            (repo / "tools/ci_impact.py").write_text("raise SystemExit(9)\n", encoding="utf-8")

            result, outputs = self.run_action(repo, {
                "EVENT_NAME": "pull_request", "TESTED_SHA": tested, "HEAD_SHA": head,
                "BASE_SHA": ""}, "pull-request")
            self.assertEqual(result.returncode, 0, result.stderr)
            plan = json.loads((repo / outputs["plan-path"]).read_text(encoding="ascii"))
            self.assertEqual((outputs["mode"], plan["mode"], plan["fallback"]), ("select", "select", None))
            self.assertTrue(plan["selector"]["trusted"])
            self.assertEqual(plan["shas"], {"base": base, "merge_base": base, "head": head,
                                            "tested": tested})
            self.assertEqual(outputs["plan-id"], plan["plan_id"])
            self.assertEqual(plan["ref"], "")  # no base-ref: the phase-2 command line
            # The summary names the catalogue, so the enforced plan is never mistaken for the candidate.
            summary = (repo.parent / "pull-request" / "summary.md").read_text(encoding="utf-8")
            self.assertTrue(summary.startswith("\n# Plan from the enforced catalogue `.github/ci-impact.toml`\n"),
                            summary)
            self.assertIn("\nSelector source for the enforced catalogue `.github/ci-impact.toml`: `base`. "
                          "merge-hold recomputes and enforces its own plan.\n", summary)
            self.assertNotIn("candidate", summary)

            # Phase 4: the target branch reaches the base selector as --base-ref.
            result, outputs = self.run_action(repo, {
                "EVENT_NAME": "pull_request", "TESTED_SHA": tested, "HEAD_SHA": head,
                "BASE_SHA": "", "BASE_REF": "main"}, "pull-request-ref")
            self.assertEqual(result.returncode, 0, result.stderr)
            plan = json.loads((repo / outputs["plan-path"]).read_text(encoding="ascii"))
            self.assertEqual((outputs["mode"], plan["ref"]), ("select", "main"))

            # Without a base, the checkout copy runs and the output is forced to full.
            (repo / "tools/ci_impact.py").write_bytes(SHADOW_SELECTOR.read_bytes())
            result, outputs = self.run_action(repo, {
                "EVENT_NAME": "workflow_dispatch", "TESTED_SHA": tested, "HEAD_SHA": tested,
                "BASE_SHA": ""}, "dispatch")
            self.assertEqual(result.returncode, 0, result.stderr)
            plan = json.loads((repo / outputs["plan-path"]).read_text(encoding="ascii"))
            self.assertEqual((outputs["mode"], plan["fallback"]["code"]), ("full", "no-trusted-base"))
            self.assertFalse(plan["selector"]["trusted"])

            # A hostile checkout copy that claims select is overridden when no base selector ran.
            (repo / "tools/ci_impact.py").write_text(
                "import json, os, sys\n"
                "out = sys.argv[sys.argv.index('--out') + 1]\n"
                "os.makedirs(os.path.dirname(out), exist_ok=True)\n"
                "json.dump({'plan_id': 'sha256:' + '0' * 64, 'mode': 'select'}, open(out, 'w'))\n",
                encoding="utf-8")
            result, outputs = self.run_action(repo, {
                "EVENT_NAME": "workflow_dispatch", "TESTED_SHA": tested, "HEAD_SHA": tested,
                "BASE_SHA": ""}, "hostile-checkout")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(outputs["mode"], "full")
            (repo / "tools/ci_impact.py").write_bytes(SHADOW_SELECTOR.read_bytes())

            # C3: the candidate catalogue is planned from the base commit by the same base selector.
            # Without a base copy the plan widens instead of failing the step.
            candidate_env = {"EVENT_NAME": "pull_request", "TESTED_SHA": tested, "HEAD_SHA": head,
                             "BASE_SHA": "", "CATALOGUE": ".github/ci-impact.candidate.toml",
                             "OUT": "build/ci-impact/plan-candidate.json"}
            result, outputs = self.run_action(repo, candidate_env, "candidate-bootstrap")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(outputs["plan-path"], "build/ci-impact/plan-candidate.json")
            plan = json.loads((repo / outputs["plan-path"]).read_text(encoding="ascii"))
            self.assertEqual((outputs["mode"], plan["mode"], plan["fallback"]["code"],
                              plan["catalogue"]["path"]),
                             ("full", "full", "bootstrap-no-base-catalogue", ".github/ci-impact.candidate.toml"))
            git("checkout", "-q", "main")
            (repo / ".github/ci-impact.candidate.toml").write_text(SHADOW_CATALOGUE, encoding="utf-8")
            git("add", "-A")
            git("commit", "-q", "-m", "candidate")
            git("checkout", "-q", "topic")
            git("merge", "-q", "--no-ff", "-m", "catch up", "main")
            git("checkout", "-q", "main")
            git("merge", "-q", "--no-ff", "-m", "merge", "topic")
            with_candidate = git("rev-parse", "HEAD")
            result, outputs = self.run_action(repo, {**candidate_env, "TESTED_SHA": with_candidate,
                                                     "HEAD_SHA": git("rev-parse", "topic")}, "candidate")
            self.assertEqual(result.returncode, 0, result.stderr)
            plan = json.loads((repo / outputs["plan-path"]).read_text(encoding="ascii"))
            self.assertEqual((outputs["mode"], plan["fallback"]), ("select", None))
            self.assertEqual(plan["catalogue"]["path"], ".github/ci-impact.candidate.toml")
            summary = (repo.parent / "candidate" / "summary.md").read_text(encoding="utf-8")
            self.assertTrue(summary.startswith("\n# Plan from the advisory candidate catalogue "
                                               "`.github/ci-impact.candidate.toml`\n"), summary)
            self.assertIn("\nSelector source for the advisory candidate catalogue "
                          "`.github/ci-impact.candidate.toml`: `base`. Advisory: nothing consumes this plan.\n",
                          summary)
            self.assertNotIn("enforce", summary)
            for index, (key, value) in enumerate((("OUT", "../plan.json"), ("OUT", "build/ci-impact/sub/plan.json"),
                                                  ("CATALOGUE", "--catalogue=x.toml"),
                                                  ("CATALOGUE", "tools/x.toml"))):
                result, _ = self.run_action(repo, {**candidate_env, key: value}, f"reject-{index}")
                self.assertEqual(result.returncode, 2, (key, value))
                self.assertEqual((repo.parent / f"reject-{index}" / "summary.md").read_text(encoding="utf-8"), "")

            # A malformed base is rejected before it reaches git; the plan widens.
            result, outputs = self.run_action(repo, {
                "EVENT_NAME": "push", "TESTED_SHA": tested, "HEAD_SHA": tested,
                "BASE_SHA": "--output=/dev/null"}, "push-bad-base")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(outputs["mode"], "full")


class HeavyRunnerRoutingTests(unittest.TestCase):
    """Manual and automatic window-session runs use the same standard runner."""

    def test_no_workflow_retains_the_larger_runner_route(self):
        for path in sorted((ROOT / ".github" / "workflows").glob("*.y*ml")):
            with self.subTest(path=path.name):
                text = path.read_text(encoding="utf-8").lower()
                self.assertNotIn("baryon-heavy-16", text)
                self.assertNotIn("baryon_heavy_enabled", text)

    def test_manual_scale2_uses_the_same_standard_runner(self):
        workflow = yaml.safe_load((ROOT / WINDOW_WORKFLOW).read_text(encoding="utf-8"))
        self.assertIn("workflow_dispatch", workflow.get("on", workflow.get(True)))
        job = workflow["jobs"]["native-window-session"]
        self.assertEqual(job["runs-on"], "ubuntu-24.04")
        legs = job["strategy"]["matrix"]["include"]
        self.assertEqual(sum(leg["leg"] == "native-scale2" for leg in legs), 1)


# Owner decision of 2 December 2026 (#667 issuecomment-7342147227, part 2): public CI never
# reaches private infrastructure. These contracts make that decision enforceable in review.
HOSTED_RUNNER_LABELS = ("ubuntu-24.04", "ubuntu-26.04", "ubuntu-slim")
ALLOWED_SECRETS = {"GITHUB_TOKEN", "BARYON_PROJECTS_TOKEN"}
REMOTE_ACCESS_TOOLS = re.compile(
    r"\b(?:ssh|scp|sftp|sshpass|rsync|ngrok|cloudflared|tailscale|zerotier(?:-cli)?|wg-quick|frpc|"
    r"localtunnel|tmate|upterm|bore|chisel)\b|\bn(?:c|cat) [^\n]*-l|\bsocat\b[^\n]*LISTEN",
    re.IGNORECASE)


def _public_ci_documents():
    """Yield (path, parsed, text) for every workflow and local composite action."""
    for pattern in ("workflows/*.y*ml", "actions/**/action.y*ml"):
        for path in sorted((ROOT / ".github").glob(pattern)):
            text = path.read_text(encoding="utf-8")
            yield path.relative_to(ROOT).as_posix(), yaml.safe_load(text) or {}, text


def _loaded_strings(node):
    """Every key and value string of the parsed YAML, i.e. after YAML escapes are decoded."""
    if isinstance(node, dict):
        for key, value in node.items():
            yield from _loaded_strings(key)
            yield from _loaded_strings(value)
    elif isinstance(node, list):
        for item in node:
            yield from _loaded_strings(item)
    elif isinstance(node, str):
        yield node


def _expression_bodies(text):
    """`${{ }}` bodies; a `}}` inside a single-quoted expression string does not end the body."""
    bodies, start = [], text.find("${{")
    while start != -1:
        end, quoted = start + 3, False
        while end < len(text) and (quoted or not text.startswith("}}", end)):
            quoted ^= text[end] == "'"  # '' (an escaped quote) toggles twice
            end += 1
        bodies.append(text[start + 3:end])
        start = text.find("${{", end + 2)
    return bodies


def _expression_texts(document, text):
    """Everything GitHub evaluates as an expression: `${{ }}` bodies in the raw text and in every
    decoded string (YAML escapes such as \\x73 cannot hide a name), plus bare `if:` values."""
    expressions = _expression_bodies(text)
    for value in _loaded_strings(document):
        expressions += _expression_bodies(value)
    jobs = [job for job in (document.get("jobs") or {}).values() if isinstance(job, dict)]
    holders = jobs + [step for job in jobs for step in job.get("steps") or []]
    holders += (document.get("runs") or {}).get("steps") or []
    expressions += [str(holder["if"]) for holder in holders if "if" in holder]
    return expressions


def _whole_context_uses(document, text):
    """Expressions that use `secrets` or `vars` other than as `<context>.<NAME>`: serialising,
    filtering (`secrets.*`), indexing or passing the whole context would bypass the name allowlist."""
    return [e for e in _expression_texts(document, text)
            if re.search(r"(?i)\b(?:secrets|vars)\b(?!\.[A-Za-z_])", e)]


class PublicInfrastructureIsolationTests(unittest.TestCase):
    """CI-HOSTED isolation: GitHub-hosted runners only, no private hosts, no inbound paths."""

    def test_every_job_runs_on_a_github_hosted_label(self):
        """A self-hosted label, runner group or label list could schedule on private hardware."""
        for path, document, _ in _public_ci_documents():
            for job_id, job in (document.get("jobs") or {}).items():
                if "uses" in job:
                    # Only local reusable workflows, which this glob scans themselves; a remote one could
                    # pick a self-hosted runner or tooling that no test here ever sees.
                    with self.subTest(path=path, job=job_id, reusable=True):
                        self.assertTrue(str(job["uses"]).startswith("./.github/workflows/"), job["uses"])
                    continue
                with self.subTest(path=path, job=job_id):
                    runs_on = job.get("runs-on")
                    self.assertIsInstance(runs_on, str, "label lists and runner groups are not allowed")
                    self.assertIn(runs_on, HOSTED_RUNNER_LABELS)
                    self.assertNotIn("self-hosted", runs_on)
        lint = yaml.safe_load((ROOT / ".github/actionlint.yaml").read_text(encoding="utf-8"))
        self.assertEqual(lint["self-hosted-runner"]["labels"], ["ubuntu-26.04"])

    def test_only_allowlisted_secrets_and_variables_are_referenced(self):
        """No secret or variable may carry a private host, address, key or tunnel endpoint."""
        for path, document, text in _public_ci_documents():
            with self.subTest(path=path):
                # GitHub expressions are case-insensitive; names are read from the raw text and from every
                # decoded string, so a YAML escape cannot hide one.
                searched = "\n".join([text, *_loaded_strings(document)])
                secrets = {name.upper() for name in re.findall(r"(?i)\bsecrets\.([A-Za-z_][A-Za-z0-9_]*)", searched)}
                variables = {name.upper() for name in re.findall(r"(?i)\bvars\.([A-Za-z_][A-Za-z0-9_]*)", searched)}
                self.assertLessEqual(secrets, ALLOWED_SECRETS)
                self.assertEqual(variables, set())
                self.assertNotRegex(searched, r"(?i)secrets:\s*inherit")
                self.assertFalse([job for job in (document.get("jobs") or {}).values()
                                  if isinstance(job, dict) and str(job.get("secrets", "")).lower() == "inherit"])
                self.assertEqual(_whole_context_uses(document, text), [])

    def test_whole_context_detector_rejects_known_bypasses(self):
        """Negative controls: serialising, filtering, indexing or passing the whole context is caught,
        also behind YAML escapes or a `}}` inside an expression string."""
        for expression in ("toJSON(secrets || '')", "join(secrets.*, ' ')", "format('{0}', secrets, 'a')",
                           "toJSON(vars && vars || '')", "toJSON(secrets)", "secrets['X']", "VARS",
                           "toJSON('}}' && secrets)", "toJSON('it''s }}' && vars)"):
            with self.subTest(expression=expression):
                self.assertNotEqual(_whole_context_uses({}, "env:\n  A: ${{ " + expression + " }}\n"), [])
                self.assertNotEqual(_whole_context_uses({"jobs": {"j": {"if": expression}}}, ""), [])
        for raw in ('env:\n  A: "${{ toJSON(\\x73ecrets) }}"\n', 'env:\n  C: "$\\x7b{ toJSON(vars) }}"\n',
                    'env:\n  D: "${{ toJSON(\\u0073ecrets) }}"\n'):
            with self.subTest(raw=raw):
                self.assertNotEqual(_whole_context_uses(yaml.safe_load(raw), raw), [])
        self.assertEqual(_whole_context_uses({}, "A: ${{ secrets.GITHUB_TOKEN }} ${{ Vars.X }}\n"), [])

    def test_no_tunnel_or_remote_execution_tooling(self):
        """No SSH, tunnel, relay or listening socket can expose a runner or reach a private host."""
        for path, document, _ in _public_ci_documents():
            jobs = document.get("jobs") or {}
            steps = [step for job in jobs.values() for step in job.get("steps") or []]
            steps += (document.get("runs") or {}).get("steps") or []
            for index, step in enumerate(steps):
                with self.subTest(path=path, step=step.get("name", index)):
                    self.assertNotRegex(step.get("run", ""), REMOTE_ACCESS_TOOLS)
                    self.assertNotRegex(step.get("uses", ""), r"(?i)tmate|upterm|ngrok|tailscale|cloudflared|ssh")

    def test_no_workflow_ingests_results_from_outside_the_run(self):
        """Physical or private results never enter a public workflow automatically."""
        for path, document, _ in _public_ci_documents():
            triggers = document.get(True, document.get("on")) or {}
            names = set(triggers) if isinstance(triggers, dict) else set(
                [triggers] if isinstance(triggers, str) else triggers)
            with self.subTest(path=path):
                if document.get("jobs"):  # composite actions have no triggers
                    # An allowlist, not a denylist: new event sources need an explicit review here.
                    # workflow_call: a local reusable workflow, itself scanned by these tests.
                    self.assertLessEqual(names, {"pull_request", "merge_group", "push", "schedule",
                                                 "workflow_dispatch", "workflow_run", "workflow_call"})
                if "workflow_run" in names:  # reviewed maintenance of this repository's own runs only
                    self.assertIn(path, {".github/workflows/merge-hold-recheck.yml",
                                         ".github/workflows/merge-queue-cleanup.yml"})
                jobs = document.get("jobs") or {}
                steps = [step for job in jobs.values() for step in job.get("steps") or []]
                steps += (document.get("runs") or {}).get("steps") or []
                for step in steps:
                    uses = step.get("uses", "")
                    # Only GitHub's own download action may fetch artifacts; no CLI or script fetches either.
                    if "download-artifact" in uses:
                        self.assertTrue(uses.startswith("actions/download-artifact@"), uses)
                    self.assertFalse(uses.startswith("actions/github-script@"), "github-script needs an explicit review")
                    # Join line continuations; any artifacts REST path (gh api, curl, wget) is rejected.
                    script = re.sub(r"\\\r?\n", " ", step.get("run", ""))
                    self.assertNotRegex(script, r"gh\s+run\s+download|gh\s+api[^\n]*artifacts|/actions/(?:runs/\S+/)?artifacts\b")
                    if "download-artifact" in uses:
                        # Same-run artifacts only: no other run, repository or token.
                        self.assertFalse({"run-id", "repository", "github-token"} & set(step.get("with") or {}),
                                         step.get("name"))


def load_tool(name):
    """Import tools/<name>.py under a private name (the trusted copies run the same file)."""
    spec = importlib.util.spec_from_file_location(f"{name}_under_test", ROOT / "tools" / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def as_needs(job):
    needs = job.get("needs", [])
    return [needs] if isinstance(needs, str) else list(needs)


class MergeGroupGateTests(unittest.TestCase):
    """PR B of ADR-CI-MERGE-GROUP-SELECT-20261126: on merge_group only, a workflow that merge-hold
    leaves out skips its jobs. The answer is merge-hold's own (merge_group_skip at T); off
    merge_group, and on any doubt, every job runs exactly as without the gate."""

    # Their pull_request path filters start them for LICENSE although no catalogue input matches.
    STARTED_BY_LICENSE = {".github/workflows/native-hid-input.yml", ".github/workflows/native-xhci.yml",
                          ".github/workflows/resource-pressure.yml"}

    @classmethod
    def setUpClass(cls):
        cls.workflows = {path.relative_to(ROOT).as_posix(): yaml.load(path.read_text(encoding="utf-8"),
                                                                      Loader=UniqueKeyLoader)
                         for path in sorted((ROOT / ".github/workflows").glob("*.y*ml"))}
        cls.action = yaml.load((ROOT / GATE_ACTION).read_text(encoding="utf-8"), Loader=UniqueKeyLoader)
        cls.catalogue_text = (ROOT / ".github/ci-impact.toml").read_text(encoding="utf-8")
        cls.catalogue = tomllib.loads(cls.catalogue_text)
        cls.ci_impact, cls.merge_hold = load_tool("ci_impact"), load_tool("merge_hold")
        cls.gated = {path for path, workflow in cls.workflows.items() if GATE_JOB in workflow["jobs"]}

    def test_the_constants_are_the_selector_s(self):
        self.assertEqual((GATE_JOB, GATE_CONDITION, GATE_RUNS),
                         (self.ci_impact.GATE_JOB, self.ci_impact.GATE_CONDITION, self.ci_impact.GATE_RUNS))

    def test_exactly_the_workflows_merge_hold_can_leave_out_have_a_gate(self):
        # Left out needs an rwa gate, no core gate (always selected) and a pull_request path filter.
        leavable = {entry["path"] for entry in self.catalogue["workflow"]
                    if "merge_group" in entry["events"] and entry["path"] != ".github/workflows/merge-hold.yml"
                    and not any(job["class"] == "core" for job in entry["job"])
                    and any(job["class"] == "rwa" for job in entry["job"])
                    and {"paths", "paths_ignore"} & set(entry.get("trigger", {}).get("pull_request", {}))}
        self.assertEqual(self.gated, leavable)
        self.assertEqual(len(self.gated), 21)
        for path in (".github/workflows/ci.yml", ".github/workflows/merge-hold.yml", ".github/workflows/codeql.yml",
                     ".github/workflows/component-leaves.yml", ".github/workflows/app-management-quality.yml",
                     ".github/workflows/net-tls-quality.yml"):
            self.assertNotIn(path, self.gated)

    def test_required_checks_are_never_below_a_gate(self):
        """A job skipped by its `if` passes branch protection, so gating a required check fails open."""
        records = {(entry["path"], job["id"]): job for entry in self.catalogue["workflow"] for job in entry["job"]}
        below_any = set()
        for path, workflow in self.workflows.items():
            jobs, below = workflow["jobs"], {GATE_JOB}
            while True:
                more = {job_id for job_id, job in jobs.items() if below & set(as_needs(job))} - below
                if not more:
                    break
                below |= more
            below_any |= {(path, job_id) for job_id in below - {GATE_JOB} if GATE_JOB in jobs}
        # L01 S1 (#703) adds native-foundation#native-ai-artifact below the gate.
        # H04-TXDOWN (#600) adds native-system#net-link-txdown below the gate.
        # B04-T3 adds signed-updates#b04-secure-boot-test below the gate.
        # The M6e split (#494) adds volume-acceptance#m6e-mutants below the gate.
        # signed-updates#b03-product-boot and #b03-signed-desktop run beside b03-native-update, below the gate.
        # reproducibility (#1262) adds its two builds and compare below the gate.
        # native-window-session#window-files-projects (#1539) runs beside the packaging, below the gate.
        self.assertEqual(len(below_any), 45)
        for key in sorted(below_any):
            with self.subTest(job=key):
                record = records[key]
                self.assertNotIn(record["class"], ("core", "publication"))
                self.assertFalse(record.get("ruleset_required", False))
                self.assertNotIn(self.workflows[key[0]]["jobs"][key[1]].get("name", key[1]),
                                 ("host-quality", "qemu-smoke", "merge-hold", "privacy-commits", "host-components"))
        required = {key for key, record in records.items() if record.get("ruleset_required")}
        self.assertTrue(required)
        self.assertFalse({path for path, _ in required} & self.gated)

    def test_each_gate_has_one_shape_and_asks_for_its_own_workflow(self):
        checkout = self.workflows[".github/workflows/ci.yml"]["jobs"]["host-quality"]["steps"][0]["uses"]
        self.assertTrue(checkout.startswith("actions/checkout@"))
        for path in sorted(self.gated):
            with self.subTest(workflow=path):
                self.assertEqual(self.workflows[path]["jobs"][GATE_JOB], {
                    "name": f"{Path(path).stem} merge-group gate", "if": GATE_CONDITION,
                    "runs-on": "ubuntu-24.04", "timeout-minutes": "20",
                    "permissions": {"actions": "read", "contents": "read"},
                    "outputs": {"run": "${{ steps.gate.outputs.run }}"},
                    "steps": [{"name": "Checkout", "uses": checkout,
                               "with": {"persist-credentials": "false", "fetch-depth":
                                        "${{ github.event_name == 'merge_group' && '0' || '1' }}",
                                        "sparse-checkout-cone-mode": "false",
                                        "sparse-checkout": SELECTOR_PATHS}},
                              {"name": "Decide whether these jobs may skip", "id": "gate",
                               "uses": "./.github/actions/merge-group-gate", "with": {"workflow": path}}]})
                record, = [job for entry in self.catalogue["workflow"] if entry["path"] == path
                           for job in entry["job"] if job["id"] == GATE_JOB]
                self.assertEqual((record["class"], record["activation"], record["condition"]),
                                 ("operational", "automatic", GATE_CONDITION))

    def test_the_gate_action_asks_merge_hold_at_t_and_runs_on_any_doubt(self):
        self.assertEqual(set(self.action["inputs"]), {"workflow"})
        self.assertEqual(self.action["outputs"]["run"]["value"],
                         "${{ steps.decide.outputs.run || steps.repeat.outputs.run }}")
        base, decide, repeat = self.action["runs"]["steps"]
        self.assertEqual((base["id"], base["uses"], base["with"]), ("base", "./.github/actions/trusted-base", {
            "event-name": "${{ github.event_name }}",
            "merge-group-base-sha": "${{ github.event.merge_group.base_sha }}"}))
        self.assertEqual(decide["env"], {
            "WORKFLOW": "${{ inputs.workflow }}",
            "BASE_SHA": "${{ steps.base.outputs.base-sha }}", "TESTED_SHA": "${{ steps.base.outputs.tested-sha }}",
            "MERGE_GROUP_HEAD_SHA": "${{ github.event.merge_group.head_sha }}",
            "MERGE_GROUP_HEAD_REF": "${{ github.event.merge_group.head_ref }}",
            "MERGE_GROUP_BASE_REF": "${{ github.event.merge_group.base_ref }}",
            "MERGE_GROUP_BASE_SHA": "${{ github.event.merge_group.base_sha }}"})
        # Each event has its own question; the answer of main never decides about a queue commit.
        self.assertEqual([step["if"] for step in (base, decide, repeat)], [
            "${{ github.event_name == 'merge_group' }}", "${{ github.event_name == 'merge_group' }}",
            "${{ github.event_name == 'push' }}"])
        self.assertEqual((repeat["id"], repeat["run"], repeat["env"]), (
            "repeat", "python3 -B tools/main_repeat.py gate",
            {"WORKFLOW": "${{ inputs.workflow }}", "GH_TOKEN": "${{ github.token }}"}))
        for step in (base, decide, repeat):
            for key in ("continue-on-error", "working-directory"):
                self.assertNotIn(key, step)
        self.assertNotIn("${{", decide["run"])
        self.assertIn('python3 -B -I - "$RUNNER_TEMP/merge-hold-base/merge_hold.py"', decide["run"])
        # merge-hold.yml runs the same trusted module from the same place.
        hold = self.workflows[".github/workflows/merge-hold.yml"]["jobs"]["merge-hold"]["steps"][-1]["run"]
        self.assertEqual(hold, 'python3 -B -I "$RUNNER_TEMP/merge-hold-base/merge_hold.py"')
        self.assertTrue(callable(getattr(self.merge_hold, "merge_group_skip", None)))

    def run_driver(self, stub, workflow=".github/workflows/native-rtc.yml", environment=None):
        """Run the action's decision script against a stand-in merge_hold.py; return (exit, outputs)."""
        script = self.action["runs"]["steps"][1]["run"]
        driver = script.split("<<'PY'\n", 1)[1].rsplit("\nPY", 1)[0] + "\n"
        with tempfile.TemporaryDirectory() as directory:
            module, output = Path(directory) / "merge_hold.py", Path(directory) / "output"
            if stub is not None:
                module.write_text(stub, encoding="utf-8")
            output.write_text("", encoding="utf-8")
            env = {key: value for key, value in os.environ.items() if not key.startswith(("MERGE_GROUP_", "GITHUB_"))}
            env.update({"WORKFLOW": workflow, "GITHUB_OUTPUT": str(output)}, **(environment or {}))
            result = subprocess.run([sys.executable, "-B", "-I", "-", str(module)], input=driver, text=True,
                                    capture_output=True, env=env, check=False)
            self.last_stdout = result.stdout
            return result.returncode, output.read_text(encoding="utf-8")

    def test_the_fallback_notice_cannot_inject_a_workflow_command(self):
        """N1: the error text is escaped as merge_hold.hidden_listing does, so the runner decodes nothing."""
        stub = "def merge_group_skip(workflow):\n    raise ValueError('50%\\nline2\\n::error::x \\u00e9')\n"
        self.assertEqual(self.run_driver(stub), (0, "run=true\n"))
        self.assertEqual(self.last_stdout, '::notice::merge-group gate: "ValueError: 50%25\\nline2\\n::error::x '
                                           '\\u00e9"; every job runs.\n')

    def test_the_gate_says_skip_only_on_an_explicit_true(self):
        skip = "def merge_group_skip(workflow):\n    return {}\n"
        cases = [
            ("", "true"),  # merge-hold at T predates PR B (this change itself in the queue)
            (skip.format("True"), "false"),
            (skip.format("workflow == '.github/workflows/native-rtc.yml'"), "false"),
            (skip.format("workflow == '.github/workflows/native-power.yml'"), "true"),
            (skip.format("False"), "true"), (skip.format("None"), "true"), (skip.format("1"), "true"),
            (skip.format("'true'"), "true"), (skip.format("[True]"), "true"),
            ("def merge_group_skip(workflow):\n    raise ValueError('doubt')\n", "true"),
            ("import sys\ndef merge_group_skip(workflow):\n    sys.exit(0)\n", "true"),
            ("def merge_group_skip(workflow):\n    print('run=false')\n    return False\n", "true"),
            ("merge_group_skip = lambda: True\n", "true"),  # wrong signature
            ("this is not python\n", "true"),
            (None, "true"),  # no copy at all
        ]
        for stub, run in cases:
            with self.subTest(stub=stub):
                self.assertEqual(self.run_driver(stub), (0, f"run={run}\n"))
        # The real function raises outside a well-formed merge_group run, so the gate runs every job.
        real = (ROOT / "tools/merge_hold.py").read_text(encoding="utf-8")
        self.assertEqual(self.run_driver(real), (0, "run=true\n"))
        self.assertEqual(self.run_driver(real, environment={
            "MERGE_GROUP_HEAD_SHA": "a" * 40, "MERGE_GROUP_HEAD_REF": "refs/heads/main",
            "MERGE_GROUP_BASE_REF": "refs/heads/main", "MERGE_GROUP_BASE_SHA": "b" * 40}), (0, "run=true\n"))

    def wiring(self, path):
        """{job: 'gate' | 'root' | 'below' | 'untouched'} of a gated workflow, asserting each form."""
        jobs, kinds = self.workflows[path]["jobs"], {GATE_JOB: "gate"}
        runs = "${{ " + GATE_RUNS
        for job_id, job in jobs.items():
            if as_needs(job) == [GATE_JOB]:
                condition = job["if"]
                self.assertTrue(condition == runs + " }}" or (condition.startswith(runs + " && (")
                                                               and condition.endswith(") }}")), (job_id, condition))
                kinds[job_id] = "root"
        while True:
            more = {job_id for job_id, job in jobs.items()
                    if job_id not in kinds and any(kinds.get(need) in ("root", "below") for need in as_needs(job))}
            if not more:
                break
            for job_id in more:
                self.assertEqual(jobs[job_id].get("if"), below_gate_condition(as_needs(jobs[job_id])), job_id)
                kinds[job_id] = "below"
        for job_id, job in jobs.items():
            if job_id not in kinds:
                kinds[job_id] = "untouched"
                self.assertNotIn(GATE_JOB, json.dumps(job))
                # Nothing that can run on merge_group escapes the gate (`always() && X` runs when X does).
                condition = (job.get("if") or "").replace("${{ always() && ", "${{ ", 1) or None
                self.assertIs(self.ci_impact.condition_value(condition, "merge_group"), False, job_id)
        return kinds

    def ungated(self, path):
        """The workflow's jobs as they would be without the gate: roots and jobs below lose the wiring."""
        jobs = json.loads(json.dumps(self.workflows[path]["jobs"]))
        kinds = self.wiring(path)
        del jobs[GATE_JOB]
        for job_id, kind in kinds.items():
            job = jobs.get(job_id)
            if kind == "root":
                del job["needs"]
                own = job.pop("if")[len("${{ " + GATE_RUNS):-len(" }}")]
                if own:
                    job["if"] = "${{ " + own[len(" && ("):-1] + " }}"
            elif kind == "below":
                del job["if"]
        return jobs

    def started(self, jobs, event, failed=(), gate=("success", "true")):
        """Result of each job in one uncancelled run, modelling the documented status semantics.

        A job without a status function runs only when every job above it, transitively, succeeded
        (implicit success()); the two gate forms and `always() && X` name their own condition
        instead. `gate` is the
        result and run output of the merge-group gate when it runs. An undecidable own condition
        (inputs on workflow_dispatch) stays unknown on both sides."""
        results, outputs = {}, {}

        def ancestors(job_id):
            found, todo = set(), list(as_needs(jobs[job_id]))
            while todo:
                need = todo.pop()
                if need not in found:
                    found.add(need)
                    todo += as_needs(jobs[need])
            return found

        def result(job_id):
            if job_id not in results:
                job, needs = jobs[job_id], as_needs(jobs[job_id])
                for need in needs:
                    result(need)
                condition = job.get("if")
                runs_prefix = "${{ " + GATE_RUNS
                if condition and condition.startswith(runs_prefix):
                    own = condition[len(runs_prefix):-len(" }}")]
                    own = "${{ " + own[len(" && ("):-1] + " }}" if own else None
                    upstream = not (results[GATE_JOB] == "success" and outputs.get(GATE_JOB) == "false")
                elif needs and condition == below_gate_condition(needs):
                    own, upstream = None, all(results[need] == "success" for need in needs)
                elif condition and condition.startswith("${{ always() && "):
                    own, upstream = "${{ " + condition[len("${{ always() && "):], True
                else:
                    own, upstream = condition, all(results[need] == "success" for need in ancestors(job_id))
                value = self.ci_impact.condition_value(own, event)
                if value is None:
                    results[job_id] = "unknown"
                elif not (upstream and value):
                    results[job_id] = "skipped"
                elif job_id == GATE_JOB:
                    results[job_id] = gate[0]
                    if gate[1] is not None:
                        outputs[job_id] = gate[1]
                else:
                    results[job_id] = "failure" if job_id in failed else "success"
            return results[job_id]

        for job_id in jobs:
            result(job_id)
        return {job_id: value for job_id, value in results.items() if job_id != GATE_JOB}

    def test_jobs_run_as_without_the_gate_off_merge_group_and_on_any_doubt(self):
        for path in sorted(self.gated):
            jobs, plain = self.workflows[path]["jobs"], self.ungated(path)
            events = sorted(self.workflows[path]["on"])
            self.assertIn("merge_group", events)
            for event in events:
                gates = ([("success", "true"), ("success", ""), ("success", None), ("failure", None)]
                         if event == "merge_group" else [("success", "true")])
                for gate in gates:
                    for failed in [()] + [(job_id,) for job_id in plain]:
                        with self.subTest(workflow=path, event=event, gate=gate, failed=failed):
                            self.assertEqual(self.started(jobs, event, failed, gate),
                                             self.started(plain, event, failed))
            with self.subTest(workflow=path, skipped=True):
                skipped = self.started(jobs, "merge_group", gate=("success", "false"))
                self.assertEqual(set(skipped.values()), {"skipped"})
                self.assertIn("success", self.started(plain, "merge_group").values())
        # A failed host job must still block the three advisory slirp jobs.
        # The two required local-peer probes need only the shared gate.
        net = ".github/workflows/net-broker-quality.yml"
        jobs = self.workflows[net]["jobs"]
        for event in ("pull_request", "merge_group", "push"):
            results = self.started(jobs, event, ("net-broker-quality",))
            self.assertEqual(results, {"net-broker-quality": "failure",
                                       "native-network-service": "success",
                                       "native-network-extensions": "success",
                                       "native-network-slirp": "skipped",
                                       "native-network-slirp-faults": "skipped",
                                       "native-network-internet": "skipped"})
            for probe in ("native-network-service", "native-network-extensions"):
                self.assertEqual(as_needs(jobs[probe]), [GATE_JOB])
                failed = self.started(jobs, event, (probe,))
                self.assertEqual(failed[probe], "failure")
                self.assertEqual(failed["net-broker-quality"], "success")
        implicit = json.loads(json.dumps(jobs))
        del implicit["native-network-slirp"]["if"]
        self.assertEqual(self.started(implicit, "pull_request")["native-network-slirp"], "skipped")
        self.assertEqual(self.started(jobs, "pull_request")["native-network-slirp"], "success")

    def plan(self, catalogue, event, changed):
        """The plan the selector makes of `catalogue` for this diff (the steps of Planner._run)."""
        ci = self.ci_impact
        planner = ci.Planner(str(ROOT), event, "", "", None, ci.CATALOGUE_PATH, None, False, base_ref="main")
        planner.catalogue, planner.changed = catalogue, changed
        planner.policy_mode = catalogue["policy"]["mode"]
        if catalogue["policy"]["events"][event] == "full" or event == "push":
            planner.full("event-policy-full", [event])
        planner.execs = ci.executions(catalogue)
        ci.attach_globs(catalogue, planner.execs, [lambda path: (ROOT / path).read_bytes()
                                                   if (ROOT / path).is_file() else None], require_roots=False)
        always, planner.hits, unknown = ci.classify(changed, catalogue["policy"], planner.execs)
        planner.classified = True
        if always:
            planner.full("always-full", [path for _, path in always])
        if unknown:
            planner.full("unknown-path", unknown)
        return planner.finish()

    def test_the_real_catalogue_leaves_out_the_gated_workflows_and_plans_as_without_gates(self):
        left_out = {name: self.merge_hold.unselected_workflows(self.plan(tomllib.loads(self.catalogue_text),
                                                                         "merge_group", [changed]))
                    for name, changed in (("docs", "docs/CI-CONTRACT.md"), ("licence", "LICENSE"),
                                          ("kernel", "kernel/src/lib.rs"), ("selector", "tools/ci_impact.py"))}
        self.assertEqual(left_out["docs"], self.gated)
        self.assertEqual(left_out["licence"], self.gated - self.STARTED_BY_LICENSE)
        self.assertEqual(len(left_out["licence"]), 18)
        self.assertNotIn(".github/workflows/native-foundation.yml", left_out["kernel"])
        self.assertEqual(left_out["selector"], set())  # always_full
        plain = tomllib.loads(self.catalogue_text)
        for entry in plain["workflow"]:
            entry["job"] = [job for job in entry["job"] if job["id"] != GATE_JOB]
            for job in entry["job"]:
                wiring = self.ci_impact.gate_wiring(job)
                if wiring:
                    own, needs = wiring
                    del job["condition"], job["needs"]
                    job.update({"condition": own} if own else {})
                    job.update({"needs": needs} if needs else {})
        self.assertEqual(self.ci_impact.validate(plain), [])
        for event in ("pull_request", "push", "merge_group"):
            for changed in ("docs/CI-CONTRACT.md", "LICENSE", "kernel/src/lib.rs", "tools/ci_impact.py",
                            "services/net-stack/src/lib.rs"):
                with self.subTest(event=event, changed=changed):
                    gated = self.plan(tomllib.loads(self.catalogue_text), event, [changed])
                    ungated = self.plan(plain, event, [changed])
                    gate_rows = [row for row in gated["excluded"] if row["job"] == GATE_JOB]
                    self.assertEqual(({row["reason"] for row in gate_rows}, len(gate_rows)), ({"operational"}, 21))
                    gated["excluded"] = [row for row in gated["excluded"] if row not in gate_rows]
                    for plan in (gated, ungated):
                        plan.pop("plan_id")
                        plan.pop("catalogue")
                    self.assertEqual(gated, ungated)


# Independent record of the standalone components the component-leaves matrix must
# keep (test_deduplication_keeps_host_and_scalar_component_coverage). It replaces a
# total count that every new leaf had to bump, which made parallel pull requests
# conflict. A recorded leaf that disappears fails; a new leaf needs no edit here.
# Defined after every line that .github/ci-impact.toml cites, so no citation moves.
LEAF_GROUPS = {
    "ai-contracts": [
        ("ai-model-reader", "experiments/ai/model-store-contract/Cargo.toml", ""),
        ("ai-reference-forward", "experiments/ai/reference-forward/Cargo.toml", ""),
    ],
    "power-devices": [
        ("power-lifecycle-core", "crates/power-lifecycle-core/Cargo.toml", ""),
        ("acpi-power", "drivers/acpi-power/Cargo.toml", ""),
        ("virtio-snd", "drivers/virtio-snd/Cargo.toml", ""),
        ("usb", "drivers/usb/Cargo.toml", ""),
    ],
    "document-tools": [
        ("document-import", "sdk/examples/document-import/Cargo.toml", "--features host-cli"),
        ("document-export", "sdk/examples/document-export/Cargo.toml", "--features host-cli"),
        ("table-editor", "sdk/examples/table-editor/Cargo.toml", "--features host-cli"),
        ("spreadsheet", "sdk/examples/spreadsheet/Cargo.toml", "--features host-cli"),
    ],
    "media-tools": [
        ("image-crop", "sdk/examples/image-crop/Cargo.toml", "--features host-cli"),
        ("image-export", "sdk/examples/image-export/Cargo.toml", "--features host-cli"),
        ("audio-clip", "sdk/examples/audio-clip/Cargo.toml", "--features host-cli"),
        ("presentation", "sdk/examples/presentation/Cargo.toml", "--features host-cli"),
    ],
}
REQUIRED_LEAF_COMPONENTS = frozenset({
    "acpi-power",
    "ai-model-reader",
    "ai-reference-forward",
    "audio-clip",
    "diagnostics-help",
    "document-export",
    "document-import",
    "download-portal",
    "image-crop",
    "image-export",
    "image-viewer",
    "net-config",
    "net-fetch",
    "power-lifecycle-core",
    "presentation",
    "spreadsheet",
    "table-editor",
    "usb",
    "virtio-snd",
})


class PowerFailedSerialTests(unittest.TestCase):
    """CI-EVIDENCE: a failed POWER-system gate keeps the failed stage's guest serial log."""

    @classmethod
    def setUpClass(cls):
        """Load the locator and preservation steps of the actual workflow."""
        workflow = yaml.load((ROOT / ".github/workflows/native-power.yml").read_text(encoding="utf-8"),
                             Loader=UniqueKeyLoader)
        steps = workflow["jobs"]["power-system-gate"]["steps"]
        cls.locator, = [step for step in steps if step.get("id") == "power-failed-serial"]
        cls.preserve, = [step for step in steps if step.get("name") == "Preserve POWER-system gate report"]
        cls.steps = steps

    def locate(self, stages, *, link=False, record=True, relative=False):
        """Run the actual locator script on a synthetic workspace, never on QEMU output."""
        temporary = tempfile.TemporaryDirectory(prefix="power-serial-")
        self.addCleanup(temporary.cleanup)
        workspace = Path(temporary.name)
        build = workspace / "build/power-system-gate"
        run = build / "run" / ("system-power-s3-reinit-" + "a" * 32)
        run.mkdir(parents=True)
        (run / "serial.txt").write_text("SYSTEM:ERROR:SLOT:3\n")
        if link:
            outside = workspace / "outside"
            outside.mkdir()
            (outside / "serial.txt").write_text("not a run\n")
            run = build / "run" / ("system-power-" + "b" * 32)
            run.symlink_to(outside, target_is_directory=True)
        # Unrecorded: the passed stage names another run directory than the one on disk.
        recorded = run if record else build / "run" / ("system-power-" + "c" * 32)
        if relative:
            recorded = recorded.relative_to(workspace)
        report = [dict(stage, run_directory=str(recorded)) for stage in stages]
        (build / "power-system-gate.json").write_text(json.dumps({"stages": report}))
        output = workspace / "github-output"
        script = self.locator["run"].split("<<'PY'\n", 1)[1].rsplit("PY", 1)[0]
        env = dict(os.environ, GITHUB_WORKSPACE=str(workspace), NOS_BUILD_DIR=str(build),
                   GITHUB_OUTPUT=str(output))
        result = subprocess.run([sys.executable, "-B", "-"], input=script, text=True, env=env,
                                capture_output=True, check=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        return output.read_text()

    def test_only_a_failure_runs_the_locator_before_preservation(self):
        self.assertEqual(self.locator["if"], "${{ failure() }}")
        self.assertLess(self.steps.index(self.locator), self.steps.index(self.preserve))
        self.assertEqual(self.preserve["if"], "${{ always() }}")
        self.assertEqual(self.preserve["with"]["path"].splitlines(),
                         ["build/power-system-gate/power-system-gate.json",
                          "${{ steps.power-failed-serial.outputs.serial }}"])
        self.assertEqual(self.preserve["with"]["if-no-files-found"], "error")

    def test_failed_stage_serial_is_named_relative_to_the_checkout(self):
        output = self.locate([{"case": "power", "passed": True}, {"case": "power-s3-reinit", "passed": False}])
        self.assertEqual(output, "serial=build/power-system-gate/run/system-power-s3-reinit-"
                                 + "a" * 32 + "/serial.txt\n")

    def test_a_stage_that_raised_is_found_in_its_unrecorded_run_directory(self):
        """run_system re-raises S3 control failures, so the failed stage is never recorded."""
        output = self.locate([{"case": "power", "passed": True}], record=False)
        self.assertEqual(output, "serial=build/power-system-gate/run/system-power-s3-reinit-"
                                 + "a" * 32 + "/serial.txt\n")

    def test_no_failed_stage_or_a_linked_run_directory_names_nothing(self):
        self.assertEqual(self.locate([{"case": "power", "passed": True}]), "serial=\n")
        self.assertEqual(self.locate([{"case": "power", "passed": False}], link=True), "serial=\n")

    def test_checkout_relative_stages_never_misattribute_a_passing_serial(self):
        stage = {"case": "power-s3-reinit", "passed": True}
        self.assertEqual(self.locate([stage], relative=True), "serial=\n")
        stage["passed"] = False
        self.assertEqual(self.locate([stage], relative=True),
                         "serial=build/power-system-gate/run/system-power-s3-reinit-"
                         + "a" * 32 + "/serial.txt\n")
        self.assertEqual(self.locate([stage], relative=True, link=True), "serial=\n")


if __name__ == "__main__":
    unittest.main()
