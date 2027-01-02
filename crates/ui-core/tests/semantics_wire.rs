//! The way of a tree from an application to the compositor (U04 S3): whole trees, limits,
//! senders and malformed messages.
use ui_core::semantics::{wire::*, *};

const APP: u64 = 40;
const WINDOW: Active = Active {
    process: APP,
    epoch: 3,
    size: (800, 600),
};

/// A valid tree of exactly `length` bytes, whose texts depend on `mark`: a root of 35
/// bytes after the count, and nodes of 37 bytes and a value.
fn tree(length: usize, mark: char) -> Vec<u8> {
    let rest = length - 2 - 35;
    let count = rest.div_ceil(37 + MAX_VALUE);
    let text = mark.to_string().repeat(MAX_VALUE);
    let mut nodes = vec![Node {
        id: 1,
        role: Role::Window,
        ..Node::default()
    }];
    nodes.extend((0..count).map(|at| {
        let size = rest / count + usize::from(at < rest % count);
        Node {
            id: at as u32 + 2,
            parent: 1,
            value: Some(&text[..size - 37]),
            ..Node::default()
        }
    }));
    let mut out = vec![0; length];
    assert_eq!(encode(&nodes, WINDOW.size, &mut out), Ok(length));
    out
}

struct Room(Box<[u8; ROOM]>);
impl Room {
    fn new() -> Self {
        Self(Box::new([0; ROOM]))
    }
    fn desk(&mut self) -> Desk<'_> {
        let mut desk = Desk::new(&mut self.0);
        desk.show(Some(WINDOW));
        desk.received(true);
        desk
    }
}

/// Sends until the end, and says how it ended and after how many messages.
fn send(desk: &mut Desk, now: u64, body: &[u8], generation: u64) -> (Progress, usize) {
    let mut sending = Sending::new(body, WINDOW.epoch, generation).unwrap();
    for count in 1.. {
        let (message, length) = sending.message();
        assert!(length <= MESSAGE);
        let answer = desk.accept(APP, now, &message[..length]).unwrap();
        match sending.answer(&answer).unwrap() {
            Progress::Next => {}
            end => return (end, count),
        }
    }
    unreachable!()
}
fn first(body: &[u8], generation: u64) -> Vec<u8> {
    let (message, length) = (Sending::new(body, WINDOW.epoch, generation).unwrap()).message();
    message[..length].to_vec()
}
fn status(answer: Option<[u8; HEADER]>) -> u32 {
    u32::from_le_bytes(answer.unwrap()[44..].try_into().unwrap())
}

#[test]
fn a_tree_of_any_size_arrives_whole_and_replaces_the_one_before() {
    let mut room = Room::new();
    let mut desk = room.desk();
    let (mut now, mut generation) = (0, 0);
    for length in [CHUNK - 1, CHUNK, CHUNK + 1, 2 * CHUNK, 9_999, 300] {
        let body = tree(length, 'a');
        assert_eq!(body.len(), length);
        generation += 1;
        let sent = send(&mut desk, now, &body, generation);
        assert_eq!(sent, (Progress::Whole, length.div_ceil(CHUNK)));
        assert_eq!(desk.tree(), body);
        now += PAUSE;
    }
    // Nothing of the longer tree stays behind the last one.
    assert!(room.0[300..].iter().all(|b| *b == 0));
}

#[test]
fn the_limit_of_a_tree_holds_on_both_sides() {
    let mut room = Room::new();
    let mut desk = room.desk();
    let body = tree(ROOM, 'a');
    assert_eq!(body.len(), ROOM);
    assert_eq!(send(&mut desk, 0, &body, 1).0, Progress::Whole);
    assert_eq!(desk.tree(), body);
    for (length, generation, error) in [
        (0, 1, Error::Size),
        (ROOM + 1, 1, Error::Size),
        (9, 0, Error::Generation),
    ] {
        let bytes = vec![0; length];
        let refused = Sending::new(&bytes, WINDOW.epoch, generation);
        assert_eq!(refused.err(), Some(error));
    }
    // A sender that does not keep to it.
    let mut message = first(&body, 2);
    message[44..48].copy_from_slice(&(ROOM as u32 + 1).to_le_bytes());
    let answer = desk.accept(APP, PAUSE, &message);
    assert_eq!(status(answer), Status::Refused as u32);
    assert!(desk.tree().is_empty());
}

#[test]
fn only_the_process_of_the_active_window_at_its_present_size_is_heard() {
    let mut room = Room::new();
    let mut desk = room.desk();
    let body = tree(300, 'a');
    assert_eq!(send(&mut desk, 0, &body, 1).0, Progress::Whole);
    // Between two pieces of the application, which goes on after it (N-A1).
    let mut sending = Sending::new(&body, WINDOW.epoch, 2).unwrap();
    let (message, length) = sending.message();
    let answer = desk.accept(APP, PAUSE, &message[..length]).unwrap();
    assert_eq!(sending.answer(&answer), Some(Progress::Next));
    let (next, length) = sending.message();
    for sender in [0, APP + 1] {
        for message in [&first(&body, 9), &next[..length]] {
            let answer = desk.accept(sender, PAUSE, message);
            assert_eq!(status(answer), Status::Away as u32);
        }
    }
    let mut old = first(&body, 9);
    old[16] += 1;
    assert_eq!(status(desk.accept(APP, PAUSE, &old)), Status::Away as u32);
    let answer = desk.accept(APP, PAUSE, &next[..length]).unwrap();
    assert_eq!(sending.answer(&answer), Some(Progress::Whole));
}

#[test]
fn another_window_another_size_and_a_lock_erase_everything() {
    for other in [
        None,
        Some(Active {
            process: APP + 1,
            ..WINDOW
        }),
        Some(Active { epoch: 4, ..WINDOW }),
        Some(Active {
            size: (800, 599),
            ..WINDOW
        }),
    ] {
        let mut room = Room::new();
        let mut desk = room.desk();
        let body = tree(300, 'a');
        assert_eq!(send(&mut desk, 0, &body, 1).0, Progress::Whole);
        desk.show(Some(WINDOW));
        desk.received(true);
        assert_eq!(desk.tree(), body, "the same window keeps its tree");
        desk.show(other);
        assert!(desk.tree().is_empty());
        // Also one that is half on its way.
        desk.show(Some(WINDOW));
        desk.received(true);
        let half = first(&body, 1);
        assert_eq!(status(desk.accept(APP, 0, &half)), Status::Taken as u32);
        desk.show(other);
        assert!(room.0.iter().all(|b| *b == 0));
    }
    // Back in front, its next piece does not finish the old tree, and a new one arrives.
    let mut room = Room::new();
    let mut desk = room.desk();
    let body = tree(300, 'a');
    let mut sending = Sending::new(&body, WINDOW.epoch, 1).unwrap();
    let (message, length) = sending.message();
    let answer = desk.accept(APP, 0, &message[..length]).unwrap();
    assert_eq!(sending.answer(&answer), Some(Progress::Next));
    desk.show(None);
    let (next, length) = sending.message();
    let locked = desk.accept(APP, 0, &next[..length]).unwrap();
    assert_eq!(status(Some(locked)), Status::Away as u32);
    desk.show(Some(WINDOW));
    desk.received(true);
    let late = desk.accept(APP, 0, &next[..length]).unwrap();
    assert_eq!(sending.answer(&late), Some(Progress::Refused));
    assert!(desk.tree().is_empty());
    assert_eq!(send(&mut desk, PAUSE, &body, 2).0, Progress::Whole);
}

#[test]
fn what_waited_before_the_window_came_back_does_not_count() {
    let body = tree(100, 'a');
    let piece = first(&body, 1);
    let mut room = Room::new();
    let mut desk = room.desk();
    desk.show(None);
    desk.show(Some(WINDOW));
    // Each of the sixteen that fit in the queue may be from before; the next one is not.
    for _ in 0..QUEUE {
        desk.received(false);
        assert_eq!(
            status(desk.accept(APP, 9, &piece)),
            Status::Soon as u32,
            "a piece from before the lock"
        );
        assert!(desk.tree().is_empty());
    }
    desk.received(false);
    assert_eq!(status(desk.accept(APP, 9, &piece)), Status::Taken as u32);
    assert_eq!(desk.tree(), body);
    // An empty queue settles it at once.
    desk.show(None);
    desk.show(Some(WINDOW));
    desk.received(true);
    assert_eq!(status(desk.accept(APP, 9, &piece)), Status::Taken as u32);
}

#[test]
fn a_piece_too_many_ends_the_tree_of_the_active_window_only() {
    let body = tree(300, 'a');
    let mut room = Room::new();
    let mut desk = room.desk();
    assert_eq!(send(&mut desk, 0, &body, 1).0, Progress::Whole);
    desk.extra(APP + 1, 9);
    assert_eq!(desk.tree(), body);
    desk.extra(APP, 9);
    assert!(desk.tree().is_empty());
    assert_eq!(send(&mut desk, 9 + PAUSE - 1, &body, 2).0, Progress::Soon);
    assert_eq!(send(&mut desk, 9 + PAUSE, &body, 2).0, Progress::Whole);
}

#[test]
fn the_next_tree_waits_and_a_tree_on_its_way_does_not() {
    let mut room = Room::new();
    let mut desk = room.desk();
    let (one, two) = (tree(300, 'a'), tree(300, 'b'));
    assert_eq!(send(&mut desk, 7, &one, 1).0, Progress::Whole);
    assert_eq!(send(&mut desk, 7 + PAUSE - 1, &two, 2), (Progress::Soon, 1));
    assert_eq!(desk.tree(), one);
    assert_eq!(PAUSE, 5, "50 ms");
    // An unfinished tree costs the same wait, and the next one erases it.
    let begun = desk.accept(APP, 7 + PAUSE, &first(&one, 2));
    assert_eq!(status(begun), Status::Taken as u32);
    assert!(desk.tree().is_empty());
    assert_eq!(send(&mut desk, 7 + PAUSE, &two, 3), (Progress::Soon, 1));
    assert_eq!(send(&mut desk, 7 + 2 * PAUSE, &two, 3).0, Progress::Whole);
    assert_eq!(desk.tree(), two);
    // The wait counts from the last piece, not from the first.
    let mut sending = Sending::new(&one, WINDOW.epoch, 4).unwrap();
    for (now, progress) in [(100, Progress::Next), (110, Progress::Whole)] {
        let (message, length) = sending.message();
        let answer = desk.accept(APP, now, &message[..length]).unwrap();
        assert_eq!(sending.answer(&answer), Some(progress));
    }
    assert_eq!(send(&mut desk, 114, &two, 5).0, Progress::Soon);
    assert_eq!(send(&mut desk, 115, &two, 5).0, Progress::Whole);
}

#[test]
fn a_later_piece_keeps_to_the_length_of_the_first() {
    let mut room = Room::new();
    let mut desk = room.desk();
    let body = tree(300, 'a');
    let mut sending = Sending::new(&body, WINDOW.epoch, 1).unwrap();
    let (message, length) = sending.message();
    let answer = desk.accept(APP, 0, &message[..length]).unwrap();
    assert_eq!(sending.answer(&answer), Some(Progress::Next));
    let (next, length) = sending.message();
    let mut longer = next[..length].to_vec();
    longer[44] += 1;
    let answer = desk.accept(APP, 0, &longer);
    assert_eq!(status(answer), Status::Refused as u32);
    assert!(room.0.iter().all(|b| *b == 0));
}

#[test]
fn a_tree_that_breaks_a_rule_leaves_nothing_and_costs_the_same_wait() {
    let mut room = Room::new();
    let mut desk = room.desk();
    let good = tree(300, 'a');
    // A secret with a value (N-A7): the last node, whose states follow its two numbers.
    let mut secret = good.clone();
    let node = 2 + 35;
    let states = States::SENSITIVE.bits().to_le_bytes();
    secret[node + 8..node + 12].copy_from_slice(&states);
    assert_eq!(check(&secret, WINDOW.size), Err(Error::Sensitive));
    let short = good[..299].to_vec();
    let mut now = 0;
    for (generation, bad) in [(2, &secret), (4, &short)] {
        assert_eq!(
            send(&mut desk, now, &good, generation - 1).0,
            Progress::Whole
        );
        now += PAUSE;
        assert_eq!(send(&mut desk, now, bad, generation).0, Progress::Refused);
        assert!(desk.tree().is_empty());
        assert_eq!(send(&mut desk, now, &good, 9).0, Progress::Soon);
        now += PAUSE;
    }
    // An old one again.
    assert_eq!(send(&mut desk, now, &good, 4), (Progress::Refused, 1));
}

#[test]
fn every_byte_of_a_header_counts_on_both_sides() {
    let mut room = Room::new();
    let mut desk = room.desk();
    let body = tree(300, 'a');
    let good = first(&body, 1);
    for at in 0..HEADER {
        let mut wrong = good.clone();
        wrong[at] ^= 0x40;
        let answer = desk.accept(APP, 0, &wrong);
        match at {
            // A newer tree, and a longer one whose end never comes.
            24..=31 | 44..=45 => assert_eq!(status(answer), Status::Taken as u32, "{at}"),
            16..=23 => assert_eq!(status(answer), Status::Away as u32, "{at}"),
            40..=43 | 46..=47 => assert_eq!(status(answer), Status::Refused as u32, "{at}"),
            _ => assert_eq!(answer, None, "{at}"),
        }
        desk.show(None);
        desk.show(Some(WINDOW));
        desk.received(true);
    }
    for length in [0, HEADER - 1] {
        assert_eq!(desk.accept(APP, 0, &good[..length]), None);
    }
    for message in [&good[..good.len() - 1], &[&good[..], &[0]].concat()] {
        let answer = desk.accept(APP, 0, message);
        assert_eq!(status(answer), Status::Refused as u32);
        desk.show(None);
        desk.show(Some(WINDOW));
        desk.received(true);
    }
    let answer = desk.accept(APP, 0, &good).unwrap();
    let mut sending = Sending::new(&body, WINDOW.epoch, 1).unwrap();
    for at in 0..HEADER {
        let mut wrong = answer;
        wrong[at] ^= 0x40;
        assert_eq!(sending.answer(&wrong), None, "{at}");
    }
    assert_eq!(sending.answer(&[&answer[..], &[0]].concat()), None);
    assert_eq!(sending.answer(&good), None);
    assert_eq!(sending.answer(&answer), Some(Progress::Next));
    // The answer to the piece before.
    assert_eq!(sending.answer(&answer), None);
}

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Messages in any order, whole, cut, longer, with other bytes, and from others. Whatever
/// comes, the tree is empty or exactly one that was sent, and the order is that of sending.
#[test]
fn any_message_leaves_a_whole_valid_tree_or_none() {
    let bodies: Vec<_> = ('a'..='h')
        .map(|m| tree(150 + 97 * (m as usize - 96), m))
        .collect();
    let mut rng = Rng(0x0DD5_EED5_1234_5678);
    let mut room = Room::new();
    let mut desk = room.desk();
    let (mut now, mut whole, mut clean) = (0, 0, true);
    let (mut generation, mut at) = (0, 0);
    let mut sending = Sending::new(&bodies[0], WINDOW.epoch, 1).unwrap();
    for _ in 0..60_000 {
        now += rng.below(3) as u64;
        let (message, length) = sending.message();
        let mut message = message[..length].to_vec();
        let sender = APP + u64::from(rng.below(12) == 0);
        let wrong = rng.below(6) == 0;
        if wrong {
            match rng.below(3) {
                0 => message.truncate(rng.below(length)),
                1 => message.push(0),
                _ => {
                    let byte = rng.below(length);
                    message[byte] ^= 1 << rng.below(8);
                }
            }
        }
        let before = desk.tree().to_vec();
        let answer = desk.accept(sender, now, &message);
        let progress = answer.and_then(|answer| sending.answer(&answer));
        let after = desk.tree();
        assert!(sender == APP || after == before);
        if after != before && !after.is_empty() {
            assert!(check(after, WINDOW.size).is_ok());
            whole += 1;
        }
        // Nothing signs the bytes: another letter in a piece is still a valid tree.
        clean &= !wrong;
        if clean && progress == Some(Progress::Whole) {
            assert_eq!(after, bodies[at]);
        }
        if rng.below(200) == 0 {
            desk.show(None);
            assert!(desk.tree().is_empty());
            desk.show(Some(WINDOW));
            desk.received(true);
        }
        if !matches!(progress, Some(Progress::Next | Progress::Soon)) {
            generation += 1;
            clean = true;
            at = rng.below(bodies.len());
            sending = Sending::new(&bodies[at], WINDOW.epoch, generation).unwrap();
        }
    }
    assert!(whole > 1_000, "{whole}");
}

#[test]
fn an_equal_tree_of_the_same_window_is_no_change() {
    let mut room = Room::new();
    let mut desk = room.desk();
    assert_eq!(desk.now(), Some(0));
    let [a, b] = ['a', 'b'].map(|mark| tree(900, mark));
    let mut now = 0;
    let mut next = |desk: &mut Desk, body: &[u8]| {
        now += PAUSE;
        assert_eq!(send(desk, now, body, now).0, Progress::Whole);
        desk.now()
    };
    assert_eq!(next(&mut desk, &a), Some(1));
    for _ in 0..3 {
        assert_eq!(next(&mut desk, &a), Some(1));
    }
    assert_eq!(next(&mut desk, &b), Some(2));
    assert_eq!(next(&mut desk, &a), Some(3));
    // Equal text in another size, or after another window, is another tree.
    for other in [
        None,
        Some(Active {
            process: 41,
            ..WINDOW
        }),
    ] {
        let before = desk.now();
        desk.show(other);
        assert_eq!(desk.now(), Some(0));
        desk.show(Some(WINDOW));
        desk.received(true);
        assert!(next(&mut desk, &a) > before);
    }
    // So it is after a refused one: until then the reader could hear that there is none.
    let before = desk.now();
    desk.extra(APP, 0);
    assert_eq!(desk.now(), Some(0));
    assert!(next(&mut desk, &a) > before);
}

#[test]
fn a_tree_on_its_way_is_no_change_until_it_ends_or_stalls() {
    let mut room = Room::new();
    let mut desk = room.desk();
    let body = tree(900, 'a');
    assert_eq!(send(&mut desk, 0, &body, 1).0, Progress::Whole);
    assert_eq!(status(desk.accept(APP, PAUSE, &first(&body, 2))), 0);
    desk.expire(PAUSE + STALL - 1);
    assert!(desk.now().is_none() && desk.tree().is_empty());
    desk.expire(PAUSE + STALL);
    assert_eq!(desk.now(), Some(0));
    // Nothing of it is left, and a whole tree never stalls.
    let late = PAUSE + STALL;
    assert_eq!(send(&mut desk, late, &body, 3).0, Progress::Whole);
    desk.expire(u64::MAX);
    assert_eq!((desk.now(), desk.tree()), (Some(2), &body[..]));
}

#[test]
fn the_last_piece_must_arrive_before_both_deadlines_even_without_an_expiry_turn() {
    for (length, elapsed, expected) in [
        (2 * CHUNK, STALL - 1, Progress::Whole),
        (2 * CHUNK, STALL, Progress::Refused),
        (37_969, 999, Progress::Whole),
        (ROOM, 999, Progress::Whole),
        (ROOM, 1000, Progress::Refused),
    ] {
        let mut room = Room::new();
        let mut desk = room.desk();
        let body = tree(length, 'a');
        let mut sending = Sending::new(&body, WINDOW.epoch, 1).unwrap();
        let last = length.div_ceil(CHUNK) - 1;
        for i in 0..=last {
            let (msg, len) = sending.message();
            let now = 42 + elapsed * i as u64 / last as u64;
            let answer = desk.accept(APP, now, &msg[..len]).unwrap();
            let progress = sending.answer(&answer).unwrap();
            assert_eq!(progress, if i == last { expected } else { Progress::Next });
        }
        assert_eq!(desk.tree().is_empty(), expected == Progress::Refused);
    }
}

#[test]
fn a_new_header_cannot_extend_a_pending_delivery_or_hide_its_loss() {
    let mut room = Room::new();
    let mut desk = room.desk();
    let body = tree(900, 'a');
    assert_eq!(send(&mut desk, 0, &body, 1).0, Progress::Whole);
    for i in 0..=10 {
        assert_eq!(
            status(desk.accept(APP, PAUSE + i * (STALL - 1), &first(&body, 2 + i))),
            0
        );
        assert_eq!(desk.now(), None);
    }
    let end = PAUSE + 1000;
    assert_eq!(
        status(desk.accept(APP, end, &first(&body, 20))),
        Status::Refused as u32
    );
    assert_eq!(
        status(desk.accept(APP, end + 1, &first(&body, 21))),
        Status::Soon as u32
    );
    assert_eq!(status(desk.accept(APP, end + PAUSE, &first(&body, 21))), 0);
    assert_eq!(desk.now(), Some(0));
    assert!(desk.tree().is_empty());
}

#[test]
fn focus_change_drops_the_old_deadline_and_a_stall_survives_a_new_partial_tree() {
    let mut room = Room::new();
    let mut desk = room.desk();
    let body = tree(900, 'a');
    let header = first(&body, 1);
    assert_eq!(status(desk.accept(APP, 0, &header)), 0);
    desk.show(None);
    assert_eq!(status(desk.accept(APP, 1, &header)), Status::Away as u32);
    desk.show(Some(WINDOW));
    assert_eq!(status(desk.accept(APP, 999, &header)), Status::Soon as u32);
    desk.received(true);
    let mut sending = Sending::new(&body, WINDOW.epoch, 1).unwrap();
    assert_eq!(
        sending.answer(&desk.accept(APP, 999, &header).unwrap()),
        Some(Progress::Next)
    );
    desk.expire(1000);
    for _ in 1..body.len().div_ceil(CHUNK) {
        let (msg, len) = sending.message();
        let reply = desk.accept(APP, 1000, &msg[..len]).unwrap();
        sending.answer(&reply).unwrap();
    }
    assert_eq!(desk.tree(), body);
    for i in 0..=10 {
        assert_eq!(
            status(desk.accept(APP, 1010 + i * (STALL - 1), &first(&body, 3 + i))),
            0
        );
    }
    desk.expire(2009);
    assert_eq!(desk.now(), None);
    desk.expire(2010);
    assert_eq!(status(desk.accept(APP, 2010, &first(&body, 14))), 0);
    assert_eq!(desk.now(), Some(0));
    assert_eq!(send(&mut desk, 2015, &body, 15).0, Progress::Whole);
    assert_eq!(desk.now(), Some(2));
}
