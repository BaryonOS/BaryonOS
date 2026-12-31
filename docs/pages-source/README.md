# Editing the visitor docs

The topic text is in `topics/` and the homepage in `home.html`. The shared frame is in `layout-4.html`. The order of the topics and of the list "All pages" is in `build_docs.py`, and every other visible text, including topic titles and summaries, is in `locales/en.json`. The generator also writes `sitemap.xml`, `robots.txt` and each page's canonical address from the host name in `docs/pages/CNAME`. After an edit, generate and check the committed site output from the repository root:

```sh
python3 -B docs/pages-source/build_docs.py
python3 -B docs/pages-source/build_docs.py --check
```

The site consists of the files under `docs/pages/`. Keep the chapter summaries and source links current. The project contracts, roadmap and verification receipts remain authoritative for product claims.

For the text enlargement check, use the installed Playwright Test runner with Chromium from the repository root.

```sh
baryon-playwright test tests/pages_reflow.spec.cjs --output=build/pages-reflow
```

The check maps requests to the generated files offline, keeps the content security policy in effect and sets Chromium’s default font size to 32 pixels. It checks every generated HTML page at widths of 320, 390, 820 and 1440 CSS pixels. It also checks the page and language menus with the keyboard in each language. Full-page zoom and visual review remain separate checks.

## The frame and the reading line

Every page has one heading, one reading direction from top to bottom and at most one marked next step (`go1`). Choose the next step from the question the visitor is likely to ask after reading the page. There are two kinds of page:

- A page whose fragment contains its own `<h1>` is used as it is, inside the shared frame.
- Any other topic becomes a reading page: the title, one plain opening sentence (`topic.<name>.summary`) and why it matters (`topic.<name>.why`) come from `locales/en.json`, the list of parts is made from its `<h2>` headings (`#part-1`, `#part-2`), and the next step comes from the route mapping in `build_docs.py`.

`[[i-lock]]` in a fragment places the symbol `i-lock` from `assets/symbols.svg`. The list of all pages and the language chooser are popovers that work without scripts. The filter in the list of all pages only appears with scripts; it filters on the page and sends nothing. If nothing matches, the page says so and the whole list stays.

Everything must keep working without scripts, with the keyboard only, at 200% text size, from a width of 320 pixels, in light and dark, and with reduced motion. The page asks no other host for anything; the content security policy allows only the site itself.

The browser remembers whether the visitor answered the language suggestion. The examples require no stored choices. The colour scheme, contrast and motion follow system preferences.

The origin of every picture is recorded in [PICTURES.md](PICTURES.md).

## Font

The site serves `docs/pages/assets/inter-latin.woff2`, a Latin subset of the repository font `ui/design/fonts/Inter[opsz,wght].ttf` with both variable axes and unchanged outlines. The licence text `OFL-Inter.txt` stays beside it. The `unicode-range` in `site-4.css` lists the characters it contains; a test fails when a page uses any other character. To add characters, change that range, rebuild the file and update the digest in the test. Use fontTools 4.69.1 and Brotli 1.2.1:

```sh
pyftsubset 'ui/design/fonts/Inter[opsz,wght].ttf' --flavor=woff2 \
  --unicodes='<the unicode-range without spaces>' \
  --layout-features+=cv05,cv08,ss01,tnum \
  --output-file=docs/pages/assets/inter-latin.woff2
```

Raise the font version (`?v=`) in `site-4.css` and `layout-4.html` after a rebuild, and the stylesheet version in `layout-4.html` after any change to `site-4.css`.

## Text

Public text follows the [editorial standard](../EDITORIAL-STANDARD.md): British English, evidence before persuasion and a clear status for every capability claim. Its section on structure has extra rules for the main pages: facts first, no question or story as an opening or heading. The main pages are the home page, Status and the topics apps, byuf, design, future, mission, mobile, organisations, privacy, recovery and research.

## Languages

English is the source. Dutch, German, French and Spanish are prepared; a further language is one more row in `LANGUAGES` in `build_docs.py`. Translations live in two places:

- `locales/<lang>.json` holds the texts outside the page bodies: `{"format": 1, "locale": "nl", "messages": {"<key>": {"text": "...", "source": "<hash>", "status": "<status>"}}}`. The keys, their context and an optional `max` length come from `locales/en.json`. Placeholders such as `{title}` stay unchanged.
- `locales/<lang>/` holds the page bodies under the English file names, such as `home.html` and `topics/<slug>.html`. The first line is `<!-- source: <hash> status: <status> -->`. Links inside a translated body keep the English address, such as `/docs/try/`; the generator adds the language when that page exists in it.

The rules are:

- A language appears once its `home.html` is verified. Its pages are served under `/<lang>/`.
- A page exists in a language only when its body is translated; the Docs index always exists. A missing text falls back to English, and a link to a missing page leads to the English page.
- `source` is the first eight hexadecimal characters of the SHA-256 of the English text in UTF-8, or of the English fragment file.
- `status` is `machine-translated`, `ai-verified` or `human-reviewed`. `ai-verified` means that a second, different model assessed the translation independently; for critical text it also covers a back-translation, a comparison with the source and a repeat after each correction. `human-reviewed` is used only when a person has reviewed the text. A text that is only `machine-translated` is not shown.
- Every locale file starts with `"format": 1`, then `locale` and `messages`; other fields are refused.
- Critical text names a licence condition or a security route: the pages in `CRITICAL_FRAGMENTS` and the messages marked `critical`. Its translation is withdrawn as soon as the English text changes. One missing critical text does not hold back a language.
- `assets/language.js` offers a visitor one suggestion when the browser prefers another language in which the page exists. It never redirects. It stores only `language-suggestion` in the browser. Without scripts the menu keeps working.
- No page or language carries a machine translation label. The text `translation.method` in the language menu explains the method (project owner decision of 22 December 2026).
- The generator stops on an invalid file, status, placeholder or length. Stale, missing and obsolete translations only produce a line that starts with `notice:`.
- Write `{score}` for the roadmap score in a page fragment; it is not filled in elsewhere. The generator takes the number from `docs/progress.json`, and the site test refuses a typed score out of 100. A change of the score needs `python3 -B docs/pages-source/build_docs.py` in the same pull request.

Search runs in the browser. Each search page loads only its own language index. The generator includes the route when all page bodies and required search messages are available. If a translation is withdrawn, remove any obsolete generated search page and index reported by `--check` together. The former address `/docs/contribute/` links to the local `/contribute/` page and names it as canonical when the destination and its navigation label and description are available.

The language chooser is one menu, opened from the header, and one suggestion below the header. The project owner asked for the menu and the suggestion on 22 December 2026. The design workstream approved their form in its design review of 23 December 2026. That approval covers the form of the menu and the suggestion, not the translated pages or automatic publication. The chooser appears once a second language is active.

## Design and implementation

The visual design of the website belongs to the UI/UX design workstream, on the Orbital v2 design system (project owner decision of 22 December 2026). That covers visual identity, colour and typography, iconography, components, layout principles, motion and interaction, responsive principles and visual accessibility. The same division holds for the Autoference website.

Website work implements that design. It owns the technical development of the website, the implementation of existing designs, content, information architecture, the wiki and documentation, search-engine optimisation, languages, performance, security, technical accessibility, automatic updating from canonical sources, hosting and deployment within the existing mandate, and its own tests. A change to text, documentation, a defect or a technical improvement inside the existing design needs no design review. A change that affects appearance, visual hierarchy, navigation, interaction or motion is agreed with the design workstream first. Existing components and tokens are used before a new component is proposed, and the design workstream decides whether a new one is needed. The theme colours in `docs/pages/assets/site-4.css` are written by `tools/gen_design_tokens.py` from `ui/design/system/tokens.source.json`; website work does not change the tokens.

## Publication

A merge to `main` that changes `docs/pages/` publishes the site through `.github/workflows/pages-publish.yml`. Its last job compares every live file with that commit; until it passes, report a change as implemented, not as published. To go back, start the workflow on `main` with the full SHA of an earlier commit of `main`; the next change of `docs/pages/` publishes the newest version again. The public Wiki is a separate repository updated by the procedure in [`docs/WIKI.md`](../WIKI.md).
