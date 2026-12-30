import struct
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_kept_text as kept
import volume_records
from test_volume_records import BLOCKS, CONTENT, VOLUME, note
import volume_disk as v


def entry(flags, sector, data=b""):
    return struct.pack("<4Q", sector, len(data) // 512, flags, 0).ljust(512, b"\0") + data


class WriteLog(unittest.TestCase):
    def entries(self, raw):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "log"
            path.write_bytes(struct.pack("<QQQI", kept.MAGIC, 1, 0, 512).ljust(512, b"\0") + raw)
            return list(kept.log_entries(path))

    def test_writes_flushes_and_an_unfinished_end(self):
        data = bytes(range(256)) * 4
        raw = entry(0, 7, data) + entry(kept.FLUSH, 0)
        self.assertEqual(self.entries(raw), [(0, 7, data, 2048), (kept.FLUSH, 0, b"", 2560)])
        self.assertEqual(len(self.entries(raw[:1024])), 0)
        self.assertEqual(len(self.entries(raw + entry(0, 9, data)[:700])), 2)


class Allowed(unittest.TestCase):
    def test_a_cut_never_loses_the_text_that_was_kept(self):
        for step in range(2, len(kept.STEPS)):
            for document, text in kept.allowed(step):
                newest = text or document[0]
                self.assertGreaterEqual(len(newest), len(kept.STEPS[step - 1][2] or kept.STEPS[step - 1][1][0]))

    def test_other_documents_and_another_name_are_refused(self):
        document = dict(present=True, versions=[dict(content_hex="61", name="Doc")])
        self.assertEqual(kept.seen({0: document, kept.KEPT: document}), ((b"a",), b"a"))
        with self.assertRaisesRegex(ValueError, "unexpected documents"):
            kept.seen({0: document, 1: document})
        other = dict(present=True, versions=[dict(content_hex="61", name="Other")])
        with self.assertRaisesRegex(ValueError, "another name"):
            kept.seen({0: document, kept.KEPT: other})
        with self.assertRaisesRegex(ValueError, "without its document"):
            kept.seen({kept.KEPT: document})


class Documents(unittest.TestCase):
    def decode(self, pages, blocks, allocated=None):
        def read(first, count):
            return blocks[(first - CONTENT) // v.CHUNK_SECTORS]
        return volume_records.documents(read, list(map(bytes, pages)), set(blocks) if allocated is None else allocated,
                                        CONTENT, BLOCKS, 9, VOLUME)

    def test_a_removed_record_without_versions(self):
        pages, blocks = note()
        at = 24 + 2 * 800  # record 32 is the third of page 6
        struct.pack_into("<4Q", pages[6], at, 3, 1, 5, 6)
        records = self.decode(pages, blocks)
        self.assertEqual(kept.seen(records), ((b"notes", b"note"), None))
        self.assertEqual(records[32]["versions"], [])

    def test_blocks_that_belong_to_no_record_are_found(self):
        pages, blocks = note()
        with self.assertRaisesRegex(ValueError, "unreferenced"):
            self.decode(pages, blocks, set(blocks) | {9})
        pages[0][24 + 70] = 0  # a removed document may have no current version
        with self.assertRaisesRegex(ValueError, "unexpected version"):
            self.decode(pages, blocks)


if __name__ == "__main__":
    unittest.main()
