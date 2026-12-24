"""The helper that keeps QEMU awake while a guest uses the TPM."""
from pathlib import Path
import json
import socket
import sys
import tempfile
import threading
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_tpm


class Awake(unittest.TestCase):
    def test_it_asks_every_second_and_finds_a_second_qemu(self):
        with tempfile.TemporaryDirectory() as directory, socket.socket(socket.AF_UNIX) as server:
            path, done = Path(directory) / "wake.sock", threading.Event()
            helper = threading.Thread(target=run_tpm.awake, args=(Path(directory), done))
            helper.start()
            self.addCleanup(helper.join)
            self.addCleanup(done.set)
            server.settimeout(10)
            server.bind(str(path))
            server.listen(1)
            for _ in range(2):
                qemu, _ = server.accept()
                with qemu, qemu.makefile("rb") as asked:
                    qemu.sendall(b'{"QMP": {}}\n')
                    names = []
                    for _ in range(3):
                        names.append(json.loads(asked.readline())["execute"])
                        qemu.sendall(b'{"return": {}}\n')
                self.assertEqual(names, ["qmp_capabilities", "query-status", "query-status"])


if __name__ == "__main__":
    unittest.main()
