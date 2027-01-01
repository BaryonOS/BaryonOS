//! The messages of the system in the panel at the top: what the clipboard did, which
//! app stopped by itself, that a saved change may be missing and that USB is off. Apps
//! cannot post here.
use super::*;
use notification_core::{
    MessageReference, Notification, NotificationCore, NotificationId, Priority, ProducerIdentity,
    Visibility,
};

use crate::apps::DOCUMENT_WINDOWS as ASKING;

/// The panel shows this many messages; a small display has no room for more.
const ROWS: usize = 3;
const ROW: u32 = 64;
const CLIPBOARD: u32 = 1;
/// The message of the first app; the next numbers are the other apps.
const APP: u32 = 2;
pub(super) const LOST_CHANGE: u32 = APP + WINDOWS as u32;
pub(super) const USB_OFF: u32 = LOST_CHANGE + 1;
/// An app waits for a document; the next number is the next document app.
pub(super) const ASKS: u32 = USB_OFF + 1;

pub(super) struct NoticeRow {
    pub source: u32,
    pub from: &'static str,
    pub text: &'static str,
    pub selected: bool,
}

pub(super) struct Notices {
    core: NotificationCore<{ WINDOWS + 3 + ASKING.len() }>,
    /// The id of the last message, and the clock: messages do not expire.
    pub(super) last: u64,
    /// Absolute newest-first index, or Close after the last available message.
    focus: usize,
    first: usize,
    /// Said once: a later answer does not bring back a dismissed message.
    lost_change: bool,
    /// The reminders that are in the list.
    #[cfg(any(test, feature = "document-apps"))]
    asks: [bool; ASKING.len()],
}
impl Notices {
    pub(super) fn new() -> Self {
        Self {
            core: NotificationCore::new(1, 1).expect("nonzero limits"),
            last: 0,
            focus: 0,
            first: 0,
            lost_change: false,
            #[cfg(any(test, feature = "document-apps"))]
            asks: [false; ASKING.len()],
        }
    }
    fn withdraw(&mut self, message: u32) {
        let mut all = (0..self.core.len()).filter_map(|nth| self.core.newest(nth, false));
        if let Some(view) = all.find(|view| view.message.get() == message) {
            let _ = self.core.dismiss(view.id);
        }
    }
    /// There is room for one message of each kind, so withdraw the older one first.
    fn post(&mut self, message: u32, visibility: Visibility) {
        self.last += 1;
        let posted = (|| {
            let notification = Notification {
                id: NotificationId::new(self.last)?,
                producer: ProducerIdentity::new(1)?,
                priority: Priority::Normal,
                visibility,
                expires_at: u64::MAX,
                message: MessageReference::new(message)?,
                action: None,
            };
            self.core.post(notification, self.last).ok()
        })();
        debug_assert!(posted.is_some());
    }
}
impl Scene {
    pub fn notification_is_present(&self) -> bool {
        self.notification(0).is_some()
    }
    pub(super) fn notification_hint(&self) -> &'static str {
        if self.notification_is_present() {
            UI.notice_hint()
        } else {
            UI.esc_back()
        }
    }
    pub fn notifications_bounds(&self) -> Rect {
        let s = self.scale;
        let width = self.shell.wide(440).min(self.width / s - 56) * s;
        Rect::new(
            (self.width - 28 * s - width) as i32,
            56 * s as i32,
            width,
            (self.notice_hint_top() + 30 + self.shell.taller(Size::Small, s)) * s,
        )
    }
    /// A line about its source and a line of text.
    fn notice_row_height(&self) -> u32 {
        ROW + self.shell.taller(Size::Small, self.scale) + self.shell.taller(Size::Body, self.scale)
    }
    /// Under the rows, where the button to dismiss is.
    fn notice_button_top(&self) -> u32 {
        self.notice_header() + self.notice_row_height() * (1 + self.more_rows())
    }
    fn notice_header(&self) -> u32 {
        144 - ROW + self.shell.taller(Size::Body, self.scale)
    }
    fn notice_hint_top(&self) -> u32 {
        self.notice_button_top() + 58 + self.shell.taller(Size::Small, self.scale)
    }
    /// Room for every row, so that it also covers the panel from before a change.
    pub fn notifications_paint_bounds(&self) -> Rect {
        let mut r = self.notifications_bounds();
        r.height += self.notice_row_height() * (ROWS as u32 - 1 - self.more_rows()) * self.scale;
        let pad = 12 * self.scale;
        Rect::new(
            r.x - pad as i32,
            r.y - pad as i32,
            r.width + 2 * pad,
            r.height + 2 * pad,
        )
    }
    pub fn notification_close_button(&self) -> Rect {
        self.panel_close_button(self.notifications_bounds())
    }
    pub fn notification_dismiss_button(&self) -> Rect {
        let r = self.notifications_bounds();
        let s = self.scale;
        let y = self.notice_button_top() * s;
        let width = self.shell.wide(136) * s;
        let height = (36 + self.shell.taller(Size::Small, s)) * s;
        Rect::new(
            r.x + (r.width - 24 * s - width) as i32,
            r.y + y as i32,
            width,
            height,
        )
    }
    pub(super) fn notification_next_button(&self) -> Option<Rect> {
        (self.notification_count() > self.notification_rows()).then(|| {
            let panel = self.notifications_bounds();
            Rect {
                x: panel.x + (24 * self.scale) as i32,
                ..self.notification_dismiss_button()
            }
        })
    }

    /// Use the same notification panel for Search and Alt+N.
    pub fn open_notifications(&mut self, damage: &mut Damage) {
        if !self.shell.blocks_apps() && !self.overlay_is_open() {
            self.cancel_pointer();
            self.notifications_open = true;
            self.focus_newest_notification();
            damage.mark(self.notifications_paint_bounds());
            damage.mark(self.dock());
        }
    }
    pub(crate) fn close_notifications(&mut self, damage: &mut Damage) {
        if self.notifications_open {
            self.notifications_open = false;
            damage.mark(self.notifications_paint_bounds());
            damage.mark(self.dock());
        }
    }
    /// The newest message has the focus, or Close when there is none.
    pub(super) fn focus_newest_notification(&mut self) {
        self.set_notification_focus(0);
    }
    fn notification_count(&self) -> usize {
        if self.shell.blocks_apps() {
            // Only the clipboard is public. Do not reveal private messages
            // through the size of the list or its controls.
            usize::from(self.notification_is_present())
        } else {
            self.notices.core.len()
        }
    }
    pub(super) fn notification_close_has_focus(&self) -> bool {
        self.notices.focus >= self.notification_count()
    }
    /// Stay put when a visible row gets focus. Clamp again at presentation
    /// time because changing the text size can change how many rows fit.
    fn first_notification(&self) -> usize {
        let count = self.notification_count();
        let focus = self.notices.focus;
        if focus >= count {
            return 0;
        }
        let rows = self.notification_rows();
        self.notices
            .first
            .clamp((focus + 1).saturating_sub(rows), focus.min(count - rows))
    }
    fn set_notification_focus(&mut self, index: usize) {
        self.notices.focus = index;
        self.notices.first = self.first_notification();
    }
    /// Over all messages and Close, and round.
    pub(super) fn next_notification(&mut self, back: bool) {
        let stops = self.notification_count() + 1;
        self.set_notification_focus(
            (self.notices.focus + if back { stops - 1 } else { 1 }) % stops,
        );
    }
    pub(super) fn press_notification(&mut self, x: i32, y: i32) {
        if self
            .notification_next_button()
            .is_some_and(|r| r.contains(x, y))
        {
            let next = if self.notification_close_has_focus() {
                0
            } else {
                (self.notices.focus + 1) % self.notification_count()
            };
            self.set_notification_focus(next);
            return;
        }
        let pressed = |&row: &usize| self.notification_row(row).contains(x, y);
        if let Some(row) = (0..self.notification_rows()).find(pressed) {
            self.set_notification_focus(self.first_notification() + row);
        }
    }
    /// The message with the focus goes, or the newest one from Close.
    pub(super) fn dismiss_notification(&mut self) {
        let row = if self.notification_close_has_focus() {
            0
        } else {
            self.notices.focus
        };
        if let Some(view) = self.notices.core.newest(row, self.shell.blocks_apps()) {
            #[cfg(any(test, feature = "document-apps"))]
            if let Some(app) = view.message.get().checked_sub(ASKS) {
                self.shell.app_window.forget(app as u8);
            }
            self.change_notices(|notices| {
                let _ = notices.core.dismiss(view.id);
            });
        }
    }
    /// The document app whose reminder has the focus.
    fn reminder_has_focus(&self) -> Option<u8> {
        let source = self.notification(self.notices.focus)?.source;
        Some(source.checked_sub(ASKS)? as u8)
    }
    pub(super) fn notification_action(&self) -> &'static str {
        if self.reminder_has_focus().is_some() {
            UI.open_action()
        } else {
            UI.dismiss_notice()
        }
    }
    /// The button below the list: a reminder asks its question again, any other message goes.
    pub(super) fn use_notification(&mut self) {
        #[cfg(any(test, feature = "document-apps"))]
        if let Some(app) = self.reminder_has_focus() {
            // Its app comes to the front first. Without that the message stays.
            if self
                .select(crate::app_window::WINDOWS[usize::from(app)])
                .is_ok()
                && self.document_app_in_front() == Some(app)
            {
                self.shell.app_window.remind(app);
                self.notifications_open = false;
            }
            return;
        }
        self.dismiss_notification();
    }
    /// An app that waits for a document has a message, until it has an answer or ends.
    #[cfg(any(test, feature = "document-apps"))]
    pub(super) fn note_questions(&mut self, damage: &mut Damage) {
        for (app, &window) in ASKING.iter().enumerate() {
            if self.gone(window) {
                self.shell.app_window.app_ended(app as u8);
            }
            let waits = self.shell.app_window.later()[app];
            if waits == self.notices.asks[app] {
                continue;
            }
            self.change_notices(|notices| {
                notices.asks[app] = waits;
                notices.withdraw(ASKS + app as u32);
                if waits {
                    notices.post(ASKS + app as u32, Visibility::Private);
                }
            });
            damage.mark(self.clipboard_notice_bounds());
            if self.notifications_open {
                damage.mark(self.notifications_paint_bounds());
            }
        }
    }
    /// Keep the focused source visible as other messages arrive or disappear.
    fn change_notices(&mut self, change: impl FnOnce(&mut Notices)) {
        let locked = self.shell.blocks_apps();
        let source = |notices: &Notices, row| Some(notices.core.newest(row, locked)?.message);
        let close = self.notification_close_has_focus();
        let at = source(&self.notices, self.notices.focus);
        change(&mut self.notices);
        let count = self.notification_count();
        let focus = if close {
            count
        } else {
            (0..count)
                .find(|&row| source(&self.notices, row) == at)
                .unwrap_or_else(|| self.notices.focus.min(count.saturating_sub(1)))
        };
        self.set_notification_focus(focus);
    }
    /// Set the clipboard notice and report whether its visible state changed.
    pub fn set_clipboard_notice(&mut self, notice: ClipboardNotice) -> bool {
        if self.clipboard_notice == notice {
            return false;
        }
        self.clipboard_notice = notice;
        self.change_notices(|notices| {
            notices.withdraw(CLIPBOARD);
            if notice != ClipboardNotice::None {
                notices.post(CLIPBOARD, Visibility::Public);
            }
        });
        true
    }
    /// An app that stopped by itself leaves a message, until it is dismissed or its
    /// window closes. Its name stays private behind the lock.
    pub(super) fn note_app(&mut self, index: usize, stopped: bool, damage: &mut Damage) {
        self.change_notices(|notices| {
            notices.withdraw(APP + index as u32);
            if stopped {
                notices.post(APP + index as u32, Visibility::Private);
            }
        });
        damage.mark(self.clipboard_notice_bounds());
        if self.notifications_open {
            damage.mark(self.notifications_paint_bounds());
        }
    }
    /// Say once that the last saved change may be missing, when the settings service
    /// reported it: the next save replaces the damaged copy, so somebody who does
    /// not open Files before it would never know. True if the message is new.
    pub fn note_lost_change(&mut self) -> bool {
        if self.notices.lost_change || !self.shell.change_lost() {
            return false;
        }
        self.notices.lost_change = true;
        self.change_notices(|notices| notices.post(LOST_CHANGE, Visibility::Private));
        true
    }
    /// Say that USB is off. Not where the computer has no USB ports of a kind that is
    /// supported: nothing was turned off there, so only Settings tells it.
    pub(super) fn note_usb_off(&mut self) {
        let said = self.shell.usb_off().is_some_and(|reason| reason != 9);
        self.change_notices(|notices| {
            notices.withdraw(USB_OFF);
            if said {
                notices.post(USB_OFF, Visibility::Private);
            }
        });
    }
    /// Where a message comes from and what it says, the newest first.
    pub(super) fn notification(&self, row: usize) -> Option<NoticeRow> {
        let view = self.notices.core.newest(row, self.shell.blocks_apps())?;
        let source = view.message.get();
        let (from, text) = match source {
            CLIPBOARD => (UI.clipboard_title(), self.clipboard_notice.label()),
            LOST_CHANGE => (UI.files(), UI.fs_change_lost_compact()),
            USB_OFF => (UI.devices(), UI.usb_off_compact()),
            ASKS.. => (
                app_name(*ASKING.get((source - ASKS) as usize)?),
                UI.doc_waits(),
            ),
            app => {
                let index = (app - APP) as usize;
                let text = match self.shell.run.get(index)? {
                    crate::shell::Run::Running => UI.not_responding(),
                    _ => UI.app_stopped(),
                };
                (app_name(index), text)
            }
        };
        Some(NoticeRow {
            source,
            from,
            text,
            selected: self.notices.focus == row,
        })
    }
    pub(super) fn visible_notices(&self) -> impl Iterator<Item = (Rect, NoticeRow)> + '_ {
        let first = self.first_notification();
        (0..self.notification_rows()).map_while(move |row| {
            Some((self.notification_row(row), self.notification(first + row)?))
        })
    }
    /// Bound the viewport independently of the current selection.
    fn notification_rows(&self) -> usize {
        // Keep Dismiss and the keyboard hint below the last visible message.
        let fixed =
            56 + self.notice_header() + 58 + 30 + 2 * self.shell.taller(Size::Small, self.scale);
        let room = (self.height / self.scale).saturating_sub(fixed);
        let limit = (room / self.notice_row_height()).max(1) as usize;
        ROWS.min(limit).min(self.notification_count())
    }
    fn more_rows(&self) -> u32 {
        self.notification_rows().saturating_sub(1) as u32
    }
    pub fn notification_row(&self, row: usize) -> Rect {
        let r = self.notifications_bounds();
        let s = self.scale;
        let height = self.notice_row_height();
        let y = 64 + self.shell.taller(Size::Body, s) + height * row as u32;
        Rect::new(
            r.x + 12 * s as i32,
            r.y + (y * s) as i32,
            r.width - 24 * s,
            height * s,
        )
    }
    pub(super) fn render_notifications(&self, c: &mut Canvas<'_>) {
        if !self.notifications_are_open()
            || !self.notifications_paint_bounds().intersects(c.bounds())
        {
            return;
        }
        let p = self.shell.chrome().palette;
        let r = self.notifications_bounds();
        let s = self.scale;
        let small = self.shell.font(Size::Small, Weight::Regular, s);
        let body = self.shell.font(Size::Body, Weight::Regular, s);
        c.soft_shadow(r, 12 * s, theme::SHADOW, 40)
            .expect("validated workspace scale and nonempty notifications");
        c.rounded_rect(r, 8 * s, p.border);
        c.rounded_rect(
            Rect::new(
                r.x + s as i32,
                r.y + s as i32,
                r.width - 2 * s,
                r.height - 2 * s,
            ),
            7 * s,
            p.surface,
        );
        c.text(
            r.x + 24 * s as i32,
            r.y + 18 * s as i32,
            UI.system_notifications(),
            self.shell.font(Size::Body, Weight::Semibold, s),
            p.text,
        );
        let close = self.notification_close_button();
        self.paint_panel_close(c, close);
        if self.notification_close_has_focus() {
            c.stroke_rounded_rect(close, 6 * s, 3 * s, p.accent);
        }
        if self.notification_is_present() {
            for (area, notice) in self.visible_notices() {
                if self.more_rows() > 0 && notice.selected {
                    c.fill_rect(area, p.accent_soft);
                    c.fill_rect(Rect::new(area.x, area.y, 3 * s, area.height), p.accent);
                }
                let x = r.x + 24 * s as i32;
                c.text(x, area.y + 6 * s as i32, notice.from, small, p.muted);
                let y = area.y + ((36 + self.shell.taller(Size::Small, s)) * s) as i32;
                c.text(x, y, notice.text, body, p.text);
            }
            if let Some(next) = self.notification_next_button() {
                c.rounded_rect(next, 4 * s, p.background);
                c.stroke_rounded_rect(next, 4 * s, s, p.border);
                c.text(
                    next.x + 14 * s as i32,
                    next.y + 8 * s as i32,
                    UI.setup_next(),
                    small,
                    p.text,
                );
            }
            let dismiss = self.notification_dismiss_button();
            c.rounded_rect(dismiss, 4 * s, p.accent_soft);
            c.stroke_rounded_rect(dismiss, 4 * s, s, p.border);
            if !self.notification_close_has_focus() {
                c.stroke_rounded_rect(dismiss, 4 * s, 3 * s, p.accent);
            }
            c.text(
                dismiss.x + 14 * s as i32,
                dismiss.y + 8 * s as i32,
                self.notification_action(),
                small,
                p.text,
            );
        } else {
            c.text(
                r.x + 24 * s as i32,
                r.y + 88 * s as i32,
                UI.no_notifications(),
                body,
                p.text,
            );
        }
        c.text(
            r.x + 24 * s as i32,
            r.y + (self.notice_hint_top() * s) as i32,
            self.notification_hint(),
            small,
            p.muted,
        );
    }
}
