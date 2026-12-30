//! Host-testable ELF/user-ABI policy. All addresses remain integers.
use crate::{Error, Frames, Owner, ARTIFACT_QUOTA, PAGE};
pub const MAX_SEGMENTS: usize = 8;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub va: u64,
    pub file_offset: u64,
    pub file_size: u64,
    pub memory_size: u64,
    pub writable: bool,
    pub executable: bool,
}
const EMPTY: Segment = Segment {
    va: 0,
    file_offset: 0,
    file_size: 0,
    memory_size: 0,
    writable: false,
    executable: false,
};
#[derive(Clone, Copy, Debug)]
pub struct Image {
    pub entry: u64,
    pub segments: [Segment; MAX_SEGMENTS],
    pub count: usize,
    pub pages: usize,
}
fn u16at(bytes: &[u8], at: usize) -> Result<u16, Error> {
    Ok(u16::from_le_bytes(
        bytes
            .get(at..at.checked_add(2).ok_or(Error::Range)?)
            .ok_or(Error::Range)?
            .try_into()
            .unwrap(),
    ))
}
fn u32at(bytes: &[u8], at: usize) -> Result<u32, Error> {
    Ok(u32::from_le_bytes(
        bytes
            .get(at..at.checked_add(4).ok_or(Error::Range)?)
            .ok_or(Error::Range)?
            .try_into()
            .unwrap(),
    ))
}
fn u64at(bytes: &[u8], at: usize) -> Result<u64, Error> {
    Ok(u64::from_le_bytes(
        bytes
            .get(at..at.checked_add(8).ok_or(Error::Range)?)
            .ok_or(Error::Range)?
            .try_into()
            .unwrap(),
    ))
}
pub fn parse(bytes: &[u8]) -> Result<Image, Error> {
    // p_paddr is intentionally ignored: user VAs are backed only by allocator-
    // owned frames. ELF input never chooses a physical frame or identity mapping.
    if bytes.get(..7) != Some(&b"\x7fELF\x02\x01\x01"[..])
        || u16at(bytes, 16)? != 2
        || u16at(bytes, 18)? != 62
        || u32at(bytes, 20)? != 1
        || u32at(bytes, 48)? != 0
        || u16at(bytes, 52)? != 64
        || u16at(bytes, 54)? != 56
    {
        return Err(Error::Permission);
    }
    let entry = u64at(bytes, 24)?;
    let phoff = usize::try_from(u64at(bytes, 32)?).map_err(|_| Error::Range)?;
    let count = usize::from(u16at(bytes, 56)?);
    if count == 0 || count > 32 || phoff.checked_add(count * 56).ok_or(Error::Range)? > bytes.len()
    {
        return Err(Error::Range);
    }
    let mut result = Image {
        entry,
        segments: [EMPTY; MAX_SEGMENTS],
        count: 0,
        pages: 0,
    };
    for i in 0..count {
        let at = phoff + i * 56;
        let kind = u32at(bytes, at)?;
        let flags = u32at(bytes, at + 4)?;
        if kind == 0 || kind == 4 || kind == 6 || (kind == 0x6474e551 && flags & 1 == 0) {
            continue;
        }
        if kind != 1 || !matches!(flags, 4..=6) {
            return Err(Error::Permission);
        }
        let offset = u64at(bytes, at + 8)?;
        let va = u64at(bytes, at + 16)?;
        let filesz = u64at(bytes, at + 32)?;
        let memsz = u64at(bytes, at + 40)?;
        let align = u64at(bytes, at + 48)?;
        let end = va.checked_add(memsz).ok_or(Error::Range)?;
        if memsz == 0
            || filesz > memsz
            || offset.checked_add(filesz).ok_or(Error::Range)? > bytes.len() as u64
            || va < 0x40000000
            || end > 0x60000000
            || offset % PAGE != va % PAGE
            || align < PAGE
            || !align.is_power_of_two()
            || offset % align != va % align
            || result.count == MAX_SEGMENTS
        {
            return Err(Error::Range);
        }
        let first = va & !(PAGE - 1);
        let last = end.checked_add(PAGE - 1).ok_or(Error::Range)? & !(PAGE - 1);
        for old in &result.segments[..result.count] {
            let old_first = old.va & !(PAGE - 1);
            let old_last = (old.va + old.memory_size + PAGE - 1) & !(PAGE - 1);
            if first < old_last && old_first < last {
                return Err(Error::Overlap);
            }
        }
        result.pages = result
            .pages
            .checked_add(((last - first) / PAGE) as usize)
            .ok_or(Error::Quota)?;
        if result.pages > crate::USER_QUOTA - 32 {
            return Err(Error::Quota);
        }
        result.segments[result.count] = Segment {
            va,
            file_offset: offset,
            file_size: filesz,
            memory_size: memsz,
            writable: flags & 2 != 0,
            executable: flags & 1 != 0,
        };
        result.count += 1;
    }
    if !result.segments[..result.count]
        .iter()
        .any(|s| s.executable && entry >= s.va && entry < s.va + s.file_size)
    {
        return Err(Error::Permission);
    }
    Ok(result)
}
pub fn return_flags(flags: u64) -> u64 {
    (flags & 0x8d5) | 0x202
}
pub fn issue_pid(next: u64) -> Result<(u64, u64), Error> {
    if next == 0 {
        return Err(Error::Range);
    }
    Ok((next, next.checked_add(1).ok_or(Error::Quota)?))
}
/// A saved ring-3 frame may only be resumed with the user selectors, a code
/// pointer in the user image window and a stack pointer inside the profile's
/// mapped user stack `stack` (the kernel passes its own `STACK..STACK_END`).
pub fn valid_return_layout(
    rip: u64,
    rsp: u64,
    cs: u64,
    ss: u64,
    stack: core::ops::Range<u64>,
) -> bool {
    cs == 0x23 && ss == 0x1b && (0x40000000..0x60000000).contains(&rip) && stack.contains(&rsp)
}
/// Pages of one process that its saved frame may return to. A page is remembered only after
/// the page tables allowed it, and everything is forgotten once any page table was written.
///
/// The caller passes the number of such writes as `writes`. It must grow with every write to a
/// table of this process, also when the process gets other tables. A refusal is never kept, so
/// it always comes from the tables themselves.
#[derive(Clone, Copy, Debug)]
pub struct ReturnPages {
    writes: u64,
    /// The page address with the use in bit 0. No page that may be returned to is page 0.
    pages: [u64; 8],
}
/// What a remembered page may be used for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReturnUse {
    Code = 0,
    Stack = 1,
}
impl ReturnPages {
    pub const EMPTY: Self = Self {
        writes: 0,
        pages: [0; 8],
    };
    /// Whether the page of `va` allows this use. `look` reads the page tables.
    pub fn allows(
        &mut self,
        writes: u64,
        va: u64,
        purpose: ReturnUse,
        look: impl FnOnce() -> bool,
    ) -> bool {
        if self.writes != writes {
            *self = Self {
                writes,
                ..Self::EMPTY
            };
        }
        let page = va & !(PAGE - 1);
        let entry = page | purpose as u64;
        let place = &mut self.pages[((page / PAGE) as usize & 3) | (purpose as usize) << 2];
        if page != 0 && *place == entry {
            return true;
        }
        let allowed = look();
        if allowed {
            *place = entry;
        }
        allowed
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageAccess {
    pub physical: u64,
    pub owner: u64,
    pub user: bool,
    pub writable: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopyChunk {
    pub physical: u64,
    pub offset: usize,
    pub length: usize,
}
const NO_CHUNK: CopyChunk = CopyChunk {
    physical: 0,
    offset: 0,
    length: 0,
};
/// Validated user byte range split into at most `N` page chunks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkPlan<const N: usize> {
    pub chunks: [CopyChunk; N],
    pub count: usize,
}
pub type CopyPlan = ChunkPlan<2>;
/// L01 `artifact_read` output bound: one 64 KiB chunk per syscall.
pub const ARTIFACT_READ_MAX: u64 = 64 * 1024;
/// An unaligned 64 KiB range spans at most 17 pages.
pub type ArtifactReadPlan = ChunkPlan<17>;
/// Validate the ordered page list for one sealed artifact before any page
/// tables or aliases are created. The phase-1 artifact quota bounds the
/// duplicate scan without a kernel-stack bitmap or reordered model bytes.
pub fn artifact_pages_preflight<const N: usize>(
    frames: &Frames<N>,
    id: u16,
    generation: u32,
    pages: &[u64],
) -> Result<(), Error> {
    if id == 0 || pages.is_empty() || pages.len() > ARTIFACT_QUOTA {
        return Err(Error::Range);
    }
    let expected = Owner::Artifact {
        id,
        generation,
        sealed: true,
    };
    for (index, &pa) in pages.iter().enumerate() {
        if pages[..index].contains(&pa) {
            return Err(Error::Range);
        }
        if frames.owner(pa)? != expected {
            return Err(Error::Owner);
        }
    }
    Ok(())
}
pub fn copy_plan(
    pointer: u64,
    length: u64,
    pid: u64,
    output: bool,
    lookup: impl FnMut(u64) -> Option<PageAccess>,
) -> Result<CopyPlan, Error> {
    bounded_copy_plan(pointer, length, 320, pid, output, lookup)
}
/// Output range for one L01 `artifact_read` call (at most 64 KiB). Every page is
/// looked up and checked before the plan exists, so a refused range copies no
/// byte; the `0x80000000` bound keeps the artifact window itself out (I2a).
pub fn artifact_read_plan(
    pointer: u64,
    length: u64,
    pid: u64,
    lookup: impl FnMut(u64) -> Option<PageAccess>,
) -> Result<ArtifactReadPlan, Error> {
    bounded_copy_plan(pointer, length, ARTIFACT_READ_MAX, pid, true, lookup)
}
/// Source range for one L01 `artifact_write` call (R3b, K; at most 64 KiB):
/// the filler's own user pages only, never a guard page, the artifact window
/// (`>= 0x80000000`) or kernel memory. Every page is looked up and checked
/// before the plan exists, so a refused range copies no byte. A read-only
/// source page is allowed: the kernel only reads from it.
pub fn artifact_write_plan(
    pointer: u64,
    length: u64,
    pid: u64,
    lookup: impl FnMut(u64) -> Option<PageAccess>,
) -> Result<ArtifactReadPlan, Error> {
    bounded_copy_plan(pointer, length, ARTIFACT_READ_MAX, pid, false, lookup)
}
/// Exact sector input. This does not widen the 320-byte IPC/output contract.
pub fn sector_input_plan(
    pointer: u64,
    pid: u64,
    lookup: impl FnMut(u64) -> Option<PageAccess>,
) -> Result<CopyPlan, Error> {
    bounded_copy_plan(pointer, 512, 512, pid, false, lookup)
}
/// Whole sectors of one block request, 512 to 4096 bytes: input of a WRITE,
/// output of a READ. This does not widen the 320-byte IPC contract either.
pub fn block_plan(
    pointer: u64,
    length: u64,
    pid: u64,
    output: bool,
    lookup: impl FnMut(u64) -> Option<PageAccess>,
) -> Result<CopyPlan, Error> {
    if !length.is_multiple_of(512) {
        return Err(Error::Range);
    }
    bounded_copy_plan(pointer, length, PAGE, pid, output, lookup)
}
/// Whole-sector READ output, including the exact two-page NVMe transfer.
/// An unaligned 8192-byte output spans at most three caller-owned pages.
pub fn block_read_plan(
    pointer: u64,
    length: u64,
    pid: u64,
    lookup: impl FnMut(u64) -> Option<PageAccess>,
) -> Result<ChunkPlan<3>, Error> {
    if !length.is_multiple_of(512) || length > PAGE && length != 2 * PAGE {
        return Err(Error::Range);
    }
    bounded_copy_plan(pointer, length, 2 * PAGE, pid, true, lookup)
}
fn bounded_copy_plan<const N: usize>(
    pointer: u64,
    length: u64,
    maximum: u64,
    pid: u64,
    output: bool,
    mut lookup: impl FnMut(u64) -> Option<PageAccess>,
) -> Result<ChunkPlan<N>, Error> {
    let end = pointer.checked_add(length).ok_or(Error::Range)?;
    if length == 0 || length > maximum || pointer < 0x40000000 || end > 0x80000000 {
        return Err(Error::Range);
    }
    let mut plan = ChunkPlan {
        chunks: [NO_CHUNK; N],
        count: 0,
    };
    let mut cursor = pointer;
    while cursor < end {
        let page = lookup(cursor).ok_or(Error::Permission)?;
        if !page.user || page.owner != pid || output && !page.writable || page.physical % PAGE != 0
        {
            return Err(Error::Permission);
        }
        let offset = (cursor & (PAGE - 1)) as usize;
        let length = core::cmp::min(PAGE - offset as u64, end - cursor) as usize;
        plan.chunks[plan.count] = CopyChunk {
            physical: page.physical,
            offset,
            length,
        };
        plan.count += 1;
        cursor += length as u64;
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Kind, Range};
    #[test]
    fn block_read_validates_three_pages_and_refuses_bad_third_page() {
        let start = 0x4001_0001;
        let good = |va: u64| PageAccess {
            physical: va & !(PAGE - 1),
            owner: 7,
            user: true,
            writable: true,
        };
        let plan = block_read_plan(start, 8192, 7, |va| Some(good(va))).unwrap();
        assert_eq!(plan.count, 3);
        assert_eq!(plan.chunks.map(|c| c.length), [4095, 4096, 1]);
        for fault in 0..5 {
            let mut visits = 0;
            assert_eq!(
                block_read_plan(start, 8192, 7, |va| {
                    visits += 1;
                    let mut page = good(va);
                    if visits == 3 {
                        match fault {
                            0 => return None,
                            1 => page.owner = 8,
                            2 => page.writable = false,
                            3 => page.user = false,
                            _ => page.physical += 1,
                        }
                    }
                    Some(page)
                }),
                Err(Error::Permission)
            );
            assert_eq!(visits, 3);
        }
        for (pointer, length) in [
            (u64::MAX - 4095, 8192),
            (0x7fff_f001, 8192),
            (start, 4608),
            (start, 0),
            (start, 8193),
        ] {
            assert_eq!(
                block_read_plan(pointer, length, 7, |_| panic!("invalid range lookup")),
                Err(Error::Range)
            );
        }
        assert_eq!(
            block_plan(start, 8192, 7, false, |_| panic!("oversized input lookup")),
            Err(Error::Range)
        );
    }
    #[test]
    fn artifact_pages_preflight_rejects_wrong_owner_generation_and_duplicates() {
        let mut frames = Frames::<32>::new();
        frames.admit(Range::pages(PAGE, 31).unwrap(), 7, 0x0f, &[]);
        let owner = Owner::Artifact {
            id: 7,
            generation: 3,
            sealed: false,
        };
        let first = frames.allocate(owner, |_| {}).unwrap();
        let second = frames.allocate(owner, |_| {}).unwrap();
        let user = frames.allocate(Owner::User(1, Kind::Data), |_| {}).unwrap();
        assert_eq!(
            artifact_pages_preflight(&frames, 7, 3, &[first, second]),
            Err(Error::Owner)
        );
        frames.seal_artifact(7, 3, 2).unwrap();
        assert_eq!(
            artifact_pages_preflight(&frames, 7, 3, &[first, second]),
            Ok(())
        );
        assert_eq!(
            artifact_pages_preflight(&frames, 7, 4, &[first]),
            Err(Error::Owner)
        );
        assert_eq!(
            artifact_pages_preflight(&frames, 7, 3, &[first, user]),
            Err(Error::Owner)
        );
        assert_eq!(
            artifact_pages_preflight(&frames, 7, 3, &[first, first]),
            Err(Error::Range)
        );
        assert_eq!(
            artifact_pages_preflight(&frames, 7, 3, &[]),
            Err(Error::Range)
        );
        assert_eq!(
            artifact_pages_preflight(&frames, 0, 3, &[first]),
            Err(Error::Range)
        );
    }
    #[test]
    fn artifact_read_plan_validates_all_seventeen_pages_before_copy() {
        let start = 0x4001_0001;
        let good = |va: u64| {
            Some(PageAccess {
                physical: va & !(PAGE - 1),
                owner: 7,
                user: true,
                writable: true,
            })
        };
        let plan = artifact_read_plan(start, ARTIFACT_READ_MAX, 7, good).unwrap();
        assert_eq!(plan.count, 17);
        assert_eq!(plan.chunks[0].offset, 1);
        assert_eq!(plan.chunks[0].length, (PAGE - 1) as usize);
        assert_eq!(plan.chunks[16].length, 1);

        let mut visited = 0;
        assert_eq!(
            artifact_read_plan(start, ARTIFACT_READ_MAX, 7, |va| {
                visited += 1;
                good(va).map(|mut page| {
                    if visited == 17 {
                        page.writable = false;
                    }
                    page
                })
            }),
            Err(Error::Permission)
        );
        assert_eq!(visited, 17);
        assert_eq!(
            artifact_read_plan(start, ARTIFACT_READ_MAX + 1, 7, good),
            Err(Error::Range)
        );
        assert!(artifact_read_plan(0x7fff_ffff, 2, 7, good).is_err());
        assert!(copy_plan(start, 512, 7, true, good).is_err());
        assert!(sector_input_plan(start, 7, good).is_ok());
    }
    // R3b (B F5, K): the fill source is validated whole before any copy; a
    // guard page, a foreign page, a kernel page, the artifact window or an
    // out-of-bound length refuses the call.
    #[test]
    fn artifact_write_plan_accepts_only_the_fillers_own_user_pages() {
        let start = 0x4001_0001;
        let page = |owner: u64, user: bool| PageAccess {
            physical: 0x20_0000,
            owner,
            user,
            writable: false,
        };
        let plan =
            artifact_write_plan(start, ARTIFACT_READ_MAX, 7, |_| Some(page(7, true))).unwrap();
        assert_eq!(plan.count, 17);
        // The last of 17 pages is a guard page, foreign or kernel-only: the
        // whole range is refused after every page was looked up.
        for last in [None, Some(page(8, true)), Some(page(7, false))] {
            let mut visited = 0;
            assert_eq!(
                artifact_write_plan(start, ARTIFACT_READ_MAX, 7, |_| {
                    visited += 1;
                    if visited == 17 {
                        last
                    } else {
                        Some(page(7, true))
                    }
                }),
                Err(Error::Permission)
            );
            assert_eq!(visited, 17);
        }
        let good = |_| Some(page(7, true));
        for (pointer, length) in [
            (start, 0),
            (start, ARTIFACT_READ_MAX + 1),
            (0x7fff_ffff, 2),
            (0x8000_0000, 8),
            (0x3fff_ffff, 2),
            (u64::MAX, 1),
        ] {
            assert_eq!(
                artifact_write_plan(pointer, length, 7, good),
                Err(Error::Range)
            );
        }
    }
    #[test]
    fn sector_input_validates_second_page_owner_and_preserves_ipc_limit() {
        let ro = |va: u64| {
            Some(PageAccess {
                physical: va & !(PAGE - 1),
                owner: 7,
                user: true,
                writable: false,
            })
        };
        let plan = sector_input_plan(0x40013f01, 7, ro).unwrap();
        assert_eq!(plan.count, 2);
        assert_eq!(plan.chunks[0].length, 255);
        assert_eq!(plan.chunks[1].length, 257);
        assert!(copy_plan(0x40013000, 512, 7, false, ro).is_err());
        assert!(sector_input_plan(u64::MAX - 255, 7, ro).is_err());
        assert!(sector_input_plan(0x40013f01, 7, |va| if va >= 0x40014000 {
            None
        } else {
            ro(va)
        })
        .is_err());
        assert!(sector_input_plan(0x40013f01, 8, ro).is_err());
        assert!(sector_input_plan(0x40013f01, 7, |va| ro(va).map(|mut p| {
            p.user = va < 0x40014000;
            p
        }))
        .is_err());
    }
    #[test]
    fn copy_plan_checks_entire_range_before_any_copy() {
        let good = |_: u64| {
            Some(PageAccess {
                physical: 0x1000,
                owner: 1,
                user: true,
                writable: true,
            })
        };
        for pointer in [0, 0x2000000, 0x0001000040000000, u64::MAX - 100, 0x7fffff00] {
            assert!(copy_plan(pointer, 320, 1, true, good).is_err());
        }
        assert_eq!(
            copy_plan(0x40011001, 320, 1, true, good).unwrap().chunks[0].offset,
            1
        );
        assert!(
            copy_plan(0x40011fff, 320, 1, true, |va| if va >= 0x40012000 {
                None
            } else {
                good(va)
            })
            .is_err()
        );
        let ro = |_: u64| {
            Some(PageAccess {
                physical: 0x1000,
                owner: 1,
                user: true,
                writable: false,
            })
        };
        assert!(copy_plan(0x40011000, 320, 1, true, ro).is_err());
        assert!(copy_plan(0x40011000, 320, 1, false, ro).is_ok());
        assert!(copy_plan(0x40011000, 320, 2, false, good).is_err());
        assert!(copy_plan(0x40011000, 320, 1, false, |_| Some(PageAccess {
            physical: 0x1000,
            owner: 1,
            user: false,
            writable: true
        }))
        .is_err());
    }
    fn elf() -> [u8; 8192] {
        let mut b = [0; 8192];
        b[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        for (at, v) in [(16, 2u16), (18, 62), (52, 64), (54, 56), (56, 1)] {
            b[at..at + 2].copy_from_slice(&v.to_le_bytes());
        }
        b[20..24].copy_from_slice(&1u32.to_le_bytes());
        for (at, v) in [
            (24, 0x40000000u64),
            (32, 64),
            (72, 4096),
            (80, 0x40000000),
            (96, 8),
            (104, 4096),
            (112, 4096),
        ] {
            b[at..at + 8].copy_from_slice(&v.to_le_bytes());
        }
        b[64..68].copy_from_slice(&1u32.to_le_bytes());
        b[68..72].copy_from_slice(&5u32.to_le_bytes());
        b
    }
    #[test]
    fn valid_and_wx_entry_checks() {
        let mut b = elf();
        assert_eq!(parse(&b).unwrap().pages, 1);
        b[68..72].copy_from_slice(&7u32.to_le_bytes());
        assert!(parse(&b).is_err());
        let mut b = elf();
        b[24..32].copy_from_slice(&0x40001000u64.to_le_bytes());
        assert!(parse(&b).is_err());
    }
    #[test]
    fn legal_large_image_and_exact_user_mapping_budget() {
        let mut b = elf();
        b[104..112].copy_from_slice(&(33u64 * PAGE).to_le_bytes());
        assert_eq!(parse(&b).unwrap().pages, 33);
        b[104..112].copy_from_slice(&(2016u64 * PAGE).to_le_bytes());
        assert_eq!(parse(&b).unwrap().pages + 32, 2048);
        b[104..112].copy_from_slice(&(2017u64 * PAGE).to_le_bytes());
        assert_eq!(parse(&b).unwrap_err(), Error::Quota);
    }
    #[test]
    fn overflow_offset_and_page_overlap() {
        let mut b = elf();
        b[104..112].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(parse(&b).is_err());
        let mut b = elf();
        b[72..80].copy_from_slice(&4097u64.to_le_bytes());
        assert!(parse(&b).is_err());
        let mut b = elf();
        b[112..120].copy_from_slice(&8192u64.to_le_bytes());
        assert!(parse(&b).is_err());
        let mut b = elf();
        b[56..58].copy_from_slice(&2u16.to_le_bytes());
        let (a, c) = b.split_at_mut(120);
        c[..56].copy_from_slice(&a[64..120]);
        assert_eq!(parse(&b).unwrap_err(), Error::Overlap);
    }
    #[test]
    fn return_flags_strip_authority() {
        assert_eq!(return_flags(u64::MAX), 0xad7);
        assert_eq!(return_flags(0), 0x202);
        assert_eq!(
            return_flags(u64::MAX)
                & ((3 << 12) | (1 << 10) | (1 << 8) | (1 << 14) | (1 << 17) | (1 << 18)),
            0
        );
    }
    #[test]
    fn pids_survive_16bit_boundary_and_never_wrap() {
        let mut next = 65534u64;
        for expected in [65534, 65535, 65536, 65537] {
            let (pid, new_next) = issue_pid(next).unwrap();
            assert_eq!(pid, expected);
            next = new_next;
        }
        assert_eq!(issue_pid(u64::MAX), Err(Error::Quota));
        assert_eq!(issue_pid(0), Err(Error::Range));
    }
    #[test]
    fn a_return_page_is_looked_up_again_after_any_write_and_for_another_use() {
        let mut pages = ReturnPages::EMPTY;
        let mut look = |writes, va, purpose, answer| {
            let mut looked = false;
            let allowed = pages.allows(writes, va, purpose, || {
                looked = true;
                answer
            });
            (allowed, looked)
        };
        use ReturnUse::{Code, Stack};
        // A refusal is never kept.
        assert_eq!(look(7, 0x4000_0010, Code, false), (false, true));
        assert_eq!(look(7, 0x4000_0010, Code, true), (true, true));
        // The same page, also at another place in it, needs no second look.
        assert_eq!(look(7, 0x4000_0fff, Code, false), (true, false));
        // Another use, the next page and a page at the same place are looked up.
        assert_eq!(look(7, 0x4000_0010, Stack, false), (false, true));
        assert_eq!(look(7, 0x4000_1000, Code, false), (false, true));
        assert_eq!(look(7, 0x4000_4000, Code, false), (false, true));
        assert_eq!(look(7, 0x4000_4000, Code, true), (true, true));
        assert_eq!(look(7, 0x4000_0010, Code, false), (false, true));
        // Page 0 is never remembered, though an empty place holds a zero.
        assert_eq!(look(7, 8, Code, true), (true, true));
        assert_eq!(look(7, 8, Code, false), (false, true));
        // One write to a table forgets all of them.
        assert_eq!(look(7, 0x7fff_e000, Stack, true), (true, true));
        assert_eq!(look(7, 0x7fff_e000, Stack, false), (true, false));
        assert_eq!(look(8, 0x7fff_e000, Stack, false), (false, true));
        assert_eq!(look(8, 0x4000_4000, Code, false), (false, true));
    }
    #[test]
    fn user_return_layout_rejects_untrusted_stack_and_noncanonical_alias() {
        const STACK: core::ops::Range<u64> = 0x7ffef000..0x7ffff000;
        assert!(valid_return_layout(
            0x40000000, 0x7fffeff8, 0x23, 0x1b, STACK
        ));
        for rsp in [0, 0x7ffeefff, 0x7ffff000, u64::MAX] {
            assert!(!valid_return_layout(0x40000000, rsp, 0x23, 0x1b, STACK));
        }
        for rip in [0, 0x2000000, 0x60000000, 0x0001000040000000] {
            assert!(!valid_return_layout(rip, 0x7fffeff8, 0x23, 0x1b, STACK));
        }
        assert!(!valid_return_layout(0x40000000, 0x7fffeff8, 8, 0x1b, STACK));
        // A profile with a deeper mapped stack (B03 update service) accepts a
        // pointer below the default window only because its range says so.
        const DEEP: core::ops::Range<u64> = 0x7ff7f000..0x7ffff000;
        assert!(valid_return_layout(
            0x40000000, 0x7ffb0000, 0x23, 0x1b, DEEP
        ));
        assert!(!valid_return_layout(
            0x40000000, 0x7ffb0000, 0x23, 0x1b, STACK
        ));
        assert!(!valid_return_layout(
            0x40000000, 0x7ff7eff8, 0x23, 0x1b, DEEP
        ));
    }
}
