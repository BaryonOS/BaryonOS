"""Regression checks for the visitor-site navigation and generated pages."""

import contextlib
import hashlib
import html
import importlib.util
import io
import json
import os
import re
import shutil
import subprocess
import tempfile
import unittest
from html.parser import HTMLParser
from pathlib import Path
from unittest import mock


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

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if "id" in attrs:
            self.ids.append(attrs["id"])
        if tag == "label":
            self.labels.append(attrs.get("for"))
        if tag == "a":
            href = attrs.get("href")
            if href:
                self.links.append(href)


class PagesSiteTests(unittest.TestCase):
    """The primary destination, generated output and local-link invariants."""

    POLICY = ("default-src 'none'; style-src 'self'; img-src 'self'; font-src 'self'; media-src 'self'; script-src 'self'; "
              "connect-src 'none'; object-src 'none'; frame-src 'none'; base-uri 'none'; form-action 'self'")

    @classmethod
    def setUpClass(cls):
        cls.builder = load_builder()
        cls.pages = cls.builder.render()

    def test_a_fixed_place_is_marked_only_on_its_own_page(self):
        destinations = ["/", "/docs/functions/", "/status/", "/docs/future/",
                        "/docs/architecture/", "/docs/project/", "/search/"]
        for language in self.builder.active_languages():
            expected = [language.url(route) for route in destinations]
            for route in language.routes:
                address = language.url(route)
                page = self.pages[SITE / address.strip("/") / "index.html"]
                with self.subTest(address=address):
                    header = page.split("</header>", 1)[0].split('<header class="top bar">', 1)[1]
                    self.assertEqual(re.findall(r'<a [^>]*href="([^"]+)"', header), expected)
                    marked = re.findall(r'href="([^"]*)" aria-current="page"', header)
                    self.assertEqual(marked, [address] if address in expected else [])
                    footer = page.split("<footer", 1)[1].split("</footer>", 1)[0]
                    self.assertEqual(footer.count("<h2>"), 3)
                    for target in ("/docs/mission/", "/docs/privacy/", "/autoference/", "/docs/functions/"):
                        self.assertIn(f'href="{language.url(target)}"', footer)
            search, research = (self.pages[SITE / language.url(url).strip("/") / "index.html"]
                                for url in ("/search/", "/docs/research/"))
            self.assertNotEqual(*(re.search(r"<title>(.*?)</title>", body)[1] for body in (search, research)))

    def test_all_pages_lists_every_page_without_scripts(self):
        listed = {route for _, routes in self.builder.PAGE_LIST for route in routes}
        self.assertLessEqual({"/", "/status/", "/contribute/", "/docs/", "/docs/privacy/"}, listed)
        for path, content in self.pages.items():
            if '<html lang="en"' not in content:
                continue
            with self.subTest(path=path):
                self.assertEqual(content.split('<nav id="pages"', 1)[0].count('popovertarget="pages"'), 2)
                pages = content.split('<nav id="pages" popover', 1)[1].split("</nav>", 1)[0]
                self.assertEqual(set(re.findall(r'<a href="([^"]*)"', pages)), listed | {"/search/"} | {self.builder.topic_route(slug) for slug in self.builder.TOPICS})
                # The field that filters the list needs the script, so it stays hidden without it.
                self.assertIn('<div class="filter" hidden>', pages)

    def test_navigation_panels_offer_a_local_close_button_without_scripts(self):
        for code, close in (("en", "Close"), ("nl", "Sluiten"), ("de", "Schließen"), ("fr", "Fermer"), ("es", "Cerrar")):
            home = self.pages[SITE / ("" if code == "en" else code) / "index.html"]
            for target in ("pages", "langs"):
                with self.subTest(language=code, panel=target):
                    panel = home.split(f'<nav id="{target}" popover', 1)[1].split("</nav>", 1)[0]
                    self.assertIn(f'popovertarget="{target}" popovertargetaction="hide">{close}</button>', panel)

    def test_every_page_has_one_heading_and_one_next_step_that_leads_on(self):
        """Each page has a clear next step. Related topics can link back to each other."""
        follows = {}
        for path, content in self.pages.items():
            if '<html lang="en"' not in content:
                continue
            with self.subTest(path=path):
                self.assertEqual(content.count("<h1"), 1)
                steps = re.findall(r'<a class="go1" href="([^"]*)"', content)
                self.assertLessEqual(len(steps), 1)
                route = "/" + path.parent.relative_to(SITE).as_posix().strip(".") + "/"
                follows[route.replace("//", "/")] = steps[0] if steps else None
        self.assertEqual({route for route, step in follows.items() if step is None}, {"/docs/", "/docs/contribute/"})
        for route, step in follows.items():
            if step:
                self.assertIn(step.split("#")[0], follows)
                self.assertNotEqual(route, step)
        # Visitors can reach the project directly even when two guides refer to each other.
        for slug in self.builder.TOPICS:
            page = self.pages[SITE / self.builder.topic_route(slug).strip("/") / "index.html"]
            self.assertIn('href="/contribute/"', page)

    def test_visitor_routes_in_every_language(self):
        destinations = {
            "/": "/status/",
            "/docs/fit/": "/docs/hardware/",
            "/docs/faq/": "/status/",
            "/docs/functions/": "/docs/testing/",
            "/docs/design/": "/docs/profiles/",
            "/docs/profiles/": "/docs/design/",
            "/docs/apps/": "/docs/architecture/",
            "/docs/byuf/": "/docs/recovery/",
            "/docs/haven/": "/docs/packages/",
            "/docs/storage/": "/docs/privacy/",
            "/docs/privacy/": "/docs/architecture/",
            "/docs/local-ai/": "/autoference/",
            "/docs/organisations/": "/docs/hardware/",
            "/docs/mobile/": "/docs/profiles/",
            "/docs/future/": "/docs/research/",
            "/docs/capabilities/": "/status/",
            "/docs/research/": "/docs/sources/",
            "/status/": "/docs/hardware/",
            "/docs/try/": "/docs/testing/",
            "/docs/hardware/": "/status/",
            "/docs/progress/": "/status/",
            "/docs/architecture/": "/docs/testing/",
            "/docs/security/": "/docs/testing/",
            "/docs/recovery/": "/docs/byuf/",
            "/docs/packages/": "/docs/recovery/",
            "/docs/testing/": "/docs/sources/",
            "/docs/repository/": "/docs/sources/",
            "/docs/workflow/": "/contribute/",
            "/docs/project/": "/docs/architecture/",
            "/docs/mission/": "/docs/independence/",
            "/docs/independence/": "/docs/project/",
            "/docs/choices/": "/docs/research/",
            "/contribute/": "/docs/workflow/",
            "/docs/": "/search/",
            "/search/": "/docs/",
            "/docs/sources/": "/docs/testing/",
            "/docs/glossary/": "/search/",
        }
        for language in self.builder.active_languages():
            for route, target in destinations.items():
                with self.subTest(locale=language.code, route=route):
                    path = SITE / language.url(route).strip("/") / "index.html"
                    main = self.pages[path].split("<main ", 1)[1].split("</main>", 1)[0]
                    self.assertIn(f'href="{language.url(target)}"', main)

    def test_repository_connects_search_and_test_on_one_revision(self):
        revision = "d9351e63237906462ad1f0e4aae37147db192851"
        base = f"https://github.com/BaryonOS/BaryonOS/blob/{revision}/"
        for language in self.builder.active_languages():
            path = SITE / language.prefix.strip("/") / "docs/repository/index.html"
            example = self.pages[path].split('id="example-1"', 1)[1].split("</section>", 1)[0]
            for ref in (
                base + "sdk/examples/window-session/src/shell.rs#L4123-L4126",
                base + "tools/run_window_flashes.py#L199-L205",
                "https://github.com/BaryonOS/BaryonOS/pull/2221",
            ):
                self.assertIn(f'href="{ref}"', example)

    def test_research_links_scenario_and_test_before_source_handoff(self):
        for language in self.builder.active_languages():
            docs = SITE / language.prefix.strip("/") / "docs"
            page = self.pages[docs / "research/index.html"]
            method = page.split('id="method"', 1)[1].split("</section>", 1)[0]
            for topic, anchor in (("future", "study-example"), ("testing", "example-2")):
                route = language.url(f"/docs/{topic}/")
                self.assertIn(f'href="{route}#{anchor}"', method)
                self.assertIn(f'id="{anchor}"', self.pages[docs / topic / "index.html"])
            next_step = page.split('class="chap next"', 1)[1].split("</section>", 1)[0]
            self.assertIn(f'class="go1" href="{language.url("/docs/sources/")}"', next_step)
            self.assertIn(f'href="{language.url("/docs/mission/")}"', next_step)

    def test_sources_lead_with_versioned_evidence(self):
        for language in self.builder.active_languages():
            path = SITE / language.prefix.strip("/") / "docs/sources/index.html"
            main = self.pages[path].split("<main ", 1)[1].split("</main>", 1)[0]
            examples = main.split('id="part-1"', 1)[0]
            desktop = examples.split('id="example-1"', 1)[1].split("</section>", 1)[0]
            self.assertIn('src="/assets/native-desktop.png"', desktop)
            self.assertIn('href="/assets/native-desktop.png"', desktop)
            self.assertIn('datetime="2026-12-24"', desktop)
            for ref in (
                "BaryonOS/commit/74c5c8d666b3f8d3ede808b8a3e46f8c828def9f",
                "BaryonOS/blob/dbaa8fd1720437b940a723c193a4379e0468f8f6/docs/LOCAL-PRIVACY-CONTRACT.md",
                "Autoference/blob/5eddc990dbc4bbdcb374f8b105419ecc98a1d692/README.md",
            ):
                self.assertIn(f'href="https://github.com/BaryonOS/{ref}"', examples)
            self.assertEqual(re.findall(r'<time datetime="([^"]+)"', examples),
                             ["2026-12-24", "2026-12-28", "2026-12-28"])

    def test_current_access_limits_and_sources(self):
        for language in self.builder.active_languages():
            docs = SITE / language.prefix.strip("/") / "docs"
            page = self.pages[docs / "privacy/index.html"]
            home = self.pages[docs.parent / "index.html"]
            access = home.split('id="different"', 1)[1].split('</section>', 1)[0]
            self.assertIn(f'href="{language.url("/docs/privacy/")}"', access)
            intro = page.split('<h1 id="h1">', 1)[1].split('class="budget-card"', 1)[0]
            self.assertIn("/docs/progress/assessments/2026-12-23-open-in-sheets.json", intro)
            self.assertIn("/sdk/examples/volume-docs/src/document_probe.rs#L179-L187", intro)
            self.assertLess(page.index(language.html("access.boundary")), page.index(language.html("access.goal")))
            self.assertIn(language.html("access.limit"), page)
            viewers = page.split('<ul class="viewers"', 1)[1].split('</ul>', 1)[0]
            self.assertEqual(len(re.findall(r"<li><h3>[^<]+</h3><p>.+?</p></li>", viewers)), 4)
            self.assertIn('href="https://docs.github.com/en/pages/', viewers)
            self.assertNotRegex(viewers, r"<(?:svg|button|input|select)\b")
            self.assertIn("docs/LOCAL-PRIVACY-CONTRACT.md", page)
            for slug in ("apps", "architecture", "storage"):
                self.assertIn(f'href="{language.url(self.builder.topic_route(slug))}"', page)
            self.assertNotIn("stage-privacy-", page)
            self.assertNotIn('id="appointment', page)
            flow = self.pages[docs / "architecture/index.html"].split('id="example-3"', 1)[1].split('id="part-1"', 1)[0]
            for slug in ("apps", "testing", "hardware", "repository"):
                self.assertIn(f'href="{language.url(self.builder.topic_route(slug))}"', flow)

    def test_hardware_questions_and_app_design_studies(self):
        for language in self.builder.active_languages():
            docs = SITE / language.prefix.strip("/") / "docs"
            hardware = self.pages[docs / "hardware/index.html"]
            self.assertIn(f'href="{language.url("/status/")}"', hardware)
            self.assertIn(f'href="{language.url("/docs/fit/")}#priorities"', hardware)
            for question in ("screenQ", "connectionQ", "recoveryQ"):
                self.assertIn(language.html("study." + question), hardware)
            apps = self.pages[docs / "apps/index.html"]
            self.assertIn(language.html("study.examples"), apps)
            self.assertNotIn('id="h-confirm"', apps)
            self.assertNotIn('id="h-choice"', apps)
            for route in ("/docs/privacy/", "/docs/architecture/"):
                self.assertIn(f'href="{language.url(route)}"', apps.split('class="study-grid"', 1)[1].split('class="wrap read"', 1)[0])
            for name in ("document", "camera"):
                self.assertIn(f'href="/assets/study-{name}.webp"', apps)
                self.assertIn(language.html("study." + name), apps)

    def test_switching_and_design_routes(self):
        for language in self.builder.active_languages():
            prefix = language.prefix.strip("/")
            with self.subTest(prefix=prefix):
                docs = SITE / prefix / "docs"
                fit = self.pages[docs / "fit/index.html"]
                intro = fit.split('<h1 id="h1">', 1)[1].split("</section>", 1)[0]
                self.assertLess(intro.index(language.html("study.fitStatus")),
                                intro.index(language.html("topic.fit.summary")))
                tasks = fit.split('id="priorities"', 1)[1].split("</div>", 1)[0]
                for label, key in (("study.files", "fitFiles"), ("access.hardware", "fitDevices"),
                                   ("study.recoveryLabel", "fitRecover")):
                    self.assertIn(f'<dt>{language.html(label)}</dt><dd>{language.html("study." + key)}</dd>', tasks)
                for target in ("hardware/", "byuf/#check-parts"):
                    self.assertIn(f'href="/{prefix + "/" if prefix else ""}docs/{target}"', fit)
                design = self.pages[docs / "design/index.html"]
                for picture in ("h16-sheets1366.webp", "h16-sheets390.webp",
                                "h16-project-hervatten-1366-donker.webp", "h16-project-hervatten-390-licht.webp"):
                    self.assertIn(picture, design)
                self.assertIn(language.html("study.sheets"), language.bodies["/"])
                self.assertIn('srcset="/assets/study-camera-dark.webp"', self.pages[docs / "apps/index.html"])
                self.assertIn('srcset="/assets/study-motion-dark.webp"', self.pages[docs / "profiles/index.html"])

                for mode in ("licht", "donker"):
                    self.assertIn(f"h16-now-1366-{mode}.jpg", design)
                    self.assertIn(f"h16-vensters-met-reden-1366-{mode}.webp", design)
                self.assertLess(design.index("h16-vensters-met-reden-390-licht.webp"), design.index("h16-graph-390-donker.webp"))
                self.assertNotIn("autoplay", design)
                self.assertIn("h16-graph-390-donker.webp", design)
                self.assertLess(design.index("h16-graph-390-donker.webp"), design.index("h16-data-390-licht.webp"))
                self.assertIn('href="/assets/h16-data-390-licht.webp"', design)
                self.assertIn("/docs/functions/#graph", design)
                self.assertIn("/docs/testing/#example-2", design)

    def test_design_uses_english_figures_when_functions_is_unavailable(self):
        language = self.builder.Language("nl", "Nederlands", "nl_NL")
        language.routes.remove("/docs/functions/")
        del language.bodies["/docs/functions/"]
        design = self.builder.with_studies(language, "design", self.builder.chapter(language, "design"))
        self.assertIn('<div class="study-pair" lang="en"><figure', design)
        self.assertIn("h16-graph-390-donker.webp", design)
        self.assertIn("h16-data-390-licht.webp", design)
        self.assertIn('href="/docs/functions/#graph"', design)
        self.assertIn('href="/nl/docs/testing/#example-2"', design)

    def test_language_scope_is_reachable_in_the_current_language(self):
        for prefix in ("", "nl", "de", "fr", "es"):
            with self.subTest(prefix=prefix):
                root = SITE / prefix
                route = ("/" + prefix if prefix else "") + "/docs/profiles/#interface-language"
                for slug in ("status", "docs/functions"):
                    main = self.pages[root / slug / "index.html"].split("<main ", 1)[1].split("</main>", 1)[0]
                    self.assertIn(f'href="{route}"', main)
                profile = self.pages[root / "docs/profiles/index.html"]
                self.assertEqual(profile.count('id="interface-language"'), 1)
                scope = profile.split('id="interface-language"', 1)[1].split("</li>", 1)[0]
                self.assertIn("/ui/locales/README.md#L3-L16", scope)

    def test_profiles_distinguish_input_and_account_evidence(self):
        for language in self.builder.active_languages():
            with self.subTest(language=language.prefix):
                path = SITE / language.prefix.strip("/") / "docs/profiles/index.html"
                main = self.pages[path].split("<main ", 1)[1].split("</main>", 1)[0]
                main = main.split("</article>", 1)[0]
                keyboard = main.index("/2026-12-24-sticky-keys.json")
                account = main.index("/2026-12-28-installed-sign-in.json")
                self.assertLess(keyboard, account)
                self.assertIn("/NATIVE-WINDOW-SESSION.md#L92-L", main[account:])
                self.assertIn("/2026-12-30-sign-in-refusals.json", main[account:])

    def test_resume_study_matches_phone_preferences_before_light_fallback(self):
        for prefix in ("", "nl", "de", "fr", "es"):
            for route in ("", "docs/design", "docs/mobile"):
                with self.subTest(prefix=prefix, route=route):
                    page = self.pages[SITE / prefix / route / "index.html"]
                    picture, = (p for p in re.findall(r"<picture>(.*?)</picture>", page, re.S)
                                if "h16-project-hervatten" in p)
                    phone = "h16-project-hervatten-390-"
                    self.assertLess(picture.index(phone + "donker-contrast.webp"),
                                    picture.index(phone + "donker.webp"))
                    self.assertLess(picture.index(phone + "donker.webp"),
                                    picture.index(phone + "licht.webp"))
                    if route == "docs/mobile":
                        self.assertNotIn("-1366-", picture)

    def test_homepages_separate_responsive_study_from_native_evidence(self):
        for prefix in ("", "nl", "de", "fr", "es"):
            with self.subTest(prefix=prefix):
                page = self.pages[SITE / prefix / "index.html"]
                article = page.split('<article class="home-story"', 1)[1].split("</article>", 1)[0]
                lead, rest = article.split('id="story"', 1)
                story, proof = rest.split('id="far"', 1)
                evidence, calculator = proof.split('id="calculator"', 1)
                opening = lead.split('id="daily"', 1)[0]
                self.assertIn("europ", opening.split('class="home-kicker"', 1)[1].casefold())
                self.assertIn('h16-graph-390-donker.webp', calculator)
                self.assertIn('/docs/functions/#graph', calculator)
                self.assertIn('id="graph"', self.pages[SITE / prefix / 'docs/functions/index.html'])
                self.assertIn('src="/assets/h16-desk-1366-licht.jpg"', opening)
                self.assertIn('srcset="/assets/h16-desk-1366-donker.jpg"', opening)
                self.assertIn('Horizon 1.6', opening)
                self.assertIn('src="/assets/native-desktop.png"', evidence)
                self.assertNotIn('study-windows.webp', evidence)
                self.assertNotIn("h16-vensters-met-reden", evidence)
                self.assertIn('href="/assets/native-desktop.png"', evidence)
                self.assertIn('/commit/', evidence)
                self.assertIn('/pull/1911', evidence)
                self.assertIn('/docs/functions/', lead)
                self.assertIn('/docs/apps/', lead)
                self.assertIn('class="home-availability"', lead)
                self.assertIn('/docs/future/#travel', story)
                self.assertIn('id="travel"', self.pages[SITE / prefix / 'docs/future/index.html'])
                # Keep the factual overview before the budget, access, resumption and evidence.
                sections = ['facts', 'state', 'daily', 'permission', 'different', 'keep', 'story',
                            'far', 'calculator']
                headings = re.findall(r"<h[1-3][^>]*>(.*?)</h[1-3]>", article)
                self.assertEqual([heading for heading in headings if "?" in heading], [])
                for column in ("is", "may", "plan"):
                    self.assertRegex(article, rf'<div class="{column}"><h3>[^<]+</h3><ul><li>')
                offsets = [article.index(f'id="{key}"') for key in sections]
                self.assertEqual(offsets, sorted(offsets))
                cover = opening.split('id="facts"', 1)[0]
                self.assertEqual(cover.count("<picture>"), 1)
                self.assertNotIn("h16-now-", article)
                self.assertNotIn("study-windows", article)
                self.assertNotIn("h16-vensters-met-reden", article)
                self.assertNotIn("data-scene-file", page)
                future = self.pages[SITE / prefix / "docs/future/index.html"]
                self.assertGreaterEqual(future.count("<mark>42</mark>"), 2)
                self.assertIn("19102614", future)
                if prefix == "nl":
                    self.assertEqual(article.count("Zodat we samen ongestoord in verbinding kunnen blijven."), 1)

    def test_installer_design_and_native_capture_keep_distinct_evidence(self):
        for prefix in ("", "nl", "de", "fr", "es"):
            with self.subTest(prefix=prefix):
                base = SITE / prefix / "docs"
                status = self.pages[base.parent / "status/index.html"].split('<h1 id="h1">', 1)[1]
                intro = status.split("</header>", 1)[0]
                self.assertLess(intro.index('class="lead"'), intro.index('src="/assets/native-desktop.png"'))
                self.assertIn('href="/assets/native-desktop.png"', intro)
                self.assertIn("QEMU", intro)
                trial = self.pages[base / "try/index.html"]
                opening = trial.split('<h1 id="h1">', 1)[1].split('</section>', 1)[0]
                self.assertIn('src="/assets/native-desktop.png"', opening)
                self.assertIn('href="/assets/native-desktop.png"', opening)
                self.assertIn("QEMU", opening)
                self.assertIn(f'href="{"/" + prefix if prefix else ""}/docs/testing/#example-2"', opening)
                self.assertLess(trial.index("LICENSING.md"), trial.index("tools/preflight.py"))
                steps = trial.split('<ol class="guide-steps">', 1)[1].split('</ol>', 1)[0]
                self.assertEqual(re.findall(r"<code>(.*?)</code>", steps), [
                    "python3 -B tools/preflight.py --strict",
                    "python3 -B tools/build.py",
                    "python3 -B tools/run.py --smoke",
                ])
                result = trial.split("tools/run.py --smoke", 1)[1]
                for marker in ("M1:PASS", "QEMU raw=33", "expectation_pass=True", "QEMU raw=", "result.json"):
                    self.assertIn(f"<code>{marker}</code>", result)
                limits = result.split('<code>result.json</code>', 1)[1].split('class="guide-links"', 1)[0]
                root = "/" + prefix if prefix else ""
                self.assertIn(f'href="{root}/docs/progress/"', limits)
                self.assertIn(f'href="{root}/docs/testing/#example-2"', limits)
                self.assertIn({
                    "": "personal data", "de": "personenbezogene Daten", "nl": "persoonsgegevens",
                    "fr": "données personnelles", "es": "datos personales",
                }[prefix], limits)
                recovery = self.pages[base / "recovery/index.html"]
                testing = self.pages[base / "testing/index.html"]
                self.assertIn('src="/assets/study-power.webp"', recovery)
                self.assertIn('srcset="/assets/study-power-small.webp"', recovery)
                self.assertIn('class="study-zoom"', recovery)
                self.assertNotIn('study-power', testing)
                self.assertLess(testing.index('id="example-2"'), testing.index('class="proof-frames"'))
                self.assertLess(testing.index('class="proof-frames"'), testing.index('/pull/1911'))
                self.assertLess(testing.index('/pull/1911'), testing.index('id="example-1"'))
                proof = testing.split('class="proof-frames"', 1)[1].split("</section>", 1)[0]
                self.assertEqual(proof.count('src="/assets/native-desktop.png"'), 3)
                for detail in ("files", "calculator"):
                    self.assertIn(f'class="detail {detail}"', proof)
                self.assertNotRegex(proof, r"<button|\shidden\b")
                self.assertIn('<code>native-window-session-net</code>', testing)
                self.assertIn('/commit/74c5c8d666b3f8d3ede808b8a3e46f8c828def9f', testing)
                # The still frame and the later motion results belong to different runs.
                capture, later = testing.split('id="example-1"', 1)
                self.assertIn('QEMU 11.2.0', capture)
                self.assertIn('/pull/1911', capture)
                self.assertNotIn('/pull/2221', capture)
                self.assertIn('/commit/d9351e63237906462ad1f0e4aae37147db192851', later)
                self.assertIn('/pull/2221', later)
                for page in (testing, recovery):
                    self.assertLess(page.index('id="example-1"'), page.index('id="part-1"'))

    def test_future_research_precedes_readable_scenarios_in_every_language(self):
        for prefix in ("", "nl", "de", "fr", "es"):
            with self.subTest(prefix=prefix):
                page = self.pages[SITE / prefix / "docs/future/index.html"]
                article, activities = page.split("</article>", 1)
                self.assertIn('href="#study-plan"', article)
                self.assertIn('href="#patterns"', article)
                research = activities.split('id="patterns"', 1)[1].split('id="today"', 1)[0]
                self.assertEqual(research.count('class="study-row"'), 6)
                self.assertNotIn("<details", research)
                self.assertIn('href="#today"', article)
                self.assertIn("pubmed.ncbi.nlm.nih.gov/19102614/", article)
                self.assertIn("bucinca2021trust.pdf#page=11", article)
                for section in ("day", "assistant", "assistant-friend", "assistant-work", "resume", "gravity", "history"):
                    self.assertIn(f'id="{section}"', activities)
                resume = activities.split('id="resume"', 1)[1].split("</section>", 1)[0]
                self.assertIn('id="resume-thesis-scene"', resume)
                self.assertEqual(resume.count("<article>"), 10)
                self.assertNotRegex(resume, r"<details|\shidden\b")
                shortcuts = re.findall(r'<a href="#resume"[^>]*><time datetime="([^"]+)"', activities)
                self.assertEqual(shortcuts, ["08:00", "20:00", "22:00"])
                for context in ("friend", "work"):
                    self.assertIn(f'href="#assistant-{context}"', activities)
                for year in (2031, 2036, 2051):
                    self.assertEqual(page.count(f'id="y{year}"'), 1)
                    self.assertIn(f'id="y{year}"', article.split('id="interruption"', 1)[0])
                    self.assertIn(f'href="#y{year}"', activities)

    def test_retired_scenarios_are_absent_including_collapsed_examples(self):
        for path, page in self.pages.items():
            with self.subTest(path=path):
                self.assertNotRegex(page, r'(?:name="(?:photo|place)"|id="(?:history-wall|example-20[0-9]+|assistant-source)")')
                self.assertNotRegex(page, r'\b(?:site-theme|site-motion|scene-list|data-scene-file|data-priorities|data-choice|data-parts|data-travel)\b')
                self.assertNotRegex(page, r'<(?:select|textarea)\b|<input\b(?![^>]*\btype="search")')
                self.assertNotRegex(page, r'<button\b(?![^>]*(?:popovertarget=|type="submit"|autofocus))')
                self.assertNotRegex(page.casefold(), r"photo exhibition|fototentoonstelling|fotoausstellung|exposition photo|exposición fotográfica")

    def test_nothing_is_loaded_from_elsewhere_and_every_drawing_exists(self):
        """The footer says so, and the content security policy has no exception."""
        symbols = set(re.findall(r'<symbol id="([^"]+)"', (SITE / "assets" / "symbols.svg").read_text(encoding="utf-8")))
        for path, content in (self.pages | {SITE / "404.html": self.builder.render_assets()[SITE / "404.html"]}).items():
            with self.subTest(path=path):
                policy = re.search(r'Content-Security-Policy" content="([^"]*)"', content)[1]
                self.assertEqual(policy, self.POLICY)
                self.assertNotRegex(content, r"<[a-z][^<>]*\s(?:style|on[a-z]+)=")
                for source in re.findall(r'\s(?:src|srcset)="([^"]*)"', content):
                    self.assertTrue((SITE / source.split("?")[0].lstrip("/")).is_file(), source)
                self.assertLessEqual(set(re.findall(r'<use href="/assets/symbols\.svg\?v=\d+#([^"]+)"', content)), symbols)
                self.assertNotIn("[[", content)

    def test_pages_stay_light(self):
        """What loads at once and what a whole page weighs have a limit; one visitor gets one theme and one size."""
        def size(address):
            return (SITE / address.split("?")[0].lstrip("/")).stat().st_size

        for path, content in self.pages.items():
            home = path.parent == SITE or (path.parent.parent == SITE and len(path.parent.name) == 2)
            with self.subTest(path=path):
                images = re.findall(r"<img[^>]*>", content)
                sources = {re.search(r' src="([^"]*)"', image)[1] for image in images if 'src="' in image}
                early = {re.search(r' src="([^"]*)"', image)[1] for image in images if 'loading="lazy"' not in image}
                fixed = set(re.findall(r'(?:<script src|rel="(?:preload|stylesheet)"[^>]* href)="([^"]*)"', content))
                video = [re.findall(r'src="([^"]*)"', part) for part in re.findall(r"<video.*?</video>", content, re.S)]
                largest = sum(max(map(size, choices)) for choices in video if choices)
                self.assertLessEqual(len(content.encode()) + sum(map(size, early | fixed)), 700_000 if home else 500_000)
                self.assertLessEqual(len(content.encode()) + sum(map(size, sources | fixed)) + largest,
                                     3_000_000 if home else 1_500_000)
                for part in re.findall(r"<video[^>]*>", content):
                    if "data-scene" in part:
                        wanted = ("controls", "poster=")
                    else:  # it starts only with its own button, over a still picture
                        self.assertIn('class="btn play"', content)
                        self.assertNotIn("autoplay", part)
                        self.assertNotIn(" loop", part)
                        wanted = ("aria-label=",)
                    for word in ("muted", "playsinline", 'preload="none"', *wanted):
                        self.assertIn(word, part)

    def test_docs_directory_contains_every_documentation_topic(self):
        directory = self.pages[SITE / "docs" / "index.html"]
        topics = self.builder.TOPICS
        self.assertGreaterEqual(len(topics), 20)
        self.assertNotIn('/docs/contribute/"', directory)
        messages = self.builder.read_messages("en")
        for slug in topics:
            title = messages[f"topic.{slug}.title"]["text"]
            with self.subTest(slug=slug):
                self.assertIn(f'href="{self.builder.topic_route(slug)}"', directory)
                fragment = (self.builder.SOURCE / "topics" / f"{slug}.html").read_text(encoding="utf-8")
                self.assertTrue("<h1" in fragment or f"topic.{slug}.why" in messages, "says why it matters")
                self.assertIn(title, directory)
        self.assertEqual(self.builder.topic_route("autoference"), "/autoference/")
        self.assertEqual(self.builder.topic_route("faq"), "/docs/faq/")

    def test_mission_page_preserves_eurobarometer_evidence_boundary(self):
        mission = self.pages[SITE / "docs" / "mission" / "index.html"]
        self.assertIn("58%", mission)
        self.assertIn("digital", mission.split("58%", 1)[1][:200])
        self.assertIn("Nobody was asked about an operating system.", mission)

    def test_plain_language_choices_page_covers_visitor_facing_decisions(self):
        choices = self.pages[SITE / "docs" / "choices" / "index.html"]
        for heading in (
            "Why keep the desktop familiar?",
            "Why build an independent kernel?",
            "Why does a file not belong to an app?",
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

        self.assertIn('<form class="site-search js-only" role="search">', search)
        self.assertIn('<label for="site-search-input">', search)
        self.assertIn('id="search-result-status" aria-live="polite"', search)
        self.assertIn('<noscript>', search)
        self.assertIn('href="/docs/#topics"', search)
        self.assertIn("script-src 'self'", search)
        version = hashlib.sha256(script.encode()).hexdigest()[:8]
        self.assertIn(f'<script src="/assets/search.js?v={version}" defer></script>', search)
        self.assertNotIn("search.js", status + overview)
        self.assertNotIn("fetch(", script)

        messages = self.builder.read_messages("en")
        for slug in self.builder.TOPICS:
            title = messages[f"topic.{slug}.title"]["text"]
            with self.subTest(slug=slug):
                self.assertIn(f'"route":"{self.builder.topic_route(slug)}"', script)
                self.assertIn(f'"title":"{title}"', script)

    def test_search_guidance_is_complete_in_every_language(self):
        for language in self.builder.active_languages():
            with self.subTest(locale=language.code):
                page = self.pages[SITE / language.prefix.strip("/") / "search/index.html"]
                for key in ("heading", "label", "help", "results", "prompt", "fallback", "browse", "description"):
                    name = f"search.{key}"
                    self.assertIn(name, language.translated)
                    self.assertIn(language.html(name), page)
                self.assertIn('<h2 id="search-results-title">', page)
                self.assertIn('<p id="search-result-status" aria-live="polite"', page)
                self.assertIn(language.html("search.fallback"), page.split("<noscript>", 1)[1].split("</noscript>", 1)[0])

    def test_local_search_requires_current_verified_privacy_guidance(self):
        read = self.builder.read_messages
        translated = read("nl")
        self.assertIn("/search/", self.builder.Language("nl", "Nederlands", "nl_NL").routes)
        translated["search.help"]["source"] = "outdated"
        with mock.patch.object(self.builder, "read_messages", side_effect=lambda code: translated if code == "nl" else read(code)):
            self.assertNotIn("/search/", self.builder.Language("nl", "Nederlands", "nl_NL").routes)

    def test_search_uses_only_pages_in_the_selected_language(self):
        assets = self.builder.render_assets()
        for language in self.builder.active_languages():
            with self.subTest(locale=language.code):
                folder = SITE / language.prefix.strip("/")
                page = self.pages[folder / "search/index.html"]
                self.assertIn(f'href="{language.prefix}/search/"', self.pages[folder / "docs/index.html"])
                self.assertIn(f'href="{language.prefix}/docs/#topics"', page)
                self.assertNotIn('name="q"', page)
                suffix = "" if language.english else "-" + language.code
                script = assets[SITE / "assets" / f"search{suffix}.js"]
                self.assertNotIn("fetch(", script)
                routes = set(re.findall(r'"route":"([^"]+)"', script))
                self.assertEqual(routes, {language.prefix + route for route in [*language.bodies, "/docs/"]})
                for slug in self.builder.TOPICS:
                    self.assertIn(language.text(f"topic.{slug}.title"), script)

    def test_topic_contents_include_opening_questions_in_reading_order(self):
        for path, page in self.pages.items():
            if '<nav class="rail"' not in page:
                continue
            with self.subTest(path=path):
                article = page.split('<article class="text">', 1)[1].split('</article>', 1)[0]
                opening = article.split('<section id="part-1"', 1)[0]
                expected = re.findall(r'<h2 id="([^"]+)">', opening) + ["part-1"]
                for marker in ('<nav class="rail"', '<details class="fold inpage">'):
                    contents = page.split(marker, 1)[1].split("</ol>", 1)[0]
                    self.assertEqual(re.findall(r'href="#([^"]+)"', contents)[:len(expected)], expected)

    def test_pc_readiness_and_recovery_evidence_are_reachable_before_the_details(self):
        for prefix in ("", "nl/", "de/", "fr/", "es/"):
            with self.subTest(lang=prefix):
                base = SITE / prefix / "docs"
                def article(slug):
                    return self.pages[base / slug / "index.html"].split('<article class="text">', 1)[1].split("</article>", 1)[0]

                faq = article("faq").split("<details", 1)[0]
                for route in ("status/", "docs/testing/#example-2", "docs/privacy/", "docs/recovery/"):
                    self.assertIn(f'href="/{prefix}{route}"', faq)
                priority = article("capabilities").split('id="part-2"', 1)[0]
                self.assertIn(f'href="/{prefix}docs/hardware/"', priority)
                self.assertIn(f'href="/{prefix}status/', priority)
                recovery = article("recovery").split('id="example-2"', 1)[0]
                self.assertIn(f'href="/{prefix}docs/byuf/"', recovery)
                self.assertIn("/tools/run_install.py#L", recovery)

    def test_faq_uses_native_disclosures(self):
        faq = self.pages[SITE / "docs" / "faq" / "index.html"]
        self.assertEqual(faq.count('<details class="fold">'), 7)
        self.assertIn('<summary>Can it be installed on a personal computer?<svg', faq)

    def test_committed_generated_output_matches_rendered_pages(self):
        for path, content in self.pages.items():
            with self.subTest(path=path):
                self.assertTrue(path.is_file())
                self.assertEqual(path.read_text(encoding="utf-8"), content)

    def test_the_roadmap_score_comes_from_the_register(self):
        # A number before "of 100" in any of the five languages; only {score} may stand there.
        typed = re.compile(r"\b\d+(?:\s*/\s*|(?:\s|&nbsp;)+(?:\w+(?:\s|&nbsp;)+){1,3})100\b")
        for example in ("49 of 100", "49 von 100", "49 de 100", "49 points sur 100", "49 van de 100", "49/100", "49&nbsp;of 100"):
            self.assertRegex(example, typed)
        for path in sorted(BUILDER.parent.rglob("*.html")) + sorted(BUILDER.parent.rglob("*.json")):
            with self.subTest(source=path):
                self.assertNotRegex(path.read_text(encoding="utf-8"), typed)
        for path, page in self.pages.items():
            self.assertNotIn("{score}", page, path)
        tracks = json.loads((ROOT / "docs" / "progress.json").read_text(encoding="utf-8"))["tracks"]
        score = sum(gate["points"] for track in tracks for gate in track["gates"] if gate["status"] == "accepted")
        for prefix, text in {
            "": "{} of 100 points", "de": "{} von 100 Punkten", "es": "{} de 100 puntos",
            "fr": "{} points sur 100", "nl": "{} van de 100 punten",
        }.items():
            with self.subTest(language=prefix or "en"):
                self.assertIn(f"<dd>{text.format(score)} ", self.pages[SITE / prefix / "index.html"])

    def test_every_page_names_its_own_address_once(self):
        site = self.builder.SITE_URL
        for path, content in self.pages.items():
            route = "/" + path.parent.relative_to(SITE).as_posix().strip(".") + "/"
            route = route.replace("//", "/")
            expected = route.replace("/docs/contribute/", "/contribute/")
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
                self.assertNotIn("data-spark=", content)
                self.assertIn('href="/assets/site-4.css?v=29"', content)
                head = Head()
                head.feed(content)
                self.assertTrue(head.title)
                self.assertEqual(head.meta["og:title"], head.title)
                self.assertEqual(head.meta["og:image"], f"{self.builder.SITE_URL}/assets/share.jpg")
                self.assertTrue((SITE / "assets" / "share.jpg").is_file())
                self.assertEqual(head.meta["og:image:alt"], "Baryon OS")
                self.assertEqual(head.meta["twitter:card"], "summary_large_image")
                self.assertEqual(head.meta["og:description"], head.meta["description"])
                for block in head.data:
                    json.loads(block)
                executable = [s for s in head.scripts if s.get("type") not in ("application/ld+json", "application/json")]
                expected = ["/assets/site-4.js?v=15", "/assets/language.js?v=2"]
                if path.parent.name == "search":
                    suffix = "" if path.parent.parent == SITE else "-" + path.parent.parent.name
                    filename = f"search{suffix}.js"
                    digest = hashlib.sha256((SITE / "assets" / filename).read_bytes()).hexdigest()
                    expected.append(f"/assets/{filename}?v={digest[:8]}")
                self.assertEqual([s["src"] for s in executable], expected)

    def test_static_scenarios_explain_the_comparison(self):
        for language in self.builder.active_languages():
            root = SITE / language.prefix.strip("/")
            for route in ("autoference", "docs/byuf", "docs/organisations"):
                self.assertNotIn("<select", self.pages[root / route / "index.html"])
            page = self.pages[root / "autoference/index.html"]
            intro = page.split('<h1 id="h1">', 1)[1].split("</section>", 1)[0]
            self.assertIn(f'<p class="lead">{language.html("topic.autoference.why")}</p>', intro)
            self.assertNotIn(language.html("topic.autoference.summary"), intro)
            self.assertIn(f'href="https://autoference.baryonos.org{language.prefix}/"', page)
            for reason in ("adaptive.callReason", "adaptive.exportReason"):
                self.assertIn(language.html(reason), page.split('id="adaptive"', 1)[1].split("<details", 1)[0])
            offices = self.pages[root / "docs/organisations/index.html"]
            growth, outage = offices.split('id="org-demo"', 1)[1].split('id="org-outage"', 1)
            for key in ("org.firstOffice", "org.threeOffices", "org.checks"):
                self.assertIn(language.html(key), growth)
            for key in ("org.offline", "org.edited", "org.conflict", "org.recovery"):
                self.assertIn(language.html(key), outage)

    def test_project_explains_the_evidence_before_measurements(self):
        for language in self.builder.active_languages():
            path = SITE / language.prefix.strip("/") / "docs/byuf/index.html"
            page = self.pages[path]
            section = page.split('<section id="project"', 1)[1].split("</section>", 1)[0]
            self.assertLess(section.index(language.html("project.evidence")), section.index('class="fold project-measures"'))
            self.assertNotRegex(section, r'project-(?:tool|preview)|data-editor=')

    def test_scenarios_are_available_in_each_language_only_on_their_own_page(self):
        assets = self.builder.render_assets()
        for topic, name, section, keys in (
            ("autoference", "adaptive", "adaptive", ("adaptive.intro", "adaptive.limits")),
            ("byuf", "project", "project", ("project.title", "project.evidence")),
            ("organisations", "organisation", "org-demo", ("org.label", "org.recovery")),
            ("privacy", "xray", "xray", ("xray.copies", "xray.limits")),
            ("future", "horizons", "horizons", ("horizons.source", "horizons.scope")),
            ("future", "history", "history", ("history.intro", "history.source")),
            ("future", "assistant", "assistant", ("assistant.noAccess", "assistant.missingHint", "assistant.friendContext", "assistant.workContext")),
            ("future", "resume", "resume", ("resume.scope", "resume.thesis", "resume.music")),
            ("future", "gravity", "gravity", ("gravity.budgetDetail", "gravity.coincidence")),
        ):
            stylesheet = f"/assets/{name}.css"
            version = hashlib.sha256(assets[SITE / stylesheet[1:]].encode()).hexdigest()[:8]
            pages = {SITE / language.prefix.strip("/") / self.builder.topic_route(topic).strip("/") / "index.html": language
                     for language in self.builder.active_languages()}
            for path, content in self.pages.items():
                with self.subTest(topic=topic, path=path):
                    self.assertEqual(content.count(f'<section id="{section}"'), int(path in pages))
                    self.assertEqual(content.count(stylesheet), int(path in pages))
                    if path in pages:
                        self.assertIn(f'{stylesheet}?v={version}', content)
                        for key in keys:
                            self.assertIn(pages[path].html(key), content)

    def test_each_migration_step_has_a_local_explanation_without_scripts(self):
        for language in self.builder.active_languages():
            path = SITE / language.prefix.strip("/") / "docs/organisations/index.html"
            intro = self.pages[path].split('<header class="wrap app-intro">', 1)[1].split('</header>', 1)[0]
            for route in ("/status/", "/docs/privacy/", "/docs/hardware/"):
                self.assertIn(f'href="{language.url(route)}"', intro, path)
            self.assertIn('href="#see"', intro, path)
            self.assertIn('<section id="see"', self.pages[path], path)
            road = self.pages[path].split('<section id="road"', 1)[1].split("</section>", 1)[0]
            labels = re.findall(r"<p><b>[0-9]+\. ([^<]+)</b>", road)
            notes = re.findall(r"<p><b>([0-9]+)\. [^<]+</b> ([^<]+)</p>", road)
            self.assertEqual(len(set(labels)), 4, path)
            self.assertEqual([n for n, text in notes if text.strip()], ["1", "2", "3", "4"], path)

    def test_byuf_times_distinguish_recovery_from_full_reads(self):
        evidence = json.loads(BUILDER.with_name("byuf-measures.json").read_text())
        rows = [evidence["recovery"][name] for name in ("standardRead", "standardCheck", "read", "check")]
        rows += [evidence["everyday"][name] for name in ("plain", "folder", "archive", "byuf")]
        for language in self.builder.active_languages():
            with self.subTest(lang=language.code):
                route = language.url("/docs/byuf/")
                page = self.pages[SITE / route.strip("/") / "index.html"]
                panel = page.split('class="fold project-measures">', 1)[1].split("</details>", 1)[0]
                self.assertIn(language.html("measure.conditions"), panel)
                self.assertIn(language.html("measure.note"), panel)
                self.assertIn(evidence["date"], panel)
                pairs = re.findall(r"<dd>([0-9.,]+) / ([0-9.,]+)</dd>", panel)
                self.assertEqual(len(pairs), len(rows))
                for pair, row in zip(pairs, rows, strict=True):
                    for value, key in zip(pair, ("median", "p95"), strict=True):
                        self.assertIn("." if language.english else ",", value)
                        self.assertAlmostEqual(float(value.replace(",", ".")) * 1e6, row[key], delta=501)
                index = {entry["route"]: entry["text"] for entry in self.builder.search_entries(language)}
                self.assertIn(language.text("measure.title"), index[route])
                del language.translated["measure.conditions"]
                examples = self.builder.localized_examples(language)
                self.assertNotIn("project-measures", examples["project"])
                self.assertIn("day", examples)

    def test_local_search_includes_only_available_example_introductions(self):
        for language in self.builder.active_languages():
            index = {entry["route"]: entry["text"] for entry in self.builder.search_entries(language)}
            for name, (slug, _) in self.builder.STUDY_TOPICS.items():
                route = language.url(self.builder.topic_route(slug))
                key = "org" if name == "organisation" else name
                self.assertIn(language.text(f"{key}.title"), index[route], (language.code, key))
                if key in ("adaptive", "day", "history", "horizons"):
                    self.assertIn(language.text(f"{key}.intro"), index[route], (language.code, key))
            del language.translated["adaptive.proposal"]
            text = " ".join(entry["text"] for entry in self.builder.search_entries(language))
            self.assertNotIn(language.text("adaptive.intro"), text)
            self.assertNotIn(language.text("day.intro"), text)

    def test_future_scenario_links_directly_to_local_method_and_design(self):
        for language in self.builder.active_languages():
            with self.subTest(lang=language.code):
                root = SITE / language.prefix.strip("/") / "docs"
                scenario = self.pages[root / "future/index.html"].split('id="y2051"', 1)[1].split("</section>", 1)[0]
                destinations = re.findall(r'<a href="([^"]+)"', scenario)
                self.assertEqual(destinations, [f"{language.prefix}/docs/research/#method", f"{language.prefix}/docs/design/"])
                self.assertIn('id="method"', self.pages[root / "research/index.html"])
                self.assertIn(root / "design/index.html", self.pages)

    def test_day_links_reach_local_examples_and_require_a_complete_route(self):
        languages = self.builder.active_languages()
        for language in languages:
            path = SITE / language.prefix.strip("/") / "docs/future/index.html"
            day = self.pages[path].split('<nav id="day"', 1)[1].split("</nav>", 1)[0]
            self.assertEqual(day.count("<time "), 10)
            self.assertEqual(len(re.findall(r"</a><p>[^<]+</p></li>", day)), 10)
            links = re.findall(r'<a href="([^"]*)#([^"]+)"', day)
            self.assertEqual(len(links), 10)
            for route, anchor in links:
                if route:
                    self.assertTrue(route.startswith(language.prefix + "/"), route)
                target = SITE / route.strip("/") / "index.html" if route else path
                self.assertIn(f'id="{anchor}"', self.pages[target])

        nl = next(language for language in languages if language.code == "nl")
        del nl.translated["adaptive.proposal"]
        pages = self.builder.render_language(nl, languages, self.builder.render_assets())
        future = pages[SITE / "nl/docs/future/index.html"]
        self.assertNotIn('<nav id="day"', future)
        self.assertNotIn("/assets/day.", future)
        self.assertIn('<section id="assistant"', future)

    def test_former_contribution_address_leads_to_each_local_destination(self):
        for language in self.builder.active_languages():
            with self.subTest(language=language.code):
                prefix = SITE / language.prefix.strip("/")
                page = self.pages[prefix / "docs/contribute/index.html"]
                for key in ("moved.title", "moved.description", "moved.text"):
                    self.assertIn(key, language.translated)
                    self.assertIn(language.html(key), page)
                self.assertIn(f'<html lang="{language.code}"', page)
                self.assertRegex(page, f'<a class="btn" href="{language.prefix}/contribute/">[^<]+<svg')
                destination = self.pages[prefix / "contribute/index.html"]
                alternate = r'<link rel="alternate" hreflang="[^"]+" href="[^"]+">'
                self.assertEqual(re.findall(alternate, page), re.findall(alternate, destination))
                if not language.english:
                    self.assertNotIn(self.builder.read_messages("en")["moved.description"]["text"], page)
                    self.assertNotIn("Contribute has moved", page)

    def test_sitemap_lists_each_page_except_the_moved_one(self):
        assets = self.builder.render_assets()
        sitemap = assets[SITE / "sitemap.xml"]
        site = self.builder.SITE_URL
        routes = set()
        for path in self.pages:
            route = "/" + path.parent.relative_to(SITE).as_posix().strip(".") + "/"
            routes.add(route.replace("//", "/"))
        for language in self.builder.active_languages():
            routes.discard(language.url("/docs/contribute/"))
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

    def test_status_marks_match_their_words(self):
        words = {
            "en": {"demonstrated": "demonstrated", "experimental": "experimental", "planned": "planned", "direction": "long-term direction"},
            "nl": {"demonstrated": "aangetoond", "experimental": "experimenteel", "planned": "gepland", "direction": "richting op lange termijn"},
            "de": {"demonstrated": "nachgewiesen", "experimental": "experimentell", "planned": "geplant", "direction": "langfristige Richtung"},
            "fr": {"demonstrated": "démontré", "experimental": "expérimental", "planned": "prévu", "direction": "orientation à long terme"},
            "es": {"demonstrated": "demostrado", "experimental": "experimental", "planned": "previsto", "direction": "dirección a largo plazo"},
        }
        for path, content in self.pages.items():
            with self.subTest(path=path):
                language = re.search(r'<html lang="([a-z]+)"', content)[1]
                label = {"fr": "État\u00a0: ", "es": "Estado: "}.get(language, "Status: ")
                labels = re.findall(rf'<strong class="status-mark" data-status="([^"]*)">{label}([^<]*)', content)
                self.assertEqual(len(labels), content.count(">" + label))
                self.assertEqual(len(labels), content.count("data-status="))
                for state, text in labels:
                    if language == "de":
                        text = re.sub(r"^als (Ganzes|vollständiger \w+) ", "", text)
                    self.assertTrue(text.startswith(words[language][state]), text)

    def test_links_stay_in_the_language_of_the_page(self):
        for language in self.builder.active_languages():
            for path, content in self.pages.items():
                if language.english or f'<html lang="{language.code}"' not in content:
                    continue
                with self.subTest(path=path):
                    main = content.split("<main", 1)[1].split("</main>", 1)[0]
                    for route in re.findall(r'<a\b[^>]*?\shref="(/[^"#?]*)', main):
                        self.assertNotIn(route, language.routes)
                    for route in ("/docs/", "/status/", "/contribute/"):
                        self.assertIn(f'href="{language.url(route)}"', content.split('<nav id="pages"', 1)[1])

    def test_language_menu_and_suggestion(self):
        """The menu works without the script, and a suggestion names only a page that exists in that language."""
        languages = {language.code: language for language in self.builder.active_languages()}
        for path, content in self.pages.items():
            with self.subTest(path=path):
                menu = re.search(r'<nav id="langs" popover.*?</nav>', content, re.S)[0]
                self.assertEqual(menu.count("<a "), len(languages))
                self.assertEqual(menu.count('aria-current="true"'), 1)
                self.assertIn("script-src 'self'", content)
                alternates = dict(re.findall(r'<link rel="alternate" hreflang="([a-z]{2})" href="([^"]*)"', content))
                offers = {}
                for href, code, offer in re.findall(r'<a href="([^"]*)" lang="([a-z]{2})"[^>]* data-offer="([^"]+)"', menu):
                    self.assertEqual(alternates[code], self.builder.SITE_URL + href)
                    offers[code] = offer
                page = re.search(r'<html lang="([a-z]+)"', content)[1]
                self.assertEqual(offers, {code: languages[code].html("language.offer") for code in alternates if code != page})
        script = (SITE / "assets" / "language.js").read_text(encoding="utf-8")
        for word in ("fetch(", "cookie", "http", "location", "innerHTML", "open("):
            self.assertNotIn(word, script)

    @unittest.skipUnless(shutil.which("node") or os.environ.get("CI"), "needs Node.js")
    def test_language_suggestion_behaviour(self):
        result = subprocess.run(
            ["node", ROOT / "tests" / "pages_language_check.js", SITE / "assets" / "language.js"],
            capture_output=True, text=True, timeout=60,
        )
        self.assertEqual((result.returncode, result.stdout, result.stderr), (0, "", ""))

    @unittest.skipUnless(shutil.which("node") or os.environ.get("CI"), "needs Node.js")
    def test_page_filter_and_visit_memory_behaviour(self):
        result = subprocess.run(
            ["node", ROOT / "tests" / "pages_site_check.js", SITE / "assets" / "site-4.js"],
            capture_output=True, text=True, timeout=60,
        )
        self.assertEqual((result.returncode, result.stdout, result.stderr), (0, "", ""))

    def test_unknown_address_page_is_labelled_and_not_indexed(self):
        page = self.builder.render_assets()[SITE / "404.html"]
        parser = VisitorParser()
        parser.feed(page)
        self.assertEqual(page.count("<h1"), 1)
        for target in re.findall(r'aria-labelledby="([^"]*)"', page):
            self.assertIn(target, parser.ids)
        self.assertIn('<meta name="robots" content="noindex">', page)

    def test_unknown_address_offers_verified_help_without_scripts(self):
        page = self.builder.render_assets()[SITE / "404.html"]
        self.assertNotIn("<script", page)
        main = page.split("<main", 1)[1].split("</main>", 1)[0]
        for language in self.builder.active_languages():
            with self.subTest(locale=language.code):
                code = language.code
                self.assertIn(f'<a lang="{code}" href="#help-{code}">{language.name}</a>', main)
                block = main.split(f'<section lang="{code}"', 1)[1].split("</section>", 1)[0]
                self.assertIn(f'<h2 id="help-{code}">{language.html("not_found.title")}</h2>', block)
                self.assertIn(language.html("not_found.description"), block)
                self.assertIn(f'href="{language.prefix}/docs/">{language.html("not_found.link")}', block)

    def test_website_font_covers_every_page_character(self):
        css = (SITE / "assets" / "site-4.css").read_text(encoding="utf-8")
        face = re.search(r"@font-face \{(.*?)\}", css, re.S).group(1)
        font = re.search(r"url\('/assets/([^']+)'\)", face).group(1)
        declared = re.search(r"unicode-range:\s+([^;]+);", face).group(1)
        content = (SITE / "assets" / font.split("?")[0]).read_bytes()
        # The range and the file belong together; README.md describes how to rebuild both.
        self.assertEqual(
            hashlib.sha256(declared.encode() + content).hexdigest(),
            "d46f9c6a73d32e059e8cd5aeef2b37c918f4d9561c68047a192c239ece23ba11",
        )
        self.assertTrue((SITE / "assets" / "OFL-Inter.txt").is_file())
        covered = set()
        for start, end in re.findall(r"U\+([0-9A-F]+)(?:-([0-9A-F]+))?", declared):
            covered.update(range(int(start, 16), int(end or start, 16) + 1))
        not_found = SITE / "404.html"
        for path, content in (self.pages | {not_found: self.builder.render_assets()[not_found]}).items():
            with self.subTest(path=path):
                self.assertIn(f'<link rel="preload" href="/assets/{font}" as="font"', content)
                missing = {char for char in html.unescape(content) if char != "\n" and ord(char) not in covered}
                self.assertEqual(missing, set())

    def test_root_relative_page_links_resolve(self):
        not_found = SITE / "404.html"
        pages = self.pages | {not_found: self.builder.render_assets()[not_found]}
        parsers = {}
        for source, content in pages.items():
            parsers[source] = VisitorParser()
            parsers[source].feed(content)
        for source, parser in parsers.items():
            for href in parser.links:
                if "#" in href and href.startswith(("/", "#")):
                    route, anchor = href.split("?", 1)[0].split("#", 1)
                    page = SITE / route.strip("/") / "index.html" if route else source
                    with self.subTest(source=source, href=href):
                        self.assertIn(anchor, parsers[page].ids)
                if not href.startswith("/"):
                    continue
                route = href.split("#", 1)[0].split("?", 1)[0]
                if not route:
                    continue
                candidate = SITE / route.lstrip("/")
                target = candidate / "index.html" if route.endswith("/") else candidate
                with self.subTest(source=source, href=href):
                    self.assertTrue(target.is_file(), f"missing local page target {target}")

    def test_english_only_output_has_no_language_markup(self):
        builder = load_builder()
        with tempfile.TemporaryDirectory() as locales:
            shutil.copy(builder.LOCALES / "en.json", locales)
            builder.LOCALES = Path(locales)
            output = builder.render() | builder.render_assets()
        for path, content in output.items():
            with self.subTest(path=path):
                self.assertNotIn("hreflang", content)
                self.assertNotIn('"langs"', content)
                self.assertNotIn("language.js", content)
                self.assertNotIn("xhtml", content)


class LanguageTests(unittest.TestCase):
    """Synthetic Dutch and German sources in a temporary locales directory."""

    def setUp(self):
        self.builder = load_builder()
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.locales = self.root / "locales"
        self.locales.mkdir()
        shutil.copy(self.builder.LOCALES / "en.json", self.locales)
        self.builder.LOCALES = self.locales
        self.english = self.builder.read_messages("en")
        self.messages("nl", {"nav.docs": "Voorbeeld d'index"})
        self.fragment("nl", "home.html")
        self.fragment("nl", "topics/privacy.html")

    def messages(self, code, texts, status="ai-verified", **changes):
        messages = {
            key: {
                "text": text,
                "source": self.builder.source_hash(self.english.get(key, {"text": ""})["text"].encode()),
                "status": status,
            } | changes
            for key, text in texts.items()
        }
        self.write(f"{code}.json", json.dumps({"format": 1, "locale": code, "messages": messages}))

    def fragment(self, code, name, status="ai-verified", source=None):
        source = source or self.builder.source_hash((self.builder.SOURCE / name).read_bytes())
        self.write(f"{code}/{name}", f"<!-- source: {source} status: {status} -->\n<p>Voorbeeldtekst {name}</p>\n")

    def write(self, name, text):
        path = self.locales / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def page(self, route):
        return self.builder.render().get(SITE / route.strip("/") / "index.html")

    def run_main(self, *arguments):
        output = io.StringIO()
        with mock.patch("sys.argv", ["build_docs.py", *arguments]), contextlib.redirect_stdout(output):
            code = self.builder.main()
        return code, output.getvalue()

    def use_temporary_site(self):
        self.builder.SITE = self.root / "site"

    def test_unknown_address_does_not_label_an_english_fallback_as_dutch(self):
        self.messages("nl", {"not_found.title": "Onbekende pagina", "not_found.link": "Onderwerpen"})
        page = self.builder.render_assets()[SITE / "404.html"]
        self.assertIn('href="#help-en"', page)
        self.assertNotIn("help-nl", page)

    def test_old_address_requires_a_local_destination_and_verified_copy(self):
        messages = {"nav.contribute": "Meedoen", "contribute.description": "Deel ervaringen."}
        self.messages("nl", messages)
        self.assertIsNone(self.page("/nl/docs/contribute/"))
        self.fragment("nl", "contribute.html")
        self.assertIn('href="/nl/contribute/">Meedoen', self.page("/nl/docs/contribute/"))
        self.messages("nl", {"nav.contribute": "Meedoen"})
        self.assertIsNone(self.page("/nl/docs/contribute/"))

    def test_translated_pages_use_the_language_prefix_and_metadata(self):
        routes = {
            "/" + path.parent.relative_to(SITE).as_posix() + "/" for path in self.builder.render() if SITE / "nl" in path.parents
        }
        self.assertEqual(routes, {"/nl/", "/nl/docs/", "/nl/docs/privacy/"})
        for route in routes:
            with self.subTest(route=route):
                page = self.page(route)
                self.assertIn('<html lang="nl">', page)
                self.assertIn('<meta property="og:locale" content="nl_NL">', page)
                self.assertIn(f'<link rel="canonical" href="{self.builder.SITE_URL}{route}">', page)
                self.assertIn('"inLanguage":"nl"' if route != "/nl/docs/" else "<main", page)
                self.assertNotIn("<!-- source:", page)
        topic = self.page("/nl/docs/privacy/")
        self.assertIn("Voorbeeldtekst topics/privacy.html", topic)
        self.assertIn('<a href="/nl/docs/">Voorbeeld d&#x27;index</a>', topic)
        self.assertIn('<a href="/status/">How far along it is</a>', topic)
        self.assertIn('href="/nl/docs/privacy/"', self.page("/nl/docs/"))
        self.assertIn('href="/docs/project/"', self.page("/nl/docs/"))

    def test_language_versions_link_to_each_other(self):
        site = self.builder.SITE_URL
        expected = [
            ("en", f"{site}/docs/privacy/"), ("nl", f"{site}/nl/docs/privacy/"), ("x-default", f"{site}/docs/privacy/"),
        ]
        for route in ("/docs/privacy/", "/nl/docs/privacy/"):
            with self.subTest(route=route):
                links = re.findall(r'<link rel="alternate" hreflang="([^"]+)" href="([^"]+)">', self.page(route))
                self.assertEqual(links, expected)

    def test_language_chooser_lists_active_languages_in_order(self):
        self.messages("de", {})
        self.fragment("de", "home.html")
        self.messages("fr", {})
        cases = {
            "/docs/privacy/": ("EN", "English", [
                '<a href="/docs/privacy/" lang="en" hreflang="en" aria-current="true">English</a>',
                '<a href="/nl/docs/privacy/" lang="nl" hreflang="nl">Nederlands</a>',
                '<a href="/de/" lang="de" hreflang="de">Deutsch</a>',
            ]),
            "/nl/docs/privacy/": ("NL", "Nederlands", [
                '<a href="/docs/privacy/" lang="en" hreflang="en">English</a>',
                '<a href="/nl/docs/privacy/" lang="nl" hreflang="nl" aria-current="true">Nederlands</a>',
                '<a href="/de/" lang="de" hreflang="de">Deutsch</a>',
            ]),
        }
        for route, (short, name, expected) in cases.items():
            with self.subTest(route=route):
                page = self.page(route)
                self.assertRegex(page, f'popovertarget="langs" aria-label="{short} · Language: {name}">.*{short}</button>')
                menu = page.split('<nav id="langs" popover')[1].split("</nav>")[0]
                self.assertEqual([re.sub(r' data-[a-z]+="[^"]*"', "", link) for link in re.findall(r"<a .*?</a>", menu)], expected)

    def test_untranslated_topic_links_to_the_language_home(self):
        self.assertIsNone(self.page("/nl/docs/project/"))
        page = self.page("/docs/project/")
        self.assertIn('<a href="/nl/" lang="nl" hreflang="nl">Nederlands</a>', page)
        self.assertNotIn('rel="alternate"', page)

    def test_only_verified_translations_are_shown(self):
        for status in ("machine-translated", "ai-verified", "human-reviewed"):
            with self.subTest(status=status):
                shown = status != "machine-translated"
                self.messages("nl", {"footer.licensing": "Voorbeeldlicentie"}, status)
                for name in ("contribute.html", "topics/faq.html", "topics/project.html"):
                    self.fragment("nl", name, status)
                for route in ("/nl/contribute/", "/nl/docs/faq/", "/nl/docs/project/"):
                    self.assertEqual(self.page(route) is not None, shown)
                self.assertEqual("Voorbeeldlicentie" in self.page("/nl/"), shown)
        self.fragment("nl", "home.html", "machine-translated")
        self.assertEqual([language.code for language in self.builder.active_languages()], ["en"])

    def test_critical_translation_is_withdrawn_when_the_english_text_changes(self):
        self.fragment("nl", "topics/faq.html", source="00000000")
        self.assertIsNone(self.page("/nl/docs/faq/"))
        key = next(key for key, message in self.english.items() if message.get("critical"))
        self.messages("nl", {key: "Voorbeeld"}, source="00000000")
        dutch = next(language for language in self.builder.active_languages() if language.code == "nl")
        self.assertEqual(dutch.text(key), self.english[key]["text"])

    def test_stale_page_with_a_licence_condition_is_withdrawn(self):
        for name, route in (
            ("contribute.html", "/nl/contribute/"), ("status.html", "/nl/status/"),
            *((f"topics/{slug}.html", f"/nl/docs/{slug}/")
              for slug in ("faq", "fit", "independence", "progress", "security", "try", "workflow")),
        ):
            with self.subTest(name=name):
                self.fragment("nl", name)
                self.assertIsNotNone(self.page(route))
                self.fragment("nl", name, source="00000000")
                self.assertIsNone(self.page(route))
        self.fragment("nl", "topics/privacy.html", source="00000000")
        self.assertIsNotNone(self.page("/nl/docs/privacy/"))
        self.fragment("nl", "topics/security.html", "machine-translated")
        self.messages("nl", {"nav.docs": "Voorbeeld"}, "machine-translated")
        notices = "\n".join(self.builder.check_locales()[1])
        self.assertIn("nl/topics/fit.html: no verified version of the current English text, not built", notices)
        self.assertIn("nl/topics/security.html: no verified version", notices)
        self.assertIn("nl.json: nav.docs: no verified version of the English text", notices)

    def test_locale_file_format_is_strict(self):
        message = {"nav.docs": {"text": "Voorbeeld", "status": "machine-translated"}}
        for fields, expected in (
            ({"format": 2}, "format is 2, expected 1"),
            ({"format": True}, "format is True, expected 1"),
            ({"format": 1, "extra": 1}, "unknown field 'extra'"),
            ({"format": 1}, "nav.docs: no source hash"),
            ({}, "format is None, expected 1"),
        ):
            with self.subTest(fields=fields):
                self.write("nl.json", json.dumps(fields | {"locale": "nl", "messages": message}))
                self.assertIn(f"nl.json: {expected}", self.builder.check_locales()[0])

    def test_translated_titles_are_escaped(self):
        self.messages("nl", {"topic.privacy.title": 'Voorbeeld <b> "x"'})
        escaped = "Voorbeeld &lt;b&gt; &quot;x&quot;"
        topic = self.page("/nl/docs/privacy/")
        self.assertIn(escaped, topic)
        self.assertIn(escaped, self.page("/nl/docs/"))
        self.assertNotIn("Voorbeeld <b>", topic)

    def test_malformed_translations_name_the_file(self):
        self.messages("nl", {"nav.docs": "Voorbeeld"}, status=["x"])
        self.write("nl/topics/privacy.html", "<!-- source: 00000000 status: machine-translated -->\n")
        (self.locales / "nl/home.html").write_bytes(b"\xff")
        code, output = self.run_main("--check")
        self.assertEqual(code, 1)
        for text in ("nl.json: nav.docs: unknown status", "nl/topics/privacy.html: no text", "nl/home.html: not readable as UTF-8"):
            self.assertIn(text, output)

    def test_translation_method_is_explained_once_below_the_languages(self):
        method = self.english["translation.method"]["text"]
        for route in ("/", "/nl/", "/nl/docs/privacy/"):
            self.assertEqual(self.page(route).count(method), 1)
        self.assertIn(f'<p class="small quiet" lang="en">{method}</p>', self.page("/nl/"))
        self.messages("nl", {"translation.method": "Voorbeeldmethode"})
        self.assertIn('<p class="small quiet">Voorbeeldmethode</p>', self.page("/nl/"))

    def test_invalid_locale_sources_fail_the_check_and_the_build(self):
        self.use_temporary_site()
        english = json.loads((self.locales / "en.json").read_text(encoding="utf-8"))
        english["messages"]["nav.docs"]["max"] = 20
        self.write("en.json", json.dumps(english))
        hashed = "<!-- source: 00000000 status: reviewed -->\n<p>Voorbeeldtekst</p>"
        cases = {
            "invalid JSON": (lambda: self.write("nl.json", "{"), "nl.json: not readable as JSON"),
            "other locale": (lambda: self.write("nl.json", '{"format": 1, "locale": "de", "messages": {}}'), "nl.json: locale is 'de'"),
            "too long": (lambda: self.messages("nl", {"nav.docs": "x" * 21}), "nl.json: nav.docs: 21 characters"),
            "placeholder": (lambda: self.messages("nl", {"page.title": "{titel}"}), "nl.json: page.title: placeholders"),
            "message status": (lambda: self.messages("nl", {"nav.docs": "x"}, "reviewed"), "nl.json: nav.docs: unknown status"),
            "empty text": (lambda: self.messages("nl", {"nav.docs": ""}), "nl.json: nav.docs: no text"),
            "no header": (lambda: self.write("nl/status.html", "<p>Voorbeeldtekst</p>"), "nl/status.html: the first line"),
            "fragment status": (lambda: self.write("nl/status.html", hashed), "nl/status.html: unknown status"),
            "unknown directory": (lambda: (self.locales / "xx").mkdir(), "xx: unknown language"),
            "unknown file": (lambda: self.write("xx.json", "{}"), "xx.json: unknown language"),
        }
        valid = self.root / "valid"
        shutil.copytree(self.locales, valid)
        for name, (damage, message) in cases.items():
            with self.subTest(name=name):
                shutil.rmtree(self.locales)
                shutil.copytree(valid, self.locales)
                self.assertEqual(self.builder.check_locales()[0], [])
                damage()
                for arguments in (["--check"], []):
                    code, output = self.run_main(*arguments)
                    self.assertEqual(code, 1)
                    self.assertIn(f"Invalid locale source: {message}", output)
                self.assertFalse(self.builder.SITE.exists())

    def test_stale_missing_and_obsolete_translations_only_give_a_notice(self):
        self.use_temporary_site()
        self.messages("nl", {"nav.docs": "Voorbeeld", "nav.gone": "Voorbeeld {x}"}, source="00000000")
        self.fragment("nl", "home.html", source="00000000")
        self.fragment("nl", "topics/gone.html", source="00000000")
        self.assertEqual(self.run_main()[0], 0)
        code, output = self.run_main("--check")
        self.assertEqual(code, 0)
        for notice in (
            "nl.json: nav.docs: stale", "nl.json: nav.gone: obsolete key", "nl.json: nav.status: missing translation",
            "nl/home.html: stale", "nl/topics/gone.html: obsolete fragment", "nl/status.html: missing translation",
        ):
            with self.subTest(notice=notice):
                self.assertIn(f"notice: {notice}", output)
        self.assertFalse((self.builder.SITE / "nl" / "docs" / "gone").exists())

    def test_check_reports_pages_of_a_removed_translation(self):
        self.use_temporary_site()
        self.assertEqual(self.run_main()[0], 0)
        (self.locales / "nl" / "topics" / "privacy.html").unlink()
        (self.builder.SITE / "assets/search-nl.js").write_text("obsolete", encoding="utf-8")
        code, output = self.run_main("--check")
        self.assertIn("Stale or unexpected visitor page: assets/search-nl.js", output)
        self.assertEqual(code, 1)
        self.assertIn("Stale or unexpected visitor page: nl/docs/privacy/index.html", output)

    def test_sitemap_lists_translated_pages_with_their_alternates(self):
        site = self.builder.SITE_URL
        sitemap = self.builder.render_assets()[SITE / "sitemap.xml"]
        self.assertIn('xmlns:xhtml="http://www.w3.org/1999/xhtml"', sitemap)
        links = "".join(
            f'<xhtml:link rel="alternate" hreflang="{code}" href="{site}{route}"/>'
            for code, route in (("en", "/docs/privacy/"), ("nl", "/nl/docs/privacy/"), ("x-default", "/docs/privacy/"))
        )
        for route in ("/docs/privacy/", "/nl/docs/privacy/"):
            self.assertIn(f"<url><loc>{site}{route}</loc>{links}</url>", sitemap)
        self.assertIn(f"<url><loc>{site}/docs/project/</loc></url>", sitemap)
        self.assertNotIn("/nl/docs/project/", sitemap)

    def test_source_hash_is_the_start_of_the_sha256(self):
        self.assertEqual(self.builder.source_hash("Voorbeeldtekst é".encode("utf-8")), "ee891646")


if __name__ == "__main__":
    unittest.main()
