use nieuw_os_sdk_runtime::{
    preferences::*, Capability, Error as IpcError, Handle, Outgoing, Received, Rights, MESSAGE_SIZE,
};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
fn handle(n: u64) -> Handle {
    Handle::from_raw((1 << 32) | n).unwrap()
}
fn binding() -> Binding {
    Binding {
        sequence: 2,
        peer_pid: 7,
        send: nieuw_os_sdk_runtime::SendEndpoint::from_handle(handle(1)),
        receive: nieuw_os_sdk_runtime::ReceiveEndpoint::from_handle(handle(2)),
        user: 1,
        key: (1 << 32) | 1,
        packed: 0,
        auth_epoch: 1,
    }
}
fn incoming(frame: Frame<'_>) -> [u8; MESSAGE_SIZE] {
    let mut raw = *Outgoing::new(TAG, &frame.encode().unwrap())
        .unwrap()
        .as_bytes();
    raw[..8].copy_from_slice(&7u64.to_le_bytes());
    raw
}
struct State {
    binding: Option<Binding>,
    now: u64,
    requests: Vec<[u8; SIZE]>,
    replies: VecDeque<[u8; MESSAGE_SIZE]>,
    value: Vec<u8>,
    stage: Vec<u8>,
    revision: u64,
    mutations: usize,
    hold: bool,
    change_on_receive: bool,
    expire_on_receive: bool,
    error_after_commit: bool,
    closed: Vec<Handle>,
    again: bool,
}
#[derive(Clone)]
struct Mock(Rc<RefCell<State>>);
impl nieuw_os_sdk_runtime::Transport for Mock {
    fn send(
        &mut self,
        _: nieuw_os_sdk_runtime::SendEndpoint,
        message: &Outgoing,
    ) -> Result<(), IpcError> {
        let mut s = self.0.borrow_mut();
        if s.again {
            return Err(IpcError::Kernel(-8));
        }
        let raw: [u8; SIZE] = message.as_bytes()[64..64 + SIZE].try_into().unwrap();
        let f = Frame::decode(&raw).unwrap();
        s.requests.push(raw);
        let mut r = Frame {
            status: STAGED,
            revision: 0,
            data: &[],
            ..f
        };
        let data = if f.op == READ {
            r.status = OK;
            r.total = s.value.len() as u64;
            r.revision = s.revision;
            let end = (f.offset as usize + DATA).min(s.value.len());
            s.value[f.offset as usize..end].to_vec()
        } else {
            match f.op {
                BEGIN => s.stage.clear(),
                PART => s.stage.extend_from_slice(f.data),
                COMMIT => {
                    s.mutations += 1;
                    assert_eq!(f.expected, s.revision);
                    assert_eq!(s.stage.len(), f.total as usize);
                    s.value = s.stage.clone();
                    s.revision += 1;
                    r.status = OK;
                    r.revision = s.revision;
                }
                _ => panic!(),
            };
            vec![]
        };
        r.data = &data;
        let reply = incoming(r);
        s.replies.push_back(reply);
        if f.op == COMMIT && s.error_after_commit {
            return Err(IpcError::Kernel(-1));
        }
        Ok(())
    }
    fn receive(&mut self, _: nieuw_os_sdk_runtime::ReceiveEndpoint) -> Result<Received, IpcError> {
        let mut s = self.0.borrow_mut();
        if s.hold {
            return Err(IpcError::Kernel(-8));
        }
        let raw = s.replies.pop_front().ok_or(IpcError::Kernel(-8))?;
        if s.change_on_receive {
            s.binding = None;
        }
        if s.expire_on_receive {
            s.now = ticks();
        }
        Received::from_bytes(raw, SIZE as u64)
    }
    fn yield_now(&mut self) -> Result<(), IpcError> {
        Ok(())
    }
    fn close(&mut self, h: Handle) -> Result<(), IpcError> {
        self.0.borrow_mut().closed.push(h);
        Ok(())
    }
}
impl Transport for Mock {
    fn binding(&mut self) -> Option<Binding> {
        self.0.borrow().binding
    }
    fn now(&mut self) -> Result<u64, IpcError> {
        Ok(self.0.borrow().now)
    }
}
fn client(value: &[u8]) -> (Client<Mock>, Rc<RefCell<State>>) {
    let s = Rc::new(RefCell::new(State {
        binding: Some(binding()),
        now: 0,
        requests: vec![],
        replies: VecDeque::new(),
        value: value.to_vec(),
        stage: vec![],
        revision: if value.is_empty() { 0 } else { 3 },
        mutations: 0,
        hold: false,
        change_on_receive: false,
        expire_on_receive: false,
        error_after_commit: false,
        closed: vec![],
        again: false,
    }));
    (Client::new(Mock(s.clone())), s)
}
fn finish(c: &mut Client<Mock>) -> Poll {
    for _ in 0..30 {
        match c.poll().unwrap() {
            Poll::Pending => (),
            done => return done,
        }
    }
    panic!("operation stayed pending")
}
fn ticks() -> u64 {
    nieuw_os_sdk_runtime::SYSTEM_REPLY_TICKS
}

#[test]
fn codec_rejects_envelope_padding_bounds_and_unknown_fields() {
    let f = Frame {
        op: READ,
        status: OK,
        id: 1,
        epoch: 2,
        expected: 0,
        revision: 0,
        total: 0,
        offset: 0,
        data: &[],
    };
    let raw = f.encode().unwrap();
    assert_eq!(Frame::decode(&raw), Ok(f));
    for at in [0, 4, 6, 7, 16, 48, 56, 58, 63, 64, 255] {
        let mut bad = raw;
        bad[at] = 255;
        assert!(Frame::decode(&bad).is_err(), "offset {at}");
    }
    assert!(Frame::decode(&raw[..255]).is_err());
    let mut zero_id = raw;
    zero_id[8] = 0;
    assert!(Frame::decode(&zero_id).is_err());
    for bad in [
        Frame { total: 481, ..f },
        Frame { offset: 1, ..f },
        Frame {
            op: BEGIN,
            data: &[1],
            total: 1,
            ..f
        },
        Frame {
            op: COMMIT,
            total: 1,
            ..f
        },
        Frame { op: PART, ..f },
    ] {
        assert!(bad.encode().is_err());
    }
}
#[test]
fn binding_requires_whole_private_record_but_allows_zero_unlock_epochs() {
    let words = [
        2,
        7,
        handle(1).raw(),
        handle(2).raw(),
        1,
        (1 << 32) | 1,
        0,
        1,
    ];
    let read = |v: [u64; 8]| Binding::read_with(560, |at| v[((at - 560) / 8) as usize]);
    assert_eq!(read(words), Some(binding()));
    for at in [0, 1, 2, 3, 4, 5, 7] {
        let mut bad = words;
        bad[at] = 0;
        assert!(read(bad).is_none());
    }
    let mut bad = words;
    bad[0] = 3;
    assert!(read(bad).is_none());
    bad = words;
    bad[3] = bad[2];
    assert!(read(bad).is_none());
    let mut reads = 0;
    assert!(Binding::read_with(560, |at| {
        if at == 560 {
            reads += 1;
            if reads == 2 {
                return 4;
            }
        }
        words[((at - 560) / 8) as usize]
    })
    .is_none());
    for base in [1, 961, u64::MAX] {
        assert!(Binding::read_with(base, |_| panic!("out of page read")).is_none());
    }
}

#[test]
fn continuation_cannot_change_snapshot_revision_total_or_expected() {
    for at in [24, 32, 40] {
        let (mut c, s) = client(&[4; MAX_VALUE]);
        c.read().unwrap();
        for _ in 0..3 {
            c.poll().unwrap();
        }
        s.borrow_mut().replies[0][64 + at] ^= 1;
        assert_eq!(c.poll(), Err(Error::Invalid));
        let mut out = [9; MAX_VALUE];
        assert!(c.take_read(&mut out).is_err());
        assert_eq!(out, [0; MAX_VALUE]);
    }
}

#[test]
fn definitive_failure_is_not_an_empty_record_or_a_committed_save() {
    for status in [STALE, INVALID, UNAVAILABLE, UNKNOWN, FULL, BUSY] {
        let (mut c, s) = client(b"old");
        c.read().unwrap();
        c.poll().unwrap();
        let mut state = s.borrow_mut();
        let raw = state.replies.pop_front().unwrap();
        let f = Frame::decode(&raw[64..64 + SIZE]).unwrap();
        state.replies.push_back(incoming(Frame {
            status,
            data: &[],
            ..f
        }));
        drop(state);
        let expected = if status == UNKNOWN {
            Error::Unknown
        } else {
            Error::Reply(status)
        };
        assert_eq!(c.poll(), Err(expected));
        let mut out = [9; MAX_VALUE];
        assert!(c.take_read(&mut out).is_err());
        assert_eq!(out, [0; MAX_VALUE]);
    }
    let (mut c, s) = client(&[]);
    c.write(0, b"new").unwrap();
    c.poll().unwrap();
    s.borrow_mut().replies[0][64 + 32] = 1;
    assert_eq!(c.poll(), Err(Error::Invalid));
    assert_eq!(s.borrow().mutations, 0);
}
#[test]
fn fragmented_and_empty_values_read_and_write_once() {
    for size in [0, 1, 192, 193, 480] {
        let value = vec![42; size];
        let (mut c, s) = client(&value);
        c.read().unwrap();
        assert_eq!(
            finish(&mut c),
            Poll::Read {
                revision: if size == 0 { 0 } else { 3 },
                length: size
            }
        );
        let mut out = [9; MAX_VALUE];
        assert_eq!(c.take_read(&mut out).unwrap().1, size);
        assert_eq!(&out[..size], &value);
        let expected = s.borrow().revision;
        c.write(expected, &value).unwrap();
        assert!(matches!(finish(&mut c), Poll::Written { .. }));
        assert_eq!(s.borrow().mutations, 1);
        let ops: Vec<_> = s.borrow().requests.iter().map(|b| b[6]).collect();
        assert_eq!(ops.iter().filter(|o| **o == COMMIT).count(), 1);
    }
}
#[test]
fn request_ids_are_not_reused_by_new_clients_or_after_cancel() {
    let (mut a, sa) = client(&[]);
    a.read().unwrap();
    a.poll().unwrap();
    let first = Frame::decode(&sa.borrow().requests[0]).unwrap().id;
    a.cancel();
    a.read().unwrap();
    a.poll().unwrap();
    let second = Frame::decode(&sa.borrow().requests[1]).unwrap().id;
    let (mut b, sb) = client(&[]);
    b.read().unwrap();
    b.poll().unwrap();
    let third = Frame::decode(&sb.borrow().requests[0]).unwrap().id;
    assert!(first < second && second < third);
}
#[test]
fn foreign_and_mismatched_replies_never_become_values() {
    for at in [0, 8, 64 + 6, 64 + 8, 64 + 16, 64 + 24, 64 + 48, 64 + 58] {
        let (mut c, s) = client(b"secret");
        c.read().unwrap();
        c.poll().unwrap();
        s.borrow_mut().replies[0][at] = 255;
        assert_eq!(c.poll(), Err(Error::Invalid));
        let mut out = [9; MAX_VALUE];
        assert!(c.take_read(&mut out).is_err());
        assert!(out.iter().all(|b| *b == 0));
    }
}
#[test]
fn change_before_commit_admits_no_mutation_and_wipes_partial_read() {
    let (mut c, s) = client(&vec![4; 480]);
    c.read().unwrap();
    c.poll().unwrap();
    c.poll().unwrap();
    assert_eq!(s.borrow().requests.len(), 1);
    s.borrow_mut().binding = None;
    assert_eq!(c.poll(), Err(Error::Unavailable));
    let mut out = [9; MAX_VALUE];
    assert!(c.take_read(&mut out).is_err());
    assert_eq!(out, [0; MAX_VALUE]);
    let (mut c, s) = client(&[]);
    c.write(0, b"test").unwrap();
    for _ in 0..4 {
        c.poll().unwrap();
    }
    s.borrow_mut().binding = None;
    assert_eq!(c.poll(), Err(Error::Unavailable));
    assert_eq!(s.borrow().mutations, 0);
}
#[test]
fn lock_during_receive_purges_delivery_and_closes_unexpected_caps() {
    let (mut c, s) = client(b"secret");
    c.read().unwrap();
    c.poll().unwrap();
    s.borrow_mut().change_on_receive = true;
    assert_eq!(c.poll(), Err(Error::Unavailable));
    let mut out = [9; MAX_VALUE];
    assert!(c.take_read(&mut out).is_err());
    assert_eq!(out, [0; MAX_VALUE]);
    let (mut c, s) = client(b"secret");
    c.read().unwrap();
    c.poll().unwrap();
    let original = s.borrow_mut().replies.pop_front().unwrap();
    let mut outgoing = Outgoing::new(TAG, &original[64..64 + SIZE]).unwrap();
    outgoing
        .push_cap(Capability {
            handle: handle(5),
            rights: Rights::SEND,
        })
        .unwrap();
    let mut raw = *outgoing.as_bytes();
    raw[..8].copy_from_slice(&7u64.to_le_bytes());
    s.borrow_mut().replies.push_back(raw);
    assert_eq!(c.poll(), Err(Error::Invalid));
    assert_eq!(s.borrow().closed, vec![handle(5)]);
}
#[test]
fn queued_read_and_completed_value_cannot_cross_new_binding() {
    let (mut c, s) = client(b"old");
    c.read().unwrap();
    c.poll().unwrap();
    s.borrow_mut().binding.as_mut().unwrap().sequence = 4;
    assert_eq!(c.poll(), Err(Error::Unavailable));
    let (mut c, s) = client(b"old");
    c.read().unwrap();
    finish(&mut c);
    s.borrow_mut().binding.as_mut().unwrap().user = 2;
    let mut out = [9; MAX_VALUE];
    assert_eq!(c.take_read(&mut out), Err(Error::Unavailable));
    assert_eq!(out, [0; MAX_VALUE]);
}
#[test]
fn lost_commit_is_unknown_never_resent_and_late_reply_is_ignored_by_read() {
    let (mut c, s) = client(&[]);
    c.write(0, b"value").unwrap();
    for _ in 0..5 {
        c.poll().unwrap();
    }
    assert_eq!(s.borrow().mutations, 1);
    s.borrow_mut().hold = true;
    s.borrow_mut().now = ticks();
    assert_eq!(c.poll(), Err(Error::Unknown));
    assert_eq!(c.write(0, b"value"), Err(Error::Unknown));
    assert_eq!(s.borrow().mutations, 1);
    s.borrow_mut().hold = false;
    c.read().unwrap();
    assert_eq!(
        finish(&mut c),
        Poll::Read {
            revision: 1,
            length: 5
        }
    );
    let mut out = [0; MAX_VALUE];
    c.take_read(&mut out).unwrap();
    assert_eq!(&out[..5], b"value");
    assert_eq!(s.borrow().mutations, 1);
}
#[test]
fn lock_after_commit_or_cancel_preserves_unknown_and_clears_value() {
    let (mut c, s) = client(&[]);
    c.write(0, b"value").unwrap();
    for _ in 0..5 {
        c.poll().unwrap();
    }
    s.borrow_mut().binding = None;
    assert_eq!(c.poll(), Err(Error::Unknown));
    assert_eq!(s.borrow().mutations, 1);
    let (mut c, s) = client(&[]);
    c.write(0, b"value").unwrap();
    for _ in 0..5 {
        c.poll().unwrap();
    }
    c.cancel();
    assert_eq!(c.write(0, b"value"), Err(Error::Unknown));
    assert_eq!(s.borrow().mutations, 1);
}
#[test]
fn timeout_before_send_and_oversized_write_cannot_mutate() {
    let (mut c, s) = client(&[]);
    assert_eq!(c.write(0, &[0; MAX_VALUE + 1]), Err(Error::Invalid));
    c.write(0, b"x").unwrap();
    s.borrow_mut().again = true;
    c.poll().unwrap();
    s.borrow_mut().now = ticks();
    assert_eq!(c.poll(), Err(Error::Unavailable));
    assert!(s.borrow().requests.is_empty());
    assert_eq!(s.borrow().mutations, 0);
}

#[test]
fn receive_crossing_the_deadline_cannot_deliver_a_read_or_confirm_commit() {
    let (mut c, s) = client(b"old");
    c.read().unwrap();
    c.poll().unwrap();
    s.borrow_mut().expire_on_receive = true;
    assert_eq!(c.poll(), Err(Error::Unavailable));
    let (mut c, s) = client(&[]);
    c.write(0, b"new").unwrap();
    for _ in 0..5 {
        c.poll().unwrap();
    }
    s.borrow_mut().expire_on_receive = true;
    assert_eq!(c.poll(), Err(Error::Unknown));
    assert_eq!(s.borrow().mutations, 1);
}

#[test]
fn ambiguous_send_error_cannot_cause_a_second_commit() {
    let (mut c, s) = client(&[]);
    c.write(0, b"new").unwrap();
    for _ in 0..4 {
        c.poll().unwrap();
    }
    s.borrow_mut().error_after_commit = true;
    assert_eq!(c.poll(), Err(Error::Unknown));
    assert_eq!(c.write(0, b"new"), Err(Error::Unknown));
    assert_eq!(s.borrow().mutations, 1);
}

#[test]
fn nonconsecutive_commit_revision_is_not_a_success() {
    let (mut c, s) = client(&[]);
    c.write(0, b"new").unwrap();
    for _ in 0..5 {
        c.poll().unwrap();
    }
    s.borrow_mut().replies[0][64 + 32] = 2;
    assert_eq!(c.poll(), Err(Error::Unknown));
    assert_eq!(c.write(0, b"new"), Err(Error::Unknown));
    assert_eq!(s.borrow().mutations, 1);
}
