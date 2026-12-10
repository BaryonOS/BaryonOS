// Host model of the shared guest RECV rules (K conditions 1-5, B-P02-1..4).
use nieuw_os_nas_probe::shared_recv::{
    Accepted, Dropped, SharedRecv, BLOB_BYTES, BLOB_TAG, KEY1_SIZE, KEY1_TAG,
};

const KEYS: u64 = 7;
const RECOVERY: u64 = 8;
const OTHER: u64 = 9;

fn recv() -> SharedRecv {
    SharedRecv::new(KEYS, RECOVERY).unwrap()
}

#[test]
fn bootstrap_pids_must_be_distinct_and_nonzero() {
    assert!(SharedRecv::new(KEYS, KEYS).is_none());
    assert!(SharedRecv::new(0, RECOVERY).is_none());
    assert!(SharedRecv::new(KEYS, 0).is_none());
}

#[test]
fn accepts_only_the_expected_shape_per_sender() {
    let mut r = recv();
    assert_eq!(r.classify(KEYS, KEY1_TAG, KEY1_SIZE, 0), Ok(Accepted::Key1));
    assert!(r.begin());
    assert_eq!(
        r.classify(RECOVERY, BLOB_TAG, BLOB_BYTES, 0),
        Ok(Accepted::Blob)
    );
    // B-P02-1: each sender's shape is bound to it.
    assert_eq!(
        r.classify(KEYS, BLOB_TAG, BLOB_BYTES, 0),
        Err(Dropped::Shape)
    );
    assert_eq!(
        r.classify(RECOVERY, KEY1_TAG, KEY1_SIZE, 0),
        Err(Dropped::Shape)
    );
    assert_eq!(
        r.classify(KEYS, KEY1_TAG, KEY1_SIZE - 1, 0),
        Err(Dropped::Shape)
    );
    assert_eq!(
        r.classify(KEYS, KEY1_TAG, KEY1_SIZE, 1),
        Err(Dropped::Shape)
    );
    assert_eq!(r.dropped(Dropped::Shape), 4);
}

#[test]
fn third_process_spoof_is_dropped_and_counted() {
    let mut r = recv();
    assert!(r.begin());
    for (tag, len) in [(KEY1_TAG, KEY1_SIZE), (BLOB_TAG, BLOB_BYTES)] {
        assert_eq!(r.classify(OTHER, tag, len, 0), Err(Dropped::Unknown));
    }
    assert_eq!(r.dropped(Dropped::Unknown), 2);
    // The spoof consumed nothing: the real blob is still accepted once.
    assert_eq!(
        r.classify(RECOVERY, BLOB_TAG, BLOB_BYTES, 0),
        Ok(Accepted::Blob)
    );
}

#[test]
fn one_blob_per_operation_and_none_outside_one() {
    let mut r = recv();
    assert_eq!(
        r.classify(RECOVERY, BLOB_TAG, BLOB_BYTES, 0),
        Err(Dropped::Blob)
    );
    assert!(r.begin());
    assert!(!r.begin());
    assert_eq!(
        r.classify(RECOVERY, BLOB_TAG, BLOB_BYTES, 0),
        Ok(Accepted::Blob)
    );
    assert_eq!(
        r.classify(RECOVERY, BLOB_TAG, BLOB_BYTES, 0),
        Err(Dropped::Blob)
    );
    r.end();
    assert!(r.begin());
    assert_eq!(
        r.classify(RECOVERY, BLOB_TAG, BLOB_BYTES, 0),
        Ok(Accepted::Blob)
    );
    assert_eq!(r.dropped(Dropped::Blob), 2);
}

#[test]
fn blob_flood_does_not_starve_the_key1_reply() {
    let mut r = recv();
    assert!(r.begin());
    assert_eq!(
        r.classify(RECOVERY, BLOB_TAG, BLOB_BYTES, 0),
        Ok(Accepted::Blob)
    );
    for _ in 0..1000 {
        assert_eq!(
            r.classify(RECOVERY, BLOB_TAG, BLOB_BYTES, 0),
            Err(Dropped::Blob)
        );
    }
    assert_eq!(r.classify(KEYS, KEY1_TAG, KEY1_SIZE, 0), Ok(Accepted::Key1));
    assert_eq!(r.dropped(Dropped::Blob), 1000);
}

#[test]
fn bootstrap_exit_mid_operation_fails_closed() {
    for gone in [KEYS, RECOVERY] {
        let mut r = recv();
        assert!(r.begin());
        r.exited(gone);
        assert!(!r.live());
        assert!(!r.begin());
        // No partial custody state, and a reused PID inherits nothing.
        for sender in [KEYS, RECOVERY] {
            for (tag, len) in [(KEY1_TAG, KEY1_SIZE), (BLOB_TAG, BLOB_BYTES)] {
                assert_eq!(r.classify(sender, tag, len, 0), Err(Dropped::Stale));
            }
        }
        r.end();
        assert!(!r.begin());
        assert_eq!(r.dropped(Dropped::Stale), 4);
    }
}

#[test]
fn unrelated_exit_changes_nothing() {
    let mut r = recv();
    r.exited(OTHER);
    assert!(r.live());
    assert_eq!(r.classify(KEYS, KEY1_TAG, KEY1_SIZE, 0), Ok(Accepted::Key1));
}
