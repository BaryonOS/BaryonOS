//! One layout for the picture, the pointer and assistive technology.
use super::{
    text::{self, Amount, Line},
    Cannot, Control, Failure, Installer, Left, Progress, Reason, Screen, Why, LICENCE, STAGES,
};
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_graphics::{
    theme::{self, Palette},
    tokens::{component::button_large as button, SPACE_2, SPACE_3, SPACE_4, SPACE_6},
    Canvas, Font, Icon, Rect, Size, Weight,
};
use ui_core::semantics::{Actions, Live, Node, Rect as Bounds, Role, States};

const WIDTH: u32 = 640;
const MARGIN: u32 = 24;
const BAR: u32 = 6;
/// A drive on the screen: its name, what is on it and a button.
const DRIVE: u32 = 112;
/// More when the kernel says how a drive is connected.
const LINE: u32 = 24;
/// A drive that cannot be used: its name and two lines with the reason.
const REFUSED: u32 = 84;

const PLAIN: Kind = Kind::Text {
    strong: false,
    live: false,
};

/// One thing on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Title,
    /// `live`: spoken when it changes.
    Text {
        strong: bool,
        live: bool,
    },
    /// A code to read out, as large as a title.
    Code,
    Card,
    Button {
        control: Control,
        primary: bool,
    },
    /// A part of the work: done, running or still to come.
    Step(core::cmp::Ordering),
    Progress {
        done: u64,
        total: u64,
    },
}
#[derive(Clone, Copy, Debug)]
pub struct Item<'a> {
    pub kind: Kind,
    pub bounds: Rect,
    pub text: &'a str,
}

#[derive(Clone, Copy)]
pub struct View<'a> {
    installer: &'a Installer,
    width: u32,
    height: u32,
    scale: u32,
}

/// Use the large installer layout from Full HD upwards, including drive pagination.
/// Keep unsupported scales intact so the view still rejects them.
pub fn installer_scale(width: u32, height: u32, scale: u32) -> u32 {
    if scale == 1 && width >= 1920 && height >= 1080 {
        2
    } else {
        scale
    }
}

/// `None` for a surface on which the screens do not fit, or for more drives on a
/// page than [`fits`] on it.
pub fn view(installer: &Installer, width: u32, height: u32, scale: u32) -> Option<View<'_>> {
    let scale = installer_scale(width, height, scale);
    (matches!(scale, 1 | 2)
        && (600 * scale..=8192).contains(&width)
        && (440 * scale..=8192).contains(&height)
        && installer.fits() <= fits(height, scale)
        && (!matches!(installer.screen(), Screen::Licence(_)) || installer.pages() > 0))
        .then_some(View {
            installer,
            width,
            height,
            scale,
        })
}
/// How many of `count` drives go on a page when each also has a line about its connection;
/// `fits` is how many go without. A list on one page has no second row of buttons.
pub(super) fn fits_told(fits: usize, count: usize) -> usize {
    let (without, with) = (
        (DRIVE + SPACE_2) as usize,
        (DRIVE + LINE + SPACE_2) as usize,
    );
    if count * with <= fits * without + (button::HEIGHT + SPACE_4) as usize {
        fits
    } else {
        (fits * without / with).max(1)
    }
}
/// How many drives fit on one page of this surface.
pub fn fits(height: u32, scale: u32) -> usize {
    // The margins and padding, the title, a notice, and two rows of buttons.
    let rest = 2 * MARGIN + 2 * SPACE_6 + 36 + 24 + 2 * (button::HEIGHT + SPACE_4);
    ((height / scale.max(1)).saturating_sub(rest) / (DRIVE + SPACE_2)).max(1) as usize
}

/// Divide the licence into pages for this surface.
pub fn paginate(installer: &mut Installer, width: u32, height: u32, scale: u32) {
    let scale = installer_scale(width, height, scale);
    // What stands around the text, with every button.
    let width = column(width, scale);
    let mut nowhere = |_: Item<'_>| {};
    let mut around = Column::new(width, scale, &mut nowhere);
    around.licence_head(LICENCE.len(), LICENCE.len());
    around.licence_foot(|_| true);
    let room = height.saturating_sub(2 * SPACE_6 * scale) as i32 - around.y;
    installer.set_pages(|from| {
        let mut end = LICENCE.len();
        let mut nowhere = |_: Item<'_>| {};
        let mut column = Column::new(width, scale, &mut nowhere);
        column.licence_text(&LICENCE[from..], &mut |line, bottom| {
            let fits = bottom <= room;
            if !fits {
                end = line.as_ptr() as usize - LICENCE.as_ptr() as usize;
            }
            fits
        });
        end
    });
    let mut around = Column::new(width, scale, &mut nowhere);
    around.inside_head("W", true);
    around.text(false, false, UI.ins_inside_note());
    around.gap(SPACE_2);
    around.inside_foot(|_| true);
    let room = height.saturating_sub(2 * SPACE_6 * scale) as i32 - around.y;
    // What it is for, and its name.
    let row = 2 * font(PLAIN, scale).height() + SPACE_2 * scale;
    installer.set_rows_fit(room.max(0) as usize / row as usize);
}
fn column(width: u32, scale: u32) -> u32 {
    (width.saturating_sub(2 * (MARGIN + SPACE_6) * scale)).min(WIDTH * scale)
}

/// Lines of `text` that are at most `width` wide, broken at spaces.
pub(crate) fn wrap<'t>(font: Font, text: &'t str, width: u32, mut each: impl FnMut(&'t str)) {
    let mut rest = text;
    while !rest.is_empty() {
        // Each letter is measured once: a page with much text must not take long to draw.
        let (mut advance, mut space, mut end) = (0u64, None, rest.len());
        for (at, letter) in rest.char_indices() {
            if letter == ' ' && at > 0 {
                space = Some(at);
            }
            advance += u64::from(font.advance_64(letter));
            if advance > u64::from(width) * 64 {
                if let Some(space) = space {
                    end = space;
                    break;
                }
            }
        }
        each(&rest[..end]);
        rest = rest[end..].trim_start();
    }
}

/// Places items from top to bottom inside one column.
struct Column<'o> {
    x: i32,
    y: i32,
    width: u32,
    scale: u32,
    out: &'o mut dyn FnMut(Item<'_>),
}
impl<'o> Column<'o> {
    fn new(width: u32, scale: u32, out: &'o mut dyn FnMut(Item<'_>)) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            scale,
            out,
        }
    }
    fn licence_head(&mut self, page: usize, pages: usize) {
        let title = Line::of(format_args!("{} ({page} / {pages})", UI.ins_licence()));
        self.title(title.as_str());
        self.text(true, false, UI.ins_licence_draft());
        self.gap(SPACE_2);
    }
    fn licence_foot(&mut self, has: impl Fn(Control) -> bool) {
        let all = [
            (Control::Later, false, UI.ins_page_later()),
            (Control::Earlier, false, UI.ins_page_earlier()),
            (Control::Accept, false, UI.ins_accept()),
            (Control::Shutdown, false, UI.ins_decline()),
            (Control::Back, false, UI.editor_back()),
        ];
        self.gap(SPACE_4);
        self.present(all, has);
    }
    /// One line for each paragraph of `text`. `go_on` hears each line and where the page
    /// must reach for it, before it is placed; a heading stays with what follows it.
    fn licence_text<'t>(&mut self, text: &'t str, go_on: &mut dyn FnMut(&'t str, i32) -> bool) {
        let mut going = true;
        for (index, paragraph) in text.split_inclusive('\n').enumerate() {
            let words = paragraph.trim_end();
            let strong = words.starts_with("# ");
            let kind = Kind::Text {
                strong,
                live: false,
            };
            let font = font(kind, self.scale);
            if index > 0 {
                self.gap(SPACE_2);
            }
            let mut first = strong;
            wrap(font, words, self.width, |line| {
                let height = font.height() as i32;
                let after = if strong {
                    2 * height + self.px(SPACE_2)
                } else {
                    0
                };
                going = going && go_on(line, self.y + height + after);
                if going {
                    let shown = if first {
                        line.get(2..).unwrap_or("")
                    } else {
                        line
                    };
                    first = false;
                    self.put(kind, font.height(), shown);
                }
            });
            if !going {
                return;
            }
        }
    }
    /// What is on a drive: its name, and why it cannot be used.
    fn inside_head(&mut self, name: &str, filled: bool) {
        self.title(UI.ins_inside());
        self.text(true, false, name);
        if filled {
            self.text(false, false, UI.ins_why_not_empty());
        }
        self.gap(SPACE_3);
    }
    fn inside_foot(&mut self, has: impl Fn(Control) -> bool) {
        let all = [
            (Control::Earlier, false, UI.ins_parts_earlier()),
            (Control::Later, false, UI.ins_parts_later()),
            (Control::Back, false, UI.editor_back()),
        ];
        self.gap(SPACE_4);
        self.present(all, has);
    }
    /// The buttons that are there now.
    fn present<const N: usize>(
        &mut self,
        mut all: [(Control, bool, &str); N],
        has: impl Fn(Control) -> bool,
    ) {
        let mut count = 0;
        for index in 0..N {
            if has(all[index].0) {
                all[count] = all[index];
                count += 1;
            }
        }
        self.buttons(&all[..count]);
    }
    fn px(&self, value: u32) -> i32 {
        (value * self.scale) as i32
    }
    fn gap(&mut self, value: u32) {
        self.y += self.px(value);
    }
    fn put(&mut self, kind: Kind, height: u32, text: &str) {
        (self.out)(Item {
            kind,
            bounds: Rect::new(self.x, self.y, self.width, height),
            text,
        });
        self.y += height as i32;
    }
    fn title(&mut self, text: &str) {
        let font = font(Kind::Title, self.scale);
        wrap(font, text, self.width, |line| {
            self.put(Kind::Title, font.height(), line);
        });
        self.gap(SPACE_3);
    }
    fn text(&mut self, strong: bool, live: bool, text: &str) {
        let kind = Kind::Text { strong, live };
        let font = font(kind, self.scale);
        wrap(font, text, self.width, |line| {
            self.put(kind, font.height(), line)
        });
    }
    /// Buttons beside each other; one that does not fit starts a new row.
    fn buttons(&mut self, buttons: &[(Control, bool, &str)]) {
        let (left, height) = (self.x, button::HEIGHT * self.scale);
        let mut x = left;
        for &(control, primary, text) in buttons {
            let kind = Kind::Button { control, primary };
            let width = (font(kind, self.scale).measure(text)
                + (2 * button::INSET + icon(control).map_or(0, |_| button::ICON + button::GAP))
                    * self.scale)
                .min(self.width);
            if x > left && x + width as i32 > left + self.width as i32 {
                x = left;
                self.y += height as i32 + self.px(SPACE_2);
            }
            (self.out)(Item {
                kind,
                bounds: Rect::new(x, self.y, width, height),
                text,
            });
            x += width as i32 + self.px(SPACE_2);
        }
        self.y += height as i32;
    }
}
fn font(kind: Kind, scale: u32) -> Font {
    match kind {
        Kind::Title | Kind::Code => Font::new(Size::Title, Weight::Semibold, scale == 2),
        Kind::Text { strong: true, .. } | Kind::Button { .. } => {
            Font::new(Size::Body, Weight::Semibold, scale == 2)
        }
        _ => Font::new(Size::Body, Weight::Regular, scale == 2),
    }
}
fn icon(control: Control) -> Option<Icon> {
    Some(match control {
        Control::Accept | Control::Install | Control::Drive(_) => Icon::Check,
        Control::Look => Icon::Refresh,
        Control::Earlier | Control::Back => Icon::ChevronLeft,
        Control::Later | Control::ToPlan => Icon::ChevronRight,
        Control::Restart | Control::Shutdown => Icon::Power,
        Control::ChooseDrive | Control::Code | Control::Inside(_) | Control::Stop => return None,
    })
}

impl View<'_> {
    /// "Internal drive (2), 512 GB"
    /// `both`: where no line of its own tells the end of the number, it stands behind a name
    /// that another drive has as well.
    fn drive_name(&self, index: usize, size: bool, both: bool) -> Line {
        let Some(drive) = self.installer.drives().nth(index) else {
            return Line::of(format_args!(""));
        };
        let sectors = drive
            .entry
            .map_or(drive.capacity_sectors, |entry| entry.capacity_sectors);
        let name = drive.name.as_str();
        // A drive that was not opened has only its place behind the installation drive.
        if sectors == 0 {
            return Line::of(format_args!("{name} ({index})"));
        }
        let name = match (self.installer.number(index), self.installer.tail(index)) {
            (Some(_), Some(tail)) if both => Line::of(format_args!("{name} ({tail})")),
            (Some(number), None) => Line::of(format_args!("{name} ({number})")),
            _ => Line::of(format_args!("{name}")),
        };
        if !size {
            return name;
        }
        Line::of(format_args!("{}, {}", name.as_str(), Amount(sectors)))
    }
    fn connection(&self, index: usize) -> Option<Line> {
        let drive = self.installer.drives().nth(index)?;
        text::connection(drive, self.installer.tail(index))
    }
    /// The content from `y`; returns where it ends.
    fn content(&self, y: i32, out: &mut dyn FnMut(Item<'_>)) -> i32 {
        let s = self.scale;
        let width = column(self.width, s);
        let mut c = Column {
            x: ((self.width - width) / 2) as i32,
            y,
            width,
            scale: s,
            out,
        };
        match self.installer.screen() {
            Screen::Plan => self.plan(&mut c),
            Screen::Licence(page) => {
                c.licence_head(page + 1, self.installer.pages());
                if self.installer.shutting_down() || self.installer.unrestarted().is_some() {
                    self.unrestarted(&mut c);
                } else {
                    c.licence_text(self.installer.licence(page), &mut |_, _| true);
                }
                c.licence_foot(|control| self.installer.has(control));
            }
            Screen::Where => self.place(&mut c),
            Screen::Inside { drive, .. } => {
                let filled = self.installer.refusal(drive) == Some(Why::NotEmpty);
                c.inside_head(self.drive_name(drive, true, true).as_str(), filled);
                match self.installer.inside() {
                    None => c.text(false, true, UI.ins_inside_looking()),
                    Some(Err(why)) => c.text(false, true, text::no_rows(why)),
                    Some(Ok(rows)) => {
                        let font = font(PLAIN, s);
                        for row in rows.iter().flatten() {
                            c.put(PLAIN, font.height(), text::row(row).as_str());
                            let name = text::row_name(row, |line| font.measure(line) <= width);
                            if let Some(name) = name {
                                c.put(PLAIN, font.height(), name.as_str());
                            }
                            c.gap(SPACE_2);
                        }
                        c.text(false, false, UI.ins_inside_note());
                    }
                }
                self.unrestarted(&mut c);
                c.inside_foot(|control| self.installer.has(control));
            }
            Screen::Cannot(why) => {
                // On a small surface the reason stands only on the page with the code.
                let room = (self.height - 2 * SPACE_6 * s) as i32;
                let mut measure = Column {
                    y: 0,
                    out: &mut |_| {},
                    ..c
                };
                self.cannot(&mut measure, why, true);
                let whole = measure.y <= room;
                self.cannot(&mut c, why, whole);
            }
            Screen::Again => {
                c.title(UI.ins_opening());
                if let Some((index, _)) = self.installer.chosen() {
                    c.text(true, false, self.drive_name(index, true, true).as_str());
                }
                c.text(false, false, UI.ins_none_written());
                self.unrestarted(&mut c);
                c.gap(SPACE_4);
                c.buttons(&[
                    (Control::Back, true, UI.editor_back()),
                    (Control::Restart, false, UI.restart()),
                ]);
            }
            Screen::Code(why) => {
                c.title(UI.ins_keep_code());
                c.text(false, false, UI.ins_photo());
                c.gap(SPACE_4);
                c.put(Kind::Code, font(Kind::Code, s).height(), why.code());
                c.gap(SPACE_4);
                let (_, reasons, _) = text::cannot(why);
                for each in reasons {
                    c.text(false, false, each);
                }
                c.gap(SPACE_2);
                c.text(false, false, UI.ins_none_written());
                c.gap(SPACE_4);
                c.buttons(&[(Control::Back, true, UI.editor_back())]);
            }
            Screen::Working(Progress { stage, done, total }) => {
                c.title(UI.ins_installing());
                if total > 0 {
                    c.put(Kind::Progress { done, total }, BAR * s, text::part(stage));
                    c.gap(SPACE_2);
                    let line = Line::of(format_args!("{} / {}", Amount(done), Amount(total)));
                    c.text(false, false, line.as_str());
                }
                c.gap(SPACE_2);
                let now = STAGES.iter().position(|each| *each == stage).unwrap_or(0);
                for (index, each) in STAGES.into_iter().enumerate() {
                    c.put(Kind::Step(index.cmp(&now)), 32 * s, text::part(each));
                }
                c.gap(SPACE_3);
                if self.installer.stopping() {
                    c.text(false, true, UI.ins_stopping());
                } else {
                    c.text(false, false, UI.ins_leave_on());
                    if self.installer.has(Control::Stop) {
                        c.gap(SPACE_4);
                        c.text(false, false, UI.ins_stop_means());
                        c.gap(SPACE_2);
                        c.buttons(&[(Control::Stop, false, UI.ins_stop())]);
                    }
                }
            }
            Screen::Stopped { reason, left } => {
                let (title, what) = text::reason(reason);
                c.title(title);
                c.text(false, true, what);
                c.gap(SPACE_2);
                let now = match left {
                    Left::Unchanged if reason == Reason::Gone => UI.ins_none_written(),
                    Left::Unchanged => UI.ins_unchanged(),
                    Left::Incomplete => UI.ins_incomplete(),
                    Left::Unclear => UI.ins_unclear(),
                };
                c.text(true, true, now);
                // The whole drive was read before the first write. Another drive was not.
                if left == Left::Incomplete && reason != Reason::Writer(Failure::Changed) {
                    c.text(false, true, UI.ins_no_files());
                }
                if matches!(reason, Reason::Writer(_) | Reason::Gone) && left != Left::Unclear {
                    c.text(false, true, UI.ins_try_again());
                }
                self.unrestarted(&mut c);
                c.gap(SPACE_6);
                let restart = (Control::Restart, reason != Reason::Refused, UI.restart());
                if reason == Reason::Refused {
                    c.buttons(&[(Control::ToPlan, true, UI.ins_to_plan()), restart]);
                } else if self.installer.has(Control::Shutdown) {
                    c.buttons(&[(Control::Shutdown, true, UI.shutdown())]);
                } else {
                    c.buttons(&[restart]);
                }
            }
            Screen::Complete => {
                c.title(UI.ins_complete());
                c.text(false, true, UI.ins_take_out());
                self.unrestarted(&mut c);
                c.gap(SPACE_6);
                c.buttons(&[(Control::Shutdown, true, UI.shutdown())]);
            }
        }
        c.y
    }
    fn cannot(&self, c: &mut Column<'_>, why: Cannot, whole: bool) {
        let (steps, reasons, mind) = text::cannot(why);
        c.title(UI.ins_cannot());
        c.text(true, false, UI.ins_do());
        for each in steps {
            c.text(false, false, each);
        }
        self.unrestarted(c);
        c.gap(SPACE_3);
        let mut buttons = [
            (Control::Shutdown, true, UI.shutdown()),
            (Control::Restart, false, UI.restart()),
            (Control::Code, false, UI.ins_keep_code()),
            (Control::Back, false, UI.editor_back()),
        ];
        if why == Cannot::NoDrive {
            buttons[..2].reverse();
            (buttons[0].1, buttons[1].1) = (true, false);
        }
        c.buttons(&buttons);
        c.gap(SPACE_3);
        if whole {
            for each in reasons {
                c.text(false, false, each);
            }
            c.gap(SPACE_2);
        }
        if let Some(mind) = mind {
            c.text(true, false, mind);
            c.gap(SPACE_2);
        }
        // Only a start with a token gives the right to write.
        c.text(false, false, UI.ins_none_written());
        let code = Line::of(format_args!("{} {}", UI.ins_code(), why.code()));
        c.text(true, false, code.as_str());
    }
    fn unrestarted(&self, c: &mut Column<'_>) {
        let what = if self.installer.shutting_down() {
            // The last picture stays when the computer cannot turn itself off.
            UI.ins_shutting_down()
        } else {
            match self.installer.unrestarted() {
                None => return,
                Some(Control::Shutdown) => UI.ins_no_shutdown(),
                Some(_) => UI.ins_no_restart(),
            }
        };
        c.gap(SPACE_2);
        c.text(false, true, what);
    }
    fn plan(&self, c: &mut Column<'_>) {
        c.title(UI.ins_plan());
        c.text(false, false, UI.ins_nothing_written());
        self.unrestarted(c);
        c.gap(SPACE_6);
        let leave = (Control::Shutdown, false, UI.ins_not_now());
        if self.installer.shutting_down() {
            return c.buttons(&[leave]);
        }
        c.text(true, false, UI.ins_place());
        let chosen = self.installer.chosen().map(|(index, _)| index);
        match chosen {
            Some(index) => {
                c.text(false, false, self.drive_name(index, true, false).as_str());
                if let Some(line) = self.connection(index) {
                    c.text(false, false, line.as_str());
                }
            }
            None if self.installer.lost() => c.text(false, true, UI.ins_lost()),
            None => c.text(false, false, UI.ins_no_place()),
        }
        c.gap(SPACE_3);
        let Some(index) = chosen else {
            return c.buttons(&[(Control::ChooseDrive, true, UI.conflict_choose()), leave]);
        };
        c.buttons(&[(Control::ChooseDrive, false, UI.ins_change())]);
        c.gap(SPACE_6);
        c.text(false, false, UI.ins_read_first());
        c.gap(SPACE_3);
        // The act and the drive stand on the button itself.
        let name = self.drive_name(index, false, true);
        let install = text::install_on(name.as_str(), self.installer.interrupted(index));
        c.buttons(&[(Control::Install, true, install.as_str()), leave]);
    }
    fn place(&self, c: &mut Column<'_>) {
        let s = self.scale;
        c.title(UI.ins_where());
        if self.installer.too_many() {
            c.text(false, true, UI.ins_too_many());
        } else if !self.installer.looked() {
            c.text(false, true, UI.ins_looking());
        } else if self.installer.drives().next().is_none() {
            c.text(false, true, UI.ins_no_drives());
        } else {
            c.text(false, false, UI.ins_nothing_written());
        }
        self.unrestarted(c);
        c.gap(SPACE_2);
        let chosen = self.installer.chosen().map(|(index, _)| index);
        for (index, _) in self.installer.page() {
            let why = self.installer.refusal(index);
            let inside_button = (Control::Inside(index), false, UI.ins_inside());
            let has_inside = self.installer.has_inside(index);
            let height = if why.is_some() && !has_inside {
                REFUSED
            } else {
                DRIVE
            };
            let connection = self.connection(index);
            let height = height + connection.map_or(0, |_| LINE);
            let card = Rect::new(c.x, c.y, c.width, height * s);
            let name = self.drive_name(index, true, false);
            (c.out)(Item {
                kind: Kind::Card,
                bounds: card,
                text: name.as_str(),
            });
            let mut inside = Column {
                x: card.x + (SPACE_4 * s) as i32,
                y: card.y + (SPACE_3 * s) as i32,
                width: card.width - 2 * SPACE_4 * s,
                scale: s,
                out: &mut *c.out,
            };
            inside.text(true, false, name.as_str());
            if let Some(line) = connection {
                inside.text(false, false, line.as_str());
            }
            match why {
                Some(why) if has_inside => {
                    if why == Why::NotEmpty {
                        inside.text(false, false, UI.ins_not_empty());
                    } else {
                        inside.text(false, false, text::why(why).as_str());
                    }
                    inside.gap(SPACE_2);
                    inside.buttons(&[inside_button]);
                }
                Some(why) => inside.text(false, false, text::why(why).as_str()),
                None => {
                    let what = if self.installer.interrupted(index) {
                        UI.ins_interrupted()
                    } else {
                        UI.ins_empty()
                    };
                    inside.text(false, false, what);
                    inside.gap(SPACE_2);
                    let label = if chosen == Some(index) {
                        UI.ins_chosen()
                    } else {
                        UI.ins_use()
                    };
                    let use_button = (Control::Drive(index), false, label);
                    if has_inside {
                        inside.buttons(&[use_button, inside_button]);
                    } else {
                        inside.buttons(&[use_button]);
                    }
                }
            }
            c.y += card.height as i32;
            c.gap(SPACE_2);
        }
        c.gap(SPACE_2);
        // The model decides which of these are there.
        let all = [
            (Control::Earlier, false, UI.ins_earlier()),
            (Control::Later, false, UI.ins_later()),
            (Control::Look, false, UI.ins_look()),
            (Control::Back, false, UI.editor_back()),
            (Control::Restart, false, UI.restart()),
        ];
        c.present(all, |control| self.installer.has(control));
    }
    /// The panel behind everything, and where its content begins.
    pub(crate) fn panel(&self) -> (Rect, i32) {
        let s = self.scale;
        let pad = SPACE_6 * s;
        let height = self.content(0, &mut |_| {}) as u32 + 2 * pad;
        let width = (self.width - 2 * MARGIN * s).min(WIDTH * s + 2 * pad);
        let y = (self.height.saturating_sub(height) / 2) as i32;
        (
            Rect::new(((self.width - width) / 2) as i32, y, width, height),
            y + pad as i32,
        )
    }
    /// Everything on the screen, in reading order.
    pub fn items(&self, out: &mut dyn FnMut(Item<'_>)) {
        self.content(self.panel().1, out);
    }
    pub fn hit(&self, x: i32, y: i32) -> Option<Control> {
        let mut found = None;
        self.items(&mut |item| {
            if let Kind::Button { control, .. } = item.kind {
                if item.bounds.contains(x, y) {
                    found = Some(control);
                }
            }
        });
        found
    }

    pub fn draw(&self, canvas: &mut Canvas<'_>, p: Palette) {
        let s = self.scale;
        theme::wallpaper(canvas, Rect::new(0, 0, self.width, self.height), p);
        let (panel, _) = self.panel();
        canvas.rounded_rect(panel, 18 * s, p.surface);
        canvas.stroke_rounded_rect(panel, 18 * s, s, p.border);
        self.items(&mut |item| {
            let r = item.bounds;
            let font = font(item.kind, s);
            let middle = r.y + (r.height as i32 - font.height() as i32) / 2;
            match item.kind {
                Kind::Title | Kind::Code | Kind::Text { strong: true, .. } => {
                    canvas.text(r.x, r.y, item.text, font, p.text);
                }
                Kind::Text { .. } => {
                    canvas.text(r.x, r.y, item.text, font, p.muted);
                }
                Kind::Card => {
                    canvas.stroke_rounded_rect(r, 12 * s, s, p.border);
                }
                Kind::Progress { done, total } => {
                    canvas.rounded_rect(r, r.height / 2, p.border);
                    let width = (u128::from(r.width) * u128::from(done) / u128::from(total)) as u32;
                    canvas.rounded_rect(Rect { width, ..r }, r.height / 2, p.accent);
                }
                Kind::Step(at) => {
                    let mark = Rect::new(r.x, r.y + 7 * s as i32, 18 * s, 18 * s);
                    if at.is_lt() {
                        canvas.icon(mark, Icon::Check, p.accent, 2 * s);
                    } else if at.is_eq() {
                        canvas.icon(mark, Icon::ChevronRight, p.accent, 2 * s);
                    }
                    let color = if at.is_eq() { p.text } else { p.muted };
                    canvas.text(r.x + 28 * s as i32, middle, item.text, font, color);
                }
                Kind::Button { control, primary } => {
                    let pressed = self.installer.pressed() == Some(control);
                    let (fill, ink) = if primary {
                        (p.accent, p.background)
                    } else {
                        (p.surface, p.text)
                    };
                    let radius = button::RADIUS * s;
                    canvas.rounded_rect(r, radius, fill);
                    if !primary {
                        let edge = if pressed { p.accent } else { p.border };
                        canvas.stroke_rounded_rect(r, radius, s, edge);
                    }
                    if self.installer.focus() == Some(control) {
                        // Inside the button, in the colour that differs from its fill.
                        let inset = 3 * s;
                        let ring = Rect::new(
                            r.x + inset as i32,
                            r.y + inset as i32,
                            r.width.saturating_sub(2 * inset),
                            r.height.saturating_sub(2 * inset),
                        );
                        canvas.stroke_rounded_rect(ring, radius - inset, 2 * s, ink);
                    }
                    let mut x = r.x + (button::INSET * s) as i32;
                    if let Some(icon) = icon(control) {
                        let size = button::ICON * s;
                        let y = r.y + ((r.height - size) / 2) as i32;
                        canvas.icon(Rect::new(x, y, size, size), icon, ink, 2 * s);
                        x += (size + button::GAP * s) as i32;
                    }
                    canvas.text(x, middle, item.text, font, ink);
                }
            }
        });
    }

    /// The same screen for assistive technology: the window, then each item.
    pub fn semantics(&self, out: &mut dyn FnMut(Node<'_>)) {
        out(Node {
            id: 1,
            role: Role::Window,
            label: UI.ins_plan(),
            bounds: Bounds {
                x: 0,
                y: 0,
                width: self.width,
                height: self.height,
            },
            ..Node::default()
        });
        let mut id = 1;
        self.items(&mut |item| {
            // Every drive has the same words on its button.
            let drive;
            id += 1;
            let mut node = Node {
                id,
                parent: 1,
                label: item.text,
                bounds: Bounds {
                    x: item.bounds.x.max(0) as u32,
                    y: item.bounds.y.max(0) as u32,
                    width: item.bounds.width,
                    height: item.bounds.height,
                },
                ..Node::default()
            };
            match item.kind {
                Kind::Title => {
                    node.role = Role::Heading;
                    node.level = Some(1);
                }
                Kind::Code | Kind::Text { live: false, .. } => node.role = Role::Text,
                Kind::Text { live: true, .. } => {
                    node.role = Role::Status;
                    node.live = Live::Polite;
                }
                Kind::Card => node.role = Role::Group,
                Kind::Step(at) => {
                    node.role = Role::Text;
                    node.description = Some(text::step(at));
                    if at.is_eq() {
                        node.live = Live::Polite;
                    }
                }
                Kind::Progress { done, total } => {
                    node.role = Role::ProgressBar;
                    let whole = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
                    node.range = Some((whole(done), 0, whole(total)));
                }
                Kind::Button { control, .. } => {
                    node.role = Role::Button;
                    node.actions = Actions::ACTIVATE;
                    node.states = States::ENABLED;
                    if let Control::Drive(index) | Control::Inside(index) = control {
                        drive = self.drive_name(index, true, true);
                        node.description = Some(drive.as_str());
                    }
                    if self.installer.focus() == Some(control) {
                        node.states = node.states | States::FOCUSED;
                    }
                }
            }
            out(node);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nieuw_os_graphics::{probe, Size, Weight};
    use std::vec::Vec;

    #[test]
    fn a_paragraph_breaks_at_the_last_space_that_fits_and_reads_each_letter_once() {
        let font = Font::new(Size::Body, Weight::Regular, false);
        let texts = [
            "one two  three four  five",
            "verylongwordwithoutanyspace then short",
            "\u{3b1}\u{3b2}\u{3b3} \u{3b4}\u{3b5}\u{3b6} \u{3b7}\u{3b8}\u{3b9} \u{3ba}\u{3bb}",
            " leading and trailing ",
        ];
        for text in texts {
            for width in 1..=font.measure(text) + 1 {
                let mut lines = Vec::new();
                wrap(font, text, width, |line| lines.push(line));
                let mut rest = text;
                for line in &lines {
                    let mut end = rest.len();
                    while font.measure(&rest[..end]) > width {
                        match rest[..end].rfind(' ') {
                            Some(space) if space > 0 => end = space,
                            _ => break,
                        }
                    }
                    assert_eq!(*line, &rest[..end], "{width}");
                    rest = rest[end..].trim_start();
                }
                assert_eq!(rest, "");
            }
        }
        // A long paragraph costs no more for each letter than a short one.
        let long = "word ".repeat(400);
        let reads = probe::letter_reads(|| wrap(font, &long, 200, |_| {}));
        assert!(
            !reads.is_empty() && reads.len() < 2 * long.len(),
            "{}",
            reads.len()
        );
    }
}
