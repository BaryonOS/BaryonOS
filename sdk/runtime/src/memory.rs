#![forbid(unsafe_code)]
//! ABI1.7 private heap suffixes. This is no allocator, shared-memory grant,
//! physical address or proof of general 8GiB-profile application capacity.
use crate::Error;

pub const PAGE_BYTES: u64 = 4096;
pub const HEAP_BASE: u64 = 0x6000_0000;
pub const INITIAL_HEAP_BYTES: u64 = 65536;
/// Existing process quota includes text, data, stack and heap together.
pub const MAX_PROCESS_PAGES: u64 = 2048;
/// Maximum atomic heap growth per syscall; larger SDK requests use chunks.
pub const MAX_HEAP_GROW_PAGES: u64 = 64;
pub const HEAP_LIMIT: u64 = HEAP_BASE + MAX_PROCESS_PAGES * PAGE_BYTES;
/// ABI1.7 physical-frame exhaustion; -9 retains its existing Closed meaning.
pub const OUT_OF_MEMORY: i16 = -16;

/// Fresh private RW/NX pages returned by the native kernel. Not Clone/Copy;
/// dropping this descriptor does not unmap memory. There is no shrink contract.
/// Raw-pointer access still requires callers to establish Rust alias/lifetime
/// rules; this type deliberately provides no safe mutable slice or allocator.
#[derive(Debug)]
pub struct OwnedHeapPages {
    base: u64,
    pages: u64,
}

/// A chunked request failed after `mapped_pages` had already committed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeapGrowthError {
    error: Error,
    mapped_pages: u64,
}
impl HeapGrowthError {
    pub const fn error(self) -> Error {
        self.error
    }
    pub const fn mapped_pages(self) -> u64 {
        self.mapped_pages
    }
}
impl OwnedHeapPages {
    pub const fn base_address(&self) -> u64 {
        self.base
    }
    pub const fn page_count(&self) -> u64 {
        self.pages
    }
    pub const fn len_bytes(&self) -> u64 {
        self.pages * PAGE_BYTES
    }
    pub fn as_ptr(&self) -> *mut u8 {
        self.base as *mut u8
    }
}

#[cfg_attr(not(all(target_arch = "x86_64", target_os = "none")), allow(dead_code))]
pub(crate) fn decode_growth(base: u64, pages: u64) -> Result<OwnedHeapPages, Error> {
    let bytes = pages.checked_mul(PAGE_BYTES).ok_or(Error::InvalidReturn)?;
    let end = base.checked_add(bytes).ok_or(Error::InvalidReturn)?;
    if pages == 0
        || pages > MAX_PROCESS_PAGES
        || base < HEAP_BASE + INITIAL_HEAP_BYTES
        || !base.is_multiple_of(PAGE_BYTES)
        || end > HEAP_LIMIT
    {
        return Err(Error::InvalidReturn);
    }
    Ok(OwnedHeapPages { base, pages })
}

#[cfg_attr(not(all(target_arch = "x86_64", target_os = "none")), allow(dead_code))]
pub(crate) fn grow_chunked(
    pages: u64,
    mut grow: impl FnMut(u64) -> Result<OwnedHeapPages, Error>,
    mut yield_now: impl FnMut() -> Result<(), Error>,
) -> Result<OwnedHeapPages, HeapGrowthError> {
    if pages == 0 || pages <= MAX_HEAP_GROW_PAGES || pages >= MAX_PROCESS_PAGES {
        return grow(pages).map_err(|error| HeapGrowthError {
            error,
            mapped_pages: 0,
        });
    }
    let mut base = 0;
    let mut mapped_pages = 0;
    while mapped_pages < pages {
        let chunk = (pages - mapped_pages).min(MAX_HEAP_GROW_PAGES);
        let part = grow(chunk).map_err(|error| HeapGrowthError {
            error,
            mapped_pages,
        })?;
        if mapped_pages == 0 {
            base = part.base_address();
        }
        let expected = base
            .checked_add(mapped_pages * PAGE_BYTES)
            .ok_or(HeapGrowthError {
                error: Error::InvalidReturn,
                mapped_pages: mapped_pages + chunk,
            })?;
        if part.base_address() != expected || part.page_count() != chunk {
            return Err(HeapGrowthError {
                error: Error::InvalidReturn,
                mapped_pages: mapped_pages + chunk,
            });
        }
        mapped_pages += chunk;
        if mapped_pages < pages {
            yield_now().map_err(|error| HeapGrowthError {
                error,
                mapped_pages,
            })?;
        }
    }
    decode_growth(base, pages).map_err(|error| HeapGrowthError {
        error,
        mapped_pages,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    #[test]
    fn fresh_suffix_geometry_and_raw_access_are_preserved() {
        let block = decode_growth(HEAP_BASE + INITIAL_HEAP_BYTES, 33).unwrap();
        assert_eq!(block.base_address(), 0x60010000);
        assert_eq!(block.page_count(), 33);
        assert_eq!(block.len_bytes(), 33 * 4096);
        assert_eq!(block.as_ptr() as u64, block.base_address());
        assert_eq!(
            decode_growth(HEAP_LIMIT - PAGE_BYTES, 1)
                .unwrap()
                .len_bytes(),
            PAGE_BYTES
        );
    }
    #[test]
    fn malformed_or_nonprivate_kernel_extents_fail_closed() {
        for (base, pages) in [
            (HEAP_BASE + INITIAL_HEAP_BYTES, 0),
            (HEAP_BASE, 1),
            (HEAP_BASE + INITIAL_HEAP_BYTES + 1, 1),
            (HEAP_LIMIT, 1),
            (HEAP_LIMIT - PAGE_BYTES, 2),
            (0x3f100000, 1),
            (0x7ffef000, 1),
            (HEAP_BASE + INITIAL_HEAP_BYTES, u64::MAX),
            (u64::MAX - PAGE_BYTES + 1, 1),
            (HEAP_BASE + INITIAL_HEAP_BYTES, MAX_PROCESS_PAGES + 1),
        ] {
            assert!(
                matches!(decode_growth(base, pages), Err(Error::InvalidReturn)),
                "{base:x}/{pages}"
            );
        }
        assert_eq!(OUT_OF_MEMORY, -16);
        assert_eq!(crate::decode_return(-9, 0), Err(Error::Kernel(-9)));
        assert_eq!(
            crate::decode_return(OUT_OF_MEMORY.into(), 0),
            Err(Error::Kernel(OUT_OF_MEMORY))
        );
    }

    #[test]
    fn large_growth_is_bounded_and_yields_between_atomic_chunks() {
        let mut next = HEAP_BASE + INITIAL_HEAP_BYTES;
        let mut requests = std::vec::Vec::new();
        let mut yields = 0;
        let block = grow_chunked(
            129,
            |pages| {
                requests.push(pages);
                let block = decode_growth(next, pages).unwrap();
                next += pages * PAGE_BYTES;
                Ok(block)
            },
            || {
                yields += 1;
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(requests, [64, 64, 1]);
        assert_eq!(yields, 2);
        assert_eq!(block.base_address(), HEAP_BASE + INITIAL_HEAP_BYTES);
        assert_eq!(block.page_count(), 129);
    }

    #[test]
    fn chunk_failure_reports_the_committed_prefix() {
        let mut next = HEAP_BASE + INITIAL_HEAP_BYTES;
        let mut calls = 0;
        let error = grow_chunked(
            129,
            |pages| {
                calls += 1;
                if calls == 3 {
                    return Err(Error::Kernel(OUT_OF_MEMORY));
                }
                let block = decode_growth(next, pages).unwrap();
                next += pages * PAGE_BYTES;
                Ok(block)
            },
            || Ok(()),
        )
        .unwrap_err();
        assert_eq!(error.error(), Error::Kernel(OUT_OF_MEMORY));
        assert_eq!(error.mapped_pages(), 128);
    }
}
