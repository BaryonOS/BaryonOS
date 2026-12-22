# Editing the visitor docs

The topic text is in `topics/` and the homepage in `home.html`. The shared layout, the page introduction and the topic directory metadata are in `layout.html`, `intro.html` and `build_docs.py`. The generator also writes `sitemap.xml`, `robots.txt` and each page's canonical address from the host name in `docs/pages/CNAME`. After an edit, generate and check the committed site output from the repository root:

```sh
python3 -B docs/pages-source/build_docs.py
python3 -B docs/pages-source/build_docs.py --check
```

The publishing branch receives the files under `docs/pages/`. Keep the chapter summaries and source links current. The project contracts, roadmap and verification receipts remain authoritative for product claims. The website loads the generated roadmap graphic from `main`.
