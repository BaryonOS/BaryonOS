//! The sentences of the installer that depend on what happened, and lines put
//! together without an allocator. The words are in `ui/locales`.
use super::{Cannot, Drive, Failure, NoRows, Port, Reason, Stage, Unusable, Why};
use core::fmt::{self, Write};
use install_plan::parts::{Kind, Row};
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
        Why::Kernel(Unusable::Silent) => UI.ins_why_unreadable(),
        Why::Kernel(Unusable::WrongAnswer) => UI.ins_why_wrong(),
        Why::Kernel(Unusable::SectorSize) => UI.ins_why_sectors(),
        Why::Kernel(Unusable::Unprotected) => UI.ins_why_unprotected(),
        Why::Kernel(Unusable::Form) => UI.ins_why_form(),
    };
    Line::of(format_args!("{text}"))
}
/// Why nothing can be told about what is on a drive.
pub fn no_rows(why: NoRows) -> &'static str {
    match why {
        NoRows::Unreadable => UI.ins_no_answer(),
        NoRows::None => UI.ins_no_table(),
        NoRows::Other => UI.ins_other_table(),
        NoRows::Damaged => UI.ins_bad_table(),
    }
}
/// What a part is for and its size.
pub fn row(row: &Row) -> Line {
    let kind = match row.kind {
        None => UI.ins_kind_space(),
        Some(Kind::Start) => UI.ins_kind_start(),
        Some(Kind::Reserved) => UI.ins_kind_reserved(),
        Some(Kind::Recovery) => UI.ins_kind_recovery(),
        Some(Kind::Content) => UI.ins_kind_content(),
        Some(Kind::Member) => UI.ins_kind_member(),
        Some(Kind::Baryon) => UI.ins_kind_baryon(),
        Some(Kind::Unknown) => UI.ins_kind_unknown(),
    };
    Line::of(format_args!("{kind}, {}", Amount(row.sectors)))
}
/// The name of a part. It is text of somebody else, so it has a line of its own and stands
/// between quotation marks that it cannot have itself. It ends where `fits` ends.
pub fn row_name(row: &Row, fits: impl Fn(&str) -> bool) -> Option<Line> {
    row.name().next()?;
    let ended = |mut line: Line, end: &str| line.write_str(end).is_ok().then_some(line);
    let good = |line: Option<Line>| line.filter(|line| fits(line.as_str()));
    let (mut open, mut cut) = (Some(Line::of(format_args!("\u{201c}"))), None);
    for letter in row.name() {
        // The last length at which the name can still be cut.
        if let Some(short) = open.and_then(|line| good(ended(line, "\u{2026}\u{201d}"))) {
            cut = Some(short);
        }
        open = open.and_then(|line| ended(line, letter.encode_utf8(&mut [0; 4])));
    }
    open.and_then(|line| good(ended(line, "\u{201d}"))).or(cut)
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
        Cannot::Memory => ([UI.ins_c10_do(), ""], [UI.little_memory(), ""], None),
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
/// How the drive is connected and the end of its number, to compare with its label.
/// `None` when the kernel does not say it.
pub fn connection(drive: &Drive, tail: Option<&str>) -> Option<Line> {
    let port = match drive.port {
        Port::Unknown => return None,
        Port::Nvme => "NVMe",
        Port::Sata => "SATA",
        Port::Virtual => UI.ins_virtual(),
    };
    Some(match tail {
        Some(tail) => Line::of(format_args!("{port}. {} {tail}", UI.ins_number_ends())),
        // Perhaps nobody asked it.
        None if drive.unusable.is_some() => Line::of(format_args!("{port}")),
        None => Line::of(format_args!("{port}. {}", UI.ins_no_number())),
    })
}
/// How far a part of the work is, for assistive technology.
pub fn step(at: core::cmp::Ordering) -> &'static str {
    match at {
        core::cmp::Ordering::Less => UI.ins_done(),
        core::cmp::Ordering::Equal => UI.ins_now(),
        core::cmp::Ordering::Greater => UI.ins_to_come(),
    }
}
