//! Per-window input forwarding. The caller supplies authenticated kernel PIDs
//! and events decoded by the existing input service, never app-authored events.
use nieuw_os_input_client::clipboard::{Header, Operation as ClipboardOperation};
use nieuw_os_input_core::{
    wire::{self, Look, Operation, Request},
    CancelReason, Error, Event,
};
use nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;

use crate::settings::Theme;
use crate::typing::Text;
use nieuw_os_graphics::text::labels::UI;
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, MouseButtons, PhysicalKey};
use zeroize::Zeroize;

fn text_bytes(text: Text) -> [u8; 8] {
    let mut bytes = [0; 8];
    bytes[..text.len()].copy_from_slice(&text);
    bytes
}

/// A settings reply arriving mid-drag must not change the matching release.
#[derive(Clone, Copy, Default)]
pub struct PrimaryButton(Option<bool>);

impl PrimaryButton {
    pub fn map(&mut self, mut event: Event, right_primary: bool) -> Event {
        match &mut event {
            Event::Mouse { input, .. } => {
                let swap = self.0.unwrap_or(right_primary);
                self.0 = (input.buttons.bits() != 0).then_some(swap);
                if swap {
                    input.buttons = swapped(input.buttons);
                    input.changed = swapped(input.changed);
                }
            }
            Event::Cancel(_) => self.0 = None,
            _ => {}
        }
        event
    }
}

fn swapped(buttons: MouseButtons) -> MouseButtons {
    let bits = buttons.bits();
    MouseButtons::checked((bits & 4) | ((bits & 1) << 1) | ((bits & 2) >> 1))
        .expect("swapping two valid buttons preserves the three-bit mask")
}

/// How the system looks now. Besides the contrast only a `PeekLook` binding receives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub theme: Theme,
    /// An ISO 639-1 code; any other length counts as none.
    pub language: &'static str,
    pub text_percent: u16,
    pub reduced_motion: bool,
}
impl Shown {
    pub fn new(theme: Theme, text_percent: u16, reduced_motion: bool) -> Self {
        Self {
            theme,
            language: UI.language_tag(),
            text_percent,
            reduced_motion,
        }
    }
}

/// Enough for typing ahead: 32 keystrokes while an app is busy. Overflow drops them all.
pub const CAPACITY: usize = 64;
#[derive(Clone, Copy)]
struct Item {
    sequence: u64,
    generation: u64,
    event: Event,
    /// Bytes 64 to 71 of the reply: the look of an appearance, or the text of a key.
    extra: [u8; 8],
}
pub struct Queue {
    retired: bool,
    pid: u64,
    id: u64,
    epoch: u64,
    last_request: u64,
    /// The last request of the app when input began to wait, and since when.
    waits: Option<(u64, u64)>,
    next: u64,
    generation: u64,
    offered: Option<u64>,
    peek: Option<Operation>,
    /// The app sleeps until something waits for it.
    sleeps: Option<u64>,
    items: [Option<Item>; CAPACITY],
    head: usize,
    length: usize,
    /// See [`Queue::lost_documents`].
    lost_documents: bool,
    /// See [`Queue::lose_focus`].
    lost_focus: bool,
}
impl Queue {
    /// Last issued event sequence, including queued events not offered yet.
    /// Revocation uses this watermark so a delayed old request cannot become
    /// a fresh clipboard gesture after clear or focus cancellation.
    pub fn sequence_watermark(&self) -> u64 {
        self.next - 1
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    /// Authorization comes from this queue's real, currently offered event.
    /// An app-authored action name or claimed focus never grants clipboard use.
    pub fn authorizes_clipboard(&self, sender: u64, header: Header) -> bool {
        if self.retired || sender != self.pid || header.epoch != self.epoch || header.request == 0 {
            return false;
        }
        let Some(item) = self.items[self.head] else {
            return false;
        };
        if self.offered != Some(item.sequence)
            || header.sequence != item.sequence
            || header.generation != item.generation
            || item.generation != self.generation
        {
            return false;
        }
        let Event::Key(key) = item.event else {
            return false;
        };
        ClipboardOperation::from_gesture(key) == Some(header.operation)
    }
    /// An offered event or focus cancellation must reach its real app ACK.
    pub fn has_pending(&self) -> bool {
        self.length != 0 || self.offered.is_some()
    }
    /// Whether the app took none of its waiting input for a second.
    pub fn unanswered(&mut self, now: u64) -> bool {
        self.waits = self.has_pending().then(|| {
            self.waits
                .filter(|(request, _)| *request == self.last_request)
                .unwrap_or((self.last_request, now))
        });
        self.waits
            .is_some_and(|(_, since)| now.saturating_sub(since) >= MONOTONIC_HZ)
    }
    pub fn new(pid: u64, id: u64, epoch: u64) -> Result<Self, Error> {
        if pid == 0 || id == 0 || epoch == 0 {
            return Err(Error::Configuration);
        }
        Ok(Self {
            retired: false,
            pid,
            id,
            epoch,
            last_request: 0,
            waits: None,
            next: 1,
            generation: 1,
            offered: None,
            peek: None,
            sleeps: None,
            lost_documents: false,
            lost_focus: false,
            items: [None; CAPACITY],
            head: 0,
            length: 0,
        })
    }
    /// Another window size: the app starts a later epoch on the same endpoints. Typed
    /// keys stay; a pointer position belongs to the size that is gone.
    pub fn renew(&mut self) {
        let items = core::mem::replace(&mut self.items, [None; CAPACITY]);
        let (head, length) = (self.head, self.length);
        let kept = (0..length)
            .filter_map(|n| items[(head + n) % CAPACITY])
            .filter(|item| !matches!(item.event, Event::Mouse { .. }));
        self.head = 0;
        self.length = 0;
        for item in kept {
            self.items[self.length] = Some(item);
            self.length += 1;
        }
        self.epoch += nieuw_os_surface_protocol::RESIZE_EPOCH;
        self.last_request = 0;
        self.offered = None;
        self.sleeps = None;
    }
    pub fn cancel(&mut self, reason: CancelReason) -> Result<(), Error> {
        self.reset(reason, None)
    }
    /// The person goes to another window: what was typed before that still belongs to this
    /// app, so the end of the input comes behind it. The new generation takes
    /// the clipboard right from the keys that still wait. A full queue has no room for the
    /// end: then the app loses what waits and is told so.
    pub fn leave(&mut self, reason: CancelReason) -> Result<(), Error> {
        if self.retired {
            return Ok(());
        }
        let generation = self
            .generation
            .checked_add(1)
            .ok_or(Error::CounterExhausted)?;
        // One end is enough: the switcher opens and then another window comes in front.
        let last = (self.head + self.length + CAPACITY - 1) % CAPACITY;
        match self.items[last].as_mut().filter(|_| self.length != 0) {
            Some(item)
                if matches!(item.event, Event::Cancel(_))
                    && self.offered != Some(item.sequence) =>
            {
                // The app still has to say that it lost input.
                let lost = [
                    CancelReason::QueueFull,
                    CancelReason::SourceLost,
                    CancelReason::SourceDead,
                ];
                if !lost.map(Event::Cancel).contains(&item.event) {
                    item.event = Event::Cancel(reason);
                }
            }
            _ => self.push(Event::Cancel(reason))?,
        }
        // A full queue was dropped by the push and has its new generation already.
        self.generation = self.generation.max(generation);
        Ok(())
    }
    /// Cancellation discards input, not presentation state. Unacknowledged
    /// system appearances, then `arriving`, collapse to the last two distinct
    /// contrast groups with their latest base colour and language. A local override ends when
    /// contrast changes. A different base colour within a group or an
    /// identical repeat collapses to one and keeps the override.
    fn reset(
        &mut self,
        reason: CancelReason,
        arriving: Option<(Event, [u8; 8])>,
    ) -> Result<(), Error> {
        if self.retired {
            return Ok(());
        }
        let next_generation = self
            .generation
            .checked_add(1)
            .ok_or(Error::CounterExhausted)?;
        let mut kept: [Option<(Event, [u8; 8])>; 2] = [None; 2];
        let queued = (0..self.length).filter_map(|n| self.items[(self.head + n) % CAPACITY]);
        for (event, extra) in queued.map(|item| (item.event, item.extra)).chain(arriving) {
            if matches!(event, Event::Appearance { .. }) {
                if kept[1].is_some_and(|(previous, _)| previous != event) {
                    kept[0] = kept[1];
                }
                kept[1] = Some((event, extra));
            }
            self.lost_documents |= matches!(event, Event::Documents { .. });
        }
        self.next
            .checked_add(1 + kept.iter().flatten().count() as u64)
            .ok_or(Error::CounterExhausted)?;
        (0..CAPACITY).for_each(|at| self.wipe(at));
        self.head = 0;
        self.length = 0;
        self.offered = None;
        self.push(Event::Cancel(reason))?;
        self.generation = next_generation;
        for (event, extra) in kept.into_iter().flatten() {
            self.push_with(event, extra)?;
        }
        Ok(())
    }
    /// Legacy producer for base colour, contrast and language only.
    pub fn push_theme(
        &mut self,
        theme: Theme,
        language: &str,
        previous: Option<Theme>,
    ) -> Result<(), Error> {
        let look = Look {
            light: theme == Theme::Light,
            language: language.as_bytes().try_into().unwrap_or_default(),
            ..Look::default()
        };
        self.push_appearance(theme, look, previous, true)
    }

    /// The app has not taken every change of its look yet.
    pub fn look_waits(&self) -> bool {
        (0..self.length)
            .filter_map(|n| self.items[(self.head + n) % CAPACITY])
            .any(|item| matches!(item.event, Event::Appearance { .. }))
    }
    pub fn push_look(&mut self, shown: Shown, previous: Option<Shown>) -> Result<(), Error> {
        let look = Look {
            light: shown.theme == Theme::Light,
            reduced_motion: shown.reduced_motion,
            language: shown.language.as_bytes().try_into().unwrap_or_default(),
            text_percent: shown.text_percent,
        };
        let theme_changed =
            previous.is_none_or(|old| (old.theme, old.language) != (shown.theme, shown.language));
        self.push_appearance(
            shown.theme,
            look,
            previous.map(|old| old.theme),
            theme_changed,
        )
    }

    fn push_appearance(
        &mut self,
        theme: Theme,
        look: Look,
        previous: Option<Theme>,
        theme_changed: bool,
    ) -> Result<(), Error> {
        let high_contrast = theme == Theme::Contrast;
        if previous.is_some_and(|old| (old == Theme::Contrast) == high_contrast)
            && !matches!(
                self.peek,
                Some(Operation::PeekLook | Operation::PeekLookFocus | Operation::PeekText)
            )
            && !(self.peek == Some(Operation::PeekTheme) && theme_changed)
        {
            // Before the first PEEK, update the queued initial appearance in
            // place. A legacy binding never receives a notification of
            // anything but the contrast.
            if self.peek.is_none() {
                for n in (0..self.length).rev() {
                    if let Some(item) = &mut self.items[(self.head + n) % CAPACITY] {
                        if matches!(item.event, Event::Appearance { .. }) {
                            item.extra = look.encode();
                            break;
                        }
                    }
                }
            }
            return Ok(());
        }
        self.push_with(Event::Appearance { high_contrast }, look.encode())
    }
    /// The press and the release of one key from the on-screen keyboard. Without room for
    /// both the app gets neither, so no key can stay down.
    pub fn push_tap(&mut self, key: PhysicalKey, modifiers: KeyboardModifiers) {
        if self.retired || self.length + 2 > CAPACITY || self.next.checked_add(2).is_none() {
            return;
        }
        let text = crate::typing::board_text(key, modifiers);
        for (action, extra) in [
            (KeyAction::Press, text_bytes(text)),
            (KeyAction::Release, [0; 8]),
        ] {
            let event = Event::Key(KeyboardEvent {
                key,
                action,
                modifiers,
            });
            let _ = self.push_with(event, extra);
        }
    }
    /// Not for an app that asks without text. Before its first question it can be either.
    pub fn takes_text(&self) -> bool {
        self.peek.is_none_or(|op| op == Operation::PeekText)
    }
    pub fn push_key(&mut self, key: KeyboardEvent, text: Text) -> Result<(), Error> {
        self.push_with(Event::Key(key), text_bytes(text))
    }
    /// Only for the queue of Files (`recent_documents.rs`).
    pub fn ask_documents(&mut self, list: u64, line: u8) -> Result<(), Error> {
        if self.length == CAPACITY {
            // It is no reason to drop what the person typed.
            self.lost_documents = true;
            return Ok(());
        }
        self.push(Event::Documents { list, line })
    }
    /// What the app has not seen yet of `ask_documents` becomes an event without a meaning,
    /// so every other event keeps its number.
    pub fn forget_documents(&mut self) {
        let offered = self.offered;
        for item in self.items.iter_mut().flatten() {
            if matches!(item.event, Event::Documents { .. }) && offered != Some(item.sequence) {
                item.event = Event::PointerLeave;
            }
        }
    }
    /// Whether an `ask_documents` got lost since the last call: an end of the input took it,
    /// or there was no room.
    pub fn lost_documents(&mut self) -> bool {
        core::mem::take(&mut self.lost_documents)
    }
    #[cfg(test)]
    pub fn waiting(&self) -> impl Iterator<Item = Event> + '_ {
        (0..self.length)
            .filter_map(|n| self.items[(self.head + n) % CAPACITY])
            .map(|item| item.event)
    }
    pub fn push(&mut self, event: Event) -> Result<(), Error> {
        self.push_with(event, [0; 8])
    }
    fn push_with(&mut self, event: Event, extra: [u8; 8]) -> Result<(), Error> {
        if self.retired {
            return Ok(());
        }
        if self.joins_last(event) {
            return Ok(());
        }
        if self.length == CAPACITY {
            // Overflow drops ordinary input and coalesces appearance updates.
            let arriving = matches!(event, Event::Appearance { .. }).then_some((event, extra));
            return self.reset(CancelReason::QueueFull, arriving);
        }
        let sequence = self.next;
        self.next = self.next.checked_add(1).ok_or(Error::CounterExhausted)?;
        self.items[(self.head + self.length) % CAPACITY] = Some(Item {
            sequence,
            generation: self.generation,
            event,
            extra,
        });
        self.length += 1;
        Ok(())
    }
    /// While an app is busy, a held key does not pile up, or it would go on after the
    /// release, and pointer moves become one. Never into an event that the app has seen.
    fn joins_last(&mut self, event: Event) -> bool {
        let last = (self.head + self.length + CAPACITY - 1) % CAPACITY;
        let Some(item) = self.items[last].as_mut().filter(|_| self.length != 0) else {
            return false;
        };
        if self.offered == Some(item.sequence) {
            return false;
        }
        match (item.event, event) {
            (Event::Key(old), Event::Key(new)) => {
                new.action == ui_core::KeyAction::Repeat && old == new
            }
            (Event::Mouse { input: old, .. }, Event::Mouse { input: new, .. })
                if old.changed.bits() | new.changed.bits() == 0 && old.buttons == new.buttons =>
            {
                // Apps go by the place. A sum of the steps can be more than a message holds.
                item.event = event;
                true
            }
            _ => false,
        }
    }
    /// Wrong senders cannot advance correlation state or receive a reply.
    pub fn handle(&mut self, sender: u64, bytes: &[u8]) -> Result<[u8; wire::SIZE], Error> {
        if sender != self.pid {
            return Err(Error::Access);
        }
        if self.retired {
            return Err(Error::ActorDead);
        }
        let request = Request::decode_window(bytes, self.epoch)?;
        if request.operation != Operation::Ack
            && (!request.operation.is_peek() || self.peek.is_some_and(|op| op != request.operation))
        {
            return Ok(wire::failure(request, self.id, Error::WrongRole));
        }
        if request.id <= self.last_request {
            return Ok(wire::failure(request, self.id, Error::StaleRequest));
        }
        self.last_request = request.id;
        self.sleeps = None;
        match request.operation {
            Operation::Peek
            | Operation::PeekTheme
            | Operation::PeekLook
            | Operation::PeekLookFocus
            | Operation::PeekText => {
                self.peek = Some(request.operation);
                Ok(self.offer(request))
            }
            Operation::Ack => {
                if self.offered != Some(request.arg0)
                    || self.items[self.head].is_none_or(|i| i.sequence != request.arg0)
                {
                    return Ok(wire::failure(request, self.id, Error::StaleAck));
                }
                self.wipe(self.head);
                self.head = (self.head + 1) % CAPACITY;
                self.length -= 1;
                self.offered = None;
                Ok(wire::response(request, self.id, None))
            }
            _ => Err(Error::WrongRole),
        }
    }
    /// Takes the message of an app that goes to sleep. It has no answer now. `false` for
    /// every other message, and for one that belongs to another app or an older epoch.
    pub fn sleep(&mut self, sender: u64, bytes: &[u8]) -> bool {
        let request = Request::decode_window(bytes, self.epoch).ok().filter(|r| {
            r.operation == Operation::Wait
                && sender == self.pid
                && !self.retired
                && r.id > self.last_request
        });
        if let Some(request) = request {
            self.last_request = request.id;
            self.sleeps = Some(request.arg0);
        }
        request.is_some()
    }
    /// The app sleeps and something waits for it. `woken` ends the sleep; until then a full
    /// queue is tried again.
    pub fn must_wake(&self, focused: bool) -> bool {
        let focused = focused && !self.lost_focus;
        self.sleeps.is_some_and(|shown| {
            self.length != 0 || shown != wire::ANY_FOCUS && shown != u64::from(focused)
        })
    }
    /// The app hears at least once that the keyboard was elsewhere, also when it is back
    /// before the app asks. An app that gives its tree then knows that it is gone.
    pub fn lose_focus(&mut self) {
        self.lost_focus = true;
    }
    /// `reply` is on its way to the app.
    pub fn sent(&mut self, reply: &[u8; wire::SIZE]) {
        let operation = u16::from_le_bytes([reply[6], reply[7]]) & !wire::REPLY;
        // 1: no event. An error says nothing of the focus.
        let empty = reply[24..32] == 1u64.to_le_bytes();
        if (operation == Operation::PeekLookFocus as u16 || operation == Operation::PeekText as u16)
            && empty
            && self.length == 0
            && reply[40] == 0
        {
            self.lost_focus = false;
        }
    }
    pub fn woken(&mut self) {
        self.sleeps = None;
    }
    fn offer(&mut self, request: Request) -> [u8; wire::SIZE] {
        let item = self.items[self.head];
        self.offered = item.map(|i| i.sequence);
        let mut reply = wire::response(
            request,
            self.id,
            item.map(|i| (i.sequence, i.generation, i.event)),
        );
        if let Some(item) = item.filter(|i| matches!(i.event, Event::Appearance { .. })) {
            match request.operation {
                Operation::PeekTheme => {
                    // As in `Look::encode`.
                    reply[42] = item.extra[2] & 1;
                    reply[43..45].copy_from_slice(&item.extra[4..6]);
                }
                Operation::PeekLook | Operation::PeekLookFocus | Operation::PeekText => {
                    reply[Look::AT].copy_from_slice(&item.extra)
                }
                _ => {}
            }
        }
        if let (Some(item), Operation::PeekText) = (item, request.operation) {
            if matches!(item.event, Event::Key(_)) {
                reply[wire::TEXT].copy_from_slice(&item.extra);
            }
        }
        reply
    }
    /// What the person typed does not stay behind in an empty place.
    fn wipe(&mut self, at: usize) {
        if let Some(item) = &mut self.items[at] {
            item.extra.zeroize();
        }
        self.items[at] = None;
    }
    pub fn retire(&mut self) {
        self.retired = true;
        self.sleeps = None;
        (0..CAPACITY).for_each(|at| self.wipe(at));
        self.head = 0;
        self.length = 0;
        self.offered = None;
    }
    /// Rebuild a prepared PEEK immediately before a delayed send. Focus loss
    /// or overflow may have superseded an offer while the reply queue was full.
    /// This does not consume another request ID or acknowledge any event.
    /// Re-evaluate visual focus on every send attempt. A cancel or a newly
    /// arrived event takes precedence over an empty-poll observation.
    pub fn refresh_for_window(
        &mut self,
        prepared: &[u8; wire::SIZE],
        focused: bool,
    ) -> Result<[u8; wire::SIZE], Error> {
        if self.retired {
            return Err(Error::ActorDead);
        }
        let operation = u16::from_le_bytes([prepared[6], prepared[7]]) & !wire::REPLY;
        let status = u64::from_le_bytes(prepared[24..32].try_into().unwrap());
        if (operation != Operation::Peek as u16
            && operation != Operation::PeekTheme as u16
            && operation != Operation::PeekLook as u16
            && operation != Operation::PeekLookFocus as u16
            && operation != Operation::PeekText as u16)
            || status > 1
        {
            return Ok(*prepared);
        }
        let mut bytes = *prepared;
        bytes[6..8].copy_from_slice(&operation.to_le_bytes());
        bytes[24..].fill(0);
        let request = Request::decode_window(&bytes, self.epoch)?;
        if request.id != self.last_request {
            return Err(Error::StaleRequest);
        }
        if self.peek != Some(request.operation) {
            return Err(Error::WrongRole);
        }
        let mut reply = self.offer(request);
        if matches!(
            request.operation,
            Operation::PeekLookFocus | Operation::PeekText
        ) && self.length == 0
        {
            reply[40] = u8::from(focused && !self.lost_focus);
        }
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn primary_button_changes_apply_between_chords_and_after_resync() {
        let mouse = |down, changed| Event::Mouse {
            input: ui_core::MouseEvent {
                dx: -4,
                dy: 0,
                buttons: ui_core::MouseButtons::checked(down).unwrap(),
                changed: ui_core::MouseButtons::checked(changed).unwrap(),
                x_overflow: false,
                y_overflow: true,
            },
            x: 37,
            y: 120,
        };
        let mut map = PrimaryButton::default();
        assert_eq!(map.map(mouse(2, 2), true), mouse(1, 1));
        assert_eq!(map.map(mouse(2, 0), false), mouse(1, 0));
        assert_eq!(map.map(mouse(7, 5), false), mouse(7, 6));
        assert_eq!(map.map(mouse(1, 6), false), mouse(2, 5));
        assert_eq!(map.map(mouse(0, 1), false), mouse(0, 2));
        assert_eq!(map.map(mouse(2, 2), false), mouse(2, 2));
        let cancel = Event::Cancel(CancelReason::Resync);
        assert_eq!(map.map(cancel, true), cancel);
        assert_eq!(map.map(mouse(1, 1), true), mouse(2, 2));
        assert_eq!(map.map(mouse(0, 1), true), mouse(0, 2));
    }

    fn req(operation: Operation, id: u64, arg0: u64) -> [u8; wire::SIZE] {
        Request {
            operation,
            id,
            epoch: 7,
            arg0,
            arg1: 0,
        }
        .encode()
    }
    fn word(b: &[u8], at: usize) -> u64 {
        u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
    }
    fn shown(theme: Theme, language: &'static str) -> Shown {
        Shown {
            language,
            ..Shown::new(theme, 100, false)
        }
    }
    #[test]
    fn retirement_invalidates_prepared_window_replies() {
        for operation in [
            Operation::Peek,
            Operation::PeekTheme,
            Operation::PeekLook,
            Operation::PeekLookFocus,
        ] {
            let mut queue = Queue::new(42, 1, 7).unwrap();
            let reply = queue.handle(42, &req(operation, 1, 0)).unwrap();
            queue.retire();
            assert_eq!(
                queue.refresh_for_window(&reply, true),
                Err(Error::ActorDead)
            );
            assert!(!queue.has_pending());
        }
    }

    #[test]
    fn focus_sample_is_fresh_and_never_acknowledges_input() {
        let mut q = Queue::new(42, 1, 7).unwrap();
        let peek = req(Operation::PeekLookFocus, 1, 0);
        assert_eq!(q.handle(43, &peek), Err(Error::Access));
        let empty = q.handle(42, &peek).unwrap();
        let generation = q.generation;
        let on = q.refresh_for_window(&empty, true).unwrap();
        assert_eq!(word(&on, 24), 1);
        assert_eq!(on[40], 1);
        assert_eq!(q.refresh_for_window(&on, true).unwrap(), on);
        assert!(on[41..].iter().all(|&b| b == 0));
        assert_eq!(q.refresh_for_window(&on, false).unwrap(), empty);
        assert_eq!(q.generation, generation);
        assert_eq!(q.offered, None);
        q.leave(CancelReason::FocusLost).unwrap();
        let cancel = q.refresh_for_window(&on, true).unwrap();
        assert_eq!(word(&cancel, 24), 0);
        assert_eq!(q.refresh_for_window(&cancel, false).unwrap(), cancel);
        assert_eq!(q.offered, Some(word(&cancel, 48)));
        q.handle(42, &req(Operation::Ack, 2, word(&cancel, 48)))
            .unwrap();
        assert_eq!(q.refresh_for_window(&on, true), Err(Error::StaleRequest));
        for legacy in [Operation::Peek, Operation::PeekTheme, Operation::PeekLook] {
            let mut queue = Queue::new(42, 1, 7).unwrap();
            let old = queue.handle(42, &req(legacy, 1, 0)).unwrap();
            assert_eq!(queue.refresh_for_window(&old, true).unwrap(), old);
        }
    }

    #[test]
    fn only_look_receives_text_and_motion_changes() {
        let start = shown(Theme::Light, "nl");
        let larger = Shown {
            text_percent: 150,
            reduced_motion: true,
            ..start
        };
        for op in [
            Operation::Peek,
            Operation::PeekTheme,
            Operation::PeekLook,
            Operation::PeekLookFocus,
            Operation::PeekText,
        ] {
            let mut q = Queue::new(42, 1, 7).unwrap();
            q.push_look(start, None).unwrap();
            q.push_look(larger, Some(start)).unwrap();
            assert!(q.look_waits());
            if matches!(
                op,
                Operation::PeekLook | Operation::PeekLookFocus | Operation::PeekText
            ) {
                assert_eq!(Request::decode(&req(op, 1, 0), 7), Err(Error::Malformed));
                assert_eq!(q.handle(42, &req(op, 1, 1)), Err(Error::Malformed));
            }
            let first = q.handle(42, &req(op, 1, 0)).unwrap();
            if matches!(
                op,
                Operation::PeekLook | Operation::PeekLookFocus | Operation::PeekText
            ) {
                assert_eq!(&first[42..48], &[0; 6]);
                assert_eq!(&first[Look::AT], &[1, 8, 3, 0, b'n', b'l', 150, 0]);
            } else {
                assert_eq!(&first[64..], &[0; wire::SIZE - 64]);
            }
            q.handle(42, &req(Operation::Ack, 2, word(&first, 48)))
                .unwrap();
            assert!(!q.look_waits());
            let empty = q.handle(42, &req(op, 3, 0)).unwrap();
            q.push_look(start, Some(larger)).unwrap();
            let follows = matches!(
                op,
                Operation::PeekLook | Operation::PeekLookFocus | Operation::PeekText
            );
            assert_eq!(q.look_waits(), follows);
            let fresh = q.refresh_for_window(&empty, false).unwrap();
            if matches!(
                op,
                Operation::PeekLook | Operation::PeekLookFocus | Operation::PeekText
            ) {
                assert_eq!(&fresh[Look::AT], &[1, 8, 1, 0, b'n', b'l', 100, 0]);
            } else {
                assert_eq!(fresh, empty);
            }
        }
    }

    #[test]
    fn only_a_bound_window_peek_can_receive_light() {
        let mut q = Queue::new(42, 1, 7).unwrap();
        let extended = req(Operation::PeekTheme, 1, 0);
        assert_eq!(extended[6], 50);
        assert_eq!(Request::decode(&extended, 7), Err(Error::Malformed));
        assert_eq!(q.handle(12, &extended), Err(Error::Access));
        assert_eq!(
            q.handle(42, &req(Operation::PeekTheme, 1, 1)),
            Err(Error::Malformed)
        );
        let empty = q.handle(42, &extended).unwrap();
        assert_eq!(word(&empty, 24), 1);
        assert_eq!(empty[6], 50);
        q.push_theme(Theme::Light, "en", None).unwrap();
        let reply = q.refresh_for_window(&empty, false).unwrap();
        assert_eq!(&reply[40..43], &[5, 0, 1]);
        assert_eq!(reply[6], 50);
        let stale = q.handle(42, &extended).unwrap();
        assert_eq!(stale[6], 50);
        assert_eq!(word(&stale, 24), Error::StaleRequest as u64);
        q.cancel(CancelReason::FocusLost).unwrap();
        let cancelled = q.refresh_for_window(&reply, false).unwrap();
        assert_eq!(cancelled[40], 3);
        assert_eq!(cancelled[42], 0);
        let stale_ack = q
            .handle(42, &req(Operation::Ack, 2, word(&reply, 48)))
            .unwrap();
        assert_eq!(word(&stale_ack, 24), Error::StaleAck as u64);
    }

    #[test]
    fn typed_keys_reach_their_app_after_the_person_left_it() {
        let key = |key| {
            Event::Key(ui_core::KeyboardEvent {
                key,
                action: ui_core::KeyAction::Press,
                modifiers: Default::default(),
            })
        };
        let mut q = Queue::new(42, 1, 7).unwrap();
        let typed = [ui_core::PhysicalKey::N, ui_core::PhysicalKey::Space].map(key);
        for event in typed {
            q.push(event).unwrap();
        }
        let first = q.handle(42, &req(Operation::Peek, 1, 0)).unwrap();
        // The switcher opens and then another window comes in front.
        let before = q.generation();
        q.leave(CancelReason::Resync).unwrap();
        q.leave(CancelReason::FocusLost).unwrap();
        assert!(q.generation() > before);
        q.handle(42, &req(Operation::Ack, 2, word(&first, 48)))
            .unwrap();
        let mut last = None;
        let mut events = 0;
        for request in (3..).step_by(2) {
            let offer = q.handle(42, &req(Operation::Peek, request, 0)).unwrap();
            if !q.has_pending() {
                break;
            }
            last = Some(q.items[q.head].unwrap().event);
            if events == 0 {
                assert_eq!(last, Some(typed[1]));
            }
            events += 1;
            q.handle(42, &req(Operation::Ack, request + 1, word(&offer, 48)))
                .unwrap();
        }
        assert_eq!(last, Some(Event::Cancel(CancelReason::FocusLost)));
        assert_eq!(events, 2);

        // An app that takes nothing: everything goes and it is told, as with any overflow.
        for _ in 0..CAPACITY {
            q.push(typed[0]).unwrap();
        }
        let before = q.generation();
        q.leave(CancelReason::FocusLost).unwrap();
        assert_eq!((q.length, q.generation()), (1, before + 1));
        q.leave(CancelReason::FocusLost).unwrap();
        assert_eq!((q.length, q.generation()), (1, before + 2));
        assert_eq!(
            q.items[q.head].unwrap().event,
            Event::Cancel(CancelReason::QueueFull)
        );
        for reason in [CancelReason::SourceLost, CancelReason::SourceDead] {
            q.cancel(reason).unwrap();
            q.leave(CancelReason::FocusLost).unwrap();
            assert_eq!(q.items[q.head].unwrap().event, Event::Cancel(reason));
        }
        q.retire();
        q.leave(CancelReason::FocusLost).unwrap();
        assert!(!q.has_pending());
    }

    #[test]
    fn an_app_that_takes_no_input_for_a_second_is_seen_until_it_asks_again() {
        let mut q = Queue::new(42, 1, 7).unwrap();
        // Nothing waits, however long it takes.
        assert!(!q.unanswered(0) && !q.unanswered(9_000));
        q.push(Event::PointerLeave).unwrap();
        assert!(!q.unanswered(9_000) && !q.unanswered(9_099));
        assert!(q.unanswered(9_100));
        // Dropped input is no answer.
        q.cancel(CancelReason::FocusLost).unwrap();
        assert!(q.unanswered(9_101));
        let offer = q.handle(42, &req(Operation::Peek, 1, 0)).unwrap();
        assert!(!q.unanswered(9_102) && q.unanswered(9_202));
        q.handle(42, &req(Operation::Ack, 2, word(&offer, 48)))
            .unwrap();
        assert!(!q.unanswered(9_203) && !q.unanswered(20_000));
        q.push(Event::PointerLeave).unwrap();
        assert!(!q.unanswered(20_001));
        q.retire();
        assert!(!q.unanswered(30_000));
    }

    #[test]
    fn only_theme_peek_observes_base_changes_including_before_first_offer() {
        for op in [Operation::Peek, Operation::PeekTheme] {
            let mut q = Queue::new(42, 1, 7).unwrap();
            q.push_theme(Theme::Dark, "en", None).unwrap();
            q.push_theme(Theme::Light, "en", Some(Theme::Dark)).unwrap();
            let first = q.handle(42, &req(op, 1, 0)).unwrap();
            let light = u8::from(op == Operation::PeekTheme);
            assert_eq!(&first[40..43], &[5, 0, light]);
            q.handle(42, &req(Operation::Ack, 2, word(&first, 48)))
                .unwrap();
            q.push_theme(Theme::Dark, "en", Some(Theme::Light)).unwrap();
            assert_eq!(q.has_pending(), light == 1);
            let other = if light == 1 {
                Operation::Peek
            } else {
                Operation::PeekTheme
            };
            let refused = q.handle(42, &req(other, 3, 0)).unwrap();
            assert_eq!(word(&refused, 24), Error::WrongRole as u64);
            let next = q.handle(42, &req(op, 3, 0)).unwrap();
            assert_eq!(word(&next, 24), u64::from(light == 0));
            assert_eq!(next[42], 0);
        }
    }

    #[test]
    fn overflow_preserves_the_contrast_edge_and_latest_base_together() {
        let mut q = Queue::new(42, 1, 7).unwrap();
        q.handle(42, &req(Operation::PeekTheme, 1, 0)).unwrap();
        q.push_theme(Theme::Contrast, "en", None).unwrap();
        q.push_theme(Theme::Dark, "en", Some(Theme::Contrast))
            .unwrap();
        for _ in 2..CAPACITY {
            q.push(Event::PointerLeave).unwrap();
        }
        q.push_theme(Theme::Light, "en", Some(Theme::Dark)).unwrap();
        for (id, expected) in [(2, [3, 3, 0]), (4, [5, 1, 0]), (6, [5, 0, 1])] {
            let offer = q.handle(42, &req(Operation::PeekTheme, id, 0)).unwrap();
            assert_eq!(&offer[40..43], &expected);
            q.handle(42, &req(Operation::Ack, id + 1, word(&offer, 48)))
                .unwrap();
        }
        assert!(!q.has_pending());
    }
    #[test]
    fn a_language_reaches_only_theme_peeks_and_survives_a_cancel() {
        for op in [Operation::Peek, Operation::PeekTheme] {
            let themed = op == Operation::PeekTheme;
            let mut q = Queue::new(42, 1, 7).unwrap();
            q.push_theme(Theme::Contrast, "en", None).unwrap();
            let first = q.handle(42, &req(op, 1, 0)).unwrap();
            let sent = |tag: &[u8; 2]| if themed { *tag } else { [0; 2] };
            assert_eq!(first[43..45], sent(b"en"));
            q.handle(42, &req(Operation::Ack, 2, word(&first, 48)))
                .unwrap();
            q.push_theme(Theme::Contrast, "nl", Some(Theme::Contrast))
                .unwrap();
            assert_eq!(q.has_pending(), themed);
            // Input that is dropped does not take the language with it.
            q.cancel(CancelReason::FocusLost).unwrap();
            let cancel = q.handle(42, &req(op, 3, 0)).unwrap();
            assert_eq!((cancel[40], &cancel[43..45]), (3, &[0; 2][..]));
            q.handle(42, &req(Operation::Ack, 4, word(&cancel, 48)))
                .unwrap();
            let next = q.handle(42, &req(op, 5, 0)).unwrap();
            assert_eq!(word(&next, 24), u64::from(!themed));
            assert_eq!(next[43..45], sent(b"nl"));
        }
    }
    #[test]
    fn actual_sender_scope_and_epoch_precede_state_changes() {
        let mut q = Queue::new(42, 1, 7).unwrap();
        let p = req(Operation::Peek, 1, 0);
        assert_eq!(q.handle(43, &p), Err(Error::Access));
        let mut bad = p;
        bad[16] = 8;
        assert_eq!(q.handle(42, &bad), Err(Error::WrongEpoch));
        assert_eq!(word(&q.handle(42, &p).unwrap(), 24), 1);
        assert_eq!(
            word(&q.handle(42, &p).unwrap(), 24),
            Error::StaleRequest as u64
        );
    }
    #[test]
    fn cancellation_supersedes_old_offer_without_consuming_new_event() {
        let mut q = Queue::new(42, 1, 7).unwrap();
        q.push(Event::Cancel(CancelReason::Resync)).unwrap();
        let offer = q.handle(42, &req(Operation::Peek, 1, 0)).unwrap();
        let old = word(&offer, 48);
        q.cancel(CancelReason::FocusLost).unwrap();
        assert_eq!(
            word(&q.handle(42, &req(Operation::Ack, 2, old)).unwrap(), 24),
            Error::StaleAck as u64
        );
        let new = q.handle(42, &req(Operation::Peek, 3, 0)).unwrap();
        assert!(word(&new, 48) > old);
        assert_eq!(new[41], 1);
        assert_eq!(
            word(
                &q.handle(42, &req(Operation::Ack, 4, word(&new, 48)))
                    .unwrap(),
                24
            ),
            0
        );
        assert_eq!(
            word(&q.handle(42, &req(Operation::Peek, 5, 0)).unwrap(), 24),
            1
        );
    }
    #[test]
    fn overflow_cancels_instead_of_delivering_partial_input() {
        let mut q = Queue::new(42, 1, 7).unwrap();
        for _ in 0..=CAPACITY {
            q.push(Event::Cancel(CancelReason::Resync)).unwrap();
        }
        let p = q.handle(42, &req(Operation::Peek, 1, 0)).unwrap();
        assert_eq!(p[41], 3);
        assert_eq!(q.length, 1);
        assert_eq!(
            word(&q.handle(42, &req(Operation::Focus, 2, 0)).unwrap(), 24),
            Error::WrongRole as u64
        );
    }
    #[test]
    fn a_line_typed_while_an_app_is_busy_arrives_whole() {
        let key = |action| {
            Event::Key(ui_core::KeyboardEvent {
                key: ui_core::PhysicalKey::A,
                action,
                modifiers: ui_core::KeyboardModifiers::default(),
            })
        };
        let typed: std::vec::Vec<_> = (0..32)
            .flat_map(|_| {
                [
                    key(ui_core::KeyAction::Press),
                    key(ui_core::KeyAction::Release),
                ]
            })
            .collect();
        let mut q = Queue::new(42, 1, 7).unwrap();
        for &event in &typed {
            q.push(event).unwrap();
        }
        assert_eq!(events(&q), typed);
    }
    #[test]
    fn a_held_key_and_a_moving_pointer_do_not_pile_up() {
        let key = |action| {
            Event::Key(ui_core::KeyboardEvent {
                key: ui_core::PhysicalKey::Backspace,
                action,
                modifiers: ui_core::KeyboardModifiers::default(),
            })
        };
        let (press, repeat) = (
            key(ui_core::KeyAction::Press),
            key(ui_core::KeyAction::Repeat),
        );
        let mouse = |bits, changed, x| Event::Mouse {
            input: ui_core::MouseEvent {
                dx: 1,
                dy: 0,
                buttons: ui_core::MouseButtons::checked(bits).unwrap(),
                changed: ui_core::MouseButtons::checked(changed).unwrap(),
                x_overflow: false,
                y_overflow: false,
            },
            x,
            y: 5,
        };
        let mut q = Queue::new(42, 1, 7).unwrap();
        q.push(press).unwrap();
        for _ in 0..200 {
            q.push(repeat).unwrap();
        }
        assert_eq!(events(&q), [press, repeat]);
        // The app has seen the repeat: the next one is new.
        for request in [1, 3] {
            let offer = q.handle(42, &req(Operation::Peek, request, 0)).unwrap();
            if request == 1 {
                q.handle(42, &req(Operation::Ack, 2, word(&offer, 48)))
                    .unwrap();
            }
        }
        q.push(repeat).unwrap();
        assert_eq!(events(&q), [repeat, repeat]);

        let mut q = Queue::new(42, 1, 7).unwrap();
        for x in 0..200 {
            q.push(mouse(0, 0, x)).unwrap();
        }
        // A press and a release keep their own place; the moves between them become one.
        for event in [
            mouse(1, 1, 200),
            mouse(1, 0, 201),
            mouse(1, 0, 202),
            mouse(0, 1, 203),
        ] {
            q.push(event).unwrap();
        }
        let places: std::vec::Vec<_> = events(&q)
            .iter()
            .map(|event| match event {
                Event::Mouse { x, .. } => *x,
                _ => panic!("only the pointer"),
            })
            .collect();
        assert_eq!(places, [199, 200, 202, 203]);
    }
    fn events(q: &Queue) -> std::vec::Vec<Event> {
        (0..q.length)
            .map(|n| q.items[(q.head + n) % CAPACITY].unwrap().event)
            .collect()
    }
    #[test]
    fn cancellation_keeps_an_unacknowledged_appearance() {
        let on = Event::Appearance {
            high_contrast: true,
        };
        let off = Event::Appearance {
            high_contrast: false,
        };
        let cancel = Event::Cancel(CancelReason::FocusLost);
        // The last two distinct values remain: an app holding system on with a
        // local off must see off then on, which replaces the override.
        let mut q = Queue::new(42, 1, 7).unwrap();
        for event in [off, on, Event::PointerLeave] {
            q.push(event).unwrap();
        }
        q.cancel(CancelReason::FocusLost).unwrap();
        assert_eq!(events(&q), [cancel, off, on]);
        // Identical repeats collapse to one, which keeps a local override.
        let mut q = Queue::new(42, 1, 7).unwrap();
        for event in [on, off, on, on] {
            q.push(event).unwrap();
        }
        q.cancel(CancelReason::FocusLost).unwrap();
        assert_eq!(events(&q), [cancel, off, on]);
        let mut q = Queue::new(42, 1, 7).unwrap();
        q.push(on).unwrap();
        q.push(on).unwrap();
        q.cancel(CancelReason::FocusLost).unwrap();
        assert_eq!(events(&q), [cancel, on]);
        // An acknowledged appearance is not delivered again.
        let mut q = Queue::new(42, 1, 7).unwrap();
        q.push(on).unwrap();
        let offer = q.handle(42, &req(Operation::Peek, 1, 0)).unwrap();
        assert_eq!((offer[40], offer[41]), (5, 1));
        q.handle(42, &req(Operation::Ack, 2, word(&offer, 48)))
            .unwrap();
        q.cancel(CancelReason::FocusLost).unwrap();
        assert_eq!(q.length, 1);
    }
    #[test]
    fn overflow_collapses_queued_and_arriving_appearances_alike() {
        let on = Event::Appearance {
            high_contrast: true,
        };
        let off = Event::Appearance {
            high_contrast: false,
        };
        let full = Event::Cancel(CancelReason::QueueFull);
        for (queued, arriving, expected) in [
            (&[][..], on, &[full, on][..]),
            (&[Event::PointerLeave][..], Event::PointerLeave, &[full][..]),
            (&[off][..], on, &[full, off, on][..]),
            (&[on][..], on, &[full, on][..]),
            (&[on, off][..], on, &[full, off, on][..]),
            (&[off][..], Event::PointerLeave, &[full, off][..]),
        ] {
            let mut q = Queue::new(42, 1, 7).unwrap();
            for &event in queued {
                q.push(event).unwrap();
            }
            while q.length < CAPACITY {
                q.push(Event::PointerLeave).unwrap();
            }
            q.push(arriving).unwrap();
            assert_eq!(events(&q), expected, "{queued:?} then {arriving:?}");
        }
    }
    #[test]
    fn delayed_reply_refresh_never_delivers_superseded_offer() {
        let mut q = Queue::new(42, 1, 7).unwrap();
        q.push(Event::Cancel(CancelReason::Resync)).unwrap();
        let old = q.handle(42, &req(Operation::Peek, 1, 0)).unwrap();
        q.cancel(CancelReason::FocusLost).unwrap();
        let fresh = q.refresh_for_window(&old, false).unwrap();
        assert!(word(&fresh, 48) > word(&old, 48));
        assert_eq!(fresh[41], 1);
        let ack = q
            .handle(42, &req(Operation::Ack, 2, word(&fresh, 48)))
            .unwrap();
        assert_eq!(q.refresh_for_window(&ack, false).unwrap(), ack);
        let empty = q.handle(42, &req(Operation::Peek, 3, 0)).unwrap();
        q.push(Event::Key(ui_core::KeyboardEvent {
            key: ui_core::PhysicalKey::A,
            action: ui_core::KeyAction::Press,
            modifiers: ui_core::KeyboardModifiers::default(),
        }))
        .unwrap();
        let key = q.refresh_for_window(&empty, false).unwrap();
        assert_eq!(key[40], 1);
        assert!(word(&key, 56) > word(&fresh, 56));
    }

    #[test]
    fn a_short_loss_of_the_focus_reaches_the_app() {
        for peek in [Operation::PeekLookFocus, Operation::PeekText] {
            let mut q = Queue::new(42, 1, 7).unwrap();
            let ask = |q: &mut Queue, id| {
                let empty = q.handle(42, &req(peek, id, 0)).unwrap();
                q.refresh_for_window(&empty, true).unwrap()
            };
            let reply = ask(&mut q, 1);
            assert_eq!(reply[40], 1);
            q.sent(&reply);
            // It sleeps with the focus that it has, and a short loss wakes it.
            assert!(q.sleep(42, &req(Operation::Wait, 2, 1)));
            assert!(!q.must_wake(true));
            q.lose_focus();
            assert!(q.must_wake(true));
            q.woken();
            // A reply that did not go away tells nothing, and neither does an error or an event.
            assert_eq!(ask(&mut q, 3)[40], 0);
            let error = q.handle(42, &req(peek, 3, 0)).unwrap();
            assert_eq!(word(&error, 24), Error::StaleRequest as u64);
            q.sent(&error);
            q.push(Event::PointerLeave).unwrap();
            let event = ask(&mut q, 4);
            q.sent(&event);
            q.handle(42, &req(Operation::Ack, 5, word(&event, 48)))
                .unwrap();
            let reply = ask(&mut q, 6);
            assert_eq!(reply[40], 0);
            q.sent(&reply);
            assert_eq!(ask(&mut q, 7)[40], 1);
        }
    }

    #[test]
    fn a_sleeping_app_is_woken_once_by_input_or_another_focus() {
        let peek = Operation::PeekLookFocus;
        let mut q = Queue::new(42, 1, 7).unwrap();
        q.handle(42, &req(peek, 1, 0)).unwrap();
        // Another app, an old request and an old epoch put nobody to sleep.
        assert!(!q.sleep(41, &req(Operation::Wait, 2, 0)));
        assert!(!q.sleep(42, &req(Operation::Wait, 1, 0)));
        assert!(!q.sleep(42, &req(peek, 2, 0)));
        assert!(!q.must_wake(true));

        assert!(q.sleep(42, &req(Operation::Wait, 2, 0)));
        assert!(!q.must_wake(false));
        assert!(q.must_wake(true));
        q.push(Event::PointerLeave).unwrap();
        assert!(q.must_wake(false));
        q.woken();
        assert!(!q.must_wake(true));

        // Input that came before the app went to sleep wakes it too.
        assert!(q.sleep(42, &req(Operation::Wait, 3, wire::ANY_FOCUS)));
        assert!(q.must_wake(true));
        // Every other request ends the sleep, and so do another size and the end of the app.
        q.handle(42, &req(peek, 4, 0)).unwrap();
        assert!(!q.must_wake(true));
        assert!(q.sleep(42, &req(Operation::Wait, 5, 0)));
        q.renew();
        assert!(!q.must_wake(true));
        let epoch = 7 + nieuw_os_surface_protocol::RESIZE_EPOCH;
        let mut later = req(Operation::Wait, 1, 0);
        assert!(!q.sleep(42, &later));
        later[16..24].copy_from_slice(&epoch.to_le_bytes());
        assert!(q.sleep(42, &later));
        q.retire();
        assert!(!q.must_wake(true));
        assert!(!q.sleep(42, &later));
    }

    #[test]
    fn only_an_app_that_asks_for_text_gets_it_and_nothing_stays_behind() {
        let key = ui_core::KeyboardEvent {
            key: PhysicalKey::E,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers::default(),
        };
        let text = [0xc3, 0xaa, 0, 0, 0, 0];
        for op in [
            Operation::Peek,
            Operation::PeekTheme,
            Operation::PeekLook,
            Operation::PeekLookFocus,
            Operation::PeekText,
        ] {
            let mut q = Queue::new(42, 1, 7).unwrap();
            q.push_key(key, text).unwrap();
            let offer = q.handle(42, &req(op, 1, 0)).unwrap();
            let sent = if op == Operation::PeekText {
                text
            } else {
                [0; 6]
            };
            assert_eq!(offer[wire::TEXT][..6], sent);
            assert!(offer[70..].iter().all(|byte| *byte == 0));
        }
        let mut q = Queue::new(42, 1, 7).unwrap();
        q.push_tap(PhysicalKey::A, KeyboardModifiers::default());
        q.push_key(key, text).unwrap();
        assert_eq!(q.items[0].unwrap().extra[0], b'a');
        assert_eq!(q.items[1].unwrap().extra[0], 0, "a release types nothing");
        q.cancel(CancelReason::Resync).unwrap();
        assert!(q.items.iter().flatten().all(|item| item.extra == [0; 8]));
        let empty = q.handle(42, &req(Operation::PeekText, 1, 0)).unwrap();
        assert_eq!(empty[40], 3);

        // A reply that could not go yet has no text after a lock.
        let mut q = Queue::new(42, 1, 7).unwrap();
        q.push_key(key, text).unwrap();
        let late = q.handle(42, &req(Operation::PeekText, 1, 0)).unwrap();
        q.cancel(CancelReason::Resync).unwrap();
        let late = q.refresh_for_window(&late, true).unwrap();
        assert_eq!(late[40], 3);
        assert!(late[64..].iter().all(|byte| *byte == 0));
    }
}
