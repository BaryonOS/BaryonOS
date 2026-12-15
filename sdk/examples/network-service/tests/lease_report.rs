#[path = "../src/lease_report.rs"]
mod lease_report;

mod support {
    use std::cell::RefCell;

    thread_local! {
        static REPORT: RefCell<[u64; 89]> = const { RefCell::new([0; 89]) };
    }

    pub fn word(offset: u64) -> u64 {
        REPORT.with(|report| report.borrow()[offset as usize / 8])
    }

    pub fn put(offset: u64, value: u64) {
        assert_eq!(offset % 8, 0);
        if offset != 704 {
            assert_eq!(word(704) % 2, 1, "write outside the sequence guard");
        }
        REPORT.with(|report| report.borrow_mut()[offset as usize / 8] = value);
    }
}

fn bump(offset: u64) {
    support::put(offset, support::word(offset) + 1);
}

#[test]
fn renewal_refreshes_the_route_without_counting_a_new_address() {
    use lease_report::publish;
    use support::word;

    let mut previous = None;
    let host = [192, 0, 2, 10];
    let router = [192, 0, 2, 1];
    let next = [192, 0, 2, 2];
    let route = || [word(584), word(696), word(688), word(704)];
    let history = || [word(560), word(568), word(576), word(616), word(592)];

    publish(&mut previous, None, 1);
    assert_eq!(route(), [0; 4]);
    publish(&mut previous, Some((host, 24, router)), 2);
    publish(&mut previous, Some((host, 24, router)), 3);
    assert_eq!(route(), [0xc000020a, 24, 0xc0000201, 2]);
    publish(&mut previous, Some((host, 24, next)), 4);
    assert_eq!(route(), [0xc000020a, 24, 0xc0000202, 4]);
    publish(&mut previous, Some((host, 25, next)), 5);
    assert_eq!(route(), [0xc000020a, 25, 0xc0000202, 6]);
    assert_eq!(history(), [1, 0, 0xc000020a, 2, 0]);

    publish(&mut previous, Some(([192, 0, 2, 11], 25, next)), 6);
    assert_eq!(route(), [0xc000020b, 25, 0xc0000202, 8]);
    publish(&mut previous, None, 7);
    publish(&mut previous, None, 8);
    assert_eq!(route(), [0, 0, 0, 10]);
    assert_eq!(history(), [2, 1, 0xc000020a, 6, 7]);
}
