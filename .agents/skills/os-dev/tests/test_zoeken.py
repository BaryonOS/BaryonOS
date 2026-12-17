import importlib.util, json, unittest
from pathlib import Path

ROOT=Path(__file__).resolve().parents[1]
spec=importlib.util.spec_from_file_location("z",ROOT/"scripts/zoeken.py")
z=importlib.util.module_from_spec(spec)
spec.loader.exec_module(z)

class T(unittest.TestCase):
    def test_count(self):
        manifest=json.loads((ROOT/"assets/source-manifest.json").read_text())
        self.assertEqual(len(z.rows()),manifest["source_records"])
        excluded={e["source_id"] for e in json.loads((ROOT/"references/exclusions.json").read_text())}
        self.assertGreaterEqual(manifest["wiki_pages"]+len(excluded),3000)
        self.assertEqual(manifest["pdf_pages"],78)
    def test_excluded_records_never_returned(self):
        # Page Frame Allocation, UEFI and Microkernel are class B records excluded on 16 Dec 2026 (#283).
        excluded={e["source_id"] for e in json.loads((ROOT/"references/exclusions.json").read_text())}
        self.assertLessEqual({"W001411","W001461","W002924"},excluded)
        for query in ("page frame allocation","UEFI","microkernel","paging","ACPI"):
            self.assertFalse(excluded & {r["source_id"] for r in z.search(query)}, query)
    def test_hpet(self):
        self.assertEqual(z.search("HPET")[0]["title"],"HPET")
    def test_title_filter(self):
        hits=z.search("timer",title="HPET")
        self.assertTrue(hits)
        self.assertTrue(all("hpet" in r["title"].casefold() for r in hits))
    def test_multiboot(self):
        self.assertEqual(z.search("multiboot")[0]["title"],"Multiboot")
    def test_pdf(self):
        self.assertTrue(all(r["kind"]=="pdf" for r in z.search("interrupt","pdf")))
    def test_book_page(self):
        r=next(r for r in z.rows() if r["source_id"]=="B053")
        self.assertIn("Paging",z.body(r))

if __name__=="__main__":
    unittest.main()
