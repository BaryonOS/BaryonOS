import struct
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import volume_disk as v
from volume_records import records


VOLUME = bytes(range(16))
CONTENT = 12020  # sectors from volume start
BLOCKS = 512


def note(current=b"notes", previous=b"note", old_block=2):
    """Two revisions on verified record pages. Each map has one pointer."""
    pages = [bytearray(v.CHUNK) for _ in range(7)]
    struct.pack_into("<4Q", pages[0], 24, 2, 12, 3, 4)
    pages[0][24 + 70] = 1  # present
    pages[0][24 + 74] = 1  # history count
    blocks = {}
    for index, (text, number) in enumerate(((current, 0), (previous, old_block))):
        top = 1 + 2 * index
        data = text.ljust(v.CHUNK, b"\0")
        mapping = bytearray(v.CHUNK)
        struct.pack_into("<IQ", mapping, 0, number, v.fnv(VOLUME + data))
        for entry in range(1, 201):
            struct.pack_into("<I", mapping, 20 * entry, 0xFFFFFFFF)
        blocks[number] = data
        blocks[top] = bytes(mapping)
        start = 24 + 128 + index * 224
        struct.pack_into("<5Q32sIQ8xBB", pages[0], start, 2 - index, len(text), len(text),
                         v.fnv(text), 0, b"Doc", top, v.fnv(VOLUME + mapping), 3, 1)
    return pages, blocks


class VolumeRecords(unittest.TestCase):
    def decode(self, pages, blocks, allocated=None, volume=VOLUME):
        def read(first, count):
            number, offset = divmod(first - CONTENT, v.CHUNK_SECTORS)
            self.assertEqual((offset, count), (0, v.CHUNK_SECTORS))
            self.assertTrue(0 <= number < BLOCKS)
            return blocks[number]

        return records(read, list(map(bytes, pages)), set(blocks) if allocated is None else allocated,
                       CONTENT, BLOCKS, 4, volume)

    def test_note_and_retained_version(self):
        objects = self.decode(*note())
        self.assertEqual(len(objects), 8)
        self.assertFalse(any(item["present"] for item in objects[1:]))
        self.assertEqual((objects[0]["revision"], objects[0]["request_id"]), (2, 12))
        self.assertEqual([(item["revision"], item["name"], bytes.fromhex(item["content_hex"]))
                          for item in objects[0]["versions"]], [(2, "Doc", b"notes"), (1, "Doc", b"note")])

    def test_only_a_removed_record_may_be_left_of_kept_text(self):
        def removed(place, *head, extra=None):
            pages, blocks = note()
            start = 24 + place % 5 * 800
            struct.pack_into("<4Q", pages[place // 5], start, *head)
            if extra is not None:
                pages[place // 5][start + extra] = 1
            return pages, blocks

        self.assertEqual(self.decode(*removed(32, 3, 9, 1, 4)), self.decode(*note()))
        for wrong in ((0, 9, 1, 4), (5, 9, 1, 4), (3, 0, 1, 4), (3, 9, 0, 4), (3, 9, 4, 1), (3, 9, 1, 5)):
            with self.subTest(head=wrong), self.assertRaises(ValueError):
                self.decode(*removed(32, *wrong))
        for extra in (32, 70, 74, 128, 799):  # reserved, present, history, first and last version
            with self.subTest(extra=extra), self.assertRaises(ValueError):
                self.decode(*removed(32, 3, 9, 1, 4, extra=extra))
        for place in (1, 8, 31, 33, 34):
            with self.subTest(place=place), self.assertRaises(ValueError):
                self.decode(*removed(place, 3, 9, 1, 4))

    def test_map_and_data_of_both_versions_are_checked(self):
        for number in range(4):
            pages, blocks = note()
            blocks[number] = bytes([blocks[number][0] ^ 1]) + blocks[number][1:]
            with self.subTest(block=number), self.assertRaises(ValueError):
                self.decode(pages, blocks)

    def test_map_checksum_and_short_read(self):
        pages, blocks = note()
        pages[0][24 + 128 + 76] ^= 1  # only the expected map checksum changes
        with self.assertRaises(ValueError):
            self.decode(pages, blocks)
        pages, blocks = note()
        blocks[0] = blocks[0][:-1]
        with self.assertRaises(ValueError):
            self.decode(pages, blocks)

    def test_wrong_volume_and_wrong_logical_checksum(self):
        with self.assertRaises(ValueError):
            self.decode(*note(), volume=bytes(reversed(VOLUME)))
        pages, blocks = note()
        pages[0][24 + 128 + 24] ^= 1  # data and map checksums still match
        with self.assertRaises(ValueError):
            self.decode(pages, blocks)

    def test_identical_contents_cannot_share_a_data_block(self):
        self.decode(*note(current=b"note"))
        with self.assertRaises(ValueError):
            self.decode(*note(current=b"note", old_block=0))

    def test_allocation_and_bounds(self):
        for allocated in ({0, 1, 3}, {0, 1, 2, 3, 4}):
            with self.subTest(allocated=allocated), self.assertRaises(ValueError):
                self.decode(*note(), allocated=allocated)
        with self.assertRaises(ValueError):
            self.decode(*note(old_block=BLOCKS))

    def test_repeated_revision_and_hidden_document(self):
        pages, blocks = note()
        struct.pack_into("<Q", pages[0], 24 + 128 + 224, 2)
        with self.assertRaises(ValueError):
            self.decode(pages, blocks)
        pages, blocks = note()
        pages[-1][24] = 1
        with self.assertRaises(ValueError):
            self.decode(pages, blocks)


if __name__ == "__main__":
    unittest.main()
