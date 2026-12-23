//! The words of the installer, and numbers written without an allocator.
//!
//! shortcut: English only and in this file, until the texts of the open
//! changes to `ui/locales` are on main; then they move there like all others.
use super::{Failure, Reason, Stage, Why};
use core::fmt::{self, Write};

pub const PLAN: &str = "Your plan";
pub const NOTHING_WRITTEN: &str = "Nothing is written before you agree.";
pub const PLACE: &str = "Where";
pub const NO_PLACE: &str = "Choose the drive for BaryonOS.";
pub const LOST: &str = "The drive you chose has changed or is gone. Choose again.";
pub const CHOOSE: &str = "Choose";
pub const CHANGE: &str = "Change";
pub const WHERE: &str = "Where?";
pub const LOOKING: &str = "Looking at the drives in this device.";
pub const NO_DRIVES: &str = "No drive was found.";
pub const EMPTY: &str = "Seems empty";
pub const INTERRUPTED: &str = "Installing was stopped here before.";
pub const READ_FIRST: &str =
    "First the whole drive is read. If something is on it, nothing is written.";
pub const USE: &str = "Use this drive";
pub const CHOSEN: &str = "Chosen";
pub const LOOK: &str = "Look again";
pub const EARLIER: &str = "Previous drives";
pub const LATER: &str = "More drives";
pub const BACK: &str = "Back";
pub const INSTALLING: &str = "Installing";
pub const LEAVE_ON: &str = "Leave the device on and the installation drive in.";
pub const STOP: &str = "Stop";
pub const STOPPING: &str = "Stopping. Please wait.";
pub const TO_PLAN: &str = "Look at the plan again";
pub const UNCHANGED: &str = "Nothing was written to this drive.";
pub const INCOMPLETE: &str = "BaryonOS is not complete on this drive.";
pub const NO_FILES: &str = "No files of yours were on it.";
pub const UNCLEAR: &str = "It is not certain what is on this drive now. Look at the drives again.";
pub const COMPLETE: &str = "BaryonOS is installed";
pub const TAKE_OUT: &str = "Take the installation drive out. Then restart.";
pub const RESTART: &str = "Restart";

pub fn why(why: Why) -> Line {
    let text = match why {
        Why::Medium => "BaryonOS starts from this drive now.",
        Why::NotEmpty => {
            "This drive is not empty, or a part of it cannot be read. Nothing is written to it."
        }
        Why::Unreadable => "This drive does not answer. Nothing is written to it.",
        Why::TooSmall => {
            // Rounded up: a drive of this size is large enough.
            let need = (install_plan::MIN_TARGET_SECTORS * 512).div_ceil(1_000_000);
            return Line::of(format_args!(
                "This drive is too small. {need} MB is needed."
            ));
        }
        Why::Twice => "This drive cannot be told apart from another one.",
    };
    Line::of(format_args!("{text}"))
}
pub fn part(part: Stage) -> &'static str {
    match part {
        Stage::Scan => "Read the whole drive",
        Stage::Write => "Write the system",
        Stage::Check => "Check what was written",
        Stage::Finish => "Make the start ready",
    }
}
/// The title and what happened.
pub fn reason(reason: Reason) -> (&'static str, &'static str) {
    match reason {
        Reason::Writer(Failure::Changed) => (
            "The drive is not the same any more",
            "It was changed or replaced after you agreed.",
        ),
        Reason::Writer(Failure::NotBlank) => (
            "Something is on this drive",
            "It was found when the whole drive was read.",
        ),
        Reason::Writer(Failure::Medium) => (
            "The installation drive cannot be read",
            "A part of it is damaged or it was taken out.",
        ),
        Reason::Writer(Failure::Disk) => (
            "The drive in this device gives errors",
            "It could not keep what was written.",
        ),
        Reason::Writer(Failure::Differs) => (
            "The drive in this device gives errors",
            "It returned something else than what was written.",
        ),
        Reason::Writer(Failure::Cancelled) => ("You stopped installing", ""),
        Reason::Refused => (
            "Installing did not start",
            "The system did not allow writing to this drive.",
        ),
        Reason::NoAnswer => (
            "There is no answer",
            "The part of the system that installs does not say what it does.",
        ),
    }
}

/// A line that is put together, such as "Internal drive 2, 512 GB".
#[derive(Clone, Copy)]
pub struct Line {
    len: u8,
    bytes: [u8; Self::MAX],
}
impl Line {
    pub const MAX: usize = 128;
    pub fn of(parts: fmt::Arguments<'_>) -> Self {
        let mut line = Self {
            len: 0,
            bytes: [0; Self::MAX],
        };
        let _ = line.write_fmt(parts);
        line
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or_default()
    }
}
impl Write for Line {
    /// Text that does not fit is left out as a whole piece, never cut.
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let from = usize::from(self.len);
        let to = from + text.len();
        self.bytes
            .get_mut(from..to)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = to as u8;
        Ok(())
    }
}

/// An amount as the maker of a drive writes it: 1 GB is 10^9 bytes.
pub struct Amount(pub u64);
impl fmt::Display for Amount {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bytes = u128::from(self.0) * 512;
        for (unit, name) in [
            (10u128.pow(12), "TB"),
            (10u128.pow(9), "GB"),
            (10u128.pow(6), "MB"),
        ] {
            if bytes >= unit {
                let tenths = bytes * 10 / unit;
                // One digit behind the point only where it says something.
                return if tenths >= 100 || tenths % 10 == 0 {
                    write!(out, "{} {name}", tenths / 10)
                } else {
                    write!(out, "{}.{} {name}", tenths / 10, tenths % 10)
                };
            }
        }
        write!(out, "{} kB", bytes / 1000)
    }
}

/// The button that starts the work names the act and the drive.
pub fn install_on(drive: &str, again: bool) -> Line {
    let act = if again { "Install again" } else { "Install" };
    Line::of(format_args!("{act} on {drive}"))
}
/// How far a part of the work is, for assistive technology.
pub fn step(at: core::cmp::Ordering) -> &'static str {
    match at {
        core::cmp::Ordering::Less => "Done",
        core::cmp::Ordering::Equal => "Now",
        core::cmp::Ordering::Greater => "Still to come",
    }
}
