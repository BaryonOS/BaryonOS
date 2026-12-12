//! SEM1 tree of the trusted shell (U04 slice S2): header, dock, window frames
//! and shell pages, from the same state `render_reference` draws.
//!
//! Pure data: publishes nothing and grants nothing; composing app trees into a
//! session view is slice S3. Invariants:
//! - Ids are fixed per shell element, so one element keeps its id.
//! - Shell nodes advertise no action: there is no ACT path for trusted shell
//!   nodes before S3, and advertising one would promise input nobody checks.
//! - A workspace overlay this producer does not model (palette, switcher,
//!   window menu, notifications panel, keyboard move) refuses the whole tree
//!   instead of describing a screen without the overlay that is on top.
//! - Rectangles come from the drawing code; one outside the screen is refused,
//!   never clamped.
use super::{app_name, Scene, WORK_NAMES};
use crate::shell::{Field, Page, DOCK_ITEMS, DOCK_LAUNCHER};
use nieuw_os_graphics::{Font, Rect, Size, Weight};
use ui_core::semantics::{self as sem, Live, Node, Role, States};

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
pub const PANEL: u32 = 30;
/// Panel control `i` is `CONTROL + i`.
pub const CONTROL: u32 = 40;
pub const NOTICE: u32 = 50;
/// Information line `i` of the panel (capability request, onboarding) is `REQUEST + i`.
pub const REQUEST: u32 = 60;
/// Most nodes this producer emits.
pub const MAX_SHELL_NODES: usize = 48;

fn rect(r: Rect) -> Result<sem::Rect, Error> {
    Ok(sem::Rect {
        x: u32::try_from(r.x).map_err(|_| Error::Bounds)?,
        y: u32::try_from(r.y).map_err(|_| Error::Bounds)?,
        width: r.width,
        height: r.height,
    })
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
}

impl Scene {
    /// The shell's SEM1 nodes for this screen, validated against it.
    pub fn sem1_nodes<'a>(&'a self, out: &mut [Node<'a>]) -> Result<usize, Error> {
        if self.palette_is_open()
            || self.switcher_is_open()
            || self.window_menu_is_open()
            || self.keyboard_move_is_active()
            || self.notifications_are_open()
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
            label: "Baryon OS",
            bounds: rect(Rect::new(0, 0, self.width, self.height))?,
            ..Node::default()
        })?;
        out.push(Node {
            id: CLOCK,
            parent: ROOT,
            role: Role::Timer,
            label: self.shell.clock(),
            bounds: rect(self.clock_bounds())?,
            ..Node::default()
        })?;
        let shell = &self.shell;
        if !shell.blocks_apps() {
            out.push(Node {
                id: HEADER_STATUS,
                parent: ROOT,
                role: Role::Status,
                label: if self.notification_is_present() {
                    self.clipboard_notice.label()
                } else {
                    "Meldingen · Alt+N"
                },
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
                    label: WORK_NAMES[index],
                    description: Some(app_name(index)),
                    bounds: rect(self.frame(index))?,
                    ..Node::default()
                })?;
            }
            let dock = self.dock();
            out.push(Node {
                id: DOCK,
                parent: ROOT,
                role: Role::Toolbar,
                states: States::ENABLED,
                bounds: rect(dock)?,
                ..Node::default()
            })?;
            for (x, width, label, _, index) in DOCK_ITEMS {
                if index < 2 && shell.closed[index] {
                    continue;
                }
                // Index 2 identifies the fixed Search control, even when the
                // boot manifest also contains application slot 2.
                let active = index < 2 && self.focused == index && !shell.hidden[index];
                out.push(Node {
                    id: DOCK_ITEM + index as u32,
                    parent: DOCK,
                    role: Role::Button,
                    states: if active {
                        States::ENABLED | States::SELECTED
                    } else {
                        States::ENABLED
                    },
                    label,
                    bounds: rect(Rect::new(
                        x * s as i32,
                        dock.y + 8 * s as i32,
                        width * s,
                        48 * s,
                    ))?,
                    ..Node::default()
                })?;
            }
            let (x, width) = DOCK_LAUNCHER;
            out.push(Node {
                id: LAUNCHER,
                parent: DOCK,
                role: Role::Button,
                states: States::ENABLED,
                label: "Apps",
                description: Some("Super+A"),
                bounds: rect(Rect::new(
                    x * s as i32,
                    dock.y + 8 * s as i32,
                    width * s,
                    48 * s,
                ))?,
                ..Node::default()
            })?;
            // The drawn label has no box; its hit region is the right dock end.
            out.push(Node {
                id: SYSTEM,
                parent: DOCK,
                role: Role::Button,
                states: States::ENABLED,
                label: "Systeem",
                bounds: rect(Rect::new(
                    (self.width - 180 * s) as i32,
                    dock.y,
                    180 * s,
                    dock.height,
                ))?,
                ..Node::default()
            })?;
        } else {
            let panel = shell.panel(self.width, self.height, s);
            let lock = shell.page() == Page::Lock;
            out.push(Node {
                id: PANEL,
                parent: ROOT,
                role: Role::Dialog,
                states: States::ENABLED | States::MODAL,
                label: match (lock, shell.clock_valid()) {
                    (true, true) => shell.clock(),
                    (true, false) => "Welkom",
                    (false, _) => shell.heading(),
                },
                description: Some(shell.detail()).filter(|d| !lock && !d.is_empty()),
                bounds: rect(panel)?,
                ..Node::default()
            })?;
            let body = Font::new(Size::Body, Weight::Regular, s == 2);
            for (line, label) in shell.lines().into_iter().enumerate() {
                if !label.is_empty() {
                    out.push(Node {
                        id: REQUEST + line as u32,
                        parent: PANEL,
                        role: Role::Text,
                        label,
                        bounds: rect(Rect::new(
                            panel.x + 28 * s as i32,
                            panel.y + (120 + line as i32 * 34) * s as i32,
                            panel.width - 56 * s,
                            body.height(),
                        ))?,
                        ..Node::default()
                    })?;
                }
            }
            for (index, control) in shell
                .controls(self.width, self.height, s)
                .into_iter()
                .flatten()
                .enumerate()
            {
                let field = shell.field(index);
                let mut states = States::ENABLED;
                if index == shell.focus() {
                    states = states | States::FOCUSED;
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
                    value: match field {
                        Some(Field::Text(value)) => Some(value),
                        _ => None,
                    },
                    bounds: rect(control.bounds)?,
                    ..Node::default()
                })?;
            }
            if !shell.notice().is_empty() {
                let small = Font::new(Size::Small, Weight::Regular, s == 2);
                out.push(Node {
                    id: NOTICE,
                    parent: PANEL,
                    role: Role::Status,
                    label: shell.notice(),
                    bounds: rect(Rect::new(
                        panel.x + 28 * s as i32,
                        panel.y + panel.height as i32 - 22 * s as i32,
                        panel.width - 56 * s,
                        small.height(),
                    ))?,
                    live: Live::Polite,
                    ..Node::default()
                })?;
            }
        }
        let count = out.count;
        sem::validate(&out.nodes[..count], (self.width, self.height)).map_err(Error::Semantics)?;
        Ok(count)
    }

    /// Encodes the shell's SEM1 snapshot body into `out`; returns its length.
    pub fn sem1_encode(&self, out: &mut [u8]) -> Result<usize, Error> {
        let mut nodes = [Node::default(); MAX_SHELL_NODES];
        let count = self.sem1_nodes(&mut nodes)?;
        sem::encode(&nodes[..count], (self.width, self.height), out).map_err(Error::Semantics)
    }
}
