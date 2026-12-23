use boot_protocol::session::*;

fn page(record: Record, seconds: u32) -> [u8; PAGE_USED] {
    let mut page = [0; PAGE_USED];
    page[..RECORD_SIZE].copy_from_slice(&record.encode());
    page[BEAT_OFFSET..].copy_from_slice(&beat(seconds));
    page
}
fn failed(restarts: u8) -> Record {
    Record {
        state: State::Failed,
        restarts,
        total: restarts,
        image: 7,
        code: Code::new(b"KERNEL_PANIC"),
    }
}
/// The start of `image` after a session of image 7 that ended like this.
fn next(state: State, restarts: u8, seconds: u32, image: u64) -> Handoff {
    let record = Record {
        state,
        ..failed(restarts)
    };
    Handoff::new(Previous::read(&page(record, seconds)).as_ref(), image)
}

#[test]
fn a_loop_counts_up_and_everything_else_starts_again() {
    for state in [State::Failed, State::Running] {
        for (before, after) in [(0, 1), (MAX_RESTARTS, MAX_RESTARTS + 1), (u8::MAX, u8::MAX)] {
            assert_eq!(next(state, before, 5, 7).current.restarts, after);
        }
        // A stable session: its failure can still be the first of a loop.
        assert_eq!(next(state, 3, STABLE_SECONDS, 7).current.restarts, 1);
        assert_eq!(next(state, 3, STABLE_SECONDS - 1, 7).current.restarts, 4);
        // Another image, such as the release that an update falls back to.
        assert_eq!(next(state, 3, 5, 8).current.restarts, 0);
    }
    assert_eq!(next(State::Ordered, 3, 5, 7).current.restarts, 0);
    assert_eq!(Handoff::new(None, 7).current.restarts, 0);
}

/// The kernel asks this every second, so a session that started at a limit may
/// restart the machine again once it is stable, and not one second earlier.
#[test]
fn a_stable_session_ends_its_own_series() {
    for (restarts, total) in [(MAX_RESTARTS + 1, 4), (0, MAX_TOTAL), (u8::MAX, u8::MAX)] {
        let record = Record {
            restarts,
            total,
            ..failed(0)
        };
        assert!(record.exhausted());
        assert_eq!(record.counts(STABLE_SECONDS - 1), (restarts, total));
        for seconds in [STABLE_SECONDS, u32::MAX] {
            assert_eq!(record.counts(seconds), (0, 0));
        }
    }
}

/// Every session fails at once; the loader skips an exhausted release.
fn starts_until_stopped(images: &[u64]) -> usize {
    let mut last: Option<Previous> = None;
    for starts in 1.. {
        let fresh = |image: &&u64| start(last.as_ref(), **image).restarts <= MAX_RESTARTS;
        let image = *images.iter().find(fresh).unwrap_or(&images[0]);
        let mut record = start(last.as_ref(), image);
        if record.exhausted() {
            return starts;
        }
        record.state = State::Failed;
        last = Previous::read(&page(record, 5));
    }
    unreachable!()
}

#[test]
fn no_set_of_failing_images_restarts_for_ever() {
    assert_eq!(starts_until_stopped(&[7]), usize::from(MAX_RESTARTS) + 2);
    for images in [&[7, 8][..], &[7, 8, 9]] {
        assert_eq!(starts_until_stopped(images), usize::from(MAX_TOTAL) + 1);
    }
}

/// A recovery image that is the same binary as a release fails until it is
/// exhausted; the release that failed before it still has all its restarts.
#[test]
fn a_failing_recovery_image_never_counts_for_its_release() {
    let binary = [7; 32];
    let (release, recovery) = (image_name(&binary, false), image_name(&binary, true));
    let mut last = None;
    for image in [release, release, recovery, recovery, recovery] {
        let mut record = start(last.as_ref(), image);
        record.state = State::Failed;
        last = Previous::read(&page(record, 1));
    }
    assert_eq!(start(last.as_ref(), release).restarts, 0);
    assert_eq!(start(last.as_ref(), recovery).restarts, 3);
}

#[test]
fn a_damaged_page_reads_as_no_session() {
    let good = page(failed(2), 30);
    let previous = Previous::read(&good).unwrap();
    assert_eq!((previous.record, previous.seconds), (failed(2), 30));
    for bit in 0..RECORD_SIZE * 8 {
        let mut bad = good;
        bad[bit / 8] ^= 1 << (bit % 8);
        assert_eq!(Previous::read(&bad), None, "bit {bit}");
    }
    for byte in BEAT_OFFSET..PAGE_USED {
        let mut torn = good;
        torn[byte] ^= 1;
        assert_eq!(Previous::read(&torn).unwrap().seconds, 0);
    }
    assert_eq!(Previous::read(&[0; PAGE_USED]), None);
    assert_eq!(Previous::read(&[0xFF; PAGE_USED]), None);
}

#[test]
fn the_handoff_carries_only_plain_text() {
    let mut watched = next(State::Failed, 1, 9, 7);
    watched.watchdog = 0x660;
    for handoff in [Handoff::new(None, 0), watched] {
        assert_eq!(Handoff::decode(&handoff.encode()), Some(handoff));
    }
    assert_eq!(Handoff::decode(&[0; SESSION_SIZE]), None);
    let mut text = next(State::Failed, 1, 9, 7).encode();
    text[24] = b'\n';
    assert_eq!(Handoff::decode(&text), None);
    assert_eq!(Code::new(b"a\x1b[A").as_bytes(), b"___A");
    assert_eq!(Code::new(&[b'A'; 40]).as_bytes().len(), CODE_SIZE);
}
