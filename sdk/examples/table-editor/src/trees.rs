//! TEST only: gives the tree of the window to the compositor after each change that is on
//! the screen and each time the window gets the keyboard (U04 slice S3). It never learns
//! whether somebody reads it.
//!
//! A text that is being typed also plays a broken or hostile app, or a full window; see [`Play`].
use super::{bootstrap::Bootstrap, full_tree, POLLS};
use alloc::{boxed::Box, vec, vec::Vec};
use nieuw_os_sdk_runtime::{native, Error, Outgoing};
use nieuw_os_table_editor::document_view::{sem1, View};
use ui_core::semantics::{
    encode,
    wire::{Progress, Sending, MESSAGE, ROOM, TAG},
    Node, MAX_NODES,
};

/// What the arena of the app needs more: the encoded tree, and its nodes and texts.
pub const BYTES: usize = 256 * 1024;
/// Pieces per turn, as for tiles, so that keys never wait for a whole tree.
const PIECES: usize = 8;
const FLOOD_TICKS: u64 = 1500;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Play {
    /// Stop after the first piece.
    Half,
    /// A tree that breaks the rules.
    Bad,
    /// Many pieces without waiting for an answer, for `FLOOD_TICKS`.
    Flood,
    /// The size of the fullest window, for each letter that follows too.
    Full,
}
impl Play {
    fn of(draft: Option<&str>) -> Option<Self> {
        match draft? {
            "half" => Some(Self::Half),
            "bad" => Some(Self::Bad),
            "flood" => Some(Self::Flood),
            text if text.starts_with("full") => Some(Self::Full),
            _ => None,
        }
    }
}

pub struct Trees {
    /// What is on its way. It borrows `bytes`, which live as long as the app and are written
    /// only while this is `None`.
    sending: Option<Sending<'static>>,
    bytes: *mut [u8],
    generation: u64,
    /// The picture whose tree was sent, or that the compositor did not want.
    told: Option<u64>,
    focus: bool,
}
impl Trees {
    pub fn new() -> Self {
        Self {
            sending: None,
            bytes: Box::into_raw(vec![0; ROOM].into_boxed_slice()),
            generation: 0,
            told: None,
            focus: false,
        }
    }
    pub fn focus(&mut self, focus: Option<bool>) {
        if let Some(focus) = focus {
            if focus && !self.focus {
                self.told = None;
            }
            self.focus = focus;
        }
    }
    /// Another surface, so what was on its way ended.
    pub fn restart(&mut self) {
        (self.sending, self.told) = (None, None);
    }
    pub fn shown(&self) -> Option<bool> {
        Some(self.focus)
    }
    pub fn is_idle(&self, frame: u64) -> bool {
        !self.focus || (self.sending.is_none() && self.told == Some(frame))
    }
    /// `frame` is on the screen and `view` is what it shows. An error means that the
    /// display ended.
    pub fn step(
        &mut self,
        config: &Bootstrap,
        view: &View<'_>,
        size: (u32, u32),
        frame: u64,
        draft: Option<&str>,
    ) -> Result<(), Error> {
        if self.is_idle(frame) {
            return Ok(());
        }
        let play = Play::of(draft);
        if self.sending.is_none() {
            self.told = Some(frame);
            self.generation += 1;
            // SAFETY: From `new`; no `Sending` borrows it now.
            let bytes = unsafe { &mut *self.bytes };
            let mut text = vec![0; sem1::TEXT_BYTES];
            let mut nodes: Vec<Node<'_>> = vec![Node::default(); MAX_NODES];
            let length = (view.sem1_nodes(&mut text, &mut nodes))
                .and_then(|count| {
                    let length = encode(&nodes[..count], size, bytes)?;
                    if play != Some(Play::Full) {
                        return Ok(length);
                    }
                    let count = full_tree::fill(&mut nodes, count, length);
                    encode(&nodes[..count], size, bytes)
                })
                .ok();
            // A tree that has no room goes as one that breaks the rules: then the compositor
            // has none, instead of the one of an older picture.
            if length.is_none() || play == Some(Play::Bad) {
                bytes[..2].fill(0xff);
            }
            let length = length.unwrap_or(2);
            self.sending =
                Sending::new(&bytes[..length], config.surface_epoch, self.generation).ok();
        }
        for _ in 0..PIECES {
            let Some(sending) = &mut self.sending else {
                break;
            };
            let (bytes, length) = sending.message();
            if play == Some(Play::Flood) {
                flood(config, &bytes[..length])?;
                self.sending = None;
                break;
            }
            let Some(progress) = sending.answer(&ask(config, &bytes[..length])?[..]) else {
                super::fail(81)
            };
            match progress {
                Progress::Next if play != Some(Play::Half) => {}
                Progress::Soon => break,
                // Not the active window any more, and the next turn says so. If it is active
                // again by then, this tree starts again.
                Progress::Away => (self.sending, self.told) = (None, None),
                _ => self.sending = None,
            }
        }
        Ok(())
    }
}

fn outgoing(piece: &[u8]) -> Outgoing {
    debug_assert!(piece.len() <= MESSAGE);
    Outgoing::new(TAG, piece).unwrap_or_else(|_| super::fail(82))
}
fn ask(config: &Bootstrap, piece: &[u8]) -> Result<Vec<u8>, Error> {
    let message = outgoing(piece);
    let mut sent = false;
    for _ in 0..POLLS {
        if !sent {
            sent = attempt(native::send(config.surface_send, &message))?.is_some();
        } else if let Some(answer) = attempt(native::receive(config.surface_receive))? {
            if answer.sender() == config.compositor_pid && answer.tag() == TAG {
                return Ok(answer.payload().to_vec());
            }
        }
        native::yield_now()?;
    }
    super::fail(83)
}
fn attempt<T>(result: Result<T, Error>) -> Result<Option<T>, Error> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.is_again() => Ok(None),
        Err(error) => Err(error),
    }
}
/// It takes the answers, or the compositor would end this app after two seconds.
fn flood(config: &Bootstrap, piece: &[u8]) -> Result<(), Error> {
    let message = outgoing(piece);
    let end = native::monotonic_ticks()? + FLOOD_TICKS;
    // The last answers come within the time after which the compositor ends an app.
    while native::monotonic_ticks()? < end + 100 {
        while native::monotonic_ticks()? < end
            && attempt(native::send(config.surface_send, &message))?.is_some()
        {}
        while attempt(native::receive(config.surface_receive))?.is_some() {}
        native::yield_now()?;
    }
    Ok(())
}
