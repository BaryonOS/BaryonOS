//! Drawing the desktop, the panels and the entry pages.
use super::*;

impl<B: AuthBroker, E: ProfileEnrolment> Shell<B, E> {
    /// Display scale times the stored pointer size (large 2x, extra large 3x).
    pub(crate) fn pointer_scale(&self, scale: u32) -> u32 {
        let size = match self.pointer.0 {
            settings::PointerSize::Standard => 1,
            settings::PointerSize::Large => 2,
            settings::PointerSize::ExtraLarge => 3,
        };
        scale * cursor::SCALE_ONE * size
    }
    pub(crate) fn pointer_style(&self) -> cursor::Style {
        if self.settings().theme() != settings::Theme::Contrast {
            return crate::scene::POINTER_STYLE;
        }
        let palette = settings::colors(settings::Theme::Contrast);
        cursor::Style {
            ink: palette.text,
            halo: palette.panel,
        }
    }
    pub fn render(&self, c: &mut Canvas<'_>, width: u32, height: u32, scale: u32, focused: usize) {
        self.render_with_hover(c, width, height, scale, focused, None, None);
    }
    /// Desktop actions and Orbit, above the windows that the scene already drew.
    pub(super) fn draw_desktop(
        &self,
        c: &mut Canvas<'_>,
        (width, height, scale): (u32, u32, u32),
        focused: usize,
        hovered: Option<usize>,
        backdrop: Option<(Rect, &[u32])>,
    ) {
        let s = scale as i32;
        let k = self.chrome();
        let pal = k.palette;
        let bold = self.font(Size::Body, Weight::Semibold, scale);
        let small = self.font(Size::Small, Weight::Regular, scale);
        let up = |size| (self.taller(size, scale) * scale / 2) as i32;
        let actions = self.desktop_actions(width, height, scale);
        if let Some(panel) = self.welcome_panel(&actions, scale) {
            if panel.intersects(c.bounds()) {
                c.rounded_rect(panel, 24 * scale, pal.surface);
                c.stroke_rounded_rect(panel, 24 * scale, scale, k.dock_accent);
            }
        }
        if let Some((date, bounds, font)) = self.desktop_date(&actions, scale) {
            if bounds.intersects(c.bounds()) {
                c.text(bounds.x, bounds.y, date, font, pal.text);
            }
        }
        if let Some(first) = actions[..3].iter().flatten().next() {
            let row = first.bounds;
            let label = UI.desktop();
            let title = self
                .desktop_title(row, scale)
                .filter(|_| c.bounds().intersects(self.desktop_row(width, scale)));
            if let Some(title) = title {
                c.text(
                    24 * s,
                    row.y + ((row.height - title.height()) / 2) as i32,
                    label,
                    title,
                    pal.text,
                );
            }
        }
        for action in actions.into_iter().flatten() {
            let r = action.bounds;
            // The heading can be in a different tile from the first card.
            if action.id == desktop::DOCUMENT {
                let y = r.y - (small.height() + 6 * scale) as i32;
                if Rect::new(0, y, width, small.height()).intersects(c.bounds()) {
                    c.text(r.x, y, UI.documents(), small, pal.text);
                }
            }
            if !r.intersects(c.bounds()) {
                continue;
            }
            // The body of a tall action is reserved for its summary lines.
            let heading = if matches!(
                action.id,
                OPEN_WINDOWS | OPEN_NOTIFICATIONS | RESTORE_WINDOWS
            ) {
                r.height.min((self.row(scale) + 16) * scale)
            } else {
                r.height
            };
            let mid = r.y + heading as i32 / 2;
            let fill = if self.pressed == Some(action.id) {
                k.dock_hover
            } else {
                k.dock_bar
            };
            c.rounded_rect(r, 14 * scale, fill);
            let stroke = if self.desktop_focus == Some(action.id) {
                4
            } else {
                1
            };
            c.stroke_rounded_rect(r, 14 * scale, stroke * scale, k.dock_accent);
            if (desktop::NOW..=desktop::EMPTY).contains(&action.id) {
                let font = self.font(Size::Small, Weight::Semibold, scale);
                let label = desktop::part(action.label, font, r.width.saturating_sub(12 * scale));
                c.text(
                    r.x + (r.width.saturating_sub(font.measure(label)) / 2) as i32,
                    mid - font.height() as i32 / 2,
                    label,
                    font,
                    k.dock_text,
                );
                if self.selected_desktop_mode(action.id) {
                    c.fill_rect(
                        Rect::new(
                            r.x + 14 * s,
                            r.y + r.height as i32 - 7 * s,
                            r.width.saturating_sub(28 * scale),
                            3 * scale,
                        ),
                        k.dock_accent,
                    );
                }
                continue;
            }
            if action.id >= desktop::WINDOW && r.height > 44 * scale {
                let y = mid - ((bold.height() + small.height() + 4 * scale) / 2) as i32;
                c.symbol(
                    Rect::new(r.x + 12 * s, mid - 12 * s, 24 * scale, 24 * scale),
                    action.icon,
                    k.dock_accent,
                );
                c.text(r.x + 44 * s, y, action.label, bold, k.dock_text);
                c.text(
                    r.x + 44 * s,
                    y + bold.height() as i32 + 4 * s,
                    action.description,
                    small,
                    k.dock_accent,
                );
                continue;
            }
            // A compact window has room for only one line at large text
            // sizes. Keep the state visible and the full description in SEM1.
            if action.id >= desktop::WINDOW
                && self.minimized(usize::from(action.id - desktop::WINDOW))
            {
                c.fill_rect(
                    Rect::new(r.x + 16 * s, mid + 13 * s, 20 * scale, 3 * scale),
                    k.dock_accent,
                );
            }
            c.symbol(
                Rect::new(r.x + 16 * s, mid - 10 * s, 20 * scale, 20 * scale),
                action.icon,
                k.dock_accent,
            );
            let (x, y) = (r.x + 44 * s, mid - 10 * s - up(Size::Body));
            let whole = desktop::part(action.label, bold, r.width - 60 * scale);
            c.text(x, y, whole, bold, k.dock_text);
            if whole.len() < action.label.len() {
                c.text(x + bold.measure(whole) as i32, y, "…", bold, k.dock_text);
            }
        }
        if !Orbit::bounds(width, height, scale).intersects(c.bounds()) {
            return;
        }
        let states: [State; MAX_APPS] = core::array::from_fn(|i| {
            if self.closed[i] {
                State::Closed
            } else if self.minimized(i) && hovered == Some(i) {
                State::HiddenHovered
            } else if self.minimized(i) {
                State::Hidden
            } else if focused == i && !self.hidden[i] {
                State::Active
            } else if hovered == Some(i) {
                State::Hovered
            } else {
                State::Running
            }
        });
        Orbit::with_clock(
            width,
            height,
            scale,
            self.text_percent(),
            &self.closed[..self.app_count],
            self.clock_utc,
        )
        .with_unopened(self.unopened())
        .draw(
            c,
            backdrop,
            &states[..self.app_count],
            self.named_clock(),
            self.orbit_date(),
            k,
        );
    }
    /// `backdrop` is the cached Frost of the dock rectangle (row-major); the
    /// dock is opaque [`DOCK_BAR`] without one.
    #[allow(clippy::too_many_arguments)]
    pub fn render_with_hover(
        &self,
        c: &mut Canvas<'_>,
        width: u32,
        height: u32,
        scale: u32,
        focused: usize,
        hovered: Option<usize>,
        backdrop: Option<(Rect, &[u32])>,
    ) {
        let s = scale as i32;
        let k = self.chrome();
        let pal = k.palette;
        if let Some(installer) = &self.installer {
            match install::render::view(installer, width, height, scale) {
                Some(view) => view.draw(c, pal),
                None => c.fill_rect(Rect::new(0, 0, width, height), pal.background),
            }
            if let Some(texts) = notice() {
                let bold = self.font(Size::Body, Weight::Semibold, scale);
                let text = fitting(texts, |text| bold.measure(text) + 48 * scale <= width);
                c.text(24 * s, 12 * s, text, bold, pal.text);
            }
            return;
        }
        let body = self.font(Size::Body, Weight::Regular, scale);
        let bold = self.font(Size::Body, Weight::Semibold, scale);
        let small = self.font(Size::Small, Weight::Regular, scale);
        let title = self.font(Size::Title, Weight::Semibold, scale);
        let entry = self
            .entry_page()
            .then(|| self.draw_entry(c, width, height, scale, pal));
        c.fill_rect(Rect::new(0, 0, width, 44 * scale), pal.background);
        // The bar stays 44 high, which holds every size of its text.
        let up = |size| (self.taller(size, scale) * scale / 2) as i32;
        // A short screen with the keyboard open leaves no separate label row.
        let label_hidden = self.sign_in_form()
            && self.password_label_y(self.panel(width, height, scale), scale) < 44 * s;
        let heading = match notice() {
            // The label of the password gives way, not the notice of a trial.
            Some(texts) if TRIAL || !label_hidden => {
                // The notices start at 300.
                fitting(texts, |text| bold.measure(text) <= 268 * scale)
            }
            _ if label_hidden => UI.password(),
            _ => UI.product(),
        };
        c.text(24 * s, 12 * s - up(Size::Body), heading, bold, pal.text);
        let user = self.wide(18) * scale;
        let right = ((width / scale) * scale) as i32 - 110 * s - user as i32;
        let network = right - (self.wide(200) * scale) as i32;
        // A long word for the password needs the place at the largest text.
        if 24 * s + bold.measure(heading) as i32 <= network {
            c.text(
                network,
                12 * s - up(Size::Small),
                self.network.label(),
                small,
                pal.muted,
            );
        }
        if self.blocks_apps() {
            c.text(right, 10 * s - up(Size::Body), self.clock(), bold, pal.text);
        }
        c.symbol(
            Rect::new(
                width as i32 - 24 * s - user as i32,
                22 * s - user as i32 / 2,
                user,
                user,
            ),
            Symbol::User,
            pal.text,
        );
        if self.page == Page::Desktop {
            if let Some(board) = self.keyboard(width, height, scale) {
                board.draw(c, self.settings.theme(), self.pressed_key);
                return;
            }
            self.draw_desktop(c, (width, height, scale), focused, hovered, backdrop);
            return;
        }
        // Opaque trusted layer is painted after all app pixels; apps never
        // receive its hit targets, labels, badge or input queue.
        if self.page == Page::Lock {
            self.draw_footer(c, self.panel(width, height, scale), height, scale, k);
            let controls = self.controls(width, height, scale);
            for (i, control) in controls.into_iter().flatten().enumerate().skip(1) {
                self.draw_power(c, control, i == self.focus, scale, k.palette);
            }
            return;
        }
        #[cfg(any(test, feature = "document-apps"))]
        if self.page == Page::AppQuestion {
            let all = Rect::new(0, 0, width, height);
            if self.shows_desktop() {
                self.draw_desktop(c, (width, height, scale), focused, None, backdrop);
                c.translucent_rounded_rect(all, 0, 0, crate::app_window::render::SHADE);
            } else {
                c.fill_rect(all, pal.desktop_start);
            }
            if let Some(view) = self.app_question((width, height, scale)) {
                view.draw(c, self.settings.theme());
            }
            return;
        }
        let pal = entry.unwrap_or_else(|| {
            let around = Rect::new(0, 44 * s, width, height - 44 * scale);
            if self.shows_desktop() {
                self.draw_desktop(c, (width, height, scale), focused, None, backdrop);
                let scrim = if self.settings.theme() == settings::Theme::Light {
                    light::COLOR_SCRIM
                } else {
                    dark::COLOR_SCRIM
                };
                c.translucent_rounded_rect(around, 0, opaque(scrim), (scrim >> 24) as u8);
            } else {
                c.fill_rect(around, pal.desktop_start);
            }
            pal
        });
        let p = self.panel(width, height, scale);
        if self.page == Page::Settings {
            self.settings.draw_with_caret(
                c,
                p,
                scale,
                self.settings_view(),
                (self.focus == 0).then_some(self.caret),
            );
            let colors = settings::colors(self.settings.theme());
            self.draw_notice(c, p, scale, colors.text, Some(colors.panel));
            return;
        }
        if self.sign_in_form() {
            self.draw_sign_in(c, p, scale, pal, self.controls(width, height, scale));
            if let Some(card) = self.update_card(width, height, scale) {
                c.rounded_rect(card.bounds, 16 * scale, pal.surface);
                c.stroke_rounded_rect(card.bounds, 16 * scale, scale, pal.muted);
                for (at, (text, size, weight)) in card.lines.into_iter().zip(update_texts()) {
                    let font = self.font(size, weight, scale);
                    let step = settings::line_height(font, scale) * scale;
                    for (row, line) in settings::wrap(text, font, at.width).enumerate() {
                        c.text(
                            at.x,
                            at.y + (row as u32 * step) as i32,
                            line,
                            font,
                            pal.text,
                        );
                    }
                }
            }
            if let Some(board) = self.keyboard(width, height, scale) {
                board.draw(c, self.settings.theme(), self.pressed_key);
            } else {
                self.draw_footer(c, p, height, scale, k);
            }
            return;
        }
        if self.page == Page::Search {
            let close = search_close(p, scale);
            let sign = self.wide(20) * scale;
            let x = p.x + 32 * s;
            c.rounded_rect(p, 26 * scale, k.dock_bar);
            c.stroke_rounded_rect(
                p,
                26 * scale,
                scale,
                nieuw_os_graphics::blend(
                    opaque(k.dock_line),
                    k.dock_bar,
                    (k.dock_line >> 24) as u8,
                ),
            );
            c.rounded_rect(
                Rect::new(x, close.y + 12 * s, 3 * scale, self.wide(21) * scale),
                scale,
                k.dock_accent,
            );
            c.text(
                x + 14 * s,
                close.y + 9 * s,
                self.heading(),
                title,
                k.dock_text,
            );
            if self.pressed == Some(0) {
                c.rounded_rect(close, 12 * scale, k.dock_hover);
            }
            c.symbol(
                Rect::new(
                    close.x + (close.width - sign) as i32 / 2,
                    close.y + (close.height - sign) as i32 / 2,
                    sign,
                    sign,
                ),
                Icon::Close.symbol(),
                k.dock_text,
            );
        } else if self.page == Page::Launcher {
            // The preview uses manifest metadata only.
            c.rounded_rect(p, 24 * scale, pal.surface);
            c.stroke_rounded_rect(p, 24 * scale, scale, pal.border);
            c.symbol(
                Rect::new(p.x + 24 * s, p.y + 22 * s, 24 * scale, 24 * scale),
                Symbol::Apps,
                pal.text,
            );
            c.text(p.x + 62 * s, p.y + 18 * s, UI.menu(), title, pal.text);
            let line = 68 * s + (self.taller(Size::Title, scale) * scale) as i32;
            c.fill_rect(Rect::new(p.x, p.y + line, p.width, scale), pal.border);
            let detail = self.menu_detail_bounds(p, scale);
            self.draw_text(c, detail, self.detail(), scale, pal.muted);
            if let Some(column) = self.menu_divider(p, scale) {
                let x = p.x + column as i32;
                c.fill_rect(
                    Rect::new(
                        x,
                        p.y + line,
                        scale,
                        p.height.saturating_sub(24 * scale + line as u32),
                    ),
                    pal.border,
                );
                let index = self.focus;
                if let Some(slot) = window_slot(index).filter(|_| index < self.app_count) {
                    let center = x + ((p.width - column) / 2) as i32;
                    let top = p.y + (p.height as i32 - 60 * s) / 2;
                    let label = self.window_status(index);
                    c.app_tile(
                        Rect::new(center - 20 * s, top + 4 * s, 40 * scale, 40 * scale),
                        scale,
                        crate::apps::symbol(index),
                        Rect::new(
                            x + s,
                            p.y + line + s,
                            p.width - column - scale,
                            p.height.saturating_sub(25 * scale + line as u32),
                        ),
                    );
                    c.text(
                        center - title.measure(slot.label()) as i32 / 2,
                        top + 60 * s,
                        slot.label(),
                        title,
                        pal.text,
                    );
                    c.text(
                        center - body.measure(label) as i32 / 2,
                        top + 96 * s + (self.taller(Size::Title, scale) * scale) as i32,
                        label,
                        body,
                        pal.muted,
                    );
                }
            }
        } else if entry.is_some() {
            c.text(p.x + 12 * s, p.y + 16 * s, self.heading(), title, pal.text);
            let top = self.text_rows(p.width, scale).0;
            let at = Rect::new(
                p.x + 12 * s,
                p.y + (top * scale) as i32,
                p.width - 24 * scale,
                body.height(),
            );
            let ink = if self.says_above() {
                k.danger
            } else {
                pal.muted
            };
            self.draw_text(c, at, self.detail(), scale, ink);
        } else {
            c.rounded_rect(p, 12 * scale, pal.surface);
            let (top, _, down) = self.panel_rows(p, scale);
            let compact = self.compact_setup(p, scale, down);
            if !self.offers_more_time() {
                // The chosen size, or the largest that fits.
                let title = nieuw_os_input_core::wire::TEXT_STEPS
                    .into_iter()
                    .rev()
                    .filter(|&percent| percent <= self.text_percent())
                    .map(|percent| {
                        Font::new(Size::Title, Weight::Semibold, scale == 2).percent(percent)
                    })
                    .find(|font| font.measure(self.heading()) <= p.width - 56 * scale)
                    .unwrap_or(title);
                c.text(
                    p.x + 28 * s,
                    p.y + if self.compact_request(p, scale, down) {
                        4
                    } else if compact {
                        8
                    } else {
                        24
                    } * s,
                    self.heading(),
                    title,
                    pal.text,
                );
            }
            let at = Rect::new(
                p.x + 28 * s,
                p.y + (top * scale) as i32,
                p.width - 56 * scale,
                body.height(),
            );
            if !compact {
                let ink = if self.says_above() {
                    k.danger
                } else {
                    pal.muted
                };
                self.draw_text(c, at, self.detail(), scale, ink);
            }
            for (n, label) in self.lines().iter().enumerate() {
                self.draw_text(c, self.line_bounds(n, p, scale), label, scale, pal.text);
            }
        }
        for (i, control) in self
            .controls(width, height, scale)
            .into_iter()
            .flatten()
            .enumerate()
        {
            if entry.is_some() && !self.ended() && matches!(control.action, 12 | 13) {
                self.draw_power(c, control, i == self.focus, scale, pal);
                continue;
            }
            let b = control.bounds;
            let radius = if matches!(self.page, Page::Launcher | Page::Search) {
                12
            } else {
                8
            } * scale;
            let text_y = b.y + 12 * s + (b.height as i32 - 44 * s) / 2
                - (self.taller(Size::Body, scale) * scale) as i32 / 2;
            // Between the insertion point and the edge of the row.
            let caret_y = (b.y + 12 * s, b.y + b.height as i32 - 12 * s);
            let sign = self.wide(20) * scale;
            let (text_x, available) = input_area(b, sign, scale);
            let enabled = self.enabled(i);
            let primary = entry.is_some()
                && enabled
                && (control.action == 5 || (control.action == 22 && self.password_available()));
            if entry.is_some() {
                if primary {
                    c.rounded_rect(b, radius, pal.accent);
                } else if !enabled || control.action == 23 || i == self.focus {
                    if enabled {
                        c.rounded_rect(b, radius, pal.surface);
                    }
                    c.stroke_rounded_rect(b, radius, scale, pal.muted);
                }
                if i == self.focus {
                    let ring = Rect::new(
                        b.x - 5 * s,
                        b.y - 5 * s,
                        b.width + 10 * scale,
                        b.height + 10 * scale,
                    );
                    c.stroke_rounded_rect(
                        ring,
                        radius + 5 * scale,
                        2 * scale,
                        if primary { pal.text } else { pal.accent },
                    );
                }
            } else if self.page == Page::Search && i == 0 {
                c.rounded_rect(b, 16 * scale, k.dock_hover);
                c.stroke_rounded_rect(b, 16 * scale, scale, k.line_strong);
                if self.focus == 0 {
                    let ring = Rect::new(
                        b.x - 4 * s,
                        b.y - 4 * s,
                        b.width + 8 * scale,
                        b.height + 8 * scale,
                    );
                    c.stroke_rounded_rect(ring, 20 * scale, 2 * scale, pal.accent);
                }
            } else if self.selected_result(i) {
                draw_selected_result(c, b, scale, self.text_percent(), pal);
                // A filtered row number is not the app slot.
                let slot = match control.action {
                    20 | 21 => Some(usize::from(control.action - 20)),
                    128..=135 => Some(usize::from(control.action - 128)),
                    _ => None,
                };
                if let Some(index) = slot.filter(|&i| i < self.app_count) {
                    let status = self.window_status(index);
                    let end = small.measure(UI.enter_key()) + small.measure(status) + 44 * scale;
                    if body.measure(control.label) + 36 * scale + sign + end <= b.width {
                        c.text(
                            b.x + (b.width - end) as i32,
                            b.y + 13 * s - up(Size::Small) + (b.height as i32 - 44 * s) / 2,
                            status,
                            small,
                            pal.muted,
                        );
                    }
                }
            } else {
                c.rounded_rect(
                    b,
                    radius,
                    if i == self.focus {
                        pal.accent_soft
                    } else {
                        k.raised
                    },
                );
                if i == self.focus {
                    c.stroke_rounded_rect(b, radius, 3 * scale, pal.accent);
                }
            }
            if (GROUP..=GROUP_END).contains(&control.action) {
                let typed = self.recovery_copy[usize::from(control.action - GROUP)].as_str();
                let typed_x = b.x + 12 * s + (self.wide(22) * scale) as i32;
                c.text(b.x + 12 * s, text_y, control.label, body, pal.muted);
                let secret = self.body_for(typed, scale);
                c.text(typed_x, text_y, typed, secret, pal.text);
                if i == self.focus && enabled {
                    let caret = typed_x + 2 * s + secret.measure(typed) as i32;
                    c.line(caret, caret_y.0, caret, caret_y.1, scale, pal.text);
                }
                continue;
            }
            if self.page == Page::Keyboard && control.action == setup::EXPLAIN {
                let middle = b.width.saturating_sub(body.measure("?")) / 2;
                c.text(b.x + middle as i32, text_y, "?", body, pal.text);
                continue;
            }
            if self.is_language(control.action) || self.is_keys(control.action) {
                let sign = self.wide(16) * scale;
                let x = b.x + 8 * s;
                let mut room = b.width.saturating_sub(16 * scale);
                if self.is_keys(control.action) {
                    let caps = self.caps_width(scale);
                    room = room.saturating_sub(caps + sign + 4 * scale);
                    let at = (x + (room + 8 * scale) as i32, b, text_y);
                    let look = (body, pal.text, pal.muted);
                    self.draw_caps(c, control.action, at, scale, look);
                }
                if self.chosen_language(control.action) || self.chosen_keys(control.action) {
                    room = room.saturating_sub(sign + 4 * scale);
                    let y = b.y + (b.height as i32 - sign as i32) / 2;
                    let at = Rect::new(b.x + (b.width - sign) as i32 - 8 * s, y, sign, sign);
                    c.symbol(at, Symbol::Check, pal.accent);
                }
                if let Some(leaf) = self.leaf(control.action) {
                    room = room.saturating_sub(body.measure(leaf) + 8 * scale);
                    c.text(x + (room + 8 * scale) as i32, text_y, leaf, body, pal.muted);
                }
                entry_label(c, x, text_y, control.label, body, pal.text, room);
                continue;
            }
            let glyph = Rect::new(
                b.x + 12 * s,
                b.y + (b.height as i32 - sign as i32) / 2,
                sign,
                sign,
            );
            // Open Documents shares the Files action but remains a command.
            let app = match (self.page, control.action, control.icon) {
                (Page::Launcher | Page::Search, 128..=135, _) => {
                    Some(crate::apps::symbol((control.action - 128) as usize))
                }
                (_, 34, _) => Some(Symbol::Keyboard),
                (Page::Search, 20, Icon::Folder) => Some(Symbol::Files),
                (Page::Search, 21, _) => Some(Symbol::Calculator),
                (Page::Search, 11, Icon::Settings) => Some(Symbol::Settings),
                _ => None,
            };
            // The two sizes of a tile that fit a row.
            let large = self.wide(32) >= 40 && b.height >= 44 * scale;
            let tile = if large { 40 } else { 32 } * scale;
            if let Some(icon) = app.filter(|_| b.height >= 40 * scale) {
                c.app_tile(
                    Rect::new(b.x + 6 * s, b.y + (b.height - tile) as i32 / 2, tile, tile),
                    scale,
                    icon,
                    Rect::new(
                        b.x + 4 * s,
                        b.y + 2 * s,
                        tile + 8 * scale,
                        b.height - 4 * scale,
                    ),
                );
            } else {
                c.symbol(
                    glyph,
                    app.or_else(|| self.setup_symbol(control.action))
                        .unwrap_or_else(|| control.icon.symbol()),
                    if primary { pal.accent_soft } else { pal.muted },
                );
            }
            if control.action == 34 {
                continue;
            }
            let choice =
                self.setup_symbol(control.action).is_some() && self.field_action(i).is_none();
            if self.page == Page::Users || choice || self.page == Page::Search && i > 0 {
                let available = if self.selected_result(i) {
                    // Beside the hint for Enter.
                    available.saturating_sub(small.measure(UI.enter_key()) + 34 * scale)
                } else {
                    available
                };
                let ink = if enabled { pal.text } else { pal.muted };
                entry_label(c, text_x, text_y, control.label, body, ink, available);
                continue;
            }
            let secret = self.secret_len(control.action);
            if secret > 0 {
                // Masked entry: one dot per byte, clipped to the field.
                let dots = secret.min((available / (14 * scale)) as usize);
                for n in 0..dots as i32 {
                    let dot = Rect::new(
                        text_x + (2 + 14 * n) * s,
                        b.y + (b.height as i32 - 8 * s) / 2,
                        8 * scale,
                        8 * scale,
                    );
                    c.rounded_rect(dot, 4 * scale, pal.text);
                }
                if i == self.focus {
                    let caret = text_x + (6 + 14 * dots as i32) * s;
                    c.line(caret, caret_y.0, caret, caret_y.1, scale, pal.text);
                }
                continue;
            }
            let typed = match control.action {
                14 => self.query(),
                24 => self.name.as_str(),
                setup::FIELD => self.setup_typed(),
                _ => "",
            };
            let mut label = if typed.is_empty() {
                control.label
            } else {
                typed
            };
            // Keep a UTF-8 insertion point visible inside the trusted field.
            let mut cursor = if control.action == 14 && !typed.is_empty() {
                self.caret
            } else {
                label.len()
            };
            // A person may try a password here. Its signs are all ASCII and come from private
            // letters; only the others come from the shared ones.
            let tries = control.action == setup::FIELD && !typed.is_empty();
            let sign_font = |sign: &str| {
                if sign.is_ascii() {
                    body.private()
                } else {
                    body
                }
            };
            let width = |text: &str| {
                if tries {
                    signs(text).map(|sign| sign_font(sign).measure(sign)).sum()
                } else {
                    body.measure(text)
                }
            };
            if self.field_action(i).is_some() {
                (label, cursor) = visible_input(label, cursor, width, available);
            }
            let placeholder = self.field_action(i).is_some() && typed.is_empty();
            let ink = if primary {
                pal.accent_soft
            } else if placeholder || !enabled {
                pal.muted
            } else {
                pal.text
            };
            if tries {
                let mut x = text_x;
                for sign in signs(label) {
                    c.text(x, text_y, sign, sign_font(sign), ink);
                    x += sign_font(sign).measure(sign) as i32;
                }
            } else {
                c.text(text_x, text_y, label, body, ink);
            }
            if !typed.is_empty() && i == self.focus {
                let caret = text_x + 2 * s + width(&label[..cursor]) as i32;
                c.line(caret, caret_y.0, caret, caret_y.1, scale, pal.text);
            }
        }
        if let Some(board) = self.keyboard(width, height, scale) {
            self.draw_footer(c, p, board.bounds().y as u32, scale, k);
            board.draw(c, self.settings.theme(), self.pressed_key);
        } else {
            self.draw_footer(c, p, height, scale, k);
        }
    }

    pub(super) fn draw_entry(
        &self,
        c: &mut Canvas<'_>,
        width: u32,
        height: u32,
        scale: u32,
        pal: Palette,
    ) -> Palette {
        use nieuw_os_graphics::{blend, theme::wallpaper};
        let (wash, bright, tone, signal, on, edge) = match self.settings.theme() {
            settings::Theme::Dark => {
                use dark::*;
                (
                    HORIZON_ENTRY_WASH,
                    HORIZON_ENTRY_BRIGHT,
                    HORIZON_ENTRY_TONE,
                    HORIZON_ENTRY_SIGNAL,
                    HORIZON_ENTRY_ON,
                    HORIZON_ENTRY_EDGE,
                )
            }
            settings::Theme::Light => {
                use light::*;
                (
                    HORIZON_ENTRY_WASH,
                    HORIZON_ENTRY_BRIGHT,
                    HORIZON_ENTRY_TONE,
                    HORIZON_ENTRY_SIGNAL,
                    HORIZON_ENTRY_ON,
                    HORIZON_ENTRY_EDGE,
                )
            }
            settings::Theme::Contrast => {
                use contrast::*;
                (
                    HORIZON_ENTRY_WASH,
                    HORIZON_ENTRY_BRIGHT,
                    HORIZON_ENTRY_TONE,
                    HORIZON_ENTRY_SIGNAL,
                    HORIZON_ENTRY_ON,
                    HORIZON_ENTRY_EDGE,
                )
            }
        };
        // Rebuild only from compositor-owned pixels. Never sample the scene or Frost.
        wallpaper(c, Rect::new(0, 0, width, height), pal);
        let clip = c.bounds();
        let end = (width * 66 / 100) as i32;
        for x in clip.x.max(0)..(clip.x + clip.width as i32).min(end) {
            let alpha = (135 * (end - x) / end) as u8;
            for y in clip.y..clip.y + clip.height as i32 {
                c.blend_pixel(x, y, wash, alpha);
            }
        }
        if self.page != Page::Lock {
            // The bright bodies of the wallpaper may lie behind these texts
            // (#1635): a shade with soft edges keeps every one readable.
            let (p, s) = (self.panel(width, height, scale), scale as i32);
            let (right, bottom) = (p.x + p.width as i32, p.y + p.height as i32);
            for y in p.y.max(clip.y)..bottom.min(clip.y + clip.height as i32) {
                let edge = (y - p.y).min(bottom - y);
                for x in p.x.max(clip.x)..right.min(clip.x + clip.width as i32) {
                    let edge = edge.min(x - p.x).min((right - x) / 4);
                    c.blend_pixel(x, y, wash, (edge * 8 / s).min(160) as u8);
                }
            }
            return Palette {
                text: bright,
                muted: tone,
                accent: signal,
                accent_soft: on,
                surface: wash,
                ..pal
            };
        }
        let p = self.panel(width, height, scale);
        if !p.intersects(clip) {
            return pal;
        }
        let s = scale as i32;
        let x = p.x + 12 * s;
        // The word beside the lock grows upwards, to keep the place of the clock.
        let more = (self.taller(Size::Body, scale) * scale) as i32 / 2;
        let y = p.y + 8 * s;
        let body = self.font(Size::Body, Weight::Semibold, scale);
        let clock = Self::lock_font(width, height, scale);
        let lock = self.wide(17) * scale;
        c.icon(
            Rect::new(x, y + 10 * s - lock as i32 / 2, lock, lock),
            Icon::Lock,
            tone,
            scale,
        );
        c.text(x + 8 * s + lock as i32, y - more, UI.locked(), body, tone);
        let top = y + 34 * s;
        if self.clock_valid {
            c.text(
                x - (clock.em() * 43 / 1000) as i32,
                top,
                self.clock(),
                clock,
                bright,
            );
        } else {
            c.text(x, top, UI.lock_welcome(), Font::display(scale == 2), bright);
        }
        let date_y = top + clock.height() as i32 + 11 * s;
        let date = self.font(Size::Title, Weight::Regular, scale);
        if self.clock_valid {
            c.text(x, date_y, self.lock_date.as_str(), date, bright);
            if matches!(
                self.settings.region.zone,
                settings::Zone::None | settings::Zone::Utc
            ) {
                let font = self.font(Size::Small, Weight::Regular, scale);
                let offset = date.measure(self.lock_date.as_str()) + 16 * scale;
                let (dx, dy) = if offset + font.measure(UI.clock_utc()) + 24 * scale <= p.width {
                    (offset, 5 * scale)
                } else {
                    (0, date.height())
                };
                c.text(
                    x + dx as i32,
                    date_y + dy as i32,
                    UI.clock_utc(),
                    font,
                    tone,
                );
            }
        } else {
            // Larger letters reach the bright part of the wallpaper.
            let ink = if more > 0 { bright } else { tone };
            c.text(x, date_y, UI.clock_missing(), body, ink);
        }
        if clip.y + clip.height as i32 <= p.y + p.height as i32 - 92 * s {
            return pal;
        }
        let Some(control) = self.controls(width, height, scale)[0] else {
            return pal;
        };
        let b = control.bounds;
        let line_y = b.y
            - if height / scale <= 540 {
                13 * s
            } else {
                24 * s
            };
        if clip.y <= line_y + s && clip.y + clip.height as i32 > line_y {
            for dx in (clip.x - x).max(0)..(clip.x + clip.width as i32 - x).min(352 * s) {
                let t = dx * 1000 / (352 * s);
                let a = (t * 255 / 520).min(255) as u8;
                let coverage = if t < 520 {
                    255 - a as u32 + (edge >> 24) * a as u32 / 255
                } else {
                    (edge >> 24) * (1000 - t) as u32 / 480
                };
                let ink = blend(edge, signal, a);
                for dy in 0..s {
                    c.blend_pixel(x + dx, line_y + dy, ink, coverage as u8);
                }
            }
        }
        c.rounded_rect(b, 12 * scale, signal);
        let focus = Rect::new(
            b.x - 5 * s,
            b.y - 5 * s,
            b.width + 10 * scale,
            b.height + 10 * scale,
        );
        if self.focus == 0 {
            c.stroke_rounded_rect(focus, 17 * scale, 2 * scale, bright);
        }
        let sign = self.wide(18) * scale;
        let start = x + ((b.width - body.measure(control.label) - 9 * scale - sign) / 2) as i32;
        let text_y = b.y + 12 * s + (b.height as i32 - 44 * s) / 2 - more;
        c.text(start, text_y, control.label, body, on);
        c.icon(
            Rect::new(
                start + body.measure(control.label) as i32 + 9 * s,
                b.y + (b.height as i32 - sign as i32) / 2,
                sign,
                sign,
            ),
            control.icon,
            on,
            scale,
        );
        pal
    }

    pub(super) fn password_label_y(&self, panel: Rect, scale: u32) -> i32 {
        panel.y + ((76 + self.form_rows(scale)[0]) * scale) as i32
    }

    /// The form of the approved sign-in design. A symbol never stands without
    /// its word, and the note, the answer and the button keep their own places.
    pub(super) fn draw_sign_in(
        &self,
        c: &mut Canvas<'_>,
        p: Rect,
        scale: u32,
        pal: Palette,
        controls: [Option<Control<'_>>; settings::MAX_CONTROLS],
    ) {
        let s = scale as i32;
        let x = p.x + 12 * s;
        let body = self.font(Size::Body, Weight::Regular, scale);
        let bold = self.font(Size::Body, Weight::Semibold, scale);
        let small = self.font(Size::Small, Weight::Regular, scale);
        let [label, ..] = self.form_rows(scale);
        let sign = self.wide(20);
        let square = |x, y, side: u32| Rect::new(x, y, side * scale, side * scale);
        if p.y + 6 * s >= 44 * s {
            let portrait = square(x, p.y + 8 * s, 56);
            c.rounded_rect(portrait, 28 * scale, pal.surface);
            c.stroke_rounded_rect(portrait, 28 * scale, scale, pal.muted);
            c.symbol(
                square(x + 13 * s, p.y + 21 * s, 30),
                Symbol::User,
                pal.accent,
            );
            c.text(x + 72 * s, p.y + 6 * s, self.detail(), small, pal.muted);
            // Up to the end of the field; beyond it the wallpaper can be bright.
            let room = (self.wide(384) * scale).min(p.width - 24 * scale) - 72 * scale;
            // The largest size that fits; a longer name ends in an ellipsis.
            let name = [38, 28]
                .map(|pixels| Font::name(pixels * scale))
                .into_iter()
                .find(|font| font.measure(self.heading()) <= room)
                .unwrap_or(self.font(Size::Title, Weight::Semibold, scale));
            entry_label(
                c,
                x + 72 * s,
                p.y + (68 + label as i32) * s - name.height() as i32,
                self.heading(),
                name,
                pal.text,
                room,
            );
        }
        let y = self.password_label_y(p, scale);
        if y >= 44 * s {
            c.text(x, y, UI.password(), bold, pal.text);
        }
        let mut line = |at: Rect, symbol, text: &str, ink| {
            c.symbol(
                square(at.x - ((8 + sign) * scale) as i32, at.y, sign),
                symbol,
                ink,
            );
            self.draw_text(c, at, text, scale, ink);
        };
        for (n, text) in self.lines().into_iter().enumerate() {
            let (symbol, text) = match n {
                0 => (Symbol::Warning, text),
                // The symbol says "Keyboard"; the full name is in the semantics.
                _ => (
                    Symbol::Keyboard,
                    text.split_once(": ").map_or("", |(_, name)| name),
                ),
            };
            if !text.is_empty() {
                line(self.line_bounds(n, p, scale), symbol, text, pal.text);
            }
        }
        let notice = self.notice();
        if !notice.is_empty() {
            let symbol = if self.counting_down() || notice == UI.checking() {
                Symbol::Clock
            } else if notice == UI.sign_in_ready() {
                Symbol::Check
            } else {
                Symbol::Warning
            };
            line(self.notice_bounds(p, scale), symbol, notice, pal.text);
        }
        for (i, control) in controls.into_iter().flatten().enumerate() {
            let (b, enabled) = (control.bounds, self.enabled(i));
            let radius = 10 * scale;
            let field = Rect::new(b.x, b.y, b.width + 48 * scale, b.height);
            let outline = if i == 0 { field } else { b };
            match i {
                0 => {
                    if enabled {
                        c.rounded_rect(field, radius, pal.surface);
                    }
                    c.stroke_rounded_rect(field, radius, scale, pal.muted);
                }
                2 if enabled => c.rounded_rect(b, radius, pal.accent),
                2 => c.stroke_rounded_rect(b, radius, scale, pal.muted),
                _ => {}
            }
            if i == self.focus {
                let (gap, ink) = match i {
                    // Inside the field, so that it does not cover the line of it.
                    1 => (-2, pal.accent),
                    2 if enabled => (4, pal.text),
                    _ => (4, pal.accent),
                };
                let ring = Rect::new(
                    outline.x - gap * s,
                    outline.y - gap * s,
                    (outline.width as i32 + 2 * gap * s) as u32,
                    (outline.height as i32 + 2 * gap * s) as u32,
                );
                let round = (radius as i32 + gap * s) as u32;
                c.stroke_rounded_rect(ring, round, 2 * scale, ink);
            }
            let ink = if enabled { pal.text } else { pal.muted };
            let text_y = b.y + (b.height as i32 - body.height() as i32) / 2;
            match i {
                0 => self.draw_password(c, b, text_y, scale, pal),
                1 => {
                    let symbol = if self.revealed {
                        Symbol::Hidden
                    } else {
                        Symbol::Visible
                    };
                    c.symbol(square(b.x + 11 * s, b.y + 9 * s, 22), symbol, ink);
                }
                2 => {
                    let ink = if enabled { pal.accent_soft } else { ink };
                    let left = b.x + (b.width as i32 - bold.measure(control.label) as i32) / 2;
                    c.text(left, text_y, control.label, bold, ink);
                }
                // Its symbol and the name of the layout are the last line above.
                4 => {}
                _ => {
                    // In line with the keyboard above it.
                    let under = matches!(control.action, FORGOT | ASK_KEYS);
                    let inset = if under { 0 } else { 12 * s };
                    c.symbol(
                        square(
                            b.x + inset,
                            b.y + (b.height as i32 - (sign * scale) as i32) / 2,
                            sign,
                        ),
                        if control.action == ASK_KEYS {
                            Symbol::Keyboard
                        } else {
                            control.icon.symbol()
                        },
                        ink,
                    );
                    c.text(
                        b.x + inset + 8 * s + (sign * scale) as i32,
                        text_y,
                        control.label,
                        body,
                        ink,
                    );
                }
            }
        }
    }
    pub(super) fn draw_power(
        &self,
        c: &mut Canvas<'_>,
        control: Control<'_>,
        focused: bool,
        scale: u32,
        pal: Palette,
    ) {
        let (b, s) = (control.bounds, scale as i32);
        let body = self.font(Size::Body, Weight::Regular, scale);
        if focused {
            let ring = Rect::new(
                b.x - 4 * s,
                b.y - 4 * s,
                b.width + 8 * scale,
                b.height + 8 * scale,
            );
            c.stroke_rounded_rect(ring, 14 * scale, 2 * scale, pal.accent);
        }
        let sign = self.wide(20) * scale;
        let icon = Rect::new(b.x + 12 * s, b.y + (b.height - sign) as i32 / 2, sign, sign);
        c.symbol(icon, control.icon.symbol(), pal.text);
        let y = b.y + (b.height as i32 - body.height() as i32) / 2;
        c.text(b.x + 20 * s + sign as i32, y, control.label, body, pal.text);
    }
    /// Dots, or the text while the person asks to see it, with the insertion
    /// point in view.
    pub(super) fn draw_password(
        &self,
        c: &mut Canvas<'_>,
        b: Rect,
        text_y: i32,
        scale: u32,
        pal: Palette,
    ) {
        let s = scale as i32;
        let available = b.width - 20 * scale;
        let left = b.x + 12 * s;
        let end = if self.revealed {
            let mut text = self.flow.password_to_show();
            let font = self.body_for(text, scale);
            while font.measure(text) > available {
                text = &text[text.chars().next().map_or(0, char::len_utf8)..];
            }
            c.text(left, text_y, text, font, pal.text);
            left + font.measure(text) as i32
        } else {
            let dots = (self.flow.password_len() as u32).min(available / (14 * scale)) as i32;
            for n in 0..dots {
                let y = b.y + (b.height as i32 - 8 * s) / 2;
                let dot = Rect::new(left + 14 * n * s, y, 8 * scale, 8 * scale);
                c.rounded_rect(dot, 4 * scale, pal.text);
            }
            left + 14 * dots * s
        };
        if self.focus == 0 && self.enabled(0) {
            let bottom = b.y + b.height as i32 - 12 * s;
            c.line(end, b.y + 12 * s, end, bottom, scale, pal.text);
        }
    }

    /// A text above the controls, in as many lines as `text_rows` counted.
    pub(super) fn draw_text(&self, c: &mut Canvas<'_>, at: Rect, text: &str, scale: u32, ink: u32) {
        let body = self.font(Size::Body, Weight::Regular, scale);
        let line = self.text_step(body, scale) as i32;
        for (n, text) in self.wrapped(text, at.width, scale).enumerate() {
            let font = self.body_for(text, scale);
            c.text(at.x, at.y + n as i32 * line, text, font, ink);
        }
    }
    /// Where a person really signs in, the line names what that does not do yet.
    pub(super) fn footer_text(&self) -> &'static str {
        if let Some([whole, _]) = notice() {
            whole
        } else if self.broker.guest_allowed() {
            UI.guest_warning()
        } else {
            UI.sign_in_warning()
        }
    }
    /// The notice at the bottom of the panel. It can lie over a line or a row of the page, so it covers that.
    fn draw_notice(&self, c: &mut Canvas<'_>, p: Rect, scale: u32, ink: u32, ground: Option<u32>) {
        if self.notice_line().is_empty() {
            return;
        }
        let at = self.notice_bounds(p, scale);
        let font = self.font(Size::Small, Weight::Regular, scale);
        let step = (settings::line_height(font, scale) * scale) as i32;
        for (row, line) in settings::wrap(self.notice_line(), font, at.width).enumerate() {
            let y = at.y + row as i32 * step;
            let under = Rect::new(at.x, y, font.measure(line), font.height());
            if let Some(ground) = ground {
                c.fill_rect(under, ground);
            }
            c.text(at.x, y, line, font, ink);
        }
    }
    pub(super) fn draw_footer(
        &self,
        c: &mut Canvas<'_>,
        p: Rect,
        height: u32,
        scale: u32,
        k: Chrome,
    ) {
        let s = scale as i32;
        let pal = k.palette;
        let small = self.font(Size::Small, Weight::Regular, scale);
        if !self.sign_in_form() && !self.says_above() {
            let ground = if self.page == Page::Search {
                k.dock_bar
            } else {
                pal.surface
            };
            self.draw_notice(
                c,
                p,
                scale,
                if self.notes_layout() {
                    pal.text
                } else {
                    k.danger
                },
                (!self.entry_page()).then_some(ground),
            );
        }
        // The line is about signing in, which the recovery copy does not offer.
        if self.authenticated_session()
            || self.broker.recovery_copy()
            || self.reset != Reset::Off
            || (setup_field_page(self.page) && self.keyboard.is_some())
        {
            return;
        }
        if (self.text_percent() > 100 || setup::choice_page(self.page))
            && !self.entry_page()
            && p.y + p.height as i32 > height as i32 - 44 * s
        {
            return; // The panel lies over it.
        }
        if self.shows_desktop() {
            // The bar says it already, and this row would cover the taskbar.
            if notice().is_some() {
                return;
            }
            // The warning of a session without an account stays readable over Orbit.
            let end = c.bounds().x + c.bounds().width as i32;
            let row = Rect::new(0, height as i32 - 44 * s, end as u32, 44 * scale);
            c.fill_rect(row, pal.desktop_start);
        }
        let sign = self.wide(16) * scale;
        c.icon(
            Rect::new(24 * s, height as i32 - 26 * s - sign as i32 / 2, sign, sign),
            Icon::Shield,
            pal.muted,
            scale,
        );
        c.text(
            36 * s + sign as i32,
            height as i32 - 34 * s - (self.taller(Size::Small, scale) * scale) as i32 / 2,
            self.footer_text(),
            small,
            pal.muted,
        );
    }
}
/// The signs of `text`, one by one.
fn signs(text: &str) -> impl Iterator<Item = &str> {
    text.split_inclusive(|_| true)
}
