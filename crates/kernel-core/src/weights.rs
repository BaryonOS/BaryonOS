//! L01 R4b weight pool (LOCAL-AI-L01-MODEL-MAPPING.md section 9.2): a second
//! [`Frames`] instance whose inner page index 0 is physical page `base`. It is
//! separately accounted, serves only the artifact owner class, has a hard
//! quota of `ceil(artifact_length / PAGE)` fixed at creation, and never falls
//! back to or returns frames into the general pool. Metadata only.
//!
//! Phase 1 has one pool-wide quota. The inner id/generation guard admits only
//! one artifact at a time; a quota per `(id, generation)` for several resident
//! models is a separate slice with its own kernel-core owner review.

use crate::artifact::{Artifact, ArtifactError, Binding, Registry};
use crate::{Alias, Error, FrameAvailability, Frames, Owner, Range, PAGE};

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
        general: &Frames<G>,
        artifact_length: u64,
    ) -> Result<Self, Error> {
        let mut pool = Self::unconfigured();
        pool.configure(base_page, general, artifact_length)?;
        Ok(pool)
    }

    /// A pool with quota 0 that admits and allocates nothing until
    /// [`Self::configure`]. All-zero, so a kernel `static` of this size sits in
    /// `.bss` and is configured in place, never built on the stack (K-R4-8).
    pub const fn unconfigured() -> Self {
        Self {
            base: 0,
            quota: 0,
            inner: Frames::new(),
        }
    }

    /// In-place form of [`Self::new`] with the same checks, once: a pool that
    /// already has a quota is refused with `Owner` and nothing changes.
    pub fn configure<const G: usize>(
        &mut self,
        base_page: u64,
        _general: &Frames<G>,
        artifact_length: u64,
    ) -> Result<(), Error> {
        if self.quota != 0 {
            return Err(Error::Owner);
        }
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
        self.base = base_page;
        self.quota = quota;
        Ok(())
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
        if self.quota == 0 {
            return;
        }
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

    /// Phase-1 weight artifact in `registry`: its length must need exactly
    /// [`Self::quota`] pages, so the artifact cannot disagree with the pool
    /// sized for it; only here may an artifact exceed [`crate::ARTIFACT_QUOTA`].
    pub fn create(
        &self,
        registry: &mut Registry,
        length: u64,
        reference: [u8; 32],
    ) -> Result<Binding, ArtifactError> {
        if self.quota == 0 || length.div_ceil(PAGE) != self.quota as u64 {
            return Err(ArtifactError::Frames(Error::Range));
        }
        // K answer Q1 (#534): the general `create` (cap ARTIFACT_QUOTA) runs
        // unchanged with a one-page placeholder, so every other refusal is the
        // same; the still `Empty` object (no frame, grant or fill yet) then
        // takes the real length. Kept out of artifact.rs: any new item there
        // changes the other kernel images (K-R4-5).
        let mut binding = registry.create(PAGE, reference)?;
        binding.length = length;
        // `create` just set `live`; refuse rather than return an unbound binding.
        registry.live.as_mut().ok_or(ArtifactError::State)?.binding = binding;
        Ok(binding)
    }

    /// [`Artifact::seal`] against this pool's frames.
    pub fn seal(&mut self, artifact: &mut Artifact) -> Result<(), ArtifactError> {
        artifact.seal(&mut self.inner)
    }

    /// [`Registry::retire`] once no frame of this pool is owned by it.
    pub fn retire(&self, registry: &mut Registry) -> Result<(), ArtifactError> {
        registry.retire(&self.inner)
    }

    /// Frames of this pool still owned by artifact `(id, generation)`.
    pub fn artifact_frames(&self, id: u16, generation: u32) -> usize {
        self.inner.artifact_frames(id, generation)
    }

    /// K-R4-2 leaf preflight in O(N): `pages` is exactly the sealed artifact
    /// `(id, generation)` of this pool, strictly ascending (so without
    /// duplicates), one entry per owned frame, none with an alias yet.
    pub fn leaf_preflight(&self, id: u16, generation: u32, pages: &[u64]) -> Result<(), Error> {
        if id == 0
            || pages.len() != self.quota
            || self.artifact_frames(id, generation) != pages.len()
        {
            return Err(Error::Range);
        }
        let sealed = Owner::Artifact {
            id,
            generation,
            sealed: true,
        };
        let mut last = None;
        for &pa in pages {
            if last.is_some_and(|previous| pa <= previous) {
                return Err(Error::Range);
            }
            last = Some(pa);
            if self.owner(pa)? != sealed {
                return Err(Error::Owner);
            }
            if self.inner.alias(self.inner_address(pa)?)?.total != 0 {
                return Err(Error::Mapped);
            }
        }
        Ok(())
    }

    /// Record the one RO/NX user leaf of a sealed artifact frame (K-R4-2:
    /// leaves are counted only here, never in the general pool). The inner
    /// policy refuses a writable, executable or unsealed alias.
    pub fn map_leaf(&mut self, address: u64) -> Result<(), Error> {
        let inner = self.inner_address(address)?;
        self.inner.map(inner, false, false, true)
    }

    /// Drop the RO/NX leaf recorded by [`Self::map_leaf`]; the caller cleared
    /// the entry and invalidated it first.
    pub fn unmap_leaf(&mut self, address: u64) -> Result<(), Error> {
        let inner = self.inner_address(address)?;
        self.inner.unmap(inner, false, false)
    }

    /// Owner and recorded aliases of one page of this pool.
    pub fn leaf(&self, address: u64) -> Result<(Owner, Alias), Error> {
        let inner = self.inner_address(address)?;
        Ok((self.inner.owner(inner)?, self.inner.alias(inner)?))
    }

    fn inner_address(&self, address: u64) -> Result<u64, Error> {
        address.checked_sub(self.base * PAGE).ok_or(Error::Range)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DmaPin, Kind, ARTIFACT_QUOTA};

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

    // ---- R4c: artifact lifecycle through the pool (K answer Q1 on #534) ----

    extern crate std;
    use crate::artifact::State as Life;
    use std::{vec, vec::Vec};

    const REF: [u8; 32] = [7; 32];
    const BIG: usize = ARTIFACT_QUOTA + 2; // quota ARTIFACT_QUOTA + 1 fits N - 1
    const BIG_LENGTH: u64 = ARTIFACT_QUOTA as u64 * PAGE + 8; // 3,073 pages

    fn big_pool() -> WeightPool<BIG> {
        let mut p = WeightPool::<BIG>::new(BASE, &general(), BIG_LENGTH).unwrap();
        p.admit(Range::pages(0, BASE + BIG as u64).unwrap(), 7, 8, &[]);
        p
    }
    fn fill(artifact: &mut Artifact, binding: Binding) {
        while artifact.filled() < binding.length {
            let len = (binding.length - artifact.filled()).min(crate::artifact::READ_CHUNK);
            artifact
                .write(binding, len, |_, _| Ok::<(), ()>(()))
                .unwrap();
        }
    }

    #[test]
    fn weight_artifact_beyond_the_general_quota_creates_seals_and_retires() {
        let mut g = general();
        let mut p = big_pool();
        let mut registry = Registry::new(2).unwrap();
        let binding = p.create(&mut registry, BIG_LENGTH, REF).unwrap();
        assert_eq!(binding.generation, 1);
        let owner = Owner::Artifact {
            id: 2,
            generation: 1,
            sealed: false,
        };
        let mut pages = vec![0u64; p.quota()];
        assert!(pages.len() > ARTIFACT_QUOTA);
        p.allocate(owner, &mut pages, |_| ()).unwrap();
        let artifact = registry.artifact_mut().unwrap();
        artifact.begin_fill().unwrap();
        fill(artifact, binding);
        // The general pool owns none of these frames, so it cannot seal them.
        assert_eq!(
            artifact.seal(&mut g),
            Err(ArtifactError::Frames(Error::Range))
        );
        p.seal(artifact).unwrap();
        assert_eq!(artifact.state(), Life::Sealed);
        assert_eq!(p.artifact_frames(2, 1), pages.len());
        artifact.release().unwrap();
        // Retirement waits until every weight frame is back in the pool.
        assert_eq!(p.retire(&mut registry), Err(ArtifactError::Busy));
        let sealed = Owner::Artifact {
            id: 2,
            generation: 1,
            sealed: true,
        };
        for &pa in &pages {
            p.release(pa, sealed, |_| ()).unwrap();
        }
        p.retire(&mut registry).unwrap();
        assert!(registry.artifact().is_none());
        assert_eq!(p.availability().free, BIG - 1);
    }

    #[test]
    fn create_refuses_a_length_that_disagrees_with_the_quota() {
        let p = big_pool();
        let mut registry = Registry::new(2).unwrap();
        for length in [0, BIG_LENGTH - PAGE, BIG_LENGTH + PAGE, u64::MAX] {
            assert_eq!(
                p.create(&mut registry, length, REF),
                Err(ArtifactError::Frames(Error::Range))
            );
        }
        assert_eq!((registry.generation(), registry.artifact()), (0, None));
        // An unconfigured pool creates nothing.
        let empty = WeightPool::<BIG>::unconfigured();
        assert_eq!(
            empty.create(&mut registry, PAGE, REF),
            Err(ArtifactError::Frames(Error::Range))
        );
        // Any length that rounds to the quota is accepted.
        assert!(p.create(&mut registry, BIG_LENGTH - 7, REF).is_ok());
    }

    #[test]
    fn general_registry_still_refuses_more_than_the_artifact_quota() {
        let mut registry = Registry::new(1).unwrap();
        assert_eq!(
            registry.create(BIG_LENGTH, REF),
            Err(ArtifactError::Frames(Error::Range))
        );
        assert_eq!(registry.generation(), 0);
        assert!(registry.create(ARTIFACT_QUOTA as u64 * PAGE, REF).is_ok());
    }

    #[test]
    fn unconfigured_pool_admits_nothing_and_configures_once() {
        let mut p = WeightPool::<W>::unconfigured();
        p.admit(Range::pages(0, BASE + W as u64).unwrap(), 7, 8, &[]);
        assert_eq!(p.availability(), FrameAvailability::default());
        assert_eq!(p.allocate(art(1), &mut [0], |_| ()), Err(Error::Quota));
        let g = general();
        assert_eq!(
            p.configure(GENERAL as u64 - 1, &g, PAGE),
            Err(Error::Overlap)
        );
        assert_eq!(p.configure(BASE, &g, FULL + 1), Err(Error::Range));
        assert_eq!(p.quota(), 0);
        p.configure(BASE, &g, FULL).unwrap();
        assert_eq!(p.configure(BASE, &g, PAGE), Err(Error::Owner));
        assert_eq!(p.quota(), W - 1);
        p.admit(Range::pages(0, BASE + W as u64).unwrap(), 7, 8, &[]);
        assert_eq!(p.availability().free, W - 1);
    }

    fn sealed_pool() -> (WeightPool<W>, Registry, Vec<u64>, Binding) {
        let mut p = weights(FULL);
        let mut registry = Registry::new(3).unwrap();
        let binding = p.create(&mut registry, FULL, REF).unwrap();
        let mut pages = vec![0u64; p.quota()];
        let owner = Owner::Artifact {
            id: 3,
            generation: 1,
            sealed: false,
        };
        p.allocate(owner, &mut pages, |_| ()).unwrap();
        // Before the seal no user leaf can be recorded.
        assert_eq!(p.map_leaf(pages[0]), Err(Error::Permission));
        assert_eq!(p.leaf_preflight(3, 1, &pages), Err(Error::Owner));
        let artifact = registry.artifact_mut().unwrap();
        artifact.begin_fill().unwrap();
        fill(artifact, binding);
        p.seal(artifact).unwrap();
        (p, registry, pages, binding)
    }

    #[test]
    fn leaves_are_counted_only_in_the_weight_pool() {
        let g = general();
        let (mut p, _, pages, _) = sealed_pool();
        let sealed = Owner::Artifact {
            id: 3,
            generation: 1,
            sealed: true,
        };
        p.leaf_preflight(3, 1, &pages).unwrap();
        for &pa in &pages {
            p.map_leaf(pa).unwrap();
            assert_eq!(
                p.leaf(pa),
                Ok((
                    sealed,
                    Alias {
                        writable: 0,
                        executable: 0,
                        total: 1
                    }
                ))
            );
            // K Q4: the general pool reports Range for every leaf.
            assert_eq!(g.owner(pa), Err(Error::Range));
            assert_eq!(g.alias(pa), Err(Error::Range));
        }
        // A mapped frame refuses a second preflight and its release.
        assert_eq!(p.leaf_preflight(3, 1, &pages), Err(Error::Mapped));
        assert_eq!(p.release(pages[0], sealed, |_| ()), Err(Error::Mapped));
        for &pa in &pages {
            p.unmap_leaf(pa).unwrap();
            assert_eq!(p.unmap_leaf(pa), Err(Error::Mapped));
        }
        p.leaf_preflight(3, 1, &pages).unwrap();
        // Foreign addresses never reach another instance.
        for a in [PAGE, BASE * PAGE - PAGE, (BASE + W as u64) * PAGE] {
            assert!(p.map_leaf(a).is_err());
            assert!(p.leaf(a).is_err());
        }
    }

    #[test]
    fn leaf_preflight_needs_the_exact_ascending_page_set() {
        let (p, _, pages, _) = sealed_pool();
        let mut reversed = pages.clone();
        reversed.reverse();
        let mut duplicate = pages.clone();
        duplicate[1] = duplicate[0];
        for (id, generation, list) in [
            (3, 1, &pages[1..]),
            (3, 1, &reversed[..]),
            (3, 1, &duplicate[..]),
            (3, 2, &pages[..]),
            (4, 1, &pages[..]),
            (0, 1, &pages[..]),
        ] {
            assert!(p.leaf_preflight(id, generation, list).is_err());
        }
    }

    // B-R4-2: the bytes past `artifact_length` in the last page are zero, also
    // when the frame held another artifact's bytes before, and no write can
    // reach them. Memory is modelled as a byte array over the pool.
    #[test]
    fn tail_of_the_last_weight_page_is_zero() {
        const LENGTH: u64 = 5 * PAGE + 100;
        let mut memory = vec![0xAAu8; W * PAGE as usize];
        let at = |pa: u64| ((pa - BASE * PAGE) / PAGE * PAGE) as usize;
        let mut p = weights(LENGTH);
        let mut registry = Registry::new(5).unwrap();
        for generation in 1..=2u32 {
            let binding = p.create(&mut registry, LENGTH, REF).unwrap();
            assert_eq!(binding.generation, generation);
            let owner = Owner::Artifact {
                id: 5,
                generation,
                sealed: false,
            };
            let mut pages = vec![0u64; p.quota()];
            p.allocate(owner, &mut pages, |pa| {
                memory[at(pa)..at(pa) + PAGE as usize].fill(0)
            })
            .unwrap();
            let artifact = registry.artifact_mut().unwrap();
            artifact.begin_fill().unwrap();
            while artifact.filled() < LENGTH {
                let len = (LENGTH - artifact.filled()).min(crate::artifact::READ_CHUNK);
                artifact
                    .write(binding, len, |offset, len| {
                        for byte in offset..offset + len {
                            let pa = pages[(byte / PAGE) as usize];
                            memory[at(pa) + (byte % PAGE) as usize] = 0x5A;
                        }
                        Ok::<(), ()>(())
                    })
                    .unwrap();
            }
            // No write reaches past the length.
            assert_eq!(
                artifact.write(binding, 1, |_, _| Ok::<(), ()>(())),
                Err(ArtifactError::Invalid)
            );
            let last = at(*pages.last().unwrap());
            let used = (LENGTH % PAGE) as usize;
            assert!(memory[last..last + used].iter().all(|&b| b == 0x5A));
            assert!(memory[last + used..last + PAGE as usize]
                .iter()
                .all(|&b| b == 0));
            p.seal(artifact).unwrap();
            artifact.release().unwrap();
            let sealed = Owner::Artifact {
                id: 5,
                generation,
                sealed: true,
            };
            for &pa in &pages {
                p.release(pa, sealed, |pa| {
                    memory[at(pa)..at(pa) + PAGE as usize].fill(0)
                })
                .unwrap();
            }
            p.retire(&mut registry).unwrap();
            for &pa in &pages {
                assert!(memory[at(pa)..at(pa) + PAGE as usize]
                    .iter()
                    .all(|&b| b == 0));
            }
        }
    }
}
