//! Pure init policy transitions. A complete old readiness mask is never
//! permission to rebind before a successful, validated replacement install.
use crate::boot::READY;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Invalid;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    pub generation: u64,
    pub surface_epoch: u64,
    pub input_epoch: u64,
}
impl Group {
    fn valid(self) -> bool {
        self.generation != 0 && self.surface_epoch != 0 && self.input_epoch != 0
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Pause,
    Ready,
    RebindAck,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recovery {
    old: Group,
    apps: usize,
    installed: Option<Group>,
    stage: Stage,
}
impl Recovery {
    pub fn begin(old: Group) -> Result<Self, Invalid> {
        Self::begin_with_apps(old, 2)
    }
    pub fn begin_with_apps(old: Group, apps: usize) -> Result<Self, Invalid> {
        if !old.valid() || !(2..=crate::apps::MAX_APPS).contains(&apps) {
            return Err(Invalid);
        }
        Ok(Self {
            old,
            apps,
            installed: None,
            stage: Stage::Pause,
        })
    }
    pub fn awaiting_pause(&self) -> bool {
        self.stage == Stage::Pause
    }
    pub fn awaiting_ready(&self) -> bool {
        self.stage == Stage::Ready
    }
    pub fn awaiting_rebind_ack(&self) -> bool {
        self.stage == Stage::RebindAck
    }
    pub fn can_restart(&self, pause: u8) -> bool {
        self.awaiting_pause() && pause == app_mask(self.apps).unwrap_or(0)
    }
    /// Init calls only after the real construction syscall returns and every
    /// process/capability identity check on the new private boot record passes.
    pub fn installed(&mut self, fresh: Group, pause: u8) -> Result<(), Invalid> {
        if !self.can_restart(pause)
            || !fresh.valid()
            || fresh.generation <= self.old.generation
            || fresh.surface_epoch == self.old.surface_epoch
            || fresh.input_epoch == self.old.input_epoch
        {
            return Err(Invalid);
        }
        self.installed = Some(fresh);
        self.stage = Stage::Ready;
        Ok(())
    }
    pub fn can_rebind(&self, current: Group, mask: u16, pause: u8) -> bool {
        self.awaiting_ready()
            && self.installed == Some(current)
            && current.generation > self.old.generation
            && Some(mask) == ready_mask(self.apps)
            && pause == 0
    }
    pub fn rebind_sent(&mut self, current: Group, mask: u16, pause: u8) -> Result<(), Invalid> {
        if !self.can_rebind(current, mask, pause) {
            return Err(Invalid);
        }
        self.stage = Stage::RebindAck;
        Ok(())
    }
    pub fn complete(&self, rebound: u8) -> bool {
        self.awaiting_rebind_ack() && Some(rebound) == app_mask(self.apps)
    }
}

/// How long a recovery step waits for the answers of the apps, in ticks of 10 ms.
/// The display has two seconds in all and the replacement itself took about half a
/// second in the first runs, so one wait gets half a second.
pub const ANSWER_TICKS: u64 = 50;

/// How long a display group gets to report ready, at the start of a session and as
/// a replacement. Without it there is no screen, so past it init ends and the
/// machine restarts. Under emulation a group needs seconds.
pub const READY_TICKS: u64 = 6000;

/// How one app stands to the display group. A pause [7] or rebind [8] goes out only
/// after the answer to the one before it, so an answer belongs to the last one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bond {
    /// Has an unread start [2] or rebind [8]. It takes the group of the moment at
    /// which it reads its boot record, and answers [1] or [8] after that.
    #[default]
    Asked,
    Bound,
    /// Bound to a group that is gone. The pause is still to be sent.
    Stale,
    Pausing,
    /// The rebind is still to be sent.
    Paused,
}

/// The apps in a display replacement (recovery contract, "Waiting during recovery").
/// Each step goes on without an app that does not answer in time; the app keeps its
/// state and is brought back when it answers.
// shortcut: [8] carries no generation. An app ends when a new fault comes before or during
// its rebind. When init reads its answer only after it installed the next group, which one
// pass can do, the app has no display until the next replacement, and three apps end
// themselves after 60 s. Upgrade by letting an app report that its display is gone.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bonds([Bond; crate::apps::MAX_APPS]);
impl Bonds {
    pub fn mask(&self, wanted: &[Bond]) -> u8 {
        (0..self.0.len())
            .filter(|&i| wanted.contains(&self.0[i]))
            .fold(0, |mask, i| mask | 1 << i)
    }
    /// The display group ended.
    pub fn fault(&mut self) {
        for bond in &mut self.0 {
            if *bond == Bond::Bound {
                *bond = Bond::Stale;
            }
        }
    }
    /// A new process in this slot has its start [2] still to read.
    pub fn started(&mut self, app: usize) {
        self.0[app] = Bond::Asked;
    }
    /// A message of an app; `dead` while no new group is installed. `false` for one
    /// that answers nothing.
    pub fn answer(&mut self, app: usize, op: u8, dead: bool) -> bool {
        self.0[app] = match (self.0[app], op) {
            (Bond::Asked, 1 | 8) if dead => Bond::Stale,
            (Bond::Asked, 1 | 8) => Bond::Bound,
            (Bond::Pausing, 7) => Bond::Paused,
            _ => return false,
        };
        true
    }
    /// The message that this app should get now; `ready` while the group works.
    pub fn due(&self, app: usize, ready: bool) -> Option<u8> {
        match self.0[app] {
            Bond::Stale => Some(7),
            Bond::Paused if ready => Some(8),
            _ => None,
        }
    }
    /// The due message is in the queue of the app.
    pub fn sent(&mut self, app: usize) {
        self.0[app] = match self.0[app] {
            Bond::Stale => Bond::Pausing,
            Bond::Paused => Bond::Asked,
            other => other,
        };
    }
}

fn word(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}
/// `sender_index` comes from matching the kernel-supplied sender PID against
/// the current boot's five distinct process identities, never payload claims.
pub fn ready_bit(
    current: Group,
    sender_index: Option<usize>,
    tag: u64,
    bytes: &[u8],
) -> Option<u16> {
    ready_bit_with_apps(current, sender_index, tag, bytes, 2)
}

/// The first `apps` identities are applications; the compositor, source and
/// policy follow. A payload cannot choose its role or readiness bit.
pub fn ready_bit_with_apps(
    current: Group,
    sender_index: Option<usize>,
    tag: u64,
    bytes: &[u8],
    apps: usize,
) -> Option<u16> {
    ready_mask(apps)?;
    if !current.valid()
        || tag != READY
        || bytes.len() != 32
        || &bytes[..4] != b"IPD1"
        || bytes[4..6] != 1u16.to_le_bytes()
        || word(bytes, 16) != current.generation
    {
        return None;
    }
    let role = u16::from_le_bytes([bytes[6], bytes[7]]);
    let (expected, epoch, bit) = match role {
        1 => (apps + 1, current.input_epoch, 1u16 << (apps + 1)),
        2 => (apps + 2, current.input_epoch, 1u16 << (apps + 2)),
        3 => (apps, current.surface_epoch, 1u16 << apps),
        _ => return None,
    };
    if sender_index != Some(expected)
        || word(bytes, 8) != epoch
        || (role == 2 && word(bytes, 24) != 0)
        || (role != 2 && word(bytes, 24) == 0)
    {
        return None;
    }
    Some(bit)
}

/// All app acknowledgements, with no truncation for the eighth app.
pub fn app_mask(apps: usize) -> Option<u8> {
    (2..=crate::apps::MAX_APPS)
        .contains(&apps)
        .then(|| ((1u16 << apps) - 1) as u8)
}
/// Apps plus compositor, input source and input policy.
pub fn ready_mask(apps: usize) -> Option<u16> {
    app_mask(apps).map(|_| (1u16 << (apps + 3)) - 1)
}
