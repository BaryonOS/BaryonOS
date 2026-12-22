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
/// Restarts of one service (K05 9.2, rule 3). Past the limit the caller ends the
/// session, and the kernel restarts the machine or starts recovery.
#[derive(Default)]
pub struct Attempts {
    count: u8,
    last: u64,
}
impl Attempts {
    pub const MAX: u8 = 3;
    /// Ten quiet minutes at 100 Hz end a series, as for the whole machine
    /// (`boot_protocol::session`).
    pub const QUIET: u64 = 60_000;

    pub fn allow(&mut self, now: u64) -> bool {
        if now.saturating_sub(self.last) >= Self::QUIET {
            self.count = 0;
        }
        self.last = now;
        self.count = self.count.saturating_add(1);
        self.count <= Self::MAX
    }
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
