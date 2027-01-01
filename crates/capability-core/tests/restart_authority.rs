//! No right survives the exit and replacement of a process, a close or a
//! revocation. Every sequence of at most `DEPTH` operations, each with any
//! handle that was ever issued, runs on the real engine for each kind of object,
//! next to an independent ledger of those handles. After each step every one of
//! them is tried under every process that ever existed; only what the ledger
//! still holds may work. A refused step must leave the engine as it was.
//!
//! Bounded: three processes, two of which create, one object kind at a time and
//! one right of each kind. Only endpoints and block devices can be passed on
//! and revoked; for the other kinds both must be refused. Not covered: `derive`,
//! a handle in a message while its process ends (`exhaustive_revocation.rs` has
//! messages, but no exit) and the kernel code that calls the engine.
use capability_core::*;
use std::collections::BTreeSet;

const DEPTH: usize = 5;
const PASSED: u64 = DERIVE | TRANSFER | REVOKE;

struct Kind {
    name: &'static str,
    /// Objects that may exist at a time, as far as this test can reach it.
    max: usize,
    right: u64,
    create: fn(&mut Engine, u64, u64) -> Result<u64, Error>,
    works: fn(&mut Engine, u64, u64) -> bool,
}
/// Always registered, in no session and without any handle.
const WITNESS: u64 = 1;
/// Holds the session that the brokers of the assist rights belong to.
const SERVICE: u64 = 2;

macro_rules! kind {
    ($name:literal, $max:expr, $right:expr, $create:expr, $works:expr) => {
        Kind {
            name: $name,
            max: $max,
            right: $right,
            create: $create,
            works: $works,
        }
    };
}
#[rustfmt::skip]
const KINDS: [Kind; 18] = [
    kind!("endpoint", 8, SEND, |e, p, _| e.create_endpoint(p), |e, p, h| e.check_endpoint(p, h, SEND).is_ok()),
    kind!("block", MAX_BLOCK_DEVICES, BLOCK_READ, |e, p, _| e.create_block_device(p, SCOPE), |e, p, h| e.check_block(p, h, BLOCK_READ).is_ok()),
    kind!("launch", 8, LAUNCH, |e, p, _| e.create_launch(p, 1), |e, p, h| e.check_launch(p, h).is_ok()),
    kind!("process", MAX_PROCESS_OBJECTS, KILL, |e, p, child| e.create_process(p, child), |e, p, h| e.check_process(p, h, KILL).is_ok()),
    kind!("entropy", 4, ENTROPY, |e, p, _| e.create_entropy(p), |e, p, h| e.check_entropy(p, h).is_ok()),
    kind!("network", 4, NETWORK, |e, p, _| e.create_network(p), |e, p, h| e.check_network(p, h).is_ok()),
    kind!("display", 1, DISPLAY, |e, p, _| e.create_display(p), |e, p, h| e.check_display(p, h).is_ok()),
    kind!("input", 1, INPUT, |e, p, _| e.create_input(p), |e, p, h| e.check_input(p, h).is_ok()),
    kind!("power", 1, POWER, |e, p, _| e.create_power(p), |e, p, h| e.check_power(p, h).is_ok()),
    kind!("artifact map", 1, ARTIFACT_MAP, |e, p, _| e.create_artifact_map(p), |e, p, h| e.check_artifact_map(p, h).is_ok()),
    kind!("artifact verify", 1, ARTIFACT_VERIFY, |e, p, _| e.create_artifact_verify(p), |e, p, h| e.check_artifact_verify(p, h).is_ok()),
    kind!("artifact fill", 1, ARTIFACT_FILL, |e, p, _| e.create_artifact_fill(p), |e, p, h| e.check_artifact_fill(p, h).is_ok()),
    kind!("anchor", 1, ANCHOR, |e, p, _| e.create_anchor(p, 0), |e, p, h| e.check_anchor(p, h).is_ok()),
    kind!("audio", 1, AUDIO, |e, p, _| e.create_audio(p), |e, p, h| e.check_audio(p, h).is_ok()),
    // User 0 and a process without a session are refused only after the handle was accepted.
    kind!("session issue", 1, SESSION_ISSUE, |e, p, _| e.create_session_issue(p), |e, p, h| e.session_open(p, h, 0) == Err(Error::Invalid)),
    kind!("session observe", 2, SESSION_OBSERVE, |e, p, _| e.create_session_observe(p), |e, p, h| e.session_of(p, h, WITNESS) == Err(Error::Type)),
    // One broker for a session.
    kind!("assist read", 1, ASSIST_READ, |e, p, _| e.create_assist(p, ASSIST_READ), |e, p, h| e.check_assist_read(p, h).is_ok()),
    kind!("assist act", 1, ASSIST_ACT, |e, p, _| e.create_assist(p, ASSIST_ACT), |e, p, h| e.check_assist_act(p, h).is_ok()),
];
const SCOPE: BlockScope = BlockScope {
    device: 0,
    first_sector: 0,
    sector_count: 1,
};

/// `Create` and `Replace` name a process, the others a grant in the ledger.
#[derive(Clone, Copy, Debug)]
enum Op {
    Create(usize),
    Pass(usize, usize),
    Revoke(usize),
    Close(usize),
    /// The process ends and a new one takes its place, as after a crash.
    Replace(usize),
}
use Op::*;

#[derive(Clone, Copy)]
struct Grant {
    pid: u64,
    raw: u64,
    parent: Option<usize>,
    root: usize,
    works: bool,
}

#[derive(Clone)]
struct State {
    engine: Box<Engine>,
    pids: [u64; 3],
    last_pid: u64,
    /// `SERVICE`'s handle and session, only for the assist rights.
    session: Option<(u64, u64)>,
    ledger: Vec<Grant>,
    trace: Vec<Op>,
}
impl State {
    fn new(kind: &Kind) -> Self {
        let mut engine = Box::new(Engine::new());
        engine.register(WITNESS).unwrap();
        engine.register(SERVICE).unwrap();
        let session = (kind.right & ASSIST_RIGHTS != 0).then(|| {
            let issue = engine.create_session_issue(SERVICE).unwrap();
            (issue, engine.session_open(SERVICE, issue, 7).unwrap())
        });
        let mut state = Self {
            engine,
            pids: [0; 3],
            last_pid: SERVICE,
            session,
            ledger: Vec::new(),
            trace: Vec::new(),
        };
        state.pids = [(); 3].map(|()| state.register());
        state
    }
    fn register(&mut self) -> u64 {
        self.last_pid += 1;
        match self.session {
            Some((issue, key)) => {
                self.engine
                    .register_in_session(self.last_pid, SERVICE, issue, key)
            }
            None => self.engine.register(self.last_pid),
        }
        .unwrap();
        self.last_pid
    }
    /// Every step from here, with each handle that was ever issued.
    fn steps(&self) -> Vec<Op> {
        let mut steps = vec![Create(0), Create(1), Replace(0), Replace(1), Replace(2)];
        for (at, g) in self.ledger.iter().enumerate() {
            steps.push(Revoke(at));
            if g.works {
                steps.push(Close(at));
            }
            let others = (0..3).filter(|&to| self.pids[to] != g.pid);
            steps.extend(others.map(|to| Pass(at, to)));
        }
        steps
    }
    /// Ends each grant that has, among itself and its ancestors, a match.
    fn end(&mut self, matches: impl Fn(usize, &Grant) -> bool) {
        for i in 0..self.ledger.len() {
            let mut at = Some(i);
            while let Some(a) = at {
                if matches(a, &self.ledger[a]) {
                    self.ledger[i].works = false;
                }
                at = self.ledger[a].parent;
            }
        }
    }
    /// False: refused, as the ledger expects.
    fn step(&mut self, kind: &Kind, op: Op) -> bool {
        self.trace.push(op);
        let passable = kind.right & ALL_RIGHTS != 0;
        let (pid, allowed) = match op {
            Create(i) | Replace(i) => (self.pids[i], true),
            Pass(at, _) | Revoke(at) | Close(at) => {
                let g = self.ledger[at];
                (g.pid, passable && g.works)
            }
        };
        match op {
            Create(_) => {
                let live = self.ledger.iter().filter(|g| g.works);
                let roots: BTreeSet<_> = live.map(|g| g.root).collect();
                let own = |g: &&Grant| g.works && g.pid == pid && g.parent.is_none();
                let owned = self.ledger.iter().filter(own).count();
                let free = roots.len() < kind.max
                    && (kind.name != "endpoint" || owned < MAX_OWNED_ENDPOINTS);
                let child = if kind.right == KILL {
                    self.register()
                } else {
                    0
                };
                let made = (kind.create)(&mut self.engine, pid, child);
                assert_eq!(made.is_ok(), free, "{} {:?}", kind.name, self.trace);
                let Ok(raw) = made else { return false };
                self.ledger.push(Grant {
                    pid,
                    raw,
                    parent: None,
                    root: self.ledger.len(),
                    works: true,
                });
            }
            Pass(at, to) => {
                let (g, to) = (self.ledger[at], self.pids[to]);
                let rights = kind.right | if passable { PASSED } else { 0 };
                let made = self.engine.bootstrap_delegate(pid, g.raw, to, rights);
                assert_eq!(made.is_ok(), allowed, "{} {:?}", kind.name, self.trace);
                let Ok(raw) = made else { return false };
                self.ledger.push(Grant {
                    pid: to,
                    raw,
                    parent: Some(at),
                    ..g
                });
            }
            Revoke(at) => {
                let done = self.engine.revoke(pid, self.ledger[at].raw);
                assert_eq!(done.is_ok(), allowed, "{} {:?}", kind.name, self.trace);
                if !allowed {
                    return false;
                }
                // The handle itself stays; everything passed on from it ends.
                self.end(|a, _| a == at);
                self.ledger[at].works = true;
            }
            Close(at) => {
                self.engine.close(pid, self.ledger[at].raw).unwrap();
                self.ledger[at].works = false;
                if kind.name == "endpoint" && self.ledger[at].parent.is_none() {
                    // Nobody can receive any more.
                    self.end(|a, _| a == at);
                }
            }
            Replace(i) => {
                self.engine.exit(pid).unwrap();
                let mut orphans = [0; MAX_PROCESS_OBJECTS];
                let count = self.engine.orphans(&mut orphans);
                for &child in &orphans[..count] {
                    self.engine.process_died(child, PROCESS_KILLED, 0);
                    self.engine.exit(child).unwrap();
                }
                self.end(|_, g| g.pid == pid);
                self.pids[i] = self.register();
            }
        }
        true
    }
    fn check(&mut self, kind: &Kind) {
        let at = format!("{} {:?}", kind.name, self.trace);
        assert!(self.engine.check_invariants(), "{at}");
        for tried in &self.ledger {
            for pid in WITNESS..=self.last_pid {
                let mut own = self.ledger.iter().filter(|g| g.pid == pid);
                let expected = own.any(|g| g.works && g.raw == tried.raw);
                let works = (kind.works)(&mut self.engine, pid, tried.raw);
                assert_eq!(works, expected, "pid {pid} {:#x}: {at}", tried.raw);
            }
        }
        if kind.right & ALL_RIGHTS == 0 {
            let live = self.ledger.iter().filter(|g| g.works);
            let holders: BTreeSet<_> = live.clone().map(|g| g.pid).collect();
            let found = self
                .engine
                .right_holders(kind.right, &mut [0; MAX_PROCESSES]);
            assert_eq!(found, (holders.len(), live.count()), "{at}");
        }
    }
}

/// Returns the number of states, and how often a right came back after it ended.
fn search(kind: &Kind, state: &State, depth: usize) -> (usize, usize) {
    let mut total = (0, 0);
    for op in state.steps() {
        let mut next = state.clone();
        let done = next.step(kind, op);
        if !done {
            // Only the process that a refused creation names is new.
            let mut before = state.clone();
            if kind.right == KILL && matches!(op, Create(_)) {
                before.register();
            }
            let same = next.engine == before.engine;
            assert!(same, "{} {:?} left a trace", kind.name, next.trace);
            continue;
        }
        next.check(kind);
        let again = matches!(op, Create(_)) && state.ledger.iter().any(|g| !g.works);
        total = (total.0 + 1, total.1 + usize::from(again));
        if depth > 1 {
            let (states, returns) = search(kind, &next, depth - 1);
            total = (total.0 + states, total.1 + returns);
        }
    }
    total
}

#[test]
fn no_right_survives_exit_close_or_revocation() {
    std::thread::scope(|s| {
        for kind in &KINDS {
            s.spawn(move || {
                let (states, returns) = search(kind, &State::new(kind), DEPTH);
                println!("{}: {states} states, {returns} created again", kind.name);
                assert!(returns > 0, "{}", kind.name);
            });
        }
    });
}
