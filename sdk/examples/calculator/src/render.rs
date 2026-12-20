//! Bounded Orbital v2 calculator surface. The immutable proportional UI atlas is
//! shared with the compositor; no parser, device, allocator or model mutation.
use crate::model::{Model, Notice, LABELS};
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_graphics::theme::{self, Palette};
use nieuw_os_graphics::tokens::{
    component::{button, field, horizon_calculator as calculator},
    dark, light,
};
use nieuw_os_graphics::{blend, rounded_coverage, Canvas, Font, Rect as GraphicRect, Size, Weight};

// Field first, then the Horizon grid. Index by stable focus ID so pointer,
// damage and keyboard traversal all use the same positions.
pub(crate) const TAB_POSITION: [usize; 21] = [
    0, 5, 6, 7, 8, 1, 9, 10, 11, 12, 4, 13, 14, 15, 16, 2, 17, 18, 19, 20, 3,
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
        // The small 2x surface still needs five rows and a separate,
        // selectable result with room for notices above the keypad.
        let (field_height, grid_y, gap, bottom) = match h {
            ..264 => (26, 96, 2, 8),
            264..360 => (field::HEIGHT, 108, 4, 8),
            _ => (calculator::FIELD_HEIGHT, 158, calculator::GAP, 12),
        };
        let expression = Rect {
            x,
            y: if compact { 8 } else { 12 },
            width,
            height: field_height,
        };
        let result_y = expression.y + field_height + if compact { 4 } else { 22 };
        let status_y = result_y + 34;
        let button_height = ((h - bottom - grid_y - 4 * gap) / 5).min(calculator::KEY_HEIGHT);
        Self {
            expression,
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
        if model.result_selected() {
            paint.canvas.fill_rect(result_area, palette.accent_soft);
            paint
                .canvas
                .stroke_rounded_rect(result_area, 0, view.scale, palette.accent);
        }
        let formatted = answer.value.format();
        let result = formatted.as_str();
        let body = Font::new(Size::Body, Weight::Semibold, view.scale == 2);
        let font = if title.measure(result) <= layout.width * view.scale {
            title
        } else {
            body
        };
        let stale = !model.current();
        let value_x = (layout.x + layout.width) * view.scale - font.measure(result);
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
