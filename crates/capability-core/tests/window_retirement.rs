//! Compile the actual fixed-group authority/retirement mechanism without
//! privileged scheduler code. Real Engine identities and resources only.
#[path = "../../../kernel/src/m2/m3/window_retirement.rs"]
mod retirement;
use capability_core::{
    BlockScope, Engine, Error, Message, BLOCK_READ, OBSERVE, PROCESS_EXITED, PROCESS_FAULTED, RECV,
    SEND,
};
use retirement::{Attempts, Authority, Phase};
const IMAGE: u32 = 0x5749_4e31;

#[test]
fn recorded_ended_app_does_not_block_retirement_of_the_surviving_app() {
    run(|e, mut authority, preserved| {
        e.process_died(4, PROCESS_FAULTED, 6);
        e.exit(4).unwrap();
        e.exit(3).unwrap();
        // Only the kernel's completed app teardown may publish this record.
        authority.apps[1].1 = [0; 4];
        let before = e.stats();
        assert_eq!(
            retirement::authorize(
                e,
                1,
                &authority,
                [authority.launch, authority.process, 1, 0, 0, 0]
            ),
            Ok(Phase::Retire)
        );
        retirement::retire(e, &authority).unwrap();
        for handle in authority.apps[0].1 {
            assert_eq!(e.receive(2, handle), Err(Error::BadHandle));
        }
        assert!(!e.is_registered(3));
        assert_eq!(e.stats().processes, before.processes);
        assert!(e.check_endpoint(2, preserved[0], RECV).is_ok());
        assert!(e.check_endpoint(2, preserved[1], RECV).is_ok());
        assert!(e.check_block(7, preserved[2], BLOCK_READ).is_ok());
        assert!(e.check_entropy(8, preserved[3]).is_ok());
        retirement::retire(e, &authority).unwrap();
    });
}

#[test]
fn all_recorded_ended_apps_allow_shell_recovery_without_recreating_them() {
    run(|e, mut authority, _| {
        e.process_died(4, PROCESS_FAULTED, 6);
        e.exit(4).unwrap();
        for (pid, handles) in &mut authority.apps {
            e.exit(*pid).unwrap();
            *handles = [0; 4];
        }
        let before = e.clone();
        for phase in [0, 1] {
            assert!(retirement::authorize(
                e,
                1,
                &authority,
                [authority.launch, authority.process, phase, 0, 0, 0]
            )
            .is_ok());
        }
        retirement::retire(e, &authority).unwrap();
        assert_eq!(*e, before);
    });
}

#[test]
fn ended_or_partial_record_for_a_live_app_fails_before_mutation() {
    run(|e, authority, _| {
        e.process_died(4, PROCESS_FAULTED, 6);
        e.exit(4).unwrap();
        for zeroed in [1, 4] {
            let mut wrong = authority;
            wrong.apps[1].1[..zeroed].fill(0);
            let before = e.clone();
            let args = [wrong.launch, wrong.process, 1, 0, 0, 0];
            assert_eq!(retirement::authorize(e, 1, &wrong, args), Err(-9));
            assert_eq!(retirement::retire(e, &wrong), Err(-9));
            assert_eq!(*e, before);
        }
    });
}

#[test]
fn an_app_that_never_started_is_accepted_only_without_handles() {
    run(|e, mut authority, _| {
        e.process_died(4, PROCESS_FAULTED, 6);
        e.exit(4).unwrap();
        e.exit(3).unwrap();
        authority.apps[1].0 = 0;
        let args = [authority.launch, authority.process, 1, 0, 0, 0];
        assert_eq!(retirement::authorize(e, 1, &authority, args), Err(-9));
        assert_eq!(retirement::retire(e, &authority), Err(-9));
        authority.apps[1].1 = [0; 4];
        assert!(retirement::authorize(e, 1, &authority, args).is_ok());
        assert_eq!(retirement::retire(e, &authority), Ok(()));
    });
}

#[test]
fn absent_second_app_fails_before_any_first_app_handle_changes() {
    run(|e, authority, _| {
        e.process_died(4, PROCESS_FAULTED, 6);
        e.exit(4).unwrap();
        e.exit(3).unwrap();
        assert!(e.is_registered(2));
        assert!(!e.is_registered(3));
        let before = e.clone();
        let args = [authority.launch, authority.process, 1, 0, 0, 0];
        assert_eq!(retirement::authorize(e, 1, &authority, args), Err(-9));
        assert_eq!(*e, before);
        // A stale adapter snapshot must also fail at the mechanism boundary.
        assert_eq!(retirement::retire(e, &authority), Err(-9));
        assert_eq!(*e, before);
        assert_eq!(e.receive(2, authority.apps[0].1[1]), Err(Error::Again));
    });
}

fn channel(e: &mut Engine, owner: u64, sender: u64) -> (u64, u64) {
    let root = e.create_endpoint(owner).unwrap();
    let rx = e.derive(owner, root, RECV).unwrap();
    let tx = e.bootstrap_delegate(owner, root, sender, SEND).unwrap();
    e.close(owner, root).unwrap();
    (rx, tx)
}
fn run(test: impl FnOnce(&mut Engine, Authority, [u64; 4]) + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let mut e = Engine::new();
            for pid in 1..=8 {
                e.register(pid).unwrap();
            }
            let ingress = e.create_endpoint(4).unwrap();
            let apps = [2, 3].map(|pid| {
                let handles = core::array::from_fn(|index| {
                    if index % 2 == 0 {
                        e.bootstrap_delegate(4, ingress, pid, SEND).unwrap()
                    } else {
                        channel(&mut e, pid, 4).0
                    }
                });
                (pid, handles)
            });
            let authority = Authority {
                init: 1,
                launch: e.create_launch(1, IMAGE).unwrap(),
                image: IMAGE,
                process: e.create_process(1, 4).unwrap(),
                compositor: 4,
                apps,
                gated: false,
            };
            // The actual four-endpoint Material owner quota: two private
            // presentation replies, document reply and supervisor control.
            let control = channel(&mut e, 2, 1).0;
            let document = channel(&mut e, 2, 7).0;
            let storage = e
                .create_block_device(
                    7,
                    BlockScope {
                        device: 0,
                        first_sector: 4,
                        sector_count: 580,
                    },
                )
                .unwrap();
            let entropy = e.create_entropy(8).unwrap();
            test(&mut e, authority, [control, document, storage, entropy]);
            assert!(e.check_invariants());
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn retirement_requires_exact_init_launch_dead_process_and_canonical_phase_without_mutation() {
    run(|e, authority, _| {
        let args = [authority.launch, authority.process, 1, 0, 0, 0];
        let before = e.clone();
        assert_eq!(retirement::authorize(e, 1, &authority, args), Err(-9));
        assert_eq!(*e, before);
        e.process_died(4, PROCESS_FAULTED, 6);
        e.exit(4).unwrap();
        let before = e.clone();
        for caller in [0, 2, 3, 5, 6, 7, 8] {
            assert!(retirement::authorize(e, caller, &authority, args).is_err());
        }
        for (index, value) in [
            (0, 0),
            (0, authority.process),
            (1, 0),
            (1, authority.launch),
            (2, 2),
            (3, 1),
            (4, 1),
            (5, 1),
        ] {
            let mut wrong = args;
            wrong[index] = value;
            assert!(retirement::authorize(e, 1, &authority, wrong).is_err());
        }
        let mut wrong = authority;
        wrong.image ^= 1;
        assert!(retirement::authorize(e, 1, &wrong, args).is_err());
        wrong = authority;
        wrong.compositor = 5;
        assert!(retirement::authorize(e, 1, &wrong, args).is_err());
        // Phase 3 opens a service and phase 4 starts one app, never the whole group.
        for phase in [2, 3, 4] {
            let args = [authority.launch, authority.process, phase, 0, 0, 0];
            assert_eq!(retirement::authorize(e, 1, &authority, args), Err(-1));
        }
        assert_eq!(
            retirement::authorize(e, 1, &authority, args),
            Ok(Phase::Retire)
        );
        assert_eq!(*e, before);
    });
}

#[test]
fn dead_peer_does_not_close_app_reply_but_explicit_retirement_does_without_other_authority_changes()
{
    run(|e, authority, preserved| {
        e.process_died(4, PROCESS_FAULTED, 6);
        e.exit(4).unwrap();
        for (pid, handles) in authority.apps {
            for index in [1, 3] {
                assert_eq!(e.receive(pid, handles[index]), Err(Error::Again));
            }
        }
        let before = e.stats();
        assert_eq!(
            retirement::authorize(
                e,
                1,
                &authority,
                [authority.launch, authority.process, 1, 0, 0, 0]
            ),
            Ok(Phase::Retire)
        );
        retirement::retire(e, &authority).unwrap();
        for (pid, handles) in authority.apps {
            for handle in handles {
                assert_eq!(e.send(pid, handle, &Message::new()), Err(Error::BadHandle));
                assert_eq!(e.receive(pid, handle), Err(Error::BadHandle));
            }
        }
        assert_eq!(e.stats().processes, before.processes);
        assert_eq!(e.stats().launch_objects, before.launch_objects);
        assert_eq!(e.stats().process_objects, before.process_objects);
        assert_eq!(e.stats().block_objects, before.block_objects);
        assert_eq!(e.stats().entropy_objects, before.entropy_objects);
        assert!(e.check_launch(1, authority.launch).is_ok());
        assert!(e
            .check_process(1, authority.process, capability_core::OBSERVE)
            .is_ok());
        assert!(e.check_endpoint(2, preserved[0], RECV).is_ok());
        assert!(e.check_endpoint(2, preserved[1], RECV).is_ok());
        assert!(e.check_block(7, preserved[2], BLOCK_READ).is_ok());
        assert!(e.check_entropy(8, preserved[3]).is_ok());
        // Repeated retirement is idempotent. Reused local slots are unrelated
        // generations and must remain live when the old manifest is retried.
        let replacement = e.create_endpoint(3).unwrap();
        retirement::retire(e, &authority).unwrap();
        assert!(e.check_endpoint(3, replacement, RECV).is_ok());
    });
}

#[test]
fn a_failing_service_gets_three_delayed_replacements_until_it_was_quiet() {
    let (mut service, mut all) = (Attempts::NEW, Attempts::NEW);
    // Also right after the start of the machine.
    for (attempt, (now, delay)) in [(5, 0), (105, 100), (305, 200)].into_iter().enumerate() {
        if delay != 0 {
            assert_eq!(service.permit(all, now - 1), Err(-8));
        }
        assert_eq!(service.permit(all, now), Ok(()));
        service.record(now);
        all.record(now);
        // The number that the lasting log stores with the replacement.
        assert_eq!(usize::from(service.count()), attempt + 1);
    }
    // Asking again does not help, and does not extend the series either.
    for now in [306, 1_000, 305 + Attempts::QUIET - 1] {
        assert_eq!(service.permit(all, now), Err(-7));
    }
    assert_eq!(service.permit(all, 305 + Attempts::QUIET), Ok(()));
}

#[test]
fn all_services_together_get_seven_replacements() {
    let mut all = Attempts::NEW;
    for now in 0..u64::from(Attempts::MAX_TOTAL) {
        assert_eq!(Attempts::NEW.permit(all, now), Ok(()));
        all.record(now);
    }
    assert_eq!(Attempts::NEW.permit(all, 7), Err(-7));
}

#[test]
fn a_service_is_named_only_by_its_own_ended_process() {
    let mut e = Box::new(Engine::new());
    for pid in 1..=3 {
        e.register(pid).unwrap();
    }
    let launch = e.create_launch(1, IMAGE).unwrap();
    let service = e.create_process(1, 2).unwrap();
    let other = e.create_process(1, 3).unwrap();
    let authority = Authority::<0> {
        init: 1,
        launch,
        image: IMAGE,
        process: service,
        compositor: 2,
        apps: [],
        gated: false,
    };
    let ask = |e: &Engine, caller, args| retirement::authorize(e, caller, &authority, args);
    assert_eq!(ask(&e, 1, [launch, service, 2, 0, 0, 0]), Err(-9));
    e.process_died(2, PROCESS_FAULTED, 6);
    e.process_died(3, PROCESS_FAULTED, 6);
    assert_eq!(
        ask(&e, 1, [launch, service, 2, 0, 0, 0]),
        Ok(Phase::Service)
    );
    for (caller, args) in [
        (3, [launch, service, 2, 0, 0, 0]),
        (1, [launch, other, 2, 0, 0, 0]),
        (1, [service, service, 2, 0, 0, 0]),
        (1, [launch, service, 0, 0, 0, 0]),
        (1, [launch, service, 1, 0, 0, 0]),
        (1, [launch, service, 5, 0, 0, 0]),
        (1, [launch, service, 2, 8, 0, 0]),
    ] {
        assert!(ask(&e, caller, args).is_err());
    }
    // It has no gates, so nothing opens it.
    assert_eq!(ask(&e, 1, [launch, service, 3, 0, 0, 0]), Err(-1));
}

#[test]
fn a_gated_service_starts_dead_and_opens_alive_and_names_its_epoch() {
    let mut e = Box::new(Engine::new());
    for pid in 1..=3 {
        e.register(pid).unwrap();
    }
    let launch = e.create_launch(1, IMAGE).unwrap();
    let service = e.create_process(1, 2).unwrap();
    let authority = Authority::<0> {
        init: 1,
        launch,
        image: IMAGE,
        process: service,
        compositor: 2,
        apps: [],
        gated: true,
    };
    let ask = |e: &Engine, caller, args| retirement::authorize(e, caller, &authority, args);
    let (start, open) = ([launch, service, 2, 7, 0, 0], [launch, service, 3, 7, 0, 0]);
    let refused = |e: &Engine| {
        for phase in [2, 3] {
            for (caller, args) in [
                (1, [launch, service, phase, 0, 0, 0]),
                (1, [launch, service, phase, 7, 1, 0]),
                (1, [launch, service, phase, 7, 0, 1]),
            ] {
                assert_eq!(ask(e, caller, args), Err(-1));
            }
            assert_eq!(ask(e, 3, [launch, service, phase, 7, 0, 0]), Err(-5));
        }
        for phase in [0, 1, 4, u64::MAX] {
            assert_eq!(ask(e, 1, [launch, service, phase, 7, 0, 0]), Err(-1));
        }
    };
    refused(&e);
    assert_eq!(ask(&e, 1, start), Err(-9));
    assert_eq!(ask(&e, 1, open), Ok(Phase::Open));
    e.process_died(2, PROCESS_FAULTED, 6);
    refused(&e);
    assert_eq!(ask(&e, 1, start), Ok(Phase::Service));
    assert_eq!(ask(&e, 1, open), Err(-9));
}

#[test]
fn an_app_starts_again_only_by_its_own_ended_process() {
    let mut e = Box::new(Engine::new());
    for pid in 1..=3 {
        e.register(pid).unwrap();
    }
    let launch = e.create_launch(1, IMAGE).unwrap();
    let app = e.create_process_with(1, 2, OBSERVE).unwrap();
    let other = e.create_process_with(1, 3, OBSERVE).unwrap();
    let foreign = e.create_launch(3, IMAGE).unwrap();
    let authority = Authority::<0> {
        init: 1,
        launch,
        image: IMAGE,
        process: app,
        compositor: 2,
        apps: [],
        gated: false,
    };
    let ask = |e: &Engine, caller, args| retirement::authorize(e, caller, &authority, args);
    // Its living process is never replaced.
    assert_eq!(ask(&e, 1, [launch, app, 4, 0, 0, 0]), Err(-9));
    e.process_died(2, PROCESS_EXITED, 0);
    e.process_died(3, PROCESS_EXITED, 0);
    assert_eq!(ask(&e, 1, [launch, app, 4, 0, 0, 0]), Ok(Phase::App));
    for (caller, args) in [
        (3, [launch, app, 4, 0, 0, 0]),
        // A right of its own does not make another process init.
        (3, [foreign, app, 4, 0, 0, 0]),
        (1, [launch, other, 4, 0, 0, 0]),
        (1, [app, app, 4, 0, 0, 0]),
        (1, [launch, app, 3, 0, 0, 0]),
        (1, [launch, app, 4, 8, 0, 0]),
        (1, [launch, app, 4, 0, 0, 1]),
        (1, [launch, app, 1 << 32 | 4, 0, 0, 0]),
    ] {
        assert!(ask(&e, caller, args).is_err());
    }
    // Init gave the used process back, so the same call does not start it twice.
    e.close(1, app).unwrap();
    assert!(ask(&e, 1, [launch, app, 4, 0, 0, 0]).is_err());
}

#[test]
fn only_init_starts_anything_again_even_with_the_recorded_handles() {
    let mut e = Box::new(Engine::new());
    for pid in 1..=3 {
        e.register(pid).unwrap();
    }
    let launch = e.create_launch(3, IMAGE).unwrap();
    let process = e.create_process_with(3, 2, OBSERVE).unwrap();
    e.process_died(2, PROCESS_EXITED, 0);
    let mut authority = Authority::<0> {
        init: 1,
        launch,
        image: IMAGE,
        process,
        compositor: 2,
        apps: [],
        gated: false,
    };
    for (phase, wanted) in [(2, Phase::Service), (4, Phase::App)] {
        let args = [launch, process, phase, 0, 0, 0];
        authority.init = 1;
        assert_eq!(retirement::authorize(&e, 3, &authority, args), Err(-5));
        // The same request passes for the caller that the manifest names.
        authority.init = 3;
        assert_eq!(retirement::authorize(&e, 3, &authority, args), Ok(wanted));
    }
}
