//! Display scale for the window session, derived from the live framebuffer.

/// Smallest logical desktop the compositor lays out (`Scene` refuses less).
pub const MIN_LOGICAL: (u32, u32) = (800, 500);

/// Return 2 when the framebuffer still holds the minimum logical desktop at
/// 200%, otherwise 1. 1920×1080 gives 2; 1280×720 and 1024×768 give 1.
pub const fn display_scale(width: u32, height: u32) -> u64 {
    if width / 2 >= MIN_LOGICAL.0 && height / 2 >= MIN_LOGICAL.1 {
        2
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::display_scale;

    #[test]
    fn scale_follows_the_logical_floor() {
        for (width, height, scale) in [
            (1920, 1080, 2),
            (1600, 1000, 2),
            (1599, 1080, 1),
            (1920, 999, 1),
            (1280, 720, 1),
            (1024, 768, 1),
            (800, 600, 1),
            (0, 0, 1),
        ] {
            assert_eq!(display_scale(width, height), scale, "{width}x{height}");
        }
    }
}
