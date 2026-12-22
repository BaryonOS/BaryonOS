//! Scalar private-RAM tiles. No framebuffer mapping, device I/O or syscall.
use crate::{
    compare::{Kind, Line, Span, LINES},
    controller::{DocumentTool, Error as UiError, Focus, Screen, Status, View},
    design as d, text, Rect, Scale, Viewport, TILE_HEIGHT, TILE_WIDTH,
};
use nieuw_os_graphics::text::labels::UI;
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

#[cfg(any(not(target_os = "none"), feature = "session-preview"))]
use preview_colors::*;
#[cfg(any(not(target_os = "none"), feature = "session-preview"))]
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
    detail_x: Option<u32>,
    scale: Scale,
}
#[derive(Clone, Copy)]
pub(crate) struct FileAction {
    pub focus: Focus,
    pub bounds: Rect,
    pub after: usize,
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
        let short = height < 360;
        let form_y = panel.y + if short { 44 } else { 100 };
        let footer_y = panel.y + panel.height - d::ROW_PITCH;
        let half = panel.width / 2 - d::PANEL_INSET - d::BUTTON_GAP / 2;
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
            form_input: Rect {
                x: panel.x + d::PANEL_INSET,
                y: form_y,
                width: panel.width - 2 * d::PANEL_INSET,
                height: d::FIELD_HEIGHT,
            },
            form_confirm: Rect {
                x: panel.x + d::PANEL_INSET + half + d::BUTTON_GAP,
                y: footer_y,
                width: half,
                height: d::DIALOG_BUTTON_HEIGHT,
            },
            form_cancel: Rect {
                x: panel.x + d::PANEL_INSET,
                y: footer_y,
                width: half,
                height: d::DIALOG_BUTTON_HEIGHT,
            },
            form_restore: Rect::default(),
            preview: Rect {
                x: panel.x + d::PANEL_INSET,
                y: panel.y + 164,
                width: panel.width - 2 * d::PANEL_INSET,
                height: panel.height.saturating_sub(232),
            },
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
            scale: viewport.scale(),
        };
        // Horizon .filesDesk divides the area inside the gutters 1.2:1.
        // On short and narrow surfaces keep a single scrollable column.
        if width > 720 && !compact {
            let inset = width * files::INSET_PERCENT / 100;
            let column = (width - 3 * inset) * 6 / 11;
            let right = inset + column;
            let gap = files::NAV_GAP;
            let size = files::TARGET;
            let top = files::TOP;
            layout.detail_x = Some(right + inset);
            layout.content_left = inset + files::LIST_PAD;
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
            let header = top + size + files::SECTION_GAP;
            let field_x = right + inset;
            layout.filter = Rect {
                x: width - inset - 116,
                y: header,
                width: 116,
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
            layout.list_top = header + size + files::TOP + files::LIST_PAD;
        }
        layout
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
            if viewport.logical_height() < 360 {
                // The title moves to the top row (`editor_title`), so the editor
                // starts under the Rename row and keeps one full text line.
                let bottom = layout.editor.y + layout.editor.height;
                layout.editor.y = layout.rename.y + layout.rename.height + 8;
                layout.editor.height = bottom
                    .saturating_sub(layout.editor.y)
                    .max(32 + d::LINE_HEIGHT);
            } else {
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
        if screen == Screen::Deleted {
            // Two-row footer: the selection's actions, then Terug at full width.
            layout.form_restore = Rect {
                y: layout.form_cancel.y - d::ROW_PITCH,
                ..layout.form_cancel
            };
            layout.form_confirm.y -= d::ROW_PITCH;
            layout.form_cancel.width = panel.width - 2 * d::PANEL_INSET;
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
    /// Whether both texts are stacked instead of side by side, the visual lines
    /// of text and the width of one text.
    pub fn comparison(&self) -> (bool, usize, u32) {
        let lines = (self.preview.height.saturating_sub(8) / d::LINE_HEIGHT).max(1) as usize;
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
    pub fn text_font(&self) -> Font {
        Font::new(Size::Body, Weight::Regular, self.scale == Scale::Percent200)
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
    /// The document title on the editor screens: origin, usable width and
    /// line height, in logical pixels.
    pub fn editor_title(&self) -> Rect {
        let compact = self.height < 360;
        let size = if compact { Size::Body } else { Size::Title };
        let line = Font::new(size, Weight::Semibold, self.scale == Scale::Percent200).height()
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
    pub fn text_top(&self) -> u32 {
        self.editor.y + 16
    }
    pub fn rows(&self) -> usize {
        ((self.editor.height.saturating_sub(32)) / d::LINE_HEIGHT).max(1) as usize
    }
    fn row_metrics(&self) -> (u32, u32) {
        if self.detail_x.is_some() {
            (files::ROW_HEIGHT, files::LIST_GAP)
        } else {
            (64, 8)
        }
    }
    pub fn list_rows(&self) -> usize {
        let (height, gap) = self.row_metrics();
        ((self.list_bottom.saturating_sub(self.list_top) + gap) / (height + gap)).max(1) as usize
    }
    pub(crate) fn detail_index(&self, focus: Focus, scroll: usize) -> Option<usize> {
        self.detail_x?;
        let index = match focus {
            Focus::Object(i) | Focus::FileVersions(i) | Focus::FileOpen(i) => i,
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
    /// Both actions belong to the same visible snapshot as the detail value.
    /// Each reads after the last visible row overlapping its vertical band.
    pub(crate) fn file_actions(&self, view: View<'_>) -> Option<[FileAction; 2]> {
        if view.screen != Screen::Material
            || !view.list_loaded
            || view.workspace.detail_needs_refresh
        {
            return None;
        }
        let index = self.detail_index(view.focus, view.list_scroll)?;
        let row = view.objects.get(index)?;
        let (object, revision, _) = view.workspace.file_detail.as_ref()?;
        if *object != row.object || *revision != row.revision || matches!(*revision, 0 | u64::MAX) {
            return None;
        }
        let label = Font::new(
            Size::Small,
            Weight::Regular,
            self.scale == Scale::Percent200,
        )
        .measure(UI.fs_view_versions)
        .div_ceil(self.scale.factor());
        let versions = Rect {
            x: self.detail_left(self.detail_x?),
            y: self.object(1).y + files::DETAIL_PAD,
            width: 130.max(43 + label),
            height: files::TARGET,
        };
        let last = (view.list_scroll + self.list_rows()).min(view.objects.len()) - 1;
        Some([
            FileAction {
                focus: Focus::FileVersions(index),
                bounds: versions,
                after: (view.list_scroll + 1).min(last),
            },
            FileAction {
                focus: Focus::FileOpen(index),
                bounds: Rect {
                    y: versions.y + versions.height + files::DETAIL_PAD,
                    width: 118,
                    ..versions
                },
                after: (view.list_scroll + 2).min(last),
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
    view: View<'a>,
    layout: Layout,
    file_actions: Option<[FileAction; 2]>,
    rows: [Option<(usize, usize)>; MAX_TEXT_ROWS],
    caret: text::VisualPosition,
}
impl<'a> Frame<'a> {
    fn empty_library_copy(&self, available: u32) -> (&'static str, &'static str) {
        if !self.view.workspace.query().is_empty() {
            (
                UI.fs_no_matches,
                if available >= 360 {
                    UI.fs_change_query
                } else {
                    UI.fs_change_query_short
                },
            )
        } else {
            (
                UI.empty,
                if available >= 360 {
                    UI.create_first
                } else {
                    UI.fs_create_short
                },
            )
        }
    }

    /// Workspace panels use a single small line. Other screens are bottom-anchored on `Layout::status`. A label that
    /// wraps beyond that rect grows upward only on screens whose content
    /// provably ends above it (UX-SR11); other screens keep the layout rect,
    /// so one-line statuses paint exactly as before.
    pub fn status_area(&self) -> Rect {
        if is_workspace(self.view.screen) {
            let viewport = self.view.viewport;
            let scale = viewport.scale();
            let font = Font::new(Size::Small, Weight::Regular, scale == Scale::Percent200);
            return Rect {
                x: 24,
                y: viewport.logical_height() - 40,
                width: viewport.logical_width() - 48,
                height: font.height().div_ceil(scale.factor()),
            };
        }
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
            view,
            layout,
            file_actions: layout.file_actions(view),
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
        // All Files views share Light, including the compact list, history
        // and editor. The optional VM desktop keeps its own presentation.
        let light = self.view.workspace.light;
        let files = self.layout.detail_x.is_some()
            && matches!(self.view.screen, Screen::Material | Screen::Filter);
        #[cfg(any(not(target_os = "none"), feature = "session-preview"))]
        let overlay = self.view.desktop.filter(|desktop| desktop.overlay());
        #[cfg(any(not(target_os = "none"), feature = "session-preview"))]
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
        #[cfg(any(not(target_os = "none"), feature = "session-preview"))]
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
                    paint.file_details(self.view, layout, divider);
                    for action in self.file_actions.iter().flatten() {
                        paint.file_action(action, self.view.focus == action.focus);
                    }
                }
                let (heading, _) = self.view.workspace.list_heading();
                if viewport.logical_height() < 360 {
                    paint.medium(layout.content_left, 12, heading, p.text);
                } else {
                    paint.title(layout.content_left, layout.title_y, heading);
                }
                if self.view.list_scroll > 0 || self.view.objects.len() > layout.list_rows() {
                    paint.page_arrows(
                        layout,
                        self.view.focus,
                        self.view.list_scroll,
                        layout.list_rows(),
                        self.view.objects.len(),
                    );
                }
                paint.button(
                    layout.new,
                    if viewport.logical_width() < 560 {
                        UI.new
                    } else {
                        UI.new_document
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
                    paint.button(
                        layout.refresh,
                        UI.fs_refresh,
                        matches!(self.view.focus, Focus::Refresh),
                        true,
                        ButtonStyle::Secondary,
                    );
                }
                let search_hint = UI.search_files;
                let search_hint = if paint.measure(search_hint, Size::Body, Weight::Regular)
                    <= layout.search.width.saturating_sub(24)
                {
                    search_hint
                } else {
                    UI.search_compact
                };
                paint.field(
                    layout.search,
                    self.view.workspace.query(),
                    search_hint,
                    matches!(self.view.focus, Focus::Search),
                    false,
                );
                paint.button(
                    layout.filter,
                    UI.projects,
                    matches!(self.view.focus, Focus::Filter),
                    true,
                    ButtonStyle::Secondary,
                );
                paint.button(
                    layout.recently_deleted,
                    if layout.recently_deleted.width >= 168 {
                        UI.fs_recent
                    } else {
                        UI.fs_recent_short
                    },
                    matches!(self.view.focus, Focus::RecentlyDeleted),
                    true,
                    ButtonStyle::Secondary,
                );
                if !self.view.list_loaded {
                    paint.wrapped(
                        layout.content_left,
                        layout.list_top,
                        if matches!(self.view.status, Status::Failed(_)) {
                            UI.load_failed
                        } else {
                            UI.loading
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
                    let (title, body) = self.empty_library_copy(available);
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
                    let body_width = available.saturating_sub(52);
                    let body_height =
                        wrapped_lines(body, body_width, viewport.scale()) * d::LINE_HEIGHT;
                    if layout.beside_recently_deleted(top + 32, body_height) {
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
                            body_width,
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
                        let focused = matches!(self.view.focus, Focus::Object(at) if at == index);
                        let hovered = paint.cursor.is_some_and(|(x, y)| row.contains(x, y));
                        let selected = focused
                            || hovered
                            || matches!(self.view.focus, Focus::FileVersions(at) if at == index)
                            || matches!(self.view.focus, Focus::FileOpen(at) if at == index);
                        if layout.detail_x.is_some() && !self.view.high_contrast {
                            if selected
                                || (index == self.view.list_scroll
                                    && !matches!(
                                        self.view.focus,
                                        Focus::Object(_)
                                            | Focus::FileVersions(_)
                                            | Focus::FileOpen(_)
                                    ))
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
                            .unwrap_or(UI.fs_unreadable_name);
                        paint.file_name(
                            row.x + 56,
                            row.y + 6,
                            name,
                            row.width.saturating_sub(96),
                            (Size::Body, Weight::Regular),
                            paint.selected(selected, p.text),
                        );
                        if paint.measure(name, Size::Body, Weight::Regular)
                            <= row.width.saturating_sub(96)
                        {
                            paint.small(
                                row.x + 56,
                                row.y + 36,
                                UI.fs_item,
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
            | Screen::History
            | Screen::Conflict => {
                paint.back_button(layout.back, matches!(self.view.focus, Focus::Back));
                paint.button(
                    layout.tool,
                    if layout.tool.width < 156 {
                        match self.view.tool {
                            DocumentTool::Write => UI.editor_read,
                            DocumentTool::Read => UI.editor_write,
                        }
                    } else {
                        tool_action(self.view.tool)
                    },
                    matches!(self.view.focus, Focus::Tool),
                    !self.view.saving && self.view.screen == Screen::Editor,
                    ButtonStyle::Secondary,
                );
                let label = if self.view.saving {
                    UI.editor_cancel
                } else {
                    self.view.save_label()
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
                    self.view.save_works() || self.view.saving,
                    if self.view.saving {
                        ButtonStyle::Secondary
                    } else {
                        ButtonStyle::Primary
                    },
                );
                if viewport.logical_width() >= 700 {
                    paint.button(
                        layout.rename,
                        UI.editor_rename,
                        matches!(self.view.focus, Focus::Rename),
                        self.view.can_save && !self.view.saving,
                        ButtonStyle::Secondary,
                    );
                    paint.button(
                        layout.organize,
                        if self.view.protected {
                            UI.editor_export
                        } else {
                            UI.editor_organize
                        },
                        self.view.focus == Focus::Organize,
                        self.view.can_save && !self.view.saving,
                        ButtonStyle::Secondary,
                    );
                    paint.button(
                        layout.history,
                        UI.editor_history,
                        matches!(self.view.focus, Focus::History),
                        self.view.can_inspect && !self.view.saving,
                        ButtonStyle::Secondary,
                    );
                }
                let title = core::str::from_utf8(self.view.title).unwrap_or(UI.fs_unreadable_name);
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
                paint.button(
                    layout.context_menu,
                    "···",
                    matches!(self.view.focus, Focus::ContextMenu)
                        && self.view.document_menu.is_none(),
                    !self.view.saving && self.view.screen == Screen::Editor,
                    ButtonStyle::Secondary,
                );
                if viewport.logical_height() >= 360 {
                    let mut metadata = Label::new();
                    metadata
                        .text(UI.editor_on_device)
                        .text("  ·  ")
                        .text(if self.view.tool == DocumentTool::Read {
                            UI.editor_read_mode
                        } else if self.view.editable {
                            UI.editor_edit_mode
                        } else {
                            UI.editor_read_only
                        })
                        .text("  ·  ")
                        .text(UI.editor_revision)
                        .text(" ")
                        .number(self.view.revision);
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
                    if matches!(self.view.focus, Focus::Document)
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
                paint.colors.danger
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
            paint.workspace(self.view, layout, self.status_text(), self.status_area());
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
            paint.outlined(layout.modal, p.surface, p.border, d::DIALOG_RADIUS);
            paint.label(
                layout.modal.x + 16,
                layout.modal.y + 16,
                if self.view.app_close_requested {
                    UI.editor_close_app
                } else {
                    UI.editor_unsaved
                },
                p.text,
            );
            paint.wrapped(
                layout.modal.x + 16,
                layout.modal.y + 48,
                if self.view.app_close_requested {
                    UI.editor_save_or_discard
                } else {
                    UI.editor_save_or_return
                },
                layout.modal.width - 32,
                p.text,
            );
            paint.shaped(
                layout.modal_save,
                UI.editor_save,
                matches!(self.view.focus, Focus::SaveAndBack),
                self.view.can_save,
                ButtonStyle::Primary,
                d::DIALOG_BUTTON_RADIUS,
            );
            paint.shaped(
                layout.modal_cancel,
                UI.editor_cancel,
                matches!(self.view.focus, Focus::KeepEditing),
                true,
                ButtonStyle::Secondary,
                d::DIALOG_BUTTON_RADIUS,
            );
            paint.shaped(
                layout.modal_discard,
                UI.editor_discard,
                matches!(self.view.focus, Focus::Discard),
                true,
                ButtonStyle::Danger,
                d::DIALOG_BUTTON_RADIUS,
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
            paint.outlined(menu.bounds, p.surface, p.border, d::MENU_RADIUS);
            for index in 0..5 {
                paint.button(
                    menu.item(index),
                    menu_label(index, self.view.tool),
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
    fn visit_semantics(&self, visit: &mut dyn FnMut(SemanticNode<'a>)) {
        #[cfg(any(not(target_os = "none"), feature = "session-preview"))]
        if let Some(desktop) = self.view.desktop.filter(|desktop| desktop.overlay()) {
            visit(SemanticNode {
                id: SemanticId::Window,
                parent: None,
                role: Role::Window,
                label: UI.product,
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
        let mut out = Nodes {
            view: &self.view,
            visit,
        };
        // The first four are constant for most nodes, so the call takes one
        // reference to read-only data for them.
        macro_rules! push {
            ($id:expr, $parent:expr, $role:expr, $label:expr, $value:expr, $bounds:expr, $focus:expr, $enabled:expr $(,)?) => {
                out.push(
                    &NodeKind {
                        id: $id,
                        parent: $parent,
                        role: $role,
                        focus: $focus,
                    },
                    $label,
                    $value,
                    $bounds,
                    $enabled,
                )
            };
        }
        push!(
            SemanticId::Window,
            None,
            Role::Window,
            UI.files,
            None,
            self.view.viewport.bounds(),
            None,
            true,
        );
        if let Some(menu) = self
            .view
            .document_menu
            .filter(|_| self.view.screen == Screen::Editor && !self.view.saving)
        {
            push!(
                SemanticId::DocumentMenuDialog,
                Some(SemanticId::Window),
                Role::Dialog,
                UI.editor_actions,
                None,
                menu.bounds,
                None,
                true,
            );
            // Reading order; Verwijderen sits left of Annuleren on the last row.
            for (index, id) in [
                (0, SemanticId::SelectAll),
                (1, SemanticId::DocumentTool),
                (2, SemanticId::Save),
                (4, SemanticId::DeleteDocument),
                (3, SemanticId::CancelDocumentMenu),
            ] {
                push!(
                    id,
                    Some(SemanticId::DocumentMenuDialog),
                    Role::Button,
                    menu_label(index, self.view.tool),
                    None,
                    menu.item(index),
                    // The open menu has its own selection.
                    (menu.selected == index).then_some(self.view.focus),
                    self.view.menu_enabled(index),
                );
            }
            (out.visit)(SemanticNode {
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
        let l = &self.layout;
        match self.view.screen {
            Screen::Material => {
                push!(
                    SemanticId::Heading,
                    Some(SemanticId::Window),
                    Role::Heading,
                    self.view.workspace.list_heading().1,
                    None,
                    Rect {
                        x: l.content_left,
                        y: l.title_y,
                        width: if l.detail_x.is_some() {
                            l.new.x - l.content_left - files::NAV_GAP
                        } else {
                            200
                        },
                        height: 40,
                    },
                    None,
                    true,
                );
                // Pagination sits on the title row, so it is read first.
                if self.view.list_scroll > 0 || self.view.objects.len() > l.list_rows() {
                    push!(
                        SemanticId::PreviousPage,
                        Some(SemanticId::Window),
                        Role::Button,
                        UI.fs_previous,
                        None,
                        l.list_previous,
                        Some(Focus::Previous),
                        self.view.list_scroll > 0,
                    );
                    push!(
                        SemanticId::NextPage,
                        Some(SemanticId::Window),
                        Role::Button,
                        UI.fs_next,
                        None,
                        l.list_next,
                        Some(Focus::Next),
                        self.view.list_scroll + l.list_rows() < self.view.objects.len(),
                    );
                }
                push!(
                    SemanticId::NewDocument,
                    Some(SemanticId::Window),
                    Role::Button,
                    UI.new_document,
                    None,
                    l.new,
                    Some(Focus::New),
                    self.view.editable,
                );
                push!(
                    SemanticId::Refresh,
                    Some(SemanticId::Window),
                    Role::Button,
                    UI.fs_refresh,
                    None,
                    l.refresh,
                    Some(Focus::Refresh),
                    true,
                );
                push!(
                    SemanticId::LibrarySearch,
                    Some(SemanticId::Window),
                    Role::TextEditor,
                    UI.search_hint,
                    Some(self.view.workspace.query()),
                    l.search,
                    Some(Focus::Search),
                    true,
                );
                push!(
                    SemanticId::CollectionFilter,
                    Some(SemanticId::Window),
                    Role::Button,
                    UI.choose_project,
                    None,
                    l.filter,
                    Some(Focus::Filter),
                    true,
                );
                push!(
                    SemanticId::MaterialList,
                    Some(SemanticId::Window),
                    Role::List,
                    if self.view.list_loaded
                        && self.view.objects.is_empty()
                        && !self.view.workspace.query().is_empty()
                    {
                        UI.fs_no_matches
                    } else {
                        self.view.workspace.list_heading().1
                    },
                    None,
                    Rect {
                        x: l.content_left,
                        y: l.list_top,
                        width: l.object(0).width,
                        height: l.list_bottom.saturating_sub(l.list_top),
                    },
                    None,
                    true,
                );
                let detail = l.detail_index(self.view.focus, self.view.list_scroll);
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
                        .unwrap_or(UI.fs_unreadable_name);
                    push!(
                        SemanticId::Object(entry.object),
                        Some(SemanticId::MaterialList),
                        Role::ListItem,
                        label,
                        self.view.workspace.file_detail.as_ref().and_then(
                            |(object, revision, text)| {
                                (self.view.list_loaded
                                    && detail == Some(index)
                                    && *object == entry.object
                                    && *revision == entry.revision)
                                    .then(|| text.as_str())
                            },
                        ),
                        bounds,
                        Some(Focus::Object(index)),
                        true,
                    );
                    for action in self
                        .file_actions
                        .iter()
                        .flatten()
                        .filter(|a| a.after == index)
                    {
                        let (id, label) = if matches!(action.focus, Focus::FileOpen(_)) {
                            (SemanticId::OpenDocument, UI.open_action)
                        } else {
                            (SemanticId::History, UI.fs_view_versions)
                        };
                        push!(
                            id,
                            Some(SemanticId::Window),
                            Role::Button,
                            label,
                            None,
                            action.bounds,
                            Some(action.focus),
                            true,
                        );
                    }
                }
                push!(
                    SemanticId::RecentlyDeleted,
                    Some(SemanticId::Window),
                    Role::Button,
                    UI.fs_recent_hint,
                    None,
                    l.recently_deleted,
                    Some(Focus::RecentlyDeleted),
                    true,
                );
            }
            Screen::Editor => {
                // Reading order: Back, Tool, Save on the top row, then the
                // Rename/Organize/History row with the menu button, then text.
                push!(
                    SemanticId::Back,
                    Some(SemanticId::Window),
                    Role::Button,
                    UI.back_files,
                    None,
                    l.back,
                    Some(Focus::Back),
                    true,
                );
                push!(
                    SemanticId::DocumentTool,
                    Some(SemanticId::Window),
                    Role::Button,
                    tool_action(self.view.tool),
                    None,
                    l.tool,
                    Some(Focus::Tool),
                    !self.view.saving,
                );
                push!(
                    SemanticId::Save,
                    Some(SemanticId::Window),
                    Role::Button,
                    if self.view.saving {
                        UI.editor_cancel_save
                    } else {
                        self.view.save_label()
                    },
                    None,
                    l.save,
                    Some(if self.view.saving {
                        Focus::CancelSave
                    } else {
                        Focus::Save
                    }),
                    self.view.save_works() || self.view.saving,
                );
                if self.view.viewport.logical_width() >= 700 {
                    for (id, focus, bounds, label) in [
                        (
                            SemanticId::Rename,
                            Focus::Rename,
                            l.rename,
                            UI.editor_rename_hint,
                        ),
                        (
                            SemanticId::Organize,
                            Focus::Organize,
                            l.organize,
                            if self.view.protected {
                                UI.editor_export_hint
                            } else {
                                UI.move_project
                            },
                        ),
                        (
                            SemanticId::History,
                            Focus::History,
                            l.history,
                            UI.editor_history_hint,
                        ),
                    ] {
                        push!(
                            id,
                            Some(SemanticId::Window),
                            Role::Button,
                            label,
                            None,
                            bounds,
                            Some(focus),
                            (if matches!(focus, Focus::History) {
                                self.view.can_inspect
                            } else {
                                self.view.can_save
                            }) && !self.view.saving,
                        );
                    }
                }
                push!(
                    SemanticId::DocumentMenu,
                    Some(SemanticId::Window),
                    Role::Button,
                    UI.editor_open_actions,
                    None,
                    l.context_menu,
                    Some(Focus::ContextMenu),
                    !self.view.saving,
                );
                push!(
                    SemanticId::Document,
                    Some(SemanticId::Window),
                    Role::TextEditor,
                    UI.editor_document,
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
            | Screen::ConfirmPurge
            | Screen::Conflict => {
                let workspace = self.view.workspace;
                const PARENT: Option<SemanticId> = Some(SemanticId::Window);
                let heading = match self.view.screen {
                    Screen::Rename => Some((rename_heading(self.view), None)),
                    Screen::History => Some((UI.editor_versions, Some(UI.editor_restore_help))),
                    Screen::Conflict => Some((UI.conflict_title, Some(UI.conflict_help))),
                    Screen::Filter => Some((UI.projects, Some(UI.browse))),
                    Screen::ConfirmPurge => Some((UI.fs_purge_title, Some(UI.fs_purge_warning))),
                    _ => None,
                };
                if let Some((title, warning)) = heading {
                    push!(
                        SemanticId::Heading,
                        PARENT,
                        Role::Heading,
                        title,
                        warning,
                        l.workspace_panel,
                        None,
                        true,
                    );
                }
                if self.view.screen == Screen::Deleted {
                    let scroll = workspace.deleted_scroll();
                    for (i, entry) in workspace
                        .deleted()
                        .iter()
                        .enumerate()
                        .skip(scroll)
                        .take(l.deleted_rows())
                    {
                        push!(
                            SemanticId::DeletedItem(entry.object),
                            PARENT,
                            Role::Button,
                            workspace.deleted_labels[i].as_str(),
                            None,
                            l.deleted_slot(i - scroll),
                            Some(Focus::DeletedItem(i)),
                            true,
                        );
                    }
                    if workspace.deleted().is_empty() {
                        push!(
                            SemanticId::HistoryPreview,
                            PARENT,
                            Role::Status,
                            UI.fs_deleted_empty,
                            None,
                            l.deleted_slot(0),
                            None,
                            true,
                        );
                    }
                }
                if matches!(self.view.screen, Screen::Rename | Screen::Organize) {
                    push!(
                        SemanticId::FormInput,
                        PARENT,
                        Role::TextEditor,
                        if self.view.screen == Screen::Rename {
                            UI.editor_name
                        } else {
                            UI.project_name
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
                            .unwrap_or(UI.fs_unreadable_name);
                        push!(
                            SemanticId::CollectionSlot(i),
                            PARENT,
                            Role::Button,
                            if name.is_empty() {
                                UI.new_project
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
                if matches!(self.view.screen, Screen::History | Screen::Conflict) {
                    let page = workspace.comparison();
                    if page.top > 0 || page.more() {
                        push!(
                            SemanticId::PreviousPage,
                            PARENT,
                            Role::Button,
                            UI.compare_previous,
                            None,
                            l.list_previous,
                            Some(Focus::Previous),
                            page.top > 0,
                        );
                        push!(
                            SemanticId::NextPage,
                            PARENT,
                            Role::Button,
                            UI.compare_next,
                            None,
                            l.list_next,
                            Some(Focus::Next),
                            page.more(),
                        );
                    }
                    if self.view.screen == Screen::Conflict {
                        for (id, label, slot, focus, enabled) in [
                            (
                                SemanticId::KeepMine,
                                UI.conflict_mine,
                                1,
                                Focus::KeepMine,
                                self.view.can_keep_mine(),
                            ),
                            (
                                SemanticId::UseStored,
                                UI.conflict_stored,
                                2,
                                Focus::UseStored,
                                self.view.can_use_stored(),
                            ),
                        ] {
                            push!(
                                id,
                                PARENT,
                                Role::Button,
                                label,
                                None,
                                l.history_slot(slot),
                                Some(focus),
                                enabled,
                            );
                        }
                    } else if let Some(stat) = workspace.metadata() {
                        for i in 1..=stat.history_count.min(volume_core::HISTORY) {
                            push!(
                                SemanticId::HistoryVersion(i),
                                PARENT,
                                Role::Button,
                                if i == 1 {
                                    UI.editor_previous
                                } else {
                                    UI.editor_earlier
                                },
                                // The chosen version says which revision it is.
                                (i == workspace.selected_history())
                                    .then(|| workspace.comparison_sides[1].as_str()),
                                l.history_slot(i),
                                Some(Focus::HistoryVersion(i)),
                                true,
                            );
                        }
                    }
                    let texts = self
                        .view
                        .proposed
                        .map(|proposed| (self.view.contents.unwrap_or(""), proposed));
                    push!(
                        SemanticId::HistoryPreview,
                        PARENT,
                        Role::Text,
                        UI.compare,
                        Some(match texts {
                            Some(_) => workspace.comparison_summary.as_str(),
                            None =>
                                crate::workspace::no_preview(self.view.screen == Screen::Conflict),
                        }),
                        l.preview,
                        None,
                        true,
                    );
                    let (stacked, _, width) = l.comparison();
                    if texts.is_some() {
                        for (side, label) in workspace.comparison_sides.iter().enumerate() {
                            push!(
                                SemanticId::Comparison(2 * LINES + side),
                                PARENT,
                                Role::Text,
                                label.as_str(),
                                None,
                                l.preview,
                                None,
                                true,
                            );
                        }
                    }
                    for (at, line) in page.lines().iter().enumerate() {
                        let Some(texts) = texts else {
                            break;
                        };
                        let row = Rect {
                            y: l.preview.y + 4 + (at as u32 + u32::from(!stacked)) * d::LINE_HEIGHT,
                            height: d::LINE_HEIGHT,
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
                                push!(
                                    SemanticId::Comparison(at * 2),
                                    PARENT,
                                    Role::Heading,
                                    match line {
                                        Line::Whole => UI.compare_whole,
                                        _ => workspace.comparison_captions[at].as_str(),
                                    },
                                    None,
                                    row,
                                    None,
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
                            push!(
                                SemanticId::Comparison(at * 2 + side),
                                PARENT,
                                Role::Text,
                                if same {
                                    UI.compare_same
                                } else {
                                    crate::workspace::side_names(
                                        self.view.screen == Screen::Conflict,
                                    )[side]
                                },
                                Some(if crate::compare::blank(&text[span.0..span.1]) {
                                    UI.compare_empty
                                } else {
                                    &text[span.0..span.1]
                                }),
                                Rect {
                                    x: if stacked || side == 0 {
                                        row.x
                                    } else {
                                        row.x + 12 + width + COMPARE_GAP
                                    },
                                    y: row.y + (first - at) as u32 * d::LINE_HEIGHT,
                                    width: if stacked || same { row.width } else { width },
                                    height: (last + 1 - first) as u32 * d::LINE_HEIGHT,
                                },
                                None,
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
                        push!(
                            SemanticId::FilterSlot(i),
                            PARENT,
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
                    let any = self.view.editable && !workspace.deleted().is_empty();
                    push!(
                        SemanticId::RestoreDeleted,
                        PARENT,
                        Role::Button,
                        UI.fs_restore,
                        None,
                        l.form_restore,
                        Some(Focus::RestoreDeleted),
                        any,
                    );
                    push!(
                        SemanticId::FormConfirm,
                        PARENT,
                        Role::Button,
                        UI.fs_purge_short,
                        None,
                        l.form_confirm,
                        Some(Focus::FormConfirm),
                        any,
                    );
                    let rows = l.deleted_rows();
                    if workspace.deleted().len() > rows {
                        let top = workspace.deleted_scroll();
                        push!(
                            SemanticId::PreviousPage,
                            PARENT,
                            Role::Button,
                            UI.fs_previous,
                            None,
                            l.list_previous,
                            Some(Focus::Previous),
                            top > 0,
                        );
                        push!(
                            SemanticId::NextPage,
                            PARENT,
                            Role::Button,
                            UI.fs_next,
                            None,
                            l.list_next,
                            Some(Focus::Next),
                            top + rows < workspace.deleted().len(),
                        );
                    }
                }
                push!(
                    SemanticId::FormCancel,
                    PARENT,
                    Role::Button,
                    match self.view.screen {
                        Screen::ConfirmPurge => UI.editor_cancel,
                        Screen::Deleted => UI.back_files,
                        _ => UI.editor_return,
                    },
                    None,
                    l.form_cancel,
                    Some(Focus::FormCancel),
                    true,
                );
                if self.view.screen == Screen::ConfirmPurge {
                    push!(
                        SemanticId::FormConfirm,
                        PARENT,
                        Role::Button,
                        UI.fs_purge,
                        workspace
                            .deleted()
                            .get(workspace.selected_deleted)
                            .map(|_| workspace.deleted_labels[workspace.selected_deleted].as_str()),
                        l.form_confirm,
                        Some(Focus::FormConfirm),
                        true,
                    );
                }
                // The footer reads Cancel (left) before Confirm/Restore (right).
                if self.view.screen == Screen::History {
                    push!(
                        SemanticId::RestoreHistory,
                        PARENT,
                        Role::Button,
                        UI.editor_restore,
                        None,
                        l.form_confirm,
                        Some(Focus::RestoreHistory),
                        self.view.can_restore(),
                    );
                }
                if self.view.screen == Screen::Conflict {
                    push!(
                        SemanticId::FormConfirm,
                        PARENT,
                        Role::Button,
                        UI.conflict_both,
                        None,
                        l.form_confirm,
                        Some(Focus::FormConfirm),
                        true,
                    );
                }
                if matches!(self.view.screen, Screen::Rename | Screen::Organize) {
                    push!(
                        SemanticId::FormConfirm,
                        PARENT,
                        Role::Button,
                        if self.view.screen == Screen::Rename {
                            UI.editor_apply_name
                        } else {
                            UI.save_project
                        },
                        None,
                        l.form_confirm,
                        Some(Focus::FormConfirm),
                        self.view.can_save && !workspace.form().is_empty(),
                    );
                }
            }
            Screen::ConfirmClose => {
                push!(
                    SemanticId::CloseDialog,
                    Some(SemanticId::Window),
                    Role::Dialog,
                    if self.view.app_close_requested {
                        UI.editor_close_app
                    } else {
                        UI.editor_unsaved
                    },
                    None,
                    l.modal,
                    None,
                    true,
                );
                push!(
                    SemanticId::SaveAndBack,
                    Some(SemanticId::CloseDialog),
                    Role::Button,
                    UI.editor_save,
                    None,
                    l.modal_save,
                    Some(Focus::SaveAndBack),
                    self.view.can_save,
                );
                push!(
                    SemanticId::KeepEditing,
                    Some(SemanticId::CloseDialog),
                    Role::Button,
                    UI.editor_cancel,
                    None,
                    l.modal_cancel,
                    Some(Focus::KeepEditing),
                    true,
                );
                push!(
                    SemanticId::Discard,
                    Some(SemanticId::CloseDialog),
                    Role::Button,
                    UI.editor_discard,
                    None,
                    l.modal_discard,
                    Some(Focus::Discard),
                    true,
                );
            }
        }
        push!(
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

/// What a semantic node is; `Nodes::push` adds what it shows now.
struct NodeKind {
    id: SemanticId,
    parent: Option<SemanticId>,
    role: Role,
    focus: Option<Focus>,
}
struct Nodes<'f, 'a> {
    view: &'f View<'a>,
    visit: &'f mut dyn FnMut(SemanticNode<'a>),
}
impl<'a> Nodes<'_, 'a> {
    // One shared copy; a closure stores all its arguments twice at every call.
    #[inline(never)]
    fn push(
        &mut self,
        kind: &NodeKind,
        label: &'a str,
        value: Option<&'a str>,
        bounds: Rect,
        enabled: bool,
    ) {
        let &NodeKind {
            id,
            parent,
            role,
            focus,
        } = kind;
        let view = self.view;
        (self.visit)(SemanticNode {
            id,
            parent,
            role,
            label,
            value,
            bounds: if id == SemanticId::Window {
                // The viewport is already in physical pixels; layout
                // rectangles are logical and need one conversion.
                bounds
            } else {
                bounds.physical(view.viewport.scale())
            },
            focused: focus == Some(view.focus),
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
    #[cfg(any(not(target_os = "none"), feature = "session-preview"))]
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
        DocumentTool::Write => UI.editor_read_f4,
        DocumentTool::Read => UI.editor_write_f4,
    }
}

fn menu_label(index: usize, tool: DocumentTool) -> &'static str {
    match index {
        0 => UI.editor_select_all,
        1 => match tool {
            DocumentTool::Write => UI.editor_read,
            DocumentTool::Read => UI.editor_write,
        },
        2 => UI.editor_save,
        4 => UI.fs_delete,
        _ => UI.editor_cancel,
    }
}

pub fn status_label(status: Status) -> &'static str {
    use nieuw_os_document_session::volume::Error as S;
    match status {
        Status::Ready => UI.ready,
        Status::ReadOnly => UI.fs_readonly_device,
        Status::Opened => UI.fs_document_opened,
        Status::Dirty => UI.fs_unsaved_changes,
        Status::Saving { .. } => UI.fs_saving,
        Status::Saved { .. } => UI.fs_saved_device,
        Status::Renamed => UI.fs_renamed_pending_save,
        Status::Organized { .. } => UI.saved_project,
        Status::Restored { .. } => UI.fs_restored_revision,
        Status::RestoreRefreshFailed { .. } => UI.fs_restore_refresh_failed,
        Status::NeedsSave => UI.fs_needs_save,
        Status::CollectionSavedAssignmentFailed => UI.assignment_failed,
        Status::PreviewUnavailable => UI.fs_preview_unavailable,
        Status::ComparedAgain => UI.fs_compared_again,
        Status::VersionGone => UI.fs_version_gone,
        Status::SearchNamesOnly => UI.fs_search_names_only,
        Status::ProtectedNamesOnly => UI.fs_protected_names_only,
        Status::Asking => UI.fs_answer_question,
        Status::Cancelled => UI.fs_cancelled,
        Status::InputLost => UI.fs_input_lost,
        Status::ClipboardCopied => UI.clipboard_copied,
        Status::ClipboardEmpty => UI.clipboard_empty,
        Status::ClipboardSelection => UI.clipboard_selection,
        Status::ClipboardTooLong => UI.fs_clipboard_too_long,
        Status::ClipboardUnavailable => UI.fs_clipboard_unavailable,
        Status::Failed(UiError::InvalidUtf8) => UI.fs_invalid_utf8,
        Status::Failed(UiError::Storage(S::ProtectedProject)) => UI.fs_protected_project,
        Status::Failed(UiError::Storage(S::ProjectsUnavailable)) => UI.fs_protected_unavailable,
        Status::Failed(UiError::Storage(S::ProjectsReadOnly)) => UI.fs_protected_read_only,
        Status::Failed(UiError::Storage(S::ProjectsFull)) => UI.fs_protected_full,
        Status::Failed(UiError::Storage(S::NotAllowed)) => UI.fs_not_allowed,
        Status::Failed(UiError::Storage(S::ProjectDamaged)) => UI.fs_protected_damaged,
        Status::Failed(UiError::Storage(S::NameTooLong)) => UI.fs_name_too_long,
        Status::Failed(UiError::NoFreeObject) => UI.fs_no_free_object,
        Status::Failed(UiError::Storage(S::ReadOnly)) => UI.fs_readonly_change_denied,
        Status::Failed(UiError::Storage(S::ContentTooLarge)) => UI.fs_content_too_large,
        Status::Failed(UiError::Storage(S::Conflict)) => UI.fs_conflict,
        Status::Failed(UiError::Storage(S::Uncertain)) => UI.fs_storage_uncertain,
        Status::Failed(UiError::Storage(S::Closed)) => UI.fs_storage_closed,
        Status::Failed(UiError::Storage(S::Busy)) => UI.fs_busy,
        // UX-SR07 copy from UX-MATERIAAL-SAVE-RECOVERY.md.
        // Access is a service refusal (read-only grant, cross-domain object or
        // foreign upload session). It also reaches here from READ, so the copy
        // names the document and that nothing changed, not a failed save.
        Status::Failed(UiError::Storage(S::Service(volume_core::Status::Access))) => {
            UI.fs_access_denied
        }
        // #1209: the device holds a partition table or file system that is
        // not ours; the user has permission, so the copy names the disk.
        Status::Failed(UiError::Storage(S::Service(volume_core::Status::Foreign))) => {
            UI.fs_foreign_device
        }
        Status::Failed(UiError::Storage(S::Service(volume_core::Status::Full))) => UI.fs_full,
        Status::Failed(UiError::Storage(S::Service(volume_core::Status::Quota))) => UI.fs_quota,
        // Io also reaches here from READ (open, metadata), so the copy must not
        // claim a save happened; Full and Quota only arise from writes.
        Status::Failed(UiError::Storage(S::Service(volume_core::Status::Io))) => UI.fs_io_failed,
        Status::Failed(_) => FAILED,
        Status::Deleted => UI.fs_moved_to_deleted,
        Status::Undeleted => UI.fs_undeleted,
        Status::Purged => UI.fs_purged,
        Status::PurgeRefreshFailed => UI.fs_purge_refresh_failed,
    }
}
const FAILED: &str = UI.fs_failed;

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
        Status::Restored { .. } => UI.fs_restored_compact,
        Status::RestoreRefreshFailed { .. } => UI.fs_restore_refresh_failed_compact,
        Status::Renamed => UI.fs_renamed_pending_save_compact,
        Status::NeedsSave => UI.fs_needs_save_compact,
        Status::CollectionSavedAssignmentFailed => UI.fs_assignment_failed_compact,
        Status::PreviewUnavailable => UI.fs_preview_unavailable_compact,
        Status::ComparedAgain => UI.fs_compared_again_compact,
        Status::VersionGone => UI.fs_version_gone_compact,
        Status::SearchNamesOnly => UI.fs_search_names_only_compact,
        Status::ProtectedNamesOnly => UI.fs_protected_names_only_compact,
        Status::Cancelled => UI.fs_cancelled_compact,
        Status::InputLost => UI.fs_input_lost_compact,
        Status::ClipboardTooLong => UI.fs_clipboard_too_long_compact,
        Status::ClipboardUnavailable => UI.fs_clipboard_unavailable_compact,
        Status::Failed(UiError::InvalidUtf8) => UI.fs_invalid_utf8_compact,
        Status::Failed(UiError::Storage(S::ProtectedProject)) => UI.fs_protected_project_compact,
        Status::Failed(UiError::Storage(S::ProjectsUnavailable)) => {
            UI.fs_protected_unavailable_compact
        }
        Status::Failed(UiError::Storage(S::ProjectsReadOnly)) => UI.fs_protected_read_only_compact,
        Status::Failed(UiError::Storage(S::ProjectsFull)) => UI.fs_protected_full_compact,
        Status::Failed(UiError::Storage(S::ProjectDamaged)) => UI.fs_protected_damaged_compact,
        Status::Failed(UiError::NoFreeObject) => UI.fs_no_free_object_compact,
        Status::Failed(UiError::Storage(S::ReadOnly)) => UI.fs_readonly_change_denied_compact,
        Status::Failed(UiError::Storage(S::ContentTooLarge)) => UI.fs_content_too_large_compact,
        Status::Failed(UiError::Storage(S::Conflict)) => UI.fs_conflict_compact,
        Status::Failed(UiError::Storage(S::Closed)) => UI.fs_storage_closed_compact,
        Status::Failed(UiError::Storage(S::Service(V::Full))) => UI.fs_full_compact,
        Status::Failed(UiError::Storage(S::Service(V::Quota))) => UI.fs_quota_compact,
        Status::Failed(UiError::Storage(S::Service(V::Io))) => UI.fs_io_failed_compact,
        Status::Failed(UiError::Storage(S::Service(V::Access))) => UI.fs_access_denied_compact,
        Status::Failed(UiError::Storage(S::Service(V::Foreign))) => UI.fs_foreign_device_compact,
        _ if status_label(status) == FAILED => UI.fs_failed_compact,
        _ => status_label(status),
    }
}
enum ButtonStyle {
    Create,
    MenuItem,
    Primary,
    Secondary,
    Danger,
}
#[derive(Clone, Copy)]
pub(crate) struct Label {
    bytes: [u8; 112],
    // Small on purpose: the native 64 KiB stack holds many labels.
    len: u8,
    full: bool,
}
impl Label {
    pub(crate) const fn new() -> Self {
        Self {
            bytes: [0; 112],
            len: 0,
            full: false,
        }
    }
    pub(crate) fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }
}
// Labels need only text and whole numbers; `core::fmt` costs 3 KiB of code.
impl Label {
    /// Adds the whole `value`. The first one without room ends the label.
    #[inline(never)]
    pub(crate) fn text(&mut self, value: &str) -> &mut Self {
        let start = usize::from(self.len);
        let end = start + value.len();
        match self.bytes.get_mut(start..end) {
            Some(room) if !self.full => {
                room.copy_from_slice(value.as_bytes());
                self.len = end as u8;
            }
            _ => self.full = true,
        }
        self
    }
    #[inline(never)]
    pub(crate) fn number(&mut self, mut value: u64) -> &mut Self {
        let mut digits = [0; 20];
        let mut start = digits.len();
        loop {
            start -= 1;
            digits[start] = b'0' + (value % 10) as u8;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        self.text(core::str::from_utf8(&digits[start..]).unwrap_or(""))
    }
}
// A stable prefix distinguishes identical or elided names in the list and confirmation.
pub(crate) fn deleted_title(entry: &nieuw_os_document_session::volume::Deleted) -> Label {
    let mut label = Label::new();
    let name = core::str::from_utf8(entry.name()).unwrap_or(UI.fs_unreadable_name);
    label.text("#").number(entry.object).text(" · ").text(name);
    label
}
pub(crate) fn file_metadata(revision: u64) -> Label {
    let mut label = Label::new();
    label
        .text(UI.device)
        .text("  ·  ")
        .text(UI.editor_revision)
        .text(" ")
        .number(revision);
    label
}
struct Paint<'a> {
    colors: FileColors,
    high_contrast: bool,
    rect: Rect,
    pixels: &'a mut [u32],
    scale: Scale,
    cursor: Option<(u32, u32)>,
}
impl Paint<'_> {
    fn file_name(
        &mut self,
        x: u32,
        y: u32,
        name: &str,
        width: u32,
        style: (Size, Weight),
        color: u32,
    ) {
        let (size, weight) = style;
        if self.measure(name, size, weight) <= width {
            self.ui_text(x, y, name, size, weight, color);
            return;
        }
        // Keep the real final extension visible even when the stem ends in another one.
        let Some(mut end) = name.rfind('.').filter(|&i| {
            let suffix = &name[i + 1..];
            i > 0 && !suffix.is_empty() && !suffix.contains(char::is_whitespace)
        }) else {
            return self.elided(x, y, name, width, style, color);
        };
        let room = width.saturating_sub(self.measure("…", size, weight));
        for ch in name[end..].chars() {
            if self.measure(&name[end..], size, weight) <= room {
                break;
            }
            end += ch.len_utf8();
        }
        let suffix = &name[end..];
        let left = width - self.measure(suffix, size, weight);
        self.elided(x, y, &name[..end], left, style, color);
        self.ui_text(x + left, y, suffix, size, weight, color);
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
        let palette = self.colors.palette;
        self.outlined(r, palette.surface, palette.border, d::CONTROL_RADIUS);
        if focused {
            self.control_focus(r, d::CONTROL_RADIUS);
        }
        let text_y = r.y
            + if r.height == files::TARGET {
                (files::TARGET - 24) / 2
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
                    height: 26,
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
                    height: 24,
                },
                palette.text,
            );
        }
    }
    /// The current text beside the selected earlier version.
    fn comparison(&mut self, view: View<'_>, l: &Layout) {
        let palette = self.colors.palette;
        if l.preview.height < d::LINE_HEIGHT {
            return;
        }
        self.outlined(l.preview, palette.background, palette.border, 8);
        let workspace = view.workspace;
        let x = l.preview.x + 12;
        let current = view.contents.unwrap_or("");
        let Some(proposed) = view.proposed else {
            return self.wrapped(
                x,
                l.preview.y + 12,
                crate::workspace::no_preview(view.screen == Screen::Conflict),
                l.preview.width - 24,
                palette.muted,
            );
        };
        let (stacked, _, width) = l.comparison();
        let columns = if stacked {
            [x + COMPARE_TAG; 2]
        } else {
            [x, x + width + COMPARE_GAP]
        };
        let names = crate::workspace::side_names(view.screen == Screen::Conflict);
        let mut y = l.preview.y + 4;
        if !stacked {
            for (side, name) in workspace.comparison_sides[..2].iter().enumerate() {
                self.elided(
                    columns[side],
                    y + 4,
                    name.as_str(),
                    width,
                    (Size::Small, Weight::Semibold),
                    palette.muted,
                );
            }
            y += d::LINE_HEIGHT;
        }
        let page = workspace.comparison();
        for (at, line) in page.lines().iter().enumerate() {
            let heading = match line {
                Line::Differences => workspace.comparison_summary.as_str(),
                Line::Whole => UI.compare_whole,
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
                        self.compared(text, part, (columns[side], y, width), row.kind);
                    }
                    y += d::LINE_HEIGHT;
                    continue;
                }
            };
            self.elided(
                x,
                y + 4,
                heading,
                l.preview.width - 24,
                (Size::Small, Weight::Semibold),
                palette.text,
            );
            y += d::LINE_HEIGHT;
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
    /// One visual line of compared text at `(x, y, width)`.
    fn compared(&mut self, text: &str, (start, end): Span, at: (u32, u32, u32), kind: Kind) {
        let (x, y, width) = at;
        let scale = self.scale.factor();
        if kind != Kind::Same && crate::compare::blank(&text[start..end]) {
            return self.small(x, y + 4, UI.compare_empty, self.colors.palette.muted);
        }
        let metrics =
            text::Proportional::new(self.font(Size::Body, Weight::Regular), width * scale);
        for cell in metrics.cells(&text[start..end]) {
            if !matches!(cell.character, '\r' | '\t') {
                self.proportional_character(
                    x * scale + (cell.position.x_64 / 64) as u32,
                    y * scale,
                    cell.character,
                    self.colors.palette.text,
                );
            }
        }
    }
    fn workspace(&mut self, view: View<'_>, l: &Layout, status: &str, area: Rect) {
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
        let (heading, explanation) = match view.screen {
            Screen::Rename => (rename_heading(view), UI.editor_rename_help),
            Screen::Organize => (UI.save_project, UI.pick_project),
            Screen::History => (UI.editor_versions, UI.editor_restore_help),
            Screen::Conflict => (UI.conflict_title, UI.conflict_help),
            Screen::Filter => (UI.projects, UI.browse),
            Screen::Deleted => (
                UI.fs_recent,
                if view.editable {
                    UI.fs_deleted_help
                } else {
                    UI.fs_readonly_device
                },
            ),
            Screen::ConfirmPurge => (UI.fs_purge_title, UI.fs_purge_warning),
            _ => return,
        };
        let compact = view.viewport.logical_height() < 360;
        self.elided(
            panel.x + 16,
            panel.y + if compact { 8 } else { 12 },
            heading,
            if matches!(view.screen, Screen::History | Screen::Conflict) {
                l.list_previous.x - panel.x - 24
            } else {
                panel.width - 32
            },
            (
                if compact { Size::Body } else { Size::Title },
                Weight::Semibold,
            ),
            palette.text,
        );
        if view.screen == Screen::ConfirmPurge {
            self.wrapped(
                l.form_input.x,
                l.form_input.y + 44,
                explanation,
                l.form_input.width,
                palette.text,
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
        match view.screen {
            Screen::Rename | Screen::Organize => {
                self.field(
                    l.form_input,
                    workspace.form(),
                    if view.screen == Screen::Rename {
                        UI.editor_name
                    } else {
                        UI.project_name
                    },
                    matches!(view.focus, Focus::FormInput),
                    workspace.form_selected(),
                );
                if view.screen == Screen::Organize {
                    for i in 0..volume_core::COLLECTIONS {
                        let collection = workspace.collections()[i];
                        let name = core::str::from_utf8(collection.name())
                            .unwrap_or(UI.fs_unreadable_name);
                        self.shaped(
                            l.collection_slot(i),
                            if name.is_empty() { UI.new } else { name },
                            matches!(view.focus, Focus::CollectionSlot(at) if at == i),
                            true,
                            if workspace.selected_collection() == i {
                                ButtonStyle::Primary
                            } else {
                                ButtonStyle::Secondary
                            },
                            d::ROW_RADIUS,
                        );
                    }
                }
                let (full_label, compact_label) = if view.screen == Screen::Rename {
                    (UI.editor_apply_name, UI.editor_apply)
                } else {
                    (UI.save_project, UI.editor_save)
                };
                let label = if self.measure(full_label, Size::Body, Weight::Semibold)
                    > l.form_confirm.width.saturating_sub(16)
                {
                    compact_label
                } else {
                    full_label
                };
                self.shaped(
                    l.form_confirm,
                    label,
                    matches!(view.focus, Focus::FormConfirm),
                    view.can_save && !workspace.form().is_empty(),
                    ButtonStyle::Primary,
                    d::DIALOG_BUTTON_RADIUS,
                );
            }
            Screen::Filter => {
                for i in 0..crate::workspace::FILTER_SLOTS {
                    let Some(label) = workspace.filter_label(i) else {
                        continue;
                    };
                    self.shaped(
                        l.filter_slot(i),
                        label,
                        matches!(view.focus, Focus::FilterSlot(at) if at == i),
                        true,
                        if workspace.filter_slot() == Some(i) {
                            ButtonStyle::Primary
                        } else {
                            ButtonStyle::Secondary
                        },
                        d::ROW_RADIUS,
                    );
                }
            }
            Screen::History => {
                if let Some(stat) = workspace.metadata() {
                    for i in 1..=stat.history_count {
                        let mut label = Label::new();
                        label
                            .text(UI.editor_revision)
                            .text(" ")
                            .number(stat.history[i - 1].revision);
                        self.shaped(
                            l.history_slot(i),
                            label.as_str(),
                            matches!(view.focus, Focus::HistoryVersion(at) if at == i),
                            true,
                            if workspace.selected_history() == i {
                                ButtonStyle::Primary
                            } else {
                                ButtonStyle::Secondary
                            },
                            d::ROW_RADIUS,
                        );
                    }
                }
                self.comparison(view, l);
                let page = workspace.comparison();
                if page.top > 0 || page.more() {
                    self.page_arrows(l, view.focus, page.top, page.lines().len(), page.total);
                }
                self.shaped(
                    l.form_confirm,
                    UI.editor_restore,
                    matches!(view.focus, Focus::RestoreHistory),
                    view.can_restore(),
                    ButtonStyle::Primary,
                    d::DIALOG_BUTTON_RADIUS,
                );
            }
            Screen::Conflict => {
                for (slot, label, focus, enabled) in [
                    (1, UI.conflict_mine, Focus::KeepMine, view.can_keep_mine()),
                    (
                        2,
                        UI.conflict_stored,
                        Focus::UseStored,
                        view.can_use_stored(),
                    ),
                ] {
                    self.shaped(
                        l.history_slot(slot),
                        label,
                        view.focus == focus,
                        enabled,
                        ButtonStyle::Secondary,
                        d::ROW_RADIUS,
                    );
                }
                self.comparison(view, l);
                let page = workspace.comparison();
                if page.top > 0 || page.more() {
                    self.page_arrows(l, view.focus, page.top, page.lines().len(), page.total);
                }
                self.shaped(
                    l.form_confirm,
                    UI.conflict_both,
                    matches!(view.focus, Focus::FormConfirm),
                    true,
                    ButtonStyle::Primary,
                    d::DIALOG_BUTTON_RADIUS,
                );
            }
            Screen::Deleted => {
                let scroll = workspace.deleted_scroll();
                for (i, _) in workspace
                    .deleted()
                    .iter()
                    .enumerate()
                    .skip(scroll)
                    .take(l.deleted_rows())
                {
                    let title = &workspace.deleted_labels[i];
                    self.shaped(
                        l.deleted_slot(i - scroll),
                        title.as_str(),
                        matches!(view.focus, Focus::DeletedItem(at) if at == i),
                        true,
                        if i == workspace.selected_deleted {
                            ButtonStyle::Primary
                        } else {
                            ButtonStyle::Secondary
                        },
                        d::ROW_RADIUS,
                    );
                }
                if workspace.deleted().is_empty() {
                    let r = l.deleted_slot(0);
                    self.elided(
                        r.x,
                        r.y + 10,
                        UI.fs_deleted_empty,
                        r.width,
                        (Size::Body, Weight::Regular),
                        palette.muted,
                    );
                }
                self.shaped(
                    l.form_restore,
                    UI.fs_restore,
                    matches!(view.focus, Focus::RestoreDeleted),
                    view.editable && !workspace.deleted().is_empty(),
                    ButtonStyle::Primary,
                    d::DIALOG_BUTTON_RADIUS,
                );
                let fits = self.measure(UI.fs_purge_short, Size::Body, Weight::Semibold)
                    <= l.form_confirm.width.saturating_sub(16);
                self.shaped(
                    l.form_confirm,
                    if fits { UI.fs_purge_short } else { UI.fs_erase },
                    matches!(view.focus, Focus::FormConfirm),
                    view.editable && !workspace.deleted().is_empty(),
                    ButtonStyle::Danger,
                    d::DIALOG_BUTTON_RADIUS,
                );
                let rows = l.deleted_rows();
                if workspace.deleted().len() > rows {
                    self.page_arrows(l, view.focus, scroll, rows, workspace.deleted().len());
                }
            }
            Screen::ConfirmPurge => {
                let Some(_) = workspace.deleted().get(workspace.selected_deleted) else {
                    return;
                };
                let title = &workspace.deleted_labels[workspace.selected_deleted];
                self.elided(
                    l.form_input.x,
                    l.form_input.y + 10,
                    title.as_str(),
                    l.form_input.width,
                    (Size::Body, Weight::Semibold),
                    palette.text,
                );
                let fits = self.measure(UI.fs_purge, Size::Body, Weight::Semibold)
                    <= l.form_confirm.width.saturating_sub(16);
                self.shaped(
                    l.form_confirm,
                    if fits { UI.fs_purge } else { UI.fs_delete },
                    matches!(view.focus, Focus::FormConfirm),
                    true,
                    ButtonStyle::Danger,
                    d::DIALOG_BUTTON_RADIUS,
                );
            }
            _ => {}
        }
        self.shaped(
            l.form_cancel,
            if view.screen == Screen::ConfirmPurge {
                UI.editor_cancel
            } else {
                UI.esc_back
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
            if matches!(
                view.status,
                Status::Failed(_) | Status::CollectionSavedAssignmentFailed
            ) {
                self.colors.danger
            } else {
                palette.muted
            },
        );
    }

    fn divider(&self) -> u32 {
        self.colors.palette.border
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
            self.selected(
                self.cursor.is_some_and(|(x, y)| r.contains(x, y)),
                self.colors.palette.text,
            )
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
    fn file_details(&mut self, view: View<'_>, layout: &Layout, divider: u32) {
        let p = self.colors.palette;
        let left = layout.content_left - files::LIST_PAD;
        let nav = Rect {
            x: left,
            y: files::TOP,
            width: 152,
            height: files::TARGET,
        };
        let (fill, ink) = if self.high_contrast {
            (p.accent_soft, p.background)
        } else {
            (self.colors.key_base, self.colors.key_ink)
        };
        self.rounded(nav, fill, 7);
        self.icon(
            Rect {
                x: left + 10,
                y: nav.y + 6,
                width: 20,
                height: 20,
            },
            Icon::Folder,
            ink,
            1,
        );
        self.medium(left + 38, nav.y + 5, UI.documents, ink);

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
        let width = layout.width - left - x;
        // Only the current authorised page may contribute metadata. Do not
        // read object contents for a preview or keep a stale selection.
        if let Some(index) = layout
            .detail_index(view.focus, view.list_scroll)
            .filter(|_| view.list_loaded && !view.workspace.detail_needs_refresh)
        {
            if let Some(item) = view.objects.get(index) {
                let name = item
                    .name
                    .get(..item.name_length)
                    .and_then(|b| core::str::from_utf8(b).ok())
                    .unwrap_or(UI.fs_unreadable_name);
                self.file_name(x, y, name, width, (Size::Title, Weight::Semibold), p.text);
                let metadata = file_metadata(item.revision);
                self.fill(
                    Rect {
                        x,
                        y: y + 39,
                        width: 3,
                        height: 18,
                    },
                    p.accent,
                );
                self.elided(
                    x + 14,
                    y + 36,
                    metadata.as_str(),
                    width - 14,
                    (Size::Body, Weight::Regular),
                    p.muted,
                );
                return;
            }
        }
        self.medium(x, y, UI.device, p.muted);
    }
    fn file_action(&mut self, action: &FileAction, focused: bool) {
        let r = action.bounds;
        let open = matches!(action.focus, Focus::FileOpen(_));
        let p = self.colors.palette;
        let ink = if self.high_contrast {
            self.shaped(r, "", focused, true, ButtonStyle::Secondary, 7);
            self.control_text(r, true)
        } else {
            let hovered = self.cursor.is_some_and(|(x, y)| r.contains(x, y));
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
            let width = self.measure(UI.open_action, Size::Small, Weight::Regular);
            (
                Icon::Material,
                UI.open_action,
                r.x + r.width.saturating_sub(width + 23) / 2,
            )
        } else {
            // The native Refresh icon maps to the board's Versions symbol.
            (Icon::Refresh, UI.fs_view_versions, r.x + 10)
        };
        self.icon(
            Rect {
                x,
                y: r.y + 8,
                width: 16,
                height: 16,
            },
            icon,
            ink,
            1,
        );
        self.small(x + 23, r.y + 7, label, ink);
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
    #[cfg(any(not(target_os = "none"), feature = "session-preview"))]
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
                                            UI.password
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
                            UI.desktop_title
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
                        self.title_color(32, 8, UI.desktop, ink);
                    } else {
                        let eyebrow = UI.desktop;
                        let title = UI.resume_desktop;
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
                        self.small(badge.x + 34, badge.y + 11, UI.vm_guest, shell_muted);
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
                                UI.files,
                                if high { p.background } else { ink },
                            );
                            if !compact {
                                self.small(
                                    r.x + 60,
                                    r.y + 40,
                                    UI.device_documents,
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
                            self.small(text_x, text_y, UI.files, shell_muted);
                            self.medium(text_x, text_y + 22, UI.documents, ink);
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
                                self.label(text_x, text_y + 52, UI.library, shell_muted);
                                let pill = Rect {
                                    x: r.x + r.width - 176,
                                    y: r.y + (r.height - 48) / 2,
                                    width: 152,
                                    height: 48,
                                };
                                self.rounded(pill, private, 24);
                                let label = UI.open_action;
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
                                        Status::Failed(UiError::Storage(_)) => UI.storage_error,
                                        Status::Failed(UiError::NoFreeObject) => UI.no_space,
                                        _ => UI.failed,
                                    }
                                } else {
                                    status_label(view.status)
                                })
                            } else if view.list_loaded && view.objects.is_empty() {
                                Some(if !view.workspace.query().is_empty() {
                                    if compact {
                                        UI.fs_no_matches
                                    } else {
                                        UI.no_matching_documents
                                    }
                                } else if compact {
                                    UI.empty_short
                                } else {
                                    UI.empty_files
                                })
                            } else if !view.list_loaded {
                                Some(if compact { UI.open_app } else { UI.open_files })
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
                                    .unwrap_or(UI.fs_unreadable_name);
                                if compact {
                                    self.label(
                                        content_x,
                                        content_y,
                                        UI.document_ready,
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
                                UI.search_prompt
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
                        UI.no_app_found,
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

#[cfg(any(not(target_os = "none"), feature = "session-preview"))]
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
    fn button(&mut self, r: Rect, label: &str, focused: bool, enabled: bool, style: ButtonStyle) {
        self.shaped(r, label, focused, enabled, style, d::CONTROL_RADIUS);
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
        let hovered = enabled && self.cursor.is_some_and(|(x, y)| r.contains(x, y));
        let (background, border, foreground) = if !enabled {
            if self.high_contrast {
                (p.surface, p.muted, p.muted)
            } else {
                (self.divider(), self.divider(), p.muted)
            }
        } else {
            match style {
                ButtonStyle::Create => (
                    self.colors.key_base,
                    if hovered { p.text } else { p.border },
                    self.colors.key_ink,
                ),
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
            }
        };
        let create = matches!(style, ButtonStyle::Create);
        if create && enabled {
            self.key_face(r, radius, hovered);
        } else {
            self.outlined(r, background, border, radius);
        }
        if self.high_contrast && !enabled {
            // A dashed boundary distinguishes unavailable controls without color.
            for x in (r.x + radius..r.x + r.width - radius).step_by(8) {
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
            for y in (r.y + radius..r.y + r.height - radius).step_by(8) {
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
            self.medium(
                r.x + 30,
                r.y + 10,
                UI.editor_back,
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
    fn icon(&mut self, r: Rect, icon: Icon, color: u32, _stroke: u32) {
        let r = r.physical(self.scale);
        if !r.intersects(self.rect) {
            return;
        }
        let bounds = GraphicRect::new(r.x as i32, r.y as i32, r.width, r.height);
        self.canvas().symbol(bounds, icon.symbol(), color);
    }
    fn wrapped(&mut self, x: u32, mut y: u32, label: &str, width: u32, color: u32) {
        let mut rest = label;
        while !rest.is_empty() {
            if y * self.scale.factor() >= self.rect.y + self.rect.height {
                return;
            }
            let (line, after) = split_line(rest, width, self.scale);
            self.label(x, y, line.trim_end(), color);
            rest = after;
            y = y.saturating_add(d::LINE_HEIGHT);
        }
    }
    fn title(&mut self, x: u32, y: u32, title: &str) {
        self.title_color(x, y, title, self.colors.palette.text);
    }
    fn title_color(&mut self, x: u32, y: u32, title: &str, color: u32) {
        self.ui_text(x, y, title, Size::Title, Weight::Semibold, color);
    }
}

fn rename_heading(view: View<'_>) -> &'static str {
    if view.workspace.name_replay.is_some() {
        UI.editor_name_taken
    } else {
        UI.editor_rename_title
    }
}

fn is_workspace(screen: Screen) -> bool {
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
/// Line count of `Paint::wrapped` for a body-text label.
fn wrapped_lines(label: &str, width: u32, scale: Scale) -> u32 {
    let (mut rest, mut lines) = (label, 0);
    while !rest.is_empty() {
        rest = split_line(rest, width, scale).1;
        lines += 1;
    }
    lines
}
/// The first visual line of non-empty body text, and the text after it.
#[inline(never)]
fn split_line(text: &str, width: u32, scale: Scale) -> (&str, &str) {
    let font = Font::new(Size::Body, Weight::Regular, scale == Scale::Percent200);
    let mut take = text.len();
    let mut space = None;
    for (index, ch) in text.char_indices() {
        if ch == '\n' {
            take = index;
            break;
        }
        if ch.is_whitespace() {
            space = Some(index);
        }
        if font
            .measure(&text[..index + ch.len_utf8()])
            .div_ceil(scale.factor())
            > width
        {
            take = space.filter(|i| *i > 0).unwrap_or(index.max(ch.len_utf8()));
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
fn clipped_focus_matches_an_interior_crop() {
    for scale in [Scale::Percent100, Scale::Percent200] {
        let tile = |shift: u32| {
            let mut pixels = [0; crate::TILE_PIXELS];
            let mut paint = Paint {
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
