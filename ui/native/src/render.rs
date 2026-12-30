//! Scalar private-RAM tiles. No framebuffer mapping, device I/O or syscall.
use crate::{
    compare::{Kind, Line, Span, LINES},
    controller::{DocumentTool, Error as UiError, Focus, Screen, Status, View},
    design as d, text, Rect, Scale, Viewport, TILE_HEIGHT, TILE_WIDTH,
};
use nieuw_os_document_session::volume::ListEntry;
use nieuw_os_graphics::text::labels::{Key, Labels, UI};
use nieuw_os_graphics::theme::{self, Palette};
use nieuw_os_graphics::tokens::{component::horizon_files as files, dark, light};
use nieuw_os_graphics::{cursor, Canvas, Font, Icon, Rect as GraphicRect, Size, Weight};

pub const MAX_TEXT_ROWS: usize = 48;
/// Room for "Current" or "Proposed" before a stacked line, and the space
/// between two columns.
const COMPARE_TAG: u32 = 76;
const COMPARE_GAP: u32 = 16;
// The help of the version history names this number.
const _: () = assert!(volume_core::HISTORY == 2);
/// Fixed material nodes, pagination controls and one entry per domain object.
pub const MAX_SEMANTIC_NODES: usize = 24 + volume_core::PER_DOMAIN;
// Keep the opaque palette and key material together when switching themes.
struct FileColors {
    palette: Palette,
    key_base: u32,
    key_ink: u32,
    key_light: u32,
    reflex: u32,
    danger: u32,
}

impl FileColors {
    fn new(high_contrast: bool, light: bool, wide_list: bool) -> Self {
        use theme::rgb;
        macro_rules! horizon {
            ($t:ident, $base:expr, $danger:expr) => {
                Self {
                    palette: Palette {
                        background: rgb($t::HORIZON_BG),
                        surface: rgb($t::HORIZON_PANEL),
                        text: rgb($t::HORIZON_INK),
                        muted: rgb($t::HORIZON_MUTED),
                        accent: rgb($t::HORIZON_ACCENT),
                        accent_soft: rgb($t::HORIZON_LIT),
                        border: nieuw_os_graphics::blend(
                            $t::HORIZON_HAIR,
                            $t::HORIZON_BG,
                            ($t::HORIZON_HAIR >> 24) as u8,
                        ),
                        ..$base
                    },
                    key_base: rgb($t::HORIZON_KEY_BASE),
                    key_ink: rgb($t::HORIZON_KEY_INK),
                    key_light: rgb($t::HORIZON_KEY_LIGHT),
                    reflex: $t::HORIZON_REFLEX,
                    danger: $danger,
                }
            };
        }
        if light && !high_contrast {
            return horizon!(light, theme::ORBITAAL_LIGHT, rgb(light::COLOR_DANGER));
        }
        let mut colors = horizon!(dark, theme::ORBITAAL_DARK, d::DANGER);
        if high_contrast {
            colors.palette = theme::HIGH_CONTRAST;
            colors.danger = theme::HIGH_CONTRAST_DANGER;
        } else if !wide_list {
            colors.palette = theme::ORBITAAL_DARK;
        }
        colors
    }
}

#[cfg(not(target_os = "none"))]
use preview_colors::*;
#[cfg(not(target_os = "none"))]
mod preview_colors {
    use super::theme;
    use nieuw_os_graphics::tokens::dark;

    /// Drops the token alpha: these roles are drawn opaque.
    pub(super) const fn rgb(argb: u32) -> u32 {
        argb & 0x00ff_ffff
    }
    // Orbitaal dark shell roles (ds-1.1 tokens). Kept here: only the shell draws on
    // wallpaper. Glass is the opaque `transparency_opaque` material.
    pub(super) const GLASS: u32 = rgb(dark::transparency_opaque::MATERIAL_GLASS);
    pub(super) const GLASS_RAISED: u32 = rgb(dark::COLOR_SURFACE_RAISED);
    pub(super) const GLASS_HOVER: u32 = theme::ORBITAAL_DARK.accent_soft;
    pub(super) const GLASS_EDGE: u32 = rgb(dark::COLOR_LINE);
    pub(super) const SHELL_MUTED: u32 = rgb(dark::COLOR_TEXT_MUTED);
    pub(super) const INK: u32 = rgb(dark::COLOR_TEXT);
    /// Former mint "private" accent; Orbitaal has no accent hue (MF2): silver rim light.
    pub(super) const PRIVATE: u32 = rgb(dark::COLOR_SILVER);
    // App tile and mark: neutral tile tokens with dark ink, no teal.
    pub(super) const TILE: u32 = rgb(dark::MATERIAL_TILE_FG);
    pub(super) const TILE_LIGHT: u32 = rgb(dark::MATERIAL_TILE_PC);
    pub(super) const ON_TILE: u32 = rgb(dark::COLOR_BUTTON_PRIMARY_TEXT);
    pub(super) const HALO: u32 = rgb(dark::COLOR_SURFACE_RAISED);
    pub(super) const SHADE: u32 = rgb(dark::COLOR_BG);
    /// Base of the translucent white-ish glass tints (hover, hairlines).
    pub(super) const LIGHT: u32 = rgb(dark::COLOR_HOVER);
    pub(super) const RIM: u32 = rgb(dark::COLOR_RIM_A);
}

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    text_percent: u16,
    line_height: u16,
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
    /// Deleted only: beside the title.
    pub purge_all: Rect,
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
    pub(crate) documents: Rect,
    width: u32,
    height: u32,
    content_left: u32,
    detail_x: Option<u32>,
    scale: Scale,
}
#[derive(Clone, Copy)]
pub(crate) struct FileAction {
    pub focus: Focus,
    pub bounds: Rect,
    pub after: usize,
}

pub(crate) struct EditorButton((SemanticId, Focus), Key, Key);
impl EditorButton {
    pub(crate) fn focus(&self) -> Focus {
        let (_, focus) = self.0;
        focus
    }
}

impl Layout {
    pub fn new(viewport: Viewport) -> Self {
        let width = viewport.logical_width();
        let height = viewport.logical_height();
        let compact = height < 360;
        let controls_y = if compact { 48 } else { 80 };
        let content_left = d::PAD;
        let button_width = (width - 2 * d::PAD - d::BUTTON_GAP) / 2;
        // `.btn.lg` footer halves: panel insets and one button gap between them.
        let new_width = 164;
        let back_width = 100;
        let modal = Rect {
            x: d::PAD,
            y: (height - 208) / 2,
            width: width - 2 * d::PAD,
            height: 208,
        };
        let modal_button = (modal.width - 2 * d::PANEL_INSET - d::BUTTON_GAP) / 2;
        let panel = Rect {
            x: 16,
            y: 16,
            width: width - 32,
            height: height - 80,
        };
        let mut layout = Self {
            search: Rect {
                x: content_left,
                y: if compact { 96 } else { 140 },
                width: width - content_left - d::PAD - 136,
                height: d::FIELD_HEIGHT,
            },
            filter: Rect {
                x: width - d::PAD - 128,
                y: if compact { 96 } else { 140 },
                width: 128,
                height: d::BUTTON_HEIGHT,
            },
            rename: Rect {
                x: 136,
                y: d::PAD,
                width: 120,
                height: d::BUTTON_HEIGHT,
            },
            organize: Rect {
                x: 264,
                y: d::PAD,
                width: 104,
                height: d::BUTTON_HEIGHT,
            },
            history: Rect {
                x: 376,
                y: d::PAD,
                width: 132,
                height: d::BUTTON_HEIGHT,
            },
            workspace_panel: panel,
            // Only a workspace screen shows these: `for_screen` places them.
            form_input: Rect::default(),
            form_confirm: Rect::default(),
            form_cancel: Rect::default(),
            form_restore: Rect::default(),
            purge_all: Rect::default(),
            preview: Rect::default(),
            new: Rect {
                x: content_left,
                y: controls_y,
                width: if width >= 560 {
                    new_width
                } else {
                    button_width
                },
                height: d::BUTTON_HEIGHT,
            },
            refresh: Rect {
                x: content_left
                    + if width >= 560 {
                        new_width
                    } else {
                        button_width
                    }
                    + d::BUTTON_GAP,
                y: controls_y,
                width: if width >= 560 {
                    d::ICON_BUTTON
                } else {
                    button_width
                },
                height: d::BUTTON_HEIGHT,
            },
            back: Rect {
                x: d::PAD,
                y: d::PAD,
                width: if width < 480 {
                    d::ICON_BUTTON
                } else {
                    back_width
                },
                height: d::BUTTON_HEIGHT,
            },
            save: Rect {
                x: width - d::PAD - if width < 480 { 100 } else { 112 },
                y: d::PAD,
                width: if width < 480 { 100 } else { 112 },
                height: d::BUTTON_HEIGHT,
            },
            tool: Rect {
                x: d::PAD
                    + if width < 480 {
                        d::ICON_BUTTON
                    } else {
                        back_width
                    }
                    + d::BUTTON_GAP,
                y: d::PAD,
                width: if width < 480 { 108 } else { 156 },
                height: d::BUTTON_HEIGHT,
            },
            context_menu: Rect {
                x: width - d::PAD - d::ICON_BUTTON,
                y: 68,
                width: d::ICON_BUTTON,
                height: d::ICON_BUTTON,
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
                x: width - d::PAD - 2 * d::ICON_BUTTON - d::BUTTON_GAP,
                y: if compact { 4 } else { 20 },
                width: d::ICON_BUTTON,
                height: d::ICON_BUTTON,
            },
            list_next: Rect {
                x: width - d::PAD - d::ICON_BUTTON,
                y: if compact { 4 } else { 20 },
                width: d::ICON_BUTTON,
                height: d::ICON_BUTTON,
            },
            modal,
            modal_save: Rect {
                x: modal.x + d::PANEL_INSET,
                y: modal.y + 104,
                width: modal_button,
                height: d::DIALOG_BUTTON_HEIGHT,
            },
            modal_cancel: Rect {
                x: modal.x + d::PANEL_INSET + modal_button + d::BUTTON_GAP,
                y: modal.y + 104,
                width: modal_button,
                height: d::DIALOG_BUTTON_HEIGHT,
            },
            modal_discard: Rect {
                x: modal.x + d::PANEL_INSET,
                y: modal.y + 104 + d::DIALOG_BUTTON_HEIGHT + d::BUTTON_GAP,
                width: modal.width - 2 * d::PANEL_INSET,
                height: d::DIALOG_BUTTON_HEIGHT,
            },
            documents: Rect {
                x: width - d::PAD - 3 * d::ICON_BUTTON - 2 * d::BUTTON_GAP,
                y: if compact { 4 } else { 20 },
                width: d::ICON_BUTTON,
                height: d::ICON_BUTTON,
            },
            recently_deleted: Rect {
                x: width - d::PAD - if width >= 560 { 168 } else { 104 },
                y: height - if compact { 36 } else { 60 } - d::BUTTON_HEIGHT,
                width: if width >= 560 { 168 } else { 104 },
                height: d::BUTTON_HEIGHT,
            },
            width,
            height,
            content_left,
            detail_x: None,
            text_percent: viewport.text_percent,
            line_height: (d::LINE_HEIGHT * u32::from(viewport.text_percent) / 100) as u16,
            scale: viewport.scale(),
        };
        // Horizon .filesDesk divides the area inside the gutters 1.2:1.
        // On short and narrow surfaces keep a single scrollable column.
        if width > 720 && !compact {
            let inset = width * files::INSET_PERCENT / 100;
            let column = (width - 3 * inset) * 6 / 11;
            let right = inset + column;
            let gap = files::NAV_GAP;
            let grow = if height >= 480 {
                (layout.line_height() - d::LINE_HEIGHT) * 2 / 3
            } else {
                0
            };
            let size = files::TARGET + grow;
            layout.recently_deleted.height += grow;
            layout.recently_deleted.y -= grow;
            layout.recently_deleted.width += grow * 5;
            layout.recently_deleted.x -= grow * 5;
            let top = files::TOP;
            layout.detail_x = Some(right + inset);
            layout.content_left = inset + files::LIST_PAD;
            layout.documents = Rect {
                x: inset,
                y: top,
                width: 152 + grow * 8,
                height: size,
            };
            layout.status.x = inset;
            layout.status.width = width - inset - d::PAD;
            layout.list_next = Rect {
                x: width - inset - size,
                y: top,
                width: size,
                height: size,
            };
            layout.list_previous = Rect {
                x: layout.list_next.x - size - gap,
                ..layout.list_next
            };
            // Keep the search and project controls after New and Refresh,
            // in the same row as their Tab and semantic traversal.
            let header = top + size + files::SECTION_GAP - grow / 2;
            let field_x = right + inset;
            layout.filter = Rect {
                x: width - inset - 116 - grow * 3,
                y: header,
                width: 116 + grow * 3,
                height: size,
            };
            layout.search = Rect {
                x: field_x,
                y: header,
                width: layout.filter.x - gap - field_x,
                height: size,
            };
            layout.title_y = header;
            layout.refresh = Rect {
                x: right - size,
                y: header,
                width: size,
                height: size,
            };
            layout.new = Rect {
                x: right - size - gap - new_width,
                y: header,
                width: new_width,
                height: size,
            };
            layout.list_top = header + size + files::TOP + files::LIST_PAD - grow / 2;
        }
        layout
    }
    pub fn for_screen(viewport: Viewport, screen: Screen) -> Self {
        let mut layout = Self::new(viewport);
        if screen == Screen::Kept {
            layout.modal_save.width = layout.modal_discard.width;
        }
        let (width, height) = (layout.width, layout.height);
        let compact = height < 360;
        if width >= 700 {
            let grow = if layout.detail_x.is_some() {
                layout.documents.height - files::TARGET
            } else {
                0
            };
            if grow == 0 {
                layout.rename.x = d::PAD;
                layout.organize.x = d::PAD + 128;
                layout.history.x = d::PAD + 240;
            } else {
                // Both rows use the same three columns, clear of the menu.
                let pitch = (layout.context_menu.x - d::PAD) / 3;
                layout.back.width = pitch - d::BUTTON_GAP;
                layout.back.height += grow;
                layout.tool = Rect {
                    x: d::PAD + pitch,
                    ..layout.back
                };
                layout.save = Rect {
                    x: d::PAD + 2 * pitch,
                    ..layout.back
                };
                layout.rename = layout.back;
                layout.organize = layout.tool;
                layout.history = layout.save;
            }
            layout.rename.y = 80 + grow;
            layout.organize.y = layout.rename.y;
            layout.history.y = layout.rename.y;
            let bottom = layout.editor.y + layout.editor.height;
            layout.editor.y = if compact {
                // The title shares the top row on short surfaces.
                layout.rename.y + layout.rename.height + 8
            } else {
                216 + 4 * grow
            };
            layout.editor.height = bottom
                .saturating_sub(layout.editor.y)
                .max(32 + d::LINE_HEIGHT);
        }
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
            x: panel.x + d::PANEL_INSET,
            y: panel.y + if compact { 36 } else { 100 },
            width: panel.width - 2 * d::PANEL_INSET,
            height: d::FIELD_HEIGHT,
        };
        let half = panel.width / 2 - d::PANEL_INSET - d::BUTTON_GAP / 2;
        layout.form_confirm = Rect {
            x: panel.x + d::PANEL_INSET + half + d::BUTTON_GAP,
            y: panel.y + panel.height - d::ROW_PITCH,
            width: half,
            height: d::DIALOG_BUTTON_HEIGHT,
        };
        layout.form_cancel = Rect {
            x: panel.x + d::PANEL_INSET,
            y: panel.y + panel.height - d::ROW_PITCH,
            width: half,
            height: d::DIALOG_BUTTON_HEIGHT,
        };
        if screen == Screen::History {
            let available = panel.width - 2 * (d::PANEL_INSET + d::BUTTON_GAP);
            let side = available * 3 / 10;
            layout.form_cancel.width = side;
            layout.form_confirm.x = layout.form_cancel.x + side + d::BUTTON_GAP;
            layout.form_confirm.width = available - 2 * side;
            layout.form_restore = Rect {
                x: layout.form_confirm.x + layout.form_confirm.width + d::BUTTON_GAP,
                ..layout.form_cancel
            };
        }
        if screen == Screen::Deleted {
            // Two-row footer: the selection's actions, then Terug at full width.
            layout.form_restore = Rect {
                y: layout.form_cancel.y - d::ROW_PITCH,
                ..layout.form_cancel
            };
            layout.form_confirm.y -= d::ROW_PITCH;
            layout.form_cancel.width = panel.width - 2 * d::PANEL_INSET;
            layout.purge_all = Rect {
                x: panel.x + panel.width - d::PANEL_INSET - 120,
                y: panel.y + if compact { 2 } else { 12 },
                width: 120,
                height: d::ICON_BUTTON,
            };
        }
        if matches!(screen, Screen::History | Screen::Conflict) {
            // `.btn` icon squares like the list pagers, beside the title.
            layout.list_next = Rect {
                x: panel.x + panel.width - d::PANEL_INSET - d::ICON_BUTTON,
                y: panel.y + if compact { 2 } else { 12 },
                width: d::ICON_BUTTON,
                height: d::ICON_BUTTON,
            };
            layout.list_previous = Rect {
                x: layout.list_next.x - d::ICON_BUTTON - d::BUTTON_GAP,
                ..layout.list_next
            };
        }
        layout.preview = Rect {
            x: panel.x + d::PANEL_INSET,
            y: panel.y + if compact { 92 } else { 164 },
            width: panel.width - 2 * d::PANEL_INSET,
            height: panel.height.saturating_sub(if compact { 164 } else { 232 }),
        };
        layout
    }
    pub fn collection_slot(&self, index: usize) -> Rect {
        let width = (self.workspace_panel.width - 2 * d::PANEL_INSET - 3 * d::GAP) / 4;
        Rect {
            x: self.workspace_panel.x + d::PANEL_INSET + index as u32 * (width + d::GAP),
            y: self.form_input.y + if self.height < 360 { 48 } else { 52 },
            width,
            height: d::ROW_HEIGHT,
        }
    }
    pub fn filter_slot(&self, index: usize) -> Rect {
        if self.height < 360 && index == crate::workspace::PROTECTED_SLOT {
            // Two rows of three are full. This screen has no confirm button.
            return self.form_confirm;
        }
        let columns = if self.height < 360 { 3 } else { 2 };
        let width =
            (self.workspace_panel.width - 2 * d::PANEL_INSET - (columns - 1) * d::GAP) / columns;
        Rect {
            x: self.workspace_panel.x
                + d::PANEL_INSET
                + (index as u32 % columns) * (width + d::GAP),
            y: self.workspace_panel.y
                + if self.height < 360 { 52 } else { 84 }
                + (index as u32 / columns) * d::ROW_PITCH,
            width,
            height: d::ROW_HEIGHT,
        }
    }
    /// Keep a full line visible even in the shortest split window.
    #[inline(never)]
    fn comparison_line(&self) -> (u32, u16) {
        let room = self.preview.height.saturating_sub(8).max(d::LINE_HEIGHT);
        let percent = u32::from(self.text_percent).min(room * 100 / d::LINE_HEIGHT);
        (d::LINE_HEIGHT * percent / 100, percent as u16)
    }
    pub(crate) fn comparison_font(&self) -> Font {
        self.body_at(self.comparison_line().1)
    }
    /// Whether both texts are stacked instead of side by side, the visual lines
    /// of text and the width of one text.
    pub fn comparison(&self) -> (bool, usize, u32) {
        let lines =
            (self.preview.height.saturating_sub(8) / self.comparison_line().0).max(1) as usize;
        let width = self.preview.width - 24;
        if width < 496 || lines < 3 {
            (true, lines, width - COMPARE_TAG)
        } else {
            // One line names the two columns.
            (false, lines - 1, (width - COMPARE_GAP) / 2)
        }
    }
    pub fn history_slot(&self, selector: usize) -> Rect {
        let width = (self.workspace_panel.width - 2 * d::PANEL_INSET - d::GAP) / 2;
        Rect {
            x: self.workspace_panel.x
                + d::PANEL_INSET
                + (selector.saturating_sub(1) as u32) * (width + d::GAP),
            y: self.workspace_panel.y + if self.height < 360 { 40 } else { 100 },
            width,
            height: d::ROW_HEIGHT,
        }
    }
    // Split the entire track into adjacent targets, including the spaces
    // between buttons. Conflict actions keep their independent two slots.
    pub(crate) fn history_target(&self, at: usize, count: usize) -> Rect {
        let mut r = self.history_slot(1);
        let width = self.workspace_panel.width - 2 * d::PANEL_INSET;
        let edge = |i: usize| width * i as u32 / count as u32;
        r.x += edge(at);
        r.width = edge(at + 1) - edge(at);
        if self.height >= 360 && count > 1 {
            r.height = self.preview.y - r.y;
        }
        r
    }
    pub(crate) fn for_workspace(viewport: Viewport, screen: Screen, deleted: usize) -> Self {
        let mut layout = Self::for_screen(viewport, screen);
        if screen == Screen::Deleted && deleted > layout.deleted_rows() {
            // `.btn` icon squares like the list pagers, centred on the Back row.
            let back = &mut layout.form_cancel;
            let step = d::ICON_BUTTON + d::BUTTON_GAP;
            layout.list_previous = Rect {
                x: back.x,
                y: back.y + (back.height - d::ICON_BUTTON) / 2,
                width: d::ICON_BUTTON,
                height: d::ICON_BUTTON,
            };
            layout.list_next = Rect {
                x: back.x + step,
                ..layout.list_previous
            };
            back.x += 2 * step;
            back.width -= 2 * step;
        }
        layout
    }
    /// One "Recent verwijderd" row per line between the heading and the footer.
    #[inline(never)]
    pub fn deleted_slot(&self, row: usize) -> Rect {
        Rect {
            x: self.workspace_panel.x + d::PANEL_INSET,
            y: self.workspace_panel.y
                + if self.height < 360 { 40 } else { 100 }
                + row as u32 * d::ROW_PITCH,
            width: self.workspace_panel.width - 2 * d::PANEL_INSET,
            height: d::ROW_HEIGHT,
        }
    }
    pub fn deleted_rows(&self) -> usize {
        let top = self.deleted_slot(0).y;
        // The last row needs no gap below it before the footer.
        ((self.form_confirm.y.saturating_sub(top) + d::SPACE) / d::ROW_PITCH).max(1) as usize
    }
    pub fn line_height(&self) -> u32 {
        u32::from(self.line_height)
    }
    pub fn text_font(&self) -> Font {
        self.body_at(self.text_percent)
    }
    #[inline(never)]
    fn body_at(&self, percent: u16) -> Font {
        Font::new(Size::Body, Weight::Regular, self.scale == Scale::Percent200).percent(percent)
    }
    pub fn text_metrics(&self) -> text::Proportional {
        text::Proportional::new(
            self.text_font(),
            self.editor.width.saturating_sub(40) * self.scale.factor(),
        )
    }
    pub fn text_left(&self) -> u32 {
        self.editor.x + 20
    }
    // Reading order is shared by the toolbar, input and semantic traversal.
    #[inline(never)]
    pub(crate) fn editor_buttons(
        &self,
        view: &View<'_>,
        visit: &mut dyn FnMut(&EditorButton, &Rect, bool),
    ) {
        use Key::*;
        let toolbar_enabled = !view.saving && view.screen == Screen::Editor;
        visit(
            &EditorButton((SemanticId::Back, Focus::Back), editor_back, back_files),
            &self.back,
            true,
        );
        visit(
            match view.tool {
                DocumentTool::Write => &EditorButton(
                    (SemanticId::DocumentTool, Focus::Tool),
                    editor_read,
                    editor_read_f4,
                ),
                DocumentTool::Read => &EditorButton(
                    (SemanticId::DocumentTool, Focus::Tool),
                    editor_write,
                    editor_write_f4,
                ),
            },
            &self.tool,
            toolbar_enabled,
        );
        visit(
            if view.saving {
                &EditorButton(
                    (SemanticId::Save, Focus::CancelSave),
                    editor_cancel,
                    editor_cancel_save,
                )
            } else if view.conflicted {
                &EditorButton(
                    (SemanticId::Save, Focus::Save),
                    conflict_choose,
                    conflict_choose,
                )
            } else {
                &EditorButton((SemanticId::Save, Focus::Save), editor_save, editor_save)
            },
            &self.save,
            view.saving || view.save_works(),
        );
        if self.width >= 700 {
            let editable = view.can_save && !view.saving;
            visit(
                &EditorButton(
                    (SemanticId::Rename, Focus::Rename),
                    editor_rename,
                    editor_rename_hint,
                ),
                &self.rename,
                editable,
            );
            visit(
                if view.protected {
                    &EditorButton(
                        (SemanticId::Organize, Focus::Organize),
                        editor_export,
                        editor_export_hint,
                    )
                } else {
                    &EditorButton(
                        (SemanticId::Organize, Focus::Organize),
                        editor_organize,
                        move_project,
                    )
                },
                &self.organize,
                editable,
            );
            visit(
                &EditorButton(
                    (SemanticId::History, Focus::History),
                    editor_history,
                    editor_history_hint,
                ),
                &self.history,
                view.can_inspect && !view.saving,
            );
        }
        visit(
            &EditorButton(
                (SemanticId::DocumentMenu, Focus::ContextMenu),
                editor_open_actions,
                editor_open_actions,
            ),
            &self.context_menu,
            toolbar_enabled,
        );
    }
    fn editor_percent(&self) -> u16 {
        if self.editor_growth() > 0 {
            self.text_percent
        } else {
            100
        }
    }
    fn editor_growth(&self) -> u32 {
        self.back.height - d::BUTTON_HEIGHT
    }
    /// The document title on the editor screens: origin, usable width and
    /// line height, in logical pixels.
    pub fn editor_title(&self) -> Rect {
        let compact = self.height < 360;
        let size = if compact { Size::Body } else { Size::Title };
        let line = Font::new(size, Weight::Semibold, self.scale == Scale::Percent200)
            .percent(self.editor_percent())
            .height()
            / self.scale.factor();
        if compact && self.width >= 700 {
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
                140 + 2 * self.editor_growth()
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
    pub fn text_top(&self) -> u32 {
        self.editor.y + 16.min(self.editor.height.saturating_sub(self.line_height()) / 2)
    }
    pub fn rows(&self) -> usize {
        ((self.editor.height.saturating_sub(32)) / self.line_height()).max(1) as usize
    }
    fn heading_width(&self) -> u32 {
        if self.detail_x.is_some() {
            self.new.x - self.content_left - files::NAV_GAP
        } else {
            self.documents.x - self.content_left - d::BUTTON_GAP
        }
    }
    fn row_metrics(&self) -> (u32, u32) {
        if self.detail_x.is_some() {
            (
                files::ROW_HEIGHT + 2 * (self.documents.height - files::TARGET),
                files::LIST_GAP,
            )
        } else {
            (64, 8)
        }
    }
    pub fn list_rows(&self) -> usize {
        let (height, gap) = self.row_metrics();
        ((self.list_bottom.saturating_sub(self.list_top) + gap) / (height + gap)).max(1) as usize
    }
    pub(crate) fn detail_index(
        &self,
        focus: Focus,
        scroll: usize,
        workspace: &crate::workspace::Workspace,
        objects: &[ListEntry],
    ) -> Option<usize> {
        // With no side pane only the focused search result has inline details.
        let index = match focus {
            Focus::Object(i) if workspace.query_len != 0 => i,
            _ if self.detail_x.is_none() => return None,
            // Keep the action target when Tab moves to the footer. A new list
            // without a prior detail still starts at the first visible row.
            Focus::RecentlyDeleted => match &workspace.file_detail {
                Some((object, revision, ..)) => objects
                    .iter()
                    .position(|row| row.object == *object && row.revision == *revision)?,
                None => scroll,
            },
            Focus::Object(i) | Focus::FileVersions(i) | Focus::FileOpen(i) | Focus::FileRead(i) => {
                i
            }
            _ => scroll,
        };
        (scroll..scroll.saturating_add(self.list_rows()))
            .contains(&index)
            .then_some(index)
    }
    pub const fn content_left(&self) -> u32 {
        self.content_left
    }
    fn detail_left(&self, divider: u32) -> u32 {
        divider + 1 + self.width * 24 / 1000
    }
    // Paint, SEM1 and the actions must refer to the same authorised list revision.
    #[inline(never)]
    fn detail<'a>(&self, view: &View<'a>) -> Option<(usize, &'a ListEntry)> {
        if view.screen != Screen::Material
            || !view.list_loaded
            || view.workspace.detail_needs_refresh
        {
            return None;
        }
        let index =
            self.detail_index(view.focus, view.list_scroll, view.workspace, view.objects)?;
        let row = view.objects.get(index)?;
        if let Some((object, revision, _, _)) = &view.workspace.file_detail {
            if *object != row.object || *revision != row.revision {
                return None;
            }
        }
        Some((index, row))
    }

    // Only the matching clean draft may supply text, in either column.
    fn excerpt<'a>(&self, view: &View<'a>, index: usize) -> Option<&'a str> {
        if matches!(view.workspace.file_detail, Some((_, _, _, true)))
            && view.can_inspect
            && !view.protected
            && !view.document_dirty
            && !view.saving
        {
            let (selected, row) = self.detail(view)?;
            if selected == index && row.revision == view.revision {
                return view.contents;
            }
        }
        None
    }

    fn detail_text<'a>(&self, view: &View<'a>) -> Option<(usize, &'a str)> {
        let (_, _, text, _) = view.workspace.file_detail.as_ref()?;
        Some((self.detail(view)?.0, text.as_str()))
    }

    /// All actions belong to the same visible snapshot as the detail value.
    /// Each reads after the last visible row overlapping its vertical band.
    pub(crate) fn file_actions(&self, view: &View<'_>) -> Option<[FileAction; 3]> {
        let divider = self.detail_x?;
        view.workspace.file_detail.as_ref()?;
        let (index, row) = self.detail(view)?;
        if matches!(row.revision, 0 | u64::MAX) {
            return None;
        }
        let label = Font::new(
            Size::Small,
            Weight::Regular,
            self.scale == Scale::Percent200,
        )
        .measure(UI.fs_view_versions())
        .div_ceil(self.scale.factor());
        let versions = Rect {
            x: self.detail_left(divider),
            y: self.object(1).y + files::DETAIL_PAD,
            width: (130.max(43 + label) + 8 * (self.documents.height - files::TARGET))
                .min(self.width - self.detail_left(divider) - self.documents.x),
            height: self.documents.height,
        };
        let last = (view.list_scroll + self.list_rows()).min(view.objects.len()) - 1;
        let open = Rect {
            y: versions.y + versions.height + files::DETAIL_PAD,
            width: 118 + (self.documents.height - files::TARGET),
            ..versions
        };
        let after = (view.list_scroll + 2).min(last);
        Some([
            FileAction {
                focus: Focus::FileVersions(index),
                bounds: versions,
                after: (view.list_scroll + 1).min(last),
            },
            FileAction {
                focus: Focus::FileOpen(index),
                bounds: open,
                after,
            },
            FileAction {
                focus: Focus::FileRead(index),
                bounds: Rect {
                    x: open.x + open.width + files::DETAIL_PAD,
                    ..open
                },
                after,
            },
        ])
    }
    pub fn object(&self, row: usize) -> Rect {
        let (height, gap) = self.row_metrics();
        let mut rect = Rect {
            x: self.content_left,
            y: self
                .list_top
                .saturating_add((row as u32).saturating_mul(height + gap)),
            width: self.width - self.content_left - d::PAD,
            height,
        };
        if let Some(divider) = self.detail_x {
            rect.width = divider - 2 * self.content_left;
            return rect;
        }
        // A row beside the "Recent verwijderd" button ends before it.
        if self.beside_recently_deleted(rect.y, rect.height) {
            rect.width = self.recently_deleted.x - 8 - self.content_left;
        }
        rect
    }
    /// True when a band `y..y + height` shares rows with the Material
    /// "Recent verwijderd" button.
    pub fn beside_recently_deleted(&self, y: u32, height: u32) -> bool {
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
    position: Label,
    status_percent: u16,
    status: (&'a str, Rect),
    view: View<'a>,
    layout: Layout,
    file_actions: Option<[FileAction; 3]>,
    rows: [Option<(usize, usize)>; MAX_TEXT_ROWS],
    caret: text::VisualPosition,
}
impl<'a> Frame<'a> {
    fn empty_library_copy(&self, available: u32) -> (&'static str, &'static str) {
        let ui: &'static Labels = &UI;
        if !self.view.workspace.query().is_empty() {
            (
                ui.fs_no_matches(),
                if available >= 360 {
                    ui.fs_change_query()
                } else {
                    ui.fs_change_query_short()
                },
            )
        } else {
            (
                ui.empty(),
                if available >= 360 {
                    ui.create_first()
                } else {
                    ui.fs_create_short()
                },
            )
        }
    }

    pub fn status_area(&self) -> Rect {
        self.status.1
    }
    /// The fitted static label, without session-specific storage details.
    pub fn status_text(&self) -> &'static str {
        self.fit_status(None).0
    }

    /// The same fitted text used for painting and accessibility.
    pub fn displayed_status_text(&self) -> &'a str {
        self.status.0
    }

    fn fit_status<'s>(&self, detail: Option<&'s str>) -> (&'s str, Rect) {
        let [full, compact] = status_labels(self.view.status).map(|key| UI.text(key));
        let full = detail.unwrap_or(full);
        let viewport = self.view.viewport;
        let scale = viewport.scale();
        if is_workspace(self.view.screen) {
            let font = Font::new(Size::Small, Weight::Regular, scale == Scale::Percent200);
            let area = Rect {
                x: 24,
                y: viewport.logical_height() - 40,
                width: viewport.logical_width() - 48,
                height: font.height().div_ceil(scale.factor()),
            };
            let fits = font.measure(full).div_ceil(scale.factor()) <= area.width;
            return (if fits { full } else { compact }, area);
        }
        let width = viewport
            .logical_width()
            .saturating_sub(self.status_x() + d::PAD);
        let needed = |label| wrapped_lines(label, width, scale) * d::LINE_HEIGHT;
        let height = needed(full);
        let area = self.status_area_for(height);
        if height <= area.height {
            (full, area)
        } else {
            (compact, self.status_area_for(needed(compact)))
        }
    }
    fn status_x(&self) -> u32 {
        if self.view.screen == Screen::Material {
            self.layout.status.x
        } else {
            d::PAD
        }
    }
    // Grow upward only where the editor leaves room above the status.
    fn status_area_for(&self, needed: u32) -> Rect {
        let (layout, view) = (&self.layout, &self.view);
        let base = layout.status;
        if needed <= base.height {
            return base;
        }
        let floor = match view.screen {
            Screen::Editor => layout.editor.y + layout.editor.height,
            // The recovery button occupies the band immediately above the
            // library status. Use compact status copy instead of painting over it.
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
        let layout =
            Layout::for_workspace(view.viewport, view.screen, view.workspace.deleted().len());
        let mut frame = Self {
            position: Label::new(),
            status_percent: 100,
            status: ("", layout.status),
            view,
            layout,
            file_actions: layout.file_actions(&view),
            rows: [None; MAX_TEXT_ROWS],
            caret: text::VisualPosition::default(),
        };
        if let Some(contents) = view.contents {
            let metrics = layout.text_metrics();
            let visible = layout.rows().min(MAX_TEXT_ROWS);
            frame.caret = metrics.position_with_affinity(contents, view.caret, view.caret_trailing);
            if view.scroll == 0 {
                frame.rows[0] = Some((0, 0));
            }
            let mut cells = metrics.cells(contents);
            for cell in cells.by_ref() {
                if cell.position.row < view.scroll {
                    continue;
                }
                let row = cell.position.row - view.scroll;
                if row >= visible {
                    break;
                }
                let start = frame.rows[row].map_or(cell.start, |range| range.0);
                frame.rows[row] = Some((start, cell.end));
            }
            let end = metrics.position(contents, contents.len());
            if end.row >= view.scroll && end.row - view.scroll < visible {
                frame.rows[end.row - view.scroll].get_or_insert((contents.len(), contents.len()));
            }
        }
        // Fit the painted and announced label once, before drawing any tile.
        let space = (view.screen == Screen::Material
            && matches!(view.status, Status::Ready)
            && view.workspace.space.len != 0)
            .then(|| view.workspace.space.as_str());
        frame.status = frame.fit_status(space);
        // Try the largest requested step that leaves the full message on one
        // line. The save progress bar needs the second line for itself.
        if layout.text_percent > 100
            && frame.status_area().height >= 2 * d::LINE_HEIGHT
            && !matches!(view.status, Status::Saving { .. })
        {
            let width = frame.status_area().width;
            let scale = view.viewport.scale();
            for &percent in &[200, 150, 125] {
                if percent > layout.text_percent {
                    continue;
                }
                let font = layout.body_at(percent);
                if font.measure(frame.displayed_status_text()) <= width * scale.factor() {
                    frame.status_percent = percent;
                    break;
                }
            }
        }
        frame
    }

    /// Files adds cursor information below the document message when it fits.
    pub fn for_files(view: View<'a>) -> Self {
        let mut frame = Self::new(view);
        let layout = &frame.layout;
        if view.screen == Screen::Editor
            && layout.status.height >= 48
            && !matches!(view.status, Status::Saving { .. })
            && wrapped_lines(
                frame.displayed_status_text(),
                layout.editor.width,
                view.viewport.scale(),
            ) <= 1
        {
            frame.prepare_position();
        }
        frame
    }
    /// One-based logical lines and columns, counting Unicode scalars, not
    /// bytes or soft wraps. Collect once before the frame's tiles are drawn.
    // Keep this out of the tiled frame constructor to fit the Files code segment.
    #[inline(never)]
    fn prepare_position(&mut self) {
        let Some(contents) = self.view.contents else {
            return;
        };
        let caret = self.view.caret;
        let selection = text::selection(self.view.anchor, caret);
        let (mut line, mut column, mut selected, mut total) = (1, 1, 0, 0);
        for (at, byte) in contents.bytes().enumerate() {
            // Count each scalar once, skipping UTF-8 continuation bytes.
            if matches!(byte, 0x80..=0xbf) {
                continue;
            }
            total += 1;
            if selection.contains(&at) {
                selected += 1;
            }
            if at < caret {
                if byte == b'\n' || byte == b'\r' && contents.as_bytes().get(at + 1) != Some(&b'\n')
                {
                    line += 1;
                    column = 1;
                } else {
                    column += 1;
                }
            }
        }
        let ui: &'static Labels = &UI;
        if self.position_part(ui.compare_line(), line)
            && self.position_part(ui.editor_column(), column)
            && (selected == 0 || self.position_part(ui.switch_selected(), selected))
        {
            self.position_part(ui.editor_characters(), total);
        }
    }
    /// Append one whole field or stop at the previous field.
    #[inline(never)]
    fn position_part(&mut self, name: &str, value: u64) -> bool {
        let scale = self.view.viewport.scale();
        let font = Font::new(Size::Small, Weight::Regular, scale == Scale::Percent200);
        let label = &mut self.position;
        let saved = label.len;
        if saved > 0 {
            label.text(" · ");
        }
        label.text(name).text(" ").number(value);
        let fits = !label.full
            && font.measure(label.as_str()) <= self.layout.editor.width * scale.factor();
        if !fits {
            label.len = saved;
        }
        fits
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

    // Pixels and accessibility must stop at exactly the same visible row.
    #[inline(never)]
    fn visible_file(&self, index: usize) -> Option<(&'a ListEntry, Rect, &'a str)> {
        let entry = self.view.objects.get(index)?;
        let offset = index - self.view.list_scroll;
        if offset >= self.layout.list_rows() {
            return None;
        }
        let bounds = self.layout.object(offset);
        if bounds.y + bounds.height > self.layout.list_bottom {
            return None;
        }
        Some((entry, bounds, readable(entry.name.get(..entry.name_length))))
    }

    /// Produces tightly packed canonical 0x00RRGGBB pixels. Everything after
    /// rect.width*rect.height in `out` remains unchanged, including on errors.
    pub fn render_tile(&self, x: u32, y: u32, out: &mut [u32]) -> Result<Rect, Error> {
        let ui: &'static Labels = &UI;
        let viewport = self.view.viewport;
        // All Files views share Light, including the compact list, history
        // and editor. The optional VM desktop keeps its own presentation.
        let light = self.view.workspace.light;
        let files = self.layout.detail_x.is_some()
            && matches!(self.view.screen, Screen::Material | Screen::Filter);
        #[cfg(not(target_os = "none"))]
        let overlay = self.view.desktop.filter(|desktop| desktop.overlay());
        #[cfg(not(target_os = "none"))]
        let (files, light) = (files && overlay.is_none(), light && overlay.is_none());
        let colors = FileColors::new(self.view.high_contrast, light, files);
        let p = colors.palette;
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
            percent: 100,
            colors,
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
        #[cfg(not(target_os = "none"))]
        if let Some(desktop) = overlay {
            paint.desktop(desktop, self.view);
            paint.pointer(self.view.cursor.filter(|_| self.view.draw_pointer));
            return Ok(rect);
        }
        let layout = &self.layout;
        match self.view.screen {
            Screen::Deleted | Screen::ConfirmPurge | Screen::Filter => {}
            Screen::Material => {
                if let Some(divider) = layout.detail_x {
                    if layout.documents.height > files::TARGET {
                        paint.percent = layout.text_percent;
                    }
                    paint.file_details(&self.view, layout, divider);
                    for action in self.file_actions.as_slice().as_flattened() {
                        paint.file_action(action, self.view.focus == action.focus);
                    }
                } else if self.view.workspace.can_return_to_documents() {
                    paint.icon_button(
                        layout.documents,
                        Icon::Folder,
                        self.view.focus == Focus::Documents,
                        true,
                    );
                }
                let (heading, _) = self.view.workspace.list_heading();
                let (y, size) = if viewport.logical_height() < 360 {
                    (12, Size::Body)
                } else {
                    (layout.title_y, Size::Title)
                };
                paint.elided(
                    layout.content_left,
                    y,
                    heading,
                    layout.heading_width(),
                    (size, Weight::Semibold),
                    p.text,
                );
                if self.view.list_scroll > 0 || self.view.objects.len() > layout.list_rows() {
                    paint.page_arrows(
                        layout,
                        self.view.focus,
                        self.view.list_scroll,
                        layout.list_rows(),
                        self.view.objects.len(),
                    );
                }
                paint.named_button(
                    layout.new,
                    if viewport.logical_width() < 560 || paint.percent > 100 {
                        Key::new
                    } else {
                        Key::new_document
                    },
                    matches!(self.view.focus, Focus::New),
                    self.view.editable,
                    if layout.detail_x.is_some() && !self.view.high_contrast {
                        ButtonStyle::Create
                    } else {
                        ButtonStyle::Primary
                    },
                );
                if viewport.logical_width() >= 560 {
                    paint.icon_button(
                        layout.refresh,
                        Icon::Refresh,
                        matches!(self.view.focus, Focus::Refresh),
                        true,
                    );
                } else {
                    paint.named_button(
                        layout.refresh,
                        Key::fs_refresh,
                        matches!(self.view.focus, Focus::Refresh),
                        true,
                        ButtonStyle::Secondary,
                    );
                }
                let search_hint = ui.search_files();
                let search_hint = if paint.measure(search_hint, Size::Body, Weight::Regular)
                    <= layout.search.width.saturating_sub(24)
                {
                    search_hint
                } else {
                    ui.search_compact()
                };
                paint.field(
                    layout.search,
                    self.view.workspace.query(),
                    search_hint,
                    matches!(self.view.focus, Focus::Search),
                    false,
                );
                paint.named_button(
                    layout.filter,
                    Key::projects,
                    matches!(self.view.focus, Focus::Filter),
                    true,
                    ButtonStyle::Secondary,
                );
                paint.button(
                    layout.recently_deleted,
                    if paint.measure(ui.fs_recent(), Size::Body, Weight::Semibold) + 16
                        <= layout.recently_deleted.width
                    {
                        ui.fs_recent()
                    } else {
                        ui.fs_recent_short()
                    },
                    matches!(self.view.focus, Focus::RecentlyDeleted),
                    true,
                    ButtonStyle::Secondary,
                );
                if !self.view.list_loaded {
                    paint.percent = 100;
                    paint.wrapped(
                        layout.content_left,
                        layout.list_top,
                        if matches!(self.view.status, Status::Failed(_)) {
                            ui.load_failed()
                        } else {
                            ui.loading()
                        },
                        viewport.logical_width() - layout.content_left - d::PAD,
                        p.muted,
                    );
                } else if self.view.objects.is_empty() {
                    let large = paint.percent > 100;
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
                    // shortcut: at the smallest heights the empty state shares
                    // rows with "Recent verwijderd" and is elided before it;
                    // a dedicated compact empty state is a follow-up.
                    let body_width = available.saturating_sub(52);
                    let beside = if large {
                        layout.search.x - layout.content_left - d::PAD - 52
                    } else {
                        layout
                            .recently_deleted
                            .x
                            .saturating_sub(8 + layout.content_left + 52)
                    };
                    // Large text stays on one line, so it needs more of that width.
                    let (title, body) = self.empty_library_copy(if large {
                        beside * 100 / u32::from(layout.text_percent)
                    } else {
                        available
                    });
                    let x = layout.content_left + 52;
                    let y = top + if large { layout.documents.height } else { 32 };
                    paint.elided(
                        x,
                        top,
                        title,
                        if large || layout.beside_recently_deleted(top, 32) {
                            beside
                        } else {
                            body_width
                        },
                        (Size::Body, Weight::Semibold),
                        p.text,
                    );
                    if large
                        || layout.beside_recently_deleted(
                            y,
                            wrapped_lines(body, body_width, viewport.scale()) * d::LINE_HEIGHT,
                        )
                    {
                        paint.elided(x, y, body, beside, BODY, p.muted);
                    } else {
                        paint.wrapped(x, y, body, body_width, p.muted);
                    }
                } else {
                    for index in self.view.list_scroll..self.view.objects.len() {
                        let Some((object, row, name)) = self.visible_file(index) else {
                            break;
                        };
                        let focused = matches!(self.view.focus, Focus::Object(at) if at == index);
                        let hovered = paint.hovered(row);
                        let selected = focused
                            || hovered
                            || matches!(self.view.focus, Focus::FileVersions(at) if at == index)
                            || matches!(self.view.focus, Focus::FileOpen(at) | Focus::FileRead(at) if at == index);
                        if layout.detail_x.is_some() && !self.view.high_contrast {
                            if selected
                                || matches!(&self.view.workspace.file_detail, Some((id, revision, ..)) if *id == object.object && *revision == object.revision)
                            {
                                paint.outlined(
                                    row,
                                    if selected { p.accent_soft } else { p.surface },
                                    p.border,
                                    d::CONTROL_RADIUS,
                                );
                            }
                        } else {
                            paint.fill(row, if selected { p.accent_soft } else { p.surface });
                            paint.fill(
                                Rect {
                                    x: row.x,
                                    y: row.y + row.height - u32::from(layout.detail_x.is_some()),
                                    width: row.width,
                                    height: 1,
                                },
                                if self.view.high_contrast && selected {
                                    p.background
                                } else {
                                    paint.divider()
                                },
                            );
                        }
                        let accent = paint.selected(selected, p.accent);
                        let muted = paint.selected(selected, p.muted);
                        if focused {
                            paint.fill(
                                Rect {
                                    x: row.x,
                                    y: row.y + 12,
                                    width: 3,
                                    height: row.height - 24,
                                },
                                accent,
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
                            accent,
                            1,
                        );
                        let room = row.width.saturating_sub(96);
                        if paint.file_name(
                            row.x + 56,
                            row.y + 6,
                            name,
                            room,
                            (Size::Body, Weight::Regular),
                            paint.selected(selected, p.text),
                        ) {
                            let metadata;
                            let subtitle = if self.view.workspace.query_len != 0
                                && (focused
                                    || (layout.detail_x.is_some() && self.view.objects.len() > 1))
                                && layout.detail(&self.view).is_some()
                            {
                                metadata = file_metadata(
                                    object.revision,
                                    self.view.workspace.size(object),
                                );
                                metadata.0.as_str()
                            } else if layout.detail_x.is_some()
                                && self.view.workspace.query_len == 0
                                && row.physical(paint.scale).intersects(paint.rect)
                            {
                                let font = (Size::Small, Weight::Regular);
                                match layout.excerpt(&self.view, index) {
                                    Some(text) if !text.is_empty() && !text.starts_with('\n') => {
                                        split_font(
                                            text,
                                            room,
                                            paint.scale,
                                            paint.font(font.0, font.1),
                                        )
                                        .0
                                    }
                                    _ => ui.fs_item(),
                                }
                            } else {
                                ui.fs_item()
                            };
                            if paint.percent > 100
                                || paint.measure(subtitle, Size::Small, Weight::Regular) <= room
                            {
                                paint.elided(
                                    row.x + 56,
                                    row.y + 36 + (row.height - files::ROW_HEIGHT) / 2,
                                    subtitle,
                                    room,
                                    (Size::Small, Weight::Regular),
                                    muted,
                                );
                            }
                        }
                        paint.icon(
                            Rect {
                                x: row.x + row.width - 32,
                                y: row.y + 24,
                                width: 16,
                                height: 16,
                            },
                            Icon::ChevronRight,
                            muted,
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
            | Screen::Kept
            | Screen::Rename
            | Screen::Organize
            | Screen::History
            | Screen::Conflict => {
                paint.percent = layout.editor_percent();
                layout.editor_buttons(
                    &self.view,
                    &mut |&EditorButton((_, focus), label, hint), rect, enabled| {
                        let mut focused = self.view.focus == focus;
                        if focus == Focus::Back {
                            paint.back_button(*rect, focused);
                            return;
                        }
                        let text = match focus {
                            Focus::ContextMenu => {
                                paint.percent = 100;
                                focused &= self.view.document_menu.is_none();
                                "···"
                            }
                            Focus::Tool if rect.width >= 156 => UI.text(hint),
                            _ => UI.text(label),
                        };
                        let style = if focus == Focus::Save {
                            ButtonStyle::Primary
                        } else {
                            ButtonStyle::Secondary
                        };
                        paint.button(*rect, text, focused, enabled, style);
                    },
                );
                paint.percent = layout.editor_percent();
                let title = readable(Some(self.view.title));
                let place = layout.editor_title();
                paint.file_name(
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
                if viewport.logical_height() >= 360 {
                    let mut metadata = Label::new();
                    metadata
                        .text(ui.editor_on_device())
                        .text("  ·  ")
                        .text(if self.view.tool == DocumentTool::Read {
                            ui.editor_read_mode()
                        } else if self.view.editable {
                            ui.editor_edit_mode()
                        } else {
                            ui.editor_read_only()
                        })
                        .text("  ·  ")
                        .revision(self.view.revision);
                    paint.elided(
                        d::PAD,
                        layout.editor.y - 32 - layout.editor_growth(),
                        metadata.as_str(),
                        layout.editor.width,
                        (Size::Small, Weight::Regular),
                        p.muted,
                    );
                }
                paint.outlined(layout.editor, p.surface, p.border, d::CONTROL_RADIUS);
                if matches!(self.view.focus, Focus::Document) && self.view.screen == Screen::Editor
                {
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
                    let font = layout.text_font();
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
                        let y = (layout.text_top() + row as u32 * layout.line_height()) * scale;
                        if y + layout.line_height() * scale <= rect.y || y >= rect.y + rect.height {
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
                                        height: layout.line_height() * scale,
                                    },
                                    p.accent_soft,
                                );
                            }
                            if !matches!(cell.character, '\n' | '\r' | '\t') {
                                paint.proportional_character(
                                    font,
                                    x,
                                    y,
                                    cell.character,
                                    paint.selected(is_selected, p.text),
                                );
                            }
                        }
                    }
                    if matches!(self.view.focus, Focus::Document)
                        && self.view.screen == Screen::Editor
                        && self.caret.row >= self.view.scroll
                        && self.caret.row - self.view.scroll < layout.rows()
                    {
                        paint.fill_physical(
                            Rect {
                                x: layout.text_left() * scale + (self.caret.x_64 / 64) as u32,
                                y: (layout.text_top()
                                    + (self.caret.row - self.view.scroll) as u32
                                        * layout.line_height())
                                    * scale,
                                width: 2 * scale,
                                height: (layout.line_height() - 2) * scale,
                            },
                            paint.selected(selected.contains(&self.view.caret), p.accent),
                        );
                    }
                }
            }
        }
        paint.percent = 100;
        let status_ink = if matches!(
            self.view.status,
            Status::Failed(_)
                | Status::CollectionSavedAssignmentFailed
                | Status::CopySavedAssignmentFailed
        ) {
            paint.colors.danger
        } else {
            p.muted
        };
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
        if self.status_percent > 100 && self.position.len == 0 {
            let font = layout.body_at(self.status_percent);
            paint.text_in(
                status_x,
                status_y,
                self.displayed_status_text(),
                font,
                status_ink,
            );
        } else {
            paint.wrapped(
                status_x,
                status_y,
                self.displayed_status_text(),
                status_width,
                status_ink,
            );
        }
        if self.position.len != 0 {
            paint.small(
                d::PAD,
                viewport.logical_height() - 19,
                self.position.as_str(),
                p.muted,
            );
        }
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
            paint.workspace(
                &self.view,
                layout,
                (self.displayed_status_text(), self.status_area(), status_ink),
            );
        }
        let kept = kept_text(&self.view);
        if kept.is_some() || self.view.screen == Screen::ConfirmClose {
            // Opaque application-local backdrop: no half-obscured controls or
            // text remain visible behind this modal. This grants no system-
            // dialog privilege and does not read a framebuffer/backbuffer.
            paint.pixels.fill(if self.view.high_contrast {
                p.background
            } else {
                blend(p.text, p.background, 24)
            });
            paint.outlined(layout.modal, p.surface, p.border, d::DIALOG_RADIUS);
            let (title, body) = if self.view.app_close_requested {
                (ui.editor_close_app(), ui.editor_save_or_discard())
            } else {
                (ui.editor_unsaved(), ui.editor_save_or_return())
            };
            let body = if self.view.workspace.uncertain {
                ui.fs_answer_unknown()
            } else {
                body
            };
            let (x, y) = (layout.modal.x + 16, layout.modal.y);
            let width = layout.modal.width - 32;
            let (title, save, discard) = if let Some((name, why)) = kept {
                let font = (Size::Body, Weight::Semibold);
                paint.elided(x, y + 40, name, width, font, p.text);
                // Two small lines fit above the choices.
                paint.wrapped_in(SMALL, SMALL_PITCH, (x, y + 66), why, width, p.text);
                (ui.kept_title(), Key::fs_restore, Key::kept_discard)
            } else {
                paint.wrapped(x, y + 48, body, width, p.text);
                (title, Key::editor_save, Key::editor_discard)
            };
            paint.label(x, y + 16, title, p.text);
            paint.dialog_button(
                layout.modal_save,
                save,
                self.view.focus == Focus::SaveAndBack,
                self.view.can_save,
                ButtonStyle::Primary,
            );
            if kept.is_none() {
                paint.dialog_button(
                    layout.modal_cancel,
                    Key::editor_cancel,
                    self.view.focus == Focus::KeepEditing,
                    true,
                    ButtonStyle::Secondary,
                );
            }
            paint.dialog_button(
                layout.modal_discard,
                discard,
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
                        theme::SHADOW,
                        52,
                    )
                    .map_err(|_| Error::Tile)?;
            }
            paint.outlined(menu.bounds, p.surface, p.border, d::MENU_RADIUS);
            for index in 0..6 {
                paint.button(
                    menu.item(index),
                    menu_label(index, &self.view),
                    menu.selected == index,
                    self.view.menu_enabled(index),
                    if index == 4 {
                        ButtonStyle::Danger
                    } else {
                        ButtonStyle::MenuItem
                    },
                );
            }
        }
        if let Some((x, y)) = self.view.cursor.filter(|(x, y)| {
            self.view.draw_pointer && *x < viewport.width() && *y < viewport.height()
        }) {
            // Pointer uses physical pixels and contrasting outline, independent
            // of control color. A native compositor can own this in its layer.
            paint.pointer(Some((x, y)));
        }
        Ok(rect)
    }

    pub fn semantics(&self, out: &mut [SemanticNode<'a>]) -> Result<usize, Error> {
        let mut required = 0;
        self.visit_semantics(&mut |_| required += 1);
        if required > MAX_SEMANTIC_NODES || out.len() < required {
            return Err(Error::Buffer);
        }

        let mut count = 0;
        self.visit_semantics(&mut |node| {
            out[count] = node;
            count += 1;
        });
        Ok(count)
    }

    // Share one traversal between sizing and emission in the bounded native executable.
    #[inline(never)]
    pub(crate) fn visit_semantics(&self, visit: &mut dyn FnMut(SemanticNode<'a>)) {
        let ui: &'static Labels = &UI;
        #[cfg(not(target_os = "none"))]
        if let Some(desktop) = self.view.desktop.filter(|desktop| desktop.overlay()) {
            visit(SemanticNode {
                id: SemanticId::Window,
                parent: None,
                role: Role::Window,
                label: ui.product(),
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
        let mut out = Outline { frame: self, visit };
        let l = &self.layout;
        out.push(
            &(SemanticId::Window, Role::Window, None),
            ui.files(),
            None,
            &self.view.viewport.bounds(),
            true,
        );
        if let Some(menu) = self
            .view
            .document_menu
            .filter(|_| self.view.screen == Screen::Editor && !self.view.saving)
        {
            out.push(
                &(SemanticId::DocumentMenuDialog, Role::Dialog, None),
                ui.editor_actions(),
                None,
                &menu.bounds,
                true,
            );
            // Reading order; Verwijderen sits left of Annuleren on the last row.
            const ITEMS: [(usize, SemanticId); 6] = [
                (0, SemanticId::SelectAll),
                (1, SemanticId::DocumentTool),
                (2, SemanticId::Save),
                (5, SemanticId::DuplicateDocument),
                (4, SemanticId::DeleteDocument),
                (3, SemanticId::CancelDocumentMenu),
            ];
            for &(index, id) in &ITEMS {
                let id = if id == SemanticId::DocumentTool && self.view.opens_in_sheets() {
                    SemanticId::OpenInSheets
                } else {
                    id
                };
                let enabled = self.view.menu_enabled(index);
                out.emit(
                    &(id, Role::Button, Some(SemanticId::DocumentMenuDialog)),
                    menu_label(index, &self.view),
                    None,
                    &menu.item(index),
                    enabled,
                    menu.selected == index,
                );
            }
            out.status();
            return;
        }
        match self.view.screen {
            Screen::Material => {
                out.push(
                    &(SemanticId::Heading, Role::Heading, None),
                    self.view.workspace.list_heading().1,
                    None,
                    &Rect {
                        x: l.content_left,
                        y: l.title_y,
                        width: l.heading_width(),
                        height: 40,
                    },
                    true,
                );
                if self.view.workspace.can_return_to_documents() {
                    out.named_button(
                        &(SemanticId::Documents, Focus::Documents, Key::documents),
                        &l.documents,
                        true,
                    );
                }
                if self.view.list_scroll > 0 || self.view.objects.len() > l.list_rows() {
                    out.page_buttons(
                        Key::fs_previous,
                        Key::fs_next,
                        self.view.list_scroll > 0,
                        self.view.list_scroll + l.list_rows() < self.view.objects.len(),
                    );
                }
                out.named_button(
                    &(SemanticId::NewDocument, Focus::New, Key::new_document),
                    &l.new,
                    self.view.editable,
                );
                out.named_button(
                    &(SemanticId::Refresh, Focus::Refresh, Key::fs_refresh),
                    &l.refresh,
                    true,
                );
                out.push(
                    &(
                        SemanticId::LibrarySearch,
                        Role::TextEditor,
                        Some(Focus::Search),
                    ),
                    ui.search_hint(),
                    Some(self.view.workspace.query()),
                    &l.search,
                    true,
                );
                out.named_button(
                    &(
                        SemanticId::CollectionFilter,
                        Focus::Filter,
                        Key::choose_project,
                    ),
                    &l.filter,
                    true,
                );
                out.push(
                    &(SemanticId::MaterialList, Role::List, None),
                    if self.view.list_loaded
                        && self.view.objects.is_empty()
                        && !self.view.workspace.query().is_empty()
                    {
                        ui.fs_no_matches()
                    } else {
                        self.view.workspace.list_heading().1
                    },
                    None,
                    &Rect {
                        x: l.content_left,
                        y: l.list_top,
                        width: l.object(0).width,
                        height: l.list_bottom.saturating_sub(l.list_top),
                    },
                    true,
                );
                let detail = l.detail_text(&self.view);
                for index in self.view.list_scroll..self.view.objects.len() {
                    let Some((entry, bounds, label)) = self.visible_file(index) else {
                        break;
                    };
                    out.push(
                        &(
                            SemanticId::Object(entry.object),
                            Role::ListItem,
                            Some(Focus::Object(index)),
                        ),
                        label,
                        detail.filter(|(i, ..)| *i == index).map(|(_, text)| text),
                        &bounds,
                        true,
                    );
                    for action in self
                        .file_actions
                        .as_slice()
                        .as_flattened()
                        .iter()
                        .filter(|a| a.after == index)
                    {
                        let (id, label) = if matches!(action.focus, Focus::FileOpen(_)) {
                            (SemanticId::OpenDocument, ui.open_action())
                        } else if matches!(action.focus, Focus::FileRead(_)) {
                            (SemanticId::DocumentTool, ui.editor_read())
                        } else {
                            (SemanticId::History, ui.fs_view_versions())
                        };
                        out.button(&(id, action.focus), label, &action.bounds, true);
                    }
                }
                out.named_button(
                    &(
                        SemanticId::RecentlyDeleted,
                        Focus::RecentlyDeleted,
                        Key::fs_recent_hint,
                    ),
                    &l.recently_deleted,
                    true,
                );
            }
            Screen::Editor => {
                l.editor_buttons(&self.view, &mut |button, bounds, enabled| {
                    out.button(&button.0, UI.text(button.2), bounds, enabled);
                });
                out.push(
                    &(
                        SemanticId::Document,
                        Role::TextEditor,
                        Some(Focus::Document),
                    ),
                    ui.editor_document(),
                    self.view.contents,
                    &l.editor,
                    !self.view.saving,
                );
            }
            Screen::Rename
            | Screen::Organize
            | Screen::History
            | Screen::Filter
            | Screen::Deleted
            | Screen::ConfirmPurge
            | Screen::Conflict => {
                let workspace = self.view.workspace;
                if let Some((title, explanation)) = workspace_heading(&self.view)
                    .filter(|_| !matches!(self.view.screen, Screen::Organize | Screen::Deleted))
                {
                    let warning = (self.view.screen != Screen::Rename).then_some(explanation);
                    out.push(
                        &(SemanticId::Heading, Role::Heading, None),
                        title,
                        warning,
                        &l.workspace_panel,
                        true,
                    );
                }
                if self.view.screen == Screen::Deleted {
                    out.named_button(
                        &(SemanticId::PurgeAll, Focus::PurgeAll, Key::fs_purge_all),
                        &l.purge_all,
                        self.view.editable && !workspace.deleted().is_empty(),
                    );
                    let scroll = workspace.deleted_scroll();
                    for (i, entry) in workspace
                        .deleted()
                        .iter()
                        .enumerate()
                        .skip(scroll)
                        .take(l.deleted_rows())
                    {
                        out.button(
                            &(SemanticId::DeletedItem(entry.object), Focus::DeletedItem(i)),
                            workspace.deleted_labels[i].as_str(),
                            &l.deleted_slot(i - scroll),
                            true,
                        );
                    }
                    if workspace.deleted().is_empty() {
                        out.push(
                            &(SemanticId::HistoryPreview, Role::Status, None),
                            ui.fs_deleted_empty(),
                            None,
                            &l.deleted_slot(0),
                            true,
                        );
                    }
                }
                if matches!(self.view.screen, Screen::Rename | Screen::Organize) {
                    out.push(
                        &(
                            SemanticId::FormInput,
                            Role::TextEditor,
                            Some(Focus::FormInput),
                        ),
                        if self.view.screen == Screen::Rename {
                            ui.editor_name()
                        } else {
                            ui.project_name()
                        },
                        Some(workspace.form()),
                        &l.form_input,
                        true,
                    );
                }
                if self.view.screen == Screen::Organize {
                    for i in 0..volume_core::COLLECTIONS {
                        let name = readable(Some(workspace.collections()[i].name()));
                        out.button(
                            &(SemanticId::CollectionSlot(i), Focus::CollectionSlot(i)),
                            if name.is_empty() {
                                ui.new_project()
                            } else {
                                name
                            },
                            &l.collection_slot(i),
                            true,
                        );
                    }
                }
                if matches!(self.view.screen, Screen::History | Screen::Conflict) {
                    let page = workspace.comparison();
                    if page.top > 0 || page.more() {
                        out.page_buttons(
                            Key::compare_previous,
                            Key::compare_next,
                            page.top > 0,
                            page.more(),
                        );
                    }
                    if self.view.screen == Screen::Conflict {
                        out.push(
                            &(SemanticId::KeepMine, Role::Button, Some(Focus::KeepMine)),
                            ui.conflict_mine(),
                            Some(ui.conflict_mine_help()),
                            &l.history_slot(1),
                            self.view.can_keep_mine(),
                        );
                        out.push(
                            &(SemanticId::UseStored, Role::Button, Some(Focus::UseStored)),
                            ui.conflict_stored(),
                            Some(ui.conflict_help()),
                            &l.history_slot(2),
                            self.view.can_use_stored(),
                        );
                    } else {
                        let slots = self.view.history_slots();
                        for (at, &i) in slots.iter().enumerate() {
                            out.push(
                                &(
                                    SemanticId::HistoryVersion(i),
                                    Role::Button,
                                    Some(Focus::HistoryVersion(i)),
                                ),
                                workspace.history_labels[i - 1].as_str(),
                                (i == workspace.selected_history()).then(|| {
                                    if self.view.showing_current() {
                                        ui.compare_current()
                                    } else {
                                        workspace.comparison_sides[1].as_str()
                                    }
                                }),
                                &l.history_target(at, slots.len()),
                                true,
                            );
                        }
                    }
                    let latest = self.view.showing_current();
                    let current = self.view.contents.unwrap_or("");
                    let texts = self
                        .view
                        .proposed
                        .or(latest.then_some(current))
                        .map(|proposed| (current, proposed));
                    out.push(
                        &(SemanticId::HistoryPreview, Role::Text, None),
                        ui.compare(),
                        Some(match texts {
                            Some(_) => workspace.comparison_summary.as_str(),
                            None => crate::workspace::no_preview(&self.view),
                        }),
                        &l.preview,
                        true,
                    );
                    let pitch = l.comparison_line().0;
                    let (stacked, _, width) = l.comparison();
                    if texts.is_some() && !latest {
                        for (side, label) in workspace.comparison_sides.iter().enumerate() {
                            out.push(
                                &(SemanticId::Comparison(2 * LINES + side), Role::Text, None),
                                label.as_str(),
                                None,
                                &l.preview,
                                true,
                            );
                        }
                    }
                    for (at, line) in page.lines().iter().enumerate() {
                        let Some(texts) = texts else {
                            break;
                        };
                        let row = Rect {
                            y: l.preview.y
                                + 4
                                + (at as u32 + u32::from(!stacked && !latest)) * pitch,
                            height: pitch,
                            ..l.preview
                        };
                        let (same, [current, proposed]) = match line {
                            Line::Text { row, .. } => (
                                row.kind == Kind::Same,
                                row.texts(texts, workspace.compared_names()).into(),
                            ),
                            // The comparison already says how many there are.
                            Line::Differences => continue,
                            Line::Whole | Line::Caption(_) => {
                                out.push(
                                    &(SemanticId::Comparison(at * 2), Role::Heading, None),
                                    match line {
                                        Line::Whole => ui.compare_whole(),
                                        _ => workspace.comparison_captions[at].as_str(),
                                    },
                                    None,
                                    &row,
                                    true,
                                );
                                continue;
                            }
                        };
                        for (side, text) in [current, proposed].into_iter().enumerate() {
                            // An equal line is read once.
                            if side == 1 && same {
                                break;
                            }
                            let Some((first, last, span)) = page.part(at, side == 1) else {
                                continue;
                            };
                            out.push(
                                &(SemanticId::Comparison(at * 2 + side), Role::Text, None),
                                if latest {
                                    ui.compare_current()
                                } else if same {
                                    ui.compare_same()
                                } else {
                                    crate::workspace::side_names(
                                        self.view.screen == Screen::Conflict,
                                    )[side]
                                },
                                Some(if crate::compare::blank(&text[span.0..span.1]) {
                                    ui.compare_empty()
                                } else {
                                    &text[span.0..span.1]
                                }),
                                &Rect {
                                    x: if stacked || side == 0 {
                                        row.x
                                    } else {
                                        row.x + 12 + width + COMPARE_GAP
                                    },
                                    y: row.y + (first - at) as u32 * pitch,
                                    width: if stacked || same { row.width } else { width },
                                    height: (last + 1 - first) as u32 * pitch,
                                },
                                true,
                            );
                        }
                    }
                }
                if self.view.screen == Screen::Filter {
                    for i in 0..crate::workspace::FILTER_SLOTS {
                        let Some(label) = workspace.filter_label(i) else {
                            continue;
                        };
                        out.button(
                            &(SemanticId::FilterSlot(i), Focus::FilterSlot(i)),
                            label,
                            &l.filter_slot(i),
                            true,
                        );
                    }
                }
                if self.view.screen == Screen::Deleted {
                    let any = self.view.editable && !workspace.deleted().is_empty();
                    out.named_button(
                        &(
                            SemanticId::RestoreDeleted,
                            Focus::RestoreDeleted,
                            Key::fs_restore,
                        ),
                        &l.form_restore,
                        any,
                    );
                    out.named_button(
                        &(
                            SemanticId::FormConfirm,
                            Focus::FormConfirm,
                            Key::fs_purge_short,
                        ),
                        &l.form_confirm,
                        any,
                    );
                    let rows = l.deleted_rows();
                    if workspace.deleted().len() > rows {
                        let top = workspace.deleted_scroll();
                        out.page_buttons(
                            Key::fs_previous,
                            Key::fs_next,
                            top > 0,
                            top + rows < workspace.deleted().len(),
                        );
                    }
                }
                out.button(
                    &(SemanticId::FormCancel, Focus::FormCancel),
                    match self.view.screen {
                        Screen::ConfirmPurge => ui.editor_cancel(),
                        Screen::Deleted => ui.back_files(),
                        _ => ui.editor_return(),
                    },
                    &l.form_cancel,
                    true,
                );
                if self.view.screen == Screen::ConfirmPurge {
                    out.push(
                        &(
                            SemanticId::FormConfirm,
                            Role::Button,
                            Some(Focus::FormConfirm),
                        ),
                        ui.fs_purge(),
                        workspace.purge_target().0,
                        &l.form_confirm,
                        true,
                    );
                }
                // The footer reads Cancel (left) before Confirm/Restore (right).
                if self.view.screen == Screen::History {
                    out.named_button(
                        &(
                            SemanticId::RestoreHistory,
                            Focus::RestoreHistory,
                            Key::editor_restore,
                        ),
                        &l.form_confirm,
                        self.view.can_restore(),
                    );
                    if !self.view.protected {
                        out.push(
                            &(
                                SemanticId::DuplicateDocument,
                                Role::Button,
                                Some(Focus::CopyHistory),
                            ),
                            ui.fs_duplicate(),
                            self.view
                                .proposed
                                .map(|_| workspace.comparison_sides[1].as_str()),
                            &l.form_restore,
                            self.view.can_copy_history(),
                        );
                    }
                }
                if self.view.screen == Screen::Conflict {
                    out.push(
                        &(
                            SemanticId::FormConfirm,
                            Role::Button,
                            Some(Focus::FormConfirm),
                        ),
                        ui.conflict_both(),
                        Some(ui.conflict_both_help()),
                        &l.form_confirm,
                        true,
                    );
                }
                if matches!(self.view.screen, Screen::Rename | Screen::Organize) {
                    out.button(
                        &(SemanticId::FormConfirm, Focus::FormConfirm),
                        if self.view.screen == Screen::Rename {
                            ui.editor_apply_name()
                        } else {
                            ui.save_project()
                        },
                        &l.form_confirm,
                        self.view.can_save && !workspace.form().is_empty(),
                    );
                }
            }
            Screen::Kept => {
                let (name, why) = kept_text(&self.view).unwrap_or_default();
                out.push(
                    &(SemanticId::CloseDialog, Role::Dialog, None),
                    ui.kept_title(),
                    Some(why),
                    &l.modal,
                    true,
                );
                out.push(
                    &(SemanticId::Heading, Role::Heading, None),
                    name,
                    None,
                    &l.modal,
                    true,
                );
                out.named_button(
                    &(SemanticId::SaveAndBack, Focus::SaveAndBack, Key::fs_restore),
                    &l.modal_save,
                    true,
                );
                out.named_button(
                    &(SemanticId::Discard, Focus::Discard, Key::kept_discard),
                    &l.modal_discard,
                    true,
                );
            }
            Screen::ConfirmClose => {
                out.push(
                    &(SemanticId::CloseDialog, Role::Dialog, None),
                    if self.view.app_close_requested {
                        ui.editor_close_app()
                    } else {
                        ui.editor_unsaved()
                    },
                    self.view
                        .workspace
                        .uncertain
                        .then_some(ui.fs_answer_unknown()),
                    &l.modal,
                    true,
                );
                out.named_button(
                    &(
                        SemanticId::SaveAndBack,
                        Focus::SaveAndBack,
                        Key::editor_save,
                    ),
                    &l.modal_save,
                    self.view.can_save,
                );
                out.named_button(
                    &(
                        SemanticId::KeepEditing,
                        Focus::KeepEditing,
                        Key::editor_cancel,
                    ),
                    &l.modal_cancel,
                    true,
                );
                out.named_button(
                    &(SemanticId::Discard, Focus::Discard, Key::editor_discard),
                    &l.modal_discard,
                    true,
                );
            }
        }
        out.status();
    }
}

/// Passes the elements of a page on. Its functions stay calls, which keeps the
/// code of `visit_semantics` within the budget of the app.
/// They take the parts that are mostly constant by reference: the compiler
/// then keeps those in read-only data instead of building them in code.
struct Outline<'f, 'a> {
    frame: &'f Frame<'a>,
    visit: &'f mut dyn FnMut(SemanticNode<'a>),
}
impl<'a> Outline<'_, 'a> {
    fn status(&mut self) {
        self.push(
            &(SemanticId::Status, Role::Status, None),
            self.frame.displayed_status_text(),
            None,
            &self.frame.status_area(),
            true,
        );
    }
    #[inline(never)]
    fn page_buttons(&mut self, prev_key: Key, next_key: Key, can_previous: bool, can_next: bool) {
        self.button(
            &(SemanticId::PreviousPage, Focus::Previous),
            UI.text(prev_key),
            &self.frame.layout.list_previous,
            can_previous,
        );
        self.button(
            &(SemanticId::NextPage, Focus::Next),
            UI.text(next_key),
            &self.frame.layout.list_next,
            can_next,
        );
    }
    // Resolve static button names here so each call site passes one descriptor.
    #[inline(never)]
    fn named_button(
        &mut self,
        &(id, focus, key): &(SemanticId, Focus, Key),
        bounds: &Rect,
        enabled: bool,
    ) {
        self.button(&(id, focus), UI.text(key), bounds, enabled);
    }
    #[inline(never)]
    fn button(
        &mut self,
        &(id, focus): &(SemanticId, Focus),
        label: &'a str,
        bounds: &Rect,
        enabled: bool,
    ) {
        self.push(
            &(id, Role::Button, Some(focus)),
            label,
            None,
            bounds,
            enabled,
        );
    }
    #[inline(never)]
    fn push(
        &mut self,
        &(id, role, focus): &(SemanticId, Role, Option<Focus>),
        label: &'a str,
        value: Option<&'a str>,
        bounds: &Rect,
        enabled: bool,
    ) {
        let parent = match id {
            SemanticId::Window => None,
            SemanticId::Object(_) => Some(SemanticId::MaterialList),
            SemanticId::SaveAndBack | SemanticId::KeepEditing | SemanticId::Discard => {
                Some(SemanticId::CloseDialog)
            }
            _ => Some(SemanticId::Window),
        };
        self.emit(
            &(id, role, parent),
            label,
            value,
            bounds,
            enabled,
            focus == Some(self.frame.view.focus),
        );
    }

    #[inline(never)]
    fn emit(
        &mut self,
        &(id, role, parent): &(SemanticId, Role, Option<SemanticId>),
        label: &'a str,
        value: Option<&'a str>,
        bounds: &Rect,
        enabled: bool,
        focused: bool,
    ) {
        let view = &self.frame.view;
        (self.visit)(SemanticNode {
            id,
            parent,
            role,
            label,
            value,
            bounds: if id == SemanticId::Window {
                // The viewport is already in physical pixels; layout
                // rectangles below are logical and need one conversion.
                *bounds
            } else {
                bounds.physical(view.viewport.scale())
            },
            focused,
            enabled,
            masked: None,
            actions: SemanticActions {
                activate: enabled && matches!(role, Role::Button | Role::ListItem),
                set_value: enabled
                    && role == Role::TextEditor
                    && (view.editable || id == SemanticId::LibrarySearch),
            },
            read_only: (role == Role::TextEditor
                && !view.editable
                && id != SemanticId::LibrarySearch)
                || (role == Role::ListItem && value.is_some()),
            selection: if id == SemanticId::Document {
                Some((view.anchor, view.caret))
            } else {
                None
            },
            progress: if role == Role::Status {
                if let Status::Saving { completed, total } = view.status {
                    Some((completed, total))
                } else {
                    None
                }
            } else {
                None
            },
        });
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
    /// Text to read; it takes no focus.
    Text,
    TextEditor,
    Status,
    Dialog,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SemanticId {
    #[cfg(not(target_os = "none"))]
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
    OpenDocument,
    Back,
    Save,
    Document,
    DocumentTool,
    DocumentMenu,
    DocumentMenuDialog,
    SelectAll,
    CancelDocumentMenu,
    OpenInSheets,
    CloseDialog,
    SaveAndBack,
    KeepEditing,
    Discard,
    LibrarySearch,
    Documents,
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
    KeepMine,
    UseStored,
    HistoryPreview,
    /// Visual line of the comparison times two, plus one for the proposed side.
    Comparison(usize),
    Status,
    RecentlyDeleted,
    DeletedItem(u64),
    DeleteDocument,
    RestoreDeleted,
    PurgeAll,
    DuplicateDocument,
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

pub(crate) fn menu_label(index: usize, view: &View<'_>) -> &'static str {
    match index {
        0 => UI.editor_select_all(),
        1 if view.opens_in_sheets() => UI.open_in_sheets(),
        1 => match view.tool {
            DocumentTool::Write => UI.editor_read(),
            DocumentTool::Read => UI.editor_write(),
        },
        2 => UI.editor_save(),
        4 => UI.fs_delete(),
        5 => UI.fs_duplicate(),
        _ => UI.editor_cancel(),
    }
}

/// The full copy, then the compact one.
fn status_labels(status: Status) -> [Key; 2] {
    let failed = [Key::fs_failed, Key::fs_failed_compact];
    use nieuw_os_document_session::volume::Error as S;
    use volume_core::Status as V;
    let error = match status {
        Status::Failed(error) => error,
        Status::Ready => return [Key::ready; 2],
        Status::ReadOnly => return [Key::fs_readonly_device; 2],
        Status::ChangeLost => return [Key::fs_change_lost, Key::fs_change_lost_compact],
        Status::Opened => return [Key::fs_document_opened; 2],
        Status::Dirty => return [Key::fs_unsaved_changes; 2],
        Status::Saving { .. } => return [Key::fs_saving; 2],
        Status::Saved { .. } => return [Key::fs_saved_device; 2],
        Status::Renamed => {
            return [
                Key::fs_renamed_pending_save,
                Key::fs_renamed_pending_save_compact,
            ]
        }
        Status::Organized { .. } => return [Key::saved_project; 2],
        Status::Restored { .. } => return [Key::fs_restored_revision, Key::fs_restored_compact],
        Status::RestoreRefreshFailed { .. } => {
            return [
                Key::fs_restore_refresh_failed,
                Key::fs_restore_refresh_failed_compact,
            ]
        }
        Status::NeedsSave => return [Key::fs_needs_save, Key::fs_needs_save_compact],
        Status::CollectionSavedAssignmentFailed => {
            return [Key::assignment_failed, Key::fs_assignment_failed_compact]
        }
        Status::CopySavedAssignmentFailed => {
            return [Key::fs_copy_ungrouped, Key::fs_copy_ungrouped_compact]
        }
        Status::PreviewUnavailable => {
            return [
                Key::fs_preview_unavailable,
                Key::fs_preview_unavailable_compact,
            ]
        }
        Status::ComparedAgain => return [Key::fs_compared_again, Key::fs_compared_again_compact],
        Status::NoVersions => return [Key::fs_no_versions, Key::fs_no_versions],
        Status::VersionGone => return [Key::fs_version_gone, Key::fs_version_gone_compact],
        Status::SearchNamesOnly => {
            return [Key::fs_search_names_only, Key::fs_search_names_only_compact]
        }
        Status::DamagedNotSearched => {
            return [
                Key::fs_damaged_not_searched,
                Key::fs_damaged_not_searched_compact,
            ]
        }
        Status::Asking => return [Key::fs_answer_question; 2],
        Status::Cancelled => return [Key::fs_cancelled, Key::fs_cancelled_compact],
        Status::InputLost => return [Key::fs_input_lost, Key::fs_input_lost_compact],
        Status::ClipboardCopied => return [Key::clipboard_copied; 2],
        Status::ClipboardEmpty => return [Key::clipboard_empty; 2],
        Status::ClipboardSelection => return [Key::clipboard_selection; 2],
        Status::ClipboardTooLong => {
            return [
                Key::fs_clipboard_too_long,
                Key::fs_clipboard_too_long_compact,
            ]
        }
        Status::ClipboardUnavailable => {
            return [
                Key::fs_clipboard_unavailable,
                Key::fs_clipboard_unavailable_compact,
            ]
        }
        Status::Deleted => return [Key::fs_moved_to_deleted; 2],
        Status::Undeleted => return [Key::fs_undeleted; 2],
        Status::Purged => return [Key::fs_purged; 2],
        Status::PurgeRefreshFailed => return [Key::fs_purge_refresh_failed; 2],
        Status::OpenedInSheets => return [Key::opened_in_sheets; 2],
        Status::SheetsSaving => return [Key::sheets_saving, Key::sheets_saving_compact],
        Status::SheetsClosed => return [Key::sheets_closed_compact; 2],
    };
    let error = match error {
        UiError::Storage(error) => error,
        UiError::InvalidUtf8 => return [Key::fs_invalid_utf8, Key::fs_invalid_utf8_compact],
        UiError::NoFreeObject => return [Key::fs_no_free_object, Key::fs_no_free_object_compact],
        _ => return failed,
    };
    let service = match error {
        S::Service(status) => status,
        S::ProtectedProject => {
            return [Key::fs_protected_project, Key::fs_protected_project_compact]
        }
        S::ProjectsUnavailable => {
            return [
                Key::fs_protected_unavailable,
                Key::fs_protected_unavailable_compact,
            ]
        }
        S::ProjectsReadOnly => {
            return [
                Key::fs_protected_read_only,
                Key::fs_protected_read_only_compact,
            ]
        }
        S::ProjectsFull => return [Key::fs_protected_full, Key::fs_protected_full_compact],
        S::NotAllowed => return [Key::fs_not_allowed; 2],
        S::AskLater => return [Key::fs_ask_later, Key::fs_ask_later_compact],
        S::ProjectDamaged => return [Key::fs_protected_damaged, Key::fs_protected_damaged_compact],
        S::ProjectNewer => return [Key::fs_protected_newer, Key::fs_protected_newer_compact],
        S::NameTooLong => return [Key::fs_name_too_long; 2],
        S::ReadOnly => {
            return [
                Key::fs_readonly_change_denied,
                Key::fs_readonly_change_denied_compact,
            ]
        }
        S::ContentTooLarge => {
            return [Key::fs_content_too_large, Key::fs_content_too_large_compact]
        }
        S::Conflict => return [Key::fs_conflict, Key::fs_conflict_compact],
        S::Uncertain => return [Key::fs_storage_uncertain; 2],
        S::Closed => return [Key::fs_storage_closed, Key::fs_storage_closed_compact],
        S::Busy => return [Key::fs_busy; 2],
        _ => return failed,
    };
    match service {
        // UX-SR07 copy from UX-MATERIAAL-SAVE-RECOVERY.md.
        // Access is a service refusal (read-only grant, cross-domain object or
        // foreign upload session). It also reaches here from READ, so the copy
        // names the document and that nothing changed, not a failed save.
        V::Access => [Key::fs_access_denied, Key::fs_access_denied_compact],
        // #1209: the device holds a partition table or file system that is
        // not ours; the user has permission, so the copy names the disk.
        V::Foreign => [Key::fs_foreign_device, Key::fs_foreign_device_compact],
        V::NoDevice => [Key::fs_no_disk, Key::fs_no_disk_compact],
        // Also a damaged document, so the copy does not blame the whole disk.
        V::Corrupt => [Key::fs_damaged, Key::fs_damaged_compact],
        V::RemountRefused | V::Quarantined => [Key::fs_restart, Key::fs_restart_compact],
        V::Full => [Key::fs_full, Key::fs_full_compact],
        V::Quota => [Key::fs_quota, Key::fs_quota_compact],
        // Io also reaches here from READ (open, metadata), so the copy must not
        // claim a save happened; Full and Quota only arise from writes.
        V::Io => [Key::fs_io_failed, Key::fs_io_failed_compact],
        _ => failed,
    }
}

pub fn status_label(status: Status) -> &'static str {
    UI.text(status_labels(status)[0])
}

/// One-line copy for a status rect with no room to wrap (ADR-U-OWNER-20261127),
/// at most 272 logical px wide (the narrowest status width). It keeps the
/// failure and its recovery route; some secondary facts are dropped (see
/// UX-MATERIAAL-SAVE-RECOVERY.md, SR11) pending the human trials. Full, Quota,
/// I/O, deny and the generic failure stay distinct (UX-SR07). Labels that already
/// fit map to themselves.
pub fn compact_status_label(status: Status) -> &'static str {
    UI.text(status_labels(status)[1])
}
enum ButtonStyle {
    Create,
    MenuItem,
    Primary,
    Secondary,
    Danger,
}
pub(crate) type Label = LabelBuffer<112>;
// The longest shipped revision prefix plus a space and 20 digits takes 41 bytes.
// These labels live in every controller copy on the bounded Files startup stack.
pub(crate) type RevisionLabel = LabelBuffer<48>;

#[derive(Clone, Copy)]
pub(crate) struct LabelBuffer<const N: usize> {
    bytes: [u8; N],
    // Small on purpose: the native 64 KiB stack holds many labels.
    len: u8,
    full: bool,
}
impl<const N: usize> LabelBuffer<N> {
    pub(crate) const fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
            full: false,
        }
    }
    pub(crate) fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }
}
// Labels need only text and whole numbers; `core::fmt` costs 3 KiB of code.
impl<const N: usize> LabelBuffer<N> {
    /// Adds the whole `value`. The first one without room ends the label.
    pub(crate) fn text(&mut self, value: &str) -> &mut Self {
        self.append(value.as_bytes())
    }
    #[inline(never)]
    fn append(&mut self, value: &[u8]) -> &mut Self {
        let start = usize::from(self.len);
        let end = start + value.len();
        match self.bytes.get_mut(start..end) {
            Some(room) if !self.full => {
                room.copy_from_slice(value);
                self.len = end as u8;
            }
            _ => self.full = true,
        }
        self
    }
    pub(crate) fn usage(&mut self, used: u64, remaining: u64, quota: bool) {
        let ui: &'static Labels = &UI;
        self.text(ui.space_used())
            .amount(used)
            .text(" · ")
            .text(if quota {
                ui.quota_left()
            } else {
                ui.space_free()
            })
            .amount(remaining);
    }

    // Keep each count within four digits, even on a compact single-line footer.
    #[inline(never)]
    fn amount(&mut self, bytes: u64) -> &mut Self {
        let (shift, unit) = if bytes < 10_000 << 10 {
            (10, " KiB")
        } else if bytes < 10_000 << 20 {
            (20, " MiB")
        } else {
            (30, " GiB")
        };
        let value = bytes >> shift;
        self.text(if value << shift == bytes { " " } else { " ~" })
            .number(value)
            .text(unit)
    }
    #[inline(never)]
    pub(crate) fn number(&mut self, mut value: u64) -> &mut Self {
        let mut digits = [0; 20];
        let mut start = digits.len();
        for digit in digits.iter_mut().rev() {
            *digit = b'0' + (value % 10) as u8;
            start -= 1;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        self.append(&digits[start..])
    }
}
// A stable prefix distinguishes identical or elided names in the list and confirmation.
pub(crate) fn deleted_title(entry: &nieuw_os_document_session::volume::Deleted) -> Label {
    let mut label = Label::new();
    let name = readable(Some(entry.name()));
    label.text("#").number(entry.object).text(" · ").text(name);
    label
}
impl<const N: usize> LabelBuffer<N> {
    #[inline(never)]
    pub(crate) fn revision(&mut self, value: u64) -> &mut Self {
        self.text(UI.editor_revision()).text(" ").number(value)
    }
}
pub(crate) fn file_metadata(revision: u64, length: Option<usize>) -> (Label, usize) {
    let ui: &'static Labels = &UI;
    let mut label = Label::new();
    label.text(ui.device()).text("  ·  ");
    let start = usize::from(label.len);
    label.revision(revision);
    let Some(length) = length else {
        return (label, start);
    };
    let (amount, unit) = match length {
        1 => (1, ui.fs_byte()),
        0..1000 => (length, ui.fs_bytes()),
        _ => ((length + 500) / 1000, "KB"),
    };
    label
        .text("  ·  ")
        .number(amount as u64)
        .text(" ")
        .text(unit);
    (label, start)
}
struct Paint<'a> {
    percent: u16,
    colors: FileColors,
    high_contrast: bool,
    rect: Rect,
    pixels: &'a mut [u32],
    scale: Scale,
    cursor: Option<(u32, u32)>,
}
impl Paint<'_> {
    /// Return whether the whole name fit, leaving the subtitle available.
    fn file_name(
        &mut self,
        x: u32,
        y: u32,
        name: &str,
        width: u32,
        style: (Size, Weight),
        color: u32,
    ) -> bool {
        let (size, weight) = style;
        if self.measure(name, size, weight) <= width {
            self.ui_text(x, y, name, size, weight, color);
            return true;
        }
        // Keep the real final extension visible even when the stem ends in another one.
        let Some(mut end) = crate::workspace::extension_start(name)
            .filter(|&i| !name[i + 1..].chars().any(char::is_whitespace))
        else {
            self.elided(x, y, name, width, style, color);
            return false;
        };
        let room = width.saturating_sub(self.measure("…", size, weight));
        // Find the first complete UTF-8 suffix that leaves room for the ellipsis.
        while self.measure(&name[end..], size, weight) > room {
            end += 1;
            while !name.is_char_boundary(end) {
                end += 1;
            }
        }
        let suffix = &name[end..];
        let left = width - self.measure(suffix, size, weight);
        self.elided(x, y, &name[..end], left, style, color);
        self.ui_text(x + left, y, suffix, size, weight, color);
        false
    }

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
            self.text_in(x, y, value, font, color);
            return;
        }
        self.with_ellipsis(x, y, value, limit, font, color);
    }
    fn with_ellipsis(&mut self, x: u32, y: u32, value: &str, limit: u32, font: Font, color: u32) {
        let reserve = font.measure("…");
        let mut end = 0;
        for (at, ch) in value.char_indices() {
            let next = at + ch.len_utf8();
            if font.measure(&value[..next]).saturating_add(reserve) > limit {
                break;
            }
            end = next;
        }
        self.text_in(x, y, &value[..end], font, color);
        let advance = font.measure(&value[..end]).div_ceil(self.scale.factor());
        self.text_in(x + advance, y, "…", font, color);
    }
    fn field(&mut self, r: Rect, value: &str, placeholder: &str, focused: bool, selected: bool) {
        let palette = self.colors.palette;
        self.outlined(r, palette.surface, palette.border, d::CONTROL_RADIUS);
        if focused {
            self.control_focus(r, d::CONTROL_RADIUS);
        }
        let line = 24 + (u32::from(self.percent) - 100) / 5;
        let text_y = r.y
            + if self.percent > 100 || r.height == files::TARGET {
                (r.height - line) / 2
            } else {
                10
            };
        let shown = if value.is_empty() { placeholder } else { value };
        if selected && !value.is_empty() {
            self.fill(
                Rect {
                    x: r.x + d::FIELD_INSET,
                    y: text_y - 2,
                    width: self
                        .measure(value, Size::Body, Weight::Regular)
                        .min(r.width - 2 * d::FIELD_INSET),
                    height: line + 2,
                },
                palette.accent_soft,
            );
        }
        self.elided(
            r.x + d::FIELD_INSET,
            text_y,
            shown,
            r.width - 2 * d::FIELD_INSET,
            (Size::Body, Weight::Regular),
            if value.is_empty() {
                palette.muted
            } else {
                self.selected(selected, palette.text)
            },
        );
        if focused && !selected {
            let x = r.x
                + d::FIELD_INSET
                + self
                    .measure(value, Size::Body, Weight::Regular)
                    .min(r.width - 28);
            self.fill(
                Rect {
                    x,
                    y: text_y,
                    width: 2,
                    height: line,
                },
                palette.text,
            );
        }
    }
    /// The current text beside the selected earlier version.
    #[inline(never)]
    fn comparison(&mut self, view: &View<'_>, l: &Layout) {
        let palette = self.colors.palette;
        if l.preview.height < d::LINE_HEIGHT {
            return;
        }
        self.outlined(l.preview, palette.background, palette.border, 8);
        let workspace = view.workspace;
        let x = l.preview.x + 12;
        let current = view.contents.unwrap_or("");
        let latest = view.showing_current();
        let Some(proposed) = view.proposed.or(latest.then_some(current)) else {
            let message = crate::workspace::no_preview(view);
            let room = l.preview.width - 24;
            let lines = wrapped_lines(message, room, view.viewport.scale());
            if lines * d::LINE_HEIGHT + 24 > l.preview.height {
                // One line in the middle of a box that is too low for all of it.
                let y = l.preview.y + (l.preview.height - d::LINE_HEIGHT) / 2;
                let font = (Size::Body, Weight::Regular);
                self.file_name(x, y, message, room, font, palette.muted);
                return;
            }
            return self.wrapped(x, l.preview.y + 12, message, room, palette.muted);
        };
        let pitch = l.comparison_line().0;
        let font = l.comparison_font();
        let caption = self
            .font(Size::Small, Weight::Semibold)
            .percent(l.comparison_line().1);
        let (stacked, _, width) = l.comparison();
        let width = if latest { l.preview.width - 24 } else { width };
        let columns = if latest {
            [x; 2]
        } else if stacked {
            [x + COMPARE_TAG; 2]
        } else {
            [x, x + width + COMPARE_GAP]
        };
        let names = crate::workspace::side_names(view.screen == Screen::Conflict);
        let mut y = l.preview.y + 4;
        if !stacked && !latest {
            for (side, name) in workspace.comparison_sides[..2].iter().enumerate() {
                self.comparison_caption(
                    columns[side],
                    y + 4,
                    name.as_str(),
                    width,
                    caption,
                    palette.muted,
                );
            }
            y += pitch;
        }
        let page = workspace.comparison();
        for (at, line) in page.lines().iter().enumerate() {
            let heading = match line {
                Line::Differences => workspace.comparison_summary.as_str(),
                Line::Whole => UI.compare_whole(),
                Line::Caption(_) => workspace.comparison_captions[at].as_str(),
                Line::Text {
                    row,
                    current: left,
                    proposed: right,
                } => {
                    let (current, proposed) =
                        row.texts((current, proposed), workspace.compared_names());
                    let sides = [
                        (current, *left, row.current),
                        (proposed, *right, row.proposed),
                    ];
                    for (side, (text, part, whole)) in sides.into_iter().enumerate() {
                        let Some(part) = part else {
                            continue;
                        };
                        // Name the side where its text begins and where a page
                        // continues it.
                        if stacked
                            && row.kind != Kind::Same
                            && (at == 0 || whole.map(|w| w.0) == Some(part.0))
                        {
                            self.small(x, y + 4, names[side], palette.muted);
                        }
                        self.compared(text, part, (columns[side], y, width), row.kind, font);
                    }
                    y += pitch;
                    continue;
                }
            };
            self.comparison_caption(
                x,
                y + 4,
                heading,
                l.preview.width - 24,
                caption,
                palette.text,
            );
            y += pitch;
        }
        self.elided(
            l.preview.x,
            l.preview.y + l.preview.height + 2,
            workspace.comparison_sides[2].as_str(),
            l.preview.width,
            (Size::Small, Weight::Regular),
            palette.muted,
        );
    }
    fn comparison_caption(
        &mut self,
        x: u32,
        y: u32,
        label: &str,
        width: u32,
        font: Font,
        ink: u32,
    ) {
        if font.measure(label) <= width * self.scale.factor() {
            self.text_in(x, y, label, font, ink);
        } else {
            // Do not lose a revision number just because its label grew.
            self.elided(x, y, label, width, (Size::Small, Weight::Semibold), ink);
        }
    }
    /// One visual line of compared text at `(x, y, width)`.
    #[inline(never)]
    fn compared(
        &mut self,
        text: &str,
        (start, end): Span,
        at: (u32, u32, u32),
        kind: Kind,
        font: Font,
    ) {
        let (x, y, width) = at;
        let scale = self.scale.factor();
        if kind != Kind::Same && crate::compare::blank(&text[start..end]) {
            return self.small(x, y + 4, UI.compare_empty(), self.colors.palette.muted);
        }
        let metrics = text::Proportional::new(font, width * scale);
        for cell in metrics.cells(&text[start..end]) {
            if !matches!(cell.character, '\r' | '\t') {
                self.proportional_character(
                    font,
                    x * scale + (cell.position.x_64 / 64) as u32,
                    y * scale,
                    cell.character,
                    self.colors.palette.text,
                );
            }
        }
    }
    #[inline(never)]
    fn workspace(&mut self, view: &View<'_>, l: &Layout, (status, area, ink): (&str, Rect, u32)) {
        let ui: &'static Labels = &UI;
        let palette = self.colors.palette;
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
        let Some((heading, explanation)) = workspace_heading(view) else {
            return;
        };
        let compact = view.viewport.logical_height() < 360;
        let heading_width = if matches!(view.screen, Screen::History | Screen::Conflict) {
            l.list_previous.x - panel.x - 24
        } else if view.screen == Screen::Deleted {
            l.purge_all.x - panel.x - 24
        } else {
            panel.width - 32
        };
        // Without room for the explanation, what cannot be undone comes first.
        let warn = compact && view.can_use_stored();
        let heading = if warn { ui.conflict_compact() } else { heading };
        let font = (
            if compact { Size::Body } else { Size::Title },
            Weight::Semibold,
        );
        let heading = if view.screen == Screen::Deleted
            && self.measure(heading, font.0, font.1) > heading_width
        {
            ui.fs_recent_short()
        } else {
            heading
        };
        if warn && lines_in(font, heading, heading_width, view.viewport.scale()) > 1 {
            // Two small lines fit above the choices.
            self.wrapped_in(
                SMALL,
                SMALL_PITCH,
                (panel.x + 16, panel.y + 2),
                heading,
                heading_width,
                palette.text,
            );
        } else {
            self.elided(
                panel.x + 16,
                panel.y + if compact { 8 } else { 12 },
                heading,
                heading_width,
                font,
                palette.text,
            );
        }
        if view.screen == Screen::ConfirmPurge {
            self.wrapped(
                l.form_input.x,
                l.form_input.y + 44,
                explanation,
                l.form_input.width,
                palette.text,
            );
        } else if !compact && view.screen == Screen::Conflict {
            // Up to three lines between the title and the choices.
            let room = panel.width - 32;
            let lines = lines_in(SMALL, explanation, room, view.viewport.scale());
            let top = 60.min(100u32.saturating_sub(lines * SMALL_PITCH));
            self.wrapped_in(
                SMALL,
                SMALL_PITCH,
                (panel.x + 16, panel.y + top),
                explanation,
                room,
                palette.muted,
            );
        } else if !compact {
            self.elided(
                panel.x + 16,
                panel.y
                    + if view.screen == Screen::Filter {
                        48
                    } else {
                        60
                    },
                explanation,
                panel.width - 32,
                (Size::Small, Weight::Regular),
                palette.muted,
            );
        }
        let workspace = view.workspace;
        let deleted = workspace.deleted().len();
        // The full label, the one for a narrow button, and what it does.
        let confirm = match view.screen {
            Screen::Rename | Screen::Organize => {
                let rename = view.screen == Screen::Rename;
                self.field(
                    l.form_input,
                    workspace.form(),
                    if rename {
                        ui.editor_name()
                    } else {
                        ui.project_name()
                    },
                    matches!(view.focus, Focus::FormInput),
                    workspace.form_selected(),
                );
                if !rename {
                    for i in 0..volume_core::COLLECTIONS {
                        let name = readable(Some(workspace.collections()[i].name()));
                        self.choice(
                            l.collection_slot(i),
                            if name.is_empty() { ui.new() } else { name },
                            matches!(view.focus, Focus::CollectionSlot(at) if at == i),
                            workspace.selected_collection() == i,
                        );
                    }
                }
                let (full, short) = if rename {
                    (ui.editor_apply_name(), ui.editor_apply())
                } else {
                    (ui.save_project(), ui.editor_save())
                };
                let enabled = view.can_save && !workspace.form().is_empty();
                Some((full, short, Focus::FormConfirm, enabled))
            }
            Screen::History | Screen::Conflict => {
                let conflict = view.screen == Screen::Conflict;
                if conflict {
                    self.shaped(
                        l.history_slot(1),
                        ui.conflict_mine(),
                        view.focus == Focus::KeepMine,
                        view.can_keep_mine(),
                        ButtonStyle::Secondary,
                        d::ROW_RADIUS,
                    );
                    self.shaped(
                        l.history_slot(2),
                        ui.conflict_stored(),
                        view.focus == Focus::UseStored,
                        view.can_use_stored(),
                        ButtonStyle::Secondary,
                        d::ROW_RADIUS,
                    );
                } else if !view.history_slots().is_empty() {
                    let slots = view.history_slots();
                    let count = slots.len();
                    let palette = self.colors.palette;
                    // Walk from newest to oldest so only a visible selection
                    // can start the accent segment.
                    let mut right = 0;
                    let mut ink = palette.muted;
                    for (at, &i) in slots.iter().enumerate().rev() {
                        let mut r = l.history_target(at, count);
                        let track = r.height > d::ROW_HEIGHT;
                        let center = r.x + r.width / 2;
                        let selected = workspace.selected_history() == i;
                        if track && right != 0 {
                            self.fill(
                                Rect {
                                    x: center,
                                    y: l.preview.y - 10,
                                    width: right - center,
                                    height: 5,
                                },
                                ink,
                            );
                        }
                        if selected {
                            ink = palette.accent;
                        }
                        let radius = if selected { 5 } else { 3 };
                        right = center - radius;
                        r.x += d::GAP / 2;
                        r.width -= d::GAP;
                        r.height = d::ROW_HEIGHT;
                        self.choice(
                            r,
                            workspace.history_labels[i - 1].as_str(),
                            matches!(view.focus, Focus::HistoryVersion(at) if at == i),
                            selected,
                        );
                        if track {
                            self.rounded(
                                Rect {
                                    x: center - radius,
                                    y: l.preview.y - 8 - radius,
                                    width: 2 * radius,
                                    height: 2 * radius,
                                },
                                if selected {
                                    palette.accent
                                } else {
                                    palette.muted
                                },
                                radius,
                            );
                        }
                    }
                }
                self.comparison(view, l);
                let page = workspace.comparison();
                if page.top > 0 || page.more() {
                    self.page_arrows(l, view.focus, page.top, page.lines().len(), page.total);
                }
                if !conflict && !view.protected {
                    self.shaped(
                        l.form_restore,
                        ui.fs_duplicate(),
                        view.focus == Focus::CopyHistory,
                        view.can_copy_history(),
                        ButtonStyle::Secondary,
                        d::DIALOG_BUTTON_RADIUS,
                    );
                }
                Some(if conflict {
                    (
                        ui.conflict_both(),
                        ui.conflict_both(),
                        Focus::FormConfirm,
                        true,
                    )
                } else {
                    (
                        ui.editor_restore(),
                        ui.fs_restore(),
                        Focus::RestoreHistory,
                        view.can_restore(),
                    )
                })
            }
            Screen::Deleted => {
                let scroll = workspace.deleted_scroll();
                let rows = l.deleted_rows();
                for i in scroll..deleted.min(scroll + rows) {
                    self.choice(
                        l.deleted_slot(i - scroll),
                        workspace.deleted_labels[i].as_str(),
                        matches!(view.focus, Focus::DeletedItem(at) if at == i),
                        i == workspace.selected_deleted,
                    );
                }
                if deleted == 0 {
                    let r = l.deleted_slot(0);
                    self.elided(
                        r.x,
                        r.y + 10,
                        ui.fs_deleted_empty(),
                        r.width,
                        (Size::Body, Weight::Regular),
                        palette.muted,
                    );
                }
                let enabled = view.editable && deleted > 0;
                self.dialog_button(
                    l.purge_all,
                    Key::fs_purge_all,
                    view.focus == Focus::PurgeAll,
                    enabled,
                    ButtonStyle::Danger,
                );
                self.dialog_button(
                    l.form_restore,
                    Key::fs_restore,
                    matches!(view.focus, Focus::RestoreDeleted),
                    enabled,
                    ButtonStyle::Primary,
                );
                if deleted > rows {
                    self.page_arrows(l, view.focus, scroll, rows, deleted);
                }
                Some((
                    ui.fs_purge_short(),
                    ui.fs_erase(),
                    Focus::FormConfirm,
                    enabled,
                ))
            }
            Screen::ConfirmPurge => {
                let Some(target) = workspace.purge_target().0 else {
                    return;
                };
                self.elided(
                    l.form_input.x,
                    l.form_input.y + 10,
                    target,
                    l.form_input.width,
                    (Size::Body, Weight::Semibold),
                    palette.text,
                );
                Some((ui.fs_purge(), ui.fs_delete(), Focus::FormConfirm, true))
            }
            _ => {
                for i in 0..crate::workspace::FILTER_SLOTS {
                    if let Some(label) = workspace.filter_label(i) {
                        self.choice(
                            l.filter_slot(i),
                            label,
                            matches!(view.focus, Focus::FilterSlot(at) if at == i),
                            workspace.filter_slot() == Some(i),
                        );
                    }
                }
                None
            }
        };
        if let Some((full, short, focus, enabled)) = confirm {
            let fits = self.measure(full, Size::Body, Weight::Semibold)
                <= l.form_confirm.width.saturating_sub(16);
            self.shaped(
                l.form_confirm,
                if fits { full } else { short },
                view.focus == focus,
                enabled,
                if matches!(view.screen, Screen::Deleted | Screen::ConfirmPurge) {
                    ButtonStyle::Danger
                } else {
                    ButtonStyle::Primary
                },
                d::DIALOG_BUTTON_RADIUS,
            );
        }
        self.shaped(
            l.form_cancel,
            if view.screen == Screen::ConfirmPurge {
                ui.editor_cancel()
            } else {
                ui.esc_back()
            },
            matches!(view.focus, Focus::FormCancel),
            true,
            ButtonStyle::Secondary,
            d::DIALOG_BUTTON_RADIUS,
        );
        self.elided(
            area.x,
            area.y,
            status,
            area.width,
            (Size::Small, Weight::Regular),
            ink,
        );
    }

    /// One row of a list from which the person chooses.
    fn choice(&mut self, r: Rect, label: &str, focused: bool, chosen: bool) {
        self.shaped(
            r,
            label,
            focused,
            true,
            if chosen {
                ButtonStyle::Primary
            } else {
                ButtonStyle::Secondary
            },
            d::ROW_RADIUS,
        );
    }
    fn divider(&self) -> u32 {
        self.colors.palette.border
    }
    #[inline(never)]
    fn hovered(&self, r: Rect) -> bool {
        self.cursor.is_some_and(|(x, y)| r.contains(x, y))
    }
    fn selected(&self, selected: bool, normal: u32) -> u32 {
        if self.high_contrast && selected {
            self.colors.palette.background
        } else {
            normal
        }
    }
    fn control_text(&self, r: Rect, enabled: bool) -> u32 {
        if enabled {
            self.selected(self.hovered(r), self.colors.palette.text)
        } else {
            self.colors.palette.muted
        }
    }
    fn surface(&mut self, r: Rect, normal: u32, radius: u32) {
        if self.high_contrast {
            self.outlined(
                r,
                self.colors.palette.surface,
                self.colors.palette.border,
                radius,
            );
        } else {
            self.rounded(r, normal, radius);
        }
    }
    #[inline(never)]
    fn file_details(&mut self, view: &View<'_>, layout: &Layout, divider: u32) {
        let ui: &'static Labels = &UI;
        let p = self.colors.palette;
        let nav = layout.documents;
        let left = nav.x;
        let ink = if view.workspace.can_return_to_documents() {
            self.shaped(
                nav,
                "",
                view.focus == Focus::Documents,
                true,
                ButtonStyle::Secondary,
                7,
            );
            self.control_text(nav, true)
        } else {
            let (fill, ink) = if self.high_contrast {
                (p.accent_soft, p.background)
            } else {
                (self.colors.key_base, self.colors.key_ink)
            };
            self.rounded(nav, fill, 7);
            ink
        };
        self.icon(
            Rect {
                x: left + 10,
                y: nav.y + (nav.height - 20) / 2,
                width: 20,
                height: 20,
            },
            Icon::Folder,
            ink,
            1,
        );
        self.elided(
            left + 38,
            nav.y + 5,
            ui.documents(),
            nav.width - 40,
            (Size::Body, Weight::Semibold),
            ink,
        );

        let top = layout.list_top;
        let bottom = layout.recently_deleted.y - files::DETAIL_PAD;
        self.fill(
            Rect {
                x: divider,
                y: top,
                width: 1,
                height: bottom - top,
            },
            self.divider(),
        );
        let x = layout.detail_left(divider);
        let y = top + files::DETAIL_PAD;
        let grow = nav.height - files::TARGET;
        let width = layout.width - left - x;
        // Only the current authorised page may contribute metadata. Do not
        // fetch document contents when rendering the list.
        if let Some((index, item)) = layout.detail(view) {
            let (metadata, start) = file_metadata(item.revision, view.workspace.size(item));
            let mut shown = metadata.as_str();
            let name = readable(item.name.get(..item.name_length));
            self.file_name(x, y, name, width, (Size::Title, Weight::Semibold), p.text);
            // A narrow pane shows the revision and the size.
            if self.measure(shown, Size::Body, Weight::Regular) > width - 14 {
                shown = &shown[start..];
            }
            self.fill(
                Rect {
                    x,
                    y: y + 39 + grow,
                    width: 3,
                    height: 18,
                },
                p.accent,
            );
            self.elided(
                x + 14,
                y + 36 + grow,
                shown,
                width - 14,
                (Size::Body, Weight::Regular),
                p.muted,
            );
            // Reuse only the clean draft already opened by the person. The
            // accessibility snapshot continues to contain metadata only.
            let line_y = layout.object(1).y + 2 * nav.height + 3 * files::DETAIL_PAD - grow / 4;
            let scale = self.scale.factor();
            let line_height = d::LINE_HEIGHT + grow * 5 / 4;
            if self.rect.y < (line_y + 3 * line_height) * scale
                && self.rect.y + self.rect.height > line_y * scale
            {
                let mut text = layout.excerpt(view, index).unwrap_or("");
                for i in 0..3 {
                    let y = line_y + i * line_height;
                    if text.is_empty() || y + line_height > bottom {
                        break;
                    }
                    let (line, rest) =
                        split_font(text, width, self.scale, self.font(BODY.0, BODY.1));
                    if !rest.is_empty() && (i == 2 || y + 2 * line_height > bottom) {
                        if self.rect.y + self.rect.height > y * scale
                            && self.rect.x + self.rect.width > divider * scale
                        {
                            self.with_ellipsis(
                                x,
                                y,
                                line,
                                width * scale,
                                self.font(BODY.0, BODY.1),
                                p.text,
                            );
                        }
                        break;
                    }
                    self.label(x, y, line, p.text);
                    text = rest;
                }
            }
            return;
        }
        self.medium(x, y, ui.device(), p.muted);
    }
    #[inline(never)]
    fn file_action(&mut self, action: &FileAction, focused: bool) {
        let ui: &'static Labels = &UI;
        let r = action.bounds;
        let open = matches!(action.focus, Focus::FileOpen(_));
        let p = self.colors.palette;
        let ink = if self.high_contrast {
            self.shaped(r, "", focused, true, ButtonStyle::Secondary, 7);
            self.control_text(r, true)
        } else {
            let hovered = self.hovered(r);
            if open {
                self.key_face(r, 7, hovered);
            } else {
                self.rounded(r, if hovered { p.accent_soft } else { p.surface }, 7);
            }
            if focused {
                self.control_focus(r, 7);
            }
            if open {
                self.colors.key_ink
            } else {
                p.accent
            }
        };
        if !r.physical(self.scale).intersects(self.rect) {
            return;
        }
        let (icon, label, x) = if open {
            let width = self.measure(ui.open_action(), Size::Small, Weight::Regular);
            (
                Icon::Material,
                ui.open_action(),
                r.x + r.width.saturating_sub(width + 23) / 2,
            )
        } else if matches!(action.focus, Focus::FileRead(_)) {
            (Icon::Material, ui.editor_read(), r.x + 10)
        } else {
            // The native Refresh icon maps to the board's Versions symbol.
            (Icon::Refresh, ui.fs_view_versions(), r.x + 10)
        };
        self.icon(
            Rect {
                x,
                y: r.y + (r.height - 16) / 2,
                width: 16,
                height: 16,
            },
            icon,
            ink,
            1,
        );
        self.elided(
            x + 23,
            r.y + 7,
            label,
            r.width - 33,
            (Size::Small, Weight::Regular),
            ink,
        );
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
        let Some((x, y)) = cursor else { return };
        let p = self.colors.palette;
        let style = cursor::Style {
            ink: p.text,
            halo: p.surface,
        };
        let scale = self.scale.factor() * cursor::SCALE_ONE;
        let hotspot = (x.min(i32::MAX as u32) as i32, y.min(i32::MAX as u32) as i32);
        self.canvas()
            .cursor(cursor::Role::Default, scale, hotspot, style);
    }
    #[cfg(not(target_os = "none"))]
    fn desktop(&mut self, desktop: &crate::desktop::Desktop, view: View<'_>) {
        let p = self.colors.palette;
        let high = self.high_contrast;
        let glass = if high { p.background } else { GLASS };
        let glass_raised = if high { p.background } else { GLASS_RAISED };
        let glass_hover = if high { p.accent_soft } else { GLASS_HOVER };
        let glass_edge = if high { p.border } else { GLASS_EDGE };
        let shell_muted = if high { p.muted } else { SHELL_MUTED };
        let ink = if high { p.text } else { INK };
        let private = if high { p.accent } else { PRIVATE };
        let danger = self.colors.danger;
        use crate::desktop::{session_text, Page, Target};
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
                    self.title_color(
                        x,
                        y + if compact { 12 } else { 24 },
                        session_text("Welcome back", "Welkom terug"),
                        ink,
                    );
                    self.label(
                        x,
                        y + if compact { 54 } else { 78 },
                        session_text(
                            "Choose an account to continue.",
                            "Kies wie je bent om verder te gaan.",
                        ),
                        shell_muted,
                    );
                } else {
                    self.medium(
                        x + 60,
                        y + if compact { 12 } else { 26 },
                        if desktop.is_guest() {
                            session_text("Guest", "Gast")
                        } else {
                            session_text("Personal account", "Eigen gebruiker")
                        },
                        ink,
                    );
                    if !compact {
                        self.title_color(
                            x,
                            y + 72,
                            if desktop.is_guest() {
                                session_text("Get started", "Even aan de slag")
                            } else {
                                session_text("Sign in", "Inloggen")
                            },
                            ink,
                        );
                    }
                    self.small(
                        x,
                        y + if compact { 54 } else { 126 },
                        if desktop.is_guest() {
                            session_text(
                                "This test session is public.",
                                "Een openbare sessie voor deze test.",
                            )
                        } else {
                            session_text(
                                "Sample account · use test data only",
                                "Voorbeeldaccount · gebruik alleen testinvoer",
                            )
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
                                    TILE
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
                                    if selected { p.accent } else { GLASS_RAISED },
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
                                    p.surface
                                } else {
                                    shell_muted
                                },
                                1,
                            );
                            self.medium(
                                r.x + 72,
                                r.y + if compact { 7 } else { 14 },
                                if target == Target::Guest {
                                    session_text("Guest", "Gast")
                                } else {
                                    label
                                },
                                if high && selected { p.background } else { ink },
                            );
                            self.small(
                                r.x + 72,
                                r.y + if compact { 30 } else { 43 },
                                if target == Target::Guest {
                                    session_text("Temporary VM session", "Tijdelijke VM-sessie")
                                } else {
                                    session_text(
                                        "Sign-in is not set up",
                                        "Aanmelden nog niet ingesteld",
                                    )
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
                                    session_text(
                                        "Guests need no password.",
                                        "Geen wachtwoord nodig voor de gast.",
                                    ),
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
                                            session_text(
                                                "Sign-in unavailable",
                                                "Aanmelden niet beschikbaar",
                                            )
                                        } else {
                                            UI.password()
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
                                    self.focus(r);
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
                                    session_text("Fingerprint", "Vingerafdruk")
                                } else {
                                    session_text("FIDO2 key", "FIDO2-sleutel")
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
                            UI.desktop_title()
                        } else if desktop.is_guest() {
                            session_text(
                                "VM guest · use test data only",
                                "Gast (VM-test) · uitsluitend testgegevens",
                            )
                        } else {
                            session_text(
                                "Sign-in is unavailable in this test build.",
                                "Authenticatie is in deze testversie niet beschikbaar.",
                            )
                        },
                        shell_muted,
                    );
                }
            }
            Page::Home | Page::Search | Page::Material => {
                if desktop.page() == Page::Home {
                    let card = controls[5].map_or(Rect::default(), |(_, r, _)| r);
                    if compact {
                        self.title_color(32, 8, UI.desktop(), ink);
                    } else {
                        let eyebrow = UI.desktop();
                        let title = UI.resume_desktop();
                        let eyebrow_w = self.measure(eyebrow, Size::Small, Weight::Regular);
                        let title_w = self.measure(title, Size::Title, Weight::Semibold);
                        // The wallpaper can be bright behind the heading.
                        let panel_w = card.width.max(title_w) + 48;
                        let panel = Rect {
                            x: (w - panel_w) / 2,
                            y: card.y - 108,
                            width: panel_w,
                            height: card.height + 132,
                        };
                        self.glass(panel, glass, 214, 22);
                        self.stroke(panel, glass_edge, 22);
                        self.small((w - eyebrow_w) / 2, card.y - 92, eyebrow, private);
                        self.title_color((w - title_w) / 2, card.y - 66, title, ink);
                        let text = self.measure(UI.vm_guest(), Size::Small, Weight::Regular);
                        let width = (text + 47).max(142).min(w.saturating_sub(64));
                        let badge = Rect {
                            x: w.saturating_sub(32 + width),
                            y: 20,
                            width,
                            height: 36,
                        };
                        self.glass(badge, glass, 176, 18);
                        self.orb(badge.x + 14, badge.y + 13, 10, private);
                        self.elided(
                            badge.x + 34,
                            badge.y + 11,
                            UI.vm_guest(),
                            width - 47,
                            (Size::Small, Weight::Regular),
                            shell_muted,
                        );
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
                                Icon::Folder,
                                private,
                                1,
                            );
                            self.medium(
                                r.x + 60,
                                r.y + 8,
                                UI.files(),
                                if high { p.background } else { ink },
                            );
                            if !compact {
                                self.small(
                                    r.x + 60,
                                    r.y + 40,
                                    UI.device_documents(),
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
                            self.orb(ox - 4, oy - 4, size + 8, HALO);
                            self.orb(ox, oy, size, TILE);
                            self.orb(ox + size / 8, oy + size / 16, size * 3 / 4, TILE_LIGHT);
                            self.icon(
                                Rect {
                                    x: r.x + if compact { 26 } else { 36 },
                                    y: r.y + if compact { 30 } else { 37 },
                                    width: if compact { 24 } else { 40 },
                                    height: if compact { 30 } else { 44 },
                                },
                                Icon::Folder,
                                ON_TILE,
                                2,
                            );
                            let text_x = r.x + if compact { 76 } else { 112 };
                            let text_y = r.y + if compact { 19 } else { 28 };
                            self.small(text_x, text_y, UI.files(), shell_muted);
                            self.medium(text_x, text_y + 22, UI.documents(), ink);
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
                                self.label(text_x, text_y + 52, UI.library(), shell_muted);
                                let pill = Rect {
                                    x: r.x + r.width - 176,
                                    y: r.y + (r.height - 48) / 2,
                                    width: 152,
                                    height: 48,
                                };
                                self.rounded(pill, private, 24);
                                let label = UI.open_action();
                                let label_w = self.measure(label, Size::Body, Weight::Semibold);
                                self.medium(
                                    pill.x + (pill.width - label_w) / 2,
                                    pill.y + 12,
                                    label,
                                    ON_TILE,
                                );
                            }
                            let content_x = r.x + if compact { 76 } else { 24 };
                            let content_y = r.y + if compact { 68 } else { 140 };
                            let content_width =
                                r.width.saturating_sub(if compact { 128 } else { 48 });
                            let message = if matches!(view.status, Status::Failed(_)) {
                                Some(if compact {
                                    match view.status {
                                        Status::Failed(UiError::Storage(_)) => UI.storage_error(),
                                        Status::Failed(UiError::NoFreeObject) => UI.no_space(),
                                        _ => UI.failed(),
                                    }
                                } else {
                                    status_label(view.status)
                                })
                            } else if view.list_loaded && view.objects.is_empty() {
                                Some(if !view.workspace.query().is_empty() {
                                    if compact {
                                        UI.fs_no_matches()
                                    } else {
                                        UI.no_matching_documents()
                                    }
                                } else if compact {
                                    UI.empty_short()
                                } else {
                                    UI.empty_files()
                                })
                            } else if !view.list_loaded {
                                Some(if compact {
                                    UI.open_app()
                                } else {
                                    UI.open_files()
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
                                let name = readable(first.name.get(..first.name_length));
                                if compact {
                                    self.label(
                                        content_x,
                                        content_y,
                                        UI.document_ready(),
                                        shell_muted,
                                    );
                                } else {
                                    self.wrapped(content_x, content_y, name, content_width, ink);
                                }
                            }
                        }
                        if desktop.focus() == target {
                            self.focus(r);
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
                                UI.search_prompt()
                            } else {
                                desktop.query()
                            },
                            ink,
                        );
                        if desktop.focus() == target {
                            self.focus(r);
                        }
                    }
                }
                if desktop.page() == Page::Search && !desktop.matches_material() {
                    let panel_width = w.saturating_sub(48).min(620);
                    self.label(
                        (w - panel_width) / 2 + 24,
                        if compact { 120 } else { 228 },
                        UI.no_app_found(),
                        shell_muted,
                    );
                }
                let bar = crate::desktop::dock(w, h);
                // A floating capsule of dark glass, lit from above by a rim line.
                self.glass(bar, glass, 214, 28);
                self.stroke(bar, glass_edge, 28);
                self.rim(bar, 28);
                let controls = desktop.controls(viewport);
                for (target, r, _) in controls.into_iter().flatten().take(4) {
                    let focused = desktop.focus() == target;
                    match target {
                        Target::Start => self.horizon_mark(r, focused),
                        Target::Search => {
                            self.glass(r, LIGHT, if focused { 26 } else { 0 }, 22);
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
                                LIGHT,
                                40,
                                0,
                            );
                        }
                        Target::Pinned => {
                            self.glass(r, LIGHT, if focused { 26 } else { 0 }, 22);
                            self.orb(r.x + 8, r.y + 8, 28, TILE);
                            self.orb(r.x + 11, r.y + 9, 22, TILE_LIGHT);
                            self.icon(
                                Rect {
                                    x: r.x + 13,
                                    y: r.y + 12,
                                    width: 18,
                                    height: 20,
                                },
                                Icon::Folder,
                                ON_TILE,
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
                            self.glass(r, LIGHT, if focused { 26 } else { 0 }, 22);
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
                        self.focus(r);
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
        self.focus_outline(
            r,
            d::NAVIGATION_FOCUS_WIDTH,
            d::NAVIGATION_FOCUS_WIDTH,
            d::CONTROL_RADIUS,
        );
    }
    fn control_focus(&mut self, r: Rect, radius: u32) {
        self.focus_outline(r, d::FOCUS_OFFSET, d::FOCUS_WIDTH, radius);
    }
    fn focus_outline(&mut self, r: Rect, outset: u32, width: u32, radius: u32) {
        let color = self.colors.palette.accent;
        let r = r.physical(self.scale);
        let factor = self.scale.factor();
        // Keep the true origin. Canvas clips the stroke to the tile.
        let pad = outset * factor;
        self.canvas().stroke_rounded_rect(
            GraphicRect::new(
                (r.x as i32).saturating_sub(pad as i32),
                (r.y as i32).saturating_sub(pad as i32),
                r.width.saturating_add(2 * pad),
                r.height.saturating_add(2 * pad),
            ),
            (radius + outset) * factor,
            width * factor,
            color,
        );
    }
}

#[cfg(not(target_os = "none"))]
impl Paint<'_> {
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
        self.glass(line(r.x + inset, r.width - 2 * inset), LIGHT, 46, 0);
        self.glass(line(r.x + r.width / 4, r.width / 2), RIM, 70, 0);
    }
    /// The Baryon OS mark: an eclipse of light rising over a dark horizon.
    fn horizon_mark(&mut self, r: Rect, focused: bool) {
        if self.high_contrast {
            let p = self.colors.palette;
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
        self.glass(r, LIGHT, if focused { 26 } else { 0 }, 22);
        let (cx, cy) = (r.x + r.width / 2, r.y + r.height / 2);
        self.orb(cx - 15, cy - 15, 30, HALO);
        self.orb(cx - 13, cy - 13, 26, TILE_LIGHT);
        self.orb(cx - 9, cy - 5, 18, SHADE);
        self.orb(cx + 6, cy - 12, 4, INK);
    }
    fn shell_button(&mut self, r: Rect, focused: bool) {
        let fill = if self.high_contrast {
            if focused {
                self.colors.palette.accent_soft
            } else {
                self.colors.palette.background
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
                self.colors.palette.border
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
}

impl Paint<'_> {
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
    #[inline(never)]
    fn named_button(
        &mut self,
        r: Rect,
        key: Key,
        focused: bool,
        enabled: bool,
        style: ButtonStyle,
    ) {
        self.button(r, UI.text(key), focused, enabled, style);
    }
    fn button(&mut self, r: Rect, label: &str, focused: bool, enabled: bool, style: ButtonStyle) {
        self.shaped(r, label, focused, enabled, style, d::CONTROL_RADIUS);
    }
    #[inline(never)]
    fn dialog_button(
        &mut self,
        r: Rect,
        key: Key,
        focused: bool,
        enabled: bool,
        style: ButtonStyle,
    ) {
        self.shaped(
            r,
            UI.text(key),
            focused,
            enabled,
            style,
            d::DIALOG_BUTTON_RADIUS,
        );
    }
    /// A `button` with the corner of its board component (`.btn.lg`, `.row`).
    fn shaped(
        &mut self,
        r: Rect,
        label: &str,
        focused: bool,
        enabled: bool,
        style: ButtonStyle,
        radius: u32,
    ) {
        let p = self.colors.palette;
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
        let hovered = enabled && self.hovered(r);
        let create = matches!(style, ButtonStyle::Create);
        let foreground = if create && enabled {
            self.key_face(r, radius, hovered);
            self.colors.key_ink
        } else {
            let (background, border, ink) = match style {
                _ if !enabled && self.high_contrast => (p.surface, p.muted, p.muted),
                _ if !enabled => (self.divider(), self.divider(), p.muted),
                ButtonStyle::Primary => (
                    p.accent,
                    if hovered && !self.high_contrast {
                        p.text
                    } else {
                        p.accent
                    },
                    p.surface,
                ),
                ButtonStyle::Danger => (p.surface, self.colors.danger, self.colors.danger),
                _ => (
                    if hovered { p.accent_soft } else { p.surface },
                    if self.high_contrast && hovered {
                        p.accent_soft
                    } else {
                        p.border
                    },
                    self.selected(hovered, p.text),
                ),
            };
            self.outlined(r, background, border, radius);
            if self.high_contrast && !enabled {
                // A dashed boundary distinguishes unavailable controls without color.
                self.dashed_edges(r, radius, background);
            }
            ink
        };
        if focused {
            match style {
                ButtonStyle::MenuItem => self.focus(r),
                _ => self.control_focus(r, radius),
            }
        }
        let width = self
            .measure(label, Size::Body, Weight::Semibold)
            .min(r.width.saturating_sub(16));
        let mut x = r.x + r.width.saturating_sub(width) / 2;
        if create && width + 38 <= r.width {
            x += 11;
            self.icon(
                Rect {
                    x: x - 22,
                    y: r.y + (r.height - 16) / 2,
                    width: 16,
                    height: 16,
                },
                Icon::Add,
                foreground,
                1,
            );
        }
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
    fn dashed_edges(&mut self, r: Rect, radius: u32, color: u32) {
        for vertical in [false, true] {
            let (start, length, near, span) = if vertical {
                (r.y, r.height, r.x, r.width)
            } else {
                (r.x, r.width, r.y, r.height)
            };
            for at in (start + radius..start + length - radius).step_by(8) {
                for edge in [near, near + span - 1] {
                    let dash = if vertical {
                        Rect {
                            x: edge,
                            y: at,
                            width: 1,
                            height: 4,
                        }
                    } else {
                        Rect {
                            x: at,
                            y: edge,
                            width: 4,
                            height: 1,
                        }
                    };
                    self.fill(dash, color);
                }
            }
        }
    }
    fn key_face(&mut self, r: Rect, radius: u32, hovered: bool) {
        use nieuw_os_graphics::{blend, rounded_coverage};
        let scale = self.scale.factor();
        let bounds = r.physical(self.scale);
        let key = GraphicRect::new(
            bounds.x as i32,
            bounds.y as i32,
            bounds.width,
            bounds.height,
        );
        let tile = self.rect;
        let edge = self.colors.palette.text;
        let FileColors {
            key_base,
            key_light,
            reflex,
            ..
        } = self.colors;
        let mut canvas = self.canvas();
        // The 177° key gradient projects along (1, 19) in control-local pixels.
        let span = (bounds.width - 1) + 19 * (bounds.height - 1);
        for y in bounds.y.max(tile.y)..(bounds.y + bounds.height).min(tile.y + tile.height) {
            let dy = y - bounds.y;
            for x in bounds.x.max(tile.x)..(bounds.x + bounds.width).min(tile.x + tile.width) {
                let t = 255 * (x - bounds.x + 19 * dy) / span;
                let mut color = blend(key_base, key_light, t as u8);
                if dy < scale {
                    color = blend(reflex, color, (reflex >> 24) as u8);
                }
                canvas.blend_pixel(
                    x as i32,
                    y as i32,
                    color,
                    rounded_coverage(key, radius * scale, x as i32, y as i32),
                );
            }
        }
        if hovered {
            canvas.stroke_rounded_rect(key, radius * scale, scale, edge);
        }
    }
    fn back_button(&mut self, r: Rect, focused: bool) {
        let p = self.colors.palette;
        if self.hovered(r) {
            self.rounded(r, p.accent_soft, 6);
        }
        self.icon(
            Rect {
                x: r.x + 4,
                y: r.y + 12 + (r.height - d::BUTTON_HEIGHT) / 4,
                width: 20,
                height: 20,
            },
            Icon::ChevronLeft,
            self.control_text(r, true),
            1,
        );
        if r.width >= 100 {
            self.elided(
                r.x + 30,
                r.y + 10 - (r.height - d::BUTTON_HEIGHT) / 4,
                UI.editor_back(),
                r.width - 30,
                (Size::Body, Weight::Semibold),
                self.control_text(r, true),
            );
        }
        if focused {
            self.control_focus(r, d::CONTROL_RADIUS);
        }
    }
    // Share one copy across both lists within the native 176 KiB code budget.
    #[inline(never)]
    fn page_arrows(
        &mut self,
        layout: &Layout,
        focus: Focus,
        top: usize,
        rows: usize,
        count: usize,
    ) {
        self.arrow(
            layout.list_previous,
            true,
            matches!(focus, Focus::Previous),
            top > 0,
        );
        self.arrow(
            layout.list_next,
            false,
            matches!(focus, Focus::Next),
            top + rows < count,
        );
    }
    fn arrow(&mut self, r: Rect, previous: bool, focused: bool, enabled: bool) {
        self.button(r, "", focused, enabled, ButtonStyle::Secondary);
        for row in 0..13u32 {
            let delta = row.abs_diff(6);
            let x = if previous {
                r.x + r.width / 2 - 3 + delta
            } else {
                r.x + r.width / 2 + 3 - delta
            };
            self.fill(
                Rect {
                    x,
                    y: r.y + r.height / 2 - 6 + row,
                    width: 2,
                    height: 2,
                },
                self.control_text(r, enabled),
            );
        }
    }
    fn proportional_character(&mut self, font: Font, x: u32, y: u32, character: char, color: u32) {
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
        Font::new(size, weight, self.scale == Scale::Percent200).percent(self.percent)
    }
    fn measure(&self, label: &str, size: Size, weight: Weight) -> u32 {
        self.font(size, weight)
            .measure(label)
            .div_ceil(self.scale.factor())
    }
    fn ui_text(&mut self, x: u32, y: u32, label: &str, size: Size, weight: Weight, color: u32) {
        self.text_in(x, y, label, self.font(size, weight), color);
    }
    #[inline(never)]
    fn text_in(&mut self, x: u32, y: u32, label: &str, font: Font, color: u32) {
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
    fn icon(&mut self, r: Rect, icon: Icon, color: u32, _stroke: u32) {
        let r = r.physical(self.scale);
        if !r.intersects(self.rect) {
            return;
        }
        let bounds = GraphicRect::new(r.x as i32, r.y as i32, r.width, r.height);
        self.canvas().symbol(bounds, icon.symbol(), color);
    }
    fn wrapped(&mut self, x: u32, y: u32, label: &str, width: u32, color: u32) {
        self.wrapped_in(BODY, d::LINE_HEIGHT, (x, y), label, width, color);
    }
    /// All of `label` in `font`, one line for each `pitch`.
    fn wrapped_in(
        &mut self,
        font: (Size, Weight),
        pitch: u32,
        (x, mut y): (u32, u32),
        label: &str,
        width: u32,
        color: u32,
    ) {
        let mut rest = label;
        while !rest.is_empty() {
            if y * self.scale.factor() >= self.rect.y + self.rect.height {
                return;
            }
            let (line, after) = split_line(rest, width, self.scale, font);
            self.ui_text(x, y, line.trim_end(), font.0, font.1, color);
            rest = after;
            y = y.saturating_add(pitch);
        }
    }
    fn title_color(&mut self, x: u32, y: u32, title: &str, color: u32) {
        self.ui_text(x, y, title, Size::Title, Weight::Semibold, color);
    }
}

/// A stored name as text.
#[inline(never)]
pub(crate) fn readable(name: Option<&[u8]>) -> &str {
    name.and_then(|name| core::str::from_utf8(name).ok())
        .unwrap_or(UI.fs_unreadable_name())
}
/// Name of the text that `Screen::Kept` asks about, and what became of its file.
#[inline(never)]
fn kept_text<'a>(view: &View<'a>) -> Option<(&'a str, &'static str)> {
    let kept = view.kept.filter(|_| view.screen == Screen::Kept)?;
    Some((
        view.workspace.form(),
        if kept.missing {
            UI.kept_missing()
        } else if kept.changed {
            UI.kept_changed()
        } else {
            UI.kept_why()
        },
    ))
}
fn workspace_heading<'a>(view: &View<'a>) -> Option<(&'a str, &'static str)> {
    let ui: &'static Labels = &UI;
    Some(match view.screen {
        Screen::Rename => (rename_heading(view), ui.editor_rename_help()),
        Screen::Organize => (ui.save_project(), ui.pick_project()),
        Screen::History => (
            if view.workspace.history_heading.len == 0
                || !view.can_inspect
                || (view.proposed.is_none() && !view.showing_current())
                || view.workspace.compared_names().0.as_bytes() != view.title
            {
                ui.editor_versions()
            } else {
                view.workspace.history_heading.as_str()
            },
            if view.can_restore() {
                ui.editor_restore_help()
            } else {
                ui.editor_read_only()
            },
        ),
        Screen::Conflict => (ui.conflict_title(), ui.conflict_help()),
        Screen::Filter => (ui.projects(), ui.browse()),
        Screen::Deleted => (
            ui.fs_recent(),
            if view.editable {
                ui.fs_deleted_help()
            } else {
                ui.fs_readonly_device()
            },
        ),
        Screen::ConfirmPurge => (ui.fs_purge_title(), view.workspace.purge_target().1),
        _ => return None,
    })
}

fn rename_heading(view: &View<'_>) -> &'static str {
    if view.workspace.name_replay.is_some() {
        UI.editor_name_taken()
    } else {
        UI.editor_rename_title()
    }
}

pub(crate) fn is_workspace(screen: Screen) -> bool {
    matches!(
        screen,
        Screen::Rename
            | Screen::Organize
            | Screen::History
            | Screen::Filter
            | Screen::Deleted
            | Screen::ConfirmPurge
            | Screen::Conflict
    )
}
/// Height of one line in `Size::Small`.
const SMALL_PITCH: u32 = 18;
const SMALL: (Size, Weight) = (Size::Small, Weight::Regular);
const BODY: (Size, Weight) = (Size::Body, Weight::Regular);
/// Line count of `Paint::wrapped` for a body-text label.
fn wrapped_lines(label: &str, width: u32, scale: Scale) -> u32 {
    lines_in(BODY, label, width, scale)
}
fn lines_in(font: (Size, Weight), label: &str, width: u32, scale: Scale) -> u32 {
    let (mut rest, mut lines) = (label, 0);
    while !rest.is_empty() {
        rest = split_line(rest, width, scale, font).1;
        lines += 1;
    }
    lines
}
/// The first visual line of non-empty text, and the text after it.
#[inline(never)]
fn split_line(text: &str, width: u32, scale: Scale, font: (Size, Weight)) -> (&str, &str) {
    split_font(
        text,
        width,
        scale,
        Font::new(font.0, font.1, scale == Scale::Percent200),
    )
}
fn split_font(text: &str, width: u32, scale: Scale, font: Font) -> (&str, &str) {
    // Keep fractional advances across the line, as Font::measure does.
    let limit = u64::from(width) * u64::from(scale.factor()) * 64;
    let mut advance = 0u64;
    let mut take = text.len();
    let mut space = None;
    for (index, ch) in text.char_indices() {
        if ch == '\n' {
            take = index;
            break;
        }
        if ch.is_whitespace() && index != 0 {
            space = Some(index);
        }
        advance += u64::from(font.advance_64(ch));
        if advance > limit {
            take = space.unwrap_or(if index == 0 { ch.len_utf8() } else { index });
            break;
        }
    }
    let (line, rest) = text.split_at(take);
    (line, rest.trim_start_matches(char::is_whitespace))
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

#[test]
fn wrapping_matches_measured_prefixes_at_scalar_boundaries() {
    for scale in [Scale::Percent100, Scale::Percent200] {
        let font = Font::new(BODY.0, BODY.1, scale == Scale::Percent200);
        let width = |s| font.measure(s).div_ceil(scale.factor());
        for text in ["i界", "é🪐", "Aéλ€🪐", "Wiii…"] {
            for available in 0..=width(text) {
                let end = text
                    .char_indices()
                    .map(|(i, ch)| i + ch.len_utf8())
                    .take_while(|&i| width(&text[..i]) <= available)
                    .last()
                    .unwrap_or(text.chars().next().unwrap().len_utf8());
                assert_eq!(split_line(text, available, scale, BODY), text.split_at(end));
            }
        }
        assert_eq!(
            split_line("one two", width("one t"), scale, BODY),
            ("one", "two")
        );
        assert_eq!(split_line("a\n  b", 800, scale, BODY), ("a", "b"));
    }
}

#[test]
fn clipped_focus_matches_an_interior_crop() {
    for scale in [Scale::Percent100, Scale::Percent200] {
        let tile = |shift: u32| {
            let mut pixels = [0; crate::TILE_PIXELS];
            let mut paint = Paint {
                percent: 100,
                colors: FileColors::new(false, false, false),
                high_contrast: false,
                rect: Rect {
                    x: (shift + 24) * scale.factor(),
                    y: (shift + 23) * scale.factor(),
                    width: 32,
                    height: 8,
                },
                pixels: &mut pixels,
                scale,
                cursor: None,
            };
            paint.control_focus(
                Rect {
                    x: shift,
                    y: shift + 1,
                    width: 38,
                    height: 25,
                },
                d::CONTROL_RADIUS,
            );
            pixels
        };
        let interior = tile(8);
        assert!(interior.iter().any(|&pixel| pixel != 0));
        assert_eq!(tile(0), interior, "{scale:?}");
    }
}
#[cfg(test)]
mod tests {
    use super::{lines_in, Label, Layout, Scale, Screen, Viewport, SMALL, SMALL_PITCH};
    extern crate std;
    use std::{format, string::String, vec::Vec};

    #[test]
    fn revision_button_keeps_all_digits() {
        let mut label = super::RevisionLabel::new();
        assert_eq!(
            label.revision(u64::MAX).as_str(),
            format!("{} {}", super::UI.editor_revision(), u64::MAX)
        );
    }

    #[test]
    fn space_readout_fits_one_compact_line() {
        for (used, left, quota) in [
            (128, 32, true),
            (9996, 8888, false),
            (8888 * 1024 + 4, 8888 * 1024 + 4, false),
            (2222222224, 2222222224, false),
        ] {
            let mut label = Label::new();
            label.usage(used * 1024, left * 1024, quota);
            for scale in [Scale::Percent100, Scale::Percent200] {
                assert_eq!(
                    super::wrapped_lines(label.as_str(), 320 - 2 * super::d::PAD, scale),
                    1,
                    "{}",
                    label.as_str()
                );
            }
        }
        let mut label = Label::new();
        label.usage(4 << 10, (10_000 << 20) + 4096, false);
        assert!(label.as_str().ends_with(" ~9 GiB"));
        assert!(label.as_str().contains(" 4 KiB"));
    }

    /// One text of a file in `ui/locales`, or `None` when that language does not have it.
    fn translated(file: &str, key: &str) -> Option<String> {
        let entry = file.split_once(&format!("\"{key}\""))?.1;
        // A file in another form must fail the test and not drop out of it.
        let text = entry.split_once("\"text\": \"").unwrap().1;
        Some(text.split_once("\",\n").unwrap().0.replace("\\\"", "\""))
    }
    #[test]
    fn the_warning_that_text_is_lost_fits_in_every_language() {
        let locales = concat!(env!("CARGO_MANIFEST_DIR"), "/../locales");
        let files: Vec<_> = std::fs::read_dir(locales)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|end| end == "json"))
            .collect();
        assert!(files.len() >= 24);
        for language in ["en", "nl"] {
            let file = std::fs::read_to_string(format!("{locales}/{language}.json")).unwrap();
            assert!(translated(&file, "conflict_compact").is_some());
            assert!(translated(&file, "conflict_help").is_some());
        }
        for scale in [Scale::Percent100, Scale::Percent200] {
            // The smallest screen, and the smallest that shows the whole sentence.
            for (height, key, top) in [(240, "conflict_compact", 2), (360, "conflict_help", 46)] {
                let f = scale.factor();
                let viewport = Viewport::new(320 * f, height * f, scale, 1).unwrap();
                let l = Layout::for_screen(viewport, Screen::Conflict);
                let panel = l.workspace_panel;
                let width = if height < 360 {
                    l.list_previous.x - panel.x - 24
                } else {
                    panel.width - 32
                };
                let room = l.history_slot(1).y - panel.y - top;
                let long = [
                    "'Bestand gebruiken' wist je tekst",
                    "Η επιλογή «Από αρχείο» απορρίπτει οριστικά το μη αποθηκευμένο κείμενό σας.",
                ][usize::from(height >= 360)];
                let texts = files
                    .iter()
                    .filter_map(|path| translated(&std::fs::read_to_string(path).unwrap(), key));
                for text in texts.chain([long.into()]) {
                    let lines = lines_in(SMALL, &text, width, scale);
                    assert!(lines * SMALL_PITCH <= room, "{lines} lines: {text}");
                }
            }
        }
    }

    #[test]
    fn a_label_holds_whole_pieces_and_every_number() {
        for (value, text) in [(0, "0"), (10, "10"), (u64::MAX, "18446744073709551615")] {
            assert_eq!(Label::new().number(value).as_str(), text);
        }
        let exact = [b'x'; 112];
        let exact = core::str::from_utf8(&exact).unwrap();
        assert_eq!(Label::new().text(exact).as_str(), exact);
        // A piece without room ends the label; nothing is cut in half.
        let mut label = Label::new();
        label.text("a").text(exact).text("b");
        assert_eq!(label.as_str(), "a");
    }
}
