use nieuw_os_usb_core::boot_interface::{self, Speed};
use nieuw_os_usb_core::security_key::{select, Endpoint, SecurityKey};

const KEYBOARD: &[&[u8]] = &[
    &[9, 4, 0, 0, 1, 3, 1, 1, 0],
    &[9, 0x21, 0x10, 1, 0, 1, 0x22, 63, 0],
    &[7, 5, 0x81, 3, 8, 0, 10],
];
const KEY: &[&[u8]] = &[
    &[9, 4, 1, 0, 2, 3, 0, 0, 0],
    &[9, 0x21, 0x10, 1, 0, 1, 0x22, 34, 0],
    &[7, 5, 0x04, 3, 64, 0, 2],
    &[7, 5, 0x84, 3, 64, 0, 2],
];

fn configuration(interfaces: &[&[&[u8]]]) -> Vec<u8> {
    let rest = interfaces.concat().concat();
    let length = (9 + rest.len()) as u16;
    let mut bytes = vec![9, 2, 0, 0, interfaces.len() as u8, 1, 0, 0x80, 15];
    bytes[2..4].copy_from_slice(&length.to_le_bytes());
    bytes.extend(rest);
    bytes
}

#[test]
fn a_key_is_found_alone_and_beside_a_keyboard() {
    let both = configuration(&[KEYBOARD, KEY]);
    let key = SecurityKey {
        configuration_value: 1,
        interface_number: 1,
        input: Endpoint {
            address: 0x84,
            interval: 2,
        },
        output: Endpoint {
            address: 0x04,
            interval: 2,
        },
    };
    for bytes in [&both, &configuration(&[KEY])] {
        for speed in [Speed::Full, Speed::High] {
            assert_eq!(select(bytes, speed), Some(key));
        }
        assert_eq!(select(bytes, Speed::Low), None);
    }
    assert!(boot_interface::select(&both, 0, Speed::Full).is_ok());
    assert_eq!(select(&configuration(&[KEYBOARD]), Speed::Full), None);
}

#[test]
fn every_other_form_is_refused() {
    // Descriptor, byte, value.
    for (descriptor, byte, value) in [
        (0, 3, 1), // not the default setting
        (0, 4, 1), // endpoints
        (0, 4, 3),
        (0, 5, 8), // storage
        (0, 6, 1),
        (0, 7, 1),
        (1, 5, 2), // more than one report descriptor
        (1, 6, 0x23),
        (1, 7, 6), // too short, and too long
        (1, 8, 5),
        (2, 2, 0x84), // two for input
        (2, 2, 0x00), // the control endpoint
        (2, 2, 0x14),
        (2, 3, 2), // bulk
        (2, 4, 32),
        (2, 5, 8), // more than one packet at a time
        (2, 6, 0),
        (3, 2, 0x04),
        (3, 2, 0x81), // the endpoint of the keyboard
        (3, 4, 63),
    ] {
        let mut changed: Vec<Vec<u8>> = KEY.iter().map(|part| part.to_vec()).collect();
        changed[descriptor][byte] = value;
        let changed: Vec<&[u8]> = changed.iter().map(Vec::as_slice).collect();
        let bytes = configuration(&[KEYBOARD, &changed]);
        assert_eq!(
            select(&bytes, Speed::Full),
            None,
            "{descriptor} {byte} {value}"
        );
    }
    // No report descriptor, one after the endpoints, and two.
    let [interface, hid, output, input] = KEY else {
        unreachable!()
    };
    for parts in [
        &[*interface, output, input][..],
        &[interface, output, input, hid],
        &[interface, hid, hid, output, input],
        &[interface, hid, output],
        &[interface, hid, output, input, input],
    ] {
        assert_eq!(select(&configuration(&[parts]), Speed::Full), None);
    }
}

#[test]
fn two_keys_in_one_device_are_refused() {
    let second: &[&[u8]] = &[
        &[9, 4, 2, 0, 2, 3, 0, 0, 0],
        KEY[1],
        &[7, 5, 0x05, 3, 64, 0, 2],
        &[7, 5, 0x85, 3, 64, 0, 2],
    ];
    assert!(select(&configuration(&[second]), Speed::Full).is_some());
    assert_eq!(select(&configuration(&[KEY, second]), Speed::Full), None);
    assert_eq!(
        select(&configuration(&[KEY, KEYBOARD, second]), Speed::Full),
        None
    );
    assert_eq!(select(&configuration(&[KEY, KEY]), Speed::Full), None);
}

#[test]
fn damage_after_the_key_is_seen_and_nothing_panics() {
    let bytes = configuration(&[KEY, KEYBOARD]);
    assert!(select(&bytes, Speed::Full).is_some());
    for length in 0..bytes.len() {
        let mut cut = bytes[..length].to_vec();
        assert_eq!(select(&cut, Speed::Full), None);
        if length >= 4 {
            // A cut between two interfaces is a whole configuration.
            cut[2..4].copy_from_slice(&(length as u16).to_le_bytes());
            let whole = [41, 50, 59, 66].contains(&length);
            assert_eq!(select(&cut, Speed::Full).is_some(), whole, "{length}");
        }
    }
    for at in 0..bytes.len() {
        for value in 0..=255 {
            let mut changed = bytes.clone();
            changed[at] = value;
            let _ = select(&changed, Speed::High);
        }
    }
}
