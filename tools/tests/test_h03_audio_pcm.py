"""Row 6 runner: the pcm cases use the pinned T3a QEMU line; pcm-absent drops only the device."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_h03_audio  # noqa: E402
import run_virtio_snd  # noqa: E402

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


if __name__ == "__main__":
    unittest.main()
