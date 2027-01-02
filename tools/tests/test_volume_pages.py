"""Synthetic v7 page pairs for the cold installation oracle."""
from pathlib import Path
import struct
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from volume_disk import fnv
from volume_pages import pages


VOLUME = bytes(range(16))
SECTORS = 190460


def sealed(number, generation, allocated=0):
    kind = 2 if number == 298 else 1
    head = struct.pack("<8sH2xIQ", b"BRYNPAGE", kind, number, generation)
    body = head + allocated.to_bytes(4032, "little")
    return body + struct.pack("<Q32x", fnv(VOLUME + body))


class VolumePagesTests(unittest.TestCase):
    def setUp(self):
        # 298 record pages fit before the free map. Initial pages occupy
        # their second places. The first save moves only page 0 and the map.
        self.header = struct.pack("<16sQIII", VOLUME, SECTORS, 7, 1, 0)
        self.image = {7244 + 16 * i: sealed(i, 1) for i in (*range(7), 298)}
        self.image[7236] = sealed(0, 3)
        self.image[12004] = sealed(298, 3, 0x201)
        self.root = [b"\x7e" + bytes(511)] + [bytes(512)] * 14
        self.root.append(struct.pack("<H8sH8s460xH30x", 0, self.image[7236][4056:4064],
                                     298, self.image[12004][4056:4064], 2))
        self.reads = []

    def read(self, first, count):
        self.assertEqual(count, 8)
        self.reads.append(first)
        return self.image.get(first, bytes(4096))

    def test_reads_only_the_active_pairs(self):
        records, used, first, count = pages(self.read, SECTORS, 3, self.header, self.root)
        self.assertEqual(records, [self.image[7236]] + [self.image[7244 + 16 * i] for i in range(1, 7)])
        self.assertEqual((used, first, count), ({0, 9}, 12020, 22305))
        self.assertCountEqual(self.reads, [*range(7236, 7348, 8), 12004, 12012])

    def test_damaged_current_page_cannot_fall_back_to_the_old_one(self):
        original = self.image[7236]
        self.image[7236] = original[:24] + b"\x01" + original[25:]
        with self.assertRaises(ValueError):
            pages(self.read, SECTORS, 3, self.header, self.root)

    def test_newer_intact_alternate_reveals_a_lost_write(self):
        self.image[7244] = sealed(0, 4)
        with self.assertRaises(ValueError):
            pages(self.read, SECTORS, 4, self.header, self.root)
    def test_clean_commit_retains_only_exact_inactive_residue_of_the_cut(self):
        # Page 1 is not part of the next commit. Its inactive copy need not be repaired.
        for residue in (b"interrupted" + bytes(4085), sealed(1, 3), sealed(1, 4)):
            with self.subTest(residue=residue[:24]):
                self.setUp()
                # This page has already changed; a zero prior copy is not normal formatting.
                self.image[7260] = sealed(1, 2)
                self.image[7252] = residue
                cut_copies = {}
                pages(self.read, SECTORS, 3, self.header, self.root,
                      power_cut=True, cut_copies=cut_copies)
                # The next clean save changes page 0, not page 1.
                self.image[7244] = sealed(0, 4)
                self.root[0] = b"\x7f" + bytes(511)
                self.root[-1] = struct.pack("<H8s470xH30x", 0, self.image[7244][4056:4064], 1)
                with self.assertRaises(ValueError):
                    pages(self.read, SECTORS, 4, self.header, self.root)
                pages(self.read, SECTORS, 4, self.header, self.root, cut_copies=cut_copies)
                self.image[7252] = b"x" + residue[1:]
                with self.assertRaises(ValueError):
                    pages(self.read, SECTORS, 4, self.header, self.root, cut_copies=cut_copies)
                self.image[7252] = bytes(4096)
                if residue == sealed(1, 4):
                    pages(self.read, SECTORS, 4, self.header, self.root, cut_copies=cut_copies)
                    # Even a well-sealed changed active page cannot use the cleanup exception.
                    self.image[7260] = sealed(1, 3)
                    with self.assertRaises(ValueError):
                        pages(self.read, SECTORS, 4, self.header, self.root, cut_copies=cut_copies)
                    self.image[7260] = sealed(1, 2)
                else:
                    with self.assertRaises(ValueError):
                        pages(self.read, SECTORS, 4, self.header, self.root, cut_copies=cut_copies)
                self.image[7252] = residue
                self.image[7260] = sealed(1, 3)
                with self.assertRaises(ValueError):
                    pages(self.read, SECTORS, 4, self.header, self.root, cut_copies=cut_copies)
                self.image[7260] = sealed(1, 2)
                self.image[7244] = b"x" + self.image[7244][1:]
                with self.assertRaises(ValueError):
                    pages(self.read, SECTORS, 4, self.header, self.root, cut_copies=cut_copies)

    def test_blank_copy_at_cut_cannot_hide_a_later_missing_prior_copy(self):
        for version, second in ((2, True), (1, False)):
            with self.subTest(version=version, second=second):
                self.setUp()
                current = 7252 + 8 * second
                other = 7252 + 8 * (not second)
                self.image[current] = sealed(1, version)
                self.image[other] = bytes(4096)
                places = 0x7e if second else 0x7c
                self.root[0] = bytes([places]) + bytes(511)
                cut_copies = {}
                pages(self.read, SECTORS, 3, self.header, self.root,
                      power_cut=True, cut_copies=cut_copies)
                self.image[7244] = sealed(0, 4)
                self.root[0] = bytes([places | 1]) + bytes(511)
                self.root[-1] = struct.pack("<H8s470xH30x", 0, self.image[7244][4056:4064], 1)
                with self.assertRaisesRegex(ValueError, "missing prior copy of v7 page 1"):
                    pages(self.read, SECTORS, 4, self.header, self.root, cut_copies=cut_copies)
                self.assertNotIn(other, cut_copies)

    def test_sealed_map_cannot_allocate_the_first_block_beyond_the_volume(self):
        self.image[12004] = sealed(298, 3, 1 << 22305)
        listed = self.root[-1]
        self.root[-1] = listed[:12] + self.image[12004][4056:4064] + listed[20:]
        with self.assertRaises(ValueError):
            pages(self.read, SECTORS, 3, self.header, self.root)

    def test_excess_pages_are_rejected_before_io(self):
        header = struct.pack("<16sQIII", VOLUME, SECTORS, 8, 1, 0)
        with self.assertRaises(ValueError):
            pages(self.read, SECTORS, 3, header, self.root)
        self.assertEqual(self.reads, [])
