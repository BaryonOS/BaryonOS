use nieuw_os_sdk_runtime::peer::{Peer, Storage};
use std::cell::Cell;

const A: u64 = 21 | (1 << 32);
const B: u64 = 22 | (1 << 32);

fn read(page: [u64; 3]) -> Peer {
    Peer::read(|at| page[(at as usize - 1000) / 8])
}
fn is(peer: Peer, pid: u64, send: Option<u64>) {
    assert_eq!(peer.pid(), pid);
    assert_eq!(peer.send().map(|send| send.handle().raw()), send);
}

#[test]
fn a_place_is_filled_emptied_and_filled_again() {
    is(read([0, 0, 0]), 0, None);
    is(read([2, 0, 0]), 0, None);
    is(read([4, 9, B]), 9, Some(B));
    // The same process and handle after a change that nobody saw.
    assert_ne!(read([4, 9, B]), read([6, 9, B]));
    assert_eq!(read([4, 9, B]), read([4, 9, B]));
}

#[test]
fn nobody_is_there_while_the_words_change() {
    is(read([3, 9, B]), 0, None);
    // The kernel writes in between, after each number of words that was read.
    for reads in 1..4 {
        let count = Cell::new(0);
        let peer = Peer::read(|at| {
            let page = if count.get() < reads {
                [2, 8, A]
            } else {
                [4, 9, B]
            };
            count.set(count.get() + 1);
            page[(at as usize - 1000) / 8]
        });
        is(peer, 0, None);
        assert_ne!(peer, read([2, 8, A]), "the old process is dropped");
        assert_ne!(peer, read([4, 9, B]), "the next look finds the new one");
    }
}

#[test]
fn half_a_place_is_empty() {
    for page in [[2, 9, 0], [2, 0, B], [2, 9, 21]] {
        is(read(page), 0, None);
    }
}

#[test]
fn a_storage_service_counts_only_with_all_its_words() {
    let read = |page: [u64; 4]| Storage::read(|at| page[(at as usize - 960) / 8]);
    assert_eq!((read([0; 4]).there, read([0; 4]).epoch()), (None, 1));
    let (pid, send, receive) = read([4, 9, A, B]).there.unwrap();
    assert_eq!(
        (pid, send.handle().raw(), receive.handle().raw()),
        (9, A, B)
    );
    assert_eq!(read([4, 9, A, B]).epoch(), 3);
    for page in [
        [3, 9, A, B],
        [4, 0, A, B],
        [4, 9, 0, B],
        [4, 9, A, 0],
        [4, 9, A, A],
    ] {
        assert_eq!(read(page).there, None);
    }
    // The kernel writes in between.
    let count = Cell::new(0);
    let torn = Storage::read(|at| {
        count.set(count.get() + 1);
        let page = if count.get() < 5 {
            [2, 8, A, B]
        } else {
            [4, 9, B, A]
        };
        page[(at as usize - 960) / 8]
    });
    assert_eq!(torn.there, None);
    assert_ne!(torn, read([4, 9, B, A]), "the next look finds the new one");
}
