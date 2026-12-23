//! The boundary to the hardware: registers and five DMA pages.
//!
//! The protocol code is safe and generic over [`Access`]. [`Mapped`] is the only
//! implementation with raw pointers; tests put a model of a controller here.
use core::sync::atomic::{fence, Ordering};
use virtio_core::{Error, PHYSICAL_LIMIT};

/// Bytes of one DMA page. It is also the memory page size of the controller (CC.MPS = 0).
pub const PAGE_BYTES: usize = 4096;
/// DMA pages of one disk.
pub const DMA_PAGES: usize = 5;

/// The use of each DMA page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// Admin commands; the controller reads it.
    AdminSubmission,
    /// Admin results; the controller writes it.
    AdminCompletion,
    /// Read, write and flush commands; the controller reads it.
    Submission,
    /// Results of read, write and flush; the controller writes it.
    Completion,
    /// Identify data while the disk starts, then the sectors of one request.
    Data,
}
impl Page {
    /// Every page, in the order of the addresses given to [`Mapped::new`].
    pub const ALL: [Self; DMA_PAGES] = [
        Self::AdminSubmission,
        Self::AdminCompletion,
        Self::Submission,
        Self::Completion,
        Self::Data,
    ];
}

/// Registers and DMA pages of one controller. Every value read is untrusted.
pub trait Access {
    /// Length of the mapped registers. The driver asks for no offset outside it.
    fn register_bytes(&self) -> u64;
    /// One 32-bit register read at an offset that is a multiple of 4.
    fn read32(&self, offset: u64) -> u32;
    /// One 32-bit register write at an offset that is a multiple of 4.
    fn write32(&mut self, offset: u64, value: u32);
    /// Physical address of a page, as the controller sees it.
    fn physical(&self, page: Page) -> u64;
    /// One 32-bit read, in a single access, at an offset that is a multiple of 4.
    fn load32(&self, page: Page, offset: usize) -> u32;
    /// Copies bytes out of a page.
    fn load(&self, page: Page, offset: usize, bytes: &mut [u8]);
    /// Copies bytes into a page.
    fn store(&mut self, page: Page, offset: usize, bytes: &[u8]);
    /// Writes zero to a whole page.
    fn clear(&mut self, page: Page);
    /// Orders all earlier accesses, to memory and to registers, before all later ones.
    fn barrier(&self);
}

/// Permanently mapped registers and DMA pages of one controller.
pub struct Mapped {
    registers: *mut u8,
    register_bytes: u64,
    pages: [(*mut u8, u64); DMA_PAGES],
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
        })
    }
    fn register(&self, offset: u64) -> *mut u32 {
        assert!(offset.is_multiple_of(4) && offset < self.register_bytes);
        assert!(self.register_bytes - offset >= 4);
        self.registers.wrapping_add(offset as usize).cast()
    }
    fn at(&self, page: Page, offset: usize, length: usize) -> *mut u8 {
        assert!(offset <= PAGE_BYTES && length <= PAGE_BYTES - offset);
        self.pages[page as usize].0.wrapping_add(offset)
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
    fn physical(&self, page: Page) -> u64 {
        self.pages[page as usize].1
    }
    fn load32(&self, page: Page, offset: usize) -> u32 {
        assert!(offset.is_multiple_of(4));
        // SAFETY: `at` checked the bounds, the offset is aligned, and no reference to
        // this memory, which the controller may change, is made.
        unsafe { self.at(page, offset, 4).cast::<u32>().read_volatile() }
    }
    fn load(&self, page: Page, offset: usize, bytes: &mut [u8]) {
        let from = self.at(page, offset, bytes.len());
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
        // Enough on x86_64 with uncached registers. Another architecture needs a
        // barrier that also covers device memory before it uses this type.
        fence(Ordering::SeqCst);
    }
}
