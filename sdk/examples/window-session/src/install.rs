//! The screens of the installer: your plan, the licence, the drive, the work and its end.
//!
//! This module reads no drive and writes none, and it has no right to one. The
//! caller supplies what a read-only inventory found and carries out the
//! [`Request`]s; what stands on the screen during the work is only what the
//! writer reported.
//!
//! A display that is replaced starts this module anew, so it cannot know whether
//! an earlier one consented. Therefore init answers `Refused` only when no right
//! was given in this start, and the service answers `Look` during and after the
//! work with the state of that work, never with a list of drives. Init sends
//! `Refused` once for a consent and once when the service ended without a right,
//! the last also to a page that started later.
use install_plan::{
    parts::Row, plan, wire::MAX_DISKS, wire::ROWS, Action, Classification, Confirmation, DiskEntry,
    Refusal,
};
pub use install_plan::{
    wire::{Cannot, Drive, Message, Name, NoRows, Port, Tail, Unusable},
    Failure, Left, Progress, Stage, Stopped, LICENCE,
};
use nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;
use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};

pub mod render;
pub mod text;

/// The tag of every [`Message`] between this screen, init and the service.
pub const TAG: u64 = 0x494e_5354_414c_0001;

const MAX_DRIVES: usize = MAX_DISKS as usize;
/// Without an answer for this long, the screen says that it does not know.
const ANSWER: u64 = 5 * MONOTONIC_HZ;
/// The same during the work, where one flush of a slow drive takes long.
const REPORT: u64 = 120 * MONOTONIC_HZ;

/// Enough for the smallest surface; a longer text has no screen at all.
const MAX_PAGES: usize = 64;

/// Why a drive cannot be chosen. Such a drive has no control at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Medium,
    /// Other content, or the look at it failed: the writer does not tell which.
    NotEmpty,
    /// It has no identity of its own, or it does not read at all.
    Unreadable,
    TooSmall,
    /// Another drive has the same identity, or looks the same in everything that is shown.
    Twice,
    /// The kernel gives no access to it.
    Kernel(Unusable),
}
fn refusal(drive: &Drive) -> Option<Why> {
    if drive.medium {
        return Some(Why::Medium);
    }
    if let Some(why) = drive.unusable {
        return Some(Why::Kernel(why));
    }
    let Some(entry) = drive.entry else {
        return Some(Why::Unreadable);
    };
    match plan(&[entry], &entry.identity)?.action() {
        Action::FormatBlank => None,
        Action::Refuse(Refusal::TooSmall) => Some(Why::TooSmall),
        Action::Refuse(Refusal::NotBlank) => Some(Why::NotEmpty),
    }
}

/// The parts of the work, in their order. The last cannot be stopped.
pub const STAGES: [Stage; 4] = [Stage::Scan, Stage::Write, Stage::Check, Stage::Finish];

/// Why the work ended before it was complete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Writer(Failure),
    /// The system gave no right to write.
    Refused,
    /// The service ended before it got a right.
    Gone,
    NoAnswer,
}

/// What the caller has to do now.
#[derive(Debug)]
pub enum Request {
    /// Ask the service for a new list.
    Look,
    /// Ask the service what the table of a drive says: its list, its place and the first row.
    Inside(u32, u8, u16),
    /// Let the service open the chosen drive again, by its list and place. The consent goes
    /// out only after its answer that the drive is still what the list said.
    Again(u32, u8),
    /// The person agreed to exactly this plan. It goes to init, not to the service.
    Install(Confirmation),
    Stop,
    Restart,
    Shutdown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Plan,
    /// This page of the licence, once before the first choice of a drive.
    Licence(usize),
    Where,
    /// What the table of a drive says. It gives no choice.
    Inside {
        drive: usize,
        first: u16,
    },
    /// The person agreed, and the service opens that drive again.
    Again,
    Cannot(Cannot),
    /// Its code on a page of its own, to photograph or read out.
    Code(Cannot),
    /// `total` is 0 while the amount is not known.
    Working(Progress),
    Stopped {
        reason: Reason,
        left: Left,
    },
    Complete,
}
/// Something the person can activate. What cannot be done now is not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    ChooseDrive,
    Accept,
    Install,
    /// Index in [`Installer::drives`].
    Drive(usize),
    /// What is on the drive with this index.
    Inside(usize),
    Look,
    Earlier,
    Later,
    Back,
    Code,
    Stop,
    ToPlan,
    Restart,
    Shutdown,
}

pub struct Installer {
    drives: [Option<Drive>; MAX_DRIVES],
    /// The list these drives are of, and how many it has.
    list: Option<(u32, u8)>,
    /// The list is complete. Before that no drive of it is shown.
    looked: bool,
    chosen: Option<DiskEntry>,
    /// The chosen drive changed or went away since the choice.
    lost: bool,
    screen: Screen,
    /// Where each page of the licence ends in the text. The drawing sets them.
    pages: [u16; MAX_PAGES],
    accepted: bool,
    /// The person asked to stop; the writer has not answered yet.
    stopping: bool,
    /// The person asked for a restart or to shut down, which may already have begun.
    leaving: Option<Control>,
    /// Init could not do that.
    unrestarted: Option<Control>,
    /// There are more drives than the list can hold.
    too_many: bool,
    /// The service reported work: the right was given. That happens once in a
    /// start, so there is no way from there to other work.
    began: bool,
    /// The service reported the end of the work.
    ended: bool,
    /// Since when the service says nothing about the work.
    silent: Option<u64>,
    /// First drive on the screen, and how many fit. The drawing sets the last.
    first: usize,
    fits: usize,
    /// The rows of [`Screen::Inside`] that arrived, how many there are in all, or why
    /// there are none.
    rows: [Option<Row>; ROWS],
    total: u16,
    no_rows: Option<NoRows>,
    /// How many rows fit. The drawing sets it.
    rows_fit: usize,
    focus: Option<Control>,
    pressed: Option<Control>,
    /// When the first whole frame of this screen was visible.
    seen: Option<u64>,
    generation: u64,
    /// Changes when what the person saw is no longer what is there.
    view: u64,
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
            list: None,
            looked: false,
            chosen: None,
            lost: false,
            screen: Screen::Plan,
            pages: [0; MAX_PAGES],
            accepted: false,
            stopping: false,
            leaving: None,
            unrestarted: None,
            too_many: false,
            began: false,
            ended: false,
            silent: None,
            first: 0,
            fits: 1,
            rows: [None; ROWS],
            total: 0,
            no_rows: None,
            rows_fit: 1,
            focus: Some(Control::ChooseDrive),
            pressed: None,
            seen: None,
            generation: 1,
            view: 0,
        }
    }
    pub fn screen(&self) -> Screen {
        self.screen
    }
    pub fn looked(&self) -> bool {
        self.looked
    }
    pub fn too_many(&self) -> bool {
        self.too_many
    }
    pub fn lost(&self) -> bool {
        self.lost
    }
    pub fn stopping(&self) -> bool {
        self.stopping
    }
    /// The restart or shutdown that init could not do.
    pub fn unrestarted(&self) -> Option<Control> {
        self.unrestarted.filter(|control| self.has(*control))
    }
    pub fn shutting_down(&self) -> bool {
        self.leaving == Some(Control::Shutdown) && self.has(Control::Shutdown)
    }
    pub fn restart_refused(&mut self) {
        let other = [Control::Restart, Control::Shutdown];
        let there = || other.into_iter().find(|control| self.has(*control));
        self.unrestarted = self.leaving.or_else(there);
        self.leaving = None;
        // Install is there again: a press on the page before this one is no agreement.
        self.unseen();
        self.changed();
    }
    pub fn focus(&self) -> Option<Control> {
        self.focus
    }
    pub fn pressed(&self) -> Option<Control> {
        self.pressed
    }
    /// The first changes with everything that is visible. The second only when
    /// nothing counts before the new screen was visible: draw that at once.
    pub fn generation(&self) -> (u64, u64) {
        (self.generation, self.view)
    }
    pub fn drives(&self) -> impl Iterator<Item = &Drive> {
        self.drives.iter().flatten().filter(|_| self.looked)
    }
    /// The drives that get a row, with their index. The first one is the installation drive
    /// as the service knows it. When a disk with the same mark is in the list as well, that
    /// one stands for both: neither can be chosen.
    fn rows_shown(&self) -> impl Iterator<Item = (usize, &Drive)> {
        let twice = self.drives().next().is_some_and(|drive| drive.medium)
            && self.drives().skip(1).any(|drive| drive.medium);
        self.drives().enumerate().skip(twice.into())
    }
    /// How many drives go on one page of the list.
    fn per_page(&self) -> usize {
        if self.drives().all(|drive| drive.port == Port::Unknown) {
            return self.fits;
        }
        render::fits_told(self.fits, self.rows_shown().count())
    }
    /// The drives on this page, with their index.
    pub fn page(&self) -> impl Iterator<Item = (usize, &Drive)> {
        self.rows_shown().skip(self.first).take(self.per_page())
    }
    /// Why the drive at `index` has no button; `None` when it has one.
    pub fn refusal(&self, index: usize) -> Option<Why> {
        let drive = self.drives().nth(index)?;
        refusal(drive).or_else(|| {
            let own = drive.entry?.identity;
            let same = |other: &&Drive| other.entry.is_some_and(|entry| entry.identity == own);
            // Without word from the kernel about the number, the order in the list tells.
            let looks = |other: &&Drive| {
                other.port != Port::Unknown
                    && (other.name, other.capacity_sectors, other.port, other.tail)
                        == (drive.name, drive.capacity_sectors, drive.port, drive.tail)
            };
            (self.drives().filter(same).count() > 1 || self.drives().filter(looks).count() > 1)
                .then_some(Why::Twice)
        })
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
    /// Its table may say something: it answers and is not empty.
    pub fn has_inside(&self, index: usize) -> bool {
        self.drives().nth(index).is_some_and(|drive| {
            let filled = |entry: DiskEntry| entry.classification != Classification::Blank;
            !drive.medium && drive.entry.is_some_and(filled)
        })
    }
    /// The rows on this page once all of them are there, or why there are none.
    pub fn inside(&self) -> Option<Result<&[Option<Row>], NoRows>> {
        let Screen::Inside { first, .. } = self.screen else {
            return None;
        };
        if let Some(why) = self.no_rows {
            return Some(Err(why));
        }
        let count = usize::from(self.total.checked_sub(first)?).min(self.rows_fit);
        let rows = &self.rows[..count];
        (count > 0 && rows.iter().all(Option::is_some)).then_some(Ok(rows))
    }
    pub(crate) fn set_rows_fit(&mut self, fit: usize) {
        self.rows_fit = fit.clamp(1, ROWS);
    }
    fn look_inside(&mut self, drive: usize, first: u16) -> Option<Request> {
        self.rows = [None; ROWS];
        (self.total, self.no_rows) = (0, None);
        self.open(Screen::Inside { drive, first }, None);
        Some(Request::Inside(self.list?.0, drive as u8, first))
    }
    /// An answer about a table counts only for the question on the screen.
    fn told(&mut self, list: u32, index: u8, answer: Result<(u16, u16, Row), NoRows>) {
        let Screen::Inside { drive, first } = self.screen else {
            return;
        };
        if self.list.map(|own| own.0) != Some(list) || drive != usize::from(index) {
            return;
        }
        match answer {
            Ok((at, total, row)) => {
                let place = at.checked_sub(first).map(usize::from);
                let Some(own) = place.and_then(|at| self.rows.get_mut(at)) else {
                    return;
                };
                *own = Some(row);
                self.total = total;
            }
            Err(why) => self.no_rows = Some(why),
        }
        if self.inside().is_some() {
            self.unseen();
            self.changed();
        }
    }
    pub fn chosen(&self) -> Option<(usize, &Drive)> {
        let entry = self.chosen?;
        self.drives()
            .enumerate()
            .find(|(_, drive)| drive.entry == Some(entry))
    }
    /// The end of the number that the drive gives about itself: four characters, or more
    /// when another drive has the same name and the same four.
    pub fn tail(&self, index: usize) -> Option<&str> {
        let drive = self.drives().nth(index)?;
        let end = |drive: &Drive| (drive.name, drive.tail.map(|tail| Tail::new(tail.last(4))));
        let same = self
            .drives()
            .filter(|other| end(other) == end(drive))
            .count()
            > 1;
        Some(drive.tail.as_ref()?.last(if same { Tail::MAX } else { 4 }))
    }
    /// The number behind the name when several drives have the same one.
    pub fn number(&self, index: usize) -> Option<usize> {
        let name = self.drives().nth(index)?.name;
        let same = |(_, drive): &(usize, &Drive)| drive.name == name;
        let before = |row: &(usize, &Drive)| same(row) && row.0 < index;
        (self.rows_shown().filter(same).count() > 1)
            .then(|| 1 + self.rows_shown().filter(before).count())
    }

    /// One drive of a list. It counts when the whole list is there.
    fn listed(&mut self, list: (u32, u8), drive: Option<(u8, Drive)>) {
        if self.list != Some(list) {
            self.forget();
            self.list = Some(list);
        }
        if let Some((index, drive)) = drive {
            self.drives[usize::from(index)] = Some(drive);
        }
        if self.looked || self.drives.iter().flatten().count() == usize::from(list.1) {
            self.complete();
        }
    }
    /// A choice stays only while the same drive, with the same size and content,
    /// is there exactly once.
    fn complete(&mut self) {
        self.looked = true;
        let index = self.chosen().map(|(index, _)| index);
        if self.chosen.is_some() && index.is_none_or(|index| self.refusal(index).is_some()) {
            self.chosen = None;
            self.lost = true;
        }
        // That a choice was lost is said first, on the page of the plan.
        if self.choosing() && !self.lost && !self.drives().any(|drive| !drive.medium) {
            let reason = if self.drives().count() > 1 {
                Cannot::MatchingMedia
            } else {
                Cannot::NoDrive
            };
            return self.cannot(reason);
        }
        self.first = 0;
        // A number in the list may now be another drive.
        if matches!(self.focus, Some(Control::Drive(_) | Control::Inside(_))) {
            self.focus = None;
        }
        self.unseen();
        self.changed();
    }
    /// The list is forgotten, so that a next choice asks again.
    fn cannot(&mut self, why: Cannot) {
        self.forget();
        self.close(Screen::Cannot(why));
        self.step(false);
    }
    fn forget(&mut self) {
        self.looked = false;
        self.too_many = false;
        self.list = None;
        self.drives = [None; MAX_DRIVES];
        self.unseen();
        self.changed();
    }
    pub(crate) fn fits(&self) -> usize {
        self.fits
    }
    /// Divide the licence: `end` tells where the page that begins at an offset ends.
    pub(crate) fn set_pages(&mut self, end: impl Fn(usize) -> usize) {
        let mut at = 0;
        for page in &mut self.pages {
            at = end(at);
            *page = at as u16;
        }
        if let Screen::Licence(_) = self.screen {
            self.open(Screen::Licence(0), None);
        }
    }
    /// The pages of the licence. 0 when no surface was given or the text does not fit in them.
    pub fn pages(&self) -> usize {
        let last = |end: &u16| usize::from(*end) == LICENCE.len();
        self.pages.iter().position(last).map_or(0, |page| page + 1)
    }
    pub fn licence(&self, page: usize) -> &'static str {
        let from = page.checked_sub(1).map_or(0, |before| self.pages[before]);
        &LICENCE[from.into()..self.pages[page].into()]
    }
    /// How many drives one page can show.
    pub fn set_fits(&mut self, fits: usize) {
        if self.fits != fits.max(1) {
            self.fits = fits.max(1);
            self.first = self.first / self.per_page() * self.per_page();
            self.unseen();
            self.changed();
        }
    }
    /// What the service says. It is not trusted to say that nothing was written
    /// before it answered: only init knows that, see [`Self::refused`].
    pub fn hear(&mut self, message: Message) -> Option<Request> {
        // The service answers questions about its newest list only, so the drives come back.
        if let (
            Screen::Inside { drive, .. },
            Message::Drive(..) | Message::NoDrives(_) | Message::TooMany(_) | Message::Cannot(_),
        ) = (self.screen, message)
        {
            self.open(Screen::Where, Some(Control::Inside(drive)));
        }
        if let Message::Again { list, index } = message {
            return self.again(list, index);
        }
        // Any other answer to the same question is a new list: the drive changed.
        if self.screen == Screen::Again
            && matches!(
                message,
                Message::Drive(..)
                    | Message::NoDrives(_)
                    | Message::TooMany(_)
                    | Message::Cannot(_)
            )
        {
            self.open(Screen::Plan, Some(Control::ChooseDrive));
        }
        match message {
            // The last picture stays.
            _ if self.shutting_down() => {}
            Message::Drive(place, drive) if self.choosing() => {
                self.listed((place.list, place.total), Some((place.index, drive)));
            }
            Message::NoDrives(list) if self.choosing() => self.listed((list, 0), None),
            Message::TooMany(_) if self.choosing() => {
                self.forget();
                self.too_many = true;
            }
            Message::Row {
                list,
                index,
                at,
                total,
                row,
            } => self.told(list, index, Ok((at, total, row))),
            Message::NoRows { list, index, why } => self.told(list, index, Err(why)),
            Message::Cannot(reason) if self.choosing() => self.cannot(Cannot::from_reason(reason)),
            // Also after silence, and on a page that replaces one that broke off:
            // this is now happening to the drive.
            Message::Working(progress) if !self.ended => {
                self.began = true;
                // A service that reports on but does not stop has not answered.
                if !self.stopping {
                    self.silent = None;
                }
                let next = Screen::Working(progress);
                if !matches!(self.screen, Screen::Working(_)) {
                    self.open(next, None);
                } else if next != self.screen {
                    self.screen = next;
                    self.changed();
                }
            }
            Message::Stopped(Stopped { why, left }) if !self.ended => {
                self.ended = true;
                self.end(Reason::Writer(why), left);
            }
            Message::Complete if !self.ended => {
                self.ended = true;
                self.close(Screen::Complete);
            }
            _ => {}
        }
        None
    }
    /// The drive is open and still what the list said: only now the consent goes out.
    fn again(&mut self, list: u32, index: u8) -> Option<Request> {
        let chosen = self.chosen()?.0;
        if self.screen != Screen::Again
            || self.leaving.is_some()
            || (self.list?.0, chosen) != (list, index.into())
        {
            return None;
        }
        // Planned against everything that is there, so that a drive that
        // is there twice never gets consent.
        let mut entries = [self.chosen?; MAX_DRIVES];
        let mut count = 0;
        for entry in self.drives().filter_map(|drive| drive.entry) {
            entries[count] = entry;
            count += 1;
        }
        let identity = self.chosen?.identity;
        let consent = plan(&entries[..count], &identity)?.confirm()?;
        self.open(
            Screen::Working(Progress {
                stage: Stage::Scan,
                done: 0,
                total: 0,
            }),
            None,
        );
        self.silent = None;
        Some(Request::Install(consent))
    }
    /// One message as it arrived. Only init can say that the right was never given.
    pub fn receive(&mut self, from_init: bool, tag: u64, payload: &[u8]) -> Option<Request> {
        match Message::decode(payload).filter(|_| tag == TAG) {
            Some(Message::Refused) if from_init => self.refused(),
            Some(message) if !from_init => return self.hear(message),
            _ => {}
        }
        None
    }
    /// Init is certain that the right to write was never given. Without a consent
    /// to answer, the service has ended.
    pub fn refused(&mut self) {
        if self.began || self.ended || self.shutting_down() {
            return;
        }
        let reason = match self.screen {
            Screen::Working(_)
            | Screen::Stopped {
                reason: Reason::NoAnswer,
                ..
            } => Reason::Refused,
            _ => Reason::Gone,
        };
        self.end(reason, Left::Unchanged);
    }
    /// Silence does not tell what is on the drive.
    pub fn tick(&mut self, now: u64) {
        if !matches!(self.screen, Screen::Working(_)) {
            return;
        }
        let since = *self.silent.get_or_insert(now);
        let limit = if self.began { REPORT } else { ANSWER };
        if now.saturating_sub(since) >= limit {
            // The work may still be going on: a later report shows it again.
            self.end(Reason::NoAnswer, Left::Unclear);
        }
    }
    fn end(&mut self, reason: Reason, left: Left) {
        self.close(Screen::Stopped { reason, left });
    }
    fn close(&mut self, screen: Screen) {
        self.silent = None;
        self.chosen = None;
        self.stopping = false;
        self.open(screen, None);
    }
    /// During the work and at its end the drives are not on the screen. While a
    /// restart may begin, no list counts, so that nobody can agree to a write.
    fn choosing(&self) -> bool {
        self.leaving.is_none()
            && matches!(
                self.screen,
                Screen::Plan | Screen::Licence(_) | Screen::Where
            )
    }

    /// The controls of this screen, in the order of Tab.
    pub fn controls(&self, mut each: impl FnMut(Control)) {
        match self.screen {
            Screen::Plan => {
                // Once the computer shuts down, nobody can agree to a write any more.
                if self.leaving.is_none() {
                    each(Control::ChooseDrive);
                    if self.chosen().is_some() {
                        each(Control::Install);
                    }
                }
                each(Control::Shutdown);
            }
            Screen::Licence(_) if self.leaving.is_some() => each(Control::Shutdown),
            Screen::Licence(page) => {
                if page + 1 < self.pages() {
                    each(Control::Later);
                }
                if page > 0 {
                    each(Control::Earlier);
                }
                [Control::Accept, Control::Shutdown, Control::Back]
                    .into_iter()
                    .for_each(each);
            }
            Screen::Where => {
                for (index, _) in self.page() {
                    if self.refusal(index).is_none() {
                        each(Control::Drive(index));
                    }
                    if self.has_inside(index) {
                        each(Control::Inside(index));
                    }
                }
                if self.first > 0 {
                    each(Control::Earlier);
                }
                if self.first + self.per_page() < self.rows_shown().count() {
                    each(Control::Later);
                }
                each(Control::Look);
                each(Control::Back);
                // Perhaps nobody is there to answer. A slow drive may still do so.
                if !self.looked && !self.too_many {
                    each(Control::Restart);
                }
            }
            Screen::Inside { first, .. } => {
                if first > 0 {
                    each(Control::Earlier);
                }
                let shown = self.inside().and_then(Result::ok).map_or(0, <[_]>::len);
                if shown > 0 && usize::from(first) + shown < usize::from(self.total) {
                    each(Control::Later);
                }
                each(Control::Back);
            }
            // Perhaps nobody is there to answer.
            Screen::Again => {
                each(Control::Back);
                each(Control::Restart);
            }
            Screen::Cannot(why) => {
                // A drive is found only at a start; the rest helps while the computer is off.
                let first = [Control::Shutdown, Control::Restart];
                let first = if why == Cannot::NoDrive {
                    [first[1], first[0]]
                } else {
                    first
                };
                first.into_iter().for_each(&mut each);
                each(Control::Code);
                each(Control::Back);
            }
            Screen::Code(_) => each(Control::Back),
            Screen::Working(progress) => {
                // Before the first report there is nothing to stop yet, and the
                // request would come before the consent.
                if self.began && !self.stopping && progress.stage != Stage::Finish {
                    each(Control::Stop);
                }
            }
            // Only without the right can the person choose again in this start, unless the
            // kernel refuses every drive from now on.
            Screen::Stopped {
                reason: Reason::Refused,
                ..
            } => {
                each(Control::ToPlan);
                each(Control::Restart);
            }
            // A copy that may be complete must start without the installation drive. In silence
            // the work may go on; the writer withstands a power cut at every write.
            Screen::Complete
            | Screen::Stopped {
                left: Left::Unclear,
                ..
            } => each(Control::Shutdown),
            Screen::Stopped { .. } => each(Control::Restart),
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
        self.view = self.view.wrapping_add(1);
    }
    /// Everything that was drawn is on the screen. On a black screen the time to
    /// read starts again.
    pub fn painted(&mut self, now: u64, visible: bool) {
        if !visible {
            self.pressed = None;
        }
        self.seen = visible.then(|| self.seen.unwrap_or(now));
    }
    fn open(&mut self, screen: Screen, focus: Option<Control>) {
        // The code page belongs to the same refusal, including any failed power action.
        if !matches!(screen, Screen::Code(_)) && !matches!(self.screen, Screen::Code(_)) {
            self.unrestarted = None;
        }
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
            (PhysicalKey::Escape, KeyAction::Press) if self.has(Control::Back) => {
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
            self.pressed = control.filter(|control| self.ready(*control, now));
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
    /// The control is there and visible, and consent had a second to be read.
    fn ready(&self, control: Control, now: u64) -> bool {
        let consent = matches!(control, Control::Accept | Control::Install);
        let wait = u64::from(consent) * MONOTONIC_HZ;
        self.seen
            .is_some_and(|seen| now.saturating_sub(seen) >= wait)
            && self.has(control)
    }

    /// Nothing counts before it was visible, and consent only after a second,
    /// as for every question of the system.
    pub fn activate(&mut self, control: Control, now: u64) -> Option<Request> {
        // Init owns the first power request. Its reply carries no action identifier.
        if self.leaving.is_some() || !self.ready(control, now) {
            return None;
        }
        match control {
            Control::ChooseDrive if !self.accepted => {
                self.open(Screen::Licence(0), None);
                None
            }
            Control::ChooseDrive | Control::Accept => {
                self.accepted = true;
                if self.lost {
                    // The plan showed the lost choice instead of the empty-list reason.
                    self.forget();
                    self.lost = false;
                }
                let chosen = self.chosen().map(|(index, _)| index);
                let row = self
                    .rows_shown()
                    .position(|(index, _)| Some(index) == chosen);
                self.first = row.unwrap_or(0) / self.per_page() * self.per_page();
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
            Control::Inside(index) => self.look_inside(index, 0),
            Control::Install => {
                let place = u8::try_from(self.chosen()?.0).ok()?;
                let list = self.list?.0;
                self.open(Screen::Again, None);
                Some(Request::Again(list, place))
            }
            Control::Look => {
                self.forget();
                self.open(Screen::Where, Some(Control::Look));
                Some(Request::Look)
            }
            Control::Earlier | Control::Later => {
                if let Screen::Licence(page) = self.screen {
                    let page = if control == Control::Later {
                        page + 1
                    } else {
                        page - 1
                    };
                    self.open(Screen::Licence(page), Some(control));
                    return None;
                }
                if let Screen::Inside { drive, first } = self.screen {
                    let step = self.rows_fit as u16;
                    let first = if control == Control::Later {
                        first + step
                    } else {
                        first.saturating_sub(step)
                    };
                    return self.look_inside(drive, first);
                }
                self.first = if control == Control::Later {
                    self.first + self.per_page()
                } else {
                    self.first.saturating_sub(self.per_page())
                };
                self.open(Screen::Where, Some(control));
                None
            }
            Control::Back => {
                match self.screen {
                    Screen::Inside { drive, .. } => {
                        self.open(Screen::Where, Some(Control::Inside(drive)));
                    }
                    Screen::Code(why) => self.open(Screen::Cannot(why), Some(Control::Code)),
                    _ => self.open(Screen::Plan, Some(Control::ChooseDrive)),
                }
                None
            }
            Control::Code => {
                if let Screen::Cannot(why) = self.screen {
                    self.open(Screen::Code(why), Some(Control::Back));
                }
                None
            }
            Control::Stop => {
                (self.stopping, self.silent) = (true, None);
                self.changed();
                Some(Request::Stop)
            }
            Control::ToPlan => {
                // The drives are not what they were: look again.
                self.forget();
                self.open(Screen::Plan, Some(Control::ChooseDrive));
                Some(Request::Look)
            }
            Control::Restart | Control::Shutdown => {
                (self.leaving, self.unrestarted) = (Some(control), None);
                self.changed();
                Some(if control == Control::Restart {
                    Request::Restart
                } else {
                    Request::Shutdown
                })
            }
        }
    }
}
