//! The registers and DMA pages of a real controller.
//!
//! Only for x86_64: another architecture needs a barrier that also covers device memory.
use crate::access::{Access, Page, DMA_PAGES, PAGE_BYTES};
use core::sync::atomic::{fence, Ordering};
use virtio_core::{Error, PHYSICAL_LIMIT};

/// Permanently mapped registers and DMA pages of one controller.
pub struct Mapped {
    registers: *mut u8,
    register_bytes: u64,
    pages: [(*mut u8, u64); DMA_PAGES],
    tail: Option<(*mut u8, u64)>,
}
// SAFETY: by the contract of `new` the mappings hold in every context that uses the
// value, and only the value reaches the registers and the pages.
unsafe impl Send for Mapped {}
impl Mapped {
    /// Takes the registers and, for each page of [`Page::ALL`], its mapped and its
    /// physical address.
    ///
    /// # Safety
    /// - `registers` maps `register_bytes` bytes of BAR0 of one NVMe controller, uncached.
    /// - Each page is mapped RAM of 4,096 bytes that only this value uses, and its second
    ///   address is the address at which the controller reaches that same page.
    /// - No reference to the registers or the pages exists, and nothing else writes the
    ///   registers.
    /// - The value goes to `Device::start` and nothing else calls its [`Access`]
    ///   methods: a register write can make the controller overwrite any memory.
    /// - Every context that uses the value has these mappings.
    /// - The mappings and the pages stay as they are, also after this value is dropped,
    ///   until `Device::reset_acknowledged` was true or the computer restarts.
    pub unsafe fn new(
        registers: *mut u8,
        register_bytes: u64,
        pages: [(*mut u8, u64); DMA_PAGES],
    ) -> Result<Self, Error> {
        if registers.is_null() || !registers.addr().is_multiple_of(PAGE_BYTES) {
            return Err(Error::Range);
        }
        for (i, (mapped, physical)) in pages.iter().enumerate() {
            if mapped.is_null()
                || !mapped.addr().is_multiple_of(PAGE_BYTES)
                || *physical == 0
                || !physical.is_multiple_of(PAGE_BYTES as u64)
                || *physical >= PHYSICAL_LIMIT
                || pages[..i].iter().any(|(m, p)| m == mapped || p == physical)
            {
                return Err(Error::Range);
            }
        }
        Ok(Self {
            registers,
            register_bytes,
            pages,
            tail: None,
        })
    }
    /// Attach one additional pinned frame for 8 KiB reads before Device::start.
    ///
    /// # Safety
    /// The extra page must meet the same exclusive mapping, address and lifetime
    /// requirements as the pages in [`Self::new`], including across a reset.
    pub unsafe fn with_read_page(mut self, page: (*mut u8, u64)) -> Result<Self, Error> {
        let (mapped, physical) = page;
        let first = self.physical(Page::Data);
        let end = mapped.addr().checked_add(PAGE_BYTES).ok_or(Error::Range)?;
        let registers_end = (self.registers.addr() as u64)
            .checked_add(self.register_bytes)
            .ok_or(Error::Range)?;
        if self.tail.is_some()
            || mapped.is_null()
            || !mapped.addr().is_multiple_of(PAGE_BYTES)
            || ((mapped.addr() as u64) < registers_end && end > self.registers.addr())
            || physical != first + PAGE_BYTES as u64
            || physical >= PHYSICAL_LIMIT
            || self
                .pages
                .iter()
                .any(|&(m, p)| m == mapped || p == physical)
        {
            return Err(Error::Range);
        }
        self.tail = Some(page);
        Ok(self)
    }
    fn page(&self, page: Page) -> (*mut u8, u64) {
        if page == Page::ReadTail {
            self.tail.expect("second read page")
        } else {
            self.pages[page as usize]
        }
    }
    fn register(&self, offset: u64) -> *mut u32 {
        assert!(offset.is_multiple_of(4) && offset < self.register_bytes);
        assert!(self.register_bytes - offset >= 4);
        self.registers.wrapping_add(offset as usize).cast()
    }
    fn at(&self, page: Page, offset: usize, length: usize) -> *mut u8 {
        assert!(offset <= PAGE_BYTES && length <= PAGE_BYTES - offset);
        self.page(page).0.wrapping_add(offset)
    }
}
impl Access for Mapped {
    fn register_bytes(&self) -> u64 {
        self.register_bytes
    }
    fn read32(&self, offset: u64) -> u32 {
        // SAFETY: `register` checked bounds and alignment inside the mapping of `new`.
        unsafe { self.register(offset).read_volatile() }
    }
    fn write32(&mut self, offset: u64, value: u32) {
        // SAFETY: `register` checked bounds and alignment inside the mapping of `new`.
        unsafe { self.register(offset).write_volatile(value) }
    }
    fn has_read_page(&self) -> bool {
        self.tail.is_some()
    }
    fn physical(&self, page: Page) -> u64 {
        self.page(page).1
    }
    fn load32(&self, page: Page, offset: usize) -> u32 {
        assert!(offset.is_multiple_of(4));
        // SAFETY: `at` checked the bounds, the offset is aligned, and no reference to
        // this memory, which the controller may change, is made.
        unsafe { self.at(page, offset, 4).cast::<u32>().read_volatile() }
    }
    fn load(&self, page: Page, offset: usize, mut bytes: &mut [u8]) {
        let mut from = self.at(page, offset, bytes.len());
        if from.cast::<u64>().is_aligned() {
            let (words, tail) = bytes.as_chunks_mut::<8>();
            for word in words {
                // SAFETY: Each complete word is aligned and within the DMA RAM range
                // checked by `at`. No reference to the page is made.
                *word = unsafe { from.cast::<u64>().read_volatile() }.to_ne_bytes();
                from = from.wrapping_add(8);
            }
            bytes = tail;
        }
        for (i, byte) in bytes.iter_mut().enumerate() {
            // SAFETY: `at` checked the whole length; no reference to the page is made.
            *byte = unsafe { from.wrapping_add(i).read_volatile() };
        }
    }
    fn store(&mut self, page: Page, offset: usize, bytes: &[u8]) {
        let to = self.at(page, offset, bytes.len());
        for (i, byte) in bytes.iter().enumerate() {
            // SAFETY: `at` checked the whole length; no reference to the page is made.
            unsafe { to.wrapping_add(i).write_volatile(*byte) };
        }
    }
    fn clear(&mut self, page: Page) {
        let to = self.at(page, 0, PAGE_BYTES).cast::<u64>();
        for i in 0..PAGE_BYTES / 8 {
            // SAFETY: `new` checked the page alignment and `at` its length.
            unsafe { to.wrapping_add(i).write_volatile(0) };
        }
    }
    fn barrier(&self) {
        // Enough on x86_64 with uncached registers.
        fence(Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[repr(align(4096))]
    struct Data([u8; PAGE_BYTES]);

    fn load(data: &mut Data, offset: usize, bytes: &mut [u8]) {
        let mut mapped = Mapped {
            registers: core::ptr::null_mut(),
            register_bytes: 0,
            tail: None,
            pages: [(core::ptr::null_mut(), 0); DMA_PAGES],
        };
        mapped.pages[Page::Data as usize].0 = data.0.as_mut_ptr();
        mapped.load(Page::Data, offset, bytes);
    }

    #[test]
    fn load_copies_exact_range_between_canaries() {
        let mut data = Data(core::array::from_fn(|i| (i % 251) as u8));
        for (start, len) in [
            (0, PAGE_BYTES),
            (512, 512),
            (PAGE_BYTES - 16, 15),
            (PAGE_BYTES - 15, 15),
            (PAGE_BYTES - 8, 7),
            (PAGE_BYTES, 0),
        ] {
            let mut out = [0xff; PAGE_BYTES + 2];
            load(&mut data, start, &mut out[1..1 + len]);
            assert_eq!(out[1..1 + len], data.0[start..start + len]);
            assert_eq!((out[0], out[1 + len]), (0xff, 0xff));
        }
    }

    #[test]
    #[should_panic]
    fn load_rejects_tail_past_page() {
        load(&mut Data([0; PAGE_BYTES]), PAGE_BYTES - 8, &mut [0; 9]);
    }
}
