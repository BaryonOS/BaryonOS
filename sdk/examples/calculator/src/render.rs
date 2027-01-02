//! Bounded Orbital v2 calculator surface. The immutable proportional UI atlas is
//! shared with the compositor; no parser, device, allocator or model mutation.
use crate::model::{Model, Notice, HISTORY_BUTTON, LABELS, MEMORY_BUTTON};
use nieuw_os_graphics::icon::orbital::Symbol;
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_graphics::theme::{self, Palette};
use nieuw_os_graphics::tokens::{
    component::{button, field, horizon_calculator as calculator, row},
    dark, light,
};
use nieuw_os_graphics::{
    blend, rounded_coverage, Canvas, Font, Rect as GraphicRect, Scale, Size, Weight,
};

pub mod sem1;

// Field, Horizon grid, then History and Memory. Index by stable focus ID so pointer,
// damage and keyboard traversal all use the same positions.
pub(crate) const TAB_POSITION: [usize; MEMORY_BUTTON + 2] = [
    0, 5, 6, 7, 8, 1, 9, 10, 11, 12, 4, 13, 14, 15, 16, 2, 17, 18, 19, 20, 3, 21, 22,
];

fn mask(color: u32) -> u32 {
    color & 0x00ff_ffff
}

// Component roles outside the shared Palette use the same generated name
// in both token sets, including the alpha channel used by the key material.
macro_rules! token {
    ($light:expr, $name:ident) => {
        if $light {
            light::$name
        } else {
            dark::$name
        }
    };
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}
impl Rect {
    pub fn contains(self, x: u32, y: u32) -> bool {
        x >= self.x
            && y >= self.y
            && u64::from(x) < u64::from(self.x) + u64::from(self.width)
            && u64::from(y) < u64::from(self.y) + u64::from(self.height)
    }
    fn physical(self, scale: Scale) -> Self {
        Self {
            x: self.x * scale,
            y: self.y * scale,
            width: scale.span(self.x, self.width),
            height: scale.span(self.y, self.height),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    width: u32,
    height: u32,
    scale: Scale,
}
impl Viewport {
    pub const fn width(self) -> u32 {
        self.width
    }
    pub const fn height(self) -> u32 {
        self.height
    }
    /// Display multiplier, independent of the chosen text size.
    pub const fn scale(self) -> u32 {
        self.scale.display()
    }
    pub const fn text_scale(self) -> Scale {
        self.scale
    }
    pub fn new(width: u32, height: u32, display: u32) -> Option<Self> {
        Self::with_text(width, height, display, 100)
    }
    /// With letters of `percent`, or the largest step below it that this size holds.
    pub fn with_text(width: u32, height: u32, display: u32, percent: u16) -> Option<Self> {
        let scale = Scale::fitting(display, percent, (width, height), (320, LOW))?;
        (width <= 1920 && height <= 1080).then_some(Self {
            width,
            height,
            scale,
        })
    }
}
/// The least height: what a screen of 800x500 has free for letters of 200 percent.
const LOW: u32 = 183;
const BAR_HEIGHT: u32 = 24;

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub expression: Rect,
    /// Hit and repaint area for both history and memory, stacked left of the keys in a low window.
    pub history: Rect,
    /// Action row of the overlay, or of the aside in a split layout.
    panel: Rect,
    side: Option<Rect>,
    scale: Scale,
    /// Where the keys start, and how wide they are together.
    keys: (u32, u32),
    /// The height that the rows of the history and the memory share.
    rows: u32,
    /// Below 240 the keys stand beside the message and the two bars.
    low: bool,
    pub title_y: u32,
    pub result_y: u32,
    pub status_y: u32,
    pub grid_y: u32,
    pub gap: u32,
    pub button_width: u32,
    pub button_height: u32,
    pub x: u32,
    pub width: u32,
    pub compact: bool,
}
impl Layout {
    pub fn new(view: Viewport) -> Self {
        let (w, h) = (view.width / view.scale, view.height / view.scale);
        let compact = h < 360;
        let pad = if compact { 16 } else { 24 };
        let width = (w - 2 * pad).min(calculator::WIDTH);
        // Horizon switches above 50 rem, with a 22 px gutter and a 17–21 rem aside.
        let side_width = if w > 800 {
            (w - 2 * pad - width - 22).min(336)
        } else {
            0
        };
        let x = (w - width - if side_width > 0 { side_width + 22 } else { 0 }) / 2;
        // The narrow app stacks History below the grid. Even 320x240 keeps
        // five 24px keys, a selectable result and a separate notice line.
        let low = h < 240;
        let panel = Rect {
            x,
            y: if low { 0 } else { h - BAR_HEIGHT },
            width,
            height: if low { 22 } else { BAR_HEIGHT },
        };
        let keys = if low {
            (x + width - width * 9 / 20, width * 9 / 20)
        } else {
            (x, width)
        };
        let history = if low {
            let height = 2 * BAR_HEIGHT + 1;
            Rect {
                y: h - height - 4,
                width: width - width * 9 / 20 - 8,
                height,
                ..panel
            }
        } else {
            panel
        };
        let (y, field_height, grid_y, gap) = match h {
            ..240 => (1, 26, 59, 1),
            240..268 => (6, 26, 88, 2),
            268..360 => (8, field::HEIGHT, 108, 4),
            _ => (12, calculator::FIELD_HEIGHT, 158, calculator::GAP),
        };
        let expression = Rect {
            x,
            y,
            width,
            height: field_height,
        };
        let result_y = expression.y + field_height + if compact { 4 } else { 22 };
        let status_y = if low {
            grid_y
        } else {
            (result_y + 34).min(
                grid_y
                    - view
                        .scale
                        .cover(view.scale.font(Size::Small, Weight::Regular).height()),
            )
        };
        let end = if low { h } else { history.y };
        let button_height = ((end - grid_y - 4 * gap) / 5).min(calculator::KEY_HEIGHT);
        Self {
            expression,
            history,
            panel,
            side: (side_width != 0).then_some(Rect {
                x: x + width + 22,
                width: side_width,
                ..panel
            }),
            scale: view.scale,
            keys,
            rows: h - if low { panel.height } else { 2 * panel.height },
            low,
            title_y: pad,
            result_y,
            status_y,
            grid_y,
            gap,
            button_width: (keys.1 - 3 * gap) / 4,
            button_height,
            x,
            width,
            compact,
        }
    }
    pub fn button(self, index: usize) -> Rect {
        if index >= LABELS.len() {
            return Rect::default();
        }
        let slot = (TAB_POSITION[index + 1] - 1) as u32;
        let column = slot % 4;
        // Round column boundaries, keeping the final edge flush with the field.
        let edge = |i| self.keys.0 + i * (self.keys.1 + self.gap) / 4;
        Rect {
            x: edge(column),
            y: self.grid_y + (slot / 4) * (self.button_height + self.gap),
            width: edge(column + 1) - edge(column) - self.gap,
            height: self.button_height,
        }
    }
    pub fn hit(self, x: u32, y: u32) -> Option<usize> {
        (0..LABELS.len()).find(|i| self.button(*i).contains(x, y))
    }
    /// The last result, beside or below the memory button.
    pub fn history_button(self) -> Rect {
        if self.low {
            return Rect {
                y: self.history.y + self.history.height - BAR_HEIGHT,
                height: BAR_HEIGHT,
                ..self.history
            };
        }
        Rect {
            width: self.width - 80,
            ..self.history
        }
    }
    pub fn memory_button(self) -> Rect {
        if self.low {
            return Rect {
                height: BAR_HEIGHT,
                ..self.history
            };
        }
        Rect {
            x: self.x + self.width - 76,
            width: 76,
            ..self.history
        }
    }
    pub fn bar_hit(self, x: u32, y: u32) -> Option<usize> {
        [
            (HISTORY_BUTTON, self.history_button()),
            (MEMORY_BUTTON, self.memory_button()),
        ]
        .into_iter()
        .find_map(|(button, rect)| rect.contains(x, y).then_some(button))
    }
    /// The room for the buttons of the panel; in a low window Close stands beside them.
    fn actions(self) -> Rect {
        Rect {
            width: self.width - if self.low { 84 } else { 0 },
            ..self.panel
        }
    }
    /// Store has a word and gets two of the five parts; M+, M- and MC get one each.
    fn memory_action(self, button: usize) -> Rect {
        let row = self.actions();
        let edge = |part: usize| row.x + part as u32 * (row.width + 4) / 5;
        let (from, to) = if button == 0 {
            (0, 2)
        } else {
            (button + 1, button + 2)
        };
        Rect {
            x: edge(from),
            width: edge(to) - edge(from) - 4,
            ..row
        }
    }
    /// Share the warning's line breaks between painting, hit testing and damage.
    fn warning(self, text: &str, mut draw: impl FnMut(u32, &str)) -> Rect {
        let font = self.scale.font(Size::Small, Weight::Regular);
        let mut y = 44;
        wrap(text, font, (self.width - 16) * self.scale, |line| {
            draw(y, line);
            y += 18;
        });
        // Stay clear of both the warning and a second click on the original button.
        Rect {
            y: 112.max(y + 4),
            ..self.panel
        }
    }
    pub(crate) fn split(self, model: &Model) -> bool {
        self.side.is_some() && !model.clearing_history()
    }

    fn panel_layout(self, model: &Model) -> Self {
        let Some(side) = self.side else { return self };
        let panel = if model.clearing_history() {
            Rect {
                x: self.x + (side.width + 22) / 2,
                ..self.panel
            }
        } else {
            side
        };
        Self {
            x: panel.x,
            width: panel.width,
            panel,
            side: None,
            ..self
        }
    }

    /// Margins and the gutter belong to neither column.
    pub(crate) fn panel_column(self, x: u32) -> Option<bool> {
        let side = self.side?;
        if (self.x..self.x + self.width).contains(&x) {
            Some(false)
        } else {
            (side.x..side.x + side.width).contains(&x).then_some(true)
        }
    }

    pub fn history_action(self, model: &Model, index: usize) -> Rect {
        self.panel_layout(model).panel_action(model, index)
    }

    fn panel_action(self, model: &Model, index: usize) -> Rect {
        let count = model.panel_rows();
        if index >= model.history_actions() {
            Rect::default()
        } else if model.clearing_history() && index == 0 {
            self.warning(UI.sheets_no_undo(), |_, _| {})
        } else if !model.clearing_history() && index < count {
            let height = (self.rows / count as u32).min(70);
            Rect {
                y: self.panel.height + index as u32 * height,
                height,
                ..self.panel
            }
        } else if model.memory_open() && index + 1 < model.history_actions() {
            self.memory_action(index - count)
        } else if index == count && count != 0 && !model.memory_open() && !model.clearing_history()
        {
            self.actions()
        } else {
            Rect {
                x: self.x + self.width - 80,
                y: 0,
                width: 80,
                height: self.panel.height,
            }
        }
    }
    pub fn result_bounds(self, scale: impl Into<Scale>) -> Rect {
        let scale = scale.into();
        Rect {
            x: self.x,
            y: self
                .result_y
                .saturating_sub(18)
                .max(self.expression.y + self.expression.height),
            width: self.width,
            height: scale.cover(scale.font(Size::Title, Weight::Semibold).height())
                + if self.compact { 4 } else { 18 },
        }
    }
    pub fn status_bounds(self, scale: impl Into<Scale>) -> Rect {
        let scale = scale.into();
        if self.low {
            return Rect {
                y: self.status_y,
                height: self.memory_button().y - self.status_y,
                ..self.history
            };
        }
        Rect {
            x: self.x,
            y: self.status_y,
            // Long words go on to the edge of the window.
            width: if self.side.is_some() {
                self.width
            } else {
                self.width + self.x - 4
            },
            height: scale.cover(scale.font(Size::Small, Weight::Regular).height()),
        }
    }
}
/// Compatibility metric for legacy callers; editable formula hit testing must
/// use expression_caret_at, whose positions follow the actual glyph advances.
pub fn character_width(scale: impl Into<Scale>) -> u32 {
    let scale = scale.into();
    scale.cover(formula_font(scale).measure("0"))
}
fn formula_font(scale: Scale) -> Font {
    scale.font(Size::Body, Weight::Regular)
}
fn available_formula_width(layout: Layout, scale: Scale) -> u64 {
    u64::from(layout.expression.width.saturating_sub(2 * field::INSET + 1) * scale)
}
/// The expression is bounded ASCII. Keep the caret inside the same viewport
/// used for rendering, selection and pointer hit testing, without mono cells.
pub fn expression_start(model: &Model, layout: Layout, scale: impl Into<Scale>) -> usize {
    let scale = scale.into();
    let font = formula_font(scale);
    let bytes = model.expression().as_bytes();
    let mut start = model.caret();
    let mut advance = 0u64;
    while start != 0 {
        let next = advance + u64::from(font.advance(char::from(bytes[start - 1])));
        if next / 64 > available_formula_width(layout, scale) {
            break;
        }
        advance = next;
        start -= 1;
    }
    start
}
/// Right-align short expressions. Scrolling keeps the first visible glyph
/// anchored at the left inset instead of moving the whole viewport per edit.
fn formula_span(model: &Model, layout: Layout, scale: Scale) -> (usize, usize, u32) {
    let start = expression_start(model, layout, scale);
    let font = formula_font(scale);
    let mut advance = 0u64;
    let mut end = start;
    for byte in &model.expression().as_bytes()[start..] {
        let next = advance + u64::from(font.advance(char::from(*byte)));
        if next / 64 > available_formula_width(layout, scale) {
            break;
        }
        advance = next;
        end += 1;
    }
    let origin = if start == 0 && end == model.expression().len() {
        (layout.expression.x + layout.expression.width - field::INSET - 1) * scale
            - (advance / 64) as u32
    } else {
        (layout.expression.x + field::INSET) * scale
    };
    (start, end, origin)
}
/// `logical_x` is the app-local pointer coordinate after scale conversion.
/// Choose the nearest insertion boundary using the exact same 26.6 advances
/// and cropped viewport as the painted formula. No model state is changed.
pub fn expression_caret_at(
    model: &Model,
    layout: Layout,
    scale: impl Into<Scale>,
    logical_x: u32,
) -> usize {
    let scale = scale.into();
    let (start, end, origin) = formula_span(model, layout, scale);
    let view_end = layout.expression.x + layout.expression.width;
    let pointer = (u64::from(logical_x.min(view_end) * scale)).saturating_sub(u64::from(origin));
    let font = formula_font(scale);
    let mut advance = 0u64;
    for index in start..end {
        let next =
            advance + u64::from(font.advance(char::from(model.expression().as_bytes()[index])));
        if pointer * 2 < advance / 64 + next / 64 {
            return index;
        }
        advance = next;
    }
    end
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Tile,
    Capacity,
}

pub fn render_tile(
    model: &Model,
    view: Viewport,
    tile: Rect,
    out: &mut [u32],
) -> Result<(), Error> {
    if tile.width == 0
        || tile.height == 0
        || tile.width > 32
        || tile.height > 8
        || u64::from(tile.x) + u64::from(tile.width) > u64::from(view.width)
        || u64::from(tile.y) + u64::from(tile.height) > u64::from(view.height)
    {
        return Err(Error::Tile);
    }
    let count = (tile.width * tile.height) as usize;
    if out.len() < count {
        return Err(Error::Capacity);
    }
    let mut canvas = Canvas::new(
        GraphicRect::new(tile.x as i32, tile.y as i32, tile.width, tile.height),
        &mut out[..count],
    )
    .map_err(|_| Error::Tile)?;
    let palette = if model.high_contrast() {
        theme::HIGH_CONTRAST
    } else if model.light() {
        theme::ORBITAAL_LIGHT
    } else {
        theme::ORBITAAL_DARK
    };
    canvas.clear(palette.surface);
    let mut paint = Paint {
        canvas,
        scale: view.scale,
        palette,
        light: model.light(),
        high_contrast: model.high_contrast(),
    };
    let layout = Layout::new(view);
    if model.history_focus().is_some() || (layout.split(model) && model.panel_visible()) {
        paint.history(model, layout.panel_layout(model));
        if !layout.split(model) {
            return Ok(());
        }
    }
    let (history, memory) = (layout.history_button(), layout.memory_button());
    if paint.physical(history).intersects(paint.canvas.bounds()) {
        paint.history_summary(model, history);
    }
    if paint.physical(memory).intersects(paint.canvas.bounds()) {
        paint.memory_summary(model, memory);
    }
    let field = paint.physical(layout.expression);
    if field.intersects(paint.canvas.bounds()) {
        paint.formula(model, layout);
    }
    let title = view.scale.font(Size::Title, Weight::Semibold);
    let result_area = paint.physical(layout.result_bounds(view.scale));
    if let Some(answer) = model
        .answer()
        .filter(|_| result_area.intersects(paint.canvas.bounds()))
    {
        let formatted = answer.value.format();
        let result = formatted.as_str();
        let body = view.scale.font(Size::Body, Weight::Semibold);
        let small = view.scale.font(Size::Small, Weight::Regular);
        let room = layout.width * view.scale;
        let fraction = answer.fraction.map(|(n, d)| (n.format(), d.format()));
        // `=` marks the exact value and `~`, as in History, the rounded one.
        let parts = fraction
            .as_ref()
            .map(|(n, d)| ["= ", n.as_str(), "/", d.as_str(), " ~ "]);
        let mut exact = parts.as_ref().map_or(&[][..], |p| p.as_slice());
        let mut exact_width = exact.iter().map(|part| small.measure(part)).sum();
        // Selection and notices replace the status hint. Keep the rounding
        // sign beside the value even when the fraction is absent or too wide.
        if answer.rounded && (exact_width == 0 || body.measure(result) + exact_width > room) {
            exact = &["~ "];
            exact_width = small.measure(exact[0]);
        }
        let font = if title.measure(result) + exact_width <= room {
            title
        } else {
            body
        };
        let value_x = (layout.x + layout.width) * view.scale - font.measure(result);
        if model.result_selected() {
            let mut area = result_area;
            if exact_width != 0 {
                // Copy takes the rounded answer only.
                area.x = (value_x - 2 * view.scale) as i32;
                area.width = font.measure(result) + 2 * view.scale;
            }
            paint.canvas.fill_rect(area, palette.accent_soft);
            paint
                .canvas
                .stroke_rounded_rect(area, 0, 1 * view.scale, palette.accent);
        }
        if exact_width != 0 {
            // An ascent is about one em, so both sizes share a baseline.
            let y = layout.result_y * view.scale + font.em() - small.em();
            let mut x = value_x - exact_width;
            for part in exact {
                paint
                    .canvas
                    .text(x as i32, y as i32, part, small, palette.muted);
                x += small.measure(part);
            }
        }
        let stale = !model.current();
        paint.canvas.text(
            value_x as i32,
            (layout.result_y * view.scale) as i32,
            result,
            font,
            if model.result_selected() && model.high_contrast() {
                0x000000
            } else if stale {
                palette.muted
            } else {
                palette.text
            },
        );
        if stale && !layout.compact {
            paint.text(
                layout.x,
                layout.result_y - 18,
                UI.previous_result(),
                Size::Small,
                Weight::Regular,
                palette.muted,
            );
        }
    }
    let status = model.status();
    let color = match model.notice() {
        Notice::ClipboardCopied => palette.accent,
        Notice::None => palette.muted,
        _ if model.high_contrast() => theme::HIGH_CONTRAST_DANGER,
        _ => mask(token!(paint.light, COLOR_DANGER)),
    };
    paint.notice(layout, status, color);
    let primary_text = mask(token!(paint.light, COLOR_BUTTON_PRIMARY_TEXT));
    for index in 0..LABELS.len() {
        let rect = layout.button(index);
        let physical = paint.physical(rect);
        if !physical.intersects(paint.canvas.bounds()) {
            continue;
        }
        let primary = index == 17;
        let operator = matches!(index, 3 | 8 | 13 | 18);
        let hover = model.history_focus().is_none() && model.hover() == Some(index);
        let pressed = model.history_focus().is_none() && model.pressed() == Some(index);
        let contrast = model.high_contrast();
        let radius = if contrast {
            0
        } else {
            button::RADIUS * view.scale
        };
        if contrast {
            let background = if primary && !hover && !pressed {
                palette.accent
            } else if hover || pressed || operator {
                palette.accent_soft
            } else {
                palette.surface
            };
            paint.canvas.fill_rect(physical, background);
            paint
                .canvas
                .stroke_rounded_rect(physical, 0, 1 * view.scale, palette.border);
        } else {
            paint.keycap(physical, radius, primary, hover, pressed);
        }
        if model.history_focus().is_none() && model.focus() == index + 1 && model.active() {
            let focus = if primary && !contrast {
                primary_text
            } else {
                palette.accent
            };
            paint
                .canvas
                .stroke_rounded_rect(physical, radius, 2 * view.scale, focus);
            if contrast {
                paint.canvas.stroke_rounded_rect(
                    GraphicRect::new(
                        physical.x + (2 * view.scale) as i32,
                        physical.y + (2 * view.scale) as i32,
                        physical.width.saturating_sub(4 * view.scale),
                        physical.height.saturating_sub(4 * view.scale),
                    ),
                    0,
                    2 * view.scale,
                    0,
                );
            }
        }
        let label = key_label(index);
        let font = view.scale.font(Size::Body, Weight::Semibold);
        let x =
            rect.x * view.scale + (rect.width * view.scale).saturating_sub(font.measure(label)) / 2;
        let y = rect.y * view.scale + (rect.height * view.scale).saturating_sub(font.height()) / 2;
        let color = if model.high_contrast() && (primary || hover || pressed || operator) {
            0
        } else if primary {
            primary_text
        } else {
            palette.text
        };
        if font.measure(label) + 4 * view.scale > physical.width {
            // The word that deletes is the only one that can be too long.
            let size = 20 * view.scale;
            let x = physical.x + (physical.width.saturating_sub(size) / 2) as i32;
            let y = physical.y + (physical.height.saturating_sub(size) / 2) as i32;
            let sign = GraphicRect::new(x, y, size, size);
            paint.canvas.symbol(sign, Symbol::Back, color);
            continue;
        }
        paint.canvas.text(x as i32, y as i32, label, font, color);
    }
    Ok(())
}
fn key_label(index: usize) -> &'static str {
    match index {
        3 => "÷",
        8 => "×",
        // The model has no character for the key that deletes one.
        9 => UI.delete(),
        _ => LABELS[index],
    }
}
/// A button of the panel, below its rows.
fn panel_label(model: &Model, id: usize) -> &'static str {
    if id + 1 == model.history_actions() {
        UI.close()
    } else if model.memory_open() {
        [UI.calculator_memory_store(), "M+", "M-", "MC"][id - model.panel_rows()]
    } else {
        UI.calculator_history_clear()
    }
}
/// The lines of a text this wide. `false` when one word is wider.
fn wrap(text: &str, font: Font, width: u32, mut line: impl FnMut(&str)) -> bool {
    let (mut rest, mut whole) = (text, true);
    while !rest.is_empty() {
        let ends = rest.match_indices(' ').map(|(at, _)| at);
        let end = ends
            .chain([rest.len()])
            .take_while(|&end| font.measure(&rest[..end]) <= width)
            .last();
        whole &= end.is_some();
        let end = end.unwrap_or(rest.len());
        line(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    whole
}
struct Paint<'a> {
    canvas: Canvas<'a>,
    scale: Scale,
    palette: Palette,
    light: bool,
    high_contrast: bool,
}
impl Paint<'_> {
    fn physical(&self, rect: Rect) -> GraphicRect {
        let r = rect.physical(self.scale);
        GraphicRect::new(r.x as i32, r.y as i32, r.width, r.height)
    }
    fn keycap(&mut self, r: GraphicRect, radius: u32, primary: bool, hover: bool, pressed: bool) {
        let tile = self.canvas.bounds();
        let end = token!(self.light, COLOR_BUTTON_PRIMARY_BG_END);
        let (start, end) = if pressed {
            (end, end)
        } else if hover {
            (
                token!(self.light, COLOR_BUTTON_PRIMARY_BG_HOVER_START),
                token!(self.light, COLOR_BUTTON_PRIMARY_BG_HOVER_END),
            )
        } else {
            (token!(self.light, COLOR_BUTTON_PRIMARY_BG_START), end)
        };
        let base = if pressed {
            token!(self.light, COLOR_SURFACE_INSET)
        } else if hover {
            token!(self.light, COLOR_HOVER_STRONG)
        } else {
            token!(self.light, COLOR_BUTTON_SECONDARY_BG)
        };
        let rim = token!(self.light, COLOR_RIM_B);
        let highlight = token!(self.light, COLOR_RIM_C);
        let secondary = blend(base, self.palette.surface, (base >> 24) as u8);
        // Horizon .btn.sec uses a 155° highlight fading at 36%. Project
        // along (7, 15) in key-local pixels so tile boundaries disappear.
        let fade = (7 * r.width + 15 * r.height) * 36 / 100;
        for y in r.y.max(tile.y)..(r.y + r.height as i32).min(tile.y + tile.height as i32) {
            let dy = (y - r.y) as u32;
            let row = blend(end, start, (255 * dy / (r.height - 1)) as u8);
            let near_end = dy < radius || dy + radius >= r.height;
            for x in r.x.max(tile.x)..(r.x + r.width as i32).min(tile.x + tile.width as i32) {
                let dx = (x - r.x) as u32;
                let color = if primary {
                    row
                } else if pressed {
                    secondary
                } else {
                    let distance = 7 * dx + 15 * dy;
                    let face = if distance < fade {
                        let alpha = (highlight >> 24) * (fade - distance) / fade;
                        blend(highlight, secondary, alpha as u8)
                    } else {
                        secondary
                    };
                    if dy < 1 * self.scale {
                        blend(rim, face, (rim >> 24) as u8)
                    } else {
                        face
                    }
                };
                // Only the four corner squares can have partial coverage.
                let coverage = if near_end && (dx < radius || dx + radius >= r.width) {
                    rounded_coverage(r, radius, x, y)
                } else {
                    255
                };
                self.canvas.blend_pixel(x, y, color, coverage);
            }
        }
    }
    fn text(&mut self, x: u32, y: u32, text: &str, size: Size, weight: Weight, color: u32) {
        self.canvas.text(
            (x * self.scale) as i32,
            (y * self.scale) as i32,
            text,
            self.scale.font(size, weight),
            color,
        );
    }
    fn small(&mut self, x: u32, y: u32, value: &str, color: u32) {
        self.text(x, y, value, Size::Small, Weight::Regular, color);
    }
    fn heading(&mut self, x: u32, y: u32, value: &str) {
        self.text(x, y, value, Size::Body, Weight::Semibold, self.palette.text);
    }
    fn history_row(&mut self, rect: Rect, model: &Model, id: usize) {
        let r = self.physical(rect);
        let owns_focus = model.history_focus().is_some() == (id < HISTORY_BUTTON);
        let focus = owns_focus
            && model.active()
            && match model.history_focus() {
                Some(row) => row == id,
                None => model.focus() == id + 1,
            };
        let hot = owns_focus && (model.hover() == Some(id) || model.pressed() == Some(id));
        let radius = if self.high_contrast {
            0
        } else {
            row::RADIUS * self.scale
        };
        let (bg, border) = if self.high_contrast {
            (self.palette.surface, self.palette.border)
        } else {
            (
                token!(self.light, COLOR_SURFACE_INSET),
                token!(self.light, COLOR_LINE),
            )
        };
        self.canvas.rounded_rect(r, radius, bg);
        self.canvas.stroke_rounded_rect(
            r,
            radius,
            if focus { 2u32 } else { 1 } * self.scale,
            if focus || hot {
                self.palette.accent
            } else {
                border
            },
        );
    }

    fn history_summary(&mut self, model: &Model, r: Rect) {
        self.history_row(r, model, HISTORY_BUTTON);
        let font = self.scale.font(Size::Small, Weight::Regular);
        let y = r.y + 3;
        let mut x = r.x + 8;
        let right = r.x + r.width - 8;
        let answer = model.calculation(0).map(|(_, a)| a);
        let value = answer.map(|a| a.value.format());
        let label = value
            .as_ref()
            .map_or(UI.calculator_history_empty(), |v| v.as_str());
        let prefix = if answer.is_some_and(|a| a.rounded) {
            "~"
        } else {
            ""
        };
        let left = right.saturating_sub(self.scale.cover(font.measure(label)));
        self.small(x, y, UI.editor_history(), self.palette.text);
        x += self.scale.cover(font.measure(UI.editor_history())) + 8;
        self.small(x, y, "(H)", self.palette.muted);
        x += self.scale.cover(font.measure("(H)")) + 4;
        let offset = self.scale.cover(font.measure(prefix));
        if x + offset <= left {
            self.small(left - offset, y, prefix, self.palette.muted);
            self.small(left, y, label, self.palette.muted);
        }
    }

    fn memory_summary(&mut self, model: &Model, r: Rect) {
        self.history_row(r, model, MEMORY_BUTTON);
        let newest = model.memory_value(0);
        let color = newest.map_or(self.palette.muted, |_| self.palette.text);
        let font = self.scale.font(Size::Small, Weight::Regular);
        let scale = self.scale;
        let width = |text: &str| scale.cover(font.measure(text));
        let mut room = r.width - 16;
        if let Some(answer) = newest {
            let value = answer.value.format();
            let prefix = if answer.rounded { "~" } else { "" };
            let (sign, number) = (width(prefix), width(value.as_str()));
            room = room.saturating_sub(sign + number + 4);
            // A number that does not fit is left out, never cut.
            if width("M") <= room {
                let x = r.x + r.width - 8 - number;
                self.small(x - sign, r.y + 3, prefix, self.palette.muted);
                self.small(x, r.y + 3, value.as_str(), self.palette.muted);
            }
        }
        let label = if width(UI.calculator_memory()) <= room {
            UI.calculator_memory()
        } else {
            "M"
        };
        self.small(r.x + 8, r.y + 3, label, color);
    }

    fn history(&mut self, model: &Model, layout: Layout) {
        let count = model.panel_rows();
        let memory = model.memory_open();
        let (title, empty) = if memory {
            (UI.calculator_memory(), UI.calculator_memory_empty())
        } else {
            (UI.editor_history(), UI.calculator_history_empty())
        };
        let p = self.palette;
        // In a low window the buttons need this row, and name what is shown.
        if !layout.low || model.history_actions() == 1 {
            self.heading(layout.x, 1, title);
        }
        if model.clearing_history() {
            let clear = layout.warning(UI.sheets_no_undo(), |y, line| {
                self.small(layout.x + 8, y, line, p.text);
            });
            let close = layout.history_action(model, 1);
            for (id, r) in [clear, close].into_iter().enumerate() {
                self.history_row(r, model, id);
                self.small(r.x + 12, r.y + 3, panel_label(model, id), p.text);
            }
            return;
        }
        if count == 0 {
            self.heading(layout.x + 8, 44, empty);
            // Longer than one line in some languages.
            let font = self.scale.font(Size::Small, Weight::Regular);
            let (room, mut y) = ((layout.width - 8) * self.scale, 70);
            wrap(UI.calculator_history_session(), font, room, |line| {
                self.small(layout.x + 8, y, line, p.muted);
                y += 18;
            });
        }
        for id in 0..model.history_actions() {
            let r = layout.history_action(model, id);
            if !self.physical(r).intersects(self.canvas.bounds()) {
                continue;
            }
            self.history_row(r, model, id);
            let x = r.x + 12;
            let row = if memory {
                model.memory_value(id).map(|answer| ("", answer))
            } else {
                model.calculation(id)
            };
            let Some((formula, answer)) = row else {
                self.small(x, r.y + 3, panel_label(model, id), p.text);
                continue;
            };
            let value = answer.value.format();
            let stacked = r.height >= 48 && !memory;
            let y = match r.height {
                _ if stacked => r.y + r.height / 2 - 22,
                ..22 => r.y - 2,
                height => r.y + height / 2 - 11,
            };
            let body = self.scale.font(Size::Body, Weight::Semibold);
            let offset = if answer.rounded {
                self.heading(x, y, "~");
                self.scale.cover(body.measure("~"))
            } else {
                0
            };
            self.heading(x + offset, y, value.as_str());
            let left = if stacked {
                x
            } else {
                x + offset + self.scale.cover(body.measure(value.as_str())) + 10
            };
            let top = if stacked { y + 24 } else { y + 2 };
            let font = self.scale.font(Size::Small, Weight::Regular);
            let room = (r.x + r.width - 12).saturating_sub(left) * self.scale;
            let mut end = formula.len();
            if font.measure(formula) > room {
                let dots = font.measure("...");
                end = 0;
                let mut advance = 0;
                for ch in formula.chars() {
                    advance += font.advance(ch);
                    if advance.div_ceil(64) + dots > room {
                        break;
                    }
                    end += ch.len_utf8();
                }
                if room >= dots {
                    self.small(
                        left + self.scale.cover(font.measure(&formula[..end])),
                        top,
                        "...",
                        p.muted,
                    );
                }
            }
            self.small(left, top, &formula[..end], p.muted);
        }
    }

    fn formula(&mut self, model: &Model, layout: Layout) {
        let font = formula_font(self.scale);
        let (start, end, origin) = formula_span(model, layout, self.scale);
        let bounds = self.physical(layout.expression);
        let radius = if self.high_contrast {
            0
        } else {
            field::RADIUS * self.scale
        };
        if !self.high_contrast {
            self.canvas
                .rounded_rect(bounds, radius, token!(self.light, COLOR_SURFACE_INSET));
        }
        let border = if model.history_focus().is_none() && model.active() && model.focus() == 0 {
            self.palette.accent
        } else if self.high_contrast {
            self.palette.border
        } else {
            token!(self.light, HORIZON_LINE_STRONG)
        };
        self.canvas
            .stroke_rounded_rect(bounds, radius, 1 * self.scale, border);
        let top = layout.expression.y * self.scale;
        let height = layout.expression.height * self.scale;
        let line_height = font.height().min(height - 8 * self.scale);
        let line_y = top + (height - line_height) / 2;
        let selection = model.selection();
        let mut advance = 0u64;
        let mut caret = 0u32;
        for index in start..end {
            let next =
                advance + u64::from(font.advance(char::from(model.expression().as_bytes()[index])));
            if index == model.caret() {
                caret = (advance / 64) as u32;
            }
            if selection.contains(&index) {
                self.canvas.fill_rect(
                    GraphicRect::new(
                        (origin + (advance / 64) as u32) as i32,
                        line_y as i32,
                        ((next / 64) - (advance / 64)) as u32,
                        line_height,
                    ),
                    self.palette.accent_soft,
                );
            }
            advance = next;
        }
        if model.caret() == end {
            caret = (advance / 64) as u32;
        }
        let value = &model.expression()[start..end];
        let y = top + height.saturating_sub(font.height()) / 2;
        let label = self.scale.font(Size::Small, Weight::Regular);
        let label_x = layout.x + field::INSET;
        if !layout.compact
            || (label_x + 12) * self.scale
                + label.measure(UI.calculator_expression())
                + font.measure("0")
                <= origin
        {
            let label_y = if layout.compact {
                top + (height - label.height()) / 2
            } else {
                top + self.scale * 2
            };
            self.canvas.text(
                (label_x * self.scale) as i32,
                label_y as i32,
                UI.calculator_expression(),
                label,
                self.palette.muted,
            );
        }
        if value.is_empty() {
            self.canvas.text(
                (origin - font.measure("0")) as i32,
                y as i32,
                "0",
                font,
                self.palette.muted,
            );
        } else if !self.high_contrast {
            self.canvas
                .text(origin as i32, y as i32, value, font, self.palette.text);
        } else {
            let mut glyph_x = i64::from(origin) * 64;
            for (relative, ch) in value.char_indices() {
                let selected = selection.contains(&(start + relative));
                let color = if self.high_contrast && selected {
                    0
                } else {
                    self.palette.text
                };
                let mut encoded = [0; 4];
                self.canvas.text(
                    (glyph_x / 64) as i32,
                    y as i32,
                    ch.encode_utf8(&mut encoded),
                    font,
                    color,
                );
                glyph_x += i64::from(font.advance(ch));
            }
        }
        if model.history_focus().is_none()
            && model.focus() == 0
            && model.active()
            && !model.result_selected()
        {
            self.canvas.fill_rect(
                GraphicRect::new(
                    (origin + caret) as i32,
                    line_y as i32,
                    1 * self.scale,
                    line_height,
                ),
                if self.high_contrast && selection.contains(&model.caret()) {
                    0
                } else {
                    self.palette.text
                },
            );
        }
    }
    fn notice(&mut self, layout: Layout, value: &str, color: u32) {
        let font = self.scale.font(Size::Small, Weight::Regular);
        let area = self.physical(layout.status_bounds(self.scale));
        if value.is_empty() || !area.intersects(self.canvas.bounds()) {
            return;
        }
        let text = fitting_notice(value, font, area.width, area.height);
        let mut y = area.y;
        wrap(text, font, area.width, |line| {
            self.canvas.text(area.x, y, line, font, color);
            y += font.height() as i32;
        });
    }
}

/// Show only complete sentences, including when a single word is too wide.
fn fitting_notice(value: &str, font: Font, width: u32, height: u32) -> &str {
    let lines = height / font.height();
    let ends = value.match_indices(". ").map(|(at, _)| at + 1);
    let fits = |end: &usize| {
        let mut count = 0;
        wrap(&value[..*end], font, width, |_| count += 1) && count <= lines
    };
    &value[..ends
        .chain([value.len()])
        .take_while(fits)
        .last()
        .unwrap_or(0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_never_extend_past_the_last_whole_sentence_that_fits() {
        let font = Font::new(Size::Small, Weight::Regular, false);
        let width = font.measure("Saved.");
        let height = font.height();
        assert_eq!(
            fitting_notice("Saved. More information.", font, width, height),
            "Saved."
        );
        assert_eq!(fitting_notice("Saved.", font, width - 1, height), "");
        assert_eq!(fitting_notice("Saved.", font, width, height - 1), "");
    }

    #[test]
    fn four_line_warning_moves_clear_below_the_last_line() {
        let layout = Layout::new(Viewport::new(320, LOW, 1).unwrap());
        let mut lines = 0;
        let clear = layout.warning(
            concat!(
                "This change cannot be undone. This change cannot be undone. ",
                "This change cannot be undone. This change cannot be undone."
            ),
            |_, _| lines += 1,
        );
        assert_eq!(lines, 4);
        assert!(clear.y >= 44 + 4 * 18);
        assert!(clear.y + clear.height <= LOW);
    }
}
