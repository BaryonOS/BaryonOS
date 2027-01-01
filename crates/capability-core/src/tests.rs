extern crate std;
use super::*;
use std::{thread, vec::Vec};

// Large fixed tables deliberately live on a large host-test thread stack. The
// kernel uses const static initialization and never constructs them on a stack.
fn run(f: impl FnOnce(&mut Engine) + Send + 'static) {
    thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let mut e = Engine::new();
            f(&mut e);
            assert!(e.check_invariants());
        })
        .unwrap()
        .join()
        .unwrap();
}
fn setup(e: &mut Engine, n: u64) {
    for pid in 1..=n {
        e.register(pid).unwrap();
    }
}
fn assert_atomic<T: core::fmt::Debug>(
    e: &mut Engine,
    expected: Error,
    f: impl FnOnce(&mut Engine) -> Result<T, Error>,
) {
    let before = e.clone();
    assert_eq!(f(e).unwrap_err(), expected);
    assert!(
        *e == before,
        "failure changed authority, resources or generations"
    );
    assert!(e.check_invariants());
}
fn cap_message(handle: u64, rights: u64) -> Message {
    let mut m = Message::new();
    m.len = 1;
    m.data[0] = 42;
    m.cap_count = 1;
    m.caps[0] = Cap { handle, rights };
    m
}
fn destination(e: &mut Engine) -> (u64, u64) {
    let root = e.create_endpoint(2).unwrap();
    let send = e.bootstrap_delegate(2, root, 1, SEND).unwrap();
    (root, send)
}

/// As many processes as the tables hold.
const FULL: u64 = MAX_PROCESSES as u64;

#[test]
fn m6_explicit_write_flush_roots_preserve_legacy_rights_and_type_boundary() {
    run(|e| {
        setup(e, 2);
        assert_eq!(ALL_RIGHTS, 31);
        assert_eq!(BLOCK_READ_RIGHTS, 29);
        assert_eq!(BLOCK_RIGHTS, 125);
        let legacy = e.create_block_device(1, block_scope()).unwrap();
        for required in [BLOCK_WRITE, BLOCK_FLUSH, BLOCK_WRITE | BLOCK_FLUSH] {
            assert_atomic(e, Error::Access, |e| e.check_block(1, legacy, required));
        }
        let root = e
            .create_block_device_with_rights(1, block_scope(), BLOCK_RIGHTS)
            .unwrap();
        let endpoint = e.create_endpoint(1).unwrap();
        assert_atomic(e, Error::Type, |e| e.check_block(1, endpoint, BLOCK_WRITE));
        assert_atomic(e, Error::Type, |e| e.check_endpoint(1, root, SEND));
        assert_atomic(e, Error::Invalid, |e| e.derive(1, endpoint, BLOCK_WRITE));
        let rwf = BLOCK_READ | BLOCK_WRITE | BLOCK_FLUSH;
        assert_eq!(rwf, 97);
        let service = e.bootstrap_delegate(1, root, 2, rwf).unwrap();
        e.close(1, root).unwrap();
        assert_eq!(
            e.check_block(2, service, rwf).unwrap().scope(),
            block_scope()
        );
        assert_atomic(e, Error::Access, |e| e.derive(2, service, rwf));
        assert_atomic(e, Error::Access, |e| e.derive(2, service, 128));
    });
}

#[test]
fn m6_manifest_masks_and_subset_failures_are_transactional() {
    run(|e| {
        setup(e, 2);
        for rights in [RECV, 128, u64::MAX] {
            assert_atomic(e, Error::Invalid, |e| {
                e.create_block_device_with_rights(1, block_scope(), rights)
            });
        }
        let root = e
            .create_block_device_with_rights(1, block_scope(), BLOCK_RIGHTS)
            .unwrap();
        for rights in 0..256 {
            if rights & !BLOCK_RIGHTS == 0 {
                let derived = e.derive(1, root, rights).unwrap();
                assert_eq!(
                    e.check_block(1, derived, rights).unwrap().scope(),
                    block_scope()
                );
                e.close(1, derived).unwrap();
            } else {
                assert_atomic(e, Error::Invalid, |e| e.derive(1, root, rights));
            }
        }
        let read = e.derive(1, root, BLOCK_READ | DERIVE | TRANSFER).unwrap();
        for rights in [BLOCK_WRITE, BLOCK_FLUSH] {
            assert_atomic(e, Error::Access, |e| e.derive(1, read, rights));
            assert_atomic(e, Error::Access, |e| {
                e.bootstrap_delegate(1, read, 2, rights)
            });
        }
    });
}

#[test]
fn m6_queued_write_authority_revoke_exit_and_generation_remain_bounded() {
    run(|e| {
        setup(e, 3);
        let (recv, send) = destination(e);
        let root = e
            .create_block_device_with_rights(1, block_scope(), BLOCK_RIGHTS)
            .unwrap();
        let key = e.check_block(1, root, BLOCK_WRITE).unwrap().object_key();
        e.send(1, send, &cap_message(root, BLOCK_WRITE | BLOCK_FLUSH))
            .unwrap();
        let m = e.receive(2, recv).unwrap();
        let transferred = m.caps[0].handle;
        assert_eq!(
            e.check_block(2, transferred, BLOCK_WRITE | BLOCK_FLUSH)
                .unwrap()
                .object_key(),
            key
        );
        assert_atomic(e, Error::Access, |e| {
            e.check_block(2, transferred, BLOCK_READ)
        });
        e.send(1, send, &cap_message(root, BLOCK_WRITE)).unwrap();
        e.revoke(1, root).unwrap();
        assert_atomic(e, Error::Revoked, |e| {
            e.check_block(2, transferred, BLOCK_WRITE)
        });
        assert_atomic(e, Error::Again, |e| e.receive(2, recv));
        e.close(2, transferred).unwrap();
        e.close(1, root).unwrap();
        let replacement = e
            .create_block_device_with_rights(3, block_scope(), BLOCK_RIGHTS)
            .unwrap();
        assert_ne!(
            e.check_block(3, replacement, BLOCK_FLUSH)
                .unwrap()
                .object_key(),
            key
        );
        assert_atomic(e, Error::BadHandle, |e| e.check_block(1, root, BLOCK_WRITE));
        let delegated = e
            .bootstrap_delegate(3, replacement, 2, BLOCK_WRITE)
            .unwrap();
        e.exit(3).unwrap();
        assert_atomic(e, Error::Revoked, |e| {
            e.check_block(2, delegated, BLOCK_WRITE)
        });
        e.close(2, delegated).unwrap();
    });
}

#[test]
fn m6_writable_objects_do_not_reduce_endpoint_or_separate_block_quota() {
    run(|e| {
        setup(e, FULL);
        for pid in 1..=FULL {
            for _ in 0..MAX_OWNED_ENDPOINTS {
                e.create_endpoint(pid).unwrap();
            }
        }
        for _ in 0..MAX_BLOCK_DEVICES {
            e.create_block_device_with_rights(1, block_scope(), BLOCK_RIGHTS)
                .unwrap();
        }
        assert_eq!(e.stats().endpoints, MAX_ENDPOINTS);
        assert_eq!(e.stats().block_objects, 4);
        assert_atomic(e, Error::Quota, |e| {
            e.create_block_device_with_rights(2, block_scope(), BLOCK_RIGHTS)
        });
    });
}

#[test]
fn ks10_wire_exact_offsets_canonical_fields_and_misaligned_byte_source() {
    let mut m = Message::new();
    m.tag = u64::MAX;
    m.len = 256;
    m.cap_count = 2;
    m.data = [0xa5; 256];
    m.caps = [
        Cap {
            handle: u64::MAX,
            rights: ALL_RIGHTS,
        },
        Cap {
            handle: 9,
            rights: 0,
        },
    ];
    let wire = m.encode();
    assert_eq!(wire.len(), 320);
    assert_eq!(&wire[8..16], &u64::MAX.to_le_bytes());
    assert_eq!(&wire[16..20], &256u32.to_le_bytes());
    assert_eq!(&wire[32..40], &u64::MAX.to_le_bytes());
    let mut misaligned = [0u8; 321];
    misaligned[1..].copy_from_slice(&wire);
    let aligned_bytes: &[u8; 320] = misaligned[1..].try_into().unwrap();
    assert_eq!(Message::decode(aligned_bytes), Ok(m));
    for (offset, bytes, expected) in [
        (16, 257u32.to_le_bytes(), Error::MessageSize),
        (20, 3u32.to_le_bytes(), Error::MessageSize),
    ] {
        let mut b = Message::new().encode();
        b[offset..offset + 4].copy_from_slice(&bytes);
        assert_eq!(Message::decode(&b), Err(expected));
    }
    for offset in [0, 24, 32, 40, 48, 56, 64, 319] {
        let mut b = Message::new().encode();
        b[offset] = 1;
        assert_eq!(Message::decode(&b), Err(Error::Invalid));
    }
    // Huge integer fields are bounded before a slice/index operation is used.
    for offset in [16, 20] {
        let mut b = Message::new().encode();
        b[offset..offset + 4].fill(255);
        assert_eq!(Message::decode(&b), Err(Error::MessageSize));
    }
}

#[test]
fn monotone_process_identity_quota_and_process_row_reuse() {
    run(|e| {
        setup(e, FULL);
        assert_atomic(e, Error::Quota, |e| e.register(FULL + 1));
        e.exit(1).unwrap();
        e.register(65536).unwrap();
        assert_atomic(e, Error::Invalid, |e| e.register(1));
        assert_atomic(e, Error::Invalid, |e| e.register(0));
        assert_atomic(e, Error::Invalid, |e| e.register(65536));
        assert_eq!(e.stats().processes, MAX_PROCESSES);
    });
}

#[test]
fn ks12_process_local_numeric_collision_and_stale_handles() {
    run(|e| {
        setup(e, 2);
        let a = e.create_endpoint(1).unwrap();
        let b = e.create_endpoint(2).unwrap();
        assert_eq!(a, b);
        // The equal numeric handle resolves only to A's own endpoint.
        e.send(1, b, &Message::new()).unwrap();
        assert_eq!(e.receive(1, a).unwrap().sender_pid, 1);
        assert_atomic(e, Error::Again, |e| e.receive(2, b));
        let other = e.derive(2, b, SEND).unwrap();
        assert_atomic(e, Error::BadHandle, |e| e.check_endpoint(1, other, SEND));
        let old = e.derive(1, a, SEND).unwrap();
        e.close(1, old).unwrap();
        let fresh = e.derive(1, a, SEND).unwrap();
        assert_ne!(old, fresh);
        assert_atomic(e, Error::BadHandle, |e| e.send(1, old, &Message::new()));
        for h in [
            0,
            1,
            u64::MAX,
            (1u64 << 32) | 256,
            (1u64 << 32) | u64::from(u32::MAX),
        ] {
            assert_atomic(e, Error::BadHandle, |e| e.close(1, h));
        }
    });
}

#[test]
fn ks13_attenuation_transfer_and_zero_rights() {
    run(|e| {
        setup(e, 3);
        let a = e.create_endpoint(1).unwrap();
        let (b, dest) = destination(e);
        assert_atomic(e, Error::Invalid, |e| e.derive(1, a, 32));
        let send = e.derive(1, a, SEND).unwrap();
        let zero = e.derive(1, a, 0).unwrap();
        assert_atomic(e, Error::Access, |e| e.derive(1, send, SEND));
        // Existing capability authority is checked before the requested fields.
        assert_atomic(e, Error::Access, |e| e.derive(1, send, 32));
        assert_atomic(e, Error::Access, |e| e.bootstrap_delegate(1, send, 3, 32));
        assert_atomic(e, Error::Access, |e| e.send(1, zero, &Message::new()));
        let derive = e.derive(1, a, DERIVE).unwrap();
        assert_atomic(e, Error::Access, |e| e.derive(1, derive, SEND));
        assert_atomic(e, Error::Access, |e| {
            e.send(1, dest, &cap_message(send, SEND))
        });
        assert_atomic(e, Error::Access, |e| {
            e.send(1, dest, &cap_message(send, 32))
        });
        assert_atomic(e, Error::Access, |e| e.send(1, dest, &cap_message(a, RECV)));
        assert_atomic(e, Error::Access, |e| e.bootstrap_delegate(1, a, 3, RECV));
        assert_atomic(e, Error::Invalid, |e| e.send(1, dest, &cap_message(a, 32)));
        e.send(1, dest, &cap_message(a, 0)).unwrap();
        let m = e.receive(2, b).unwrap();
        assert_eq!(m.caps[0].rights, 0);
        assert_atomic(e, Error::Access, |e| {
            e.check_endpoint(2, m.caps[0].handle, SEND)
        });
        assert!(e.check_endpoint(1, a, RECV).is_ok());
    });
}

#[test]
fn ks10_message_rejection_and_endpoint_priority_are_atomic() {
    run(|e| {
        setup(e, 2);
        let (_root, dest) = destination(e);
        let mut invalid = Message::new();
        invalid.len = 257;
        assert_atomic(e, Error::BadHandle, |e| e.send(1, 0, &invalid));
        assert_atomic(e, Error::MessageSize, |e| e.send(1, dest, &invalid));
        for field in 0..5 {
            let mut m = Message::new();
            match field {
                0 => m.sender_pid = 1,
                1 => m.reserved = 1,
                2 => m.caps[0].handle = 1,
                3 => m.caps[1].rights = 1,
                _ => m.data[255] = 1,
            };
            assert_atomic(e, Error::Invalid, |e| e.send(1, dest, &m));
        }
    });
}

#[test]
fn a_sender_leaves_a_place_for_each_other_sender() {
    run(|e| {
        setup(e, 4);
        let root = e.create_endpoint(4).unwrap();
        let middle = e.derive(4, root, ALL_RIGHTS & !RECV).unwrap();
        let [a, b] = [1, 2].map(|pid| e.bootstrap_delegate(4, root, pid, SEND).unwrap());
        let c = e.bootstrap_delegate(4, middle, 3, SEND | DERIVE).unwrap();
        for _ in 0..QUEUE_CAPACITY - 2 {
            e.send(1, a, &Message::new()).unwrap();
        }
        // The owner reads the queue, so it takes no place that others need.
        assert_atomic(e, Error::Again, |e| e.send(4, root, &Message::new()));
        assert_atomic(e, Error::Again, |e| e.send(1, a, &Message::new()));
        assert_eq!(e.endpoint_queue_ready(1, a, SEND), Ok(false));
        assert_eq!(e.capless_endpoint_ready(1, a, SEND), Ok(false));
        assert_eq!(e.endpoint_queue_ready(2, b, SEND), Ok(true));
        e.send(2, b, &Message::new()).unwrap();
        assert_atomic(e, Error::Again, |e| e.send(2, b, &Message::new()));
        // A process that can no longer send keeps no place, for each way to lose the right.
        let ways: [&dyn Fn(&mut Engine); 3] = [
            &|e| e.close(3, c).unwrap(),
            &|e| e.revoke(4, middle).unwrap(),
            &|e| {
                e.derive(3, c, DERIVE).unwrap();
                e.close(3, c).unwrap();
            },
        ];
        for lose in ways {
            let mut left = e.clone();
            lose(&mut left);
            left.send(1, a, &Message::new()).unwrap();
        }
        e.send(3, c, &Message::new()).unwrap();
        assert_eq!(e.stats().queued_messages, QUEUE_CAPACITY);
        assert_atomic(e, Error::Again, |e| e.send(3, c, &Message::new()));
        // Every sender has a message, so a free place is for the first that takes it.
        e.receive(4, root).unwrap();
        e.send(1, a, &Message::new()).unwrap();
    });
}

#[test]
fn a_sender_without_a_message_can_always_send() {
    for senders in [4, MAX_PROCESSES - 1] {
        run(move |e| {
            let owner = senders as u64 + 1;
            setup(e, owner);
            let root = e.create_endpoint(owner).unwrap();
            let handles: Vec<_> = (1..owner)
                .map(|pid| e.bootstrap_delegate(owner, root, pid, SEND).unwrap())
                .collect();
            let mut queued = [0_u32; MAX_PROCESSES];
            let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
            let mut refused = 0;
            for _ in 0..20_000 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                // Few steps read, so the queue is mostly full. The owner sends too.
                let sender = (seed >> 8) as usize % (senders + 1);
                if seed.is_multiple_of(owner) {
                    if let Ok(message) = e.receive(owner, root) {
                        queued[message.sender_pid as usize - 1] -= 1;
                    }
                    continue;
                }
                let handle = handles.get(sender).copied().unwrap_or(root);
                let sent = e.send(sender as u64 + 1, handle, &Message::new()).is_ok();
                assert!(sent || sender == senders || queued[sender] != 0);
                queued[sender] += u32::from(sent);
                refused += u32::from(!sent);
            }
            assert!(refused > 1_000);
        });
    }
}

#[test]
fn every_other_process_finds_a_place_at_once() {
    run(|e| {
        setup(e, FULL);
        let root = e.create_endpoint(FULL).unwrap();
        let handles: Vec<_> = (1..FULL)
            .map(|pid| e.bootstrap_delegate(FULL, root, pid, SEND).unwrap())
            .collect();
        // The first one takes all that it may.
        while e.send(1, handles[0], &Message::new()).is_ok() {}
        for (pid, handle) in (2..).zip(&handles[1..]) {
            e.send(pid, *handle, &Message::new()).unwrap();
        }
        assert_eq!(e.stats().queued_messages, QUEUE_CAPACITY);
    });
}

#[test]
fn ks11_snapshot_fifo_and_queue_quota() {
    run(|e| {
        setup(e, 2);
        let (root, dest) = destination(e);
        for tag in 0..QUEUE_CAPACITY as u64 {
            let mut m = Message::new();
            m.tag = tag;
            m.len = 1;
            m.data[0] = tag as u8;
            e.send(1, dest, &m).unwrap();
            m.tag = 999;
            m.data[0] = 255;
            assert_eq!(m.tag, 999);
        }
        assert_atomic(e, Error::Again, |e| e.send(1, dest, &Message::new()));
        for tag in 0..QUEUE_CAPACITY as u64 {
            let m = e.receive(2, root).unwrap();
            assert_eq!(m.sender_pid, 1);
            assert_eq!(m.tag, tag);
            assert_eq!(m.data[0], tag as u8);
            assert!(m.data[1..].iter().all(|x| *x == 0));
            assert_eq!(m.caps, [Cap::EMPTY; 2]);
        }
        assert_atomic(e, Error::Again, |e| e.receive(2, root));
        // Exercise ring wrap rather than only head=0.
        for tag in 16..40 {
            let mut m = Message::new();
            m.tag = tag;
            e.send(1, dest, &m).unwrap();
            assert_eq!(e.receive(2, root).unwrap().tag, tag);
        }
    });
}

#[test]
fn ks15_receive_reserves_both_slots_before_commit() {
    run(|e| {
        setup(e, 2);
        let a = e.create_endpoint(1).unwrap();
        let (b, dest) = destination(e);
        let mut m = cap_message(a, SEND);
        m.cap_count = 2;
        m.caps[1] = Cap {
            handle: a,
            rights: 0,
        };
        e.send(1, dest, &m).unwrap();
        let mut handles = Vec::new();
        while let Ok(h) = e.derive(2, b, 0) {
            handles.push(h);
        }
        assert_eq!(handles.len(), 254);
        assert_atomic(e, Error::Quota, |e| e.receive(2, b));
        e.close(2, handles.pop().unwrap()).unwrap();
        assert_atomic(e, Error::Quota, |e| e.receive(2, b));
        e.close(2, handles.pop().unwrap()).unwrap();
        let received = e.receive(2, b).unwrap();
        assert_ne!(received.caps[0].handle, received.caps[1].handle);
        assert_eq!(received.caps[0].rights, SEND);
        assert_eq!(received.caps[1].rights, 0);
        e.check_endpoint(2, received.caps[0].handle, SEND).unwrap();
        e.check_endpoint(1, a, SEND).unwrap();
    });
}

#[test]
fn ks15_two_cap_send_global_node_exhaustion_has_no_partial_node() {
    run(|e| {
        setup(e, 5);
        let mut roots = [0u64; 5];
        for pid in 1..=5 {
            roots[(pid - 1) as usize] = e.create_endpoint(pid).unwrap();
        }
        let dest = e.bootstrap_delegate(2, roots[1], 1, SEND).unwrap();
        for pid in 1..=5 {
            while e.nodes.iter().filter(|n| n.live).count() < 1023 {
                if e.derive(pid, roots[(pid - 1) as usize], 0).is_err() {
                    break;
                }
            }
        }
        assert_eq!(e.nodes.iter().filter(|n| n.live).count(), 1023);
        let mut m = cap_message(roots[0], 0);
        m.cap_count = 2;
        m.caps[1] = m.caps[0];
        assert_atomic(e, Error::Quota, |e| e.send(1, dest, &m));
        e.send(1, dest, &cap_message(roots[0], 0)).unwrap();
        assert_eq!(e.nodes.iter().filter(|n| n.live).count(), 1024);
        assert_atomic(e, Error::Quota, |e| e.derive(5, roots[4], 0));
    });
}

#[test]
fn ks15_depth_eight_parent_retention_and_reclamation() {
    run(|e| {
        setup(e, 2);
        let root = e.create_endpoint(1).unwrap();
        let mut h = root;
        let mut chain = Vec::new();
        for _ in 0..8 {
            h = e.derive(1, h, ALL_RIGHTS).unwrap();
            chain.push(h);
        }
        assert_atomic(e, Error::Quota, |e| e.derive(1, h, 0));
        assert_atomic(e, Error::Quota, |e| e.bootstrap_delegate(1, h, 2, SEND));
        e.close(1, root).unwrap();
        for parent in &chain[..7] {
            e.close(1, *parent).unwrap();
        }
        assert_eq!(e.stats().nodes, 9);
        e.check_endpoint(1, h, RECV).unwrap();
        e.close(1, h).unwrap();
        assert_eq!(e.stats().nodes, 0);
        assert_eq!(e.stats().endpoints, 0);
    });
}

#[test]
fn ks13_all_transfer_authority_precedes_any_depth_resource_failure() {
    run(|e| {
        setup(e, 2);
        let a = e.create_endpoint(1).unwrap();
        let (_b, dest) = destination(e);
        let mut deep = a;
        for _ in 0..8 {
            deep = e.derive(1, deep, ALL_RIGHTS).unwrap();
        }
        let shallow = e.derive(1, a, SEND).unwrap();
        let mut m = cap_message(deep, 0);
        m.cap_count = 2;
        m.caps[1] = Cap {
            handle: 0,
            rights: 0,
        };
        assert_atomic(e, Error::BadHandle, |e| e.send(1, dest, &m));
        m.caps[1] = Cap {
            handle: shallow,
            rights: 0,
        };
        assert_atomic(e, Error::Access, |e| e.send(1, dest, &m));
        m.caps[1] = Cap {
            handle: a,
            rights: 0,
        };
        assert_atomic(e, Error::Quota, |e| e.send(1, dest, &m));
    });
}

#[test]
fn ks14_revoke_is_not_array_order_dependent_and_preserves_own_node() {
    run(|e| {
        setup(e, 3);
        let spare = e.create_endpoint(3).unwrap();
        let root = e.create_endpoint(1).unwrap();
        let child = e
            .bootstrap_delegate(1, root, 2, SEND | TRANSFER | REVOKE)
            .unwrap();
        e.close(3, spare).unwrap();
        let grandchild = e.bootstrap_delegate(2, child, 3, SEND).unwrap();
        let g = e.resolve(3, grandchild).unwrap();
        let c = e.resolve(2, child).unwrap();
        assert!(g < c, "fixture must put child before parent in array");
        e.revoke(1, root).unwrap();
        e.check_endpoint(1, root, SEND).unwrap();
        assert_atomic(e, Error::Revoked, |e| e.check_endpoint(2, child, SEND));
        assert_atomic(e, Error::Revoked, |e| e.check_endpoint(3, grandchild, SEND));
        e.close(2, child).unwrap();
        e.close(3, grandchild).unwrap();
        assert_eq!(e.stats().nodes, 1);
    });
}

#[test]
fn ks14_revoke_cancels_whole_queued_transfer_but_preserves_fifo() {
    run(|e| {
        setup(e, 3);
        let root = e.create_endpoint(1).unwrap();
        let foreign = e.create_endpoint(3).unwrap();
        let cap = e
            .bootstrap_delegate(3, foreign, 1, SEND | TRANSFER)
            .unwrap();
        let (b, dest) = destination(e);
        let mut doomed = cap_message(root, SEND);
        doomed.tag = 1;
        doomed.cap_count = 2;
        doomed.caps[1] = Cap {
            handle: cap,
            rights: SEND,
        };
        e.send(1, dest, &doomed).unwrap();
        let mut plain = Message::new();
        plain.tag = 2;
        e.send(1, dest, &plain).unwrap();
        e.revoke(1, root).unwrap();
        assert_eq!(e.stats().queued_messages, 1);
        let good = e.receive(2, b).unwrap();
        assert_eq!(good.tag, 2);
        assert_eq!(good.cap_count, 0);
        assert_atomic(e, Error::Again, |e| e.receive(2, b));
        e.check_endpoint(1, cap, SEND).unwrap();
    });
}

#[test]
fn ks14_revocation_after_delivery_and_close_do_not_recall_bytes() {
    run(|e| {
        setup(e, 2);
        let a = e.create_endpoint(1).unwrap();
        let (b, dest) = destination(e);
        e.send(1, dest, &cap_message(a, SEND)).unwrap();
        let delivered = e.receive(2, b).unwrap();
        e.revoke(1, a).unwrap();
        assert_eq!(delivered.data[0], 42);
        assert_atomic(e, Error::Revoked, |e| {
            e.check_endpoint(2, delivered.caps[0].handle, SEND)
        });
        e.close(2, delivered.caps[0].handle).unwrap();
        e.check_endpoint(1, a, RECV).unwrap();
    });
}

#[test]
fn ks16_last_receive_close_tombstone_and_revoked_before_closed() {
    run(|e| {
        setup(e, 2);
        let root = e.create_endpoint(1).unwrap();
        let recv = e.derive(1, root, RECV).unwrap();
        let send = e.bootstrap_delegate(1, root, 2, SEND).unwrap();
        e.close(1, root).unwrap();
        e.send(2, send, &Message::new()).unwrap();
        e.close(1, recv).unwrap();
        assert_eq!(e.stats().queued_messages, 0);
        assert_atomic(e, Error::Closed, |e| e.send(2, send, &Message::new()));
        assert_eq!(e.stats().endpoints, 1);
        e.close(2, send).unwrap();
        assert_eq!(e.stats().nodes, 0);
        assert_eq!(e.stats().endpoints, 0);
        let root = e.create_endpoint(1).unwrap();
        let send = e.bootstrap_delegate(1, root, 2, SEND).unwrap();
        e.revoke(1, root).unwrap();
        e.close(1, root).unwrap();
        assert_atomic(e, Error::Revoked, |e| e.check_endpoint(2, send, SEND));
        e.close(2, send).unwrap();
    });
}

/// A03-T2c-3 product contract (owner decision A, 25 Nov 2026): an endpoint
/// closes no later than its owner's exit. The task-grant broker detects client
/// exit by its reply SEND failing, so this pins the task_grant.rs topology:
/// client-owned root, SEND delegated to the broker, client keeps a derived
/// RECV and closes the root. Fault, kill and orphan exits reach the same
/// `Engine::exit` in the kernel; only the engine half is tested here.
#[test]
fn a03_owned_reply_endpoint_closes_no_later_than_owner_exit() {
    run(|e| {
        let (broker, client, other, third) = (1, 2, 3, 4);
        setup(e, 4);
        let reply = |e: &mut Engine, owner: u64| {
            let root = e.create_endpoint(owner).unwrap();
            let send = e.bootstrap_delegate(owner, root, broker, SEND).unwrap();
            let recv = e.derive(owner, root, RECV).unwrap();
            e.close(owner, root).unwrap();
            (send, recv)
        };
        let (to_client, client_recv) = reply(e, client);
        let (to_other, other_recv) = reply(e, other);
        e.send(broker, to_client, &Message::new()).unwrap();
        e.check_endpoint(client, client_recv, RECV).unwrap();
        assert_eq!(e.stats().queued_messages, 1);

        e.exit(client).unwrap();
        // Revoked, not Closed: exit revokes before it closes. Atomic, nothing queued.
        assert_eq!(e.stats().queued_messages, 0);
        assert_atomic(e, Error::Revoked, |e| {
            e.send(broker, to_client, &Message::new())
        });
        assert_atomic(e, Error::Revoked, |e| {
            e.check_endpoint(broker, to_client, SEND)
        });
        // Another client's reply path is untouched, so only its grants retire.
        e.send(broker, to_other, &Message::new()).unwrap();
        e.receive(other, other_recv).unwrap();

        // Only the owner can ever receive: RECV is never delegated or transferred,
        // so no client can listen on an endpoint that outlives it. An endpoint
        // owned by anyone else survives a client's exit, so T2c-3 must keep the
        // reply endpoint client-owned.
        let root = e.create_endpoint(third).unwrap();
        let to_third = e.bootstrap_delegate(third, root, broker, SEND).unwrap();
        assert_atomic(e, Error::Access, |e| {
            e.bootstrap_delegate(third, root, other, RECV)
        });
        assert_atomic(e, Error::Access, |e| {
            e.send(third, root, &cap_message(root, RECV))
        });
        e.exit(other).unwrap();
        assert_atomic(e, Error::Revoked, |e| {
            e.check_endpoint(broker, to_other, SEND)
        });
        e.send(broker, to_third, &Message::new()).unwrap();
    });
}

#[test]
fn ks16_exit_revokes_received_and_issued_descendants_and_queued_caps() {
    run(|e| {
        setup(e, 3);
        let root = e.create_endpoint(1).unwrap();
        let b = e.bootstrap_delegate(1, root, 2, SEND | TRANSFER).unwrap();
        let c = e.bootstrap_delegate(2, b, 3, SEND).unwrap();
        let inbox = e.create_endpoint(3).unwrap();
        let to_c = e.bootstrap_delegate(3, inbox, 2, SEND).unwrap();
        e.send(2, to_c, &cap_message(b, SEND)).unwrap();
        assert_eq!(e.stats().queued_messages, 1);
        e.exit(2).unwrap();
        assert_eq!(e.stats().queued_messages, 0);
        assert_atomic(e, Error::Revoked, |e| e.check_endpoint(3, c, SEND));
        e.check_endpoint(1, root, RECV).unwrap();
        e.close(3, c).unwrap();
        e.exit(1).unwrap();
        e.exit(3).unwrap();
        assert_eq!(e.stats().nodes, 0);
        assert_eq!(e.stats().endpoints, 0);
        assert_eq!(e.stats().handles, 0);
    });
}

#[test]
fn ks15_slot_node_object_max_generation_retire_without_aba() {
    run(|e| {
        setup(e, 1);
        e.processes[0].slots[1].generation = u32::MAX;
        e.nodes[0].generation = u32::MAX;
        e.endpoints[0].generation = u32::MAX;
        let old = e.create_endpoint(1).unwrap();
        e.close(1, old).unwrap();
        assert!(e.processes[0].slots[1].retired && e.nodes[0].retired && e.endpoints[0].retired);
        let new = e.create_endpoint(1).unwrap();
        assert_ne!(old, new);
        assert_atomic(e, Error::BadHandle, |e| e.check_endpoint(1, old, SEND));
        assert_eq!(e.stats().retired_slots, 1);
        assert_eq!(e.stats().retired_nodes, 1);
        assert_eq!(e.stats().retired_endpoints, 1);
    });
}

#[test]
fn one_process_at_its_endpoint_limit_leaves_the_others_their_share() {
    run(|e| {
        setup(e, FULL);
        for _ in 0..MAX_OWNED_ENDPOINTS {
            e.create_endpoint(1).unwrap();
        }
        // The seventh is refused although the table has room.
        assert!(e.available_endpoints() > 0);
        assert_atomic(e, Error::Quota, |e| e.create_endpoint(1));
        for pid in 2..=FULL {
            for _ in 0..MAX_OWNED_ENDPOINTS {
                e.create_endpoint(pid).unwrap();
            }
        }
        assert!(e.check_invariants());
    });
}
#[test]
fn endpoint_owner_and_global_quotas_recover_after_close() {
    run(|e| {
        setup(e, FULL);
        let mut all = Vec::new();
        for pid in 1..=FULL {
            for _ in 0..MAX_OWNED_ENDPOINTS {
                all.push((pid, e.create_endpoint(pid).unwrap()));
            }
        }
        assert_eq!(e.stats().endpoints, MAX_ENDPOINTS);
        for pid in 1..=FULL {
            assert_atomic(e, Error::Quota, |e| e.create_endpoint(pid));
        }
        for (pid, h) in all {
            e.close(pid, h).unwrap();
        }
        assert_eq!(e.stats().endpoints, 0);
        e.create_endpoint(1).unwrap();
    });
}

#[test]
fn closed_object_tombstones_hold_global_capacity_without_retargeting() {
    run(|e| {
        setup(e, FULL);
        let mut foreign = Vec::new();
        for pid in 1..=FULL {
            for _ in 0..MAX_OWNED_ENDPOINTS {
                let root = e.create_endpoint(pid).unwrap();
                foreign.push((pid, e.bootstrap_delegate(pid, root, FULL, SEND).unwrap()));
            }
        }
        e.exit(1).unwrap();
        e.register(FULL + 1).unwrap();
        // New owner has no objects of its own: this is the global object bound,
        // not the independent owner limit.
        assert_atomic(e, Error::Quota, |e| e.create_endpoint(FULL + 1));
        let old = foreign[0].1;
        assert_atomic(e, Error::Revoked, |e| e.check_endpoint(FULL, old, SEND));
        e.close(FULL, old).unwrap();
        let fresh = e.create_endpoint(FULL + 1).unwrap();
        e.check_endpoint(FULL + 1, fresh, RECV).unwrap();
        assert_atomic(e, Error::BadHandle, |e| e.check_endpoint(FULL, old, SEND));
    });
}

#[test]
fn exact_public_error_numbers_match_the_syscall_contract() {
    for (i, error) in [
        Error::Invalid,
        Error::NoSys,
        Error::Fault,
        Error::BadHandle,
        Error::Access,
        Error::Type,
        Error::Quota,
        Error::Again,
        Error::Closed,
        Error::Revoked,
        Error::MessageSize,
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(error.code(), -(i as i64) - 1);
    }
}

fn block_scope() -> BlockScope {
    BlockScope {
        device: 0,
        first_sector: 4,
        sector_count: 4,
    }
}
#[test]
fn m5_block_type_scope_and_admin_close_are_enforced() {
    run(|e| {
        setup(e, 1);
        let ep = e.create_endpoint(1).unwrap();
        let root = e.create_block_device(1, block_scope()).unwrap();
        assert_atomic(e, Error::Type, |e| e.check_block(1, ep, BLOCK_READ));
        assert_atomic(e, Error::Type, |e| e.check_block(1, ep, RECV));
        assert_atomic(e, Error::Type, |e| e.check_endpoint(1, root, SEND));
        assert_atomic(e, Error::Type, |e| e.check_endpoint(1, root, 32));
        let read = e.derive(1, root, BLOCK_READ).unwrap();
        let auth = e.check_block(1, read, BLOCK_READ).unwrap();
        assert_eq!(auth.scope(), block_scope());
        assert_eq!(auth.sector(0), Ok(4));
        assert_eq!(auth.sector(2), Ok(6));
        assert_eq!(auth.sector(4), Err(Error::Invalid));
        assert_atomic(e, Error::Invalid, |e| e.derive(1, root, RECV));
        assert_atomic(e, Error::Access, |e| e.derive(1, read, BLOCK_READ));
        e.close(1, root).unwrap();
        assert_eq!(e.check_block(1, read, BLOCK_READ), Ok(auth));
        assert_atomic(e, Error::Access, |e| e.revoke(1, read));
        e.close(1, read).unwrap();
        assert_eq!(e.stats().block_objects, 0);
        assert_eq!(e.stats().endpoints, 1);
    });
}
#[test]
fn m5_block_transfer_revoke_and_owner_exit_use_common_lifetimes() {
    run(|e| {
        setup(e, 2);
        let root = e.create_block_device(1, block_scope()).unwrap();
        let (ep, dest) = destination(e);
        assert_atomic(e, Error::Invalid, |e| {
            e.bootstrap_delegate(1, root, 2, RECV)
        });
        assert_atomic(e, Error::Invalid, |e| {
            e.send(1, dest, &cap_message(root, RECV))
        });
        e.send(1, dest, &cap_message(root, BLOCK_READ)).unwrap();
        let received = e.receive(2, ep).unwrap();
        let h = received.caps[0].handle;
        assert_eq!(
            e.check_block(2, h, BLOCK_READ).unwrap().scope(),
            block_scope()
        );
        e.revoke(1, root).unwrap();
        assert_atomic(e, Error::Revoked, |e| e.check_block(2, h, BLOCK_READ));
        e.close(2, h).unwrap();
        let child = e.bootstrap_delegate(1, root, 2, BLOCK_READ).unwrap();
        e.exit(1).unwrap();
        assert_atomic(e, Error::Revoked, |e| e.check_block(2, child, BLOCK_READ));
        e.close(2, child).unwrap();
        e.exit(2).unwrap();
        assert_eq!(e.stats().nodes, 0);
        assert_eq!(e.stats().block_objects, 0);
    });
}

#[test]
fn m5_revoked_queued_block_cap_cancels_complete_mixed_type_message() {
    run(|e| {
        setup(e, 2);
        let block = e.create_block_device(1, block_scope()).unwrap();
        let endpoint = e.create_endpoint(1).unwrap();
        let (inbox, send) = destination(e);
        let mut m = cap_message(block, BLOCK_READ);
        m.cap_count = 2;
        m.caps[1] = Cap {
            handle: endpoint,
            rights: SEND,
        };
        e.send(1, send, &m).unwrap();
        e.revoke(1, block).unwrap();
        assert_atomic(e, Error::Again, |e| e.receive(2, inbox));
        e.check_block(1, block, BLOCK_READ).unwrap();
        e.check_endpoint(1, endpoint, SEND).unwrap();
        assert_eq!(e.stats().queued_messages, 0);
        assert_eq!(e.stats().block_objects, 1);
    });
}
#[test]
fn m5_block_quota_is_separate_from_all_endpoint_objects() {
    run(|e| {
        setup(e, FULL);
        for pid in 1..=FULL {
            for _ in 0..MAX_OWNED_ENDPOINTS {
                e.create_endpoint(pid).unwrap();
            }
        }
        let mut roots = [0; 4];
        for h in &mut roots {
            *h = e.create_block_device(1, block_scope()).unwrap();
        }
        assert_eq!(e.stats().endpoints, MAX_ENDPOINTS);
        assert_eq!(e.stats().block_objects, 4);
        assert_atomic(e, Error::Quota, |e| e.create_block_device(2, block_scope()));
        e.close(1, roots[0]).unwrap();
        e.create_block_device(2, block_scope()).unwrap();
        assert_eq!(e.stats().endpoints, MAX_ENDPOINTS);
    });
}
#[test]
fn m5_block_scope_invalid_masks_error_order_and_generation_retirement() {
    run(|e| {
        setup(e, 1);
        for scope in [
            BlockScope {
                sector_count: 0,
                ..block_scope()
            },
            BlockScope {
                first_sector: u64::MAX,
                sector_count: 1,
                ..block_scope()
            },
        ] {
            assert_atomic(e, Error::Invalid, |e| e.create_block_device(1, scope));
        }
        e.blocks[0].generation = u32::MAX;
        let root = e.create_block_device(1, block_scope()).unwrap();
        let old = e.check_block(1, root, BLOCK_READ).unwrap();
        assert_atomic(e, Error::Invalid, |e| e.check_block(1, root, RECV));
        // M6 assigns bit32 to WRITE. It remains absent from the legacy root;
        // bit128 is still unknown and must retain the invalid-mask rejection.
        assert_atomic(e, Error::Access, |e| e.derive(1, root, BLOCK_WRITE));
        assert_atomic(e, Error::Invalid, |e| e.derive(1, root, 128));
        let read = e.derive(1, root, BLOCK_READ).unwrap();
        assert_atomic(e, Error::Access, |e| e.derive(1, read, RECV));
        e.close(1, root).unwrap();
        e.close(1, read).unwrap();
        assert!(e.blocks[0].retired);
        let new = e.create_block_device(1, block_scope()).unwrap();
        assert_ne!(
            e.check_block(1, new, BLOCK_READ).unwrap().object_key(),
            old.object_key()
        );
        assert_atomic(e, Error::BadHandle, |e| e.check_block(1, root, BLOCK_READ));
    });
}

#[test]
fn bounded_transaction_state_machine_fuzz_preserves_error_atomicity() {
    run(|e| {
        setup(e, 4);
        let mut handles = Vec::new();
        for pid in 1..=4 {
            handles.push((pid, e.create_endpoint(pid).unwrap()));
        }
        let mut word = 0x9385a1u64;
        for _ in 0..800 {
            word = word
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let (pid, h) = handles[(word as usize) % handles.len()];
            let target = (word >> 8) % 4 + 1;
            let rights = (word >> 16) & 63;
            let before = e.clone();
            let result = match (word >> 32) % 7 {
                0 => e.derive(pid, h, rights).map(|n| {
                    handles.push((pid, n));
                }),
                1 => e.bootstrap_delegate(pid, h, target, rights).map(|n| {
                    handles.push((target, n));
                }),
                2 => e.revoke(pid, h),
                3 => e.close(pid, h),
                4 => e.send(pid, h, &Message::new()),
                5 => e.receive(pid, h).map(|_| ()),
                _ => e.check_endpoint(target, h, SEND),
            };
            if result.is_err() {
                assert!(*e == before, "failed transaction mutated state");
            }
            assert!(e.check_invariants());
        }
    });
}

#[test]
fn ks10_bounded_wire_bit_fuzz_never_panics_or_mutates_on_reject() {
    run(|e| {
        setup(e, 2);
        let (_root, dest) = destination(e);
        for bit in 0..2560 {
            let mut bytes = Message::new().encode();
            bytes[bit / 8] ^= 1 << (bit % 8);
            if let Ok(m) = Message::decode(&bytes) {
                let before = e.clone();
                let result = e.send(1, dest, &m);
                if result.is_err() {
                    assert!(*e == before);
                } else {
                    let root = (1u64 << 32) | 1;
                    e.receive(2, root).unwrap();
                }
            }
        }
    });
}

// ---- K05: Launch and Process objects (ADR-042) ----

fn launch_pair(e: &mut Engine) -> (u64, u64) {
    // pid 1 is the spawner with one launch capability; pid 2 is its child.
    let launch = e.create_launch(1, 0).unwrap();
    let child = e.create_process(1, 2).unwrap();
    (launch, child)
}

#[test]
fn k05_rights_constants_and_known_mask() {
    assert_eq!(LAUNCH, 128);
    assert_eq!(OBSERVE, 256);
    assert_eq!(KILL, 512);
    assert_eq!(ENTROPY, 1024);
    assert_eq!(NETWORK, 2048);
    assert_eq!(DISPLAY, 4096);
    assert_eq!(INPUT, 8192);
    assert_eq!(POWER, 16384);
    assert_eq!(ARTIFACT_MAP, 32768);
    assert_eq!(ARTIFACT_VERIFY, 65536);
    assert_eq!(ANCHOR, 131072);
    assert_eq!(SESSION_ISSUE, 262144);
    assert_eq!(SESSION_OBSERVE, 524288);
    assert_eq!(ARTIFACT_FILL, 1048576);
    assert_eq!(AUDIO, 2097152);
    assert_eq!(ASSIST_READ, 4194304);
    assert_eq!(ASSIST_ACT, 8388608);
    assert_eq!(KNOWN_RIGHTS, 16777215);
    // U04 S3 appends bits only: every earlier right keeps its value.
    assert_eq!(KNOWN_RIGHTS & !ASSIST_RIGHTS, 4194303);
    assert_eq!(ASSIST_RIGHTS & (DERIVE | TRANSFER | REVOKE), 0);
    assert_eq!(ANCHOR & (DERIVE | TRANSFER | REVOKE), 0);
    assert_eq!(SESSION_ISSUE & (DERIVE | TRANSFER | REVOKE), 0);
    assert_eq!(SESSION_OBSERVE & (DERIVE | TRANSFER | REVOKE), 0);
    assert_eq!(POWER_RIGHTS & (DERIVE | TRANSFER | REVOKE), 0);
    assert_eq!(ARTIFACT_MAP_RIGHTS & (DERIVE | TRANSFER | REVOKE), 0);
    assert_eq!(ARTIFACT_VERIFY_RIGHTS & (DERIVE | TRANSFER | REVOKE), 0);
    assert_eq!(ARTIFACT_FILL_RIGHTS & (DERIVE | TRANSFER | REVOKE), 0);
    assert_eq!(AUDIO_RIGHTS & (DERIVE | TRANSFER | REVOKE), 0);
    assert_eq!(ARTIFACT_MAP_RIGHTS & ARTIFACT_VERIFY_RIGHTS, 0);
    assert_eq!(
        ARTIFACT_FILL_RIGHTS & (ARTIFACT_MAP_RIGHTS | ARTIFACT_VERIFY_RIGHTS),
        0
    );
    assert_eq!(NETWORK_RIGHTS & (DERIVE | TRANSFER | REVOKE), 0);
    assert_eq!(ENTROPY_RIGHTS & (DERIVE | TRANSFER | REVOKE), 0);
    assert_eq!(LAUNCH_RIGHTS & (DERIVE | TRANSFER | REVOKE), 0);
    assert_eq!(PROCESS_RIGHTS & (DERIVE | TRANSFER | REVOKE), 0);
}

#[test]
fn console_source_rejects_unknown_selector_without_mutation() {
    run(|e| {
        setup(e, 1);
        for selector in [POWER | TRANSFER, 1 << 63, u64::MAX] {
            assert_atomic(e, Error::Invalid, |e| e.create_console_source(1, selector));
        }
        let power = e.create_power(1).unwrap();
        assert!(e.check_power(1, power).is_ok());
        assert_eq!(e.stats().power_objects, 1);
    });
}

#[test]
fn k05_launch_is_typed_non_derivable_non_transferable_and_closable() {
    run(|e| {
        setup(e, 2);
        let launch = e.create_launch(1, 3).unwrap();
        assert_eq!(e.check_launch(1, launch), Ok(3));
        assert_eq!(e.stats().launch_objects, 1);
        let endpoint = e.create_endpoint(1).unwrap();
        assert_atomic(e, Error::Type, |e| e.check_launch(1, endpoint));
        assert_atomic(e, Error::Type, |e| e.check_endpoint(1, launch, SEND));
        assert_atomic(e, Error::Type, |e| e.check_block(1, launch, BLOCK_READ));
        assert_atomic(e, Error::Type, |e| e.check_process(1, launch, OBSERVE));
        // No derive, revoke or transfer exists for this object type at all.
        assert_atomic(e, Error::Invalid, |e| e.derive(1, launch, LAUNCH));
        assert_atomic(e, Error::Invalid, |e| e.revoke(1, launch));
        assert_atomic(e, Error::Invalid, |e| {
            e.bootstrap_delegate(1, launch, 2, LAUNCH)
        });
        assert_atomic(e, Error::Invalid, |e| e.check_delegation(1, launch, LAUNCH));
        // Another process cannot use the numeric value (its table is empty).
        assert_atomic(e, Error::BadHandle, |e| e.check_launch(2, launch));
        let (_, send) = destination(e);
        assert_atomic(e, Error::Invalid, |e| {
            e.send(1, send, &cap_message(launch, LAUNCH))
        });
        // After pid 2 gained its own slot 1, the same number names only pid 2's
        // own endpoint, never pid 1's launch object (KS-12 collision rule).
        assert_atomic(e, Error::Type, |e| e.check_launch(2, launch));
        e.close(1, launch).unwrap();
        assert_eq!(e.stats().launch_objects, 0);
        assert_eq!(e.stats().retired_launch_objects, 0);
        assert_atomic(e, Error::BadHandle, |e| e.check_launch(1, launch));
    });
}

#[test]
fn k05_launch_quota_and_owner_exit_close_objects() {
    run(|e| {
        setup(e, 2);
        let mut handles = Vec::new();
        for image in 0..MAX_LAUNCH_OBJECTS as u32 {
            handles.push(e.create_launch(1, image).unwrap());
        }
        assert_atomic(e, Error::Quota, |e| e.create_launch(1, 0));
        assert_eq!(e.stats().launch_objects, MAX_LAUNCH_OBJECTS);
        e.exit(1).unwrap();
        assert_eq!(e.stats().launch_objects, 0);
        assert_eq!(e.stats().nodes, 0);
        for handle in handles {
            assert_atomic(e, Error::BadHandle, |e| e.check_launch(1, handle));
        }
    });
}

#[test]
fn k05_process_object_reports_lifecycle_to_its_spawner_only() {
    run(|e| {
        setup(e, 3);
        let (_, child) = launch_pair(e);
        let view = e.check_process(1, child, OBSERVE).unwrap();
        assert_eq!(
            view,
            ProcessView {
                child: 2,
                state: PROCESS_RUNNING,
                code: 0
            }
        );
        assert!(e.check_process(1, child, KILL).is_ok());
        assert_atomic(e, Error::BadHandle, |e| e.check_process(2, child, OBSERVE));
        assert_atomic(e, Error::BadHandle, |e| e.check_process(3, child, OBSERVE));
        assert_atomic(e, Error::Invalid, |e| e.check_process(1, child, SEND));
        assert_atomic(e, Error::Invalid, |e| e.derive(1, child, OBSERVE));
        assert_atomic(e, Error::Invalid, |e| e.revoke(1, child));
        assert_atomic(e, Error::Invalid, |e| {
            e.bootstrap_delegate(1, child, 3, OBSERVE)
        });
        // Child dies with an exit code: the object keeps the report.
        assert!(e.process_died(2, PROCESS_EXITED, 7));
        e.exit(2).unwrap();
        assert_eq!(
            e.check_process(1, child, OBSERVE).unwrap(),
            ProcessView {
                child: 2,
                state: PROCESS_EXITED,
                code: 7
            }
        );
        // A second death report for the same child changes nothing.
        assert!(!e.process_died(2, PROCESS_KILLED, 0));
        assert_eq!(e.check_process(1, child, OBSERVE).unwrap().code, 7);
        assert_eq!(e.stats().process_objects, 1);
        e.close(1, child).unwrap();
        assert_eq!(e.stats().process_objects, 0);
        // Only the launch handle of the spawner remains.
        assert_eq!(e.stats().nodes, 1);
    });
}

#[test]
fn k05_invalid_death_states_and_duplicate_children_are_rejected() {
    run(|e| {
        setup(e, 2);
        let (_, child) = launch_pair(e);
        assert!(!e.process_died(2, 0, 0));
        assert!(!e.process_died(2, PROCESS_RUNNING, 0));
        assert!(!e.process_died(2, 9, 0));
        assert!(!e.process_died(5, PROCESS_EXITED, 0));
        assert_eq!(
            e.check_process(1, child, OBSERVE).unwrap().state,
            PROCESS_RUNNING
        );
        assert_atomic(e, Error::Invalid, |e| e.create_process(1, 2));
        assert_atomic(e, Error::Invalid, |e| e.create_process(1, 1));
        assert_atomic(e, Error::BadHandle, |e| e.create_process(1, 9));
        assert_atomic(e, Error::BadHandle, |e| e.create_process(9, 2));
    });
}

#[test]
fn k05_running_child_without_handles_stays_an_orphan_candidate() {
    run(|e| {
        setup(e, 3);
        let (_, child) = launch_pair(e);
        let mut out = [0; MAX_PROCESS_OBJECTS];
        assert_eq!(e.orphans(&mut out), 0);
        // The spawner drops its handle while the child still runs: the link
        // survives so a later spawner exit can still end the child.
        e.close(1, child).unwrap();
        assert_eq!(e.stats().process_objects, 1);
        assert_eq!(e.stats().nodes, 1);
        assert_eq!(e.orphans(&mut out), 0);
        e.exit(1).unwrap();
        assert_eq!(e.orphans(&mut out), 1);
        assert_eq!(out[0], 2);
        // The kernel ends the orphan and reports the kill; then it retires.
        assert!(e.process_died(2, PROCESS_KILLED, 0));
        assert_eq!(e.orphans(&mut out), 0);
        assert_eq!(e.stats().process_objects, 0);
        e.exit(2).unwrap();
        assert_eq!(e.stats().processes, 1);
    });
}

#[test]
fn k05_observe_only_process_handle_cannot_kill_or_widen() {
    run(|e| {
        setup(e, 3);
        assert_atomic(e, Error::Invalid, |e| e.create_process_with(1, 2, 0));
        assert_atomic(e, Error::Invalid, |e| e.create_process_with(1, 2, DERIVE));
        assert_atomic(e, Error::Invalid, |e| {
            e.create_process_with(1, 2, OBSERVE | TRANSFER)
        });
        let observe = e.create_process_with(1, 2, OBSERVE).unwrap();
        assert_eq!(
            e.check_process(1, observe, OBSERVE).unwrap().state,
            PROCESS_RUNNING
        );
        assert_atomic(e, Error::Access, |e| e.check_process(1, observe, KILL));
        // Process objects never support DERIVE, even for an equal-rights copy.
        for rights in [OBSERVE, OBSERVE | KILL, OBSERVE | DERIVE] {
            assert_atomic(e, Error::Invalid, |e| e.derive(1, observe, rights));
        }
        // Still one live Process object per child, whatever its rights.
        assert_atomic(e, Error::Invalid, |e| e.create_process(1, 2));
        assert!(e.process_died(2, PROCESS_EXITED, 7));
        let view = e.check_process(1, observe, OBSERVE).unwrap();
        assert_eq!((view.state, view.code), (PROCESS_EXITED, 7));
    });
}

#[test]
fn k05_spawner_exit_ends_grandchildren_iteratively() {
    run(|e| {
        setup(e, 4);
        let a = e.create_process(1, 2).unwrap();
        let b = e.create_process(2, 3).unwrap();
        let c = e.create_process(3, 4).unwrap();
        let mut out = [0; MAX_PROCESS_OBJECTS];
        assert_eq!(e.orphans(&mut out), 0);
        e.exit(1).unwrap();
        assert_eq!(e.orphans(&mut out), 1);
        assert_eq!(out[0], 2);
        assert!(e.process_died(2, PROCESS_KILLED, 0));
        e.exit(2).unwrap();
        assert_eq!(e.orphans(&mut out), 1);
        assert_eq!(out[0], 3);
        assert!(e.process_died(3, PROCESS_KILLED, 0));
        e.exit(3).unwrap();
        assert_eq!(e.orphans(&mut out), 1);
        assert_eq!(out[0], 4);
        assert!(e.process_died(4, PROCESS_KILLED, 0));
        e.exit(4).unwrap();
        assert_eq!(e.orphans(&mut out), 0);
        let s = e.stats();
        assert_eq!((s.processes, s.nodes, s.process_objects), (0, 0, 0));
        for handle in [a, b, c] {
            assert_atomic(e, Error::BadHandle, |e| e.check_process(1, handle, OBSERVE));
        }
    });
}

#[test]
fn k05_delegation_precheck_matches_bootstrap_rules() {
    run(|e| {
        setup(e, 2);
        let root = e.create_endpoint(1).unwrap();
        assert_eq!(e.check_delegation(1, root, SEND), Ok(()));
        assert_atomic(e, Error::Access, |e| e.check_delegation(1, root, RECV));
        assert_atomic(e, Error::Invalid, |e| e.check_delegation(1, root, 1024));
        let send_only = e.derive(1, root, SEND).unwrap();
        assert_atomic(e, Error::Access, |e| e.check_delegation(1, send_only, SEND));
        assert_atomic(e, Error::BadHandle, |e| e.check_delegation(1, 0, SEND));
        assert_atomic(e, Error::BadHandle, |e| e.check_delegation(2, root, SEND));
        let (_, child) = launch_pair(e);
        assert_atomic(e, Error::Invalid, |e| e.check_delegation(1, child, OBSERVE));
        let before = e.clone();
        assert_eq!(e.available_nodes(), MAX_NODES - 4);
        assert_eq!(e.available_slots(1), MAX_SLOTS - 1 - 4);
        assert_eq!(e.available_slots(9), 0);
        assert!(e.can_register());
        assert!(e.can_create_process());
        assert_eq!(*e, before);
    });
}

#[test]
fn k05_process_quota_and_capacity_probes() {
    run(|e| {
        setup(e, MAX_PROCESSES as u64);
        assert!(!e.can_register());
        for child in 2..=MAX_PROCESSES as u64 {
            e.create_process(1, child).unwrap();
        }
        assert_eq!(e.stats().process_objects, MAX_PROCESSES - 1);
        // Every object slot is bound to a live child, so a 17th cannot exist.
        assert_atomic(e, Error::Invalid, |e| e.create_process(1, 2));
        e.exit(1).unwrap();
        let mut out = [0; MAX_PROCESS_OBJECTS];
        assert_eq!(e.orphans(&mut out), MAX_PROCESSES - 1);
        assert!(e.can_register());
    });
}

#[test]
fn b01_entropy_capability_is_typed_exclusive_and_bounded() {
    run(|e| {
        setup(e, 2);
        let entropy = e.create_entropy(1).unwrap();
        assert_eq!(e.check_entropy(1, entropy), Ok(()));
        assert_eq!(e.stats().entropy_objects, 1);
        let endpoint = e.create_endpoint(1).unwrap();
        assert_atomic(e, Error::Type, |e| e.check_entropy(1, endpoint));
        assert_atomic(e, Error::Type, |e| e.check_endpoint(1, entropy, SEND));
        assert_atomic(e, Error::Type, |e| e.check_block(1, entropy, BLOCK_READ));
        assert_atomic(e, Error::Type, |e| e.check_launch(1, entropy));
        assert_atomic(e, Error::Type, |e| e.check_process(1, entropy, OBSERVE));
        assert_atomic(e, Error::Invalid, |e| e.derive(1, entropy, ENTROPY));
        assert_atomic(e, Error::Invalid, |e| e.revoke(1, entropy));
        assert_atomic(e, Error::Invalid, |e| {
            e.bootstrap_delegate(1, entropy, 2, ENTROPY)
        });
        assert_atomic(e, Error::BadHandle, |e| e.check_entropy(2, entropy));
        let (_, send) = destination(e);
        assert_atomic(e, Error::Invalid, |e| {
            e.send(1, send, &cap_message(entropy, ENTROPY))
        });
        for _ in 1..MAX_ENTROPY_OBJECTS {
            e.create_entropy(1).unwrap();
        }
        assert_atomic(e, Error::Quota, |e| e.create_entropy(1));
        e.close(1, entropy).unwrap();
        assert_eq!(e.stats().entropy_objects, MAX_ENTROPY_OBJECTS - 1);
        assert_atomic(e, Error::BadHandle, |e| e.check_entropy(1, entropy));
        e.exit(1).unwrap();
        assert_eq!(e.stats().entropy_objects, 0);
        assert_eq!(e.stats().nodes, 1);
    });
}

#[test]
fn b01_entropy_authorization_distinguishes_reused_handles_and_objects() {
    run(|e| {
        setup(e, 1);
        let old_handle = e.create_entropy(1).unwrap();
        let old_authority = e.authorize_entropy(1, old_handle).unwrap();
        e.close(1, old_handle).unwrap();

        let new_handle = e.create_entropy(1).unwrap();
        let new_authority = e.authorize_entropy(1, new_handle).unwrap();
        assert_ne!(old_handle, new_handle);
        assert_ne!(old_authority.object_key(), new_authority.object_key());
        assert_atomic(e, Error::BadHandle, |e| e.authorize_entropy(1, old_handle));
    });
}

#[test]
fn raw_network_authority_is_typed_private_and_cannot_be_delegated() {
    run(|e| {
        setup(e, 2);
        let net = e.create_network(1).unwrap();
        assert!(e.check_network(1, net).is_ok());
        let entropy = e.create_entropy(1).unwrap();
        let endpoint = e.create_endpoint(1).unwrap();
        assert_atomic(e, Error::Type, |e| e.check_network(1, endpoint));
        assert_atomic(e, Error::Type, |e| e.check_network(1, entropy));
        assert_atomic(e, Error::Type, |e| e.check_entropy(1, net));
        assert_atomic(e, Error::Type, |e| e.check_endpoint(1, net, SEND));
        assert_atomic(e, Error::Type, |e| e.check_block(1, net, BLOCK_READ));
        assert_atomic(e, Error::Type, |e| e.check_launch(1, net));
        assert_atomic(e, Error::Type, |e| e.check_process(1, net, OBSERVE));
        assert_atomic(e, Error::BadHandle, |e| e.check_network(2, net));
        assert_atomic(e, Error::Invalid, |e| e.derive(1, net, NETWORK));
        assert_atomic(e, Error::Invalid, |e| e.revoke(1, net));
        assert_atomic(e, Error::Invalid, |e| {
            e.bootstrap_delegate(1, net, 2, NETWORK)
        });
        let (_, send) = destination(e);
        assert_atomic(e, Error::Invalid, |e| {
            e.send(1, send, &cap_message(net, NETWORK))
        });
        assert_eq!(e.stats().network_objects, 1);
    });
}

#[test]
fn raw_network_close_exit_and_reissue_do_not_resurrect_authority() {
    run(|e| {
        setup(e, 1);
        let old = e.create_network(1).unwrap();
        let old_object = e.check_network(1, old).unwrap();
        for _ in 1..MAX_NETWORK_OBJECTS {
            e.create_network(1).unwrap();
        }
        assert_atomic(e, Error::Quota, |e| e.create_network(1));
        e.close(1, old).unwrap();
        assert_atomic(e, Error::BadHandle, |e| e.check_network(1, old));
        let new = e.create_network(1).unwrap();
        assert_ne!(e.check_network(1, new).unwrap(), old_object);
        assert_ne!(new, old);
        assert_atomic(e, Error::BadHandle, |e| e.check_network(1, old));
        e.exit(1).unwrap();
        assert_eq!(e.stats().network_objects, 0);
        assert_eq!(e.stats().nodes, 0);
        assert_eq!(e.stats().handles, 0);
    });
}

#[test]
fn display_input_sources_are_sole_typed_manifest_authorities() {
    run(|e| {
        setup(e, 2);
        let display = e.create_display(1).unwrap();
        let input = e.create_input(1).unwrap();
        assert_ne!(
            e.check_display(1, display).unwrap(),
            e.check_input(1, input).unwrap()
        );
        assert_atomic(e, Error::Quota, |e| e.create_display(2));
        assert_atomic(e, Error::Quota, |e| e.create_input(2));
        assert_atomic(e, Error::BadHandle, |e| e.check_display(2, display));
        assert_atomic(e, Error::BadHandle, |e| e.check_input(2, input));
        assert_atomic(e, Error::Type, |e| e.check_display(1, input));
        assert_atomic(e, Error::Type, |e| e.check_input(1, display));
        for source in [display, input] {
            assert_atomic(e, Error::Type, |e| e.check_entropy(1, source));
            assert_atomic(e, Error::Type, |e| e.check_network(1, source));
            assert_atomic(e, Error::Type, |e| e.check_endpoint(1, source, SEND));
            assert_atomic(e, Error::Type, |e| e.check_block(1, source, BLOCK_READ));
            assert_atomic(e, Error::Type, |e| e.check_launch(1, source));
            assert_atomic(e, Error::Type, |e| e.check_process(1, source, OBSERVE));
        }
        let network = e.create_network(1).unwrap();
        assert_atomic(e, Error::Type, |e| e.check_display(1, network));
        assert_atomic(e, Error::Type, |e| e.check_input(1, network));
        assert!(e.check_network(1, network).is_ok());
        assert_eq!(e.stats().display_objects, 1);
        assert_eq!(e.stats().input_objects, 1);
    });
}

#[test]
fn display_input_sources_cannot_derive_transfer_revoke_or_escalate() {
    run(|e| {
        setup(e, 2);
        let display = e.create_display(1).unwrap();
        let input = e.create_input(1).unwrap();
        let (_, send) = destination(e);
        for (handle, right) in [(display, DISPLAY), (input, INPUT)] {
            for rights in [
                right,
                right | DERIVE,
                right | TRANSFER,
                right | REVOKE,
                SEND,
                ALL_RIGHTS,
            ] {
                assert_atomic(e, Error::Invalid, |e| e.derive(1, handle, rights));
                assert_atomic(e, Error::Invalid, |e| {
                    e.bootstrap_delegate(1, handle, 2, rights)
                });
                assert_atomic(e, Error::Invalid, |e| {
                    e.send(1, send, &cap_message(handle, rights))
                });
            }
            assert_atomic(e, Error::Invalid, |e| e.revoke(1, handle));
        }
    });
}

#[test]
fn display_input_close_reuse_exit_never_restore_stale_source() {
    run(|e| {
        setup(e, 2);
        let d = e.create_display(1).unwrap();
        let i = e.create_input(1).unwrap();
        let dk = e.check_display(1, d).unwrap();
        let ik = e.check_input(1, i).unwrap();
        e.close(1, d).unwrap();
        e.close(1, i).unwrap();
        assert_atomic(e, Error::BadHandle, |e| e.check_display(1, d));
        assert_atomic(e, Error::BadHandle, |e| e.check_input(1, i));
        assert_eq!(e.stats().nodes, 0);
        assert_eq!(e.stats().handles, 0);
        assert_eq!(e.stats().display_objects, 0);
        assert_eq!(e.stats().input_objects, 0);
        let d2 = e.create_display(2).unwrap();
        let i2 = e.create_input(2).unwrap();
        assert_ne!(dk, e.check_display(2, d2).unwrap());
        assert_ne!(ik, e.check_input(2, i2).unwrap());
        e.exit(2).unwrap();
        assert_eq!(e.stats().display_objects, 0);
        assert_eq!(e.stats().input_objects, 0);
        assert_eq!(e.stats().nodes, 0);
        assert_eq!(e.stats().handles, 0);
        assert!(e.create_display(1).is_ok());
        assert!(e.create_input(1).is_ok());
    });
}

#[test]
fn display_input_generation_exhaustion_retires_sole_object_without_wrap() {
    run(|e| {
        setup(e, 1);
        e.display[0].generation = u32::MAX;
        e.input[0].generation = u32::MAX;
        let display = e.create_display(1).unwrap();
        let input = e.create_input(1).unwrap();
        e.close(1, display).unwrap();
        e.close(1, input).unwrap();
        assert!(e.display[0].retired && e.input[0].retired);
        assert_atomic(e, Error::Quota, |e| e.create_display(1));
        assert_atomic(e, Error::Quota, |e| e.create_input(1));
        assert_atomic(e, Error::BadHandle, |e| e.check_display(1, display));
        assert_atomic(e, Error::BadHandle, |e| e.check_input(1, input));
        assert_eq!(e.stats().retired_display_objects, 1);
        assert_eq!(e.stats().retired_input_objects, 1);
    });
}

#[test]
fn display_input_creation_checks_slot_node_and_pid_quota_atomically() {
    run(|e| {
        setup(e, 1);
        assert_atomic(e, Error::BadHandle, |e| e.create_display(2));
        assert_atomic(e, Error::BadHandle, |e| e.create_input(2));
        for slot in &mut e.processes[0].slots[1..] {
            slot.retired = true;
            slot.generation = u32::MAX;
        }
        assert_atomic(e, Error::Quota, |e| e.create_display(1));
        assert_atomic(e, Error::Quota, |e| e.create_input(1));
    });
    run(|e| {
        setup(e, 1);
        for node in &mut e.nodes {
            node.retired = true;
            node.generation = u32::MAX;
        }
        assert_atomic(e, Error::Quota, |e| e.create_display(1));
        assert_atomic(e, Error::Quota, |e| e.create_input(1));
    });
}

#[test]
fn manifest_capacity_queries_count_only_reusable_objects_without_mutation() {
    run(|e| {
        setup(e, 2);
        e.endpoints[MAX_ENDPOINTS - 1].generation = u32::MAX;
        e.endpoints[MAX_ENDPOINTS - 1].retired = true;
        e.children[MAX_PROCESS_OBJECTS - 1].generation = u32::MAX;
        e.children[MAX_PROCESS_OBJECTS - 1].retired = true;
        let root = e.create_endpoint(1).unwrap();
        let sender = e.bootstrap_delegate(1, root, 2, SEND).unwrap();
        let process = e.create_process(1, 2).unwrap();
        e.close(1, root).unwrap();
        let before = e.clone();
        assert_eq!(e.available_processes(), MAX_PROCESSES - 2);
        assert_eq!(e.available_process_objects(), MAX_PROCESS_OBJECTS - 2);
        assert_eq!(e.available_endpoints(), MAX_ENDPOINTS - 2);
        assert_eq!(e.available_nodes(), MAX_NODES - e.stats().nodes);
        assert_eq!(*e, before);
        e.close(2, sender).unwrap();
        assert_eq!(e.available_endpoints(), MAX_ENDPOINTS - 1);
        e.process_died(2, PROCESS_EXITED, 0);
        e.exit(2).unwrap();
        e.close(1, process).unwrap();
        assert_eq!(e.available_processes(), MAX_PROCESSES - 1);
        assert_eq!(e.available_process_objects(), MAX_PROCESS_OBJECTS - 1);
    });
}

#[test]
fn endpoint_replacement_preflight_keeps_remote_leaves_and_ignores_stale_handles() {
    run(|e| {
        setup(e, 2);
        let root = e.create_endpoint(1).unwrap();
        let receiver = e.derive(1, root, RECV).unwrap();
        let sender = e.bootstrap_delegate(1, root, 2, SEND).unwrap();
        e.close(1, root).unwrap();
        let unrelated: Vec<_> = (1..MAX_OWNED_ENDPOINTS)
            .map(|_| e.create_endpoint(1).unwrap())
            .collect();
        let before = e.clone();
        assert!(!e.can_create_owned_endpoints_after_closing(1, &[receiver], 1, &[]));
        assert!(e.can_create_owned_endpoints_after_closing(1, &[receiver], 1, &[2]));
        assert!(!e.can_create_owned_endpoints_after_closing(1, &[receiver], 2, &[2]));
        assert!(!e.can_create_owned_endpoints_after_closing(1, &[receiver], 1, &[1, 2]));
        assert!(!e.can_create_owned_endpoints_after_closing(99, &[], 0, &[]));
        assert_eq!(*e, before);

        // The planned teardown really frees exactly one object. Reusing the
        // local slot must not let its old handle excuse the replacement object.
        e.close(1, receiver).unwrap();
        e.close(2, sender).unwrap();
        let replacement = e.create_endpoint(1).unwrap();
        assert_ne!(replacement, receiver);
        let before = e.clone();
        assert!(!e.can_create_owned_endpoints_after_closing(1, &[receiver], 1, &[2]));
        assert!(e.can_create_owned_endpoints_after_closing(1, &[replacement], 1, &[2]));
        assert!(e.can_create_owned_endpoints_after_closing(1, &[unrelated[0]], 1, &[]));
        assert_eq!(*e, before);
    });
}

#[test]
fn endpoint_replacement_preflight_conservatively_retains_queued_capabilities() {
    run(|e| {
        setup(e, 2);
        let root = e.create_endpoint(1).unwrap();
        let (_destination, sender) = destination(e);
        e.send(1, sender, &cap_message(root, SEND)).unwrap();
        for _ in 1..MAX_OWNED_ENDPOINTS {
            e.create_endpoint(1).unwrap();
        }
        let before = e.clone();
        // Exit(2) will eventually flush the queue. Preflight deliberately does
        // not anticipate cancellation or weaken the closed-tombstone rule.
        assert!(!e.can_create_owned_endpoints_after_closing(1, &[root], 1, &[2]));
        assert_eq!(*e, before);
    });
}

#[test]
fn source_recreation_preflight_checks_owner_and_terminal_generation() {
    run(|e| {
        setup(e, 2);
        assert!(e.can_create_display_after_exit(99));
        assert!(e.can_create_input_after_exit(99));
        let display = e.create_display(1).unwrap();
        let input = e.create_input(2).unwrap();
        let before = e.clone();
        assert!(e.can_create_display_after_exit(1));
        assert!(!e.can_create_display_after_exit(2));
        assert!(e.can_create_input_after_exit(2));
        assert!(!e.can_create_input_after_exit(1));
        assert_eq!(*e, before);
        e.exit(2).unwrap();
        assert!(e.can_create_input_after_exit(99));
        e.close(1, display).unwrap();
        assert!(e.can_create_display_after_exit(99));
        assert_atomic(e, Error::BadHandle, |e| e.check_input(2, input));
    });
    run(|e| {
        setup(e, 1);
        e.display[0].generation = u32::MAX;
        e.input[0].generation = u32::MAX;
        e.create_display(1).unwrap();
        e.create_input(1).unwrap();
        let before = e.clone();
        assert!(!e.can_create_display_after_exit(1));
        assert!(!e.can_create_input_after_exit(1));
        assert_eq!(*e, before);
        e.exit(1).unwrap();
        assert!(!e.can_create_display_after_exit(1));
        assert!(!e.can_create_input_after_exit(1));
        e.register(2).unwrap();
        assert_atomic(e, Error::Quota, |e| e.create_display(2));
    });
}

#[test]
fn process_usage_is_read_only_scoped_and_accounts_owned_capability_resources() {
    run(|e| {
        setup(e, 2);
        e.create_endpoint(1).unwrap();
        e.create_block_device(1, block_scope()).unwrap();
        e.create_launch(1, 7).unwrap();
        e.create_process(1, 2).unwrap();
        e.create_entropy(1).unwrap();
        e.create_network(1).unwrap();
        e.create_display(1).unwrap();
        e.create_input(1).unwrap();
        e.create_power(1).unwrap();
        let before = e.clone();
        let usage = e.process_usage(1).unwrap();
        assert_eq!(
            usage,
            ProcessUsage {
                pid: 1,
                handles: 9,
                authority_nodes_issued: 9,
                endpoints: 1,
                block_objects: 1,
                launch_objects: 1,
                child_process_objects: 1,
                entropy_objects: 1,
                network_objects: 1,
                display_objects: 1,
                input_objects: 1,
                power_objects: 1,
                available_handle_slots: MAX_SLOTS - 1 - 9,
                remaining_owned_endpoint_quota: MAX_OWNED_ENDPOINTS - 1,
                ..ProcessUsage::default()
            }
        );
        assert_eq!(e.process_usage(2).unwrap().handles, 0);
        assert_eq!(e.process_usage(99), Err(Error::BadHandle));
        assert_eq!(*e, before);
    });
}

#[test]
fn process_usage_charges_ipc_queue_to_receiver_owner_and_releases_it() {
    run(|e| {
        setup(e, 2);
        let (receiver, sender) = destination(e);
        e.send(1, sender, &Message::new()).unwrap();
        let owner_usage = e.process_usage(2).unwrap();
        let sender_usage = e.process_usage(1).unwrap();
        assert_eq!(owner_usage.endpoints, 1);
        assert_eq!(owner_usage.queued_messages, 1);
        assert_eq!(sender_usage.endpoints, 0);
        assert_eq!(sender_usage.queued_messages, 0);
        e.receive(2, receiver).unwrap();
        assert_eq!(e.process_usage(2).unwrap().queued_messages, 0);
    });
}

#[test]
fn global_stats_report_capacity_and_reclaim_after_queue_exhaustion_and_exit() {
    run(|e| {
        setup(e, 2);
        let unaffected = e.process_usage(2).unwrap();
        let initial = e.stats();
        assert_eq!((initial.processes, initial.threads), (2, 2));
        assert_eq!(initial.available_processes, MAX_PROCESSES - 2);
        assert_eq!(initial.available_handle_slots, 2 * (MAX_SLOTS - 1));
        assert_eq!(initial.available_nodes, MAX_NODES);
        assert_eq!(initial.available_endpoints, MAX_ENDPOINTS);
        assert_eq!(initial.available_endpoint_queue_slots, 0);
        assert_eq!(initial.available_block_objects, MAX_BLOCK_DEVICES);
        assert_eq!(initial.available_launch_objects, MAX_LAUNCH_OBJECTS);
        assert_eq!(initial.available_process_objects, MAX_PROCESS_OBJECTS);
        assert_eq!(initial.available_entropy_objects, MAX_ENTROPY_OBJECTS);
        assert_eq!(initial.available_network_objects, MAX_NETWORK_OBJECTS);
        assert_eq!(initial.available_display_objects, MAX_DISPLAY_OBJECTS);
        assert_eq!(initial.available_input_objects, MAX_INPUT_OBJECTS);

        let endpoint = e.create_endpoint(1).unwrap();
        let opened = e.stats();
        assert_eq!(opened.endpoints, 1);
        assert_eq!(opened.available_endpoints, MAX_ENDPOINTS - 1);
        assert_eq!(opened.available_endpoint_queue_slots, QUEUE_CAPACITY);
        assert_eq!(
            opened.available_handle_slots,
            initial.available_handle_slots - 1
        );

        for _ in 0..QUEUE_CAPACITY {
            e.send(1, endpoint, &Message::new()).unwrap();
        }
        let full = e.stats();
        assert_eq!(full.queued_messages, QUEUE_CAPACITY);
        assert_eq!(full.available_endpoint_queue_slots, 0);
        assert_eq!(full.available_nodes, MAX_NODES - 1);
        let before_denied_send = e.clone();
        assert_eq!(e.send(1, endpoint, &Message::new()), Err(Error::Again));
        assert_eq!(*e, before_denied_send);
        assert_eq!(e.process_usage(2).unwrap(), unaffected);

        e.receive(1, endpoint).unwrap();
        let after_receive = e.stats();
        assert_eq!(after_receive.queued_messages, QUEUE_CAPACITY - 1);
        assert_eq!(after_receive.available_endpoint_queue_slots, 1);
        assert_eq!(e.process_usage(2).unwrap(), unaffected);

        e.exit(1).unwrap();
        let after_exit = e.stats();
        assert_eq!((after_exit.processes, after_exit.threads), (1, 1));
        assert_eq!(after_exit.available_processes, MAX_PROCESSES - 1);
        assert_eq!(after_exit.handles, 0);
        assert_eq!(after_exit.nodes, 0);
        assert_eq!(after_exit.endpoints, 0);
        assert_eq!(after_exit.queued_messages, 0);
        assert_eq!(after_exit.available_nodes, MAX_NODES);
        assert_eq!(after_exit.available_endpoints, MAX_ENDPOINTS);
        assert_eq!(after_exit.available_endpoint_queue_slots, 0);
        assert_eq!(e.process_usage(2).unwrap(), unaffected);
    });
}

#[test]
fn endpoint_object_identifies_shared_endpoints_without_granting_anything() {
    run(|e| {
        setup(e, 3);
        let root = e.create_endpoint(1).unwrap();
        let receive = e.derive(1, root, RECV).unwrap();
        let send = e.bootstrap_delegate(1, root, 2, SEND).unwrap();
        let other_root = e.create_endpoint(1).unwrap();
        let other_send = e.bootstrap_delegate(1, other_root, 3, SEND).unwrap();
        let object = e.endpoint_object(1, root).unwrap();
        assert_eq!(e.endpoint_object(1, receive).unwrap(), object);
        assert_eq!(e.endpoint_object(2, send).unwrap(), object);
        assert_ne!(e.endpoint_object(3, other_send).unwrap(), object);
        // A handle number is meaningful only inside its own process table: the
        // same number in another process is absent or names another object.
        // This is why a manifest check must compare objects, not numbers.
        match e.endpoint_object(3, send) {
            Ok(found) => assert_ne!(found, object),
            Err(error) => assert_eq!(error, Error::BadHandle),
        }
        let entropy = e.create_entropy(2).unwrap();
        assert_atomic(e, Error::Type, |e| e.endpoint_object(2, entropy));
        assert_atomic(e, Error::BadHandle, |e| e.endpoint_object(2, u64::MAX));
        e.close(1, root).unwrap();
        // Read-only: the lookup changes no engine state.
        let before = e.clone();
        assert_eq!(e.endpoint_object(2, send).unwrap(), object);
        assert!(*e == before);
    });
}

#[test]
fn power_is_sole_typed_manifest_authority() {
    run(|e| {
        setup(e, 2);
        let power = e.create_power(1).unwrap();
        let key = e.check_power(1, power).unwrap();
        assert_eq!(e.stats().power_objects, 1);
        assert_atomic(e, Error::Quota, |e| e.create_power(2));
        assert_atomic(e, Error::BadHandle, |e| e.check_power(2, power));
        assert_atomic(e, Error::BadHandle, |e| e.check_power(1, power ^ 1 << 32));
        assert_atomic(e, Error::Type, |e| e.check_input(1, power));
        assert_atomic(e, Error::Type, |e| e.check_display(1, power));
        assert_atomic(e, Error::Type, |e| e.check_entropy(1, power));
        assert_atomic(e, Error::Type, |e| e.check_network(1, power));
        assert_atomic(e, Error::Type, |e| e.check_endpoint(1, power, SEND));
        assert_atomic(e, Error::Type, |e| e.check_block(1, power, BLOCK_READ));
        assert_atomic(e, Error::Type, |e| e.check_launch(1, power));
        assert_atomic(e, Error::Type, |e| e.check_process(1, power, OBSERVE));
        let display = e.create_display(1).unwrap();
        let input = e.create_input(1).unwrap();
        let entropy = e.create_entropy(1).unwrap();
        let network = e.create_network(1).unwrap();
        let endpoint = e.create_endpoint(1).unwrap();
        for other in [display, input, entropy, network, endpoint] {
            assert_atomic(e, Error::Type, |e| e.check_power(1, other));
        }
        assert_eq!(e.check_power(1, power), Ok(key));
    });
}

#[test]
fn power_cannot_derive_delegate_transfer_or_revoke() {
    run(|e| {
        setup(e, 2);
        let power = e.create_power(1).unwrap();
        let (_, send) = destination(e);
        for rights in [POWER, POWER | DERIVE, POWER | TRANSFER, ALL_RIGHTS] {
            assert_atomic(e, Error::Invalid, |e| e.derive(1, power, rights));
            assert_atomic(e, Error::Invalid, |e| {
                e.bootstrap_delegate(1, power, 2, rights)
            });
            assert_atomic(e, Error::Invalid, |e| e.check_delegation(1, power, rights));
            assert_atomic(e, Error::Invalid, |e| {
                e.send(1, send, &cap_message(power, rights))
            });
        }
        assert_atomic(e, Error::Invalid, |e| e.revoke(1, power));
    });
}

#[test]
fn power_close_and_exit_reclaim_without_restoring_stale_handle() {
    run(|e| {
        setup(e, 2);
        let power = e.create_power(1).unwrap();
        let key = e.check_power(1, power).unwrap();
        e.close(1, power).unwrap();
        assert_atomic(e, Error::BadHandle, |e| e.check_power(1, power));
        assert_eq!(e.stats().power_objects, 0);
        let again = e.create_power(2).unwrap();
        let second = e.check_power(2, again).unwrap();
        assert_ne!(key, second);
        e.exit(2).unwrap();
        assert_atomic(e, Error::BadHandle, |e| e.check_power(2, again));
        assert_eq!(e.stats().power_objects, 0);
        assert_eq!(e.stats().nodes, 0);
        let third = e.create_power(1).unwrap();
        assert_ne!(second, e.check_power(1, third).unwrap());
        assert!(e.check_invariants());
    });
}

#[test]
fn power_generation_exhaustion_retires_sole_object_without_wrap() {
    run(|e| {
        setup(e, 2);
        e.power[0].generation = u32::MAX;
        let power = e.create_power(1).unwrap();
        e.exit(1).unwrap();
        assert!(e.power[0].retired);
        assert_eq!(e.stats().retired_power_objects, 1);
        assert_atomic(e, Error::Quota, |e| e.create_power(2));
        assert_atomic(e, Error::BadHandle, |e| e.check_power(1, power));
    });
}

// H03-T3b row 5 (ADR-H-AUDIO-HW-OWNER-20261127 B1): AUDIO is one
// manifest-only, typed, non-delegable object; close or exit ends it.
#[test]
fn audio_is_sole_typed_manifest_authority() {
    run(|e| {
        setup(e, 2);
        let audio = e.create_audio(1).unwrap();
        let key = e.check_audio(1, audio).unwrap();
        assert_eq!(e.stats().audio_objects, 1);
        assert_eq!(e.process_usage(1).unwrap().audio_objects, 1);
        assert_atomic(e, Error::Quota, |e| e.create_audio(2));
        assert_atomic(e, Error::BadHandle, |e| e.check_audio(2, audio));
        assert_atomic(e, Error::BadHandle, |e| e.check_audio(1, audio ^ 1 << 32));
        assert_atomic(e, Error::Type, |e| e.check_power(1, audio));
        assert_atomic(e, Error::Type, |e| e.check_artifact_fill(1, audio));
        assert_atomic(e, Error::Type, |e| e.check_endpoint(1, audio, SEND));
        let power = e.create_power(1).unwrap();
        let fill = e.create_artifact_fill(1).unwrap();
        let endpoint = e.create_endpoint(1).unwrap();
        for other in [power, fill, endpoint] {
            assert_atomic(e, Error::Type, |e| e.check_audio(1, other));
        }
        assert_eq!(e.check_audio(1, audio), Ok(key));
    });
}

#[test]
fn audio_cannot_derive_delegate_transfer_or_revoke() {
    run(|e| {
        setup(e, 2);
        let audio = e.create_audio(1).unwrap();
        let (_, send) = destination(e);
        for rights in [AUDIO, AUDIO | DERIVE, AUDIO | TRANSFER, ALL_RIGHTS] {
            assert_atomic(e, Error::Invalid, |e| e.derive(1, audio, rights));
            assert_atomic(e, Error::Invalid, |e| {
                e.bootstrap_delegate(1, audio, 2, rights)
            });
            assert_atomic(e, Error::Invalid, |e| e.check_delegation(1, audio, rights));
            assert_atomic(e, Error::Invalid, |e| {
                e.send(1, send, &cap_message(audio, rights))
            });
        }
        assert_atomic(e, Error::Invalid, |e| e.revoke(1, audio));
    });
}

#[test]
fn audio_close_and_exit_reclaim_without_restoring_stale_handle() {
    run(|e| {
        setup(e, 3);
        let audio = e.create_audio(1).unwrap();
        let key = e.check_audio(1, audio).unwrap();
        e.close(1, audio).unwrap();
        assert_atomic(e, Error::BadHandle, |e| e.check_audio(1, audio));
        assert_eq!(e.stats().audio_objects, 0);
        let again = e.create_audio(2).unwrap();
        let second = e.check_audio(2, again).unwrap();
        assert_ne!(key, second);
        e.exit(2).unwrap();
        assert_atomic(e, Error::BadHandle, |e| e.check_audio(2, again));
        assert_eq!(e.stats().audio_objects, 0);
        assert_eq!(e.stats().nodes, 0);
        e.audio[0].generation = u32::MAX;
        let last = e.create_audio(1).unwrap();
        e.exit(1).unwrap();
        assert!(e.audio[0].retired);
        assert_eq!(e.stats().retired_audio_objects, 1);
        assert_atomic(e, Error::Quota, |e| e.create_audio(3));
        assert_atomic(e, Error::BadHandle, |e| e.check_audio(1, last));
        assert!(e.check_invariants());
    });
}

// L01 S1 (ADR-L01-ARTIFACT-MAP-20261127, design test 6): both artifact rights
// are manifest-only, non-delegable, PID- and generation-bound, and neither
// implies the other.
#[test]
fn artifact_rights_are_distinct_typed_manifest_authorities() {
    run(|e| {
        setup(e, 4);
        let map = e.create_artifact_map(1).unwrap();
        let verify = e.create_artifact_verify(2).unwrap();
        let map_key = e.check_artifact_map(1, map).unwrap();
        let verify_key = e.check_artifact_verify(2, verify).unwrap();
        assert_ne!(map_key, verify_key);
        assert_eq!(e.stats().artifact_map_objects, 1);
        assert_eq!(e.stats().artifact_verify_objects, 1);
        assert_eq!(e.process_usage(1).unwrap().artifact_map_objects, 1);
        assert_eq!(e.process_usage(2).unwrap().artifact_verify_objects, 1);
        assert_atomic(e, Error::Quota, |e| e.create_artifact_map(3));
        assert_atomic(e, Error::Quota, |e| e.create_artifact_verify(3));
        // Neither right implies the other, even for its own holder.
        assert_atomic(e, Error::Type, |e| e.check_artifact_verify(1, map));
        assert_atomic(e, Error::Type, |e| e.check_artifact_map(2, verify));
        // L01 R3b: FILL is a third distinct authority, implied by neither.
        let fill = e.create_artifact_fill(3).unwrap();
        let fill_key = e.check_artifact_fill(3, fill).unwrap();
        assert!(fill_key != map_key && fill_key != verify_key);
        assert_eq!(e.stats().artifact_fill_objects, 1);
        assert_eq!(e.process_usage(3).unwrap().artifact_fill_objects, 1);
        assert_atomic(e, Error::Type, |e| e.check_artifact_fill(1, map));
        assert_atomic(e, Error::Type, |e| e.check_artifact_fill(2, verify));
        assert_atomic(e, Error::Type, |e| e.check_artifact_map(3, fill));
        assert_atomic(e, Error::Type, |e| e.check_artifact_verify(3, fill));
        assert_atomic(e, Error::BadHandle, |e| e.check_artifact_fill(4, fill));
        assert_atomic(e, Error::BadHandle, |e| {
            e.check_artifact_fill(3, fill ^ 1 << 32)
        });
        e.close(3, fill).unwrap();
        // Another PID, or a forged generation, holds nothing.
        assert_atomic(e, Error::BadHandle, |e| e.check_artifact_map(3, map));
        assert_atomic(e, Error::BadHandle, |e| e.check_artifact_verify(3, verify));
        assert_atomic(e, Error::BadHandle, |e| {
            e.check_artifact_map(1, map ^ 1 << 32)
        });
        for handle in [map, verify] {
            let pid = if handle == map { 1 } else { 2 };
            assert_atomic(e, Error::Type, |e| e.check_power(pid, handle));
            assert_atomic(e, Error::Type, |e| e.check_entropy(pid, handle));
            assert_atomic(e, Error::Type, |e| e.check_endpoint(pid, handle, SEND));
            assert_atomic(e, Error::Type, |e| e.check_block(pid, handle, BLOCK_READ));
        }
        let power = e.create_power(1).unwrap();
        let endpoint = e.create_endpoint(1).unwrap();
        for other in [power, endpoint] {
            assert_atomic(e, Error::Type, |e| e.check_artifact_map(1, other));
            assert_atomic(e, Error::Type, |e| e.check_artifact_verify(1, other));
            assert_atomic(e, Error::Type, |e| e.check_artifact_fill(1, other));
        }
        assert_eq!(e.check_artifact_map(1, map), Ok(map_key));
    });
}

#[test]
fn artifact_rights_cannot_derive_delegate_transfer_or_revoke() {
    run(|e| {
        setup(e, 2);
        let (_, send) = destination(e);
        // One artifact right per process at a time: PID 1 holds each in turn.
        for right in [ARTIFACT_MAP, ARTIFACT_VERIFY, ARTIFACT_FILL] {
            let handle = match right {
                ARTIFACT_MAP => e.create_artifact_map(1).unwrap(),
                ARTIFACT_VERIFY => e.create_artifact_verify(1).unwrap(),
                _ => e.create_artifact_fill(1).unwrap(),
            };
            for rights in [
                right,
                right | DERIVE,
                right | TRANSFER,
                ARTIFACT_MAP | ARTIFACT_VERIFY,
                ARTIFACT_FILL | ARTIFACT_VERIFY,
                ARTIFACT_MAP | ARTIFACT_VERIFY | ARTIFACT_FILL,
                ALL_RIGHTS,
            ] {
                assert_atomic(e, Error::Invalid, |e| e.derive(1, handle, rights));
                assert_atomic(e, Error::Invalid, |e| {
                    e.bootstrap_delegate(1, handle, 2, rights)
                });
                assert_atomic(e, Error::Invalid, |e| e.check_delegation(1, handle, rights));
                assert_atomic(e, Error::Invalid, |e| {
                    e.send(1, send, &cap_message(handle, rights))
                });
            }
            assert_atomic(e, Error::Invalid, |e| e.revoke(1, handle));
            e.close(1, handle).unwrap();
        }
    });
}

#[test]
fn artifact_rights_close_and_exit_reclaim_without_restoring_stale_handle() {
    run(|e| {
        setup(e, 4);
        let map = e.create_artifact_map(1).unwrap();
        let verify = e.create_artifact_verify(2).unwrap();
        let map_key = e.check_artifact_map(1, map).unwrap();
        let verify_key = e.check_artifact_verify(2, verify).unwrap();
        e.close(1, map).unwrap();
        assert_atomic(e, Error::BadHandle, |e| e.check_artifact_map(1, map));
        assert_eq!(e.check_artifact_verify(2, verify), Ok(verify_key));
        e.exit(2).unwrap();
        assert_atomic(e, Error::BadHandle, |e| e.check_artifact_verify(2, verify));
        // A filler that exits loses its right; its key never comes back.
        let fill = e.create_artifact_fill(4).unwrap();
        let fill_key = e.check_artifact_fill(4, fill).unwrap();
        e.exit(4).unwrap();
        assert_atomic(e, Error::BadHandle, |e| e.check_artifact_fill(4, fill));
        assert_eq!(e.stats().artifact_map_objects, 0);
        assert_eq!(e.stats().artifact_verify_objects, 0);
        assert_eq!(e.stats().artifact_fill_objects, 0);
        assert_eq!(e.stats().nodes, 0);
        let again = e.create_artifact_fill(1).unwrap();
        assert_ne!(fill_key, e.check_artifact_fill(1, again).unwrap());
        e.close(1, again).unwrap();
        // Slot reuse yields a new generation; the old keys never come back.
        let again = e.create_artifact_map(3).unwrap();
        assert_ne!(map_key, e.check_artifact_map(3, again).unwrap());
        let again = e.create_artifact_verify(1).unwrap();
        assert_ne!(verify_key, e.check_artifact_verify(1, again).unwrap());
        assert!(e.check_invariants());
    });
}

#[test]
fn artifact_rights_are_mutually_exclusive_per_process() {
    run(|e| {
        setup(e, 3);
        // Holder first: the verify right is refused with Access although its
        // single object is free; nothing changes.
        let map = e.create_artifact_map(1).unwrap();
        assert_eq!(e.stats().artifact_verify_objects, 0);
        assert_atomic(e, Error::Access, |e| e.create_artifact_verify(1));
        // Verifier first: the map right is refused before the Quota check.
        e.close(1, map).unwrap();
        let verify = e.create_artifact_verify(2).unwrap();
        assert_atomic(e, Error::Access, |e| e.create_artifact_map(2));
        // Another process is unaffected by the rule.
        let map = e.create_artifact_map(3).unwrap();
        assert_atomic(e, Error::Access, |e| e.create_artifact_verify(3));
        assert_atomic(e, Error::Access, |e| e.create_artifact_map(2));
        // Eligibility returns only after the other right is gone: by close...
        e.close(3, map).unwrap();
        let verify3 = {
            e.close(2, verify).unwrap();
            e.create_artifact_verify(3).unwrap()
        };
        assert_atomic(e, Error::Access, |e| e.create_artifact_map(3));
        // ...or by process exit.
        e.exit(3).unwrap();
        assert_atomic(e, Error::BadHandle, |e| e.check_artifact_verify(3, verify3));
        e.create_artifact_map(2).unwrap();
        assert_atomic(e, Error::Access, |e| e.create_artifact_verify(2));
        // An unknown PID still fails as before, not with Access.
        assert_atomic(e, Error::BadHandle, |e| e.create_artifact_verify(9));
        assert!(e.check_invariants());
    });
}

// L01 R3b (B F2): the exclusion is pairwise over MAP, VERIFY and FILL, in
// both orders, and enforced at grant time, not by convention. FILL+VERIFY
// would let one process write arbitrary bytes and submit the reference
// digest; FILL+MAP would let the consumer write its own weights.
#[test]
fn artifact_map_verify_fill_are_pairwise_exclusive_per_process() {
    fn create(e: &mut Engine, right: u64, pid: u64) -> Result<u64, Error> {
        match right {
            ARTIFACT_MAP => e.create_artifact_map(pid),
            ARTIFACT_VERIFY => e.create_artifact_verify(pid),
            _ => e.create_artifact_fill(pid),
        }
    }
    let all = [ARTIFACT_MAP, ARTIFACT_VERIFY, ARTIFACT_FILL];
    run(move |e| {
        setup(e, 3);
        for held in all {
            for asked in all.into_iter().filter(|&r| r != held) {
                let handle = create(e, held, 1).unwrap();
                // Refused with Access while the asked object is free; a
                // second process is unaffected and takes that object.
                assert_atomic(e, Error::Access, |e| create(e, asked, 1));
                let other = create(e, asked, 2).unwrap();
                assert_atomic(e, Error::Access, |e| create(e, held, 2));
                e.close(2, other).unwrap();
                // Eligibility returns once the held right is gone.
                e.close(1, handle).unwrap();
                let asked_handle = create(e, asked, 1).unwrap();
                e.close(1, asked_handle).unwrap();
                assert!(e.check_invariants());
            }
        }
        // All three: once a process holds any one, neither other is granted,
        // also after an exit and re-creation in another order.
        for first in all {
            let handle = create(e, first, 3).unwrap();
            for asked in all.into_iter().filter(|&r| r != first) {
                assert_atomic(e, Error::Access, |e| create(e, asked, 3));
            }
            e.close(3, handle).unwrap();
        }
        assert_eq!(e.stats().artifact_fill_objects, 0);
        assert_atomic(e, Error::BadHandle, |e| e.create_artifact_fill(9));
        assert!(e.check_invariants());
    });
}

#[test]
fn artifact_generation_exhaustion_retires_objects_without_wrap() {
    run(|e| {
        setup(e, 4);
        e.artifact_map[0].generation = u32::MAX;
        e.artifact_verify[0].generation = u32::MAX;
        e.artifact_fill[0].generation = u32::MAX;
        let map = e.create_artifact_map(1).unwrap();
        let verify = e.create_artifact_verify(2).unwrap();
        let fill = e.create_artifact_fill(4).unwrap();
        e.exit(1).unwrap();
        e.exit(2).unwrap();
        e.exit(4).unwrap();
        assert!(e.artifact_fill[0].retired);
        assert_eq!(e.stats().retired_artifact_fill_objects, 1);
        assert_atomic(e, Error::Quota, |e| e.create_artifact_fill(3));
        assert_atomic(e, Error::BadHandle, |e| e.check_artifact_fill(4, fill));
        assert!(e.artifact_map[0].retired && e.artifact_verify[0].retired);
        assert_eq!(e.stats().retired_artifact_map_objects, 1);
        assert_eq!(e.stats().retired_artifact_verify_objects, 1);
        assert_atomic(e, Error::Quota, |e| e.create_artifact_map(3));
        assert_atomic(e, Error::Quota, |e| e.create_artifact_verify(3));
        assert_atomic(e, Error::BadHandle, |e| e.check_artifact_map(1, map));
        assert_atomic(e, Error::BadHandle, |e| e.check_artifact_verify(2, verify));
    });
}

#[test]
fn anchor_domain_is_bound_to_the_callers_object() {
    run(|e| {
        setup(e, 3);
        let network = e.create_anchor(1, 0).unwrap();
        let storage = e.create_anchor(2, 1).unwrap();
        // A raw handle can coincide in two tables. Each lookup still selects
        // that process's own object and its manifest-bound domain.
        assert_eq!(network, storage);
        let (network_domain, network_key) = e.check_anchor(1, network).unwrap();
        let (storage_domain, storage_key) = e.check_anchor(2, storage).unwrap();
        assert_eq!((network_domain, storage_domain), (0, 1));
        assert_ne!(network_key, storage_key);
        assert_atomic(e, Error::BadHandle, |e| e.check_anchor(3, network));
        assert_atomic(e, Error::BadHandle, |e| {
            e.check_anchor(1, network ^ (1 << 32))
        });
        assert_atomic(e, Error::Quota, |e| e.create_anchor(3, 0));
        assert_atomic(e, Error::Invalid, |e| e.create_anchor(3, 8));
        let last = e.create_anchor(3, 7).unwrap();
        assert_eq!(e.check_anchor(3, last).unwrap().0, 7);
        let artifact = e.create_artifact_verify(1).unwrap();
        assert_atomic(e, Error::Type, |e| e.check_anchor(1, artifact));
        assert_atomic(e, Error::Type, |e| e.check_artifact_verify(1, network));
        assert_atomic(e, Error::Type, |e| e.check_endpoint(1, network, SEND));
        assert_eq!(e.stats().anchor_objects, 3);
        assert_eq!(e.process_usage(1).unwrap().anchor_objects, 1);
    });
}

#[test]
fn anchor_right_cannot_derive_delegate_transfer_or_revoke() {
    run(|e| {
        setup(e, 2);
        let anchor = e.create_anchor(1, 0).unwrap();
        let endpoint = e.create_endpoint(1).unwrap();
        let (_, send) = destination(e);
        assert_atomic(e, Error::Invalid, |e| e.derive(1, endpoint, ANCHOR));
        assert_atomic(e, Error::Invalid, |e| {
            e.bootstrap_delegate(1, endpoint, 2, ANCHOR)
        });
        assert_atomic(e, Error::Invalid, |e| e.derive(1, anchor, ANCHOR));
        assert_atomic(e, Error::Invalid, |e| {
            e.bootstrap_delegate(1, anchor, 2, ANCHOR)
        });
        assert_atomic(e, Error::Invalid, |e| e.check_delegation(1, anchor, ANCHOR));
        assert_atomic(e, Error::Invalid, |e| {
            e.send(1, send, &cap_message(anchor, ANCHOR))
        });
        assert_atomic(e, Error::Invalid, |e| e.revoke(1, anchor));
    });
}

#[test]
fn anchor_close_and_exit_end_authority_without_generation_wrap() {
    run(|e| {
        setup(e, 2);
        e.anchors[1].generation = u32::MAX;
        let network = e.create_anchor(1, 0).unwrap();
        let storage = e.create_anchor(1, 1).unwrap();
        let old = e.check_anchor(1, network).unwrap();
        e.close(1, network).unwrap();
        assert_atomic(e, Error::BadHandle, |e| e.check_anchor(1, network));
        let new = e.create_anchor(2, 0).unwrap();
        assert_ne!(old, e.check_anchor(2, new).unwrap());
        e.exit(1).unwrap();
        assert_atomic(e, Error::BadHandle, |e| e.check_anchor(1, storage));
        assert_atomic(e, Error::Quota, |e| e.create_anchor(2, 1));
        assert_eq!(e.check_anchor(2, new).unwrap().0, 0);
        assert_eq!(e.stats().anchor_objects, 1);
        assert_eq!(e.stats().retired_anchor_objects, 1);
    });
}

// ---- A03 session principal (docs/handoffs/A/A03-SESSION-PRINCIPAL-SPEC.md) ----
// pid 1: session service (SESSION_ISSUE), pid 2: broker (SESSION_OBSERVE),
// pid 3: app launched into the session, pid 4: unbound system process.
fn session_fixture(e: &mut Engine) -> (u64, u64, u64) {
    setup(e, 2);
    let issue = e.create_session_issue(1).unwrap();
    let observe = e.create_session_observe(2).unwrap();
    let key = e.session_open(1, issue, 7).unwrap();
    e.register_in_session(3, 1, issue, key).unwrap();
    e.register(4).unwrap();
    (issue, observe, key)
}

#[test]
fn issuer_snapshot_never_observes_another_issuers_session() {
    run(|e| {
        let (issue, observe, key) = session_fixture(e);
        assert_eq!(
            e.issued_session_record(1, issue, key),
            e.session_query(2, observe, key)
        );
        assert_atomic(e, Error::BadHandle, |e| {
            e.issued_session_record(4, issue, key)
        });
        assert_atomic(e, Error::Type, |e| e.issued_session_record(2, observe, key));
        let other_generation = key ^ (1 << 33);
        assert_ne!(other_generation, 0);
        for forged in [0, key + 1, other_generation, u64::MAX] {
            assert_atomic(e, Error::Revoked, |e| {
                e.issued_session_record(1, issue, forged)
            });
        }
        e.session_set_state(1, issue, key, SESSION_LOCKED).unwrap();
        assert_eq!(
            e.issued_session_record(1, issue, key).unwrap().state,
            SESSION_LOCKED
        );
        e.session_set_state(1, issue, key, SESSION_ACTIVE).unwrap();
        assert_eq!(
            e.issued_session_record(1, issue, key).unwrap().unlock_epoch,
            1
        );
        e.session_retire(1, issue, key).unwrap();
        assert_atomic(e, Error::Revoked, |e| {
            e.issued_session_record(1, issue, key)
        });
    });
    run(|e| {
        let (issue, _, key) = session_fixture(e);
        e.close(1, issue).unwrap();
        let other = e.create_session_issue(4).unwrap();
        assert_atomic(e, Error::Access, |e| e.issued_session_record(4, other, key));
    });
}
#[test]
fn session_of_reports_only_the_kernel_binding() {
    run(|e| {
        let (_issue, observe, key) = session_fixture(e);
        assert_eq!(
            key,
            1 << 32,
            "slot 0, generation 1; key 0 never names a session"
        );
        let record = e.session_of(2, observe, 3).unwrap();
        assert_eq!(
            record,
            SessionRecord {
                key,
                user: 7,
                state: SESSION_ACTIVE,
                unlock_epoch: 0,
                switch_epoch: 0
            }
        );
        assert_eq!(e.session_query(2, observe, key).unwrap(), record);
        // Unbound, never issued and ended PIDs; S8/S7: refusals, never a record.
        assert_eq!(e.session_of(2, observe, 4), Err(Error::Type));
        assert_eq!(e.session_of(2, observe, 2), Err(Error::Type));
        assert_eq!(e.session_of(2, observe, 99), Err(Error::Closed));
        assert_eq!(e.session_of(2, observe, 0), Err(Error::Closed));
        // Forged or malformed keys.
        let other_generation = key ^ (1 << 33);
        assert_ne!(other_generation, 0);
        for forged in [0, key + 1, other_generation, 2 | 1 << 32, u64::MAX] {
            assert_eq!(e.session_query(2, observe, forged), Err(Error::Revoked));
        }
    });
}

#[test]
fn rights_bits_are_disjoint_and_artifact_fill_never_satisfies_a_session_check() {
    // R1 (A on #777): the single-bit rights are pairwise disjoint and
    // KNOWN_RIGHTS is exactly their union (K allocation: FILL = 1 << 20).
    let bits = [
        SEND,
        RECV,
        DERIVE,
        TRANSFER,
        REVOKE,
        BLOCK_WRITE,
        BLOCK_FLUSH,
        LAUNCH,
        OBSERVE,
        KILL,
        ENTROPY,
        NETWORK,
        DISPLAY,
        INPUT,
        POWER,
        ARTIFACT_MAP,
        ARTIFACT_VERIFY,
        ANCHOR,
        SESSION_ISSUE,
        SESSION_OBSERVE,
        ARTIFACT_FILL,
        AUDIO,
        ASSIST_READ,
        ASSIST_ACT,
    ];
    let mut union = 0;
    for (i, a) in bits.iter().enumerate() {
        assert_eq!(a.count_ones(), 1);
        for b in &bits[i + 1..] {
            assert_eq!(a & b, 0);
        }
        union |= a;
    }
    assert_eq!(union, KNOWN_RIGHTS);
    assert_eq!(KNOWN_RIGHTS, (1 << 24) - 1);
    // R5: an ARTIFACT_FILL handle never passes a SESSION_* check, and a
    // session handle never passes the FILL check.
    run(|e| {
        let (issue, observe, key) = session_fixture(e);
        let fill = e.create_artifact_fill(4).unwrap();
        assert_atomic(e, Error::Type, |e| e.session_open(4, fill, 7));
        assert_atomic(e, Error::Type, |e| e.session_retire(4, fill, key));
        assert_atomic(e, Error::Type, |e| e.session_of(4, fill, 3));
        assert_atomic(e, Error::Type, |e| e.session_query(4, fill, key));
        assert_atomic(e, Error::Type, |e| e.check_artifact_fill(1, issue));
        assert_atomic(e, Error::Type, |e| e.check_artifact_fill(2, observe));
        // The session rights still work unchanged next to a live FILL object.
        assert_eq!(e.session_of(2, observe, 3).unwrap().key, key);
        assert!(e.check_artifact_fill(4, fill).is_ok());
    });
}

#[test]
fn session_rights_are_typed_manifest_only_and_non_delegable() {
    run(|e| {
        let (issue, observe, key) = session_fixture(e);
        // A process without the right: no handle, wrong type.
        assert_atomic(e, Error::BadHandle, |e| e.session_open(3, issue, 7));
        assert_atomic(e, Error::Type, |e| e.session_open(2, observe, 7));
        assert_atomic(e, Error::Type, |e| e.session_of(1, issue, 3));
        assert_atomic(e, Error::Type, |e| e.session_query(1, issue, key));
        let power = e.create_power(4).unwrap();
        assert_atomic(e, Error::Type, |e| e.session_open(4, power, 7));
        assert_atomic(e, Error::Type, |e| e.session_of(4, power, 3));
        // One SESSION_ISSUE object; neither right can leave its holder.
        assert_atomic(e, Error::Quota, |e| e.create_session_issue(4));
        let root = e.create_endpoint(4).unwrap();
        let send1 = e.bootstrap_delegate(4, root, 1, SEND).unwrap();
        let send2 = e.bootstrap_delegate(4, root, 2, SEND).unwrap();
        for (pid, handle, right, send) in [
            (1, issue, SESSION_ISSUE, send1),
            (2, observe, SESSION_OBSERVE, send2),
        ] {
            for rights in [
                right,
                right | DERIVE,
                right | TRANSFER,
                SESSION_ISSUE | SESSION_OBSERVE,
                ALL_RIGHTS,
            ] {
                assert_atomic(e, Error::Invalid, |e| e.derive(pid, handle, rights));
                assert_atomic(e, Error::Invalid, |e| {
                    e.bootstrap_delegate(pid, handle, 3, rights)
                });
                assert_atomic(e, Error::Invalid, |e| {
                    e.check_delegation(pid, handle, rights)
                });
                assert_atomic(e, Error::Invalid, |e| {
                    e.send(pid, send, &cap_message(handle, rights))
                });
            }
            assert_atomic(e, Error::Invalid, |e| e.revoke(pid, handle));
        }
    });
}

#[test]
fn session_open_refuses_bad_users_full_tables_and_bound_issuers() {
    run(|e| {
        let (issue, _observe, _key) = session_fixture(e);
        assert_atomic(e, Error::Invalid, |e| e.session_open(1, issue, 0));
        e.session_open(1, issue, 8).unwrap();
        assert_atomic(e, Error::Quota, |e| e.session_open(1, issue, 9));
    });
    // S8: a session-bound process can hold the right but never act with it,
    // so a retirement can never end the service performing it.
    run(|e| {
        let (_issue, observe, key) = session_fixture(e);
        e.exit(1).unwrap();
        let issue = e.create_session_issue(3).unwrap();
        assert_atomic(e, Error::Access, |e| e.session_open(3, issue, 8));
        assert_atomic(e, Error::Access, |e| {
            e.session_set_state(3, issue, key, SESSION_ACTIVE)
        });
        assert_atomic(e, Error::Access, |e| e.session_retire(3, issue, key));
        assert_atomic(e, Error::Access, |e| {
            e.register_in_session(5, 3, issue, key)
        });
        // The issuer's exit retired its session before anything else.
        assert_eq!(e.session_of(2, observe, 3), Err(Error::Revoked));
    });
}

#[test]
fn bindings_are_inherited_and_never_widened() {
    run(|e| {
        let (issue, observe, key) = session_fixture(e);
        e.register_child(5, 3).unwrap();
        assert_eq!(e.session_of(2, observe, 5).unwrap().key, key);
        e.register_child(6, 4).unwrap();
        assert_eq!(e.session_of(2, observe, 6), Err(Error::Type));
        // Launch-into needs the issuer and an Active session.
        assert_atomic(e, Error::BadHandle, |e| {
            e.register_in_session(7, 3, issue, key)
        });
        e.session_set_state(1, issue, key, SESSION_LOCKED).unwrap();
        assert_atomic(e, Error::Access, |e| {
            e.register_in_session(7, 1, issue, key)
        });
        assert_atomic(e, Error::Revoked, |e| {
            e.register_in_session(7, 1, issue, key + (1 << 32))
        });
        // A PID registered once can never be re-registered into a session.
        e.session_set_state(1, issue, key, SESSION_ACTIVE).unwrap();
        assert_atomic(e, Error::Invalid, |e| {
            e.register_in_session(3, 1, issue, key)
        });
        assert_atomic(e, Error::Invalid, |e| e.register_child(4, 3));
    });
}

#[test]
fn lock_and_unlock_keep_the_key_and_advance_the_unlock_epoch() {
    run(|e| {
        let (issue, observe, key) = session_fixture(e);
        assert_eq!(e.session_set_state(1, issue, key, SESSION_ACTIVE), Ok(0));
        assert_eq!(e.session_set_state(1, issue, key, SESSION_LOCKED), Ok(0));
        assert_eq!(e.session_of(2, observe, 3).unwrap().state, SESSION_LOCKED);
        assert_eq!(e.session_set_state(1, issue, key, SESSION_LOCKED), Ok(0));
        assert_eq!(e.session_set_state(1, issue, key, SESSION_ACTIVE), Ok(1));
        let record = e.session_of(2, observe, 3).unwrap();
        assert_eq!(
            (record.key, record.state, record.unlock_epoch),
            (key, SESSION_ACTIVE, 1)
        );
        for state in [SESSION_FREE, SESSION_RETIRING, 4, u8::MAX] {
            assert_atomic(e, Error::Invalid, |e| {
                e.session_set_state(1, issue, key, state)
            });
        }
        e.sessions[0].unlock_epoch = u32::MAX;
        e.session_set_state(1, issue, key, SESSION_LOCKED).unwrap();
        assert_atomic(e, Error::Quota, |e| {
            e.session_set_state(1, issue, key, SESSION_ACTIVE)
        });
    });
}

#[test]
fn retirement_revokes_at_once_and_frees_the_slot_after_the_last_member() {
    run(|e| {
        let (issue, observe, key) = session_fixture(e);
        e.register_child(5, 3).unwrap();
        let mut out = [0; MAX_PROCESSES];
        assert_eq!(e.session_retire(1, issue, key), Ok(2));
        assert_eq!(e.session_orphans(&mut out), 2);
        assert_eq!(&out[..2], &[3, 5]);
        assert!(e.check_invariants());
        // Step 1: every query, launch and state change is refused at once.
        assert_eq!(e.session_of(2, observe, 3), Err(Error::Revoked));
        assert_eq!(e.session_query(2, observe, key), Err(Error::Revoked));
        assert_atomic(e, Error::Revoked, |e| e.register_child(6, 3));
        assert_atomic(e, Error::Revoked, |e| {
            e.register_in_session(6, 1, issue, key)
        });
        assert_atomic(e, Error::Revoked, |e| {
            e.session_set_state(1, issue, key, SESSION_ACTIVE)
        });
        assert_atomic(e, Error::Revoked, |e| e.session_retire(1, issue, key));
        // The slot is not reusable while a member is still being torn down.
        let other = e.session_open(1, issue, 8).unwrap();
        assert_eq!(other, 1 | 1 << 32);
        assert_atomic(e, Error::Quota, |e| e.session_open(1, issue, 9));
        e.exit(3).unwrap();
        assert_eq!(e.sessions[0].state, SESSION_RETIRING);
        e.exit(5).unwrap();
        // Step 3: generation advanced, the old key never names the new session.
        assert_eq!(e.sessions[0].state, SESSION_FREE);
        let reused = e.session_open(1, issue, 7).unwrap();
        assert_eq!(reused, 2 << 32);
        assert_eq!(e.session_query(2, observe, key), Err(Error::Revoked));
        assert_eq!(e.session_query(2, observe, reused).unwrap().user, 7);
    });
}

#[test]
fn retiring_an_empty_session_completes_immediately_and_overflow_retires_the_slot() {
    run(|e| {
        setup(e, 1);
        let issue = e.create_session_issue(1).unwrap();
        e.sessions[0].generation = u32::MAX;
        let key = e.session_open(1, issue, 7).unwrap();
        assert_eq!(key, u64::from(u32::MAX) << 32);
        assert_eq!(e.session_retire(1, issue, key), Ok(0));
        assert!(e.sessions[0].retired);
        assert_eq!(e.sessions[0].state, SESSION_FREE);
        // Only slot 1 remains usable, and never with the overflowed key.
        assert_eq!(e.session_open(1, issue, 7), Ok(1 | 1 << 32));
        assert_atomic(e, Error::Quota, |e| e.session_open(1, issue, 8));
    });
}

#[test]
fn issuer_exit_retires_its_sessions_before_reaping() {
    run(|e| {
        let (issue, observe, key) = session_fixture(e);
        let empty = e.session_open(1, issue, 8).unwrap();
        e.exit(1).unwrap();
        // Rev 4: no freeze. Every query refuses at once, the empty session
        // completed in the same exit, and the bound app is listed for reaping.
        assert_eq!(e.session_of(2, observe, 3), Err(Error::Revoked));
        assert_eq!(e.session_query(2, observe, key), Err(Error::Revoked));
        assert_eq!(e.session_query(2, observe, empty), Err(Error::Revoked));
        assert_eq!(e.sessions[1].state, SESSION_FREE);
        assert_eq!(e.sessions[1].generation, 2);
        let mut out = [0; MAX_PROCESSES];
        assert_eq!(e.session_orphans(&mut out), 1);
        assert_eq!(out[0], 3);
        assert_atomic(e, Error::Revoked, |e| e.register_child(6, 3));
        e.exit(3).unwrap();
        assert_eq!(e.session_orphans(&mut out), 0);
        assert_eq!(e.sessions[0].state, SESSION_FREE);
        assert_eq!(e.sessions[0].generation, 2);
        // A new holder starts from nothing; old keys stay revoked.
        e.register(5).unwrap();
        let issue = e.create_session_issue(5).unwrap();
        assert_eq!(e.session_open(5, issue, 7), Ok(2 << 32));
        assert_eq!(e.session_query(2, observe, key), Err(Error::Revoked));
    });
}

#[test]
fn switch_epoch_advances_for_other_sessions_when_one_becomes_active() {
    run(|e| {
        let (issue, observe, a) = session_fixture(e);
        // A -> B: lock A, open B. A's switch_epoch advances, B's is 0.
        e.session_set_state(1, issue, a, SESSION_LOCKED).unwrap();
        let b = e.session_open(1, issue, 8).unwrap();
        assert_eq!(e.session_query(2, observe, a).unwrap().switch_epoch, 1);
        assert_eq!(e.session_query(2, observe, b).unwrap().switch_epoch, 0);
        // Active -> Active and Locked -> Locked change nothing.
        e.session_set_state(1, issue, b, SESSION_ACTIVE).unwrap();
        e.session_set_state(1, issue, a, SESSION_LOCKED).unwrap();
        assert_eq!(e.session_query(2, observe, a).unwrap().switch_epoch, 1);
        // B -> A: lock B, unlock A. B advances; A keeps its own epoch.
        e.session_set_state(1, issue, b, SESSION_LOCKED).unwrap();
        e.session_set_state(1, issue, a, SESSION_ACTIVE).unwrap();
        let a_record = e.session_query(2, observe, a).unwrap();
        assert_eq!((a_record.unlock_epoch, a_record.switch_epoch), (1, 1));
        assert_eq!(e.session_query(2, observe, b).unwrap().switch_epoch, 1);
    });
}

// N13a (spec 4.1, B5): switch_epoch never wraps or saturates. A locked
// session that cannot record another switch is retired, and the activation
// that caused it still succeeds.
#[test]
fn switch_epoch_overflow_retires_the_affected_session() {
    run(|e| {
        let (issue, observe, a) = session_fixture(e);
        e.session_set_state(1, issue, a, SESSION_LOCKED).unwrap();
        e.sessions[0].switch_epoch = u32::MAX;
        let b = e.session_open(1, issue, 8).unwrap();
        assert_eq!(
            e.session_query(2, observe, b).unwrap().state,
            SESSION_ACTIVE
        );
        assert_eq!(e.session_query(2, observe, a), Err(Error::Revoked));
        assert_eq!(e.session_of(2, observe, 3), Err(Error::Revoked));
        assert_eq!(
            e.sessions[0].switch_epoch,
            u32::MAX,
            "no wrap, no saturation write"
        );
        let mut out = [0; MAX_PROCESSES];
        assert_eq!(e.session_orphans(&mut out), 1);
        assert_eq!(out[0], 3);
        e.exit(3).unwrap();
        assert_eq!(e.sessions[0].state, SESSION_FREE);
        assert_eq!(e.sessions[0].generation, 2);
    });
    // The same through set_state(Active) of another key, with an empty
    // victim completing at once; a refused activation changes nothing.
    run(|e| {
        setup(e, 2);
        let issue = e.create_session_issue(1).unwrap();
        let observe = e.create_session_observe(2).unwrap();
        let a = e.session_open(1, issue, 7).unwrap();
        e.session_set_state(1, issue, a, SESSION_LOCKED).unwrap();
        let b = e.session_open(1, issue, 8).unwrap();
        e.session_set_state(1, issue, b, SESSION_LOCKED).unwrap();
        e.sessions[0].switch_epoch = u32::MAX;
        e.sessions[1].unlock_epoch = u32::MAX;
        assert_atomic(e, Error::Quota, |e| {
            e.session_set_state(1, issue, b, SESSION_ACTIVE)
        });
        e.sessions[1].unlock_epoch = 0;
        assert_eq!(e.session_set_state(1, issue, b, SESSION_ACTIVE), Ok(1));
        assert_eq!(e.session_query(2, observe, a), Err(Error::Revoked));
        assert_eq!(
            (e.sessions[0].state, e.sessions[0].generation),
            (SESSION_FREE, 2)
        );
    });
}

#[test]
fn a_second_issue_holder_cannot_act_on_a_live_issuers_session() {
    run(|e| {
        let (issue, _observe, key) = session_fixture(e);
        // pid 1 gives up its handle but stays alive: its sessions are not
        // frozen and no other holder may administer them.
        e.close(1, issue).unwrap();
        let other = e.create_session_issue(4).unwrap();
        assert_atomic(e, Error::Access, |e| {
            e.session_set_state(4, other, key, SESSION_LOCKED)
        });
        assert_atomic(e, Error::Access, |e| e.session_retire(4, other, key));
        assert_atomic(e, Error::Access, |e| {
            e.register_in_session(5, 4, other, key)
        });
        // Its own new session is unaffected.
        assert_eq!(e.session_open(4, other, 9), Ok(1 | 1 << 32));
    });
}

#[test]
fn session_state_is_part_of_the_snapshot_and_digest() {
    run(|e| {
        let (issue, _observe, key) = session_fixture(e);
        let mut snapshot = AuthoritySnapshot::new();
        e.snapshot_into(&mut snapshot);
        let digest = e.state_digest();
        e.session_set_state(1, issue, key, SESSION_LOCKED).unwrap();
        assert!(!snapshot.matches(e));
        assert_ne!(e.state_digest(), digest);
        assert_eq!(e.diagnostic_zero_digest(), e.state_digest_reference());
        assert_eq!(e.diagnostic_direct_digest(), e.state_digest_reference());
        assert_eq!(e.state_digest(), e.state_digest_reference());
    });
}

// H03-T3b (owner decision #564 c7227712309): a boot-created capless endpoint
// refuses every capability attachment before any transfer, node or queue
// change, also with the receiver's table full; capless traffic still flows.
#[test]
fn h03_capless_endpoint_refuses_attachments_with_a_full_receiver() {
    run(|e| {
        setup(e, 3);
        let root = e.create_capless_endpoint(2).unwrap();
        let dest = e.bootstrap_delegate(2, root, 1, SEND).unwrap();
        let a = e.create_endpoint(1).unwrap();
        let b = e.create_endpoint(1).unwrap();
        while e.available_slots(2) > 0 {
            e.derive(2, root, RECV).unwrap();
        }
        let one = cap_message(a, SEND);
        let mut two = cap_message(a, SEND);
        two.cap_count = 2;
        two.caps[1] = Cap {
            handle: b,
            rights: SEND,
        };
        // A stale or foreign handle is still refused as capless, before any
        // transferred-handle resolution.
        let foreign = cap_message(0xdead, SEND);
        for m in [one, two, foreign] {
            assert_atomic(e, Error::Access, |e| e.send(1, dest, &m));
        }
        // Earlier checks keep their order: the SEND handle, then the message.
        assert_atomic(e, Error::BadHandle, |e| e.send(1, 0, &one));
        let mut oversized = one;
        oversized.len = 257;
        assert_atomic(e, Error::MessageSize, |e| e.send(1, dest, &oversized));
        let mut three = two;
        three.cap_count = 3;
        assert_atomic(e, Error::MessageSize, |e| e.send(1, dest, &three));
        let mut reserved = one;
        reserved.reserved = 1;
        assert_atomic(e, Error::Invalid, |e| e.send(1, dest, &reserved));
        // Head-of-queue progress after the refusals, with the table full.
        for tag in [7, 8] {
            let mut m = Message::new();
            m.tag = tag;
            m.len = 1;
            m.data[0] = tag as u8;
            e.send(1, dest, &m).unwrap();
        }
        for tag in [7, 8] {
            let m = e.receive(2, root).unwrap();
            assert_eq!((m.sender_pid, m.tag, m.cap_count), (1, tag, 0));
        }
        assert_atomic(e, Error::Again, |e| e.receive(2, root));
        // An ordinary endpoint in the same engine still transfers, with the
        // restricted rights and the existing error order.
        let ordinary = e.create_endpoint(3).unwrap();
        let to3 = e.bootstrap_delegate(3, ordinary, 1, SEND).unwrap();
        assert_atomic(e, Error::BadHandle, |e| e.send(1, to3, &foreign));
        e.send(1, to3, &one).unwrap();
        let got = e.receive(3, ordinary).unwrap();
        assert_eq!(got.cap_count, 1);
        assert_eq!(got.caps[0].rights, SEND);
        assert!(e.check_endpoint(3, got.caps[0].handle, SEND).is_ok());
    });
}

// The property belongs to one object lifetime: a reused object index is an
// ordinary endpoint again, and the old handle is refused by generation.
#[test]
fn h03_capless_property_dies_with_the_endpoint_object() {
    run(|e| {
        setup(e, 2);
        let root = e.create_capless_endpoint(2).unwrap();
        let old = e.bootstrap_delegate(2, root, 1, SEND).unwrap();
        let index = e.endpoint_object(2, root).unwrap();
        let digest = e.state_digest();
        e.close(1, old).unwrap();
        e.close(2, root).unwrap();
        let fresh = e.create_endpoint(2).unwrap();
        assert_eq!(e.endpoint_object(2, fresh).unwrap(), index);
        assert_ne!(e.state_digest(), digest);
        let send = e.bootstrap_delegate(2, fresh, 1, SEND).unwrap();
        let a = e.create_endpoint(1).unwrap();
        assert_atomic(e, Error::BadHandle, |e| e.send(1, old, &Message::new()));
        e.send(1, send, &cap_message(a, SEND)).unwrap();
        assert_eq!(e.receive(2, fresh).unwrap().cap_count, 1);
    });
}

// The digest distinguishes a capless endpoint from an ordinary one that is
// otherwise identical, so a snapshot comparison cannot miss the property.
#[test]
fn h03_capless_flag_is_part_of_the_state_digest() {
    run(|e| {
        setup(e, 2);
        let mut plain = e.clone();
        e.create_capless_endpoint(2).unwrap();
        plain.create_endpoint(2).unwrap();
        assert_ne!(*e, plain);
        assert_ne!(e.state_digest(), plain.state_digest());
        assert_eq!(e.state_digest(), e.state_digest_reference());
        assert_eq!(e.diagnostic_zero_digest(), e.state_digest_reference());
    });
}

#[test]
fn right_holders_and_live_sessions_are_read_only_audits() {
    run(|e| {
        let (issue, _observe, _key) = session_fixture(e);
        let mut pids = [0; MAX_PROCESSES];
        let digest = e.state_digest();
        assert_eq!(e.right_holders(SESSION_ISSUE, &mut pids), (1, 1));
        assert_eq!(pids[0], 1);
        assert_eq!(e.right_holders(SESSION_OBSERVE, &mut pids), (1, 1));
        assert_eq!(pids[0], 2);
        assert_eq!(e.live_sessions(), 1);
        assert_eq!(e.state_digest(), digest, "the audits change no state");
        // A closed handle leaves neither a holder nor a live node.
        e.close(1, issue).unwrap();
        assert_eq!(e.right_holders(SESSION_ISSUE, &mut pids), (0, 0));
        // The issuer's exit retires its session; it stays live while the
        // bound process 3 runs and is free once that one ends.
        e.exit(1).unwrap();
        assert_eq!(e.live_sessions(), 1);
        e.exit(3).unwrap();
        assert_eq!(e.live_sessions(), 0);
        e.exit(2).unwrap();
        assert_eq!(e.right_holders(SESSION_OBSERVE, &mut pids), (0, 0));
        // A node referenced only by a queued message counts without a holder.
        e.register(5).unwrap();
        let root = e.create_endpoint(5).unwrap();
        let send = e.bootstrap_delegate(5, root, 4, SEND | TRANSFER).unwrap();
        e.send(4, send, &cap_message(send, SEND)).unwrap();
        assert_eq!(e.right_holders(SEND, &mut pids), (2, 3));
        // Process-table order, not PID order.
        pids[..2].sort_unstable();
        assert_eq!(pids[..2], [4, 5]);
    });
}

// U04 S3 (ADR-U04-ASSIST-RIGHTS-20261209 with the owner amendment of
// 16 December 2026): the full rights chain, from grant to use to revocation.
#[test]
fn assist_grant_is_session_bound_one_per_session_and_typed() {
    run(|e| {
        let (issue, _observe, key) = session_fixture(e);
        assert_atomic(e, Error::Type, |e| e.create_assist(4, ASSIST_READ));
        for right in [AUDIO, ASSIST_RIGHTS, SESSION_OBSERVE, 0] {
            assert_atomic(e, Error::Invalid, |e| e.create_assist(3, right));
        }
        let read = e.create_assist(3, ASSIST_READ).unwrap();
        let act = e.create_assist(3, ASSIST_ACT).unwrap();
        e.register_in_session(5, 1, issue, key).unwrap();
        assert_atomic(e, Error::Access, |e| e.create_assist(5, ASSIST_READ));
        assert_atomic(e, Error::Access, |e| e.create_assist(5, ASSIST_ACT));
        assert!(e.check_assist_read(3, read).is_ok());
        assert!(e.check_assist_act(3, act).is_ok());
        assert_atomic(e, Error::Type, |e| e.check_assist_act(3, read));
        assert_atomic(e, Error::Type, |e| e.check_assist_read(3, act));
        assert_atomic(e, Error::Type, |e| e.check_audio(3, read));
        assert_atomic(e, Error::Type, |e| e.check_power(3, act));
        assert_eq!(e.stats().assist_read_objects, 1);
        assert_eq!(e.stats().assist_act_objects, 1);
        assert_eq!(e.process_usage(3).unwrap().assist_read_objects, 1);
        assert_eq!(e.process_usage(3).unwrap().assist_act_objects, 1);
        assert!(e.check_invariants());
    });
}

// Review findings F1, F2 and F5: one broker holds both kinds, a retiring
// session gets no new object, and the limit is per session, not global.
#[test]
fn assist_grant_has_one_holder_per_session_and_none_while_retiring() {
    run(|e| {
        let (issue, _observe, key) = session_fixture(e);
        e.create_assist(3, ASSIST_READ).unwrap();
        e.register_in_session(5, 1, issue, key).unwrap();
        assert_atomic(e, Error::Access, |e| e.create_assist(5, ASSIST_ACT));
        // Close then re-create: a new generation for the same holder.
        let act = e.create_assist(3, ASSIST_ACT).unwrap();
        e.close(3, act).unwrap();
        e.maintain();
        let again = e.create_assist(3, ASSIST_ACT).unwrap();
        assert!(e.check_assist_act(3, again).is_ok());
        // A second session gets its own pair.
        e.session_set_state(1, issue, key, SESSION_LOCKED).unwrap();
        let other = e.session_open(1, issue, 8).unwrap();
        e.register_in_session(6, 1, issue, other).unwrap();
        e.create_assist(6, ASSIST_READ).unwrap();
        e.create_assist(6, ASSIST_ACT).unwrap();
        // A retiring session cannot gain authority.
        e.register_in_session(7, 1, issue, other).unwrap();
        e.session_retire(1, issue, other).unwrap();
        assert_atomic(e, Error::Revoked, |e| e.create_assist(7, ASSIST_READ));
        assert!(e.check_invariants());
    });
}

#[test]
fn invariants_refuse_an_assist_object_outside_the_grant_rules() {
    // Each broken state bypasses create_assist; check_invariants must see it.
    // `run` asserts the invariants afterwards, so these use a bare thread.
    fn broken(f: impl FnOnce(&mut Engine) + Send + 'static) {
        thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(move || f(&mut Engine::new()))
            .unwrap()
            .join()
            .unwrap();
    }
    broken(|e| {
        let (_issue, _observe, _key) = session_fixture(e);
        e.register(5).unwrap();
        // Each case holds the invariants until its one bypassing step.
        assert!(e.check_invariants());
        e.create_console_source(5, ASSIST_READ).unwrap();
        assert!(!e.check_invariants(), "unbound holder");
    });
    broken(|e| {
        let (issue, _observe, key) = session_fixture(e);
        e.register_in_session(5, 1, issue, key).unwrap();
        e.create_console_source(3, ASSIST_READ).unwrap();
        assert!(e.check_invariants());
        e.create_console_source(5, ASSIST_READ).unwrap();
        assert!(!e.check_invariants(), "two READ objects in one session");
    });
    broken(|e| {
        let (issue, _observe, key) = session_fixture(e);
        e.register_in_session(5, 1, issue, key).unwrap();
        e.create_console_source(3, ASSIST_READ).unwrap();
        assert!(e.check_invariants());
        e.create_console_source(5, ASSIST_ACT).unwrap();
        assert!(!e.check_invariants(), "READ and ACT split across holders");
    });
    run(|e| {
        let (issue, _observe, key) = session_fixture(e);
        e.create_assist(3, ASSIST_READ).unwrap();
        e.create_assist(3, ASSIST_ACT).unwrap();
        e.register_in_session(5, 1, issue, key).unwrap();
        assert!(e.check_invariants(), "one holder of both kinds");
        e.session_retire(1, issue, key).unwrap();
        assert!(e.check_invariants(), "a retiring session before reap");
    });
}

#[test]
fn assist_of_discloses_only_the_assist_mask_and_session_record() {
    run(|e| {
        let (issue, observe, key) = session_fixture(e);
        let root = e.create_endpoint(2).unwrap();
        e.bootstrap_delegate(2, root, 3, SEND).unwrap();
        e.create_assist(3, ASSIST_READ).unwrap();
        let (mask, record) = e.assist_of(2, observe, 3).unwrap();
        assert_eq!(mask, ASSIST_READ, "SEND on the endpoint is never disclosed");
        assert_eq!(record, e.session_of(2, observe, 3).unwrap());
        assert_eq!(record.key, key);
        e.create_assist(3, ASSIST_ACT).unwrap();
        assert_eq!(e.assist_of(2, observe, 3).unwrap().0, ASSIST_RIGHTS);
        e.register_in_session(5, 1, issue, key).unwrap();
        assert_eq!(e.assist_of(2, observe, 5).unwrap().0, 0);
        // Refusals are exactly those of session_of.
        for (pid, handle, target) in [
            (2, observe, 4),
            (2, observe, 99),
            (3, observe, 3),
            (1, issue, 3),
        ] {
            assert_eq!(
                e.assist_of(pid, handle, target).err(),
                e.session_of(pid, handle, target).err()
            );
            assert!(e.assist_of(pid, handle, target).is_err());
        }
    });
}

#[test]
fn assist_rights_cannot_derive_delegate_transfer_or_revoke() {
    run(|e| {
        let (_issue, _observe, _key) = session_fixture(e);
        let root = e.create_endpoint(2).unwrap();
        let send = e.bootstrap_delegate(2, root, 3, SEND).unwrap();
        for right in [ASSIST_READ, ASSIST_ACT] {
            let assist = e.create_assist(3, right).unwrap();
            for rights in [
                right,
                right | DERIVE,
                right | TRANSFER,
                ASSIST_RIGHTS,
                ALL_RIGHTS,
            ] {
                assert_atomic(e, Error::Invalid, |e| e.derive(3, assist, rights));
                assert_atomic(e, Error::Invalid, |e| {
                    e.bootstrap_delegate(3, assist, 4, rights)
                });
                assert_atomic(e, Error::Invalid, |e| e.check_delegation(3, assist, rights));
                assert_atomic(e, Error::Invalid, |e| {
                    e.send(3, send, &cap_message(assist, rights))
                });
            }
            assert_atomic(e, Error::Invalid, |e| e.revoke(3, assist));
        }
    });
}

#[test]
fn an_exited_brokers_assist_object_is_reclaimed_before_a_restart() {
    run(|e| {
        let (issue, _observe, key) = session_fixture(e);
        let read = e.create_assist(3, ASSIST_READ).unwrap();
        let act = e.create_assist(3, ASSIST_ACT).unwrap();
        // The broker exits while its session stays active: its objects lose
        // their last node and are reclaimed, not left live and closed.
        e.exit(3).unwrap();
        assert_eq!(e.stats().assist_read_objects, 0);
        assert_eq!(e.stats().assist_act_objects, 0);
        assert!(e.check_invariants());
        // A restarted broker in the same session gets a fresh pair; the old
        // handles name nothing.
        e.register_in_session(5, 1, issue, key).unwrap();
        let fresh = e.create_assist(5, ASSIST_READ).unwrap();
        e.create_assist(5, ASSIST_ACT).unwrap();
        assert_eq!(e.stats().assist_read_objects, 1);
        assert_eq!(e.stats().assist_act_objects, 1);
        assert!(e.check_assist_read(5, fresh).is_ok());
        assert_atomic(e, Error::BadHandle, |e| e.check_assist_read(3, read));
        assert_atomic(e, Error::BadHandle, |e| e.check_assist_act(3, act));
        // Still one holder per session.
        e.register_in_session(6, 1, issue, key).unwrap();
        assert_eq!(e.create_assist(6, ASSIST_READ).err(), Some(Error::Access));
    });
}

#[test]
fn assist_use_follows_lock_unlock_retire_and_exit() {
    run(|e| {
        let (issue, observe, key) = session_fixture(e);
        let read = e.create_assist(3, ASSIST_READ).unwrap();
        let (_, before) = e.assist_of(2, observe, 3).unwrap();
        assert_eq!(before.state, SESSION_ACTIVE);
        // LOCK is visible on every use; UNLOCK starts a new epoch, so a
        // subscription taken before the lock is stale (N-A8a, N-A15).
        e.session_set_state(1, issue, key, SESSION_LOCKED).unwrap();
        let (mask, locked) = e.assist_of(2, observe, 3).unwrap();
        assert_eq!((mask, locked.state), (ASSIST_READ, SESSION_LOCKED));
        // The handle check ignores session state by design; only assist_of
        // carries it (F3).
        assert!(e.check_assist_read(3, read).is_ok());
        e.session_set_state(1, issue, key, SESSION_ACTIVE).unwrap();
        let (_, after) = e.assist_of(2, observe, 3).unwrap();
        assert_eq!(after.state, SESSION_ACTIVE);
        assert_ne!(after.unlock_epoch, before.unlock_epoch);
        // Retire: the binding no longer names a live session.
        e.session_retire(1, issue, key).unwrap();
        assert_eq!(
            e.assist_of(2, observe, 3).err(),
            e.session_of(2, observe, 3).err()
        );
        assert!(e.assist_of(2, observe, 3).is_err());
        // Exit ends the object; its handle is never restored.
        e.exit(3).unwrap();
        assert_atomic(e, Error::BadHandle, |e| e.check_assist_read(3, read));
        assert_eq!(e.stats().assist_read_objects, 0);
        assert!(e.check_invariants());
    });
}
