import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import volume_disk as v
from soak_check import soak_check


def image(*tables):
    """Tables as (generation, {object: text}) listing only the objects that
    generation writes; each table in slot generation % 2, chunks in order."""
    raw, chunk = bytearray(v.empty_image_bytes()), 0
    entries = [v.empty_entry() for _ in range(v.OBJECTS)]
    for generation, objects, *touched in tables:
        for obj in (touched[0] if touched else ()):  # metadata only: new request id and stamp
            entries[obj] = dict(entries[obj], request_id=generation, modified=generation)
        for obj, data in objects.items():
            at = (v.FIRST + v.DATA_START + chunk * v.CHUNK_SECTORS) * v.SECTOR
            raw[at:at + len(data)] = data
            current = dict(v.empty_version(), revision=generation, length=len(data), name=b"Doc",
                           content_sum=v.fnv(data), chunks=[chunk], sums=[v.fnv(data)])
            entries[obj] = dict(v.empty_entry(), revision=generation, request_id=generation, created=1,
                                modified=generation, present=True, current=current)
            chunk += 1
        for index, sector in enumerate(v.encode_table(generation, generation, entries)):
            start = (v.FIRST + (generation % 2) * v.TABLE_SECTORS + index) * v.SECTOR
            raw[start:start + v.SECTOR] = sector
    return bytes(raw)


def save(obj, data):
    return {"object": obj, "length": len(data), "content_sum": v.fnv(data)}


class SoakCheck(unittest.TestCase):
    first = image((1, {0: b"hallo"}))
    second = image((1, {0: b"hallo"}), (2, {3: b"wereld"}))

    def test_restart_chain_passes(self):
        state = soak_check(self.first, None, [save(0, b"hallo")])
        self.assertEqual(state["generation"], 1)
        state = soak_check(self.second, state, [save(3, b"wereld")])
        self.assertEqual(soak_check(self.second, state, [])["generation"], 2)

    def test_refusals(self):
        later = soak_check(self.second, None, [])
        cases = (
            (self.first, later, []),                                  # generation went back
            (self.second, None, [save(3, b"werelt")]),                # confirmed bytes differ
            (self.second, None, [save(5, b"x")]),                     # confirmed save missing
            (self.second, soak_check(self.first, None, []), []),      # unconfirmed change
            (self.second, None, [{"object": 0, "length": 5}]),        # malformed record
            (self.second, None, [{"object": "0", "length": 5, "content_sum": 0}]),  # wrong type
            (self.second, None, [["object", 0]]),                     # not a record
            (image((1, {0: b"hallo"}), (2, {}, {0})), soak_check(self.first, None, []), []),  # metadata-only change
        )
        for raw, previous, confirmed in cases:
            with self.assertRaises(ValueError):
                soak_check(raw, previous, confirmed)
        torn = bytearray(self.second)
        torn[(v.FIRST + v.DATA_START + 1 * v.CHUNK_SECTORS) * v.SECTOR] ^= 1  # chunk checksum
        with self.assertRaises(ValueError):
            soak_check(bytes(torn), None, [])
        outside = bytearray(self.second)
        outside[0] ^= 1  # canary outside the granted volume
        with self.assertRaises(ValueError):
            soak_check(bytes(outside), None, [])


if __name__ == "__main__":
    unittest.main()
