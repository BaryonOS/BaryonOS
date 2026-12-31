# Transitive `unsafe` and build-script inventory (FR-A04, B condition C3)

The linked graph was checked against `Cargo.lock` SHA-256 prefix
`19fe1f4fa9ce6390` (zune-jpeg 0.5.19) with
`cargo +1.101.0 tree --locked -e normal,no-proc-macro --target x86_64-unknown-none`
from this directory. The [original inventory](https://github.com/BaryonOS/BaryonOS/pull/1064#issuecomment-7584855680)
covers unchanged sources. The table omits the Cargo feature label `default`.
Recheck the graph after every change to locked versions or features.

Notes for the inventory:
- **`phf_shared` 0.14.0** adds one unsafe expression in `single_byte_impl!`. It reads a shared slice of `u8`, `i8` or `bool` as bytes for hashing. The element count is unchanged and each element occupies one initialised byte. The borrow stays read-only for the call to `Hasher::write`. See the Rust Reference on [primitive layouts](https://doc.rust-lang.org/reference/type-layout.html#primitive-data-layout) and [Boolean representation](https://doc.rust-lang.org/reference/types/boolean.html#representation). Recheck the element types on update.
- **`etagere`** has nine unsafe declarations in `src/ffi.rs`. Its `ffi` feature is disabled in this graph. Both Vello crates still forbid unsafe code at the crate root. None of these three crates has a build script.
- **`hayro-syntax`** (PDF parser, untrusted input): the 12 tokens are mostly `cfg(feature = "unsafe")` text. With `unsafe` off there is **one** `unsafe` block: `page.rs` `CachedPages::new` transmutes the `XRef` borrow to `'static`. It is a self-referential cache. `Pages<'static>` borrows from an `Arc<XRef>` (`std::sync::Arc` with `std`; without `std`, `alloc::rc::Rc` aliased as `Arc`) owned by the same struct; field order drops `pages` before `_xref`; the struct's strong count makes `get_mut` impossible; `get()` narrows to the self lifetime. B judges it sound. A fork change that reorders those fields or exposes `Pages<'static>` breaks it, so the inventory records it as a fork invariant.
  Forked in 3dda49d60: only `src/filter/*` changed, no `unsafe` added (B, #1064 c7587697961). `page.rs` changed in 906bd7cff (Codex P2, page content fails closed per page): only the `Page::page_streams` field type and `page_stream`/`contents_refused`/`page_streams`; the `CachedPages` struct and impl are byte-identical to upstream, with the one `unsafe`, the field order unchanged and `Pages<'static>` not exposed (B, #1064 c7593129496). For Codex P2 r4875835815 (B decision c7593450930), only the `convert_single` closure in `Page::page_streams` changed again: it refuses data longer than `MAX_OUTPUT` before `into_owned`; `CachedPages` is still byte-identical to upstream (B, #1064 c7593737265). A further fork change to `page.rs` needs a new B check.
- **Test-only `unsafe` in this crate**: `tests/image_limits.rs` installs a counting `#[global_allocator]` that forwards every call to `System` (SAFETY comments on each block); it is compiled only into that integration test, and the library keeps `#![forbid(unsafe_code)]` (B, #1064 c7588261069).
- **`zune-jpeg` 0.5.19** has 218 tokens, against 79 in 0.5.15. The files for AVX2 and NEON hold most of them; the features `x86`, `neon` and `portable_simd` that compile those files are off in this graph.
- **Untrusted-data decoders with `unsafe`**: `zune-jpeg` (JPEG), `yoke`/`stable_deref_trait` (zero-copy font tables through `read-fonts`/`skrifa`), and `smallvec` with `union`. Containment stays the PDF process boundary and limits (B scope on #536), plus fuzzing before acceptance.
- **Build scripts, none with network**: `libm` (emits cfgs only), `num-traits` (autocfg probe), `thiserror` (runs `rustc --version`; on 1.100.0 it does not emit `feature="std"`), and, host only, `proc-macro2` and `quote` (`rustc --version`). Host-only build crates: `syn` 2 and 3, `proc-macro2`, `quote`, `unicode-ident`, `synstructure`, `autocfg`, `fastrand`, `phf_generator`, and the derive/macro crates of bytemuck, fearless_simd, phf, thiserror, yoke and zerofrom.
- Counts are `unsafe` tokens in `src/` with `//` comments and tests removed, a triage measure rather than a soundness count. "yes" in the forbid column means the crate root carries `#![forbid(unsafe_code)]`.

| Crate | Version | Source | Root `forbid(unsafe_code)` | `unsafe` tokens (src, excl. comments/tests) | build.rs | Enabled features |
|---|---|---|---|---|---|---|
| `ab_glyph_rasterizer` | 0.1.10 | crates.io | no | 5 | no | libm |
| `adler2` | 2.0.1 | crates.io | yes | 0 | no | – |
| `arrayvec` | 0.7.9 | crates.io | no | 55 | no | – |
| `bitflags` | 2.13.2 | crates.io | no | 2 | no | – |
| `bytemuck` | 1.25.2 | crates.io | no | 332 | no | bytemuck_derive, derive, extern_crate_alloc, min_const_generics |
| `color` | 0.3.3 | crates.io | no | 26 | no | bytemuck, libm |
| `core_maths` | 0.1.1 | crates.io | no | 0 | no | – |
| `etagere` | 0.3.1 | crates.io | no | 9 | no | – |
| `euclid` | 0.22.14 | crates.io | no | 44 | no | – |
| `fearless_simd` | 1.3.0 | crates.io | no | 112 | no | libm |
| `foldhash` | 0.2.0 | crates.io | no | 10 | no | – |
| `font-types` | 0.12.7 | crates.io | no | 4 | no | bytemuck |
| `guillotiere` | 0.7.0 | crates.io | no | 0 | no | – |
| `hashbrown` | 0.17.2 | crates.io | no | 453 | no | default-hasher |
| `hayro` | 0.10.0 | fork (path) | yes | 0 | no | – |
| `hayro-ccitt` | 0.6.0 | crates.io | yes | 0 | no | – |
| `hayro-cmap` | 0.1.2 | crates.io | yes | 0 | no | – |
| `hayro-font` | 0.6.0 | fork (path) | yes | 0 | no | – |
| `hayro-interpret` | 0.10.0 | fork (path) | yes | 0 | no | – |
| `hayro-jbig2` | 0.5.0 | crates.io | yes | 0 | no | – |
| `hayro-jpeg2000` | 0.6.0 | crates.io | yes | 0 | no | – |
| `hayro-postscript` | 0.2.0 | crates.io | yes | 0 | no | – |
| `hayro-syntax` | 0.10.0 | fork (path) | no | 12 | no | images |
| `kurbo` | 0.13.1 | crates.io | no | 0 | no | libm |
| `libm` | 0.2.16 | crates.io | no | 56 | yes | arch |
| `linebender_resource_handle` | 0.1.1 | crates.io | no | 0 | no | – |
| `log` | 0.4.35 | crates.io | no | 6 | no | – |
| `miniz_oxide` | 0.8.9 | crates.io | yes | 0 | no | with-alloc |
| `num-traits` | 0.2.19 | crates.io | no | 1 | yes | – |
| `once_cell` | 1.21.4 | crates.io | no | 47 | no | alloc, race |
| `peniko` | 0.6.1 | crates.io | no | 37 | no | bytemuck, libm |
| `phf` | 0.14.0 | crates.io | no | 0 | no | macros, phf_macros |
| `phf_shared` | 0.14.0 | crates.io | no | 1 | no | – |
| `polycool` | 0.4.0 | crates.io | no | 0 | no | libm |
| `read-fonts` | 0.47.0 | crates.io | yes | 0 | no | agl, libm, type1 |
| `rustc-hash` | 2.1.4 | crates.io | no | 0 | no | – |
| `siphasher` | 1.0.5 | crates.io | no | 12 | no | std |
| `skrifa` | 0.50.0 | crates.io | yes | 0 | no | agl, libm, type1 |
| `smallvec` | 1.16.6 | crates.io | no | 80 | no | const_generics, const_new, union |
| `stable_deref_trait` | 1.2.1 | crates.io | no | 28 | no | alloc |
| `thiserror` | 2.0.21 | crates.io | no | 0 | yes | – |
| `vello_common` | 0.5.0 | crates.io | yes | 0 | no | libm |
| `vello_cpu` | 0.5.0 | crates.io | yes | 0 | no | libm, u8_pipeline |
| `yoke` | 0.8.4 | crates.io | no | 90 | no | alloc, derive, zerofrom |
| `zerofrom` | 0.1.8 | crates.io | no | 0 | no | alloc, derive |
| `zune-core` | 0.5.6 | crates.io | yes | 0 | no | – |
| `zune-jpeg` | 0.5.19 | crates.io | no | 218 | no | – |
