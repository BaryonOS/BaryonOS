//! L01 R4b weight pool (LOCAL-AI-L01-MODEL-MAPPING.md section 9.2): a second
//! [`Frames`] instance whose inner page index 0 is physical page `base`. It is
//! separately accounted, serves only the artifact owner class, has a hard
//! quota of `ceil(artifact_length / PAGE)` fixed at creation, and never falls
//! back to or returns frames into the general pool. Metadata only.
//!
//! Phase 1 has one pool-wide quota. The inner id/generation guard admits only
//! one artifact at a time; a quota per `(id, generation)` for several resident
//! models is a separate slice with its own kernel-core owner review.

use crate::{Error, FrameAvailability, Frames, Owner, Range, PAGE};

pub struct WeightPool<const N: usize> {
    /// First physical page of the pool; inner index `i` is page `base + i`.
    base: u64,
    quota: usize,
    inner: Frames<N>,
}

impl<const N: usize> WeightPool<N> {
    /// Create an empty pool at physical page `base_page`, which must lie at or
    /// above the general pool, whose size comes from its type `Frames<G>` so
    /// a call site cannot pass a wrong page count (B-R4b-1: disjointness of
    /// the two pools is the isolation invariant). The whole pool must stay
    /// addressable. The quota is fixed here from the artifact length; inner
    /// index 0 is never admitted, so `N` must be at least `quota + 1`.
    pub fn new<const G: usize>(
        base_page: u64,
        _general: &Frames<G>,
        artifact_length: u64,
    ) -> Result<Self, Error> {
        if base_page < G as u64 {
            return Err(Error::Overlap);
        }
        base_page
            .checked_add(N as u64)
            .and_then(|end| end.checked_mul(PAGE))
            .ok_or(Error::Range)?;
        if artifact_length == 0 {
            return Err(Error::Range);
        }
        let quota = usize::try_from(artifact_length.div_ceil(PAGE)).map_err(|_| Error::Range)?;
        if quota >= N {
            return Err(Error::Range);
        }
        Ok(Self {
            base: base_page,
            quota,
            inner: Frames::new(),
        })
    }

    /// Hard page quota for the artifact.
    pub fn quota(&self) -> usize {
        self.quota
    }

    /// Admit the part of a validated firmware range that falls inside this
    /// pool through [`Frames::admit`] (same type/attribute policy; inner index
    /// 0, the pool's first page, is never admitted). `retained` holds physical
    /// ranges and is checked before translation.
    pub fn admit(&mut self, range: Range, memory_type: u32, attributes: u64, retained: &[Range]) {
        let base = self.base * PAGE;
        let first = core::cmp::max(range.start.div_ceil(PAGE), self.base);
        let end = core::cmp::min(range.end / PAGE, self.base + N as u64);
        for page in first..end {
            let physical = Range {
                start: page * PAGE,
                end: (page + 1) * PAGE,
            };
            if retained.iter().any(|r| r.overlaps(physical)) {
                continue;
            }
            let inner = Range {
                start: physical.start - base,
                end: physical.end - base,
            };
            self.inner.admit(inner, memory_type, attributes, &[]);
        }
    }

    /// All-or-nothing allocation of `output.len()` frames for one unsealed
    /// artifact owner, via [`Frames::allocate_many`] capped at [`Self::quota`]
    /// instead of the general [`crate::ARTIFACT_QUOTA`]. Any other owner class is
    /// refused. `zero` receives physical addresses, once per frame, before the
    /// frame is published; on any error nothing changes.
    pub fn allocate(
        &mut self,
        owner: Owner,
        output: &mut [u64],
        mut zero: impl FnMut(u64),
    ) -> Result<(), Error> {
        if !matches!(owner, Owner::Artifact { .. }) {
            return Err(Error::Owner);
        }
        let base = self.base * PAGE;
        self.inner
            .allocate_many_capped(owner, output, |inner| zero(inner + base), self.quota)?;
        for address in output.iter_mut() {
            *address += base;
        }
        Ok(())
    }

    /// Zero and return one artifact frame to this pool (never to the general
    /// pool). Stale, foreign, mapped or out-of-pool addresses are refused.
    pub fn release(
        &mut self,
        address: u64,
        owner: Owner,
        mut zero: impl FnMut(u64),
    ) -> Result<(), Error> {
        if !matches!(owner, Owner::Artifact { .. }) {
            return Err(Error::Owner);
        }
        let inner = self.inner_address(address)?;
        self.inner.free(inner, owner, |_| zero(address))
    }

    /// Recorded owner of one physical page of this pool.
    pub fn owner(&self, address: u64) -> Result<Owner, Error> {
        self.inner.owner(self.inner_address(address)?)
    }

    pub fn availability(&self) -> FrameAvailability {
        self.inner.availability()
    }

    fn inner_address(&self, address: u64) -> Result<u64, Error> {
        address.checked_sub(self.base * PAGE).ok_or(Error::Range)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Alias, DmaPin, Kind, ARTIFACT_QUOTA};

    const GENERAL: usize = 16;
    const BASE: u64 = 64; // test-only page index above the general pool
    const W: usize = 9; // inner index 0 is never admitted: 8 usable frames
    const FULL: u64 = (W as u64 - 1) * PAGE; // largest artifact a W pool accepts

    fn art(generation: u32) -> Owner {
        Owner::Artifact {
            id: 1,
            generation,
            sealed: false,
        }
    }
    fn general() -> Frames<GENERAL> {
        let mut p = Frames::new();
        p.admit(Range::pages(0, GENERAL as u64).unwrap(), 7, 8, &[]);
        p
    }
    fn weights(length: u64) -> WeightPool<W> {
        let mut p = WeightPool::new(BASE, &general(), length).unwrap();
        p.admit(Range::pages(0, BASE + W as u64 + 4).unwrap(), 7, 8, &[]);
        p
    }
    fn inside(address: u64) -> bool {
        (BASE * PAGE..(BASE + W as u64) * PAGE).contains(&address)
    }

    #[test]
    fn quota_is_ceil_of_length_and_overrun_allocates_nothing() {
        let mut p = weights(3 * PAGE + 1);
        assert_eq!(p.quota(), 4);
        let before = p.availability();
        let mut out = [0u64; 5];
        let mut zeroed = 0;
        assert_eq!(
            p.allocate(art(1), &mut out, |_| zeroed += 1),
            Err(Error::Quota)
        );
        assert_eq!((p.availability(), out, zeroed), (before, [0; 5], 0));
        let mut four = [0u64; 4];
        p.allocate(art(1), &mut four, |_| ()).unwrap();
        assert_eq!(p.allocate(art(1), &mut [0], |_| ()), Err(Error::Quota));
    }

    #[test]
    fn exhausted_pool_never_falls_back_to_the_general_pool() {
        let g = general();
        let general_before = g.availability();
        // One retained page leaves fewer free frames than the quota.
        let mut p = WeightPool::<W>::new(BASE, &general(), FULL).unwrap();
        let retained = [Range::pages((BASE + 1) * PAGE, 1).unwrap()];
        p.admit(Range::pages(0, BASE + W as u64).unwrap(), 7, 8, &retained);
        assert_eq!(p.availability().free, W - 2);
        let mut out = [0u64; W - 1];
        assert_eq!(p.allocate(art(1), &mut out, |_| ()), Err(Error::Exhausted));
        assert_eq!(out, [0; W - 1]);
        p.allocate(art(1), &mut out[..W - 2], |_| ()).unwrap();
        assert_eq!(p.allocate(art(1), &mut [0], |_| ()), Err(Error::Exhausted));
        assert_eq!(g.availability(), general_before);
    }

    #[test]
    fn general_and_weight_address_ranges_are_disjoint() {
        let mut g = general();
        while let Ok(address) = g.allocate(Owner::Kernel, |_| ()) {
            assert!(address < BASE * PAGE);
        }
        assert_eq!(g.owner(BASE * PAGE + PAGE), Err(Error::Range));
        let mut p = weights(FULL);
        let mut out = [0u64; W - 1];
        p.allocate(art(1), &mut out, |_| ()).unwrap();
        assert!(out.iter().all(|&a| inside(a) && a != BASE * PAGE));
        // Firmware ranges and retained ranges stay in physical coordinates.
        let mut q = WeightPool::<W>::new(BASE, &general(), PAGE).unwrap();
        let retained = [Range::pages((BASE + 2) * PAGE, 1).unwrap()];
        q.admit(Range::pages(PAGE, BASE + 3).unwrap(), 7, 8, &retained);
        assert_eq!(q.owner((BASE + 1) * PAGE), Ok(Owner::Free));
        assert_eq!(q.owner((BASE + 2) * PAGE), Ok(Owner::Reserved));
        assert_eq!(q.owner((BASE + 4) * PAGE), Ok(Owner::Reserved));
        q.admit(Range::pages(0, BASE + W as u64).unwrap(), 4, 8, &[]);
        assert_eq!(q.availability().managed, 2);
    }

    #[test]
    fn non_artifact_owners_are_refused_including_dma() {
        let mut p = weights(FULL);
        let before = p.availability();
        let dma = Owner::Dma(DmaPin {
            lease: 1,
            record: 1,
        });
        for owner in [
            dma,
            Owner::User(1, Kind::Data),
            Owner::Kernel,
            Owner::Free,
            Owner::Reserved,
            Owner::PageTable(0),
        ] {
            let mut zeroed = 0;
            assert_eq!(
                p.allocate(owner, &mut [0], |_| zeroed += 1),
                Err(Error::Owner)
            );
            assert_eq!(zeroed, 0);
            assert_eq!(
                p.release((BASE + 1) * PAGE, owner, |_| ()),
                Err(Error::Owner)
            );
        }
        let sealed = Owner::Artifact {
            id: 1,
            generation: 1,
            sealed: true,
        };
        assert_eq!(p.allocate(sealed, &mut [0], |_| ()), Err(Error::Owner));
        assert_eq!(p.availability(), before);
    }

    #[test]
    fn zero_callback_runs_once_per_page_with_physical_addresses() {
        let mut p = weights(FULL);
        let mut seen = [0u8; W];
        let mut out = [0u64; 5];
        p.allocate(art(1), &mut out, |a| {
            assert!(inside(a));
            seen[((a / PAGE) - BASE) as usize] += 1;
        })
        .unwrap();
        for &a in &out {
            assert_eq!(seen[((a / PAGE) - BASE) as usize], 1);
            assert_eq!(p.owner(a), Ok(art(1)));
        }
        assert_eq!(
            seen.iter().map(|&n| usize::from(n)).sum::<usize>(),
            out.len()
        );
        let mut released = 0;
        p.release(out[0], art(1), |a| {
            assert_eq!(a, out[0]);
            released += 1;
        })
        .unwrap();
        assert_eq!(released, 1);
    }

    #[test]
    fn release_reallocate_generation_reuse_and_stale_refusal() {
        let mut p = weights(5 * PAGE);
        let mut out = [0u64; 4];
        p.allocate(art(1), &mut out, |_| ()).unwrap();
        // A new generation cannot start while the old one still owns frames.
        assert_eq!(p.allocate(art(2), &mut [0], |_| ()), Err(Error::Owner));
        for &a in &out {
            assert_eq!(p.release(a, art(2), |_| ()), Err(Error::Owner));
            p.release(a, art(1), |_| ()).unwrap();
            assert_eq!(p.release(a, art(1), |_| ()), Err(Error::Owner));
        }
        assert_eq!(p.availability().free, W - 1);
        let mut again = [0u64; 4];
        p.allocate(art(2), &mut again, |_| ()).unwrap();
        assert!(again.iter().all(|&a| inside(a)));
        assert_eq!(p.release(again[0], art(1), |_| ()), Err(Error::Owner));
        // A mapped weight frame cannot return to the pool.
        p.inner.aliases[((again[0] / PAGE) - BASE) as usize] = Alias {
            writable: 0,
            executable: 0,
            total: 1,
        };
        assert_eq!(p.release(again[0], art(2), |_| ()), Err(Error::Mapped));
        // Foreign addresses: the general pool, below base, unaligned, past the end.
        for a in [
            PAGE,
            BASE * PAGE - PAGE,
            again[1] + 1,
            (BASE + W as u64) * PAGE,
        ] {
            assert_eq!(p.release(a, art(2), |_| ()), Err(Error::Range));
        }
    }

    #[test]
    fn construction_overflow_and_addresses_below_base_fail_closed() {
        assert!(matches!(
            WeightPool::<W>::new(u64::MAX, &Frames::<0>::new(), PAGE),
            Err(Error::Range)
        ));
        assert!(matches!(
            WeightPool::<W>::new(u64::MAX / PAGE, &Frames::<0>::new(), PAGE),
            Err(Error::Range)
        ));
        assert!(matches!(
            WeightPool::<W>::new(BASE, &Frames::<{ BASE as usize + 1 }>::new(), PAGE),
            Err(Error::Overlap)
        ));
        assert!(matches!(
            WeightPool::<W>::new(BASE, &general(), 0),
            Err(Error::Range)
        ));
        assert!(matches!(
            WeightPool::<W>::new(BASE, &Frames::<0>::new(), u64::MAX),
            Err(Error::Range)
        ));
        let p = weights(PAGE);
        for a in [0, BASE * PAGE - PAGE, u64::MAX] {
            assert_eq!(p.owner(a), Err(Error::Range));
        }
    }

    #[test]
    fn pool_must_be_sized_quota_plus_one() {
        assert_eq!(
            WeightPool::<W>::new(BASE, &general(), FULL).map(|p| p.quota()),
            Ok(W - 1)
        );
        for length in [FULL + 1, W as u64 * PAGE] {
            assert!(matches!(
                WeightPool::<W>::new(BASE, &general(), length),
                Err(Error::Range)
            ));
        }
    }

    #[test]
    fn weight_allocation_may_exceed_the_general_artifact_quota() {
        const COUNT: usize = ARTIFACT_QUOTA + 1;
        const BIG: usize = COUNT + 1;
        let mut p = WeightPool::<BIG>::new(BASE, &general(), COUNT as u64 * PAGE).unwrap();
        p.admit(Range::pages(0, BASE + BIG as u64).unwrap(), 7, 8, &[]);
        let mut out = [0u64; COUNT];
        p.allocate(art(1), &mut out, |_| ()).unwrap();
        assert_eq!(p.availability().free, 0);
        // The same count in a general pool still hits the global artifact quota.
        let mut g = Frames::<BIG>::new();
        g.admit(Range::pages(0, BIG as u64).unwrap(), 7, 8, &[]);
        let mut out = [0u64; COUNT];
        assert_eq!(g.allocate_many(art(1), &mut out, |_| ()), Err(Error::Quota));
        assert_eq!(g.availability().free, COUNT);
    }

    #[test]
    fn first_and_last_pages_are_owned_and_bounds_fail_closed() {
        let mut p = weights(FULL);
        let mut out = [0u64; W - 1];
        p.allocate(art(1), &mut out, |_| ()).unwrap();
        let (first, last) = ((BASE + 1) * PAGE, (BASE + W as u64 - 1) * PAGE);
        assert_eq!((out[0], out[W - 2]), (first, last));
        assert_eq!((p.owner(first), p.owner(last)), (Ok(art(1)), Ok(art(1))));
        assert_eq!(p.owner(BASE * PAGE), Ok(Owner::Reserved));
        // One past the end and below the base never reach another instance.
        for a in [(BASE + W as u64) * PAGE, BASE * PAGE - PAGE] {
            assert_eq!(p.owner(a), Err(Error::Range));
            assert_eq!(p.release(a, art(1), |_| ()), Err(Error::Range));
        }
        p.release(last, art(1), |_| ()).unwrap();
        p.release(first, art(1), |_| ()).unwrap();
        assert_eq!(p.availability().free, 2);
    }

    #[test]
    fn per_frame_metadata_fits_the_section_7_estimate() {
        let per_frame = core::mem::size_of::<Frames<1024>>() / 1024;
        assert_eq!(
            per_frame,
            core::mem::size_of::<Owner>() + core::mem::size_of::<Alias>()
        );
        // About 9 MiB for 262,144 frames: at most 36 bytes per frame.
        assert!(per_frame <= 36, "{per_frame} bytes per frame");
    }

    #[test]
    fn both_pools_built_from_the_same_constants_stay_disjoint() {
        // B-R4b-1: the general pool's size reaches `new` only through its type.
        const G: usize = GENERAL;
        let mut g = Frames::<G>::new();
        g.admit(Range::pages(0, G as u64).unwrap(), 7, 8, &[]);
        assert!(matches!(
            WeightPool::<W>::new(G as u64 - 1, &g, PAGE),
            Err(Error::Overlap)
        ));
        let mut p = WeightPool::<W>::new(G as u64, &g, FULL).unwrap();
        p.admit(Range::pages(0, G as u64 + W as u64).unwrap(), 7, 8, &[]);
        let mut out = [0u64; W - 1];
        p.allocate(art(1), &mut out, |_| ()).unwrap();
        let top = (G as u64 + W as u64) * PAGE;
        assert!(out.iter().all(|&a| (G as u64 * PAGE..top).contains(&a)));
        while let Ok(address) = g.allocate(Owner::Kernel, |_| ()) {
            assert!(address < G as u64 * PAGE);
            assert_eq!(p.owner(address), Err(Error::Range));
        }
        for &a in &out {
            assert_eq!(g.owner(a), Err(Error::Range));
        }
    }
}
