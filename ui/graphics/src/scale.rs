//! Physical pixels for one logical pixel: the scale of the display times the text size.
//!
//! Layouts are in logical pixels and everything in them grows with the letters, so a
//! layout that holds its text at 100 percent holds it at every step in a larger window.
use crate::{Font, Size, Weight};
use core::ops::{Div, Mul};

/// The text sizes a person can choose, in percent.
pub const TEXT_STEPS: [u16; 4] = [100, 125, 150, 200];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scale {
    display: u32,
    /// Quarters of a physical pixel for one logical pixel: whole, as every step is.
    quarters: u32,
}
/// A display at 100 percent text size.
impl From<u32> for Scale {
    fn from(display: u32) -> Self {
        Self::new(display.clamp(1, 2), 100)
    }
}
impl Scale {
    fn new(display: u32, percent: u16) -> Self {
        Self {
            display,
            quarters: display * u32::from(percent) / 25,
        }
    }
    /// The largest text size up to `percent` with which `size` physical pixels still hold
    /// the `least` logical ones. `None` when even 100 percent does not, or for a display
    /// that is not at 1 or 2.
    pub fn fitting(
        display: u32,
        percent: u16,
        size: (u32, u32),
        least: (u32, u32),
    ) -> Option<Self> {
        if !matches!(display, 1 | 2) {
            return None;
        }
        let holds = |scale: Self| size.0 / scale >= least.0 && size.1 / scale >= least.1;
        let mut steps = TEXT_STEPS.into_iter().rev();
        steps
            .by_ref()
            .filter(|&step| step <= percent.max(100))
            .map(|percent| Self::new(display, percent))
            .find(|&scale| holds(scale))
    }
    pub const fn display(self) -> u32 {
        self.display
    }
    pub const fn percent(self) -> u16 {
        (self.quarters * 25 / self.display) as u16
    }
    pub fn font(self, size: Size, weight: Weight) -> Font {
        self.font_at(size, weight, 100)
    }
    /// The same font for a text with its own size, in percent of the page around it.
    pub fn font_at(self, size: Size, weight: Weight, percent: u16) -> Font {
        let percent = u32::from(self.percent()) * u32::from(percent) / 100;
        Font::new(size, weight, self.display == 2).percent(percent as u16)
    }
    /// How many logical pixels cover this many physical ones.
    pub const fn cover(self, physical: u32) -> u32 {
        (physical as u64 * 4).div_ceil(self.quarters as u64) as u32
    }
    /// A logical length that starts at `at`, so that neighbours meet without a gap.
    pub fn span(self, at: u32, length: u32) -> u32 {
        (at + length) * self - at * self
    }
}
// Only for `u32`: with one number type a bare `8 * scale` needs no annotation.
/// To physical pixels, rounded to the nearest.
impl Mul<Scale> for u32 {
    type Output = u32;
    fn mul(self, scale: Scale) -> u32 {
        (self * scale.quarters + 2) / 4
    }
}
impl Mul<u32> for Scale {
    type Output = u32;
    fn mul(self, length: u32) -> u32 {
        length * self
    }
}
/// To the logical pixel that holds this physical one.
impl Div<Scale> for u32 {
    type Output = u32;
    fn div(self, scale: Scale) -> u32 {
        // The last edge rounded to this pixel or earlier has x * quarters <= 4p + 1.
        ((u64::from(self) * 4 + 1) / u64::from(scale.quarters)) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_scales_are_exact_and_steps_round_to_the_nearest_pixel() {
        assert_eq!(Scale::from(0).display(), 1);
        assert_eq!(Scale::from(u32::MAX).display(), 2);
        for length in [0, 1, 7, 44, 1919] {
            assert_eq!(length * Scale::from(1), length);
            assert_eq!(length * Scale::from(2), 2 * length);
            assert_eq!((2 * length + 1) / Scale::from(2), length);
        }
        let scale = Scale::fitting(1, 125, (400, 300), (320, 240)).unwrap();
        assert_eq!((scale.percent(), 10 * scale), (125, 13));
        // A text of 100 percent on a page of 150 is as large as the page.
        let body = Font::new(Size::Body, Weight::Regular, false).percent(150);
        let large = Scale::new(1, 150).font_at(Size::Body, Weight::Regular, 100);
        assert_eq!(large.em(), body.em());
        for at in 0..200 {
            assert_eq!(
                scale.span(at, 9) + scale.span(at + 9, 4),
                scale.span(at, 13)
            );
            // A logical length never covers less than the physical one it came from.
            assert!(scale.cover(at) * scale >= at);
        }
    }
    #[test]
    fn every_painted_pixel_belongs_to_the_logical_pixel_that_drew_it() {
        for display in [1, 2] {
            for step in TEXT_STEPS {
                let scale = Scale::new(display, step);
                for at in 0..1920 {
                    for pixel in at * scale..(at + 1) * scale {
                        assert_eq!(pixel / scale, at, "{display}x, {step}%, pixel {pixel}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_window_that_is_too_small_gets_the_largest_step_that_fits() {
        let step = |percent, size| Scale::fitting(1, percent, size, (320, 240)).map(Scale::percent);
        assert_eq!(step(200, (640, 480)), Some(200));
        assert_eq!(step(200, (639, 480)), Some(150));
        assert_eq!(step(200, (800, 418)), Some(150));
        assert_eq!(step(125, (1280, 720)), Some(125));
        // An unknown size counts as the step below it, and never as less than 100.
        assert_eq!(step(149, (1280, 720)), Some(125));
        assert_eq!(step(0, (1280, 720)), Some(100));
        assert_eq!(step(100, (319, 240)), None);
        assert_eq!(Scale::fitting(3, 100, (1920, 1080), (320, 240)), None);
        let double = Scale::fitting(2, 200, (1280, 960), (320, 240)).unwrap();
        assert_eq!((double.percent(), 10 * double), (200, 40));
    }
}
