//! Host part of the test-only `dest-dialog` driver (S09-R5-DEST-FORMAT.md
//! section 4, step 3): the scripted control-lane client of the `dest-format`
//! stage. It exists only with `test-dest-id` (B's D3), so no product build
//! contains it. The ring-3 shell that sends these bodies follows in step 4.
//!
//! Script: INFO expects `NotFound` on the blank scope, FORMAT expects `Ok`
//! with the fixed test ID, INFO expects `Ok` with 0 entries and
//! `next_free` 16. INFO carries no catalog sequence; sequence 1 is checked by
//! the service's own evidence and the host oracle. The driver sends no BIND.
use crate::TEST_ID;
use destination_core::{
    get64,
    wire::{self, Header, SIZE},
    Status, DATA_START, ID,
};

/// What the final INFO reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    pub entries: u32,
    pub formatted: u64,
    pub next_free: u64,
}

/// Why the script stopped: the step (0-2) and what went wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The reply is not for this step's request (wire version, operation,
    /// request ID or epoch).
    Echo(u8),
    /// The reply status differs from the step's expected status.
    Status(u8, i32),
    /// Status as expected, but a reported value is wrong.
    Value(u8),
    /// A reply arrived after the script ended, or after an earlier failure.
    Done,
}

/// The three-step script. Request IDs are 1, 2, 3 on the control lane
/// (epoch 0), strictly increasing as check 5 of 2.2 requires.
pub struct Script {
    step: u8,
    scope: u64,
}

const STEPS: [(u16, Status); 3] = [
    (wire::INFO, Status::NotFound),
    (wire::FORMAT, Status::Ok),
    (wire::INFO, Status::Ok),
];
/// The latched state after a failed reply: past every step.
const FAILED: u8 = u8::MAX;

impl Script {
    /// `scope` is the formatted sector count the profile grants (2040).
    pub const fn new(scope: u64) -> Self {
        Self { step: 0, scope }
    }

    /// The next control-lane request body, or `None` once the script ended.
    pub fn request(&self) -> Option<[u8; SIZE]> {
        let (operation, _) = *STEPS.get(self.step as usize)?;
        Some(wire::encode(
            &Header::new(operation, self.step as u64 + 1, 0, 0),
            &[],
        ))
    }

    /// Check the reply to the last request. `Ok(Some(_))` after the last step.
    /// A failure latches (B's T2): every later `request()` is `None` and every
    /// later `reply()` is `Err(Done)`, so a caller cannot resend and continue.
    pub fn reply(&mut self, body: &[u8; SIZE]) -> Result<Option<Report>, Failure> {
        let result = self.check(body);
        if result.is_err() {
            self.step = FAILED;
        }
        result
    }

    fn check(&mut self, body: &[u8; SIZE]) -> Result<Option<Report>, Failure> {
        let step = self.step;
        let Some(&(operation, expected)) = STEPS.get(step as usize) else {
            return Err(Failure::Done);
        };
        let h = wire::header(body);
        if u16::from_le_bytes([body[0], body[1]]) != wire::VERSION
            || h.operation != operation
            || h.request_id != step as u64 + 1
            || h.epoch != 0
        {
            return Err(Failure::Echo(step));
        }
        if h.status != expected as i32 {
            return Err(Failure::Status(step, h.status));
        }
        let data = wire::data(body);
        let report = match step {
            1 if data != TEST_ID => return Err(Failure::Value(step)),
            2 => {
                if data.len() != wire::INFO_LENGTH {
                    return Err(Failure::Value(step));
                }
                let formatted = get64(data, 16);
                let report = Report {
                    entries: h.count,
                    formatted,
                    next_free: formatted.wrapping_sub(h.aux),
                };
                if data[..ID] != TEST_ID
                    || formatted != self.scope
                    || report.entries != 0
                    || report.next_free != DATA_START
                {
                    return Err(Failure::Value(step));
                }
                Some(report)
            }
            _ => None,
        };
        self.step += 1;
        Ok(report)
    }
}
