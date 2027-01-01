//! Sign-in's side of KEY1 against the process, and the process against a simulated or a hostile key.

use ctap_core::hid::PACKET;
use ctap_core::message::{status, Permission, PinProtocol, Point};
use security_key_core::ask::{Answer, Ask, MAX};
use security_key_core::service::{End, Gone, Port, Service, OPENING, SILENCE, TOUCH};
use security_key_core::wire::{self, Fault, Frame, State, View};
use security_key_simulator::{half_hash, prove, signed, Faults, SecurityKey, Shared};
use std::hash::{BuildHasher, RandomState};
use std::sync::LazyLock;

/// The same key in each test, and another one in each run.
static SEED: LazyLock<[u8; 32]> = LazyLock::new(random);

fn random() -> [u8; 32] {
    let part = || RandomState::new().hash_one(0).to_be_bytes();
    [part(), part(), part(), part()]
        .concat()
        .try_into()
        .unwrap()
}

const PIN: &str = "271828";
const HASH: [u8; 32] = [0x5a; 32];

/// A device that answers each packet, or speaks by itself when it gets nothing.
type Device = Box<dyn FnMut(Option<&[u8; PACKET]>) -> Option<[u8; PACKET]>>;

enum Plug {
    Nothing,
    Key(Box<SecurityKey>),
    Device(Device),
    /// Takes no packet.
    Stuck,
}

struct Socket {
    number: u64,
    plug: Plug,
    waiting: Option<[u8; PACKET]>,
}

impl Port for Socket {
    fn open(&mut self, after: u64) -> Option<u64> {
        (!matches!(self.plug, Plug::Nothing) && self.number > after).then_some(self.number)
    }

    fn send(&mut self, key: u64, packet: &[u8; PACKET]) -> Result<bool, Gone> {
        if key != self.number {
            return Err(Gone);
        }
        match &mut self.plug {
            Plug::Nothing => return Err(Gone),
            Plug::Stuck => return Ok(false),
            Plug::Key(key) => key.push(packet),
            Plug::Device(device) => self.waiting = device(Some(packet)),
        }
        Ok(true)
    }

    fn receive(&mut self, key: u64) -> Result<Option<[u8; PACKET]>, Gone> {
        if key != self.number {
            return Err(Gone);
        }
        match &mut self.plug {
            Plug::Nothing => Err(Gone),
            Plug::Stuck => Ok(None),
            Plug::Key(key) => Ok(key.receive()),
            Plug::Device(device) => Ok(self.waiting.take().or_else(|| device(None))),
        }
    }
}

struct SignIn {
    service: Service,
    socket: Socket,
    now: u64,
    request: u64,
}

impl SignIn {
    fn new(plug: Plug) -> Self {
        let mut this = Self {
            service: Service::new(0),
            socket: Socket {
                number: 7,
                plug,
                waiting: None,
            },
            now: 1_000,
            request: 0,
        };
        this.seed();
        this
    }

    fn seed(&mut self) {
        let seed = RandomState::new().hash_one(0).to_be_bytes();
        assert_eq!(self.send(wire::SEED, &[&seed]).0, wire::OK);
    }

    fn with(faults: Faults) -> Self {
        let mut this = Self::new(Plug::Key(Box::new(SecurityKey::new(
            *SEED,
            Some(PIN),
            faults,
        ))));
        assert_eq!(this.settle().state, State::Ready);
        this
    }

    fn key(&mut self) -> &mut SecurityKey {
        match &mut self.socket.plug {
            Plug::Key(key) => key,
            _ => panic!("no simulated key"),
        }
    }

    fn tick(&mut self) -> Result<(), End> {
        self.now += 1;
        if let (0, Plug::Key(key)) = (self.now % 10, &mut self.socket.plug) {
            key.keep_waiting();
        }
        self.service.step(self.now, &mut self.socket)
    }

    fn send(&mut self, op: u8, parts: &[&[u8]]) -> (i32, Vec<u8>) {
        self.request += 1;
        let frame = wire::write(op, self.request, 0, parts).unwrap();
        let reply = self.service.handle(&frame, self.now).unwrap();
        let reply = wire::read(&reply).unwrap();
        assert_eq!((reply.op, reply.request), (op | wire::REPLY, self.request));
        (reply.status, reply.body.to_vec())
    }

    fn poll(&mut self) -> (View, Vec<u8>) {
        let mut result = Vec::new();
        loop {
            let offset = (result.len() as u16).to_le_bytes();
            let (status, body) = self.send(wire::POLL, &[&offset]);
            assert_eq!(status, wire::OK);
            let (view, page) = body.split_first_chunk().unwrap();
            let view = View::read(view).unwrap();
            result.extend(page);
            if result.len() == view.total {
                return (view, result);
            }
            assert!(!page.is_empty());
        }
    }

    fn put(&mut self, ask: &Ask<'_>) -> i32 {
        let mut bytes = [0; MAX];
        let total = ask.write(&mut bytes).unwrap();
        for (n, part) in bytes[..total].chunks(wire::PART).enumerate() {
            let offset = ((n * wire::PART) as u16).to_le_bytes();
            let key = self.socket.number.to_le_bytes();
            let total = (total as u16).to_le_bytes();
            let (status, _) = self.send(wire::PUT, &[&key, &offset, &total, part]);
            if status != wire::OK {
                return status;
            }
        }
        wire::OK
    }

    /// Runs until nothing is under way.
    fn settle(&mut self) -> View {
        for _ in 0..2 * OPENING {
            self.tick().unwrap();
            let (view, _) = self.poll();
            if !matches!(
                view.state,
                State::Empty | State::Opening | State::Working | State::Touch
            ) {
                return view;
            }
        }
        panic!("it never ends");
    }

    /// Asks, and touches the key when it wants that. An error is the reason of the key.
    fn ask(&mut self, ask: &Ask<'_>) -> Result<Vec<u8>, u8> {
        assert_eq!(self.put(ask), wire::OK);
        loop {
            self.tick().unwrap();
            let (view, result) = self.poll();
            match view.state {
                State::Working => {}
                State::Touch => self.key().touch(),
                State::Done => return Ok(result),
                State::Refused => return Err(view.code),
                state => panic!("{state:?}"),
            }
        }
    }

    fn agree(&mut self, protocol: PinProtocol) -> (Shared, Point) {
        let result = self.ask(&Ask::Agree { protocol }).unwrap();
        match Answer::read(&result) {
            Some(Answer::Agree(point)) => Shared::with(protocol, &point),
            other => panic!("{other:?}"),
        }
    }

    fn token(&mut self, protocol: PinProtocol, make: bool, pin: &str) -> Result<Vec<u8>, u8> {
        let (shared, point) = self.agree(protocol);
        let result = self.ask(&Ask::Token {
            protocol,
            permission: if make {
                Permission::MakeCredential
            } else {
                Permission::GetAssertion
            },
            point,
            pin_hash: &shared.encrypt(&half_hash(pin), random()),
        })?;
        match Answer::read(&result) {
            Some(Answer::Token(token)) => Ok(shared.decrypt(token).unwrap()),
            other => panic!("{other:?}"),
        }
    }

    fn register(&mut self, protocol: PinProtocol) -> (Vec<u8>, Point) {
        let token = self.token(protocol, true, PIN).unwrap();
        let result = self.ask(&Ask::Make {
            protocol,
            hash: &HASH,
            user: &[3; 32],
            mac: &prove(protocol, &token, &HASH),
        });
        match Answer::read(&result.unwrap()) {
            Some(Answer::Made {
                touched: true,
                verified: true,
                copyable: false,
                hmac_secret: true,
                protect: 2,
                public_key,
                credential,
                ..
            }) => (credential.to_vec(), public_key),
            other => panic!("{other:?}"),
        }
    }

    fn secret(
        &mut self,
        protocol: PinProtocol,
        credential: &[u8],
        public: &Point,
        pin: bool,
    ) -> Vec<u8> {
        let proof = if pin {
            let token = self.token(protocol, false, PIN).unwrap();
            prove(protocol, &token, &HASH)
        } else {
            Vec::new()
        };
        let (shared, point) = self.agree(protocol);
        let salts = shared.encrypt(&[[1; 32], [2; 32]].concat(), random());
        let result = self
            .ask(&Ask::Secret {
                protocol,
                hash: &HASH,
                credential,
                point,
                salts: &salts,
                mac: &shared.authenticate(&salts),
                proof: &proof,
            })
            .unwrap();
        match Answer::read(&result) {
            Some(Answer::Asserted {
                data,
                signature,
                secret,
            }) => {
                assert!(signed(public, data, &HASH, signature));
                shared.decrypt(secret).unwrap()
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn it_registers_recognises_and_opens() {
    for only_protocol_one in [false, true] {
        for old_token in [false, true] {
            let mut sign_in = SignIn::with(Faults {
                only_protocol_one,
                old_token,
                ..Faults::default()
            });
            let info = sign_in.poll().0.info;
            assert!(info.ctap2 && info.hmac_secret && info.cred_protect);
            assert_eq!(info.client_pin, Some(true));
            assert_eq!(info.pin_uv_auth_token, !old_token);
            let protocol = info.protocol().unwrap();
            assert_eq!(protocol == PinProtocol::One, only_protocol_one);

            let (credential, public) = sign_in.register(protocol);
            let first = sign_in.secret(protocol, &credential, &public, true);
            assert_ne!(
                first,
                sign_in.secret(protocol, &credential, &public, false),
                "without the PIN"
            );

            // A new start: another process and another number.
            sign_in.key().plug_in();
            sign_in.socket.number = 8;
            assert_eq!(sign_in.tick(), Err(End { after: 0 }));
            sign_in.service = Service::new(0);
            sign_in.seed();
            sign_in.settle();
            let recognised = sign_in.ask(&Ask::Recognise {
                hash: &HASH,
                credential: &credential,
            });
            match Answer::read(&recognised.unwrap()) {
                Some(Answer::Asserted {
                    data,
                    signature,
                    secret: [],
                }) => assert!(signed(&public, data, &HASH, signature)),
                other => panic!("{other:?}"),
            }
            assert_eq!(
                sign_in.ask(&Ask::Recognise {
                    hash: &HASH,
                    credential: &[1; 32],
                }),
                Err(status::NO_CREDENTIALS)
            );
            assert_eq!(sign_in.secret(protocol, &credential, &public, true), first);
        }
    }
}

#[test]
fn a_wrong_pin_is_refused_and_counted() {
    let mut sign_in = SignIn::with(Faults::default());
    assert_eq!(
        sign_in.token(PinProtocol::Two, false, "999999"),
        Err(status::PIN_INVALID)
    );
    assert_eq!(sign_in.ask(&Ask::Retries), Ok(vec![1, 7, 0]));
}

fn wait_for_touch() -> SignIn {
    let mut sign_in = SignIn::with(Faults::default());
    let (credential, _) = sign_in.register(PinProtocol::Two);
    let (shared, point) = sign_in.agree(PinProtocol::Two);
    let salts = shared.encrypt(&[1; 32], random());
    let ask = Ask::Secret {
        protocol: PinProtocol::Two,
        hash: &HASH,
        credential: &credential,
        point,
        salts: &salts,
        mac: &shared.authenticate(&salts),
        proof: &[],
    };
    assert_eq!(sign_in.put(&ask), wire::OK);
    while sign_in.poll().0.state != State::Touch {
        sign_in.tick().unwrap();
    }
    assert_eq!(sign_in.put(&Ask::Retries), wire::BUSY);
    sign_in
}

#[test]
fn a_question_ends_when_sign_in_or_the_clock_says_so() {
    let mut sign_in = wait_for_touch();
    let key = sign_in.socket.number.to_le_bytes();
    assert_eq!(sign_in.send(wire::NEXT, &[&key]).0, wire::BUSY);
    assert_eq!(sign_in.send(wire::CANCEL, &[&key]).0, wire::OK);
    let start = sign_in.now;
    let view = sign_in.settle();
    assert_eq!(
        (view.state, view.code),
        (State::Refused, status::KEEPALIVE_CANCEL)
    );
    assert!(sign_in.now - start < 5);
    // The key still works.
    assert!(sign_in.ask(&Ask::Retries).is_ok());

    let mut sign_in = wait_for_touch();
    let start = sign_in.now;
    let view = sign_in.settle();
    assert_eq!(
        (view.state, view.code),
        (State::Refused, status::KEEPALIVE_CANCEL)
    );
    assert!((TOUCH - 200..TOUCH + 5).contains(&(sign_in.now - start)));
}

#[test]
fn a_key_that_leaves_ends_the_process() {
    let mut sign_in = wait_for_touch();
    sign_in.socket.plug = Plug::Nothing;
    assert_eq!(sign_in.tick(), Err(End { after: 0 }));

    let mut sign_in = SignIn::with(Faults::default());
    let old = [
        &6_u64.to_le_bytes()[..],
        &0_u16.to_le_bytes(),
        &1_u16.to_le_bytes(),
        &[1],
    ]
    .concat();
    assert_eq!(sign_in.send(wire::PUT, &[&old]).0, wire::UNAVAILABLE);
    let key = sign_in.socket.number.to_le_bytes();
    assert_eq!(sign_in.send(wire::NEXT, &[&key]).0, wire::OK);
    assert_eq!(sign_in.tick(), Err(End { after: 7 }));
    sign_in.service = Service::new(7);
    sign_in.seed();
    sign_in.tick().unwrap();
    assert_eq!(sign_in.poll().0.state, State::Empty);
    assert_eq!(sign_in.put(&Ask::Retries), wire::UNAVAILABLE);
}

#[test]
fn no_key_is_taken_before_the_random_bytes_came() {
    let key = SecurityKey::new(*SEED, Some(PIN), Faults::default());
    let mut sign_in = SignIn::new(Plug::Key(Box::new(key)));
    sign_in.service = Service::new(0);
    for wrong in [&[][..], &[1; 7], &[1; 9]] {
        assert_eq!(sign_in.send(wire::SEED, &[wrong]).0, wire::INVALID);
    }
    for _ in 0..SILENCE {
        sign_in.tick().unwrap();
        assert_eq!(sign_in.poll().0.state, State::Empty);
    }
    sign_in.seed();
    assert_eq!(sign_in.send(wire::SEED, &[&[1; 8]]).0, wire::BUSY, "once");
    assert_eq!(sign_in.settle().state, State::Ready);
}

fn broken(plug: Plug) -> (Fault, u64) {
    let mut sign_in = SignIn::new(plug);
    let start = sign_in.now;
    let view = sign_in.settle();
    assert_eq!(view.state, State::Broken);
    assert_eq!(sign_in.put(&Ask::Retries), wire::UNAVAILABLE);
    let fault = [Fault::Old, Fault::Silent, Fault::Nonsense]
        .into_iter()
        .find(|fault| *fault as u8 == view.code);
    (fault.unwrap(), sign_in.now - start)
}

/// The answer to `INIT` of a key that speaks CTAP2 when `flags` says so.
fn opened(packet: &[u8; PACKET], flags: u8) -> [u8; PACKET] {
    let mut answer = *packet;
    answer[6] = 17;
    answer[15..19].copy_from_slice(&[0, 0, 0, 1]);
    answer[19..24].copy_from_slice(&[2, 0, 0, 0, flags]);
    answer
}

#[test]
fn a_bad_key_costs_only_time() {
    let (fault, time) = broken(Plug::Stuck);
    assert_eq!(fault, Fault::Silent);
    assert!(time <= SILENCE + 5);

    // Packets for another channel, or answers to another question, without end.
    for other in [[9; PACKET], opened(&[0xff; PACKET], 4)] {
        let mut other = other;
        if other[0] == 0xff {
            other[4..8].copy_from_slice(&[0x86, 0, 17, 0]);
        }
        let (fault, time) = broken(Plug::Device(Box::new(move |_| Some(other))));
        assert_eq!(fault, Fault::Silent);
        assert!(time <= SILENCE + 5);
    }

    let old = |packet: Option<&[u8; PACKET]>| packet.map(|packet| opened(packet, 0));
    assert_eq!(broken(Plug::Device(Box::new(old))).0, Fault::Old);

    // Says for ever that it works.
    let busy = |packet: Option<&[u8; PACKET]>| match packet {
        Some(packet) if packet[4] == 0x86 => Some(opened(packet, 4)),
        _ => {
            let mut wait = [0; PACKET];
            wait[..8].copy_from_slice(&[0, 0, 0, 1, 0xbb, 0, 1, 1]);
            Some(wait)
        }
    };
    let (fault, time) = broken(Plug::Device(Box::new(busy)));
    assert_eq!(fault, Fault::Silent);
    assert!(time <= TOUCH + SILENCE + 5);
}

#[test]
fn a_key_that_is_busy_for_an_earlier_process_gets_time() {
    // The channel is free after `refusals` answers.
    let device = |mut refusals: u32| -> Device {
        let mut key = SecurityKey::new(*SEED, Some(PIN), Faults::default());
        let mut numbers = Vec::new();
        Box::new(move |packet| {
            if let Some(packet) = packet.filter(|packet| packet[4] == 0x86) {
                let number: [u8; 8] = packet[7..15].try_into().unwrap();
                assert!(!numbers.contains(&number), "each opening has its own");
                numbers.push(number);
            }
            match packet {
                Some(packet) if packet[4] != 0x86 && refusals > 0 => {
                    refusals -= 1;
                    let mut busy = [0; PACKET];
                    busy[..4].copy_from_slice(&packet[..4]);
                    busy[4..8].copy_from_slice(&[0xbf, 0, 1, 6]);
                    Some(busy)
                }
                Some(packet) => {
                    key.push(packet);
                    key.receive()
                }
                None => key.receive(),
            }
        })
    };
    let mut sign_in = SignIn::new(Plug::Device(device(500)));
    assert_eq!(sign_in.settle().state, State::Ready);
    let (fault, time) = broken(Plug::Device(device(u32::MAX)));
    assert_eq!(fault, Fault::Nonsense);
    assert!(time <= OPENING + 5);
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn damaged_packets_and_messages_never_stop_it() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for _ in 0..300 {
        let mut key = SecurityKey::new(*SEED, Some(PIN), Faults::default());
        let mut damage = Random(random.next() | 1);
        let device = move |packet: Option<&[u8; PACKET]>| {
            if let Some(packet) = packet {
                key.push(packet);
            }
            let mut answer = key.receive()?;
            if damage.next() % 8 == 0 {
                answer[(damage.next() % 64) as usize] ^= 1 << (damage.next() % 8);
            }
            Some(answer)
        };
        let mut sign_in = SignIn::new(Plug::Device(Box::new(device)));
        for _ in 0..200 {
            sign_in.tick().unwrap();
            let mut frame: Frame = [0; wire::SIZE];
            let length = random.next() % 40;
            frame[..4].copy_from_slice(&[(random.next() % 7) as u8, 1, length as u8, 0]);
            for byte in &mut frame[16..16 + length as usize] {
                *byte = (random.next() % 9) as u8;
            }
            if random.next() % 2 == 0 {
                frame[16..24].copy_from_slice(&[7, 0, 0, 0, 0, 0, 0, 0]);
            }
            // Leaving the key is a valid wish, so it is not in this test.
            if frame[0] != wire::NEXT {
                sign_in.service.handle(&frame, sign_in.now);
            }
            sign_in.put(&Ask::Agree {
                protocol: PinProtocol::Two,
            });
            sign_in.poll();
        }
    }
}

#[test]
fn only_the_exact_layout_is_accepted() {
    let point = Point {
        x: [1; 32],
        y: [2; 32],
    };
    let ask = Ask::Secret {
        protocol: PinProtocol::Two,
        hash: &HASH,
        credential: &[8; 255],
        point,
        salts: &[1; 80],
        mac: &[2; 32],
        proof: &[3; 32],
    };
    let mut bytes = [0; MAX];
    let length = ask.write(&mut bytes).unwrap();
    assert_eq!(Ask::read(&bytes[..length]), Some(ask));
    for cut in 0..length {
        assert_eq!(Ask::read(&bytes[..cut]), None);
    }
    assert_eq!(Ask::read(&bytes[..length + 1]), None);

    let answer = Answer::Asserted {
        data: &[1; 160],
        signature: &[2; 72],
        secret: &[3; 80],
    };
    let length = answer.write(&mut bytes).unwrap();
    assert_eq!(Answer::read(&bytes[..length]), Some(answer));
    for cut in 0..length {
        assert_eq!(Answer::read(&bytes[..cut]), None);
    }
    // One byte more than the limit, and right otherwise.
    let long = Answer::Asserted {
        data: &[1; 161],
        signature: &[2; 72],
        secret: &[3; 80],
    };
    let length = long.write(&mut bytes).unwrap();
    assert_eq!(Answer::read(&bytes[..length]), None);

    let mut sign_in = SignIn::with(Faults::default());
    // A field of the wrong length for the protocol.
    let wrong = Ask::Token {
        protocol: PinProtocol::Two,
        permission: Permission::GetAssertion,
        point,
        pin_hash: &[1; 16],
    };
    assert_eq!(sign_in.put(&wrong), wire::INVALID);
    let key = 7_u64.to_le_bytes();
    for (offset, total, bytes) in [
        (0_u16, 0_u16, &[][..]),
        (0, 513, &[1]),
        (0, 1, &[1, 1]),
        (1, 2, &[1]),
        (u16::MAX, u16::MAX, &[1]),
    ] {
        let parts: [&[u8]; 4] = [&key, &offset.to_le_bytes(), &total.to_le_bytes(), bytes];
        assert_eq!(sign_in.send(wire::PUT, &parts).0, wire::INVALID);
    }
    assert_eq!(sign_in.send(wire::POLL, &[&[1, 0]]).0, wire::INVALID);
    assert_eq!(sign_in.send(9, &[&key]).0, wire::INVALID);
}
