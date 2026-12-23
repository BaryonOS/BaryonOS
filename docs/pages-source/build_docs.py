"""Render the static visitor documentation and primary project pages."""

import argparse
import hashlib
import json
import re
from html import escape
from html.parser import HTMLParser
from pathlib import Path
from string import Template
from textwrap import indent

SOURCE = Path(__file__).resolve().parent
SITE = SOURCE.parent / "pages"
DOCS_OUTPUT = SITE / "docs"
LOCALES = SOURCE / "locales"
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

    def handle_data(self, data):
        text = " ".join(data.split())
        if text:
            self.parts.append(text)

    def text(self):
        return " ".join(self.parts)


# Topic slugs per group; the headings, titles and summaries are in locales/en.json.
GROUPS = {
    "fit": ["project", "mission", "independence", "fit", "capabilities", "choices", "progress", "faq"],
    "experience": ["design", "profiles", "apps", "byuf", "haven", "storage", "privacy", "local-ai"],
    "system": ["architecture", "security", "recovery", "packages", "autoference", "research"],
    "verify": ["try", "hardware", "testing"],
    "project": ["workflow", "repository", "sources", "glossary"],
}
TOPICS = [slug for slugs in GROUPS.values() for slug in slugs]
# The pages with a translatable body; the search page and the moved Contribute page stay English.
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


PAGE_LINK = re.compile(r'(<a\b[^>]*?\shref=")(/[^"#?]*)')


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
            self.bodies[route] = text
        self.routes = {*self.bodies, "/docs/"} | ({"/search/", "/docs/contribute/"} if self.english else set())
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


def nav_state(active, route):
    return {
        "overview_current": ' aria-current="page"' if active == "overview" else "",
        "docs_current": (' aria-current="page"' if route == "/docs/" else ' aria-current="true"') if active == "docs" else "",
        "status_current": ' aria-current="page"' if active == "status" else "",
        "contribute_current": ' aria-current="page"' if active == "contribute" else "",
        "search_current": ' aria-current="page"' if active == "search" else "",
    }


def alternates(route, languages):
    """Language code and address of every version of a page, or nothing when there is only one."""
    versions = [(language.code, SITE_URL + language.url(route)) for language in languages if route in language.routes]
    return versions + [("x-default", SITE_URL + route)] if len(versions) > 1 else []


def language_chooser(current, route, languages):
    """The header menu and the footer list, or nothing while English is the only language."""
    if len(languages) < 2:
        return "", ""
    links, options = [], []
    for language in languages:
        href = language.url(route if route in language.routes else "/")
        state, mark = (' aria-current="true"', '<span aria-hidden="true">✓\u00a0</span>') if language is current else ("", "")
        links.append(f'        <a href="{href}" lang="{language.code}" hreflang="{language.code}"{state}>{mark}{language.name}</a>')
        # language.js suggests a language only for a page that exists in it, in words of that language.
        offer = ""
        if language is not current and route in language.routes and {"language.offer", "language.close", "language.heading"} <= language.translated.keys():
            offer = "".join(
                f' data-{name}="{language.html(key)}"'
                for name, key in (("offer", "language.offer"), ("close", "language.close"), ("label", "language.heading"))
            )
        options.append(
            f'                <li><a href="{href}" lang="{language.code}" hreflang="{language.code}"{state}{offer}>{mark}{language.name}</a></li>'
        )
    items, options = "\n".join(links), "\n".join(options)
    key = "translation.method"
    lang = "" if key in current.translated else ' lang="en"'
    return (
        f'''
          <li class="language-menu">
            <details>
              <summary><span class="visually-hidden">{current.html("language.heading")}: </span>{current.name}</summary>
              <ul>
{options}
              </ul>
            </details>
          </li>''',
        f'\n      <div id="languages">\n        <h2>{current.html("language.heading")}</h2>\n{items}\n        <p{lang}>{current.html(key)}</p>\n      </div>',
    )


class LayoutTemplate(Template):
    """The layout names its texts by message key, so a braced name may contain dots."""

    braceidpattern = r"[a-z][a-z0-9_.]*"


def structured_data(data):
    """A JSON-LD data block; the browser reads it as data and runs nothing."""
    text = json.dumps(data, ensure_ascii=False, separators=(",", ":")).replace("<", "\\u003c")
    return f'  <script type="application/ld+json">{text}</script>\n'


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


def breadcrumb(language, route, parent, name):
    return f'<p class="breadcrumb"><a href="{language.url(route)}">{language.html(parent)}</a><span aria-hidden="true">/</span>{language.html(name)}</p>'


def render_page(template, language, languages, *, route, title, heading, description, breadcrumb, body, active,
                interactive=False, intro=True, canonical=None, structured=""):
    intro_template = Template((SOURCE / "intro.html").read_text(encoding="utf-8").rstrip("\n"))
    language_link, language_list = language_chooser(language, route, languages)
    return template.substitute(
        {key: escape(text) for key, text in language.messages.items()},
        site_url=SITE_URL,
        lang=language.code,
        og_locale=language.og_locale,
        alternates="".join(
            f'\n  <link rel="alternate" hreflang="{code}" href="{href}">' for code, href in alternates(route, languages)
        ),
        language_link=language_link,
        language_list=language_list,
        home_url=language.url("/"),
        docs_url=language.url("/docs/"),
        status_url=language.url("/status/"),
        contribute_url=language.url("/contribute/"),
        title=title,
        description=description,
        canonical=SITE_URL + (canonical or language.url(route)),
        structured=structured,
        intro=intro_template.substitute(breadcrumb=breadcrumb, heading=heading, description=description) if intro else "",
        body=body,
        csp_script="'self'" if interactive or language_link else "'none'",
        csp_form="'self'",
        scripts="\n".join(
            f'<script src="/assets/{name}" defer></script>'
            for name, used in (("search.js?v=site-search", interactive), ("language.js?v=1", language_link)) if used
        ),
        **nav_state(active, route),
    )


def directory(language):
    groups = []
    for group, slugs in GROUPS.items():
        cards = "\n".join(
            f'          <li id="{slug}"><a class="resource-card topic-card" href="{language.url(topic_route(slug))}">'
            f'<strong>{language.html(f"topic.{slug}.title")} <span aria-hidden="true">→</span></strong>'
            f'<span>{language.html(f"topic.{slug}.summary")}</span></a></li>'
            for slug in slugs
        )
        groups.append(f"""      <section class="topic-group section-divider">
        <h2>{language.html(f"group.{group}")}</h2>
        <ul class="topic-grid">
{cards}
        </ul>
      </section>""")
    sections = "\n".join(groups)
    return f"""    <div class="wrap docs-directory" id="topics" tabindex="-1">
{sections}
    </div>"""


def topic_navigation(language, current_slug):
    items = []
    for group, slugs in GROUPS.items():
        if current_slug not in slugs:
            continue
        items.append(f'          <li class="guide-topic-heading">{language.html(f"group.{group}")}</li>')
        for slug in slugs:
            current = ' aria-current="page"' if slug == current_slug else ""
            title = language.html(f"topic.{slug}.title")
            items.append(f'          <li><a href="{language.url(topic_route(slug))}"{current}>{title}</a></li>')
        break
    items.extend([
        f'          <li class="guide-topic-heading">{language.html("docs.explore")}</li>',
        f'          <li><a href="{language.url("/docs/")}#topics">{language.html("docs.all_topics")}</a></li>',
    ])
    return "\n".join(items)


def chapter(language, slug):
    content = indent(language.bodies[topic_route(slug)].strip(), "        ")
    return f"""    <div class="wrap guide-layout">
      <article class="guide-topic section-divider" aria-labelledby="guide-title">
{content}
        <div class="guide-return">
          <a class="button button-secondary" href="{language.url("/docs/")}#topics"><span aria-hidden="true">←</span> {language.html("docs.all_topics")}</a>
        </div>
      </article>
      <nav class="guide-topics" aria-label="{language.html("docs.topics_label")}">
        <p class="guide-topics-title">{language.html("docs.topics_title")}</p>
        <ul>
{topic_navigation(language, slug)}
        </ul>
      </nav>
    </div>"""


def standalone(fragment):
    return indent(fragment.strip(), "    ")


def legacy_contribute(language):
    return f"""    <div class="wrap standalone-layout">
      <article class="guide-topic section-divider" aria-labelledby="guide-title">
        <h2>{language.html("moved.heading")}</h2>
        <p>{language.html("moved.text")}</p>
        <p><a class="button button-primary" href="/contribute/">{language.html("moved.link")} <span aria-hidden="true">→</span></a></p>
      </article>
    </div>"""


def source_text(fragment):
    parser = SearchTextParser()
    parser.feed(fragment)
    return parser.text()


def search_entries(english):
    entries = [
        {
            "title": english.text("nav.overview"),
            "route": "/",
            "group": english.text("search.group"),
            "summary": english.text("search.overview.summary"),
            "text": "Baryon OS Rust kernel familiar desktop app permissions roadmap QEMU research software",
        },
        {
            "title": english.text("docs.title"),
            "route": "/docs/",
            "group": english.text("search.group"),
            "summary": english.text("search.docs.summary"),
            "text": "documentation topics guide suitability experience architecture evidence development",
        },
        {
            "title": english.text("nav.status"),
            "route": "/status/",
            "group": english.text("search.group"),
            "summary": english.text("search.status.summary"),
            "text": source_text(english.bodies["/status/"]),
        },
        {
            "title": english.text("nav.contribute"),
            "route": "/contribute/",
            "group": english.text("search.group"),
            "summary": english.text("search.contribute.summary"),
            "text": source_text(english.bodies["/contribute/"]),
        },
    ]
    for group, slugs in GROUPS.items():
        for slug in slugs:
            entries.append({
                "title": english.text(f"topic.{slug}.title"),
                "route": topic_route(slug),
                "group": english.text(f"group.{group}"),
                "summary": english.text(f"topic.{slug}.summary"),
                "text": source_text(english.bodies[topic_route(slug)]),
            })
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
    """The page the web server shows for an unknown address; English only, because it has no language of its own."""
    english = languages[0]
    page = render_page(
        LayoutTemplate((SOURCE / "layout.html").read_text(encoding="utf-8")), english, languages,
        route="/404.html",
        title=english.html("page.title", title=english.text("not_found.title")),
        heading=english.html("not_found.title"),
        description=english.html("not_found.description"),
        active="",
        breadcrumb=breadcrumb(english, "/", "nav.overview", "not_found.title"),
        body=f"""    <div class="wrap standalone-layout">
      <article class="guide-topic section-divider" aria-labelledby="guide-title">
        <p><a class="button button-primary" href="/docs/">{english.html("not_found.link")} <span aria-hidden="true">→</span></a></p>
      </article>
    </div>""",
    )
    return page.replace('  <link rel="canonical"', '  <meta name="robots" content="noindex">\n  <link rel="canonical"', 1)


def render_assets():
    languages = active_languages()
    script = (SOURCE / "search.js.template").read_text(encoding="utf-8")
    index = json.dumps(search_entries(languages[0]), ensure_ascii=False, separators=(",", ":"))
    return {
        SITE / "assets" / "search.js": script.replace("__SEARCH_INDEX__", index),
        SITE / "404.html": not_found_page(languages),
        SITE / "sitemap.xml": sitemap(languages),
        SITE / "robots.txt": f"User-agent: *\nAllow: /\n\nSitemap: {SITE_URL}/sitemap.xml\n",
    }


def render():
    languages = active_languages()
    pages = {}
    for language in languages:
        pages |= render_language(language, languages)
    return pages


def render_language(language, languages):
    template = LayoutTemplate((SOURCE / "layout.html").read_text(encoding="utf-8"))
    output = SITE / language.prefix.strip("/")
    text, html = language.text, language.html
    pages = {
        output / "index.html": render_page(
            template, language, languages,
            route="/",
            title=html("home.title"),
            heading="Baryon OS",
            description=html("home.description"),
            active="overview",
            intro=False,
            breadcrumb="",
            body=standalone(language.bodies["/"]),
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
            title=html("docs.title"),
            heading=html("docs.title"),
            description=html("docs.description"),
            active="docs",
            breadcrumb=breadcrumb(language, "/", "breadcrumb.home", "nav.docs"),
            body=directory(language),
        ),
    }
    for name in ("status", "contribute", "search"):
        route = f"/{name}/"
        if route not in language.routes:
            continue
        # The search page is not translatable, so its body is no language fragment.
        body = (SOURCE / "search.html").read_text(encoding="utf-8") if name == "search" else language.bodies[route]
        pages[output / name / "index.html"] = render_page(
            template, language, languages,
            route=route,
            title=html("page.title", title=text(f"nav.{name}")),
            heading=html(f"nav.{name}"),
            description=html(f"{name}.description"),
            active=name,
            interactive=name == "search",
            breadcrumb=breadcrumb(language, "/", "breadcrumb.home", f"nav.{name}"),
            body=standalone(body),
        )
    if language.english:
        pages[DOCS_OUTPUT / "contribute" / "index.html"] = render_page(
            template, language, languages,
            route="/docs/contribute/",
            canonical="/contribute/",
            title=html("page.title", title=text("moved.title")),
            heading=html("moved.title"),
            description=html("moved.description"),
            active="docs",
            breadcrumb=breadcrumb(language, "/docs/", "nav.docs", "nav.contribute"),
            body=legacy_contribute(language),
        )
    for slug in TOPICS:
        route, title = topic_route(slug), f"topic.{slug}.title"
        if route not in language.routes:
            continue
        pages[output / route.strip("/") / "index.html"] = render_page(
            template, language, languages,
            route=route,
            structured=breadcrumb_data(
                (text("nav.docs"), language.url("/docs/")), (text(title), language.url(route)),
                **({} if language.english else {"inLanguage": language.code}),
            ),
            title=html("topic.page_title", title=text(title)),
            heading=html(title),
            description=html(f"topic.{slug}.summary"),
            active="docs",
            breadcrumb=breadcrumb(language, "/docs/", "nav.docs", title),
            body=chapter(language, slug),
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
    pages = render()
    assets = render_assets()
    outputs = pages | assets
    if args.check:
        stale = [path for path, content in outputs.items() if not path.is_file() or path.read_text(encoding="utf-8") != content]
        unexpected = set(SITE.rglob("index.html")) - set(pages)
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
