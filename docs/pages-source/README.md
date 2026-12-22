# Editing the visitor docs

The topic text is in `topics/` and the homepage in `home.html`. The shared layout, the page introduction and the topic directory metadata are in `layout.html`, `intro.html` and `build_docs.py`. The generator also writes `sitemap.xml`, `robots.txt` and each page's canonical address from the host name in `docs/pages/CNAME`. After an edit, generate and check the committed site output from the repository root:

```sh
python3 -B docs/pages-source/build_docs.py
python3 -B docs/pages-source/build_docs.py --check
```

The publishing branch receives the files under `docs/pages/`. Keep the chapter summaries and source links current. The project contracts, roadmap and verification receipts remain authoritative for product claims. The website loads the generated roadmap graphic from `main`.

## Text

Public text follows the [editorial standard](../EDITORIAL-STANDARD.md): British English, evidence before persuasion and a clear status for every capability claim.

## Design and implementation

The visual design of the website belongs to the UI/UX design workstream, on the Orbital v2 design system (project owner decision of 22 December 2026). That covers visual identity, colour and typography, iconography, components, layout principles, motion and interaction, responsive principles and visual accessibility. The same division holds for the Autoference website.

Website work implements that design. It owns the technical development of the website, the implementation of existing designs, content, information architecture, the wiki and documentation, search-engine optimisation, languages, performance, security, technical accessibility, automatic updating from canonical sources, hosting and deployment within the existing mandate, and its own tests. A change to text, documentation, a defect or a technical improvement inside the existing design needs no design review. A change that affects appearance, visual hierarchy, navigation, interaction or motion is agreed with the design workstream first. Existing components and tokens are used before a new component is proposed, and the design workstream decides whether a new one is needed. The theme colours in `docs/pages/assets/site.css` are written by `tools/gen_design_tokens.py` from `ui/design/system/tokens.source.json`; website work does not change the tokens.

## Publication

A merge to `main` publishes no page content; only the roadmap graphic follows `main`. The public site is served from a separate publishing branch that receives a copy of `docs/pages/`, and the public Wiki is a separate repository updated by the procedure in [`docs/WIKI.md`](../WIKI.md). Until that copy has been made and checked on the live address, report a change as implemented, not as published.
