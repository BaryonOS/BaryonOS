//! Bounded Orbital v2 calculator surface. The immutable proportional UI atlas is
//! shared with the compositor; no parser, device, allocator or model mutation.
use crate::model::{Model, Notice, HISTORY_BUTTON, LABELS};
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_graphics::theme::{self, Palette};
use nieuw_os_graphics::tokens::{
    component::{button, field, horizon_calculator as calculator, row},
    dark, light,
};
use nieuw_os_graphics::{blend, rounded_coverage, Canvas, Font, Rect as GraphicRect, Size, Weight};

// Field first, then the Horizon grid. Index by stable focus ID so pointer,
// damage and keyboard traversal all use the same positions.
pub(crate) const TAB_POSITION: [usize; 21] = [
    0, 5, 6, 7, 8, 1, 9, 10, 11, 12, 4, 13, 14, 15, 16, 2, 17, 18, 19, 20, 3,
];

/// These four are not in the shared catalogue yet.
fn own(english: &'static str, dutch: &'static str) -> &'static str {
    if UI.language_tag == "nl" {
        dutch
    } else {
        english
    }
}
fn expression() -> &'static str {
    own("Expression", "Berekening")
}
fn empty() -> &'static str {
    own("No calculations yet", "Nog niets berekend")
}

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
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    width: u32,
    height: u32,
    scale: u32,
}
impl Viewport {
    pub const fn width(self) -> u32 {
        self.width
    }
    pub const fn height(self) -> u32 {
        self.height
    }
    pub const fn scale(self) -> u32 {
        self.scale
    }
    pub fn new(width: u32, height: u32, scale: u32) -> Option<Self> {
        if !matches!(scale, 1 | 2)
            || width > 1920
            || height > 1080
            || width / scale < 320
            || height / scale < 240
        {
            None
        } else {
            Some(Self {
                width,
                height,
                scale,
            })
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub expression: Rect,
    pub history: Rect,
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
        let x = (w - width) / 2;
        // The narrow app stacks History below the grid. Even 320x240 keeps
        // five 24px keys, a selectable result and a separate notice line.
        let history = Rect {
            x,
            y: h - 24,
            width,
            height: 24,
        };
        let (y, field_height, grid_y, gap) = match h {
            ..268 => (6, 26, 88, 2),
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
        let status_y = result_y + 34;
        let button_height = ((history.y - grid_y - 4 * gap) / 5).min(calculator::KEY_HEIGHT);
        Self {
            expression,
            history,
            title_y: pad,
            result_y,
            status_y,
            grid_y,
            gap,
            button_width: (width - 3 * gap) / 4,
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
        let edge = |i| self.x + i * (self.width + self.gap) / 4;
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
    pub fn history_action(self, model: &Model, index: usize) -> Rect {
        let count = model.recent_count();
        if index >= model.history_actions() {
            Rect::default()
        } else if index < count {
            let height = ((self.history.y - self.history.height) / count as u32).min(70);
            Rect {
                y: self.history.height + index as u32 * height,
                height,
                ..self.history
            }
        } else if index == count && count != 0 {
            self.history
        } else {
            Rect {
                x: self.x + self.width - 80,
                y: 0,
                width: 80,
                height: self.history.height,
            }
        }
    }
    pub fn result_bounds(self, scale: u32) -> Rect {
        Rect {
            x: self.x,
            y: self
                .result_y
                .saturating_sub(18)
                .max(self.expression.y + self.expression.height),
            width: self.width,
            height: Font::new(Size::Title, Weight::Semibold, scale == 2)
                .height()
                .div_ceil(scale.max(1))
                + if self.compact { 4 } else { 18 },
        }
    }
    pub fn status_bounds(self, scale: u32) -> Rect {
        Rect {
            x: self.x,
            y: self.status_y,
            width: self.width,
            height: Font::new(Size::Small, Weight::Regular, scale == 2)
                .height()
                .div_ceil(scale.max(1)),
        }
    }
}
/// Compatibility metric for legacy callers; editable formula hit testing must
/// use expression_caret_at, whose positions follow the actual glyph advances.
pub fn character_width(scale: u32) -> u32 {
    formula_font(scale).measure("0").div_ceil(scale.max(1))
}
fn formula_font(scale: u32) -> Font {
    Font::new(Size::Body, Weight::Regular, scale == 2)
}
fn available_formula_width(layout: Layout, scale: u32) -> u64 {
    u64::from(layout.expression.width.saturating_sub(2 * field::INSET + 1) * scale)
}
/// The expression is bounded ASCII. Keep the caret inside the same viewport
/// used for rendering, selection and pointer hit testing, without mono cells.
pub fn expression_start(model: &Model, layout: Layout, scale: u32) -> usize {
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
fn formula_span(model: &Model, layout: Layout, scale: u32) -> (usize, usize, u32) {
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
pub fn expression_caret_at(model: &Model, layout: Layout, scale: u32, logical_x: u32) -> usize {
    let (start, end, origin) = formula_span(model, layout, scale);
    let pointer = (u64::from(logical_x) * u64::from(scale)).saturating_sub(u64::from(origin));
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
    if model.history_focus().is_some() {
        paint.history(model, layout);
        return Ok(());
    }
    if paint
        .physical(layout.history)
        .intersects(paint.canvas.bounds())
    {
        paint.history_summary(model, layout.history);
    }
    let field = paint.physical(layout.expression);
    if field.intersects(paint.canvas.bounds()) {
        paint.formula(model, layout);
    }
    let title = Font::new(Size::Title, Weight::Semibold, view.scale == 2);
    let result_area = paint.physical(layout.result_bounds(view.scale));
    if let Some(answer) = model
        .answer()
        .filter(|_| result_area.intersects(paint.canvas.bounds()))
    {
        let formatted = answer.value.format();
        let result = formatted.as_str();
        let body = Font::new(Size::Body, Weight::Semibold, view.scale == 2);
        let small = Font::new(Size::Small, Weight::Regular, view.scale == 2);
        let room = layout.width * view.scale;
        let fraction = answer.fraction.map(|(n, d)| (n.format(), d.format()));
        // `=` marks the exact value and `~`, as in History, the rounded one.
        let exact = fraction
            .as_ref()
            .map_or([""; 5], |(n, d)| ["= ", n.as_str(), "/", d.as_str(), " ~ "]);
        let mut exact_width = exact.iter().map(|part| small.measure(part)).sum();
        if body.measure(result) + exact_width > room {
            exact_width = 0; // Never cut: without room there is no fraction.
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
                .stroke_rounded_rect(area, 0, view.scale, palette.accent);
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
                UI.previous_result,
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
    for (index, original_label) in LABELS.iter().enumerate() {
        // The model has no character for the key that deletes one.
        let original_label = &if original_label.is_empty() {
            UI.delete
        } else {
            original_label
        };
        let rect = layout.button(index);
        let physical = paint.physical(rect);
        if !physical.intersects(paint.canvas.bounds()) {
            continue;
        }
        let primary = index == 17;
        let operator = matches!(index, 3 | 8 | 13 | 18);
        let hover = model.hover() == Some(index);
        let pressed = model.pressed() == Some(index);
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
                .stroke_rounded_rect(physical, 0, view.scale, palette.border);
        } else {
            paint.keycap(physical, radius, primary, hover, pressed);
        }
        if model.focus() == index + 1 && model.active() {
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
        let label = match index {
            3 => "÷",
            8 => "×",
            _ => original_label,
        };
        let font = Font::new(Size::Body, Weight::Semibold, view.scale == 2);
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
        paint.canvas.text(x as i32, y as i32, label, font, color);
    }
    Ok(())
}
struct Paint<'a> {
    canvas: Canvas<'a>,
    scale: u32,
    palette: Palette,
    light: bool,
    high_contrast: bool,
}
impl Paint<'_> {
    fn physical(&self, rect: Rect) -> GraphicRect {
        GraphicRect::new(
            (rect.x * self.scale) as i32,
            (rect.y * self.scale) as i32,
            rect.width * self.scale,
            rect.height * self.scale,
        )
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
            for x in r.x.max(tile.x)..(r.x + r.width as i32).min(tile.x + tile.width as i32) {
                let color = if primary {
                    row
                } else if pressed {
                    secondary
                } else {
                    let distance = 7 * (x - r.x) as u32 + 15 * dy;
                    let alpha = (highlight >> 24) * fade.saturating_sub(distance) / fade;
                    let face = blend(highlight, secondary, alpha as u8);
                    if dy < self.scale {
                        blend(rim, face, (rim >> 24) as u8)
                    } else {
                        face
                    }
                };
                self.canvas
                    .blend_pixel(x, y, color, rounded_coverage(r, radius, x, y));
            }
        }
    }
    fn text(&mut self, x: u32, y: u32, text: &str, size: Size, weight: Weight, color: u32) {
        self.canvas.text(
            (x * self.scale) as i32,
            (y * self.scale) as i32,
            text,
            Font::new(size, weight, self.scale == 2),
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
        let focus = model.active() && model.history_focus() == Some(id);
        let hot = model.hover() == Some(id) || model.pressed() == Some(id);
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
            if focus { 2 } else { 1 } * self.scale,
            if focus || hot {
                self.palette.accent
            } else {
                border
            },
        );
    }

    fn history_summary(&mut self, model: &Model, r: Rect) {
        self.history_row(r, model, HISTORY_BUTTON);
        let font = Font::new(Size::Small, Weight::Regular, self.scale == 2);
        let y = r.y + 3;
        let mut x = r.x + 8;
        let right = r.x + r.width - 8;
        let answer = model.calculation(0).map(|(_, a)| a);
        let value = answer.map(|a| a.value.format());
        let label = value.as_ref().map_or(empty(), |v| v.as_str());
        let prefix = if answer.is_some_and(|a| a.rounded) {
            "~"
        } else {
            ""
        };
        let left = right - font.measure(label).div_ceil(self.scale);
        self.small(x, y, UI.editor_history, self.palette.text);
        x += font.measure(UI.editor_history).div_ceil(self.scale) + 8;
        self.small(x, y, "(H)", self.palette.muted);
        x += font.measure("(H)").div_ceil(self.scale) + 4;
        let offset = font.measure(prefix).div_ceil(self.scale);
        if x + offset <= left {
            self.small(left - offset, y, prefix, self.palette.muted);
            self.small(left, y, label, self.palette.muted);
        }
    }

    fn history(&mut self, model: &Model, layout: Layout) {
        let count = model.recent_count();
        let p = self.palette;
        self.heading(layout.x, 1, UI.editor_history);
        if count == 0 {
            self.heading(layout.x + 12, 44, empty());
            self.small(
                layout.x + 12,
                70,
                own(
                    "Results stay in this session.",
                    "Resultaten blijven in deze sessie.",
                ),
                p.muted,
            );
        }
        for id in 0..model.history_actions() {
            let r = layout.history_action(model, id);
            if !self.physical(r).intersects(self.canvas.bounds()) {
                continue;
            }
            self.history_row(r, model, id);
            let x = r.x + 12;
            let Some((formula, answer)) = model.calculation(id) else {
                let label = if count != 0 && id == count {
                    own("Clear history", "Geschiedenis wissen")
                } else {
                    UI.close
                };
                self.small(x, r.y + 3, label, p.text);
                continue;
            };
            let value = answer.value.format();
            let stacked = r.height >= 48;
            let y = r.y + (r.height - if stacked { 44 } else { 22 }) / 2;
            let body = Font::new(Size::Body, Weight::Semibold, self.scale == 2);
            let offset = if answer.rounded {
                self.heading(x, y, "~");
                body.measure("~").div_ceil(self.scale)
            } else {
                0
            };
            self.heading(x + offset, y, value.as_str());
            let left = if stacked {
                x
            } else {
                x + offset + body.measure(value.as_str()).div_ceil(self.scale) + 10
            };
            let top = if stacked { y + 24 } else { y + 2 };
            let font = Font::new(Size::Small, Weight::Regular, self.scale == 2);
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
                        left + font.measure(&formula[..end]).div_ceil(self.scale),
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
        let border = if model.active() && model.focus() == 0 {
            self.palette.accent
        } else if self.high_contrast {
            self.palette.border
        } else {
            token!(self.light, HORIZON_LINE_STRONG)
        };
        self.canvas
            .stroke_rounded_rect(bounds, radius, self.scale, border);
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
        let label = Font::new(Size::Small, Weight::Regular, self.scale == 2);
        let label_x = layout.x + field::INSET;
        if !layout.compact
            || (label_x + 12) * self.scale + label.measure(expression()) + font.measure("0")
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
                expression(),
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
        if model.focus() == 0 && model.active() && !model.result_selected() {
            self.canvas.fill_rect(
                GraphicRect::new(
                    (origin + caret) as i32,
                    line_y as i32,
                    self.scale,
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
        let font = Font::new(Size::Small, Weight::Regular, self.scale == 2);
        let area = self.physical(layout.status_bounds(self.scale));
        if value.is_empty() || !area.intersects(self.canvas.bounds()) {
            return;
        }
        let mut end = 0;
        for (index, ch) in value.char_indices() {
            if font.measure(&value[..index + ch.len_utf8()]) > layout.width * self.scale {
                break;
            }
            end = index + ch.len_utf8();
        }
        self.canvas.text(
            (layout.x * self.scale) as i32,
            (layout.status_y * self.scale) as i32,
            &value[..end],
            font,
            color,
        );
    }
}
