//! The boundary to the hardware: registers, six base pages, an optional read page and
//! optional pages for a range that only gets compared with zero.
//!
//! The protocol code is safe and generic over [`Access`]. `Mapped` is the only
//! implementation with raw pointers; tests put a model of a controller here.

/// Bytes of one DMA page. It is also the memory page size of the controller (CC.MPS = 0).
pub const PAGE_BYTES: usize = 4096;
/// DMA pages of one disk.
pub const DMA_PAGES: usize = 6;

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
    /// Sectors of a request that covers only a part of a larger sector of the disk. The
    /// controller is never told where this page is.
    Kept,
    /// Optional second page of an aligned 8 KiB read. Only when Access::has_read_page.
    ReadTail,
}
impl Page {
    /// Every required page, in the order of the addresses given to `Mapped::new`.
    pub const ALL: [Self; DMA_PAGES] = [
        Self::AdminSubmission,
        Self::AdminCompletion,
        Self::Submission,
        Self::Completion,
        Self::Data,
        Self::Kept,
    ];
}

/// Most data pages of one [`crate::Operation::Zero`].
pub const RANGE_PAGES: usize = 32;

/// The pages for [`crate::Operation::Zero`], as the controller sees them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    /// The first of [`RANGE_PAGES`] pages that lie next to each other. The controller only
    /// writes them.
    pub data: u64,
    /// The PRP list: the addresses of all of them but the first. The controller only reads it,
    /// and the driver never reads it back.
    pub list: u64,
}

/// Registers and DMA pages of one controller. Every value read is untrusted.
pub trait Access {
    /// Length of the mapped registers. The driver asks for no offset outside it.
    fn register_bytes(&self) -> u64;
    /// One 32-bit register read at an offset that is a multiple of 4.
    fn read32(&self, offset: u64) -> u32;
    /// One 32-bit register write at an offset that is a multiple of 4.
    fn write32(&mut self, offset: u64, value: u32);
    /// Whether ReadTail is present at the physical page following Data, distinct
    /// from every required page. This mapping must remain fixed like the others.
    fn has_read_page(&self) -> bool {
        false
    }
    /// The pages for a range, when there are any. They stay fixed like the others.
    fn range(&self) -> Option<Range> {
        None
    }
    /// Writes 0xff to all pages of the range, so that a controller that transfers too little
    /// does not leave zeros. Does nothing without a range.
    fn fill_range(&mut self) {}
    /// The first `pages` pages of the range hold only zero.
    fn range_is_zero(&self, _pages: usize) -> bool {
        false
    }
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
