#![no_std]
#![forbid(unsafe_code)]
//! Fixed-capacity ownership and physical-alias policy. No physical dereferences.
pub const PAGE: u64 = 4096;
pub const USER_QUOTA: usize = 2048;
/// Pages all artifact frames together may own (ADR-L01-ARTIFACT-MAP-20261127;
/// phase 1 has one artifact), counted separately from [`USER_QUOTA`].
/// shortcut: a fixed 12 MiB phase-1 bound for the synthetic S1 artifact; S3
/// replaces it with the separately accounted weight pool sized to the artifact.
pub const ARTIFACT_QUOTA: usize = 3072;

/// Intel SDM, CPUID leaf 15H. A zero field means the rate is not enumerated.
pub fn tsc_ticks_per_ms(denominator: u32, numerator: u32, crystal_hz: u32) -> Option<u64> {
    let ticks = (u64::from(crystal_hz) * u64::from(numerator))
        .checked_div(u64::from(denominator) * 1000)?;
    (ticks != 0).then_some(ticks)
}

/// x86-64 physical-page metadata check; no CPU instruction or pointer access.
pub fn physical_page_fits(address: u64, width: u8) -> bool {
    (32..=52).contains(&width)
        && address.is_multiple_of(PAGE)
        && address
            .checked_add(PAGE)
            .is_some_and(|end| end <= 1u64 << width)
}
pub mod artifact;
pub mod auth_signal;
pub mod auth_tpm;
pub mod console;
pub mod cycle;
pub mod derivation;
pub mod dest_scope;
pub mod device_execution;
pub mod display;
pub mod dma_faults;
pub mod entropy;
pub mod protections;
pub mod second_clock;
pub mod trial_watch;
pub mod turns;
pub mod user;
pub mod weights;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Reserved,
    Free,
    Kernel,
    /// Lease-bound DMA memory. Generic allocation and release reject this owner.
    Dma(DmaPin),
    PageTable(u16),
    User(u64, Kind),
    /// One frame of an immutable artifact (L01 weights). It never has an
    /// executable alias, a user alias only once `sealed`, and no writable alias
    /// after sealing. `id` 0 is invalid; `generation` prevents stale values
    /// from changing frames after an id is reused.
    Artifact {
        id: u16,
        generation: u32,
        sealed: bool,
    },
}

/// Opaque identity for one device lease's DMA record. Copying this metadata
/// grants no allocation or release authority; only the lease lifecycle can
/// create or retire the corresponding pins. This is not IOMMU containment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaPin {
    lease: u64,
    record: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Data,
    Stack,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameAvailability {
    /// Admitted frames, whether currently free or assigned to an owner.
    pub managed: usize,
    /// Admitted frames available for a new allocation.
    pub free: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Range,
    Overlap,
    Owner,
    Exhausted,
    Quota,
    Mapped,
    Permission,
}
pub mod keylock;
pub mod net_baseline;
pub mod pressure;
pub mod smp;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub start: u64,
    pub end: u64,
}
impl Range {
    /// Build a non-empty, page-aligned half-open range from a starting address.
    ///
    /// Returns [`Error::Range`] if the address is unaligned, the page count is
    /// zero, or either multiplication or addition overflows.
    pub fn pages(start: u64, pages: u64) -> Result<Self, Error> {
        let end = start
            .checked_add(pages.checked_mul(PAGE).ok_or(Error::Range)?)
            .ok_or(Error::Range)?;
        if pages == 0 || !start.is_multiple_of(PAGE) {
            return Err(Error::Range);
        }
        Ok(Self { start, end })
    }

    /// Return whether these half-open physical-address ranges intersect.
    pub fn overlaps(self, other: Self) -> bool {
        self.start < other.end && other.start < self.end
    }
}

/// Normal WB-capable ConventionalMemory of the firmware map. UEFI attributes
/// describe capabilities, so UC/WC/WT/WB may coexist (OVMF reports 0x0f).
/// All non-cache capability flags and unknown attributes fail closed.
pub fn ordinary(memory_type: u32, attributes: u64) -> bool {
    memory_type == 7 && attributes & !0x0f == 0 && attributes & 8 != 0
}

pub struct Frames<const N: usize> {
    owners: [Owner; N],
    aliases: [Alias; N],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alias {
    pub writable: u16,
    pub executable: u16,
    pub total: u16,
}
const EMPTY: Alias = Alias {
    writable: 0,
    executable: 0,
    total: 0,
};
impl<const N: usize> Default for Frames<N> {
    fn default() -> Self {
        Self::new()
    }
}
impl<const N: usize> Frames<N> {
    /// Create a pool in which every page is reserved and has no tracked aliases.
    pub const fn new() -> Self {
        Self {
            owners: [Owner::Reserved; N],
            aliases: [EMPTY; N],
        }
    }
    /// Call only after validating the complete firmware map for overlaps/overflow.
    /// Only [`ordinary`] memory is reusable.
    pub fn admit(&mut self, range: Range, memory_type: u32, attributes: u64, retained: &[Range]) {
        if !ordinary(memory_type, attributes) {
            return;
        }
        let end = core::cmp::min(range.end / PAGE, N as u64) as usize;
        for i in core::cmp::min(range.start / PAGE, N as u64) as usize..end {
            let page = Range {
                start: i as u64 * PAGE,
                end: (i as u64 + 1) * PAGE,
            };
            if i != 0
                && self.owners[i] == Owner::Reserved
                && self.aliases[i] == EMPTY
                && !retained.iter().any(|r| r.overlaps(page))
            {
                self.owners[i] = Owner::Free;
            }
        }
    }

    /// Take the free pages that touch `range` out of the pool, for memory that turns out to be
    /// somebody else's. A page that is in use already stays where it is. Returns how many it took.
    pub fn withdraw(&mut self, range: Range) -> usize {
        let mut taken = 0;
        let last = core::cmp::min(range.end.div_ceil(PAGE), N as u64);
        for i in core::cmp::min(range.start / PAGE, last)..last {
            let owner = &mut self.owners[i as usize];
            if *owner == Owner::Free {
                *owner = Owner::Reserved;
                taken += 1;
            }
        }
        taken
    }

    /// Return the recorded owner of one page-aligned address in the pool.
    pub fn owner(&self, address: u64) -> Result<Owner, Error> {
        Ok(self.owners[self.index(address)?])
    }

    /// Mark every page start in `range` as kernel-owned.
    ///
    /// Call with a page-aligned range inside this pool, normally constructed by
    /// [`Range::pages`]. All selected pages must still be reserved; validation
    /// completes before any ownership metadata is changed.
    pub fn retain_kernel(&mut self, range: Range) -> Result<(), Error> {
        for address in (range.start..range.end).step_by(PAGE as usize) {
            let i = self.index(address)?;
            if self.owners[i] != Owner::Reserved {
                return Err(Error::Owner);
            }
        }
        for address in (range.start..range.end).step_by(PAGE as usize) {
            self.owners[(address / PAGE) as usize] = Owner::Kernel;
        }
        Ok(())
    }
    fn index(&self, address: u64) -> Result<usize, Error> {
        if !address.is_multiple_of(PAGE) || address / PAGE >= N as u64 {
            return Err(Error::Range);
        }
        Ok((address / PAGE) as usize)
    }

    /// Allocate the first free page for `owner` and zero it before publishing
    /// the ownership change.
    ///
    /// `owner` cannot be free, reserved, or DMA-pinned. A user owner must have
    /// a nonzero process ID and remain within [`USER_QUOTA`].
    /// The callback must zero exactly the supplied unpublished page and return
    /// normally; it is called only after the request passes resource checks.
    pub fn allocate(&mut self, owner: Owner, mut zero: impl FnMut(u64)) -> Result<u64, Error> {
        if matches!(owner, Owner::Free | Owner::Reserved | Owner::Dma(_)) {
            return Err(Error::Owner);
        }
        self.artifact_preflight(owner, 1)?;
        if let Owner::User(pid, _) = owner {
            if pid == 0 {
                return Err(Error::Owner);
            }
            if self
                .owners
                .iter()
                .filter(|o| matches!(o, Owner::User(p, _) if *p == pid))
                .count()
                >= USER_QUOTA
            {
                return Err(Error::Quota);
            }
        }
        let i = self
            .owners
            .iter()
            .position(|o| *o == Owner::Free)
            .ok_or(Error::Exhausted)?;
        let address = i as u64 * PAGE;
        zero(address);
        self.owners[i] = owner;
        Ok(address)
    }
    /// Reserve two adjacent kernel frames, zeroing both before publishing ownership.
    /// Exhaustion leaves ownership and the zero callback untouched.
    pub fn allocate_kernel_pair(&mut self, mut zero: impl FnMut(u64)) -> Result<[u64; 2], Error> {
        let first = self
            .owners
            .windows(2)
            .position(|run| run.iter().all(|owner| *owner == Owner::Free))
            .ok_or(Error::Exhausted)?;
        let pages = [first as u64 * PAGE, (first as u64 + 1) * PAGE];
        pages.into_iter().for_each(&mut zero);
        self.owners[first..first + 2].fill(Owner::Kernel);
        Ok(pages)
    }

    /// Reserve a batch of noncontiguous frames in ascending physical order.
    /// Resource errors leave owners, aliases, output and zero-callback untouched.
    /// For User owners: at most three bounded N-entry scans, rather than one
    /// quota/first-free scan for every page. Existing allocate() is unchanged.
    ///
    /// The callback must zero exactly this valid unpublished frame, return
    /// infallibly, and neither allocate from this pool nor re-enter the allocator.
    /// A fatal zeroing/hardware failure is outside resource-error atomicity.
    pub fn allocate_many(
        &mut self,
        owner: Owner,
        output: &mut [u64],
        zero: impl FnMut(u64),
    ) -> Result<(), Error> {
        self.allocate_many_capped(owner, output, zero, ARTIFACT_QUOTA)
    }

    /// [`Self::allocate_many`] with an artifact page cap other than
    /// [`ARTIFACT_QUOTA`], for a separately accounted pool such as the
    /// weight pool.
    pub(crate) fn allocate_many_capped(
        &mut self,
        owner: Owner,
        output: &mut [u64],
        mut zero: impl FnMut(u64),
        cap: usize,
    ) -> Result<(), Error> {
        if matches!(owner, Owner::Free | Owner::Reserved | Owner::Dma(_)) {
            return Err(Error::Owner);
        }
        if output.is_empty() {
            return Err(Error::Range);
        }
        self.artifact_preflight_capped(owner, output.len(), cap)?;
        if let Owner::User(pid, _) = owner {
            if pid == 0 {
                return Err(Error::Owner);
            }
            let owned = self
                .owners
                .iter()
                .filter(|entry| matches!(entry,Owner::User(p,_) if *p==pid))
                .count();
            if owned
                .checked_add(output.len())
                .is_none_or(|count| count > USER_QUOTA)
            {
                return Err(Error::Quota);
            }
        }
        if self
            .owners
            .iter()
            .filter(|entry| **entry == Owner::Free)
            .count()
            < output.len()
        {
            return Err(Error::Exhausted);
        }
        // Commit cannot exhaust after the complete quota/free preflight. Safe
        // exclusive borrows forbid the callback from mutating this pool/output.
        let mut at = 0;
        for (i, entry) in self.owners.iter_mut().enumerate() {
            if *entry == Owner::Free {
                let pa = i as u64 * PAGE;
                zero(pa);
                *entry = owner;
                output[at] = pa;
                at += 1;
                if at == output.len() {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Zero and release a page owned by `owner`, excluding DMA-pinned pages.
    ///
    /// A page with any tracked mapping cannot be freed. The callback must zero
    /// exactly the supplied page and return normally before it becomes free.
    pub fn free(&mut self, address: u64, owner: Owner, zero: impl FnMut(u64)) -> Result<(), Error> {
        if matches!(owner, Owner::Dma(_)) {
            return Err(Error::Owner);
        }
        self.free_owned(address, owner, zero)
    }

    fn free_owned(
        &mut self,
        address: u64,
        owner: Owner,
        mut zero: impl FnMut(u64),
    ) -> Result<(), Error> {
        let i = self.index(address)?;
        if matches!(owner, Owner::Reserved | Owner::Free) || self.owners[i] != owner {
            return Err(Error::Owner);
        }
        if self.aliases[i] != EMPTY {
            return Err(Error::Mapped);
        }
        zero(address);
        self.owners[i] = Owner::Free;
        Ok(())
    }

    /// Artifact frames are allocated unsealed, for a nonzero id, within one
    /// global [`ARTIFACT_QUOTA`] across every artifact id; they never count
    /// toward [`USER_QUOTA`].
    fn artifact_preflight(&self, owner: Owner, count: usize) -> Result<(), Error> {
        self.artifact_preflight_capped(owner, count, ARTIFACT_QUOTA)
    }

    fn artifact_preflight_capped(
        &self,
        owner: Owner,
        count: usize,
        cap: usize,
    ) -> Result<(), Error> {
        let Owner::Artifact {
            id,
            generation,
            sealed,
        } = owner
        else {
            return Ok(());
        };
        if id == 0 || sealed {
            return Err(Error::Owner);
        }
        // An id cannot be reused until every old frame is free. A sealed
        // generation cannot grow or regain a writable alias.
        if self.owners.iter().any(|entry| {
            matches!(entry, Owner::Artifact { id: i, generation: g, sealed: s }
                if *i == id && (*g != generation || *s))
        }) {
            return Err(Error::Owner);
        }
        let owned = self
            .owners
            .iter()
            .filter(|o| matches!(o, Owner::Artifact { .. }))
            .count();
        if owned.checked_add(count).is_none_or(|total| total > cap) {
            return Err(Error::Quota);
        }
        Ok(())
    }

    /// Frames still owned by artifact `(id, generation)`, sealed or not. The
    /// L01 registry retires a generation only when this is zero.
    pub fn artifact_frames(&self, id: u16, generation: u32) -> usize {
        self.owners
            .iter()
            .filter(|owner| {
                matches!(owner, Owner::Artifact { id: i, generation: g, .. }
                    if *i == id && *g == generation)
            })
            .count()
    }

    /// Seal every frame of artifact `(id, generation)`: all `pages` frames must exist, be
    /// unsealed and have no writable alias. Validation completes before any
    /// owner changes; afterwards no writable alias can be recorded.
    pub fn seal_artifact(&mut self, id: u16, generation: u32, pages: usize) -> Result<(), Error> {
        let mut found = 0usize;
        for (owner, alias) in self.owners.iter().zip(self.aliases.iter()) {
            match owner {
                Owner::Artifact {
                    id: i,
                    generation: g,
                    sealed,
                } if *i == id && *g == generation => {
                    if *sealed {
                        return Err(Error::Owner);
                    }
                    if alias.writable != 0 {
                        return Err(Error::Mapped);
                    }
                    found += 1;
                }
                _ => {}
            }
        }
        if id == 0 || found == 0 || found != pages {
            return Err(Error::Range);
        }
        for owner in self.owners.iter_mut() {
            if matches!(owner, Owner::Artifact { id: i, generation: g, .. }
                if *i == id && *g == generation)
            {
                *owner = Owner::Artifact {
                    id,
                    generation,
                    sealed: true,
                };
            }
        }
        Ok(())
    }

    // Device execution creates pins through this crate-internal lifecycle.
    // The pages lie next to each other. The search makes resource failure atomic;
    // no pinned owner is published until all zeroing has completed.
    fn allocate_dma_range(
        &mut self,
        pin: DmaPin,
        pages: usize,
        mut zero: impl FnMut(u64),
    ) -> Result<u64, Error> {
        if pin.lease == 0 || pin.record == 0 {
            return Err(Error::Owner);
        }
        if pages == 0 {
            return Err(Error::Range);
        }
        let first = self
            .owners
            .windows(pages)
            .position(|run| run.iter().all(|owner| *owner == Owner::Free))
            .ok_or(Error::Exhausted)?;
        let run = first..first + pages;
        run.clone().for_each(|index| zero(index as u64 * PAGE));
        self.owners[run].fill(Owner::Dma(pin));
        Ok(first as u64 * PAGE)
    }

    fn free_dma_page(
        &mut self,
        address: u64,
        pin: DmaPin,
        zero: impl FnMut(u64),
    ) -> Result<(), Error> {
        self.free_owned(address, Owner::Dma(pin), zero)
    }

    /// Record one physical alias and enforce the pool's owner and W^X policy.
    ///
    /// This updates metadata only; the caller remains responsible for creating
    /// the corresponding page-table entry and coordinating TLB invalidation.
    pub fn map(
        &mut self,
        address: u64,
        writable: bool,
        executable: bool,
        user: bool,
    ) -> Result<(), Error> {
        let i = self.index(address)?;
        let artifact = match self.owners[i] {
            Owner::Artifact { sealed, .. } => Some(sealed),
            _ => None,
        };
        if matches!(self.owners[i], Owner::Free)
            || (user && !matches!(self.owners[i], Owner::User(_, _)) && artifact.is_none())
        {
            return Err(Error::Owner);
        }
        let a = self.aliases[i];
        // Artifact: never executable; writable only while unsealed (kernel
        // fill alias); a user alias only RO/NX and only once sealed.
        if artifact
            .is_some_and(|sealed| executable || (writable && (sealed || user)) || (user && !sealed))
        {
            return Err(Error::Permission);
        }
        if (executable && matches!(self.owners[i], Owner::Dma(_)))
            || (writable && (executable || a.executable != 0))
            || (executable && a.writable != 0)
        {
            return Err(Error::Permission);
        }
        let total = a.total.checked_add(1).ok_or(Error::Quota)?;
        self.aliases[i] = Alias {
            writable: a.writable + u16::from(writable),
            executable: a.executable + u16::from(executable),
            total,
        };
        Ok(())
    }
    /// Caller must clear the PTE and invalidate its TLB entry BEFORE releasing metadata.
    /// The requested alias class must match an existing mapping; invalid
    /// removals leave the recorded alias counts unchanged.
    pub fn unmap(&mut self, address: u64, writable: bool, executable: bool) -> Result<(), Error> {
        let i = self.index(address)?;
        let a = self.aliases[i];
        // W^X makes writable, executable and RO/NX aliases disjoint classes.
        // A total count alone cannot authorize removing a different alias class.
        if (writable && executable)
            || a.total == 0
            || (writable && a.writable == 0)
            || (executable && a.executable == 0)
            || (!writable
                && !executable
                && u32::from(a.total) <= u32::from(a.writable) + u32::from(a.executable))
        {
            return Err(Error::Mapped);
        }
        let candidate = Alias {
            total: a.total - 1,
            writable: a.writable - u16::from(writable),
            executable: a.executable - u16::from(executable),
        };
        if u32::from(candidate.writable) + u32::from(candidate.executable)
            > u32::from(candidate.total)
            || (candidate.writable != 0 && candidate.executable != 0)
        {
            return Err(Error::Mapped);
        }
        self.aliases[i] = candidate;
        Ok(())
    }

    /// Return the tracked writable, executable, and total alias counts.
    pub fn alias(&self, address: u64) -> Result<Alias, Error> {
        Ok(self.aliases[self.index(address)?])
    }
    pub fn availability(&self) -> FrameAvailability {
        self.owners
            .iter()
            .fold(FrameAvailability::default(), |mut state, owner| {
                if *owner != Owner::Reserved {
                    state.managed += 1;
                    state.free += usize::from(*owner == Owner::Free);
                }
                state
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readmission_preserves_existing_owners_and_reserved_mappings() {
        let mut frames = Frames::<4>::new();
        let mapped = PAGE;
        frames.map(mapped, false, true, false).unwrap();
        let range = Range::pages(0, 4).unwrap();
        frames.admit(range, 7, 8, &[]);
        assert_eq!(frames.owner(mapped), Ok(Owner::Reserved));
        let owned = frames.allocate(Owner::Kernel, |_| {}).unwrap();
        assert_ne!(owned, mapped);
        frames.admit(range, 7, 8, &[]);
        assert_eq!(frames.owner(owned), Ok(Owner::Kernel));
        assert_eq!(frames.owner(mapped), Ok(Owner::Reserved));
        frames.unmap(mapped, false, true).unwrap();
        frames.admit(range, 7, 8, &[]);
        assert_eq!(frames.owner(mapped), Ok(Owner::Free));
        assert_eq!(frames.owner(owned), Ok(Owner::Kernel));
    }

    #[test]
    fn tsc_rate_requires_a_complete_crystal_ratio() {
        assert_eq!(tsc_ticks_per_ms(2, 175, 24_000_000), Some(2_100_000));
        assert_eq!(tsc_ticks_per_ms(1, 200, 25_000_000), Some(5_000_000));
        assert_eq!(tsc_ticks_per_ms(0, 175, 24_000_000), None);
        assert_eq!(tsc_ticks_per_ms(2, 0, 24_000_000), None);
        assert_eq!(tsc_ticks_per_ms(2, 175, 0), None);
        assert_eq!(tsc_ticks_per_ms(u32::MAX, 1, 24_000_000), None);
    }

    #[test]
    fn physical_page_width_and_overflow_fail_closed() {
        assert!(physical_page_fits(0xfffff000, 32));
        assert!(!physical_page_fits(0x100000000, 32));
        assert!(physical_page_fits(0x100000000, 36));
        assert!(!physical_page_fits(u64::MAX - 4095, 52));
        assert!(!physical_page_fits(0x1000, 0));
        assert!(!physical_page_fits(0x1000, 53));
        assert!(!physical_page_fits(0x1001, 40));
    }
    #[test]
    fn availability_counts_only_admitted_frames_and_tracks_reclaim() {
        let mut frames = Frames::<6>::new();
        frames.admit(
            Range::pages(0, 6).unwrap(),
            7,
            8,
            &[Range::pages(PAGE, 1).unwrap()],
        );
        assert_eq!(
            frames.availability(),
            FrameAvailability {
                managed: 4,
                free: 4
            }
        );
        let allocated = frames.allocate(Owner::Kernel, |_| {}).unwrap();
        assert_eq!(
            frames.availability(),
            FrameAvailability {
                managed: 4,
                free: 3
            }
        );
        frames.free(allocated, Owner::Kernel, |_| {}).unwrap();
        assert_eq!(
            frames.availability(),
            FrameAvailability {
                managed: 4,
                free: 4
            }
        );
    }
    fn pool<const N: usize>() -> Frames<N> {
        let mut p = Frames::new();
        p.admit(Range::pages(0, N as u64).unwrap(), 7, 8, &[]);
        p
    }
    #[test]
    fn checked_ranges() {
        assert_eq!(Range::pages(0, u64::MAX), Err(Error::Range));
        assert_eq!(Range::pages(u64::MAX - 4095, 2), Err(Error::Range));
        assert!(Range::pages(4096, 2)
            .unwrap()
            .overlaps(Range::pages(8192, 1).unwrap()));
    }
    #[test]
    fn reserved_and_special_memory() {
        let mut p = Frames::<16>::new();
        p.admit(
            Range::pages(0, 16).unwrap(),
            7,
            8,
            &[Range::pages(8192, 2).unwrap()],
        );
        assert_eq!(p.owner(8192), Ok(Owner::Reserved));
        assert_eq!(p.owner(0), Ok(Owner::Reserved));
        let mut p = Frames::<16>::new();
        for (t, a) in [(1, 8), (2, 8), (4, 8), (7, 0x8000000000000008), (7, 0x8008)] {
            p.admit(Range::pages(4096, 1).unwrap(), t, a, &[]);
            assert_eq!(p.owner(4096), Ok(Owner::Reserved));
        }
    }
    #[test]
    fn only_free_pages_leave_the_pool() {
        let mut p = pool::<8>();
        let used = p.allocate(Owner::Kernel, |_| {}).unwrap();
        assert_eq!(used, PAGE);
        // A part of a page counts as the page, and the range may end outside the pool.
        let part = Range {
            start: 0,
            end: 2 * PAGE + 1,
        };
        assert_eq!(p.withdraw(part), 1);
        p.withdraw(Range {
            start: 7 * PAGE,
            end: 1 << 52,
        });
        let owners = [0, 1, 2, 3, 6, 7].map(|page| p.owner(page * PAGE).unwrap());
        let (kept, free) = (Owner::Reserved, Owner::Free);
        assert_eq!(owners, [kept, Owner::Kernel, kept, free, free, kept]);
        let before = p.availability();
        assert_eq!(p.withdraw(Range { start: 0, end: 0 }), 0);
        p.withdraw(Range {
            start: 8 * PAGE,
            end: 9 * PAGE,
        });
        assert_eq!(p.availability(), before);
    }
    #[test]
    fn ovmf_cache_capabilities_are_not_special_memory() {
        let mut p = Frames::<4>::new();
        p.admit(Range::pages(PAGE, 1).unwrap(), 7, 0x0f, &[]);
        assert_eq!(p.owner(PAGE), Ok(Owner::Free));
        for attributes in [0u64, 1, 0x1f, 0x100f, 0x800f, 0x4000f, 0x800000000000000f] {
            let mut p = Frames::<4>::new();
            p.admit(Range::pages(PAGE, 1).unwrap(), 7, attributes, &[]);
            assert_eq!(p.owner(PAGE), Ok(Owner::Reserved));
        }
    }
    #[test]
    fn kernel_pair_is_adjacent_zeroed_and_exclusive() {
        let mut p = pool::<8>();
        p.allocate(Owner::Kernel, |_| {}).unwrap();
        let mut zeroed = [0; 2];
        let mut count = 0;
        let pair = p
            .allocate_kernel_pair(|address| {
                zeroed[count] = address;
                count += 1;
            })
            .unwrap();
        assert_eq!(pair, [2 * PAGE, 3 * PAGE]);
        assert_eq!(zeroed, pair);
        assert_eq!(count, 2);
        for address in pair {
            assert_eq!(p.owner(address), Ok(Owner::Kernel));
            assert_eq!(p.aliases[(address / PAGE) as usize], EMPTY);
        }
        assert_eq!(p.allocate(Owner::Kernel, |_| {}).unwrap(), 4 * PAGE);
    }

    #[test]
    fn kernel_pair_fragmentation_and_exhaustion_publish_nothing() {
        let mut p = Frames::<8>::new();
        p.admit(
            Range::pages(0, 8).unwrap(),
            7,
            8,
            &[
                Range::pages(2 * PAGE, 1).unwrap(),
                Range::pages(4 * PAGE, 1).unwrap(),
                Range::pages(6 * PAGE, 1).unwrap(),
            ],
        );
        let owners = p.owners;
        let aliases = p.aliases;
        assert_eq!(p.allocate_kernel_pair(|_| panic!()), Err(Error::Exhausted));
        assert_eq!(p.owners, owners);
        assert_eq!(p.aliases, aliases);
        assert_eq!(
            pool::<1>().allocate_kernel_pair(|_| panic!()),
            Err(Error::Exhausted)
        );
        assert_eq!(
            Frames::<0>::new().allocate_kernel_pair(|_| panic!()),
            Err(Error::Exhausted)
        );
    }

    #[test]
    fn kernel_pair_ownership_waits_for_both_zero_callbacks() {
        extern crate std;
        let mut p = pool::<4>();
        let owners = p.owners;
        let aliases = p.aliases;
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            p.allocate_kernel_pair(|address| {
                if address == 2 * PAGE {
                    panic!("second zero failed");
                }
            })
        }));
        assert!(stopped.is_err());
        assert_eq!(p.owners, owners);
        assert_eq!(p.aliases, aliases);
    }

    #[test]
    fn unique_exhaustion_ownership_and_zero_order() {
        let mut p = pool::<4>();
        let mut zeros = 0;
        let a = p
            .allocate(Owner::User(1, Kind::Data), |_| zeros += 1)
            .unwrap();
        assert_eq!(zeros, 1);
        assert_eq!(
            p.free(a, Owner::User(2, Kind::Data), |_| panic!()),
            Err(Error::Owner)
        );
        let b = p.allocate(Owner::Kernel, |_| {}).unwrap();
        let c = p.allocate(Owner::PageTable(1), |_| {}).unwrap();
        assert!(a != b && a != c && b != c);
        assert_eq!(
            p.allocate(Owner::Kernel, |_| panic!()),
            Err(Error::Exhausted)
        );
        p.free(a, Owner::User(1, Kind::Data), |_| zeros += 1)
            .unwrap();
        assert_eq!(zeros, 2);
        assert_eq!(
            p.allocate(Owner::User(2, Kind::Data), |_| zeros += 1),
            Ok(a)
        );
        assert_eq!(zeros, 3);
        assert_eq!(p.free(b, Owner::Kernel, |_| {}), Ok(()));
        assert_eq!(p.free(b, Owner::Kernel, |_| panic!()), Err(Error::Owner));
    }
    #[test]
    fn physical_alias_wx_and_mapped_free() {
        let mut p = pool::<3>();
        let a = p.allocate(Owner::User(1, Kind::Text), |_| {}).unwrap();
        p.map(a, false, true, true).unwrap();
        assert_eq!(p.map(a, true, false, false), Err(Error::Permission));
        assert_eq!(
            p.free(a, Owner::User(1, Kind::Text), |_| panic!()),
            Err(Error::Mapped)
        );
        p.unmap(a, false, true).unwrap();
        p.map(a, true, false, false).unwrap();
        assert_eq!(p.map(a, false, true, true), Err(Error::Permission));
        assert_eq!(p.map(8192, true, false, true), Err(Error::Owner));
    }
    #[test]
    fn unmap_mismatched_alias_is_atomic_and_cannot_free_executable() {
        for (writable, executable) in [(false, true), (true, false), (false, false)] {
            let mut p = pool::<3>();
            let owner = Owner::User(1, Kind::Text);
            let a = p.allocate(owner, |_| {}).unwrap();
            p.map(a, writable, executable, true).unwrap();
            let before = p.alias(a).unwrap();
            for (wrong_w, wrong_x) in [(false, false), (false, true), (true, false), (true, true)] {
                if (wrong_w, wrong_x) == (writable, executable) {
                    continue;
                }
                assert_eq!(p.unmap(a, wrong_w, wrong_x), Err(Error::Mapped));
                assert_eq!(p.alias(a), Ok(before));
                assert_eq!(p.owner(a), Ok(owner));
                assert_eq!(
                    p.free(a, owner, |_| panic!("mapped frame must not be zeroed")),
                    Err(Error::Mapped)
                );
            }
            p.unmap(a, writable, executable).unwrap();
            assert_eq!(p.alias(a), Ok(EMPTY));
            assert_eq!(p.unmap(a, writable, executable), Err(Error::Mapped));
            p.free(a, owner, |_| {}).unwrap();
        }
    }
    #[test]
    fn quota_no_partial_allocation() {
        // Heap allocation avoids the Windows test runner's small thread stack.
        extern crate std;
        let mut p = std::boxed::Box::new(pool::<2051>());
        for _ in 0..2048 {
            p.allocate(Owner::User(1, Kind::Data), |_| {}).unwrap();
        }
        assert_eq!(
            p.allocate(Owner::User(1, Kind::Stack), |_| panic!()),
            Err(Error::Quota)
        );
        assert!(p.allocate(Owner::User(2, Kind::Data), |_| {}).is_ok());
    }
    #[test]
    fn batch_resource_errors_preserve_owners_aliases_output_and_zero_count() {
        let mut p = pool::<4>();
        let held = p.allocate(Owner::User(1, Kind::Data), |_| {}).unwrap();
        p.map(held, true, false, true).unwrap();
        let owners = p.owners;
        let aliases = p.aliases;
        let mut output = [0xdead; 3];
        assert_eq!(
            p.allocate_many(Owner::User(2, Kind::Data), &mut output, |_| panic!(
                "error must not zero"
            )),
            Err(Error::Exhausted)
        );
        assert_eq!(output, [0xdead; 3]);
        assert_eq!(p.owners, owners);
        assert_eq!(p.aliases, aliases);
        for owner in [Owner::Free, Owner::Reserved, Owner::User(0, Kind::Data)] {
            let mut output = [0xbeef; 1];
            assert_eq!(
                p.allocate_many(owner, &mut output, |_| panic!("bad owner must not zero")),
                Err(Error::Owner)
            );
            assert_eq!(output, [0xbeef]);
            assert_eq!(p.owners, owners);
            assert_eq!(p.aliases, aliases);
        }
        assert_eq!(
            p.allocate_many(Owner::Kernel, &mut [], |_| panic!(
                "empty batch must not zero"
            )),
            Err(Error::Range)
        );
        assert_eq!(p.owners, owners);
        assert_eq!(p.aliases, aliases);
    }
    #[test]
    fn batch_quota_is_total_per_pid_and_failure_is_atomic() {
        extern crate std;
        let mut p = std::boxed::Box::new(pool::<2051>());
        let mut output = [0; USER_QUOTA];
        let mut zeros = 0;
        p.allocate_many(Owner::User(1, Kind::Data), &mut output, |_| zeros += 1)
            .unwrap();
        assert_eq!(zeros, USER_QUOTA);
        let owners = p.owners;
        let aliases = p.aliases;
        let mut denied = [0xdead; 1];
        assert_eq!(
            p.allocate_many(Owner::User(1, Kind::Stack), &mut denied, |_| panic!(
                "quota must not zero"
            )),
            Err(Error::Quota)
        );
        assert_eq!(denied, [0xdead]);
        assert_eq!(p.owners, owners);
        assert_eq!(p.aliases, aliases);
        p.allocate_many(Owner::User(2, Kind::Data), &mut denied, |_| zeros += 1)
            .unwrap();
        assert_eq!(zeros, USER_QUOTA + 1);
    }
    #[test]
    fn fragmented_batch_is_sorted_zeroed_once_and_rollback_reclaims_every_frame() {
        let mut p = Frames::<8>::new();
        p.admit(
            Range::pages(0, 8).unwrap(),
            7,
            8,
            &[
                Range::pages(3 * PAGE, 1).unwrap(),
                Range::pages(5 * PAGE, 1).unwrap(),
                Range::pages(7 * PAGE, 1).unwrap(),
            ],
        );
        p.allocate(Owner::Kernel, |_| {}).unwrap();
        let owners = p.owners;
        let aliases = p.aliases;
        let mut output = [0; 3];
        let mut zeroed = [0; 3];
        let mut count = 0;
        p.allocate_many(Owner::User(7, Kind::Data), &mut output, |pa| {
            zeroed[count] = pa;
            count += 1;
        })
        .unwrap();
        assert_eq!(output, [2 * PAGE, 4 * PAGE, 6 * PAGE]);
        assert_eq!(zeroed, output);
        assert_eq!(count, 3);
        for pa in output {
            p.free(pa, Owner::User(7, Kind::Data), |_| count += 1)
                .unwrap();
        }
        assert_eq!(count, 6);
        assert_eq!(p.owners, owners);
        assert_eq!(p.aliases, aliases);
    }
    #[test]
    fn batch_scan_cost_is_measured_separately_from_native_performance() {
        extern crate std;
        let mut single = std::boxed::Box::new(pool::<4096>());
        let mut batch = std::boxed::Box::new(pool::<4096>());
        let mut old = [0; 512];
        let mut new = [0; 512];
        let start = std::time::Instant::now();
        for pa in &mut old {
            *pa = single.allocate(Owner::User(1, Kind::Data), |_| {}).unwrap();
        }
        let single_time = start.elapsed();
        let start = std::time::Instant::now();
        batch
            .allocate_many(Owner::User(1, Kind::Data), &mut new, |_| {})
            .unwrap();
        let batch_time = start.elapsed();
        assert_eq!(old, new);
        assert_eq!(single.owners, batch.owners);
        assert_eq!(single.aliases, batch.aliases);
        std::println!("HOST_ONLY allocate512/PFN4096: repeated={single_time:?}, batch={batch_time:?}; userbatch scan bound <=3*4096 vs repeated quota scans512*4096");
    }
}
