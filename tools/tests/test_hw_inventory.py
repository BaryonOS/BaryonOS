"""HW-INV log conversion and QEMU-oracle evaluation (H06-T3); host-only, no hardware execution."""
import json
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import hw_inventory
import inventory_screen
import run_hw_inventory

# Marker lines of the native `iommu` case captured on 2026-11-24 (QEMU q35, TCG), with the
# line that the loader adds without a display.
# The lines between the PCI count and the end are of later runs with more devices, so they
# also name functions that this list does not have. The converter checks only their form.
# The CPU lines are of a run on 2027-01-01.
LOG = """\
This display cannot show the result. Only the serial port gets it.
BOOT:EBS_OK
KERNEL:ENTRY
BOOTINFO:OK
KS-01:PASS
KS-02:PASS
CPU:INTEL
CPU:VERSION:00000000000f6b01
CPU:MICROCODE:0000000000000001
CPU:GUEST
CPU:NOT_OPEN:RANDOM_NUMBERS:DIVISION:LFENCE
CPU:CLOSED:VECTOR_REGISTERS
CPU:MEASURE_NOT_ON:BRANCH_HISTORY
CPU:MICROCODE_TOO_OLD:BUFFERS:BETWEEN_PROGRAMS:KERNEL_BRANCHES:RETURNS:STORE_BYPASS
CPU:NEEDS_TABLES:KERNEL_MEMORY
CPU:LIMIT:TARGETS_IN_LINE
ACPI:DISCOVERY:MCFG_DMAR
DEVICE-EXECUTION:BLOCKED:ADAPTER_ABSENT
KS-03:PASS
M2:PASS
M1:PASS
HWINV:BEGIN
HWINV:CPUID:VENDOR=GenuineIntel:HYPERVISOR=1
HWINV:SECUREBOOT=ABSENT
HWINV:ACPI:DMAR=PRESENT:DRHD=1
HWINV:ACPI:TPM2=7:00000001fd210040
HWINV:ACPI:INTERRUPTS=CLOSABLE
HWINV:PCI:0000:00:00.0:8086:29c0:06:00:00:00
HWINV:PCI:0000:00:01.0:1af4:1001:01:00:00:00
HWINV:PCI:0000:00:06.0:1b36:000c:06:04:00:00
HWINV:PCI:0000:00:1f.0:8086:2918:06:01:00:02
HWINV:PCI:0000:00:1f.2:8086:2922:01:06:01:02
HWINV:PCI:0000:00:1f.3:8086:2930:0c:05:00:02
HWINV:PCI:0000:01:00.0:1b36:000d:0c:03:30:01
HWINV:PCI:COUNT=7
HWINV:UNIT:0:CAP=80d2008c22260286
HWINV:UNIT:0:ECAP=0000000000f00f4a
HWINV:DMAR:024:260100000000000000000000
HWINV:DMAR:030:00005000
HWINV:CFG:00:06.0:01:00100007
HWINV:PORT:00:06.0:010100:14:1
HWINV:ERRORS:00:06.0:0002:0000:0000
HWINV:ACS:00:06.0:005f:0000
HWINV:CFG:00:07.0:01:00100007
HWINV:PORT:00:07.0:020200:14:1
HWINV:ERRORS:00:07.0:0002:0000:0000
HWINV:ACS:00:07.0:005f:0000
HWINV:IOMMU:01:00.0:OK
HWINV:CFG:02:00.0:00:00100007
HWINV:IOMMU:02:00.0:OK
HWINV:MSIX:02:00.0:0040:00002000:00003000
HWINV:BAR:02:00.0:0:80000004
HWINV:LEGACY:01:00.0:UNCLEAR
HWINV:PASS
"""
QMP = {
    ("0000:00:00.0", "8086", "29c0", "06", "00"), ("0000:00:01.0", "1af4", "1001", "01", "00"),
    ("0000:00:06.0", "1b36", "000c", "06", "04"), ("0000:00:1f.0", "8086", "2918", "06", "01"),
    ("0000:00:1f.2", "8086", "2922", "01", "06"), ("0000:00:1f.3", "8086", "2930", "0c", "05"),
    ("0000:01:00.0", "1b36", "000d", "0c", "03"),
}


def edit(old: str, new: str) -> str:
    assert old in LOG, old
    return LOG.replace(old, new, 1)


class DetailLineTest(unittest.TestCase):
    def test_the_owner_of_a_usb_controller_is_two_registers_or_a_word(self):
        # QEMU has no such register, so no trial shows the two values.
        for value, valid in (("00010001:0000e001", True), ("ABSENT", True), ("UNCLEAR", True), ("00010001", False),
                             ("00010001:e001", False), ("00010001:0000e001:0", False), ("FIRMWARE", False)):
            line = f"HWINV:LEGACY:00:14.0:{value}"
            self.assertEqual(bool(run_hw_inventory.HWINV_DETAIL.fullmatch(line)), valid, line)
            self.assertEqual(bool(run_hw_inventory.SCREEN_LINES.fullmatch(line)), valid, line)


class ReportingTest(unittest.TestCase):
    def test_interrupted_inventory_keeps_local_paths_out_of_both_reports(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            build, runs = root / "build", root / "runs"
            loader = build / "esp/EFI/BOOT/BOOTX64.EFI"
            loader.parent.mkdir(parents=True)
            kernel = build / "esp/kernel.elf"
            loader.write_bytes(b"loader")
            kernel.write_bytes(b"kernel")
            runner = run_hw_inventory
            runner.save_json(build / "manifest.json", dict(
                kernel_feature="native-hw-inventory", loader_feature="hw-inventory",
                source_sha256="fixture", kernel=dict(sha256=runner.sha256(kernel)),
                loader=dict(sha256=runner.sha256(loader))))
            qemu = root / "qemu-system-x86_64"
            with (patch.object(runner, "source_hash", return_value="fixture"),
                  patch.object(runner, "firmware", return_value=(kernel, loader)),
                  patch.object(runner, "environment", return_value={"PATH": ""}),
                  patch.object(runner.shutil, "which", return_value=str(qemu)),
                  patch.object(runner.subprocess, "check_output", return_value="fixture"),
                  patch.object(runner.subprocess, "Popen") as launch,
                  patch.object(runner, "open_qmp", side_effect=OSError(f"unavailable: {runs}/qmp.sock"))):
                launch.return_value.returncode = 1
                report = runner.run_case("plain", build_directory=build, run_root=runs)
            self.assertFalse(report["passed"])
            self.assertIn("unavailable", report["error"])
            self.assertEqual(launch.call_args.args[0][0], str(qemu))
            directory = launch.call_args.kwargs["cwd"]
            self.assertEqual(report["run_directory"], directory.name)
            self.assertEqual(report["command"], [qemu.name, *launch.call_args.args[0][1:]])
            self.assertEqual(report["firmware"], dict(code=kernel.name, code_sha256=runner.sha256(kernel)))
            for path in (directory / "result.json", build / "hw-inventory-plain-result.json"):
                self.assertEqual(json.loads(path.read_text()), report)
                self.assertNotIn(str(root), path.read_text())


class ConvertTest(unittest.TestCase):
    def test_complete_log_converts_to_schema_2(self):
        inventory = hw_inventory.inventory_from_log(LOG.replace("\n", "\r\n"))
        self.assertEqual(inventory["schema"], 2)
        self.assertEqual(inventory["kind"], "baryonos-hw-inventory")
        self.assertEqual(inventory["cpuid"], {"vendor": "GenuineIntel", "hypervisor_bit": True})
        self.assertEqual(inventory["secure_boot"], "unknown")
        self.assertEqual(inventory["acpi"], {"dmar": "present", "drhd_units": 1})
        self.assertEqual(len(inventory["pci"]), 7)
        self.assertEqual(inventory["pci"][-1], {"address": "0000:01:00.0", "vendor": "1b36", "device": "000d",
                                                "class": "0c", "subclass": "03", "prog_if": "30",
                                                "revision": "01"})

    def test_incomplete_or_inconsistent_logs_are_rejected(self):
        cases = {
            "failure marker": LOG + "HWINV:FAIL:PCI_LIMIT\n",
            "prefixed failure marker": LOG + "fw: HWINV:FAIL:PCI_LIMIT\n",
            "kernel panic": LOG + "firmware: KERNEL_PANIC\n",
            "m1 failure": LOG + "M1:FAIL:X\n",
            "m2 panic line": LOG + "M2:PANIC_LINE:42\n",
            "embedded PCI marker": LOG + "fw: HWINV:PCI:0000:02:00.0:8086:1234:02:00:00:00\n",
            "count mismatch": edit("COUNT=7", "COUNT=6"),
            "duplicate address": edit("HWINV:PCI:0000:00:1f.3:8086:2930", "HWINV:PCI:0000:00:1f.2:8086:2930"),
            "order": edit("HWINV:CPUID:VENDOR=GenuineIntel:HYPERVISOR=1\nHWINV:SECUREBOOT=ABSENT",
                          "HWINV:SECUREBOOT=ABSENT\nHWINV:CPUID:VENDOR=GenuineIntel:HYPERVISOR=1"),
            "missing TPM line": edit("HWINV:ACPI:TPM2=7:00000001fd210040\n", ""),
            "missing interrupts line": edit("HWINV:ACPI:INTERRUPTS=CLOSABLE\n", ""),
            "unknown interrupts answer": edit("=CLOSABLE", "=CLOSED"),
            "TPM without place": edit("=7:00000001fd210040", "=7"),
            "short TPM place": edit("=7:0", "=7:"),
            "absent with units": edit("DMAR=PRESENT:DRHD=1", "DMAR=ABSENT:DRHD=1"),
            "uppercase hex": edit("8086:29c0", "8086:29C0"),
            "missing pass": edit("HWINV:PASS\n", ""),
            "second begin": LOG + "HWINV:BEGIN\n",
            "malformed detail": edit("ACS:00:07.0:005f:0000", "ACS:00:07.0:5f:0"),
            "detail before the count": edit("HWINV:PCI:COUNT=7\n", "HWINV:MORE\nHWINV:PCI:COUNT=7\n"),
            "function after the count": edit("HWINV:PCI:COUNT=7\n", "HWINV:PCI:COUNT=7\nHWINV:PCI:0000:03:00.0:8086:1234:02:00:00:00\n"),
            "foreign line": edit("HWINV:PCI:COUNT=7", "HWINV:EXTRA\nHWINV:PCI:COUNT=7"),
        }
        for name, text in cases.items():
            with self.subTest(name), self.assertRaises(hw_inventory.InventoryLogError):
                hw_inventory.inventory_from_log(text)


class FixtureTest(unittest.TestCase):
    """H06-T5 terminal fixtures: markers in order, protocol failure, no exit port."""
    PANIC = "BOOT:EBS_OK\nKERNEL:ENTRY\nBOOTINFO:OK\nM2:PANIC_LINE:0000000310\nM1:FAIL:KERNEL_PANIC\n"
    M2 = "BOOT:EBS_OK\nKERNEL:ENTRY\nBOOTINFO:OK\nM2:FAULT:KERNEL_UD:PASS\nM2:FAIL:KERNEL_EXCEPTION\n"

    def failed(self, text, fixture, alive=True):
        return {n for n, ok in run_hw_inventory.evaluate_fixture(text, fixture, alive).items() if not ok}

    def test_expected_terminal_logs_pass(self):
        self.assertEqual(self.failed(self.PANIC, "panic"), set())
        self.assertEqual(self.failed(self.M2, "m2-fault"), set())
        self.assertEqual(self.failed("M2:PASS\nM1:PASS\nHWINV:BEGIN\nHWINV:FAIL:FIXTURE\n", "hwinv-fail"), set())
        self.assertEqual(self.failed("BdsDxe: loading\nStopped before the program began: KERNEL_OPEN\nM1:FAIL:KERNEL_OPEN\n", "missing-kernel"), set())

    def test_each_check_detects_its_own_deviation(self):
        self.assertEqual(self.failed(self.PANIC, "panic", alive=False), {"halted_without_exit_port"})
        self.assertEqual(self.failed(self.PANIC.replace("M2:PANIC_LINE:0000000310\n", ""), "panic"),
                         {"fixture_markers_in_order"})
        self.assertEqual(self.failed(self.PANIC + "HWINV:PASS\n", "panic"), {"no_hwinv_pass"})
        # M2:FAIL is a protocol failure marker since HW-INV v3.
        self.assertNotIn("protocol_failure_recognised", self.failed(self.M2, "m2-fault"))
        self.assertIn("M2:FAIL", hw_inventory.FAILURES)
        self.assertEqual(self.failed("M2:FAULT:KERNEL_UD:PASS\nM2:FAIL_X\n".replace("M2:FAIL_X", "OTHER"), "m2-fault"),
                         {"fixture_markers_in_order", "protocol_failure_recognised"})

    def test_full_line_markers_need_an_exact_line(self):
        # A longer line that merely starts with a full-line marker must not satisfy it.
        for good, bad in (("M2:PASS\n", "M2:PASSED\n"), ("HWINV:BEGIN\n", "HWINV:BEGIN_X\n"),
                          ("HWINV:FAIL:FIXTURE\n", "HWINV:FAIL:FIXTURE2\n")):
            log = "M2:PASS\nM1:PASS\nHWINV:BEGIN\nHWINV:FAIL:FIXTURE\n".replace(good, bad, 1)
            self.assertIn("fixture_markers_in_order", self.failed(log, "hwinv-fail"), bad)
        self.assertIn("fixture_markers_in_order",
                      self.failed(self.PANIC.replace("BOOTINFO:OK\n", "BOOTINFO:OK_X\n"), "panic"))
        self.assertIn("fixture_markers_in_order",
                      self.failed("BdsDxe: loading\nM1:FAIL:KERNEL_OPEN_X\n", "missing-kernel"))

    def test_value_markers_need_a_value(self):
        self.assertIn("fixture_markers_in_order",
                      self.failed(self.PANIC.replace("M2:PANIC_LINE:0000000310\n", "M2:PANIC_LINE:\n"), "panic"))
        self.assertTrue(run_hw_inventory.marker_matches("M2:PANIC_LINE:0000000310", "M2:PANIC_LINE:"))
        self.assertFalse(run_hw_inventory.marker_matches(" M2:PASS", "M2:PASS"))


class SerialTimeoutFixtureTest(unittest.TestCase):
    """H06-T7: the timed-out write leaves a truncated block that the protocol rejects."""
    LOG = "M2:PASS\nM1:PASS\nHWINV:BEGIN\nHWINV:FIXTURE:SERIAL_TIMEOUT_ARMED\n"

    def failed(self, text, alive=True):
        return {n for n, ok in run_hw_inventory.evaluate_fixture(text, "serial-timeout", alive).items() if not ok}

    def test_truncated_log_passes(self):
        self.assertEqual(self.failed(self.LOG), set())

    def test_each_check_detects_its_own_deviation(self):
        self.assertEqual(self.failed(self.LOG, alive=False), {"halted_without_exit_port"})
        # The write after the injection reached the UART: the timeout did not fire.
        self.assertEqual(self.failed(self.LOG + "HWINV:CPUID:VENDOR=AuthenticAMD:HYPERVISOR=0\n"),
                         {"silent_after_injection"})
        # A failure marker is not the expected rejection reason for a silent timeout.
        self.assertEqual(self.failed(self.LOG + "HWINV:FAIL:X\n"),
                         {"silent_after_injection", "protocol_failure_recognised"})
        # A repeated armed marker must not hide output that followed the first one.
        self.assertEqual(self.failed(self.LOG + "HWINV:CPUID:X\nHWINV:FIXTURE:SERIAL_TIMEOUT_ARMED\n"),
                         {"silent_after_injection"})
        self.assertEqual(self.failed(self.LOG.replace("HWINV:FIXTURE:SERIAL_TIMEOUT_ARMED\n", "")),
                         {"fixture_markers_in_order", "silent_after_injection"})

    def test_cpu_halted_reads_hmp_info_registers(self):
        class Control:
            def __init__(self, reply):
                self.reply = reply

            def command(self, name, arguments=None):
                assert (name, arguments) == ("human-monitor-command", {"command-line": "info registers"})
                return self.reply

        self.assertTrue(run_hw_inventory.cpu_halted(Control("EFL=00000006 [-----P-] CPL=0 II=0 A20=1 SMM=0 HLT=1\r\n")))
        self.assertFalse(run_hw_inventory.cpu_halted(Control("EFL=00000006 [-----P-] CPL=0 II=0 A20=1 SMM=0 HLT=0\r\n")))


class OpenQmpTest(unittest.TestCase):
    """The paused-guest QMP bootstrap gets exactly one reconnect, and only while QEMU runs."""

    class Process:
        def __init__(self, alive):
            self.alive = alive

        def poll(self):
            return None if self.alive else 1

    def run_with(self, outcomes, alive=True):
        calls = []

        def fake(path, deadline, process):
            calls.append(path)
            outcome = outcomes[len(calls) - 1]
            if isinstance(outcome, Exception):
                raise outcome
            return outcome

        with patch("run_graphics.Qmp", side_effect=fake):
            deadline = time.monotonic() + 10
            return run_hw_inventory.open_qmp(Path("q.sock"), deadline, self.Process(alive)), len(calls)

    def test_first_success_needs_one_attempt(self):
        self.assertEqual(self.run_with(["control"]), (("control", 1), 1))

    def test_missing_greeting_reconnects_once(self):
        self.assertEqual(self.run_with([ValueError("Missing QMP greeting"), "control"]), (("control", 2), 2))

    def test_invalid_reply_is_never_retried(self):
        with self.assertRaisesRegex(ValueError, "malformed"):
            self.run_with([ValueError("malformed QMP reply"), "control"])

    def test_second_failure_is_raised(self):
        with self.assertRaisesRegex(ValueError, "greeting"):
            self.run_with([ValueError("Missing QMP greeting"), ValueError("Missing QMP greeting")])

    def test_exited_qemu_is_not_retried(self):
        with self.assertRaisesRegex(RuntimeError, "socket"):
            self.run_with([RuntimeError("QEMU did not open its private QMP socket")], alive=False)

    def test_other_errors_are_not_retried(self):
        with self.assertRaises(TimeoutError):
            self.run_with([TimeoutError("deadline")])


class EvaluateTest(unittest.TestCase):
    def test_captured_iommu_log_passes_every_oracle(self):
        checks, inventory, error = run_hw_inventory.evaluate(LOG, "iommu", QMP, True)
        self.assertIsNone(error)
        self.assertIsNotNone(inventory)
        self.assertEqual({name for name, ok in checks.items() if not ok}, set())

    def test_each_oracle_detects_its_own_deviation(self):
        def failed(text=LOG, case="iommu", qmp=QMP, alive=True):
            checks, _, _ = run_hw_inventory.evaluate(text, case, qmp, alive)
            return {name for name, ok in checks.items() if not ok}

        self.assertEqual(failed(qmp=QMP - {("0000:01:00.0", "1b36", "000d", "0c", "03")}),
                         {"pci_equals_qmp_query_pci"})
        self.assertEqual(failed(text=LOG.split("\n", 1)[1]), {"loader_names_missing_picture"})
        self.assertEqual(failed(case="screen"), {"loader_names_missing_picture"})
        self.assertEqual(failed(qmp=None), {"pci_equals_qmp_query_pci"})
        self.assertEqual(failed(alive=False), {"halted_without_exit_port"})
        self.assertEqual(failed(case="plain"),
                         {"cpuid_matches_configuration", "dmar_matches_configuration", "kernel_acpi_marker",
                          "tpm_matches_configuration", "interrupts_match_configuration",
                          "details_match_configuration", "processor_plan_fails_closed"})
        self.assertEqual(failed(text=edit("CPU:MICROCODE_TOO_OLD:BUFFERS:BETWEEN_PROGRAMS:", "CPU:CLOSED:BETWEEN_PROGRAMS:")),
                         {"processor_plan_fails_closed"})
        for line in ("ACS:00:07.0:005f:0000", "IOMMU:02:00.0:OK"):
            self.assertEqual(failed(text=edit(f"HWINV:{line}\n", "")), {"details_match_configuration"})
        self.assertEqual(failed(text=edit("SECUREBOOT=ABSENT", "SECUREBOOT=1")), {"secure_boot_not_claimed"})
        self.assertIn("no_failure_marker", failed(text=LOG.replace("M1:PASS", "M1:FAIL:X")))
        self.assertIn("no_failure_marker", failed(text=LOG + "fw KERNEL_PANIC\n"))
        self.assertIn("single_ebs", failed(text="BOOT:EBS_OK\n" + LOG))

    def test_a_physical_looking_inventory_would_not_be_flagged_virtual(self):
        physical = (LOG.replace("HYPERVISOR=1", "HYPERVISOR=0")
                    .replace(":1af4:", ":10ec:").replace(":1b36:", ":8086:"))
        qmp = {(a, {"1af4": "10ec", "1b36": "8086"}.get(v, v), d, c, s) for a, v, d, c, s in QMP}
        checks, _, _ = run_hw_inventory.evaluate(physical, "iommu", qmp, True)
        self.assertFalse(checks["rejected_as_virtual_capture"])

    def test_query_pci_walk_includes_functions_behind_bridges(self):
        reply = [{"bus": 0, "devices": [
            {"bus": 0, "slot": 6, "function": 0, "class_info": {"class": 0x0604},
             "id": {"vendor": 0x1b36, "device": 0x000c},
             "pci_bridge": {"bus": {"number": 1}, "devices": [
                 {"bus": 1, "slot": 0, "function": 0, "class_info": {"class": 0x0c03},
                  "id": {"vendor": 0x1b36, "device": 0x000d}}]}}]}]
        self.assertEqual(run_hw_inventory.qmp_functions(reply), {
            ("0000:00:06.0", "1b36", "000c", "06", "04"), ("0000:01:00.0", "1b36", "000d", "0c", "03")})


class ScreenTest(unittest.TestCase):
    """The reader against a picture made here, and the checks that use its result."""
    HEADER = ["BARYON OS HARDWARE INVENTORY", run_hw_inventory.DONE, ""]

    @staticmethod
    def picture(width, height, scale, header, rows):
        shapes = {letter: bits for bits, letter in inventory_screen.glyphs().items()}
        pixels = bytearray(width * height * 3)
        per_column = (height - 16) // (9 * scale) - 3
        places = [(8, 8 + line * 9 * scale, text) for line, text in enumerate(header)]
        places += [(8 + index // per_column * 300 * scale, 8 + (3 + index % per_column) * 9 * scale, text)
                   for index, text in enumerate(rows)]
        for x, y, text in places:
            for at, letter in enumerate(text):
                for row, bits in enumerate(shapes[letter]):
                    for place in range(5 * scale):
                        if bits >> (4 - place // scale) & 1:
                            for line in range(scale):
                                start = ((y + row * scale + line) * width + x + at * 6 * scale + place) * 3
                                pixels[start:start + 3] = b"\xff" * 3
        return width, height, bytes(pixels)

    def test_text_comes_back_from_the_pixels_in_every_size_and_column(self):
        # A longer line comes in two rows, as below.
        log = [line.upper() for line in LOG.splitlines()[1:] if len(line) <= 48]
        for size in ((640, 480, 1), (1280, 800, 2), (1920, 1080, 3)):
            with self.subTest(size=size):
                # As many rows as the largest letters leave room for.
                text = (log * 2)[:70]
                shown = inventory_screen.screen_text(*self.picture(*size, self.HEADER, text))
                self.assertEqual(shown, (self.HEADER, text))
        long = "A" * 60
        shown = inventory_screen.screen_text(*self.picture(640, 480, 1, self.HEADER, [long[:48], "  " + long[48:], "B"]))
        self.assertEqual(shown[1], [long, "B"])
        self.assertIsNone(inventory_screen.screen_text(640, 480, bytes(640 * 480 * 3)))
        self.assertIsNone(inventory_screen.screen_text(4, 4, bytes(48)))

    def test_every_glyph_has_its_own_shape(self):
        # The font uses "?" for a byte without a shape, and so does the reader.
        self.assertEqual(sorted(inventory_screen.glyphs().values()),
                         sorted(chr(code) for code in range(32, 127) if not 97 <= code <= 122 and code != 63))

    def test_checks_fail_on_each_difference(self):
        def failed(header, log, text=LOG, qmp=QMP):
            checks = run_hw_inventory.evaluate_screen((header, log), text, run_hw_inventory.DONE, qmp,
                                                      run_hw_inventory.CASES["iommu"])
            return {name for name, ok in checks.items() if not ok}

        log = [line.upper() for line in LOG[LOG.index("KERNEL:ENTRY"):].splitlines()]
        self.assertEqual(failed(self.HEADER, log), set())
        self.assertEqual(failed(self.HEADER, log, text=""), set())
        self.assertEqual(failed([self.HEADER[0], run_hw_inventory.STOPPED, ""], log), {"screen_status"})
        self.assertEqual(failed(self.HEADER, log[:-1]), {"screen_equals_serial_log"})
        self.assertEqual(failed(self.HEADER, log[:-1], text=""),
                         {"screen_markers_in_order", "screen_inventory_complete"})
        self.assertEqual(failed(self.HEADER, log, qmp=QMP - {min(QMP)}), {"screen_pci_equals_qmp_query_pci"})
        for part in ("HWINV:CPUID", "HWINV:SECUREBOOT", "HWINV:ACPI:DMAR", "HWINV:ACPI:TPM2",
                     "HWINV:ACPI:INTERRUPTS"):
            without = [line for line in log if not line.startswith(part)]
            self.assertEqual(failed(self.HEADER, without, text=""), {"screen_inventory_complete"})
        lost = [line for line in log if "29C0" not in line]
        self.assertEqual(failed(self.HEADER, lost, text=""),
                         {"screen_pci_equals_qmp_query_pci", "screen_inventory_complete"})
        self.assertEqual(failed(self.HEADER, ["HWINV:DISK:NAME=EXAMPLE", *log], text=""),
                         {"screen_shows_known_lines_only"})
        self.assertEqual(run_hw_inventory.evaluate_screen(None, LOG, run_hw_inventory.DONE, QMP, {}),
                         {"screen_readable": False})


if __name__ == "__main__":
    unittest.main()
