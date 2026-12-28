//! Synthetic PCI configuration and firmware windows. No register access.
use baryon_os_ahci::{validate_abar, Error};
use driver_core::{PciAddress, PciDeviceDescriptor};

const ADDRESS: PciAddress = PciAddress {
    segment: 0,
    bus: 0,
    device: 31,
    function: 2,
};

fn config(bar5: u32) -> [u8; 256] {
    let mut pci = [0; 256];
    pci[..4].copy_from_slice(&[0x86, 0x80, 0x22, 0x29]);
    pci[4] = 2; // Memory decode enabled, bus mastering disabled.
    pci[8..12].copy_from_slice(&[2, 1, 6, 1]);
    pci[0x24..0x28].copy_from_slice(&bar5.to_le_bytes());
    pci
}

#[test]
fn accepts_a_minimal_abar_and_a_window_ending_at_four_gib() {
    for window in [0x8000_0200..0x8000_0400, 0xffff_f000..0x1_0000_0000u64] {
        let mut pci = config(window.start as u32);
        pci[0x0e] = 0x80; // Multifunction endpoint, still type zero.
        let expected = PciDeviceDescriptor::from_type0_config(ADDRESS, &pci).unwrap();
        assert_eq!(validate_abar(ADDRESS, &pci, window), Ok(expected));
    }
}

#[test]
fn only_a_real_64_bit_bar4_consumes_bar5() {
    let mut pci = config(0x8000_0000);
    let window = 0x8000_0000..0x8000_1000;
    pci[0x20] = 4;
    assert!(validate_abar(ADDRESS, &pci, window.clone()).is_err());
    // With a 64-bit BAR3 the same bits at 0x20 are address bits, not flags.
    pci[0x1c] = 4;
    assert!(validate_abar(ADDRESS, &pci, window).is_ok());
}

#[test]
fn requires_an_enabled_ahci_endpoint_and_present_vendor() {
    for (offset, value) in [
        (4, 0x04), // Bus mastering alone does not enable memory decode.
        (0x0e, 1),
        (0x10, 6), // Reserved memory BAR type leaves the layout ambiguous.
        (0x0b, 2),
        (0x0a, 4),
        (0x09, 0),
    ] {
        let mut pci = config(0x8000_0000);
        pci[offset] = value;
        assert!(validate_abar(ADDRESS, &pci, 0x8000_0000..0x8000_1000).is_err());
    }
    let mut pci = config(0x8000_0000);
    pci[4..6].fill(0xff);
    assert!(validate_abar(ADDRESS, &pci, 0x8000_0000..0x8000_1000).is_err());
    for vendor in [0, u16::MAX] {
        let mut pci = config(0x8000_0000);
        pci[..2].copy_from_slice(&vendor.to_le_bytes());
        assert!(validate_abar(ADDRESS, &pci, 0x8000_0000..0x8000_1000).is_err());
    }
}

#[test]
fn rejects_io_prefetchable_and_nonstandard_memory_types() {
    for flags in [1, 8, 2, 4, 6] {
        let pci = config(0x8000_0000 | flags);
        assert!(validate_abar(ADDRESS, &pci, 0x8000_0000..0x8000_1000).is_err());
    }
}

#[test]
fn rejects_unassigned_mismatched_misaligned_or_unrepresentable_windows() {
    for (bar5, window) in [
        (0, 0..0x1000),
        (0x8000_0000, 0x8000_1000..0x8000_2000),
        (0x8000_0000, 0x8000_0000..0x8000_0000),
        (0x8000_0000, 0x8000_0000..0x8000_0100),
        (0x8000_0000, 0x8000_0000..0x8000_0600),
        (0x8000_0200, 0x8000_0200..0x8000_1200),
        (0xffff_f000, 0xffff_f000..0x1_0000_1000),
        (0x8000_0000, 0x1_8000_0000..0x1_8000_1000),
    ] {
        assert!(
            validate_abar(ADDRESS, &config(bar5), window.clone()).is_err(),
            "BAR5={bar5:#x}, window={window:#x?}"
        );
    }
}

#[test]
fn distinguishes_invalid_bar5_type_from_a_mismatched_window() {
    let window = 0x8000_0000..0x8000_1000;
    for flags in [1, 2, 4, 6, 8] {
        assert_eq!(
            validate_abar(ADDRESS, &config(0x8000_0000 | flags), window.clone()),
            Err(Error::WrongDevice)
        );
    }
    assert_eq!(
        validate_abar(ADDRESS, &config(0x8000_1000), window),
        Err(Error::OutOfBounds)
    );
}
