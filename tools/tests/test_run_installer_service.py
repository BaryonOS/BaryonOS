"""The disk of a power cut, made from QEMU's log of writes and flushes."""
from pathlib import Path
import struct
import sys
import tempfile
import threading
import unittest.mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_installer_service as runner

WRITES = [(0, b"a"), (1, b"b"), None, (2, b"c"), (3, b"d"), (4, b"e"), None]


def log(requests, magic=0x6A736677736872, flags=0) -> bytes:
    data = struct.pack("<QQQI", magic, 1, len(requests), 512).ljust(512, b"\0")
    for request in requests:
        first, content = request or (0, b"")
        data += struct.pack("<QQQQ", first, len(content), flags if request else 1, 0).ljust(512, b"\0")
        data += content * 512
    return data


class Target(unittest.TestCase):
    def test_empty_nvme_scan_covers_the_target_in_order(self):
        def read(cid, sector):
            return f"pci_nvme_read cid {cid} nsid 1 nlb 256 count 131072 lba {sector:#x}\n"

        size = 3 * 131072
        first, middle, last = read(7, 0), read(8, 256), read(9, 512)

        def check(data):
            with tempfile.TemporaryDirectory() as temporary:
                directory = Path(temporary)
                trace = directory / "target-reads.txt"
                trace.write_text(data, encoding="ascii")
                try:
                    runner.check_empty_scan(directory, size)
                finally:
                    saved = directory / "first-install.trace"
                    self.assertEqual(saved.read_text(encoding="ascii"), data)
                    self.assertFalse(trace.exists())

        check(read(1, 0) + first + middle + last + read(10, 0))
        check(read(65534, 0) + read(0, 256) + read(1, 512))
        prefix = "1234@1735689600.123456:"
        check(prefix + first + prefix + middle + prefix + last)
        for bad in (prefix + first + prefix + middle + prefix + middle,
                    first + "unrelated:" + middle + last,
                    first * 3, first + last + middle, first + middle + middle,
                    first + read(8, 257) + last, first + read(7, 256) + last,
                    read(65535, 0) + read(0, 256) + read(1, 512),
                    first + middle.replace("nsid 1", "nsid 2") + last,
                    first + middle.replace("131072", "512") + last):
            with self.subTest(trace=bad):
                self.assertEqual(runner.long_reads(bad), 3)
                with self.assertRaisesRegex(ValueError, "contiguous"):
                    check(bad)

    def test_service_refusal_must_be_the_only_outcome(self):
        token = b"BOOT:INSTALLER:TOKEN\r\n"
        exit_boot = b"BOOT:EBS_OK\n"
        stop = b"WINDOW:FAIL:SERVICES_ON_MEDIUM\n"
        refused = runner.medium.services_refused
        self.assertTrue(refused(token + exit_boot + stop))
        self.assertFalse(refused(token + stop + exit_boot))
        for extra in (stop, b"BOOT:INSTALLER:NO_TOKEN:1\n", b"KS-01:PASS\n", b"INSTALLER:START\n",
                      b"TEST:INSTALLER_GRANT_ANSWERED\n", b"WINDOW:FAIL:OTHER\n", b"KERNEL:PANIC\n"):
            with self.subTest(extra=extra):
                self.assertFalse(refused(token + exit_boot + extra + stop))

    def test_a_tpm_is_held_also_when_qemu_makes_its_serial_file_late(self):
        with tempfile.TemporaryDirectory() as directory:
            held, process = unittest.mock.Mock(answers=threading.Event()), unittest.mock.Mock()
            held.answers.set()
            starts = iter((None, None))

            def poll():
                if next(starts, "made") == "made":
                    (Path(directory) / "serial.txt").write_bytes(runner.SETTING_UP)

            process.poll.side_effect = poll
            runner.NoAnswer(held, Path(directory), float("inf"), None)(b"", process)
            self.assertFalse(held.answers.is_set())

    def test_preview_waits_for_the_prompt_and_never_repeats_a_key(self):
        qmp = unittest.mock.Mock()
        qmp.command.return_value = {}
        preview = runner.medium.Prepare(Path("."), 60, lambda *_: (qmp, None))
        preview(b"BOOT:MEDIUM:READY\n", None)
        ready = b"BOOT:INSTALLER_PREVIEW:READY\n"
        preview(ready[:-1], None)
        preview(ready + ready, None)
        preview(ready + b"BOOT:INSTALLER_PREVIEW:CANCELLED\n", None)
        preview(ready + runner.medium.CONTINUE, None)
        preview(b"BOOT:EBS_OK\n", None)
        preview(ready + b"BOOT:FAIL:DISK\n", None)
        preview(ready + b"foo" + runner.medium.CONTINUE + b"\nBOOT:EBS_OK\n", None)
        qmp.command.assert_not_called()
        preview(ready, None)
        preview(ready + b"BOOT:INSTALLER_PREVIEW:CONTINUE\n", None)
        qmp.command.assert_called_once_with("send-key", {"keys": [{"type": "qcode", "data": "f8"}],
                                                       "hold-time": 50})

    def test_disk_interaction_waits_for_a_complete_continuation(self):
        qmp, after = unittest.mock.Mock(), unittest.mock.Mock()
        qmp.command.return_value = {}
        preview = runner.medium.preparing(lambda *_: after)(Path("."), 60)
        preview.connect = lambda *_: (qmp, None)
        ready = runner.medium.READY + b"\n"
        preview(ready, None)
        preview(ready + runner.medium.CONTINUE, None)
        preview(ready + b"trace\r" + runner.medium.CONTINUE + b"\nBOOT:EBS_OK\n", None)
        preview(ready + b"BOOT:EBS_OK\n" + runner.medium.CONTINUE + b"\n", None)
        preview(ready + runner.medium.CONTINUE + b"\nBOOT:FAIL:DISK\n", None)
        after.assert_not_called()
        complete = ready + runner.medium.CONTINUE + b"\nBOOT:EBS_OK\nINSTALLER:ST"
        preview(complete, None)
        after.assert_called_once_with(complete, None)

    def test_tpm_launch_keeps_the_checked_environment_private(self):
        tpm = runner.run_tpm
        base = {"PATH": "selected", "LD_LIBRARY_PATH": "original"}
        with tempfile.TemporaryDirectory() as folder, \
                unittest.mock.patch.object(tpm, "LOCAL", Path(folder)), \
                unittest.mock.patch.object(tpm, "environment", side_effect=AssertionError):
            binary = Path(folder) / "swtpm-native/usr/bin/swtpm"
            binary.parent.mkdir(parents=True)
            binary.touch()
            (binary.parent.parent / "lib").mkdir()
            selected, child = tpm.swtpm(base)
            self.assertEqual(selected, binary)
            self.assertEqual(child["PATH"], "selected")
            self.assertNotEqual(child["LD_LIBRARY_PATH"], base["LD_LIBRARY_PATH"])
            self.assertEqual(base["LD_LIBRARY_PATH"], "original")
            self.assertEqual(tpm.swtpm(base | {"BARYON_SWTPM": __file__})[0], Path(__file__))
            with self.assertRaisesRegex(RuntimeError, "BARYON_SWTPM"):
                tpm.swtpm(base | {"BARYON_SWTPM": str(binary) + "-missing"})


    def test_installer_memory_replaces_only_the_default_size(self):
        layouts = runner.layouts
        devices = ["-device", "qemu-xhci,id=usb,addr=0x9"]
        with tempfile.TemporaryDirectory() as folder, \
                unittest.mock.patch.object(layouts, "environment", return_value={}) as discover, \
                unittest.mock.patch.object(layouts.subprocess, "Popen") as start, \
                unittest.mock.patch.object(layouts.preview, "QmpPipe"):
            for number, (options, size) in enumerate([({}, "256M"), ({"memory": "512M", "base_env": {"PATH": "selected"}}, "512M")]):
                with layouts.started(Path(folder), number, (), "qemu", 1, devices=devices, **options):
                    command = start.call_args.args[0]
                    self.assertEqual(command.count("-m"), 1)
                    self.assertEqual(command[command.index("-m") + 1], size)
                    self.assertEqual(command[-2:], devices)
                    self.assertEqual(start.call_args.kwargs["env"], options.get("base_env", {}))
            discover.assert_called_once_with()

    def test_a_request_to_the_sata_disk_is_found(self):
        with tempfile.TemporaryDirectory() as folder, unittest.mock.patch.object(runner, "SIZE", 1 << 20):
            bench = object.__new__(runner.Bench)
            bench.directory, bench.transport = Path(folder), "virtio"
            self.assertEqual(bench.add_sata(), [])
            bench.check_sata("none")
            bench.transport = "nvme-bridge"
            self.assertIn("ide-hd,drive=sata,bus=ide.0", bench.add_sata())
            bench.check_sata("quiet")
            bench.add_sata()
            (bench.directory / "sata.log").write_bytes(b"a flush")
            with self.assertRaises(ValueError):
                bench.check_sata("flushed")
            (bench.directory / "sata.log").unlink()
            bench.add_sata()
            with (bench.directory / "sata.img").open("r+b") as disk:
                disk.write(b"x")
            with self.assertRaises(ValueError):
                bench.check_sata("written")

    def test_only_the_disk_alone_gets_boot_priority(self):
        for target in ("virtio", "nvme", "nvme-bridge"):
            install = runner.target_device(target, True)
            alone = runner.target_device(target, False)
            self.assertNotIn("bootindex", " ".join(install))
            self.assertEqual(alone, install[:-1] + [install[-1] + ",bootindex=0"])
            self.assertTrue(install[-1].startswith("virtio-blk-pci," if target == "virtio" else "nvme,"))
            self.assertIn("drive=target", install[-1])
            self.assertEqual("intel-iommu" in " ".join(install), target != "virtio")
            self.assertIn("bus=bridge" if target == "nvme-bridge" else "addr=0x5" if target == "virtio" else "addr=0x8", install[-1])
            self.assertEqual("pcie-root-port" in " ".join(install), target == "nvme-bridge")
        with self.assertRaises(ValueError):
            runner.target_device("other", True)

    def test_a_matching_source_is_insufficient_for_another_disk_profile(self):
        with tempfile.TemporaryDirectory() as folder, unittest.mock.patch.object(runner.medium, "OUT", Path(folder)):
            path = Path(folder) / "build.json"
            path.write_text('{"source_sha256":"same","kernel_feature":"native-window-session-net",'
                            '"release_feature":"native-window-session-net"}')
            with self.assertRaises(RuntimeError):
                runner.medium.require_build("same", runner.FEATURE, account=True)
            runner.medium.require_build("same", runner.FEATURE)
            for source, profile in (("other", runner.FEATURE), ("same", runner.medium.FEATURE)):
                with self.assertRaises(RuntimeError):
                    runner.medium.require_build(source, profile)


    def test_account_release_cannot_supply_the_ordinary_disk_trial(self):
        with tempfile.TemporaryDirectory() as folder, unittest.mock.patch.object(runner.medium, "OUT", Path(folder)):
            path = Path(folder) / "build.json"
            path.write_text('{"source_sha256":"same","kernel_feature":"native-window-session-net",'
                            '"release_feature":"native-window-session-product"}')
            runner.medium.require_build("same", runner.FEATURE, account=True)
            with self.assertRaises(RuntimeError):
                runner.medium.require_build("same", runner.FEATURE)


class HelpCode(unittest.TestCase):
    def test_the_public_code_matches_the_refusal_before_scanning_any_disk(self):
        for reason, code in ((1, "C1"), (2, "C5"), (128, "D2")):
            check = runner.no_token(reason)
            lines = [runner.START[0], f"INSTALLER:NO_TOKEN:{reason:020d}",
                     f"INSTALLER:SUPPORT:{code}", runner.START[1]]

            def accepted(sequence):
                serial = ("\n".join(sequence) + "\n").encode()
                return check(None, serial, {"actions": [dict(picture="end")]})[0]

            self.assertTrue(accepted(lines))
            self.assertFalse(accepted(lines[:2] + lines[3:]))
            self.assertFalse(accepted(lines[:2] + ["INSTALLER:SUPPORT:C0", lines[3]]))
            self.assertFalse(accepted(lines + [runner.SEEN + "1"]))

    def test_enter_changes_the_page_and_escape_restores_the_refusal(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary)
            for name in ("before-2", "before-3", "end"):
                (path / f"start-no-token-{name}.ppm").write_bytes(b"refusal")
            with self.assertRaises(ValueError):
                runner.check_code_page(path)
            (path / "start-no-token-before-3.ppm").write_bytes(b"code")
            runner.check_code_page(path)
            (path / "start-no-token-end.ppm").write_bytes(b"code")
            with self.assertRaises(ValueError):
                runner.check_code_page(path)


class InstalledDisk(unittest.TestCase):
    @staticmethod
    def workspace(selected, top=184, cards=True, bottom=347, welcome_actions=(), panel=False):
        pixels = bytearray(1280 * 720 * 3)

        def line(x, y, width):
            start = (1280 * y + x) * 3
            pixels[start:start + width * 3] = bytes((173, 205, 246)) * width

        line(520, 690, 10)  # The taskbar alone does not identify a workspace.
        for x in selected:
            for y in range(top - 23, top - 20):
                line(x, y, 58 if x == 979 else 52)
        if cards:
            for x in (36, 660):
                line(x, top, 584)
                line(x, bottom, 584)
        if panel:
            for y in (261, 420):
                line(296, y, 688)
        for x in welcome_actions:
            for y in (337, 396):
                line(x, y, 312)
        return b"P6\n1280 720\n255\n" + pixels

    def test_account_workspace_requires_the_selected_mode_and_two_cards(self):
        check = runner.account_workspace
        self.assertTrue(check(self.workspace([1190], cards=False, welcome_actions=(308, 660), panel=True), welcome=True))
        self.assertFalse(check(self.workspace([1190], cards=False, welcome_actions=(308, 660)), welcome=True))
        for one in (308, 660):
            self.assertFalse(check(self.workspace([1190], cards=False, welcome_actions=(one,), panel=True), welcome=True))
        self.assertFalse(check(self.workspace([1190], bottom=243), welcome=True))
        self.assertFalse(check(self.workspace([1190]), welcome=True))
        self.assertTrue(check(self.workspace([1018]), welcome=False))
        for start in (979, 931):
            self.assertTrue(check(self.workspace([start], 200, bottom=439), welcome=False))
        for selected in ([], [1104], [1018, 1190]):
            for welcome in (True, False):
                self.assertFalse(check(self.workspace(selected), welcome=welcome))
        self.assertFalse(check(self.workspace([1018]), welcome=True))
        self.assertFalse(check(self.workspace([1190]), welcome=False))
        self.assertFalse(check(self.workspace([1190], cards=False), welcome=True))

    def test_no_keys_before_workspace_and_no_retained_login_picture(self):
        with tempfile.TemporaryDirectory() as folder:
            machine = unittest.mock.Mock(serial=Path(folder) / "serial.txt")
            machine.control.command.side_effect = lambda _, args: (Path(folder) / args["filename"]).write_bytes(
                self.workspace([1018]))

            def until(ready):
                if not ready():
                    raise TimeoutError

            machine.until.side_effect = until
            with self.assertRaises(TimeoutError):
                runner.open_account_files(machine, welcome=True)
            machine.keys.assert_not_called()
            runner.open_account_files(machine, welcome=False)
            machine.keys.assert_called_once_with("meta_l", "e")
            self.assertEqual(list(Path(folder).iterdir()), [])

    def test_capacity_is_a_separate_virtio_account_run(self):
        mock = unittest.mock
        args = ["installer", "--bios-rom", "bios", "--vga-rom", "vga", "--disk-32-gib"]
        for invalid in ([], ["--account", "--target", "nvme"], ["--account", "--timeout", "301"]):
            with mock.patch.object(sys, "argv", args + invalid), mock.patch.object(sys, "stderr"), \
                    self.assertRaises(SystemExit) as exc:
                runner.main()
            self.assertEqual(exc.exception.code, 2)
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(runner.medium, "OUT", Path(folder)), \
                mock.patch.object(runner.medium, "require_build"), mock.patch.object(runner, "run") as run, \
                mock.patch.object(runner, "source_hash", return_value="fixed"), \
                mock.patch.object(runner, "environment", return_value={"PATH": ""}), \
                mock.patch.object(runner.shutil, "which", return_value="qemu"), \
                mock.patch.object(runner, "save_json") as save, mock.patch.object(sys, "stdout"):
            for options, size, name in (([], runner.SIZE, "account.json"),
                                        (["--disk-32-gib"], 32 << 30, "account-32-gib.json")):
                with mock.patch.object(sys, "argv", args[:-1] + ["--account", *options]):
                    self.assertEqual(runner.main(), 0)
                self.assertEqual(run.call_args.kwargs["size"], size)
                self.assertEqual(run.call_args.args[6], "virtio")
                self.assertTrue(run.call_args.kwargs["account"])
                self.assertEqual(save.call_args.args[1]["target"], "virtio")
                self.assertEqual(save.call_args.args[1]["target_bytes"], size)
                self.assertEqual(save.call_args.args[0], Path(folder) / name)

    def test_recovery_clone_preserves_holes_and_bytes_without_overwriting(self):
        with tempfile.TemporaryDirectory() as folder:
            source, clone = Path(folder) / "original", Path(folder) / "copy"
            with source.open("xb") as file:
                file.write(b"first")
                file.seek(4 << 20)
                file.write(b"last")
                file.truncate(8 << 20)
            runner.clone_disk(source, clone)
            self.assertEqual(runner.install_disk.digest(source), runner.install_disk.digest(clone))
            if source.stat().st_blocks * 512 < source.stat().st_size:
                self.assertLess(clone.stat().st_blocks * 512, clone.stat().st_size)
            with self.assertRaises(FileExistsError):
                runner.clone_disk(source, clone)
            clone.write_bytes(b"changed")
            self.assertEqual(source.stat().st_size, 8 << 20)

    def test_incomplete_settle_preserves_the_first_failure(self):
        result = dict(serial=b"", evidence={}, settle_completed=False, control_error="")
        with tempfile.TemporaryDirectory() as folder, unittest.mock.patch.object(
                runner.net, "stopped_boot", return_value=result):
            bench = runner.Bench.__new__(runner.Bench)
            bench.directory, bench.transport, bench.computer = Path(folder), "virtio", False
            bench.env, bench.qemu, bench.timeout = {}, "qemu", 300
            for passed, control, expected in (
                (True, "", "settle interval"),
                (False, "", "missing desktop"),
                (False, "control failed", "control failed"),
            ):
                for filename in ("serial.txt", "stderr.txt"):
                    (bench.directory / filename).touch()
                result["control_error"] = control
                check = unittest.mock.Mock(return_value=(passed, "missing desktop"))
                with self.assertRaisesRegex(ValueError, "disk: " + expected):
                    bench.start("disk", check, with_medium=False, tpm=False)

    def test_a_start_without_the_random_device_takes_the_sources_of_a_computer(self):
        both = b"ENTROPY:SOURCES:PROCESSOR,TPM\nWINDOW:START\n"
        with tempfile.TemporaryDirectory() as folder:
            bench = runner.Bench.__new__(runner.Bench)
            bench.directory, bench.transport, bench.computer = Path(folder), "virtio", False
            bench.env, bench.qemu, bench.timeout = {}, "qemu", 300
            for random, lines, passes in ((True, both, False), (False, both, True), (False, both[30:], False)):
                for filename in ("serial.txt", "stderr.txt"):
                    (bench.directory / filename).touch()
                result = dict(serial=lines, evidence={}, settle_completed=True, control_error="", duration_s=1)
                with self.subTest(random=random, lines=lines), \
                        unittest.mock.patch.object(runner.net, "stopped_boot", return_value=result):
                    def start():
                        bench.start("disk", lambda *_: (True, ""), with_medium=False, tpm=False, random=random)
                    if passes:
                        start()
                    else:
                        with self.assertRaisesRegex(ValueError, "other random sources"):
                            start()

    def test_account_scan_inputs_must_match_the_medium(self):
        disk, medium = runner.rpb.disk, runner.medium
        with tempfile.TemporaryDirectory() as folder, \
                unittest.mock.patch.object(runner.rpb, "OUT", Path(folder)), \
                unittest.mock.patch.object(medium.esp_image, "installation_image", return_value=b"x" * 512), \
                unittest.mock.patch.object(medium.esp_image, "PART_START", 0), \
                unittest.mock.patch.object(medium, "STORE_START", 3), \
                unittest.mock.patch.object(medium.esp_image, "PART_END", 0):
            path = Path(folder) / "medium.img"
            offsets = [0, 512, 3 * disk.SECTOR - 1]
            with path.open("wb") as target:
                target.truncate(medium.MEDIUM)
                target.write(b"x" * 512)
                for role, name, kind in (("recovery-0", "s2", 3), ("inbox", "i2", 1), ("recovery-inbox", "a2", 2)):
                    payload = name.encode() + bytes(8)
                    manifest = bytearray(disk.MANIFEST_LEN)
                    manifest[:8] = disk.MANIFEST_MAGIC
                    version = {"i2": 7, "a2": 8, "s2": 2}[name]
                    struct.pack_into("<IIIQQ", manifest, 8, disk.FORMAT_VERSION, kind, len(payload), version, 0)
                    manifest[36:68] = runner.hashlib.sha256(payload).digest()
                    for sector, (suffix, data) in zip(disk.REGIONS[role], ((".bin", manifest), (".elf", payload))):
                        (Path(folder) / (name + suffix)).write_bytes(data)
                        offset = (medium.STORE_START + sector) * disk.SECTOR
                        target.seek(offset)
                        target.write(data)
                        offsets.append(offset)
            # Build the copy proof independently from the final padded sectors.
            base = medium.STORE_START * disk.SECTOR
            with path.open("r+b") as target:
                digest = runner.hashlib.sha256(target.read(base + disk.HEADER_SECTORS * disk.SECTOR))
                for inbox in (disk.INBOX_MANIFEST, disk.RECOVERY_INBOX_MANIFEST):
                    # Each image of this test ends in its first block of 4096 bytes.
                    target.seek(base + inbox * disk.SECTOR)
                    digest.update(target.read((disk.MANIFEST_SECTORS + 8) * disk.SECTOR))
                target.seek(base + disk.HEADER_COPY * disk.SECTOR)
                digest.update(target.read(disk.HEADER_SECTORS * disk.SECTOR))
                proof = bytearray(manifest)
                struct.pack_into("<IIQ", proof, 12, 4, digest.digest_size, 7)
                proof[36:68] = runner.hashlib.sha256(digest.digest()).digest()
                proof_path = Path(folder) / "copy-account.bin"
                proof_path.write_bytes(proof)
                start = base + disk.SLOT_A_MANIFEST * disk.SECTOR
                target.seek(start)
                target.write(proof)
                offsets.extend([base, base + disk.HEADER_COPY * disk.SECTOR, start + 100, start + len(proof)])
            runner.check_account_inputs(path)
            for offset in offsets:
                with self.subTest(offset=offset), path.open("r+b") as target:
                    target.seek(offset)
                    original = target.read(1)
                    target.seek(offset)
                    target.write(b"!")
                    target.flush()
                    with self.assertRaises(ValueError):
                        runner.check_account_inputs(path)
                    target.seek(offset)
                    target.write(original)
            # Matching files and sectors alone do not prove the right copy or version.
            for index in (16, 20, 36):
                changed = proof.copy()
                changed[index] ^= 1
                proof_path.write_bytes(changed)
                with path.open("r+b") as target:
                    target.seek(start)
                    target.write(changed)
                with self.subTest(index=index), self.assertRaises(ValueError):
                    runner.check_account_inputs(path)
            proof_path.write_bytes(proof)
            with path.open("r+b") as target:
                target.seek(start)
                target.write(proof)
            # Removing a terminal zero leaves the padded slot identical.
            (Path(folder) / "a2.elf").write_bytes(payload[:-1])
            with self.assertRaises(ValueError):
                runner.check_account_inputs(path)

    def test_account_medium_selects_its_own_recovery_before_signing(self):
        with tempfile.TemporaryDirectory() as folder, \
                unittest.mock.patch.object(runner.rpb, "OUT", Path(folder)), \
                unittest.mock.patch.object(runner.rpb, "place") as place:
            (Path(folder) / "store.img").write_bytes(b"")
            for case, recovery in (("account", "a2"), ("", "r2")):
                place.reset_mock()
                store = runner.medium.inbox_store(case)
                self.assertEqual(place.call_args_list, [
                    unittest.mock.call(store, "recovery-inbox", recovery),
                    unittest.mock.call(store, "inbox", "i2"),
                ])

    def test_wrong_password_cannot_show_the_desktop_then_hide_it(self):
        import run_window_sign_in as auth

        with tempfile.TemporaryDirectory() as folder, \
                unittest.mock.patch.object(runner, "time") as clock, \
                unittest.mock.patch.multiple(auth, WRONG="x", SECRET="y"):
            machine = unittest.mock.Mock(serial=Path(folder) / "serial.txt")
            now = 0
            clock.monotonic.side_effect = lambda: now

            def pause(seconds):
                nonlocal now
                now += seconds

            def frame(command, args):
                self.assertEqual(command, "screendump")
                # The incorrect desktop disappears before the final check at ten seconds.
                visible = account == "y" or (exposed and account == "x" and 2 <= now - sent < 5)
                path = Path(folder) / args["filename"]
                path.write_bytes(b"P6\n10 100\n255\n" + bytes([255 if visible else 0]) * 3000)

            def key(code):
                nonlocal account, sent
                if code in ("x", "y"):
                    account = code
                elif code == "ret":
                    sent = now

            machine.keys = key
            machine.pause = pause
            machine.control.command = frame
            for exposed in (False, True):
                account, sent = None, now
                if exposed:
                    with self.assertRaisesRegex(ValueError, "wrong password"):
                        runner.sign_in(machine, 2)
                    self.assertEqual(account, "x")
                else:
                    runner.sign_in(machine, 2)
                    self.assertEqual(account, "y")
                self.assertFalse((Path(folder) / "login.ppm").exists())

    def test_settings_after_mount_require_a_final_service_reply(self):
        def shown(value):
            return b"WINDOW:SETTINGS:SHOWN:%020d\n" % value

        served = runner.SETTINGS_SERVED + b"\r\n"
        confirmed = shown(runner.net.RELINK_SHOWN)
        pending = shown(0) + served + shown(runner.net.UNAVAILABLE)
        retry = b"WINDOW:SETTINGS:SERVED:00000000000000000003\n"
        committed = shown(runner.net.SHOWN | runner.run_settings.settings_value(1, False, 125))
        self.assertEqual(runner.check_start_settings(pending + retry + committed),
                         {"saw_unavailable": True, "final": "committed"})
        self.assertEqual(runner.check_start_settings(served + confirmed),
                         {"saw_unavailable": False, "final": "defaulted"})
        for transcript in (served + committed, shown(0) + served + confirmed,
                       pending + retry + committed, pending + retry + confirmed):
            runner.check_start_settings(transcript)
        for transcript in (b"", served, pending, confirmed, confirmed + served, pending + confirmed,
                       served + confirmed + shown(0), served + confirmed + shown(runner.net.UNAVAILABLE),
                       served + shown(runner.net.RELINK_SHOWN | runner.net.UNAVAILABLE),
                       served + shown(runner.net.SHOWN), served + confirmed + b"WINDOW:SETTINGS:SHOWN:1",
                       served + confirmed[:-1], served + shown(1 << 64),
                       served + shown(1 << 60) + confirmed, pending + retry + served + confirmed,
                       served + confirmed + b"WINDOW:SETTINGS:SERVED:00000000000000000000\n"):
            with self.subTest(transcript=transcript), self.assertRaisesRegex(ValueError, "settings"):
                runner.check_start_settings(transcript)

    def test_both_starts_check_recovery_token_and_both_sides_of_the_data(self):
        disk = runner.rpb.disk
        layout = dict(token=True, store=(1, 45), data=(50, 2))
        image = b"elf"
        manifest = bytearray(disk.MANIFEST_LEN)
        manifest[:8] = disk.MANIFEST_MAGIC
        struct.pack_into("<IIIQQ", manifest, 8, 1, 2, len(image), 2, 0)
        manifest[36:68] = runner.hashlib.sha256(image).digest()
        expected = bytes(manifest).ljust(7 * 512, b"\0") + image.ljust(2 * 512, b"\0")
        with tempfile.TemporaryDirectory() as folder, \
                unittest.mock.patch.object(runner.install_disk, "INBOX_MANIFEST", 12), \
                unittest.mock.patch.object(disk, "IMAGE_CAPACITY_SECTORS", 2), \
                unittest.mock.patch.object(disk, "MANIFEST_SECTORS", 7), \
                unittest.mock.patch.object(disk, "SLOT_A_MANIFEST", 1), \
                unittest.mock.patch.object(disk, "SLOT_B_MANIFEST", 40), \
                unittest.mock.patch.object(disk, "RECOVERY_INBOX_MANIFEST", 15), \
                unittest.mock.patch.object(disk, "RECOVERY_0_MANIFEST", 30), \
                unittest.mock.patch.object(runner.shutil, "copyfile", side_effect=AssertionError("disk clone")):
            path = Path(folder) / "target.img"
            one = unittest.mock.Mock(directory=path.parent, target=path, transport="virtio")

            def starts(change=None, on="disk", token=True, source=None, preseed=False, install=True, prefix="",
                       account=False, different=False, missing_settings=None, missing_log=None, copy=True):
                content = bytearray(60 * 512)
                content[13 * 512] = token
                release = bytearray(manifest)
                struct.pack_into("<I", release, 12, 1)
                if different:
                    release[36:68] = runner.hashlib.sha256(b"alt").digest()
                content[2 * 512:2 * 512 + len(release)] = release
                content[16 * 512:25 * 512] = expected if source is None else source
                if preseed:
                    content[31 * 512:40 * 512] = expected
                path.write_bytes(content)
                seen, retained = [], {}

                def boot(name, check, *, with_medium):
                    self.assertFalse(with_medium)
                    seen.append(check.keywords["erase"])
                    self.assertNotIn(name, retained, "a later start would overwrite an earlier log")
                    retained[name] = f"start-{name}-serial.txt"
                    if account:
                        transcript = runner.SETTINGS_SERVED + b"\n"
                        if name != missing_settings:
                            transcript += b"WINDOW:SETTINGS:SHOWN:%020d\n" % runner.net.RELINK_SHOWN
                        log = path.parent / retained[name]
                        if name == missing_log:
                            log.unlink(missing_ok=True)
                        else:
                            log.write_bytes(transcript)
                    with path.open("r+b") as file:
                        file.seek(13 * 512)
                        file.write(bytes(512))
                        file.seek(50 * 512)
                        file.write(b"data")
                        if name == prefix + "disk" and install:
                            file.seek(31 * 512)
                            file.write(expected)
                        if copy:
                            file.seek(2 * 512)
                            release = file.read(9 * 512)
                            file.seek(41 * 512)
                            file.write(release)
                        if change is not None and name == on:
                            file.seek(change)
                            file.write(b"x")

                one.start.side_effect = boot
                report = {}
                digest = runner.first_starts(one, layout, prefix=prefix, account=account, report=report)
                if account:
                    self.assertEqual(report["start_settings"], {
                        name: {"saw_unavailable": False, "final": "defaulted"} for name in retained
                    })
                else:
                    self.assertNotIn("start_settings", report)
                self.assertEqual(digest, runner.hashlib.sha256(b"alt" if different else image).hexdigest())
                self.assertEqual(seen, [token, False])
                self.assertEqual(list(retained), [prefix + "disk", prefix + "disk-again"])
                if prefix:
                    runner.first_starts(one, layout)
                    self.assertEqual(list(retained.values()), ["start-token-ready-disk-serial.txt",
                                     "start-token-ready-disk-again-serial.txt", "start-disk-serial.txt",
                                     "start-disk-again-serial.txt"])

            starts()
            starts(token=False)
            starts(preseed=True)
            starts(account=True)
            for name in ("disk", "disk-again"):
                with self.subTest(name=name), self.assertRaisesRegex(ValueError, rf"^{name}: .*settings"):
                    starts(account=True, missing_settings=name)
                with self.subTest(missing_log=name), self.assertRaisesRegex(ValueError, rf"^{name}: cannot read settings"):
                    starts(account=True, missing_log=name)
            starts(different=True)  # The standalone installer probe has its own recovery kernel.
            with self.assertRaisesRegex(ValueError, "recovery kernel"):
                starts(account=True, different=True)
            starts(prefix="token-ready-")
            for name in ("disk", "disk-again"):
                for position in (13 * 512 - 1, 14 * 512 - 1, 14 * 512, 16 * 512,
                                 31 * 512, 38 * 512, 40 * 512 - 1, 40 * 512, 52 * 512):
                    with self.subTest(name=name, position=position), self.assertRaises(ValueError):
                        starts(position, name)
            with self.assertRaises(ValueError):
                starts(install=False)
            with self.assertRaisesRegex(ValueError, "second copy"):
                starts(copy=False)
            for at in (12, 20, disk.MANIFEST_LEN, 7 * 512, len(expected) - 1):
                changed = bytearray(expected)
                changed[at] ^= 1
                with self.subTest(source=at), self.assertRaises(ValueError):
                    starts(source=changed)
            for name in ("absent", "outdated", "wrong-role", "oversized"):
                changed = bytearray(expected)
                if name == "absent":
                    changed[:] = bytes(len(changed))
                elif name == "outdated":
                    struct.pack_into("<Q", changed, 20, 1)
                else:
                    struct.pack_into("<I", changed, 12 if name == "wrong-role" else 16,
                                     1 if name == "wrong-role" else 2 * 512 + 1)
                one.start.reset_mock()
                with self.subTest(source=name), self.assertRaises(ValueError):
                    starts(source=changed)
                one.start.assert_not_called()

    def test_token_fault_quarantines_one_byte_of_each_recovery_copy_and_restores_them(self):
        layout = dict(token=True, store=(1, 45), data=(50, 2))
        token, inbox, recovery, other = (13 * 512, 21 * 512, 31 * 512, 41 * 512)
        content = bytearray(60 * 512)
        content[token:token + 512] = bytes(range(256)) * 2
        content[inbox:inbox + 512] = b"BOSMAN01".ljust(512, b"i")
        expected = bytearray(content)
        expected[recovery:recovery + 512] = b"BOSMAN01".ljust(512, b"s")
        with tempfile.TemporaryDirectory() as folder, \
                unittest.mock.patch.object(runner.install_disk, "INBOX_MANIFEST", 12), \
                unittest.mock.patch.object(runner.rpb.disk, "RECOVERY_INBOX_MANIFEST", 20), \
                unittest.mock.patch.object(runner.rpb.disk, "RECOVERY_0_MANIFEST", 30), \
                unittest.mock.patch.object(runner.rpb.disk, "RECOVERY_1_MANIFEST", 40):
            path = Path(folder) / "target.img"
            one = unittest.mock.Mock(target=path)
            def provision(given, plan, *, prefix):
                self.assertIs(given, one)
                self.assertIs(plan, layout)
                self.assertEqual(prefix, "token-ready-")
                self.assertEqual(path.read_bytes(), content)
                changed = bytearray(expected)
                changed[token:token + 512] = bytes(512)
                path.write_bytes(changed)
            path.write_bytes(content)
            with unittest.mock.patch.object(runner, "first_starts", side_effect=provision) as start:
                backups = runner.prepare_token_fault(one, layout)
                start.assert_called_once_with(one, layout, prefix="token-ready-")
            quarantined = bytearray(expected)
            quarantined[recovery] ^= 1
            quarantined[inbox] ^= 1
            self.assertEqual(path.read_bytes(), quarantined)
            self.assertEqual(backups, [(at, expected[at:at + 512]) for at in (recovery, inbox)])
            with path.open("r+b") as file:
                for offset, backup in backups:
                    file.seek(offset)
                    file.write(backup[:1])
            self.assertEqual(path.read_bytes(), expected)
            # A second recovery manifest is not part of this synthetic fault fixture.
            changed = bytearray(expected)
            changed[token:token + 512] = bytes(512)
            changed[other] = 1
            path.write_bytes(content)
            with unittest.mock.patch.object(runner, "first_starts", side_effect=lambda *_, **__: path.write_bytes(changed)):
                with self.assertRaisesRegex(ValueError, "another recovery"):
                    runner.prepare_token_fault(one, layout)
            self.assertEqual(path.read_bytes(), changed)
            for empty in (True, False):
                path.write_bytes(bytes(len(content)) if empty else content)
                with unittest.mock.patch.object(runner, "first_starts") as start:
                    with self.assertRaises(ValueError):
                        runner.prepare_token_fault(one, layout)
                    if empty:
                        start.assert_not_called()
                    else:
                        start.assert_called_once()
                self.assertEqual(path.read_bytes(), bytes(len(content)) if empty else content)

    @staticmethod
    def desktop_trace(*events, started=1):
        return b"\r\n".join((b"BOOT:EBS_OK", b"KERNEL:ENTRY", b"BOOTINFO:OK", *events,
                             b"WINDOW:MANIFEST:PASS", b"WINDOW:INIT:SNAPSHOT:BEGIN",
                             b"WINDOW:INITMASK:%020d" % 255, b"WINDOW:INIT_STARTED:%020d" % started,
                             b"WINDOW:STORAGE_STATE:%020d" % 2,
                             b"WINDOW:INIT:SNAPSHOT:END", b"WINDOW:SETTINGS:SERVED:%020d" % 1, b""))

    def test_settings_and_full_mask_can_precede_application_start(self):
        waiting = self.desktop_trace(started=0)
        self.assertFalse(runner.desktop(waiting))
        ready = self.desktop_trace()
        self.assertTrue(runner.desktop(ready))
        self.assertFalse(runner.desktop(ready + b"WINDOW:INIT:SNAPSHOT:BEGIN\n"))
        self.assertFalse(runner.desktop(ready.split(b"WINDOW:SETTINGS:")[0]))
        self.assertFalse(runner.desktop(ready + b"INSTALLER:START\n"))

    def test_cold_edit_requires_nvme_confirmation_before_disk_access(self):
        def accepts(target, *events):
            data = b"\r\n".join((*events, b"WINDOW:MANIFEST:PASS"))
            return runner.disk_ready(data, False, target=target)

        on, off, contained = b"USB:STARTED", b"USB:SUPPORT:U10", b"IOMMU:DISK:CONTAINED"
        installed, captured = b"NVME:INSTALLED", b"DISK:CAPTURED"
        ports = b"IOMMU:DISK:PORTS:CHECKED"
        for target, usb, other in (("nvme", on, off), ("nvme-bridge", off, on)):
            with self.subTest(target=target):
                if target == "nvme-bridge":
                    # The ports above the disk are checked before USB or the disk may do anything.
                    for wrong in ((usb, contained), (usb, ports, contained), (usb, contained, ports),
                                  (b"IOMMU:DISK:PORTS:UNCHECKED:1", usb, contained)):
                        self.assertFalse(accepts(target, *wrong, installed, captured))
                    usb, other = (b"\r\n".join((ports, event)) for event in (usb, other))
                self.assertTrue(accepts(target, usb, contained, installed, captured))
                for wrong in ((), (b"USB:SUPPORT:U1", contained), (other, contained), (usb,), (contained,),
                              (off, on, contained), (usb, usb, contained), (usb, b"IOMMU:DISK:ABSENT"),
                              (usb, b"IOMMU:DISK:REFUSED:0000000000000000")):
                    self.assertFalse(accepts(target, *wrong, installed, captured))
                boot = self.desktop_trace(usb, contained, installed, captured)
                self.assertFalse(runner.started(None, boot, {"actions": [{}]}, erase=False)[0])
                self.assertTrue(runner.started(None, boot, {"actions": [{}]}, erase=False, target=target)[0])
                for wrong in ((captured,), (captured, installed), (b"NVME:TARGET", captured),
                              (b"INSTALL_TOKEN:ERASED", installed, captured)):
                    self.assertFalse(accepts(target, usb, contained, *wrong))

    def test_only_the_first_start_with_a_token_erases_it_before_access(self):
        erased, captured = b"INSTALL_TOKEN:ERASED", b"DISK:CAPTURED"

        def accepts(*events, erase=True):
            serial = self.desktop_trace(*events)
            return runner.started(None, serial, {"actions": [{}]}, erase=erase)[0]

        self.assertTrue(accepts(erased, captured))
        self.assertTrue(accepts(captured, erase=False))
        self.assertFalse(accepts(captured))
        self.assertFalse(accepts(captured, erased))
        self.assertFalse(accepts(erased, captured, erase=False))
        self.assertFalse(accepts(erased, b"DISK:REJECTED:MISMATCH"))
        self.assertFalse(accepts(erased, captured, captured))


class RecoveryRefusal(unittest.TestCase):
    def test_requires_both_digest_failures_and_no_handover(self):
        for slot in (0, 1):
            reasons = ["FORMAT", "FORMAT"]
            reasons[slot] = "DIGEST"
            lines = ["BOOT:SLOT:A:REJECTED:DIGEST", "BOOT:SLOT:B:REJECTED:DIGEST",
                     f"BOOT:RECOVERY:0:REJECTED:{reasons[0]}", f"BOOT:RECOVERY:1:REJECTED:{reasons[1]}",
                     "BOOT:RECOVERY:NOT_RESTORED:DIGEST",
                     "BOOT:FLOOR:2", "BOOT:MODE:KNOWN_GOOD", "BOOT:FAIL:NO_VALID_SLOT", "BOOT:RECOVERY:REQUIRED"]
            raw = ("\n".join(lines) + "\n").encode()
            runner.require_recovery_stop(raw, slot, version=2)
            for bad in (raw + b"KERNEL:ENTRY\n", b"KERNEL:ENTRY\n" + raw,
                        b"BOOTINFO:PASS\n" + raw, b"M1:PASS\n" + raw,
                        raw[:-1], raw.replace(b"DIGEST", b"FORMAT"), raw.replace(b"FLOOR:2", b"FLOOR:1"),
                        raw.replace(b"BOOT:RECOVERY:NOT_RESTORED:DIGEST\n", b""), raw.replace(b"BOOT:FAIL:NO_VALID_SLOT\n", b""), raw + b"BOOT:RECOVERY:REQUIRED\n",
                        raw + b"BOOT:SIGNED:OK\n", raw + b"WINDOW:BEGIN\n", raw + b"BOOT:EBS_OK\n"):
                with self.assertRaises(ValueError):
                    runner.require_recovery_stop(bad, slot, version=2)
            with self.assertRaises(ValueError):
                runner.require_recovery_stop(raw, 1 - slot, version=2)


class PowerCuts(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name)

    def requests(self, data):
        (self.path / "log").write_bytes(data)
        return runner.entries(self.path / "log")

    def test_a_cut_keeps_what_was_flushed_and_half_of_the_rest(self):
        requests = self.requests(log(WRITES))
        for upto, disk in ((0, b"....."), (2, b"a...."), (3, b"ab..."), (4, b"abc.."), (6, b"abc.e"), (7, b"abcde")):
            target = self.path / f"cut-{upto}"
            with unittest.mock.patch.object(runner, "SIZE", 5 * 512):
                runner.cut(self.path / "log", requests, upto, target)
            self.assertEqual(target.read_bytes()[::512].replace(b"\0", b"."), disk, upto)
        with unittest.mock.patch.object(runner, "SIZE", 5 * 512):
            runner.cut(self.path / "log", requests, 6, self.path / "odd", 1)
        self.assertEqual((self.path / "odd").read_bytes()[::512].replace(b"\0", b"."), b"ab.d.")

    def test_every_group_of_writes_has_a_cut(self):
        self.assertEqual(runner.moments(self.requests(log(WRITES))), [(1, 0), (1, 1), (2, 0), (2, 1), (5, 0), (5, 1), (6, 0), (6, 1)])
        many = self.requests(log([(0, b"a"), None, *[(1, b"b"), (2, b"c"), None] * 5]))
        self.assertEqual({upto for upto, _ in runner.moments(many)}, {1, 3, 4, 9, 10, 15, 16})
        with self.assertRaises(ValueError):
            runner.moments(self.requests(log(WRITES[:3])))

    def test_five_nights_take_every_cut_once_and_each_night_both_halves(self):
        cuts = [(upto, odd) for upto in range(18) for odd in (0, 1)]
        nights = [runner.tonight(cuts, night) for night in range(7, 12)]
        self.assertEqual(sorted(cut for night in nights for cut in night), cuts)
        for night in nights:
            self.assertEqual({odd for _, odd in night}, {0, 1})

    def test_a_night_is_a_run_on_nvme_without_an_account(self):
        args = ["installer", "--bios-rom", "bios", "--vga-rom", "vga", "--night", "3"]
        for invalid in ([], ["--target", "nvme", "--account"], ["--target", "nvme", "--night", "-1"]):
            with unittest.mock.patch.object(sys, "argv", args + invalid), unittest.mock.patch.object(sys, "stderr"), \
                    self.assertRaises(SystemExit) as exc:
                runner.main()
            self.assertEqual(exc.exception.code, 2)

    def test_another_log_or_request_is_refused(self):
        for data in (log(WRITES, magic=1), log(WRITES, flags=4)):
            with self.assertRaises(ValueError):
                self.requests(data)

    def test_a_half_drawn_last_picture_is_refused(self):
        def picture(*rows):
            return b"P6\n1 9\n255\n" + b"".join(b"abc" if y in rows else b"\0\0\0" for y in range(9))

        before = picture(3, 4, 5)
        self.assertTrue(runner.whole(before, picture(2, 3, 4, 5, 6)))
        for end in (before, picture(2, 3, 4, 5)):
            self.assertFalse(runner.whole(before, end))

    def test_only_the_token_of_the_medium_may_differ(self):
        def variables(token, minimum=2, before=b"x"):
            return before + struct.pack("<8s32sQQ", b"BOSPND01", token, minimum, 0) + b"tail"

        kept = runner.settled(variables(b"a" * 32))
        self.assertEqual(kept, runner.settled(variables(b"b" * 32)))
        for other in (variables(b"a" * 32, minimum=3), variables(b"a" * 32, before=b"y"), variables(b"a" * 32) + b"more"):
            self.assertNotEqual(kept, runner.settled(other))
        for wrong in (b"", b"BOSPND01short", variables(b"a" * 32) * 2):
            with self.assertRaises(ValueError):
                runner.settled(wrong)

    def test_leaving_needs_the_power_off_and_no_right_to_write(self):
        seen = f"{runner.SEEN}{runner.SIZE // 512:020d}"
        end = dict(actions=[dict(picture="end")])

        def check(*lines, evidence=end):
            return runner.left(None, "\r\n".join([*lines, ""]).encode(), evidence)[0]

        off = runner.OFF.decode()
        good = [runner.START[0], seen, seen, runner.START[1], seen, off]
        self.assertTrue(check(*good))
        self.assertFalse(check(*good[:-1]))
        self.assertFalse(check(*good, evidence=dict(actions=[])))
        self.assertFalse(check(*good[:-1], runner.DONE[0], off))
        self.assertFalse(check(*good, f"{runner.SEEN}{7:020d}"))


if __name__ == "__main__":
    unittest.main()
