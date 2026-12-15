use nieuw_os_window_session::quantum::{Job, Jobs, RESULT, TIMEOUT};

fn reply(job: Job, zero: u32, one: u32) -> Vec<u8> {
    let mut bytes = job.request().to_vec();
    bytes[0] = RESULT;
    bytes.extend(zero.to_le_bytes());
    bytes.extend(one.to_le_bytes());
    bytes
}

#[test]
fn matching_reply_is_single_use_and_bound_to_the_initiating_compositor() {
    let mut jobs = Jobs::default();
    assert_eq!(jobs.begin(0, 0), None);
    let first = jobs.begin(1, 0).unwrap();
    assert_eq!(jobs.begin(1, 1), None);
    let old = reply(first, 2082, 2014);
    assert_eq!(jobs.finish(&old, 2), None);
    let second = jobs.begin(2, 2).unwrap();
    assert_eq!(jobs.finish(&old, 2), None);
    let current = reply(second, 2020, 2076);
    assert_eq!(jobs.finish(&current, 2), Some([2020, 2076]));
    assert_eq!(jobs.finish(&current, 2), None);
}

#[test]
fn partial_foreign_overflow_and_expired_results_never_become_counts() {
    let mut jobs = Jobs::default();
    let job = jobs.begin(4, 100).unwrap();
    let valid = reply(job, 2082, 2014);
    for end in 0..valid.len() {
        assert_eq!(jobs.finish(&valid[..end], 4), None);
    }
    for i in [0, 1, 9] {
        let mut changed = valid.clone();
        changed[i] ^= 1;
        assert_eq!(jobs.finish(&changed, 4), None);
    }
    let mut long = valid.clone();
    long.push(0);
    assert_eq!(jobs.finish(&long, 4), None);
    assert_eq!(jobs.finish(&reply(job, u32::MAX, 4097), 4), None);
    assert_eq!(jobs.finish(&reply(job, 10, 1), 4), None);
    assert_eq!(jobs.expire(99 + TIMEOUT), None);
    assert_eq!(jobs.expire(100 + TIMEOUT), Some(4));
    jobs.deliver(4, true, |bytes| {
        bytes == [nieuw_os_window_session::quantum::FAILED]
    });
    let next = jobs.begin(4, 101 + TIMEOUT).unwrap();
    assert_ne!(job, next);
    assert_eq!(jobs.finish(&valid, 4), None);
    assert!(jobs.pending());
}

#[test]
fn launcher_has_no_job_until_init_advertises_and_never_opens_a_sixth_window() {
    use nieuw_os_window_session::{
        quantum::{AVAILABLE, FAILED},
        shell::{Command, Page, Shell},
    };
    use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
    for (w, h, scale) in [(800, 500, 1), (1280, 720, 1), (1600, 1000, 2)] {
        let mut shell = Shell::new(false);
        assert!(!shell.quantum_update(&[AVAILABLE]));
        assert!(shell.configure_apps(5));
        shell.open(Page::Launcher);
        assert_eq!(shell.controls(w, h, scale).iter().flatten().count(), 6);
        assert!(shell.quantum_update(&[AVAILABLE]));
        assert!(!shell.quantum_update(&[AVAILABLE]));
        let controls = shell.controls(w, h, scale);
        let rows: Vec<_> = controls.iter().flatten().collect();
        assert_eq!(rows.len(), 7);
        let panel = shell.panel(w, h, scale);
        for pair in rows.windows(2) {
            let b = pair[0].bounds;
            assert!(b.y + b.height as i32 <= pair[1].bounds.y);
            assert!(b.height >= 24 * scale);
        }
        let back = rows[6].bounds;
        assert!(back.y + back.height as i32 <= panel.y + panel.height as i32);
        let key = |shell: &mut Shell, key| {
            shell
                .key(
                    KeyboardEvent {
                        action: KeyAction::Press,
                        key,
                        modifiers: KeyboardModifiers::default(),
                    },
                    w,
                    h,
                    scale,
                )
                .command
        };
        for _ in 0..5 {
            key(&mut shell, PhysicalKey::Down);
        }
        assert_eq!(key(&mut shell, PhysicalKey::Enter), Command::RunQuantum);
        assert_eq!(key(&mut shell, PhysicalKey::Enter), Command::None);
        assert!(!shell.quantum_update(&[RESULT; 8]));
        assert!(!shell.quantum_update(&[RESULT; 9]));
        let mut data = vec![RESULT];
        data.extend(2040u32.to_le_bytes());
        data.extend(2056u32.to_le_bytes());
        assert!(shell.quantum_update(&data));
        assert!(shell.detail().contains("00 = 2040 · 11 = 2056"));
        assert!(!shell.quantum_update(&data));
        let b = rows[5].bounds;
        let pos = (b.x as u32 + 3, b.y as u32 + 3);
        assert_eq!(
            shell.mouse(pos, true, true, w, h, scale).command,
            Command::None
        );
        assert_eq!(
            shell.mouse(pos, false, false, w, h, scale).command,
            Command::RunQuantum
        );
        assert!(shell.quantum_update(&[FAILED]));
        assert!(!shell.detail().contains("2040"));
        assert_eq!(shell.active_count(), 5);
    }
}

#[test]
fn cancelled_stop_delivers_one_result_or_timeout_even_after_backpressure() {
    use nieuw_os_window_session::quantum::FAILED;
    for timeout in [false, true] {
        let mut jobs = Jobs::default();
        let job = jobs.begin(3, 0).unwrap();
        let payload = reply(job, 2082, 2014);
        if timeout {
            assert_eq!(jobs.expire(TIMEOUT), Some(3));
            assert_eq!(jobs.finish(&payload, 3), None);
        } else {
            assert_eq!(jobs.finish(&payload, 3), Some([2082, 2014]));
        }
        jobs.deliver(3, false, |_| panic!("still stopping"));
        assert!(jobs.begin(3, TIMEOUT + 1).is_none());
        let mut expected = vec![RESULT];
        expected.extend(&payload[17..]);
        if timeout {
            expected = vec![FAILED];
        }
        for accepted in [false, true] {
            let mut attempted = false;
            jobs.deliver(3, true, |bytes| {
                attempted = true;
                assert_eq!(bytes, expected);
                accepted
            });
            assert!(attempted);
            assert_eq!(jobs.pending(), !accepted);
        }
        jobs.deliver(3, true, |_| panic!("already delivered"));
        assert!(jobs.begin(3, TIMEOUT + 2).is_some());
        jobs.fail(3);
        jobs.deliver(4, true, |_| panic!("different compositor"));
        assert!(jobs.begin(4, TIMEOUT + 3).is_some());
    }
}
