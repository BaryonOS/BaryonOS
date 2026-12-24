use nieuw_os_sdk_runtime::{LateStop, STOP_ANSWER_TICKS};

/// A stop that arrived during a save of more than two seconds was refused by init. The app
/// ignores it, and every other one that waits, until its queue is empty (issue 1892).
#[test]
fn a_stop_that_init_gave_up_is_ignored() {
    let mut late = LateStop::default();
    assert!(!late.ignores_stop());
    late.worked(10, 10 + STOP_ANSWER_TICKS - 1);
    assert!(!late.ignores_stop(), "init still waits for this answer");
    late.worked(10, 10 + STOP_ANSWER_TICKS);
    assert!(late.ignores_stop());
    // The next turn is short, but a second refused stop can still wait in the queue.
    late.worked(300, 301);
    assert!(late.ignores_stop());
    late.drained();
    assert!(!late.ignores_stop(), "a new stop counts");
}
