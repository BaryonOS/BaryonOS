"""Host-only checks with simulated UART and QMP endpoints."""
from pathlib import Path
import tempfile
import time
import unittest
from unittest.mock import Mock, patch

import run


class Trial(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.uart = Path(temp.name) / "serial.txt"
        self.uart.touch()
        self.control = Mock()

    def replay(self, chunks, status=0):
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
        run.exercise(process, self.control, self.uart, time.monotonic() + 2)

    def test_complete_run(self):
        self.replay([b"OWNED\r\nPREPARED\nREA", b"DY\n", b"PRESS\n", b"RELEASE\n", b"DETACH\nSTOP\n"])
        down, up, detach = self.control.command.call_args_list
        for event, pressed in [(down, True), (up, False)]:
            data = {"down": pressed, "key": {"type": "qcode", "data": "a"}}
            self.assertEqual(event.args, ("input-send-event", {"events": [{"type": "key", "data": data}]}))
        self.assertEqual(detach.args, ("device_del", {"id": "keyboard"}))

    def test_rejects_bad_order_and_premature_output(self):
        for trace in (b"PRESS\n", b"OWNED\nOWNED\n", b"OWNED\nPREPARED\nNOTREADY\n",
                      b"OWNED\nPREPARED\nREADY\nPRESS\n", b"x" * 128):
            with self.subTest(trace=trace), self.assertRaises(ValueError):
                self.replay([trace])
            self.uart.write_bytes(b"")
        self.control.command.assert_not_called()

    def test_checks_final_output_and_status(self):
        start = [b"OWNED\nPREPARED\nREADY\n", b"PRESS\n", b"RELEASE\n"]
        for tail in (b"STOP\n", b"DETACH\nSTOP", b"DETACH\nSTOP\nextra", b"DETACH\nSTOP\n\n"):
            self.uart.write_bytes(b"")
            with self.subTest(tail=tail), self.assertRaises(ValueError):
                self.replay(start + [tail])
        self.uart.write_bytes(b"")
        with self.assertRaises(RuntimeError):
            self.replay(start + [b"DETACH\nSTOP\n"], status=1)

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
