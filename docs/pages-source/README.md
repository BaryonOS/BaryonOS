# Editing the visitor docs

The topic text is in `topics/` and the homepage in `home.html`. The shared layout and the page introduction are in `layout.html` and `intro.html`, the order of the topic directory is in `build_docs.py`, and every other visible text, including topic titles and summaries, is in `locales/en.json`. The generator also writes `sitemap.xml`, `robots.txt` and each page's canonical address from the host name in `docs/pages/CNAME`. After an edit, generate and check the committed site output from the repository root:

```sh
python3 -B docs/pages-source/build_docs.py
python3 -B docs/pages-source/build_docs.py --check
```

The site consists of the files under `docs/pages/`. Keep the chapter summaries and source links current. The project contracts, roadmap and verification receipts remain authoritative for product claims. The website loads the generated roadmap graphic from `main`.

## Font

The site serves `docs/pages/assets/inter-latin.woff2`, a Latin subset of the repository font `ui/design/fonts/Inter[opsz,wght].ttf` with both variable axes and unchanged outlines. The licence text `OFL-Inter.txt` stays beside it. The `unicode-range` in `site.css` lists the characters it contains; a test fails when a page uses any other character. To add characters, change that range, rebuild the file and update the digest in the test. Use fontTools 4.69.1 and Brotli 1.2.1:

```sh
pyftsubset 'ui/design/fonts/Inter[opsz,wght].ttf' --flavor=woff2 \
  --unicodes='<the unicode-range without spaces>' \
  --layout-features+=cv05,cv08,ss01,tnum \
  --output-file=docs/pages/assets/inter-latin.woff2
```

Raise the font version (`?v=`) in `site.css` and `layout.html` after a rebuild, and the stylesheet version in `layout.html` after any change to `site.css`.

## Text

Public text follows the [editorial standard](../EDITORIAL-STANDARD.md): British English, evidence before persuasion and a clear status for every capability claim.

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
- `assets/language.js` closes the language menu and offers a visitor one suggestion when the browser prefers another language in which the page exists. It never redirects. It stores only `language-suggestion` in the browser. Without scripts the menu and the footer list keep working.
- No page or language carries a machine translation label. The text `translation.method` below the list of languages explains the method (project owner decision of 22 December 2026).
- The generator stops on an invalid file, status, placeholder or length. Stale, missing and obsolete translations only produce a line that starts with `notice:`.

Known limit: search covers the English pages only, and the search form on a translated page opens the English search page. The page at the former address `/docs/contribute/` is also English only.

The language chooser is a list in the footer, a menu in the header and one suggestion below the header. The project owner asked for the menu and the suggestion on 22 December 2026. The design workstream approved their form in its design review of 23 December 2026. That approval covers the form of the menu and the suggestion, not the translated pages or automatic publication. The chooser appears once a second language is active.

## Design and implementation

The visual design of the website belongs to the UI/UX design workstream, on the Orbital v2 design system (project owner decision of 22 December 2026). That covers visual identity, colour and typography, iconography, components, layout principles, motion and interaction, responsive principles and visual accessibility. The same division holds for the Autoference website.

Website work implements that design. It owns the technical development of the website, the implementation of existing designs, content, information architecture, the wiki and documentation, search-engine optimisation, languages, performance, security, technical accessibility, automatic updating from canonical sources, hosting and deployment within the existing mandate, and its own tests. A change to text, documentation, a defect or a technical improvement inside the existing design needs no design review. A change that affects appearance, visual hierarchy, navigation, interaction or motion is agreed with the design workstream first. Existing components and tokens are used before a new component is proposed, and the design workstream decides whether a new one is needed. The theme colours in `docs/pages/assets/site.css` are written by `tools/gen_design_tokens.py` from `ui/design/system/tokens.source.json`; website work does not change the tokens.

## Publication

A merge to `main` that changes `docs/pages/` publishes the site through `.github/workflows/pages-publish.yml`. Its last job compares every live file with that commit; until it passes, report a change as implemented, not as published. To go back, start the workflow on `main` with the full SHA of an earlier commit of `main`; the next change of `docs/pages/` publishes the newest version again. The public Wiki is a separate repository updated by the procedure in [`docs/WIKI.md`](../WIKI.md).
