#![cfg_attr(not(test), no_std)]
#![deny(unsafe_op_in_unsafe_fn)]
//! A place in static memory that is filled at most once and then only read.
//!
//! `core` has no such type. It holds what a program finds when it starts, such as the
//! letters of a language, for code that forbids `unsafe`.
use core::{
    cell::UnsafeCell,
    mem::MaybeUninit,
    sync::atomic::{AtomicU8, Ordering},
};

const EMPTY: u8 = 0;
const BUSY: u8 = 1;
const FULL: u8 = 2;

/// `T: Copy`, so there is nothing to drop.
pub struct FillOnce<T: Copy> {
    state: AtomicU8,
    value: UnsafeCell<MaybeUninit<T>>,
}

// SAFETY: the one caller that moves `state` from EMPTY to BUSY writes the value, and it
// is read only after FULL, when nobody writes any more. The value then moves from the
// writer (`Send`) and is shared between readers (`Sync`).
unsafe impl<T: Copy + Send + Sync> Sync for FillOnce<T> {}

impl<T: Copy> FillOnce<T> {
    pub const fn new() -> Self {
        Self {
            state: AtomicU8::new(EMPTY),
            value: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }

    /// True for the one caller that may now write the value. Acquire: the writes of a
    /// caller that gave the place back come before those of this one.
    fn claim(&self) -> bool {
        self.state
            .compare_exchange(EMPTY, BUSY, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    }

    /// Fill the place. False, without a change, when it is full or being filled.
    pub fn set(&self, value: T) -> bool {
        if !self.claim() {
            return false;
        }
        // SAFETY: only one caller ever passes the exchange, and `get` makes no
        // reference before FULL, so this is the only access; `get` returns the
        // memory of the cell, which is valid and aligned for `T`.
        unsafe { self.value.get().write(MaybeUninit::new(value)) };
        self.state.store(FULL, Ordering::Release);
        true
    }

    pub fn get(&self) -> Option<&T> {
        if self.state.load(Ordering::Acquire) != FULL {
            return None;
        }
        // SAFETY: FULL is stored after the only write, and the Acquire load makes that
        // write visible. The value is initialised and never written again.
        Some(unsafe { (*self.value.get()).assume_init_ref() })
    }
}

impl<T: Copy> Default for FillOnce<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_value_stays() {
        let place = FillOnce::new();
        assert_eq!(place.get(), None);
        assert!(place.set("first"));
        assert!(!place.set("second"));
        assert_eq!(place.get(), Some(&"first"));
    }

    #[test]
    fn a_value_that_is_being_written_is_not_visible() {
        let place = FillOnce::<u64>::new();
        place.state.store(BUSY, Ordering::Relaxed);
        assert_eq!(place.get(), None);
        assert!(!place.set(1));
    }

    #[test]
    fn one_of_many_writers_wins_and_readers_see_a_whole_value() {
        for _ in 0..200 {
            let place = FillOnce::new();
            let wins = std::thread::scope(|scope| {
                let writers: Vec<_> = (1..=4u64)
                    .map(|n| {
                        let place = &place;
                        scope.spawn(move || {
                            let won = place.set([n; 16]);
                            if let Some(value) = place.get() {
                                assert!(value.iter().all(|part| *part == value[0]));
                            }
                            won
                        })
                    })
                    .collect();
                writers
                    .into_iter()
                    .map(|w| w.join().unwrap())
                    .filter(|won| *won)
                    .count()
            });
            assert_eq!(wins, 1);
            assert!(place.get().is_some());
        }
    }
}
