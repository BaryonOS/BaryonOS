/*!
A crate for rendering PDF files.

This crate allows you to render pages of a PDF file into bitmaps. It is supposed to be relatively
lightweight, since we do not have any dependencies on the GPU. All the rendering happens on the CPU.

The ultimate goal of this crate is to be a *feature-complete* and *performant* PDF rasterizer.
While there is still work to be done on both fronts, this crate is currently the most comprehensive and feature-complete
implementation of a PDF rasterizer in pure Rust. This claim is supported by the fact that we currently
include over 1500 PDF files in our regression test suite. The majority of those have been scraped
from the `pdf.js` and `PDFBOX` test suites and therefore represent a very large and diverse sample
of PDF files.

There are still some limitations, including lack of support for isolated and knockout
transparency groups as well as a range of smaller features. But you should be able to render the vast majority
of PDF files without too many issues.

## Safety
This crate forbids unsafe code via a crate-level attribute.

## Examples
For usage examples, see the [example](https://github.com/LaurenzV/hayro/tree/main/hayro/examples) in
the GitHub repository.

## Cargo features
This crate has two default features:
- `embed-fonts`: See the description of [`hayro-interpret`](https://docs.rs/hayro-interpret/latest/hayro_interpret/#cargo-features) for more information.
- `embed-cmaps`: See the description of [`hayro-interpret`](https://docs.rs/hayro-interpret/latest/hayro_interpret/#cargo-features) for more information.
- `std` (fork): enabled by default. Without it the crate builds with `core` and `alloc` only:
  `hayro-interpret` runs without `std` (no ICC colour management), images are resized with a
  box filter instead of `pic-scale`, and SIMD uses the baseline level instead of runtime detection.
*/

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

extern crate alloc;

// Fork (no_std): heap items that the std prelude would otherwise provide.
#[allow(unused_imports)]
mod prelude {
    pub(crate) use alloc::boxed::Box;
    pub(crate) use alloc::vec::Vec;
    pub(crate) use alloc::{format, vec};
    #[cfg(not(feature = "std"))]
    pub(crate) use core_maths::CoreFloat;
}

use prelude::*;

// Fork (no_std): the same choice as hayro-syntax, a BTreeMap without std (keys must be Ord).
#[cfg(feature = "std")]
pub(crate) use rustc_hash::FxHashMap;
#[cfg(not(feature = "std"))]
pub(crate) type FxHashMap<K, V> = alloc::collections::BTreeMap<K, V>;

use fearless_simd::Level;
use glyph_cache::GlyphCache;
use hayro_interpret::Device;
use hayro_interpret::FillRule;
use hayro_interpret::InterpreterCache;
use hayro_interpret::InterpreterSettings;
use hayro_interpret::font::{GlyphRun, HintingCache};
use hayro_interpret::hayro_syntax::Pdf;
use hayro_interpret::hayro_syntax::page::Page;
use hayro_interpret::util::{RectExt, TransformExt};
use hayro_interpret::{BlendMode, Context, DrawMode, DrawProps, ImageDrawProps, SoftMask};
use hayro_interpret::{ClipPath, interpret_page};
use kurbo::{Affine, BezPath, Rect};
#[cfg(not(feature = "std"))]
use image::Scaler;
#[cfg(feature = "std")]
use pic_scale::Scaler;
use core::cell::{Cell, RefCell};
use core::num::NonZeroU64;
use core::ops::RangeInclusive;
use alloc::rc::Rc;

pub use hayro_interpret;
pub use hayro_interpret::hayro_syntax;
pub use kurbo;
pub use vello_cpu;

use vello_cpu::color::palette::css::{TRANSPARENT, WHITE};
use vello_cpu::color::{AlphaColor, Srgb};
use vello_cpu::peniko::{Compose, Fill, Mix};
use vello_cpu::{Mask, Pixmap, RenderContext, peniko};

mod clip;
mod glyph;
mod glyph_cache;
mod image;
mod mask;
mod paint;
mod path;
mod tiling;

type OutlineCache = FxHashMap<(u128, u32), Option<Rc<BezPath>>>;

pub(crate) struct GlobalState {
    level: Level,
    outline_cache: Rc<RefCell<OutlineCache>>,
    glyph_cache: Rc<RefCell<GlyphCache>>,
    hinting_cache: HintingCache,
    scaler: Scaler,
    force_image_interpolation: bool,
    aliasing_threshold: Option<u8>,
    hinting: bool,
    glyph_caching: bool,
    // Fork (limits): pixel budget of one image buffer, and of all of them in this render.
    image_pixel_max: Option<u64>,
    image_pixel_cap: Option<u64>,
    image_pixels: Cell<u64>,
    // Fork (limits): pixel budget of one sub-pixmap, and of all of them in this render.
    sub_pixel_max: Option<u64>,
    sub_pixel_cap: Option<u64>,
    sub_pixels: Cell<u64>,
    refusals: Rc<Cell<Refusals>>,
}

impl GlobalState {
    pub(crate) fn new(cache: &RenderCache<'_>, settings: &RenderSettings) -> Self {
        let max = settings.max_pixels.map(NonZeroU64::get);
        Self {
            #[cfg(feature = "std")]
            level: Level::new(),
            // Fork (no_std): no runtime CPU detection without std; a caller-supplied level is a
            // later step.
            #[cfg(not(feature = "std"))]
            level: Level::baseline(),
            outline_cache: cache.outline_cache.clone(),
            glyph_cache: cache.glyph_cache.clone(),
            hinting_cache: cache.hinting_cache.clone(),
            #[cfg(feature = "std")]
            scaler: Scaler::new(image::RESAMPLING_FUNCTION),
            #[cfg(not(feature = "std"))]
            scaler: Scaler,
            force_image_interpolation: settings.force_image_interpolation,
            aliasing_threshold: settings.aliasing_threshold,
            hinting: settings.hinting,
            glyph_caching: settings.glyph_caching,
            image_pixel_max: max,
            image_pixel_cap: max.map(|m| m.saturating_mul(BUDGET_FACTOR)),
            image_pixels: Cell::new(0),
            sub_pixel_max: max,
            sub_pixel_cap: max.map(|m| m.saturating_mul(BUDGET_FACTOR)),
            sub_pixels: Cell::new(0),
            refusals: cache.refusals.clone(),
        }
    }

    /// Fork (limits): reserve an image buffer of `width`×`height` pixels. Each one must fit
    /// `max_pixels`, and all of them together, counted cumulatively over the render, must
    /// fit `BUDGET_FACTOR` times it. The cap is not the page area: an image larger than the
    /// render target (a zoomed crop) is legitimate. A refusal is counted; the caller then
    /// skips the image.
    /// Fork (limits): whether resizing `src` to `dst` stays within the resize work bound;
    /// an image over it is counted in `Refusals::images`.
    pub(crate) fn resize_fits(&self, (sw, sh): (u32, u32), (dw, dh): (u32, u32)) -> bool {
        let Some(cap) = self.image_pixel_cap else {
            return true;
        };
        let visits = u64::from(sw.max(dw)) * u64::from(sh.max(dh));
        let fits = visits <= cap.saturating_mul(RESIZE_FACTOR);
        if !fits {
            self.count(|r| r.images += 1);
        }
        fits
    }

    pub(crate) fn image_fits(&self, width: u32, height: u32) -> bool {
        let (Some(max), Some(cap)) = (self.image_pixel_max, self.image_pixel_cap) else {
            return true;
        };
        // u32 × u32 cannot overflow u64.
        let pixels = u64::from(width) * u64::from(height);
        match self.image_pixels.get().checked_add(pixels) {
            Some(total) if pixels <= max && total <= cap => {
                self.image_pixels.set(total);
                true
            }
            _ => {
                self.count(|r| r.images += 1);
                false
            }
        }
    }

    /// Fork (limits): reserve a sub-pixmap (soft mask, tiling cell, stencil-pattern mask).
    /// Each one must fit the per-buffer budget, and all of them together, counted
    /// cumulatively over the render, must fit `BUDGET_FACTOR` times it. Cumulative is
    /// never below the live total, because the vello command list keeps every mask and
    /// paint referenced until the final render. A refusal is counted.
    pub(crate) fn reserve_sub_pixmap(&self, width: u16, height: u16) -> bool {
        let (Some(max), Some(cap)) = (self.sub_pixel_max, self.sub_pixel_cap) else {
            return true;
        };
        let pixels = u64::from(width) * u64::from(height);
        match self.sub_pixels.get().checked_add(pixels) {
            Some(total) if pixels <= max && total <= cap => {
                self.sub_pixels.set(total);
                true
            }
            _ => {
                self.count(|r| r.sub_pixmaps += 1);
                false
            }
        }
    }

    fn count(&self, f: impl FnOnce(&mut Refusals)) {
        let mut r = self.refusals.get();
        f(&mut r);
        self.refusals.set(r);
    }
}

/// Fork (limits): the image total and the sub-pixmap total of one render are each at most
/// this many times `max_pixels`.
const BUDGET_FACTOR: u64 = 4;

/// Fork (limits): one image resize visits at most this many times the image total of
/// source pixels (with the 4096² default: 2^28). The no_std box resize visits
/// max(source, target) width × max(source, target) height pixels, which a mixed resize
/// (one axis up, the other down) turns into a CPU bomb with a small output.
const RESIZE_FACTOR: u64 = 4;

/// Fork (limits): what a render skipped because of [`RenderSettings::max_pixels`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Refusals {
    /// Images whose working buffer was over the budget, alone or with the images drawn
    /// before it in the same render, whose axis does not fit the pixmap, or whose resize
    /// is over the work bound; they are not drawn.
    pub images: u32,
    /// Soft masks, tiling cells and stencil-pattern masks over the budget. Content under a
    /// refused soft mask is not drawn (fail closed: a mask may hide content), a refused
    /// tiling cell paints nothing, and a refused stencil pattern is not drawn.
    pub sub_pixmaps: u32,
    /// Images, stencil masks, soft-mask forms, Form XObjects, annotation appearance
    /// streams and Type3 glyph procedures that did not decode, so nothing was drawn for
    /// them or under them: over the decode budget (the image, its mask stream or its RGB
    /// copy, the mask form or its `/TR` transfer function, the form, the appearance stream,
    /// the glyph procedure, or a shading or shading pattern), or invalid data. A soft mask with any refusal inside it
    /// is refused as a whole (content under it is not drawn); that inner refusal is the
    /// one counted.
    pub undecoded: u32,
    /// Pages whose content was refused: a `/Contents` stream over the decode budget or
    /// with invalid data, a `/Contents` array whose streams together exceed that budget,
    /// or a `/Contents` entry that is not a stream. Nothing of that
    /// page's content is drawn (fail closed: a missing stream may drop a clip or an
    /// overlay); counted once per render of the page.
    pub contents: u32,
}

pub(crate) struct Renderer<'a> {
    global: &'a GlobalState,
    pub(crate) ctx: &'a mut RenderContext,
    pub(crate) inside_pattern: bool,
    // Fork (limits): `None` caches a refused soft mask.
    pub(crate) soft_mask_cache: FxHashMap<u128, Option<Mask>>,
    pub(crate) in_type3_glyph: bool,
}

impl<'r> Renderer<'r> {
    pub(crate) fn new(ctx: &'r mut RenderContext, global: &'r GlobalState) -> Self {
        Self {
            global,
            ctx,
            inside_pattern: false,
            soft_mask_cache: FxHashMap::default(),
            in_type3_glyph: false,
        }
    }

    fn misses_target(&self, bbox: Rect) -> bool {
        let target = Rect::new(0.0, 0.0, self.ctx.width() as f64, self.ctx.height() as f64);
        !bbox.overlaps(target)
    }

    fn child_context(&self, width: u16, height: u16) -> RenderContext {
        let mut ctx =
            RenderContext::new_with(width, height, derive_settings(self.ctx.render_settings()));
        ctx.set_aliasing_threshold(self.global.aliasing_threshold);
        ctx
    }

    fn apply_draw_props(&mut self, props: &DrawProps<'_>) {
        self.ctx.set_transform(props.transform);
        self.apply_soft_mask(props.soft_mask.as_ref());
        self.ctx
            .set_blend_mode(convert_blend_mode(props.blend_mode));
    }

    fn apply_image_props(&mut self, props: &ImageDrawProps<'_>) {
        self.ctx.set_transform(props.transform);
        self.apply_soft_mask(props.soft_mask.as_ref());
        self.ctx
            .set_blend_mode(convert_blend_mode(props.blend_mode));
    }
}

impl<'a, 'r> Device<'a> for Renderer<'r> {
    fn refused_form(&mut self) {
        self.global.count(|r| r.undecoded += 1);
    }

    fn draw_image(&mut self, image: hayro_interpret::Image<'a, '_>, props: ImageDrawProps<'a>) {
        if self.soft_mask_refused(props.soft_mask.as_ref()) {
            return;
        }
        Self::draw_pdf_image(self, image, props);
    }

    fn push_clip_path(&mut self, clip_path: &ClipPath) {
        Self::push_clip_path(self, clip_path);
    }

    fn push_clip_rect(&mut self, rect: &Rect) {
        Self::push_clip_rect(self, rect);
    }

    fn push_transparency_group(
        &mut self,
        opacity: f32,
        mask: Option<SoftMask<'a>>,
        blend_mode: BlendMode,
        _: bool,
        _: bool,
    ) {
        Self::push_transparency_group(self, opacity, mask, blend_mode);
    }

    fn pop_clip(&mut self) {
        Self::pop_clip(self);
    }

    fn pop_transparency_group(&mut self) {
        Self::pop_transparency_group(self);
    }

    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, draw_mode: &DrawMode) {
        if self.soft_mask_refused(props.soft_mask.as_ref()) {
            return;
        }
        Self::draw_path(self, path, props, draw_mode);
    }

    fn draw_rect(&mut self, rect: &Rect, props: DrawProps<'a>, draw_mode: &DrawMode) {
        if self.soft_mask_refused(props.soft_mask.as_ref()) {
            return;
        }
        Self::draw_rect(self, rect, props, draw_mode);
    }

    fn draw_glyph_run(
        &mut self,
        glyph_run: &GlyphRun<'_, 'a>,
        props: DrawProps<'a>,
        draw_mode: &DrawMode,
    ) {
        if self.soft_mask_refused(props.soft_mask.as_ref()) {
            return;
        }
        Self::draw_glyph_run(self, glyph_run, props, draw_mode);
    }
}

/// A cache shared across renders of pages from the same PDF.
// TODO: Allow clearing the cache.
#[derive(Default)]
pub struct RenderCache<'a> {
    pub(crate) interpreter_cache: InterpreterCache<'a>,
    pub(crate) outline_cache: Rc<RefCell<OutlineCache>>,
    pub(crate) glyph_cache: Rc<RefCell<GlyphCache>>,
    pub(crate) hinting_cache: HintingCache,
    pub(crate) refusals: Rc<Cell<Refusals>>,
}

impl<'a> RenderCache<'a> {
    /// Fork (limits): return the refusals counted since the last call and reset them.
    pub fn take_refusals(&self) -> Refusals {
        self.refusals.take()
    }

    /// Create a new render cache.
    pub fn new() -> Self {
        Self {
            interpreter_cache: InterpreterCache::new(),
            outline_cache: Rc::new(RefCell::new(FxHashMap::default())),
            glyph_cache: Rc::new(RefCell::new(GlyphCache::default())),
            hinting_cache: HintingCache::new(),
            refusals: Rc::new(Cell::new(Refusals::default())),
        }
    }
}

/// Settings for rendering a page.
#[derive(Clone, Copy)]
pub struct RenderSettings {
    /// Whether all images should forcibly be rendered with bilinear interpolation.
    pub force_image_interpolation: bool,
    /// Coverage threshold above which pixels are painted, or `None` for anti-aliasing.
    pub aliasing_threshold: Option<u8>,
    /// Whether text should be hinted.
    pub hinting: bool,
    /// Whether rasterized glyphs should be cached and reused.
    pub glyph_caching: bool,
    /// Fork (limits): the most pixels one image buffer or sub-pixmap may have, or `None`
    /// (the default) for no limit, as upstream. Every guarded buffer holds at most 4 bytes
    /// per pixel (RGBA8), so a budget of `n` pixels bounds each buffer at `4·n` bytes. All
    /// image buffers of one render together, and separately all its sub-pixmaps, must fit
    /// 4 times this budget; the page area is not a cap. Over-budget items are skipped and
    /// counted; see [`RenderCache::take_refusals`]. The page pixmap itself is the caller's
    /// to bound before calling [`render`].
    pub max_pixels: Option<NonZeroU64>,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            force_image_interpolation: false,
            aliasing_threshold: None,
            hinting: true,
            glyph_caching: true,
            max_pixels: None,
        }
    }
}

/// Settings for the output pixmap.
#[derive(Clone, Copy)]
pub struct PixmapSettings {
    /// Horizontal scale factor.
    pub x_scale: f32,
    /// Vertical scale factor.
    pub y_scale: f32,
    /// Background color.
    pub bg_color: AlphaColor<Srgb>,
}

impl Default for PixmapSettings {
    fn default() -> Self {
        Self {
            x_scale: 1.0,
            y_scale: 1.0,
            bg_color: TRANSPARENT,
        }
    }
}

/// Render a page to a pixmap with the given settings.
pub fn render<'a>(
    page: &'a Page<'a>,
    cache: &RenderCache<'a>,
    interpreter_settings: &InterpreterSettings,
    render_settings: &RenderSettings,
    pixmap_settings: &PixmapSettings,
) -> Pixmap {
    let (width, height) = page.render_dimensions();
    let mut ctx = RenderContext::new(
        (width * pixmap_settings.x_scale) as u16,
        (height * pixmap_settings.y_scale) as u16,
    );
    let transform = Affine::scale_non_uniform(
        pixmap_settings.x_scale as f64,
        pixmap_settings.y_scale as f64,
    ) * page.initial_transform(true).to_kurbo();
    render_into(
        page,
        cache,
        interpreter_settings,
        render_settings,
        &mut ctx,
        transform,
    );
    ctx.flush();

    let mut pixmap = Pixmap::new(ctx.width(), ctx.height());
    ctx.render_with(
        &mut pixmap,
        &mut vello_cpu::Resources::default(),
        vello_cpu::RasterizerSettings {
            target_init: vello_cpu::TargetInit::Clear(pixmap_settings.bg_color),
            ..Default::default()
        },
    );
    pixmap
}

/// Render a page into the given [`RenderContext`] with the given transform.
pub fn render_into<'a>(
    page: &'a Page<'a>,
    cache: &RenderCache<'a>,
    interpreter_settings: &InterpreterSettings,
    render_settings: &RenderSettings,
    ctx: &mut RenderContext,
    transform: Affine,
) {
    let target = Rect::new(0.0, 0.0, ctx.width() as f64, ctx.height() as f64);
    let mut state = Context::new(
        transform,
        target,
        &cache.interpreter_cache,
        page.xref(),
        interpreter_settings.clone(),
    );
    ctx.take_current_state();
    ctx.reset_mask();
    ctx.reset_filter_effect();
    ctx.set_aliasing_threshold(render_settings.aliasing_threshold);

    let global = GlobalState::new(cache, render_settings);
    let mut device = Renderer::new(ctx, &global);
    let crop_box = page.intersected_crop_box().to_kurbo();
    let [a, b, c, d, _, _] = transform.as_coeffs();
    let axis_aligned = (b == 0.0 && c == 0.0) || (a == 0.0 && d == 0.0);
    let mapped_crop_box = transform
        .transform_rect_bbox(crop_box)
        .inflate(1.0 / 256.0, 1.0 / 256.0);
    let clip_crop_box = !axis_aligned || !mapped_crop_box.contains_rect(target);

    if clip_crop_box {
        device.ctx.set_transform(transform);
        device.ctx.push_clip_rect(&crop_box);
    }

    // Fork (limits): a refused page content draws nothing and is counted once.
    if page.contents_refused() {
        global.count(|r| r.contents += 1);
    }
    interpret_page(page, &mut state, &mut device);

    if clip_crop_box {
        device.pop_clip();
    }
}

#[doc(hidden)]
pub fn render_pdf(
    pdf: &Pdf,
    scale: f32,
    settings: InterpreterSettings,
    render_settings: &RenderSettings,
    range: Option<RangeInclusive<usize>>,
) -> Option<Vec<Pixmap>> {
    let cache = RenderCache::new();
    let rendered = pdf
        .pages()
        .iter()
        .enumerate()
        .flat_map(|(idx, page)| {
            if range.clone().is_some_and(|range| !range.contains(&idx)) {
                return None;
            }

            let pixmap = render(
                page,
                &cache,
                &settings,
                render_settings,
                &PixmapSettings {
                    x_scale: scale,
                    y_scale: scale,
                    bg_color: WHITE,
                },
            );

            Some(pixmap)
        })
        .collect();

    Some(rendered)
}

pub(crate) fn derive_settings(settings: &vello_cpu::RenderSettings) -> vello_cpu::RenderSettings {
    vello_cpu::RenderSettings {
        num_threads: 0,
        ..*settings
    }
}

fn convert_fill_rule(fill_rule: FillRule) -> Fill {
    match fill_rule {
        FillRule::NonZero => Fill::NonZero,
        FillRule::EvenOdd => Fill::EvenOdd,
    }
}

fn convert_blend_mode(blend_mode: BlendMode) -> peniko::BlendMode {
    let mix = match blend_mode {
        BlendMode::Normal => Mix::Normal,
        BlendMode::Multiply => Mix::Multiply,
        BlendMode::Screen => Mix::Screen,
        BlendMode::Overlay => Mix::Overlay,
        BlendMode::Darken => Mix::Darken,
        BlendMode::Lighten => Mix::Lighten,
        BlendMode::ColorDodge => Mix::ColorDodge,
        BlendMode::ColorBurn => Mix::ColorBurn,
        BlendMode::HardLight => Mix::HardLight,
        BlendMode::SoftLight => Mix::SoftLight,
        BlendMode::Difference => Mix::Difference,
        BlendMode::Exclusion => Mix::Exclusion,
        BlendMode::Hue => Mix::Hue,
        BlendMode::Saturation => Mix::Saturation,
        BlendMode::Color => Mix::Color,
        BlendMode::Luminosity => Mix::Luminosity,
    };

    peniko::BlendMode::new(mix, Compose::SrcOver)
}

// Fork (limits): each budgeted path, with dimensions just within and far over the budget.
#[cfg(test)]
mod fork_limit_tests {
    #[cfg(not(feature = "std"))]
    #[allow(unused_imports)]
    use crate::prelude::*;
    use super::{GlobalState, PixmapSettings, Refusals, RenderCache, RenderSettings, render};
    use alloc::string::String;
    use core::num::NonZeroU64;
    use hayro_interpret::InterpreterSettings;
    use hayro_interpret::hayro_syntax::Pdf;

    /// A one-page 10×10 PDF; `objects` are (number, body) pairs from object 5 on.
    fn pdf(resources: &str, content: &str, objects: &[(u32, Vec<u8>)]) -> Pdf {
        let mut data = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Resources << {resources} >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n",
            content.len()
        )
        .into_bytes();
        for (num, body) in objects {
            data.extend(format!("{num} 0 obj\n").as_bytes());
            data.extend(body);
            data.extend(b"\nendobj\n");
        }
        data.extend(b"trailer\n<< /Root 1 0 R >>\n%%EOF\n");
        Pdf::new(data).unwrap()
    }

    fn stream(dict: &str, body: &[u8]) -> Vec<u8> {
        let mut s = format!("<< {dict} /Length {} >>\nstream\n", body.len()).into_bytes();
        s.extend(body);
        s.extend(b"\nendstream");
        s
    }

    fn refusals(pdf: &Pdf, max_pixels: u64) -> Refusals {
        rendered(pdf, max_pixels).1
    }

    fn rendered(pdf: &Pdf, max_pixels: u64) -> (vello_cpu::Pixmap, Refusals) {
        let pages = pdf.pages();
        let page = &pages[0];
        let cache = RenderCache::new();
        let settings = RenderSettings {
            max_pixels: NonZeroU64::new(max_pixels),
            ..Default::default()
        };
        let pixmap = render(
            page,
            &cache,
            &InterpreterSettings::default(),
            &settings,
            &PixmapSettings::default(),
        );
        assert_eq!((pixmap.width(), pixmap.height()), (10, 10));
        let refusals = cache.take_refusals();
        (pixmap, refusals)
    }

    /// The centre pixel of a 10×10 render.
    fn centre(pdf: &Pdf, max_pixels: u64) -> ([u8; 4], Refusals) {
        let (pixmap, refusals) = rendered(pdf, max_pixels);
        let p = pixmap.sample(5, 5);
        ([p.r, p.g, p.b, p.a], refusals)
    }

    fn gray_image(side: u32) -> Vec<u8> {
        stream(
            &format!(
                "/Type /XObject /Subtype /Image /Width {side} /Height {side} \
                 /ColorSpace /DeviceGray /BitsPerComponent 8"
            ),
            &vec![0; (side * side) as usize],
        )
    }

    #[test]
    fn an_image_larger_than_the_page_is_bounded_by_max_pixels_only() {
        let doc = |side: u32| {
            pdf(
                "/XObject << /Im0 5 0 R >>",
                &format!("q {side} 0 0 {side} 0 0 cm /Im0 Do Q"),
                &[(5, gray_image(side))],
            )
        };
        // 11×11 at scale 1 on a 10×10 page: larger than the page, but not capped at it.
        assert_eq!(refusals(&doc(11), 121), Refusals::default());
        assert_eq!(refusals(&doc(11), 120).images, 1);
        // Without a budget (0 gives `None`) nothing is refused, as upstream.
        assert_eq!(refusals(&doc(11), 0), Refusals::default());
    }

    #[test]
    fn an_image_is_never_drawn_without_its_alpha() {
        // A 5×5 black image with a 10×10 opaque soft mask: the sizes differ, so hayro draws
        // the image and then its alpha. At scale 2 the image works at 5×5, the alpha at 10×10.
        let alpha = stream(
            "/Type /XObject /Subtype /Image /Width 10 /Height 10 \
             /ColorSpace /DeviceGray /BitsPerComponent 8",
            &vec![0xff; 100],
        );
        let image = stream(
            "/Type /XObject /Subtype /Image /Width 5 /Height 5 \
             /ColorSpace /DeviceGray /BitsPerComponent 8 /SMask 6 0 R",
            &vec![0; 25],
        );
        let doc = pdf(
            "/XObject << /Im0 5 0 R >>",
            "q 10 0 0 10 0 0 cm /Im0 Do Q",
            &[(5, image), (6, alpha)],
        );
        let (blank, _) = centre(&pdf("", "", &[]), 0);
        let (drawn, ok) = centre(&doc, 100);
        assert_eq!(ok, Refusals::default());
        assert_ne!(drawn, blank);
        // The image (25 pixels) fits, its alpha (100 pixels) does not: neither is drawn.
        let (skipped, refused) = centre(&doc, 99);
        assert!(refused.images >= 1);
        assert_eq!(skipped, blank);
    }

    #[test]
    fn images_share_one_cumulative_total_per_render() {
        let images = 5;
        let mut objects = vec![];
        let mut xobjects = String::new();
        let mut content = String::new();
        for i in 0..images {
            objects.push((10 + i, gray_image(10)));
            xobjects.push_str(&format!("/Im{i} {} 0 R ", 10 + i));
            content.push_str(&format!("q 10 0 0 10 0 0 cm /Im{i} Do Q "));
        }
        let doc = pdf(&format!("/XObject << {xobjects}>>"), &content, &objects);
        // Each image is 10×10 = 100 pixels; the total of one render is 4 × max_pixels.
        assert_eq!(refusals(&doc, 100).images, 1);
        assert_eq!(refusals(&doc, 125).images, 0);
    }

    #[test]
    fn a_refused_image_and_alpha_pair_charges_nothing() {
        // A 10×10 image (100 pixels, fits) whose 11×11 alpha (121) does not, drawn at scale
        // 2 so neither is downscaled, then four plain 10×10 images: exactly the 4 × 100
        // cumulative total if the refused pair returned its image reservation.
        let alpha = stream(
            "/Type /XObject /Subtype /Image /Width 11 /Height 11 \
             /ColorSpace /DeviceGray /BitsPerComponent 8",
            &vec![0xff; 121],
        );
        let image = stream(
            "/Type /XObject /Subtype /Image /Width 10 /Height 10 \
             /ColorSpace /DeviceGray /BitsPerComponent 8 /SMask 6 0 R",
            &vec![0; 100],
        );
        let mut objects = vec![(5, image), (6, alpha)];
        let mut xobjects = String::from("/Im0 5 0 R ");
        let mut content = String::from("q 20 0 0 20 0 0 cm /Im0 Do Q ");
        for i in 1..=4 {
            objects.push((10 + i, gray_image(10)));
            xobjects.push_str(&format!("/Im{i} {} 0 R ", 10 + i));
            content.push_str(&format!("q 10 0 0 10 0 0 cm /Im{i} Do Q "));
        }
        let doc = pdf(&format!("/XObject << {xobjects}>>"), &content, &objects);
        assert_eq!(refusals(&doc, 100).images, 1, "only the alpha is refused");
    }

    fn masked(content: &str, extra: &[(u32, Vec<u8>)]) -> Pdf {
        let mut objects = vec![
            (
                10,
                b"<< /Type /ExtGState /SMask << /S /Alpha /G 11 0 R >> >>".to_vec(),
            ),
            (
                11,
                stream(
                    "/Type /XObject /Subtype /Form /BBox [0 0 10 10] /Group << /S /Transparency >>",
                    b"0 0 10 10 re f",
                ),
            ),
        ];
        objects.extend_from_slice(extra);
        pdf(
            "/ExtGState << /G0 10 0 R >> /XObject << /Fm0 12 0 R >>",
            content,
            &objects,
        )
    }

    #[test]
    fn content_under_a_refused_soft_mask_is_not_drawn() {
        let doc = masked("/G0 gs 1 0 0 rg 0 0 10 10 re f", &[]);
        let (blank, none) = centre(&pdf("", "", &[]), 0);
        assert_eq!(none, Refusals::default());
        // The mask (10×10 = 100 pixels) fits: the red fill shows through it.
        let (drawn, ok) = centre(&doc, 100);
        assert_eq!(ok, Refusals::default());
        assert_ne!(drawn, blank);
        // The mask is refused: fail closed, the fill is not drawn unmasked.
        let (skipped, refused) = centre(&doc, 99);
        assert_eq!(refused.sub_pixmaps, 1);
        assert_eq!(skipped, blank);
    }

    #[test]
    fn a_group_under_a_refused_soft_mask_is_not_drawn() {
        let form = (
            12,
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 10 10] /Group << /S /Transparency >>",
                b"1 0 0 rg 0 0 10 10 re f",
            ),
        );
        let doc = masked("/G0 gs /Fm0 Do", &[form]);
        let (blank, _) = centre(&pdf("", "", &[]), 0);
        let (drawn, ok) = centre(&doc, 100);
        assert_eq!(ok, Refusals::default());
        assert_ne!(drawn, blank);
        let (skipped, refused) = centre(&doc, 99);
        assert!(refused.sub_pixmaps >= 1);
        assert_eq!(skipped, blank);
    }

    #[test]
    fn a_soft_mask_with_a_refused_image_inside_is_refused() {
        // Codex P1: a white luminosity mask covered by a black 11×11 image. At max_pixels
        // 100 the mask (10×10) fits but the image (121) does not; the half-drawn white mask
        // would show the red fill that the image hides, so the whole mask is refused.
        let doc = |cover: &str| {
            pdf(
                "/ExtGState << /G0 10 0 R >>",
                "/G0 gs 1 0 0 rg 0 0 10 10 re f",
                &[
                    (
                        10,
                        b"<< /Type /ExtGState /SMask << /S /Luminosity /G 11 0 R >> >>".to_vec(),
                    ),
                    (
                        11,
                        stream(
                            "/Type /XObject /Subtype /Form /BBox [0 0 10 10] \
                             /Group << /S /Transparency /CS /DeviceGray >> \
                             /Resources << /XObject << /Im0 12 0 R >> >>",
                            format!("1 g 0 0 10 10 re f {cover}").as_bytes(),
                        ),
                    ),
                    (12, gray_image(11)),
                ],
            )
        };
        let (blank, _) = centre(&pdf("", "", &[]), 0);
        // The white mask alone shows the fill.
        let (drawn, ok) = centre(&doc(""), 100);
        assert_eq!(ok, Refusals::default());
        assert_ne!(drawn, blank);
        // Without a budget the black image hides the fill.
        let cover = "q 11 0 0 11 0 0 cm /Im0 Do Q";
        assert_eq!(centre(&doc(cover), 0), (blank, Refusals::default()));
        let (skipped, refused) = centre(&doc(cover), 100);
        assert_eq!(
            refused,
            Refusals {
                images: 1,
                ..Refusals::default()
            }
        );
        assert_eq!(skipped, blank);
    }

    fn tiling(step: &str, fill: &str) -> Pdf {
        pdf(
            "/Pattern << /P0 5 0 R >>",
            &format!("/Pattern cs /P0 scn 0 0 {fill} {fill} re f"),
            &[(
                5,
                stream(
                    &format!(
                        "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 \
                         /BBox [0 0 {step} {step}] /XStep {step} /YStep {step} /Resources << >>"
                    ),
                    format!("0 0 {step} {step} re f").as_bytes(),
                ),
            )],
        )
    }

    #[test]
    fn a_tiling_cell_over_the_budget_paints_nothing_and_is_counted() {
        // hayro sizes the cell from the visible area, so here it is 10×10 = 100 pixels.
        assert_eq!(refusals(&tiling("10", "10"), 100), Refusals::default());
        assert_eq!(refusals(&tiling("10", "10"), 99).sub_pixmaps, 1);
        // An absurd step and fill area still give a cell clipped to the page; no panic.
        assert_eq!(refusals(&tiling("1000000000", "10000000000"), 99).sub_pixmaps, 1);
    }

    #[test]
    fn soft_masks_share_one_cumulative_total_per_render() {
        let masks = 5;
        let mut objects = vec![];
        let mut gs = String::new();
        let mut content = String::new();
        for i in 0..masks {
            objects.push((
                10 + i,
                format!("<< /Type /ExtGState /SMask << /S /Alpha /G {} 0 R >> >>", 20 + i)
                    .into_bytes(),
            ));
            objects.push((
                20 + i,
                stream(
                    "/Type /XObject /Subtype /Form /BBox [0 0 10 10] /Group << /S /Transparency >>",
                    format!("0 0 {} 10 re f", 1 + i).as_bytes(),
                ),
            ));
            gs.push_str(&format!("/G{i} {} 0 R ", 10 + i));
            content.push_str(&format!("/G{i} gs 0 0 10 10 re f "));
        }
        let doc = pdf(&format!("/ExtGState << {gs}>>"), &content, &objects);
        // Each mask is 10×10 = 100 pixels; the total of one render is 4 × 100.
        assert_eq!(refusals(&doc, 100).sub_pixmaps, 1);
        assert_eq!(refusals(&doc, 125).sub_pixmaps, 0);
    }

    #[test]
    fn the_counter_refuses_on_overflow_instead_of_wrapping() {
        let cache = RenderCache::new();
        let settings = RenderSettings {
            max_pixels: NonZeroU64::new(u64::MAX),
            ..Default::default()
        };
        let global = GlobalState::new(&cache, &settings);
        global.sub_pixels.set(u64::MAX - 1);
        assert!(!global.reserve_sub_pixmap(2, 1));
        assert!(global.image_fits(u32::MAX, u32::MAX));
        assert_eq!(cache.take_refusals().sub_pixmaps, 1);
        assert_eq!(cache.take_refusals(), Refusals::default());
    }

    /// A one-page 10×10 PDF with the given `/Contents` value (none if empty); objects
    /// from 4 on.
    fn page_with_contents(contents: &str, objects: &[(u32, Vec<u8>)]) -> Pdf {
        let contents = if contents.is_empty() {
            String::new()
        } else {
            format!("/Contents {contents}")
        };
        let mut data = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] {contents} >>\nendobj\n"
        )
        .into_bytes();
        for (num, body) in objects {
            data.extend(format!("{num} 0 obj\n").as_bytes());
            data.extend(body);
            data.extend(b"\nendobj\n");
        }
        data.extend(b"trailer\n<< /Root 1 0 R >>\n%%EOF\n");
        Pdf::new(data).unwrap()
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const NOTHING: [u8; 4] = [0, 0, 0, 0];

    /// A content stream that fills the page red.
    fn red_fill() -> Vec<u8> {
        stream("", b"1 0 0 rg 0 0 10 10 re f")
    }

    /// A RunLength content stream that fills the page red and then decodes to one byte
    /// past the 64 MiB filter cap with spaces, so the whole stream is refused.
    fn red_fill_over_the_cap() -> Vec<u8> {
        red_fill_over_the_cap_as("")
    }

    /// [`red_fill_over_the_cap`] with `dict` in front of its filter, e.g. a form's.
    fn red_fill_over_the_cap_as(dict: &str) -> Vec<u8> {
        over_the_cap_as(dict, b"1 0 0 rg 0 0 10 10 re f ")
    }

    /// A RunLength stream with `dict` that decodes to `ops` (at most 128 bytes) followed by
    /// spaces up to one byte past the 64 MiB filter cap.
    fn over_the_cap_as(dict: &str, ops: &[u8]) -> Vec<u8> {
        let mut data = vec![(ops.len() - 1) as u8];
        data.extend(ops);
        // Each [129, b' '] pair repeats a space 128 times; the ops push the total over.
        data.extend([129, b' '].repeat(64 * 1024 * 1024 / 128));
        data.push(128);
        stream(&format!("{dict} /Filter /RunLengthDecode"), &data)
    }

    fn contents_refused() -> Refusals {
        Refusals {
            contents: 1,
            ..Refusals::default()
        }
    }

    #[test]
    fn a_content_stream_over_the_decode_cap_draws_nothing_and_is_counted() {
        let doc = page_with_contents("4 0 R", &[(4, red_fill_over_the_cap())]);
        assert_eq!(centre(&doc, 0), (NOTHING, contents_refused()));
        // The same page within the cap draws, refusing nothing.
        let ok = page_with_contents("4 0 R", &[(4, red_fill())]);
        assert_eq!(centre(&ok, 0), (RED, Refusals::default()));
    }

    #[test]
    fn one_refused_stream_in_a_contents_array_refuses_the_whole_page() {
        // First, middle and last: the valid streams around it are not drawn either.
        for contents in [
            "[4 0 R 5 0 R 6 0 R]",
            "[5 0 R 4 0 R 6 0 R]",
            "[5 0 R 6 0 R 4 0 R]",
        ] {
            let doc = page_with_contents(
                contents,
                &[
                    (4, red_fill_over_the_cap()),
                    (5, red_fill()),
                    (6, red_fill()),
                ],
            );
            assert_eq!(centre(&doc, 0), (NOTHING, contents_refused()), "{contents}");
        }
    }

    #[test]
    fn a_contents_array_over_the_cap_in_total_refuses_the_whole_page() {
        // J's F8: one stream that decodes to 32 MiB, referenced three times, passes the
        // per-stream cap but not the cap on the whole page content.
        let mut data = [129, b' '].repeat(32 * 1024 * 1024 / 128);
        data.push(128);
        let doc = page_with_contents(
            "[4 0 R 4 0 R 4 0 R 5 0 R]",
            &[
                (4, stream("/Filter /RunLengthDecode", &data)),
                (5, red_fill()),
            ],
        );
        assert_eq!(centre(&doc, 0), (NOTHING, contents_refused()));
    }

    #[test]
    fn a_contents_array_element_that_is_not_a_stream_refuses_the_whole_page() {
        for contents in ["[4 0 R 7]", "[4 0 R 9 0 R]", "[4 0 R 5 0 R]"] {
            // 9 0 R does not exist; 5 0 R is a dictionary, not a stream.
            let doc = page_with_contents(
                contents,
                &[(4, red_fill()), (5, b"<< /Type /Foo >>".to_vec())],
            );
            assert_eq!(centre(&doc, 0), (NOTHING, contents_refused()), "{contents}");
        }
    }

    #[test]
    fn an_unfiltered_content_stream_over_the_cap_refuses_the_page() {
        // Codex P2: with no filter no filter stage runs, so the page checks the length.
        let unfiltered = |len: usize| {
            let mut body = b"1 0 0 rg 0 0 10 10 re f".to_vec();
            body.resize(len, b' ');
            page_with_contents("4 0 R", &[(4, stream("", &body))])
        };
        let cap = 64 * 1024 * 1024;
        assert_eq!(centre(&unfiltered(cap + 1), 0), (NOTHING, contents_refused()));
        assert_eq!(centre(&unfiltered(cap), 0), (RED, Refusals::default()));
    }

    const FORM: &str = "/Type /XObject /Subtype /Form /BBox [0 0 10 10]";

    fn undecoded() -> Refusals {
        Refusals {
            undecoded: 1,
            ..Refusals::default()
        }
    }

    #[test]
    fn a_form_over_the_decode_cap_is_counted_as_undecoded() {
        // Codex P2: a form that does not decode draws nothing and is counted.
        let doc = |form| pdf("/XObject << /Fm0 5 0 R >>", "/Fm0 Do", &[(5, form)]);
        assert_eq!(
            centre(&doc(stream(FORM, b"1 0 0 rg 0 0 10 10 re f")), 0),
            (RED, Refusals::default())
        );
        assert_eq!(
            centre(&doc(red_fill_over_the_cap_as(FORM)), 0),
            (NOTHING, undecoded())
        );
    }

    #[test]
    fn an_annotation_appearance_over_the_decode_cap_is_counted_as_undecoded() {
        let doc = |appearance| {
            page_with_contents(
                "4 0 R /Annots [5 0 R]",
                &[
                    (4, stream("", b"")),
                    (
                        5,
                        b"<< /Type /Annot /Subtype /Square /Rect [0 0 10 10] /AP << /N 6 0 R >> >>"
                            .to_vec(),
                    ),
                    (6, appearance),
                ],
            )
        };
        assert_eq!(
            centre(&doc(stream(FORM, b"1 0 0 rg 0 0 10 10 re f")), 0),
            (RED, Refusals::default())
        );
        assert_eq!(
            centre(&doc(red_fill_over_the_cap_as(FORM)), 0),
            (NOTHING, undecoded())
        );
    }

    /// A Type3 font whose one glyph `a` (procedure `proc`, object 6) fills its 10×10 cell.
    fn type3_font(proc: Vec<u8>) -> [(u32, Vec<u8>); 2] {
        [
            (
                5,
                b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 100 100] \
                  /FontMatrix [0.1 0 0 0.1 0 0] /CharProcs << /a 6 0 R >> \
                  /Encoding << /Type /Encoding /Differences [97 /a] >> \
                  /FirstChar 97 /LastChar 97 /Widths [100] >>"
                    .to_vec(),
            ),
            (6, proc),
        ]
    }

    /// A shape glyph that fills its cell; [`red_fill_over_the_cap_as`] for the refused one.
    fn glyph() -> Vec<u8> {
        stream("", b"100 0 0 0 100 100 d1 0 0 100 100 re f")
    }

    #[test]
    fn a_type3_glyph_over_the_decode_cap_is_counted_as_undecoded() {
        // Codex P1 r4876702201: a glyph procedure that does not decode was dropped silently.
        let doc = |proc| {
            pdf(
                "/Font << /F0 5 0 R >>",
                "1 0 0 rg BT /F0 1 Tf (a) Tj ET",
                &type3_font(proc),
            )
        };
        assert_eq!(centre(&doc(glyph()), 0), (RED, Refusals::default()));
        assert_eq!(
            centre(&doc(red_fill_over_the_cap_as("")), 0),
            (NOTHING, undecoded())
        );
    }

    #[test]
    fn a_soft_mask_with_an_undecodable_type3_glyph_inside_is_refused() {
        // Codex P1 r4876702201: a white luminosity mask covered by a black Type3 glyph. If
        // the glyph were dropped silently, the half-drawn white mask would show the red
        // fill that the glyph hides; the refusal now refuses the whole mask.
        let doc = |proc| {
            let [font, proc] = type3_font(proc);
            pdf(
                "/ExtGState << /G0 10 0 R >>",
                "/G0 gs 1 0 0 rg 0 0 10 10 re f",
                &[
                    font,
                    proc,
                    (
                        10,
                        b"<< /Type /ExtGState /SMask << /S /Luminosity /G 11 0 R >> >>".to_vec(),
                    ),
                    (
                        11,
                        stream(
                            "/Type /XObject /Subtype /Form /BBox [0 0 10 10] \
                             /Group << /S /Transparency /CS /DeviceGray >> \
                             /Resources << /Font << /F0 5 0 R >> >>",
                            b"1 g 0 0 10 10 re f 0 g BT /F0 1 Tf (a) Tj ET",
                        ),
                    ),
                ],
            )
        };
        let (blank, _) = centre(&pdf("", "", &[]), 0);
        // The black glyph hides the fill.
        assert_eq!(centre(&doc(glyph()), 0), (blank, Refusals::default()));
        assert_eq!(
            centre(&doc(red_fill_over_the_cap_as("")), 0),
            (blank, undecoded())
        );
    }

    const TR_FN: &str = "/FunctionType 4 /Domain [0 1] /Range [0 1]";

    /// A red fill under an opaque alpha mask with transfer function `tr` (object 12).
    fn alpha_mask_with_transfer(tr: &str, function: Option<Vec<u8>>) -> Pdf {
        let mut objects = vec![
            (
                10,
                format!("<< /Type /ExtGState /SMask << /S /Alpha /G 11 0 R /TR {tr} >> >>")
                    .into_bytes(),
            ),
            (
                11,
                stream(
                    "/Type /XObject /Subtype /Form /BBox [0 0 10 10] /Group << /S /Transparency >>",
                    b"0 0 10 10 re f",
                ),
            ),
        ];
        objects.extend(function.map(|f| (12, f)));
        pdf(
            "/ExtGState << /G0 10 0 R >>",
            "/G0 gs 1 0 0 rg 0 0 10 10 re f",
            &objects,
        )
    }

    #[test]
    fn a_soft_mask_whose_transfer_function_does_not_decode_is_refused() {
        // Codex P1 r4876819868: `{ pop 0 }` makes the opaque mask transparent. A rejected
        // transfer function was treated as absent, which exposed the fill.
        let (blank, _) = centre(&pdf("", "", &[]), 0);
        assert_eq!(
            centre(&alpha_mask_with_transfer("/Identity", None), 0),
            (RED, Refusals::default())
        );
        let hides = stream(TR_FN, b"{ pop 0 }");
        assert_eq!(
            centre(&alpha_mask_with_transfer("12 0 R", Some(hides)), 0),
            (blank, Refusals::default())
        );
        let refused = over_the_cap_as(TR_FN, b"{ pop 0 } ");
        assert_eq!(
            centre(&alpha_mask_with_transfer("12 0 R", Some(refused)), 0),
            (blank, undecoded())
        );
    }

    /// A red fill under a luminosity mask that paints white and then darkens itself with
    /// `draw`, an axial shading (as `sh` or as a pattern) whose Type0 function has `samples`.
    fn mask_darkened_by_shading(draw: &str, samples: &[u8]) -> Pdf {
        let shading = "<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 10 0] \
                       /Function 12 0 R >>";
        let function = format!(
            "/FunctionType 0 /Domain [0 1] /Range [0 1] /BitsPerSample 8 /Size [{}]",
            samples.len()
        );
        pdf(
            "/ExtGState << /G0 10 0 R >>",
            "/G0 gs 1 0 0 rg 0 0 10 10 re f",
            &[
                (
                    10,
                    b"<< /Type /ExtGState /SMask << /S /Luminosity /G 11 0 R >> >>".to_vec(),
                ),
                (
                    11,
                    stream(
                        &format!(
                            "/Type /XObject /Subtype /Form /BBox [0 0 10 10] \
                             /Group << /S /Transparency /CS /DeviceGray >> \
                             /Resources << /Shading << /Sh0 {shading} >> \
                             /Pattern << /P0 << /PatternType 2 /Shading {shading} >> >> >>"
                        ),
                        format!("1 g 0 0 10 10 re f {draw}").as_bytes(),
                    ),
                ),
                (12, stream(&function, samples)),
            ],
        )
    }

    #[test]
    fn a_soft_mask_with_a_refused_shading_inside_is_refused() {
        // Codex P1 r4876908885 (B c7595773608): a shading whose function is over the sample
        // budget was skipped silently, so the half-drawn white mask showed the red fill
        // that the black shading hides. 16 MiB + 1 samples are over the f32 budget.
        let (blank, _) = centre(&pdf("", "", &[]), 0);
        let over = vec![0_u8; 16 * 1024 * 1024 + 1];
        for draw in ["/Sh0 sh", "/Pattern cs /P0 scn 0 0 10 10 re f"] {
            assert_eq!(
                centre(&mask_darkened_by_shading(draw, &[0, 0]), 0),
                (blank, Refusals::default()),
                "{draw}"
            );
            assert_eq!(
                centre(&mask_darkened_by_shading(draw, &over), 0),
                (blank, undecoded()),
                "{draw}"
            );
        }
    }

    #[test]
    fn a_valid_multi_stream_page_and_a_page_without_contents_are_unchanged() {
        let doc = page_with_contents(
            "[4 0 R 5 0 R]",
            &[
                (4, stream("", b"1 0 0 rg")),
                (5, stream("", b"0 0 10 10 re f")),
            ],
        );
        assert_eq!(centre(&doc, 0), (RED, Refusals::default()));
        // An absent /Contents is an empty page, as upstream: nothing refused.
        let empty = page_with_contents("", &[]);
        assert_eq!(rendered(&empty, 0).1, Refusals::default());
    }
}
