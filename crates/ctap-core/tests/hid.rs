use ctap_core::hid::*;
use std::hash::{BuildHasher, RandomState};
use std::sync::LazyLock;

/// New in each run, as for a real key.
static NONCE: LazyLock<[u8; 8]> = LazyLock::new(|| RandomState::new().hash_one(0).to_be_bytes());

/// A packet as a key sends it.
fn packet(channel: u32, head: &[u8], data: &[u8]) -> [u8; PACKET] {
    let mut packet = [0; PACKET];
    packet[..4].copy_from_slice(&channel.to_be_bytes());
    packet[4..4 + head.len()].copy_from_slice(head);
    packet[4 + head.len()..][..data.len()].copy_from_slice(data);
    packet
}

fn opened(channel: u32, capabilities: u8, nonce: [u8; 8]) -> Result<Option<Channel>, Error> {
    let mut answer = nonce.to_vec();
    answer.extend(channel.to_be_bytes());
    answer.extend([2, 5, 8, 0, capabilities]);
    let mut receiver = Receiver::opening();
    let packet = packet(0xffff_ffff, &[0x86, 0, 17], &answer);
    assert_eq!(receiver.push(&packet), Ok(Progress::Complete));
    receiver.channel(&NONCE)
}

fn channel() -> Channel {
    opened(0x0102_0304, 0x0d, *NONCE).unwrap().unwrap()
}

/// The packets of a key that answers with `message`.
fn answer(message: &[u8]) -> Vec<[u8; PACKET]> {
    let length = (message.len() as u16).to_be_bytes();
    let (first, rest) = message.split_at(message.len().min(57));
    let mut packets = vec![packet(0x0102_0304, &[0x90, length[0], length[1]], first)];
    for (sequence, part) in rest.chunks(59).enumerate() {
        packets.push(packet(0x0102_0304, &[sequence as u8], part));
    }
    packets
}

#[test]
fn a_channel_comes_only_from_the_right_answer() {
    let question: Vec<_> = open(&NONCE).unwrap().collect();
    assert_eq!(question, [packet(0xffff_ffff, &[0x86, 0, 8], &*NONCE)]);
    assert!(opened(7, 0x04, *NONCE).unwrap().is_some());
    assert_eq!(opened(7, 0x04, NONCE.map(|byte| !byte)), Ok(None));
    assert_eq!(opened(7, 0x01, *NONCE), Err(Error::NoCbor));
    assert_eq!(opened(0, 0x04, *NONCE), Err(Error::Malformed));
    assert_eq!(opened(0xffff_ffff, 0x04, *NONCE), Err(Error::Malformed));
    // An answer that ends before the capabilities.
    let mut receiver = Receiver::opening();
    let short = packet(0xffff_ffff, &[0x86, 0, 16], &*NONCE);
    assert_eq!(receiver.push(&short), Ok(Progress::Complete));
    assert_eq!(receiver.channel(&NONCE), Err(Error::Malformed));
    assert_eq!(Receiver::opening().channel(&NONCE), Err(Error::Command));
}

#[test]
fn messages_of_every_length_arrive_whole() {
    let message: Vec<u8> = (0..MAX_RECEIVE).map(|at| (at * 7) as u8).collect();
    for length in (0..=130).chain([MAX_SEND, MAX_RECEIVE - 1, MAX_RECEIVE]) {
        let mut receiver = Receiver::answer(channel());
        let packets = answer(&message[..length]);
        if length <= MAX_SEND {
            let sent: Vec<_> = request(channel(), &message[..length]).unwrap().collect();
            assert_eq!(sent, packets, "{length}");
        }
        let (last, first) = packets.split_last().unwrap();
        for packet in first {
            assert_eq!(receiver.push(packet), Ok(Progress::More));
            assert_eq!(receiver.message(), None);
        }
        assert_eq!(receiver.push(last), Ok(Progress::Complete));
        assert_eq!(receiver.message(), Some(&message[..length]));
        // Nothing is added to a complete message.
        assert!(receiver.push(last).is_err());
    }
    assert_eq!(
        request(channel(), &[0; MAX_SEND + 1]).err(),
        Some(Error::TooLong)
    );
}

#[test]
fn waiting_and_other_channels_change_nothing() {
    let mut receiver = Receiver::answer(channel());
    let packets = answer(&[9; 100]);
    assert_eq!(
        receiver.push(&packet(0x0102_0304, &[0xbb, 0, 1], &[1])),
        Ok(Progress::Processing)
    );
    assert_eq!(
        receiver.push(&packet(0x0102_0304, &[0xbb, 0, 1], &[2])),
        Ok(Progress::Touch)
    );
    // The rest of an earlier message.
    assert_eq!(receiver.push(&packets[1]), Ok(Progress::Other));
    assert_eq!(receiver.push(&packets[0]), Ok(Progress::More));
    let other = packet(0x0102_0305, &[0x90, 0, 1], &[1]);
    assert_eq!(receiver.push(&other), Ok(Progress::Other));
    assert_eq!(receiver.push(&packets[1]), Ok(Progress::Complete));
    assert_eq!(receiver.message(), Some(&[9; 100][..]));
}

#[test]
fn false_packets_end_the_message() {
    let first = answer(&[9; 200]);
    let after = |packets: &[[u8; PACKET]]| {
        let mut receiver = Receiver::answer(channel());
        let (last, before) = packets.split_last().unwrap();
        for packet in before {
            assert_eq!(receiver.push(packet), Ok(Progress::More));
        }
        receiver.push(last)
    };
    // The right packet after an error does not save the message.
    let mut receiver = Receiver::answer(channel());
    for packet in [first[0], first[2], first[1], first[2], first[3]] {
        let _ = receiver.push(&packet);
    }
    assert_eq!(receiver.push(&first[0]), Err(Error::Sequence));
    assert_eq!(receiver.message(), None);
    let one = |head: &[u8], data: &[u8]| after(&[packet(0x0102_0304, head, data)]);
    // Skipped, repeated, and a new start in the middle.
    assert_eq!(after(&[first[0], first[2]]), Err(Error::Sequence));
    assert_eq!(after(&[first[0], first[1], first[1]]), Err(Error::Sequence));
    assert_eq!(after(&[first[0], first[0]]), Err(Error::Sequence));
    assert_eq!(one(&[0x90, 0x08, 0x01], &[]), Err(Error::TooLong));
    assert_eq!(one(&[0x90, 0xff, 0xff], &[]), Err(Error::TooLong));
    assert_eq!(one(&[0x83, 0, 1], &[]), Err(Error::Command));
    assert_eq!(one(&[0xbf, 0, 1], &[6]), Err(Error::Key(6)));
    assert_eq!(one(&[0xbf, 0, 2], &[6]), Err(Error::Command));
    assert_eq!(one(&[0xbb, 0, 1], &[3]), Err(Error::Malformed));
    assert_eq!(one(&[0xbb, 0, 2], &[1]), Err(Error::Malformed));
    // Waiting has no meaning before there is a channel.
    let waiting = packet(0xffff_ffff, &[0xbb, 0, 1], &[1]);
    assert_eq!(Receiver::opening().push(&waiting), Err(Error::Command));
}

#[test]
fn cancel_has_no_data() {
    let packets: Vec<_> = cancel(channel()).unwrap().collect();
    assert_eq!(packets, [packet(0x0102_0304, &[0x91, 0, 0], &[])]);
}

#[test]
fn a_key_may_end_a_message_halfway() {
    let mut receiver = Receiver::answer(channel());
    assert_eq!(receiver.push(&answer(&[9; 100])[0]), Ok(Progress::More));
    let error = packet(0x0102_0304, &[0xbf, 0, 1], &[5]);
    assert_eq!(receiver.push(&error), Err(Error::Key(5)));
}
