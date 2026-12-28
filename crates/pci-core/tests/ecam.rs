use pci_core::{inventory_ecam, ConfigError};

#[test]
fn offsets_start_at_the_first_bus_and_reach_the_last_function() {
    for bytes in [2 << 20, 3 << 20] {
        let mut found = Vec::new();
        let count = inventory_ecam(
            7,
            254,
            255,
            bytes,
            |offset| {
                assert!(offset < 2 << 20);
                Ok(match offset {
                    0 | 0x1f8000 => 0x1234_5678,
                    0x1f800c => 0x0080_0000, // Multifunction device on bus 255.
                    0x1ff000 => 0xabcd_5678,
                    0x1ff008 => 0x0c03_3000,
                    0xc | 0x1ff00c | 8 | 0x1f8008 => 0,
                    _ => u32::MAX,
                })
            },
            |f| {
                let a = f.address;
                found.push((a.segment, a.bus, a.device, a.function, f.device, f.class));
            },
        );
        assert_eq!(count, Ok(3));
        assert_eq!(
            found,
            [
                (7, 254, 0, 0, 0x1234, 0),
                (7, 255, 31, 0, 0x1234, 0),
                (7, 255, 31, 7, 0xabcd, 0x0c),
            ]
        );
    }
}

#[test]
fn invalid_window_is_rejected_before_access() {
    for (first, last, bytes) in [(2, 1, 2 << 20), (1, 2, (2 << 20) - 1)] {
        assert_eq!(
            inventory_ecam(
                0,
                first,
                last,
                bytes,
                |_| panic!("unexpected read"),
                |_| panic!("unexpected function")
            ),
            Err(ConfigError::InvalidOffset)
        );
    }
}

#[test]
fn read_error_is_not_an_absent_device() {
    assert_eq!(
        inventory_ecam(
            0,
            0,
            0,
            1 << 20,
            |_| Err(ConfigError::WrongFunction),
            |_| panic!("unexpected function")
        ),
        Err(ConfigError::WrongFunction)
    );
}
