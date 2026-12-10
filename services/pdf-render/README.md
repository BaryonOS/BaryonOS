# PDF render: vendored Hayro (FR-A04)

This directory holds the **temporary, minimal Hayro fork** approved by the
project owner for FR-A04 (PDF). The fork exists only until upstream Hayro
supports the required `no_std` configuration; an upstream pull request carries
the same changes. The PDF engine is **not** part of the Friday image.

Order of work, as decided by the owner: J audits the lockfile and this
diff first, then B reviews the scope. No fork change is built into an image
before both reviews.

## Upstream base

| Item | Value |
|---|---|
| Repository | https://github.com/LaurenzV/hayro |
| Commit (all three crates, `.cargo_vcs_info.json`) | `3edadef18b22fa36c9e836306beac99282fa1ff7` |
| Licence | `Apache-2.0 OR MIT`; this project selects MIT |
| Minimum Rust version | 1.92 |

| Crate | crates.io archive SHA-256 | Files |
|---|---|---|
| `hayro` 0.10.0 | `6bedb47ffdb2c83fcd15defb207cec51560fdc3bb00a69b971d367bb0756a4c5` | 18 |
| `hayro-interpret` 0.10.0 | `dfbe7770c59913e595be4ac3b3b05b1330d3dd9a36506f79aa38f6d42bf87d5b` | 60 |
| `hayro-font` 0.6.0 | `7280853684e279fa21a972f6d7da39df7a4833a055c27fa5af95412b721a6c08` | 45 |

Only these three crates are vendored, because only they lack `no_std`
support. The other `hayro-*` crates (`hayro-syntax`, `hayro-cmap`,
`hayro-postscript`, `hayro-ccitt`, `hayro-jbig2`, `hayro-jpeg2000`) support
`no_std` through features and stay registry dependencies with exact `=` pins.

## Layout and verification

- `vendor/upstream/<crate>.crate`: the unmodified crates.io archives.
- `vendor/<crate>/`: the vendored source, every file from the archive and no other.
- `vendor/upstream/source-verification.json`: upstream and local SHA-256 per file.
- `vendor/upstream/fork.patch`: the exact unified diff from upstream to the
  vendored tree. It is empty while the tree is pristine.

`python3 -B services/pdf-render/verify_vendor.py` refuses a changed archive, an
added or removed file, an unrecorded source change, and a patch that is not the
exact delta. `tools/tests/test_hayro_vendor.py` holds the negative cases.

## Planned fork changes (separate commits, each in `fork.patch`)

1. `no_std` + `alloc` for `hayro`, `hayro-interpret` and `hayro-font`.
2. `pic-scale` 0.7.16 (`hayro`) and `moxcms` 0.8.1 (`hayro-interpret`) become
   optional; they are `std`-only and contain much `unsafe`. Safe fallbacks
   (nearest/bilinear image scaling; device colour spaces without ICC) are used
   instead.
3. `hayro-syntax` is requested without its `std` and `unsafe` features (the
   latter pulls in `zlib-rs`, `memchr` and SIMD paths).
4. The default `embed-fonts` and `embed-cmaps` features stay off.
5. Banded rendering, so a page is rendered in bounded strips, and controlled
   rejection of corrupt or encrypted PDFs; parser isolation and limits stay
   with the PDF process (B's scope on #536).

Upstream security fixes are tracked against the commit above; the fork is
removed once upstream covers these points.

## Notices

Each vendored crate keeps its `LICENSE-APACHE` and `LICENSE-MIT`.
`hayro-font-0.6.0/assets/LICENSE_FOXIT` covers the bundled Foxit Type 1 fonts
(PDFium authors, BSD-3-Clause style); `hayro-interpret-0.10.0/assets/CGATS_LICENSE.txt`
covers the bundled colour data. These files are kept byte-identical.
Recording them in `LICENSING.md` and `docs/third-party/` is a lead step before
any build that ships this code.
