"""Regression checks for the visitor-site navigation and generated pages."""

import importlib.util
import unittest
from html.parser import HTMLParser
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
SITE = ROOT / "docs" / "pages"
BUILDER = ROOT / "docs" / "pages-source" / "build_docs.py"


def load_builder():
    spec = importlib.util.spec_from_file_location("baryonos_pages_builder", BUILDER)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class VisitorParser(HTMLParser):
    def __init__(self):
        super().__init__()
        self.links = []
        self.ids = []
        self.labels = []
        self.versions = []

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if "id" in attrs:
            self.ids.append(attrs["id"])
        if tag == "label":
            self.labels.append(attrs.get("for"))
        if tag == "input" and attrs.get("name") == "version":
            self.versions.append(attrs)
        if tag == "a":
            href = attrs.get("href")
            if href:
                self.links.append(href)


class PagesSiteTests(unittest.TestCase):
    """The primary destination, generated output and local-link invariants."""

    @classmethod
    def setUpClass(cls):
        cls.builder = load_builder()
        cls.pages = cls.builder.render()

    def test_primary_destination_has_one_active_navigation_item(self):
        cases = {
            SITE / "docs" / "index.html": 'href="/docs/" aria-current="page"',
            SITE / "docs" / "progress" / "index.html": 'href="/docs/" aria-current="true"',
            SITE / "docs" / "contribute" / "index.html": 'href="/docs/" aria-current="true"',
            SITE / "status" / "index.html": 'href="/status/" aria-current="page"',
            SITE / "contribute" / "index.html": 'href="/contribute/" aria-current="page"',
            SITE / "search" / "index.html": 'form class="header-search" role="search" action="/search/" method="get" aria-current="page"',
        }
        for path, expected in cases.items():
            with self.subTest(path=path):
                content = self.pages[path]
                header = content.split("</header>", 1)[0]
                self.assertEqual(header.count("aria-current="), 1)
                self.assertLessEqual(self.pages[path].count('aria-labelledby="guide-title"'), 1)
                self.assertIn(expected, header)

    def test_primary_links_do_not_route_status_or_contribute_through_docs(self):
        pages = list(self.pages.values())
        for content in pages:
            header = content.split("</header>", 1)[0]
            self.assertIn('href="/status/"', header)
            self.assertIn('>Status</a>', header)
            self.assertIn('href="/contribute/"', header)
            self.assertIn('>Contribute</a>', header)
            self.assertIn('form class="header-search" role="search" action="/search/" method="get"', header)
            self.assertIn('<input id="site-header-search" name="q" type="search"', header)
            self.assertIn('class="header-search-icon"', header)
            self.assertIn('<circle cx="10.5" cy="10.5" r="6.5"></circle>', header)
            self.assertNotIn('>Search</a>', header)
            self.assertNotIn('href="/docs/progress/">Status</a>', header)
            self.assertNotIn('href="/docs/contribute/">Contribute</a>', header)

    def test_homepage_preview_pairs_each_choice_with_a_distinct_passage(self):
        """The overview offers local history choices even when scripts are disabled."""
        page = (SITE / "index.html").read_text(encoding="utf-8")
        parser = VisitorParser()
        parser.feed(page)
        self.assertIn("preview", parser.ids)
        self.assertEqual(len(parser.versions), 3)
        self.assertEqual(sum("checked" in v for v in parser.versions), 1)
        self.assertEqual(len({v["aria-describedby"] for v in parser.versions}), 3)
        for choice in parser.versions:
            with self.subTest(version=choice["id"]):
                self.assertEqual(choice["type"], "radio")
                self.assertEqual(parser.labels.count(choice["id"]), 1)
                self.assertEqual(parser.ids.count(choice["aria-describedby"]), 1)

    def test_docs_directory_contains_every_documentation_topic(self):
        directory = self.pages[SITE / "docs" / "index.html"]
        topics = [topic for group in self.builder.GROUPS.values() for topic in group]
        self.assertGreaterEqual(len(topics), 20)
        self.assertNotIn('/docs/contribute/"', directory)
        for slug, title, _ in topics:
            with self.subTest(slug=slug):
                self.assertIn(f'href="{self.builder.topic_route(slug)}"', directory)
                self.assertIn(title, directory)
        self.assertEqual(self.builder.topic_route("autoference"), "/autoference/")
        self.assertEqual(self.builder.topic_route("faq"), "/docs/faq/")

    def test_mission_page_preserves_eurobarometer_evidence_boundary(self):
        mission = self.pages[SITE / "docs" / "mission" / "index.html"]
        self.assertIn("58%", mission)
        self.assertIn("EU-based <em>digital service provider</em>", mission)
        self.assertIn("did not ask whether they would install a European operating system", mission)
        self.assertIn("not an OS adoption forecast", mission)

    def test_plain_language_choices_page_covers_visitor_facing_decisions(self):
        choices = self.pages[SITE / "docs" / "choices" / "index.html"]
        for heading in (
            "Why keep the desktop familiar?",
            "Why build an independent kernel?",
            "Why organise work around Material?",
            "Why are app permissions narrow?",
            "Why is local-first still connected?",
            "Why is accessibility part of the identity?",
            "Why is AI optional and on-device?",
        ):
            with self.subTest(heading=heading):
                self.assertIn(heading, choices)

    def test_search_page_uses_a_local_index_and_minimum_csp(self):
        search = self.pages[SITE / "search" / "index.html"]
        status = self.pages[SITE / "status" / "index.html"]
        overview = (SITE / "index.html").read_text(encoding="utf-8")
        script = self.builder.render_assets()[SITE / "assets" / "search.js"]

        self.assertIn('<form class="site-search" role="search"', search)
        self.assertIn('<label for="site-search-input">', search)
        self.assertIn('id="search-result-status" aria-live="polite"', search)
        self.assertIn('<noscript>', search)
        self.assertIn('href="/docs/#topics"', search)
        self.assertIn("script-src 'self'", search)
        self.assertIn("form-action 'self'", search)
        self.assertIn('<script src="/assets/search.js?v=site-search" defer></script>', search)
        self.assertIn("script-src 'none'", status)
        self.assertIn("form-action 'self'", status)
        self.assertIn("script-src 'none'", overview)
        self.assertIn("form-action 'self'", overview)
        self.assertNotIn("fetch(", script)

        for group in self.builder.GROUPS.values():
            for slug, title, _ in group:
                with self.subTest(slug=slug):
                    self.assertIn(f'"route":"{self.builder.topic_route(slug)}"', script)
                    self.assertIn(f'"title":"{title}"', script)

    def test_faq_and_search_tips_use_native_disclosures(self):
        faq = self.pages[SITE / "docs" / "faq" / "index.html"]
        search = self.pages[SITE / "search" / "index.html"]
        self.assertEqual(faq.count('<details class="disclosure">'), 7)
        self.assertIn('<summary>Can it be installed on a personal computer?</summary>', faq)
        self.assertIn('<details class="disclosure search-tips">', search)
        self.assertIn('<summary>Search tips</summary>', search)

    def test_committed_generated_output_matches_rendered_pages(self):
        for path, content in self.pages.items():
            with self.subTest(path=path):
                self.assertTrue(path.is_file())
                self.assertEqual(path.read_text(encoding="utf-8"), content)

    def test_every_page_names_its_own_address_once(self):
        site = self.builder.SITE_URL
        for path, content in self.pages.items():
            route = "/" + path.parent.relative_to(SITE).as_posix().strip(".") + "/"
            route = route.replace("//", "/")
            expected = "/contribute/" if route == "/docs/contribute/" else route
            with self.subTest(route=route):
                self.assertEqual(content.count('<link rel="canonical"'), 1)
                self.assertIn(f'<link rel="canonical" href="{site}{expected}">', content)
                self.assertIn(f'<meta property="og:url" content="{site}{expected}">', content)

    def test_sharing_metadata_repeats_the_title_and_description(self):
        """A quote or ampersand in a title must not break the attribute that repeats it."""
        import json

        class Head(HTMLParser):
            def __init__(self):
                super().__init__()
                self.meta, self.title, self.scripts, self.data, self.inside = {}, "", [], [], None

            def handle_starttag(self, tag, attrs):
                attrs = dict(attrs)
                if tag == "meta" and "content" in attrs:
                    self.meta[attrs.get("property") or attrs.get("name") or attrs.get("http-equiv")] = attrs["content"]
                if tag == "script":
                    self.scripts.append(attrs)
                if tag == "title" or (tag == "script" and attrs.get("type") == "application/ld+json"):
                    self.inside = tag

            def handle_data(self, data):
                if self.inside == "title":
                    self.title += data
                elif self.inside == "script":
                    self.data.append(data)

            def handle_endtag(self, tag):
                self.inside = None

        for path, content in self.pages.items():
            with self.subTest(path=path):
                head = Head()
                head.feed(content)
                self.assertTrue(head.title)
                self.assertEqual(head.meta["og:title"], head.title)
                self.assertEqual(head.meta["og:description"], head.meta["description"])
                for block in head.data:
                    json.loads(block)
                executable = [s for s in head.scripts if s.get("type") != "application/ld+json"]
                if path != SITE / "search" / "index.html":
                    self.assertEqual(executable, [])

    def test_sitemap_lists_each_page_except_the_moved_one(self):
        assets = self.builder.render_assets()
        sitemap = assets[SITE / "sitemap.xml"]
        site = self.builder.SITE_URL
        routes = set()
        for path in self.pages:
            route = "/" + path.parent.relative_to(SITE).as_posix().strip(".") + "/"
            routes.add(route.replace("//", "/"))
        routes.discard("/docs/contribute/")
        listed = {line.split("<loc>")[1].split("</loc>")[0] for line in sitemap.splitlines() if "<loc>" in line}
        self.assertEqual(listed, {site + route for route in routes})
        self.assertIn(f"Sitemap: {site}/sitemap.xml", assets[SITE / "robots.txt"])
        for path, content in assets.items():
            with self.subTest(path=path):
                self.assertEqual(path.read_text(encoding="utf-8"), content)

    def test_structured_data_is_valid_json_and_cannot_close_its_element(self):
        import json
        block = self.builder.structured_data({"name": "</script><b>"})
        self.assertEqual(block.count("</script>"), 1)
        self.assertEqual(json.loads(block.split(">", 1)[1].rsplit("<", 1)[0]), {"name": "</script><b>"})

    def test_root_relative_page_links_resolve(self):
        pages = dict(self.pages)
        for source, content in pages.items():
            parser = VisitorParser()
            parser.feed(content)
            for href in parser.links:
                if not href.startswith("/"):
                    continue
                route = href.split("#", 1)[0].split("?", 1)[0]
                if not route:
                    continue
                candidate = SITE / route.lstrip("/")
                target = candidate / "index.html" if route.endswith("/") else candidate
                with self.subTest(source=source, href=href):
                    self.assertTrue(target.is_file(), f"missing local page target {target}")


if __name__ == "__main__":
    unittest.main()
