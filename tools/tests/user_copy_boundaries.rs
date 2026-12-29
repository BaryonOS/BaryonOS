//! Actual write_plan plus actual memcpy, with a host-only physical-page mapper.
//! ChunkPlan below is metadata only; real plan validation/denials are tested separately.
#![deny(unsafe_op_in_unsafe_fn)]
#[path = "../../kernel/src/memory.rs"]
mod memory;
use core::{ffi::c_void, ptr};
use std::cell::RefCell;
const PAGE: usize = 4096;
const IDS: [u64; 3] = [0x9000, 0x1000, 0x5000];
unsafe extern "C" {
    fn mmap(a: *mut c_void, n: usize, p: i32, f: i32, fd: i32, o: isize) -> *mut c_void;
    fn mprotect(a: *mut c_void, n: usize, p: i32) -> i32;
    fn munmap(a: *mut c_void, n: usize) -> i32;
}
struct Guarded {
    base: *mut u8,
    pages: usize,
}
impl Guarded {
    fn new(pages: usize) -> Self {
        // SAFETY: Private anonymous test RAM; only the middle pages become writable.
        let base =
            unsafe { mmap(ptr::null_mut(), (pages + 2) * PAGE, 0, 2 | 0x20, -1, 0) }.cast::<u8>();
        assert_ne!(base as usize, usize::MAX);
        // SAFETY: The requested middle span belongs to this successful mmap.
        assert_eq!(
            unsafe { mprotect(base.add(PAGE).cast(), pages * PAGE, 3) },
            0
        );
        Self { base, pages }
    }
    fn start(&self) -> *mut u8 {
        // SAFETY: One page is within the live allocation, past its first guard.
        unsafe { self.base.add(PAGE) }
    }
}
impl Drop for Guarded {
    fn drop(&mut self) {
        // SAFETY: This fixture owns the exact mmap span and frees it once.
        assert_eq!(
            unsafe { munmap(self.base.cast(), (self.pages + 2) * PAGE) },
            0
        );
    }
}
mod user {
    #[derive(Clone, Copy)]
    pub struct CopyChunk {
        pub physical: u64,
        pub offset: usize,
        pub length: usize,
    }
    pub struct ChunkPlan<const N: usize> {
        pub chunks: [CopyChunk; N],
        pub count: usize,
    }
}
thread_local! {
    static MAP: RefCell<([usize;3],Vec<u64>)> = const { RefCell::new(([0;3],Vec::new())) };
}
mod paging {
    pub fn physical<R>(pa: u64, callback: impl FnOnce(*mut u8) -> R) -> R {
        let address = super::MAP.with(|m| {
            let mut m = m.borrow_mut();
            let index = super::IDS
                .iter()
                .position(|x| *x == pa)
                .expect("unknown test page");
            m.1.push(pa);
            m.0[index]
        });
        // Host mapping only: owners/permissions/IF0 are not simulated here.
        callback(address as *mut u8)
    }
}
mod actual {
    use super::{paging, user};
    include!(env!("BARYON_WRITE_PLAN_SOURCE"));
}
fn setup(pages: &[Guarded; 3]) {
    MAP.with(|m| *m.borrow_mut() = (core::array::from_fn(|i| pages[i].start() as usize), vec![]));
}
fn fill(pages: &[Guarded; 3]) {
    for page in pages {
        for i in 0..PAGE {
            // SAFETY: Every byte of this live fixture page is writable.
            unsafe {
                page.start().add(i).write_volatile(0xa5);
            }
        }
    }
    MAP.with(|m| m.borrow_mut().1.clear());
}
fn plan(offset: usize, length: usize) -> user::ChunkPlan<3> {
    let mut result = user::ChunkPlan {
        chunks: [user::CopyChunk {
            physical: 0,
            offset: 0,
            length: 0,
        }; 3],
        count: 0,
    };
    let (mut left, mut at) = (length, offset);
    while left != 0 {
        let n = left.min(PAGE - at);
        let i = result.count;
        result.chunks[i] = user::CopyChunk {
            physical: IDS[i],
            offset: at,
            length: n,
        };
        result.count += 1;
        left -= n;
        at = 0;
    }
    result
}
fn pattern(i: usize) -> u8 {
    (i.wrapping_mul(37) ^ i.wrapping_div(13) ^ 0x63) as u8
}
fn check(pages: &[Guarded; 3], plan: &user::ChunkPlan<3>, source_index: usize) {
    let mut done = 0;
    for (i, page) in pages.iter().enumerate() {
        let used = (i < plan.count).then(|| plan.chunks[i]);
        for at in 0..PAGE {
            let expected = match used {
                Some(c) if at >= c.offset && at < c.offset + c.length => {
                    pattern(source_index + done + at - c.offset)
                }
                _ => 0xa5,
            };
            // SAFETY: at is within this initialized, live fixture page.
            assert_eq!(
                unsafe { page.start().add(at).read_volatile() },
                expected,
                "page {i}, byte {at}"
            );
        }
        if let Some(c) = used {
            done += c.length;
        }
    }
    MAP.with(|m| assert_eq!(m.borrow().1, IDS[..plan.count]));
}
#[test]
fn exact_offsets_tails_and_two_or_three_noncontiguous_pages() {
    let pages = core::array::from_fn(|_| Guarded::new(1));
    setup(&pages);
    let source = Guarded::new(3);
    for i in 0..3 * PAGE {
        // SAFETY: i is inside this fixture's writable source allocation.
        unsafe {
            source.start().add(i).write_volatile(pattern(i));
        }
    }
    for offset in 0..PAGE {
        for source_offset in 0..8 {
            for length in [0, 1, 7, 8, 9, 511, 512, 4095, 4096, 4097, 8191, 8192] {
                fill(&pages);
                let p = plan(offset, length);
                let source_index = 3 * PAGE - length - source_offset;
                // SAFETY: Exact source within live host RAM (or one-past for empty),
                // fully initialized and distinct from all writable output allocations.
                let bytes = unsafe {
                    core::slice::from_raw_parts(source.start().add(source_index), length)
                };
                actual::write_plan(&p, bytes);
                check(&pages, &p, source_index);
            }
        }
    }
}
#[test]
fn insufficient_source_is_checked_before_mapping_or_copying_that_chunk() {
    use std::panic::{catch_unwind, AssertUnwindSafe};
    let pages = core::array::from_fn(|_| Guarded::new(1));
    setup(&pages);
    fill(&pages);
    assert!(catch_unwind(AssertUnwindSafe(|| actual::write_plan(
        &plan(3, 8),
        &[1; 7]
    )))
    .is_err());
    MAP.with(|m| assert!(m.borrow().1.is_empty()));
    for page in &pages {
        for i in 0..PAGE {
            // SAFETY: i is within an initialized page that remains live.
            assert_eq!(unsafe { page.start().add(i).read_volatile() }, 0xa5);
        }
    }
    fill(&pages);
    let bytes: Vec<u8> = (0..PAGE).map(pattern).collect();
    assert!(catch_unwind(AssertUnwindSafe(|| actual::write_plan(
        &plan(0, 8192),
        &bytes
    )))
    .is_err());
    MAP.with(|m| assert_eq!(m.borrow().1, [IDS[0]]));
    for i in 0..PAGE {
        // SAFETY: i is within the initialized first fixture page.
        assert_eq!(
            unsafe { pages[0].start().add(i).read_volatile() },
            pattern(i)
        );
    }
    for page in &pages[1..] {
        for i in 0..PAGE {
            // SAFETY: i is within an initialized page that remains live.
            assert_eq!(unsafe { page.start().add(i).read_volatile() }, 0xa5);
        }
    }
}
