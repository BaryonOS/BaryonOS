//! Host shell around the verbatim kernel module, not a second implementation.
#![allow(dead_code)]
mod m2 {
    pub mod m3 {
        use capability_core::{Engine, Error, RECV, SEND};
        use std::{cell::RefCell, ptr};
        #[derive(Clone, Copy)]
        enum Status {
            Dead,
            Ready,
            Dying,
        }
        struct Process {
            pid: u64,
            status: Status,
            paging: Option<()>,
            words: RefCell<[u64; 128]>,
        }
        struct Auth(u64);
        impl Auth {
            fn epoch(&self) -> u64 {
                self.0
            }
        }
        struct State {
            processes: [Process; 7],
            auth: Auth,
            unlocked: bool,
        }
        impl State {
            fn new() -> Self {
                Self {
                    processes: std::array::from_fn(|i| Process {
                        pid: i as u64 + 1,
                        status: Status::Ready,
                        paging: Some(()),
                        words: RefCell::new([0; 128]),
                    }),
                    auth: Auth(1),
                    unlocked: true,
                }
            }
        }
        mod m4 {
            use super::*;
            static mut ENGINE: Engine = Engine::new();
            pub(super) fn engine() -> &'static mut Engine {
                // SAFETY: exactly one serial host test, no overlapping engine borrows.
                unsafe { &mut *ptr::addr_of_mut!(ENGINE) }
            }
        }
        mod session {
            use super::*;
            pub(super) fn issuer_slot(s: &State, slot: usize) -> bool {
                slot == 0
                    && s.processes[0].pid == 1
                    && !matches!(s.processes[0].status, Status::Dead)
            }
        }
        mod window_session {
            use super::*;
            const INIT: usize = 0;
            const KEY: usize = 1;
            const COMP: usize = 4;
            const AUTH_SLOT: usize = 5;
            mod settings {
                pub(super) const SLOT: usize = 6;
            }
            fn put(s: &State, slot: usize, at: u64, value: u64) {
                s.processes[slot].words.borrow_mut()[at as usize / 8] = value;
            }
            fn word(s: &State, slot: usize, at: u64) -> u64 {
                s.processes[slot].words.borrow()[at as usize / 8]
            }
            mod sign_in {
                use super::*;
                pub(super) fn signed_in(s: &State) -> bool {
                    s.unlocked
                }
            }
            mod preferences {
                // ACTUAL_KERNEL_MODULE
                #[cfg(test)]
                mod tests {
                    use super::*;

                    fn denied_cap_packet(
                        sender: u64,
                        send: u64,
                        packet: &capability_core::Message,
                    ) {
                        let engine = m4::engine();
                        let stats = engine.stats();
                        let mut before = capability_core::AuthoritySnapshot::new();
                        engine.snapshot_into(&mut before);
                        assert_eq!(engine.send(sender, send, packet), Err(Error::Access));
                        assert!(
                            before.matches(engine),
                            "refusal changed authority or queue bytes"
                        );
                        assert_eq!(engine.stats(), stats);
                        assert!(engine.check_invariants());
                    }

                    fn capless_pair_contract(pair: Pair) {
                        use capability_core::{
                            Cap, Message, DERIVE, MAX_PROCESSES, QUEUE_CAPACITY, TRANSFER,
                        };

                        // Only the two sole receives and two sends survive root closure.
                        assert_eq!(m4::engine().stats().handles, 5); // plus the session issuer
                        for pid in [pair.identity.comp, pair.identity.store] {
                            assert_eq!(m4::engine().process_usage(pid).unwrap().handles, 2);
                        }
                        for right in [RECV, SEND] {
                            // Closed roots remain as ancestry nodes, never held aliases.
                            assert_eq!(
                                m4::engine().right_holders(right, &mut [0; MAX_PROCESSES]),
                                (2, 4)
                            );
                        }
                        for (index, (pid, handle)) in pair.held.into_iter().enumerate() {
                            let right = if index < 2 { RECV } else { SEND };
                            assert_eq!(m4::engine().check_endpoint(pid, handle, right), Ok(()));
                            for denied in [RECV | SEND, DERIVE, TRANSFER] {
                                assert_eq!(
                                    m4::engine().check_endpoint(pid, handle, denied),
                                    Err(Error::Access)
                                );
                            }
                            assert_eq!(m4::engine().derive(pid, handle, right), Err(Error::Access));
                            assert_eq!(
                                m4::engine().bootstrap_delegate(pid, handle, 1, right),
                                Err(Error::Access)
                            );
                        }
                        for direction in 0..2 {
                            let (receiver, receive) = pair.held[direction];
                            let (sender, send) = pair.held[direction + 2];
                            let caps = [
                                m4::engine().create_endpoint(sender).unwrap(),
                                m4::engine().create_endpoint(sender).unwrap(),
                            ];
                            for full_table in [false, true] {
                                for full_queue in [false, true] {
                                    let mut filler = Vec::new();
                                    if full_table {
                                        let root = m4::engine().create_endpoint(receiver).unwrap();
                                        filler.push(root);
                                        while m4::engine().available_slots(receiver) != 0 {
                                            filler.push(
                                                m4::engine().derive(receiver, root, SEND).unwrap(),
                                            );
                                        }
                                        assert_eq!(m4::engine().available_slots(receiver), 0);
                                    }
                                    let mut plain = Message::new();
                                    plain.len = 1;
                                    plain.data[0] = 42;
                                    plain.tag = 11;
                                    if full_queue {
                                        for _ in 0..QUEUE_CAPACITY {
                                            m4::engine().send(sender, send, &plain).unwrap();
                                        }
                                        assert_eq!(
                                            m4::engine().stats().queued_messages,
                                            QUEUE_CAPACITY
                                        );
                                        assert_eq!(
                                            m4::engine().send(sender, send, &plain),
                                            Err(Error::Again)
                                        );
                                    } else {
                                        assert_eq!(
                                            m4::engine().receive(receiver, receive),
                                            Err(Error::Again)
                                        );
                                        assert_eq!(m4::engine().stats().queued_messages, 0);
                                    }
                                    for count in 1..=2 {
                                        let mut packet = plain;
                                        packet.cap_count = count;
                                        for (to, handle) in
                                            packet.caps.iter_mut().zip(caps).take(count as usize)
                                        {
                                            *to = Cap {
                                                handle,
                                                rights: SEND,
                                            };
                                        }
                                        // Complete valid attachments: refusal must be capless Access,
                                        // not malformed data, table Quota, or queue Again.
                                        packet.validate_send().unwrap();
                                        denied_cap_packet(sender, send, &packet);
                                        for handle in caps {
                                            assert_eq!(
                                                m4::engine().check_endpoint(
                                                    sender,
                                                    handle,
                                                    SEND | TRANSFER
                                                ),
                                                Ok(())
                                            );
                                        }
                                    }
                                    if !full_queue {
                                        assert_eq!(
                                            m4::engine().receive(receiver, receive),
                                            Err(Error::Again)
                                        );
                                        assert_eq!(m4::engine().stats().queued_messages, 0);
                                    }
                                    // Free capacity, then prove a newly sent cap-free frame flows.
                                    if full_table {
                                        m4::engine()
                                            .close(receiver, filler.pop().unwrap())
                                            .unwrap();
                                        assert_eq!(m4::engine().available_slots(receiver), 1);
                                    }
                                    let mut expected = plain;
                                    expected.sender_pid = sender;
                                    if full_queue {
                                        assert_eq!(
                                            m4::engine().receive(receiver, receive),
                                            Ok(expected)
                                        );
                                    }
                                    let mut control = plain;
                                    control.tag = 12;
                                    m4::engine().send(sender, send, &control).unwrap();
                                    if full_queue {
                                        for _ in 1..QUEUE_CAPACITY {
                                            assert_eq!(
                                                m4::engine().receive(receiver, receive),
                                                Ok(expected)
                                            );
                                        }
                                    }
                                    control.sender_pid = sender;
                                    assert_eq!(
                                        m4::engine().receive(receiver, receive),
                                        Ok(control)
                                    );
                                    assert_eq!(
                                        m4::engine().receive(receiver, receive),
                                        Err(Error::Again)
                                    );
                                    assert_eq!(m4::engine().stats().queued_messages, 0);
                                    for handle in filler.into_iter().rev() {
                                        m4::engine().close(receiver, handle).unwrap();
                                    }
                                    assert!(m4::engine().check_invariants());
                                }
                            }
                            for handle in caps {
                                m4::engine().close(sender, handle).unwrap();
                            }
                        }
                    }

                    #[test]
                    fn actual_module_real_engine_negative_lifecycle() {
                        let mut s = State::new();
                        for pid in 1..=7 {
                            m4::engine().register(pid).unwrap();
                        }
                        let issue = m4::engine().create_session_issue(1).unwrap();
                        issuer(1, issue);
                        let key = m4::engine().session_open(1, issue, 17).unwrap();
                        put(&s, INIT, 808, u64::MAX);
                        put(&s, COMP, SCREEN, 0xfeed);
                        opened(&s, COMP, key);
                        assert_eq!(private().sequence, 0, "wrong caller");
                        opened(&s, INIT, key);
                        assert_eq!(word(&s, COMP, SCREEN), 0xfeed, "bootstrap not copied");
                        assert_eq!(word(&s, settings::SLOT, STORE), 0);
                        put(&s, COMP, 472, 1);
                        poll(&s);
                        let pair = private().pair.unwrap();
                        assert_eq!(private().sequence, 2);
                        assert_eq!(word(&s, COMP, SCREEN + 32), 17);
                        assert_eq!(word(&s, settings::SLOT, STORE + 32), 17);
                        assert_eq!(
                            word(&s, COMP, SCREEN + 48),
                            0,
                            "initial zero epochs allowed"
                        );
                        assert_eq!(
                            m4::engine().right_holders(
                                capability_core::SESSION_OBSERVE,
                                &mut [0; capability_core::MAX_PROCESSES]
                            ),
                            (0, 0)
                        );
                        capless_pair_contract(pair);
                        let mut message = capability_core::Message::new();
                        message.len = 1;
                        message.data[0] = 42;
                        m4::engine()
                            .send(pair.held[2].0, pair.held[2].1, &message)
                            .unwrap();
                        m4::engine()
                            .send(pair.held[3].0, pair.held[3].1, &message)
                            .unwrap();
                        // Writable metadata cannot drive the private sequence.
                        put(&s, COMP, SCREEN, u64::MAX);
                        put(&s, settings::SLOT, STORE, u64::MAX);
                        locked(&s);
                        assert_eq!(private().sequence, 4);
                        assert_eq!(word(&s, COMP, SCREEN + 8), 0);
                        assert_eq!(word(&s, settings::SLOT, STORE + 8), 0);
                        for (pid, handle) in pair.held[..2].iter().copied() {
                            assert!(
                                m4::engine().receive(pid, handle).is_err(),
                                "queued frame must be purged"
                            );
                        }
                        assert!(m4::engine()
                            .send(pair.held[2].0, pair.held[2].1, &message)
                            .is_err());
                        poll(&s);
                        assert!(private().pair.is_none(), "lock cannot auto re-admit");
                        // Real LOCK ends KEY. AUTH's later successful sign-in does
                        // not restart it; only its own fresh session can re-admit.
                        leaving(&s, KEY);
                        m4::engine().exit(s.processes[KEY].pid).unwrap();
                        s.processes[KEY].status = Status::Dead;
                        s.processes[KEY].paging = None;
                        s.auth.0 += 1;
                        epoch(&s);
                        s.unlocked = false;
                        opened(&s, INIT, key);
                        assert!(
                            private().pair.is_none(),
                            "active Engine key alone is not sign-in"
                        );
                        s.unlocked = true;
                        m4::engine()
                            .session_set_state(1, issue, key, capability_core::SESSION_LOCKED)
                            .unwrap();
                        opened(&s, INIT, key);
                        assert!(private().pair.is_none(), "locked session cannot re-admit");
                        m4::engine().session_retire(1, issue, key).unwrap();
                        opened(&s, INIT, key);
                        assert!(private().pair.is_none(), "retired session cannot re-admit");
                        let key = m4::engine().session_open(1, issue, 17).unwrap();
                        opened(&s, INIT, key);
                        let fresh = private().pair.unwrap();
                        assert_eq!(private().sequence, 6);
                        assert_eq!(fresh.identity.principal.auth_epoch, s.auth.epoch());
                        assert_eq!(fresh.identity.principal.record.key, key);
                        assert!(m4::engine()
                            .receive(fresh.held[0].0, fresh.held[0].1)
                            .is_err());
                        // A received COMMIT is out of the queue; its old reply still cannot deliver.
                        m4::engine()
                            .send(fresh.held[2].0, fresh.held[2].1, &message)
                            .unwrap();
                        m4::engine()
                            .receive(fresh.held[0].0, fresh.held[0].1)
                            .unwrap();
                        locked(&s);
                        assert!(m4::engine()
                            .send(fresh.held[3].0, fresh.held[3].1, &message)
                            .is_err());
                        opened(&s, INIT, key);
                        let before = private().pair.unwrap();
                        leaving(&s, settings::SLOT);
                        m4::engine().exit(7).unwrap();
                        m4::engine().register(17).unwrap();
                        s.processes[settings::SLOT].pid = 17;
                        s.processes[settings::SLOT].words = RefCell::new([0; 128]);
                        poll(&s);
                        assert!(before.identity != private().pair.unwrap().identity);
                        assert_eq!(word(&s, COMP, SCREEN + 8), 17);
                        s.auth.0 += 1;
                        epoch(&s);
                        assert!(private().pair.is_none());
                        poll(&s);
                        assert!(private().pair.is_none());
                        opened(&s, INIT, key);
                        leaving(&s, AUTH_SLOT);
                        assert!(private().principal.is_none());
                        opened(&s, INIT, key);
                        assert!(
                            m4::engine().create_session_issue(3).is_err(),
                            "one manifest issuer"
                        );
                        let switched = m4::engine().session_open(1, issue, 71).unwrap();
                        poll(&s);
                        assert!(private().pair.is_none(), "switch invalidates old record");
                        put(&s, INIT, 808, u64::MAX);
                        opened(&s, COMP, switched);
                        assert!(private().principal.is_none());
                        opened(&s, INIT, u64::MAX);
                        assert!(
                            private().principal.is_none(),
                            "writable issuer/forged key is not authority"
                        );
                        m4::engine()
                            .session_set_state(1, issue, key, capability_core::SESSION_ACTIVE)
                            .unwrap();
                        opened(&s, INIT, key);
                        m4::engine()
                            .session_set_state(1, issue, key, capability_core::SESSION_LOCKED)
                            .unwrap();
                        poll(&s);
                        assert!(private().principal.is_none());
                        m4::engine().session_retire(1, issue, key).unwrap();
                        let newer = m4::engine().session_open(1, issue, 26).unwrap();
                        assert_ne!(key, newer);
                        opened(&s, INIT, key);
                        assert!(private().pair.is_none());
                        opened(&s, INIT, newer);
                        assert_eq!(word(&s, COMP, SCREEN + 32), 26);
                        locked(&s);
                        // The first channel can allocate, but the second endpoint cannot.
                        let mut filler = Vec::new();
                        for _ in 0..capability_core::MAX_ENDPOINTS {
                            match m4::engine().create_endpoint(5) {
                                Ok(handle) => filler.push(handle),
                                Err(_) => break,
                            }
                        }
                        assert!(!filler.is_empty());
                        assert!(m4::engine().create_endpoint(5).is_err());
                        // Other owners still have room: exercise failure after the
                        // first complete channel, not an already-full global pool.
                        let (receive, send) = channel(m4::engine(), 17, 5).unwrap();
                        m4::engine().close(17, receive).unwrap();
                        m4::engine().close(5, send).unwrap();
                        let usage = m4::engine().process_usage(5).unwrap();
                        opened(&s, INIT, newer);
                        assert!(private().pair.is_none());
                        assert_eq!(
                            m4::engine().process_usage(5).unwrap(),
                            usage,
                            "partial allocation leaked"
                        );
                        for handle in filler {
                            m4::engine().close(5, handle).unwrap();
                        }
                        poll(&s);
                        assert!(
                            private().pair.is_none(),
                            "same failed setup stays unavailable"
                        );
                        opened(&s, INIT, newer);
                        assert!(private().pair.is_some());
                        locked(&s);
                        let mut p = private();
                        p.sequence = u64::MAX - 5;
                        save(p);
                        opened(&s, INIT, newer);
                        assert_eq!(private().sequence, u64::MAX - 3);
                        locked(&s);
                        assert_eq!(private().sequence, u64::MAX - 1);
                        opened(&s, INIT, newer);
                        assert!(private().pair.is_none());
                        assert_eq!(word(&s, COMP, SCREEN), u64::MAX - 1);
                        assert_eq!(word(&s, COMP, SCREEN + 8), 0);
                        assert!(m4::engine().check_invariants());
                    }
                }
            }
        }
    }
}
