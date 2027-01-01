//! Where the panel, its texts and its controls are. Drawing, hit testing and SEM1 share it.
use super::*;

impl<B: AuthBroker, E: ProfileEnrolment> Shell<B, E> {
    /// Place of `lines()[line]` in `panel`.
    pub(crate) fn line_bounds(&self, line: usize, panel: Rect, scale: u32) -> Rect {
        if self.page == Page::Settings {
            return self
                .settings
                .text_bounds(panel, scale, self.settings_view())[1 + line];
        }
        let s = scale as i32;
        let (x, y) = if self.sign_in_form() {
            let [_, first, second, .., last] = self.form_rows(scale);
            // The first line begins under the field, which grows with its row.
            let first = first + self.row(scale) - 44;
            let place = [152 + first, 178 + second, 330 + last][line.min(2)];
            (20 + self.wide(20), place)
        } else {
            (28, self.panel_rows(panel, scale).1[line.min(3)])
        };
        let room = panel.width - 2 * x * scale;
        Rect::new(
            panel.x + (x * scale) as i32,
            panel.y + y as i32 * s,
            room,
            self.text_height(self.lines()[line.min(3)], room, scale),
        )
    }
    /// Place of the notice in `panel`.
    pub(crate) fn notice_bounds(&self, panel: Rect, scale: u32) -> Rect {
        let s = scale as i32;
        if self.says_above() {
            let side = if self.entry_page() { 12 } else { 28 };
            let room = panel.width - 2 * side * scale;
            return Rect::new(
                panel.x + (side * scale) as i32,
                panel.y + (self.panel_rows(panel, scale).0 * scale) as i32,
                room,
                self.text_height(self.notice(), room, scale),
            );
        }
        let form = self.sign_in_form();
        let size = if form { Size::Body } else { Size::Small };
        let x = if form { 20 + self.wide(20) } else { 28 };
        let room = panel.width - 2 * x * scale;
        let (y, height) = if form {
            let y = 210 + self.form_rows(scale)[3];
            (
                (y * scale) as i32,
                self.text_height(self.notice(), room, scale),
            )
        } else {
            // The last line keeps its place and the lines before it are above. The page of a
            // damaged system has its buttons there, and nothing below it.
            let font = self.font(size, Weight::Regular, scale);
            let lines = settings::wrap(self.notice_line(), font, room)
                .count()
                .max(1) as u32;
            let more = (lines - 1) * settings::line_height(font, scale) * scale;
            let above = if self.broker.recovery_copy() { 0 } else { more };
            let up = 22 * s + (self.taller(size, scale) * scale + above) as i32;
            (panel.height as i32 - up, font.height() + more)
        };
        Rect::new(panel.x + (x * scale) as i32, panel.y + y, room, height)
    }
    pub(super) fn lock_font(width: u32, height: u32, scale: u32) -> Font {
        let w = width / scale;
        let em = if height / scale <= 540 {
            64 * scale
        } else if w <= 850 {
            (width * 16 / 100).clamp(80 * scale, 128 * scale)
        } else {
            ((width * 116 + 500) / 1000)
                .min(height / 5)
                .clamp(72 * scale, 192 * scale)
        };
        Font::clock(em)
    }

    pub(crate) fn font(&self, size: Size, weight: Weight, scale: u32) -> Font {
        Font::new(size, weight, scale == 2).percent(self.text_percent())
    }
    /// The letters for a line of a page. A secret gets private ones: other processes can
    /// measure which letters of the language file were read. It is found by where it is kept,
    /// so it does not matter which page shows it. A new secret on the screen is added here.
    pub(super) fn body_for(&self, text: &str, scale: u32) -> Font {
        let font = self.font(Size::Body, Weight::Regular, scale);
        let at = text.as_ptr();
        let within = |kept: &[u8]| kept.as_ptr_range().contains(&at);
        if within(self.flow.password_to_show().as_bytes())
            || within(&self.recovery_key.bytes)
            || self.recovery_copy.iter().any(|group| within(&group.bytes))
        {
            font.private()
        } else {
            font
        }
    }
    /// A width that holds the same text at the chosen size.
    pub(crate) fn wide(&self, length: u32) -> u32 {
        length * u32::from(self.text_percent().clamp(100, 200)) / 100
    }
    /// How much higher one line is than at 100 percent.
    pub(crate) fn taller(&self, size: Size, scale: u32) -> u32 {
        let font = |percent| {
            let font = Font::new(size, Weight::Regular, scale == 2).percent(percent);
            settings::line_height(font, scale)
        };
        font(self.text_percent()) - font(100)
    }
    pub(crate) fn row(&self, scale: u32) -> u32 {
        settings::row_height(self.font(Size::Body, Weight::Regular, scale), scale).max(44)
    }
    /// The lines of a text above the controls; one line, as drawn, at 100 percent.
    /// Only the first choices and the pages of the recovery copy, of a forgotten password and of a new recovery key
    /// have more to say. A
    /// change of page repaints the panel alone, so a longer line would lose its end.
    pub(super) fn wrapped<'a>(
        &self,
        text: &'a str,
        room: u32,
        scale: u32,
    ) -> impl Iterator<Item = &'a str> {
        let font = self.body_for(text, scale);
        let one_line = !self.broker.recovery_copy()
            && self.forgot == Forgot::No
            && self.page != Page::RecoveryKey
            && !setup::choice_page(self.page)
            && !self.says_above();
        let room = if self.text_percent() <= 100 && one_line {
            u32::MAX / 64
        } else {
            room
        };
        settings::wrap(text, font, room)
    }
    pub(super) fn text_step(&self, font: Font, scale: u32) -> u32 {
        if self.text_percent() > 100
            && matches!(
                self.page,
                Page::Question | Page::Capability | Page::RecoveryKey
            )
        {
            font.em() + 4 * scale
        } else {
            settings::line_height(font, scale) * scale
        }
    }

    /// Physical height of a text above the controls.
    pub(super) fn text_height(&self, text: &str, room: u32, scale: u32) -> u32 {
        let font = self.font(Size::Body, Weight::Regular, scale);
        let more = self.wrapped(text, room, scale).count().max(1) as u32 - 1;
        font.height() + more * self.text_step(font, scale)
    }
    /// The sign-in form: how far the label, the field, the second line, the notice,
    /// the button and the last row move down.
    pub(super) fn form_rows(&self, scale: u32) -> [u32; 6] {
        let line = self.taller(Size::Body, scale);
        let label = self.taller(Size::Small, scale);
        let field = label + line;
        if line == 0 {
            return [0; 6];
        }
        // The smallest screen has 244 logical pixels above the keyboard.
        // Leave room between the field and Unlock for Caps Lock and two notice lines.
        let button = field + 24;
        [
            label,
            field,
            field,
            field.saturating_sub(10),
            button,
            button + self.row(scale) - 44,
        ]
    }
    /// Where the detail and each line begin, and how far the controls move down.
    pub(super) fn text_rows(&self, panel_width: u32, scale: u32) -> (u32, [u32; 4], u32) {
        let entry = self.entry_page();
        let room = panel_width.saturating_sub(if entry { 24 } else { 56 } * scale);
        let line = settings::line_height(self.font(Size::Body, Weight::Regular, scale), scale);
        let usual = line - self.taller(Size::Body, scale);
        let more =
            |text| (self.wrapped(text, room, scale).count() as u32 * line).max(usual) - usual;
        let mut down = self.taller(Size::Title, scale);
        let detail = if entry { 62 } else { 76 } + down;
        down += more(self.detail());
        let lines = self.lines();
        let lines = core::array::from_fn(|n| {
            let top = 120 + 34 * n as u32 + down;
            down += more(lines[n]);
            if self.text_percent() > 100 && !lines[n].is_empty() {
                // Half of the space between the lines.
                down = down.saturating_sub(7);
            }
            top
        });
        (detail, lines, down)
    }

    pub(super) fn compact_request(&self, panel: Rect, scale: u32, down: u32) -> bool {
        let last = match self.page {
            Page::Question => 288,
            Page::Capability => 352,
            // Its two buttons can stand side by side.
            Page::RecoveryKey => 266,
            // Its second row of buttons can stand close under the first.
            Page::RecoveryCopy if self.reset != Reset::Off => 228 + self.row(scale),
            _ => return false,
        };
        self.text_percent() > 100
            && panel.y + ((last + down + self.row(scale) + 4) * scale) as i32
                > self.notice_bounds(panel, scale).y
    }

    pub(super) fn panel_rows(&self, panel: Rect, scale: u32) -> (u32, [u32; 4], u32) {
        let rows = self.text_rows(panel.width, scale);
        if !self.compact_request(panel, scale, rows.2) {
            return rows;
        }
        // Keep the entire request above both actions, including wrapped names.
        let detail = 4 + self
            .font(Size::Title, Weight::Regular, scale)
            .height()
            .div_ceil(scale);
        let step = self
            .text_step(self.font(Size::Body, Weight::Regular, scale), scale)
            .div_ceil(scale);
        let height =
            |text| self.wrapped(text, panel.width - 56 * scale, scale).count() as u32 * step;
        let mut y = detail + height(self.detail()) + 4;
        let lines = self.lines().map(|text| {
            let at = y;
            y += height(text);
            at
        });
        (detail, lines, rows.2)
    }

    pub fn panel(&self, width: u32, height: u32, scale: u32) -> Rect {
        #[cfg(any(test, feature = "document-apps"))]
        if let Some(view) = self.app_question((width, height, scale)) {
            return view.panel();
        }
        if let Some(installer) = &self.installer {
            return install::render::view(installer, width, height, scale)
                .map_or(Rect::new(0, 0, width, height), |view| view.panel().0);
        }
        if self.entry_page() {
            let (w, h) = (width / scale, height / scale);
            let inset = (38 * w).clamp(20_000, 72_000)
                + if w <= 850 {
                    30 * w
                } else {
                    (70 * w).min(144_000)
                };
            let left = (inset + 500) / 1000;
            let x = ((left - 12) * scale) as i32;
            // Bound minute and focus damage to the widest clock plus its insets.
            // A distinct width forces a new background on leaving the entry pages.
            let entry_width = (self.wide(544) * scale).min(width - x as u32);
            if self.page != Page::Lock {
                // Keep the entire decision and the refusal text inside the cover
                // even at the minimum 500 logical pixels of height.
                let panel_height = match self.page {
                    Page::Users => self.users_back_y() as u32 + 72,
                    // The long text leaves less room for a notice below the buttons.
                    Page::Auth if self.broker.recovery_copy() => 304 - self.long_text_up(),
                    Page::Auth if self.forgot != Forgot::No => 312 - self.long_text_up(),
                    // As high as the form, so that no button comes where another one was.
                    Page::Auth if self.ended() => 420,
                    Page::Auth if self.flow.selected_account() == Some(Account::VmGuest) => 304,
                    // The portrait stays in view on the lowest screen.
                    Page::Auth if self.sign_in_form() => 420,
                    // Without the two ways that do not exist yet, see `controls`.
                    _ if self.text_percent() > 100 && h < 600 => 296,
                    _ => 408,
                } + if self.sign_in_form() {
                    self.form_rows(scale)[5]
                } else {
                    self.text_rows(entry_width, scale).2
                };
                let panel_height = panel_height * scale;
                let mut y = (height.saturating_sub(panel_height) / 2) as i32;
                if self.text_percent() > 100 {
                    // Clear of Restart and Shut down as long as there is room.
                    let bottom = (height - 92 * scale) as i32;
                    // As with the keyboard, the portrait can move behind the bar.
                    y = y.min(bottom - panel_height as i32);
                    if !self.sign_in_form() {
                        y = y.max(52 * scale as i32);
                    }
                }
                if let Some(board) = self.keyboard(width, height, scale) {
                    // The button of the form stays 8 above the board. On a low
                    // screen the portrait goes behind the band at the top.
                    let form = 316 + self.form_rows(scale)[4];
                    y = y.min(board.bounds().y - (form * scale) as i32);
                }
                return Rect::new(x, y, entry_width, panel_height);
            }
            // Leave room for enlarged dates and a second line for the zone.
            let extra = self.taller(Size::Title, scale)
                + if self.text_percent() > 100 && entry_width < self.wide(544) * scale {
                    settings::line_height(self.font(Size::Small, Weight::Regular, scale), scale)
                } else {
                    0
                };
            let block = extra * scale
                + Self::lock_font(width, height, scale).height()
                + if h <= 540 { 147 } else { 185 } * scale;
            let lift = if w >= 1000 && h >= 640 {
                height * 15 / 1000
            } else {
                0
            };
            // Include the clock overhang and focus outline in minute damage.
            return Rect::new(
                x,
                ((height - block) / 2 - lift - 8 * scale) as i32,
                entry_width,
                block + 32 * scale,
            );
        }
        if self.page == Page::Settings {
            let w = (width / scale).min(settings::WIDTH);
            let available = (height / scale).saturating_sub(44);
            let h = available.min(settings::HEIGHT);
            return Rect::new(
                ((width / scale - w) / 2 * scale) as i32,
                ((44 + (available - h) / 2) * scale) as i32,
                w * scale,
                h * scale,
            );
        }
        let limit = match self.page {
            Page::Launcher => 860,
            Page::Search => 480,
            Page::Language | Page::Keyboard => 720,
            _ => 568,
        };
        let w = (width / scale).saturating_sub(48).min(self.wide(limit));
        let preferred_height = match self.page {
            Page::Settings => 368,
            Page::Unlocking | Page::Welcome => 320,
            Page::ProfileName => 352,
            Page::Storage => 384,
            Page::Keyboard => 620,
            page if setup::choice_page(page) => 480,
            // The start with a recovery key has two rows of buttons at every size.
            Page::RecoveryCopy if self.reset != Reset::Off => 380,
            Page::Password | Page::RecoveryCopy => 360,
            Page::RecoveryKey => 394,
            Page::Summary => 416,
            Page::Session => 400,
            Page::Capability => 432,
            Page::Question => 360,
            Page::Search => 158 + 5 * 44 + 32,
            // Back row at 112 + 56 per slot + 16, 44 high, then the notice.
            Page::Launcher => {
                112 + 56 * (self.app_count + usize::from(self.quantum.is_some())) as u32
                    + 16
                    + 44
                    + 52
            }
            _ => 476,
        } + match self.page {
            Page::Search => self.taller(Size::Title, scale) + 6 * (self.row(scale) - 44),
            _ => self.text_rows(w * scale, scale).2,
        };
        let height = self
            .keyboard(width, height, scale)
            .map_or(height, |board| board.bounds().y as u32);
        if setup_field_page(self.page) && self.keyboard.is_some() {
            // Use the area between the top bar and the keyboard, even at 800 × 500.
            let h = (height / scale - 44).min(preferred_height);
            return Rect::new(
                ((width / scale - w) / 2 * scale) as i32,
                ((44 * scale + height - h * scale) / 2) as i32,
                w * scale,
                h * scale,
            );
        }
        // Larger letters use the whole room under the bar at the top.
        let large = self.text_percent() > 100 || setup::choice_page(self.page);
        let margin = match self.keyboard {
            _ if large => 60,
            Some(_) => 96,
            None => 112,
        };
        let h = (height / scale)
            .saturating_sub(margin)
            .min(preferred_height);
        Rect::new(
            ((width / scale - w) / 2 * scale) as i32,
            (if large {
                52 + (height / scale).saturating_sub(60 + h) / 2
            } else {
                (height / scale - h) / 2
            } * scale) as i32,
            w * scale,
            h * scale,
        )
    }
    /// The part of `panel` that is on the screen.
    pub(crate) fn visible_panel(&self, panel: Rect) -> Rect {
        let above = (-panel.y).max(0);
        Rect::new(
            panel.x,
            panel.y + above,
            panel.width,
            panel.height - above as u32,
        )
    }
    // The board uses a 520 px results column and a 340 px preview. Collapse
    // to one column rather than clipping the preview or shrinking hit targets.
    pub(super) fn menu_divider(&self, p: Rect, scale: u32) -> Option<u32> {
        (p.width >= self.wide(800) * scale).then_some(self.wide(520) * scale)
    }

    pub(crate) fn menu_detail_bounds(&self, panel: Rect, scale: u32) -> Rect {
        let column = self.menu_divider(panel, scale).unwrap_or(panel.width);
        let room = column.saturating_sub(48 * scale);
        let top = 79 + self.taller(Size::Title, scale);
        Rect::new(
            panel.x + 24 * scale as i32,
            panel.y + (top * scale) as i32,
            room,
            self.text_height(self.detail(), room, scale),
        )
    }

    /// What to say about an app that does not run.
    pub(crate) fn run_status(&self, index: usize) -> Option<&'static str> {
        match self.run[index] {
            Run::Running => None,
            Run::Ended if self.closed[index] => Some(UI.closed()),
            Run::Ended => Some(UI.app_stopped()),
            Run::Starting => Some(UI.app_starting()),
            Run::NotStarted => Some(UI.app_not_started()),
            Run::TooOften => Some(UI.app_too_often()),
            Run::NoRoom => Some(UI.app_no_room()),
        }
    }
    pub(crate) fn set_run(&mut self, index: usize, run: Run) {
        if self.page == Page::Desktop && self.run[index] != run {
            let card = Some(desktop::WINDOW + index as u8);
            if self.pressed == card {
                self.pressed = None;
            }
            if self.desktop_focus == card {
                self.desktop_focus = None;
            }
        }
        // A press to reveal Files must not start another process on release.
        if index == 0 && self.run[0] != run && self.page == Page::Desktop {
            if self.pressed == Some(desktop::FILES) {
                self.pressed = None;
            }
            if self.desktop_focus == Some(desktop::FILES) {
                self.desktop_focus = None;
            }
        }
        self.run[index] = run;
        if matches!(self.page, Page::Launcher | Page::Search) {
            if let Some(status) = self.run_status(index) {
                self.set_settings_notice(status);
            } else if self.notice.as_str() == UI.app_starting() {
                self.set_settings_notice("");
            }
        }
    }
    pub(super) fn window_status(&self, index: usize) -> &'static str {
        if let Some(status) = self.run_status(index) {
            status
        } else if !self.is_window(index) {
            UI.closed()
        } else if self.minimized(index) {
            UI.minimized()
        } else {
            UI.switch_open()
        }
    }

    pub(super) fn compact_setup(&self, panel: Rect, scale: u32, down: u32) -> bool {
        if self.page == Page::Keyboard {
            // Two layouts, More and the buttons go before the explanation.
            if self.setup.explains {
                return false;
            }
            let row = self.row(scale) + 4;
            let bottom = panel.y + ((112 + down + 4 * row) * scale) as i32;
            return bottom > self.notice_bounds(panel, scale).y;
        }
        if self.keyboard.is_none() || !setup_field_page(self.page) {
            return false;
        }
        let last = match self.page {
            Page::ProfileName => 112,
            Page::Password => 168,
            _ => 164,
        };
        let bottom = panel.y + ((last + down + self.row(scale) + 4) * scale) as i32;
        bottom > self.notice_bounds(panel, scale).y
    }

    pub fn controls(
        &self,
        width: u32,
        height: u32,
        scale: u32,
    ) -> [Option<Control<'_>>; settings::MAX_CONTROLS] {
        let ui = &*UI;
        let p = self.panel(width, height, scale);
        if self.page == Page::Settings {
            return self
                .settings
                .controls(p, scale, self.settings_view())
                .map(|entry| {
                    entry.map(|entry| Control {
                        bounds: entry.bounds,
                        label: entry.label,
                        icon: entry.icon,
                        action: entry.target.action(),
                    })
                });
        }
        if setup::choice_page(self.page) {
            return self.setup_controls(p, scale);
        }
        let s = scale as i32;
        let high = self.row(scale) * scale;
        let field = (self.wide(384) * scale).min(p.width.saturating_sub(24 * scale));
        let down = if self.page == Page::Lock || self.sign_in_form() {
            0
        } else {
            let down = self.text_rows(p.width, scale).2;
            if self.compact_setup(p, scale, down) {
                -32
            } else if self.page == Page::RecoveryCopy && self.compact_request(p, scale, down) {
                self.panel_rows(p, scale).1[0] as i32 - 112
            } else {
                down as i32
            }
        };
        // Rows that would end under the panel, or under its place for a notice, first
        // give up the space between them.
        let last = match self.page {
            _ if self.text_percent() <= 100 => 0,
            Page::Summary => 344,
            Page::Session if self.says_above() => 320,
            _ => 0,
        };
        let room = (p.height / scale) as i32 - self.row(scale) as i32 - 24;
        let over = (last + down - room).max(0);
        // A notice above the rows ends close to the first one.
        let (give, step) = if self.says_above() { (0, 8) } else { (16, 9) };
        let mut out = [None; settings::MAX_CONTROLS];
        let mut add = |index: usize, y: i32, label, icon, action| {
            let y = if self.compact_request(p, scale, down as u32) {
                self.notice_bounds(p, scale).y - (2 - index as i32) * (high as i32 + 8 * s)
            } else {
                p.y + (y + down - over.min(give + step * index as i32)) * s
            };
            out[index] = Some(Control {
                bounds: if self.entry_page() {
                    Rect::new(p.x + 12 * s, y, field, high)
                } else {
                    Rect::new(p.x + 28 * s, y, p.width - 56 * scale, high)
                },
                label,
                icon,
                action,
            });
        };
        match self.page {
            Page::Lock => {
                let font = self.font(Size::Body, Weight::Semibold, scale);
                let sign = (47 + self.wide(18)) * scale;
                out[0] = Some(Control {
                    bounds: Rect::new(
                        p.x + 12 * s,
                        p.y + p.height as i32 - 24 * s - high as i32,
                        (font.measure(ui.sign_in()) + sign).max(112 * scale),
                        high,
                    ),
                    label: ui.sign_in(),
                    icon: Icon::ChevronRight,
                    action: 1,
                });
            }
            Page::Users => {
                let mut first = 0;
                match self.listing {
                    Listing::Fixed => {
                        add(0, 112, ui.guest_entry(), Icon::User, 2);
                        first = 1;
                        if self.profiles().next().is_none() {
                            // Kept at index 1: the native session route (K) reaches the
                            // unavailable personal sign-in with Tab, Enter.
                            add(1, 168, ui.no_linked_user(), Icon::User, 3);
                            add(2, 224, ui.new_profile(), Icon::Add, 15);
                        }
                    }
                    Listing::Unread => add(0, 112, ui.read_again(), Icon::Refresh, 35),
                    Listing::Read
                        if self.profiles().next().is_none() && self.enrolment.available() =>
                    {
                        add(0, 112, ui.new_profile(), Icon::Add, 15);
                    }
                    _ => {}
                }
                for (i, profile) in self.profiles().enumerate() {
                    add(
                        first + i,
                        112 + 56 * (first + i) as i32,
                        profile.name.as_str(),
                        Icon::User,
                        30 + i as u8,
                    );
                }
                add(
                    self.user_rows(),
                    self.users_back_y(),
                    ui.back_to_lock(),
                    Icon::ChevronLeft,
                    4,
                );
            }
            Page::Auth if self.sign_in_form() => {
                add(0, 100, ui.password(), Icon::Key, 23);
                add(1, 102, ui.show_password(), Icon::Lock, 33);
                add(2, 264, ui.unlock(), Icon::Lock, 22);
                // The board lies over the last row.
                if self.keyboard.is_none() {
                    add(3, 320, ui.another_user(), Icon::User, 1);
                    add(4, 320, ui.on_screen_keyboard(), Icon::Key, 34);
                    if self.offers_recovery() {
                        add(FORGOT_ROW, 364, ui.forgot_password(), Icon::Refresh, FORGOT);
                    }
                    add(self.keys_row(), 364, ui.keyboard_row(), Icon::Key, ASK_KEYS);
                }
                let body = self.font(Size::Body, Weight::Regular, scale);
                let [_, first, .., button, last] = self.form_rows(scale);
                let board = self.wide(192) * scale;
                let wide = |text| body.measure(text) + (28 + self.wide(20)) * scale;
                let other = wide(ui.another_user());
                let mut room = p.width - 24 * scale;
                if let [Some(restart), _] = self.power_controls(width, height, scale) {
                    // On a low screen Restart stands beside this row.
                    let (b, y) = (restart.bounds, p.y + ((364 + last) * scale) as i32);
                    if b.y < y + high as i32 && y < b.y + b.height as i32 {
                        room = room.min((b.x - p.x - 20 * s).max(0) as u32);
                    }
                }
                let (forgot, left) = if self.offers_recovery() {
                    let forgot = wide(ui.forgot_password()).min(field);
                    (forgot, forgot + 8 * scale)
                } else {
                    (0, 0)
                };
                let mut keys = wide(ui.keyboard_row());
                if left + keys > room {
                    // The symbol says "Keyboard" too, and `sem1` gives the whole name.
                    keys = wide(ui.keyboard_change());
                    if let Some(control) = &mut out[self.keys_row()] {
                        control.label = ui.keyboard_change();
                    }
                }
                for (index, x, width, down, less) in [
                    // The eye lies in the box of the field, but not in its target.
                    (0, 0, field - 48 * scale, first, 0),
                    (1, field - 46 * scale, 44 * scale, first, 4),
                    (2, 0, field, button, 0),
                    (3, board + 8 * scale, other, last, 4),
                    (4, 0, board, last, 4),
                    (FORGOT_ROW, 0, forgot, last, 4),
                    (self.keys_row(), left, keys, last, 4),
                ] {
                    if index == FORGOT_ROW && width == 0 {
                        continue;
                    }
                    if let Some(control) = &mut out[index] {
                        control.bounds.x += x as i32;
                        control.bounds.y += (down * scale) as i32;
                        control.bounds.width = width;
                        control.bounds.height -= less * scale;
                    }
                }
            }
            Page::Auth => {
                if self.ended() {
                    // Between the places of the field and of its button.
                    let up = self.long_text_up() as i32;
                    add(0, 152 - up, ui.restart(), Icon::Refresh, 13);
                    add(1, 208 - up, ui.shutdown(), Icon::Power, 12);
                } else if self.forgot != Forgot::No {
                    let up = self.long_text_up() as i32;
                    add(
                        0,
                        152 - up,
                        ui.forgot_start(),
                        Icon::Refresh,
                        START_RECOVERY,
                    );
                    add(1, 208 - up, ui.editor_cancel(), Icon::Close, 1);
                } else if self.flow.selected_account() == Some(Account::VmGuest) {
                    add(0, 168, ui.open_guest(), Icon::ChevronRight, 5);
                    add(1, 232, ui.switch_user(), Icon::User, 1);
                } else {
                    // Enter in the field submits; rows 2 and 3 stay on this
                    // page, which the native session route relies on.
                    add(0, 112, ui.password(), Icon::Key, 23);
                    add(1, 168, ui.sign_in(), Icon::ChevronRight, 22);
                    if self.text_percent() > 100 && height / scale < 600 {
                        // No room for the two ways that do not exist yet.
                        add(2, 224, ui.switch_user(), Icon::ChevronLeft, 1);
                    } else {
                        add(2, 224, ui.fingerprint_missing(), Icon::Fingerprint, 7);
                        add(3, 280, ui.fido_missing(), Icon::Key, 8);
                        add(4, 336, ui.switch_user(), Icon::ChevronLeft, 1);
                    }
                }
            }
            Page::Welcome => {
                add(0, 112, ui.setup_next(), Icon::ChevronRight, 16);
                add(1, 168, ui.editor_back(), Icon::ChevronLeft, 17);
                add(2, 224, ui.editor_cancel(), Icon::Close, 18);
            }
            Page::Storage => {
                add(0, 200, ui.setup_next(), Icon::ChevronRight, 16);
                add(1, 256, ui.editor_back(), Icon::ChevronLeft, 17);
                add(2, 312, ui.editor_cancel(), Icon::Close, 18);
            }
            Page::ProfileName => {
                add(0, 112, ui.profile_name(), Icon::User, 24);
                add(1, 168, ui.setup_next(), Icon::ChevronRight, 16);
                add(2, 224, ui.editor_back(), Icon::ChevronLeft, 17);
                add(3, 280, ui.editor_cancel(), Icon::Close, 18);
            }
            Page::Password => {
                add(0, 112, ui.password(), Icon::Key, 25);
                add(1, 168, ui.confirm_password(), Icon::Key, 26);
                if self.reset == Reset::Off {
                    add(2, 224, ui.setup_next(), Icon::ChevronRight, 16);
                    add(4, 280, ui.editor_cancel(), Icon::Close, 18);
                } else {
                    add(2, 224, ui.reset_store(), Icon::Check, 16);
                    add(4, 280, ui.restart(), Icon::Refresh, 13);
                }
                add(3, 280, ui.editor_back(), Icon::ChevronLeft, 17);
                let last = out[4].unwrap().bounds;
                if last.y + last.height as i32 > self.notice_bounds(p, scale).y {
                    action_row(&mut out[2..], scale);
                } else {
                    halve(&mut out, 3, scale);
                }
            }
            Page::Summary => {
                add(0, 232, ui.create_profile(), Icon::Check, 19);
                add(1, 288, ui.editor_back(), Icon::ChevronLeft, 17);
                add(2, 344, ui.editor_cancel(), Icon::Close, 18);
                if over > 0 {
                    self.fit_row(&mut out, p, scale);
                }
            }
            Page::RecoveryKey => {
                add(0, 266, ui.setup_next(), Icon::ChevronRight, 16);
                add(1, 322, ui.editor_cancel(), Icon::Close, 18);
                let last = out[1].unwrap().bounds;
                if self.compact_request(p, scale, down as u32)
                    || last.y + last.height as i32 > self.notice_bounds(p, scale).y
                {
                    // The compact layout counts its rows from the bottom.
                    let y = if self.compact_request(p, scale, down as u32) {
                        last.y
                    } else {
                        out[0].unwrap().bounds.y
                    };
                    for button in out.iter_mut().flatten() {
                        button.bounds.y = y;
                    }
                    halve(&mut out, 0, scale);
                }
            }
            Page::RecoveryCopy => {
                let resets = self.reset != Reset::Off;
                let end = GROUPS + 1 + usize::from(resets);
                if resets {
                    add(GROUPS, 224, ui.reset_check(), Icon::Check, 16);
                    add(GROUPS + 1, 224, ui.keyboard_row(), Icon::Key, ASK_KEYS);
                    add(end, 280, ui.restart(), Icon::Refresh, 13);
                    add(end + 1, 280, ui.shutdown(), Icon::Power, 12);
                } else {
                    add(GROUPS, 224, ui.setup_next(), Icon::ChevronRight, 16);
                    add(end, 280, ui.editor_back(), Icon::ChevronLeft, 17);
                    add(end + 1, 280, ui.editor_cancel(), Icon::Close, 18);
                }
                let last = out[end + 1].unwrap().bounds;
                let low = last.y + last.height as i32 > self.notice_bounds(p, scale).y;
                if low && !resets {
                    action_row(&mut out[GROUPS..], scale);
                } else {
                    halve(&mut out, end, scale);
                }
                if resets {
                    halve(&mut out, GROUPS, scale);
                    let body = self.font(Size::Body, Weight::Regular, scale);
                    let keys = out[GROUPS + 1].as_mut().unwrap();
                    let wide = body.measure(keys.label) + (32 + self.wide(20)) * scale;
                    if wide > keys.bounds.width {
                        keys.label = ui.keyboard_change();
                    }
                    if low {
                        // As close as the two rows of the key.
                        let y = keys.bounds.y + (keys.bounds.height + 4 * scale) as i32;
                        for button in out[end..].iter_mut().flatten() {
                            button.bounds.y = y;
                        }
                    }
                }
                let step = (p.width - 48 * scale) / 4;
                for (at, label) in GROUP_LABELS.into_iter().enumerate() {
                    out[at] = Some(Control {
                        bounds: Rect::new(
                            p.x + 28 * s + (step * (at as u32 % 4)) as i32,
                            p.y + (112 + down + 52 * (at as i32 / 4)) * s,
                            step - 8 * scale,
                            high,
                        ),
                        label,
                        icon: Icon::Key,
                        action: GROUP + at as u8,
                    });
                }
            }
            Page::Search => {
                // Keep the first action and feedback above even the shortest keyboard tray.
                let (field, first) = if p.height >= 404 * scale {
                    (93, 158)
                } else {
                    (56, 110)
                };
                let field = field + self.taller(Size::Title, scale);
                let step = self.row(scale);
                let first = first + self.taller(Size::Title, scale) + step - 44;
                let inset = if p.width < 480 * scale { 12 } else { 32 } * scale;
                let row = |top: u32, h: u32| {
                    Rect::new(
                        p.x + inset as i32,
                        p.y + top as i32 * s,
                        p.width.saturating_sub(2 * inset),
                        h * scale,
                    )
                };
                out[0] = Some(Control {
                    bounds: row(field, step.max(48)),
                    label: ui.search_apps(),
                    icon: Icon::Search,
                    action: 14,
                });
                for (i, (label, icon, action)) in self.results().into_iter().flatten().enumerate() {
                    let top = first + step * i as u32;
                    if top + step + 26 > p.height / scale {
                        break;
                    }
                    out[i + 1] = Some(Control {
                        bounds: row(top, step),
                        label,
                        icon,
                        action,
                    });
                }
            }
            Page::Settings => {} // Returned above from the shared settings layout.
            Page::Session => {
                add(
                    0,
                    96,
                    if self.authenticated_session() {
                        ui.lock()
                    } else {
                        ui.cover_preview()
                    },
                    Icon::Lock,
                    4,
                );
                add(1, 152, ui.switch_user(), Icon::User, 1);
                add(2, 208, ui.settings(), Icon::Settings, 11);
                add(3, 264, ui.shutdown(), Icon::Power, 12);
                add(4, 320, ui.restart(), Icon::Refresh, 13);
            }
            Page::Capability => {
                add(0, 296, ui.editor_cancel(), Icon::Close, 0);
                add(1, 352, ui.broker_missing(), Icon::Shield, 10);
            }
            Page::Question => {
                add(0, 232, ui.editor_cancel(), Icon::Close, REFUSE);
                let allow = match self.asked() {
                    Some(Ask::Recover) => ui.ask_allow_recover(),
                    Some(Ask::Export) => ui.ask_allow_export(),
                    _ => ui.ask_allow_restore(),
                };
                add(1, 288, allow, Icon::Check, ALLOW);
            }
            // It has its own controls, see `install`.
            Page::Installer => {}
            // See `app_window::render`.
            Page::AppQuestion => {}
            Page::Launcher => {
                let column = self.menu_divider(p, scale).unwrap_or(p.width);
                let row_width = column.saturating_sub(24 * scale);
                let rows = self.app_count + usize::from(self.quantum.is_some());
                let gap = ((p.height / scale).saturating_sub(196 + down as u32) / rows as u32)
                    .clamp(24, 56);
                let first = 112 + down as u32;
                let row = gap.saturating_sub(4).clamp(24, self.row(scale)) * scale;
                for (i, entry) in out.iter_mut().enumerate().take(self.app_count) {
                    if let Some(slot) = window_slot(i) {
                        *entry = Some(Control {
                            bounds: Rect::new(
                                p.x + 12 * s,
                                p.y + (first + gap * i as u32) as i32 * s,
                                row_width,
                                row,
                            ),
                            label: slot.label(),
                            icon: slot.icon,
                            action: 128 + i as u8,
                        });
                    }
                }
                if self.quantum.is_some() {
                    out[self.app_count] = Some(Control {
                        bounds: Rect::new(
                            p.x + 12 * s,
                            p.y + (first + gap * self.app_count as u32) as i32 * s,
                            row_width,
                            row,
                        ),
                        label: ui.quantum_run(),
                        icon: Icon::Apps,
                        action: 136,
                    });
                }
                out[rows] = Some(Control {
                    bounds: Rect::new(
                        p.x + 12 * s,
                        p.y + (first + 16 + gap * rows as u32) as i32 * s,
                        row_width,
                        high,
                    ),
                    label: ui.back_desktop(),
                    icon: Icon::ChevronLeft,
                    action: 0,
                });
            }
            // They have their own controls, see `setup`.
            Page::Language
            | Page::Place
            | Page::Check
            | Page::Time
            | Page::Keyboard
            | Page::TryKeys => {}
            Page::Desktop | Page::Unlocking => {}
        }
        if let Some(first) = out.iter().position(Option::is_none) {
            let power = self.power_controls(width, height, scale);
            if self.page == Page::Users {
                if let Some(restart) = power[0] {
                    for control in out[..first].iter_mut().flatten() {
                        let b = &mut control.bounds;
                        if b.intersects(restart.bounds) {
                            b.width = (restart.bounds.x - b.x - 8 * s).max(0) as u32;
                        }
                    }
                }
            }
            for (entry, control) in out[first..].iter_mut().zip(power) {
                *entry = control;
            }
        }
        if setup_field_page(self.page) {
            // Keep the existing action rows, including the compact recovery layout.
            let next = out
                .iter()
                .position(|c| c.is_some_and(|c| c.action == 16))
                .unwrap();
            if self.keyboard.is_some() {
                out[next..].fill(None);
            } else {
                let b = &mut out[next].as_mut().unwrap().bounds;
                let key = self.wide(20).max(28) * scale + 24 * scale;
                b.width -= key + 8 * scale;
                let bounds = Rect::new(b.x + (b.width + 8 * scale) as i32, b.y, key, b.height);
                out[next + 1..].rotate_right(1);
                out[next + 1] = Some(Control {
                    bounds,
                    label: ui.on_screen_keyboard(),
                    icon: Icon::Key,
                    action: 34,
                });
            }
        }
        // Use the heading row, which stays visible even above the private keyboard.
        if self.offers_more_time() {
            let at = out.iter().flatten().count();
            out[at] = Some(Control {
                bounds: Rect::new(p.x + 28 * s, p.y + 6 * s, p.width - 56 * scale, high),
                label: ui.recovery_extend(),
                icon: Icon::Key,
                action: EXTEND,
            });
        }
        out
    }
    /// Two or three buttons in one row, each as wide as its text needs.
    pub(super) fn fit_row(&self, out: &mut [Option<Control<'_>>], p: Rect, scale: u32) {
        if out[2].is_some() {
            action_row(out, scale);
        } else {
            halve(out, 0, scale);
        }
        let body = self.font(Size::Body, Weight::Regular, scale);
        let measure = |c: &Option<Control<'_>>| c.map_or(0, |c| body.measure(c.label));
        let widths: [u32; 3] = core::array::from_fn(|i| out.get(i).map_or(0, measure));
        let count = out.iter().flatten().count() as u32;
        let padding = (32 + self.wide(20)) * scale;
        if widths
            .iter()
            .zip(out.iter().flatten())
            .any(|(width, c)| width + padding > c.bounds.width)
        {
            let space = p.width - (48 + 8 * count) * scale;
            let spare = space.saturating_sub(widths.iter().sum()) / count;
            let mut x = p.x + 28 * scale as i32;
            for (control, width) in out.iter_mut().flatten().zip(widths) {
                control.bounds.x = x;
                control.bounds.width = width + spare;
                x += (control.bounds.width + 8 * scale) as i32;
            }
        }
    }
    /// Restart and Shut down in the corner of every page before the desktop. The
    /// page of an ended sign-in has its own, and the board lies over this row.
    /// They stand above the row of the Orbit: a press meant for its power button,
    /// at the moment that the screen locks, must not stop the computer.
    pub(super) fn power_controls(
        &self,
        width: u32,
        height: u32,
        scale: u32,
    ) -> [Option<Control<'static>>; 2] {
        if !self.entry_page() || self.ended() || self.keyboard.is_some() {
            return [None; 2];
        }
        let body = self.font(Size::Body, Weight::Regular, scale);
        let mut right = width - 24 * scale;
        let mut place = |label, icon, action| {
            let wide = body.measure(label) + (36 + self.wide(20)) * scale;
            right -= wide;
            Some(Control {
                bounds: Rect::new(right as i32, (height - 84 * scale) as i32, wide, 44 * scale),
                label,
                icon,
                action,
            })
        };
        let shutdown = place(UI.shutdown(), Icon::Power, 12);
        [place(UI.restart(), Icon::Refresh, 13), shutdown]
    }
}
