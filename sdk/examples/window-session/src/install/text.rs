//! The sentences of the installer that depend on what happened, and lines put
//! together without an allocator. The words are in `ui/locales`.
use super::{Cannot, Failure, Reason, Stage, Why};
use core::fmt::{self, Write};
use nieuw_os_graphics::text::labels::UI;

pub fn why(why: Why) -> Line {
    let text = match why {
        Why::Medium => UI.ins_why_medium(),
        Why::NotEmpty => UI.ins_why_not_empty(),
        Why::Unreadable => UI.ins_why_unreadable(),
        Why::TooSmall => {
            // Rounded up: a drive of this size is large enough.
            let need = (install_plan::MIN_TARGET_SECTORS * 512).div_ceil(1_000_000);
            return Line::of(format_args!("{} {need} MB", UI.ins_why_small()));
        }
        Why::Twice => UI.ins_why_twice(),
    };
    Line::of(format_args!("{text}"))
}
pub fn part(part: Stage) -> &'static str {
    match part {
        Stage::Scan => UI.ins_part_scan(),
        Stage::Write => UI.ins_part_write(),
        Stage::Check => UI.ins_part_check(),
        Stage::Finish => UI.ins_part_finish(),
    }
}
/// What the person can do, why it is so, and a warning.
pub fn cannot(why: Cannot) -> ([&'static str; 2], [&'static str; 2], Option<&'static str>) {
    let again = [UI.ins_off_and_on(), UI.ins_ask_help()];
    let mind = Some(UI.ins_keep_chip());
    match why {
        Cannot::Unknown => (again, [UI.ins_c0_why(), ""], None),
        Cannot::NoChip => (
            [UI.ins_c1_do(), ""],
            [UI.ins_c1_why(), UI.ins_chip_why()],
            None,
        ),
        Cannot::Installed => (
            [UI.ins_c2_do(), UI.ins_ask_help()],
            [UI.ins_c2_why(), ""],
            mind,
        ),
        Cannot::Records => (
            [UI.ins_c3_do(), UI.ins_ask_help()],
            [UI.ins_c3_why(), UI.ins_chip_why()],
            mind,
        ),
        Cannot::Chip => (again, [UI.ins_c4_why(), UI.ins_chip_why()], mind),
        Cannot::Firmware => (again, [UI.ins_c5_why(), ""], None),
        Cannot::Medium => ([UI.ins_c6_do(), ""], [UI.ins_c6_why(), ""], None),
        Cannot::ChipOld => (
            [UI.ins_c7_do(), UI.ins_ask_help()],
            [UI.ins_c7_why(), UI.ins_chip_why()],
            None,
        ),
        Cannot::ChipLimits => (
            [UI.ins_c8_do(), UI.ins_ask_help()],
            [UI.ins_c8_why(), UI.ins_chip_why()],
            mind,
        ),
        Cannot::ChipWeak => (
            [UI.ins_c9_do(), UI.ins_ask_help()],
            [UI.ins_c9_why(), UI.ins_chip_why()],
            None,
        ),
        Cannot::SectorSize => ([UI.ins_d2_do(), ""], [UI.ins_d2_why(), ""], None),
        Cannot::MatchingMedia => ([UI.ins_d3_do(), ""], [UI.ins_d3_why(), ""], None),
        Cannot::NoDrive => ([UI.ins_d1_do(), ""], [UI.ins_d1_why(), ""], None),
    }
}
/// The title and what happened.
pub fn reason(reason: Reason) -> (&'static str, &'static str) {
    match reason {
        Reason::Writer(Failure::Changed) => (UI.ins_changed(), UI.ins_changed_what()),
        Reason::Writer(Failure::NotBlank) => (UI.ins_not_blank(), UI.ins_not_blank_what()),
        Reason::Writer(Failure::Medium) => (UI.ins_medium(), UI.ins_medium_what()),
        Reason::Writer(Failure::Disk) => (UI.ins_errors(), UI.ins_errors_what()),
        Reason::Writer(Failure::Differs) => (UI.ins_errors(), UI.ins_differs_what()),
        Reason::Writer(Failure::Cancelled) => (UI.ins_stopped(), ""),
        Reason::Refused => (UI.ins_refused(), UI.ins_refused_what()),
        Reason::Gone => (UI.ins_gone(), UI.ins_gone_what()),
        Reason::NoAnswer => (UI.ins_silent(), UI.ins_silent_what()),
    }
}

/// A line that is put together, such as "Internal drive 2, 512 GB".
#[derive(Clone, Copy)]
pub struct Line {
    len: u8,
    bytes: [u8; Self::MAX],
}
impl Line {
    /// Room for the longest sentence in every language.
    pub const MAX: usize = 240;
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
    let act = if again {
        UI.ins_again_on()
    } else {
        UI.ins_install_on()
    };
    Line::of(format_args!("{act} {drive}"))
}
/// How far a part of the work is, for assistive technology.
pub fn step(at: core::cmp::Ordering) -> &'static str {
    match at {
        core::cmp::Ordering::Less => UI.ins_done(),
        core::cmp::Ordering::Equal => UI.ins_now(),
        core::cmp::Ordering::Greater => UI.ins_to_come(),
    }
}
