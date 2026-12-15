//! FR-A04 consumer of the vendored Hayro fork.
//!
//! This crate fixes the dependency graph (`Cargo.lock`), proves that the fork
//! builds without `std`, and bounds what one page render may allocate (B's
//! limit decision on #1064). The PDF process boundary follows in a later step.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub use hayro;

pub mod notice;

use core::num::NonZeroU64;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::page::Page;
use hayro::vello_cpu::Pixmap;
use hayro::{PixmapSettings, Refusals, RenderCache, RenderSettings, render};

/// Pixel budget of the page pixmap and of every image buffer or sub-pixmap:
/// 4096×4096 pixels, 64 MiB of RGBA8.
pub const MAX_PIXELS: u64 = 4096 * 4096;

/// Why a page was not rendered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderError {
    /// The page pixmap would exceed [`MAX_PIXELS`], or an axis would not fit
    /// hayro's 16-bit pixmap size, or the size is not a finite number.
    PageTooLarge,
}

/// `ceil(len·scale)` pixels of one axis, or `None` when that is not finite,
/// is negative or does not fit `u64` (a float-to-integer `as` cast saturates).
fn axis_pixels(len: f32, scale: f32) -> Option<u64> {
    let x = len * scale;
    if !(x.is_finite() && x >= 0.0 && x < u64::MAX as f32) {
        return None;
    }
    // `ceil` without std: `as` truncates an in-range value exactly.
    let truncated = x as u64;
    Some(if (truncated as f32) < x {
        truncated + 1
    } else {
        truncated
    })
}

/// Pixels of the page pixmap at the given scale, `None` on overflow or on a
/// size that is not a finite, non-negative number.
pub fn page_pixels(width: f32, height: f32, x_scale: f32, y_scale: f32) -> Option<u64> {
    axis_pixels(width, x_scale)?.checked_mul(axis_pixels(height, y_scale)?)
}

/// Render one page within the budget. The page size is checked before hayro
/// allocates its render context or pixmap; images and sub-pixmaps inside the
/// page are bounded by hayro's `max_pixels` and returned as [`Refusals`].
pub fn render_page<'a>(
    page: &'a Page<'a>,
    cache: &RenderCache<'a>,
    interpreter: &InterpreterSettings,
    pixmap: &PixmapSettings,
) -> Result<(Pixmap, Refusals), RenderError> {
    let (width, height) = page.render_dimensions();
    let fits_u16 =
        |len: f32, scale: f32| axis_pixels(len, scale).is_some_and(|px| px <= u64::from(u16::MAX));
    // hayro casts each axis with a saturating `as u16`; a wider page would be cut off silently.
    if !fits_u16(width, pixmap.x_scale) || !fits_u16(height, pixmap.y_scale) {
        return Err(RenderError::PageTooLarge);
    }
    match page_pixels(width, height, pixmap.x_scale, pixmap.y_scale) {
        Some(pixels) if pixels <= MAX_PIXELS => {}
        _ => return Err(RenderError::PageTooLarge),
    }
    let settings = RenderSettings {
        max_pixels: NonZeroU64::new(MAX_PIXELS),
        ..Default::default()
    };
    let rendered = render(page, cache, interpreter, &settings, pixmap);
    Ok((rendered, cache.take_refusals()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hayro::hayro_syntax::Pdf;

    fn page_of(width: u32, height: u32) -> Pdf {
        let data = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] >>\nendobj\n\
trailer\n<< /Root 1 0 R >>\n%%EOF\n"
        );
        Pdf::new(data.into_bytes()).unwrap()
    }

    fn render_at(pdf: &Pdf, scale: f32) -> Result<(u16, u16), RenderError> {
        let pages = pdf.pages();
        let cache = RenderCache::new();
        let settings = PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            ..Default::default()
        };
        render_page(
            &pages[0],
            &cache,
            &InterpreterSettings::default(),
            &settings,
        )
        .map(|(pixmap, refusals)| {
            assert_eq!(refusals, Refusals::default());
            (pixmap.width(), pixmap.height())
        })
    }

    #[test]
    fn page_pixels_refuses_overflow_and_non_finite_sizes() {
        assert_eq!(page_pixels(10.2, 10.0, 1.0, 1.0), Some(110));
        assert_eq!(page_pixels(f32::MAX, f32::MAX, 1.0, 1.0), None);
        assert_eq!(page_pixels(4.0e9, 4.0e9, 2.0, 2.0), None);
        assert_eq!(page_pixels(f32::NAN, 1.0, 1.0, 1.0), None);
        assert_eq!(page_pixels(1.0, 1.0, f32::INFINITY, 1.0), None);
        assert_eq!(page_pixels(-1.0, 1.0, 1.0, 1.0), None);
    }

    #[test]
    fn a_page_at_the_budget_renders_and_one_pixel_more_is_refused() {
        assert_eq!(render_at(&page_of(4096, 4096), 1.0), Ok((4096, 4096)));
        assert_eq!(
            render_at(&page_of(4097, 4096), 1.0),
            Err(RenderError::PageTooLarge)
        );
    }

    #[test]
    fn an_absurd_scale_is_refused_before_any_allocation() {
        assert_eq!(
            render_at(&page_of(100, 100), 1.0e9),
            Err(RenderError::PageTooLarge)
        );
        assert_eq!(
            render_at(&page_of(100, 100), f32::NAN),
            Err(RenderError::PageTooLarge)
        );
        assert_eq!(
            render_at(&page_of(100, 100), -1.0),
            Err(RenderError::PageTooLarge)
        );
    }

    #[test]
    fn an_axis_beyond_u16_is_refused_even_within_the_pixel_budget() {
        // 70000 × 70 = 4.9 million pixels is within the budget, but hayro would
        // saturate the width to 65535 and cut off the rest of the page.
        assert_eq!(
            render_at(&page_of(1000, 1), 70.0),
            Err(RenderError::PageTooLarge)
        );
        assert_eq!(render_at(&page_of(1000, 1), 65.0), Ok((65000, 65)));
    }
}
