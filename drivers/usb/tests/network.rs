use nieuw_os_usb_core::boot_interface::Speed;
use nieuw_os_usb_core::network::*;

const ADDRESS: [u8; 6] = [0x02, 1, 2, 3, 4, 5];
const OTHER: [u8; 6] = [0x02, 1, 2, 3, 4, 6];

const HEAD: &[u8] = &[5, 0x24, 0, 0x10, 1];
const UNION: &[u8] = &[5, 0x24, 6, 0, 1];
const ETHERNET: &[u8] = &[13, 0x24, 15, 3, 0, 0, 0, 0, 0xea, 5, 0, 0, 0];
const NOTIFY: &[u8] = &[7, 5, 0x83, 3, 16, 0, 8];
const IDLE: &[u8] = &[9, 4, 1, 0, 0, 10, 0, 1, 0];
const DATA: &[u8] = &[9, 4, 1, 1, 2, 10, 0, 1, 0];
const INPUT: &[u8] = &[7, 5, 0x81, 2, 0, 2, 0];
const OUTPUT: &[u8] = &[7, 5, 0x02, 2, 0, 2, 0];

fn ncm(can: u8) -> Vec<Vec<u8>> {
    let mut parts: Vec<Vec<u8>> = [
        &[9, 4, 0, 0, 1, 2, 13, 0, 0],
        HEAD,
        UNION,
        ETHERNET,
        &[6, 0x24, 0x1a, 0, 1, 0],
        NOTIFY,
        IDLE,
        DATA,
        INPUT,
        OUTPUT,
    ]
    .iter()
    .map(|part: &&[u8]| part.to_vec())
    .collect();
    parts[4][5] = can;
    parts
}

fn ecm() -> Vec<Vec<u8>> {
    let mut parts = ncm(0);
    parts[0][6] = 6;
    parts.remove(4);
    parts
}

fn configuration(parts: &[Vec<u8>]) -> Vec<u8> {
    let rest = parts.concat();
    let mut bytes = vec![9, 2, 0, 0, 2, 2, 0, 0x80, 50];
    bytes[2..4].copy_from_slice(&((9 + rest.len()) as u16).to_le_bytes());
    bytes.extend(rest);
    bytes
}

fn found(parts: &[Vec<u8>]) -> Option<Network> {
    select(&configuration(parts), Speed::High)
}

/// The answer of an adapter: most bytes each way, and the places of table and frame.
fn parameters(input: u32, output: u32, divisor: u16, remainder: u16, alignment: u16) -> Vec<u8> {
    let mut bytes = vec![28, 0, 1, 0];
    bytes.extend(input.to_le_bytes());
    bytes.extend([4, 0, 0, 0, 4, 0, 0, 0]);
    bytes.extend(output.to_le_bytes());
    for value in [divisor, remainder, alignment, 0] {
        bytes.extend(value.to_le_bytes());
    }
    bytes
}

fn usual() -> Vec<u8> {
    parameters(16384, 16384, 4, 2, 4)
}

/// Does every step with a good answer and gives the requests.
fn run(adapter: &mut Adapter, answer: &[u8]) -> Vec<Control> {
    let mut controls = vec![];
    loop {
        match adapter.step().unwrap() {
            Step::Run => return controls,
            Step::Control(control) => {
                controls.push(control);
                let inward = control.setup()[0] & 0x80 != 0;
                let bytes = if inward { answer } else { &[] };
                adapter.finished(Outcome::Done(bytes)).unwrap();
            }
            Step::Open | Step::Close => adapter.finished(Outcome::Done(&[])).unwrap(),
        }
        assert!(controls.len() < 10);
    }
}

fn running(parts: &[Vec<u8>]) -> Adapter {
    let mut adapter = Adapter::new(found(parts).unwrap(), ADDRESS, 16384).unwrap();
    run(&mut adapter, &usual());
    adapter
}

fn frame(to: [u8; 6], length: usize) -> Vec<u8> {
    let mut frame: Vec<u8> = (0..length).map(|at| at as u8 | 1).collect();
    frame[..6].copy_from_slice(&to);
    frame
}

fn frames(adapter: &mut Adapter, bytes: &[u8]) -> Vec<Vec<u8>> {
    adapter.received(bytes);
    let mut all = vec![];
    while let Some(range) = adapter.frame(bytes) {
        all.push(bytes[range].to_vec());
    }
    assert_eq!(adapter.frame(bytes), None);
    all
}

/// A block with one table, straight after the header.
fn block(frames: &[Vec<u8>]) -> Vec<u8> {
    let table = 8 + 4 * (frames.len() + 1);
    let mut bytes = b"NCMH\x0c\0\0\0\0\0\x0c\0NCM0".to_vec();
    bytes.extend((table as u16).to_le_bytes());
    bytes.extend([0, 0]);
    let mut at = 12 + table;
    for frame in frames {
        bytes.extend((at as u16).to_le_bytes());
        bytes.extend((frame.len() as u16).to_le_bytes());
        at += frame.len();
    }
    bytes.extend([0; 4]);
    bytes.extend(frames.concat());
    let length = (bytes.len() as u16).to_le_bytes();
    bytes[8..10].copy_from_slice(&length);
    bytes
}

const NO_CABLE: [u8; 8] = [0xa1, 0, 0, 0, 0, 0, 0, 0];
const CABLE: [u8; 8] = [0xa1, 0, 1, 0, 0, 0, 0, 0];

#[test]
fn both_models_are_found() {
    let network = found(&ncm(3)).unwrap();
    assert_eq!(network.model, Model::Ncm);
    assert_eq!((network.control_interface, network.data_interface), (0, 1));
    assert_eq!((network.configuration_value, network.alternate), (2, 1));
    assert_eq!(
        (
            network.notify,
            network.notify_packet,
            network.notify_interval
        ),
        (0x83, 16, 8)
    );
    assert_eq!(
        (network.input, network.output, network.packet),
        (0x81, 0x02, 512)
    );
    assert_eq!(found(&ecm()).unwrap().model, Model::Ecm);

    let mut full = ecm();
    for at in [7, 8] {
        full[at][4..6].copy_from_slice(&64u16.to_le_bytes());
    }
    assert_eq!(found(&full), None);
    let network = select(&configuration(&full), Speed::Full).unwrap();
    assert_eq!(network.packet, 64);
    assert_eq!(select(&configuration(&full), Speed::Low), None);
    assert_eq!(select(&configuration(&ecm()), Speed::Full), None);
}

#[test]
fn a_later_setting_is_read_past() {
    let mut parts = ecm();
    parts.push(vec![9, 4, 1, 2, 1, 10, 0, 1, 0]);
    parts.push(vec![7, 5, 0x84, 1, 0, 2, 1]);
    assert_eq!(found(&parts), found(&ecm()));
}

#[test]
fn a_wrong_or_mixed_device_is_refused() {
    let changes: &[(usize, usize, u8)] = &[
        (0, 3, 1),    // no default setting of the control interface
        (0, 4, 2),    // an endpoint is missing
        (0, 5, 3),    // a keyboard
        (0, 6, 2),    // a modem
        (0, 7, 0xff), // commands of a vendor
        (3, 8, 0xe9), // frames of 1513 bytes
        (3, 2, 16),   // no Ethernet descriptor
        (4, 2, 0x1b), // no NCM descriptor
        (4, 4, 2),    // a later version
        (5, 2, 0x03), // the cable endpoint goes the other way
        (5, 3, 2),    // and is of another kind
        (5, 4, 7),    // or too small
        (5, 6, 0),    // or never asked
        (6, 2, 0),    // both interfaces have one number
        (6, 4, 1),    // the idle setting has an endpoint
        (7, 2, 2),    // a third interface
        (7, 3, 0),    // the idle setting twice
        (7, 4, 1),    // one endpoint too many
        (7, 5, 8),    // storage
        (8, 2, 0x01), // both bulk endpoints go out
        (8, 2, 0x83), // the address of the cable endpoint
        (8, 2, 0x80), // endpoint zero
        (8, 2, 0x91), // a reserved bit
        (8, 3, 3),    // not bulk
        (9, 5, 1),    // another packet than the other way
    ];
    assert!(found(&ncm(0)).is_some());
    for &(part, at, value) in changes {
        let mut parts = ncm(0);
        assert_ne!(parts[part][at], value);
        parts[part][at] = value;
        assert_eq!(found(&parts), None, "{part} {at}");
    }
    for part in [0, 3, 4, 5, 6, 7, 8, 9] {
        let mut less = ncm(0);
        less.remove(part);
        assert_eq!(found(&less), None, "without {part}");
        let mut twice = ncm(0);
        twice.insert(part, twice[part].clone());
        assert_eq!(found(&twice), None, "twice {part}");
    }
    let whole = configuration(&ncm(0));
    for (at, value) in [(2, 1), (4, 1), (4, 3), (5, 0)] {
        let mut bytes = whole.clone();
        bytes[at] = value;
        assert_eq!(select(&bytes, Speed::High), None);
    }
    for length in 0..whole.len() {
        assert_eq!(select(&whole[..length], Speed::High), None);
    }
}

#[test]
fn ncm_gets_our_address_and_sizes() {
    let mut adapter = Adapter::new(found(&ncm(0x0b)).unwrap(), ADDRESS, 8192).unwrap();
    let controls = run(&mut adapter, &usual());
    let sent: Vec<_> = controls.iter().map(|c| (c.setup(), c.data())).collect();
    assert_eq!(
        sent,
        [
            ([0xa1, 0x80, 0, 0, 0, 0, 28, 0], &[][..]),
            ([0x21, 0x86, 0, 0, 0, 0, 4, 0], &[0, 32, 0, 0]),
            ([0x21, 0x88, 0, 0, 0, 0, 2, 0], &[0xea, 5]),
            ([0x21, 0x82, 0, 0, 0, 0, 6, 0], &ADDRESS),
            ([0x21, 0x43, 0x0e, 0, 0, 0, 0, 0], &[]),
        ]
    );
    assert!(adapter.reachable());
    assert_eq!(adapter.receive_bytes(), 8192);

    // A smaller adapter decides.
    let mut adapter = Adapter::new(found(&ncm(0)).unwrap(), ADDRESS, 8192).unwrap();
    let controls = run(&mut adapter, &parameters(3000, 2048, 4, 2, 4));
    assert_eq!(controls[1].data(), &[0xb8, 11, 0, 0]);
    assert_eq!(adapter.receive_bytes(), 3000);
    assert_eq!(controls.len(), 2);
    assert!(!adapter.reachable());
}

#[test]
fn an_adapter_that_keeps_its_address_is_asked_for_every_frame() {
    let mut adapter = Adapter::new(found(&ecm()).unwrap(), ADDRESS, 2048).unwrap();
    assert_eq!(adapter.step(), Ok(Step::Open));
    let controls = run(&mut adapter, &[]);
    assert_eq!(controls.len(), 1);
    assert_eq!(controls[0].setup(), [0x21, 0x43, 0x0f, 0, 0, 0, 0, 0]);
    assert!(adapter.reachable());

    // It refuses both the address and the filter: used, but the caller can know.
    let mut adapter = Adapter::new(found(&ncm(0x0b)).unwrap(), ADDRESS, 2048).unwrap();
    let mut filter = None;
    while adapter.step() != Ok(Step::Run) {
        let answer = usual();
        let outcome = match adapter.step().unwrap() {
            Step::Control(control) if control.setup()[1] == 0x80 => Outcome::Done(&answer),
            Step::Control(control) if control.setup()[1] == 0x86 => Outcome::Done(&[]),
            Step::Control(control) => {
                filter = Some(control.setup()[2]);
                Outcome::Stalled
            }
            _ => Outcome::Done(&[]),
        };
        adapter.finished(outcome).unwrap();
    }
    assert_eq!(filter, Some(0x0f));
    assert!(!adapter.reachable());
}

#[test]
fn only_an_address_that_a_computer_may_choose() {
    let network = found(&ecm()).unwrap();
    for first in [0x00, 0x01, 0x03] {
        assert!(Adapter::new(network, [first, 1, 2, 3, 4, 5], 2048).is_none());
    }
    assert!(Adapter::new(network, ADDRESS, 2047).is_none());
}

#[test]
fn a_failure_ends_the_adapter() {
    let fresh = || Adapter::new(found(&ncm(0x0b)).unwrap(), ADDRESS, 2048).unwrap();
    for outcome in [
        Outcome::Failed,
        Outcome::Stalled,
        Outcome::Done(&[0; 27]),
        Outcome::Done(&[0; 28]),
    ] {
        let mut adapter = fresh();
        assert_eq!(adapter.finished(outcome), Err(Gone::Broken));
        assert_eq!(adapter.step(), Err(Gone::Broken));
        assert_eq!(adapter.finished(Outcome::Done(&[])), Err(Gone::Broken));
        assert_eq!(adapter.link(), Link::Down);
    }
    for answer in [
        parameters(2047, 16384, 4, 2, 4),
        parameters(16384, 1541, 4, 2, 4),
        parameters(16384, 16384, 0, 0, 4),
        parameters(16384, 16384, 4, 4, 4),
        parameters(16384, 16384, 4, 2, 2),
        parameters(16384, 16384, 4, 2, 12),
        parameters(16384, 16384, 4, 2, 4096),
        parameters(16384, 16384, 8192, 8000, 4),
    ] {
        assert_eq!(fresh().finished(Outcome::Done(&answer)), Err(Gone::Blocks));
    }
    let mut adapter = running(&ncm(0));
    assert_eq!(adapter.finished(Outcome::Done(&[])), Err(Gone::Order));
    assert_eq!(adapter.pack(&frame(OTHER, 60), &mut [0; SEND_BYTES]), None);
}

#[test]
fn a_sent_block_has_the_places_that_the_adapter_asked_for() {
    for (divisor, remainder, alignment) in [
        (4, 2, 4),
        (4, 0, 4),
        (1, 0, 4),
        (32, 0, 64),
        (2048, 14, 8),
        (2048, 2047, 4),
        (3, 2, 512),
    ] {
        let mut adapter = Adapter::new(found(&ncm(0)).unwrap(), ADDRESS, 2048).unwrap();
        run(
            &mut adapter,
            &parameters(2048, 16384, divisor, remainder, alignment),
        );
        for (sequence, length) in [14, 59, 60, 470, 482, 484, 486, 994, 1513, 1514]
            .into_iter()
            .enumerate()
        {
            let sent = frame(ADDRESS, length);
            let mut output = [0xff; SEND_BYTES];
            let size = adapter.pack(&sent, &mut output).unwrap();
            let bytes = &output[..size];
            let word = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
            assert_ne!(size % 512, 0);
            assert_eq!((word(6), word(8)), (sequence as u16, size as u16));
            assert_eq!(word(10) % alignment, 0);
            assert_eq!((word(word(10) as usize + 8) + 14) % divisor, remainder);
            // Our own reader takes it, and the filled part is zero.
            let back = frames(&mut adapter, bytes);
            assert_eq!(back.len(), 1);
            assert_eq!(back[0][..length], sent);
            assert_eq!(back[0].len(), length.max(60));
            assert!(back[0][length..].iter().all(|byte| *byte == 0));
        }
    }
}

#[test]
fn a_block_of_the_greatest_size_gets_no_extra_byte() {
    // The frame starts at 2070 and ends at 3584, which is seven whole packets.
    for (most, size) in [(3584, 3584), (3585, 3585), (16384, 3585)] {
        let mut adapter = Adapter::new(found(&ncm(0)).unwrap(), ADDRESS, 2048).unwrap();
        run(&mut adapter, &parameters(2048, most, 2084, 0, 4));
        let packed = adapter.pack(&frame(OTHER, 1514), &mut [0; SEND_BYTES]);
        assert_eq!(packed, Some(size));
    }
}

#[test]
fn ecm_sends_one_frame_in_each_transfer() {
    let mut adapter = running(&ecm());
    for (length, size) in [
        (13, None),
        (14, Some(60)),
        (512, Some(513)),
        (1024, Some(1025)),
        (1514, Some(1514)),
        (1515, None),
    ] {
        let mut output = [0xff; SEND_BYTES];
        let sent = frame(OTHER, length);
        assert_eq!(adapter.pack(&sent, &mut output), size);
        if let Some(size) = size {
            assert_eq!(output[..length], sent);
            assert!(output[length..size].iter().all(|byte| *byte == 0));
            assert!(output[size..].iter().all(|byte| *byte == 0xff));
        }
    }
}

#[test]
fn frames_for_others_and_of_a_wrong_length_are_left_out() {
    let everybody = [0xff; 6];
    for parts in [ncm(0), ecm()] {
        let mut adapter = running(&parts);
        let list = [
            frame(ADDRESS, 14),
            frame(everybody, 1514),
            frame(OTHER, 60),
            frame(ADDRESS, 13),
            frame(ADDRESS, 1515),
        ];
        let mut got = vec![];
        if parts.len() == 10 {
            got = frames(&mut adapter, &block(&list));
        } else {
            for one in &list {
                got.extend(frames(&mut adapter, one));
            }
        }
        assert_eq!(got, list[..2]);
        assert_eq!(adapter.dropped(), 3);
        assert!(frames(&mut adapter, &[]).is_empty());
        assert_eq!(adapter.dropped(), 3);
    }
}

#[test]
fn a_wrong_block_gives_nothing_more() {
    let good = block(&[frame(ADDRESS, 60), frame(ADDRESS, 61)]);
    let mut adapter = running(&ncm(0));
    assert_eq!(frames(&mut adapter, &good).len(), 2);
    let word = |at: usize, value: u16| {
        let mut bytes = good.clone();
        bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
        bytes
    };
    let none = [
        good[..11].to_vec(),
        good[..good.len() - 1].to_vec(),
        word(0, 0),
        word(4, 16),
        word(8, 20),
        word(10, 8),
        word(10, 14),
        word(10, 0xfffc),
        word(12, 0),
        word(14, u16::from_le_bytes(*b"M1")),
        word(16, 12),
        word(16, 18),
        word(16, 0xfffc),
        word(20, 11),
        word(20, 0xffff),
    ];
    for (at, bytes) in none.iter().enumerate() {
        let before = adapter.dropped();
        assert!(frames(&mut adapter, bytes).is_empty(), "{at}");
        assert_eq!(adapter.dropped(), before + 1, "{at}");
    }
    // The first frame was already given when the second one proves to be wrong.
    assert_eq!(frames(&mut adapter, &word(24, 11)).len(), 1);
    // Without its own length the block is as long as the transfer, and an empty one is normal.
    assert_eq!(frames(&mut adapter, &word(8, 0)).len(), 2);
    let before = adapter.dropped();
    assert!(frames(&mut adapter, &word(20, 0)).is_empty());
    assert!(frames(&mut adapter, &word(10, 0)).is_empty());
    assert_eq!(adapter.dropped(), before);
}

#[test]
fn tables_and_frames_are_counted() {
    let mut adapter = running(&ncm(0));
    // A table that points to itself.
    let mut bytes = block(&[frame(ADDRESS, 60)]);
    bytes[18] = 12;
    assert_eq!(frames(&mut adapter, &bytes).len(), 16);
    assert_eq!(adapter.dropped(), 1);
    // One frame, named very often.
    let mut bytes = block(&vec![frame(ADDRESS, 14); 100]);
    for at in 0..100 {
        bytes.copy_within(20..24, 20 + 4 * at);
    }
    assert_eq!(frames(&mut adapter, &bytes).len(), 64);
    assert_eq!(adapter.dropped(), 2);
}

#[test]
fn the_cable_decides() {
    let mut adapter = running(&ncm(0));
    assert_eq!(adapter.link(), Link::Unknown);
    let sent = frame(OTHER, 60);
    let bytes = block(&[frame(ADDRESS, 60)]);
    let mut output = [0; SEND_BYTES];
    assert!(adapter.pack(&sent, &mut output).is_some());

    // No cable from the start: nothing to throw away.
    adapter.notified(&NO_CABLE);
    assert_eq!(
        (adapter.link(), adapter.step()),
        (Link::Down, Ok(Step::Run))
    );
    assert!(adapter.pack(&sent, &mut output).is_none());
    assert!(frames(&mut adapter, &bytes).is_empty());

    adapter.notified(&CABLE);
    assert_eq!(adapter.link(), Link::Up);
    assert!(adapter.pack(&sent, &mut output).is_some());

    // It comes out in the middle of a block: the rest is gone and the adapter starts again.
    adapter.received(&bytes);
    adapter.notified(&NO_CABLE);
    assert_eq!(adapter.frame(&bytes), None);
    assert_eq!(adapter.step(), Ok(Step::Close));
    adapter.notified(&CABLE);
    assert_eq!(adapter.link(), Link::Down);
    run(&mut adapter, &usual());
    assert_eq!(adapter.link(), Link::Down);
    adapter.notified(&CABLE);
    adapter.pack(&sent, &mut output).unwrap();
    assert_eq!(output[6..8], [0, 0]);
}

#[test]
fn a_cable_that_comes_out_during_a_request_waits_for_its_end() {
    let mut adapter = Adapter::new(found(&ecm()).unwrap(), ADDRESS, 2048).unwrap();
    adapter.finished(Outcome::Done(&[])).unwrap();
    adapter.notified(&CABLE);
    adapter.notified(&NO_CABLE);
    assert!(matches!(adapter.step(), Ok(Step::Control(_))));
    adapter.finished(Outcome::Done(&[])).unwrap();
    assert_eq!(adapter.step(), Ok(Step::Close));
    adapter.finished(Outcome::Done(&[])).unwrap();
    assert_eq!(adapter.step(), Ok(Step::Open));
}

#[test]
fn only_a_whole_notification_of_the_adapter_counts() {
    let mut adapter = running(&ecm());
    for length in 0..8 {
        adapter.notified(&CABLE[..length]);
    }
    for (at, value) in [(0, 0x21), (1, 1), (2, 2), (4, 1)] {
        let mut wrong = CABLE;
        wrong[at] = value;
        adapter.notified(&wrong);
    }
    assert_eq!(adapter.link(), Link::Unknown);
    // The speed comes in two packets of eight bytes: the second one is not read as a message.
    let speed = [0xa1, 0x2a, 0, 0, 0, 0, 8, 0];
    adapter.notified(&speed);
    adapter.notified(&CABLE);
    assert_eq!(adapter.link(), Link::Unknown);
    adapter.notified(&[speed, CABLE].concat());
    adapter.notified(&CABLE);
    assert_eq!(adapter.link(), Link::Up);
}

/// Small generator, so that a failure can be repeated.
fn random(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

#[test]
fn random_bytes_never_reach_outside_a_block() {
    let mut state = 0x9e37_79b9_7f4a_7c15;
    let whole = configuration(&ncm(0x0b));
    let good = block(&[frame(ADDRESS, 60), frame(ADDRESS, 300), frame(OTHER, 60)]);
    let mut adapter = running(&ncm(0));
    let (mut selected, mut given) = (0, 0);
    for _ in 0..200_000 {
        let change = |bytes: &[u8], most: usize, state: &mut u64| {
            let mut bytes = bytes.to_vec();
            for _ in 0..=random(state) % 3 {
                let at = random(state) as usize % most;
                bytes[at] = random(state) as u8;
            }
            bytes
        };
        let bytes = change(&whole, whole.len(), &mut state);
        selected += usize::from(select(&bytes, Speed::High).is_some());

        let bytes = change(&good, 40, &mut state);
        adapter.received(&bytes);
        let mut count = 0;
        while let Some(range) = adapter.frame(&bytes) {
            assert!((14..=1514).contains(&range.len()) && range.end <= bytes.len());
            count += 1;
            assert!(count <= 64);
        }
        given += count;

        let mut other = Adapter::new(found(&ncm(0x0b)).unwrap(), ADDRESS, 2048).unwrap();
        let answer = change(&usual(), 28, &mut state);
        if other.finished(Outcome::Done(&answer)).is_ok() {
            run(&mut other, &[]);
            let size = other
                .pack(&frame(OTHER, 1514), &mut [0; SEND_BYTES])
                .unwrap();
            assert!(size <= SEND_BYTES);
        }
        let packet = random(&mut state).to_le_bytes();
        other.notified(&packet[..random(&mut state) as usize % 9]);
    }
    assert!(selected > 1000 && given > 1000);
}

#[test]
fn the_adapter_of_qemu_is_found_in_its_second_configuration() {
    // Read from `usb-net` of QEMU 8.2 on 1 January 2027. Its first configuration has a protocol
    // of a vendor.
    let first = [
        9, 2, 67, 0, 2, 2, 9, 0xc0, 50, 9, 4, 0, 0, 1, 2, 2, 255, 6, 5, 36, 0, 16, 1, 5, 36, 1, 0,
        1, 4, 36, 2, 0, 5, 36, 6, 0, 1, 7, 5, 0x81, 3, 16, 0, 32, 9, 4, 1, 0, 2, 10, 0, 0, 4, 7, 5,
        0x82, 2, 64, 0, 0, 7, 5, 2, 2, 64, 0, 0,
    ];
    let second = [
        9, 2, 80, 0, 2, 1, 7, 0xc0, 50, 9, 4, 0, 0, 1, 2, 6, 0, 5, 5, 36, 0, 16, 1, 5, 36, 6, 0, 1,
        13, 36, 15, 3, 0, 0, 0, 0, 0xea, 5, 0, 0, 0, 7, 5, 0x81, 3, 16, 0, 32, 9, 4, 1, 0, 0, 10,
        0, 0, 0, 9, 4, 1, 1, 2, 10, 0, 0, 4, 7, 5, 0x82, 2, 64, 0, 0, 7, 5, 2, 2, 64, 0, 0,
    ];
    assert_eq!(select(&first, Speed::Full), None);
    let network = select(&second, Speed::Full).unwrap();
    assert_eq!(
        (network.model, network.configuration_value),
        (Model::Ecm, 1)
    );
    assert_eq!((network.input, network.output), (0x82, 2));
}
