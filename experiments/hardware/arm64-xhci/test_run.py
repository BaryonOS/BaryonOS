"""Host-only checks with simulated UART and QMP endpoints."""
from pathlib import Path
import tempfile
import time
import unittest
from unittest.mock import Mock, call, patch

import run


FIRST = [b"OWNED\r\nPREPARED\nREA", b"DY\n", b"PRESS\n", b"RELEASE\n"]
BOTH = FIRST + [b"DETACH\n", b"READY2\n", b"PRESS2\n", b"RELEASE2\n"]
MOUSE = [b"DETACH2\n", b"MOUSE\n", b"MOVE\n", b"DOWN\n", b"UP\n"]
THREE = BOTH + MOUSE
HELD = (FIRST[:-1] + [b"RELEASE\nDETACH\n"] + BOTH[len(FIRST) + 1:]
        + MOUSE[:-1] + [b"UP\nGONE\nSTOP\n"])


class Trial(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.uart = Path(temp.name) / "serial.txt"
        self.uart.touch()
        self.control = Mock()

    def replay(self, chunks, status=0, *, unplug_held=False, via_hub=False):
        remaining = iter(enumerate(chunks, 1))

        def poll():
            index, chunk = next(remaining)
            with self.uart.open("ab") as stream:
                stream.write(chunk)
            if index == len(chunks):
                return status
            return None

        process = Mock()
        process.poll.side_effect = poll
        run.exercise(process, self.control, self.uart, time.monotonic() + 2,
                     unplug_held=unplug_held, via_hub=via_hub)

    def test_complete_run(self):
        self.replay(THREE + [b"GONE\nSTOP\n"])
        self.check_commands(unplug_held=False)

    def test_unplug_held_releases_from_guest(self):
        removed = []

        def observe(command, args):
            if command == "device_del":
                removed.append((args["id"], self.uart.read_bytes().splitlines()[-1]))

        self.control.command.side_effect = observe
        self.replay(HELD, unplug_held=True)
        self.assertEqual(removed, [("keyboard", b"PRESS"), ("keyboard2", b"RELEASE2"),
                                   ("mouse", b"DOWN")])
        self.check_commands(unplug_held=True)

    def test_unplug_held_requires_both_releases(self):
        for missing in (b"RELEASE\n", b"UP\n"):
            self.uart.write_bytes(b"")
            with self.subTest(missing=missing), self.assertRaises(ValueError):
                self.replay([chunk.replace(missing, b"") for chunk in HELD], unplug_held=True)

    def test_hub_removal(self):
        for held, chunks in ((False, THREE + [b"GONE\nSTOP\n"]), (True, HELD)):
            with self.subTest(held=held):
                self.uart.write_bytes(b"")
                self.control.reset_mock()
                self.replay(chunks, unplug_held=held, via_hub=True)
                self.check_commands(unplug_held=held, via_hub=True)
                for command, args in (item.args for item in self.control.command.call_args_list):
                    if command == "device_add":
                        self.assertIs(type(args["usb_version"]), int)

    def test_hub_removal_requires_button_release(self):
        with self.assertRaises(ValueError):
            self.replay(HELD[:-1] + [b"GONE\nSTOP\n"], unplug_held=True, via_hub=True)

    def check_commands(self, *, unplug_held, via_hub=False):
        def key(code, down):
            data = {"down": down, "key": {"type": "qcode", "data": code}}
            return call("input-send-event", {"events": [{"type": "key", "data": data}]})

        def left(down):
            event = {"type": "btn", "data": {"button": "left", "down": down}}
            return call("input-send-event", {"events": [event]})

        port = {"port": "1.2", "usb_version": 1} if via_hub else {"port": "1"}
        expected = [
            key("a", True), key("a", False),
            call("device_del", {"id": "keyboard"}),
            call("device_add", {"driver": "usb-kbd", "id": "keyboard2", "bus": "xhci.0", **port}),
            key("b", True), key("b", False),
            call("device_del", {"id": "keyboard2"}),
            call("device_add", {"driver": "usb-mouse", "id": "mouse", "bus": "xhci.0", **port}),
            call("input-send-event", {"events": [
                {"type": "rel", "data": {"axis": "x", "value": -7}},
                {"type": "rel", "data": {"axis": "y", "value": 5}},
            ]}),
            left(True), left(False),
            call("device_del", {"id": "hub" if via_hub else "mouse"}),
        ]
        if unplug_held:
            expected.remove(key("a", False))
            expected.remove(left(False))
        self.assertEqual(self.control.command.call_args_list, expected)

    def test_requires_replacement_after_detach(self):
        for tail in (b"STOP\n", b"DETACH\nSTOP\n", b"READY2\n", b"DETACH\nREADY2\n"):
            self.uart.write_bytes(b"")
            self.control.reset_mock()
            with self.subTest(tail=tail), self.assertRaises(ValueError):
                self.replay(FIRST + [tail])
            self.assertFalse(any(c.args[0] == "device_add" for c in self.control.command.call_args_list))

    def test_rejects_bad_order_and_premature_output(self):
        for trace in (b"PRESS\n", b"OWNED\nOWNED\n", b"OWNED\nPREPARED\nNOTREADY\n",
                      b"OWNED\nPREPARED\nREADY\nPRESS\n", b"x" * 128):
            with self.subTest(trace=trace), self.assertRaises(ValueError):
                self.replay([trace])
            self.uart.write_bytes(b"")
        self.control.command.assert_not_called()

    def test_mouse_cannot_advance_before_qmp(self):
        for i, marker in enumerate(MOUSE):
            next_marker = MOUSE[i + 1] if i + 1 < len(MOUSE) else b"GONE\n"
            self.uart.write_bytes(b"")
            self.control.reset_mock()
            with self.subTest(marker=marker), self.assertRaises(ValueError):
                self.replay(BOTH + MOUSE[:i] + [marker + next_marker])
            self.assertEqual(self.control.command.call_count, 7 + i)

    def test_requires_mouse_after_keyboards(self):
        for tail in (b"STOP\n", b"DETACH2\n", b"DETACH2\nSTOP", b"DETACH2\nSTOP\n",
                     b"DETACH2\nSTOP\nextra", b"DETACH2\nSTOP\n\n"):
            self.uart.write_bytes(b"")
            with self.subTest(tail=tail), self.assertRaises(ValueError):
                self.replay(BOTH + [tail])

    def test_checks_final_output_and_status(self):
        for tail in (b"STOP\n", b"GONE\n", b"GONE\nSTOP", b"GONE\nSTOP\nextra", b"GONE\nSTOP\n\n"):
            self.uart.write_bytes(b"")
            with self.subTest(tail=tail), self.assertRaises(ValueError):
                self.replay(THREE + [tail])
        self.uart.write_bytes(b"")
        with self.assertRaises(RuntimeError):
            self.replay(THREE + [b"GONE\n", b"STOP\n"], status=1)

    def test_silent_guest_expires(self):
        process = Mock()
        process.poll.return_value = None
        with patch.object(run.time, "monotonic", side_effect=[1, 2]), self.assertRaises(TimeoutError):
            run.exercise(process, self.control, self.uart, 2)
        self.control.command.assert_not_called()

    def test_no_launch_for_empty_or_nonregular_input(self):
        with patch.object(run.subprocess, "Popen") as launch:
            for path in (self.uart, self.uart.parent):
                with self.assertRaises(ValueError):
                    run.run(path)
        launch.assert_not_called()
