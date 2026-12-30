//! Host adapters; all ledger logic comes from the actual production include.
#![allow(dead_code)]
extern crate self as kernel_core;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
};
const FRAME_COUNT: usize = 65536;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Owner {
    Kernel,
    Other,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Alias {
    pub total: u16,
    pub writable: u16,
    pub executable: u16,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Error;
pub struct Frames<const N: usize> {
    owners: BTreeMap<u64, Owner>,
    aliases: BTreeMap<u64, Alias>,
    limit: usize,
    fail_free: bool,
}
thread_local! {
    static MEMORY: RefCell<BTreeMap<u64, Box<[u8;4096]>>> = RefCell::new(BTreeMap::new());
    static SCREEN: RefCell<BTreeMap<(u32,u32),u32>> = RefCell::new(BTreeMap::new());
    static OUTPUT_BAD_ROW: Cell<Option<u32>> = const { Cell::new(None) };
    static WRITE_BAD_ROW: Cell<Option<u32>> = const { Cell::new(None) };
    static OWNER_READS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    static CHECK_TOKEN: Cell<*const u64> = const { Cell::new(std::ptr::null()) };
}
impl<const N: usize> Frames<N> {
    fn new(limit: usize) -> Self {
        MEMORY.with_borrow_mut(|m| m.clear());
        SCREEN.with_borrow_mut(|m| m.clear());
        OUTPUT_BAD_ROW.set(None);
        WRITE_BAD_ROW.set(None);
        CHECK_TOKEN.set(std::ptr::null());
        Self {
            owners: BTreeMap::new(),
            aliases: BTreeMap::new(),
            limit,
            fail_free: false,
        }
    }
    pub fn allocate(&mut self, owner: Owner, zero: impl FnOnce(u64)) -> Result<u64, Error> {
        if self.owners.len() >= self.limit {
            return Err(Error);
        }
        let pa = (1..N)
            .map(|p| p as u64 * 4096)
            .find(|p| !self.owners.contains_key(p))
            .ok_or(Error)?;
        MEMORY.with_borrow_mut(|m| {
            m.insert(pa, Box::new([0xab; 4096]));
        });
        zero(pa);
        self.owners.insert(pa, owner);
        Ok(pa)
    }
    pub fn owner(&self, pa: u64) -> Result<Owner, Error> {
        OWNER_READS.with_borrow_mut(|reads| reads.push(pa));
        self.owners.get(&pa).copied().ok_or(Error)
    }
    pub fn alias(&self, pa: u64) -> Result<Alias, Error> {
        self.owner(pa)?;
        Ok(self.aliases.get(&pa).copied().unwrap_or(Alias {
            total: 0,
            writable: 0,
            executable: 0,
        }))
    }
    pub fn free(&mut self, pa: u64, owner: Owner, zero: impl FnOnce(u64)) -> Result<(), Error> {
        let a = self.alias(pa)?;
        if self.fail_free
            || self.owner(pa)? != owner
            || a.total != 0
            || a.writable != 0
            || a.executable != 0
        {
            return Err(Error);
        }
        zero(pa);
        self.owners.remove(&pa);
        Ok(())
    }
}
mod paging {
    pub fn physical<R>(pa: u64, operation: impl FnOnce(*mut u8) -> R) -> R {
        super::MEMORY
            .with_borrow_mut(|m| operation(m.get_mut(&pa).expect("owned page").as_mut_ptr()))
    }
    pub fn zero_dynamic(pa: u64) {
        let token = super::CHECK_TOKEN.get();
        if !token.is_null() {
            // SAFETY: Test points to its live Batch field during synchronous cleanup only.
            assert_eq!(unsafe { *token }, 0, "token must expire before free");
        }
        physical(pa, |p| {
            // SAFETY: Adapter supplies one exclusive 4096-byte host page.
            unsafe {
                std::ptr::write_bytes(p, 0, 4096);
            }
        });
    }
}
#[path = "BARYON_DISPLAY_WIRE_PATH"]
mod wire;
mod framebuffer {
    pub fn validate_pixels(x: u32, y: u32, pixels: &[u32]) -> Result<(), ()> {
        if pixels.is_empty()
            || pixels.len() > 80
            || x + pixels.len() as u32 > 1920
            || y >= 1080
            || pixels.iter().any(|p| p & 0xff000000 != 0)
            || super::OUTPUT_BAD_ROW.get() == Some(y)
        {
            return Err(());
        }
        Ok(())
    }
    pub fn write_pixels(x: u32, y: u32, pixels: &[u32]) -> Result<(), ()> {
        validate_pixels(x, y, pixels)?;
        if super::WRITE_BAD_ROW.get() == Some(y) {
            return Err(());
        }
        super::SCREEN.with_borrow_mut(|m| {
            for (i, p) in pixels.iter().enumerate() {
                m.insert((x + i as u32, y), *p);
            }
        });
        Ok(())
    }
}
mod staging {
    include!(env!("BARYON_DISPLAY_STAGING"));
    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::{Alias, CHECK_TOKEN, MEMORY, OUTPUT_BAD_ROW, SCREEN, WRITE_BAD_ROW};
        fn geometry(width: u32, height: u32) -> wire::Geometry {
            wire::Geometry {
                width,
                height,
                epoch: 7,
            }
        }
        fn tile(g: wire::Geometry, token: u64, x: u32, y: u32) -> wire::FrameTile {
            wire::FrameTile {
                epoch: g.epoch,
                token,
                rectangle: wire::Rectangle {
                    x,
                    y,
                    width: (g.width - x).min(32) as u16,
                    height: (g.height - y).min(8) as u16,
                },
            }
        }
        fn pixels(t: wire::FrameTile, color: u32) -> Vec<u8> {
            color
                .to_le_bytes()
                .repeat(t.rectangle.width as usize * t.rectangle.height as usize)
        }
        fn scrubbed(f: &Frames<FRAME_COUNT>) {
            assert!(f.owners.is_empty());
            MEMORY.with_borrow(|m| assert!(m.values().all(|p| p.iter().all(|b| *b == 0))));
        }
        #[test]
        fn stage_duplicate_edges_present_and_replay() {
            let mut f = Frames::new(4);
            let mut b = Batch::new();
            let g = geometry(33, 9);
            let token = b.begin(&mut f, g).unwrap();
            let first = tile(g, token, 0, 0);
            let edge = tile(g, token, 32, 8);
            b.stage(&mut f, first, &pixels(first, 0x112233)).unwrap();
            b.stage(&mut f, edge, &pixels(edge, 0xabcdef)).unwrap();
            b.stage(&mut f, first, &pixels(first, 0x445566)).unwrap();
            assert_eq!(b.held, 1);
            SCREEN.with_borrow(|s| assert!(s.is_empty()));
            CHECK_TOKEN.set(&b.token);
            assert_eq!(b.present(&mut f, token), Ok((2, 257)));
            CHECK_TOKEN.set(std::ptr::null());
            SCREEN.with_borrow(|s| {
                assert_eq!(s.len(), 257);
                assert_eq!(s[&(0, 0)], 0x445566);
                assert_eq!(s[&(32, 8)], 0xabcdef);
                assert!(!s.contains_key(&(32, 0)));
            });
            assert!(!b.active());
            scrubbed(&f);
            assert_eq!(b.present(&mut f, token), Err(-5));
        }
        #[test]
        fn every_input_error_aborts_without_output() {
            for kind in 0..7 {
                let mut f = Frames::new(4);
                let mut b = Batch::new();
                let g = geometry(64, 8);
                let token = b.begin(&mut f, g).unwrap();
                let t = tile(g, token, 0, 0);
                b.stage(&mut f, t, &pixels(t, 1)).unwrap();
                let mut bad = t;
                let mut bytes = pixels(t, 2);
                match kind {
                    0 => bad.token += 1,
                    1 => bad.epoch += 1,
                    2 => bad.rectangle.x = 1,
                    3 => bad.rectangle.width = 31,
                    4 => {
                        bytes.pop();
                    }
                    5 => bytes[3] = 1,
                    _ => bad.rectangle.y = 8,
                };
                assert!(b.stage(&mut f, bad, &bytes).is_err());
                assert!(!b.active());
                scrubbed(&f);
                SCREEN.with_borrow(|s| assert!(s.is_empty()));
            }
        }
        #[test]
        fn allocation_exhaustion_and_supersede_discard_old_work() {
            let mut f = Frames::new(1);
            let mut b = Batch::new();
            let g = geometry(160, 8);
            let old = b.begin(&mut f, g).unwrap();
            let t = tile(g, old, 0, 0);
            b.stage(&mut f, t, &pixels(t, 1)).unwrap();
            CHECK_TOKEN.set(&b.token);
            let next = b.begin(&mut f, g).unwrap();
            CHECK_TOKEN.set(std::ptr::null());
            assert!(next > old);
            assert_eq!(b.held, 0);
            scrubbed(&f);
            let t = tile(g, next, 0, 0);
            b.stage(&mut f, t, &pixels(t, 1)).unwrap();
            let last = tile(g, next, 128, 0);
            assert_eq!(b.stage(&mut f, last, &pixels(last, 2)), Err(-7));
            scrubbed(&f);
            SCREEN.with_borrow(|s| assert!(s.is_empty()));
        }
        #[test]
        fn cleanup_failure_quarantines_permanently() {
            let mut f = Frames::new(1);
            let mut b = Batch::new();
            let g = geometry(32, 8);
            let token = b.begin(&mut f, g).unwrap();
            let t = tile(g, token, 0, 0);
            b.stage(&mut f, t, &pixels(t, 1)).unwrap();
            let page = b.pages[0];
            f.fail_free = true;
            assert_eq!(b.abort(&mut f), Err(-14));
            assert!(!b.active());
            assert_eq!(b.pages[0], page);
            assert_eq!(b.held, 1);
            assert_eq!(b.begin(&mut f, g), Err(-14));
            f.fail_free = false;
            assert_eq!(b.abort(&mut f), Err(-14));
            scrubbed(&f);
            assert_eq!(b.begin(&mut f, g), Err(-14));
        }
        #[test]
        fn all_output_preflight_precedes_every_store() {
            let mut f = Frames::new(2);
            let mut b = Batch::new();
            let g = geometry(32, 16);
            let token = b.begin(&mut f, g).unwrap();
            for y in [0, 8] {
                let t = tile(g, token, 0, y);
                b.stage(&mut f, t, &pixels(t, 1)).unwrap();
            }
            OUTPUT_BAD_ROW.set(Some(15));
            assert_eq!(b.present(&mut f, token), Err(-14));
            SCREEN.with_borrow(|s| assert!(s.is_empty()));
            scrubbed(&f);
        }
        #[test]
        fn stage_checks_only_its_destination_but_present_checks_every_page() {
            for aliased in [false, true] {
                for target_changed_page in [false, true] {
                    let mut f = Frames::new(2);
                    let mut b = Batch::new();
                    let g = geometry(160, 8);
                    let token = b.begin(&mut f, g).unwrap();
                    for x in [0, 128] {
                        let t = tile(g, token, x, 0);
                        b.stage(&mut f, t, &pixels(t, 1)).unwrap();
                    }
                    let changed = b.pages[0];
                    let other = b.pages[1];
                    let before = MEMORY.with_borrow(|m| m[&changed].clone());
                    if aliased {
                        f.aliases.insert(
                            changed,
                            Alias {
                                total: 1,
                                writable: 1,
                                executable: 0,
                            },
                        );
                    } else {
                        f.owners.insert(changed, Owner::Other);
                    }
                    crate::OWNER_READS.with_borrow_mut(|reads| reads.clear());
                    let t = tile(g, token, if target_changed_page { 0 } else { 128 }, 0);
                    let staged = b.stage(&mut f, t, &pixels(t, 2));
                    if target_changed_page {
                        assert_eq!(staged, Err(-14));
                    } else {
                        assert!(staged.is_ok());
                        crate::OWNER_READS.with_borrow(|reads| {
                            assert_eq!(&**reads, &[other, other]);
                        });
                        assert_eq!(b.present(&mut f, token), Err(-14));
                    }
                    SCREEN.with_borrow(|screen| assert!(screen.is_empty()));
                    MEMORY.with_borrow(|m| assert_eq!(m[&changed], before));
                    assert_eq!(b.pages[0], changed);
                    assert!(b.quarantined);
                    assert!(!b.active());
                    assert_eq!(f.owners.len(), 1);
                    assert_eq!(b.begin(&mut f, g), Err(-14));
                    assert_eq!(f.owners.len(), 1);
                }
            }
        }
        #[test]
        fn reused_page_is_rejected_before_publication_and_not_freed_twice() {
            let mut f = Frames::new(3);
            let mut b = Batch::new();
            let g = geometry(288, 8);
            let token = b.begin(&mut f, g).unwrap();
            for x in [0, 128] {
                let t = tile(g, token, x, 0);
                b.stage(&mut f, t, &pixels(t, 1)).unwrap();
            }
            let reused = b.pages[0];
            f.free(reused, Owner::Kernel, paging::zero_dynamic).unwrap();
            let t = tile(g, token, 256, 0);
            b.stage(&mut f, t, &pixels(t, 2)).unwrap();
            assert_eq!(b.pages[2], reused);
            assert_eq!(b.present(&mut f, token), Err(-14));
            SCREEN.with_borrow(|screen| assert!(screen.is_empty()));
            scrubbed(&f);
            assert!(b.quarantined);
            assert_eq!(b.pages[2], reused);
            assert_eq!(b.begin(&mut f, g), Err(-14));
        }
        #[test]
        fn duplicate_preflight_covers_full_pool_and_resets_its_scratch() {
            let mut b = Batch::new();
            b.page_limit = MAX_PAGES;
            for (i, page) in b.pages.iter_mut().enumerate() {
                *page = (i as u64 + 1) * 4096;
            }
            b.pages[MAX_PAGES - 1] = (FRAME_COUNT as u64 - 1) * 4096;
            assert_eq!(b.distinct_pages(), Ok(()));
            assert_eq!(b.distinct_pages(), Ok(()));
            b.pages[MAX_PAGES - 1] = b.pages[0];
            assert_eq!(b.distinct_pages(), Err(-14));
            b.pages[MAX_PAGES - 1] = (FRAME_COUNT as u64 - 1) * 4096;
            assert_eq!(b.distinct_pages(), Ok(()));
            for invalid in [4097, FRAME_COUNT as u64 * 4096, u64::MAX] {
                b.pages[MAX_PAGES - 1] = invalid;
                assert_eq!(b.distinct_pages(), Err(-14));
            }
        }
        #[test]
        fn corrupted_ledger_and_alias_never_publish() {
            for corruption in 0..5 {
                let mut f = Frames::new(2);
                let mut b = Batch::new();
                let g = geometry(160, 8);
                let token = b.begin(&mut f, g).unwrap();
                let t = tile(g, token, 0, 0);
                b.stage(&mut f, t, &pixels(t, 1)).unwrap();
                match corruption {
                    0 => b.held = 3,
                    1 => b.page_limit = 1,
                    2 => b.staged[127] = 1 << 63,
                    3 => {
                        f.aliases.insert(
                            b.pages[0],
                            Alias {
                                total: 1,
                                writable: 1,
                                executable: 0,
                            },
                        );
                    }
                    _ => {
                        b.pages[1] = b.pages[0];
                        b.held = 2;
                    }
                };
                assert!(b.present(&mut f, token).is_err());
                SCREEN.with_borrow(|s| assert!(s.is_empty()));
                assert!(!b.active());
            }
        }
        #[test]
        fn empty_stale_geometry_and_token_exhaustion() {
            let mut f = Frames::new(1);
            let mut b = Batch::new();
            let g = geometry(32, 8);
            let token = b.begin(&mut f, g).unwrap();
            assert_eq!(b.present(&mut f, token), Err(-1));
            let token = b.begin(&mut f, g).unwrap();
            let t = tile(g, token, 0, 0);
            b.stage(&mut f, t, &pixels(t, 1)).unwrap();
            assert_eq!(b.present(&mut f, token + 1), Err(-5));
            scrubbed(&f);
            assert_eq!(b.begin(&mut f, geometry(1921, 1080)), Err(-1));
            b.next_token = u64::MAX;
            assert_eq!(b.begin(&mut f, g), Err(-7));
            assert!(!b.active());
            scrubbed(&f);
        }
        #[test]
        fn maximum_geometry_last_tile_uses_one_page_with_hard_limit() {
            let mut f = Frames::new(1);
            let mut b = Batch::new();
            let g = geometry(1920, 1080);
            let token = b.begin(&mut f, g).unwrap();
            assert_eq!(b.page_limit, 2025);
            let t = tile(g, token, 1888, 1072);
            b.stage(&mut f, t, &pixels(t, 3)).unwrap();
            assert_eq!(b.held, 1);
            assert_ne!(b.pages[2024], 0);
            assert_eq!(b.present(&mut f, token), Ok((1, 256)));
            scrubbed(&f);
        }
        #[test]
        fn entire_geometry_cannot_grow_past_private_page_budget() {
            let mut f = Frames::new(2026);
            let mut b = Batch::new();
            let g = geometry(1920, 1080);
            let token = b.begin(&mut f, g).unwrap();
            for at in (0..8100).step_by(4) {
                let t = tile(g, token, (at % 60) * 32, (at / 60) * 8);
                b.stage(&mut f, t, &pixels(t, 3)).unwrap();
            }
            assert_eq!(b.held, 2025);
            assert_eq!(f.owners.len(), 2025);
            let t = tile(g, token, 1888, 1072);
            b.stage(&mut f, t, &pixels(t, 4)).unwrap();
            assert_eq!(b.held, 2025);
            b.abort(&mut f).unwrap();
            scrubbed(&f);
            SCREEN.with_borrow(|s| assert!(s.is_empty()));
        }
        #[test]
        fn hardware_error_does_not_claim_rollback_or_success() {
            let mut f = Frames::new(1);
            let mut b = Batch::new();
            let g = geometry(32, 8);
            let token = b.begin(&mut f, g).unwrap();
            let t = tile(g, token, 0, 0);
            b.stage(&mut f, t, &pixels(t, 1)).unwrap();
            WRITE_BAD_ROW.set(Some(1));
            assert_eq!(b.present(&mut f, token), Err(-14));
            SCREEN.with_borrow(|s| assert_eq!(s.len(), 32));
            scrubbed(&f);
            assert!(!b.active());
        }
    }
}
