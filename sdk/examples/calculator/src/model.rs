//! Local calculator state. Only authenticated INP1 events reach this model in
//! the native adapter. No input envelope, PID or grant can be forged here.
use crate::decimal::{self, MAX_INPUT};
use crate::exact::{self, Answer};
use crate::render::{Layout, Rect, Viewport};
use nieuw_os_graphics::{text::labels::UI, Scale};
use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};

/// The word of key 9 depends on the language: `UI.delete()`.
pub const LABELS: [&str; 20] = [
    "7", "8", "9", "/", "C", "4", "5", "6", "*", "", "1", "2", "3", "-", "(", "0", ",", "=", "+",
    ")",
];
pub const RECENT_CAPACITY: usize = 8;
pub const UNDO_CAPACITY: usize = 32;
pub const MEMORY_CAPACITY: usize = 8;
pub(crate) const HISTORY_BUTTON: usize = LABELS.len();
pub(crate) const MEMORY_BUTTON: usize = HISTORY_BUTTON + 1;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Insert(u8),
    Evaluate,
    Reset,
    Cancel,
    Backspace,
    Delete,
    RecallOlder,
    RecallNewer,
    Undo,
    Redo,
    Left(bool),
    Right(bool),
    Home(bool),
    End(bool),
    SelectAll,
    SelectResult,
    Tab(bool),
    Activate,
    /// Keep the value of the expression as a new value in memory.
    MemoryStore,
    /// Add the expression to, or subtract it from, the newest value in memory.
    MemoryAdd,
    MemorySubtract,
    MemoryClear,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    None,
    Arithmetic(decimal::Error),
    TooLong,
    InputLost,
    ClipboardCopied,
    ClipboardEmpty,
    ClipboardSelection,
    ClipboardTooLong,
    ClipboardUnavailable,
    ClipboardUnsupported,
    MemoryFull,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteError {
    Empty,
    TooLong,
    Unsupported,
    Inactive,
}
impl decimal::Error {
    pub fn label(self) -> &'static str {
        use decimal::Kind;
        match self.kind {
            Kind::Empty => UI.calc_empty(),
            Kind::Syntax => UI.calc_syntax(),
            Kind::DivideByZero => UI.calc_zero(),
            Kind::Range => UI.calc_range(),
            Kind::TooLong => UI.calc_too_long(),
            Kind::Nesting => UI.calc_nesting(),
            Kind::Unsupported => UI.calc_invalid(),
        }
    }
}

impl Notice {
    pub fn label(self) -> &'static str {
        use decimal::Kind;
        match self {
            Self::None => "",
            Self::TooLong => UI.calc_limit(),
            Self::InputLost => UI.calc_lost(),
            Self::ClipboardCopied => UI.clipboard_copied(),
            Self::ClipboardEmpty => UI.clipboard_empty(),
            Self::ClipboardSelection => UI.clipboard_selection(),
            Self::ClipboardTooLong => UI.clipboard_too_long(),
            Self::ClipboardUnavailable => UI.clipboard_unavailable(),
            Self::ClipboardUnsupported => UI.calc_paste(),
            Self::MemoryFull => UI.calculator_memory_full(),
            Self::Arithmetic(error) => match error.kind {
                Kind::Range => UI.calc_digits(),
                Kind::Nesting => UI.calc_depth(),
                Kind::Unsupported => UI.calc_character(),
                Kind::TooLong => UI.calc_limit(),
                _ => error.label(),
            },
        }
    }
}
#[derive(Clone, Debug)]
pub struct Model {
    light: bool,
    high_contrast: bool,
    /// Last system high-contrast value from the compositor, if any.
    system_contrast: Option<bool>,
    bytes: [u8; MAX_INPUT],
    length: usize,
    caret: usize,
    anchor: usize,
    answer: Option<Answer>,
    result_bytes: [u8; 32],
    result_length: usize,
    result_selected: bool,
    current: bool,
    notice: Notice,
    focus: usize,
    active: bool,
    input_active: bool,
    hover: Option<usize>,
    pressed: Option<usize>,
    generation: u64,
    evaluations: u64,
    failures: u64,
    exhausted: bool,
    selecting: bool,
    formula_repeats: [u8; 32],
    recent: Recent,
    history_focus: Option<usize>,
    panel_visible: bool,
    clearing_history: bool,
    /// The open panel shows Memory instead of History.
    memory_open: bool,
    /// Oldest first; only the first `memory_length` count. Never written to disk.
    memory: [Option<Answer>; MEMORY_CAPACITY],
    memory_length: usize,
    history: History,
    paint: PaintState,
    damage: Damage,
}

#[derive(Clone, Debug)]
struct PaintState {
    bytes: [u8; MAX_INPUT],
    length: usize,
    caret: usize,
    anchor: usize,
    answer: Option<Answer>,
    result_selected: bool,
    current: bool,
    notice: Notice,
    focus: usize,
    active: bool,
    hover: Option<usize>,
    pressed: Option<usize>,
    status: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Formula {
    bytes: [u8; MAX_INPUT],
    length: usize,
}
#[derive(Clone, Copy, Debug)]
struct RecallDraft {
    formula: Formula,
    caret: usize,
    anchor: usize,
}
#[derive(Clone, Debug)]
struct Recent {
    entries: [Option<(Formula, Answer)>; RECENT_CAPACITY],
    length: usize,
    browsing: Option<usize>,
    draft: Option<RecallDraft>,
}
impl Recent {
    const fn new() -> Self {
        Self {
            entries: [None; RECENT_CAPACITY],
            length: 0,
            browsing: None,
            draft: None,
        }
    }
    fn leave(&mut self) {
        self.browsing = None;
        self.draft = None;
    }
    fn record(&mut self, formula: Formula, answer: Answer) {
        self.leave();
        let entry = Some((formula, answer));
        if self.length != 0 && self.entries[self.length - 1] == entry {
            return;
        }
        if self.length == RECENT_CAPACITY {
            self.entries.copy_within(1..RECENT_CAPACITY, 0);
            self.length -= 1;
        }
        self.entries[self.length] = entry;
        self.length += 1;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EditState {
    bytes: [u8; MAX_INPUT],
    length: usize,
    caret: usize,
    anchor: usize,
}
impl EditState {
    const EMPTY: Self = Self {
        bytes: [0; MAX_INPUT],
        length: 0,
        caret: 0,
        anchor: 0,
    };
}
// Keep the window stack bounded: one formula or three exact answers fit a
// slot. A memory change always moves or leaves the history as a whole.
const PER_SLOT: usize = 3;
const MEMORY_SLOTS: usize = MEMORY_CAPACITY.div_ceil(PER_SLOT);
#[derive(Clone, Copy, Debug)]
enum Edit {
    Formula(EditState),
    Memory([Option<Answer>; PER_SLOT]),
}
impl Edit {
    fn slots(&self) -> usize {
        match self {
            Self::Formula(_) => 1,
            Self::Memory(_) => MEMORY_SLOTS,
        }
    }
}

#[derive(Clone, Debug)]
struct History {
    entries: [Edit; UNDO_CAPACITY],
    length: usize,
    cursor: usize,
}
impl History {
    const fn new() -> Self {
        Self {
            entries: [Edit::Formula(EditState::EMPTY); UNDO_CAPACITY],
            length: 0,
            cursor: 0,
        }
    }
    fn reserve(&mut self, slots: usize) -> &mut [Edit] {
        while self.cursor + slots > UNDO_CAPACITY {
            let oldest = self.entries[0].slots();
            self.entries.copy_within(oldest..self.cursor, 0);
            self.cursor -= oldest;
        }
        let start = self.cursor;
        self.cursor += slots;
        self.length = self.cursor;
        self.entries[self.cursor..].fill(Edit::Formula(EditState::EMPTY));
        &mut self.entries[start..self.cursor]
    }
    fn record_memory(&mut self, memory: &[Option<Answer>; MEMORY_CAPACITY]) {
        for (entry, chunk) in self
            .reserve(MEMORY_SLOTS)
            .iter_mut()
            .zip(memory.chunks(PER_SLOT))
        {
            let mut values = [None; PER_SLOT];
            values[..chunk.len()].copy_from_slice(chunk);
            *entry = Edit::Memory(values);
        }
    }
    fn step(&mut self, redo: bool, memory_only: bool) -> Option<&mut [Edit]> {
        let index = if redo {
            self.cursor
        } else {
            self.cursor.checked_sub(1)?
        };
        let entry = self.entries[..self.length].get(index)?;
        if memory_only && matches!(entry, Edit::Formula(_)) {
            return None;
        }
        let slots = entry.slots();
        let start = if redo { index } else { self.cursor - slots };
        self.cursor = if redo { start + slots } else { start };
        Some(&mut self.entries[start..start + slots])
    }
}

#[derive(Clone, Debug)]
struct Damage {
    full: bool,
    history: bool,
    expression_full: bool,
    span: core::ops::Range<usize>,
    caret_min: usize,
    caret_max: usize,
    result: bool,
    status: bool,
    buttons: u32,
}
impl Damage {
    const fn new(full: bool, caret: usize) -> Self {
        Self {
            full,
            history: false,
            expression_full: false,
            span: 0..0,
            caret_min: caret,
            caret_max: caret,
            result: false,
            status: false,
            buttons: 0,
        }
    }
    fn include(&mut self, start: usize, end: usize) {
        if self.span.is_empty() {
            self.span = start..end;
        } else {
            self.span.start = self.span.start.min(start);
            self.span.end = self.span.end.max(end);
        }
    }
}

/// Physical-pixel bounds; querying damage never acknowledges presentation.
#[derive(Clone, Debug)]
pub struct PaintDamage {
    rects: [Rect; 24],
    length: usize,
}
impl PaintDamage {
    pub fn intersects(&self, x: u32, y: u32, width: u32, height: u32) -> bool {
        width != 0
            && height != 0
            && self.rects[..self.length].iter().any(|r| {
                u64::from(x) < u64::from(r.x) + u64::from(r.width)
                    && u64::from(r.x) < u64::from(x) + u64::from(width)
                    && u64::from(y) < u64::from(r.y) + u64::from(r.height)
                    && u64::from(r.y) < u64::from(y) + u64::from(height)
            })
    }
    fn push(&mut self, rect: Rect, scale: Scale) {
        if rect.width != 0 && rect.height != 0 {
            self.rects[self.length] = Rect {
                x: rect.x * scale,
                y: rect.y * scale,
                width: scale.span(rect.x, rect.width),
                height: scale.span(rect.y, rect.height),
            };
            self.length += 1;
        }
    }
}
impl Default for Model {
    fn default() -> Self {
        Self::new()
    }
}
impl Model {
    pub const fn new() -> Self {
        Self::with_focus(true)
    }
    pub(crate) const fn with_focus(active: bool) -> Self {
        Self {
            light: false,
            high_contrast: false,
            system_contrast: None,
            bytes: [0; MAX_INPUT],
            length: 0,
            caret: 0,
            anchor: 0,
            answer: None,
            result_bytes: [0; 32],
            result_length: 0,
            result_selected: false,
            current: false,
            notice: Notice::None,
            focus: 0,
            active,
            input_active: active,
            hover: None,
            pressed: None,
            generation: 1,
            evaluations: 0,
            failures: 0,
            exhausted: false,
            selecting: false,
            formula_repeats: [0; 32],
            recent: Recent::new(),
            history_focus: None,
            panel_visible: true,
            clearing_history: false,
            memory_open: false,
            memory: [None; MEMORY_CAPACITY],
            memory_length: 0,
            history: History::new(),
            paint: PaintState {
                bytes: [0; MAX_INPUT],
                length: 0,
                caret: 0,
                anchor: 0,
                answer: None,
                result_selected: false,
                current: false,
                notice: Notice::None,
                focus: 0,
                active,
                hover: None,
                pressed: None,
                status: "",
            },
            damage: Damage::new(true, 0),
        }
    }
    pub fn expression(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.length]).expect("calculator input is ASCII")
    }
    pub const fn caret(&self) -> usize {
        self.caret
    }
    pub fn selection(&self) -> core::ops::Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }
    /// App-local selection only; input authority is checked by the broker.
    /// An old answer or the whole expression is never a selection fallback.
    pub fn clipboard_selection(&self) -> &str {
        if self.history_focus.is_some() {
            return "";
        }
        if self.input_active && self.result_selected && self.current && self.answer.is_some() {
            core::str::from_utf8(&self.result_bytes[..self.result_length])
                .expect("formatted calculator result is ASCII")
        } else {
            self.editable_selection()
        }
    }
    fn clipboard_editable(&self) -> bool {
        !self.exhausted
            && self.input_active
            && self.focus == 0
            && !self.result_selected
            && self.history_focus.is_none()
    }
    pub(crate) fn editable_selection(&self) -> &str {
        if self.clipboard_editable() {
            &self.expression()[self.selection()]
        } else {
            ""
        }
    }
    pub fn clipboard_notice(&mut self, notice: Notice) {
        if !self.exhausted {
            self.notice = notice;
            self.changed();
        }
    }
    /// Validate every byte and the final size before erasing a selection.
    /// This edits text only; pasted operators never trigger evaluation.
    pub fn paste_clipboard(&mut self, value: &str) -> Result<(), PasteError> {
        let error = if !self.clipboard_editable() {
            Some((PasteError::Inactive, Notice::ClipboardUnavailable))
        } else if value.is_empty() {
            Some((PasteError::Empty, Notice::ClipboardEmpty))
        } else if value.len() > MAX_INPUT
            || self.length - self.selection().len() > MAX_INPUT - value.len()
        {
            Some((PasteError::TooLong, Notice::TooLong))
        } else if !value.bytes().all(|byte| {
            matches!(
                byte,
                b'0'..=b'9' | b'+' | b'-' | b'*' | b'/' | b'(' | b')' | b'.' | b',' | b' '
            )
        }) {
            Some((PasteError::Unsupported, Notice::ClipboardUnsupported))
        } else {
            None
        };
        if let Some((error, notice)) = error {
            self.clipboard_notice(notice);
            return Err(error);
        }
        self.replace(self.selection(), value);
        Ok(())
    }

    fn replace(&mut self, range: core::ops::Range<usize>, value: &str) {
        let before = self.edit_state();
        self.erase(range);
        self.bytes
            .copy_within(self.caret..self.length, self.caret + value.len());
        self.bytes[self.caret..self.caret + value.len()].copy_from_slice(value.as_bytes());
        self.length += value.len();
        self.caret += value.len();
        self.anchor = self.caret;
        self.selecting = false;
        self.edited(before);
    }
    pub const fn answer(&self) -> Option<Answer> {
        self.answer
    }
    pub const fn current(&self) -> bool {
        self.current
    }
    pub const fn result_selected(&self) -> bool {
        self.result_selected
    }
    pub const fn notice(&self) -> Notice {
        self.notice
    }
    pub const fn focus(&self) -> usize {
        self.focus
    }
    pub const fn active(&self) -> bool {
        self.active
    }
    pub const fn hover(&self) -> Option<usize> {
        self.hover
    }
    pub const fn pressed(&self) -> Option<usize> {
        self.pressed
    }
    pub const fn generation(&self) -> u64 {
        self.generation
    }
    pub const fn evaluations(&self) -> u64 {
        self.evaluations
    }
    pub const fn failures(&self) -> u64 {
        self.failures
    }
    pub const fn exhausted(&self) -> bool {
        self.exhausted
    }
    pub const fn high_contrast(&self) -> bool {
        self.high_contrast
    }
    pub(crate) const fn light(&self) -> bool {
        self.light
    }
    pub fn set_high_contrast(&mut self, enabled: bool) {
        self.set_theme(enabled, self.light);
    }
    fn set_theme(&mut self, high_contrast: bool, light: bool) {
        if !self.exhausted && (self.high_contrast != high_contrast || self.light != light) {
            self.high_contrast = high_contrast;
            self.light = light;
            self.force_full_repaint();
        }
    }
    /// The compositor's system high-contrast setting. Ctrl+Alt+H toggles
    /// only this window until the system value changes: a repeated identical
    /// value keeps the local choice, a different value replaces it.
    pub fn system_appearance(&mut self, high_contrast: bool) {
        self.system_theme(high_contrast, self.light);
    }
    /// Keep the base theme beneath high contrast. Changing only that base
    /// must not override a local Ctrl+Alt+H choice.
    pub fn system_theme(&mut self, high_contrast: bool, light: bool) {
        if self.exhausted {
            return;
        }
        let effective = if self.system_contrast.replace(high_contrast) == Some(high_contrast) {
            self.high_contrast
        } else {
            high_contrast
        };
        self.set_theme(effective, light);
    }
    pub const fn recent_count(&self) -> usize {
        self.recent.length
    }
    pub(crate) fn calculation(&self, row: usize) -> Option<(&str, Answer)> {
        let (formula, answer) = self.recent.entries[..self.recent_count()]
            .iter()
            .rev()
            .nth(row)?
            .as_ref()?;
        Some((
            core::str::from_utf8(&formula.bytes[..formula.length]).ok()?,
            *answer,
        ))
    }
    pub const fn history_focus(&self) -> Option<usize> {
        self.history_focus
    }
    pub const fn clearing_history(&self) -> bool {
        self.clearing_history
    }
    pub const fn memory_open(&self) -> bool {
        self.memory_open
    }
    pub const fn memory_count(&self) -> usize {
        self.memory_length
    }
    /// The newest value first.
    pub fn memory_value(&self, row: usize) -> Option<Answer> {
        self.memory[..self.memory_length]
            .iter()
            .rev()
            .nth(row)
            .copied()?
    }
    /// Rows of the open panel: values first, then its buttons.
    pub(crate) fn panel_rows(&self) -> usize {
        if self.memory_open {
            self.memory_length
        } else {
            self.recent_count()
        }
    }
    // Newest result first, then Clear history (if nonempty), then Close.
    // Memory: newest value first, Store, M+, M-, MC (if nonempty), Close.
    pub(crate) fn history_actions(&self) -> usize {
        if self.clearing_history {
            return 2;
        }
        if self.memory_open {
            return self.memory_length + 3 + usize::from(self.memory_length != 0) + 1;
        }
        self.recent_count() + usize::from(self.recent_count() != 0) + 1
    }
    pub const fn recalling(&self) -> bool {
        self.recent.browsing.is_some()
    }
    pub const fn can_undo(&self) -> bool {
        self.history.cursor != 0
    }
    pub const fn can_redo(&self) -> bool {
        self.history.cursor < self.history.length
    }
    /// The single status line: notices first, then the most relevant hint.
    pub fn status(&self) -> &'static str {
        if self.notice != Notice::None {
            self.notice.label()
        } else if self.result_selected {
            UI.copy_hint()
        } else if self.answer.is_some_and(|answer| answer.rounded) && self.current {
            UI.rounded()
        } else if self.current {
            UI.select_hint()
        } else if self.recalling() && self.focus == 0 {
            UI.next()
        } else if self.recent_count() != 0 && self.length == 0 {
            UI.previous()
        } else {
            match (self.can_undo(), self.can_redo()) {
                (true, true) => UI.undo_redo(),
                (true, false) => UI.undo(),
                (false, true) => UI.redo(),
                (false, false) => "",
            }
        }
    }
    pub fn paint_damage(&self, viewport: Viewport) -> PaintDamage {
        let mut out = PaintDamage {
            rects: [Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            }; 24],
            length: 0,
        };
        let layout = Layout::new(viewport);
        if self.damage.full || (self.damage.history && self.panel_visible && layout.split(self)) {
            out.push(
                Rect {
                    x: 0,
                    y: 0,
                    width: viewport.width(),
                    height: viewport.height(),
                },
                Scale::from(1),
            );
            return out;
        }
        let scale = viewport.text_scale();
        // Proportional glyphs and intermediate scrolls share the whole field.
        if self.damage.expression_full
            || self.damage.caret_min != self.damage.caret_max
            || self.damage.span.start < self.damage.span.end
        {
            out.push(layout.expression, scale);
        }
        for (dirty, bounds) in [
            (self.damage.result, layout.result_bounds(scale)),
            (self.damage.status, layout.status_bounds(scale)),
            (self.damage.history, layout.history),
        ] {
            if dirty {
                out.push(bounds, scale);
            }
        }
        for index in 0..20 {
            if self.damage.buttons & (1 << index) != 0 {
                let rect = if self.history_focus.is_some() {
                    layout.history_action(self, index)
                } else {
                    layout.button(index)
                };
                out.push(rect, scale);
            }
        }
        out
    }
    /// Only the adapter's complete, acknowledged current frame can clear damage.
    pub fn presented(&mut self, generation: u64) -> bool {
        if self.exhausted || generation != self.generation {
            return false;
        }
        self.damage = Damage::new(false, self.caret);
        true
    }
    pub fn force_full_repaint(&mut self) {
        self.damage.full = true;
        self.changed();
    }
    fn changed(&mut self) {
        let old = &self.paint;
        // Only the focused column owns the shared button damage bits.
        let focus = self.history_focus.map_or(self.focus, |index| index + 1);
        self.damage.history |= [HISTORY_BUTTON, MEMORY_BUTTON].into_iter().any(|button| {
            (old.focus == button + 1 && old.active) != (focus == button + 1 && self.active)
                || (old.hover == Some(button)) != (self.hover == Some(button))
                || (old.pressed == Some(button)) != (self.pressed == Some(button))
        });
        let length = old.length.max(self.length);
        let first = (0..length).find(|&i| old.bytes[i] != self.bytes[i]);
        if let Some(first) = first {
            let last = (first..length)
                .rfind(|&i| old.bytes[i] != self.bytes[i])
                .unwrap();
            self.damage.include(first, last + 1);
        }
        if old.caret != self.caret || old.anchor != self.anchor {
            self.damage.include(old.caret, old.caret + 1);
            self.damage.include(self.caret, self.caret + 1);
            if old.anchor != old.caret || self.anchor != self.caret {
                self.damage.include(
                    old.anchor.min(old.caret).min(self.anchor.min(self.caret)),
                    old.anchor.max(old.caret).max(self.anchor.max(self.caret)),
                );
            }
        }
        self.damage.caret_min = self.damage.caret_min.min(self.caret);
        self.damage.caret_max = self.damage.caret_max.max(self.caret);
        if (old.focus == 0 && old.active) != (focus == 0 && self.active)
            || old.result_selected != self.result_selected
        {
            self.damage.expression_full = true;
        }
        self.damage.result |= old.answer != self.answer
            || old.current != self.current
            || old.result_selected != self.result_selected;
        // Every hint (selection, recall, undo, rounding) is derived from status().
        self.damage.status |= old.notice != self.notice || old.status != self.status();
        for index in 0..20 {
            if (old.focus == index + 1 && old.active) != (focus == index + 1 && self.active)
                || (old.hover == Some(index)) != (self.hover == Some(index))
                || (old.pressed == Some(index)) != (self.pressed == Some(index))
            {
                self.damage.buttons |= 1 << index;
            }
        }
        self.paint = PaintState {
            bytes: self.bytes,
            length: self.length,
            caret: self.caret,
            anchor: self.anchor,
            answer: self.answer,
            result_selected: self.result_selected,
            current: self.current,
            notice: self.notice,
            focus,
            active: self.active,
            hover: self.hover,
            pressed: self.pressed,
            status: self.status(),
        };
        if let Some(next) = self.generation.checked_add(1) {
            self.generation = next;
        } else {
            self.exhausted = true;
        }
    }
    fn edit_state(&self) -> EditState {
        EditState {
            bytes: self.bytes,
            length: self.length,
            caret: self.caret,
            anchor: self.anchor,
        }
    }
    fn remember(&mut self, before: EditState) {
        if before != self.edit_state() {
            self.history.reserve(1)[0] = Edit::Formula(before);
        }
    }
    /// Leaving recall with a recalled formula in place turns that replacement
    /// into one undoable edit, so undo can always reach the unfinished draft.
    fn leave_recall(&mut self) {
        if let Some(draft) = self.recent.draft {
            self.remember(EditState {
                bytes: draft.formula.bytes,
                length: draft.formula.length,
                caret: draft.caret,
                anchor: draft.anchor,
            });
        }
        self.recent.leave();
    }
    fn edited(&mut self, before: EditState) {
        self.leave_recall();
        self.remember(before);
        self.result_selected = false;
        self.current = false;
        self.notice = Notice::None;
        self.changed();
    }
    fn erase(&mut self, range: core::ops::Range<usize>) {
        self.bytes.copy_within(range.end..self.length, range.start);
        self.length -= range.end - range.start;
        self.bytes[self.length..].fill(0);
        self.caret = range.start;
        self.anchor = self.caret;
    }
    fn move_to(&mut self, position: usize, select: bool) {
        self.caret = position.min(self.length);
        if !select {
            self.anchor = self.caret;
        }
        self.focus = 0;
        self.changed();
    }
    fn recall(&mut self, older: bool) {
        if self.focus != 0 || self.recent.length == 0 {
            return;
        }
        let next = match (self.recent.browsing, older) {
            (None, false) | (Some(0), true) => return,
            (None, true) => {
                self.recent.draft = Some(RecallDraft {
                    formula: Formula {
                        bytes: self.bytes,
                        length: self.length,
                    },
                    caret: self.caret,
                    anchor: self.anchor,
                });
                Some(self.recent.length - 1)
            }
            (Some(index), true) => Some(index - 1),
            (Some(index), false) if index + 1 < self.recent.length => Some(index + 1),
            (Some(_), false) => None,
        };
        let state = match next {
            Some(index) => {
                let (formula, _) = self.recent.entries[index].expect("recorded calculation");
                RecallDraft {
                    formula,
                    caret: formula.length,
                    anchor: formula.length,
                }
            }
            None => self
                .recent
                .draft
                .take()
                .expect("recall retains its starting draft"),
        };
        self.recent.browsing = next;
        self.bytes = state.formula.bytes;
        self.length = state.formula.length;
        self.caret = state.caret;
        self.anchor = state.anchor;
        self.pressed = None;
        self.current = false;
        self.notice = Notice::None;
        self.changed();
    }
    /// Opens History or Memory, or closes it when it is the open one.
    pub(crate) fn panel_visible(&self) -> bool {
        self.panel_visible
    }

    /// The two columns have independent button numbers. Cancel a pending press
    /// before transferring focus so a release cannot activate the other column.
    pub(crate) fn focus_column(&mut self, panel: bool) {
        if self.exhausted
            || !self.panel_visible
            || self.clearing_history
            || panel == self.history_focus.is_some()
        {
            return;
        }
        self.history_focus = panel.then_some(0);
        self.formula_repeats.fill(0);
        self.selecting = false;
        self.pressed = None;
        self.hover = None;
        self.force_full_repaint();
    }

    fn toggle_panel(&mut self, memory: bool) {
        self.set_panel(
            memory,
            self.history_focus.is_none() || self.memory_open != memory,
        );
    }

    fn set_panel(&mut self, memory: bool, show: bool) {
        // A held key must not resume editing after a keyboard or pointer transition.
        self.formula_repeats.fill(0);
        self.clearing_history = false;
        self.history_focus = show.then_some(0);
        self.panel_visible = show;
        self.memory_open = memory;
        self.selecting = false;
        self.pressed = None;
        self.hover = None;
        self.damage.full = true;
        self.changed();
    }

    fn restore_edit(&mut self, redo: bool) -> bool {
        let current = self.edit_state();
        let Some(entries) = self.history.step(redo, self.history_focus.is_some()) else {
            return false;
        };
        match &mut entries[0] {
            Edit::Formula(state) => {
                let state = core::mem::replace(state, current);
                self.bytes = state.bytes;
                self.length = state.length;
                self.caret = state.caret;
                self.anchor = state.anchor;
                self.focus = 0;
                // Restore formula edits, never a cached calculation.
                self.current = false;
            }
            Edit::Memory(_) => {
                for (entry, chunk) in entries.iter_mut().zip(self.memory.chunks_mut(PER_SLOT)) {
                    let Edit::Memory(values) = entry else {
                        unreachable!()
                    };
                    values[..chunk.len()].swap_with_slice(chunk);
                }
                self.memory_length = self.memory.iter().take_while(|v| v.is_some()).count();
                if self.history_focus.is_some() {
                    self.memory_moved(0);
                }
                self.damage.full = true;
            }
        }
        self.pressed = None;
        self.notice = Notice::None;
        self.changed();
        true
    }

    /// An expression without an answer leaves the memory as it is and says why.
    fn memory_command(&mut self, command: Command) {
        let before = self.memory;
        let result = match command {
            Command::MemoryClear => {
                self.memory.fill(None);
                self.memory_length = 0;
                Ok(())
            }
            Command::MemoryStore if self.memory_length == MEMORY_CAPACITY => {
                Err(Notice::MemoryFull)
            }
            _ => exact::evaluate(self.expression())
                .and_then(|answer| {
                    if command == Command::MemoryStore {
                        self.memory[self.memory_length] = Some(answer);
                        self.memory_length += 1;
                        return Ok(());
                    }
                    let sum = exact::add(
                        self.memory_value(0),
                        answer,
                        command == Command::MemorySubtract,
                    )?;
                    self.memory_length = self.memory_length.max(1);
                    self.memory[self.memory_length - 1] = Some(sum);
                    Ok(())
                })
                .map_err(Notice::Arithmetic),
        };
        if let Err(notice) = result {
            // The panel has no line for a reason, the calculator behind it has.
            if self.history_focus.is_some() {
                self.toggle_panel(self.memory_open);
            }
            self.notice = notice;
        } else {
            if self.memory != before {
                self.leave_recall();
                self.history.record_memory(&before);
            }
            self.notice = Notice::None;
            if self.history_focus.is_some() && self.memory_open {
                self.memory_moved(0);
            }
        }
        self.damage.full = true;
        self.changed();
    }
    /// The rows of the panel are others now: the pointer is on none of them.
    fn memory_moved(&mut self, row: usize) {
        self.history_focus = Some(row);
        self.pressed = None;
        self.hover = None;
    }
    fn memory_activate(&mut self, row: usize) {
        if let Some(answer) = self.memory_value(row) {
            self.toggle_panel(true);
            let mut bytes = [0; 34];
            let mut end = 0;
            let mut write = |text: &str| {
                bytes[end..end + text.len()].copy_from_slice(text.as_bytes());
                end += text.len();
            };
            // The exact fraction, so that a third stays a third.
            let value = answer.fraction.map_or(answer.value, |f| f.0).format();
            let whole = answer.fraction.is_none() && !value.as_str().starts_with('-');
            write(if whole { "" } else { "(" });
            write(value.as_str());
            if let Some((_, under)) = answer.fraction {
                write("/");
                write(under.format().as_str());
            }
            write(if whole { "" } else { ")" });
            self.focus = 0;
            self.result_selected = false;
            // At the caret; without room the reason stands below the expression.
            let _ = self.paste_clipboard(core::str::from_utf8(&bytes[..end]).unwrap_or(""));
            return;
        }
        match row - self.memory_length {
            0 => self.memory_command(Command::MemoryStore),
            1 => self.memory_command(Command::MemoryAdd),
            2 => self.memory_command(Command::MemorySubtract),
            3 if self.memory_length != 0 => self.memory_command(Command::MemoryClear),
            _ => self.toggle_panel(true),
        }
    }

    fn history_command(&mut self, row: usize, command: Command) {
        let count = self.recent_count();
        let actions = self.history_actions();
        let step = match command {
            Command::Tab(true) | Command::RecallOlder => actions - 1,
            Command::Tab(false) | Command::RecallNewer => 1,
            Command::Activate if self.clearing_history => {
                self.toggle_panel(false);
                if row == 0 {
                    self.leave_recall();
                    self.recent = Recent::new();
                    self.changed();
                }
                return;
            }
            Command::Undo | Command::Redo if self.memory_open => {
                self.restore_edit(command == Command::Redo);
                return;
            }
            Command::Activate if self.memory_open => return self.memory_activate(row),
            Command::Delete | Command::Backspace
                if self.memory_open && row < self.memory_length =>
            {
                let index = self.memory_length - 1 - row;
                self.leave_recall();
                self.history.record_memory(&self.memory);
                self.memory.copy_within(index + 1.., index);
                self.memory_length -= 1;
                self.memory[self.memory_length] = None;
                self.memory_moved(row);
                self.damage.full = true;
                return self.changed();
            }
            Command::Activate => {
                if count != 0 && row == count {
                    // Start on Close. A second Enter cannot erase the list.
                    self.clearing_history = true;
                    self.history_focus = Some(1);
                    self.pressed = None;
                    self.hover = None;
                    self.damage.full = true;
                    return self.changed();
                }
                self.toggle_panel(false);
                if let Some((_, answer)) = self.calculation(row) {
                    let formatted = answer.value.format();
                    self.focus = 0;
                    self.replace(0..self.length, formatted.as_str());
                }
                return;
            }
            Command::Cancel => return self.toggle_panel(self.memory_open),
            _ => return,
        };
        self.pressed = None;
        self.history_focus = Some((row + step) % actions);
        self.changed();
    }

    pub fn command(&mut self, command: Command) {
        if self.exhausted {
            return;
        }
        self.focus_gained();
        if self.clearing_history {
            return self.history_command(self.history_focus.unwrap_or(1), command);
        }
        if matches!(
            command,
            Command::MemoryStore
                | Command::MemoryAdd
                | Command::MemorySubtract
                | Command::MemoryClear
        ) {
            return self.memory_command(command);
        }
        if let Some(row) = self.history_focus {
            return self.history_command(row, command);
        }
        self.selecting = false;
        if command != Command::SelectResult && self.result_selected {
            self.result_selected = false;
            self.changed();
        }
        match command {
            Command::Insert(byte) => {
                if !matches!(
                    byte,
                    b'0'..=b'9' | b'+' | b'-' | b'*' | b'/' | b'(' | b')' | b'.' | b',' | b' '
                ) {
                    return;
                }
                let range = self.selection();
                if self.length - (range.end - range.start) == MAX_INPUT {
                    self.notice = Notice::TooLong;
                    self.changed();
                    return;
                }
                let before = self.edit_state();
                self.erase(range);
                self.bytes
                    .copy_within(self.caret..self.length, self.caret + 1);
                self.bytes[self.caret] = byte;
                self.length += 1;
                self.caret += 1;
                self.anchor = self.caret;
                self.focus = 0;
                self.edited(before);
            }
            Command::Evaluate => {
                self.leave_recall();
                match exact::evaluate(self.expression()) {
                    Ok(answer) => {
                        let formatted = answer.value.format();
                        self.result_bytes.fill(0);
                        self.result_length = formatted.as_str().len();
                        self.result_bytes[..self.result_length]
                            .copy_from_slice(formatted.as_str().as_bytes());
                        self.recent.record(
                            Formula {
                                bytes: self.bytes,
                                length: self.length,
                            },
                            answer,
                        );
                        self.damage.history = true;
                        self.answer = Some(answer);
                        self.current = true;
                        self.notice = Notice::None;
                        if let Some(next) = self.evaluations.checked_add(1) {
                            self.evaluations = next;
                        } else {
                            self.exhausted = true;
                        }
                    }
                    Err(error) => {
                        self.notice = Notice::Arithmetic(error);
                        self.current = false;
                        if let Some(next) = self.failures.checked_add(1) {
                            self.failures = next;
                        } else {
                            self.exhausted = true;
                        }
                    }
                }
                self.changed();
            }
            Command::Reset => {
                self.leave_recall();
                let before = self.edit_state();
                self.bytes.fill(0);
                self.length = 0;
                self.caret = 0;
                self.anchor = 0;
                self.answer = None;
                self.result_bytes.fill(0);
                self.result_length = 0;
                self.current = false;
                self.notice = Notice::None;
                self.focus = 0;
                self.pressed = None;
                self.remember(before);
                self.changed();
            }
            Command::Cancel => {
                self.leave_recall();
                let before = self.edit_state();
                self.bytes.fill(0);
                self.length = 0;
                self.caret = 0;
                self.anchor = 0;
                self.current = false;
                self.notice = Notice::None;
                self.focus = 0;
                self.pressed = None;
                self.remember(before);
                self.changed();
            }
            Command::Backspace | Command::Delete => {
                let mut range = self.selection();
                if range.is_empty() {
                    if command == Command::Backspace {
                        range.start = range.start.saturating_sub(1);
                    } else {
                        range.end = (range.end + 1).min(self.length);
                    }
                }
                if !range.is_empty() {
                    let before = self.edit_state();
                    self.erase(range);
                    self.edited(before);
                }
            }
            Command::Undo | Command::Redo => {
                let recalling = self.recalling();
                if command == Command::Redo && recalling && self.can_redo() {
                    // Redo continues the existing branch from the unfinished
                    // draft; recording the recall here would truncate it.
                    if let Some(draft) = self.recent.draft {
                        self.bytes = draft.formula.bytes;
                        self.length = draft.formula.length;
                        self.caret = draft.caret;
                        self.anchor = draft.anchor;
                    }
                    self.recent.leave();
                } else {
                    self.leave_recall();
                }
                if !self.restore_edit(command == Command::Redo) && recalling {
                    self.changed();
                }
            }
            Command::RecallOlder => self.recall(true),
            Command::RecallNewer => self.recall(false),
            Command::Left(select) => self.move_to(
                if !select && !self.selection().is_empty() {
                    self.selection().start
                } else {
                    self.caret.saturating_sub(1)
                },
                select,
            ),
            Command::Right(select) => self.move_to(
                if !select && !self.selection().is_empty() {
                    self.selection().end
                } else {
                    (self.caret + 1).min(self.length)
                },
                select,
            ),
            Command::Home(select) => self.move_to(0, select),
            Command::End(select) => self.move_to(self.length, select),
            Command::SelectAll => {
                self.caret = self.length;
                self.anchor = 0;
                self.focus = 0;
                self.changed();
            }
            Command::SelectResult => {
                if self.current && self.answer.is_some() {
                    self.anchor = self.caret;
                    self.result_selected = true;
                    self.pressed = None;
                    self.focus = 0;
                    self.notice = Notice::None;
                    self.changed();
                }
            }
            Command::Tab(backwards) => {
                use crate::render::TAB_POSITION;
                let count = TAB_POSITION.len();
                let step = if backwards { count - 1 } else { 1 };
                let next = (TAB_POSITION[self.focus] + step) % count;
                self.focus = TAB_POSITION
                    .iter()
                    .position(|&slot| slot == next)
                    .unwrap_or(0);
                self.pressed = None;
                self.changed();
            }
            Command::Activate => {
                if self.focus == 0 {
                    self.command(Command::Evaluate)
                } else {
                    self.button(self.focus - 1)
                }
            }
            Command::MemoryStore
            | Command::MemoryAdd
            | Command::MemorySubtract
            | Command::MemoryClear => {}
        }
    }
    fn button(&mut self, index: usize) {
        let command = match index {
            HISTORY_BUTTON | MEMORY_BUTTON => return self.toggle_panel(index == MEMORY_BUTTON),
            4 => Command::Reset,
            9 => Command::Backspace,
            17 => Command::Evaluate,
            _ => match LABELS.get(index) {
                Some(label) => Command::Insert(label.as_bytes()[0]),
                None => return,
            },
        };
        let focus = self.focus;
        self.command(command);
        if self.focus != focus {
            self.focus = focus;
            self.changed();
        }
    }
    pub fn pointer(&mut self, button: Option<usize>, down: bool, up: bool) {
        self.pointer_in_view(button, down, up, false);
    }

    pub(crate) fn pointer_in_view(
        &mut self,
        button: Option<usize>,
        down: bool,
        up: bool,
        split: bool,
    ) {
        if self.exhausted {
            return;
        }
        self.focus_gained();
        if down
            && self.result_selected
            && self.history_focus.is_none()
            && !matches!(button, Some(HISTORY_BUTTON | MEMORY_BUTTON))
        {
            self.result_selected = false;
            self.changed();
        }
        self.selecting = false;
        let before = (self.hover, self.pressed, self.focus);
        let button = button.filter(|index| {
            if self.history_focus.is_some() {
                *index < self.history_actions()
            } else {
                *index <= MEMORY_BUTTON
            }
        });
        self.hover = button;
        if down {
            self.pressed = button;
            if let Some(index) = button {
                if self.history_focus.is_some() {
                    self.history_focus = Some(index);
                } else if index < HISTORY_BUTTON {
                    self.focus = index + 1;
                }
            }
        }
        if up {
            let activate = self.pressed.take();
            if let Some(index) = activate.filter(|_| activate == button) {
                if self.history_focus.is_some() {
                    self.history_command(index, Command::Activate);
                } else if split && matches!(index, HISTORY_BUTTON | MEMORY_BUTTON) {
                    // The press moved focus to the keypad without hiding the side panel.
                    let memory = index == MEMORY_BUTTON;
                    self.set_panel(memory, !self.panel_visible || self.memory_open != memory);
                } else {
                    self.button(index);
                }
            }
        }
        if before != (self.hover, self.pressed, self.focus) {
            self.changed();
        }
    }
    pub fn caret_at(&mut self, position: usize, down: bool, held: bool) {
        if self.exhausted {
            return;
        }
        if down || self.selecting {
            self.focus_gained();
        }
        if down {
            self.result_selected = false;
            self.move_to(position, false);
            self.selecting = true;
        } else if self.selecting {
            self.move_to(position, true);
            if !held {
                self.selecting = false;
            }
        }
        let pressed = self.pressed.take();
        let hover = self.hover.take();
        if pressed.is_some() || hover.is_some() {
            self.changed();
        }
    }
    pub fn cancel_pointer(&mut self) {
        self.selecting = false;
        let pressed = self.pressed.take();
        let hover = self.hover.take();
        if pressed.is_some() || hover.is_some() {
            self.changed();
        }
    }
    pub fn cancel_focus(&mut self) {
        self.cancel_pointer();
        if self.clearing_history {
            self.toggle_panel(false);
        }
        if self.result_selected {
            self.result_selected = false;
            self.changed();
        }
        self.show_focus(false);
    }
    /// An empty poll only updates the focus ring and caret. It cannot grant
    /// clipboard access, acknowledge input, cancel a gesture or move a selection.
    pub(crate) fn show_focus(&mut self, visible: bool) {
        self.input_active &= visible;
        if self.active != visible {
            self.active = visible;
            self.changed();
        }
    }
    pub fn focus_gained(&mut self) {
        self.input_active = true;
        self.show_focus(true);
    }
    pub fn input_lost(&mut self) {
        self.cancel_focus();
        self.notice = Notice::InputLost;
        self.changed();
    }
    pub fn keyboard(&mut self, event: KeyboardEvent) {
        self.keyboard_in_view(event, false);
    }

    pub(crate) fn keyboard_in_view(&mut self, event: KeyboardEvent, split: bool) {
        let space_activates = self.focus != 0 || self.history_focus.is_some();
        // A panel can close while several keys are still down. Their repeats
        // must never reach the formula. PhysicalKey has an eight-bit representation.
        let key = event.key as u8;
        let slot = usize::from(key / 8);
        let byte = &mut self.formula_repeats[slot];
        let bit = 1 << (key % 8);
        match event.action {
            KeyAction::Press
                if self.history_focus.is_none()
                    && !(event.key == PhysicalKey::Space && space_activates) =>
            {
                *byte |= bit;
            }
            KeyAction::Press | KeyAction::Release => *byte &= !bit,
            KeyAction::Repeat if self.history_focus.is_none() && *byte & bit == 0 => return,
            KeyAction::Repeat | KeyAction::Pulse => {}
        }
        let m = event.modifiers;
        if event.key == PhysicalKey::H && m.control() && m.alt() && !m.shift() && !m.super_key() {
            if event.action == KeyAction::Press {
                self.set_high_contrast(!self.high_contrast);
            }
            return;
        }
        if !matches!(event.action, KeyAction::Press | KeyAction::Repeat) {
            return;
        }
        if m.alt() || m.super_key() {
            return;
        }
        let key = event.key;
        if m.control() {
            let command = match key {
                PhysicalKey::A => Command::SelectAll,
                PhysicalKey::R if !m.shift() => Command::SelectResult,
                PhysicalKey::Z if !m.shift() => Command::Undo,
                PhysicalKey::Z => Command::Redo,
                PhysicalKey::Y if !m.shift() => Command::Redo,
                PhysicalKey::M if !m.shift() => Command::MemoryStore,
                PhysicalKey::P if !m.shift() => Command::MemoryAdd,
                PhysicalKey::Q if !m.shift() => Command::MemorySubtract,
                PhysicalKey::L if !m.shift() => Command::MemoryClear,
                _ => return,
            };
            if event.action == KeyAction::Press || command == Command::SelectAll {
                self.command(command);
            }
            return;
        }
        use PhysicalKey::*;
        let numeric = m.num_lock != m.shift();
        let command = match key {
            H | M if !m.shift() => {
                if event.action == KeyAction::Press && !self.exhausted {
                    self.toggle_panel(key == M);
                }
                return;
            }
            Escape => Command::Cancel,
            C => Command::Reset,
            Tab => Command::Tab(m.shift()),
            // Shift may still be held after navigating from Close to Clear.
            Enter | KeypadEnter | Space if self.clearing_history && m.shift() => return,
            Enter | KeypadEnter => Command::Activate,
            Space if space_activates => Command::Activate,
            Backspace => Command::Backspace,
            Delete => Command::Delete,
            Equal if !m.shift() => Command::Evaluate,
            Left => Command::Left(m.shift()),
            Right => Command::Right(m.shift()),
            Home => Command::Home(m.shift()),
            End => Command::End(m.shift()),
            Up if !m.shift() => Command::RecallOlder,
            Down if !m.shift() => Command::RecallNewer,
            Keypad8 if !numeric && !m.shift() => Command::RecallOlder,
            Keypad2 if !numeric && !m.shift() => Command::RecallNewer,
            Keypad4 if !numeric => Command::Left(false),
            Keypad6 if !numeric => Command::Right(false),
            Keypad7 if !numeric => Command::Home(false),
            Keypad1 if !numeric => Command::End(false),
            KeypadDecimal if !numeric => Command::Delete,
            _ => {
                let byte = match key {
                    Digit0 => {
                        if m.shift() {
                            b')'
                        } else {
                            b'0'
                        }
                    }
                    Digit1 if !m.shift() => b'1',
                    Digit2 if !m.shift() => b'2',
                    Digit3 if !m.shift() => b'3',
                    Digit4 if !m.shift() => b'4',
                    Digit5 if !m.shift() => b'5',
                    Digit6 if !m.shift() => b'6',
                    Digit7 if !m.shift() => b'7',
                    Digit8 => {
                        if m.shift() {
                            b'*'
                        } else {
                            b'8'
                        }
                    }
                    Digit9 => {
                        if m.shift() {
                            b'('
                        } else {
                            b'9'
                        }
                    }
                    Minus if !m.shift() => b'-',
                    Equal if m.shift() => b'+',
                    Slash if !m.shift() => b'/',
                    KeypadDivide => b'/',
                    KeypadMultiply => b'*',
                    KeypadSubtract => b'-',
                    KeypadAdd => b'+',
                    Period if !m.shift() => b'.',
                    Comma if !m.shift() => b',',
                    KeypadDecimal if numeric => b',',
                    Space => b' ',
                    Keypad0 if numeric => b'0',
                    Keypad1 if numeric => b'1',
                    Keypad2 if numeric => b'2',
                    Keypad3 if numeric => b'3',
                    Keypad4 if numeric => b'4',
                    Keypad5 if numeric => b'5',
                    Keypad6 if numeric => b'6',
                    Keypad7 if numeric => b'7',
                    Keypad8 if numeric => b'8',
                    Keypad9 if numeric => b'9',
                    _ => return,
                };
                Command::Insert(byte)
            }
        };
        if split
            && self.history_focus.is_some()
            && matches!(command, Command::Insert(_) | Command::Evaluate)
        {
            if event.action != KeyAction::Press {
                return;
            }
            self.focus_column(false);
            // Only the fresh press that crossed columns may repeat.
            self.formula_repeats[slot] |= bit;
        }
        // One press removes one value from memory.
        if event.action == KeyAction::Repeat
            && self.history_focus.is_some()
            && self.memory_open
            && matches!(command, Command::Delete | Command::Backspace)
        {
            return;
        }
        // A repeated Enter/Tab is a real input repeat, but cannot generate an
        // unbounded set of evaluations or jump focus without deliberate presses.
        if event.action == KeyAction::Repeat
            && matches!(
                command,
                Command::Activate
                    | Command::Evaluate
                    | Command::Tab(_)
                    | Command::Cancel
                    | Command::Reset
                    | Command::RecallOlder
                    | Command::RecallNewer
            )
        {
            return;
        }
        self.command(command);
    }
}

#[test]
fn exhausted_model_rejects_both_system_theme_and_contrast_cache_changes() {
    let mut model = Model::new();
    model.system_theme(false, true);
    model.generation = u64::MAX;
    model.force_full_repaint();
    assert!(model.exhausted());

    model.system_theme(true, false);
    assert_eq!(model.system_contrast, Some(false));
    assert!(!model.high_contrast());
    assert!(model.light());
    assert_eq!(model.generation(), u64::MAX);
    assert!(!model.presented(u64::MAX));
}
