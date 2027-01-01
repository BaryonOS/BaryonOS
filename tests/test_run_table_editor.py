"""A-FMT-1 / FR-A14 step 1: host checks of the table-editor smoke contract.

These tests check the key script, the expected snapshot outcome, the shared
oracle contract with the Rust fixture and the build opt-in; they never claim a
guest run. The native evidence is tools/run_table_editor.py --smoke.
"""
import importlib.util
import io
import json
import os
import re
import struct
import sys
import tempfile
from contextlib import redirect_stdout
from pathlib import Path
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import build
import run_table_editor as table

FIXTURE = Path(table.ROOT) / "sdk/examples/table-editor/tests/native_fixture.rs"
# QEMU qcode -> ui_core::PhysicalKey name used by the Rust fixture.
QCODES = {"down": "Down", "right": "Right", "1": "Digit1", "2": "Digit2", "ret": "Enter",
          "x": "X", "esc": "Escape", "insert": "Insert", "up": "Up"}


def fixture_code(source: str) -> str:
    """Mask comments (including nested blocks) and strings in this Rust fixture."""
    output = []
    at = depth = 0
    while at < len(source):
        if source.startswith("/*", at):
            depth += 1
            at += 2
        elif depth and source.startswith("*/", at):
            depth -= 1
            at += 2
        elif depth:
            output.append("\n" if source[at] == "\n" else " ")
            at += 1
        elif source.startswith("//", at):
            end = source.find("\n", at)
            at = len(source) if end < 0 else end
        elif source[at] == '"':
            output.append('""')
            at += 1
            while at < len(source):
                if source[at] == "\\":
                    at += 2
                elif source[at] == '"':
                    at += 1
                    break
                else:
                    at += 1
        else:
            output.append(source[at])
            at += 1
    return "".join(output)


class SmokeContract(unittest.TestCase):
    def test_early_exit_takes_precedence_over_expired_deadline(self):
        process = Mock()
        for status in (0, 35, -9):
            with self.subTest(status=status):
                process.poll.return_value = status
                with self.assertRaisesRegex(RuntimeError, f"QEMU exited.*{status}.*edited"):
                    table.check_wait(process, 0, "edited frame")

    def test_live_guest_can_still_time_out(self):
        process = Mock()
        process.poll.return_value = None
        with patch.object(table.time, "monotonic", return_value=10):
            table.check_wait(process, 11, "focus")
            with self.assertRaisesRegex(TimeoutError, "focus"):
                table.check_wait(process, 10, "focus")

    def test_native_editor_applies_keys_only_in_the_acknowledged_branch(self):
        """Check the actual native dispatch; a superseded offer must not edit."""
        source = (Path(table.ROOT) / "sdk/examples/table-editor/src/app.rs").read_text()
        dispatch = fixture_code(source.split("for _ in 0..4 {", 1)[1].split("// At most eight tile", 1)[0])

        def block(code, header):
            body = code.split(header + " {", 1)[1]
            depth = 1
            for index, char in enumerate(body):
                depth += (char == "{") - (char == "}")
                if depth == 0:
                    return body[:index]
            raise self.failureException(f"Unclosed block after {header}")

        ack = block(dispatch, "match input.ack(&offer)")
        self.assertIn("Ok(AckOutcome::Superseded)", ack)
        acknowledged = block(ack, "Ok(AckOutcome::Acknowledged) =>")
        events = block(acknowledged, "match offer.event()")
        keys = block(events, "Event::Key(key) =>")
        # The same two calls must account for the entire dispatch, including superseded offers.
        handlers = re.compile(r"\beditor\s*\.\s*((?:window_|gap_)?key|window_text)\s*\(")
        self.assertEqual(handlers.findall(keys), ["gap_key", "window_text"])
        self.assertEqual(handlers.findall(dispatch), handlers.findall(keys))
        self.assertRegex(keys, r"if !\(gap_visible\s*&& presented == editor\.generation\(\)\s*"
                               r"&& gap\.as_ref\(\)\.is_some_and\(\|shown\| editor\.gap_key\(shown, key\)\)\)")
        self.assertRegex(keys, r"editor\.window_text\(\s*key,\s*offer\.text\(\)\.as_str\(\),\s*"
                               r"target_visible && presented == editor\.generation\(\),?\s*\)")
        # A click acts only on what the person sees, even inside a nested choice.
        visible = block(events, "if (left || right) && presented == editor.generation()")
        self.assertEqual(dispatch.count("editor.click("), 1)
        self.assertIn("editor.click(", visible)

    def test_script_matches_the_host_fixture_script(self):
        source = fixture_code(FIXTURE.read_text())
        body = re.search(r"const SCRIPT: \[PhysicalKey; (\d+)\] = \{.*?\[(.*?)\]", source, re.S)
        self.assertIsNotNone(body)
        keys = [key.strip() for key in body[2].split(",") if key.strip()]
        self.assertEqual(int(body[1]), len(table.SCRIPT))
        self.assertEqual(keys, [QCODES[key] for key in table.SCRIPT])

    def test_formula_matches_the_host_fixture_formula(self):
        self.assertIn('format!("={}12{}", "sum(".repeat(32), ")".repeat(32))', FIXTURE.read_text())
        self.assertEqual(table.FORMULA, "={}12{}".format("sum(" * 32, ")" * 32))
        self.assertIn("(editor.edits(), editor.refusals()), (3, 1)", fixture_code(FIXTURE.read_text()))

    def test_signs_match_the_host_fixture_and_have_keys(self):
        source = FIXTURE.read_text()
        cells = source.split("const SIGNS", 1)[1].split("];", 1)[0]
        names = {"Down": "down", "Left": "left", "Right": "right", "Up": "up"}
        expected = [[[names[key] for key in re.findall(r"PhysicalKey::(\w+)", moves)], json.loads(text)]
                    for moves, text in re.findall(r'\(&\[(.*?)\], (".*")\)', cells)]
        self.assertEqual(table.SIGNS, expected)
        for _, text in table.SIGNS:
            self.assertTrue(all(c in table.CHORDS or c.isdigit() or c == "o" for c in text))
        source = fixture_code(FIXTURE.read_text())
        self.assertIn("(editor.edits(), editor.refusals()), (7, 1)", source)
        self.assertIn("editor.cursor(), (3, 1)", source)

    def test_move_matches_the_host_fixture_and_its_outcome(self):
        source = FIXTURE.read_text()
        formula, keys = re.search(r'const MOVE: .*?\("(.*?)", \[(.*?)\]\)', source, re.S).groups()
        self.assertEqual(table.MOVE[0], formula)
        self.assertEqual([QCODES[key] for key in table.MOVE[1]], keys.split(", "))
        source = fixture_code(source)
        self.assertIn("(editor.edits(), editor.refusals()), (9, 1)", source)
        self.assertIn("(editor.cursor(), editor.table().rows()), ((3, 1), 6)", source)

    def test_undo_matches_the_host_fixture_and_its_outcome(self):
        source = fixture_code(FIXTURE.read_text())
        self.assertIn(f"const UNDO: PhysicalKey = PhysicalKey::{table.UNDO[1].upper()};", source)
        self.assertEqual(table.UNDO[0], "ctrl")
        self.assertIn("(editor.edits(), editor.refusals()), (10, 1)", source)
        self.assertIn("(editor.cursor(), editor.table().rows()), ((0, 1), 5)", source)

    def test_text_and_clicks_match_the_host_fixture_and_their_outcome(self):
        source = FIXTURE.read_text()
        self.assertIn(f'const TEXT: &str = "{table.TEXT}";', source)
        self.assertGreater(len(table.TEXT), 47)
        self.assertTrue(all(c in table.ACCENTS or c == " " or "a" <= c <= "z" for c in table.TEXT))
        clicks = re.search(r"const CLICKS: .*? = \[(.*?)\];", source, re.S)[1]
        self.assertEqual(table.CLICKS, [[int(x), int(y)] for x, y in re.findall(r"\((\d+), (\d+)\)", clicks)])
        self.assertTrue(all(x < table.CALCULATOR_BODY[2] and y < table.CALCULATOR_BODY[3] for x, y in table.CLICKS))
        source = fixture_code(source)
        for outcome in ("(11, 1)", "(12, 1)"):
            self.assertIn(f"(editor.edits(), editor.refusals()), {outcome}", source)
        for outcome in ("((2, 2), 5)", "((1, 0), 5)", "((2, 0), 6)"):
            self.assertIn(f"(editor.cursor(), editor.table().rows()), {outcome}", source)

    def test_expected_outcome_matches_the_host_fixture_assertions(self):
        source = "\n".join(line.strip() for line in fixture_code(FIXTURE.read_text()).splitlines()
                           if line.strip().startswith("assert_eq!("))
        e = table.EXPECTED
        self.assertIn(f"editor.cursor(), ({e['CURRENT']}, {e['CARET']})", source)
        self.assertIn(f"(editor.edits(), editor.refusals()), ({e['EVALUATIONS']}, {e['FAILURES']})", source)
        self.assertIn(f"editor.table().columns()), ({e['ANSWER_LOW']}, {e['ANSWER_HIGH']})", source)
        self.assertEqual(e["ACTIVE"], 0)

    def test_commented_out_assertions_do_not_satisfy_the_fixture_contract(self):
        source = FIXTURE.read_text()
        statement = "assert_eq!(editor.cursor(), (3, 2));"
        self.assertIn(statement, source)
        for replacement in ("// " + statement, "/* " + statement + " */",
                            "/* outer /* nested */ " + statement + " */",
                            'let ignored = "' + statement + '";'):
            with self.subTest(replacement=replacement), \
                    patch.object(Path, "read_text", return_value=source.replace(statement, replacement)):
                with self.assertRaises(AssertionError):
                    self.test_expected_outcome_matches_the_host_fixture_assertions()

    def test_outcome_reads_only_expected_fields_and_detects_differences(self):
        snapshot = {**table.EXPECTED, "READY": 1, "GEN": 9}
        self.assertEqual(table.outcome(snapshot), table.EXPECTED)
        self.assertNotEqual(table.outcome({**snapshot, "FAILURES": 0}), table.EXPECTED)
        self.assertNotEqual(table.outcome({"READY": 1}), table.EXPECTED)

    def test_missing_progress_counts_as_zero(self):
        raw = b"WINDOW:CALCULATOR:KEYS:00000000000000000004\n"
        self.assertEqual(table.last_number(raw, "WINDOW:CALCULATOR:KEYS"), 4)
        self.assertEqual(table.last_number(raw, "WINDOW:CALCULATOR:INPUT_ACKS"), 0)

    def test_oracle_dimensions_match_the_native_slot_body(self):
        # The fixture renders app-local pixels; x/y are screen offsets used by crop.
        self.assertEqual(table.CALCULATOR_BODY[2:], (320, 484))
        self.assertIn("const BODY: (u32, u32) = (320, 484);", fixture_code(FIXTURE.read_text()))


class FakeMachine:
    """What `--measure` asks of QEMU, answered at once by an app that gives a tree after each key."""
    def __init__(self, process, deadline):
        self.trace = []
        self.app = {name: 1 for name in table.APP_WORDS}
        self.pointer, self.buttons, self.trees, self.draft = [0, 0], 0, 0, ""

    def screen(self, raw, role):
        if role == "CALCULATOR":
            return [self.app]
        return [dict(CALCULATOR=self.app["GEN"], FOCUSED=1, POINTER_X=self.pointer[0], POINTER_Y=self.pointer[1],
                     BUTTONS=self.buttons)]

    def number(self, raw, name):
        return self.app[name.rsplit(":", 1)[1]]

    def memory(self):
        image = bytearray(4 * 4096)
        for name, at in table.APP_WORDS.items():
            struct.pack_into("<Q", image, 2 * 4096 + at, self.app[name])
        length = table.FULL_BYTES if self.draft.startswith(table.FULL) else 100
        image[64:80] = table.TREE_MARK
        struct.pack_into("<10Q", image, 80, self.trees, length, 0, 0, 0, 0, 0, 0, 0, 7)
        return bytes(image)

    def command(self, name, arguments=None):
        if name == "query-cpus-fast":
            return [{"thread-id": os.getpid()}]
        if name == "pmemsave":
            end = arguments["val"] + arguments["size"]
            (self.directory / arguments["filename"]).write_bytes(self.memory()[arguments["val"]:end])
        elif name == "screendump":
            (self.directory / arguments["filename"]).write_bytes(b"picture")
        elif name == "send-key":
            keys = [key["data"] for key in arguments["keys"]]
            self.draft = "" if keys == ["esc"] else self.draft + keys[-1] if len(keys[-1]) == 1 else self.draft
            self.trees += 1
            self.app["GEN"] += 1
            for count in ("KEYS", "INPUT_ACKS"):
                self.app[count] += 2 * len(keys)
        else:
            for event in arguments["events"]:
                data = event["data"]
                if event["type"] == "rel":
                    self.pointer["xy".index(data["axis"])] += data["value"]
                else:
                    self.buttons = {"left": 1, "right": 2}[data["button"]] * data["down"]
                    self.draft = ""

    def close(self):
        pass


class Measure(unittest.TestCase):
    def test_the_word_and_the_size_are_those_of_the_app(self):
        folder = Path(table.ROOT) / "sdk/examples/table-editor/src"
        size = re.search(r"pub const BYTES: usize = ([0-9_]+);", (folder / "full_tree.rs").read_text())
        self.assertEqual(int(size[1]), table.FULL_BYTES)
        self.assertIn(f'text.starts_with("{table.FULL}") => Some(Self::Full)', (folder / "trees.rs").read_text())
        app = (folder / "app.rs").read_text()
        for name, value in (("KEYS", "keys"), ("INPUT_ACKS", "acks"), ("GEN", "presented")):
            self.assertIn(f"({table.APP_WORDS[name]}, {value}),", app)

    def test_the_page_of_the_app_must_be_the_only_one(self):
        machine = FakeMachine(None, None)
        image = machine.memory()
        self.assertEqual(table.app_page(image, machine.app), 2 * 4096)
        for wrong in (image + image, bytes(len(image))):
            with self.assertRaisesRegex(ValueError, "at [02] places"):
                table.app_page(wrong, machine.app)

    def test_spread_gives_measured_values_only(self):
        self.assertEqual(table.spread(range(1, 41)), dict(n=40, p50=20, p95=38, max=40))
        self.assertEqual(table.spread([3.14159]), dict(n=1, p50=3.14, p95=3.14, max=3.14))

    def test_a_run_reports_the_same_times_with_and_without_trees(self):
        """Only the order of the steps and the form of the report: nothing here is a time of a guest."""
        parent = Path(table.ROOT) / "build"
        parent.mkdir(exist_ok=True)
        for trees in (True, False):
            with self.subTest(trees=trees), tempfile.TemporaryDirectory(dir=parent) as temporary:
                directory = Path(temporary)
                rom = directory / "rom"
                rom.write_bytes(b"rom")
                process = Mock(pid=os.getpid(), returncode=33)
                process.poll.return_value = None
                machine = FakeMachine(None, None)

                def start(command, *, cwd, **_):
                    machine.directory = cwd
                    (cwd / "serial.txt").write_bytes(table.END)
                    return process

                class Any(dict):
                    __eq__ = lambda self, other: True
                manifest = {"format_app": {"name": "table-editor-app", "sha256": "a", "elf": {}}}
                stopped = dict.fromkeys(["serial"], lambda _: table.END)
                with patch.multiple(
                        table, BUILD=directory, source_hash=lambda: "a" * 64, environment=lambda: {"PATH": ""},
                        validate_build=lambda *_: manifest, firmware=lambda: (rom, rom), check_esp=Mock(),
                        check_image=Mock(), readonly_bytes=lambda _: 1, InputTimedQmp=lambda *_: machine,
                        snapshots=machine.screen, last_number=machine.number, **stopped,
                        crop=lambda *_: b"same", outcome=lambda _: Any(), fnv1a=lambda _: 0,
                        generate_oracle=lambda *_: dict(
                            command=[], exit=0, sha256={}, trees=dict.fromkeys(table.TREE_STATES, b"t" * 100),
                            frames=Mock(__getitem__=lambda *_: b"same"))), \
                        patch.object(table.subprocess, "check_output", return_value="0" * 40), \
                        patch.object(table.subprocess, "Popen", side_effect=start), \
                        patch.object(table.shutil, "which", return_value=str(rom)), \
                        patch.object(table.shutil, "copytree"), \
                        patch.object(table.volume_disk, "create_image"), \
                        patch.object(table.time, "sleep"), redirect_stdout(io.StringIO()) as printed:
                    result = table.run(timeout=60, bios_rom=rom, vga_rom=rom, trees=trees, measure=True)
                self.assertIsNone(result.get("error"))
                self.assertTrue(result["passed"])
                measured = json.loads(printed.getvalue())["measured"]
                self.assertEqual(measured, result["measured"])
                self.assertEqual(measured["trees"], trees)
                names = {name for name in measured if name.startswith("key_to")}
                both = {"key_to_answer_ms", "key_to_picture_ms"}
                more = {"key_to_tree_at_least_ms", "key_to_tree_at_most_ms"} if trees else set()
                self.assertEqual(names, both | more)
                for name in names:
                    self.assertEqual(measured[name]["n"], table.MEASURED_KEYS)
                self.assertEqual(measured.get("first_to_last_piece_ticks", {}).get("p50"), 7 if trees else None)


class FormatAppOptIn(unittest.TestCase):
    def test_native_builder_reports_ignored_flag_names_without_their_values(self):
        path = Path(table.ROOT) / "sdk/examples/table-editor/build.py"
        spec = importlib.util.spec_from_file_location("table_native_builder", path)
        builder = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(builder)
        ambient = {"CARGO_ENCODED_RUSTFLAGS": "private-test-value", "RUSTFLAGS": "other-private-test-value"}
        output = io.StringIO()
        with patch.object(builder, "toolchain_environment", return_value=dict(ambient)), \
                patch.object(builder, "path_remaps", return_value=[]), \
                patch.object(sys, "argv", [str(path), "clippy"]), \
                patch.object(builder.subprocess, "check_output", return_value=json.dumps({
                    "packages": [{"source": None, "manifest_path": str(path.with_name("Cargo.toml")),
                                  "targets": []}]})) as metadata, \
                patch.object(builder.subprocess, "run") as execute, redirect_stdout(output):
            execute.return_value.returncode = 0
            self.assertEqual(builder.main(), 0)
            self.assertFalse({"RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"} & metadata.call_args.kwargs["env"].keys())
        report = json.loads(output.getvalue())
        self.assertEqual(report.get("ignored_ambient_rustflags"), ["CARGO_ENCODED_RUSTFLAGS", "RUSTFLAGS"])
        for value in ambient.values():
            self.assertNotIn(value, output.getvalue())
        flags = execute.call_args.kwargs["env"]["CARGO_ENCODED_RUSTFLAGS"].split("\x1f")
        self.assertIn("no-redzone=yes", flags)
        self.assertIn("target-feature=-sse,-sse2,-sse3,-ssse3,-sse4.1,-sse4.2,-avx,-avx2", flags)
        self.assertFalse(any(value in flags for value in ambient.values()))

    def test_only_the_test_slot_starts_with_the_sample_table(self):
        path = Path(table.ROOT) / "sdk/examples/table-editor/build.py"
        spec = importlib.util.spec_from_file_location("table_native_builder", path)
        builder = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(builder)
        for arguments, features in (([], "native"), (["--sample"], "native,sample")):
            with patch.object(builder, "toolchain_environment", return_value={}), \
                    patch.object(builder, "path_remaps", return_value=[]), \
                    patch.object(sys, "argv", [str(path), "clippy", *arguments]), \
                    patch.object(builder.subprocess, "check_output", return_value=json.dumps({
                        "packages": [{"source": None, "manifest_path": str(path.with_name("Cargo.toml")),
                                      "targets": []}]})) as metadata, \
                    patch.object(builder.subprocess, "run") as execute, redirect_stdout(io.StringIO()):
                execute.return_value.returncode = 0
                self.assertEqual(builder.main(), 0)
                self.assertFalse({"RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"} & metadata.call_args.kwargs["env"].keys())
            command = execute.call_args.args[0]
            self.assertEqual(command[command.index("--features") + 1], features)
        source = (path.parent / "src/app.rs").read_text()
        self.assertEqual(source.count("Document::sample("), 1)
        self.assertRegex(source, r'if cfg!\(feature = "sample"\) \{\s+Document::sample\(')
        manifest = (path.parent / "Cargo.toml").read_text()
        self.assertNotRegex(manifest, r'(?m)^(?!sample = ).*"sample"')
        # The desktop build takes the sample table only for the TEST build that sends its tree (#1309).
        builder = (Path(table.ROOT) / "tools/build_materiaal.py").read_text()
        self.assertEqual([line.strip() for line in builder.splitlines() if "--sample" in line],
                         ['if package == "table-editor" and app_trees: command += ["--sample", "--send-trees"]'])

    def test_table_editor_needs_the_window_session_profile(self):
        with patch.dict(os.environ, {"NOS_FORMAT_APP": "table-editor"}), \
                patch.object(build, "source_hash", return_value="0" * 64), \
                patch.object(build, "ensure_lockfile"), \
                patch.object(build, "run_logged") as run_logged:
            with self.assertRaisesRegex(ValueError, "NOS_FORMAT_APP"):
                build.build(None, None)
            run_logged.assert_not_called()

    def test_app_trees_are_refused_outside_their_test_builds(self):
        for value in ("1", "yes", ""):
            with self.subTest(value=value), patch.dict(os.environ, {"BARYON_OS_APP_TREES": value}), \
                    patch.object(build, "source_hash", return_value="0" * 64), \
                    patch.object(build, "ensure_lockfile"), \
                    patch.object(build, "run_logged") as run_logged:
                os.environ.pop("NOS_FORMAT_APP", None)
                with self.assertRaisesRegex(ValueError, "BARYON_OS_APP_TREES"):
                    build.build(None, None)
                run_logged.assert_not_called()


class FailedSetupReport(unittest.TestCase):
    def test_reap_timeout_does_not_hide_primary_failure_or_skip_qmp_and_reports(self):
        parent = Path(table.ROOT) / "build"
        parent.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=parent) as tmp:
            directory = Path(tmp)
            (directory / "esp").mkdir()
            rom = directory / "rom"
            rom.write_bytes(b"host fixture only")
            summary = directory / "table-editor-report.json"
            summary.write_text('{"passed": true}')
            process = Mock(returncode=None)
            process.poll.return_value = None
            process.wait.side_effect = table.subprocess.TimeoutExpired("guest", 5)
            control = Mock(trace=[])
            control.close.side_effect = OSError("close failed")
            app = {"name": "table-editor-app", "sha256": "1" * 64, "elf": {"segments": []}}
            oracle = {"command": [], "exit": 0, "sha256": "2" * 64}
            with (patch.object(table, "BUILD", directory),
                  patch.object(table, "source_hash", return_value="a" * 64),
                  patch.object(table.subprocess, "check_output", return_value="0" * 40),
                  patch.object(table, "validate_build", return_value={"format_app": app}),
                  patch.object(table, "environment", return_value={"PATH": ""}),
                  patch.object(table.shutil, "which", return_value=str(rom)),
                  patch.object(table, "firmware", return_value=(rom, rom)),
                  patch.object(table, "generate_oracle", return_value=oracle),
                  patch.object(table, "check_esp"), patch.object(table, "check_image"),
                  patch.object(table.volume_disk, "create_image"),
                  patch.object(table.subprocess, "Popen", return_value=process) as launch,
                  patch.object(table, "InputTimedQmp", return_value=control),
                  patch.object(table, "serial", side_effect=ValueError("initial frame failed"))):
                result = table.run(timeout=30, bios_rom=rom, vga_rom=rom)
            process.kill.assert_called_once_with()
            process.wait.assert_called_with(timeout=5)
            control.close.assert_called_once_with()
            self.assertFalse(result["passed"])
            self.assertIsNone(result["raw_qemu_exit"])
            self.assertEqual(result["error"], "ValueError: initial frame failed")
            self.assertEqual(result["cleanup_errors"], ["process: TimeoutExpired", "QMP: OSError"])
            self.assertEqual(json.loads(summary.read_text()), result)
            self.assertEqual(Path(result["run_directory"]).parent, Path("run"))
            self.assertEqual(launch.call_args.args[0][0], str(rom))
            self.assertEqual(result["command"], [rom.name, *launch.call_args.args[0][1:]])
            self.assertNotIn(str(directory), json.dumps(result))
            self.assertEqual(json.loads((directory / result["run_directory"] / "result.json").read_text()), result)

    def test_setup_cannot_restart_the_deadline(self):
        parent = Path(table.ROOT) / "build"
        parent.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=parent) as tmp:
            directory = Path(tmp)
            with (patch.object(table, "BUILD", directory),
                  patch.object(table.time, "monotonic", side_effect=[10, 41, 42]),
                  patch.object(table, "source_hash", return_value="a" * 64),
                  patch.object(table.subprocess, "check_output", return_value="0" * 40),
                  patch.object(table, "validate_build", return_value={}),
                  patch.object(table, "environment", return_value={"PATH": ""}),
                  patch.object(table.shutil, "which", return_value=sys.executable),
                  patch.object(table, "firmware", return_value=(directory / "code", directory / "vars")),
                  patch.object(table, "generate_oracle") as oracle,
                  patch.object(table.subprocess, "Popen") as native):
                result = table.run(timeout=30, bios_rom=directory / "bios", vga_rom=directory / "vga")
            self.assertFalse(result["passed"])
            self.assertIn("TimeoutError", result["error"])
            self.assertEqual(result["duration_s"], 32)
            oracle.assert_not_called()
            native.assert_not_called()

    def test_setup_errors_replace_an_old_pass_without_starting_qemu(self):
        """Injected host failures must publish current false, never stale true."""
        parent = Path(table.ROOT) / "build"
        parent.mkdir(exist_ok=True)
        for stage in ("build", "qemu", "oracle"):
            with self.subTest(stage=stage), tempfile.TemporaryDirectory(dir=parent) as temporary:
                directory = Path(temporary)
                summary = directory / "table-editor-report.json"
                summary.write_text(json.dumps({"passed": True, "old_result": True}))
                with patch.object(table, "BUILD", directory), \
                        patch.object(table, "source_hash", return_value="a" * 64), \
                        patch.object(table, "validate_build", side_effect=(
                            ValueError("bad build") if stage == "build" else None), return_value={}), \
                        patch.object(table, "environment", return_value={"PATH": ""}), \
                        patch.object(table.shutil, "which", return_value=(
                            None if stage == "qemu" else sys.executable)), \
                        patch.object(table, "firmware", return_value=(directory / "code", directory / "vars")), \
                        patch.object(table, "generate_oracle", side_effect=ValueError("bad oracle")), \
                        patch.object(table.subprocess, "check_output", return_value="0" * 40), \
                        patch.object(table.subprocess, "Popen") as native:
                    result = table.run(timeout=30, bios_rom=directory / "bios", vga_rom=directory / "vga")
                self.assertFalse(result["passed"])
                self.assertIn({"build": "bad build", "qemu": "Missing QEMU", "oracle": "bad oracle"}[stage],
                              result["error"])
                self.assertNotIn("old_result", result)
                self.assertEqual(json.loads(summary.read_text()), result)
                reports = list((directory / "run").glob("*/result.json"))
                self.assertEqual(len(reports), 1)
                self.assertEqual(json.loads(reports[0].read_text()), result)
                native.assert_not_called()


if __name__ == "__main__":
    unittest.main()
