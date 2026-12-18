"""Row 6 runner: the pcm cases use the pinned T3a QEMU line; pcm-absent drops only the device."""
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_h03_audio  # noqa: E402
import run_virtio_snd  # noqa: E402

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_virtio_snd import INDEPENDENT_SERIAL, wav  # noqa: E402

DEVICE = ["-device", "virtio-sound-pci,addr=08.0,audiodev=snd0,streams=1"]


def argv(case: str) -> list[str]:
    return run_virtio_snd.qemu_arguments(run_h03_audio.T3A_CASE[case], "qemu", "build/run/x", "pc-q35-8.2")


class PcmArgv(unittest.TestCase):
    def test_pcm_cases_share_the_feature(self):
        self.assertEqual({run_h03_audio.FEATURES[c] for c in run_h03_audio.T3A_CASE}, {"test-h03-audio-pcm"})

    def test_absent_drops_only_the_device(self):
        pcm, absent = argv("pcm"), argv("pcm-absent")
        at = next(i for i in range(len(pcm)) if pcm[i:i + 2] == DEVICE)
        self.assertEqual(pcm[:at] + pcm[at + 2:], absent)
        self.assertIn("shift=0,sleep=off", pcm)


def serial(attached=True):
    setup = INDEPENDENT_SERIAL["normal" if attached else "no-device"]
    if attached:
        setup = setup[:setup.index("SND:START:OK")] + ["SND:PCM:READY"]
    lines = [*run_virtio_snd.BOOT, *setup, "KS-03:PASS", "M2:PASS",
             "H03:PCM:WINDOW:OK", "H03:BOOTSTRAP:PASS", "H03:RIGHT:ISSUE_ONCE:PASS",
             "H03:PCM:RANGE_REFUSED:PASS", "H03:IPC:MANIFEST:PASS"]
    if attached:
        lines += ["SND:START:OK", "SND:TX_COMPLETIONS:1", "SND:DRAIN:200MS:RUNNING",
                  "SND:EXIT:FENCE:ACK", "SND:USED:STABLE"]
    lines.append("H03:IPC:BROKER:PASS")
    if attached:
        lines.append("SND:EXIT:RECLAIM")
    lines += ["H03:IPC:REFUSE:C0:L0:PASS", "H03:IPC:REFUSE:C0:L1:PASS",
              "H03:IPC:REFUSE:C1:L0:PASS", "H03:IPC:REFUSE:C1:L1:PASS",
              "H03:IPC:CE2_DERIVED:PASS", "H03:IPC:ORDINARY_TRANSFER:PASS",
              "H03:IPC:CE1_CLOSED:PASS", "H03:IPC:EXIT_REVOKED:PASS",
              "H03:RIGHT:BROKER_STATUS:PASS", "H03:RIGHT:CLIENT_REFUSED:PASS",
              "H03:RIGHT:NO_DERIVE:PASS", "H03:RIGHT:NO_TRANSFER:PASS",
              "H03:RIGHT:EXIT_ENDED:PASS",
              "H03:PCM:SUBMIT:PASS" if attached else "H03:PCM:OFFLINE:PASS",
              "H03:PCM:CLIENT_REFUSED:PASS", "H03:IPC:CLEANUP:PASS", "H03:IPC:PASS"]
    return "\n".join(lines)


class PcmEvidence(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / "output.wav"
        self.period = run_virtio_snd.PATTERN_A[:1920]
        self.path.write_bytes(wav(self.period))

    def test_exact_period_and_ordered_completion_required(self):
        output = serial()
        check = run_h03_audio.check_pcm
        self.assertEqual(check("pcm", output, 33, False, self.path)[1]["pattern_a_frames"], 480)
        for marker in ("SND:EXIT:FENCE:ACK", "SND:EXIT:RECLAIM", "SND:DRAIN:200MS:RUNNING",
                       "SND:TX_COMPLETIONS:1", "H03:PCM:CLIENT_REFUSED:PASS"):
            with self.subTest(marker=marker), self.assertRaises(ValueError):
                check("pcm", output.replace(marker + "\n", ""), 33, False, self.path)
        for text, rc, timeout in (
            (output, 35, False), (output, 33, True),
            (output.replace("SND:EXIT:RECLAIM", "SND:EXIT:QUARANTINED"), 33, False),
            (output.replace("SND:EXIT:FENCE:ACK\nSND:USED:STABLE",
                            "SND:USED:STABLE\nSND:EXIT:FENCE:ACK"), 33, False),
            (serial(False), 33, False),
        ):
            with self.subTest(rc=rc, timeout=timeout), self.assertRaises(ValueError):
                check("pcm", text, rc, timeout, self.path)

    def test_capture_is_independent_of_guest_success(self):
        for data in (b"", self.period[:-4], self.period + self.period,
                     self.period[:500] + bytes([self.period[500] ^ 1]) + self.period[501:]):
            self.path.write_bytes(wav(data))
            with self.subTest(size=len(data)), self.assertRaises(ValueError):
                run_h03_audio.check_pcm("pcm", serial(), 33, False, self.path)

    def test_offline_cannot_play(self):
        with self.assertRaises(ValueError):
            run_h03_audio.check_pcm("pcm-absent", serial(False), 33, False, self.path)
        self.path.unlink()
        _, audio = run_h03_audio.check_pcm("pcm-absent", serial(False), 33, False, self.path)
        self.assertEqual(audio["frames"], 0)


if __name__ == "__main__":
    unittest.main()
