//! Intel VT-d rev5.0 §§9.9/11.4.3: pure non-present byte staging only.
//! No publication, route authorization, hardware access or IOMMU acceptance.
use baryon_os_interrupt_remap::{
    prepare_entry, ApicMode, Capabilities, Error, PreparedEntry, Route, Trigger,
};

const QI: u64 = 1 << 1;
const IR: u64 = 1 << 3;
const EIM: u64 = 1 << 4;
const EIMER: u64 = 1 << 61;

fn route() -> Route {
    Route {
        source: 0x1234,
        vector: 0x52,
        destination: 0xab,
        mode: ApicMode::XApic,
        trigger: Trigger::Edge,
    }
}
fn caps(ecap: u64) -> Capabilities {
    Capabilities::from_ecap(ecap).unwrap()
}
fn encode(route: Route) -> [u64; 2] {
    prepare_entry(caps(QI | IR | EIM), route).unwrap().words()
}
fn bytes(words: [u64; 2]) -> [u8; 16] {
    let mut result = [0; 16];
    result[..8].copy_from_slice(&words[0].to_le_bytes());
    result[8..].copy_from_slice(&words[1].to_le_bytes());
    result
}
fn staging_fields(words: [u64; 2], mode: ApicMode) {
    // Independently enumerate the only writable payload bit positions.
    let allowed_low = match mode {
        ApicMode::XApic => 0x0000_ff00_00ff_0010,
        ApicMode::X2Apic => 0xffff_ffff_00ff_0010,
    };
    assert_eq!(words[0] & !allowed_low, 0); // Includes reserved, AVAIL, IM, DLM, RH, DM, FPD, P.
    assert_eq!(words[1] & !0x0000_0000_0004_ffff, 0);
    assert_eq!((words[1] >> 18) & 3, 1); // Exact-source SVT=01.
    assert_eq!((words[1] >> 16) & 3, 0); // SQ=00 checks all sixteen SID bits.
}

#[test]
fn independent_xapic_sixteen_byte_golden() {
    let entry = encode(route());
    assert_eq!(entry, [0x0000_ab00_0052_0000, 0x0000_0000_0004_1234]);
    assert_eq!(
        bytes(entry),
        [
            0x00, 0x00, 0x52, 0x00, 0x00, 0xab, 0x00, 0x00, 0x34, 0x12, 0x04, 0x00, 0x00, 0x00,
            0x00, 0x00,
        ]
    );
    staging_fields(entry, ApicMode::XApic);
}

#[test]
fn independent_x2apic_level_sixteen_byte_golden() {
    let entry = encode(Route {
        source: 0x5678,
        destination: 0x89ab_cdef,
        mode: ApicMode::X2Apic,
        trigger: Trigger::Level,
        ..route()
    });
    assert_eq!(entry, [0x89ab_cdef_0052_0010, 0x0000_0000_0004_5678]);
    assert_eq!(
        bytes(entry),
        [
            0x10, 0x00, 0x52, 0x00, 0xef, 0xcd, 0xab, 0x89, 0x78, 0x56, 0x04, 0x00, 0x00, 0x00,
            0x00, 0x00,
        ]
    );
    staging_fields(entry, ApicMode::X2Apic);
}

#[test]
fn every_source_id_changes_only_the_full_sid_field() {
    for mode in [ApicMode::XApic, ApicMode::X2Apic] {
        let baseline = encode(Route {
            source: 0,
            mode,
            ..route()
        });
        for source in 0..=u16::MAX {
            let words = encode(Route {
                source: source.into(),
                mode,
                ..route()
            });
            assert_eq!(words[0], baseline[0]);
            assert_eq!(words[1] ^ baseline[1], u64::from(source));
            staging_fields(words, mode);
        }
    }
}

#[test]
fn all_byte_vectors_are_encodable_without_selecting_routing_policy() {
    for mode in [ApicMode::XApic, ApicMode::X2Apic] {
        let baseline = encode(Route {
            vector: 0,
            mode,
            ..route()
        });
        for vector in 0..=255 {
            let words = encode(Route {
                vector,
                mode,
                ..route()
            });
            assert_eq!(words[1], baseline[1]);
            assert_eq!(words[0] ^ baseline[0], u64::from(vector) << 16);
            staging_fields(words, mode);
        }
    }
}

#[test]
fn destination_bits_and_trigger_do_not_leak_into_control_fields() {
    for destination in 0..=255 {
        let entry = encode(Route {
            destination,
            ..route()
        });
        assert_eq!(entry[0] & 0x0000_ff00_0000_0000, destination << 40);
        assert_eq!(entry[0] & !0x0000_ff00_0000_0000, 0x0052_0000);
        staging_fields(entry, ApicMode::XApic);
    }
    let base = Route {
        mode: ApicMode::X2Apic,
        destination: 0,
        ..route()
    };
    let zero = encode(base);
    for bit in 0..32 {
        let entry = encode(Route {
            destination: 1 << bit,
            ..base
        });
        assert_eq!(entry[0] ^ zero[0], 1 << (32 + bit));
        assert_eq!(entry[1], zero[1]);
        staging_fields(entry, ApicMode::X2Apic);
    }
    for mode in [ApicMode::XApic, ApicMode::X2Apic] {
        let edge = encode(Route {
            mode,
            trigger: Trigger::Edge,
            ..route()
        });
        let level = encode(Route {
            mode,
            trigger: Trigger::Level,
            ..route()
        });
        assert_eq!(edge[0] ^ level[0], 0x10);
        assert_eq!(edge[1], level[1]);
    }
    let maximum = encode(Route {
        destination: u32::MAX.into(),
        ..base
    });
    assert_eq!(maximum[0] >> 32, u32::MAX as u64);
    staging_fields(maximum, ApicMode::X2Apic);
}

#[test]
fn capabilities_and_mode_relationships_fail_closed() {
    for ecap in [0, QI, EIM, EIMER, QI | EIM | EIMER] {
        assert_eq!(Capabilities::from_ecap(ecap), Err(Error::Unsupported));
    }
    for ecap in [IR, IR | EIM, IR | EIMER, QI | IR | EIMER, u64::MAX] {
        assert_eq!(Capabilities::from_ecap(ecap), Err(Error::Capabilities));
    }
    assert_eq!(
        prepare_entry(
            caps(QI | IR),
            Route {
                mode: ApicMode::X2Apic,
                ..route()
            }
        ),
        Err(Error::Mode)
    );
    assert!(prepare_entry(caps(QI | IR | EIM), route()).is_ok());
    let required = caps(QI | IR | EIM | EIMER);
    assert_eq!(prepare_entry(required, route()), Err(Error::Mode));
    assert!(prepare_entry(
        required,
        Route {
            mode: ApicMode::X2Apic,
            ..route()
        }
    )
    .is_ok());
    // Bit 61 is EIMER; unrelated ECAP bits must not become a mode requirement.
    for unrelated in [1 << 5, 1 << 60] {
        assert!(prepare_entry(caps(QI | IR | EIM | unrelated), route()).is_ok());
    }
}

#[test]
fn oversized_fields_are_refused_instead_of_truncated() {
    let c = caps(QI | IR | EIM);
    for source in [0x1_0000, u32::MAX] {
        assert_eq!(
            prepare_entry(c, Route { source, ..route() }),
            Err(Error::Source)
        );
    }
    for vector in [256, u16::MAX] {
        assert_eq!(
            prepare_entry(c, Route { vector, ..route() }),
            Err(Error::Vector)
        );
    }
    for destination in [256, u32::MAX as u64, u64::MAX] {
        assert_eq!(
            prepare_entry(
                c,
                Route {
                    destination,
                    ..route()
                }
            ),
            Err(Error::Destination)
        );
    }
    for destination in [u32::MAX as u64 + 1, u64::MAX] {
        assert_eq!(
            prepare_entry(
                c,
                Route {
                    destination,
                    mode: ApicMode::X2Apic,
                    ..route()
                }
            ),
            Err(Error::Destination)
        );
    }
}

#[test]
fn absent_entry_is_sixteen_zero_bytes() {
    assert_eq!(PreparedEntry::absent().words(), [0; 2]);
    assert_eq!(bytes(PreparedEntry::absent().words()), [0; 16]);
}
