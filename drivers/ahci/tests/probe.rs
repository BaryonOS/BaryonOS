use baryon_os_ahci::{probe, probe_controller, probe_ports, Link, Power, Speed};
use driver_core::{PciAddress, PciDeviceDescriptor};

const AE: u32 = 1 << 31;
const SSTS0: u32 = 0x128;
const SSTS31: u32 = 0x10a8;

fn controller() -> PciDeviceDescriptor {
    PciDeviceDescriptor {
        address: PciAddress {
            segment: 0,
            bus: 0,
            device: 31,
            function: 2,
        },
        vendor_id: 0x8086,
        device_id: 0x2922,
        class: 1,
        subclass: 6,
        programming_interface: 1,
        revision: 2,
        subsystem_vendor_id: None,
        subsystem_device_id: None,
    }
}

#[test]
fn rejects_other_classes_raid_ide_and_vendor_interfaces_before_mmio() {
    for (class, subclass, programming_interface) in [(2, 6, 1), (1, 4, 1), (1, 1, 1), (1, 6, 0)] {
        let device = PciDeviceDescriptor {
            class,
            subclass,
            programming_interface,
            ..controller()
        };
        assert!(probe(&device, 0x1100, |_| panic!("unexpected MMIO")).is_err());
    }
}

#[test]
fn sparse_bitmap_reads_only_implemented_ports() {
    let pi = 0x8000_0001;
    let snapshot = probe(&controller(), 0x1100, |offset| {
        Some(match offset {
            0 => 1,
            4 => AE,
            0xc => pi,
            SSTS0 => 0x133,
            SSTS31 => 1,
            _ => panic!("unexpected register {offset:#x}"),
        })
    })
    .unwrap();
    assert_eq!(snapshot.implemented, pi);
    assert_eq!(snapshot.ports[0], Some(Link::Established));
    assert_eq!(snapshot.ports[31], Some(Link::PresentNoLink));
    assert!(snapshot.ports[1..31].iter().all(Option::is_none));
}

#[test]
fn link_details_come_from_one_read_per_implemented_port() {
    for reset in [false, true] {
        let mut reads = Vec::new();
        let result = probe_ports(&controller(), u64::from(SSTS31 + 4), |offset| {
            reads.push(offset);
            Some(match offset {
                4 if reset && reads.len() > 1 => AE | 1,
                4 => AE,
                0 => 1,
                0xc => 0x8000_0001,
                SSTS0 => 0x133,
                SSTS31 => 0x623,
                _ => panic!("unexpected register {offset:#x}"),
            })
        });
        assert_eq!(reads, [4, 0, 0xc, SSTS0, SSTS31, 4]);
        if reset {
            assert_eq!(result, Err(baryon_os_ahci::Error::Inactive));
            continue;
        }
        let ports = result.unwrap();
        assert!(ports[1..31].iter().all(Option::is_none));
        let first = ports[0].as_ref().unwrap();
        let last = ports[31].as_ref().unwrap();
        assert_eq!(first.speed, Some(Speed::Gen3));
        assert_eq!(first.power, Some(Power::Active));
        assert_eq!(last.speed, Some(Speed::Gen2));
        assert_eq!(last.power, Some(Power::Slumber));
    }
}

#[test]
fn controller_capabilities_share_the_guarded_port_scan() {
    let bytes = u64::from(SSTS31 + 4);
    for (cap, slots, wide, ncq) in [
        (0x0000_0000, 1, false, false),
        (0x8000_1f00, 32, true, false),
        (0x4000_2780, 8, false, true), // Adjacent bits do not belong to NCS.
        (0xc000_0f1f, 16, true, true),
    ] {
        let read = |offset| {
            Some(match offset {
                4 => AE,
                0 => cap,
                0xc => 1 << 31,
                SSTS31 => 0x133,
                _ => panic!("unexpected register {offset:#x}"),
            })
        };
        let ports = probe_ports(&controller(), bytes, read).unwrap();
        let short = probe_controller(&controller(), bytes - 1, |offset| {
            assert_ne!(offset, SSTS31);
            read(offset)
        });
        assert_eq!(short, Err(baryon_os_ahci::Error::OutOfBounds));
        for reset in [false, true] {
            let mut reads = Vec::new();
            let result = probe_controller(&controller(), bytes, |offset| {
                reads.push(offset);
                if reset && offset == 4 && reads.len() > 1 {
                    return Some(AE | 1);
                }
                read(offset)
            });
            assert_eq!(reads, [4, 0, 0xc, SSTS31, 4]);
            if reset {
                assert_eq!(result, Err(baryon_os_ahci::Error::Inactive));
                continue;
            }
            let status = result.unwrap();
            assert_eq!(status.command_slots, slots);
            assert_eq!(status.supports_64_bit, wide);
            assert_eq!(status.supports_ncq, ncq);
            assert_eq!(status.ports, ports);
        }
    }
}

#[test]
fn speed_and_power_are_independent_and_require_an_established_link() {
    use Power::{Active, DevSleep, Partial, Slumber};
    use Speed::{Gen1, Gen2, Gen3};
    for (ssts, link, speed, power) in [
        (0x113, Link::Established, Some(Gen1), Some(Active)),
        (0x223, Link::Established, Some(Gen2), Some(Partial)),
        (0x633, Link::Established, Some(Gen3), Some(Slumber)),
        (0x813, Link::Established, Some(Gen1), Some(DevSleep)),
        (0x103, Link::Established, None, Some(Active)),
        (0x143, Link::Established, None, Some(Active)),
        (0x023, Link::Established, Some(Gen2), None),
        (0x323, Link::Established, Some(Gen2), None),
        (0xff3, Link::Established, None, None),
        (0x130, Link::NoDevice, None, None),
        (0x131, Link::PresentNoLink, None, None),
        (0x134, Link::Offline, None, None),
    ] {
        let ports = probe_ports(&controller(), 4096, |offset| match offset {
            4 => Some(AE),
            0 => Some(0),
            0xc => Some(1),
            SSTS0 => Some(ssts),
            _ => None,
        })
        .unwrap();
        let status = ports[0].as_ref().unwrap();
        assert_eq!(status.link, link, "PxSSTS={ssts:#x}");
        assert_eq!(status.speed, speed, "PxSSTS={ssts:#x}");
        assert_eq!(status.power, power, "PxSSTS={ssts:#x}");
    }
}

#[test]
fn truncated_mapping_never_reads_a_partial_dword() {
    for bytes in [0, 3, 0xf, SSTS0 + 3, SSTS31 + 3] {
        assert!(probe(&controller(), u64::from(bytes), |offset| {
            assert!(offset + 4 <= bytes);
            Some(match offset {
                0 => 1,
                4 => AE,
                0xc => 0x8000_0001,
                SSTS0 => 0,
                _ => panic!("unexpected register {offset:#x}"),
            })
        })
        .is_err());
    }
}

#[test]
fn zero_np_allows_one_port_and_invalid_state_fails_closed() {
    let sample = |ghc, pi, status| {
        probe(&controller(), 0x1100, |offset| match offset {
            0 => Some(0),
            4 => Some(ghc),
            0xc => Some(pi),
            SSTS0 => status,
            _ => panic!("unexpected register {offset:#x}"),
        })
    };
    for (det, link) in [(0, Link::NoDevice), (4, Link::Offline)] {
        assert_eq!(sample(AE, 1, Some(det)).unwrap().ports[0], Some(link));
    }
    assert!(sample(0, 1, Some(0)).is_err());
    assert!(sample(AE | 1, 1, Some(0)).is_err());
    assert!(sample(AE, 3, Some(0)).is_err());
    assert!(sample(AE, 1, Some(2)).is_err());
    assert!(sample(AE, 1, None).is_err());
    assert!(probe(&controller(), 0x1100, |_| Some(u32::MAX)).is_err());
}

#[test]
fn full_bitmap_is_valid_but_reset_during_scan_discards_the_sample() {
    for reset in [false, true] {
        let mut ports = 0;
        let result = probe(&controller(), 0x1100, |offset| {
            Some(match offset {
                0 => 31,
                4 if reset && ports == 32 => AE | 1,
                4 => AE,
                0xc => u32::MAX,
                _ => {
                    assert_eq!(offset, SSTS0 + ports * 0x80);
                    ports += 1;
                    0
                }
            })
        });
        assert_eq!(ports, 32);
        if reset {
            assert_eq!(result, Err(baryon_os_ahci::Error::Inactive));
        } else {
            assert_eq!(result.unwrap().ports, [Some(Link::NoDevice); 32]);
        }
    }
}

// Replay of QEMU 10.2.1 pc-q35-10.2 reset registers with memory decode enabled.
#[test]
fn ich9_replay_without_and_with_sata_disk() {
    for (ssts, expected) in [(0, Link::NoDevice), (0x113, Link::Established)] {
        let snapshot = probe(&controller(), 4096, |offset| {
            Some(match offset {
                0 => 0xc014_1f05,
                4 => 0x8000_0000,
                12 => 0x3f,
                0x128 => ssts,
                0x1a8 | 0x228 | 0x2a8 | 0x328 | 0x3a8 => 0,
                _ => panic!("unexpected register {offset:#x}"),
            })
        })
        .unwrap();
        assert_eq!(snapshot.implemented, 0x3f);
        let mut ports = [None; 32];
        ports[0] = Some(expected);
        ports[1..6].fill(Some(Link::NoDevice));
        assert_eq!(snapshot.ports, ports);
    }
}
