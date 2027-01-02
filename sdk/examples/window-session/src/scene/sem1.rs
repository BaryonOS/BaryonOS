//! SEM1 tree of the trusted shell (U04 slice S2): header, dock, window frames
//! and shell pages, from the same state `render_reference` draws.
//!
//! Pure data: publishes nothing and grants nothing; composing app trees into a
//! session view is slice S3. Invariants:
//! - Ids are fixed per shell element, so one element keeps its id.
//! - Shell nodes advertise no action: there is no ACT path for trusted shell
//!   nodes before S3, and advertising one would promise input nobody checks.
//! - A keyboard move or resize, an unpainted switcher or a stale overlay
//!   refuses the whole tree instead of describing the wrong screen.
//! - Rectangles come from the drawing code; one outside the screen is refused,
//!   never clamped.
use super::{app_name, work_names, Scene};
use crate::keyboard::{Key, Keyboard};
use crate::shell::{Field, Page};
use crate::sticky::{Stay, NAMES};
#[cfg(any(test, feature = "sign-in"))]
use crate::view::{self, Views};
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_graphics::Rect;
use nieuw_os_surface_protocol::MAX_DOCUMENTS;
use ui_core::semantics::{self as sem, Live, Node, Role, States};

/// A page of the open session. The lock, the sign-in, the setup and the recovery key are for a
/// reader for before the sign-in, which is not there yet. A new page is refused until it is
/// named here.
#[cfg(any(test, feature = "sign-in"))]
pub(super) const fn session_page(page: Page) -> bool {
    matches!(
        page,
        Page::Desktop
            | Page::Search
            | Page::Settings
            | Page::Session
            | Page::Capability
            | Page::Launcher
            | Page::Question
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// An open overlay that this producer does not describe.
    Unsupported,
    /// A rectangle with a negative origin.
    Bounds,
    /// `out` too small.
    Capacity,
    Semantics(sem::Error),
}

pub const ROOT: u32 = 1;
pub const CLOCK: u32 = 2;
pub const HEADER_STATUS: u32 = 3;
/// Window frame `i` is `FRAME + i`.
pub const FRAME: u32 = 10;
pub const DOCK: u32 = 20;
/// Dock item with index `i` (0, 1 windows; 2 search) is `DOCK_ITEM + i`.
pub const DOCK_ITEM: u32 = 21;
pub const SYSTEM: u32 = 24;
/// Icon-only dock button that opens the app launcher.
pub const LAUNCHER: u32 = 25;
/// Additional boot slots start after the fixed Search, Settings and Menu ids.
pub const EXTRA_DOCK_ITEM: u32 = 26;
pub const PANEL: u32 = 30;
/// The rest of a description of the panel that is too long for one node.
pub const PANEL_MORE: u32 = 31;
/// Panel control `i` is `CONTROL + i`, and from the eleventh on `980 + i`.
pub const CONTROL: u32 = 40;
pub const NOTICE: u32 = 50;
pub const QUANTUM_STATUS: u32 = 51;
pub const POWER: u32 = 52;
pub const DESKTOP: u32 = 53;
pub const WINDOWS: u32 = 54;
pub const KEYBOARD: u32 = 55;
pub const KEYBOARD_TRAY: u32 = 56;
pub const SEARCH_CLOSE: u32 = 57;
/// The running lockout time, next to the constant text of `NOTICE`.
pub const COUNTDOWN: u32 = 58;
pub const RESTORE_DESKTOP: u32 = 59;
pub const QUICK: u32 = 878;
pub const DESKTOP_SEARCH: u32 = 870;
pub const DESKTOP_FILES: u32 = 871;
/// Add the boot-image slot, independent of the visible card position.
pub const DESKTOP_WINDOW: u32 = 872;
/// The name of a document on line `i`, from 0.
pub const DESKTOP_DOCUMENT: u32 = 880;
const DESKTOP_MODES: u32 = 886;
const DESKTOP_DATE: u32 = 889;
/// Information line `i` of the panel (capability request, onboarding) is `REQUEST + i`.
pub const REQUEST: u32 = 60;
/// The card about an update beside the sign-in form; its two texts follow.
pub const UPDATE: u32 = 65;
/// A modifier key that stays down: Shift, Ctrl, Alt or Super is `STICKY + 0..4`.
pub const STICKY: u32 = 70;
// Settings controls use 80 plus their action offset.
pub const WINDOW_MENU: u32 = 800;
/// The five original menu actions retain their identifiers.
pub const WINDOW_MENU_ITEM: u32 = 801;
pub const WINDOW_MENU_HINT: u32 = 806;
pub const WINDOW_MENU_SWAP: u32 = 808;
pub const WINDOW_MENU_CHOOSE: u32 = 809;
/// Add twice the peer slot and one for a stacked arrangement.
pub const WINDOW_MENU_PAIR: u32 = 850;
pub const NOTIFICATIONS: u32 = 810;
pub const CLOSE_NOTIFICATIONS: u32 = 811;
pub const DISMISS: u32 = 812;
pub const NEXT_NOTIFICATION: u32 = 813;
/// Add the message source, not its changing position in the panel.
pub const MESSAGE: u32 = 820;
/// The message that USB is off; the numbers after the last app are taken.
pub const USB_MESSAGE: u32 = 814;
/// Add the document app that waits for a document.
pub const ASKS_MESSAGE: u32 = 815;
pub const SWITCHER: u32 = 830;
/// Add the app slot, even when a closed window leaves a gap.
pub const SWITCHER_CARD: u32 = 831;
pub const CLOSE_SWITCHER: u32 = 839;
pub const PALETTE: u32 = 840;
pub const PALETTE_FIELD: u32 = 841;
/// Add the app slot, independent of how many preceding rows match.
pub const PALETTE_ROW: u32 = 842;
/// Open again, in the window of a stopped app; the slot is added.
pub const OPEN_AGAIN: u32 = 900;
/// Controls use offsets 0–9, with 10–16 for app modifiers and navigation.
/// Printable keys retain their id across Shift and layout changes.
pub const KEY: u32 = 1000;
/// The desktop can show root, clock and status, four sticky indicators,
/// six documents, six windows, five Open again buttons, the keyboard tray and 53 app keys.
/// Search and private panels replace the desktop and have fewer keys.
pub const MAX_SHELL_NODES: usize = 3 + 4 + MAX_DOCUMENTS + 6 + 5 + 1 + 53;

fn rect(r: Rect) -> Result<sem::Rect, Error> {
    Ok(sem::Rect {
        x: u32::try_from(r.x).map_err(|_| Error::Bounds)?,
        y: u32::try_from(r.y).map_err(|_| Error::Bounds)?,
        width: r.width,
        height: r.height,
    })
}

/// `text` in two parts, because a description has a limit in bytes and a Bulgarian or
/// Greek letter takes two. The first part ends with a sentence where it can.
fn parts(text: &str) -> (&str, &str) {
    if text.len() <= sem::MAX_DESCRIPTION {
        return (text, "");
    }
    let mut end = sem::MAX_DESCRIPTION;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let start = &text[..end];
    let end = start.rfind(". ").map(|at| at + 1).or(start.rfind(' '));
    let (first, rest) = text.split_at(end.unwrap_or(start.len()));
    (first, rest.trim_start())
}

struct Out<'o, 'a> {
    nodes: &'o mut [Node<'a>],
    count: usize,
}
impl<'a> Out<'_, 'a> {
    fn push(&mut self, node: Node<'a>) -> Result<(), Error> {
        let slot = self.nodes.get_mut(self.count).ok_or(Error::Capacity)?;
        *slot = node;
        self.count += 1;
        Ok(())
    }

    fn finish(self, screen: (u32, u32)) -> Result<usize, Error> {
        sem::validate(&self.nodes[..self.count], screen).map_err(Error::Semantics)?;
        Ok(self.count)
    }

    fn keyboard(&mut self, board: Keyboard) -> Result<(), Error> {
        self.push(Node {
            id: KEYBOARD_TRAY,
            parent: if board.is_for_app() { ROOT } else { PANEL },
            role: Role::Toolbar,
            states: States::ENABLED,
            label: UI.on_screen_keyboard(),
            bounds: rect(board.bounds())?,
            ..Node::default()
        })?;
        for (key, bounds) in board.keys() {
            let (offset, label) = match key {
                Key::Hide => (0, UI.hide_keyboard()),
                Key::Device if board.is_private() => (1, UI.private_typing()),
                Key::Device => (1, UI.system_keyboard()),
                Key::Left => (2, UI.move_left()),
                Key::Right => (3, UI.move_right()),
                Key::Up => (13, UI.move_up()),
                Key::Down => (14, UI.move_down()),
                Key::Tab => (15, UI.tab_key()),
                Key::Escape => (16, UI.escape_key()),
                Key::Shift => (4, UI.shift()),
                Key::Control => (10, key.modifier_label().ok_or(Error::Unsupported)?),
                Key::Alt => (11, key.modifier_label().ok_or(Error::Unsupported)?),
                Key::Super => (12, key.modifier_label().ok_or(Error::Unsupported)?),
                Key::Backspace => (5, UI.backspace()),
                Key::Abc => (6, UI.keyboard_letters()),
                Key::Numbers => (7, UI.keyboard_numbers()),
                Key::Symbols => (8, UI.keyboard_symbols()),
                Key::Search if board.is_step() => (9, UI.setup_next()),
                Key::Search if board.is_private() => (9, UI.unlock()),
                Key::Search if board.is_for_app() => (9, UI.enter_key()),
                Key::Search => (9, UI.search()),
                Key::Text(' ') => (' ' as u32, UI.space()),
                Key::Text(ch) => (
                    ch.to_ascii_lowercase() as u32,
                    key.character().ok_or(Error::Unsupported)?,
                ),
            };
            self.push(Node {
                id: KEY + offset,
                parent: KEYBOARD_TRAY,
                role: if key == Key::Device && board.is_private() {
                    Role::Text
                } else {
                    Role::Button
                },
                states: if !board.works(key) {
                    States::default()
                } else if board.active(key) {
                    States::ENABLED | States::SELECTED
                } else {
                    States::ENABLED
                },
                label,
                bounds: rect(bounds)?,
                ..Node::default()
            })?;
        }
        Ok(())
    }
}

impl Scene {
    /// The shell's SEM1 nodes for this screen, validated against it.
    pub fn sem1_nodes<'a>(&'a self, out: &mut [Node<'a>]) -> Result<usize, Error> {
        let screen = (self.width, self.height, self.scale);
        if self.no_input().is_some() {
            let (nodes, count) = crate::no_input::semantics(self.no_input, screen);
            out.get_mut(..count)
                .ok_or(Error::Capacity)?
                .copy_from_slice(&nodes[..count]);
            sem::validate(&out[..count], (self.width, self.height)).map_err(Error::Semantics)?;
            return Ok(count);
        }
        if (self.palette_is_open()
            && (self.shell.blocks_apps() || self.notifications_are_open() || self.window_menu_is_open()))
            || self.switcher.is_some_and(|chooser| {
                chooser.pending_since.is_some() || self.shell.blocks_apps() || self.overlay_is_open()
            })
            || (self.window_menu_is_open()
                && (self.shell.blocks_apps() || !self.visible(self.window_menu_target)))
            || self.keyboard_move_is_active()
            || self.keyboard_size_is_active()
            || (self.notifications_are_open() && (self.shell.blocks_apps() || self.window_menu_is_open()))
            // `install::render::View::semantics` and `app_window::render::View::nodes` have
            // their nodes; no broker reads them yet.
            || matches!(self.shell.page(), Page::Installer | Page::AppQuestion)
        {
            return Err(Error::Unsupported);
        }
        let s = self.scale;
        let mut out = Out {
            nodes: out,
            count: 0,
        };
        out.push(Node {
            id: ROOT,
            role: Role::Window,
            states: States::ENABLED,
            label: UI.product(),
            description: crate::shell::notice().map(|[whole, _]| whole),
            bounds: rect(Rect::new(0, 0, self.width, self.height))?,
            ..Node::default()
        })?;
        out.push(Node {
            id: CLOCK,
            parent: ROOT,
            role: Role::Timer,
            label: if self.shell.blocks_apps() {
                self.shell.clock()
            } else {
                self.shell.named_clock()
            },
            description: (!self.shell.blocks_apps() && self.shell.clock_valid())
                .then(|| self.shell.orbit_date()),
            bounds: rect(self.clock_bounds())?,
            ..Node::default()
        })?;
        for (stay, name, bounds) in self.sticky_keys() {
            let index = NAMES.iter().position(|&known| known == name).unwrap_or(0);
            out.push(Node {
                id: STICKY + index as u32,
                parent: ROOT,
                role: Role::Status,
                label: name,
                description: Some(if stay == Stay::Locked {
                    UI.sticky_locked()
                } else {
                    UI.sticky_once()
                }),
                bounds: rect(bounds)?,
                live: Live::Polite,
                ..Node::default()
            })?;
        }
        let shell = &self.shell;
        if let Some(chooser) = self.switcher {
            out.push(Node {
                id: SWITCHER,
                parent: ROOT,
                role: Role::Dialog,
                states: if chooser.selected.is_none() {
                    States::ENABLED | States::MODAL | States::FOCUSED
                } else {
                    States::ENABLED | States::MODAL
                },
                label: chooser.heading(),
                description: Some(chooser.hint()),
                bounds: rect(self.switcher_bounds())?,
                ..Node::default()
            })?;
            // Only shell-owned labels. No preview pixels or document titles.
            for index in 0..self.active_count {
                let card = self.switcher_card(index);
                if card.width == 0 {
                    continue;
                }
                out.push(Node {
                    id: SWITCHER_CARD + index as u32,
                    parent: SWITCHER,
                    role: Role::Button,
                    states: if chooser.selected == Some(index) {
                        States::ENABLED | States::SELECTED | States::FOCUSED
                    } else {
                        States::ENABLED
                    },
                    label: app_name(index),
                    description: Some(chooser.status(index, self)),
                    bounds: rect(card)?,
                    ..Node::default()
                })?;
            }
            if let Some(close) = self.switcher_close_button() {
                out.push(Node {
                    id: CLOSE_SWITCHER,
                    parent: SWITCHER,
                    role: Role::Button,
                    states: States::ENABLED,
                    label: UI.close(),
                    bounds: rect(close)?,
                    ..Node::default()
                })?;
            }
        } else if self.palette_is_open() {
            let panel = self.palette_bounds();
            out.push(Node {
                id: PALETTE,
                parent: ROOT,
                role: Role::Dialog,
                states: States::ENABLED | States::MODAL,
                label: UI.resume_work(),
                description: Some(UI.esc_back()),
                bounds: rect(panel)?,
                ..Node::default()
            })?;
            let query = self.palette_query();
            let end = query.len() as u32;
            out.push(Node {
                id: PALETTE_FIELD,
                parent: PALETTE,
                role: Role::TextField,
                states: States::ENABLED | States::FOCUSED,
                label: UI.find_window(),
                description: Some(if self.first_palette_match().is_none() {
                    UI.no_matching_window()
                } else {
                    UI.choose_window()
                }),
                value: Some(query),
                selection: Some((end, end)),
                bounds: rect(self.palette_field(panel))?,
                ..Node::default()
            })?;
            for (index, label) in work_names().into_iter().take(self.active_count).enumerate() {
                let Some(row) = self.palette_row(index) else {
                    continue;
                };
                out.push(Node {
                    id: PALETTE_ROW + index as u32,
                    parent: PALETTE,
                    role: Role::Button,
                    states: if self.palette_selected() == Some(index) {
                        States::ENABLED | States::SELECTED
                    } else {
                        States::ENABLED
                    },
                    label,
                    bounds: rect(row)?,
                    ..Node::default()
                })?;
            }
        } else if self.window_menu_is_open() {
            // The menu owns focus even over the fallback of a stopped app.
            out.push(Node {
                id: WINDOW_MENU,
                parent: ROOT,
                role: Role::Dialog,
                states: States::ENABLED | States::MODAL,
                label: UI.menu(),
                description: Some(app_name(self.window_menu_target)),
                bounds: rect(self.window_menu_bounds())?,
                ..Node::default()
            })?;
            for (index, (label, description, enabled)) in self.window_menu_labels().enumerate() {
                let mut states = if enabled {
                    States::ENABLED
                } else {
                    States::NONE
                };
                if index == self.window_menu_selected {
                    states = states | States::FOCUSED;
                }
                out.push(Node {
                    id: if let Some((other, above)) = self.menu_pair(index) {
                        WINDOW_MENU_PAIR + 2 * other as u32 + u32::from(above)
                    } else {
                        match self.menu_action(index) {
                            5 => WINDOW_MENU_SWAP,
                            6 => WINDOW_MENU_CHOOSE,
                            action => WINDOW_MENU_ITEM + action as u32,
                        }
                    },
                    parent: WINDOW_MENU,
                    role: Role::MenuItem,
                    states,
                    label,
                    description,
                    bounds: rect(self.window_menu_row(index))?,
                    ..Node::default()
                })?;
            }
            for (index, (label, area)) in self.window_menu_hints().enumerate() {
                out.push(Node {
                    id: WINDOW_MENU_HINT + index as u32,
                    parent: WINDOW_MENU,
                    role: Role::Text,
                    label,
                    bounds: rect(area)?,
                    ..Node::default()
                })?;
            }
        } else if self.notifications_are_open() {
            let close = self.notification_close_has_focus();
            out.push(Node {
                id: NOTIFICATIONS,
                parent: ROOT,
                role: Role::Dialog,
                states: States::ENABLED | States::MODAL,
                label: UI.system_notifications(),
                description: Some(self.notification_hint()),
                value: (!self.notification_is_present()).then_some(UI.no_notifications()),
                bounds: rect(self.notifications_bounds())?,
                ..Node::default()
            })?;
            let button = |id, label, focused, bounds, described_by| Node {
                id,
                parent: NOTIFICATIONS,
                role: Role::Button,
                states: if focused {
                    States::ENABLED | States::FOCUSED
                } else {
                    States::ENABLED
                },
                label,
                bounds,
                described_by,
                ..Node::default()
            };
            out.push(button(
                CLOSE_NOTIFICATIONS,
                UI.close(),
                close,
                rect(self.notification_close_button())?,
                None,
            ))?;
            if let Some(bounds) = self.notification_next_button() {
                out.push(button(
                    NEXT_NOTIFICATION,
                    UI.setup_next(),
                    false,
                    rect(bounds)?,
                    None,
                ))?;
            }
            let mut selected = None;
            for (area, notice) in self.visible_notices() {
                // The number after the last app is that of the switcher, so the message
                // about a lost change has the free one before the clipboard.
                let id = match notice.source {
                    super::notices::USB_OFF => USB_MESSAGE,
                    source @ super::notices::ASKS.. => ASKS_MESSAGE + source - super::notices::ASKS,
                    source => MESSAGE + source % super::notices::LOST_CHANGE,
                };
                let mut states = States::ENABLED;
                if notice.selected {
                    states = states | States::SELECTED;
                    selected = Some(id);
                }
                out.push(Node {
                    id,
                    parent: NOTIFICATIONS,
                    role: Role::ListItem,
                    states,
                    label: notice.from,
                    description: Some(notice.text),
                    bounds: rect(area)?,
                    ..Node::default()
                })?;
            }
            if self.notification_is_present() {
                out.push(button(
                    DISMISS,
                    self.notification_action(),
                    !close,
                    rect(self.notification_dismiss_button())?,
                    selected,
                ))?;
            }
        } else if !shell.blocks_apps() {
            out.push(Node {
                id: HEADER_STATUS,
                parent: ROOT,
                role: Role::Status,
                label: self.header_status(),
                bounds: rect(self.clipboard_notice_bounds())?,
                live: Live::Polite,
                ..Node::default()
            })?;
            for &index in self.stacking_order() {
                if !self.visible(index) {
                    continue;
                }
                out.push(Node {
                    id: FRAME + index as u32,
                    parent: ROOT,
                    role: Role::Window,
                    states: if self.retired[index] {
                        States::NONE
                    } else {
                        States::ENABLED
                    },
                    label: work_names()[index],
                    description: Some(shell.run_status(index).unwrap_or(app_name(index))),
                    bounds: rect(self.frame(index))?,
                    ..Node::default()
                })?;
                if let Some(button) = self.open_button(index) {
                    out.push(Node {
                        id: OPEN_AGAIN + index as u32,
                        parent: FRAME + index as u32,
                        role: Role::Button,
                        states: if self.focused == index {
                            States::ENABLED | States::FOCUSED
                        } else {
                            States::ENABLED
                        },
                        label: UI.app_open_again(),
                        description: Some(UI.app_loss()),
                        bounds: rect(button)?,
                        ..Node::default()
                    })?;
                }
            }
            // It lies over the dock, so nothing there can be used meanwhile.
            if let Some(board) = shell.keyboard(self.width, self.height, s) {
                out.keyboard(board)?;
                return out.finish((self.width, self.height));
            }
            let actions = shell.desktop_actions(self.width, self.height, s);
            if let Some((label, bounds, _)) = shell.desktop_date(&actions, s) {
                out.push(Node {
                    id: DESKTOP_DATE,
                    parent: ROOT,
                    role: Role::Text,
                    label,
                    bounds: rect(bounds)?,
                    ..Node::default()
                })?;
            }
            for (id, line) in (892..).zip(self.today_lines()) {
                if let Some((label, area)) = line {
                    out.push(Node {
                        id,
                        parent: ROOT,
                        role: Role::Text,
                        label,
                        bounds: rect(area)?,
                        ..Node::default()
                    })?;
                }
            }
            let (third, work) = if actions[2]
                .as_ref()
                .is_some_and(|a| a.id == crate::shell::OPEN_WINDOWS)
            {
                (890, RESTORE_DESKTOP)
            } else {
                (RESTORE_DESKTOP, 890)
            };
            for (id, action) in [DESKTOP_SEARCH, DESKTOP_FILES, third]
                .into_iter()
                .chain((DESKTOP_MODES..).take(3))
                .chain([work, 891])
                .chain((DESKTOP_DOCUMENT..).take(MAX_DOCUMENTS))
                .chain(DESKTOP_WINDOW..)
                .zip(actions)
            {
                let Some(action) = action else {
                    continue;
                };
                out.push(Node {
                    id,
                    parent: ROOT,
                    role: Role::Button,
                    states: {
                        let mut states = States::ENABLED;
                        if shell.desktop_focus == Some(action.id) {
                            states = states | States::FOCUSED;
                        }
                        if shell.selected_desktop_mode(action.id) {
                            states = states | States::SELECTED;
                        }
                        states
                    },
                    label: action.label,
                    description: Some(action.description),
                    bounds: rect(action.bounds)?,
                    ..Node::default()
                })?;
            }
            let orbit = self.orbit();
            let dock = orbit.bar;
            out.push(Node {
                id: DOCK,
                parent: ROOT,
                role: Role::Toolbar,
                label: UI.orbit(),
                states: States::ENABLED,
                bounds: rect(dock)?,
                ..Node::default()
            })?;
            out.push(Node {
                id: DOCK_ITEM + 2,
                parent: DOCK,
                role: Role::Button,
                states: States::ENABLED,
                label: UI.search(),
                bounds: rect(orbit.search)?,
                ..Node::default()
            })?;
            out.push(Node {
                id: DESKTOP,
                parent: DOCK,
                role: Role::Button,
                states: if !shell.has_desktop_windows() {
                    States::SELECTED
                } else if shell.hidden[self.focused] || shell.closed[self.focused] {
                    States::ENABLED | States::SELECTED
                } else {
                    States::ENABLED
                },
                label: UI.desktop(),
                description: Some("Super+D"),
                bounds: rect(orbit.desktop)?,
                ..Node::default()
            })?;
            for index in 0..self.active_count {
                if shell.closed[index] {
                    continue;
                }
                let active = self.focused == index && !shell.hidden[index];
                out.push(Node {
                    id: if index < 2 {
                        DOCK_ITEM + index as u32
                    } else {
                        EXTRA_DOCK_ITEM + (index - 2) as u32
                    },
                    parent: DOCK,
                    role: Role::Button,
                    states: if active {
                        States::ENABLED | States::SELECTED
                    } else {
                        States::ENABLED
                    },
                    label: app_name(index),
                    bounds: rect(orbit.app(index))?,
                    ..Node::default()
                })?;
            }
            out.push(Node {
                id: LAUNCHER,
                parent: DOCK,
                role: Role::Button,
                states: States::ENABLED,
                label: UI.menu(),
                description: Some("Super+A"),
                bounds: rect(orbit.menu)?,
                ..Node::default()
            })?;
            out.push(Node {
                id: SYSTEM,
                parent: DOCK,
                role: Role::Button,
                states: States::ENABLED,
                label: UI.settings(),
                bounds: rect(orbit.settings)?,
                ..Node::default()
            })?;
            if orbit.windows.width != 0 {
                out.push(Node {
                    id: WINDOWS,
                    parent: DOCK,
                    role: Role::Button,
                    states: States::ENABLED,
                    label: UI.windows(),
                    value: Some(orbit.window_count()),
                    description: Some("Super+Tab"),
                    bounds: rect(orbit.windows)?,
                    ..Node::default()
                })?;
            }
            if orbit.keyboard.width != 0 {
                out.push(Node {
                    id: KEYBOARD,
                    parent: DOCK,
                    role: Role::Button,
                    states: States::ENABLED,
                    label: UI.on_screen_keyboard(),
                    bounds: rect(orbit.keyboard)?,
                    ..Node::default()
                })?;
            }
            out.push(Node {
                id: QUICK,
                parent: DOCK,
                role: Role::Button,
                states: States::ENABLED,
                label: UI.quick_controls(),
                description: Some("Super+S"),
                bounds: rect(orbit.quick)?,
                ..Node::default()
            })?;
            out.push(Node {
                id: POWER,
                parent: DOCK,
                role: Role::Button,
                states: States::ENABLED,
                label: UI.power(),
                description: Some(UI.session()),
                bounds: rect(orbit.power)?,
                ..Node::default()
            })?;
        } else {
            let panel = shell.panel(self.width, self.height, s);
            let lock = shell.page() == Page::Lock;
            let detail = shell.detail();
            let (first, more) = parts(detail);
            let quantum_status = shell.page() == Page::Launcher
                && !detail.is_empty()
                && detail != UI.launcher_hint();
            out.push(Node {
                id: PANEL,
                parent: ROOT,
                role: Role::Dialog,
                states: States::ENABLED | States::MODAL,
                label: match (lock, shell.clock_valid()) {
                    (true, true) => shell.clock(),
                    (true, false) => UI.lock_welcome(),
                    (false, _) => shell.heading(),
                },
                description: Some(first)
                    .filter(|d| !lock && !quantum_status && !shell.says_above() && !d.is_empty()),
                bounds: rect(shell.visible_panel(panel))?,
                ..Node::default()
            })?;
            if !lock && !quantum_status && !shell.says_above() && !more.is_empty() {
                out.push(Node {
                    id: PANEL_MORE,
                    parent: PANEL,
                    role: Role::Text,
                    label: more,
                    bounds: rect(shell.visible_panel(panel))?,
                    ..Node::default()
                })?;
            }
            if quantum_status {
                out.push(Node {
                    id: QUANTUM_STATUS,
                    parent: PANEL,
                    role: Role::Status,
                    label: detail,
                    bounds: rect(shell.menu_detail_bounds(panel, s))?,
                    live: Live::Polite,
                    ..Node::default()
                })?;
            }
            for (line, label) in shell.lines().into_iter().enumerate() {
                if !label.is_empty() {
                    let caps_lock = shell.page() == Page::Auth && line == 0;
                    out.push(Node {
                        id: REQUEST + line as u32,
                        parent: PANEL,
                        role: if caps_lock { Role::Status } else { Role::Text },
                        live: if caps_lock { Live::Polite } else { Live::Off },
                        label,
                        bounds: rect(shell.line_bounds(line, panel, s))?,
                        ..Node::default()
                    })?;
                }
            }
            if let Some(card) = shell.update_card(self.width, self.height, s) {
                out.push(Node {
                    id: UPDATE,
                    parent: PANEL,
                    role: Role::Group,
                    label: UI.after_update_group(),
                    bounds: rect(card.bounds)?,
                    ..Node::default()
                })?;
                let texts = crate::shell::update_texts();
                for (line, (label, ..)) in texts.into_iter().enumerate() {
                    out.push(Node {
                        id: UPDATE + 1 + line as u32,
                        parent: UPDATE,
                        role: Role::Text,
                        label,
                        bounds: rect(card.lines[line])?,
                        ..Node::default()
                    })?;
                }
            }
            let notice = |out: &mut Out<'_, 'a>| -> Result<(), Error> {
                if !shell.notice_line().is_empty() {
                    let bounds = rect(shell.notice_bounds(panel, s))?;
                    // Live text is announced on change, so the seconds stay outside it.
                    let counting = shell.counting_down();
                    if counting {
                        out.push(Node {
                            id: COUNTDOWN,
                            parent: PANEL,
                            role: Role::Timer,
                            label: shell.notice_line(),
                            bounds,
                            ..Node::default()
                        })?;
                    }
                    out.push(Node {
                        id: NOTICE,
                        parent: PANEL,
                        role: Role::Status,
                        label: if counting {
                            UI.sign_in_paused()
                        } else {
                            shell.notice_line()
                        },
                        bounds,
                        live: Live::Polite,
                        described_by: counting.then_some(COUNTDOWN),
                        ..Node::default()
                    })?;
                }
                Ok(())
            };
            if shell.tells_choice() {
                // What the choice below is about comes before it.
                notice(&mut out)?;
            }
            for (index, control) in shell
                .controls(self.width, self.height, s)
                .into_iter()
                .flatten()
                .enumerate()
            {
                // Keep the original indices as pages turn. Offscreen rows have no hit target.
                if shell.page() == Page::Settings && control.bounds.width == 0 {
                    continue;
                }
                let field = shell.field(index);
                let mut states = if shell.enabled(index) {
                    States::ENABLED
                } else {
                    States::NONE
                };
                if index == shell.focus() {
                    states = states | States::FOCUSED;
                }
                if shell.page() == Page::Settings
                    && matches!(
                        crate::settings::Target::from_action(control.action),
                        Some(
                            crate::settings::Target::Pin(_)
                                | crate::settings::Target::Motion
                                | crate::settings::Target::StopMotion
                        )
                    )
                    && control.icon == nieuw_os_graphics::Icon::Check
                {
                    states = states | States::PRESSED;
                }
                if shell.selected_result(index)
                    || shell.chosen_keys(control.action)
                    || shell.chosen_language(control.action)
                {
                    states = states | States::SELECTED;
                }
                if shell.reveals(index) == Some(true) {
                    states = states | States::PRESSED;
                }
                // INV-7: a secret field exposes neither value nor length.
                if let Some(Field::Secure { filled }) = field {
                    states = states | States::SENSITIVE;
                    if filled {
                        states = states | States::HAS_CONTENT;
                    }
                }
                out.push(Node {
                    id: shell.control_id(index),
                    parent: PANEL,
                    role: match field {
                        Some(Field::Text(_)) => Role::TextField,
                        Some(Field::Secure { .. }) => Role::SecureTextField,
                        None => Role::Button,
                    },
                    states,
                    label: control.label,
                    live: if control.action == crate::shell::EXTEND
                        && matches!(shell.page(), Page::RecoveryKey | Page::RecoveryCopy)
                    {
                        Live::Polite
                    } else {
                        Live::Off
                    },
                    value: match field {
                        Some(Field::Text(value)) => Some(value),
                        _ => None,
                    },
                    description: shell.described(&control),
                    described_by: (shell.tells_choice() && index == shell.focus())
                        .then_some(NOTICE),
                    bounds: rect(control.bounds)?,
                    ..Node::default()
                })?;
            }
            if shell.page() == Page::Search {
                out.push(Node {
                    id: SEARCH_CLOSE,
                    parent: PANEL,
                    role: Role::Button,
                    states: States::ENABLED,
                    label: UI.close(),
                    bounds: rect(crate::shell::search_close(panel, s))?,
                    ..Node::default()
                })?;
            }
            if let Some(board) = shell.keyboard(self.width, self.height, s) {
                out.keyboard(board)?;
            }
            if !shell.tells_choice() {
                notice(&mut out)?;
            }
        }
        out.finish((self.width, self.height))
    }

    /// The view for assistive technology in an open session. Nothing while another page
    /// covers the desktop, and nothing while the screen shows what `sem1_nodes` cannot
    /// describe.
    #[cfg(any(test, feature = "sign-in"))]
    pub fn session_view(&self, out: &mut [u8]) -> Option<usize> {
        if !session_page(self.shell.page()) {
            return None;
        }
        self.sem1_encode(out).ok()
    }
    /// The screen shows its lock page before the kernel has locked the session. From then on
    /// nothing is left of a view from before, also not for its later pieces.
    #[cfg(any(test, feature = "sign-in"))]
    pub fn cover_view(&self, views: &mut Views) {
        if !session_page(self.shell.page()) {
            views.clear();
        }
    }
    /// The view of this desktop, or `window` when the reader asks for that.
    #[cfg(any(test, feature = "sign-in"))]
    pub fn answer_reader(
        &self,
        views: &mut Views,
        sender: u64,
        request: &[u8],
        asked: Option<[u64; 5]>,
        window: Option<view::Window>,
    ) -> Option<([u8; view::MESSAGE], usize)> {
        self.cover_view(views);
        let asked = asked.filter(|_| session_page(self.shell.page()));
        // Only a TEST build has a tree of a window; the product refuses the question.
        if cfg!(any(test, feature = "app-trees")) && view::asks_window(request) {
            return view::answer_window(sender, request, asked, window);
        }
        views.answer(sender, request, asked, |out| self.session_view(out))
    }

    /// Encodes the shell's SEM1 snapshot body into `out`; returns its length.
    pub fn sem1_encode(&self, out: &mut [u8]) -> Result<usize, Error> {
        let mut nodes = [Node::default(); MAX_SHELL_NODES];
        let count = self.sem1_nodes(&mut nodes)?;
        sem::encode(&nodes[..count], (self.width, self.height), out).map_err(Error::Semantics)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_description_becomes_two_parts_without_losing_a_word() {
        assert_eq!(parts("Short. Text."), ("Short. Text.", ""));
        let sentence = "Αυτό είναι το αντίγραφο ανάκτησης. ";
        for text in [sentence.repeat(6), "λέξη ".repeat(40), "λ".repeat(200)] {
            let text = text.trim_end();
            let (first, rest) = parts(text);
            assert!(first.len() <= sem::MAX_DESCRIPTION && rest.len() <= sem::MAX_LABEL);
            let joined = [first, rest].concat();
            assert_eq!(joined.replace(' ', ""), text.replace(' ', ""));
            assert_eq!(first.ends_with('.'), text.contains('.'));
        }
    }
}
