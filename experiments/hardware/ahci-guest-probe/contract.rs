//! Numeric checks for the isolated fixture, not device or DMA authorization.
#![allow(dead_code)]

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BridgeWindow {
    pub bus: u8,
    pub base: u64,
    pub end: u64,
}

/// A single, initially empty downstream bus and a non-prefetchable 32-bit window.
/// The trusted fixture must independently own the bridge and prove freshness.
pub fn bridge_window(
    id: u32,
    class: u32,
    header: u32,
    command: u32,
    buses: u32,
    memory: u32,
) -> Option<BridgeWindow> {
    if id != 0x0001_1b36
        || class >> 8 != 0x060400
        || header >> 16 & 0x7f != 1
        || command & 6 != 6
        || buses & 0xff != 0
        || buses >> 8 & 0xff == 0
        || buses >> 8 & 0xff != buses >> 16 & 0xff
        || memory & 0x000f_000f != 0
    {
        return None;
    }
    let base = u64::from(memory & 0xfff0) << 16;
    let end = (u64::from(memory >> 16 & 0xfff0) << 16).checked_add(0x10_0000)?;
    if base < 0x8000_0000 || base >= end || end > 0xfec0_0000 {
        return None;
    }
    Some(BridgeWindow {
        bus: (buses >> 8) as u8,
        base,
        end,
    })
}

pub fn original_byte(offset: usize) -> u8 {
    (offset.wrapping_mul(37) ^ (offset >> 9)) as u8
}

pub fn written_byte(offset: usize) -> u8 {
    (0xa5 ^ offset.wrapping_mul(13)) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid() -> Option<BridgeWindow> {
        bridge_window(
            0x0001_1b36,
            0x06040000,
            0x00010000,
            6,
            0x00010100,
            0xc000c000,
        )
    }
    #[test]
    fn exact_reserved_window() {
        assert_eq!(
            valid(),
            Some(BridgeWindow {
                bus: 1,
                base: 0xc0000000,
                end: 0xc0100000
            })
        );
    }
    #[test]
    fn malformed_or_unsupported_windows_refuse() {
        for (command, buses, memory) in [
            (2, 0x00010100, 0xc000c000),
            (6, 0, 0xc000c000),
            (6, 0x00020100, 0xc000c000),
            (6, 0x00010101, 0xc000c000),
            (6, 0x00010100, 0xbff0c000),
            (6, 0x00010100, 0xc001c000),
            (6, 0x00010100, 0xc0001000),
            (6, 0x00010100, 0xfff0fff0),
        ] {
            assert!(
                bridge_window(0x0001_1b36, 0x06040000, 0x00010000, command, buses, memory)
                    .is_none()
            );
        }
        assert!(
            bridge_window(u32::MAX, 0x06040000, 0x00010000, 6, 0x00010100, 0xc000c000).is_none()
        );
        assert!(bridge_window(
            0x0001_1b36,
            0x01060100,
            0x00010000,
            6,
            0x00010100,
            0xc000c000
        )
        .is_none());
    }
    #[test]
    fn patterns_distinguish_sector_and_offset() {
        assert_ne!(original_byte(7 * 512), original_byte(8 * 512));
        assert!((0..512).any(|i| original_byte(8 * 512 + i) != written_byte(i)));
        assert_ne!(written_byte(0), written_byte(1));
    }
}
