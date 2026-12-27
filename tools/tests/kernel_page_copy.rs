//! Host scratch pages for the real kernel write_plan. No device or guest memory.
use kernel_core::{
    user::{block_plan, copy_plan, CopyChunk, CopyPlan, PageAccess},
    PAGE,
};

mod kernel {
    use super::{paging, CopyPlan, PAGE};
    include!(concat!(env!("OUT_DIR"), "/write_plan.rs"));
}

const SIZE: usize = PAGE as usize;
const START: u64 = 0x4000_0000;
const CANARY: u8 = 0xca;

// Nonadjacent physical pages in reverse order, with guard pages on both sides.
const FRAMES: [u64; 2] = [3 * PAGE, PAGE];

mod paging {
    use super::*;
    use std::cell::RefCell;

    #[repr(align(4096))]
    struct Ram([u8; 5 * SIZE]);

    thread_local! {
        static RAM: RefCell<Ram> = const { RefCell::new(Ram([CANARY; 5 * SIZE])) };
    }

    pub fn physical<R>(pa: u64, operation: impl FnOnce(*mut u8) -> R) -> R {
        assert!(FRAMES.contains(&pa));
        RAM.with_borrow_mut(|ram| operation(ram.0[pa as usize..].as_mut_ptr()))
    }

    pub fn reset() {
        RAM.with_borrow_mut(|ram| ram.0.fill(CANARY));
    }

    pub fn check(expected: &[u8]) {
        RAM.with_borrow(|ram| {
            assert_eq!(ram.0.len(), expected.len());
            let first = ram.0.iter().zip(expected).position(|(a, b)| a != b);
            assert_eq!(first, None, "first changed guard or wrong output byte");
        });
    }
}

fn lookup(address: u64) -> Option<PageAccess> {
    Some(PageAccess {
        physical: *FRAMES.get(((address - START) / PAGE) as usize)?,
        owner: 1,
        user: true,
        writable: true,
    })
}

fn check(plan: CopyPlan, offset: usize, length: usize, shift: usize) {
    #[repr(align(8))]
    struct Input([u8; 2 * SIZE + 1]);
    let input = Input(std::array::from_fn(|i| (i * 13 + i / 19) as u8));
    let bytes = &input.0[shift..shift + length];
    let mut expected = [CANARY; 5 * SIZE];
    for (index, &byte) in (offset..).zip(bytes) {
        expected[FRAMES[index / SIZE] as usize + index % SIZE] = byte;
    }
    paging::reset();
    kernel::write_plan(&plan, bytes);
    paging::check(&expected);
}

#[test]
fn aligned_page() {
    check(
        block_plan(START, PAGE, 1, true, lookup).unwrap(),
        0,
        SIZE,
        0,
    );
}

#[test]
fn unaligned_source_page() {
    check(
        block_plan(START, PAGE, 1, true, lookup).unwrap(),
        0,
        SIZE,
        1,
    );
}

#[test]
fn two_full_pages_advance_the_source() {
    // Synthetic plan only: a block request is limited to one page of bytes.
    let plan = CopyPlan {
        chunks: FRAMES.map(|physical| CopyChunk {
            physical,
            offset: 0,
            length: SIZE,
        }),
        count: 2,
    };
    check(plan, 0, 2 * SIZE, 1);
}

#[test]
fn partial_copy_stays_in_bounds() {
    let short = copy_plan(START + 7, 319, 1, true, lookup).unwrap();
    check(short, 7, 319, 0);
}

#[test]
fn split_block_uses_both_page_fragments() {
    let split = block_plan(START + PAGE - 3, PAGE, 1, true, lookup).unwrap();
    check(split, SIZE - 3, SIZE, 1);
}

#[test]
fn short_source_fails_before_the_first_page_store() {
    let plan = block_plan(START, PAGE, 1, true, lookup).unwrap();
    paging::reset();
    assert!(std::panic::catch_unwind(|| kernel::write_plan(&plan, &[0; SIZE - 1])).is_err());
    paging::check(&[CANARY; 5 * SIZE]);
}
