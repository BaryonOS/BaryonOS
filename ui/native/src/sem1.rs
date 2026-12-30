//! SEM1 producer for the Materiaal semantic tree (U04 slice S2).
//!
//! Maps the existing [`SemanticNode`] tree of one [`View`] to SEM1 nodes and
//! encodes them with `ui_core::semantics`. Pure data: this publishes nothing,
//! grants no capability and is not the native SEM1 channel (slice S3).
//!
//! Invariants:
//! - Ids are a fixed function of [`SemanticId`], never zero, so one control
//!   keeps its id across generations; [`resolve`] maps an id back only through
//!   the tree of the current view, so an id from another tree does not resolve.
//! - The VM desktop password field is a `secure-text-field` with `sensitive`;
//!   only `has-content` says whether it holds input (INV-7). Its bytes, length
//!   and characters never reach a SEM1 node, and it advertises no `set-value`
//!   until the S3 provenance rules exist (fail closed).
//! - A value longer than `MAX_VALUE` is exposed as a bounded window around the
//!   caret and loses `set-value`, because setting it would replace the whole
//!   value the reader never saw.
//! - Every produced tree passes the SEM1 validator; nothing is clamped to pass.
use crate::{
    controller::View,
    render::{Error as RenderError, Frame, Role, SemanticId, SemanticNode, MAX_SEMANTIC_NODES},
};
use ui_core::semantics::{self as sem, Actions, Live, States, MAX_VALUE};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Render(RenderError),
    Semantics(sem::Error),
}

const fn tag(kind: u32, payload: u32) -> u32 {
    kind << 24 | (payload & 0x00ff_ffff)
}

/// Stable SEM1 id of a Materiaal semantic id. The tag byte is never zero.
pub fn id(id: SemanticId) -> u32 {
    use SemanticId as S;
    match id {
        S::Window => tag(1, 0),
        S::Empty => tag(2, 0),
        S::Heading => tag(3, 0),
        S::NewDocument => tag(4, 0),
        S::Refresh => tag(5, 0),
        S::MaterialList => tag(6, 0),
        S::PreviousPage => tag(7, 0),
        S::NextPage => tag(8, 0),
        S::Back => tag(9, 0),
        S::Save => tag(10, 0),
        S::Document => tag(11, 0),
        S::DocumentTool => tag(12, 0),
        S::DocumentMenu => tag(13, 0),
        S::DocumentMenuDialog => tag(14, 0),
        S::SelectAll => tag(15, 0),
        S::CancelDocumentMenu => tag(16, 0),
        S::CloseDialog => tag(17, 0),
        S::SaveAndBack => tag(18, 0),
        S::KeepEditing => tag(19, 0),
        S::Discard => tag(20, 0),
        S::LibrarySearch => tag(21, 0),
        S::CollectionFilter => tag(22, 0),
        S::Rename => tag(23, 0),
        S::Organize => tag(24, 0),
        S::History => tag(25, 0),
        S::FormInput => tag(26, 0),
        S::FormConfirm => tag(27, 0),
        S::FormCancel => tag(28, 0),
        S::RestoreHistory => tag(29, 0),
        S::KeepMine => tag(43, 0),
        S::UseStored => tag(44, 0),
        S::HistoryPreview => tag(30, 0),
        S::Status => tag(31, 0),
        #[cfg(not(target_os = "none"))]
        S::Desktop(target) => tag(32, target as u32),
        // shortcut: the low 24 bits of the volume object slot; slots are far
        // below 2^24 today. A collision is refused as a duplicate id (fail
        // closed), never merged; widen the id when objects can exceed it.
        S::Object(object) => tag(33, object as u32),
        S::CollectionSlot(slot) => tag(34, slot as u32),
        S::FilterSlot(slot) => tag(35, slot as u32),
        S::HistoryVersion(slot) => tag(36, slot as u32),
        S::RecentlyDeleted => tag(37, 0),
        // Same low-24-bit shortcut as `Object`.
        S::DeletedItem(object) => tag(38, object as u32),
        S::DeleteDocument => tag(39, 0),
        S::RestoreDeleted => tag(40, 0),
        S::OpenDocument => tag(41, 0),
        S::Comparison(part) => tag(42, part as u32),
        S::OpenInSheets => tag(45, 0),
        S::PurgeAll => tag(46, 0),
        S::DuplicateDocument => tag(47, 0),
        S::Documents => tag(48, 0),
    }
}

fn floor_boundary(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// Byte range of at most `MAX_VALUE` bytes around `caret`, on character
/// boundaries.
fn window(text: &str, caret: usize) -> (usize, usize) {
    if text.len() <= MAX_VALUE {
        return (0, text.len());
    }
    let first = caret
        .saturating_sub(MAX_VALUE / 2)
        .min(text.len() - MAX_VALUE);
    let start = floor_boundary(text, first);
    (start, floor_boundary(text, start + MAX_VALUE))
}

fn convert<'a>(node: &SemanticNode<'a>) -> Result<sem::Node<'a>, sem::Error> {
    // A property of the node, not one fixed id (B on #829, n1).
    let secure = node.masked.is_some();
    let role = match node.role {
        Role::Window => sem::Role::Window,
        Role::Heading => sem::Role::Heading,
        Role::List => sem::Role::List,
        Role::Button => sem::Role::Button,
        Role::ListItem => sem::Role::ListItem,
        Role::Text => sem::Role::Text,
        Role::TextEditor if secure => sem::Role::SecureTextField,
        Role::TextEditor => sem::Role::TextEditor,
        Role::Status => sem::Role::Status,
        Role::Dialog => sem::Role::Dialog,
    };
    let mut states = States::NONE;
    for (set, state) in [
        (node.focused, States::FOCUSED),
        (node.enabled, States::ENABLED),
        (node.read_only, States::READ_ONLY),
        (secure, States::SENSITIVE),
        (node.masked == Some(true), States::HAS_CONTENT),
    ] {
        if set {
            states = states | state;
        }
    }
    let mut actions = Actions::NONE;
    if node.actions.activate {
        actions = actions | Actions::ACTIVATE;
    }
    let mut value = node.value.filter(|_| !secure);
    let mut selection = None;
    if let Some(text) = value {
        let (anchor, caret) = node.selection.unwrap_or((text.len(), text.len()));
        let (start, end) = window(text, caret);
        let set_value = node.actions.set_value && end - start == text.len();
        if set_value {
            actions = actions | Actions::SET_VALUE;
        }
        value = Some(&text[start..end]);
        if node.selection.is_some() {
            let local = |offset: usize| {
                u32::try_from(offset.clamp(start, end) - start).map_err(|_| sem::Error::Selection)
            };
            selection = Some((local(anchor.min(caret))?, local(anchor.max(caret))?));
        }
    } else if node.actions.set_value && !secure {
        // Fail closed (B on #812): no AT set-value on a secure field until the
        // S3 provenance rules exist; the field shows only has-content.
        actions = actions | Actions::SET_VALUE;
    }
    let range = match node.progress {
        Some((completed, total)) => {
            let wide = |v: usize| i64::try_from(v).map_err(|_| sem::Error::Range);
            Some((wide(completed)?, 0, wide(total)?))
        }
        None => None,
    };
    Ok(sem::Node {
        id: id(node.id),
        parent: node.parent.map_or(0, id),
        role,
        states,
        actions,
        label: node.label,
        value,
        bounds: sem::Rect {
            x: node.bounds.x,
            y: node.bounds.y,
            width: node.bounds.width,
            height: node.bounds.height,
        },
        selection,
        range,
        live: if node.id == SemanticId::Status {
            Live::Polite
        } else {
            Live::Off
        },
        ..sem::Node::default()
    })
}

/// SEM1 nodes of `view`, validated against its surface. `scratch` receives the
/// Materiaal tree; entry `i` of `out` corresponds to entry `i` of `scratch`.
pub fn nodes<'a>(
    view: View<'a>,
    scratch: &mut [SemanticNode<'a>],
    out: &mut [sem::Node<'a>],
) -> Result<usize, Error> {
    let count = Frame::new(view).semantics(scratch).map_err(Error::Render)?;
    let out = out
        .get_mut(..count)
        .ok_or(Error::Semantics(sem::Error::Capacity))?;
    for (slot, node) in out.iter_mut().zip(&scratch[..count]) {
        *slot = convert(node).map_err(Error::Semantics)?;
        // Tab moves focus independently of the version being previewed.
        if node.id == SemanticId::HistoryVersion(view.workspace.selected_history()) {
            slot.states = slot.states | States::SELECTED;
        }
    }
    sem::validate(out, surface(&view)).map_err(Error::Semantics)?;
    Ok(count)
}

/// (width, height) of the surface the tree describes, in physical pixels.
pub fn surface(view: &View<'_>) -> (u32, u32) {
    (view.viewport.width(), view.viewport.height())
}

/// Encodes the SEM1 snapshot body of `view` into `out`; returns its length.
pub fn encode(view: View<'_>, out: &mut [u8]) -> Result<usize, Error> {
    let mut scratch = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let mut nodes_out = [sem::Node::default(); MAX_SEMANTIC_NODES];
    let count = nodes(view, &mut scratch, &mut nodes_out)?;
    sem::encode(&nodes_out[..count], surface(&view), out).map_err(Error::Semantics)
}

/// The Materiaal id and SEM1-advertised actions of SEM1 node `target` in the
/// tree of `view`, or `None` when that tree has no such node.
pub fn resolve(view: View<'_>, target: u32) -> Result<Option<(SemanticId, Actions)>, Error> {
    let mut scratch = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let mut nodes_out = [sem::Node::default(); MAX_SEMANTIC_NODES];
    let count = nodes(view, &mut scratch, &mut nodes_out)?;
    Ok(nodes_out[..count]
        .iter()
        .zip(&scratch[..count])
        .find(|(node, _)| node.id == target)
        .map(|(node, source)| (source.id, node.actions)))
}
