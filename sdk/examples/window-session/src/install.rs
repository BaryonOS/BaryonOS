//! The screens of the installer: your plan, the drive, the work and its end.
//!
//! This module reads no drive and writes none, and it has no right to one. The
//! caller supplies what a read-only inventory found and carries out the
//! [`Request`]s; what stands on the screen during the work is only what the
//! writer reported.
use install_plan::{plan, Classification, Confirmation, DiskEntry, Refusal};
use nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;
use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};

pub mod render;
pub mod text;

/// Drives that the inventory can show.
pub const MAX_DRIVES: usize = 16;

/// One drive of the inventory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drive {
    pub name: Name,
    pub capacity_sectors: u64,
    /// `None` while the drive is still being read.
    pub entry: Option<DiskEntry>,
    /// The installer itself started from this drive.
    pub medium: bool,
}

/// A short name for a person, such as "Internal drive". Never an identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Name {
    len: u8,
    bytes: [u8; Self::MAX],
}
impl Name {
    /// So that the longest name fits on the start button of the smallest screen.
    pub const MAX: usize = 24;
    /// `None` for an empty or long name, one with a control character, or one that
    /// ends in a number: that place is for the number of drives with one name.
    pub fn new(name: &str) -> Option<Self> {
        if name.trim() != name
            || name.is_empty()
            || name.len() > Self::MAX
            || name.chars().any(char::is_control)
            || name.ends_with(char::is_numeric)
        {
            return None;
        }
        let mut bytes = [0; Self::MAX];
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        Some(Self {
            len: name.len() as u8,
            bytes,
        })
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or_default()
    }
}

/// Why a drive cannot be chosen. Such a drive has no control at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Reading,
    Medium,
    NotEmpty,
    Unreadable,
    TooSmall,
    /// Another drive has the same identity.
    Twice,
}
impl Drive {
    fn refusal(&self) -> Option<Why> {
        if self.medium {
            return Some(Why::Medium);
        }
        let Some(entry) = self.entry else {
            return Some(Why::Reading);
        };
        match plan(&[entry], &entry.identity)?.action() {
            install_plan::Action::FormatBlank => None,
            install_plan::Action::Refuse(Refusal::TooSmall) => Some(Why::TooSmall),
            install_plan::Action::Refuse(Refusal::NotBlank)
                if entry.classification == Classification::Unknown =>
            {
                Some(Why::Unreadable)
            }
            install_plan::Action::Refuse(Refusal::NotBlank) => Some(Why::NotEmpty),
        }
    }
}

/// The parts of the work, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// Read the whole drive, before anything is written. The list of drives comes
    /// from a short look only.
    Compare,
    Write,
    Verify,
    /// A few last writes. This part cannot be stopped.
    Finish,
}
impl Part {
    pub const ALL: [Self; 4] = [Self::Compare, Self::Write, Self::Verify, Self::Finish];
}
/// Why the work ended before it was complete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    DriveChanged,
    /// The whole drive was read, and something is on it.
    DriveNotEmpty,
    MediumUnreadable,
    DriveErrors,
    /// The drive returns something else than what was written.
    DriveDiffers,
    Person,
}
/// What is on the drive after the work ended early.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum After {
    /// Nothing was written.
    Unchanged,
    Incomplete,
    /// Only a new look at the drive can tell.
    Unclear,
}
/// What the writer says about the work. The screen adds nothing to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Report {
    /// `done` of `total` sectors of this part; `total` 0 when it has no amount.
    Working {
        part: Part,
        done: u64,
        total: u64,
    },
    Stopped {
        reason: Reason,
        after: After,
    },
    Complete,
}

/// What the caller has to do now.
#[derive(Debug)]
pub enum Request {
    /// Read the inventory again and pass it to [`Installer::set_drives`].
    Look,
    /// The person agreed to exactly this plan. Compare the drive again first.
    Install(Confirmation),
    Stop,
    Restart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Plan,
    Where,
    Working { part: Part, done: u64, total: u64 },
    Stopped { reason: Reason, after: After },
    Complete,
}
/// Something the person can activate. What cannot be done now is not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    ChooseDrive,
    Install,
    /// Index in [`Installer::drives`].
    Drive(usize),
    Look,
    Earlier,
    Later,
    Back,
    Stop,
    ToPlan,
    Restart,
}

pub struct Installer {
    drives: [Option<Drive>; MAX_DRIVES],
    /// Another drive of the whole inventory has the same identity.
    twice: [bool; MAX_DRIVES],
    /// The inventory was read at least once.
    looked: bool,
    /// More drives than fit in the inventory.
    more: bool,
    chosen: Option<DiskEntry>,
    /// The chosen drive changed or went away since the choice.
    lost: bool,
    screen: Screen,
    /// The person asked to stop; the writer has not answered yet.
    stopping: bool,
    /// First drive on the screen, and how many fit. The drawing sets the last.
    first: usize,
    fits: usize,
    focus: Option<Control>,
    pressed: Option<Control>,
    /// When the first whole frame of this screen was visible.
    seen: Option<u64>,
    generation: u64,
}
impl Default for Installer {
    fn default() -> Self {
        Self::new()
    }
}
impl Installer {
    pub const fn new() -> Self {
        Self {
            drives: [None; MAX_DRIVES],
            twice: [false; MAX_DRIVES],
            looked: false,
            more: false,
            chosen: None,
            lost: false,
            screen: Screen::Plan,
            stopping: false,
            first: 0,
            fits: 1,
            focus: None,
            pressed: None,
            seen: None,
            generation: 1,
        }
    }
    pub fn screen(&self) -> Screen {
        self.screen
    }
    pub fn looked(&self) -> bool {
        self.looked
    }
    /// Drives that did not fit in the inventory; the screen says so.
    pub fn more(&self) -> bool {
        self.more
    }
    pub fn lost(&self) -> bool {
        self.lost
    }
    pub fn stopping(&self) -> bool {
        self.stopping
    }
    pub fn focus(&self) -> Option<Control> {
        self.focus
    }
    pub fn pressed(&self) -> Option<Control> {
        self.pressed
    }
    /// Changes with everything that is visible.
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn drives(&self) -> impl Iterator<Item = &Drive> {
        self.drives.iter().flatten()
    }
    /// The drives on this page, with their index.
    pub fn page(&self) -> impl Iterator<Item = (usize, &Drive)> {
        self.drives().enumerate().skip(self.first).take(self.fits)
    }
    /// Why the drive at `index` has no button; `None` when it has one.
    pub fn refusal(&self, index: usize) -> Option<Why> {
        let drive = self.drives().nth(index)?;
        drive
            .refusal()
            .or_else(|| self.twice[index].then_some(Why::Twice))
    }
    /// An installation from this medium was stopped on the drive at `index`.
    pub fn interrupted(&self, index: usize) -> bool {
        self.refusal(index).is_none()
            && self
                .drives()
                .nth(index)
                .and_then(|drive| drive.entry)
                .is_some_and(|entry| entry.classification != Classification::Blank)
    }
    pub fn chosen(&self) -> Option<(usize, &Drive)> {
        let entry = self.chosen?;
        self.drives()
            .enumerate()
            .find(|(_, drive)| drive.entry == Some(entry))
    }
    /// The number behind the name when several drives have the same one.
    pub fn number(&self, index: usize) -> Option<usize> {
        let name = self.drives().nth(index)?.name;
        let same = |(_, drive): &(usize, &Drive)| drive.name == name;
        (self.drives().enumerate().filter(same).count() > 1)
            .then(|| 1 + self.drives().enumerate().take(index).filter(same).count())
    }

    /// Replace the inventory. A choice stays only while the same drive, with
    /// the same size and content, is there exactly once.
    pub fn set_drives(&mut self, drives: &[Drive]) {
        self.drives = core::array::from_fn(|index| drives.get(index).copied());
        self.twice = core::array::from_fn(|index| {
            let identity = |drive: &Drive| drive.entry.map(|entry| entry.identity);
            drives
                .get(index)
                .and_then(identity)
                .is_some_and(|own| drives.iter().filter(|d| identity(d) == Some(own)).count() > 1)
        });
        self.more = drives.len() > MAX_DRIVES;
        self.looked = true;
        let index = self.chosen().map(|(index, _)| index);
        if self.chosen.is_some() && index.is_none_or(|index| self.refusal(index).is_some()) {
            self.chosen = None;
            self.lost = true;
        }
        self.first = 0;
        // A number in the list may now be another drive.
        if matches!(self.focus, Some(Control::Drive(_))) {
            self.focus = None;
        }
        self.unseen();
        self.changed();
    }
    fn forget(&mut self) {
        self.looked = false;
        self.more = false;
        self.drives = [None; MAX_DRIVES];
    }
    pub(crate) fn fits(&self) -> usize {
        self.fits
    }
    /// How many drives one page can show.
    pub fn set_fits(&mut self, fits: usize) {
        if self.fits != fits.max(1) {
            self.fits = fits.max(1);
            self.first = self.first / self.fits * self.fits;
            self.unseen();
            self.changed();
        }
    }
    /// What the writer says now. Only a running installation has reports.
    pub fn report(&mut self, report: Report) {
        if !matches!(self.screen, Screen::Working { .. }) {
            return;
        }
        let next = match report {
            Report::Working { part, done, total } => Screen::Working {
                part,
                done: done.min(total),
                total,
            },
            Report::Stopped { reason, after } => Screen::Stopped { reason, after },
            Report::Complete => Screen::Complete,
        };
        if next != self.screen {
            if matches!(next, Screen::Working { .. }) {
                self.screen = next;
                self.changed();
            } else {
                self.chosen = None;
                self.stopping = false;
                self.open(next, None);
            }
        }
    }

    /// The controls of this screen, in the order of Tab.
    pub fn controls(&self, mut each: impl FnMut(Control)) {
        match self.screen {
            Screen::Plan => {
                each(Control::ChooseDrive);
                if self.chosen().is_some() {
                    each(Control::Install);
                }
            }
            Screen::Where => {
                for (index, drive) in self.page() {
                    if drive.entry.is_some() && self.refusal(index).is_none() {
                        each(Control::Drive(index));
                    }
                }
                if self.first > 0 {
                    each(Control::Earlier);
                }
                if self.first + self.fits < self.drives().count() {
                    each(Control::Later);
                }
                each(Control::Look);
                each(Control::Back);
            }
            Screen::Working { part, .. } => {
                if !self.stopping && part != Part::Finish {
                    each(Control::Stop);
                }
            }
            Screen::Stopped { .. } => each(Control::ToPlan),
            Screen::Complete => each(Control::Restart),
        }
    }
    pub fn has(&self, control: Control) -> bool {
        let mut found = false;
        self.controls(|each| found |= each == control);
        found
    }
    fn changed(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.focus = self.focus.filter(|control| self.has(*control));
        self.pressed = self.pressed.filter(|control| self.has(*control));
    }
    /// What the person saw is no longer what is there: a press that began on it
    /// ends, and nothing counts before the new screen was visible.
    fn unseen(&mut self) {
        self.pressed = None;
        self.seen = None;
    }
    /// Everything that was drawn is on the screen. On a black screen the time to
    /// read starts again.
    pub fn painted(&mut self, now: u64, visible: bool) {
        self.seen = visible.then(|| self.seen.unwrap_or(now));
    }
    fn open(&mut self, screen: Screen, focus: Option<Control>) {
        self.screen = screen;
        self.focus = focus;
        self.unseen();
        self.changed();
    }
    fn step(&mut self, back: bool) {
        let (mut first, mut last, mut before, mut after) = (None, None, None, None);
        let focus = self.focus;
        self.controls(|control| {
            first = first.or(Some(control));
            if last.is_some() && last == focus {
                after = Some(control);
            }
            if focus == Some(control) {
                before = last;
            }
            last = Some(control);
        });
        self.focus = if back {
            before.or(last)
        } else {
            after.or(first)
        };
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn key(&mut self, event: KeyboardEvent, now: u64) -> Option<Request> {
        self.seen?;
        if event.modifiers.control() || event.modifiers.alt() || event.modifiers.super_key() {
            return None;
        }
        match (event.key, event.action) {
            (PhysicalKey::Tab, KeyAction::Press | KeyAction::Repeat) => {
                self.step(event.modifiers.shift());
                None
            }
            (PhysicalKey::Down | PhysicalKey::Right, KeyAction::Press | KeyAction::Repeat) => {
                self.step(false);
                None
            }
            (PhysicalKey::Up | PhysicalKey::Left, KeyAction::Press | KeyAction::Repeat) => {
                self.step(true);
                None
            }
            // A held key never agrees to anything: no repeat here.
            (PhysicalKey::Enter | PhysicalKey::Space, KeyAction::Press) => {
                self.focus.and_then(|control| self.activate(control, now))
            }
            (PhysicalKey::Escape, KeyAction::Press) if self.screen == Screen::Where => {
                self.activate(Control::Back, now)
            }
            _ => None,
        }
    }
    /// The pointer is over `control`. An action needs a press and a release on
    /// the same control.
    pub fn pointer(
        &mut self,
        control: Option<Control>,
        down: bool,
        up: bool,
        now: u64,
    ) -> Option<Request> {
        self.seen?;
        let control = control.filter(|control| self.has(*control));
        if down {
            self.pressed = control;
            self.focus = control.or(self.focus);
            self.generation = self.generation.wrapping_add(1);
        }
        if !up {
            return None;
        }
        let pressed = self.pressed.take()?;
        self.generation = self.generation.wrapping_add(1);
        (control == Some(pressed))
            .then(|| self.activate(pressed, now))
            .flatten()
    }
    /// The window lost the input: a press that began here ends here.
    pub fn cancel(&mut self) {
        if self.pressed.take().is_some() {
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// Nothing counts before it was visible, and consent only after a second,
    /// as for every question of the system.
    pub fn activate(&mut self, control: Control, now: u64) -> Option<Request> {
        let wait = if control == Control::Install {
            MONOTONIC_HZ
        } else {
            0
        };
        if now.saturating_sub(self.seen?) < wait || !self.has(control) {
            return None;
        }
        match control {
            Control::ChooseDrive => {
                self.lost = false;
                let index = self.chosen().map_or(0, |(index, _)| index);
                self.first = index / self.fits * self.fits;
                self.open(Screen::Where, None);
                self.focus = self.chosen().map(|(index, _)| Control::Drive(index));
                (!self.looked).then_some(Request::Look)
            }
            Control::Drive(index) => {
                let entry = self.drives().nth(index).and_then(|drive| drive.entry);
                self.chosen = entry;
                // Not on Install: pressing Enter twice must not agree as well.
                self.open(Screen::Plan, Some(Control::ChooseDrive));
                None
            }
            Control::Install => {
                // Planned against everything that is there, so that a drive that
                // is there twice never gets consent.
                let mut entries = [self.chosen?; MAX_DRIVES];
                let mut count = 0;
                for entry in self.drives().filter_map(|drive| drive.entry) {
                    entries[count] = entry;
                    count += 1;
                }
                let consent = plan(&entries[..count], &self.chosen?.identity)?.confirm()?;
                self.open(
                    Screen::Working {
                        part: Part::Compare,
                        done: 0,
                        total: 0,
                    },
                    None,
                );
                Some(Request::Install(consent))
            }
            Control::Look => {
                self.forget();
                self.open(Screen::Where, Some(Control::Look));
                Some(Request::Look)
            }
            Control::Earlier | Control::Later => {
                self.first = if control == Control::Later {
                    self.first + self.fits
                } else {
                    self.first.saturating_sub(self.fits)
                };
                self.open(Screen::Where, Some(control));
                None
            }
            Control::Back => {
                self.open(Screen::Plan, Some(Control::ChooseDrive));
                None
            }
            Control::Stop => {
                self.stopping = true;
                self.changed();
                Some(Request::Stop)
            }
            Control::ToPlan => {
                // The drives are not what they were: look again.
                self.forget();
                self.open(Screen::Plan, Some(Control::ChooseDrive));
                Some(Request::Look)
            }
            Control::Restart => Some(Request::Restart),
        }
    }
}
