//! Pure policy regressions used by the real native init. These tests do not
//! replace the actual syscall, process identities or native frame acceptance.
use nieuw_os_window_session::{
    boot::READY,
    recovery::{ready_bit, Bond, Bonds, Group, Recovery},
};

fn old() -> Group {
    Group {
        generation: 1,
        surface_epoch: 101,
        input_epoch: 201,
    }
}
fn fresh() -> Group {
    Group {
        generation: 2,
        surface_epoch: 102,
        input_epoch: 202,
    }
}
fn ready(group: Group, role: u16) -> [u8; 32] {
    let mut bytes = [0; 32];
    bytes[..4].copy_from_slice(b"IPD1");
    bytes[4..6].copy_from_slice(&1u16.to_le_bytes());
    bytes[6..8].copy_from_slice(&role.to_le_bytes());
    let epoch = if role == 3 {
        group.surface_epoch
    } else {
        group.input_epoch
    };
    bytes[8..16].copy_from_slice(&epoch.to_le_bytes());
    bytes[16..24].copy_from_slice(&group.generation.to_le_bytes());
    bytes[24..].copy_from_slice(&u64::from(role != 2).to_le_bytes());
    bytes
}

#[test]
fn complete_old_ready_mask_never_bypasses_both_pause_acks_or_actual_installation() {
    let mut recovery = Recovery::begin(old()).unwrap();
    assert!(recovery.awaiting_pause());
    for pause in [0, 1, 2, 4, 7, u8::MAX] {
        let before = recovery;
        assert!(!recovery.can_restart(pause));
        assert!(!recovery.can_rebind(old(), 31, pause));
        assert!(!recovery.can_rebind(fresh(), 31, pause));
        assert!(recovery.installed(fresh(), pause).is_err());
        assert!(recovery.rebind_sent(old(), 31, pause).is_err());
        assert_eq!(recovery, before);
        assert!(!recovery.complete(3));
    }
    assert!(recovery.can_restart(3));
    assert!(!recovery.can_rebind(old(), 31, 3));
    assert!(!recovery.can_rebind(fresh(), 31, 3));
    assert!(recovery.rebind_sent(fresh(), 31, 3).is_err());
    recovery.installed(fresh(), 3).unwrap();
    assert!(recovery.awaiting_ready());
    assert!(!recovery.awaiting_pause());
    assert!(!recovery.can_restart(3));
    assert!(!recovery.can_rebind(old(), 31, 0));
}

#[test]
fn fresh_installation_rejects_invalid_or_reused_group_values_without_advancing_stage() {
    for invalid in [
        Group {
            generation: 0,
            ..old()
        },
        Group {
            surface_epoch: 0,
            ..old()
        },
        Group {
            input_epoch: 0,
            ..old()
        },
    ] {
        assert!(Recovery::begin(invalid).is_err());
    }
    for invalid in [
        old(),
        Group {
            generation: 0,
            ..fresh()
        },
        Group {
            surface_epoch: 0,
            ..fresh()
        },
        Group {
            input_epoch: 0,
            ..fresh()
        },
        Group {
            surface_epoch: old().surface_epoch,
            ..fresh()
        },
        Group {
            input_epoch: old().input_epoch,
            ..fresh()
        },
    ] {
        let mut recovery = Recovery::begin(old()).unwrap();
        let before = recovery;
        assert!(recovery.installed(invalid, 3).is_err());
        assert_eq!(recovery, before);
        assert!(recovery.can_restart(3));
    }
}

#[test]
fn rebind_requires_all_three_current_service_roles_and_then_both_new_app_acks() {
    let mut recovery = Recovery::begin(old()).unwrap();
    recovery.installed(fresh(), 3).unwrap();
    let mut mask = 3;
    for (role, index) in [(3, 2), (1, 3), (2, 4)] {
        assert!(!recovery.can_rebind(fresh(), mask, 0));
        assert!(!recovery.complete(3));
        mask |= ready_bit(fresh(), Some(index), READY, &ready(fresh(), role)).unwrap();
    }
    assert_eq!(mask, 31);
    assert!(recovery.can_rebind(fresh(), mask, 0));
    for pause in [1, 2, 3, 4, u8::MAX] {
        assert!(recovery.rebind_sent(fresh(), mask, pause).is_err());
    }
    for missing in [3, 7, 11, 15, 19, 23, 27, 30] {
        assert!(recovery.rebind_sent(fresh(), missing, 0).is_err());
    }
    let before = recovery;
    assert!(recovery.installed(fresh(), 3).is_err());
    assert_eq!(recovery, before);
    recovery.rebind_sent(fresh(), mask, 0).unwrap();
    assert!(recovery.awaiting_rebind_ack());
    assert!(!recovery.awaiting_ready());
    assert!(!recovery.can_restart(3));
    assert!(!recovery.can_rebind(fresh(), mask, 0));
    assert!(recovery.rebind_sent(fresh(), mask, 0).is_err());
    assert!(recovery.installed(fresh(), 3).is_err());
    for incomplete in [0, 1, 2, 4, 7, u8::MAX] {
        assert!(!recovery.complete(incomplete));
    }
    assert!(recovery.complete(3));
}

#[test]
fn old_or_misbound_ready_messages_cannot_supply_fresh_service_bits() {
    for (role, index, bit) in [(1, 3, 8), (2, 4, 16), (3, 2, 4)] {
        let bytes = ready(fresh(), role);
        assert_eq!(ready_bit(fresh(), Some(index), READY, &bytes), Some(bit));
        assert_eq!(
            ready_bit(fresh(), Some(index), READY, &ready(old(), role)),
            None
        );
        assert_eq!(ready_bit(fresh(), Some(index), READY ^ 1, &bytes), None);
        for wrong_sender in [None, Some(0), Some(1), Some(2), Some(3), Some(4), Some(5)] {
            if wrong_sender != Some(index) {
                assert_eq!(ready_bit(fresh(), wrong_sender, READY, &bytes), None);
            }
        }
        for length in [0, 4, 16, 24, 31] {
            assert_eq!(
                ready_bit(fresh(), Some(index), READY, &bytes[..length]),
                None
            );
        }
        let mut long = bytes.to_vec();
        long.push(0);
        assert_eq!(ready_bit(fresh(), Some(index), READY, &long), None);
        for (at, replacement) in [(0, b'X'), (4, 2), (6, 0), (6, 4)] {
            let mut wrong = bytes;
            wrong[at] = replacement;
            assert_eq!(ready_bit(fresh(), Some(index), READY, &wrong), None);
        }
        for at in [8, 16] {
            let mut wrong = bytes;
            wrong[at..at + 8].copy_from_slice(&0u64.to_le_bytes());
            assert_eq!(ready_bit(fresh(), Some(index), READY, &wrong), None);
        }
        let mut wrong_epoch = bytes;
        let stale_epoch = if role == 3 {
            old().surface_epoch
        } else {
            old().input_epoch
        };
        wrong_epoch[8..16].copy_from_slice(&stale_epoch.to_le_bytes());
        assert_eq!(ready_bit(fresh(), Some(index), READY, &wrong_epoch), None);
        let mut wrong_generation = bytes;
        wrong_generation[16..24].copy_from_slice(&old().generation.to_le_bytes());
        assert_eq!(
            ready_bit(fresh(), Some(index), READY, &wrong_generation),
            None
        );
        let mut wrong = bytes;
        wrong[24..].copy_from_slice(&u64::from(role == 2).to_le_bytes());
        assert_eq!(ready_bit(fresh(), Some(index), READY, &wrong), None);
    }
}

#[test]
fn ready_validator_rejects_invalid_current_group_even_with_matching_payload() {
    for current in [
        Group {
            generation: 0,
            ..fresh()
        },
        Group {
            surface_epoch: 0,
            ..fresh()
        },
        Group {
            input_epoch: 0,
            ..fresh()
        },
    ] {
        for (role, index) in [(1, 3), (2, 4), (3, 2)] {
            assert_eq!(
                ready_bit(current, Some(index), READY, &ready(current, role)),
                None
            );
        }
    }
}

#[test]
fn another_recovery_starts_at_pause_and_rejects_every_previous_ready_generation() {
    let mut previous = Recovery::begin(old()).unwrap();
    previous.installed(fresh(), 3).unwrap();
    previous.rebind_sent(fresh(), 31, 0).unwrap();
    assert!(previous.complete(3));
    let current = Group {
        generation: 3,
        surface_epoch: 103,
        input_epoch: 203,
    };
    let mut again = Recovery::begin(fresh()).unwrap();
    assert!(again.awaiting_pause());
    assert!(!again.complete(3));
    assert!(!again.can_rebind(fresh(), 31, 0));
    assert!(!again.can_rebind(current, 31, 0));
    again.installed(current, 3).unwrap();
    for (role, index) in [(1, 3), (2, 4), (3, 2)] {
        for stale in [old(), fresh()] {
            assert_eq!(
                ready_bit(current, Some(index), READY, &ready(stale, role)),
                None
            );
        }
    }
    assert!(!again.can_rebind(current, 3, 0));
    assert!(again.can_rebind(current, 31, 0));
}

#[test]
fn each_manifest_app_must_pause_and_rebind_with_current_service_identities() {
    use nieuw_os_window_session::recovery::{app_mask, ready_bit_with_apps, ready_mask};
    for count in [3, 6, 8] {
        let apps = app_mask(count).unwrap();
        let all = ready_mask(count).unwrap();
        let mut recovery = Recovery::begin_with_apps(old(), count).unwrap();
        for missing in 0..count {
            assert!(!recovery.can_restart(apps & !(1 << missing)));
        }
        assert!(!recovery.can_rebind(fresh(), all, 0));
        recovery.installed(fresh(), apps).unwrap();
        let mut mask = u16::from(apps);
        for (role, offset) in [(3, 0), (1, 1), (2, 2)] {
            let bytes = ready(fresh(), role);
            for app in 0..count {
                assert_eq!(
                    ready_bit_with_apps(fresh(), Some(app), READY, &bytes, count),
                    None
                );
            }
            assert_eq!(
                ready_bit_with_apps(
                    fresh(),
                    Some(count + offset),
                    READY,
                    &ready(old(), role),
                    count
                ),
                None
            );
            assert!(!recovery.can_rebind(fresh(), mask, 0));
            mask |=
                ready_bit_with_apps(fresh(), Some(count + offset), READY, &bytes, count).unwrap();
        }
        assert_eq!(mask, all);
        recovery.rebind_sent(fresh(), mask, 0).unwrap();
        for missing in 0..count {
            assert!(!recovery.complete(apps & !(1 << missing)));
        }
        assert!(recovery.complete(apps));
    }
    for invalid in [0, 1, 9, usize::MAX] {
        assert!(app_mask(invalid).is_none());
        assert!(ready_mask(invalid).is_none());
        assert!(Recovery::begin_with_apps(old(), invalid).is_err());
    }
}

#[test]
fn an_answer_counts_only_for_the_message_it_belongs_to() {
    let mut bonds = Bonds::default();
    // Nothing is due before an app has answered its start.
    assert_eq!((bonds.due(1, true), bonds.due(1, false)), (None, None));
    assert!(bonds.answer(1, 1, false));
    for op in [1, 8] {
        assert!(!bonds.answer(1, op, false));
    }
    bonds.fault();
    assert_eq!(bonds.due(1, false), Some(7));
    bonds.sent(1);
    assert_eq!(bonds.due(1, true), None);
    assert!(!bonds.answer(1, 8, true));
    assert!(bonds.answer(1, 7, true));
    // The rebind waits for the new group.
    assert_eq!((bonds.due(1, false), bonds.due(1, true)), (None, Some(8)));
    bonds.sent(1);
    assert!(bonds.answer(1, 8, false));
    assert_eq!(bonds.mask(&[Bond::Bound]), 2);
}

#[test]
fn an_app_without_a_display_can_always_say_so() {
    for steps in [&[][..], &[1], &[1, 0], &[1, 0, 7]] {
        let mut bonds = Bonds::default();
        for op in steps {
            match op {
                0 => {
                    bonds.fault();
                    bonds.sent(1);
                }
                op => assert!(bonds.answer(1, *op, false)),
            }
        }
        assert!(bonds.answer(1, 7, false));
        assert_eq!((bonds.due(1, false), bonds.due(1, true)), (None, Some(8)));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum App {
    New,
    /// Waits for its start [2].
    Ready,
    /// Has read its boot record and connects next; it answers [8] after a rebind.
    Connecting {
        rebind: bool,
    },
    Open,
    Paused,
}

/// One app and init with their two queues, over every order of steps and three
/// display faults. An app reads its boot record at its start and at a rebind.
#[derive(Clone, PartialEq, Eq, Hash)]
struct World {
    bond: usize,
    inbox: Vec<u8>,
    outbox: Vec<u8>,
    group: u8,
    dead: bool,
    recovering: bool,
    // The group in the boot record when the app last read it.
    held: u8,
    app: App,
}

#[test]
fn a_living_app_always_comes_back_to_the_display() {
    use std::collections::HashSet;
    let start = World {
        bond: 0,
        inbox: vec![2],
        outbox: vec![],
        group: 1,
        dead: false,
        recovering: false,
        held: 0,
        app: App::New,
    };
    let states = [
        Bond::Asked,
        Bond::Bound,
        Bond::Stale,
        Bond::Pausing,
        Bond::Paused,
    ];
    let is = |bonds: &Bonds, bond| bonds.mask(&[bond]) & 1 != 0;
    let mut seen = HashSet::new();
    let mut todo = vec![(start, Bonds::default())];
    let mut settled = 0;
    while let Some((mut world, bonds)) = todo.pop() {
        world.bond = states.iter().position(|b| is(&bonds, *b)).unwrap();
        if !seen.insert(world.clone()) {
            continue;
        }
        let before = todo.len();
        let mut next = world.clone();
        let message = world.inbox.first().copied();
        let moved = match (world.app, message) {
            (App::New, _) => {
                (next.app, next.held) = (App::Ready, world.group);
                next.outbox.push(1);
                true
            }
            (App::Connecting { rebind }, _) => {
                if world.dead || world.held != world.group {
                    next.app = App::Paused;
                    next.outbox.push(7);
                } else {
                    next.app = App::Open;
                    if rebind {
                        next.outbox.push(8);
                    }
                }
                true
            }
            (App::Ready, Some(2)) => {
                next.inbox.remove(0);
                next.app = App::Connecting { rebind: false };
                true
            }
            (App::Open, Some(7)) => {
                next.inbox.remove(0);
                next.app = App::Paused;
                next.outbox.push(7);
                true
            }
            (App::Open, None) if world.held != world.group => {
                next.app = App::Paused;
                next.outbox.push(7);
                true
            }
            (App::Paused, Some(7)) => {
                next.inbox.remove(0);
                true
            }
            (App::Paused, Some(8)) => {
                assert_ne!(world.held, world.group, "a second rebind to one group");
                next.inbox.remove(0);
                (next.app, next.held) = (App::Connecting { rebind: true }, world.group);
                true
            }
            (app, Some(op)) => panic!("[{op}] for an app that is {app:?}"),
            (_, None) => false,
        };
        if moved {
            todo.push((next, bonds));
        }
        // Init.
        if !world.outbox.is_empty() {
            let (mut next, mut bonds) = (world.clone(), bonds);
            let op = next.outbox.remove(0);
            assert!(bonds.answer(0, op, world.recovering));
            todo.push((next, bonds));
        }
        if let Some(op) = bonds.due(0, !world.dead && !world.recovering) {
            let (mut next, mut bonds) = (world.clone(), bonds);
            assert!(op == 7 || !world.dead, "a rebind to a group that is gone");
            next.inbox.push(op);
            bonds.sent(0);
            todo.push((next, bonds));
        }
        if world.dead && !world.recovering {
            let (mut next, mut bonds) = (world.clone(), bonds);
            next.recovering = true;
            bonds.fault();
            todo.push((next, bonds));
        }
        // In time or late. An answer that comes just before it is read after it.
        if world.recovering {
            let mut next = world.clone();
            (next.group, next.dead, next.recovering) = (world.group + 1, false, false);
            todo.push((next, bonds));
        }
        if todo.len() == before {
            // Nothing is left to do: the app is back.
            assert!(
                world.app == App::Open && world.held == world.group && is(&bonds, Bond::Bound),
                "a living app without a display"
            );
            settled += 1;
        }
        if !world.dead && world.group < 4 {
            let mut next = world;
            next.dead = true;
            todo.push((next, bonds));
        }
    }
    assert!(settled > 0 && seen.len() > 200, "{} states", seen.len());
}
