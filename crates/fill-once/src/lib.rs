#![cfg_attr(not(test), no_std)]
#![deny(unsafe_op_in_unsafe_fn)]
//! A place in static memory that is filled at most once and then only read.
//!
//! `core` has no such type. It holds what a program finds when it starts, such as the
//! letters of a language, for code that forbids `unsafe`.
use core::{
    cell::UnsafeCell,
    mem::{align_of, size_of, MaybeUninit},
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

    /// As `set`, one field at a time and in place: a large value never comes on the stack.
    /// Without one of the fields it is false too, and the place stays empty.
    pub fn set_fields<F: Copy + 'static, const N: usize>(
        &self,
        mut field: impl FnMut(usize) -> Option<F>,
    ) -> bool
    where
        T: Fields<F, N>,
    {
        const { check::<T, F, N>() };
        if !self.claim() {
            return false;
        }
        let start = self.value.get().cast::<F>();
        for index in 0..N {
            let Some(value) = field(index) else {
                self.state.store(EMPTY, Ordering::Release);
                return false;
            };
            // SAFETY: as in `set`, this is the only access. `check` found an `F` at each of
            // the `N` multiples of its size, so this one is inside the value and aligned.
            unsafe { start.add(index).write(value) };
        }
        // `check` also found that these fields are the whole value.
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

/// A type of `N` fields of type `T` and nothing else, so that `set_fields` can fill it by
/// their numbers. `set_fields` does not build when this is not so.
pub trait Fields<T: Copy + 'static, const N: usize>: Copy + 'static {
    const EXAMPLE: &'static Self;
    /// References to all fields of `EXAMPLE`, in their order in memory.
    const FIELDS: [&'static T; N];
}

/// Runs only while building: `set_fields` calls it in a `const` block.
const fn check<S: Fields<T, N>, T: Copy + 'static, const N: usize>() {
    assert!(size_of::<T>() != 0 && size_of::<S>() == N * size_of::<T>());
    assert!(align_of::<S>() == align_of::<T>());
    let start: *const S = S::EXAMPLE;
    let mut index = 0;
    while index < N {
        let field: *const T = S::FIELDS[index];
        // SAFETY: this must point into one object and a whole number of `T` apart. The
        // compiler checks both, because this runs only while building.
        assert!(unsafe { field.offset_from(start.cast::<T>()) } == index as isize);
        index += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_are_filled_in_order_or_not_at_all() {
        #[derive(Clone, Copy)]
        #[repr(C)]
        struct Texts {
            first: &'static str,
            last: &'static str,
        }
        impl Fields<&'static str, 2> for Texts {
            const EXAMPLE: &'static Self = &Texts {
                first: "",
                last: "",
            };
            const FIELDS: [&'static &'static str; 2] = [&Self::EXAMPLE.first, &Self::EXAMPLE.last];
        }
        let place = FillOnce::<Texts>::new();
        assert!(!place.set_fields(|index| ["one"].get(index).copied()));
        assert!(place.get().is_none());
        assert!(place.set_fields(|index| ["one", "two"].get(index).copied()));
        assert!(!place.set_fields(|_| Some("three")));
        let texts = place.get().unwrap();
        assert_eq!((texts.first, texts.last), ("one", "two"));
    }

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
