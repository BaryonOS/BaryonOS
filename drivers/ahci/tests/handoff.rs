use baryon_os_ahci::{probe_handoff, Error, Handoff};
use driver_core::{PciAddress, PciDeviceDescriptor};

const AE: u32 = 1 << 31;
const GHC: u32 = 4;
const VS: u32 = 0x10;
const CAP2: u32 = 0x24;
const BOHC: u32 = 0x28;

fn controller() -> PciDeviceDescriptor {
    let mut pci = [0; 256];
    pci[..4].copy_from_slice(&[0x86, 0x80, 0x22, 0x29]);
    pci[8..12].copy_from_slice(&[2, 1, 6, 1]);
    let address = PciAddress {
        segment: 0,
        bus: 0,
        device: 31,
        function: 2,
    };
    PciDeviceDescriptor::from_type0_config(address, &pci).unwrap()
}

fn sample(bytes: u64, reads: &[(u32, u32)]) -> Result<Option<Handoff>, Error> {
    let mut expected = reads.iter();
    let result = probe_handoff(&controller(), bytes, |offset| {
        let &(register, value) = expected.next().expect("unexpected register read");
        assert_eq!(offset, register);
        Some(value)
    });
    assert!(expected.next().is_none());
    result
}

#[test]
fn version_and_support_gate_each_optional_register() {
    for version in [0x905, 0x10000, 0x10100] {
        assert_eq!(
            sample(0x14, &[(GHC, AE), (VS, version), (GHC, AE)]),
            Ok(None)
        );
    }
    for version in [0x10200, 0x10300, 0x10301] {
        assert_eq!(
            sample(0x28, &[(GHC, AE), (VS, version), (CAP2, 2), (GHC, AE)]),
            Ok(None)
        );
        for bits in 0..32 {
            let reads = [(GHC, AE), (VS, version), (CAP2, 1), (BOHC, bits), (GHC, AE)];
            let expected = Handoff {
                bios_owned: bits & 1 != 0,
                os_owned: bits & 2 != 0,
                bios_busy: bits & 16 != 0,
            };
            assert_eq!(sample(0x2c, &reads), Ok(Some(expected)));
        }
    }
}

#[test]
fn unavailable_or_truncated_registers_never_report_ownership() {
    let reads = [(GHC, AE), (VS, 0x10301), (CAP2, 1), (BOHC, 2), (GHC, AE)];
    for (i, (offset, _)) in reads.iter().enumerate() {
        let mut missing = reads;
        missing[i].1 = u32::MAX;
        assert_eq!(sample(0x2c, &missing[..=i]), Err(Error::Unavailable));
        if i < 4 {
            assert_eq!(
                sample(u64::from(*offset) + 3, &reads[..i]),
                Err(Error::OutOfBounds)
            );
        }
    }
    assert_eq!(
        probe_handoff(&controller(), 0x2c, |_| None),
        Err(Error::Unavailable)
    );
    assert_eq!(
        sample(0x2c, &[(GHC, AE), (VS, 0x10400)]),
        Err(Error::Unavailable)
    );
}

#[test]
fn requires_ahci_and_rechecks_reset_after_sampling() {
    let mut device = controller();
    device.subclass = 4;
    assert_eq!(
        probe_handoff(&device, 0x2c, |_| panic!("unexpected MMIO")),
        Err(Error::WrongDevice)
    );
    assert_eq!(sample(0x2c, &[(GHC, 0)]), Err(Error::Inactive));
    let reset = [
        (GHC, AE),
        (VS, 0x10200),
        (CAP2, 1),
        (BOHC, 2),
        (GHC, AE | 1),
    ];
    assert_eq!(sample(0x2c, &reset), Err(Error::Inactive));
}
