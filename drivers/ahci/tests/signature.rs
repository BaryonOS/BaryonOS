use baryon_os_ahci::{probe_signature, Error, Signature};
use driver_core::{PciAddress, PciDeviceDescriptor};

const AE: u32 = 1 << 31;
const GHC: u32 = 4;
const CAP: u32 = 0;
const PI: u32 = 0xc;
const LAST: u32 = 1 << 31;
const SIG31: u32 = 0x10a4;
const SSTS31: u32 = 0x10a8;
const END: u64 = 0x10ac;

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

fn sample(bytes: u64, port: u8, reads: &[(u32, u32)]) -> Result<Option<Signature>, Error> {
    let mut expected = reads.iter();
    let result = probe_signature(&controller(), bytes, port, |offset| {
        let &(register, value) = expected.next().expect("unexpected register read");
        assert_eq!(offset, register);
        Some(value)
    });
    assert!(expected.next().is_none());
    result
}

#[test]
fn sparse_last_port_requires_an_exact_signature_and_stable_link() {
    for (signature, after, expected) in [
        (0x0000_0101, 0x133, Some(Signature::Ata)),
        (0xeb14_0101, 0x133, Some(Signature::Atapi)),
        (0xeb14_0100, 0x133, None),
        (0x9669_0101, 0x133, None),
        (0x0000_0101, 0x123, None),
        (0xeb14_0101, 0, None),
    ] {
        let reads = [
            (GHC, AE),
            (CAP, 0),
            (PI, LAST),
            (SSTS31, 0x133),
            (SIG31, signature),
            (SSTS31, after),
            (GHC, AE),
        ];
        assert_eq!(sample(END, 31, &reads), Ok(expected));
    }
}

#[test]
fn never_reads_a_signature_without_an_active_implemented_link() {
    let missing = [(GHC, AE), (CAP, 0), (PI, LAST), (GHC, AE)];
    assert_eq!(sample(0x10, 0, &missing), Ok(None));
    for status in [0, 1, 0x131, 0x033, 0x233, 0x633] {
        let reads = [(GHC, AE), (CAP, 0), (PI, LAST), (SSTS31, status), (GHC, AE)];
        assert_eq!(sample(END, 31, &reads), Ok(None));
    }
}

#[test]
fn rejects_bad_port_short_mapping_and_unavailable_signature() {
    for port in [32, 255] {
        assert_eq!(sample(END, port, &[]), Err(Error::InvalidPorts));
    }
    let reads = [
        (GHC, AE),
        (CAP, 0),
        (PI, LAST),
        (SSTS31, 0x133),
        (SIG31, u32::MAX),
    ];
    assert_eq!(sample(END - 1, 31, &reads[..3]), Err(Error::OutOfBounds));
    assert_eq!(sample(END, 31, &reads), Err(Error::Unavailable));
}
