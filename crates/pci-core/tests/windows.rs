//! Which addresses PCI functions use, on configuration spaces made by hand.
use pci_core::windows::{in_use, in_use_by_others};
use pci_core::{ConfigError, PciAddress, PciConfigAccess};
use std::collections::HashMap;

#[derive(Default)]
struct Space {
    functions: HashMap<(u8, u8, u8), [u32; 64]>,
    fail: bool,
}
impl PciConfigAccess for Space {
    fn read_u32(&mut self, address: PciAddress, offset: u8) -> Result<u32, ConfigError> {
        if self.fail {
            return Err(ConfigError::InvalidOffset);
        }
        let key = (address.bus, address.device, address.function);
        Ok(self
            .functions
            .get(&key)
            .map_or(u32::MAX, |words| words[usize::from(offset / 4)]))
    }
    fn write_u32(&mut self, _: PciAddress, _: u8, _: u32) -> Result<(), ConfigError> {
        panic!("the search writes nothing")
    }
    fn write_u16(&mut self, _: PciAddress, _: u8, _: u16) -> Result<(), ConfigError> {
        panic!("the search writes nothing")
    }
}
/// A function with this command register, header type and other registers.
fn function(command: u32, header: u32, registers: &[(usize, u32)]) -> [u32; 64] {
    let mut words = [0; 64];
    words[0] = 0x1234_8086;
    words[1] = command;
    words[3] = header << 16;
    for &(offset, value) in registers {
        words[offset / 4] = value;
    }
    words
}
type Function = ((u8, u8, u8), [u32; 64]);
fn space(functions: &[Function]) -> Space {
    Space {
        functions: functions.iter().copied().collect(),
        fail: false,
    }
}
fn one(words: [u32; 64]) -> Space {
    space(&[((0, 3, 0), words)])
}
fn memory(space: &mut Space, at: u64) -> bool {
    in_use(space, [(true, at, at + 4)]).unwrap()
}
fn port(space: &mut Space, at: u64) -> bool {
    in_use(space, [(false, at, at + 2)]).unwrap()
}

#[test]
fn a_bar_reaches_as_far_as_its_start_allows() {
    let mut s = one(function(3, 0, &[(0x10, 0xfea4_0000), (0x14, 0xc041)]));
    for (at, used) in [
        (0xfea3_fffc, false),
        (0xfea3_fffe, true),
        (0xfea4_0000, true),
        (0xfea7_fffc, true),
        (0xfea8_0000, false),
    ] {
        assert_eq!(memory(&mut s, at), used, "{at:#x}");
    }
    for (at, used) in [
        (0xc03e, false),
        (0xc040, true),
        (0xc07f, true),
        (0xc080, false),
    ] {
        assert_eq!(port(&mut s, at), used, "{at:#x}");
    }
    assert!(!port(&mut s, 0xfea4_0000) && !memory(&mut s, 0xc040));
    // A BAR for ports asks for at most 256 of them.
    let mut s = one(function(1, 0, &[(0x24, 0x4001)]));
    assert!(port(&mut s, 0x40ff) && !port(&mut s, 0x4100));
}

#[test]
fn the_next_window_ends_the_one_before() {
    // By its start alone the first could reach to the end of the 4 GiB.
    let large = ((0, 2, 0), function(2, 0, &[(0x10, 0xc000_0000)]));
    assert!(memory(&mut space(&[large]), 0xfed1_f410));
    let next = ((9, 0, 0), function(2, 0, &[(0x18, 0xfe00_0000)]));
    for functions in [[large, next], [next, large]] {
        let mut s = space(&functions);
        // `next` itself reaches to 0xffff_ffff here; a small one after it ends that.
        assert!(memory(&mut s, 0xfed1_f410) && memory(&mut s, 0xc000_0000));
        s.functions
            .insert((0, 31, 0), function(2, 0, &[(0x10, 0xfeb0_1000)]));
        assert!(!memory(&mut s, 0xfed1_f410));
        assert!(memory(&mut s, 0xfeb0_0ffc) && memory(&mut s, 0xfeb0_1ffc));
        assert!(!memory(&mut s, 0xfeb0_2000));
    }
    // A switched-off function does not end the first.
    let mut s = space(&[large, ((0, 4, 0), function(1, 0, &[(0x10, 0xfeb0_1000)]))]);
    assert!(memory(&mut s, 0xfed1_f410));
    // Two at one start: the larger end counts, in any order.
    let small = |device| {
        (
            (0, device, 0),
            function(2, 1, &[(0x20, 0xfe00_fe00), (0x24, 0xfff0)]),
        )
    };
    let whole = ((0, 5, 0), function(2, 0, &[(0x10, 0xfe00_0000)]));
    for functions in [[small(4), whole], [whole, small(6)]] {
        assert!(memory(&mut space(&functions), 0xfe20_0000));
    }
}

#[test]
fn only_a_function_that_answers_counts() {
    let bars = [(0x10, 0xfea0_0000), (0x14, 0x6001), (0x30, 0xfeb0_0001)];
    let used = |command| {
        let mut s = one(function(command, 0, &bars));
        (
            memory(&mut s, 0xfea0_0000),
            memory(&mut s, 0xfeb0_0000),
            port(&mut s, 0x6000),
        )
    };
    assert_eq!(used(0), (false, false, false));
    assert_eq!(used(1), (false, false, true));
    assert_eq!(used(2), (true, true, false));
    // An expansion ROM that is off, and BARs that are not there.
    let mut s = one(function(3, 0, &[(0x30, 0xfeb0_0000)]));
    assert!(!memory(&mut s, 0xfeb0_0000) && !port(&mut s, 0x100) && !memory(&mut s, 0));
}

#[test]
fn a_wide_bar_takes_two_registers() {
    let mut s = one(function(2, 0, &[(0x10, 0xfe00_000c), (0x14, 8)]));
    assert!(memory(&mut s, 0x8_fe00_0000) && !memory(&mut s, 0xfe00_0000));
    // The second half is no BAR of its own, and the last register has no second half.
    assert!(!memory(&mut s, 8));
    let mut s = one(function(2, 0, &[(0x24, 0xfe00_0004), (0x28, 8)]));
    assert!(memory(&mut s, 0xfe00_0000));
}

#[test]
fn a_bridge_passes_on_exactly_its_windows() {
    let registers = [
        (0x10, 0xfd00_0000),
        (0x1c, 0x2010),
        (0x20, 0xfe90_fe80),
        (0x24, 0x0001_0001),
        (0x28, 7),
        (0x2c, 9),
        (0x38, 0xfd80_0001),
    ];
    let mut s = one(function(3, 1, &registers));
    for (at, used) in [
        (0xfd00_0000, true),
        (0xfd80_0000, true),
        // The start of the ROM allows 8 MiB.
        (0xfdff_fffc, true),
        (0xfe7f_fffc, false),
        (0xfe80_0000, true),
        (0xfe9f_fffc, true),
        (0xfea0_0000, false),
        (0x6_ffff_fffc, false),
        (0x7_0000_0000, true),
        (0x9_000f_fffc, true),
        (0x9_0010_0000, false),
    ] {
        assert_eq!(memory(&mut s, at), used, "{at:#x}");
    }
    for (at, used) in [
        (0xffe, false),
        (0x1000, true),
        (0x2ffe, true),
        (0x3000, false),
    ] {
        assert_eq!(port(&mut s, at), used, "{at:#x}");
    }
    // Base above limit: no window. And 32-bit ports.
    let closed = [(0x1c, 0x00f0), (0x20, 0x0000_fff0), (0x24, 0x0000_fff0)];
    let mut s = one(function(3, 1, &closed));
    assert!(!port(&mut s, 0xf000) && !memory(&mut s, 0xfff0_0000) && !memory(&mut s, 0));
    let mut s = one(function(1, 1, &[(0x1c, 0x1111), (0x30, 0x0001_0001)]));
    assert!(port(&mut s, 0x1_1000) && !port(&mut s, 0x1000));
}

#[test]
fn a_device_may_use_only_its_own_registers() {
    let own = |second: u32| function(0, 0, &[(0x10, 0xfea4_0000), (0x18, second)]);
    let target = PciAddress {
        segment: 0,
        bus: 0,
        device: 3,
        function: 0,
    };
    let used = |own, other: u32| {
        let mut s = space(&[
            ((0, 3, 0), own),
            ((0, 5, 0), function(2, 0, &[(0x10, other)])),
        ]);
        in_use_by_others(&mut s, target, 0xfea4_0000, 0xfea4_4000).unwrap()
    };
    // Its memory decoding is off, and its own start still ends the window before it.
    for (other, expected) in [
        (0xfe00_0000, false),
        (0xfea4_4000, false),
        (0xfea4_0000, true),
        (0xfea4_2000, true),
    ] {
        assert_eq!(used(own(0), other), expected, "{other:#x}");
    }
    assert!(used(own(0xfea4_1000), 0), "its own second BAR");
}

#[test]
fn every_function_of_every_bus_is_seen() {
    let bar = [(0x10, 0xfea0_0000)];
    let first = |header| ((255, 31, 0), function(0, header, &[]));
    let last = ((255, 31, 7), function(2, 0, &bar));
    assert!(memory(&mut space(&[first(0x80), last]), 0xfea0_0000));
    // Without the mark for several functions the others are copies of the first.
    assert!(!memory(&mut space(&[first(0), last]), 0xfea0_0000));
}

#[test]
fn all_ranges_are_searched_and_doubt_is_in_use() {
    let mut s = one(function(3, 0, &[(0x10, 0xfea0_0000), (0x14, 0x6001)]));
    let free = (true, 0xfed1_f410, 0xfed1_f414);
    assert_eq!(in_use(&mut s, [free, (false, 0x660, 0x662)]), Ok(false));
    for ranges in [
        [free, (false, 0x6000, 0x6002)],
        [(true, 0xfea0_0000, 0xfea0_0004), free],
    ] {
        assert_eq!(in_use(&mut s, ranges), Ok(true));
    }
    for (command, used) in [(0, false), (1, true), (2, true)] {
        let mut s = one(function(command, 2, &[]));
        assert_eq!(in_use(&mut s, [free]), Ok(used));
    }
    s.fail = true;
    assert!(in_use(&mut s, [free]).is_err());
}
