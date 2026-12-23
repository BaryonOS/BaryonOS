"""The seed swtpm server of tools/tpm_seed.py, against a stand-in program; no TPM and no native proof."""

import os
import stat
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from unittest import TestCase, main, mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import tpm_seed

# Binds both sockets, listens after LISTEN_AFTER seconds, answers one TPM command with success
# unless the client closes first or MUTE is set, and ends on the shutdown command.
STAND_IN = """#!/usr/bin/env python3
import os, socket, struct, time
command, control = socket.socket(socket.AF_UNIX), socket.socket(socket.AF_UNIX)
command.bind("seed.sock")
control.bind("seed-ctrl.sock")
time.sleep(float(os.environ["LISTEN_AFTER"]))
command.listen()
control.listen()
client, _ = command.accept()
if (sent := client.recv(64)) and "MUTE" not in os.environ:
    assert sent == struct.pack(">HIIH", 0x8001, 12, 0x145, 0), sent
    client.sendall(struct.pack(">HII", 0x8001, 10, 0))
peer, _ = control.accept()
assert struct.unpack(">I", peer.recv(4)) == (3,)
time.sleep(float(os.environ.get("SILENT", 0)))
peer.sendall(bytes(4))
"""


class SeedServerTests(TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.directory = Path(temporary.name)
        self.binary = self.directory / "stand-in"
        self.binary.write_text(STAND_IN, encoding="utf-8")
        self.binary.chmod(self.binary.stat().st_mode | stat.S_IXUSR)

        # Every started stand-in, to check afterwards that none is left running.
        self.started = []
        real = subprocess.Popen

        def start(*args, **kwargs):
            self.started.append(real(*args, **kwargs))
            return self.started[-1]

        patch = mock.patch.object(tpm_seed.subprocess, "Popen", side_effect=start)
        patch.start()
        self.addCleanup(patch.stop)

    def tearDown(self):
        self.assertEqual([process.poll() is None for process in self.started], [False])

    def server(self, listen_after):
        return tpm_seed.server(self.binary, {**os.environ, "LISTEN_AFTER": str(listen_after)}, self.directory)

    def test_a_socket_that_exists_but_does_not_listen_yet_is_not_a_failure(self):
        with self.server(0.3) as tpm:
            self.assertFalse(tpm.sock._closed)

    def test_a_server_that_never_listens_is_reported_as_not_started_and_is_stopped_at_once(self):
        started = time.monotonic()
        with mock.patch.object(tpm_seed, "START_SECONDS", 1), \
                self.assertRaisesRegex(RuntimeError, "did not start"):
            with self.server(60):
                self.fail("no connection can exist")
        self.assertLess(time.monotonic() - started, 3)

    def test_an_error_in_the_caller_is_not_replaced_by_a_stop_error(self):
        with self.assertRaisesRegex(ValueError, "from the caller"):
            with self.server(0):
                raise ValueError("from the caller")

    def test_an_error_in_the_caller_is_kept_when_the_shutdown_fails_too(self):
        with mock.patch.object(tpm_seed, "shutdown", side_effect=ConnectionRefusedError), \
                self.assertRaisesRegex(ValueError, "from the caller"):
            with self.server(0):
                raise ValueError("from the caller")


    def test_a_missing_reply_names_the_command_or_the_shutdown(self):
        with mock.patch.object(tpm_seed, "REPLY_SECONDS", 0.3):
            with mock.patch.dict(os.environ, {"MUTE": "1"}), \
                    self.assertRaisesRegex(TimeoutError, "no reply to NV_Read in 0.3 s"):
                with self.server(0) as tpm:
                    tpm.cmd("NV_Read")
            self.started.clear()
            with mock.patch.dict(os.environ, {"SILENT": "60"}), \
                    self.assertRaisesRegex(TimeoutError, "did not accept its shutdown in 0.3 s"):
                with self.server(0):
                    pass

if __name__ == "__main__":
    main()
