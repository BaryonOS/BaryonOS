//! TEST only: the compositor takes the tree of the active window (U04 slice S3,
//! `docs/implementation/U04-ACCESSIBILITY-BROKER.md`, section 6), and the reader may ask for it.
//!
//! [`ui_core::semantics::wire::Desk`] keeps the rules; this names the active window and
//! counts for `tools/run_table_editor.py --trees`, which reads the counts from the memory
//! of the virtual machine.
use core::{
    cell::UnsafeCell,
    ptr::{addr_of_mut, write_volatile},
};
use nieuw_os_window_session::scene::Scene;
#[cfg(feature = "sign-in")]
use nieuw_os_window_session::view::Window;
use ui_core::semantics::wire::{digest, Active, Desk, Status, HEADER, ROOM, TAG};

#[repr(C, align(64))]
struct Space {
    counts: [u64; COUNTS],
    room: [u8; ROOM],
}
struct Single(UnsafeCell<Space>);
// SAFETY: This process has one thread, and nothing here runs in a callback.
unsafe impl Sync for Single {}
static SPACE: Single = Single(UnsafeCell::new(Space {
    counts: [0; COUNTS],
    room: [0; ROOM],
}));
const COUNTS: usize = 14;
/// Where each count is; the runner has the same list. The first two find the place.
const MARK: usize = 0;
const WHOLE: usize = 2;
const LENGTH: usize = 3;
const DIGEST: usize = 4;
const EXTRA: usize = 5;
/// Add the [`Status`].
const ANSWERS: usize = 6;
const BEGUN: usize = 10;
const TOOK: usize = 11;
/// Messages that came out of the queue, of which each answer above is one.
const RECEIVED: usize = 12;
/// Pictures with another active window than the tree belongs to. It stays 0.
const LATE: usize = 13;

pub struct Trees {
    desk: Desk<'static>,
    counts: *mut u64,
    front: Option<usize>,
}
impl Trees {
    /// # Safety
    /// Call this once.
    pub unsafe fn new() -> Self {
        let space = SPACE.0.get();
        // SAFETY: The caller promises that no other reference to the room exists.
        let room = unsafe { &mut *addr_of_mut!((*space).room) };
        let trees = Self {
            desk: Desk::new(room),
            // SAFETY: In bounds of the static.
            counts: unsafe { addr_of_mut!((*space).counts).cast() },
            front: None,
        };
        trees.put(MARK, TAG);
        trees.put(MARK + 1, !TAG);
        trees
    }
    fn put(&self, at: usize, value: u64) {
        assert!(at < COUNTS);
        // SAFETY: In bounds, and only this type uses the counts.
        unsafe { write_volatile(self.counts.add(at), value) }
    }
    fn get(&self, at: usize) -> u64 {
        assert!(at < COUNTS);
        // SAFETY: As in `put`.
        unsafe { self.counts.add(at).read() }
    }
    fn add(&self, at: usize) {
        self.put(at, self.get(at).wrapping_add(1));
    }
    /// Before every picture and every piece: a window that is no longer active, or that a
    /// page covers, has no tree here. `process` gives the process of a window. Returns a
    /// window that is no longer active: its app must hear that, to send again later.
    #[must_use]
    pub fn follow(&mut self, scene: &Scene, process: impl Fn(usize) -> u64) -> Option<usize> {
        self.desk.show(Self::active(scene, process));
        self.tell_length();
        let front = scene.active_geometry().map(|_| scene.focused);
        let before = core::mem::replace(&mut self.front, front);
        before.filter(|_| before != front)
    }
    fn active(scene: &Scene, process: impl Fn(usize) -> u64) -> Option<Active> {
        scene.active_geometry().map(|geometry| Active {
            process: process(scene.focused),
            epoch: geometry.epoch,
            size: (
                u32::from(geometry.assigned.width),
                u32::from(geometry.assigned.height),
            ),
        })
    }
    /// Right before a picture, for the runner: [`Self::follow`] came first.
    pub fn picture(&self, scene: &Scene, process: impl Fn(usize) -> u64) {
        if !self.desk.shows(Self::active(scene, process)) {
            self.add(LATE);
        }
    }
    /// At a lock: nothing of it may be left when the kernel goes on.
    #[cfg(feature = "sign-in")]
    pub fn clear(&mut self) {
        self.desk.show(None);
        self.tell_length();
    }
    /// Without a tree its digest goes too: of a short text that would tell the text.
    fn tell_length(&self) {
        let length = self.desk.tree().len() as u64;
        self.put(LENGTH, length);
        if length == 0 {
            self.put(DIGEST, 0);
        }
    }
    /// What the reader may get now.
    #[cfg(feature = "sign-in")]
    pub fn window(&self) -> Option<Window<'_>> {
        self.front.map(|index| Window {
            number: index as u64 + 1,
            generation: self.desk.count(),
            tree: self.desk.tree(),
        })
    }
    /// In every turn: see [`Desk::expire`] and [`Desk::now`].
    pub fn expire(&mut self, now: u64) {
        self.desk.expire(now);
        self.tell_length();
    }
    #[cfg(feature = "sign-in")]
    pub fn now(&self) -> Option<u64> {
        self.desk.now()
    }
    /// A message of any kind came out of the queue, or the queue was empty.
    pub fn received(&mut self, empty: bool) {
        self.desk.received(empty);
        if !empty {
            self.add(RECEIVED);
        }
    }
    /// The app did not wait for the answer to its last message.
    pub fn extra(&mut self, sender: u64, now: u64) {
        self.desk.extra(sender, now);
        self.add(EXTRA);
        self.tell_length();
    }
    pub fn accept(&mut self, sender: u64, now: u64, piece: &[u8]) -> Option<[u8; HEADER]> {
        let answer = self.desk.accept(sender, now, piece)?;
        let number = |at: usize| u32::from_le_bytes(core::array::from_fn(|i| answer[at + i]));
        let (offset, status) = (number(40), number(44));
        self.add(ANSWERS + status.min(Status::Refused as u32) as usize);
        if offset == 0 && status == Status::Taken as u32 {
            self.put(BEGUN, now);
        }
        let tree = self.desk.tree();
        if status == Status::Taken as u32 && !tree.is_empty() {
            self.put(DIGEST, digest(tree));
            self.put(TOOK, now.saturating_sub(self.get(BEGUN)));
            self.add(WHOLE);
        }
        self.tell_length();
        Some(answer)
    }
}
