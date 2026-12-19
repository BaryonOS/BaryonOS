import importlib.util
import tempfile
import unittest
from pathlib import Path


def load(name):
    spec = importlib.util.spec_from_file_location(name, Path(__file__).with_name(f"{name}.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


PCR4 = load("pcr4_boot")
HAUTH = load("hauth_policy")


class ProbeFailureTests(unittest.TestCase):
    def test_socket_wait_refuses_exit_and_timeout(self):
        class Process:
            def __init__(self, returncode):
                self.returncode = returncode

            def poll(self):
                return self.returncode

        socket_path = Path(self.enterContext(tempfile.TemporaryDirectory())) / "ctl.sock"
        with self.assertRaisesRegex(RuntimeError, "exited before creating"):
            PCR4.wait_for_socket(socket_path, Process(3))
        with self.assertRaisesRegex(TimeoutError, "timed out waiting"):
            PCR4.wait_for_socket(socket_path, Process(None), timeout=0)

    def test_failed_extend_is_refused(self):
        with self.assertRaisesRegex(RuntimeError, "PCR_Extend failed"):
            PCR4.require_successful_extends([(4, {"sha256": "00"}, 0x101)])

    def test_tpm_disconnect_is_refused(self):
        class Disconnected:
            def recv(self, _):
                return b""

        with self.assertRaisesRegex(ConnectionError, "TPM disconnected"):
            HAUTH.recv_exact(Disconnected(), 10)


if __name__ == "__main__":
    unittest.main()
