use nieuw_os_window_session::quantum::{Job, Jobs, RESULT, RETIRED, TIMEOUT};

fn begin(jobs: &mut Jobs, generation: u64, now: u64) -> Option<Job> {
    let job = jobs.queue(generation, now)?;
    jobs.dispatch(now, |bytes| {
        assert_eq!(bytes, job.request());
        Ok(())
    });
    Some(job)
}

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
    assert_eq!(begin(&mut jobs, 0, 0), None);
    let first = begin(&mut jobs, 1, 0).unwrap();
    assert_eq!(begin(&mut jobs, 1, 1), None);
    let old = reply(first, 2082, 2014);
    assert_eq!(jobs.finish(&old, 2), None);
    assert!(jobs.pending(), "retired outcome must be reconciled");
    jobs.deliver(2, true, |_| panic!("never disclose to a replacement"));
    assert!(!jobs.pending());
    let second = begin(&mut jobs, 2, 2).unwrap();
    assert_eq!(jobs.finish(&old, 2), None);
    let current = reply(second, 2020, 2076);
    assert_eq!(jobs.finish(&current, 2), Some([2020, 2076]));
    assert_eq!(jobs.finish(&current, 2), None);
}

#[test]
fn partial_foreign_overflow_and_expired_results_never_become_counts() {
    let mut jobs = Jobs::default();
    let job = begin(&mut jobs, 4, 100).unwrap();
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
    jobs.deliver(4, true, |bytes| bytes == [RETIRED]);
    let next = begin(&mut jobs, 4, 101 + TIMEOUT).unwrap();
    assert_ne!(job, next);
    assert_eq!(jobs.finish(&valid, 4), None);
    assert!(jobs.pending());
}

#[test]
fn idle_retirement_cannot_be_undone_by_an_availability_notice() {
    use nieuw_os_window_session::{
        quantum::AVAILABLE,
        shell::{Page, Shell},
    };
    for advertised in [false, true] {
        let mut shell = Shell::new(false);
        assert!(shell.configure_apps(5));
        if advertised {
            assert!(shell.quantum_update(&[AVAILABLE]));
        }
        assert!(shell.quantum_update(&[RETIRED]));
        assert!(!shell.quantum_update(&[AVAILABLE]));
        assert!(!shell.quantum_update(&[RETIRED]));
        shell.open(Page::Launcher);
        assert_eq!(shell.controls(1280, 720, 1).iter().flatten().count(), 6);
        assert_eq!(
            shell.detail(),
            nieuw_os_graphics::text::labels::UI.quantum_failed()
        );
    }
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
        let row = rows[5].bounds;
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
        let focus = shell.focus();
        let hidden = shell.hidden;
        assert_eq!(key(&mut shell, PhysicalKey::Enter), Command::RunQuantum);
        assert_eq!(key(&mut shell, PhysicalKey::Enter), Command::None);
        assert_eq!(shell.page(), Page::Launcher);
        assert_eq!(shell.focus(), focus);
        assert_eq!(shell.hidden, hidden);
        assert_eq!(
            shell.detail(),
            nieuw_os_graphics::text::labels::UI.quantum_busy()
        );
        for malformed in [
            &[RESULT; 8][..],
            &[RESULT; 9],
            &[RESULT, 1, 0, 0, 0, 1, 0, 0, 0],
        ] {
            assert!(!shell.quantum_update(malformed));
            assert_eq!(
                shell.detail(),
                nieuw_os_graphics::text::labels::UI.quantum_failed()
            );
            assert_eq!(key(&mut shell, PhysicalKey::Enter), Command::RunQuantum);
        }
        let mut data = vec![RESULT];
        data.extend(2040u32.to_le_bytes());
        data.extend(2056u32.to_le_bytes());
        assert!(shell.quantum_update(&data));
        assert!(shell.detail().contains("00 = 2040 · 11 = 2056"));
        assert!(!shell.quantum_update(&data));
        let b = row;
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
        // An ordinary rejection allows retry. Expiry retires the fixed pair.
        assert_eq!(key(&mut shell, PhysicalKey::Enter), Command::RunQuantum);
        assert!(shell.quantum_update(&[RETIRED]));
        assert_eq!(
            shell.detail(),
            nieuw_os_graphics::text::labels::UI.quantum_failed()
        );
        assert!(!shell.quantum_update(&[AVAILABLE]));
        let controls = shell.controls(w, h, scale);
        assert_eq!(controls.iter().flatten().count(), 6);
        assert_eq!(
            controls[shell.focus()].unwrap().label,
            nieuw_os_graphics::text::labels::UI.back_desktop()
        );
        assert_eq!(key(&mut shell, PhysicalKey::Enter), Command::None);
        assert_eq!(shell.page(), Page::Desktop);
        assert_eq!(shell.active_count(), 5);
    }
}

#[test]
fn cancelled_stop_delivers_one_result_or_timeout_even_after_backpressure() {
    for timeout in [false, true] {
        let mut jobs = Jobs::default();
        let job = begin(&mut jobs, 3, 0).unwrap();
        let payload = reply(job, 2082, 2014);
        if timeout {
            assert_eq!(jobs.expire(TIMEOUT), Some(3));
            assert_eq!(jobs.finish(&payload, 3), None);
        } else {
            assert_eq!(jobs.finish(&payload, 3), Some([2082, 2014]));
        }
        jobs.deliver(3, false, |_| panic!("still stopping"));
        assert!(begin(&mut jobs, 3, TIMEOUT + 1).is_none());
        let mut expected = vec![RESULT];
        expected.extend(&payload[17..]);
        if timeout {
            expected = vec![RETIRED];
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
        assert!(begin(&mut jobs, 3, TIMEOUT + 2).is_some());
        jobs.fail(3);
        jobs.deliver(4, true, |_| panic!("different compositor"));
        assert!(begin(&mut jobs, 4, TIMEOUT + 3).is_some());
    }
}

#[test]
fn repeated_start_keeps_focus_and_announces_the_named_simulation() {
    use nieuw_os_graphics::text::labels::UI;
    use nieuw_os_window_session::{
        quantum::AVAILABLE,
        scene::{sem1, Scene},
        shell::{Command, Page},
    };
    use ui_core::{
        semantics::{Live, Node, Role, States},
        KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey,
    };

    // The full five-surface scene exceeds MAX_PIXELS at 2x. The shell
    // test above also exercises the 2x controls without allocating surfaces.
    for (w, h, scale) in [(800, 500, 1), (1280, 720, 1), (1920, 1080, 1)] {
        let mut scene = Scene::with_apps(w, h, scale, &[1, 2, 3, 4, 5]).unwrap();
        assert!(scene.shell.quantum_update(&[AVAILABLE]));
        scene.shell.open(Page::Launcher);
        let press = |scene: &mut Scene, key| {
            scene
                .shell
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
            press(&mut scene, PhysicalKey::Down);
        }
        let hidden = scene.shell.hidden;
        let (started, busy) = match UI.language_tag() {
            "nl" => ("Quantumsimulatie gestart", "Quantumsimulatie loopt al"),
            "en" => (
                "Quantum simulation started",
                "Quantum simulation already running",
            ),
            _ => panic!("missing translation"),
        };
        for (command, label) in [(Command::RunQuantum, started), (Command::None, busy)] {
            assert_eq!(press(&mut scene, PhysicalKey::Enter), command);
            assert_eq!(scene.shell.page(), Page::Launcher);
            assert_eq!(scene.shell.hidden, hidden);
            assert_eq!(scene.shell.focus(), 5);
            let mut out = [Node::default(); sem1::MAX_SHELL_NODES];
            let count = scene.sem1_nodes(&mut out).unwrap();
            let nodes = &out[..count];
            let button = nodes
                .iter()
                .find(|n| n.states.contains(States::FOCUSED))
                .unwrap();
            assert_eq!(
                (button.role, button.label),
                (Role::Button, UI.quantum_run())
            );
            assert_eq!(scene.shell.detail(), label);
            let status = nodes.iter().find(|n| n.role == Role::Status).unwrap();
            let panel = scene.shell.panel(w, h, scale);
            let column = if panel.width >= 800 * scale {
                520 * scale
            } else {
                panel.width
            };
            assert_eq!(status.bounds.x, panel.x as u32 + 24 * scale);
            assert_eq!(status.bounds.y, panel.y as u32 + 79 * scale);
            assert_eq!(status.bounds.width, column - 48 * scale);
            let body = nieuw_os_graphics::Font::new(
                nieuw_os_graphics::Size::Body,
                nieuw_os_graphics::Weight::Regular,
                scale == 2,
            );
            assert!(body.measure(label) <= status.bounds.width);
            assert_eq!((status.label, status.live), (label, Live::Polite));
            assert!(
                (status.bounds.y + status.bounds.height) as i32
                    <= scene.shell.controls(w, h, scale)[0].unwrap().bounds.y
            );
        }
    }
}

#[test]
fn wrapped_deadline_expires_once_and_never_notifies_a_replacement() {
    let mut jobs = Jobs::default();
    let start = u64::MAX - TIMEOUT / 2;
    let job = begin(&mut jobs, 7, start).unwrap();
    let deadline = start.wrapping_add(TIMEOUT);
    assert_eq!(jobs.expire(deadline - 1), None);
    assert_eq!(jobs.expire(deadline), Some(7));
    assert_eq!(jobs.expire(deadline + 1), None);
    assert_eq!(jobs.finish(&reply(job, 2082, 2014), 7), None);
    jobs.deliver(8, true, |_| panic!("retired timeout"));
    assert!(!jobs.pending());
}

#[test]
fn backpressured_counts_are_discarded_on_replacement_before_reactivation() {
    let mut jobs = Jobs::default();
    let first = begin(&mut jobs, 7, 0).unwrap();
    let old = reply(first, 2082, 2014);
    assert_eq!(jobs.finish(&old, 7), Some([2082, 2014]));
    let mut attempts = 0;
    jobs.deliver(7, true, |_| {
        attempts += 1;
        false
    });
    assert_eq!(attempts, 1);
    assert!(jobs.pending());
    jobs.deliver(8, false, |_| panic!("inactive compositor"));
    assert!(!jobs.pending());
    jobs.deliver(8, true, |_| panic!("retired counts"));
    let next = begin(&mut jobs, 8, 1).unwrap();
    assert_eq!(jobs.finish(&old, 8), None);
    assert_eq!(jobs.finish(&reply(next, 2020, 2076), 8), Some([2020, 2076]));
    let mut delivered = Vec::new();
    jobs.deliver(8, true, |bytes| {
        delivered.extend_from_slice(bytes);
        true
    });
    assert_eq!(delivered, [RESULT, 228, 7, 0, 0, 28, 8, 0, 0]);
    jobs.deliver(8, true, |_| panic!("duplicate result"));
    assert!(!jobs.pending());
}

#[test]
fn availability_retries_once_per_tick_and_only_until_accepted() {
    use nieuw_os_window_session::quantum::AVAILABLE;
    let mut jobs = Jobs::default();
    jobs.advertise(1, 40, |payload| {
        assert_eq!(payload, &[AVAILABLE]);
        false
    });
    jobs.advertise(1, 40, |_| panic!("busy loop"));
    assert!(!jobs.advertised_to(1));
    jobs.advertise(1, 41, |_| true);
    assert!(jobs.advertised_to(1));
    jobs.advertise(1, 42, |_| panic!("already sent"));
    assert!(!jobs.retire_compositor());
    assert!(!jobs.advertised_to(2));
    jobs.advertise(2, 43, |_| true);
    assert!(jobs.advertised_to(2));
}

#[test]
fn losing_the_compositor_retires_active_work_but_not_an_idle_pair() {
    let mut jobs = Jobs::default();
    let job = begin(&mut jobs, 7, 42).unwrap();
    jobs.advertise(8, 43, |_| panic!("unfinished job"));
    assert!(jobs.retire_compositor());
    assert!(!jobs.pending());
    assert_eq!(jobs.finish(&reply(job, 2048, 2048), 8), None);
    assert!(!jobs.retire_compositor());

    let done = begin(&mut jobs, 8, 44).unwrap();
    assert!(jobs.finish(&reply(done, 2048, 2048), 8).is_some());
    jobs.deliver(8, true, |_| false);
    assert!(!jobs.retire_compositor());
    assert!(!jobs.pending());
    jobs.deliver(9, true, |_| panic!("retired result"));
}

#[test]
fn busy_submission_is_single_use_and_keeps_the_original_deadline() {
    use nieuw_os_sdk_runtime::Error;
    let mut jobs = Jobs::default();
    let start = u64::MAX - 1;
    let job = jobs.queue(7, start).unwrap();
    let result = reply(job, 2048, 2048);
    jobs.dispatch(start, |bytes| {
        assert_eq!(bytes, job.request());
        Err(Error::Kernel(-8))
    });
    jobs.dispatch(start, |_| panic!("spin on a busy endpoint"));
    assert!(jobs.queue(7, start).is_none());
    assert_eq!(jobs.finish(&result, 7), None);
    jobs.dispatch(u64::MAX, |_| Err(Error::Kernel(-8)));
    jobs.dispatch(0, |bytes| {
        assert_eq!(bytes, job.request());
        Ok(())
    });
    jobs.dispatch(1, |_| panic!("duplicate publication"));
    assert_eq!(jobs.expire(start.wrapping_add(TIMEOUT - 1)), None);
    assert_eq!(jobs.expire(start.wrapping_add(TIMEOUT)), Some(7));
    assert_eq!(jobs.finish(&result, 7), None);
}

#[test]
fn unsent_work_fails_once_without_retiring_the_execution_pair() {
    use nieuw_os_sdk_runtime::Error;
    use nieuw_os_window_session::quantum::FAILED;
    for error in [Error::Kernel(-8), Error::Kernel(-1)] {
        let mut jobs = Jobs::default();
        jobs.queue(3, 10).unwrap();
        jobs.dispatch(10, |_| Err(error));
        if error.is_again() {
            jobs.dispatch(209, |_| Err(error));
            jobs.dispatch(210, |_| panic!("unbounded retry"));
        }
        let mut delivered = 0;
        jobs.deliver(3, true, |bytes| {
            assert_eq!(bytes, [FAILED]);
            delivered += 1;
            true
        });
        assert_eq!(delivered, 1);
        assert!(!jobs.pending());
        jobs.dispatch(211, |_| panic!("retried rejected submission"));
        jobs.queue(3, 212).unwrap();
        assert!(!jobs.retire_compositor());
        assert!(!jobs.pending());
        jobs.dispatch(213, |_| panic!("stale compositor"));
    }
}

#[test]
fn closed_execution_pair_retires_instead_of_failing() {
    use nieuw_os_sdk_runtime::Error;
    for error in [Error::Kernel(-9), Error::Kernel(-10)] {
        let mut jobs = Jobs::default();
        jobs.advertise(3, 1, |_| true);
        jobs.queue(3, 10).unwrap();
        assert!(jobs.dispatch(10, |_| Err(error)));
        assert!(!jobs.advertised_to(3));
        let mut delivered = 0;
        jobs.deliver(3, true, |bytes| {
            assert_eq!(bytes, [RETIRED]);
            delivered += 1;
            true
        });
        assert_eq!(delivered, 1);
        assert!(!jobs.pending());
    }
    // An ordinary refusal keeps the pair and reports FAILED.
    let mut jobs = Jobs::default();
    jobs.queue(3, 10).unwrap();
    assert!(!jobs.dispatch(10, |_| Err(Error::Kernel(-1))));
}

#[test]
fn late_availability_keeps_back_focused() {
    use nieuw_os_window_session::{
        quantum::AVAILABLE,
        shell::{Command, Page, Shell},
    };
    use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
    let (w, h, scale) = (1280, 720, 1);
    let mut shell = Shell::new(false);
    assert!(shell.configure_apps(5));
    shell.open(Page::Launcher);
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
    assert_eq!(shell.focus(), 5);
    assert!(shell.quantum_update(&[AVAILABLE]));
    let controls = shell.controls(w, h, scale);
    assert_eq!(
        controls[shell.focus()].unwrap().label,
        nieuw_os_graphics::text::labels::UI.back_desktop()
    );
    assert_eq!(key(&mut shell, PhysicalKey::Enter), Command::None);
    assert_eq!(shell.page(), Page::Desktop);
}
