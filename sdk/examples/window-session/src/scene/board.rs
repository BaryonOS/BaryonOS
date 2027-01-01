//! The on-screen keyboard over the desktop, for the app in front. Only a press on
//! this board makes a key, and it takes the same queue as a physical one.
use super::{Damage, Scene};
use crate::input::Queue;
use nieuw_os_graphics::Rect;
use nieuw_os_input_core::{Error, Event};
use ui_core::{KeyboardEvent, KeyboardModifiers, PhysicalKey};

impl Scene {
    pub(super) fn app_board(&self) -> Option<Rect> {
        if self.shell.blocks_apps() {
            return None;
        }
        let board = self.shell.keyboard(self.width, self.height, self.scale);
        board.map(|board| board.bounds())
    }
    pub(super) fn on_app_board(&self, x: u32, y: u32) -> bool {
        self.app_board()
            .is_some_and(|board| board.contains(x as i32, y as i32))
    }
    /// What a key of the board changed: the board, when nothing else did.
    pub(super) fn settled_board(&self) -> Option<Rect> {
        self.app_board().filter(|_| self.app_board() == self.board)
    }
    /// Call this before every event and before drawing. The board follows the app in
    /// front and goes away under an overlay. A window that the person holds stays put.
    pub fn settle_board(&mut self, held: bool, damage: &mut Damage) {
        let covered = self.overlay_is_open() || self.switcher_is_open();
        let front = (!covered && self.focused_visible()).then_some(self.focused);
        self.shell.set_front(front);
        let board = self.app_board();
        if self.board != board {
            self.board = board;
            damage.mark(Rect::new(0, 0, self.width, self.height));
        }
        let pressed = self.drag.is_some() || self.sizing_is_active() || self.close_press.is_some();
        if !held && !pressed {
            self.keep_above(front.zip(board), damage);
            self.grow_with_text(damage);
        }
    }
    /// A whole key for the app that the board was open for, or nothing.
    pub fn type_into_front(
        &self,
        key: PhysicalKey,
        modifiers: KeyboardModifiers,
        queues: &mut [Queue],
    ) {
        if !self.shell.blocks_apps()
            && self.focused_visible()
            && self.shell.front() == Some(self.focused)
        {
            queues[self.focused].push_tap(key, modifiers);
        }
    }
    /// A key of the keyboard for the app in front, with the text that the layout gives it.
    pub fn type_key(&mut self, key: KeyboardEvent, queues: &mut [Queue]) -> Result<(), Error> {
        let queue = &mut queues[self.focused];
        if !queue.takes_text() {
            // It holds its own accents, so it needs the Backspace that takes one away.
            return queue.push(Event::Key(key));
        }
        match self
            .shell
            .text_for_app(key, (self.focused, queue.generation()))
        {
            Some(text) => queue.push_key(key, text),
            None => Ok(()),
        }
    }
    /// A held key waits for the app, or it would go on after the finger is gone.
    pub fn repeat_into_front(&self, key: PhysicalKey, queues: &mut [Queue]) {
        if !queues[self.focused].has_pending() {
            self.type_into_front(key, KeyboardModifiers::default(), queues);
        }
    }
}
