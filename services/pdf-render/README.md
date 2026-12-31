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
| Commit of the four vendored crates (`.cargo_vcs_info.json`) | `3edadef18b22fa36c9e836306beac99282fa1ff7` |
| Licence | `Apache-2.0 OR MIT`; this project selects MIT |
| Minimum Rust version | 1.92 |

| Crate | crates.io archive SHA-256 | Files |
|---|---|---|
| `hayro` 0.10.0 | `6bedb47ffdb2c83fcd15defb207cec51560fdc3bb00a69b971d367bb0756a4c5` | 18 |
| `hayro-interpret` 0.10.0 | `dfbe7770c59913e595be4ac3b3b05b1330d3dd9a36506f79aa38f6d42bf87d5b` | 60 |
| `hayro-font` 0.6.0 | `7280853684e279fa21a972f6d7da39df7a4833a055c27fa5af95412b721a6c08` | 45 |
| `hayro-syntax` 0.10.0 | `c55fe29b7de834c2dd0f248c06ac6f2d67e6943ddfecfc409bdba7d58fdc4f9e` | 59 |

`hayro`, `hayro-interpret` and `hayro-font` are vendored because they lack
`no_std` support. `hayro-syntax` supports `no_std`, but is vendored as a fourth
fork crate for the decode budget and the filter-output cap (B's GO on #1064);
its archive checksum equals the one it had as a registry dependency. The other
`hayro-*` crates support `no_std` through features and stay
registry dependencies with exact `=` pins. Their provenance, from each archive's
`.cargo_vcs_info.json`, is not uniform:

| Registry crate | crates.io archive SHA-256 | VCS commit |
|---|---|---|
| `hayro-cmap` 0.1.2 | `06be914cba56425c59b792fcfbb8af6ffa1e9c75c8bdb0fbca56037459c182e3` | `3edadef18b22fa36c9e836306beac99282fa1ff7` |
| `hayro-postscript` 0.2.0 | `bc2d80da85f31c3fdc0366431f44cfd645a9da1e242ed1f4a61f213d9765660f` | **`3f3825c3e50bb41ed6ec6c3f4b6007978bd13def`** |
| `hayro-ccitt` 0.6.0 | `7386a71562102ab9cdf8c0d48b30112f0fcd44660539c6b671a1d48a91c58833` | `3edadef18b22fa36c9e836306beac99282fa1ff7` |
| `hayro-jbig2` 0.5.0 | `6401fb0161ebf988b07b23e5b65589f130b3aa4cc812d474af5792729f468af6` | `3edadef18b22fa36c9e836306beac99282fa1ff7` |
| `hayro-jpeg2000` 0.6.0 | `a290bb5f51468fc428edf8099674e85ce10fdf5257d9b3cc144a3b7eb94f1776` | `3edadef18b22fa36c9e836306beac99282fa1ff7` |

`hayro-postscript` 0.2.0 was published from an older upstream commit; upstream
security tracking covers both commits.

## Layout and verification

- `vendor/upstream/<crate>.crate`: the unmodified crates.io archives.
- `vendor/<crate>/`: the vendored source, every file from the archive and no other.
- `vendor/upstream/source-verification.json`: upstream and local SHA-256 per file.
- `vendor/upstream/fork.patch`: the exact unified diff from upstream to the
  vendored tree. It is empty while the tree is pristine.

`python3 -B services/pdf-render/verify_vendor.py` refuses a changed archive, an
added or removed file, an unrecorded source change, and a patch that is not the
exact delta. `tools/tests/test_hayro_vendor.py` holds the negative cases.

After a deliberate fork change, `python3 -B services/pdf-render/verify_vendor.py --record`
re-records the local hashes, `fork.patch` and its checksum, then verifies. It
never rewrites an archive or upstream hash and still refuses an added or removed
file, so a fork step that drops a module empties the file instead of deleting it.

The `pdf-render` crate in this directory is the consumer of the fork. It asks
for `hayro` without default features and redirects `hayro`, `hayro-interpret`
and `hayro-font` to `vendor/` with `[patch.crates-io]`; its `Cargo.lock`
pins the graph, and the host tests check that no hayro crate has a registry
source (B condition C2). `.cargo/config.toml` sets the `fearless_simd`
`disable_dispatch_*` cfgs for `x86_64-unknown-none` (C3); Cargo reads that file
only when it runs from this directory, so build from here:
`cargo +1.101.0 check --locked --target x86_64-unknown-none`.
Cargo locks the optional `glifo` 0.6.0 dependency of `vello_cpu` through
`glifo?/libm` without building it. The built font crates are
`skrifa` 0.50.0 and `read-fonts` 0.47.0, through `hayro-interpret`.

## Planned fork changes (separate commits, each in `fork.patch`)

1. `no_std` + `alloc` for `hayro`, `hayro-interpret` and `hayro-font`, one crate
   per commit so that every commit builds for `x86_64-unknown-none`:
   - **Done: `hayro-font`.** A `std` feature (default on, as upstream) carries
     `hayro-syntax/std`, `kurbo/std`, `rustc-hash/std`, `siphasher/std`,
     `skrifa/std` and `skrifa/autohint_shaping`, so the default build keeps
     upstream's feature set. Without it: `std::` paths become `alloc::`/`core::`,
     a crate-private prelude supplies `Vec`/`String`/`Box`/`vec!`/`format!`,
     float methods come from `core_maths::CoreFloat`, and `FxHashMap` falls
     back to `BTreeMap`, the same choice as `hayro-syntax`. `core_maths` 0.1.1
     (MIT, over `libm`) is a direct dependency; `skrifa/libm` already brought
     it into the graph. The first version used `kurbo::common::FloatFuncs`,
     but kurbo removes that trait as soon as any crate in the graph enables
     `kurbo/std`, which the still-`std` `hayro` does. Cargo unifies features,
     so `kurbo/libm`, `libm` and `core_maths` also stay active in the `std`
     build.
   - **Done: `hayro-interpret`**, together with optional `moxcms` (step 2). Its
     `std` feature (default on) carries `moxcms`, `hayro-font/std`,
     `hayro-syntax/std`, `kurbo/std`, `rustc-hash/std` and `siphasher/std`.
     The `hayro-font` dependency itself stays at `default-features = false`.
     Without `std`, in addition to the `hayro-font` pattern: the object cache
     is `Rc<RefCell<…>>` instead of `Arc<Mutex<…>>` and drops the `Send + Sync`
     bound, `OnceLock` becomes `OnceCell`, `HashSet` becomes `BTreeSet`, the
     bilevel mask table is a compile-time `static` in both builds instead of a
     `LazyLock`, and a clip-path cache key hashes the path elements' `Debug`
     text, because `BezPath::to_svg` needs `kurbo/std`.
   - **Done: `hayro`**, together with optional `pic-scale` (step 2). Its `std`
     feature (default on) carries `pic-scale`, `hayro-interpret/std`,
     `ab_glyph_rasterizer/std`, `fearless_simd/std`, `kurbo/std`,
     `rustc-hash/std`, `vello_cpu/std` and `vello_cpu/png`, so the default
     build keeps upstream's set plus the `libm` features that the `no_std`
     build needs (`ab_glyph_rasterizer`, `fearless_simd`, `kurbo`,
     `vello_cpu`). Without `std`: `core_maths::CoreFloat` for float methods,
     `FxHashMap` → `BTreeMap` (`GlyphKey` derives `Ord` only there),
     `fearless_simd::Level::baseline()` instead of runtime CPU detection, and a
     box filter instead of `pic-scale` (below). On a soft-float target such as
     `x86_64-unknown-none`, `fearless_simd` also needs
     `--cfg disable_dispatch_sse2 --cfg disable_dispatch_sse4_2
     --cfg disable_dispatch_avx2 --cfg disable_dispatch_avx512` in `RUSTFLAGS`;
     the consumer build sets these, not this fork.
   From this step on, only the normalised `Cargo.toml` carries dependency
   changes: `Cargo.toml.orig` inherits its dependencies from the upstream
   workspace root, which is not vendored.
2. `pic-scale` 0.7.16 (`hayro`) and `moxcms` 0.8.1 (`hayro-interpret`) become
   optional; they are `std`-only and contain much `unsafe`. Safe fallbacks
   (nearest/bilinear image scaling; device colour spaces without ICC) are used
   instead. **This is a rendering difference, not a refactor**: without
   `moxcms`, ICC-based, CMYK and Lab colours are converted by formula instead
   of by profile, so colours differ from upstream Hayro and other viewers.
   **Done for `moxcms`** (with `hayro-interpret` above): `ICCProfile` cannot be
   constructed, so every `ICCBased` space falls back to `/Alternate` or the
   device space with the same number of components; `DeviceCMYK` uses
   `(255 - c) * (255 - k) / 255` per channel; `Lab` goes to XYZ with the
   dictionary's white point, a Bradford adaptation to D65 and the sRGB matrix
   and transfer curve. The `/BlackPoint` is ignored, as upstream does.
   **Done for `pic-scale`** (with `hayro` above): an area-average box filter
   replaces Hermite resampling. Both have non-negative weights, so
   premultiplied colour never exceeds alpha, but resized images differ from
   upstream; no visual comparison has been made yet. An empty source gives a
   cleared target; a length mismatch panics, as upstream's `unwrap` does.
   It is registered for B (scope) and U (user-visible meaning) and must be
   listed as a known limit wherever FR-A04 output is shown.
3. **Done (first fork commit).** `hayro-syntax` is requested without its `std`
   and `unsafe` features (the latter pulls in `zlib-rs`, `memchr` and SIMD
   paths): `["images"]` for `hayro-interpret`, none for `hayro-font`, in both
   `Cargo.toml` and `Cargo.toml.orig`. Effect, by source reading only:
   `hayro-syntax` uses its safe scalar search instead of `memchr`, `miniz_oxide`
   instead of `zlib-rs`, and `Rc`/`BTreeMap` instead of `Arc`/`HashMap`, so
   `PdfData` is no longer `Send + Sync`. A build must confirm that the
   still-`std` `hayro-interpret` does not require those bounds; none has run.
4. The default `embed-fonts` and `embed-cmaps` features stay off.
5. Banded rendering, so a page is rendered in bounded strips, and controlled
   rejection of corrupt or encrypted PDFs; parser isolation and limits stay
   with the PDF process (B's scope on #536).
6. **Done (step 4, B condition C3).** [UNSAFE-INVENTORY.md](UNSAFE-INVENTORY.md)
   is B's inventory of every crate in the linked `no_std` graph, with its
   `unsafe` count, root `forbid(unsafe_code)`, build script and enabled
   features. It replaces the earlier six-crate list: `pic-scale` is optional
   and off, and `simd-adler32` is absent because `miniz_oxide` is built
   without `simd`. `siphasher/std` is enabled upstream and inert:
   `phf_shared` 0.14.0 asks for plain `siphasher = "1.0"`, and `siphasher`
   has no `cfg(feature = "std")` code outside its tests.
   **Fork invariant (`hayro-syntax` 0.10.0):** with its `unsafe` feature off,
   the only `unsafe` block is `CachedPages::new` in `page.rs`, which extends
   the `XRef` borrow to `'static` for a self-referential cache. It is sound
   only while `pages` is declared (and so dropped) before `_xref`, the struct
   keeps its own `Rc` strong count, and `get()` narrows to the self lifetime.
   No fork change and no dependency update may reorder those fields or expose
   `Pages<'static>`; a version bump of `hayro-syntax` needs this re-checked.
   On `x86_64-unknown-none` (soft float), `fearless_simd` 1.3.0 and
   `vello_common`/`vello_cpu` 0.5.0 raise the future-incompatibility lint
   for enabling the `sse` target feature (rust-lang/rust#117938). The
   consumer's `disable_dispatch_*` flags remove every SSE dispatch path, so
   only the scalar fallback is reachable; those flags and the 1.101.0
   toolchain pin are therefore load-bearing.

Upstream security fixes are tracked against the commit above; the fork is
removed once upstream covers these points.

## Render limits

B decided the values (#1064); the `hayro` fork enforces them through a new
`RenderSettings::max_pixels` field. The default is `None`, which is no limit,
as upstream. The consumer sets it to `MAX_PIXELS` = 4096 × 4096 pixels, which
is 64 MiB of RGBA8. Every guarded buffer holds at most 4 bytes per pixel.

| Layer | Site | Check | When it fails |
|---|---|---|---|
| L2, consumer | `render_page`, before `hayro::render` allocates a render context or pixmap | `ceil(scale·w)·ceil(scale·h) ≤ MAX_PIXELS` with `checked_mul` in `u64`; each axis `≤ u16::MAX`, because hayro casts each axis with a saturating `as u16`; a non-finite or negative size is refused | `RenderError::PageTooLarge` |
| L1, `hayro` | `draw_image` (`image.rs`), before the resize, RGBA and alpha buffers | working size `≤ max_pixels` (with the 2-pixel border of a Type3 glyph image), and all images of the render cumulatively `≤ 4 × max_pixels`; the resize visits at most `4 × 4 × max_pixels` source pixels (max of source and target per axis), which bounds a mixed resize with one axis up and the other down | the image is not drawn; `Refusals::images` |
| L1, `hayro` | image with an alpha of another size (`image.rs` `draw_image_with_alpha_mask`) | the image and its alpha are reserved together before either is allocated; a refused pair charges nothing to the cumulative total | fail closed: neither is drawn, never the image without its alpha; `Refusals::images` |
| L1, `hayro` | stencil-pattern mask (`image.rs`) | the RGB copy of the stencil as an image, and the mask pixmap as a sub-pixmap | the stencil is not drawn; counted |
| L1, `hayro` | soft mask (`mask.rs`) | sub-pixmap; the mask's `/G` form must decode (`hayro-interpret` fork keeps an undecodable form as a refused mask instead of dropping it), and so must a `/TR` transfer function other than `/Identity` (Codex P1 r4876819868: applying none could expose what the mask hides); nothing inside the mask may be refused (Codex P1 r4875775940: a half-drawn mask may expose what it hides) | fail closed: the content or transparency group under the mask is not drawn; `Refusals::sub_pixmaps`, `Refusals::undecoded` for a form that did not decode, or the inner refusal (for example `Refusals::images`) for a mask refused because of its content |
| L1, `hayro` | tiling cell (`tiling.rs`) | sub-pixmap | the cell is one transparent pixel, so the pattern paints nothing; counted |
| L1, `hayro-syntax` | page content (`page.rs` `page_stream`), before interpretation | every `/Contents` stream decodes within the filter-output cap, including an unfiltered stream, whose raw data no filter stage checks, so its length is checked before the copy (Codex P2 r4875835815), and the whole page content (all streams of a `/Contents` array with their separators, checked arithmetic) stays within that same 64 MiB cap, because an array may reference one stream many times (J F8, B c7593129496); every element of a `/Contents` array is a stream; a `/Contents` value is a stream or an array (an absent one is an empty page, as upstream) | fail closed per page: nothing of the page's content is drawn, never the remaining streams, because a dropped stream may hold a clip, a `Q` or an opaque overlay (B's decision on Codex P2 r4875561998); `Refusals::contents`, once per render of the page |

- **Sub-pixmap and image budgets.** Each sub-pixmap and each image working buffer must be `≤ max_pixels`, and each of its axes must fit the pixmap's `u16` size (with the Type3 border); an image over either is refused and counted in `Refusals::images`. All sub-pixmaps of one top-level render must fit, cumulatively, `4 × max_pixels` (256 MiB), and so must all image working buffers, in a separate count (B's decision on #1064). The image budget is not capped at the page area: an image larger than the render target, such as a zoomed crop, is drawn when it fits `max_pixels`.
- **Refused soft masks fail closed.** A soft mask can hide or redact content, so content is never drawn without its mask. A draw under a refused mask is skipped; a transparency group under a refused mask is pushed with opacity 0, which keeps the push and pop pairs intact. No full-size mask is allocated for the refusal. U defines the notice the viewer shows for a page with refusals.
- **Image masks fail closed (`hayro-interpret` fork).** An image whose `/SMask` or `/Mask` stream is over the decode budget, or otherwise does not decode, is not drawn; upstream drew it without the mask. An image that only declares `/SMaskInData` without an alpha channel still renders as upstream (PDFJS-19611).
- **Why a counter and not the nesting limits.** hayro-interpret allows 50 nested patterns or Type3 glyphs, so its nesting limits do not bound the total. The count is cumulative rather than live: the vello command list keeps every mask and paint referenced until the final render, so the cumulative total is never below the live total. Child renderers share the top-level `GlobalState`, and with it the count.
- **Tiling cells.** hayro sizes a tiling cell from the visible area, so a cell does not grow past the page.
- **How refusals reach the consumer.** `RenderCache::take_refusals` returns the counts since the last call; `render_page` returns them with the pixmap. Nothing is dropped silently and no refusal panics.
- **Decode budget and filter-output cap (`hayro-syntax` fork).** Every stream filter stage (Flate, LZW, RunLength, ASCII85, ASCIIHex, and each stage of a filter chain) yields at most `MAX_OUTPUT` = 64 MiB and is refused past it; Flate inflates into a buffer that grows only up to the cap, so a small compressed stream cannot allocate more. ASCIIHex reserves its exact output only for input without whitespace and refuses it up front when that is over the cap; input with whitespace grows on demand, so padding reserves nothing (Codex P2 r4876702219). Each image decoder reads its header, checks width × height × channels ≤ 64 MiB in `u64` with `checked_mul`, and fails closed before the decoder allocates: DCT after the header (and after the upstream patch of an oversized header down to the dictionary size; a header without a width or height is refused), JPX after the codestream header (the full size, also when a lower resolution is requested), JBIG2 after the page information segment, and CCITT from `Columns` × rows before allocation; with unknown rows, the CCITT decoders stop at the cap and the image is refused. A refused stream or image is not decoded, so the page renders without it. `hayro-interpret` checks its sample expansion against the same budget before it allocates (width × height × components from the dictionary, one byte per sample; the unpacked `u16` samples may use up to twice that budget), also for raw and Flate images that no codec checked, because packed 1-, 2- and 4-bit samples expand up to eight times and missing data is padded. A Type0 sampled function is checked the same way before it decodes: its sample count in `f32` bytes must fit the budget, because 1-bit samples expand 32 times (Codex P1 r4876819900). The RGB copy of an image is checked separately at three bytes per pixel before it is allocated, because a 1-component image such as a Separation triples in that copy (J F7). An unfiltered image or soft mask is a borrowed view of its raw stream, which no filter stage bounds; before the 8-bit fast paths make their first owned copy, that view is narrowed to the width × height × components samples of the dictionary (checked arithmetic), so a 1×1 image with megabytes of raw data copies one sample, not the stream (Codex P2 r4876043179). Every image, stencil mask, soft-mask form, Form XObject, annotation appearance stream or Type3 glyph procedure that does not decode, over one of these budgets or because its data is invalid, is counted in `Refusals::undecoded` (forms, appearance streams, glyph procedures, shadings and shading patterns through the fork's `Device::refused_form` callback, Codex P2 r4875835841, P1 r4876702201 and P1 r4876908885; inside a soft mask this refuses the mask; stroke and fill colour-space selections with a rejected tint transform also invalidate the mask), so the caller can show that the page is incomplete. A page content stream that does not decode is not dropped from the page alone: the whole page content is refused and counted in `Refusals::contents`.
- **Decoder working memory (J F5, F6).** JBIG2: hayro-jbig2 charges every bitmap it holds (page, regions, symbol and pattern dictionaries) against its own memory budget; the fork sets that budget to `MAX_OUTPUT` for the globals and the page (upstream default: 1 GiB), and an exceeded budget fails the image, also for an immediate region. JPX: hayro-jpeg2000 keeps one `f32` plane per codestream component at the full image size, plus per tile an `f32` coefficient plane, the IDWT output and the IDWT scratch (about a quarter), and its API does not expose the component count. The fork reads width, height and the component count from the SIZ marker of the codestream that is decoded: a bare codestream, or the one `jp2c` box of a JP2 file, with the boxes read as upstream reads them without `strict`. Upstream decodes the last `jp2c` box, so a file with more than one is refused, as is a file with none. Before decoding, 4 bytes × width × height × (components + 3) ≤ `MAX_WORKING` = 4 × `MAX_OUTPUT` (256 MiB) must hold. With the 64 MiB output, a JPX decode holds at most about 320 MiB, under the 512 MiB process quota. A greyscale 4096 × 4096 image fits exactly; RGB fits up to about 4096 × 2730.
- **Open: allocations not yet bounded.** JPX per-tile structures for codestreams with many small tiles, a cumulative decode budget across the images of one page, and the bound on the decoded-image cache.
- **Open: process quota and caches.** The PDF process quota (512 MiB, a backstop) and a bound on caches that live across renders are also open.

A mixed resize shrinks the working buffer only on the axis that needs
downsampling. The final drawing transform supplies magnification. Paired
alpha masks use the same sizing rule. The work limit still charges the
larger of the source and requested resize dimensions on each axis.

For non-default 8-bit decoding and 16-bit samples, the decoder consumes at
most the declared sample count, even when the stream has trailing bytes.
The same bound applies when unpacking colour-key masks. A failure to
decode an active graphics-state transfer function (`/TR` or `/TR2`) in a
luminosity mask invalidates the entire mask. If an explicit image colour
space cannot be resolved, decoding fails before the codec fallback. An
omitted colour space can still be inferred from the image. Stencil-pattern allocation
refusals count once against the image or sub-pixmap budget that rejected
the buffer.
The 64 MiB image limit also applies to the widest full-image intermediate
buffer in a chain of multi-channel DeviceN alternate colour spaces. The
single-channel lookup has a fixed size of 256 entries. These bounds apply
to individual buffers and do not establish a total process memory bound.

## Skipped page content

`notice::render_with_notice` returns the transparent page layer and a
status for the viewer. Composite the layer onto the viewer background
after rendering. For pages with refusals, a nonzero alpha value anywhere
on that layer selects the partial-page notice. A fully transparent layer
selects the whole-page notice, including when a single image or Form
XObject was refused. Pages without refusals need no coverage scan.
Keep the layer and its notice together across repaints so a redraw
requires no rendering or coverage scan. Give each visible page slot
its own `Announcer` and discard it when the slot leaves the view. Host
testing does not establish native screen-reader delivery.

The status line and the announcement use the same text. Notices are in
English by default. Build with `--features locale-nl` for the original
Dutch wording. The choice does not affect rendering or when a page
change triggers an announcement.

## Tests without `std`

Each fork crate's own unit tests also run without `std` (J's FR-A04
condition), from a scratch workspace that copies the three crates and drops
their `[[example]]` and `[dev-dependencies]` sections:
`cargo test --lib -p hayro-interpret --no-default-features` (also with
`--features embed-fonts`), `cargo test --lib -p hayro-font --no-default-features`
and `cargo test --lib -p hayro --no-default-features`. Test modules take the
crate prelude without `std`. Fork tests cover the `Rc<RefCell<…>>` cache
(a closure that re-enters the cache, cached hits and cached misses) and the
`ICCBased` fallback to `/Alternate` and then to `/N`. The `hayro-font` CID
tests need `embed-fonts` and record queries through `std`'s `Mutex`, so they
run only with both `std` and `embed-fonts`.

`hayro-syntax` is tested from a copy without its `[[example]]`. Its upstream
unit tests use `vec!` and `format!` without importing them, so its test build
needs `std`: `cargo test --lib` (default features) and `cargo test --lib
--features unsafe` (the `zlib-rs` inflate path). The library itself is checked
with `cargo clippy --lib --no-default-features --features images -- -D warnings`.
Three upstream tests read PDF fixtures from the upstream repository that the
crates.io archive does not ship; they fail the same way on the pristine crate.
The eleven fork tests (`filter::fork_limit_tests`) put each cap just within and
just past its limit, and count refusals by `decode_fits` and `working_fits` on the
test thread, so a pass shows the budget, not another decode error, refused the
image.

## Notices

Each vendored crate keeps its `LICENSE-APACHE` and `LICENSE-MIT`; all notice
files are kept byte-identical.

- **Always embedded**, independent of the `embed-*` features:
  `hayro-interpret` includes `assets/LAB.icc` (484 bytes, generated with LCMS2)
  and `assets/CGATS001Compat-v2-micro.icc` (8,464 bytes, from
  saucecontrol/Compact-ICC-Profiles) by `include_bytes!` in `src/color/lab.rs`
  and `src/color/device_cmyk.rs`. Their provenance differs:
  - `CGATS001Compat-v2-micro.icc`: CC0-1.0; `assets/CGATS_LICENSE.txt` is
    the CC0-1.0 text and covers this profile only.
  - `LAB.icc`: CC0-1.0 according to the upstream `assets/README.md` only
    (file SHA-256 starting `f68d76f2`); there is no separate licence file.
  Without `moxcms` (fork step 2) these profiles are no longer read. Every fork
  commit message states whether the two ICC assets are still linked into the
  binary (an `include_bytes!` that remains) or removed. Since the
  `hayro-interpret` fork commit, both `include_bytes!` sit behind the `std`
  feature: a build without `std` links neither profile; the default build
  still links both.
- **Only with `embed-fonts`** (off here): the Foxit Type 1 fonts in
  `hayro-font-0.6.0/assets/`, covered by `LICENSE_FOXIT`, the PDFium BSD-3-Clause
  licence verbatim. Its notice is needed only in a build with `embed-fonts`.
- **Only with `embed-cmaps`** (off here): the CMaps of the registry crate
  `hayro-cmap`, covered by its `assets/LICENSE.txt`.

Recording these in `LICENSING.md` and `docs/third-party/` is a lead step before
any build that ships this code.
