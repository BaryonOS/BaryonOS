//! Logical display scale for the window session.
//!
//! The scale is a preference, independent of the physical resolution: a
//! 1920×1080 framebuffer does not by itself mean 200%. The framebuffer only
//! decides whether the preferred scale fits; otherwise the session falls back
//! to 100%.

/// Smallest logical desktop the compositor lays out (`Scene` refuses less).
pub const MIN_LOGICAL: (u32, u32) = (800, 500);

/// The preferred scale when the framebuffer still holds the minimum logical
/// desktop at that scale, otherwise 1. Only 1 and 2 are laid out today.
pub const fn display_scale(width: u32, height: u32, preferred: u64) -> u64 {
    if preferred == 2 && width / 2 >= MIN_LOGICAL.0 && height / 2 >= MIN_LOGICAL.1 {
        2
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::display_scale;

    #[test]
    fn preference_decides_and_the_framebuffer_only_limits() {
        for (width, height, preferred, scale) in [
            (1920, 1080, 2, 2),
            (1600, 1000, 2, 2),
            (1920, 1080, 1, 1),
            (1599, 1080, 2, 1),
            (1920, 999, 2, 1),
            (1280, 720, 2, 1),
            (800, 600, 2, 1),
            (1920, 1080, 3, 1),
            (1920, 1080, 0, 1),
            (0, 0, 2, 1),
        ] {
            assert_eq!(
                display_scale(width, height, preferred),
                scale,
                "{width}x{height} at {preferred}"
            );
        }
    }
}
