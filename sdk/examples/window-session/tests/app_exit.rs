//! Pure policy regressions used by the real native init for apps that end on
//! their own. They do not replace the native app-exit run.
use nieuw_os_sdk_runtime::process::ProcessStatus;
use nieuw_os_window_session::app_exit::{kind, next_stop, Stop};

#[test]
fn only_exit_code_zero_is_a_clean_end() {
    assert_eq!(kind(ProcessStatus::Running), None);
    assert_eq!(kind(ProcessStatus::Exited(0)), Some(0));
    assert_eq!(kind(ProcessStatus::Exited(1)), Some(1));
    assert_eq!(kind(ProcessStatus::Faulted(14)), Some(1));
    assert_eq!(kind(ProcessStatus::Killed), Some(1));
}

#[test]
fn stop_asks_live_apps_in_order_and_skips_ended_ones() {
    // Both live: app 0 first, app 1 only after app 0 is done.
    assert_eq!(next_stop(0, 0, 2), Stop::Ask(0));
    assert_eq!(next_stop(0, 1, 2), Stop::Wait);
    assert_eq!(next_stop(1, 1, 2), Stop::Ask(1));
    assert_eq!(next_stop(1, 3, 2), Stop::Wait);
    assert_eq!(next_stop(3, 3, 2), Stop::Done);
    // App 0 ended before the stop: app 1 is asked at once.
    assert_eq!(next_stop(1, 0, 2), Stop::Ask(1));
    // Both ended: nothing to wait for.
    assert_eq!(next_stop(3, 0, 2), Stop::Done);
}
