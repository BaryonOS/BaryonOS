//! Takes the controller from the firmware and stops it (7.1), before it gets any memory.
use super::{
    extended, Access, Error, Registers, HALTED, HALT_LIMIT, MAX_EXTENDED, NOT_READY, RUN, USBCMD,
    USBSTS,
};
use crate::ControllerCapabilities;

const OWNER_LIMIT: u64 = 1_000; // milliseconds
const FIRMWARE_OWNS: u32 = 1 << 16;
const SYSTEM_OWNS: u32 = 1 << 24;
/// The interrupts of the firmware (7.1.2).
const INTERRUPTS: u32 = 0xe011;
/// Fields that a write must repeat.
const KEEP: u32 = 0x000e_1fee;
/// Three pending interrupts. Writing a 1 clears one.
const PENDING: u32 = 7 << 29;

/// Whether firmware uses the controller: the ownership register and the one with the interrupts
/// of the firmware after it (7.1.1, 7.1.2), or `None` when there are none. `read` gives the
/// register at an offset. For a look before any driver: it writes nothing, and unlike
/// [`Takeover::start`] it does not check the other capabilities.
pub fn ownership(mut read: impl FnMut(u64) -> Option<u32>) -> Result<Option<[u32; 2]>, Error> {
    let mut register = |offset| match read(offset) {
        None | Some(u32::MAX) => Err(Error::Fault),
        Some(value) => Ok(value),
    };
    // HCCPARAMS1 (5.3.6).
    let mut offset = u64::from(register(0x10)? >> 16) * 4;
    for _ in 0..MAX_EXTENDED {
        if offset == 0 {
            return Ok(None);
        }
        let value = register(offset)?;
        if value & 0xff == 1 {
            return Ok(Some([value, register(offset + 4)?]));
        }
        offset = match value >> 8 & 0xff {
            0 => 0,
            next => offset + u64::from(next) * 4,
        };
    }
    Err(Error::Unsupported)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Step {
    Owner,
    Ready,
    Halt,
    Done,
}

/// The way from a controller that the firmware uses to one that stands still. Until the end
/// the controller can still use the memory of the firmware.
#[derive(Debug)]
pub struct Takeover {
    operational: u64,
    /// Offset of the ownership register. Without one the firmware cannot own the controller.
    legacy: Option<u64>,
    step: Step,
    since: u64,
}

impl Takeover {
    /// Asks the firmware for the controller. After an error, nothing was written.
    pub fn start<A: Access>(access: &mut A, now: u64) -> Result<Self, Error> {
        let bytes = access.register_bytes();
        let caps = ControllerCapabilities::inspect(&mut Registers(access), bytes)
            .map_err(Error::Layout)?;
        let mut legacy = None;
        extended(access, &caps, |offset, value, _| {
            if value & 0xff == 1 && legacy.replace((offset, value)).is_some() {
                return Err(Error::Unsupported);
            }
            Ok(())
        })?;
        if let Some((offset, value)) = legacy {
            access.write32(offset, value | SYSTEM_OWNS);
        }
        Ok(Self {
            operational: caps.operational_offset,
            legacy: legacy.map(|(offset, _)| offset),
            step: Step::Owner,
            since: now,
        })
    }

    /// Returns `true` when the controller has stopped and the firmware has no part in it.
    /// Firmware that does not answer keeps the controller: that is an error.
    pub fn poll<A: Access>(&mut self, access: &mut A, now: u64) -> Result<bool, Error> {
        let status = match access.read32(self.operational + USBSTS) {
            u32::MAX => return Err(Error::Fault),
            status => status,
        };
        let (next, limit, late) = match self.step {
            Step::Owner => (self.handed_over(access)?, OWNER_LIMIT, Error::Firmware),
            Step::Ready => (status & NOT_READY == 0, HALT_LIMIT, Error::Timeout),
            Step::Halt => (status & HALTED != 0, HALT_LIMIT, Error::Timeout),
            Step::Done => return Ok(true),
        };
        if !next {
            return if now.saturating_sub(self.since) > limit {
                Err(late)
            } else {
                Ok(false)
            };
        }
        self.since = now;
        self.step = match self.step {
            Step::Owner => Step::Ready,
            Step::Ready => {
                let command = access.read32(self.operational + USBCMD);
                access.write32(self.operational + USBCMD, command & !RUN);
                Step::Halt
            }
            _ if self.handed_over(access)? => Step::Done,
            _ => return Err(Error::Firmware),
        };
        Ok(self.step == Step::Done)
    }

    /// Whether the firmware has demonstrably no part in the controller now: it says so in the
    /// ownership register and its interrupts are off. Without that register nothing shows it.
    pub fn given_away<A: Access>(&self, access: &A) -> bool {
        self.legacy.is_some_and(|legacy| {
            access.read32(legacy) & (FIRMWARE_OWNS | SYSTEM_OWNS) == SYSTEM_OWNS
                && access.read32(legacy + 4) & INTERRUPTS == 0
        })
    }

    /// Whether the firmware may have a part in the controller again: every answer but a clean hand-over.
    /// Without the ownership register nothing can show that.
    pub fn back_at_firmware<A: Access>(&self, access: &A) -> bool {
        self.legacy.is_some() && !self.given_away(access)
    }

    /// What a report of a controller that the firmware took back shows: the ownership register, the
    /// interrupts of the firmware, and the status.
    pub fn report<A: Access>(&self, access: &A) -> [u32; 3] {
        let legacy = |more| self.legacy.map_or(0, |at| access.read32(at + more));
        [
            legacy(0),
            legacy(4),
            access.read32(self.operational + USBSTS),
        ]
    }

    /// Whether the controller is halted now.
    pub fn stands_still<A: Access>(&self, access: &A) -> bool {
        let status = access.read32(self.operational + USBSTS);
        status != u32::MAX && status & HALTED != 0
    }

    /// Whether the firmware gave the controller away. Then its interrupts go off.
    fn handed_over<A: Access>(&self, access: &mut A) -> Result<bool, Error> {
        let Some(legacy) = self.legacy else {
            return Ok(true);
        };
        if access.read32(legacy) & (FIRMWARE_OWNS | SYSTEM_OWNS) != SYSTEM_OWNS {
            return Ok(false);
        }
        let control = access.read32(legacy + 4);
        access.write32(legacy + 4, control & KEEP | PENDING);
        if access.read32(legacy + 4) & INTERRUPTS != 0 {
            return Err(Error::Firmware);
        }
        Ok(true)
    }
}
