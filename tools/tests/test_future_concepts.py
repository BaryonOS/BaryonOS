"""The concept inventory stays complete, and its counts match its entries."""
import json
import unittest
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SIZES = {"A": 9, "B": 12, "C": 13, "D": 5, "E": 17, "F": 5, "G": 6, "H": 16, "I": 11, "J": 3}


class FutureConceptsTest(unittest.TestCase):
    def test_inventory(self):
        data = json.loads((ROOT / "docs/design/future-concepts.json").read_text(encoding="utf-8"))
        concepts, terms = data["concepts"], data["terms"]
        ids = [concept["id"] for concept in concepts]
        self.assertEqual(ids, [f"{part}{n:02}" for part, size in SIZES.items() for n in range(1, size + 1)])
        for concept in concepts:
            with self.subTest(concept["id"]):
                self.assertTrue(all(value for key, value in concept.items() if key != "refs"))
                self.assertEqual([ref for ref in concept["refs"] if not (ROOT / ref).exists()], [])
                self.assertIn(concept["group"], data["groups"])
                for field in ("fits_vision", "evidence", "feasible", "class", "decision", "priority"):
                    self.assertIn(concept[field], terms[field])
                self.assertEqual(concept["priority"] == "E", concept["decision"] == "reject")
        for field in ("class", "priority"):
            counts = Counter(concept[field] for concept in concepts)
            self.assertEqual(data["counts"][field], {key: counts[key] for key in terms[field]})
        self.assertEqual(data["counts"]["total"], len(ids))
        for group in data["groups"].values():
            self.assertLessEqual(set(group["sources"]), set(data["sources"]))
        for foundation in data["foundations"]:
            self.assertLessEqual(set(foundation["serves"]), set(ids))
            self.assertTrue(foundation["refs"] and all((ROOT / ref).exists() for ref in foundation["refs"]))


if __name__ == "__main__":
    unittest.main()
