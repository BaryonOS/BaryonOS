"""Render the static visitor documentation and primary project pages."""

import argparse
import hashlib
import json
import re
import sys
from html import escape
from html.parser import HTMLParser
from pathlib import Path
from string import Template

SOURCE = Path(__file__).resolve().parent
SITE = SOURCE.parent / "pages"
LOCALES = SOURCE / "locales"
sys.path.insert(0, str(SOURCE.parents[1] / "tools"))
from progress import load_progress, total_score  # noqa: E402

# {score} in a page is the roadmap score of docs/progress.json, so no page repeats the number by hand.
SCORE = str(total_score(load_progress()))
# The published host name is the one GitHub Pages serves, kept in one place.
SITE_URL = "https://" + (SITE / "CNAME").read_text(encoding="utf-8").strip()
STATIC_ROUTES = ["/", "/docs/", "/status/", "/contribute/", "/search/"]
# Topics the project owner placed at the top level of the site instead of under /docs/.
TOP_LEVEL_TOPICS = {"autoference"}
assert not {f"/{slug}/" for slug in TOP_LEVEL_TOPICS} & set(STATIC_ROUTES), "a top-level topic would replace a static page"


# Code, native name and Open Graph locale, in the order of the language list.
LANGUAGES = [
    ("en", "English", "en_GB"),
    ("nl", "Nederlands", "nl_NL"),
    ("de", "Deutsch", "de_DE"),
    ("fr", "Français", "fr_FR"),
    ("es", "Español", "es_ES"),
]
# A translation is shown once a second model has verified it, or a person has reviewed it.
SHOWN = {"ai-verified", "human-reviewed"}
STATUSES = {"machine-translated", *SHOWN}
# Licence, security reporting, building and running: withdrawn as soon as the English text changes.
CRITICAL_FRAGMENTS = {
    "contribute.html", "status.html", "topics/faq.html", "topics/fit.html", "topics/independence.html",
    "topics/progress.html", "topics/security.html", "topics/try.html", "topics/workflow.html",
}
FRAGMENT_HEADER = re.compile(r"<!-- source: (\S+) status: (\S+) -->(?:\n|$)")


def topic_route(slug):
    return f"/{slug}/" if slug in TOP_LEVEL_TOPICS else f"/docs/{slug}/"


class SearchTextParser(HTMLParser):
    """Collect visible source-fragment text for the local search index."""

    def __init__(self):
        super().__init__()
        self.parts = []
        self.data = False

    def handle_starttag(self, tag, attrs):
        self.data = tag == "script"

    def handle_endtag(self, tag):
        self.data = False

    def handle_data(self, data):
        if self.data:
            return
        text = " ".join(data.split())
        if text:
            self.parts.append(text)

    def text(self):
        return " ".join(self.parts)


# Topic slugs per group; the headings, titles and summaries are in locales/en.json.
GROUPS = {
    "fit": ["mission", "future", "project", "independence", "fit", "capabilities", "choices", "functions", "mobile", "organisations", "progress", "faq"],
    "experience": ["byuf", "design", "profiles", "apps", "haven", "storage", "privacy", "local-ai"],
    "system": ["architecture", "security", "recovery", "packages", "autoference", "research"],
    "verify": ["try", "hardware", "testing"],
    "project": ["workflow", "repository", "sources", "glossary"],
}
STUDY_TOPICS = {
    "organisation": ("organisations", "second"),
    "xray": ("privacy", "ask"),
    "horizons": ("future", "interruption"),
    "day": ("future", "local-reply"),
    "history": ("future", "patterns"),
    "assistant": ("future", "patterns"),
    "resume": ("future", "patterns"),
    "gravity": ("future", "patterns"),
    "project": ("byuf", "who"),
    "adaptive": ("autoference", "part-3"),
}
TOPICS = [slug for slugs in GROUPS.values() for slug in slugs]
# The list behind "All pages": heading, then a page and the message that names it.
PAGE_LIST = [
    ("footer.product", ["/docs/functions/", "/status/", "/docs/future/", "/docs/fit/", "/docs/apps/"]),
    ("nav.technology", ["/docs/architecture/", "/docs/testing/", "/docs/hardware/", "/docs/repository/", "/docs/byuf/"]),
    ("nav.project", ["/docs/project/", "/docs/mission/", "/docs/organisations/", "/docs/research/", "/contribute/"]),
    ("footer.help", ["/", "/docs/privacy/", "/docs/faq/", "/docs/mobile/", "/docs/"]),
]
MAIN_PAGES = {
    "home": "/", "functions": "/docs/functions/", "status": "/status/", "future": "/docs/future/",
    "technology": "/docs/architecture/", "project": "/docs/project/", "search": "/search/",
    "hardware": "/docs/hardware/", "autoference": "/autoference/", "mission": "/docs/mission/",
    "research": "/docs/research/", "organisations": "/docs/organisations/", "contribute": "/contribute/",
    "faq": "/docs/faq/", "privacy": "/docs/privacy/", "docs": "/docs/",
}
# The pages with a translatable body; search is generated from verified page content.
FRAGMENTS = {"/": "home.html", "/status/": "status.html", "/contribute/": "contribute.html"}
FRAGMENTS |= {topic_route(slug): f"topics/{slug}.html" for slug in TOPICS}


def source_hash(data):
    """The version of an English text (UTF-8) or fragment file; the translation workstream uses the same definition."""
    return hashlib.sha256(data).hexdigest()[:8]


def read_messages(code):
    path = LOCALES / f"{code}.json"
    return json.loads(path.read_text(encoding="utf-8"))["messages"] if path.is_file() else {}


def placeholders(text):
    return set(re.findall(r"\{\w+\}", text))


def usable(critical, status, source, english):
    """A verified translation; critical text (licence, security) also has to match the current English text."""
    return status in SHOWN and (not critical or source == source_hash(english))


ICON = re.compile(r"\[\[([a-z][a-z0-9-]*)\]\]")


def icons(text):
    """[[i-lock]] in a source is the drawing with that name in assets/symbols.svg."""
    return ICON.sub(r'<svg class="i" aria-hidden="true"><use href="/assets/symbols.svg?v=1#\1"/></svg>', text)


PAGE_LINK = re.compile(r'(<a\b[^>]*?\shref=")(/[^"#?]*)')


SEARCH_COPY = ("heading", "label", "help", "results", "prompt", "fallback", "browse")
SEARCH_MESSAGES = {
    "search.description", *(f"search.{key}" for key in SEARCH_COPY),
    "nav.search", "nav.start", "nav.docs", "nav.status", "nav.contribute",
    "filter.label", "filter.none", "words.count", "docs.description", "contribute.description",
    "search.overview.summary", "search.docs.summary", "search.status.summary",
} | {f"topic.{slug}.{part}" for slug in TOPICS for part in ("title", "summary")}


class Language:
    """The texts, page bodies and addresses of one language, with English where a translation is missing."""

    def __init__(self, code, name, og_locale):
        self.code, self.name, self.og_locale = code, name, og_locale
        self.english = code == "en"
        self.prefix = "" if self.english else f"/{code}"
        source = read_messages("en")
        own = {key: message for key, message in read_messages(code).items() if key in source}
        self.translated = {
            key: message for key, message in own.items()
            if self.english or usable(
                source[key].get("critical"), message["status"], message["source"], source[key]["text"].encode("utf-8")
            )
        }
        self.messages = {key: message["text"] for key, message in (source | self.translated).items()}
        self.bodies = {}
        for route, name in FRAGMENTS.items():
            path = (SOURCE if self.english else LOCALES / code) / name
            if not path.is_file():
                continue
            text = path.read_text(encoding="utf-8")
            if not self.english:
                header = FRAGMENT_HEADER.match(text)
                if not usable(name in CRITICAL_FRAGMENTS, header[2], header[1], (SOURCE / name).read_bytes()):
                    continue
                text = text[header.end():]
            self.bodies[route] = icons(text).replace("{score}", SCORE)
        self.routes = {*self.bodies, "/docs/"}
        if "/contribute/" in self.bodies and {"nav.contribute", "contribute.description"} <= self.translated.keys():
            self.routes.add("/docs/contribute/")
        if self.bodies.keys() == FRAGMENTS.keys() and SEARCH_MESSAGES <= self.translated.keys():
            self.routes.add("/search/")
        for route, text in self.bodies.items():
            self.bodies[route] = PAGE_LINK.sub(lambda link: link[1] + self.url(link[2]), text)

    def text(self, key, **values):
        text = self.messages[key]
        for name, value in values.items():
            text = text.replace(f"{{{name}}}", value)
        return text

    def html(self, key, **values):
        return escape(self.text(key, **values))

    def url(self, route):
        """The address in this language, or the English one when the page is not translated."""
        return (self.prefix if route in self.routes else "") + route


def active_languages():
    """English, and every language whose home page can be shown."""
    return [language for language in (Language(*row) for row in LANGUAGES) if "/" in language.routes]


def page_title(language, route):
    """The name of a page in menus, search results and in what the browser remembers."""
    named = {"/search/": "nav.search", "/docs/functions/": "nav.apps", "/": "nav.start", "/docs/": "nav.docs", "/status/": "nav.status", "/contribute/": "nav.contribute"}
    return language.text(named.get(route) or f"topic.{route.strip('/').split('/')[-1]}.title")


def current_page(route, address):
    return ' aria-current="page"' if route == address else ""


def page_words(language, route):
    """What a page is about, so that the filter finds it by more than its name."""
    named = {"/": "home.description", "/docs/": "docs.description", "/status/": "status.description", "/contribute/": "contribute.description"}
    return language.html(named.get(route) or f"topic.{route.strip('/').split('/')[-1]}.summary")


def page_list(language, route):
    return "\n".join(
        f'<div><h3>{language.html(heading)}</h3><ul>' + "".join(
            f'<li data-k="{page_words(language, address)}"><a href="{language.url(address)}"{current_page(route, address)}>{escape(page_title(language, address))}</a></li>'
            for address in addresses
        ) + "</ul></div>"
        for heading, addresses in PAGE_LIST
    )


def more_pages(language, route):
    """The subjects outside the short list; site-4.js shows those that match what a visitor types."""
    listed = {address for _, addresses in PAGE_LIST for address in addresses}
    return "".join(
        f'<li data-k="{language.html(f"topic.{slug}.summary")}"><a href="{language.url(address)}"{current_page(route, address)}>{language.html(f"topic.{slug}.title")}</a></li>'
        for slug, address in ((slug, topic_route(slug)) for slug in TOPICS) if address not in listed
    )


def alternates(route, languages):
    """Language code and address of every version of a page, or nothing when there is only one."""
    versions = [(language.code, SITE_URL + language.url(route)) for language in languages if route in language.routes]
    return versions + [("x-default", SITE_URL + route)] if len(versions) > 1 else []


def panel_header(language, target, label):
    return (
        f'<div class="panel-top"><strong>{label}</strong>'
        f'<button type="button" popovertarget="{target}" popovertargetaction="hide">{language.html("language.close")}</button></div>'
    )


def language_chooser(current, route, languages):
    """The header button, its list and the note about translating, or nothing while English is the only language."""
    if len(languages) < 2:
        return "", "", ""
    options = []
    for language in languages:
        href = language.url(route if route in language.routes else "/")
        state = ' aria-current="true"' if language is current else ""
        # language.js suggests a language only for a page that exists in it, in words of that language.
        offer = ""
        if language is not current and route in language.routes and {"language.offer", "language.close", "language.heading"} <= language.translated.keys():
            offer = "".join(
                f' data-{name}="{language.html(key)}"'
                for name, key in (("offer", "language.offer"), ("close", "language.close"), ("label", "language.heading"))
            )
        options.append(f'<li><a href="{href}" lang="{language.code}" hreflang="{language.code}"{state}{offer}>{language.name}</a></li>')
    heading, options = current.html("language.heading"), "\n".join(options)
    key = "translation.method"
    lang = "" if key in current.translated else ' lang="en"'
    return (
        f'\n<button type="button" popovertarget="langs" aria-label="{current.code.upper()} · {heading}: {current.name}">[[sg-lang]]{current.code.upper()}</button>',
        f'\n<nav id="langs" popover aria-label="{heading}">'
        f'{panel_header(current, "langs", heading)}<div class="panel-body pagelist"><ul>\n{options}\n</ul></div></nav>',
        f'\n<div class="stack">\n<h3>{heading}</h3>\n<p class="small quiet"{lang}>{current.html(key)}</p>\n</div>',
    )


class LayoutTemplate(Template):
    """The layout names its texts by message key, so a braced name may contain dots."""

    braceidpattern = r"[a-z][a-z0-9_.]*"


def structured_data(data):
    """A JSON-LD data block; the browser reads it as data and runs nothing."""
    return f'  <script type="application/ld+json">{json_text(data)}</script>\n'


def breadcrumb_data(*crumbs, **properties):
    return structured_data({
        "@context": "https://schema.org",
        "@type": "BreadcrumbList",
        "itemListElement": [
            {"@type": "ListItem", "position": position, "name": name, "item": SITE_URL + route}
            for position, (name, route) in enumerate(crumbs, 1)
        ],
        **properties,
    })


def json_text(data):
    return json.dumps(data, ensure_ascii=False, separators=(",", ":")).replace("<", "\\u003c")


WORDS = ("count",)


def render_page(template, language, languages, *, route, title, heading, description, body,
                scripts=(), structured=""):
    language_button, language_menu, translation_note = language_chooser(language, route, languages)
    page_scripts = []
    if route != "/404.html":
        words = json_text({name: language.text(f"words.{name}") for name in WORDS})
        page_scripts.append(f'<script type="application/json" id="words">{words}</script>')
        for name in ("site-4.js?v=15", *(["language.js?v=2"] if language_menu else []), *scripts):
            page_scripts.append(f'<script src="/assets/{name}" defer></script>')
    return icons(template.substitute(
        {key: escape(text) for key, text in language.messages.items()},
        site_url=SITE_URL,
        lang=language.code,
        og_locale=language.og_locale,
        alternates="".join(
            f'\n  <link rel="alternate" hreflang="{code}" href="{href}">' for code, href in alternates(route, languages)
        ),
        language_button=language_button,
        language_menu=language_menu,
        translation_note=translation_note,
        page="home" if route == "/" else route.strip("/").replace("/", "-"),
        pages_header=panel_header(language, "pages", language.html("nav.pages")),
        pagelist=page_list(language, route),
        more_pages=more_pages(language, route),
        title=title,
        heading=heading,
        description=description,
        canonical=SITE_URL + language.url(route),
        structured=structured,
        body=body,
        scripts="\n".join(page_scripts),
        **{f"{name}_url": language.url(address) for name, address in MAIN_PAGES.items()},
        **{f"at_{name}": current_page(route, address) for name, address in MAIN_PAGES.items()},
    ))


def simple_page(heading, description, body=""):
    return f"""<section class="head" aria-labelledby="h1">
<div class="wrap">
<h1 id="h1">{heading}</h1>
<p class="lead">{description}</p>
{body}
</div>
</section>"""


def directory(language):
    groups = "\n".join(
        f"""<section class="chap" aria-labelledby="group-{group}">
<div class="wrap">
<h2 id="group-{group}">{language.html(f"group.{group}")}</h2>
<ul class="subjects">
""" + "\n".join(
            f'<li id="{slug}"><a href="{language.url(topic_route(slug))}"><strong>{language.html(f"topic.{slug}.title")}</strong>'
            f'<span>{language.html(f"topic.{slug}.summary")}</span></a></li>'
            for slug in slugs
        ) + "\n</ul>\n</div>\n</section>"
        for group, slugs in GROUPS.items()
    )
    find = f"""<div class="filter" hidden>
<label for="find-subject">{language.html("filter.label")}</label>
<input id="find-subject" type="search" autocomplete="off" data-filter="#topics">
<p role="status" data-none="{language.html("filter.none")}"></p>
</div>"""
    if "/search/" in language.routes:
        label = "search.full" if language.english else "nav.search"
        find += f'\n<p><a href="{language.url("/search/")}">{language.html(label)}</a></p>'
    return simple_page(language.html("reading.index"), language.html("docs.description"), find) + f'\n<div id="topics" tabindex="-1">\n{groups}\n</div>'


HEADING = re.compile(r"^<h2>(.*?)</h2>$", re.M)
LINKS = re.compile(r'<div class="guide-links">\s*(.*?)\s*</div>', re.S)
ARROW = re.compile(r'\s*<span aria-hidden="true">[→↗]</span>')


def study(language, name, *, opening=False, size="adaptive"):
    """Keep the original aspect ratio and a localised equivalent beside the artwork."""
    label = language.html("study.label")
    caption = language.html(f"study.{name}")
    zoom = language.html("study.zoom")
    path = f"/assets/study-{name}"
    narrow = f"{path}-small"
    dark = f"{path}-dark" if name in ("motion", "camera") else None
    if name in ("windows", "resume"):
        base = "/assets/h16-" + ("vensters-met-reden" if name == "windows" else "project-hervatten")
        path, narrow, dark = f"{base}-1366-licht", f"{base}-390-licht", f"{base}-1366-donker"
    elif name == "sheets":
        path, narrow = "/assets/h16-sheets1366", "/assets/h16-sheets390"
    responsive = name not in ("slides", "layers") and size == "adaptive"
    source = (f'<source media="(max-width: 760px)" width="390" height="844" srcset="{narrow}.webp">'
              if responsive else "")
    if name == "resume":
        # A phone-only gallery keeps its portrait image even on a wide display.
        contrast = ("(forced-colors: active)", "(prefers-contrast: more)")
        if responsive or size == "phone":
            prefix = "(max-width: 760px) and " if responsive else ""
            mobile = f'{base}-390-donker'
            matches = ", ".join(prefix + rule for rule in contrast)
            source = (f'<source media="{matches}" width="390" height="844" srcset="{mobile}-contrast.webp">'
                      f'<source media="{prefix}(prefers-color-scheme: dark)" width="390" height="844" srcset="{mobile}.webp">'
                      + source)
        if size != "phone":
            source += f'<source media="{", ".join(contrast)}" srcset="{dark}-contrast.webp">'
    if size == "phone":
        path = narrow
    elif dark:
        source += f'<source media="(prefers-color-scheme: dark)" srcset="{dark}.webp">'
    width, height = (390, 844) if size == "phone" else (1280 if name == "layers" else 1366, 900 if name == "power" else 768)
    load = 'fetchpriority="high"' if opening else 'loading="lazy"'
    return f"""<figure class="study {size if responsive or size == 'phone' else 'wide-art'}">
<picture>{source}<img width="{width}" height="{height}" src="{path}.webp" {load} alt=""></picture>
<figcaption><strong>{label}</strong> <span class="description">{caption}</span>
<a href="{path}.webp" class="study-zoom">{zoom}<span class="sr"> · {caption}</span></a></figcaption>
</figure>"""


def home_body(language):
    body = language.bodies["/"].strip()
    for name, size in (("document", "wide"), ("resume", "adaptive")):
        marker = f"<!-- {name} study -->"
        if marker in body:
            body = body.replace(marker, study(language, name, size=size))
    return body


def native_figure(language):
    opening = '<figure><img src="/assets/native-desktop.png"'
    return opening + language.bodies["/"].split(opening, 1)[1].split("</figure>", 1)[0] + "</figure>"


def proof_view(language, desktop):
    details = "".join(
        f'<figure><div class="detail {view}"><img src="/assets/native-desktop.png" width="1280" height="720" loading="lazy" alt=""></div>'
        f'<figcaption><strong>{language.html("study." + view)}</strong> · {language.html("study." + caption)}</figcaption></figure>'
        for view, caption in (("files", "documents"), ("calculator", "sum"))
    )
    label = language.html("study.group")
    return f"""<div class="proof-view" role="group" aria-label="{label}">
<div class="proof-frames">
{desktop}{details}
</div></div>"""


def beside_heading(body, visual):
    heading, rest = body.split('<div class="wrap">', 1)
    copy, article = rest.split("</div>\n</section>", 1)
    return f'{heading}<div class="wrap study-opening"><div>{copy}</div>{visual}</div>\n</section>{article}'


def with_studies(language, slug, body):
    """Design proposals remain distinct from the existing native test evidence."""
    if slug == "try" and '<figure><img src="/assets/native-desktop.png"' in language.bodies["/"]:
        return beside_heading(body, f"""<div class="proof-view">{native_figure(language)}
<p><a href="{language.url('/docs/testing/')}#example-2">{language.html("access.testing")}</a></p></div>""")
    if slug == "sources" and "<!-- test capture -->" in body:
        return body.replace("<!-- test capture -->", f'<div class="proof-view">{native_figure(language)}</div>')
    if slug == "testing" and "<!-- test capture -->" in body:
        # Keep the source link and the limitations of this run with the same capture on both pages.
        home = language.bodies["/"].split('<figure><img src="/assets/native-desktop.png"', 1)[0]
        evidence = home.rsplit("<p>", 1)[1].split("</p>", 1)[0]
        return body.replace("<!-- test capture -->", proof_view(language, native_figure(language)) + f"<p>{evidence}</p>")
    if slug == "recovery" and "<!-- interrupted installation -->" in body:
        return body.replace("<!-- interrupted installation -->", study(language, "power"))
    if slug == "privacy" and "<!-- table access -->" in body:
        access = f"""<div class="row"><a href="{language.url('/docs/apps/')}">{language.html('access.apps')}</a></div>"""
        body = body.replace("<!-- table access -->", access)
        boundary = f"""<div class="budget-card">
<h2>{language.html('access.boundaryTitle')}</h2>
<p>{language.html('access.boundary')}</p>
<p><strong>{language.html('access.goalLabel')}</strong><br>{language.html('access.goal')}</p>
<p><strong>{language.html('access.limitLabel')}</strong><br>{language.html('access.limit')}</p>
<p><strong>{language.html('access.sourceLabel')}</strong><br>
<a href="https://github.com/BaryonOS/BaryonOS/blob/main/docs/LOCAL-PRIVACY-CONTRACT.md">{language.html('access.source')}</a></p>
</div>"""
        routes = f"""<div class="wrap row">
<a href="{language.url('/docs/storage/')}">{language.html('access.storage')}</a>
<a href="{language.url('/docs/architecture/')}">{language.html('access.architecture')}</a></div>"""
        return beside_heading(body, boundary).replace("<!-- privacy routes -->", routes)
    if slug == "architecture" and 'id="example-3"' in body:
        links = "".join(
            f'<a href="{language.url(topic_route(target))}">{language.html("access." + label)}</a>'
            for target, label in (("apps", "proposal"), ("testing", "testing"), ("hardware", "hardware"), ("repository", "repository"))
        )
        source = f'<a href="https://github.com/BaryonOS/BaryonOS/blob/main/docs/LOCAL-PRIVACY-CONTRACT.md">{language.html("access.designSource")}</a>'
        body = body.replace('<section class="visitor-example">', source + '\n<section class="visitor-example">', 1)
        return body.replace('<section id="part-1"', f'<div class="row">{links}</div>\n<section id="part-1"', 1)
    if slug == "hardware":
        checks = "".join(
            f'<p><strong>{language.html("study." + label)}</strong><br>{language.html("study." + question)}</p>'
            for label, question in (("screen", "screenQ"), ("connection", "connectionQ"), ("recoveryLabel", "recoveryQ"))
        )
        return beside_heading(body, f"""<div class="budget-card">
<p>{language.html("study.checkTag")}</p><h2>{language.html("study.machineCheckTitle")}</h2>
{checks}
<div class="row"><a href="{language.url('/status/')}">{language.html('study.limits')}</a>
<a href="{language.url('/docs/fit/')}#priorities">{language.html('study.list')}</a></div></div>""")
    if slug == "fit":
        checks = "".join(
            f'<dt>{language.html(label)}</dt><dd>{language.html(detail)}</dd>'
            for label, detail in (("study.files", "study.fitFiles"), ("access.hardware", "study.fitDevices"),
                                  ("study.recoveryLabel", "study.fitRecover"))
        )
        return beside_heading(body, f"""<div class="budget-card">
<h2 id="priorities">{language.html("study.fitTitle")}</h2>
<dl class="fit-checks">{checks}</dl>
<div class="row"><a href="{language.url('/docs/hardware/')}">{language.html('study.hardware')}</a>
<a href="{language.url('/docs/byuf/')}#check-parts">{language.html('study.damage')}</a></div></div>""")
    pictures = {
        "functions": ("writer",), "profiles": ("motion",),
        "haven": ("haven",), "mobile": ("resume", "motion"),
    }
    if slug == "apps":
        gallery = f"""<div class="wrap studies">
<h2>{language.html("study.examples")}</h2>
<div class="study-grid">{study(language, "document", size="wide")}{study(language, "camera")}</div>
<div class="row"><a href="{language.url('/docs/privacy/')}">{language.html('study.seePrivacy')}</a>
<a href="{language.url('/docs/architecture/')}">{language.html('study.seeArchitecture')}</a></div>
</div>"""
        return body.replace('<div class="wrap read">', gallery + '\n<div class="wrap read">', 1)
    if slug == "design":
        heading, article = body.split('<div class="wrap read">', 1)
        now = language.html("study.now")
        zoom = language.html("study.zoom")
        # Reuse the localised responsive figure without starting a second interactive plot.
        start = '<figure class="study">'
        figures = language.bodies.get("/docs/functions/")
        fallback = ""
        if figures is None:
            figures = Language(*LANGUAGES[0]).bodies["/docs/functions/"]
            fallback = ' lang="en"'
        _, chart, table, *_ = figures.split(start)
        graph = start + chart.split("</figure>", 1)[0].replace('loading="eager"', 'loading="lazy"') + "</figure>"
        # Show the original phone table beside the graph, including its translated caption.
        caption = table.split("<figcaption>", 1)[1].split("</figcaption>", 1)[0]
        data = "/assets/h16-data-390-licht.webp"
        values = f"""<figure class="study phone">
<img width="390" height="844" src="{data}" loading="lazy" alt="">
<figcaption>{caption.replace("/assets/h16-data-1366-licht.webp", data)}</figcaption></figure>"""
        apps = "".join(study(language, key) for key in ("sheets", "writer", "slides", "layers"))
        heading = beside_heading(heading, study(language, "resume", opening=True))
        return f"""{heading}
<div class="wrap studies">
<figure class="study wide-art">
<picture><source media="(prefers-color-scheme: dark)" srcset="/assets/h16-now-1366-donker.jpg">
<img src="/assets/h16-now-1366-licht.jpg" width="1366" height="768" loading="lazy" alt=""></picture>
<figcaption><strong>{language.html("study.label")}</strong> <span class="description">{now}</span>
<a class="study-zoom" href="/assets/h16-now-1366-licht.jpg">{zoom}</a></figcaption></figure>
<div><h2>{language.html("study.narrowTitle")}</h2><p>{language.html("study.narrowLead")}</p></div>
<div class="study-pair">{study(language, "windows", size="wide")}{study(language, "windows", size="phone")}</div>
<div><h2>{language.html("study.graphTitle")}</h2>
<div class="study-pair"{fallback}>{graph}{values}</div>
<div class="row"><a href="{language.url('/docs/functions/')}#graph">{language.html("study.graph")}</a>
<a href="{language.url('/docs/testing/')}#example-2">{language.html("study.capture")}</a></div></div>
<div><h2>{language.html("study.checkTitle")}</h2><p>{language.html("study.checkLead")}</p></div>
<div class="study-grid">{apps}</div>
</div>
<div class="wrap read">{article}"""
    if slug not in pictures:
        return body
    size = "phone" if slug == "mobile" else "adaptive"
    art = "".join(study(language, name, size=size) for name in pictures[slug])
    grid = " study-grid" if len(pictures[slug]) > 1 else ""
    gallery = f'<div class="wrap studies{grid}">{art}</div>'
    if slug == "functions":
        intro, rest = body.split("</header>", 1)
        intro = intro.replace('class="wrap app-intro">', 'class="wrap app-intro study-opening"><div>')
        viewer = proof_view(language, native_figure(language))
        intro, graphic = intro.split('<figure class="study">', 1)
        body = f'{intro}</div><figure class="study">{graphic}</header>{rest}'
        gallery += f'<div class="wrap studies">{viewer}</div>'
        return body.replace('<section id="all"', gallery + '\n<section id="all"', 1)
    if slug == "mobile":
        return body.replace("</section>", "</section>\n" + gallery, 1)
    return body.replace('<div class="wrap read">', gallery + '\n<div class="wrap read">', 1)


def chapter(language, slug):
    """A page with its own first heading is used as it is; any other becomes a page of questions and answers."""
    body = language.bodies[topic_route(slug)].strip()
    if "<h1" in body:
        return body
    links = "\n".join(f"<li>{ARROW.sub('', link)}</li>" for group in LINKS.findall(body) for link in re.findall(r"<a .*?</a>", group, re.S))
    opening, *parts = HEADING.split(LINKS.sub("", body))
    parts = list(zip(parts[::2], parts[1::2]))
    # Keep existing part-N links stable when an example precedes the numbered sections.
    entries = re.findall(r'<h2 id="([^"]+)">([^<]+)</h2>', opening)
    entries.extend((f"part-{number}", heading) for number, (heading, _) in enumerate(parts, 1))
    contents = "\n".join(f'<li><a href="#{anchor}">{heading}</a></li>' for anchor, heading in entries)
    label = language.html("reading.contents")
    sections = "\n".join(
        f'<section id="part-{number}" aria-labelledby="h-{number}">\n<h2 id="h-{number}">{heading}</h2>\n{text.strip()}\n</section>'
        for number, (heading, text) in enumerate(parts, 1)
    )
    extra = {"project": "press", "fit": "migration"}.get(slug)
    if extra:
        heading = language.html(f"horizons.{extra}")
        note = language.html(f"horizons.{extra}Text")
        contents += f'\n<li><a href="#{extra}">{heading}</a></li>'
        sections += f'\n<section id="{extra}"><h2>{heading}</h2><p>{note}</p></section>'
    # Continue with the decision this page prepares, independent of menu order.
    next_pages = {
        "fit": "hardware", "faq": "status", "design": "profiles", "profiles": "design",
        "apps": "architecture", "haven": "packages", "local-ai": "autoference",
        "capabilities": "status", "try": "testing", "hardware": "status", "progress": "status",
        "architecture": "testing", "security": "testing", "recovery": "byuf", "packages": "recovery",
        "testing": "sources", "repository": "sources", "workflow": "contribute",
        "project": "architecture", "independence": "project", "choices": "research",
        "sources": "testing", "glossary": "search",
    }
    target = next_pages.get(slug, "contribute")
    if target in ("status", "search", "contribute"):
        route = f"/{target}/"
        summary = language.html("search.status.summary" if target == "status" else f"{target}.description")
    else:
        route = topic_route(target)
        summary = language.html(f"topic.{target}.summary")
    more = f'\n<div class="onward">\n<h3>{language.html("reading.more")}</h3>\n<ul>\n{links}\n</ul>\n</div>' if links else ""
    why = f"topic.{slug}.why"
    why = f'\n<p class="why"><b>{language.html("reading.why")}.</b> {language.html(why)}</p>' if why in language.messages else ""
    rail = f'<nav class="rail" aria-label="{label}">\n<ol>\n{contents}\n</ol>\n</nav>' if parts else "<div></div>"
    inpage = f'\n<details class="fold inpage">\n<summary>{label}[[i-plus]]</summary>\n<ol>\n{contents}\n</ol>\n</details>' if parts else ""
    lead = f"topic.{slug}.summary"
    if slug == "autoference":
        lead = "topic.autoference.why"
        why = ""
    after = ""
    if slug == "fit":
        why = f'<p>{language.html(lead)}</p>'
        lead = "study.fitStatus"
    if slug == "apps":
        after = f'<div class="wrap">{why}{inpage}</div>'
        inpage = ""
        why = f'<p>{language.html("study.askLead")}</p>'
    return f"""<section class="head" aria-labelledby="h1">
<div class="wrap">
<h1 id="h1">{language.html(f"reading.{slug}" if f"reading.{slug}" in language.messages else f"topic.{slug}.title")}</h1>
<p class="lead">{language.html(lead)}</p>{why}{inpage}
</div>
</section>{after}
<div class="wrap read">
{rail}
<article class="text">
{opening.strip()}
{sections}
</article>
</div>
<section class="chap next" aria-labelledby="h-next">
<div class="wrap">
<p class="year">{language.html("reading.next")}</p>
<a class="go1" href="{language.url(route)}">
<h2 id="h-next">{escape(page_title(language, route))}</h2>
<span>{summary}</span>[[i-fwd]]</a>{more}
</div>
</section>"""


def source_text(fragment):
    parser = SearchTextParser()
    parser.feed(fragment)
    return parser.text()


def search_script(language):
    return "search.js" if language.english else f"search-{language.code}.js"


def search_page(language):
    template = Template((SOURCE / "search.html").read_text(encoding="utf-8"))
    html = language.html
    return template.substitute(
        {key: html(f"search.{key}") for key in SEARCH_COPY},
        search=html("nav.search"), docs=language.url("/docs/"), topics=html("nav.docs"),
        description=html("docs.description"),
        count=html("words.count"), none=html("filter.none"),
    )


def byuf_measurement(language):
    """Show one dated host run in every reviewed translation, independent of the demo."""
    template = LayoutTemplate((SOURCE / "byuf-measures.html").read_text(encoding="utf-8"))
    labels = {key for key in template.get_identifiers() if key.startswith("measure.")}
    if not labels <= language.translated.keys():
        return ""
    data = json.loads((SOURCE / "byuf-measures.json").read_text(encoding="utf-8"))
    if (data["unit"], data["trials"], data["project_bytes"]) != ("ns", 15, 59604529):
        raise ValueError("BYUF evidence no longer matches the explanation")
    values = {key: language.html(key) for key in labels}
    values["times.date"] = escape(data["date"])
    for suite, rows in (("recovery", ("standardRead", "standardCheck", "read", "check")), ("everyday", ("plain", "folder", "archive", "byuf"))):
        for row in rows:
            sample = data[suite][row]
            if not 0 < sample["min"] <= sample["median"] <= sample["p95"]:
                raise ValueError(f"invalid BYUF series: {row}")
            times = " / ".join(f"{sample[field] / 1_000_000:.3f}" for field in ("median", "p95"))
            values[f"times.{row}"] = times if language.english else times.replace(".", ",")
    return template.substitute(values)


def localized_examples(language):
    """Use the same availability and linking rules for pages and local search."""
    examples = {}
    for name, (topic, _) in STUDY_TOPICS.items():
        if topic_route(topic) not in language.routes:
            continue
        demo = LayoutTemplate((SOURCE / f"{name}.html").read_text(encoding="utf-8"))
        extra = {"measurement": byuf_measurement(language)} if name == "project" else {}
        keys = set(demo.get_identifiers()) - extra.keys()
        if language.translated.keys() >= keys:
            fragment = demo.substitute({key: language.html(key) for key in keys}, **extra)
            examples[name] = PAGE_LINK.sub(lambda link: link[1] + language.url(link[2]), fragment)
    if "day" in examples:
        # Never offer a shortcut to a missing local example.
        targets = {"adaptive", "resume", "assistant", "gravity", "project", "organisation", "xray"}
        if not targets <= examples.keys():
            del examples["day"]
    return examples


def search_entries(language):
    entries = [
        {
            "title": language.text("nav.start"),
            "route": "/",
            "summary": language.text("search.overview.summary"),
            "text": source_text(language.bodies["/"])
                    + (" Baryon OS Rust kernel familiar desktop app permissions roadmap QEMU research software" if language.english else ""),
        },
        {
            "title": language.text("nav.docs"),
            "route": "/docs/",
            "summary": language.text("search.docs.summary"),
            "text": source_text(directory(language))
                    + (" documentation topics guide suitability experience architecture evidence development" if language.english else ""),
        },
        {
            "title": language.text("nav.status"),
            "route": "/status/",
            "summary": language.text("search.status.summary"),
            "text": source_text(language.bodies["/status/"]),
        },
        {
            "title": language.text("nav.contribute"),
            "route": "/contribute/",
            "summary": language.text("contribute.description"),
            "text": source_text(language.bodies["/contribute/"]),
        },
    ]
    # Index the static introduction, never a simulated outcome or control state.
    introductions = {}
    for name, example in localized_examples(language).items():
        slug, _ = STUDY_TOPICS[name]
        key = "org" if name == "organisation" else name
        titles = introductions.setdefault(slug, [])
        titles.append(language.text(f"{key}.title"))
        if f"{key}.intro" in language.messages and language.html(f"{key}.intro") in example:
            titles.append(language.text(f"{key}.intro"))
        if name == "project" and "project-measures" in example:
            introductions[slug].extend((language.text("measure.title"), language.text("measure.scope")))
    entries.extend({
        "title": language.text(f"topic.{slug}.title"),
        "route": topic_route(slug),
        "summary": language.text(f"topic.{slug}.summary"),
        "text": " ".join([source_text(language.bodies[topic_route(slug)]), *introductions.get(slug, [])]),
    } for slug in TOPICS)
    for entry in entries:
        entry["route"] = language.url(entry["route"])
    return entries


def sitemap_routes():
    """Every page a search engine should list; the moved Contribute page is left out."""
    return STATIC_ROUTES + [topic_route(slug) for slug in TOPICS]


def sitemap(languages):
    urls = ""
    for language in languages:
        for route in sitemap_routes():
            if route not in language.routes:
                continue
            links = "".join(
                f'<xhtml:link rel="alternate" hreflang="{code}" href="{href}"/>' for code, href in alternates(route, languages)
            )
            urls += f"  <url><loc>{SITE_URL}{language.url(route)}</loc>{links}</url>\n"
    namespace = ' xmlns:xhtml="http://www.w3.org/1999/xhtml"' if "<xhtml:link" in urls else ""
    return (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        f'<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"{namespace}>\n{urls}</urlset>\n'
    )


def not_found_page(languages):
    """One static response serves unknown addresses in every language."""
    english = languages[0]
    links, sections = [], []
    for language in languages:
        if not {"not_found.title", "not_found.description", "not_found.link"} <= language.translated.keys():
            continue
        code, html = language.code, language.html
        links.append(f'<a lang="{code}" href="#help-{code}">{escape(language.name)}</a>')
        sections.append(
            f'<section lang="{code}" aria-labelledby="help-{code}">'
            f'<h2 id="help-{code}">{html("not_found.title")}</h2>'
            f'<div><p>{html("not_found.description")}</p>'
            f'<a class="btn" href="{language.url("/docs/")}">{html("not_found.link")}[[i-fwd]]</a></div></section>'
        )
    layout = (SOURCE / "layout-4.html").read_text(encoding="utf-8")
    page = render_page(
        LayoutTemplate(layout), english, languages,
        route="/404.html",
        title=english.html("page.title", title=english.text("not_found.title")),
        heading=english.html("not_found.title"),
        description=english.html("not_found.description"),
        body=(
            '<header class="head"><div class="wrap"><h1 id="h1">404</h1>'
            f'<div class="row">{" ".join(links)}</div></div></header>\n'
            '<div class="overview-text wrap">\n' + "\n".join(sections) + "\n</div>"
        ),
    )
    return page.replace('  <link rel="canonical"', '  <meta name="robots" content="noindex">\n  <link rel="canonical"', 1)


def render_assets():
    languages = active_languages()
    script = (SOURCE / "search.js.template").read_text(encoding="utf-8")
    searches = {
        SITE / "assets" / search_script(language): script.replace("__SEARCH_INDEX__", json_text(search_entries(language)))
        for language in languages if "/search/" in language.routes
    }
    return {
        **searches,
        **{SITE / "assets" / f"{name}.css": (SOURCE / f"{name}.css").read_text(encoding="utf-8")
           for name in STUDY_TOPICS},
        SITE / "404.html": not_found_page(languages),
        SITE / "sitemap.xml": sitemap(languages),
        SITE / "robots.txt": f"User-agent: *\nAllow: /\n\nSitemap: {SITE_URL}/sitemap.xml\n",
    }


def render(assets=None):
    if assets is None:
        assets = render_assets()
    languages = active_languages()
    pages = {}
    for language in languages:
        pages |= render_language(language, languages, assets)
    return pages


def render_language(language, languages, assets):
    template = LayoutTemplate((SOURCE / "layout-4.html").read_text(encoding="utf-8"))
    output = SITE / language.prefix.strip("/")
    text, html = language.text, language.html
    pages = {
        output / "index.html": render_page(
            template, language, languages,
            route="/",
            title=html("home.title"),
            heading="Baryon OS",
            description=html("home.description"),
            body=home_body(language),
            structured=structured_data({
                "@context": "https://schema.org",
                "@type": "WebSite",
                "name": "Baryon OS",
                "url": SITE_URL + language.url("/"),
                "inLanguage": "en-GB" if language.english else language.code,
            }),
        ),
        output / "docs" / "index.html": render_page(
            template, language, languages,
            route="/docs/",
            title=html("page.title", title=text("nav.docs")),
            heading=html("nav.docs"),
            description=html("docs.description"),
            body=directory(language),
        ),
    }
    for name in ("status", "contribute", "search"):
        route = f"/{name}/"
        if route not in language.routes:
            continue
        body = search_page(language) if name == "search" else language.bodies[route]
        if name == "status" and '<figure><img src="/assets/native-desktop.png"' in language.bodies["/"]:
            intro, rest = body.split("</header>", 1)
            intro = intro.replace('class="wrap app-intro">', 'class="wrap app-intro study-opening"><div>')
            body = f'{intro}</div><div class="proof-view">{native_figure(language)}</div></header>{rest}'
        scripts = []
        if name == "search":
            filename = search_script(language)
            version = source_hash(assets[SITE / "assets" / filename].encode("utf-8"))
            scripts.append(f"{filename}?v={version}")
        pages[output / name / "index.html"] = render_page(
            template, language, languages,
            route=route,
            title=html("page.title", title=text(f"nav.{name}")),
            heading=html(f"nav.{name}"),
            description=html(f"{name}.description"),
            scripts=scripts,
            body=body.strip(),
        )
    if "/docs/contribute/" in language.routes:
        destination = language.url("/contribute/")
        title = text("moved.title" if "moved.title" in language.translated else "nav.contribute")
        description = html("moved.description" if "moved.description" in language.translated else "contribute.description")
        link = html("nav.contribute")
        pages[output / "docs" / "contribute" / "index.html"] = render_page(
            template, language, languages,
            route="/contribute/",
            title=html("page.title", title=title),
            heading=escape(title),
            description=description,
            body=simple_page(
                escape(title), html("moved.text") if "moved.text" in language.translated else description,
                f'<p><a class="btn" href="{destination}">{link}[[i-fwd]]</a></p>',
            ),
        )
    examples = localized_examples(language)
    for slug in TOPICS:
        route, title = topic_route(slug), f"topic.{slug}.title"
        if route not in language.routes:
            continue
        body = chapter(language, slug)
        stylesheet = ""
        for name, (topic, anchor) in STUDY_TOPICS.items():
            if name not in examples:
                continue
            if slug == topic:
                before, marker, after = body.partition(f'<section id="{anchor}"')
                if not marker:
                    raise ValueError(f"{language.code}: missing {anchor} section in {slug}")
                body = before + examples[name] + marker + after
            else:
                continue
            style = source_hash(assets[SITE / "assets" / f"{name}.css"].encode("utf-8"))
            stylesheet += f'  <link rel="stylesheet" href="/assets/{name}.css?v={style}">\n'
        pages[output / route.strip("/") / "index.html"] = render_page(
            template, language, languages,
            route=route,
            structured=stylesheet + breadcrumb_data(
                (text("nav.docs"), language.url("/docs/")), (text(title), language.url(route)),
                **({} if language.english else {"inLanguage": language.code}),
            ),
            title=html("page.title", title=text(title)),
            heading=html(title),
            description=html(f"topic.{slug}.summary"),
            body=with_studies(language, slug, body),
        )
    return pages


def load_locale(code, errors):
    """The messages of a locale file for the checks; whatever cannot be used becomes an error."""
    path = LOCALES / f"{code}.json"
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        errors.append(f"{path.name}: not readable as JSON: {error}")
        return {}
    if not isinstance(data, dict) or not isinstance(data.get("messages"), dict):
        errors.append(f"{path.name}: no messages object")
        return {}
    if data.get("format") != 1 or isinstance(data["format"], bool):
        errors.append(f"{path.name}: format is {data.get('format')!r}, expected 1")
    errors.extend(f"{path.name}: unknown field {field!r}" for field in data if field not in ("format", "locale", "messages"))
    if data.get("locale") != code:
        errors.append(f"{path.name}: locale is {data.get('locale')!r}, expected {code!r}")
    messages = {}
    for key, message in data["messages"].items():
        if isinstance(message, dict) and isinstance(message.get("text"), str) and message["text"].strip():
            messages[key] = message
        else:
            errors.append(f"{path.name}: {key}: no text")
    return messages


def check_messages(code, english, errors, notices):
    name = f"{code}.json"
    messages = load_locale(code, errors) if (LOCALES / name).is_file() else {}
    for key, message in messages.items():
        status = message.get("status")
        if not isinstance(status, str) or status not in STATUSES:
            errors.append(f"{name}: {key}: unknown status {status!r}")
            continue
        if key not in english:
            notices.append(f"{name}: {key}: obsolete key, ignored")
            continue
        source, text = english[key], message["text"]
        if len(text) > source.get("max", len(text)):
            errors.append(f"{name}: {key}: {len(text)} characters, at most {source['max']} allowed")
        if placeholders(text) != placeholders(source["text"]):
            errors.append(f"{name}: {key}: placeholders differ from the English text")
        if not isinstance(message.get("source"), str):
            errors.append(f"{name}: {key}: no source hash")
            continue
        current = source["text"].encode("utf-8")
        if message["source"] != source_hash(current):
            notices.append(f"{name}: {key}: stale, the English text has changed")
        if not usable(source.get("critical"), status, message["source"], current):
            needed = "current " if source.get("critical") else ""
            notices.append(f"{name}: {key}: no verified version of the {needed}English text, English is used")
    notices.extend(f"{name}: {key}: missing translation" for key in english if key not in messages)


def check_fragments(code, errors, notices):
    found = {path.relative_to(LOCALES / code).as_posix(): path for path in sorted((LOCALES / code).rglob("*.html"))}
    for name, path in found.items():
        try:
            text = path.read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError):
            errors.append(f"{code}/{name}: not readable as UTF-8")
            continue
        header = FRAGMENT_HEADER.match(text)
        if header and not text[header.end():].strip():
            errors.append(f"{code}/{name}: no text")
        if not header:
            errors.append(f"{code}/{name}: the first line is not <!-- source: <hash> status: <status> -->")
        elif header[2] not in STATUSES:
            errors.append(f"{code}/{name}: unknown status {header[2]!r}")
        if name not in FRAGMENTS.values():
            notices.append(f"{code}/{name}: obsolete fragment without a translatable English page, not built")
        elif header:
            if header[1] != source_hash((SOURCE / name).read_bytes()):
                notices.append(f"{code}/{name}: stale, the English fragment has changed")
            critical = name in CRITICAL_FRAGMENTS
            if not usable(critical, header[2], header[1], (SOURCE / name).read_bytes()):
                notices.append(f"{code}/{name}: no verified version of the {'current ' if critical else ''}English text, not built")
    notices.extend(f"{code}/{name}: missing translation" for name in FRAGMENTS.values() if name not in found)


def check_locales():
    """Errors that stop the build, and notices that only inform the translators."""
    errors, notices = [], []
    english = load_locale("en", errors)
    for key, message in english.items():
        if len(message["text"]) > message.get("max", len(message["text"])):
            errors.append(f"en.json: {key}: {len(message['text'])} characters, at most {message['max']} allowed")
    codes = [code for code, _, _ in LANGUAGES if code != "en"]
    for path in sorted(LOCALES.iterdir()):
        if path.is_dir() and path.name not in codes or path.suffix == ".json" and path.stem not in ["en", *codes]:
            errors.append(f"{path.name}: unknown language")
    for code in codes:
        if (LOCALES / f"{code}.json").is_file() or (LOCALES / code).is_dir():
            check_messages(code, english, errors, notices)
            check_fragments(code, errors, notices)
    return errors, notices


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="Check committed pages without writing")
    args = parser.parse_args()
    errors, notices = check_locales()
    for notice in notices:
        print(f"notice: {notice}")
    if errors:
        for error in errors:
            print(f"Invalid locale source: {error}")
        return 1
    assets = render_assets()
    pages = render(assets)
    outputs = pages | assets
    if args.check:
        stale = [path for path, content in outputs.items() if not path.is_file() or path.read_text(encoding="utf-8") != content]
        unexpected = set(SITE.rglob("index.html")) - set(pages)
        unexpected |= set((SITE / "assets").glob("search-*.js")) - set(assets)
        if stale or unexpected:
            for path in sorted(set(stale) | unexpected):
                print(f"Stale or unexpected visitor page: {path.relative_to(SITE)}")
            return 1
    else:
        for path, content in outputs.items():
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content, encoding="utf-8")
    state = "match the sources" if args.check else "rendered"
    print(f"{len(pages)} static visitor pages and {len(assets)} local asset(s) {state}.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
