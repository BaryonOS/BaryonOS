//! Register/protocol host models only. No adapter accesses physical TPM/MMIO;
//! fabricated protocol test data never counts as a native rollback anchor.
use nieuw_os_tpm_crb::{
    codec::{self, NvIndex, Password, PolicySession, Request, Response, Startup, MAX_RESPONSE},
    o2::{Answer, Exchange, Op},
    transport::{
        self as crb, Effect, Failure, Fault, Io, IoError, Phase, Poll, RawPoll, Register, Ticket,
        Transport, BASE, BUFFER_SIZE,
    },
};
use std::{cell::RefCell, rc::Rc};
#[derive(Clone, Debug)]
enum Access {
    Read(Register),
    Write(Register, u32),
    ReadBuffer(usize, usize),
    WriteBuffer(usize, usize),
    Quarantine,
}
/// The states of the profile (PTP 1.06, 6.5.3.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tpm {
    Idle,
    Ready,
    Reception,
    Execution,
    Completion,
}
struct State {
    tpm: Tpm,
    /// Where the next access to the buffer has to start; the base is always allowed.
    next: usize,
    /// The number of COMMAND_READY requests that are still answered at once.
    readies: usize,
    /// The TPM gives or takes the locality between the two reads of it.
    late_locality: bool,
    regs: [u32; 28],
    buffer: [u8; BUFFER_SIZE],
    trace: Vec<Access>,
    locality_ack: bool,
    ready_ack: bool,
    idle_ack: bool,
    release_ack: bool,
    auto_response: Option<Vec<u8>>,
    empty_completion: bool,
    cancel_ack: bool,
    cancel_clear_ack: bool,
    start_write_error: bool,
    header_change: bool,
}
impl State {
    fn new() -> Self {
        let mut s = Self {
            tpm: Tpm::Idle,
            next: 0,
            readies: usize::MAX,
            late_locality: false,
            regs: [0; 28],
            buffer: [0xa5; BUFFER_SIZE],
            trace: vec![],
            locality_ack: true,
            ready_ack: true,
            idle_ack: true,
            release_ack: true,
            auto_response: None,
            empty_completion: false,
            cancel_ack: false,
            cancel_clear_ack: true,
            start_write_error: false,
            header_change: false,
        };
        s.set(Register::InterfaceId, 0x25811);
        s.set(Register::LocalityState, 0x80);
        s.set(Register::ControlStatus, 2);
        s.set(Register::CommandAddressLow, (BASE + 0x80) as u32);
        s.set(Register::ResponseAddressLow, (BASE + 0x80) as u32);
        s.set(Register::CommandSize, BUFFER_SIZE as u32);
        s.set(Register::ResponseSize, BUFFER_SIZE as u32);
        s
    }
    fn set(&mut self, r: Register, v: u32) {
        self.regs[r as usize / 4] = v;
    }
    fn get(&self, r: Register) -> u32 {
        self.regs[r as usize / 4]
    }
    fn granted(&self) -> bool {
        self.get(Register::LocalityStatus) & 1 != 0
    }
    /// What a read gives: `FFh` from a control register without the locality (table 48).
    fn seen(&self, r: Register) -> u32 {
        let always = matches!(
            r,
            Register::LocalityState
                | Register::LocalityControl
                | Register::LocalityStatus
                | Register::InterfaceId
        );
        if always || self.granted() {
            self.get(r)
        } else {
            u32::MAX
        }
    }
    fn bypass(&self) -> bool {
        self.get(Register::InterfaceId) & 0x200 != 0
    }
    fn writes(&self, r: Register, value: u32) -> usize {
        self.trace
            .iter()
            .filter(|a| matches!(a,Access::Write(reg,v)if*reg==r&&*v==value))
            .count()
    }
    fn buffer_writes(&self) -> usize {
        self.trace
            .iter()
            .filter(|a| matches!(a, Access::WriteBuffer(..)))
            .count()
    }
    fn complete(&mut self, response: &[u8]) {
        self.buffer[..response.len()].copy_from_slice(response);
        self.set(Register::Start, 0);
        self.tpm = Tpm::Completion;
        self.next = 0;
    }
}
struct Model(Rc<RefCell<State>>);
impl Io for Model {
    fn read32(&mut self, r: Register) -> Result<u32, IoError> {
        let mut s = self.0.borrow_mut();
        s.trace.push(Access::Read(r));
        let value = s.seen(r);
        if r == Register::LocalityState && s.late_locality {
            s.late_locality = false;
            let to = !s.granted();
            s.set(Register::LocalityState, 0x80 | u32::from(to) << 1);
            s.set(Register::LocalityStatus, to.into());
        }
        Ok(value)
    }
    fn write32(&mut self, r: Register, v: u32) -> Result<(), IoError> {
        assert!(
            matches!(
                (r, v),
                (Register::LocalityControl, 1 | 2)
                    | (Register::ControlRequest, 1 | 2)
                    | (Register::Cancel, 0 | 1)
                    | (Register::Start, 1)
            ),
            "forbidden register write"
        );
        let mut s = self.0.borrow_mut();
        s.trace.push(Access::Write(r, v));
        if r != Register::LocalityControl && !s.granted() {
            return Ok(());
        }
        match (r, v) {
            (Register::LocalityControl, 1) if s.locality_ack => {
                s.set(Register::LocalityState, 0x82);
                s.set(Register::LocalityStatus, 1);
            }
            (Register::LocalityControl, 2) if s.release_ack => {
                s.set(Register::LocalityState, 0x80);
                s.set(Register::LocalityStatus, 0);
            }
            (Register::ControlRequest, 1) if s.tpm == Tpm::Completion && !s.bypass() => {}
            (Register::ControlRequest, 1) => {
                if s.ready_ack && s.readies > 0 {
                    s.readies -= 1;
                    s.tpm = Tpm::Ready;
                    s.next = 0;
                    s.set(Register::ControlStatus, 0);
                    s.set(r, 0);
                } else {
                    s.set(r, 1);
                }
            }
            (Register::ControlRequest, 2) => {
                if s.idle_ack {
                    s.tpm = Tpm::Idle;
                    s.set(Register::ControlStatus, 2);
                    s.set(r, 0);
                } else {
                    s.set(r, 2);
                }
            }
            // The TPM ignores a start without a command: the bit stays 0, as after a command.
            (Register::Start, 1) if s.tpm != Tpm::Reception => {}
            (Register::Start, 1) => {
                s.tpm = Tpm::Execution;
                s.set(r, 1);
                if let Some(bytes) = s.auto_response.take() {
                    s.complete(&bytes);
                } else if s.empty_completion {
                    s.tpm = Tpm::Completion;
                    s.next = 0;
                    s.set(r, 0);
                }
                if s.start_write_error {
                    return Err(IoError);
                }
            }
            (Register::Cancel, 1) => {
                s.set(r, 1);
                if s.cancel_ack {
                    s.tpm = Tpm::Completion;
                    s.next = 0;
                    s.set(Register::Start, 0);
                }
            }
            (Register::Cancel, 0) if !s.cancel_clear_ack => {}
            _ => s.set(r, v),
        }
        Ok(())
    }
    fn read_buffer(&mut self, o: usize, out: &mut [u8]) -> Result<(), IoError> {
        assert!(out.len() <= 128 && o + out.len() <= BUFFER_SIZE);
        let mut s = self.0.borrow_mut();
        s.trace.push(Access::ReadBuffer(o, out.len()));
        assert!(o == 0 || o == s.next, "a read with a gap");
        s.next = o + out.len();
        if s.tpm != Tpm::Completion {
            out.fill(0xff);
            return Ok(());
        }
        out.copy_from_slice(&s.buffer[o..o + out.len()]);
        if s.header_change {
            s.header_change = false;
            s.buffer[0] ^= 1;
        }
        Ok(())
    }
    fn write_buffer(&mut self, o: usize, b: &[u8]) -> Result<(), IoError> {
        assert!(b.len() <= 128 && o + b.len() <= BUFFER_SIZE);
        let mut s = self.0.borrow_mut();
        s.trace.push(Access::WriteBuffer(o, b.len()));
        assert!(o == 0 || o == s.next, "a write with a gap");
        s.next = o + b.len();
        match s.tpm {
            Tpm::Ready | Tpm::Reception => {}
            Tpm::Completion if s.bypass() => {}
            _ => return Ok(()),
        }
        s.tpm = Tpm::Reception;
        s.buffer[o..o + b.len()].copy_from_slice(b);
        Ok(())
    }
    fn quarantine(&mut self) {
        self.0.borrow_mut().trace.push(Access::Quarantine);
    }
}
fn model() -> (Transport<Model>, Rc<RefCell<State>>) {
    let state = Rc::new(RefCell::new(State::new()));
    (Transport::new(Model(state.clone())), state)
}
fn ready(t: &mut Transport<Model>) -> Ticket {
    let ticket = t.acquire(0, 100).unwrap();
    assert!(t.poll_ready(ticket, 1).unwrap());
    ticket
}
fn header(tag: u16, len: u32, rc: u32) -> Vec<u8> {
    [
        tag.to_be_bytes().as_slice(),
        len.to_be_bytes().as_slice(),
        rc.to_be_bytes().as_slice(),
    ]
    .concat()
}
fn empty() -> Vec<u8> {
    header(codec::NO_SESSIONS, 10, 0)
}
fn session(body: &[u8]) -> Vec<u8> {
    let mut b = header(codec::SESSIONS, (19 + body.len()) as u32, 0);
    b.extend((body.len() as u32).to_be_bytes());
    b.extend(body);
    b.extend([0, 0, 1, 0, 0]);
    b
}
fn startup<'a>(out: &'a mut [u8]) -> codec::Command<'a> {
    codec::encode(Request::Startup(Startup::Clear), out).unwrap()
}

struct FaultingModel {
    model: Model,
    calls: Rc<RefCell<usize>>,
    fail_at: Option<usize>,
    after_access: bool,
}

impl FaultingModel {
    fn access<T>(
        &mut self,
        operation: impl FnOnce(&mut Model) -> Result<T, IoError>,
    ) -> Result<T, IoError> {
        let call = {
            let mut calls = self.calls.borrow_mut();
            *calls += 1;
            *calls
        };
        let fail = self.fail_at == Some(call);
        if fail && !self.after_access {
            return Err(IoError);
        }
        let result = operation(&mut self.model);
        if fail {
            Err(IoError)
        } else {
            result
        }
    }
}

impl Io for FaultingModel {
    fn read32(&mut self, r: Register) -> Result<u32, IoError> {
        self.access(|model| model.read32(r))
    }
    fn write32(&mut self, r: Register, value: u32) -> Result<(), IoError> {
        self.access(|model| model.write32(r, value))
    }
    fn read_buffer(&mut self, offset: usize, out: &mut [u8]) -> Result<(), IoError> {
        self.access(|model| model.read_buffer(offset, out))
    }
    fn write_buffer(&mut self, offset: usize, bytes: &[u8]) -> Result<(), IoError> {
        self.access(|model| model.write_buffer(offset, bytes))
    }
    fn quarantine(&mut self) {
        self.model.quarantine();
    }
}

fn startup_lifecycle(t: &mut Transport<FaultingModel>) -> Result<(), Failure> {
    let acquire = t.acquire(0, 100)?;
    assert!(t.poll_ready(acquire, 2)?);
    let mut command = [0; 128];
    let execute = t.execute(&startup(&mut command), 3, 20, 5)?;
    assert_eq!(t.poll(execute, 4)?, Poll::Complete(Response::Empty));
    let release = t.release(5, 20)?;
    assert!(!t.poll_released(release, 6)?);
    assert!(t.poll_released(release, 7)?);
    Ok(())
}

#[test]
fn each_lifecycle_io_failure_quarantines_once_without_replay_or_detach() {
    let state = Rc::new(RefCell::new(State::new()));
    state.borrow_mut().auto_response = Some(empty());
    let calls = Rc::new(RefCell::new(0));
    let mut baseline = Transport::new(FaultingModel {
        model: Model(state),
        calls: calls.clone(),
        fail_at: None,
        after_access: false,
    });
    startup_lifecycle(&mut baseline).unwrap();
    let total = *calls.borrow();
    assert!(total > 100);
    assert!(baseline.detach().is_ok());

    for after_access in [false, true] {
        for fail_at in 1..=total {
            let state = Rc::new(RefCell::new(State::new()));
            state.borrow_mut().auto_response = Some(empty());
            let calls = Rc::new(RefCell::new(0));
            let mut t = Transport::new(FaultingModel {
                model: Model(state.clone()),
                calls: calls.clone(),
                fail_at: Some(fail_at),
                after_access,
            });
            let failure = startup_lifecycle(&mut t).unwrap_err();
            assert_eq!(failure.fault, Fault::Io, "position={fail_at}");
            assert_eq!(*calls.borrow(), fail_at, "injection must be reached");
            assert_eq!(t.phase(), Phase::Quarantined);
            let trace_length = state.borrow().trace.len();
            let buffer = state.borrow().buffer;
            let starts = state.borrow().writes(Register::Start, 1);
            let mut command = [0; 128];
            for _ in 0..3 {
                assert!(t.acquire(8, 20).is_err());
                assert!(t.execute(&startup(&mut command), 8, 20, 5).is_err());
                assert!(t.release(8, 20).is_err());
                assert!(t.detach().is_err());
            }
            assert_eq!(*calls.borrow(), fail_at);
            assert_eq!(state.borrow().trace.len(), trace_length);
            assert_eq!(state.borrow().buffer, buffer);
            assert_eq!(state.borrow().writes(Register::Start, 1), starts);
            drop(t);
            assert_eq!(state.borrow().trace.len(), trace_length);
            assert_eq!(
                state
                    .borrow()
                    .trace
                    .iter()
                    .filter(|access| matches!(access, Access::Quarantine))
                    .count(),
                1
            );
        }
    }
}

#[test]
fn explicit_commands_are_big_endian_and_errors_preserve_output() {
    let mut b = [0xa5; 128];
    let c = startup(&mut b);
    assert_eq!(c.bytes(), [0x80, 1, 0, 0, 0, 12, 0, 0, 1, 0x44, 0, 0]);
    assert!(!c.is_nv_mutation());
    assert!(b[12..].iter().all(|x| *x == 0xa5));
    let before = b;
    assert!(codec::encode(
        Request::Properties {
            first: 0x100,
            count: 0
        },
        &mut b
    )
    .is_err());
    assert_eq!(b, before);
    assert!(codec::encode(Request::Startup(Startup::State), &mut b[..11]).is_err());
    assert_eq!(b, before);
    assert!(Password::new(&[1; 33]).is_err());
    assert!(NvIndex::new(0x2000000).is_err());
}
#[test]
fn nv_encoders_require_explicit_authorization_and_counter_type() {
    let index = NvIndex::new(0x1000042).unwrap();
    let auth = Password::new(&[0x7d; 32]).unwrap();
    let owner = Password::new(&[]).unwrap();
    let mut b = [0; 128];
    let c = codec::encode(
        Request::NvDefineCounter {
            index,
            owner_auth: owner,
            index_auth: auth,
        },
        &mut b,
    )
    .unwrap();
    assert!(c.is_nv_mutation());
    assert_eq!(c.bytes().len(), 77);
    assert_eq!(&c.bytes()[6..10], &0x12au32.to_be_bytes());
    assert_eq!(&c.bytes()[14..18], &9u32.to_be_bytes());
    assert_eq!(&c.bytes()[18..22], &0x40000009u32.to_be_bytes());
    let end = c.bytes().len();
    assert_eq!(
        &c.bytes()[end - 8..end - 4],
        &codec::COUNTER_ATTRIBUTES.to_be_bytes()
    );
    assert_eq!(&c.bytes()[end - 2..], &8u16.to_be_bytes());
}
#[test]
fn exact_completion_and_release_ack_are_required_before_detach() {
    let (mut t, s) = model();
    ready(&mut t);
    s.borrow_mut().auto_response = Some(empty());
    let mut out = [0; 128];
    let ticket = t.execute(&startup(&mut out), 3, 20, 5).unwrap();
    assert_eq!(t.poll(ticket, 4), Ok(Poll::Complete(Response::Empty)));
    assert!(s.borrow().buffer.iter().all(|x| *x == 0));
    assert!(t.detach().is_err());
    let release = t.release(5, 20).unwrap();
    assert!(!t.poll_released(release, 6).unwrap());
    assert!(t.poll_released(release, 7).unwrap());
    assert!(t.detach().is_ok());
    assert_eq!(t.phase(), Phase::Detached);
    assert_eq!(s.borrow().writes(Register::Start, 1), 1);
    assert!(!s
        .borrow()
        .trace
        .iter()
        .any(|a| matches!(a, Access::Write(Register::Start, 0))));
}
fn tpm2b(data: &[u8]) -> Vec<u8> {
    [(data.len() as u16).to_be_bytes().as_slice(), data].concat()
}
/// Unseal response: outData and a 32 B-nonce policy session trailer.
fn unsealed(secret: &[u8]) -> Vec<u8> {
    let params = tpm2b(secret);
    let mut b = header(codec::SESSIONS, (14 + params.len() + 37) as u32, 0);
    b.extend((params.len() as u32).to_be_bytes());
    b.extend(params);
    b.extend([0, 32]);
    b.extend([0x5a; 32]);
    b.extend([0, 0, 0]);
    b
}
/// CreateSealed response for `policy`: private, public, creation data/ticket.
fn created(policy: &[u8; 32], private: &[u8]) -> Vec<u8> {
    let mut public = vec![0x00, 0x08, 0x00, 0x0b];
    public.extend(codec::SEALED_ATTRIBUTES.to_be_bytes());
    public.extend(tpm2b(policy));
    public.extend([0x00, 0x10]);
    public.extend(tpm2b(&[0x99; 32]));
    let mut params = tpm2b(private);
    params.extend(tpm2b(&public));
    params.extend(tpm2b(&[0x11; 40]));
    params.extend(tpm2b(&[0x22; 32]));
    params.extend([0x80, 0x21, 0x40, 0, 0, 1]);
    params.extend(tpm2b(&[0x33; 64]));
    session(&params)
}
const KEY: [u8; 32] = [1; 32];
const POLICY: [u8; 32] = [2; 32];
fn sealing_requests() -> [Request<'static>; 2] {
    let parent = codec::ObjectHandle::new(0x8000_0000).unwrap();
    [
        Request::CreateSealed {
            parent,
            auth_value: &KEY,
            auth_policy: &POLICY,
            data: &KEY,
        },
        Request::Unseal {
            item: parent,
            session: PolicySession::new(0x0300_0000, 32).unwrap(),
            auth_value: &KEY,
        },
    ]
}
#[test]
fn create_and_unseal_complete_only_through_poll_raw_into_the_caller_buffer() {
    let rejected = Failure {
        fault: Fault::State,
        effect: Effect::NotStarted,
    };
    let secret = [0x53u8; 32];
    let responses = [created(&POLICY, &[0x66; 150]), unsealed(&secret)];
    for (request, good) in sealing_requests().into_iter().zip(responses) {
        let (mut t, s) = model();
        ready(&mut t);
        let unseal = matches!(request, Request::Unseal { .. });
        let mut b = [0; codec::MAX_COMMAND];
        let command = codec::encode(request, &mut b).unwrap();
        s.borrow_mut().auto_response = Some(good.clone());
        let id = t.execute(&command, 3, 20, 5).unwrap();
        let before = s.borrow().trace.len();
        assert_eq!(t.poll(id, 4).unwrap_err(), rejected);
        assert_eq!(
            s.borrow().trace.len(),
            before,
            "no access on the wrong poll"
        );
        let mut out = [0xa5u8; MAX_RESPONSE];
        assert_eq!(
            t.poll_raw(id, 4, &mut out),
            Ok(RawPoll::Complete(good.len()))
        );
        assert_eq!(&out[..good.len()], &good[..]);
        assert!(out[good.len()..].iter().all(|x| *x == 0));
        assert!(
            s.borrow().buffer.iter().all(|x| *x == 0),
            "device buffer wiped"
        );
        assert_eq!(t.phase(), Phase::Ready);
        let n = good.len();
        if unseal {
            let mut plain = [0u8; codec::MAX_SEALED];
            assert_eq!(command.decode_unsealed(&out[..n], &mut plain), Ok(32));
            assert_eq!(plain, {
                let mut p = [0u8; codec::MAX_SEALED];
                p[..32].copy_from_slice(&secret);
                p
            });
        } else {
            let mut private = [0u8; codec::MAX_PRIVATE];
            let mut public = [0u8; codec::SEALED_PUBLIC];
            assert_eq!(
                command.decode_create(&out[..n], &mut private, &mut public),
                Ok(150)
            );
        }
    }
    // Every other command completes only through poll.
    let (mut t, s) = model();
    ready(&mut t);
    s.borrow_mut().auto_response = Some(empty());
    let mut b = [0; 128];
    let id = t.execute(&startup(&mut b), 3, 20, 5).unwrap();
    let mut out = [0xa5u8; MAX_RESPONSE];
    assert_eq!(t.poll_raw(id, 4, &mut out).unwrap_err(), rejected);
    assert!(out.iter().all(|x| *x == 0xa5));
    assert_eq!(t.poll(id, 4), Ok(Poll::Complete(Response::Empty)));
}
/// Somebody else's object in the place for a stored endorsement key is an answer, so that an
/// exchange looks for the key in the other place. Only a broken answer gives the TPM up.
#[test]
fn a_foreign_object_in_the_place_of_the_key_is_no_fault_of_the_tpm() {
    let public = [tpm2b(&[0x77; 90]), tpm2b(&[1; 34]), tpm2b(&[2; 34])].concat();
    let mut whole = header(codec::NO_SESSIONS, (10 + public.len()) as u32, 0);
    whole.extend(public);
    let mut name = [0; 50];
    name[1] = 0x0b;
    let mut exchange = Exchange::keyed(Op::Pcrs, &name);
    exchange.start().unwrap();
    for (place, last) in [(0x8101_0001u32, false), (0x8101_b320, true)] {
        let mut b = [0; codec::MAX_COMMAND];
        let command = exchange.command(&mut b).unwrap().unwrap();
        assert_eq!(command.bytes()[10..14], place.to_be_bytes());
        let (mut t, s) = model();
        ready(&mut t);
        s.borrow_mut().auto_response = Some(whole.clone());
        let id = t.execute(&command, 3, 20, 5).unwrap();
        let mut out = [0; MAX_RESPONSE];
        let got = t.poll_raw(id, 4, &mut out);
        assert_eq!(got, Ok(RawPoll::Complete(whole.len())));
        let accepted = exchange.accept(Answer::Raw(&out[..whole.len()]));
        assert_eq!(accepted.is_err(), last);
        assert!(!exchange.leaked(), "nothing was loaded");
        // One byte more than the three fields.
        let mut long = [&whole[..], &[0]].concat();
        long[5] += 1;
        s.borrow_mut().auto_response = Some(long);
        let id = t.execute(&command, 5, 20, 5).unwrap();
        let failure = t.poll_raw(id, 6, &mut out).unwrap_err();
        assert_eq!(failure.fault, Fault::Protocol);
    }
    assert!(exchange.command(&mut [0; codec::MAX_COMMAND]).is_none());
}
#[test]
fn raw_poll_reports_tpm_errors_and_quarantines_malformed_responses_without_output() {
    let secret = [0x53u8; 32];
    let mut trailing = unsealed(&secret);
    let n = trailing.len() as u32 + 1;
    trailing[2..6].copy_from_slice(&n.to_be_bytes());
    trailing.push(0);
    let password_trailer = session(&tpm2b(&secret));
    let cases = [
        (1, header(codec::NO_SESSIONS, 10, 0x98e), Fault::Tpm(0x98e)),
        (0, header(codec::NO_SESSIONS, 10, 0x1df), Fault::Tpm(0x1df)),
        (1, trailing, Fault::Protocol),
        (1, password_trailer, Fault::Protocol),
        (0, created(&[3; 32], &[0x66; 150]), Fault::Protocol),
        (1, unsealed(&[]), Fault::Protocol),
    ];
    for (which, response, fault) in cases {
        let (mut t, s) = model();
        ready(&mut t);
        let mut b = [0; codec::MAX_COMMAND];
        let command =
            codec::encode(sealing_requests().into_iter().nth(which).unwrap(), &mut b).unwrap();
        s.borrow_mut().auto_response = Some(response);
        let id = t.execute(&command, 3, 20, 5).unwrap();
        let mut out = [0xa5u8; MAX_RESPONSE];
        let failure = t.poll_raw(id, 4, &mut out).unwrap_err();
        assert_eq!(failure.fault, fault);
        assert!(out.iter().all(|x| *x == 0xa5), "out untouched");
        let quarantined = s
            .borrow()
            .trace
            .iter()
            .any(|a| matches!(a, Access::Quarantine));
        if let Fault::Tpm(_) = fault {
            assert_eq!(failure.effect, Effect::Completed);
            assert_eq!(t.phase(), Phase::Ready);
            assert!(!quarantined);
            assert!(
                s.borrow().buffer.iter().all(|x| *x == 0),
                "device buffer wiped"
            );
        } else {
            assert!(t.is_quarantined());
            assert!(quarantined);
        }
    }
}
#[test]
fn secret_read_is_refused_before_any_register_or_buffer_access() {
    let (mut t, s) = model();
    ready(&mut t);
    let before = s.borrow().trace.len();
    let mut b = [0; 128];
    let secret = codec::encode(
        Request::NvReadSecret {
            index: NvIndex::new(0x0100_B304).unwrap(),
            session: PolicySession::new(0x0300_0000, 32).unwrap(),
        },
        &mut b,
    )
    .unwrap();
    assert_eq!(
        t.execute(&secret, 3, 20, 5).unwrap_err(),
        Failure {
            fault: Fault::Input,
            effect: Effect::NotStarted
        }
    );
    assert_eq!(
        s.borrow().trace.len(),
        before,
        "no register or buffer access"
    );
    assert_eq!(t.phase(), Phase::Ready);
    s.borrow_mut().auto_response = Some(empty());
    let mut out = [0; 128];
    let id = t.execute(&startup(&mut out), 3, 20, 5).unwrap();
    assert_eq!(t.poll(id, 4), Ok(Poll::Complete(Response::Empty)));
}
#[test]
fn instant_completion_does_not_require_observing_busy() {
    let (mut t, s) = model();
    ready(&mut t);
    s.borrow_mut().auto_response = Some(empty());
    let mut b = [0; 128];
    let id = t.execute(&startup(&mut b), 3, 20, 5).unwrap();
    assert_eq!(t.poll(id, 3), Ok(Poll::Complete(Response::Empty)));
}
/// The S7 anchor-ambiguous TEST injection relies on this: an executed command
/// first polled at its deadline loses its response with an unknown effect,
/// even when the TPM answered inside the submit tick.
#[test]
fn completed_command_first_polled_at_deadline_is_discarded_as_unknown() {
    let (mut t, s) = model();
    ready(&mut t);
    s.borrow_mut().auto_response = Some(empty());
    let mut b = [0; 128];
    let id = t.execute(&startup(&mut b), 3, 4, 5).unwrap();
    assert_eq!(
        t.poll(id, 4),
        Err(Failure {
            fault: Fault::Timeout,
            effect: Effect::Unknown
        })
    );
    assert!(!t.is_quarantined());
    assert_eq!(t.phase(), Phase::Ready);
    assert!(!s
        .borrow()
        .trace
        .iter()
        .any(|a| matches!(a, Access::ReadBuffer(..))));
}
#[test]
fn stale_success_is_poisoned_before_start_and_cannot_complete() {
    let (mut t, s) = model();
    ready(&mut t);
    s.borrow_mut().buffer[..10].copy_from_slice(&empty());
    s.borrow_mut().empty_completion = true;
    let mut b = [0; 128];
    let id = t.execute(&startup(&mut b), 3, 20, 5).unwrap();
    let error = t.poll(id, 4).unwrap_err();
    assert_eq!(
        error,
        Failure {
            fault: Fault::Protocol,
            effect: Effect::Unknown
        }
    );
    assert!(t.is_quarantined());
}
#[test]
fn unsupported_fifo_and_external_buffers_are_never_accessed() {
    for bad in [0, 1, 2] {
        let (mut t, s) = model();
        match bad {
            0 => s.borrow_mut().set(Register::InterfaceId, 0x25810),
            1 => s.borrow_mut().set(Register::CommandAddressLow, 0x2000000),
            _ => s.borrow_mut().set(Register::ResponseSize, 4096),
        }
        // The place of the buffer can only be read with the locality (table 48).
        let fault = match t.acquire(0, 100) {
            Ok(ticket) => t.poll_ready(ticket, 1).unwrap_err().fault,
            Err(error) => error.fault,
        };
        let (expected, writes) = [(Fault::Unsupported, 0), (Fault::Buffer, 1)][bad.min(1)];
        assert_eq!(fault, expected);
        assert!(t.is_quarantined());
        let trace = &s.borrow().trace;
        assert!(!trace
            .iter()
            .any(|a| matches!(a, Access::ReadBuffer(..) | Access::WriteBuffer(..))));
        let written = trace.iter().filter(|a| matches!(a, Access::Write(..)));
        assert_eq!(written.count(), writes);
    }
}
#[test]
fn lost_locality_and_unacknowledged_reset_never_free_or_complete() {
    let (mut t, s) = model();
    ready(&mut t);
    let mut b = [0; 128];
    let id = t.execute(&startup(&mut b), 3, 20, 5).unwrap();
    s.borrow_mut().set(Register::Start, 0);
    s.borrow_mut().set(Register::ControlStatus, 2);
    let writes = s.borrow().buffer_writes();
    assert_eq!(t.poll(id, 4).unwrap_err().effect, Effect::Unknown);
    assert!(t.is_quarantined());
    assert!(t.detach().is_err());
    assert_eq!(s.borrow().buffer_writes(), writes);
    assert!(!s
        .borrow()
        .trace
        .iter()
        .any(|a| matches!(a, Access::ReadBuffer(..))));
}
#[test]
fn timeout_cancel_never_replays_or_wipes_while_tpm_owns_buffer() {
    let (mut t, s) = model();
    ready(&mut t);
    let mut b = [0; 128];
    let index = NvIndex::new(0x1000042).unwrap();
    let auth = codec::Auth::Password(Password::new(&[0x55; 32]).unwrap());
    let c = codec::encode(Request::NvIncrement { index, auth }, &mut b).unwrap();
    let id = t.execute(&c, 3, 10, 5).unwrap();
    let writes = s.borrow().buffer_writes();
    assert_eq!(t.take_late(), None);
    assert_eq!(t.poll(id, 10), Ok(Poll::Pending));
    // Named once, at the first limit: TPM_CC_NV_Increment.
    assert_eq!((t.take_late(), t.take_late()), (Some(0x134), None));
    assert_eq!(t.phase(), Phase::Cancelling);
    assert_eq!(s.borrow().writes(Register::Cancel, 1), 1);
    assert_eq!(s.borrow().buffer_writes(), writes);
    assert_eq!(
        t.poll(id, 15),
        Err(Failure {
            fault: Fault::CancelTimeout,
            effect: Effect::Unknown
        })
    );
    assert!(t.is_quarantined());
    assert_eq!(s.borrow().writes(Register::Start, 1), 1);
    assert_eq!(s.borrow().buffer_writes(), writes);
}
#[test]
fn acknowledged_cancel_still_returns_unknown_effect_without_output() {
    let (mut t, s) = model();
    ready(&mut t);
    s.borrow_mut().cancel_ack = true;
    let mut b = [0; 128];
    let id = t.execute(&startup(&mut b), 3, 10, 5).unwrap();
    t.cancel(id, 4).unwrap();
    t.cancel(id, 5).unwrap();
    assert_eq!(s.borrow().writes(Register::Cancel, 1), 1);
    assert_eq!(
        t.poll(id, 6),
        Err(Failure {
            fault: Fault::Cancelled,
            effect: Effect::Unknown
        })
    );
    assert_eq!(t.phase(), Phase::Ready);
    assert!(s.borrow().buffer.iter().all(|x| *x == 0));
    assert_eq!(s.borrow().writes(Register::Start, 1), 1);
}
#[test]
fn failed_cancel_clear_is_not_permission_to_reuse_buffers() {
    let (mut t, s) = model();
    ready(&mut t);
    {
        let mut m = s.borrow_mut();
        m.cancel_ack = true;
        m.cancel_clear_ack = false;
    }
    let mut b = [0; 128];
    let id = t.execute(&startup(&mut b), 3, 10, 5).unwrap();
    t.cancel(id, 4).unwrap();
    let writes = s.borrow().buffer_writes();
    assert_eq!(
        t.poll(id, 5),
        Err(Failure {
            fault: Fault::Protocol,
            effect: Effect::Unknown
        })
    );
    assert!(t.is_quarantined());
    assert_eq!(s.borrow().buffer_writes(), writes);
}
#[test]
fn partial_start_failure_quarantines_and_drop_notifies_only_once() {
    let (mut t, s) = model();
    ready(&mut t);
    s.borrow_mut().start_write_error = true;
    let mut b = [0; 128];
    assert_eq!(
        t.execute(&startup(&mut b), 3, 20, 5),
        Err(Failure {
            fault: Fault::Io,
            effect: Effect::Unknown
        })
    );
    assert!(t.is_quarantined());
    drop(t);
    assert_eq!(
        s.borrow()
            .trace
            .iter()
            .filter(|a| matches!(a, Access::Quarantine))
            .count(),
        1
    );
    assert_eq!(s.borrow().writes(Register::Start, 1), 1);
}
#[test]
fn dropping_an_executing_owner_quarantines_without_hidden_reset() {
    let (mut t, s) = model();
    ready(&mut t);
    let mut b = [0; 128];
    t.execute(&startup(&mut b), 3, 20, 5).unwrap();
    let trace = s.borrow().trace.len();
    drop(t);
    assert!(matches!(s.borrow().trace[trace], Access::Quarantine));
    assert_eq!(s.borrow().trace.len(), trace + 1);
}
#[test]
fn stale_ticket_performs_no_io_and_does_not_consume_active_command() {
    let (mut t, s) = model();
    let old = ready(&mut t);
    let mut b = [0; 128];
    let id = t.execute(&startup(&mut b), 3, 20, 5).unwrap();
    let n = s.borrow().trace.len();
    assert_eq!(
        t.poll(old, 4),
        Err(Failure {
            fault: Fault::Ticket,
            effect: Effect::NotStarted
        })
    );
    assert_eq!(s.borrow().trace.len(), n);
    s.borrow_mut().complete(&empty());
    assert_eq!(t.poll(id, 5), Ok(Poll::Complete(Response::Empty)));
}
#[test]
fn response_lengths_are_bounded_before_second_read() {
    for size in [0, 9, codec::MAX_RESPONSE as u32 + 1, u32::MAX] {
        let (mut t, s) = model();
        ready(&mut t);
        s.borrow_mut().auto_response = Some(header(codec::NO_SESSIONS, size, 0));
        let mut b = [0; 128];
        let id = t.execute(&startup(&mut b), 3, 20, 5).unwrap();
        assert_eq!(t.poll(id, 4).unwrap_err().fault, Fault::Protocol);
        let reads: Vec<_> = s
            .borrow()
            .trace
            .iter()
            .filter_map(|a| match a {
                Access::ReadBuffer(o, n) => Some((*o, *n)),
                _ => None,
            })
            .collect();
        assert_eq!(reads, [(0, 10)]);
    }
}
#[test]
fn changed_header_or_device_address_is_never_accepted() {
    for mode in [0, 1] {
        let (mut t, s) = model();
        ready(&mut t);
        s.borrow_mut().auto_response = Some(empty());
        let mut b = [0; 128];
        let id = t.execute(&startup(&mut b), 3, 20, 5).unwrap();
        if mode == 0 {
            s.borrow_mut().header_change = true;
        } else {
            s.borrow_mut().set(Register::ResponseAddressHigh, 1);
        }
        assert!(t.poll(id, 4).is_err());
        assert!(t.is_quarantined());
    }
}
#[test]
fn password_response_requires_exact_session_auth_and_counter_size() {
    for mode in [0, 1, 2, 3] {
        let (mut t, s) = model();
        ready(&mut t);
        let mut body = 8u16.to_be_bytes().to_vec();
        body.extend(42u64.to_be_bytes());
        let mut response = session(&body);
        match mode {
            0 => {}
            1 => {
                let len = response.len();
                response[len - 3] = 0;
            }
            2 => response[14] = 0xff,
            _ => {
                response.push(0);
                let len = response.len() as u32;
                response[2..6].copy_from_slice(&len.to_be_bytes());
            }
        }
        s.borrow_mut().auto_response = Some(response);
        let mut b = [0; 128];
        let c = codec::encode(
            Request::NvReadCounter {
                index: NvIndex::new(0x1000042).unwrap(),
                auth: Password::new(&[0x44; 32]).unwrap(),
            },
            &mut b,
        )
        .unwrap();
        let id = t.execute(&c, 3, 20, 5).unwrap();
        let result = t.poll(id, 4);
        if mode == 0 {
            assert_eq!(result, Ok(Poll::Complete(Response::Counter(42))));
        } else {
            assert!(result.is_err());
        }
    }
}
#[test]
fn tpm_error_is_exposed_without_success_normalization_or_retry() {
    let (mut t, s) = model();
    ready(&mut t);
    s.borrow_mut().auto_response = Some(header(codec::NO_SESSIONS, 10, 0x100));
    let mut b = [0; 128];
    let id = t.execute(&startup(&mut b), 3, 20, 5).unwrap();
    assert_eq!(
        t.poll(id, 4),
        Err(Failure {
            fault: Fault::Tpm(0x100),
            effect: Effect::Completed
        })
    );
    assert_eq!(s.borrow().writes(Register::Start, 1), 1);
    assert_eq!(t.phase(), Phase::Ready);
}
/// The whole buffer once after Ready, then only what a command or an answer used.
#[test]
fn a_wipe_covers_what_was_used_and_no_more() {
    let written = |s: &Rc<RefCell<State>>| -> usize {
        let mut s = s.borrow_mut();
        let trace = core::mem::take(&mut s.trace);
        let sizes = trace.iter().map(|access| match access {
            Access::WriteBuffer(_, size) => *size,
            _ => 0,
        });
        sizes.sum()
    };
    let (mut t, s) = model();
    ready(&mut t);
    let mut b = [0; 128];
    assert_eq!(written(&s), BUFFER_SIZE);
    // An answer that is shorter than its command, and one that is longer.
    let property = [&[0, 0, 0, 0, 6, 0, 0, 0, 1][..], &[0, 0, 1, 0, 0, 0, 0, 7]].concat();
    let long = header(codec::NO_SESSIONS, 10 + property.len() as u32, 0);
    for (now, request, answer) in [
        (3, Request::Startup(Startup::Clear), empty()),
        (
            5,
            Request::Properties {
                first: 0x100,
                count: 1,
            },
            [long, property].concat(),
        ),
    ] {
        let command = codec::encode(request, &mut b).unwrap();
        let (sent, used) = (
            command.bytes().len(),
            command.bytes().len().max(answer.len()),
        );
        s.borrow_mut().auto_response = Some(answer);
        written(&s);
        let id = t.execute(&command, now, 20, 5).unwrap();
        assert_eq!(written(&s), sent);
        assert!(matches!(t.poll(id, now + 1), Ok(Poll::Complete(_))));
        assert_eq!(written(&s), used);
        assert!(s.borrow().buffer.iter().all(|x| *x == 0));
    }
    // The length of an answer that came too late is not read.
    let id = t.execute(&startup(&mut b), 7, 8, 5).unwrap();
    s.borrow_mut().complete(&[0xee; 500]);
    written(&s);
    assert_eq!(t.poll(id, 8).unwrap_err().fault, Fault::Timeout);
    assert_eq!(t.take_late(), Some(0x144)); // TPM_CC_Startup
    assert_eq!(written(&s), BUFFER_SIZE);
    assert!(s.borrow().buffer.iter().all(|x| *x == 0));
    t.release(9, 30).unwrap();
    assert_eq!(written(&s), 0);
}
#[test]
fn quarantine_wipes_the_buffer_once_when_no_command_can_run() {
    // A malformed answer: Start is clear.
    let (mut t, s) = model();
    ready(&mut t);
    let mut b = [0; 128];
    s.borrow_mut().auto_response =
        Some([header(codec::NO_SESSIONS, 9, 0), vec![0xee; 90]].concat());
    let id = t.execute(&startup(&mut b), 3, 20, 5).unwrap();
    let writes = s.borrow().buffer_writes();
    assert_eq!(t.poll(id, 4).unwrap_err().fault, Fault::Protocol);
    assert!(t.is_quarantined());
    // This TPM ignores the zeros, and discards the answer when it goes to Idle.
    assert_eq!(s.borrow().tpm, Tpm::Idle);
    assert_eq!(
        s.borrow().buffer_writes(),
        writes + BUFFER_SIZE.div_ceil(128)
    );
    assert!(matches!(s.borrow().trace.last(), Some(Access::Quarantine)));

    // The clock went back: the device was not checked again, although it reports
    // that the command is done.
    let (mut t, s) = model();
    ready(&mut t);
    let id = t.execute(&startup(&mut b), 3, 20, 5).unwrap();
    s.borrow_mut().set(Register::Start, 0);
    let writes = s.borrow().buffer_writes();
    assert_eq!(t.poll(id, 2).unwrap_err().fault, Fault::Clock);
    assert_eq!(s.borrow().buffer_writes(), writes);

    // Another locality took over: its buffer is not written.
    let (mut t, s) = model();
    ready(&mut t);
    let id = t.execute(&startup(&mut b), 3, 20, 5).unwrap();
    s.borrow_mut().set(Register::Start, 0);
    s.borrow_mut().set(Register::LocalityState, 0x80);
    s.borrow_mut().set(Register::LocalityStatus, 0);
    let writes = s.borrow().buffer_writes();
    assert_eq!(t.poll(id, 4).unwrap_err().fault, Fault::Locality);
    assert_eq!(s.borrow().buffer_writes(), writes);
}
// B02 box 2 slice 1: the kernel anchor fixture keeps serving after a TPM RC
// (an undefined anchor index answers NV_ReadPublic with one) and must still be
// able to release the locality and detach afterwards.
#[test]
fn tpm_error_wipes_the_buffer_and_leaves_the_transport_serving_and_releasable() {
    let (mut t, s) = model();
    ready(&mut t);
    s.borrow_mut().auto_response = Some(header(codec::NO_SESSIONS, 10, 0x18B));
    let mut b = [0; 128];
    let id = t.execute(&startup(&mut b), 3, 20, 5).unwrap();
    assert_eq!(
        t.poll(id, 4),
        Err(Failure {
            fault: Fault::Tpm(0x18B),
            effect: Effect::Completed
        })
    );
    assert!(s.borrow().buffer.iter().all(|x| *x == 0));
    assert_eq!(t.phase(), Phase::Ready);
    s.borrow_mut().auto_response = Some(empty());
    let id = t.execute(&startup(&mut b), 5, 20, 5).unwrap();
    assert_eq!(t.poll(id, 6), Ok(Poll::Complete(Response::Empty)));
    s.borrow_mut().auto_response = Some(header(codec::NO_SESSIONS, 10, 0x18B));
    let id = t.execute(&startup(&mut b), 7, 20, 5).unwrap();
    assert_eq!(t.poll(id, 8).unwrap_err().fault, Fault::Tpm(0x18B));
    let release = t.release(9, 30).unwrap();
    assert!(!t.poll_released(release, 10).unwrap());
    assert!(t.poll_released(release, 11).unwrap());
    assert!(t.detach().is_ok());
    assert_eq!(t.phase(), Phase::Detached);
    assert_eq!(s.borrow().writes(Register::Start, 1), 3);
}
#[test]
fn locality_and_idle_deadlines_never_fake_ack() {
    let (mut t, s) = model();
    s.borrow_mut().locality_ack = false;
    let id = t.acquire(0, 5).unwrap();
    assert!(!t.poll_ready(id, 1).unwrap());
    assert_eq!(t.poll_ready(id, 5).unwrap_err().fault, Fault::Timeout);
    assert_eq!(t.take_late(), Some(0));
    assert_eq!(s.borrow().buffer_writes(), 0);
    let (mut t, s) = model();
    ready(&mut t);
    s.borrow_mut().idle_ack = false;
    let id = t.release(3, 8).unwrap();
    assert!(!t.poll_released(id, 4).unwrap());
    assert_eq!(t.poll_released(id, 8).unwrap_err().fault, Fault::Timeout);
    assert_eq!(t.take_late(), Some(0));
    assert_eq!(s.borrow().writes(Register::LocalityControl, 2), 0);
    assert!(t.detach().is_err());
}
#[test]
fn clock_rollback_and_invalid_deadlines_do_not_enable_work() {
    let (mut t, s) = model();
    let n = s.borrow().trace.len();
    assert!(t.acquire(0, 0).is_err());
    assert!(t.acquire(0, crb::MAX_TICKS + 1).is_err());
    assert_eq!(s.borrow().trace.len(), n);
    ready(&mut t);
    let mut b = [0; 128];
    let id = t.execute(&startup(&mut b), 3, 20, 5).unwrap();
    assert_eq!(
        t.poll(id, 2),
        Err(Failure {
            fault: Fault::Clock,
            effect: Effect::Unknown
        })
    );
    assert!(t.is_quarantined());
}
#[test]
fn all_model_buffer_accesses_stay_in_fixed_device_aperture() {
    let (mut t, s) = model();
    ready(&mut t);
    s.borrow_mut().auto_response = Some(empty());
    let mut b = [0; 128];
    let id = t.execute(&startup(&mut b), 3, 20, 5).unwrap();
    t.poll(id, 4).unwrap();
    for a in &s.borrow().trace {
        match a {
            Access::WriteBuffer(o, n) | Access::ReadBuffer(o, n) => {
                assert!(*n <= 128 && o + n <= BUFFER_SIZE)
            }
            Access::Read(r) => assert!((*r as usize) < 0x80),
            _ => {}
        }
    }
}
#[test]
fn properties_validate_capability_count_order_and_reserved_more_bit() {
    for mode in 0..5 {
        let (mut t, s) = model();
        ready(&mut t);
        let mut body = vec![0];
        body.extend(6u32.to_be_bytes());
        body.extend(2u32.to_be_bytes());
        for (p, v) in [(0x100u32, 0x322e3000u32), (0x11e, 4096)] {
            body.extend(p.to_be_bytes());
            body.extend(v.to_be_bytes());
        }
        match mode {
            0 => {}
            1 => body[0] = 2,
            2 => body[1..5].copy_from_slice(&5u32.to_be_bytes()),
            3 => body[5..9].copy_from_slice(&17u32.to_be_bytes()),
            _ => body[17..21].copy_from_slice(&0x100u32.to_be_bytes()),
        }
        let mut response = header(codec::NO_SESSIONS, (10 + body.len()) as u32, 0);
        response.extend(body);
        s.borrow_mut().auto_response = Some(response);
        let mut b = [0; 128];
        let command = codec::encode(
            Request::Properties {
                first: 0x100,
                count: 2,
            },
            &mut b,
        )
        .unwrap();
        let id = t.execute(&command, 3, 20, 5).unwrap();
        let result = t.poll(id, 4);
        if mode == 0 {
            let Poll::Complete(Response::Properties {
                count,
                values,
                more,
            }) = result.unwrap()
            else {
                panic!()
            };
            assert_eq!(count, 2);
            assert!(!more);
            assert_eq!(values[0].value, 0x322e3000);
            assert_eq!(values[1].property, 0x11e);
        } else {
            assert_eq!(result.unwrap_err().fault, Fault::Protocol);
        }
    }
}
fn public_body(index: u32) -> Vec<u8> {
    let mut b = 14u16.to_be_bytes().to_vec();
    b.extend(index.to_be_bytes());
    b.extend(0xbu16.to_be_bytes());
    b.extend((codec::COUNTER_ATTRIBUTES | 0x20000000).to_be_bytes());
    b.extend(0u16.to_be_bytes());
    b.extend(8u16.to_be_bytes());
    b.extend(34u16.to_be_bytes());
    b.extend(0xbu16.to_be_bytes());
    b.extend([0xa5; 32]);
    b
}
#[test]
fn nv_public_binds_index_counter_attributes_sizes_and_name_algorithm() {
    for mode in 0..6 {
        let (mut t, s) = model();
        ready(&mut t);
        let index = NvIndex::new(0x1000042).unwrap();
        let mut body = public_body(index.raw());
        match mode {
            0 => {}
            1 => body[2..6].copy_from_slice(&0x1000043u32.to_be_bytes()),
            2 => body[8..12].copy_from_slice(&0x40004u32.to_be_bytes()),
            3 => body[12..14].copy_from_slice(&1u16.to_be_bytes()),
            4 => body[14..16].copy_from_slice(&7u16.to_be_bytes()),
            _ => body[18..20].copy_from_slice(&4u16.to_be_bytes()),
        }
        let mut response = header(codec::NO_SESSIONS, (10 + body.len()) as u32, 0);
        response.extend(body);
        s.borrow_mut().auto_response = Some(response);
        let mut b = [0; 128];
        let command = codec::encode(Request::NvReadPublic { index }, &mut b).unwrap();
        let id = t.execute(&command, 3, 20, 5).unwrap();
        let result = t.poll(id, 4);
        if mode == 0 {
            let Poll::Complete(Response::NvPublic {
                index: actual,
                name,
                ..
            }) = result.unwrap()
            else {
                panic!()
            };
            assert_eq!(actual, index);
            assert_eq!(&name[2..], &[0xa5; 32]); /* Name bytes are opaque; this codec deliberately performs no digest authentication. */
        } else {
            assert_eq!(result.unwrap_err().fault, Fault::Protocol);
        }
    }
}
#[test]
fn nv_increment_success_requires_empty_session_parameters() {
    for nonempty in [false, true] {
        let (mut t, s) = model();
        ready(&mut t);
        s.borrow_mut().auto_response = Some(session(if nonempty { &[0] } else { &[] }));
        let mut b = [0; 128];
        let command = codec::encode(
            Request::NvIncrement {
                index: NvIndex::new(0x1000042).unwrap(),
                auth: codec::Auth::Password(Password::new(&[0x55; 32]).unwrap()),
            },
            &mut b,
        )
        .unwrap();
        let id = t.execute(&command, 3, 20, 5).unwrap();
        let result = t.poll(id, 4);
        if nonempty {
            assert_eq!(result.unwrap_err().fault, Fault::Protocol);
        } else {
            assert_eq!(result, Ok(Poll::Complete(Response::Empty)));
        }
    }
}

/// Random bytes are key material: they leave only through `poll_raw`, and an
/// answer that is longer than asked or badly framed ends the transport.
#[test]
fn random_bytes_complete_only_through_poll_raw_and_never_exceed_the_request() {
    let answer = |data: &[u8]| {
        let body = tpm2b(data);
        let mut bytes = header(codec::NO_SESSIONS, (10 + body.len()) as u32, 0);
        bytes.extend(body);
        bytes
    };
    let mut b = [0; codec::MAX_COMMAND];
    for count in [0, codec::MAX_RANDOM as u8 + 1, u8::MAX] {
        let request = Request::GetRandom { count };
        assert_eq!(
            codec::encode(request, &mut b).err(),
            Some(codec::Error::Input)
        );
    }
    for length in [0, 1, 31, 32] {
        let good = answer(&vec![0x37; length]);
        let (mut t, s) = model();
        ready(&mut t);
        let command = codec::encode(Request::GetRandom { count: 32 }, &mut b).unwrap();
        assert_eq!(
            command.bytes(),
            [0x80, 1, 0, 0, 0, 12, 0, 0, 1, 0x7b, 0, 32]
        );
        s.borrow_mut().auto_response = Some(good.clone());
        let id = t.execute(&command, 3, 20, 5).unwrap();
        assert_eq!(t.poll(id, 4).unwrap_err().fault, Fault::State);
        let mut out = [0xa5; MAX_RESPONSE];
        let complete = t.poll_raw(id, 4, &mut out);
        assert_eq!(complete, Ok(RawPoll::Complete(good.len())));
        assert_eq!(
            command.decode_random(&out[..good.len()]),
            Ok(&vec![0x37; length][..])
        );
        assert!(s.borrow().buffer.iter().all(|x| *x == 0));
    }
    let mut long_tail = answer(&[0x37; 8]);
    long_tail.push(0);
    long_tail[5] += 1;
    for bad in [answer(&[0x37; 9]), long_tail] {
        let (mut t, s) = model();
        ready(&mut t);
        let command = codec::encode(Request::GetRandom { count: 8 }, &mut b).unwrap();
        s.borrow_mut().auto_response = Some(bad);
        let id = t.execute(&command, 3, 20, 5).unwrap();
        let mut out = [0xa5; MAX_RESPONSE];
        let failure = t.poll_raw(id, 4, &mut out).unwrap_err();
        assert_eq!(failure.fault, Fault::Protocol);
        assert_eq!(out, [0xa5; MAX_RESPONSE]);
        assert!(t.is_quarantined());
    }
}

#[test]
fn only_a_warning_that_asks_for_the_command_again_may_be_followed_by_it() {
    use nieuw_os_tpm_crb::codec::asks_again;
    let again: Vec<u32> = (0..0x1000).filter(|code| asks_again(*code)).collect();
    assert_eq!(again, [0x908, 0x90a, 0x922]);
}

#[test]
fn a_command_is_sent_again_only_while_the_tpm_asks_and_not_for_ever() {
    use nieuw_os_tpm_crb::codec::{until_answered, RESENDS};
    let run = |codes: &[Result<u32, ()>]| {
        let (mut sent, mut waits) = (0, 0);
        let end = until_answered(
            || {
                sent += 1;
                codes[(sent - 1).min(codes.len() - 1)]
            },
            || waits += 1,
        );
        (end, sent, waits)
    };
    for again in [0x908, 0x90a, 0x920, 0x922] {
        assert_eq!(run(&[Ok(again), Ok(again), Ok(0)]), (Ok(0), 3, 2));
        assert_eq!(
            run(&[Ok(again), Err(())]),
            (Err(()), 2, 1),
            "a failed transport ends it"
        );
        let all = RESENDS as usize;
        assert_eq!(run(&[Ok(again)]), (Ok(again), all + 1, all), "the limit");
    }
    // An answer, a wrong password and the lockout must never lead to a second try.
    for answer in [0, 0x98e, 0x921, 0x101] {
        assert_eq!(run(&[Ok(answer), Ok(0)]), (Ok(answer), 1, 0));
    }
}

/// Interface register of a TPM: active, supported and selected CRB, with the rest free.
fn interface(version: u32, localities: bool, bypass: bool) -> u32 {
    0x24001 | version << 4 | (localities as u32) << 8 | (bypass as u32) << 9
}
#[test]
fn every_crb_of_the_profile_serves_and_goes_idle_between_two_commands() {
    for id in [0x10, 0x11, 0x12, 0x13, 0x20, 0x21, 0x22, 0x23]
        .map(|x: u32| interface(x >> 4, x & 1 != 0, x & 2 != 0))
    {
        for size in [MAX_RESPONSE, BUFFER_SIZE] {
            let (mut t, s) = model();
            s.borrow_mut().set(Register::InterfaceId, id);
            s.borrow_mut().set(Register::CommandSize, size as u32);
            s.borrow_mut().set(Register::ResponseSize, size as u32);
            ready(&mut t);
            // An answer that stayed would give the second command the first one's error.
            for (now, rc) in [(3, 0x18b), (5, 0)] {
                s.borrow_mut().auto_response = Some(header(codec::NO_SESSIONS, 10, rc));
                s.borrow_mut().trace.clear();
                let mut b = [0; 128];
                let id = t.execute(&startup(&mut b), now, 20, 5).unwrap();
                match t.poll(id, now + 1) {
                    Ok(Poll::Complete(Response::Empty)) => assert_eq!(rc, 0),
                    Err(error) => assert_eq!(error.fault, Fault::Tpm(rc)),
                    other => panic!("{other:?}"),
                }
                assert_eq!(s.borrow().writes(Register::ControlRequest, 2), 1);
                assert_eq!(s.borrow().tpm, Tpm::Ready);
                assert!(s.borrow().buffer[..size].iter().all(|x| *x == 0));
            }
            let release = t.release(7, 30).unwrap();
            while !t.poll_released(release, 8).unwrap() {}
            assert!(t.detach().is_ok());
        }
    }
}
#[test]
fn another_interface_or_a_buffer_of_another_size_is_refused() {
    for id in [
        interface(0, false, false),
        interface(3, false, false),
        interface(1, false, false) & !0x4000,
        interface(1, false, false) & !0x20000,
        interface(1, false, false) | 0x40000,
        u32::MAX,
    ] {
        let (mut t, s) = model();
        s.borrow_mut().set(Register::InterfaceId, id);
        assert_eq!(t.acquire(0, 100).unwrap_err().fault, Fault::Unsupported);
    }
    for (command, response) in [
        (MAX_RESPONSE - 1, MAX_RESPONSE - 1),
        (BUFFER_SIZE + 1, BUFFER_SIZE + 1),
        (MAX_RESPONSE, BUFFER_SIZE),
    ] {
        let (mut t, s) = model();
        s.borrow_mut().set(Register::CommandSize, command as u32);
        s.borrow_mut().set(Register::ResponseSize, response as u32);
        let ticket = t.acquire(0, 100).unwrap();
        assert_eq!(t.poll_ready(ticket, 1).unwrap_err().fault, Fault::Buffer);
    }
    // One that changes while it is in use is another device.
    for (register, value) in [
        (Register::InterfaceId, interface(2, false, false)),
        (Register::CommandSize, MAX_RESPONSE as u32),
    ] {
        let (mut t, s) = model();
        ready(&mut t);
        s.borrow_mut().set(register, value);
        s.borrow_mut().set(Register::ResponseSize, s_size(register));
        let mut b = [0; 128];
        assert!(t.execute(&startup(&mut b), 3, 20, 5).is_err());
        assert!(t.is_quarantined());
        assert_eq!(s.borrow().writes(Register::Start, 1), 0);
    }
}
fn s_size(register: Register) -> u32 {
    match register {
        Register::CommandSize => MAX_RESPONSE as u32,
        _ => BUFFER_SIZE as u32,
    }
}
#[test]
fn an_answer_waits_until_the_tpm_can_take_the_next_command() {
    let run = |step: fn(&mut Transport<Model>, &Rc<RefCell<State>>, Ticket)| {
        let (mut t, s) = model();
        ready(&mut t);
        s.borrow_mut().auto_response = Some(empty());
        s.borrow_mut().idle_ack = false;
        let mut b = [0; 128];
        let id = t.execute(&startup(&mut b), 3, 20, 5).unwrap();
        assert_eq!(t.poll(id, 4), Ok(Poll::Pending));
        assert_eq!(t.phase(), Phase::Finishing);
        assert!(t.execute(&startup(&mut b), 4, 20, 5).is_err());
        step(&mut t, &s, id);
    };
    // It answers late, first for Idle and then for Ready.
    run(|t, s, id| {
        s.borrow_mut().ready_ack = false;
        s.borrow_mut().set(Register::ControlRequest, 0);
        s.borrow_mut().set(Register::ControlStatus, 2);
        s.borrow_mut().tpm = Tpm::Idle;
        assert_eq!(t.poll(id, 5), Ok(Poll::Pending));
        s.borrow_mut().ready_ack = true;
        s.borrow_mut().set(Register::ControlRequest, 0);
        s.borrow_mut().set(Register::ControlStatus, 0);
        s.borrow_mut().tpm = Tpm::Ready;
        assert_eq!(t.poll(id, 6), Ok(Poll::Complete(Response::Empty)));
        assert_eq!(t.take_late(), None);
    });
    // It never answers.
    run(|t, _, id| {
        assert_eq!(t.poll(id, 8), Ok(Poll::Pending));
        let error = t.poll(id, 9).unwrap_err();
        assert_eq!(
            (error.fault, error.effect),
            (Fault::Timeout, Effect::Unknown)
        );
        assert_eq!(t.take_late(), Some(0x144));
        assert!(t.is_quarantined());
    });
    // The caller gives up: nothing is left to cancel in the TPM, and the answer is dropped.
    run(|t, s, id| {
        t.cancel(id, 5).unwrap();
        assert_eq!(s.borrow().writes(Register::Cancel, 1), 0);
        s.borrow_mut().idle_ack = true;
        s.borrow_mut().set(Register::ControlRequest, 0);
        s.borrow_mut().set(Register::ControlStatus, 2);
        s.borrow_mut().tpm = Tpm::Idle;
        assert_eq!(t.poll(id, 6).unwrap_err().fault, Fault::Cancelled);
        assert_eq!(t.phase(), Phase::Ready);
    });
}

#[test]
fn a_locality_that_changes_between_two_reads_is_only_waited_for() {
    let (mut t, s) = model();
    s.borrow_mut().locality_ack = false;
    let ticket = t.acquire(0, 100).unwrap();
    s.borrow_mut().late_locality = true;
    assert_eq!(t.poll_ready(ticket, 1), Ok(false));
    assert_eq!(t.poll_ready(ticket, 2), Ok(true));
    s.borrow_mut().release_ack = false;
    let release = t.release(3, 30).unwrap();
    assert_eq!(t.poll_released(release, 4), Ok(false));
    s.borrow_mut().late_locality = true;
    assert_eq!(t.poll_released(release, 5), Ok(false));
    assert_eq!(t.poll_released(release, 6), Ok(true));
    // Before any request there is nothing to wait for: another locality is at work.
    let (mut t, s) = model();
    s.borrow_mut().set(Register::LocalityState, 0x82);
    assert_eq!(t.acquire(0, 100).unwrap_err().fault, Fault::Locality);
    assert_eq!(s.borrow().writes(Register::LocalityControl, 1), 0);
}
#[test]
fn an_old_response_of_an_earlier_owner_is_discarded_before_the_first_command() {
    for bypass in [false, true] {
        let (mut t, s) = model();
        s.borrow_mut()
            .set(Register::InterfaceId, interface(2, true, bypass));
        s.borrow_mut().set(Register::ControlStatus, 0);
        s.borrow_mut().complete(&empty());
        ready(&mut t);
        assert_eq!(s.borrow().tpm, Tpm::Ready);
        s.borrow_mut().auto_response = Some(header(codec::NO_SESSIONS, 10, 0x18b));
        let mut b = [0; 128];
        let id = t.execute(&startup(&mut b), 3, 20, 5).unwrap();
        assert_eq!(t.poll(id, 4).unwrap_err().fault, Fault::Tpm(0x18b));
    }
}
#[test]
fn ready_and_idle_need_the_cleared_request_and_the_status() {
    // The last request, after the zeros, changes nothing but its own bit.
    let (mut t, s) = model();
    s.borrow_mut().readies = 1;
    let ticket = t.acquire(0, 100).unwrap();
    assert_eq!(t.poll_ready(ticket, 1), Ok(false));
    assert_eq!(s.borrow().writes(Register::ControlRequest, 1), 2);
    assert_eq!(t.poll_ready(ticket, 2), Ok(false));
    s.borrow_mut().set(Register::ControlRequest, 0);
    s.borrow_mut().tpm = Tpm::Ready;
    assert_eq!(t.poll_ready(ticket, 3), Ok(true));
    // A cleared request without Idle is no release yet.
    s.borrow_mut().idle_ack = false;
    let release = t.release(4, 30).unwrap();
    s.borrow_mut().set(Register::ControlRequest, 0);
    assert_eq!(t.poll_released(release, 5), Ok(false));
    assert_eq!(s.borrow().writes(Register::LocalityControl, 2), 0);
}
#[test]
fn a_locality_lost_after_the_answer_gives_no_answer() {
    let (mut t, s) = model();
    ready(&mut t);
    s.borrow_mut().auto_response = Some(empty());
    s.borrow_mut().idle_ack = false;
    let mut b = [0; 128];
    let id = t.execute(&startup(&mut b), 3, 20, 5).unwrap();
    assert_eq!(t.poll(id, 4), Ok(Poll::Pending));
    s.borrow_mut().set(Register::LocalityState, 0x80);
    s.borrow_mut().set(Register::LocalityStatus, 0);
    assert_eq!(t.poll(id, 5).unwrap_err().fault, Fault::Locality);
}
