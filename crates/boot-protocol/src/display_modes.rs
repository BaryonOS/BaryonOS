//! Display-mode preferences shared by the stable and the legacy SMP wire
//! builds; they choose a firmware mode and are not part of either wire layout.

/// Owner-approved display modes (16 Dec 2026), best first. The first entry of
/// each list is the mode the profile always used, so a display that offers it
/// gets the same mode as before; one that lacks it boots in a smaller mode
/// instead of failing. Larger modes need tested kernel buffers first.
pub const DESKTOP_MODES: [(u32, u32); 2] = [(1280, 720), (800, 600)];
/// The adaptive product image (net and apps profiles; owner decision of
/// 16 Dec 2026, #1209 slice 1): the best mode the display offers, 1920x1080
/// first. The mode does not set the scale: the session keeps its preferred
/// scale and clamps it to what the framebuffer holds (#1243).
pub const PRODUCT_MODES: [(u32, u32); 3] = [(1920, 1080), (1280, 720), (800, 600)];
// shortcut: the hidpi probe requires scale 2, which only 1920x1080 holds
// (#1243 clamps smaller modes to scale 1); add 1280x720 and 800x600 once the
// probe accepts the scale the live framebuffer allows.
pub const HIDPI_MODES: [(u32, u32); 1] = [(1920, 1080)];

/// Rank of a firmware mode in `preferences` (0 is best), or `None` when the
/// mode is not in the list. The loader keeps the lowest rank it sees.
pub fn mode_rank(preferences: &[(u32, u32)], width: u32, height: u32) -> Option<usize> {
    preferences.iter().position(|&mode| mode == (width, height))
}

pub(crate) fn valid_stride(width: u32, stride: u32) -> bool {
    (width..=4096).contains(&stride)
}

/// Rank a queried GOP mode before switching to it. Firmware reports the
/// actual framebuffer address and length only after the switch.
pub fn gop_mode_rank(
    preferences: &[(u32, u32)],
    width: u32,
    height: u32,
    stride: u32,
) -> Option<usize> {
    if !valid_stride(width, stride) {
        return None;
    }
    mode_rank(preferences, width, height)
}

/// Maximum number of firmware mode numbers considered during preparation.
pub const MAX_GOP_MODES: u32 = u128::BITS;

/// Query each mode once using [`gop_mode_rank`] and a supported profile.
/// Try rank zero immediately. A false result means SetMode rejected the
/// mode as unsupported. Errors abort selection, including device failures.
pub fn activate_gop_mode<E>(
    count: u32,
    mut query: impl FnMut(u32) -> Result<Option<usize>, E>,
    mut set: impl FnMut(u32) -> Result<bool, E>,
) -> Result<Option<(usize, u32)>, E> {
    if count > MAX_GOP_MODES {
        return Ok(None);
    }
    // One bit per mode number. Keep firmware order within each fallback rank.
    let mut pending = [0u128; PRODUCT_MODES.len()];
    for number in 0..count {
        if let Some(rank) = query(number)? {
            if rank == 0 {
                if set(number)? {
                    return Ok(Some((rank, number)));
                }
            } else if let Some(mask) = pending.get_mut(rank) {
                *mask |= 1u128 << number;
            }
        }
    }
    for (rank, mut mask) in pending.into_iter().enumerate() {
        while mask != 0 {
            let number = mask.trailing_zeros();
            if set(number)? {
                return Ok(Some((rank, number)));
            }
            mask &= mask - 1;
        }
    }
    Ok(None)
}

/// SetMode must activate the queried resolution, even when the profile allows
/// several sizes. The active stride is checked separately by FramebufferInfo.
pub fn matches_selected_mode(
    preferences: &[(u32, u32)],
    rank: usize,
    width: u32,
    height: u32,
) -> bool {
    preferences.get(rank) == Some(&(width, height))
}

/// Translate UEFI GOP formats to the two 32-bit framebuffer wire formats.
/// PixelBitMask must specify all four bytes, including the reserved byte.
/// Masks are in red, green, blue, reserved order and ignored for direct formats.
pub fn gop_pixel_format(format: u32, masks: [u32; 4]) -> Option<u32> {
    match (format, masks) {
        (0 | 1, _) => Some(format),
        (2, [0xff, 0xff00, 0xff0000, 0xff000000]) => Some(0),
        (2, [0xff0000, 0xff00, 0xff, 0xff000000]) => Some(1),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::MAX_FRAMEBUFFER;

    #[test]
    fn only_wire_compatible_gop_layouts_are_accepted() {
        let rgb = [0xff, 0xff00, 0xff0000, 0xff000000];
        let bgr = [0xff0000, 0xff00, 0xff, 0xff000000];
        for (format, masks) in [(0, rgb), (1, bgr)] {
            assert_eq!(gop_pixel_format(format, [0; 4]), Some(format));
            assert_eq!(gop_pixel_format(2, masks), Some(format));
            for channel in 0..4 {
                for bit in 0..32 {
                    let mut invalid = masks;
                    invalid[channel] ^= 1 << bit;
                    assert_eq!(gop_pixel_format(2, invalid), None);
                }
            }
        }
        assert_eq!(gop_pixel_format(2, [0xff, 0xff00, 0xff0000, 0]), None);
        assert_eq!(gop_pixel_format(2, [0xf800, 0x7e0, 0x1f, 0]), None);
        assert_eq!(gop_pixel_format(3, rgb), None);
        assert_eq!(gop_pixel_format(u32::MAX, bgr), None);
    }

    #[test]
    fn active_resolution_must_match_the_selected_fallback() {
        let rank = gop_mode_rank(&PRODUCT_MODES, 1280, 720, 1344).unwrap();
        assert!(matches_selected_mode(&PRODUCT_MODES, rank, 1280, 720));
        assert!(!matches_selected_mode(&PRODUCT_MODES, rank, 800, 600));
        assert!(!matches_selected_mode(&PRODUCT_MODES, rank, 1920, 1080));
        assert!(!matches_selected_mode(&PRODUCT_MODES, rank, 1366, 768));
    }

    #[test]
    fn unusable_stride_does_not_hide_a_working_mode() {
        let modes = [(1920, 1080, 8192), (1920, 1080, 1919), (1280, 720, 1344)];
        let best = modes
            .into_iter()
            .filter_map(|(w, h, s)| gop_mode_rank(&PRODUCT_MODES, w, h, s))
            .min();
        assert_eq!(best, Some(1));
        assert_eq!(gop_mode_rank(&HIDPI_MODES, 1920, 1080, 4097), None);
        assert_eq!(gop_mode_rank(&PRODUCT_MODES, 1920, 1080, 4096), Some(0));
        assert_eq!(gop_mode_rank(&PRODUCT_MODES, 1920, 1080, 1920), Some(0));
    }

    #[test]
    fn mode_rank_prefers_the_profile_mode_and_falls_back_in_order() {
        assert_eq!(mode_rank(&DESKTOP_MODES, 1280, 720), Some(0));
        assert_eq!(mode_rank(&DESKTOP_MODES, 800, 600), Some(1));
        assert_eq!(
            mode_rank(&DESKTOP_MODES, 1920, 1080),
            None,
            "never above the profile mode"
        );
        // The product deliberately prefers the largest approved mode; test
        // profiles above keep their fixed mode so their evidence is unchanged.
        assert_eq!(mode_rank(&PRODUCT_MODES, 1920, 1080), Some(0));
        assert_eq!(mode_rank(&PRODUCT_MODES, 1280, 720), Some(1));
        assert_eq!(mode_rank(&PRODUCT_MODES, 800, 600), Some(2));
        assert_eq!(mode_rank(&PRODUCT_MODES, 2560, 1440), None);
        assert_eq!(mode_rank(&HIDPI_MODES, 1920, 1080), Some(0));
        assert_eq!(mode_rank(&HIDPI_MODES, 800, 600), None);
        assert_eq!(mode_rank(&HIDPI_MODES, 1024, 768), None);
        // Every approved mode fits the framebuffer window at 4 bytes per pixel.
        for &(w, h) in HIDPI_MODES
            .iter()
            .chain(DESKTOP_MODES.iter())
            .chain(PRODUCT_MODES.iter())
        {
            assert!(u64::from(w) * u64::from(h) * 4 <= MAX_FRAMEBUFFER);
        }
    }
}
