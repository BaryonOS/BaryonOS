//! Optional AHCI BAR5 extent on the stable BootInfo page. The caller must bind the
//! firmware result to this PCI function and recheck its identity, configuration,
//! ownership and mapping before any MMIO. The record grants no access.

use core::ops::Range;

/// The preceding 16 bytes after the installation medium are reserved for the volume ID.
pub const ABAR_OFFSET: u64 = 656;
pub const ABAR_SIZE: usize = 32;
pub const RESOURCE_SIZE: usize = 48;
const MAGIC: [u8; 4] = *b"ABR1";
const _: () = {
    assert!(ABAR_OFFSET == crate::medium::MEDIUM_OFFSET + crate::medium::MEDIUM_SIZE as u64 + 16);
    assert!(ABAR_OFFSET + ABAR_SIZE as u64 <= crate::PAGE_SIZE);
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Function {
    pub segment: u16,
    pub bus: u8,
    /// Device in the high five bits and function in the low three.
    pub devfn: u8,
    pub vendor_id: u16,
    pub device_id: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Abar {
    function: Function,
    base: u64,
    length: u64,
}

/// A malformed or unsupported record, distinct from an absent record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Invalid;

impl Abar {
    fn new(function: Function, base: u64, length: u64) -> Option<Self> {
        // BAR5 is a 32-bit memory BAR. Even port zero requires a 512-byte window.
        (!matches!(function.vendor_id, 0 | u16::MAX)
            && base != 0
            && length >= 512
            && length.is_power_of_two()
            && base.is_multiple_of(length)
            && base.checked_add(length)? <= 1 << 32)
            .then_some(Self {
                function,
                base,
                length,
            })
    }

    /// One complete GetBarAttributes(5) buffer (UEFI 2.10A, tables 14.37–38).
    /// Accept only an untranslated, non-cacheable 32-bit memory resource.
    pub fn from_uefi(function: Function, resources: &[u8]) -> Option<Self> {
        let b: &[u8; RESOURCE_SIZE] = resources.try_into().ok()?;
        // ACPI 6.6 sections 6.4.3.5.5 and 6.4.2.9. Only default or fixed
        // consumer flags, and only the memory write-status bit, are supported.
        if b[..4] != [0x8a, 0x2b, 0, 0]
            || !matches!(b[4], 0 | 0x0d)
            || b[5] > 1
            || b[6..14] != 32u64.to_le_bytes()
            || b[30..38] != [0; 8]
            || b[46] != 0x79
            || (b[47] != 0 && b.iter().copied().fold(0u8, u8::wrapping_add) != 0)
        {
            return None;
        }
        let base = u64::from_le_bytes(b[14..22].try_into().ok()?);
        let max = u64::from_le_bytes(b[22..30].try_into().ok()?);
        let length = u64::from_le_bytes(b[38..46].try_into().ok()?);
        let bar = Self::new(function, base, length)?;
        // EDK II PciBusDxe/PciIo.c returns Alignment in AddrRangeMax.
        // PciEnumeratorSupport.c can raise Mem32 alignment to 4 KiB.
        // Neither the alignment mask nor the inclusive end determines length.
        let edk = b[4..6] == [0, 0]
            && (max == length - 1 || (length < 4096 && max == 4095 && base.is_multiple_of(4096)));
        (max == bar.window().end - 1 || edk).then_some(bar)
    }

    pub fn function(&self) -> Function {
        self.function
    }

    /// Exact half-open PCI bus address range, with identity host translation.
    pub fn window(&self) -> Range<u64> {
        self.base..self.base + self.length
    }

    pub fn to_bytes(&self) -> [u8; ABAR_SIZE] {
        let mut b = [0; ABAR_SIZE];
        let f = self.function;
        b[..4].copy_from_slice(&MAGIC);
        b[4..6].copy_from_slice(&f.segment.to_le_bytes());
        b[6] = f.bus;
        b[7] = f.devfn;
        b[8..10].copy_from_slice(&f.vendor_id.to_le_bytes());
        b[10..12].copy_from_slice(&f.device_id.to_le_bytes());
        b[16..24].copy_from_slice(&self.base.to_le_bytes());
        b[24..].copy_from_slice(&self.length.to_le_bytes());
        b
    }

    /// Only an exactly sized, all-zero record means absence.
    pub fn decode(bytes: &[u8]) -> Result<Option<Self>, Invalid> {
        let b: &[u8; ABAR_SIZE] = bytes.try_into().map_err(|_| Invalid)?;
        if *b == [0; ABAR_SIZE] {
            return Ok(None);
        }
        if b[..4] != MAGIC || b[12..16] != [0; 4] {
            return Err(Invalid);
        }
        let function = Function {
            segment: u16::from_le_bytes([b[4], b[5]]),
            bus: b[6],
            devfn: b[7],
            vendor_id: u16::from_le_bytes([b[8], b[9]]),
            device_id: u16::from_le_bytes([b[10], b[11]]),
        };
        let base = u64::from_le_bytes(b[16..24].try_into().unwrap());
        let length = u64::from_le_bytes(b[24..].try_into().unwrap());
        Self::new(function, base, length).map(Some).ok_or(Invalid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEVICE: Function = Function {
        segment: 0x1234,
        bus: 8,
        devfn: 0xfa,
        vendor_id: 0x8086,
        device_id: 0x2922,
    };
    const BASE: u64 = 0xfe00_0000;

    fn resource(base: u64, length: u64, maximum: u64) -> [u8; RESOURCE_SIZE] {
        let mut b = [0; RESOURCE_SIZE];
        b[..7].copy_from_slice(&[0x8a, 43, 0, 0, 0, 0, 32]);
        b[14..22].copy_from_slice(&base.to_le_bytes());
        b[22..30].copy_from_slice(&maximum.to_le_bytes());
        b[38..46].copy_from_slice(&length.to_le_bytes());
        b[46] = 0x79;
        b
    }

    #[test]
    fn exact_end_and_checked_end_tag() {
        let mut b = resource(0xffff_f000, 4096, 0xffff_ffff);
        b[4] = 0x0d;
        b[5] = 1;
        b[47] = b.iter().copied().fold(0u8, u8::wrapping_sub);
        assert_ne!(b[47], 0);
        let bar = Abar::from_uefi(DEVICE, &b).unwrap();
        assert_eq!(bar.window(), 0xffff_f000..1 << 32);
        b[47] = if b[47] == 1 { 2 } else { 1 };
        assert_eq!(Abar::from_uefi(DEVICE, &b), None);
    }

    #[test]
    fn alignment_is_never_the_extent() {
        for maximum in [BASE + 2047, 2047, 4095] {
            let b = resource(BASE, 2048, maximum);
            let bar = Abar::from_uefi(DEVICE, &b).unwrap();
            assert_eq!(bar.window(), BASE..BASE + 2048);
            assert_eq!(bar.function(), DEVICE);
            let record = bar.to_bytes();
            assert_eq!(
                &record[..16],
                b"ABR1\x34\x12\x08\xfa\x86\x80\x22\x29\0\0\0\0"
            );
            assert_eq!(Abar::decode(&record), Ok(Some(bar)));
        }
        let unaligned = resource(BASE + 2048, 2048, 4095);
        assert_eq!(Abar::from_uefi(DEVICE, &unaligned), None);
        let standard = resource(BASE + 2048, 2048, BASE + 4095);
        assert!(Abar::from_uefi(DEVICE, &standard).is_some());
        let mut b = resource(BASE, 2048, 4095);
        for at in [4, 5] {
            b[at] = if at == 4 { 13 } else { 1 };
            assert_eq!(Abar::from_uefi(DEVICE, &b), None);
            b[at] = 0;
        }
    }

    #[test]
    fn incomplete_ambiguous_and_unsupported_resources_are_rejected() {
        let b = resource(BASE, 4096, BASE + 4095);
        for end in 0..b.len() {
            assert_eq!(Abar::from_uefi(DEVICE, &b[..end]), None);
        }
        let mut pair = [0; 94];
        pair[..46].copy_from_slice(&b[..46]);
        pair[46..].copy_from_slice(&b);
        assert_eq!(Abar::from_uefi(DEVICE, &pair), None);
        for (i, value) in [
            (0, 0x87),
            (1, 42),
            (2, 1),
            (3, 1),
            (4, 2),
            (4, 0x80),
            (5, 2),
            (5, 6),
            (5, 0x20),
            (5, 0x80),
            (6, 64),
            (13, 1),
            (30, 1),
            (37, 1),
            (46, 0),
        ] {
            let mut bad = b;
            bad[i] = value;
            assert_eq!(Abar::from_uefi(DEVICE, &bad), None, "byte {i}");
        }
        for maximum in [0, 4096, 8191, BASE + 4096] {
            assert_eq!(
                Abar::from_uefi(DEVICE, &resource(BASE, 4096, maximum)),
                None
            );
        }
    }

    #[test]
    fn malformed_records_are_distinct_from_absence() {
        assert_eq!(Abar::decode(&[0; 32]), Ok(None));
        assert_eq!(Abar::decode(&[0; 31]), Err(Invalid));
        assert_eq!(Abar::decode(&[0; 33]), Err(Invalid));
        let b = resource(BASE, 4096, 4095);
        let good = Abar::from_uefi(DEVICE, &b).unwrap().to_bytes();
        for at in [0, 3, 12, 13, 14, 15] {
            let mut bad = good;
            bad[at] ^= 1;
            assert_eq!(Abar::decode(&bad), Err(Invalid));
        }
        for vendor_id in [0, u16::MAX] {
            assert_eq!(
                Abar::from_uefi(
                    Function {
                        vendor_id,
                        ..DEVICE
                    },
                    &b
                ),
                None
            );
        }
        for (base, length) in [
            (BASE, 0),
            (BASE, 256),
            (BASE, 1536),
            (0, 4096),
            (BASE + 1, 4096),
            (1 << 32, 4096),
            (u64::MAX - 4095, 4096),
        ] {
            let mut bad = good;
            bad[16..24].copy_from_slice(&base.to_le_bytes());
            bad[24..].copy_from_slice(&u64::to_le_bytes(length));
            assert_eq!(Abar::decode(&bad), Err(Invalid));
            assert_eq!(
                Abar::from_uefi(DEVICE, &resource(base, length, length.wrapping_sub(1))),
                None
            );
        }
    }
}
