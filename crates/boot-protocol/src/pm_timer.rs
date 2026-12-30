//! The power management timer of ACPI: a counter behind an I/O port that always runs at
//! [`HZ`]. The FADT says whether it is there and where.
use crate::acpi::{read_u32, read_u64, validate_table};

pub const HZ: u64 = 3_579_545;
/// The counter has at least these bits; some computers leave the others at any value.
pub const MASK: u32 = 0xff_ffff;

/// The port of the timer. None without one, and when the table is damaged.
pub fn port(fadt: &[u8]) -> Option<u16> {
    /// No fixed ACPI registers at all, so no timer either.
    const HARDWARE_REDUCED: u32 = 1 << 20;
    const IO: u8 = 1;
    validate_table(fadt, b"FACP").ok()?;
    if *fadt.get(91)? != 4 || read_u32(fadt, 112).ok()? & HARDWARE_REDUCED != 0 {
        return None;
    }
    // A longer table has the place a second time, and that one counts when it is filled in.
    let place = match fadt.get(208..220) {
        Some(field) if read_u64(field, 4).ok()? != 0 => {
            if field[0] != IO {
                return None;
            }
            read_u64(field, 4).ok()?
        }
        _ => read_u32(fadt, 76).ok()?.into(),
    };
    let port = u16::try_from(place).ok()?;
    (port != 0 && port.is_multiple_of(4)).then_some(port)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port_of(length: usize, change: impl Fn(&mut [u8])) -> Option<u16> {
        let mut table = [0; 276];
        let table = &mut table[..length];
        table[..4].copy_from_slice(b"FACP");
        table[4..8].copy_from_slice(&(length as u32).to_le_bytes());
        table[76..80].copy_from_slice(&0x608u32.to_le_bytes());
        table[91] = 4;
        change(table);
        table[9] = 0u8.wrapping_sub(
            table
                .iter()
                .fold(0, |sum: u8, byte| sum.wrapping_add(*byte)),
        );
        let found = port(table);
        // A damaged table never gives a place.
        table[length - 1] ^= 1;
        assert_eq!(port(table), None);
        found
    }

    #[test]
    fn the_newer_place_goes_first_when_it_is_filled_in() {
        assert_eq!(port_of(116, |_| ()), Some(0x608));
        assert_eq!(port_of(276, |_| ()), Some(0x608));
        let newer = |space: u8, place: u64| {
            port_of(276, |table| {
                table[208] = space;
                table[212..220].copy_from_slice(&place.to_le_bytes());
            })
        };
        assert_eq!(newer(1, 0x1808), Some(0x1808));
        // In memory, above the ports, or not on four bytes: no guess with the older place.
        assert_eq!(newer(0, 0xfed0_1808), None);
        assert_eq!(newer(1, 0x1_1808), None);
        assert_eq!(newer(1, 0x1809), None);
    }

    #[test]
    fn a_table_without_the_timer_gives_none() {
        assert_eq!(port(&[]), None);
        assert_eq!(port_of(116, |table| table[91] = 0), None);
        assert_eq!(port_of(116, |table| table[76..80].fill(0)), None);
        assert_eq!(port_of(116, |table| table[114] = 16), None);
        // Too short for the flags.
        assert_eq!(port_of(100, |_| ()), None);
    }
}
