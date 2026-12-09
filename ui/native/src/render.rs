//! Scalar private-RAM tiles. No framebuffer mapping, device I/O or syscall.
use crate::{
    controller::{DocumentTool, Error as UiError, Focus, Screen, Status, View},
    design as d, text, Rect, Scale, Viewport, TILE_HEIGHT, TILE_WIDTH,
};
use nieuw_os_graphics::theme::{self, Palette};
use nieuw_os_graphics::{Canvas, Font, Icon, Rect as GraphicRect, Size, Weight};

pub const MAX_TEXT_ROWS: usize = 48;
/// Fixed material nodes, pagination controls and one entry per domain object.
pub const MAX_SEMANTIC_NODES: usize = 24 + volume_core::PER_DOMAIN;
// Shell glass on the dark desktop. Kept here: only the shell draws on wallpaper.
const GLASS: u32 = 0x0b1a24;
const GLASS_RAISED: u32 = 0x1c3441;
const GLASS_HOVER: u32 = 0x2a4a58;
const GLASS_EDGE: u32 = 0x35525e;
const SHELL_MUTED: u32 = 0xb8cbd6;
const INK: u32 = 0xf1f7f8;
const SHELL_DANGER: u32 = 0xffa494;
/// Mint for "stays on this device": readable on glass (AA at small size).
const PRIVATE: u32 = 0x8fdcc4;

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub new: Rect,
    pub refresh: Rect,
    pub back: Rect,
    pub save: Rect,
    pub tool: Rect,
    pub context_menu: Rect,
    pub editor: Rect,
    pub status: Rect,
    pub search: Rect,
    pub filter: Rect,
    pub rename: Rect,
    pub organize: Rect,
    pub history: Rect,
    pub workspace_panel: Rect,
    pub form_input: Rect,
    pub form_confirm: Rect,
    pub form_cancel: Rect,
    /// Deleted only: "Terugzetten" beside "Definitief wissen" above Terug.
    pub form_restore: Rect,
    pub preview: Rect,
    pub list_bottom: u32,
    pub list_top: u32,
    pub title_y: u32,
    pub list_previous: Rect,
    pub list_next: Rect,
    pub modal: Rect,
    pub modal_save: Rect,
    pub modal_cancel: Rect,
    pub modal_discard: Rect,
    /// Material "Recent verwijderd" button in the bottom-right corner of the
    /// list area, so it reads after the rows and paging (FR-O03 Tab order).
    pub recently_deleted: Rect,
    width: u32,
    height: u32,
    content_left: u32,
    sidebar_width: u32,
    scale: Scale,
}
impl Layout {
    pub fn new(viewport: Viewport) -> Self {
        let width = viewport.logical_width();
        let height = viewport.logical_height();
        let compact = height < 360;
        let controls_y = if compact { 48 } else { 80 };
        let sidebar_width = if width >= 960 {
            208
        } else if width >= 720 {
            168
        } else {
            0
        };
        let content_left = if sidebar_width > 0 {
            sidebar_width + 24
        } else {
            d::PAD
        };
        let button_width = (width - 2 * d::PAD - 2 * d::SPACE) / 2;
        let modal = Rect {
            x: d::PAD,
            y: (height - 208) / 2,
            width: width - 2 * d::PAD,
            height: 208,
        };
        let modal_button = (modal.width - 40) / 2;
        let panel = Rect {
            x: 16,
            y: 16,
            width: width - 32,
            height: height - 80,
        };
        let short = height < 360;
        let form_y = panel.y + if short { 44 } else { 100 };
        let footer_y = panel.y + panel.height - 48;
        Self {
            search: Rect {
                x: content_left,
                y: if compact { 96 } else { 140 },
                width: width - content_left - d::PAD - 136,
                height: 44,
            },
            filter: Rect {
                x: width - d::PAD - 128,
                y: if compact { 96 } else { 140 },
                width: 128,
                height: 44,
            },
            rename: Rect {
                x: 136,
                y: d::PAD,
                width: 120,
                height: 44,
            },
            organize: Rect {
                x: 264,
                y: d::PAD,
                width: 104,
                height: 44,
            },
            history: Rect {
                x: 376,
                y: d::PAD,
                width: 132,
                height: 44,
            },
            workspace_panel: panel,
            form_input: Rect {
                x: panel.x + 16,
                y: form_y,
                width: panel.width - 32,
                height: 44,
            },
            form_confirm: Rect {
                x: panel.x + panel.width / 2 + 4,
                y: footer_y,
                width: panel.width / 2 - 20,
                height: 44,
            },
            form_cancel: Rect {
                x: panel.x + 16,
                y: footer_y,
                width: panel.width / 2 - 20,
                height: 44,
            },
            form_restore: Rect::default(),
            preview: Rect {
                x: panel.x + 16,
                y: panel.y + 164,
                width: panel.width - 32,
                height: panel.height.saturating_sub(232),
            },
            new: Rect {
                x: content_left,
                y: controls_y,
                width: if width >= 560 { 164 } else { button_width },
                height: d::CONTROL_HEIGHT,
            },
            refresh: Rect {
                x: content_left
                    + if width >= 560 {
                        176
                    } else {
                        button_width + 2 * d::SPACE
                    },
                y: controls_y,
                width: if width >= 560 { 44 } else { button_width },
                height: d::CONTROL_HEIGHT,
            },
            back: Rect {
                x: d::PAD,
                y: d::PAD,
                width: if width < 480 { 44 } else { 100 },
                height: d::CONTROL_HEIGHT,
            },
            save: Rect {
                x: width - d::PAD - if width < 480 { 100 } else { 112 },
                y: d::PAD,
                width: if width < 480 { 100 } else { 112 },
                height: d::CONTROL_HEIGHT,
            },
            tool: Rect {
                x: d::PAD + if width < 480 { 52 } else { 112 },
                y: d::PAD,
                width: if width < 480 { 108 } else { 156 },
                height: d::CONTROL_HEIGHT,
            },
            context_menu: Rect {
                x: width - d::PAD - 44,
                y: 68,
                width: 44,
                height: 44,
            },
            editor: Rect {
                x: d::PAD,
                y: if compact { 112 } else { 160 },
                width: width - 2 * d::PAD,
                height: height - if compact { 176 } else { 224 },
            },
            status: Rect {
                x: content_left,
                y: height - if compact { 24 } else { 48 },
                width: width - content_left - d::PAD,
                height: if compact { 24 } else { 48 },
            },
            list_bottom: height - if compact { 24 } else { 56 },
            list_top: if compact { 144 } else { 204 },
            title_y: if compact { 16 } else { 20 },
            list_previous: Rect {
                x: width - d::PAD - 96,
                y: if compact { 4 } else { 20 },
                width: 44,
                height: 44,
            },
            list_next: Rect {
                x: width - d::PAD - 44,
                y: if compact { 4 } else { 20 },
                width: 44,
                height: 44,
            },
            modal,
            modal_save: Rect {
                x: modal.x + 16,
                y: modal.y + 104,
                width: modal_button,
                height: d::CONTROL_HEIGHT,
            },
            modal_cancel: Rect {
                x: modal.x + 24 + modal_button,
                y: modal.y + 104,
                width: modal_button,
                height: d::CONTROL_HEIGHT,
            },
            modal_discard: Rect {
                x: modal.x + 16,
                y: modal.y + 156,
                width: modal.width - 32,
                height: d::CONTROL_HEIGHT,
            },
            recently_deleted: Rect {
                x: width - d::PAD - if width >= 560 { 168 } else { 104 },
                y: height - if compact { 24 } else { 56 } - d::CONTROL_HEIGHT,
                width: if width >= 560 { 168 } else { 104 },
                height: d::CONTROL_HEIGHT,
            },
            width,
            height,
            content_left,
            sidebar_width,
            scale: viewport.scale(),
        }
    }
    pub fn for_screen(viewport: Viewport, screen: Screen) -> Self {
        let mut layout = Self::new(viewport);
        if viewport.logical_width() >= 700 {
            layout.rename.x = d::PAD;
            layout.organize.x = d::PAD + 128;
            layout.history.x = d::PAD + 240;
            layout.rename.y = 80;
            layout.organize.y = 80;
            layout.history.y = 80;
            if viewport.logical_width() >= 784 && viewport.logical_height() < 360 {
                // The title moves to the top row (`editor_title`), so the editor
                // starts under the Rename row and keeps one full text line.
                let bottom = layout.editor.y + layout.editor.height;
                layout.editor.y = layout.rename.y + layout.rename.height + 8;
                layout.editor.height = bottom
                    .saturating_sub(layout.editor.y)
                    .max(32 + d::LINE_HEIGHT);
            } else {
                // shortcut: at 700..783 and heights below 288 this still leaves
                // no full text line; those frames are frozen by the UI/UX ruling
                // until a follow-up may change them.
                layout.editor.y += 56;
                layout.editor.height = layout.editor.height.saturating_sub(56);
            }
        }
        let (width, height) = (viewport.logical_width(), viewport.logical_height());
        let compact = height < 360;
        let max = match screen {
            Screen::Rename | Screen::ConfirmPurge => 272,
            Screen::Organize => 328,
            _ => 464,
        };
        let pw = (width - if compact { 16 } else { 32 }).min(760);
        let ph = (height - if compact { 48 } else { 80 }).min(max);
        let panel = Rect {
            x: (width - pw) / 2,
            y: (height - 48 - ph) / 2,
            width: pw,
            height: ph,
        };
        layout.workspace_panel = panel;
        layout.form_input = Rect {
            x: panel.x + 16,
            y: panel.y + if compact { 36 } else { 100 },
            width: panel.width - 32,
            height: 44,
        };
        layout.form_confirm = Rect {
            x: panel.x + panel.width / 2 + 4,
            y: panel.y + panel.height - 48,
            width: panel.width / 2 - 20,
            height: 44,
        };
        layout.form_cancel = Rect {
            x: panel.x + 16,
            y: panel.y + panel.height - 48,
            width: panel.width / 2 - 20,
            height: 44,
        };
        if screen == Screen::Deleted {
            // Two-row footer: the selection's actions, then Terug at full width.
            layout.form_restore = Rect {
                y: layout.form_cancel.y - 48,
                ..layout.form_cancel
            };
            layout.form_confirm.y -= 48;
            layout.form_cancel.width = panel.width - 32;
        }
        layout.preview = Rect {
            x: panel.x + 16,
            y: panel.y + if compact { 92 } else { 164 },
            width: panel.width - 32,
            height: panel.height.saturating_sub(if compact { 164 } else { 232 }),
        };
        layout
    }
    pub fn collection_slot(self, index: usize) -> Rect {
        let gap = 8;
        let width = (self.workspace_panel.width - 32 - 3 * gap) / 4;
        Rect {
            x: self.workspace_panel.x + 16 + index as u32 * (width + gap),
            y: self.form_input.y + if self.height < 360 { 48 } else { 52 },
            width,
            height: 44,
        }
    }
    pub fn filter_slot(self, index: usize) -> Rect {
        let columns = if self.height < 360 { 3 } else { 2 };
        let width = (self.workspace_panel.width - 32 - (columns - 1) * 8) / columns;
        Rect {
            x: self.workspace_panel.x + 16 + (index as u32 % columns) * (width + 8),
            y: self.workspace_panel.y + 52 + (index as u32 / columns) * 48,
            width,
            height: 44,
        }
    }
    pub fn history_slot(self, selector: usize) -> Rect {
        let width = (self.workspace_panel.width - 40) / 2;
        Rect {
            x: self.workspace_panel.x + 16 + (selector.saturating_sub(1) as u32) * (width + 8),
            y: self.workspace_panel.y + if self.height < 360 { 40 } else { 100 },
            width,
            height: 44,
        }
    }
    /// One "Recent verwijderd" row per line between the heading and the footer.
    pub fn deleted_slot(self, row: usize) -> Rect {
        Rect {
            x: self.workspace_panel.x + 16,
            y: self.workspace_panel.y + if self.height < 360 { 40 } else { 100 } + row as u32 * 48,
            width: self.workspace_panel.width - 32,
            height: 44,
        }
    }
    pub fn deleted_rows(self) -> usize {
        let top = self.deleted_slot(0).y;
        ((self.form_confirm.y.saturating_sub(top) + 4) / 48).max(1) as usize
    }
    pub fn text_font(self) -> Font {
        Font::new(Size::Body, Weight::Regular, self.scale == Scale::Percent200)
    }
    pub fn text_metrics(self) -> text::Proportional {
        text::Proportional::new(
            self.text_font(),
            self.editor.width.saturating_sub(40) * self.scale.factor(),
        )
    }
    pub fn text_left(self) -> u32 {
        self.editor.x + 20
    }
    /// The document title on the editor screens: origin, usable width and
    /// line height, in logical pixels.
    pub fn editor_title(self) -> Rect {
        let compact = self.height < 360;
        let size = if compact { Size::Body } else { Size::Title };
        let line = Font::new(size, Weight::Semibold, self.scale == Scale::Percent200).height()
            / self.scale.factor();
        if compact && self.width >= 784 {
            // Between Tool and Save on the top row, clear of the Rename row.
            let x = self.tool.x + self.tool.width + 12;
            return Rect {
                x,
                y: self.back.y + self.back.height.saturating_sub(line) / 2,
                width: self.save.x.saturating_sub(x + 12),
                height: line,
            };
        }
        Rect {
            x: d::PAD,
            y: if compact {
                76
            } else if self.width >= 700 {
                140
            } else {
                84
            },
            width: self
                .editor
                .width
                .min(self.context_menu.x.saturating_sub(d::PAD + 12)),
            height: line,
        }
    }
    pub fn text_top(self) -> u32 {
        self.editor.y + 16
    }
    pub fn rows(self) -> usize {
        ((self.editor.height.saturating_sub(32)) / d::LINE_HEIGHT).max(1) as usize
    }
    pub fn list_rows(self) -> usize {
        ((self.list_bottom.saturating_sub(self.list_top) + 8) / 72).max(1) as usize
    }
    pub const fn content_left(self) -> u32 {
        self.content_left
    }
    pub fn object(self, row: usize) -> Rect {
        let mut rect = Rect {
            x: self.content_left,
            y: self
                .list_top
                .saturating_add((row as u32).saturating_mul(72)),
            width: self.width - self.content_left - d::PAD,
            height: 64,
        };
        // A row beside the "Recent verwijderd" button ends before it.
        if self.beside_recently_deleted(rect.y, rect.height) {
            rect.width = self.recently_deleted.x - 8 - self.content_left;
        }
        rect
    }
    /// True when a band `y..y + height` shares rows with the Material
    /// "Recent verwijderd" button.
    pub fn beside_recently_deleted(self, y: u32, height: u32) -> bool {
        let b = self.recently_deleted;
        y < b.y + b.height && b.y < y + height
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Tile,
    Buffer,
}

/// Snapshot borrows immutable data owned by the process. Construct it once per
/// frame: visible-line indexing is O(document bytes), not repeated per tile.
pub struct Frame<'a> {
    view: View<'a>,
    layout: Layout,
    rows: [Option<(usize, usize)>; MAX_TEXT_ROWS],
    caret: text::VisualPosition,
}
impl<'a> Frame<'a> {
    /// Painted status area, bottom-anchored on `Layout::status`. A label that
    /// wraps beyond that rect grows upward only on screens whose content
    /// provably ends above it (UX-SR11); other screens keep the layout rect,
    /// so one-line statuses paint exactly as before.
    pub fn status_area(&self) -> Rect {
        self.status_area_for(self.status_text())
    }
    /// Painted and announced status text: the full label where it fits its
    /// area, else the one-line compact copy (ADR-U-OWNER-20261127), so a
    /// status is never clipped below the viewport or elided.
    pub fn status_text(&self) -> &'static str {
        let view = self.view;
        let full = status_label(view.status);
        let scale = view.viewport.scale();
        let fits = if is_workspace(view.screen) {
            // `Paint::workspace` draws the status as one Small line instead.
            Font::new(Size::Small, Weight::Regular, scale == Scale::Percent200)
                .measure(full)
                .div_ceil(scale.factor())
                <= view.viewport.logical_width().saturating_sub(48)
        } else {
            let width = view
                .viewport
                .logical_width()
                .saturating_sub(self.status_x() + d::PAD);
            wrapped_lines(full, width, scale) * d::LINE_HEIGHT <= self.status_area_for(full).height
        };
        if fits {
            full
        } else {
            compact_status_label(self.view.status)
        }
    }
    fn status_x(&self) -> u32 {
        if self.view.screen == Screen::Material {
            self.layout.status.x
        } else {
            d::PAD
        }
    }
    fn status_area_for(&self, label: &str) -> Rect {
        let (layout, view) = (self.layout, self.view);
        let base = layout.status;
        let width = |x: u32| view.viewport.logical_width().saturating_sub(x + d::PAD);
        let lines = |label, width| wrapped_lines(label, width, view.viewport.scale());
        let needed = lines(label, width(self.status_x())) * d::LINE_HEIGHT;
        if needed <= base.height {
            return base;
        }
        let floor = match view.screen {
            Screen::Editor => layout.editor.y + layout.editor.height,
            Screen::Material if !view.list_loaded => {
                let label = if matches!(view.status, Status::Failed(_)) {
                    "Je materiaal kon niet worden geladen."
                } else {
                    "Je materiaal wordt geladen."
                };
                layout.list_top + lines(label, width(layout.content_left)) * d::LINE_HEIGHT
            }
            // Mirrors the empty-state geometry in `render_tile`.
            Screen::Material if view.objects.is_empty() => {
                let available = width(layout.content_left);
                let body = if available >= 360 {
                    "Maak een document om aan de slag te gaan."
                } else {
                    "Maak je eerste document."
                };
                let top = layout.list_top
                    + if view.viewport.logical_height() > 480 {
                        40
                    } else {
                        8
                    };
                top + 32 + lines(body, available.saturating_sub(52)) * d::LINE_HEIGHT
            }
            Screen::Material => {
                let shown = view
                    .objects
                    .len()
                    .saturating_sub(view.list_scroll)
                    .min(layout.list_rows());
                let last = layout.object(shown.saturating_sub(1));
                // A long name wraps past its row (`render_tile` row painting).
                let names = (0..shown)
                    .map(|row| {
                        let rect = layout.object(row);
                        let object = &view.objects[view.list_scroll + row];
                        let name = object
                            .name
                            .get(..object.name_length)
                            .and_then(|b| core::str::from_utf8(b).ok())
                            .unwrap_or("Naam niet leesbaar");
                        rect.y + 6 + lines(name, rect.width.saturating_sub(96)) * d::LINE_HEIGHT
                    })
                    .max()
                    .unwrap_or(0);
                (last.y + last.height + 1).max(names)
            }
            _ => return base,
        };
        let bottom = base.y + base.height;
        // The divider sits 8 px above the text and keeps 8 px from the content.
        match bottom.checked_sub(needed) {
            Some(top) if top >= floor + 16 => Rect {
                x: base.x,
                y: top,
                width: base.width,
                height: needed,
            },
            _ => base,
        }
    }
    pub fn new(view: View<'a>) -> Self {
        let layout = Layout::for_screen(view.viewport, view.screen);
        let mut frame = Self {
            view,
            layout,
            rows: [None; MAX_TEXT_ROWS],
            caret: text::VisualPosition::default(),
        };
        if let Some(contents) = view.contents {
            frame.caret = layout.text_metrics().position_with_affinity(
                contents,
                view.caret,
                view.caret_trailing,
            );
            if view.scroll == 0 {
                frame.rows[0] = Some((0, 0));
            }
            let mut cells = layout.text_metrics().cells(contents);
            for cell in cells.by_ref() {
                if cell.position.row < view.scroll {
                    continue;
                }
                let row = cell.position.row - view.scroll;
                if row >= layout.rows().min(MAX_TEXT_ROWS) {
                    break;
                }
                let start = frame.rows[row].map_or(cell.start, |range| range.0);
                frame.rows[row] = Some((start, cell.end));
            }
            let end = layout.text_metrics().position(contents, contents.len());
            if end.row >= view.scroll && end.row - view.scroll < layout.rows().min(MAX_TEXT_ROWS) {
                frame.rows[end.row - view.scroll].get_or_insert((contents.len(), contents.len()));
            }
        }
        frame
    }
    pub fn generation(&self) -> u64 {
        self.view.generation
    }
    pub fn display_epoch(&self) -> u64 {
        self.view.viewport.epoch()
    }
    pub fn tiles(&self) -> Tiles {
        Tiles {
            viewport: self.view.viewport,
            x: 0,
            y: if self.view.dirty {
                0
            } else {
                self.view.viewport.height()
            },
        }
    }
    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// Produces tightly packed canonical 0x00RRGGBB pixels. Everything after
    /// rect.width*rect.height in `out` remains unchanged, including on errors.
    pub fn render_tile(&self, x: u32, y: u32, out: &mut [u32]) -> Result<Rect, Error> {
        let viewport = self.view.viewport;
        let p = if self.view.high_contrast {
            theme::HIGH_CONTRAST
        } else {
            theme::MATERIAAL
        };
        if x >= viewport.width() || y >= viewport.height() {
            return Err(Error::Tile);
        }
        let rect = Rect {
            x,
            y,
            width: TILE_WIDTH.min(viewport.width() - x),
            height: TILE_HEIGHT.min(viewport.height() - y),
        };
        let count = (rect.width * rect.height) as usize;
        if out.len() < count {
            return Err(Error::Buffer);
        }
        let mut paint = Paint {
            palette: p,
            high_contrast: self.view.high_contrast,
            rect,
            pixels: &mut out[..count],
            scale: viewport.scale(),
            cursor: self
                .view
                .cursor
                .map(|(x, y)| (x / viewport.scale().factor(), y / viewport.scale().factor())),
        };
        paint.pixels.fill(p.background);
        if let Some(desktop) = self.view.desktop.filter(|desktop| desktop.overlay()) {
            paint.desktop(desktop, self.view);
            paint.pointer(self.view.cursor.filter(|_| self.view.draw_pointer));
            return Ok(rect);
        }
        let layout = self.layout;
        match self.view.screen {
            Screen::Material | Screen::Filter | Screen::Deleted | Screen::ConfirmPurge => {
                paint.material_chrome(layout, viewport);
                if viewport.logical_height() < 360 {
                    paint.medium(layout.content_left, 12, "Nebula", p.text);
                } else {
                    paint.title(layout.content_left, layout.title_y, "Nebula");
                }
                if self.view.list_scroll > 0 || self.view.objects.len() > layout.list_rows() {
                    paint.arrow(
                        layout.list_previous,
                        true,
                        self.view.focus == Focus::Previous,
                        self.view.list_scroll > 0,
                    );
                    paint.arrow(
                        layout.list_next,
                        false,
                        self.view.focus == Focus::Next,
                        self.view.list_scroll + layout.list_rows() < self.view.objects.len(),
                    );
                }
                paint.button(
                    layout.new,
                    if viewport.logical_width() < 560 {
                        "Nieuw"
                    } else {
                        "Nieuw document"
                    },
                    self.view.focus == Focus::New,
                    self.view.editable,
                    ButtonStyle::Primary,
                );
                if viewport.logical_width() >= 560 {
                    paint.icon_button(
                        layout.refresh,
                        Icon::Refresh,
                        self.view.focus == Focus::Refresh,
                        true,
                    );
                } else {
                    paint.button(
                        layout.refresh,
                        "Vernieuwen",
                        self.view.focus == Focus::Refresh,
                        true,
                        ButtonStyle::Secondary,
                    );
                }
                paint.field(
                    layout.search,
                    self.view.workspace.query(),
                    "Zoek in Nebula",
                    self.view.focus == Focus::Search,
                    false,
                );
                paint.button(
                    layout.filter,
                    "Collecties",
                    self.view.focus == Focus::Filter,
                    true,
                    ButtonStyle::Secondary,
                );
                paint.button(
                    layout.recently_deleted,
                    if layout.recently_deleted.width >= 168 {
                        "Recent verwijderd"
                    } else {
                        "Verwijderd"
                    },
                    self.view.focus == Focus::RecentlyDeleted,
                    true,
                    ButtonStyle::Secondary,
                );
                if !self.view.list_loaded {
                    paint.wrapped(
                        layout.content_left,
                        layout.list_top,
                        if matches!(self.view.status, Status::Failed(_)) {
                            "Je materiaal kon niet worden geladen."
                        } else {
                            "Je materiaal wordt geladen."
                        },
                        viewport.logical_width() - layout.content_left - d::PAD,
                        p.muted,
                    );
                } else if self.view.objects.is_empty() {
                    let available = viewport.logical_width() - layout.content_left - d::PAD;
                    let icon_x = layout.content_left;
                    let top = layout.list_top
                        + if viewport.logical_height() > 480 {
                            40
                        } else {
                            8
                        };
                    paint.icon(
                        Rect {
                            x: icon_x,
                            y: top,
                            width: 32,
                            height: 32,
                        },
                        Icon::Folder,
                        p.accent,
                        1,
                    );
                    let title = "Nog geen documenten";
                    let body = if available >= 360 {
                        "Maak een document om aan de slag te gaan."
                    } else {
                        "Maak je eerste document."
                    };
                    // shortcut: at the smallest heights the empty state shares
                    // rows with "Recent verwijderd" and is elided before it;
                    // a dedicated compact empty state is a follow-up.
                    let beside =
                        (layout.recently_deleted.x).saturating_sub(8 + layout.content_left + 52);
                    if layout.beside_recently_deleted(top, 32) {
                        paint.elided(
                            layout.content_left + 52,
                            top,
                            title,
                            beside,
                            (Size::Body, Weight::Semibold),
                            p.text,
                        );
                    } else {
                        paint.medium(layout.content_left + 52, top, title, p.text);
                    }
                    if layout.beside_recently_deleted(top + 32, d::LINE_HEIGHT) {
                        paint.elided(
                            layout.content_left + 52,
                            top + 32,
                            body,
                            beside,
                            (Size::Body, Weight::Regular),
                            p.muted,
                        );
                    } else {
                        paint.wrapped(
                            layout.content_left + 52,
                            top + 32,
                            body,
                            available.saturating_sub(52),
                            p.muted,
                        );
                    }
                } else {
                    for (index, object) in self
                        .view
                        .objects
                        .iter()
                        .enumerate()
                        .skip(self.view.list_scroll)
                        .take(layout.list_rows())
                    {
                        let row = layout.object(index - self.view.list_scroll);
                        if row.y + row.height > layout.list_bottom {
                            break;
                        }
                        let focused = self.view.focus == Focus::Object(index);
                        let hovered = paint.cursor.is_some_and(|(x, y)| row.contains(x, y));
                        let selected = focused || hovered;
                        paint.fill(row, if selected { p.accent_soft } else { p.surface });
                        paint.fill(
                            Rect {
                                x: row.x,
                                y: row.y + row.height,
                                width: row.width,
                                height: 1,
                            },
                            if self.view.high_contrast && selected {
                                p.background
                            } else {
                                paint.divider()
                            },
                        );
                        if focused {
                            paint.fill(
                                Rect {
                                    x: row.x,
                                    y: row.y + 12,
                                    width: 3,
                                    height: row.height - 24,
                                },
                                paint.selected(selected, p.accent),
                            );
                        }
                        paint.icon(
                            Rect {
                                x: row.x + 14,
                                y: row.y + 20,
                                width: 20,
                                height: 24,
                            },
                            Icon::Material,
                            paint.selected(selected, p.accent),
                            1,
                        );
                        let name = object
                            .name
                            .get(..object.name_length)
                            .and_then(|b| core::str::from_utf8(b).ok())
                            .unwrap_or("Naam niet leesbaar");
                        paint.wrapped(
                            row.x + 56,
                            row.y + 6,
                            name,
                            row.width.saturating_sub(96),
                            paint.selected(selected, p.text),
                        );
                        if paint.measure(name, Size::Body, Weight::Regular)
                            <= row.width.saturating_sub(96)
                        {
                            paint.small(
                                row.x + 56,
                                row.y + 36,
                                "Document · Op dit apparaat",
                                paint.selected(selected, p.muted),
                            );
                        }
                        paint.icon(
                            Rect {
                                x: row.x + row.width - 32,
                                y: row.y + 24,
                                width: 16,
                                height: 16,
                            },
                            Icon::ChevronRight,
                            paint.selected(selected, p.muted),
                            1,
                        );
                        if focused {
                            paint.focus(row);
                        }
                    }
                }
            }
            Screen::Editor
            | Screen::ConfirmClose
            | Screen::Rename
            | Screen::Organize
            | Screen::History => {
                paint.back_button(layout.back, self.view.focus == Focus::Back);
                paint.button(
                    layout.tool,
                    if layout.tool.width < 156 {
                        match self.view.tool {
                            DocumentTool::Write => "Lezen",
                            DocumentTool::Read => "Schrijven",
                        }
                    } else {
                        tool_action(self.view.tool)
                    },
                    self.view.focus == Focus::Tool,
                    !self.view.saving && self.view.screen == Screen::Editor,
                    ButtonStyle::Secondary,
                );
                let label = if self.view.saving {
                    "Annuleren"
                } else {
                    "Opslaan"
                };
                let focus = if self.view.saving {
                    Focus::CancelSave
                } else {
                    Focus::Save
                };
                paint.button(
                    layout.save,
                    label,
                    self.view.focus == focus,
                    self.view.can_save || self.view.saving,
                    if self.view.saving {
                        ButtonStyle::Secondary
                    } else {
                        ButtonStyle::Primary
                    },
                );
                if viewport.logical_width() >= 700 {
                    paint.button(
                        layout.rename,
                        "Hernoemen",
                        self.view.focus == Focus::Rename,
                        self.view.can_save && !self.view.saving,
                        ButtonStyle::Secondary,
                    );
                    paint.button(
                        layout.organize,
                        "Ordenen",
                        self.view.focus == Focus::Organize,
                        self.view.can_save && !self.view.saving,
                        ButtonStyle::Secondary,
                    );
                    paint.button(
                        layout.history,
                        "Geschiedenis",
                        self.view.focus == Focus::History,
                        self.view.can_inspect && !self.view.saving,
                        ButtonStyle::Secondary,
                    );
                }
                let title = core::str::from_utf8(self.view.title).unwrap_or("Naam niet leesbaar");
                // shortcut: compact 700..783 keeps its frozen y 76 overlap with
                // the Rename row until its frames may change.
                let place = layout.editor_title();
                paint.elided(
                    place.x,
                    place.y,
                    title,
                    place.width,
                    (
                        if viewport.logical_height() < 360 {
                            Size::Body
                        } else {
                            Size::Title
                        },
                        Weight::Semibold,
                    ),
                    p.text,
                );
                paint.button(
                    layout.context_menu,
                    "···",
                    self.view.focus == Focus::ContextMenu && self.view.document_menu.is_none(),
                    !self.view.saving && self.view.screen == Screen::Editor,
                    ButtonStyle::Secondary,
                );
                if viewport.logical_height() >= 360 {
                    let mut metadata = Label::new();
                    use core::fmt::Write;
                    let _ = write!(
                        &mut metadata,
                        "Op dit apparaat  ·  {}  ·  Revisie {}",
                        if self.view.tool == DocumentTool::Read {
                            "Lezen, zonder bewerken"
                        } else if self.view.editable {
                            "Lezen en bewerken"
                        } else {
                            "Alleen lezen"
                        },
                        self.view.revision
                    );
                    paint.small(
                        d::PAD,
                        if viewport.logical_width() >= 700 {
                            184
                        } else {
                            128
                        },
                        metadata.as_str(),
                        p.muted,
                    );
                }
                paint.outlined(layout.editor, p.surface, p.border, d::CONTROL_RADIUS);
                if self.view.focus == Focus::Document && self.view.screen == Screen::Editor {
                    paint.fill(
                        Rect {
                            x: layout.editor.x.saturating_sub(8),
                            y: layout.editor.y + 8,
                            width: 3,
                            height: 24,
                        },
                        p.accent,
                    );
                }
                if let Some(contents) = self.view.contents {
                    let selected = text::selection(self.view.anchor, self.view.caret);
                    let scale = self.view.viewport.scale().factor();
                    for (row, range) in self
                        .rows
                        .iter()
                        .enumerate()
                        .take(layout.rows().min(MAX_TEXT_ROWS))
                    {
                        let Some((start, end)) = *range else {
                            continue;
                        };
                        let y = (layout.text_top() + row as u32 * d::LINE_HEIGHT) * scale;
                        if y + d::LINE_HEIGHT * scale <= rect.y || y >= rect.y + rect.height {
                            continue;
                        }
                        for cell in layout.text_metrics().cells(&contents[start..end]) {
                            let x = layout.text_left() * scale + (cell.position.x_64 / 64) as u32;
                            let right = layout.text_left() * scale
                                + ((cell.position.x_64 + cell.advance_64).div_ceil(64)) as u32;
                            let bytes = start + cell.start..start + cell.end;
                            let is_selected =
                                selected.start < bytes.end && selected.end > bytes.start;
                            if is_selected {
                                paint.fill_physical(
                                    Rect {
                                        x,
                                        y,
                                        width: right.saturating_sub(x).max(scale),
                                        height: d::LINE_HEIGHT * scale,
                                    },
                                    p.accent_soft,
                                );
                            }
                            if !matches!(cell.character, '\n' | '\r' | '\t') {
                                paint.proportional_character(
                                    x,
                                    y,
                                    cell.character,
                                    paint.selected(is_selected, p.text),
                                );
                            }
                        }
                    }
                    if self.view.focus == Focus::Document
                        && self.view.screen == Screen::Editor
                        && self.caret.row >= self.view.scroll
                        && self.caret.row - self.view.scroll < layout.rows()
                    {
                        paint.fill_physical(
                            Rect {
                                x: layout.text_left() * scale + (self.caret.x_64 / 64) as u32,
                                y: (layout.text_top()
                                    + (self.caret.row - self.view.scroll) as u32 * d::LINE_HEIGHT)
                                    * scale,
                                width: 2 * scale,
                                height: 22 * scale,
                            },
                            paint.selected(selected.contains(&self.view.caret), p.accent),
                        );
                    }
                }
            }
        }
        let status_x = self.status_x();
        let status_width = viewport.logical_width() - status_x - d::PAD;
        let status_y = self.status_area().y;
        paint.fill(
            Rect {
                x: status_x,
                y: status_y.saturating_sub(8),
                width: status_width,
                height: 1,
            },
            paint.divider(),
        );
        paint.wrapped(
            status_x,
            status_y,
            self.status_text(),
            status_width,
            if matches!(
                self.view.status,
                Status::Failed(_) | Status::CollectionSavedAssignmentFailed
            ) {
                paint.danger()
            } else {
                p.muted
            },
        );
        if let Status::Saving { completed, total } = self.view.status {
            let width = if total == 0 {
                0
            } else {
                ((layout.status.width as u64 * completed.min(total) as u64) / total as u64) as u32
            };
            // The bar takes the rect's second line where it has one; a compact
            // one-line rect has none, so it takes the divider band above the
            // text (UX-SR11: inside the viewport, clear of the text).
            let bar_y = if layout.status.height >= d::LINE_HEIGHT + 4 {
                layout.status.y + d::LINE_HEIGHT
            } else {
                status_y.saturating_sub(8)
            };
            paint.fill(
                Rect {
                    x: layout.status.x,
                    y: bar_y,
                    width: layout.status.width,
                    height: 4,
                },
                paint.divider(),
            );
            paint.fill(
                Rect {
                    x: layout.status.x,
                    y: bar_y,
                    width,
                    height: 4,
                },
                p.accent,
            );
        }
        if is_workspace(self.view.screen) {
            paint.workspace(self.view, layout, self.status_text());
        }
        if self.view.screen == Screen::ConfirmClose {
            // Opaque application-local backdrop: no half-obscured controls or
            // text remain visible behind this modal. This grants no system-
            // dialog privilege and does not read a framebuffer/backbuffer.
            paint.pixels.fill(if self.view.high_contrast {
                p.background
            } else {
                blend(p.text, p.background, 24)
            });
            paint.outlined(layout.modal, p.surface, p.border, d::SURFACE_RADIUS);
            paint.label(
                layout.modal.x + 16,
                layout.modal.y + 16,
                "Nog niet opgeslagen",
                p.text,
            );
            paint.wrapped(
                layout.modal.x + 16,
                layout.modal.y + 48,
                "Bewaar je wijzigingen of ga terug.",
                layout.modal.width - 32,
                p.text,
            );
            paint.button(
                layout.modal_save,
                "Bewaren",
                self.view.focus == Focus::SaveAndBack,
                self.view.can_save,
                ButtonStyle::Primary,
            );
            paint.button(
                layout.modal_cancel,
                "Annuleren",
                self.view.focus == Focus::KeepEditing,
                true,
                ButtonStyle::Secondary,
            );
            paint.button(
                layout.modal_discard,
                "Wijzigingen verwerpen",
                self.view.focus == Focus::Discard,
                true,
                ButtonStyle::Danger,
            );
        }
        if let Some(menu) = self
            .view
            .document_menu
            .filter(|_| self.view.screen == Screen::Editor && !self.view.saving)
        {
            let r = menu.bounds.physical(viewport.scale());
            // Distance falloff over this private tile only, not backdrop blur.
            if !self.view.high_contrast {
                paint
                    .canvas()
                    .soft_shadow(
                        GraphicRect::new(r.x as i32, r.y as i32, r.width, r.height),
                        8 * viewport.scale().factor(),
                        p.text,
                        52,
                    )
                    .map_err(|_| Error::Tile)?;
            }
            paint.outlined(menu.bounds, p.surface, p.border, d::SURFACE_RADIUS);
            for index in 0..5 {
                paint.button(
                    menu.item(index),
                    menu_label(index, self.view.tool),
                    menu.selected == index,
                    !matches!(index, 2 | 4) || self.view.can_save,
                    if index == 4 {
                        ButtonStyle::Danger
                    } else {
                        ButtonStyle::Secondary
                    },
                );
            }
        }
        if let Some((x, y)) = self.view.cursor.filter(|(x, y)| {
            self.view.draw_pointer && *x < viewport.width() && *y < viewport.height()
        }) {
            // Pointer uses physical pixels and contrasting outline, independent
            // of control color. A native compositor can own this in its layer.
            for dy in 0..14 {
                for dx in 0..=dy / 2 {
                    paint.pixel(
                        i64::from(x + dx),
                        i64::from(y + dy),
                        if dx == 0 || dx == dy / 2 || dy == 13 {
                            p.surface
                        } else {
                            p.text
                        },
                    );
                }
            }
        }
        Ok(rect)
    }

    pub fn semantics(&self, out: &mut [SemanticNode<'a>]) -> Result<usize, Error> {
        let mut required = 0;
        self.visit_semantics(|_| required += 1);
        if required > MAX_SEMANTIC_NODES || out.len() < required {
            return Err(Error::Buffer);
        }

        let mut count = 0;
        self.visit_semantics(|node| {
            out[count] = node;
            count += 1;
        });
        Ok(count)
    }

    fn visit_semantics(&self, mut visit: impl FnMut(SemanticNode<'a>)) {
        if let Some(desktop) = self.view.desktop.filter(|desktop| desktop.overlay()) {
            visit(SemanticNode {
                id: SemanticId::Window,
                parent: None,
                role: Role::Window,
                label: "Nieuw OS",
                bounds: self.view.viewport.bounds(),
                enabled: true,
                ..SemanticNode::EMPTY
            });
            for (target, bounds, label) in
                desktop.controls(self.view.viewport).into_iter().flatten()
            {
                if target == crate::desktop::Target::Password && desktop.is_guest() {
                    continue;
                }
                // Password bytes never enter the semantic tree. The native
                // profile cannot grant authenticated access to a real account.
                visit(SemanticNode {
                    id: SemanticId::Desktop(target),
                    parent: Some(SemanticId::Window),
                    role: if matches!(
                        target,
                        crate::desktop::Target::Password | crate::desktop::Target::SearchField
                    ) {
                        Role::TextEditor
                    } else {
                        Role::Button
                    },
                    label,
                    value: if target == crate::desktop::Target::SearchField {
                        Some(desktop.query())
                    } else {
                        None
                    },
                    bounds: bounds.physical(self.view.viewport.scale()),
                    enabled: true,
                    focused: desktop.focus() == target,
                    masked: (target == crate::desktop::Target::Password)
                        .then(|| desktop.password_len() > 0),
                    actions: SemanticActions {
                        activate: !matches!(
                            target,
                            crate::desktop::Target::Password | crate::desktop::Target::SearchField
                        ),
                        set_value: matches!(
                            target,
                            crate::desktop::Target::Password | crate::desktop::Target::SearchField
                        ),
                    },
                    ..SemanticNode::EMPTY
                });
            }
            return;
        }
        if let Some(menu) = self
            .view
            .document_menu
            .filter(|_| self.view.screen == Screen::Editor && !self.view.saving)
        {
            visit(SemanticNode {
                id: SemanticId::Window,
                role: Role::Window,
                label: "Materiaal",
                bounds: self.view.viewport.bounds(),
                enabled: true,
                ..SemanticNode::EMPTY
            });
            visit(SemanticNode {
                id: SemanticId::DocumentMenuDialog,
                parent: Some(SemanticId::Window),
                role: Role::Dialog,
                label: "Documentacties",
                bounds: menu.bounds.physical(self.view.viewport.scale()),
                enabled: true,
                ..SemanticNode::EMPTY
            });
            // Reading order; Verwijderen sits left of Annuleren on the last row.
            for (index, id) in [
                (0, SemanticId::SelectAll),
                (1, SemanticId::DocumentTool),
                (2, SemanticId::Save),
                (4, SemanticId::DeleteDocument),
                (3, SemanticId::CancelDocumentMenu),
            ] {
                let enabled = !matches!(index, 2 | 4) || self.view.can_save;
                visit(SemanticNode {
                    id,
                    parent: Some(SemanticId::DocumentMenuDialog),
                    role: Role::Button,
                    label: menu_label(index, self.view.tool),
                    bounds: menu.item(index).physical(self.view.viewport.scale()),
                    enabled,
                    focused: menu.selected == index,
                    actions: SemanticActions {
                        activate: enabled,
                        set_value: false,
                    },
                    ..SemanticNode::EMPTY
                });
            }
            visit(SemanticNode {
                id: SemanticId::Status,
                parent: Some(SemanticId::Window),
                role: Role::Status,
                label: self.status_text(),
                bounds: self.status_area().physical(self.view.viewport.scale()),
                enabled: true,
                ..SemanticNode::EMPTY
            });
            return;
        }
        let mut push =
            |id, parent, role, label, value, bounds: Rect, focus: Option<Focus>, enabled| {
                visit(SemanticNode {
                    id,
                    parent,
                    role,
                    label,
                    value,
                    bounds: if id == SemanticId::Window {
                        // The viewport is already in physical pixels; layout
                        // rectangles below are logical and need one conversion.
                        bounds
                    } else {
                        bounds.physical(self.view.viewport.scale())
                    },
                    focused: focus == Some(self.view.focus),
                    enabled,
                    masked: None,
                    actions: SemanticActions {
                        activate: enabled && matches!(role, Role::Button | Role::ListItem),
                        set_value: enabled
                            && role == Role::TextEditor
                            && (self.view.editable || id == SemanticId::LibrarySearch),
                    },
                    read_only: role == Role::TextEditor
                        && !self.view.editable
                        && id != SemanticId::LibrarySearch,
                    selection: if id == SemanticId::Document {
                        Some((self.view.anchor, self.view.caret))
                    } else {
                        None
                    },
                    progress: if role == Role::Status {
                        if let Status::Saving { completed, total } = self.view.status {
                            Some((completed, total))
                        } else {
                            None
                        }
                    } else {
                        None
                    },
                });
            };
        let l = self.layout;
        push(
            SemanticId::Window,
            None,
            Role::Window,
            "Nebula",
            None,
            self.view.viewport.bounds(),
            None,
            true,
        );
        match self.view.screen {
            Screen::Material => {
                push(
                    SemanticId::Heading,
                    Some(SemanticId::Window),
                    Role::Heading,
                    "Nebula",
                    None,
                    Rect {
                        x: l.content_left,
                        y: l.title_y,
                        width: 200,
                        height: 40,
                    },
                    None,
                    true,
                );
                // Pagination sits on the title row, so it is read first.
                if self.view.list_scroll > 0 || self.view.objects.len() > l.list_rows() {
                    push(
                        SemanticId::PreviousPage,
                        Some(SemanticId::Window),
                        Role::Button,
                        "Vorige materialen",
                        None,
                        l.list_previous,
                        Some(Focus::Previous),
                        self.view.list_scroll > 0,
                    );
                    push(
                        SemanticId::NextPage,
                        Some(SemanticId::Window),
                        Role::Button,
                        "Volgende materialen",
                        None,
                        l.list_next,
                        Some(Focus::Next),
                        self.view.list_scroll + l.list_rows() < self.view.objects.len(),
                    );
                }
                push(
                    SemanticId::NewDocument,
                    Some(SemanticId::Window),
                    Role::Button,
                    "Nieuw document",
                    None,
                    l.new,
                    Some(Focus::New),
                    self.view.editable,
                );
                push(
                    SemanticId::Refresh,
                    Some(SemanticId::Window),
                    Role::Button,
                    "Vernieuwen",
                    None,
                    l.refresh,
                    Some(Focus::Refresh),
                    true,
                );
                push(
                    SemanticId::LibrarySearch,
                    Some(SemanticId::Window),
                    Role::TextEditor,
                    "Zoek in Nebula · Ctrl+F",
                    Some(self.view.workspace.query()),
                    l.search,
                    Some(Focus::Search),
                    true,
                );
                push(
                    SemanticId::CollectionFilter,
                    Some(SemanticId::Window),
                    Role::Button,
                    "Collectie kiezen",
                    None,
                    l.filter,
                    Some(Focus::Filter),
                    true,
                );
                push(
                    SemanticId::MaterialList,
                    Some(SemanticId::Window),
                    Role::List,
                    "Materialen",
                    None,
                    Rect {
                        x: d::PAD,
                        y: l.list_top,
                        width: l.width - 2 * d::PAD,
                        height: l.list_bottom.saturating_sub(l.list_top),
                    },
                    None,
                    true,
                );
                for (index, entry) in self
                    .view
                    .objects
                    .iter()
                    .enumerate()
                    .skip(self.view.list_scroll)
                    .take(l.list_rows())
                {
                    let bounds = l.object(index - self.view.list_scroll);
                    if bounds.y + bounds.height > l.list_bottom {
                        break;
                    }
                    let label = entry
                        .name
                        .get(..entry.name_length)
                        .and_then(|b| core::str::from_utf8(b).ok())
                        .unwrap_or("Naam niet leesbaar");
                    push(
                        SemanticId::Object(entry.object),
                        Some(SemanticId::MaterialList),
                        Role::ListItem,
                        label,
                        None,
                        bounds,
                        Some(Focus::Object(index)),
                        true,
                    );
                }
                push(
                    SemanticId::RecentlyDeleted,
                    Some(SemanticId::Window),
                    Role::Button,
                    "Recent verwijderd · Alt+R",
                    None,
                    l.recently_deleted,
                    Some(Focus::RecentlyDeleted),
                    true,
                );
            }
            Screen::Editor => {
                // Reading order: Back, Tool, Save on the top row, then the
                // Rename/Organize/History row with the menu button, then text.
                push(
                    SemanticId::Back,
                    Some(SemanticId::Window),
                    Role::Button,
                    "Terug naar materiaal",
                    None,
                    l.back,
                    Some(Focus::Back),
                    true,
                );
                push(
                    SemanticId::DocumentTool,
                    Some(SemanticId::Window),
                    Role::Button,
                    tool_action(self.view.tool),
                    None,
                    l.tool,
                    Some(Focus::Tool),
                    !self.view.saving,
                );
                push(
                    SemanticId::Save,
                    Some(SemanticId::Window),
                    Role::Button,
                    if self.view.saving {
                        "Opslaan annuleren"
                    } else {
                        "Opslaan"
                    },
                    None,
                    l.save,
                    Some(if self.view.saving {
                        Focus::CancelSave
                    } else {
                        Focus::Save
                    }),
                    self.view.can_save || self.view.saving,
                );
                if self.view.viewport.logical_width() >= 700 {
                    for (id, focus, bounds, label) in [
                        (
                            SemanticId::Rename,
                            Focus::Rename,
                            l.rename,
                            "Naam wijzigen · F2",
                        ),
                        (
                            SemanticId::Organize,
                            Focus::Organize,
                            l.organize,
                            "Ordenen in collectie · Ctrl+G",
                        ),
                        (
                            SemanticId::History,
                            Focus::History,
                            l.history,
                            "Versiegeschiedenis · Alt+H",
                        ),
                    ] {
                        push(
                            id,
                            Some(SemanticId::Window),
                            Role::Button,
                            label,
                            None,
                            bounds,
                            Some(focus),
                            (if focus == Focus::History {
                                self.view.can_inspect
                            } else {
                                self.view.can_save
                            }) && !self.view.saving,
                        );
                    }
                }
                push(
                    SemanticId::DocumentMenu,
                    Some(SemanticId::Window),
                    Role::Button,
                    "Documentacties openen",
                    None,
                    l.context_menu,
                    Some(Focus::ContextMenu),
                    !self.view.saving,
                );
                push(
                    SemanticId::Document,
                    Some(SemanticId::Window),
                    Role::TextEditor,
                    "Document",
                    self.view.contents,
                    l.editor,
                    Some(Focus::Document),
                    !self.view.saving,
                );
            }
            Screen::Rename
            | Screen::Organize
            | Screen::History
            | Screen::Filter
            | Screen::Deleted
            | Screen::ConfirmPurge => {
                let workspace = self.view.workspace;
                let parent = Some(SemanticId::Window);
                if self.view.screen == Screen::Deleted {
                    let scroll = workspace.deleted_scroll();
                    for (i, entry) in workspace
                        .deleted()
                        .iter()
                        .enumerate()
                        .skip(scroll)
                        .take(l.deleted_rows())
                    {
                        push(
                            SemanticId::DeletedItem(entry.object),
                            parent,
                            Role::Button,
                            core::str::from_utf8(entry.name()).unwrap_or("Naam niet leesbaar"),
                            None,
                            l.deleted_slot(i - scroll),
                            Some(Focus::DeletedItem(i)),
                            true,
                        );
                    }
                    if workspace.deleted().is_empty() {
                        push(
                            SemanticId::HistoryPreview,
                            parent,
                            Role::Status,
                            "Niets recent verwijderd.",
                            None,
                            l.deleted_slot(0),
                            None,
                            true,
                        );
                    }
                }
                if matches!(self.view.screen, Screen::Rename | Screen::Organize) {
                    push(
                        SemanticId::FormInput,
                        parent,
                        Role::TextEditor,
                        if self.view.screen == Screen::Rename {
                            "Documentnaam"
                        } else {
                            "Collectienaam"
                        },
                        Some(workspace.form()),
                        l.form_input,
                        Some(Focus::FormInput),
                        true,
                    );
                }
                if self.view.screen == Screen::Organize {
                    for i in 0..volume_core::COLLECTIONS {
                        let name = core::str::from_utf8(workspace.collections()[i].name())
                            .unwrap_or("Naam niet leesbaar");
                        push(
                            SemanticId::CollectionSlot(i),
                            parent,
                            Role::Button,
                            if name.is_empty() {
                                "Nieuwe collectie"
                            } else {
                                name
                            },
                            None,
                            l.collection_slot(i),
                            Some(Focus::CollectionSlot(i)),
                            true,
                        );
                    }
                }
                if self.view.screen == Screen::History {
                    if let Some(stat) = workspace.metadata() {
                        for i in 1..=stat.history_count.min(volume_core::HISTORY) {
                            push(
                                SemanticId::HistoryVersion(i),
                                parent,
                                Role::Button,
                                if i == 1 {
                                    "Vorige versie"
                                } else {
                                    "Eerdere versie"
                                },
                                None,
                                l.history_slot(i),
                                Some(Focus::HistoryVersion(i)),
                                true,
                            );
                        }
                    }
                    push(
                        SemanticId::HistoryPreview,
                        parent,
                        Role::Status,
                        "Eerdere inhoud",
                        workspace.preview(),
                        l.preview,
                        None,
                        true,
                    );
                }
                if self.view.screen == Screen::Filter {
                    for i in 0..volume_core::COLLECTIONS + 2 {
                        let label = if i == 0 {
                            "Alle documenten"
                        } else if i == 1 {
                            "Zonder collectie"
                        } else {
                            if !workspace.collections()[i - 2].present {
                                continue;
                            }
                            core::str::from_utf8(workspace.collections()[i - 2].name())
                                .unwrap_or("Naam niet leesbaar")
                        };
                        push(
                            SemanticId::FilterSlot(i),
                            parent,
                            Role::Button,
                            label,
                            None,
                            l.filter_slot(i),
                            Some(Focus::FilterSlot(i)),
                            true,
                        );
                    }
                }
                if self.view.screen == Screen::Deleted {
                    let any = !workspace.deleted().is_empty();
                    push(
                        SemanticId::RestoreDeleted,
                        parent,
                        Role::Button,
                        "Terugzetten",
                        None,
                        l.form_restore,
                        Some(Focus::RestoreDeleted),
                        any,
                    );
                    push(
                        SemanticId::FormConfirm,
                        parent,
                        Role::Button,
                        "Definitief wissen",
                        None,
                        l.form_confirm,
                        Some(Focus::FormConfirm),
                        any,
                    );
                }
                push(
                    SemanticId::FormCancel,
                    parent,
                    Role::Button,
                    match self.view.screen {
                        Screen::ConfirmPurge => "Annuleren",
                        Screen::Deleted => "Terug naar materiaal",
                        _ => "Terug zonder wijzigen",
                    },
                    None,
                    l.form_cancel,
                    Some(Focus::FormCancel),
                    true,
                );
                if self.view.screen == Screen::ConfirmPurge {
                    push(
                        SemanticId::FormConfirm,
                        parent,
                        Role::Button,
                        "Definitief verwijderen",
                        None,
                        l.form_confirm,
                        Some(Focus::FormConfirm),
                        true,
                    );
                }
                // The footer reads Cancel (left) before Confirm/Restore (right).
                if self.view.screen == Screen::History {
                    push(
                        SemanticId::RestoreHistory,
                        parent,
                        Role::Button,
                        "Herstel als nieuwe versie",
                        None,
                        l.form_confirm,
                        Some(Focus::RestoreHistory),
                        workspace.preview().is_some() && self.view.can_save,
                    );
                }
                if matches!(self.view.screen, Screen::Rename | Screen::Organize) {
                    push(
                        SemanticId::FormConfirm,
                        parent,
                        Role::Button,
                        if self.view.screen == Screen::Rename {
                            "Naam toepassen"
                        } else {
                            "Bewaren in collectie"
                        },
                        None,
                        l.form_confirm,
                        Some(Focus::FormConfirm),
                        self.view.can_save && !workspace.form().is_empty(),
                    );
                }
            }
            Screen::ConfirmClose => {
                push(
                    SemanticId::CloseDialog,
                    Some(SemanticId::Window),
                    Role::Dialog,
                    "Onopgeslagen wijzigingen",
                    None,
                    l.modal,
                    None,
                    true,
                );
                push(
                    SemanticId::SaveAndBack,
                    Some(SemanticId::CloseDialog),
                    Role::Button,
                    "Bewaren",
                    None,
                    l.modal_save,
                    Some(Focus::SaveAndBack),
                    self.view.can_save,
                );
                push(
                    SemanticId::KeepEditing,
                    Some(SemanticId::CloseDialog),
                    Role::Button,
                    "Annuleren",
                    None,
                    l.modal_cancel,
                    Some(Focus::KeepEditing),
                    true,
                );
                push(
                    SemanticId::Discard,
                    Some(SemanticId::CloseDialog),
                    Role::Button,
                    "Wijzigingen verwerpen",
                    None,
                    l.modal_discard,
                    Some(Focus::Discard),
                    true,
                );
            }
        }
        push(
            SemanticId::Status,
            Some(SemanticId::Window),
            Role::Status,
            self.status_text(),
            None,
            self.status_area(),
            None,
            true,
        );
    }
}

pub struct Tiles {
    viewport: Viewport,
    x: u32,
    y: u32,
}
impl Iterator for Tiles {
    type Item = Rect;
    fn next(&mut self) -> Option<Rect> {
        if self.y >= self.viewport.height() {
            return None;
        }
        let rect = Rect {
            x: self.x,
            y: self.y,
            width: TILE_WIDTH.min(self.viewport.width() - self.x),
            height: TILE_HEIGHT.min(self.viewport.height() - self.y),
        };
        self.x += TILE_WIDTH;
        if self.x >= self.viewport.width() {
            self.x = 0;
            self.y += TILE_HEIGHT;
        }
        Some(rect)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Window,
    Heading,
    List,
    Button,
    ListItem,
    TextEditor,
    Status,
    Dialog,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SemanticId {
    Desktop(crate::desktop::Target),
    Empty,
    Window,
    Heading,
    NewDocument,
    Refresh,
    MaterialList,
    PreviousPage,
    NextPage,
    Object(u64),
    Back,
    Save,
    Document,
    DocumentTool,
    DocumentMenu,
    DocumentMenuDialog,
    SelectAll,
    CancelDocumentMenu,
    CloseDialog,
    SaveAndBack,
    KeepEditing,
    Discard,
    LibrarySearch,
    CollectionFilter,
    Rename,
    Organize,
    History,
    FormInput,
    FormConfirm,
    FormCancel,
    CollectionSlot(usize),
    FilterSlot(usize),
    HistoryVersion(usize),
    RestoreHistory,
    HistoryPreview,
    Status,
    RecentlyDeleted,
    DeletedItem(u64),
    DeleteDocument,
    RestoreDeleted,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SemanticActions {
    pub activate: bool,
    pub set_value: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct SemanticNode<'a> {
    pub id: SemanticId,
    pub parent: Option<SemanticId>,
    pub role: Role,
    pub label: &'a str,
    pub value: Option<&'a str>,
    pub bounds: Rect,
    pub focused: bool,
    pub enabled: bool,
    pub actions: SemanticActions,
    pub read_only: bool,
    pub selection: Option<(usize, usize)>,
    pub progress: Option<(usize, usize)>,
    /// Masked input such as a password: `Some(has content)`. Its value never
    /// enters any tree; assistive output learns only whether it is empty.
    pub masked: Option<bool>,
}
impl SemanticNode<'_> {
    pub const EMPTY: Self = Self {
        id: SemanticId::Empty,
        parent: None,
        role: Role::Status,
        label: "",
        value: None,
        bounds: Rect {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        },
        focused: false,
        enabled: false,
        actions: SemanticActions {
            activate: false,
            set_value: false,
        },
        read_only: false,
        selection: None,
        progress: None,
        masked: None,
    };
}

fn tool_action(tool: DocumentTool) -> &'static str {
    match tool {
        DocumentTool::Write => "Lezen · F4",
        DocumentTool::Read => "Schrijven · F4",
    }
}

fn menu_label(index: usize, tool: DocumentTool) -> &'static str {
    match index {
        0 => "Alles selecteren",
        1 => match tool {
            DocumentTool::Write => "Lezen",
            DocumentTool::Read => "Schrijven",
        },
        2 => "Opslaan",
        4 => "Verwijderen",
        _ => "Annuleren",
    }
}

pub fn status_label(status: Status) -> &'static str {
    use nieuw_os_document_session::volume::Error as S;
    match status {
        Status::Ready => "Je materiaal op dit apparaat.",
        Status::ReadOnly => "Alleen lezen op dit apparaat.",
        Status::Opened => "Document geopend.",
        Status::Dirty => "Wijzigingen nog niet opgeslagen.",
        Status::Saving { .. } => "Opslaan...",
        Status::Saved { .. } => "Op dit apparaat opgeslagen.",
        Status::Renamed => "Naam gewijzigd. Bewaar om de wijziging vast te leggen.",
        Status::Organized { .. } => "Document in de collectie bewaard.",
        Status::Restored { .. } => "Eerdere inhoud als nieuwe revisie bewaard.",
        Status::RestoreRefreshFailed { .. } => {
            "Herstel bewaard; opnieuw lezen mislukt. Bewerk deze oude weergave niet."
        }
        Status::NeedsSave => "Bewaar eerst je wijzigingen of ga verder met bewerken.",
        Status::CollectionSavedAssignmentFailed => "Collectie bewaard; document niet verplaatst. Heropen het document voordat je opnieuw ordent.",
        Status::PreviewUnavailable => {
            "Geen volledige tekstpreview beschikbaar; er is niets hersteld."
        }
        Status::Cancelled => "Opslaan geannuleerd. Je tekst blijft open.",
        Status::InputLost => "Invoer onderbroken. Je tekst blijft open.",
        Status::ClipboardCopied => "Tekst gekopieerd.",
        Status::ClipboardEmpty => "Het klembord is leeg.",
        Status::ClipboardSelection => "Selecteer eerst tekst.",
        Status::ClipboardTooLong => "Deze selectie past nog niet op het klembord.",
        Status::ClipboardUnavailable => "Kopiëren of plakken onderbroken. Probeer opnieuw.",
        Status::Failed(UiError::InvalidUtf8) => "Dit bestand is geen geldige UTF-8-tekst.",
        Status::Failed(UiError::NoFreeObject) => "Er is geen ruimte voor een nieuw document.",
        Status::Failed(UiError::Storage(S::ReadOnly)) => {
            "Alleen lezen: wijzigen is niet toegestaan."
        }
        Status::Failed(UiError::Storage(S::ContentTooLarge)) => {
            "Tekst past niet in de beschikbare ruimte."
        }
        Status::Failed(UiError::Storage(S::Conflict)) => {
            "Er is een nieuwe versie. Je tekst blijft open."
        }
        Status::Failed(UiError::Storage(S::Uncertain)) => "Opslag onzeker. Je tekst blijft open.",
        Status::Failed(UiError::Storage(S::Closed)) => {
            "Opslagverbinding verbroken. Tekst blijft open."
        }
        Status::Failed(UiError::Storage(S::Busy)) => "Opslaan loopt al. Je tekst blijft open.",
        // UX-SR07 copy from UX-MATERIAAL-SAVE-RECOVERY.md.
        // Access is a service refusal (read-only grant, cross-domain object or
        // foreign upload session). It also reaches here from READ, so the copy
        // names the document and that nothing changed, not a failed save.
        Status::Failed(UiError::Storage(S::Service(volume_core::Status::Access))) => {
            "Geen toestemming voor dit document. Er is niets gewijzigd."
        }
        Status::Failed(UiError::Storage(S::Service(volume_core::Status::Full))) => {
            "Opslagruimte vol. Niet opgeslagen. Je tekst blijft open."
        }
        Status::Failed(UiError::Storage(S::Service(volume_core::Status::Quota))) => {
            "Je opslagruimte is opgebruikt. Niet opgeslagen. Je tekst blijft open."
        }
        // Io also reaches here from READ (open, metadata), so the copy must not
        // claim a save happened; Full and Quota only arise from writes.
        Status::Failed(UiError::Storage(S::Service(volume_core::Status::Io))) => {
            "Lezen of opslaan mislukt. Er is niets bevestigd."
        }
        Status::Failed(_) => FAILED,
        Status::Deleted => "Verplaatst naar Recent verwijderd.",
        Status::Undeleted => "Teruggezet.",
        Status::Purged => "Definitief verwijderd.",
    }
}
const FAILED: &str = "Handeling mislukt. Je tekst blijft open.";

/// One-line copy for a status rect with no room to wrap (ADR-U-OWNER-20261127),
/// at most 272 logical px wide (the narrowest status width). It keeps the
/// failure and its recovery route; some secondary facts are dropped (see
/// UX-MATERIAAL-SAVE-RECOVERY.md, SR11) pending the human trials. Full, Quota,
/// I/O, deny and the generic failure stay distinct (UX-SR07). Labels that already
/// fit map to themselves.
pub fn compact_status_label(status: Status) -> &'static str {
    use nieuw_os_document_session::volume::Error as S;
    use volume_core::Status as V;
    match status {
        Status::Restored { .. } => "Hersteld als nieuwe revisie.",
        Status::RestoreRefreshFailed { .. } => "Hersteld; heropen voor je bewerkt.",
        Status::Renamed => "Naam gewijzigd; nog bewaren.",
        Status::NeedsSave => "Bewaar eerst, of bewerk verder.",
        Status::CollectionSavedAssignmentFailed => "Niet verplaatst; heropen en orden.",
        Status::PreviewUnavailable => "Geen preview; niets hersteld.",
        Status::Cancelled => "Opslaan gestopt. Tekst blijft open.",
        Status::InputLost => "Invoer onderbroken; tekst open.",
        Status::ClipboardTooLong => "Selectie te groot voor klembord.",
        Status::ClipboardUnavailable => "Klembordfout. Probeer opnieuw.",
        Status::Failed(UiError::InvalidUtf8) => "Geen geldige UTF-8-tekst.",
        Status::Failed(UiError::NoFreeObject) => "Geen ruimte voor nieuw document.",
        Status::Failed(UiError::Storage(S::ReadOnly)) => "Alleen lezen: wijzigen kan niet.",
        Status::Failed(UiError::Storage(S::ContentTooLarge)) => "Tekst past niet in de ruimte.",
        Status::Failed(UiError::Storage(S::Conflict)) => "Nieuwe versie. Je tekst blijft open.",
        Status::Failed(UiError::Storage(S::Closed)) => "Opslag verbroken. Tekst blijft open.",
        Status::Failed(UiError::Storage(S::Service(V::Full))) => "Opslag vol. Tekst niet bewaard.",
        Status::Failed(UiError::Storage(S::Service(V::Quota))) => {
            "Je ruimte is op. Tekst niet bewaard."
        }
        Status::Failed(UiError::Storage(S::Service(V::Io))) => {
            "Lees- of opslagfout. Niets bevestigd."
        }
        Status::Failed(UiError::Storage(S::Service(V::Access))) => {
            "Geen toestemming. Niets gewijzigd."
        }
        _ if status_label(status) == FAILED => "Mislukt. Je tekst blijft open.",
        _ => status_label(status),
    }
}
enum ButtonStyle {
    Primary,
    Secondary,
    Danger,
}
struct Label {
    bytes: [u8; 112],
    len: usize,
}
impl Label {
    fn new() -> Self {
        Self {
            bytes: [0; 112],
            len: 0,
        }
    }
    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}
impl core::fmt::Write for Label {
    fn write_str(&mut self, value: &str) -> core::fmt::Result {
        if value.len() > self.bytes.len() - self.len {
            return Err(core::fmt::Error);
        }
        self.bytes[self.len..self.len + value.len()].copy_from_slice(value.as_bytes());
        self.len += value.len();
        Ok(())
    }
}
struct Paint<'a> {
    palette: Palette,
    high_contrast: bool,
    rect: Rect,
    pixels: &'a mut [u32],
    scale: Scale,
    cursor: Option<(u32, u32)>,
}
impl Paint<'_> {
    fn elided(
        &mut self,
        x: u32,
        y: u32,
        value: &str,
        width: u32,
        style: (Size, Weight),
        color: u32,
    ) {
        let (size, weight) = style;
        let font = self.font(size, weight);
        let limit = width * self.scale.factor();
        if font.measure(value) <= limit {
            self.ui_text(x, y, value, size, weight, color);
            return;
        }
        let reserve = font.measure("…");
        let mut end = 0;
        for (at, ch) in value.char_indices() {
            let next = at + ch.len_utf8();
            if font.measure(&value[..next]).saturating_add(reserve) > limit {
                break;
            }
            end = next;
        }
        self.ui_text(x, y, &value[..end], size, weight, color);
        let advance = font.measure(&value[..end]).div_ceil(self.scale.factor());
        self.ui_text(x + advance, y, "…", size, weight, color);
    }
    fn field(&mut self, r: Rect, value: &str, placeholder: &str, focused: bool, selected: bool) {
        let palette = self.palette;
        self.outlined(r, palette.surface, palette.border, d::CONTROL_RADIUS);
        if focused {
            self.focus(r);
        }
        let shown = if value.is_empty() { placeholder } else { value };
        if selected && !value.is_empty() {
            self.fill(
                Rect {
                    x: r.x + 12,
                    y: r.y + 8,
                    width: self
                        .measure(value, Size::Body, Weight::Regular)
                        .min(r.width - 24),
                    height: 26,
                },
                palette.accent_soft,
            );
        }
        self.elided(
            r.x + 12,
            r.y + 10,
            shown,
            r.width - 24,
            (Size::Body, Weight::Regular),
            if value.is_empty() {
                palette.muted
            } else {
                self.selected(selected, palette.text)
            },
        );
        if focused && !selected {
            let x = r.x
                + 12
                + self
                    .measure(value, Size::Body, Weight::Regular)
                    .min(r.width - 28);
            self.fill(
                Rect {
                    x,
                    y: r.y + 10,
                    width: 2,
                    height: 24,
                },
                palette.text,
            );
        }
    }
    fn workspace(&mut self, view: View<'_>, l: Layout, status: &str) {
        use core::fmt::Write;
        let palette = self.palette;
        self.fill(
            Rect {
                x: 0,
                y: 0,
                width: view.viewport.logical_width(),
                height: view.viewport.logical_height(),
            },
            palette.background,
        );
        let panel = l.workspace_panel;
        self.surface(panel, palette.surface, 12);
        let (heading, explanation) = match view.screen {
            Screen::Rename => (
                "Een naam voor je document",
                "De naam wordt samen met je tekst bewaard.",
            ),
            Screen::Organize => (
                "Bewaren in een collectie",
                "Kies een collectie of geef een lege plek een naam.",
            ),
            Screen::History => (
                "Versiegeschiedenis",
                "Herstellen bewaart eerdere inhoud als een nieuwe revisie.",
            ),
            Screen::Filter => (
                "Je materiaal ordenen",
                "Bekijk alles, losse documenten of een eigen collectie.",
            ),
            Screen::Deleted => (
                "Recent verwijderd",
                "Enter zet terug. Shift+Delete verwijdert definitief.",
            ),
            Screen::ConfirmPurge => (
                "Definitief verwijderen?",
                "Dit document en zijn versies kunnen niet meer terug.",
            ),
            _ => return,
        };
        let compact = view.viewport.logical_height() < 360;
        self.elided(
            panel.x + 16,
            panel.y + if compact { 8 } else { 12 },
            heading,
            panel.width - 32,
            (
                if compact { Size::Body } else { Size::Title },
                Weight::Semibold,
            ),
            palette.text,
        );
        if !compact {
            self.elided(
                panel.x + 16,
                panel.y + 60,
                explanation,
                panel.width - 32,
                (Size::Small, Weight::Regular),
                palette.muted,
            );
        }
        let workspace = view.workspace;
        match view.screen {
            Screen::Rename | Screen::Organize => {
                self.field(
                    l.form_input,
                    workspace.form(),
                    if view.screen == Screen::Rename {
                        "Documentnaam"
                    } else {
                        "Naam van collectie"
                    },
                    view.focus == Focus::FormInput,
                    workspace.form_selected(),
                );
                if view.screen == Screen::Organize {
                    for i in 0..volume_core::COLLECTIONS {
                        let collection = workspace.collections()[i];
                        let name =
                            core::str::from_utf8(collection.name()).unwrap_or("Naam niet leesbaar");
                        self.button(
                            l.collection_slot(i),
                            if name.is_empty() { "Nieuw" } else { name },
                            view.focus == Focus::CollectionSlot(i),
                            true,
                            if workspace.selected_collection() == i {
                                ButtonStyle::Primary
                            } else {
                                ButtonStyle::Secondary
                            },
                        );
                    }
                }
                let (full_label, compact_label) = if view.screen == Screen::Rename {
                    ("Naam toepassen", "Toepassen")
                } else {
                    ("Bewaren in collectie", "Bewaren")
                };
                let label = if self.measure(full_label, Size::Body, Weight::Semibold)
                    > l.form_confirm.width.saturating_sub(16)
                {
                    compact_label
                } else {
                    full_label
                };
                self.button(
                    l.form_confirm,
                    label,
                    view.focus == Focus::FormConfirm,
                    view.can_save && !workspace.form().is_empty(),
                    ButtonStyle::Primary,
                );
            }
            Screen::Filter => {
                for i in 0..volume_core::COLLECTIONS + 2 {
                    let label = if i == 0 {
                        "Alle documenten"
                    } else if i == 1 {
                        "Zonder collectie"
                    } else {
                        if !workspace.collections()[i - 2].present {
                            continue;
                        }
                        core::str::from_utf8(workspace.collections()[i - 2].name())
                            .unwrap_or("Naam niet leesbaar")
                    };
                    self.button(
                        l.filter_slot(i),
                        label,
                        view.focus == Focus::FilterSlot(i),
                        true,
                        ButtonStyle::Secondary,
                    );
                }
            }
            Screen::History => {
                if let Some(stat) = workspace.metadata() {
                    for i in 1..=stat.history_count {
                        let mut label = Label::new();
                        let _ = write!(&mut label, "Revisie {}", stat.history[i - 1].revision);
                        self.button(
                            l.history_slot(i),
                            label.as_str(),
                            view.focus == Focus::HistoryVersion(i),
                            true,
                            if workspace.selected_history() == i {
                                ButtonStyle::Primary
                            } else {
                                ButtonStyle::Secondary
                            },
                        );
                    }
                }
                if l.preview.height >= d::LINE_HEIGHT {
                    self.outlined(l.preview, palette.background, palette.border, 8);
                    if let Some(text) = workspace.preview() {
                        let metrics = text::Proportional::new(
                            self.font(Size::Body, Weight::Regular),
                            (l.preview.width - 24) * self.scale.factor(),
                        );
                        let rows = (l.preview.height.saturating_sub(8) / d::LINE_HEIGHT).max(1);
                        let scroll = workspace.preview_scroll();
                        for cell in metrics.cells(text) {
                            if cell.position.row < scroll {
                                continue;
                            }
                            if cell.position.row - scroll >= rows as usize {
                                break;
                            }
                            if !matches!(cell.character, '\r' | '\n' | '\t') {
                                self.proportional_character(
                                    (l.preview.x + 12) * self.scale.factor()
                                        + (cell.position.x_64 / 64) as u32,
                                    (l.preview.y
                                        + 4
                                        + (cell.position.row - scroll) as u32 * d::LINE_HEIGHT)
                                        * self.scale.factor(),
                                    cell.character,
                                    palette.text,
                                );
                            }
                        }
                        let total_rows = metrics.position(text, text.len()).row + 1;
                        let mut range = Label::new();
                        let _ = write!(
                            &mut range,
                            "Regels {}-{} van {} · PgUp/PgDn",
                            scroll + 1,
                            (scroll + rows as usize).min(total_rows),
                            total_rows
                        );
                        if workspace.preview_truncated() {
                            range = Label::new();
                            let _ = write!(
                                &mut range,
                                "Verkorte preview · {} van {} bytes · PgUp/PgDn",
                                text.len(),
                                workspace.preview_total()
                            );
                        }
                        self.elided(
                            l.preview.x,
                            l.preview.y + l.preview.height + 2,
                            range.as_str(),
                            l.preview.width,
                            (Size::Small, Weight::Regular),
                            palette.muted,
                        );
                    } else {
                        self.wrapped(
                            l.preview.x + 12,
                            l.preview.y + 12,
                            "Geen volledige tekstpreview beschikbaar. Er is niets hersteld.",
                            l.preview.width - 24,
                            palette.muted,
                        );
                    }
                }
                self.button(
                    l.form_confirm,
                    "Herstel als nieuwe versie",
                    view.focus == Focus::RestoreHistory,
                    workspace.preview().is_some() && view.can_save,
                    ButtonStyle::Primary,
                );
            }
            Screen::Deleted => {
                let scroll = workspace.deleted_scroll();
                for (i, entry) in workspace
                    .deleted()
                    .iter()
                    .enumerate()
                    .skip(scroll)
                    .take(l.deleted_rows())
                {
                    self.button(
                        l.deleted_slot(i - scroll),
                        core::str::from_utf8(entry.name()).unwrap_or("Naam niet leesbaar"),
                        view.focus == Focus::DeletedItem(i),
                        true,
                        ButtonStyle::Secondary,
                    );
                }
                if workspace.deleted().is_empty() {
                    let r = l.deleted_slot(0);
                    self.elided(
                        r.x,
                        r.y + 10,
                        "Niets recent verwijderd.",
                        r.width,
                        (Size::Body, Weight::Regular),
                        palette.muted,
                    );
                }
                self.button(
                    l.form_restore,
                    "Terugzetten",
                    view.focus == Focus::RestoreDeleted,
                    !workspace.deleted().is_empty(),
                    ButtonStyle::Primary,
                );
                let fits = self.measure("Definitief wissen", Size::Body, Weight::Semibold)
                    <= l.form_confirm.width.saturating_sub(16);
                self.button(
                    l.form_confirm,
                    if fits { "Definitief wissen" } else { "Wissen" },
                    view.focus == Focus::FormConfirm,
                    !workspace.deleted().is_empty(),
                    ButtonStyle::Danger,
                );
            }
            Screen::ConfirmPurge => {
                let name = workspace
                    .deleted()
                    .get(workspace.selected_deleted)
                    .and_then(|entry| core::str::from_utf8(entry.name()).ok())
                    .unwrap_or("");
                self.elided(
                    l.form_input.x,
                    l.form_input.y + 10,
                    name,
                    l.form_input.width,
                    (Size::Body, Weight::Semibold),
                    palette.text,
                );
                let fits = self.measure("Definitief verwijderen", Size::Body, Weight::Semibold)
                    <= l.form_confirm.width.saturating_sub(16);
                self.button(
                    l.form_confirm,
                    if fits {
                        "Definitief verwijderen"
                    } else {
                        "Verwijderen"
                    },
                    view.focus == Focus::FormConfirm,
                    true,
                    ButtonStyle::Danger,
                );
            }
            _ => {}
        }
        self.button(
            l.form_cancel,
            if view.screen == Screen::ConfirmPurge {
                "Annuleren"
            } else {
                "Terug · Esc"
            },
            view.focus == Focus::FormCancel,
            true,
            ButtonStyle::Secondary,
        );
        self.elided(
            24,
            view.viewport.logical_height() - 40,
            status,
            view.viewport.logical_width() - 48,
            (Size::Small, Weight::Regular),
            if matches!(
                view.status,
                Status::Failed(_) | Status::CollectionSavedAssignmentFailed
            ) {
                self.danger()
            } else {
                palette.muted
            },
        );
    }

    fn divider(&self) -> u32 {
        if self.high_contrast {
            self.palette.border
        } else {
            d::LINE
        }
    }
    fn danger(&self) -> u32 {
        if self.high_contrast {
            theme::HIGH_CONTRAST_DANGER
        } else {
            d::DANGER
        }
    }
    fn selected(&self, selected: bool, normal: u32) -> u32 {
        if self.high_contrast && selected {
            self.palette.background
        } else {
            normal
        }
    }
    fn control_text(&self, r: Rect, enabled: bool) -> u32 {
        if enabled {
            self.selected(
                self.cursor.is_some_and(|(x, y)| r.contains(x, y)),
                self.palette.text,
            )
        } else {
            self.palette.muted
        }
    }
    fn surface(&mut self, r: Rect, normal: u32, radius: u32) {
        if self.high_contrast {
            self.outlined(r, self.palette.surface, self.palette.border, radius);
        } else {
            self.rounded(r, normal, radius);
        }
    }
    fn material_chrome(&mut self, layout: Layout, viewport: Viewport) {
        let p = self.palette;
        let h = viewport.logical_height();
        if layout.sidebar_width > 0 {
            self.fill(
                Rect {
                    x: 0,
                    y: 0,
                    width: layout.sidebar_width,
                    height: h,
                },
                if self.high_contrast {
                    p.background
                } else {
                    0xf0efe9
                },
            );
            self.fill(
                Rect {
                    x: layout.sidebar_width - 1,
                    y: 0,
                    width: 1,
                    height: h,
                },
                self.divider(),
            );
            self.small(24, 28, "MIJN WERK", p.muted);
            self.fill(
                Rect {
                    x: 0,
                    y: 80,
                    width: layout.sidebar_width,
                    height: 44,
                },
                p.accent_soft,
            );
            self.fill(
                Rect {
                    x: 0,
                    y: 80,
                    width: 3,
                    height: 44,
                },
                self.selected(true, p.accent),
            );
            self.icon(
                Rect {
                    x: 24,
                    y: 92,
                    width: 20,
                    height: 20,
                },
                Icon::Folder,
                self.selected(true, p.accent),
                1,
            );
            self.medium(56, 90, "Documenten", self.selected(true, p.text));
            self.small(24, h.saturating_sub(34), "Dit apparaat", p.muted);
        }
    }
    fn icon_button(&mut self, r: Rect, icon: Icon, focused: bool, enabled: bool) {
        self.button(r, "", focused, enabled, ButtonStyle::Secondary);
        self.icon(
            Rect {
                x: r.x + (r.width - 20) / 2,
                y: r.y + (r.height - 20) / 2,
                width: 20,
                height: 20,
            },
            icon,
            self.control_text(r, enabled),
            1,
        );
    }
    fn pointer(&mut self, cursor: Option<(u32, u32)>) {
        let p = self.palette;
        if let Some((x, y)) = cursor {
            for dy in 0..14 {
                for dx in 0..=dy / 2 {
                    self.pixel(
                        i64::from(x + dx),
                        i64::from(y + dy),
                        if dx == 0 || dx == dy / 2 || dy == 13 {
                            p.surface
                        } else {
                            p.text
                        },
                    );
                }
            }
        }
    }
    fn desktop(&mut self, desktop: &crate::desktop::Desktop, view: View<'_>) {
        let p = self.palette;
        let high = self.high_contrast;
        let glass = if high { p.background } else { GLASS };
        let glass_raised = if high { p.background } else { GLASS_RAISED };
        let glass_hover = if high { p.accent_soft } else { GLASS_HOVER };
        let glass_edge = if high { p.border } else { GLASS_EDGE };
        let shell_muted = if high { p.muted } else { SHELL_MUTED };
        let ink = if high { p.text } else { INK };
        let private = if high { p.accent } else { PRIVATE };
        let danger = if high {
            theme::HIGH_CONTRAST_DANGER
        } else {
            SHELL_DANGER
        };
        use crate::desktop::{Page, Target};
        let viewport = view.viewport;
        let w = viewport.logical_width();
        let h = viewport.logical_height();
        let compact = h < 420 || w < 640;
        let factor = self.scale.factor();
        if !high {
            theme::wallpaper(
                &mut self.canvas(),
                GraphicRect::new(0, 0, viewport.width(), viewport.height()),
                p,
            );
        }
        let width = w.saturating_sub(48).min(440);
        let x = (w - width) / 2;
        let y = if compact {
            0
        } else {
            h.saturating_sub(440) / 2
        };
        let controls = desktop.controls(viewport);
        match desktop.page() {
            Page::Accounts | Page::Login => {
                let panel = Rect {
                    x: x.saturating_sub(24),
                    y: y.saturating_sub(16),
                    width: width + 48,
                    height: if compact { h } else { 424 },
                };
                self.glass(panel, glass, 196, 28);
                if !high || panel.x != 0 || panel.y != 0 {
                    self.stroke(panel, glass_edge, 28);
                }
                if desktop.page() == Page::Accounts {
                    self.title_color(x, y + if compact { 12 } else { 24 }, "Welkom terug", ink);
                    self.label(
                        x,
                        y + if compact { 54 } else { 78 },
                        "Kies wie je bent om verder te gaan.",
                        shell_muted,
                    );
                } else {
                    self.medium(
                        x + 60,
                        y + if compact { 12 } else { 26 },
                        if desktop.is_guest() {
                            "Gast"
                        } else {
                            "Eigen gebruiker"
                        },
                        ink,
                    );
                    if !compact {
                        self.title_color(
                            x,
                            y + 72,
                            if desktop.is_guest() {
                                "Even aan de slag"
                            } else {
                                "Inloggen"
                            },
                            ink,
                        );
                    }
                    self.small(
                        x,
                        y + if compact { 54 } else { 126 },
                        if desktop.is_guest() {
                            "Een openbare sessie voor deze test."
                        } else {
                            "Voorbeeldaccount · gebruik alleen testinvoer"
                        },
                        shell_muted,
                    );
                }
                for (target, r, label) in controls.into_iter().flatten() {
                    match target {
                        Target::Guest | Target::Personal => {
                            let selected = desktop.focus() == target;
                            self.outlined(
                                r,
                                if selected { glass_hover } else { glass_raised },
                                if selected { p.accent } else { glass_edge },
                                14,
                            );
                            self.orb(
                                r.x + 12,
                                r.y + (r.height - 44) / 2,
                                44,
                                if high && selected {
                                    p.background
                                } else if selected {
                                    0x1fa58f
                                } else {
                                    glass_hover
                                },
                            );
                            let avatar = Rect {
                                x: r.x + 12,
                                y: r.y + (r.height - 44) / 2,
                                width: 44,
                                height: 44,
                            };
                            if self.high_contrast && selected {
                                self.rounded(avatar, p.background, 14);
                            } else {
                                self.surface(
                                    avatar,
                                    if selected { p.accent } else { 0xe2e8ec },
                                    14,
                                );
                            }
                            self.icon(
                                Rect {
                                    x: r.x + 22,
                                    y: r.y + (r.height - 24) / 2,
                                    width: 24,
                                    height: 24,
                                },
                                Icon::User,
                                if high && selected {
                                    p.background
                                } else if selected {
                                    d::SURFACE
                                } else {
                                    shell_muted
                                },
                                1,
                            );
                            self.medium(
                                r.x + 72,
                                r.y + if compact { 7 } else { 14 },
                                if target == Target::Guest {
                                    "Gast"
                                } else {
                                    label
                                },
                                if high && selected { p.background } else { ink },
                            );
                            self.small(
                                r.x + 72,
                                r.y + if compact { 30 } else { 43 },
                                if target == Target::Guest {
                                    "Tijdelijke VM-sessie"
                                } else {
                                    "Aanmelden nog niet ingesteld"
                                },
                                if high && selected {
                                    p.background
                                } else {
                                    shell_muted
                                },
                            );
                            self.icon(
                                Rect {
                                    x: r.x + r.width - 32,
                                    y: r.y + (r.height - 16) / 2,
                                    width: 16,
                                    height: 16,
                                },
                                Icon::ChevronRight,
                                if high && selected {
                                    p.background
                                } else {
                                    shell_muted
                                },
                                1,
                            );
                            if self.high_contrast && selected {
                                self.focus(r);
                            }
                        }
                        Target::Back => {
                            self.shell_button(r, desktop.focus() == target);
                            self.icon(
                                Rect {
                                    x: r.x + 12,
                                    y: r.y + 12,
                                    width: 20,
                                    height: 20,
                                },
                                Icon::ChevronLeft,
                                ink,
                                1,
                            );
                        }
                        Target::Password => {
                            if desktop.is_guest() {
                                self.label(
                                    r.x,
                                    r.y + 8,
                                    "Geen wachtwoord nodig voor de gast.",
                                    shell_muted,
                                );
                            } else {
                                self.outlined(r, glass_raised, glass_edge, 10);
                                self.icon(
                                    Rect {
                                        x: r.x + 12,
                                        y: r.y + 12,
                                        width: 20,
                                        height: 20,
                                    },
                                    Icon::Lock,
                                    shell_muted,
                                    1,
                                );
                                if desktop.password_len() == 0 {
                                    self.label(
                                        r.x + 44,
                                        r.y + 10,
                                        if desktop.unavailable() {
                                            "Aanmelden niet beschikbaar"
                                        } else {
                                            "Wachtwoord"
                                        },
                                        if desktop.unavailable() {
                                            danger
                                        } else {
                                            shell_muted
                                        },
                                    );
                                } else {
                                    for index in 0..desktop
                                        .password_len()
                                        .min(((r.width - 60) / 10) as usize)
                                    {
                                        self.canvas().ellipse(
                                            GraphicRect::new(
                                                ((r.x + 48 + index as u32 * 10) * factor) as i32,
                                                ((r.y + 20) * factor) as i32,
                                                5 * factor,
                                                5 * factor,
                                            ),
                                            ink,
                                        );
                                    }
                                }
                                if desktop.focus() == target {
                                    self.focus_color(r, p.accent);
                                }
                            }
                        }
                        Target::Submit => self.button(
                            r,
                            label,
                            desktop.focus() == target,
                            true,
                            ButtonStyle::Primary,
                        ),
                        Target::Fingerprint | Target::Fido2 => {
                            self.shell_button(r, desktop.focus() == target);
                            self.icon(
                                Rect {
                                    x: r.x + 12,
                                    y: r.y + 12,
                                    width: 20,
                                    height: 20,
                                },
                                if target == Target::Fingerprint {
                                    Icon::Fingerprint
                                } else {
                                    Icon::Key
                                },
                                shell_muted,
                                1,
                            );
                            self.small(
                                r.x + 40,
                                r.y + 14,
                                if target == Target::Fingerprint {
                                    "Vingerafdruk"
                                } else {
                                    "FIDO2-sleutel"
                                },
                                shell_muted,
                            );
                        }
                        _ => {}
                    }
                }
                if !compact {
                    self.small(
                        x,
                        y + 370,
                        if desktop.page() == Page::Accounts {
                            "Nieuw OS · Horizon"
                        } else if desktop.is_guest() {
                            "Gast (VM-test) · uitsluitend testgegevens"
                        } else {
                            "Authenticatie is in deze testversie niet beschikbaar."
                        },
                        shell_muted,
                    );
                }
            }
            Page::Home | Page::Search | Page::Material => {
                if desktop.page() == Page::Home {
                    let card = controls[5].map_or(Rect::default(), |(_, r, _)| r);
                    if compact {
                        self.title_color(32, 8, "Horizon", ink);
                    } else {
                        let eyebrow = "HORIZON";
                        let title = "Verder waar je was";
                        let eyebrow_w = self.measure(eyebrow, Size::Small, Weight::Regular);
                        let title_w = self.measure(title, Size::Title, Weight::Semibold);
                        self.small((w - eyebrow_w) / 2, card.y - 92, eyebrow, private);
                        self.title_color((w - title_w) / 2, card.y - 66, title, ink);
                        let badge = Rect {
                            x: w.saturating_sub(174),
                            y: 20,
                            width: 142,
                            height: 36,
                        };
                        self.glass(badge, glass, 176, 18);
                        self.orb(badge.x + 14, badge.y + 13, 10, private);
                        self.small(badge.x + 34, badge.y + 11, "Gast · VM-test", shell_muted);
                    }
                } else {
                    let panel_width = w.saturating_sub(48).min(620);
                    let top = if compact { 40 } else { 132 };
                    let panel = Rect {
                        x: (w - panel_width) / 2,
                        y: top,
                        width: panel_width,
                        height: if compact { 140 } else { 176 },
                    };
                    self.glass(panel, glass, 214, 22);
                    self.stroke(panel, glass_edge, 22);
                }
                for (target, r, _) in controls.into_iter().flatten() {
                    if target == Target::Material {
                        if desktop.page() == Page::Search {
                            self.rounded(r, glass_hover, 12);
                            self.icon(
                                Rect {
                                    x: r.x + 16,
                                    y: r.y + (r.height - 32) / 2,
                                    width: 28,
                                    height: 32,
                                },
                                Icon::Material,
                                private,
                                1,
                            );
                            self.medium(
                                r.x + 60,
                                r.y + 8,
                                "Nebula",
                                if high { p.background } else { ink },
                            );
                            if !compact {
                                self.small(
                                    r.x + 60,
                                    r.y + 40,
                                    "Documenten op dit apparaat",
                                    if high { p.background } else { shell_muted },
                                );
                            }
                            self.icon(
                                Rect {
                                    x: r.x + r.width - 32,
                                    y: r.y + (r.height - 16) / 2,
                                    width: 16,
                                    height: 16,
                                },
                                Icon::ChevronRight,
                                if high { p.background } else { shell_muted },
                                1,
                            );
                        } else {
                            self.glass(r, glass, 188, 24);
                            self.stroke(r, glass_edge, 24);
                            self.rim(r, 24);
                            self.fill(
                                Rect {
                                    x: r.x + 20,
                                    y: r.y + r.height - 1,
                                    width: r.width.saturating_sub(40),
                                    height: 1,
                                },
                                glass_edge,
                            );
                            // A luminous orb instead of a flat app tile.
                            let (ox, oy, size) = if compact {
                                (r.x + 14, r.y + 22, 48)
                            } else {
                                (r.x + 24, r.y + 28, 64)
                            };
                            self.orb(ox - 4, oy - 4, size + 8, 0x0f3a3a);
                            self.orb(ox, oy, size, 0x1fa58f);
                            self.orb(ox + size / 8, oy + size / 16, size * 3 / 4, 0x3fd2b2);
                            self.icon(
                                Rect {
                                    x: r.x + if compact { 26 } else { 36 },
                                    y: r.y + if compact { 30 } else { 37 },
                                    width: if compact { 24 } else { 40 },
                                    height: if compact { 30 } else { 44 },
                                },
                                Icon::Material,
                                0x05201c,
                                2,
                            );
                            let text_x = r.x + if compact { 76 } else { 112 };
                            let text_y = r.y + if compact { 19 } else { 28 };
                            self.small(text_x, text_y, "NEBULA", shell_muted);
                            self.medium(text_x, text_y + 22, "Documenten", ink);
                            if compact {
                                self.icon(
                                    Rect {
                                        x: r.x + r.width - 36,
                                        y: r.y + (r.height - 18) / 2,
                                        width: 18,
                                        height: 18,
                                    },
                                    Icon::ChevronRight,
                                    private,
                                    1,
                                );
                            } else {
                                self.label(text_x, text_y + 52, "Je bibliotheek", shell_muted);
                                let pill = Rect {
                                    x: r.x + r.width - 176,
                                    y: r.y + (r.height - 48) / 2,
                                    width: 152,
                                    height: 48,
                                };
                                self.rounded(pill, private, 24);
                                let label = "Openen";
                                let label_w = self.measure(label, Size::Body, Weight::Semibold);
                                self.medium(
                                    pill.x + (pill.width - label_w) / 2,
                                    pill.y + 12,
                                    label,
                                    0x05201c,
                                );
                            }
                            let content_x = r.x + if compact { 76 } else { 24 };
                            let content_y = r.y + if compact { 68 } else { 140 };
                            let content_width =
                                r.width.saturating_sub(if compact { 128 } else { 48 });
                            let message = if matches!(view.status, Status::Failed(_)) {
                                Some(if compact {
                                    match view.status {
                                        Status::Failed(UiError::Storage(_)) => "Opslagfout",
                                        Status::Failed(UiError::NoFreeObject) => "Geen ruimte",
                                        _ => "Mislukt.",
                                    }
                                } else {
                                    status_label(view.status)
                                })
                            } else if view.list_loaded && view.objects.is_empty() {
                                Some(if compact {
                                    "Nog leeg"
                                } else {
                                    "Nog geen documenten. Maak je eerste in Nebula."
                                })
                            } else if !view.list_loaded {
                                Some(if compact {
                                    "Open app"
                                } else {
                                    "Open Nebula om je bibliotheek te laden."
                                })
                            } else {
                                None
                            };
                            if let Some(message) = message {
                                self.wrapped(
                                    content_x,
                                    content_y,
                                    message,
                                    content_width,
                                    if matches!(view.status, Status::Failed(_)) {
                                        danger
                                    } else {
                                        shell_muted
                                    },
                                );
                            } else {
                                let first = &view.objects[0];
                                let name = first
                                    .name
                                    .get(..first.name_length)
                                    .and_then(|bytes| core::str::from_utf8(bytes).ok())
                                    .unwrap_or("Naam niet leesbaar");
                                if compact {
                                    self.label(
                                        content_x,
                                        content_y,
                                        "Document gereed",
                                        shell_muted,
                                    );
                                } else {
                                    self.wrapped(content_x, content_y, name, content_width, ink);
                                }
                            }
                        }
                        if desktop.focus() == target {
                            self.focus_color(r, p.accent);
                        }
                    } else if target == Target::SearchField {
                        self.outlined(r, glass_raised, glass_edge, 12);
                        self.icon(
                            Rect {
                                x: r.x + 12,
                                y: r.y + 12,
                                width: 20,
                                height: 20,
                            },
                            Icon::Search,
                            shell_muted,
                            1,
                        );
                        self.label(
                            r.x + 44,
                            r.y + 10,
                            if desktop.query().is_empty() {
                                "Zoek met Signaal…"
                            } else {
                                desktop.query()
                            },
                            ink,
                        );
                        if desktop.focus() == target {
                            self.focus_color(r, p.accent);
                        }
                    }
                }
                if desktop.page() == Page::Search && !desktop.matches_material() {
                    let panel_width = w.saturating_sub(48).min(620);
                    self.label(
                        (w - panel_width) / 2 + 24,
                        if compact { 120 } else { 228 },
                        "Geen programma gevonden",
                        shell_muted,
                    );
                }
                let bar = crate::desktop::dock(w, h);
                // A floating capsule of dark glass, lit from above by a rim line.
                self.glass(bar, glass, 214, 28);
                self.stroke(bar, glass_edge, 28);
                self.rim(bar, 28);
                let controls = desktop.controls(viewport);
                if bar.width > 228 {
                    // Privacy as light, not as a prompt: a calm mint glow. Not a control.
                    let pinned = controls[2].map_or(bar, |(_, r, _)| r);
                    let chip = Rect {
                        x: pinned.x + 52,
                        y: bar.y + 14,
                        width: 104,
                        height: 28,
                    };
                    self.glass(chip, private, 30, 14);
                    self.orb(chip.x + 10, chip.y + 9, 10, private);
                    self.small(chip.x + 30, chip.y + 6, "Lokaal", private);
                }
                for (target, r, _) in controls.into_iter().flatten().take(4) {
                    let focused = desktop.focus() == target;
                    match target {
                        Target::Start => self.horizon_mark(r, focused),
                        Target::Search => {
                            self.glass(r, 0xffffff, if focused { 26 } else { 0 }, 22);
                            self.icon(
                                Rect {
                                    x: r.x + 12,
                                    y: r.y + 12,
                                    width: 20,
                                    height: 20,
                                },
                                Icon::Search,
                                ink,
                                1,
                            );
                            // Hairline between system buttons and apps.
                            self.glass(
                                Rect {
                                    x: r.x + 51,
                                    y: r.y + 10,
                                    width: 1,
                                    height: 24,
                                },
                                0xffffff,
                                40,
                                0,
                            );
                        }
                        Target::Pinned => {
                            self.glass(r, 0xffffff, if focused { 26 } else { 0 }, 22);
                            self.orb(r.x + 8, r.y + 8, 28, 0x1fa58f);
                            self.orb(r.x + 11, r.y + 9, 22, 0x2fc7a8);
                            self.icon(
                                Rect {
                                    x: r.x + 13,
                                    y: r.y + 12,
                                    width: 18,
                                    height: 20,
                                },
                                Icon::Material,
                                0x05201c,
                                1,
                            );
                            if desktop.page() == Page::Material {
                                // Running app: a short line of light under it.
                                self.rounded(
                                    Rect {
                                        x: r.x + 17,
                                        y: r.y + 41,
                                        width: 10,
                                        height: 2,
                                    },
                                    private,
                                    1,
                                );
                            }
                        }
                        _ => {
                            self.glass(r, 0xffffff, if focused { 26 } else { 0 }, 22);
                            self.icon(
                                Rect {
                                    x: r.x + 12,
                                    y: r.y + 12,
                                    width: 20,
                                    height: 20,
                                },
                                Icon::Power,
                                shell_muted,
                                1,
                            );
                        }
                    }
                    if focused {
                        self.focus_color(r, p.accent);
                    }
                }
            }
        }
    }
    fn pixel(&mut self, x: i64, y: i64, color: u32) {
        if x < i64::from(self.rect.x)
            || y < i64::from(self.rect.y)
            || x >= i64::from(self.rect.x + self.rect.width)
            || y >= i64::from(self.rect.y + self.rect.height)
        {
            return;
        }
        self.pixels[(y as usize - self.rect.y as usize) * self.rect.width as usize + x as usize
            - self.rect.x as usize] = color & 0xffffff;
    }
    fn fill(&mut self, rect: Rect, color: u32) {
        self.fill_physical(rect.physical(self.scale), color);
    }
    fn fill_physical(&mut self, r: Rect, color: u32) {
        let left = r.x.max(self.rect.x);
        let top = r.y.max(self.rect.y);
        let right =
            (u64::from(r.x) + u64::from(r.width)).min(u64::from(self.rect.x + self.rect.width));
        let bottom =
            (u64::from(r.y) + u64::from(r.height)).min(u64::from(self.rect.y + self.rect.height));
        for y in u64::from(top)..bottom {
            for x in u64::from(left)..right {
                self.pixel(x as i64, y as i64, color);
            }
        }
    }
    fn rounded(&mut self, rect: Rect, color: u32, radius: u32) {
        let r = rect.physical(self.scale);
        let f = self.scale.factor();
        self.canvas().rounded_rect(
            GraphicRect::new(r.x as i32, r.y as i32, r.width, r.height),
            radius * f,
            color,
        );
    }
    fn focus(&mut self, r: Rect) {
        self.focus_color(r, self.palette.accent);
    }
    fn focus_color(&mut self, r: Rect, color: u32) {
        let gap = d::FOCUS_OFFSET;
        let r = Rect {
            x: r.x.saturating_sub(gap),
            y: r.y.saturating_sub(gap),
            width: r.width + 2 * gap,
            height: r.height + 2 * gap,
        }
        .physical(self.scale);
        let factor = self.scale.factor();
        self.canvas().stroke_rounded_rect(
            GraphicRect::new(r.x as i32, r.y as i32, r.width, r.height),
            (d::CONTROL_RADIUS + gap) * factor,
            d::FOCUS_WIDTH * factor,
            color,
        );
    }
    fn orb(&mut self, x: u32, y: u32, diameter: u32, color: u32) {
        let f = self.scale.factor();
        self.canvas().ellipse(
            GraphicRect::new((x * f) as i32, (y * f) as i32, diameter * f, diameter * f),
            color,
        );
    }
    /// Light from above: a soft highlight along the top edge of a glass surface.
    fn rim(&mut self, r: Rect, radius: u32) {
        let inset = radius.min(r.width / 3);
        let line = |x, width| Rect {
            x,
            y: r.y + 1,
            width,
            height: 1,
        };
        self.glass(line(r.x + inset, r.width - 2 * inset), 0xffffff, 46, 0);
        self.glass(line(r.x + r.width / 4, r.width / 2), 0xbff5e8, 70, 0);
    }
    /// The Nieuw OS mark: an eclipse of light rising over a dark horizon.
    fn horizon_mark(&mut self, r: Rect, focused: bool) {
        if self.high_contrast {
            let p = self.palette;
            self.rounded(r, p.background, 22);
            self.stroke(r, p.border, 22);
            let (cx, cy) = (r.x + r.width / 2, r.y + r.height / 2);
            self.orb(cx - 13, cy - 13, 26, p.accent);
            self.orb(cx - 9, cy - 5, 18, p.background);
            if focused {
                self.focus(r);
            }
            return;
        }
        self.glass(r, 0xffffff, if focused { 26 } else { 0 }, 22);
        let (cx, cy) = (r.x + r.width / 2, r.y + r.height / 2);
        self.orb(cx - 15, cy - 15, 30, 0x0f3a3a);
        self.orb(cx - 13, cy - 13, 26, 0x6fe3c6);
        self.orb(cx - 9, cy - 5, 18, 0x08141c);
        self.orb(cx + 6, cy - 12, 4, 0xffffff);
    }
    fn shell_button(&mut self, r: Rect, focused: bool) {
        let fill = if self.high_contrast {
            if focused {
                self.palette.accent_soft
            } else {
                self.palette.background
            }
        } else if focused {
            GLASS_HOVER
        } else {
            GLASS_RAISED
        };
        self.rounded(r, fill, 12);
        self.stroke(
            r,
            if self.high_contrast {
                self.palette.border
            } else {
                GLASS_EDGE
            },
            12,
        );
    }
    fn glass(&mut self, rect: Rect, color: u32, alpha: u8, radius: u32) {
        let r = rect.physical(self.scale);
        let f = self.scale.factor();
        self.canvas().translucent_rounded_rect(
            GraphicRect::new(r.x as i32, r.y as i32, r.width, r.height),
            radius * f,
            color,
            alpha,
        );
    }
    fn stroke(&mut self, rect: Rect, color: u32, radius: u32) {
        let r = rect.physical(self.scale);
        let f = self.scale.factor();
        self.canvas().stroke_rounded_rect(
            GraphicRect::new(r.x as i32, r.y as i32, r.width, r.height),
            radius * f,
            f,
            color,
        );
    }
    fn outlined(&mut self, r: Rect, fill: u32, border: u32, radius: u32) {
        self.rounded(r, border, radius);
        if r.width > 2 && r.height > 2 {
            self.rounded(
                Rect {
                    x: r.x + 1,
                    y: r.y + 1,
                    width: r.width - 2,
                    height: r.height - 2,
                },
                fill,
                radius.saturating_sub(1),
            );
        }
    }
    fn button(&mut self, r: Rect, label: &str, focused: bool, enabled: bool, style: ButtonStyle) {
        let p = self.palette;
        let margin = if focused { d::FOCUS_OFFSET + 2 } else { 0 };
        let paint_bounds = Rect {
            x: r.x.saturating_sub(margin),
            y: r.y.saturating_sub(margin),
            width: r.width + 2 * margin,
            height: r.height + 2 * margin,
        };
        if !paint_bounds.physical(self.scale).intersects(self.rect) {
            return;
        }
        let hovered = enabled && self.cursor.is_some_and(|(x, y)| r.contains(x, y));
        let (background, border, foreground) = if !enabled {
            if self.high_contrast {
                (p.surface, p.muted, p.muted)
            } else {
                (self.divider(), self.divider(), p.muted)
            }
        } else {
            match style {
                ButtonStyle::Primary => (
                    p.accent,
                    if hovered && !self.high_contrast {
                        p.text
                    } else {
                        p.accent
                    },
                    p.surface,
                ),
                ButtonStyle::Danger => (p.surface, self.danger(), self.danger()),
                _ => (
                    if hovered { p.accent_soft } else { p.surface },
                    if self.high_contrast && hovered {
                        p.accent_soft
                    } else {
                        p.border
                    },
                    self.selected(hovered, p.text),
                ),
            }
        };
        self.outlined(r, background, border, d::CONTROL_RADIUS);
        if self.high_contrast && !enabled {
            // A dashed boundary distinguishes unavailable controls without color.
            for x in (r.x + d::CONTROL_RADIUS..r.x + r.width - d::CONTROL_RADIUS).step_by(8) {
                for y in [r.y, r.y + r.height - 1] {
                    self.fill(
                        Rect {
                            x,
                            y,
                            width: 4,
                            height: 1,
                        },
                        background,
                    );
                }
            }
            for y in (r.y + d::CONTROL_RADIUS..r.y + r.height - d::CONTROL_RADIUS).step_by(8) {
                for x in [r.x, r.x + r.width - 1] {
                    self.fill(
                        Rect {
                            x,
                            y,
                            width: 1,
                            height: 4,
                        },
                        background,
                    );
                }
            }
        }
        if focused {
            self.focus(r);
        }
        let width = self
            .measure(label, Size::Body, Weight::Semibold)
            .min(r.width.saturating_sub(16));
        let x = r.x + r.width.saturating_sub(width) / 2;
        let line = self.font(Size::Body, Weight::Semibold).height() / self.scale.factor();
        self.elided(
            x,
            r.y + r.height.saturating_sub(line) / 2,
            label,
            r.width.saturating_sub(16),
            (Size::Body, Weight::Semibold),
            foreground,
        );
    }
    fn back_button(&mut self, r: Rect, focused: bool) {
        let p = self.palette;
        if self.cursor.is_some_and(|(x, y)| r.contains(x, y)) {
            self.rounded(r, p.accent_soft, 6);
        }
        self.icon(
            Rect {
                x: r.x + 4,
                y: r.y + 12,
                width: 20,
                height: 20,
            },
            Icon::ChevronLeft,
            self.control_text(r, true),
            1,
        );
        if r.width >= 100 {
            self.medium(r.x + 30, r.y + 10, "Terug", self.control_text(r, true));
        }
        if focused {
            self.focus(r);
        }
    }
    fn arrow(&mut self, r: Rect, previous: bool, focused: bool, enabled: bool) {
        self.button(r, "", focused, enabled, ButtonStyle::Secondary);
        for row in 0..13u32 {
            let delta = row.abs_diff(6);
            let x = if previous {
                r.x + 19 + delta
            } else {
                r.x + 25 - delta
            };
            self.fill(
                Rect {
                    x,
                    y: r.y + 16 + row,
                    width: 2,
                    height: 2,
                },
                self.control_text(r, enabled),
            );
        }
    }
    fn proportional_character(&mut self, x: u32, y: u32, character: char, color: u32) {
        let font = self.font(Size::Body, Weight::Regular);
        let mut encoded = [0; 4];
        self.canvas().text(
            x as i32,
            y as i32,
            character.encode_utf8(&mut encoded),
            font,
            color,
        );
    }
    fn canvas(&mut self) -> Canvas<'_> {
        Canvas::new(
            GraphicRect::new(
                self.rect.x as i32,
                self.rect.y as i32,
                self.rect.width,
                self.rect.height,
            ),
            self.pixels,
        )
        .expect("validated private tile")
    }
    fn font(&self, size: Size, weight: Weight) -> Font {
        Font::new(size, weight, self.scale == Scale::Percent200)
    }
    fn measure(&self, label: &str, size: Size, weight: Weight) -> u32 {
        self.font(size, weight)
            .measure(label)
            .div_ceil(self.scale.factor())
    }
    fn ui_text(&mut self, x: u32, y: u32, label: &str, size: Size, weight: Weight, color: u32) {
        let font = self.font(size, weight);
        let f = self.scale.factor();
        self.canvas()
            .text((x * f) as i32, (y * f) as i32, label, font, color);
    }
    fn label(&mut self, x: u32, y: u32, label: &str, color: u32) {
        self.ui_text(x, y, label, Size::Body, Weight::Regular, color);
    }
    fn small(&mut self, x: u32, y: u32, label: &str, color: u32) {
        self.ui_text(x, y, label, Size::Small, Weight::Regular, color);
    }
    fn medium(&mut self, x: u32, y: u32, label: &str, color: u32) {
        self.ui_text(x, y, label, Size::Body, Weight::Semibold, color);
    }
    fn icon(&mut self, r: Rect, icon: Icon, color: u32, stroke: u32) {
        let r = r.physical(self.scale);
        if !r.intersects(self.rect) {
            return;
        }
        let f = self.scale.factor();
        self.canvas().icon(
            GraphicRect::new(r.x as i32, r.y as i32, r.width, r.height),
            icon,
            color,
            stroke * f,
        );
    }
    fn wrapped(&mut self, x: u32, mut y: u32, label: &str, width: u32, color: u32) {
        let mut rest = label;
        while !rest.is_empty() {
            if y * self.scale.factor() >= self.rect.y + self.rect.height {
                return;
            }
            let mut take = rest.len();
            let mut space = None;
            for (index, ch) in rest.char_indices() {
                if ch == '\n' {
                    take = index;
                    break;
                }
                if ch.is_whitespace() {
                    space = Some(index);
                }
                if self.measure(&rest[..index + ch.len_utf8()], Size::Body, Weight::Regular) > width
                {
                    take = space.filter(|i| *i > 0).unwrap_or(index.max(ch.len_utf8()));
                    break;
                }
            }
            self.label(x, y, rest[..take].trim_end(), color);
            rest = rest[take..].trim_start_matches(char::is_whitespace);
            y = y.saturating_add(d::LINE_HEIGHT);
        }
    }
    fn title(&mut self, x: u32, y: u32, title: &str) {
        self.title_color(x, y, title, self.palette.text);
    }
    fn title_color(&mut self, x: u32, y: u32, title: &str, color: u32) {
        self.ui_text(x, y, title, Size::Title, Weight::Semibold, color);
    }
}
/// Line count of `Paint::wrapped` for a body-text label; keep both in step.
fn is_workspace(screen: Screen) -> bool {
    matches!(
        screen,
        Screen::Rename
            | Screen::Organize
            | Screen::History
            | Screen::Filter
            | Screen::Deleted
            | Screen::ConfirmPurge
    )
}
fn wrapped_lines(label: &str, width: u32, scale: Scale) -> u32 {
    let font = Font::new(Size::Body, Weight::Regular, scale == Scale::Percent200);
    let (mut rest, mut lines) = (label, 0);
    while !rest.is_empty() {
        let mut take = rest.len();
        let mut space = None;
        for (index, ch) in rest.char_indices() {
            if ch == '\n' {
                take = index;
                break;
            }
            if ch.is_whitespace() {
                space = Some(index);
            }
            if font
                .measure(&rest[..index + ch.len_utf8()])
                .div_ceil(scale.factor())
                > width
            {
                take = space.filter(|i| *i > 0).unwrap_or(index.max(ch.len_utf8()));
                break;
            }
        }
        rest = rest[take..].trim_start_matches(char::is_whitespace);
        lines += 1;
    }
    lines
}
fn blend(front: u32, back: u32, alpha: u8) -> u32 {
    let a = u32::from(alpha);
    let mut result = 0;
    for shift in [0, 8, 16] {
        let channel =
            (((front >> shift) & 255) * a + ((back >> shift) & 255) * (255 - a) + 127) / 255;
        result |= channel << shift;
    }
    result
}
