//! Bounded, host-testable authority and retirement mechanism for the fixed
//! unreleased window-group syscall. This knows no renderer, app state or IPC
//! protocol. The adapter supplies kernel-owned manifest identities only.
use capability_core::{Engine, Error, OBSERVE, PROCESS_RUNNING};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Restart,
    Retire,
    /// One service of the fixed table (window_services.rs), without the group.
    Service,
    /// One ended app (window_reopen.rs), beside a living group.
    App,
    /// Gate 2 of an unlock: the running Key Service gets its clients.
    Open,
}
/// Replacements in one series, of one service or of all of them. The kernel
/// counts them, whatever init asks (SERVICE-STATE-CONTRACT.md, rule 7).
#[derive(Clone, Copy)]
pub struct Attempts {
    count: u8,
    last: u64,
}
impl Attempts {
    pub const NEW: Self = Self { count: 0, last: 0 };
    pub const MAX: u8 = 3;
    pub const MAX_TOTAL: u8 = 7;
    /// Ten quiet minutes at 100 Hz end a series, as for the whole machine
    /// (`boot_protocol::session`).
    pub const QUIET: u64 = 60_000;

    fn series(self, now: u64) -> u8 {
        if now.saturating_sub(self.last) >= Self::QUIET {
            0
        } else {
            self.count
        }
    }
    pub fn record(&mut self, now: u64) {
        self.count = self.series(now).saturating_add(1);
        self.last = now;
    }
    /// Number of the last recorded attempt in its series.
    pub fn count(self) -> u8 {
        self.count
    }
    /// -7 past a limit, -8 before the delay is over: none, one second, two.
    pub fn permit(self, all: Self, now: u64) -> Result<(), i64> {
        let count = self.series(now);
        if count >= Self::MAX || all.series(now) >= Self::MAX_TOTAL {
            return Err(-7);
        }
        if now.saturating_sub(self.last) < 100 * u64::from(count) {
            return Err(-8);
        }
        Ok(())
    }
}
#[derive(Clone, Copy)]
pub struct Authority<const N: usize = 2> {
    pub init: u64,
    pub launch: u64,
    pub image: u32,
    pub process: u64,
    pub compositor: u64,
    /// Four recorded presentation handles for a live app; all zero only after
    /// the adapter observed its process end and completed kernel teardown, or,
    /// with PID 0, for an app that this start left out.
    pub apps: [(u64, [u64; 4]); N],
    /// The service starts and opens only for one unlock. Its calls name the lock
    /// epoch of that unlock in the fourth argument; the gate compares it.
    pub gated: bool,
}

fn apps_match_lifecycle<const N: usize>(engine: &Engine, authority: &Authority<N>) -> bool {
    authority.apps.iter().all(|(pid, handles)| {
        if handles.iter().all(|handle| *handle == 0) {
            !engine.is_registered(*pid)
        } else {
            engine.is_registered(*pid) && handles.iter().all(|handle| *handle != 0)
        }
    })
}

pub fn authorize<const N: usize>(
    engine: &Engine,
    caller: u64,
    authority: &Authority<N>,
    args: [u64; 6],
) -> Result<Phase, i64> {
    if caller != authority.init {
        return Err(-5);
    }
    let phase = match args[2] {
        // Only the group names its apps.
        0 if N != 0 => Phase::Restart,
        1 if N != 0 => Phase::Retire,
        2 if N == 0 => Phase::Service,
        3 if authority.gated => Phase::Open,
        4 if N == 0 && !authority.gated => Phase::App,
        _ => return Err(-1),
    };
    if (args[3] != 0) != authority.gated || args[4..].iter().any(|value| *value != 0) {
        return Err(-1);
    }
    if args[0] != authority.launch
        || engine.check_launch(caller, args[0]).map_err(|e| e.code())? != authority.image
    {
        return Err(-5);
    }
    let process = engine
        .check_process(caller, args[1], OBSERVE)
        .map_err(|e| e.code())?;
    if args[1] != authority.process || process.child != authority.compositor {
        return Err(-5);
    }
    if (process.state == PROCESS_RUNNING) != (phase == Phase::Open) {
        return Err(-9);
    }
    if !apps_match_lifecycle(engine, authority) {
        return Err(-9);
    }
    Ok(phase)
}

/// Call only after authorize and adapter checks of live/ended app roles and a
/// dead current compositor slot. Handles come from kernel bookkeeping, never the
/// app's mutable startup page. No allocation or delegation occurs here.
pub fn retire<const N: usize>(engine: &mut Engine, authority: &Authority<N>) -> Result<(), i64> {
    // State and Engine lifecycle checks are separate. Even a stale adapter
    // snapshot must not close app0 before discovering that app1 disappeared.
    if !apps_match_lifecycle(engine, authority) {
        return Err(-9);
    }
    for (pid, handles) in authority.apps {
        if handles == [0; 4] {
            continue;
        }
        for handle in handles {
            match engine.close(pid, handle) {
                Ok(()) | Err(Error::BadHandle) => {}
                // Engine::close can currently return only BadHandle. Future
                // unexpected commit-time errors are kernel invariant failures,
                // never a recoverable error after a partially applied retire.
                Err(error) => panic!("preflighted presentation close: {error:?}"),
            }
        }
    }
    Ok(())
}
