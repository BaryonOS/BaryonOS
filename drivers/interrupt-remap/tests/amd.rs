//! Pure Basic32 fixtures; no controller, DTE, routing policy or native evidence.
use baryon_os_interrupt_remap::{
    amd::{prepare_basic_entry, PreparedEntry, Route},
    Error,
};

#[test]
fn independent_basic32_golden_words_and_bytes() {
    let without = prepare_basic_entry(Route {
        vector: 0x52,
        destination: 0xab,
        request_eoi: false,
    })
    .unwrap();
    let with = prepare_basic_entry(Route {
        vector: 0x52,
        destination: 0xab,
        request_eoi: true,
    })
    .unwrap();
    assert_eq!(without.word(), 0x0052_ab00);
    assert_eq!(without.to_le_bytes(), [0x00, 0xab, 0x52, 0x00]);
    assert_eq!(with.word(), 0x0052_ab20);
    assert_eq!(with.to_le_bytes(), [0x20, 0xab, 0x52, 0x00]);
}

#[test]
fn all_eight_bit_fields_preserve_payload_and_nonactive_controls() {
    for vector in 0..=255 {
        for destination in 0..=255 {
            for request_eoi in [false, true] {
                let entry = prepare_basic_entry(Route {
                    vector,
                    destination,
                    request_eoi,
                })
                .unwrap();
                // Independent byte placement from Table 20, including its reserved top byte.
                assert_eq!(
                    entry.to_le_bytes(),
                    [
                        if request_eoi { 0x20 } else { 0 },
                        destination as u8,
                        vector as u8,
                        0
                    ]
                );
                assert_eq!(entry.word() & !0x00ff_ff20, 0);
                assert_eq!(entry.word() & 0x0000_00df, 0); // RemapEn, SupIOPF, IntType, DM, GuestMode.
            }
        }
    }
}

#[test]
fn eoi_changes_only_bit_five() {
    for value in 0..=255 {
        let without = prepare_basic_entry(Route {
            vector: value,
            destination: u64::from(value ^ 0xff),
            request_eoi: false,
        })
        .unwrap();
        let with = prepare_basic_entry(Route {
            vector: value,
            destination: u64::from(value ^ 0xff),
            request_eoi: true,
        })
        .unwrap();
        assert_eq!(without.word() ^ with.word(), 0x20);
    }
}

#[test]
fn overflows_are_refused_instead_of_truncated() {
    for vector in [256, 0x8000, u16::MAX] {
        assert_eq!(
            prepare_basic_entry(Route {
                vector,
                destination: 0xff,
                request_eoi: true
            }),
            Err(Error::Vector)
        );
    }
    for destination in [256, 0x1_0000, u32::MAX as u64, u64::MAX] {
        assert_eq!(
            prepare_basic_entry(Route {
                vector: 0xff,
                destination,
                request_eoi: true
            }),
            Err(Error::Destination)
        );
    }
}

#[test]
fn absent_is_an_explicit_zero_word_in_little_endian() {
    assert_eq!(PreparedEntry::absent().word(), 0);
    assert_eq!(PreparedEntry::absent().to_le_bytes(), [0; 4]);
    assert_eq!(
        prepare_basic_entry(Route {
            vector: 0,
            destination: 0,
            request_eoi: false
        })
        .unwrap(),
        PreparedEntry::absent()
    );
}
