#![no_std]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Wired network card Intel 82574L: one receive and one transmit ring, by polling.
//!
//! For the kernel, which keeps the registers and the rings. No process gets them: the same
//! registers can rewrite the permanent memory of the card.
//!
//! Everything that the card writes is checked. A value that cannot be right closes the card,
//! and only a reset opens it again. These checks do not replace an IOMMU: the card
//! writes to every address that a descriptor names and the IOMMU lets through.
//!
//! Source of every register and field: Intel 82574 GbE Controller Family Datasheet, revision 2.5
//! (April 2009), and its Specification Update, revision 4.1 (February 2020). The numbers in the
//! comments are sections of the first, and errata of the second. A register is cited by its name in
//! section 10.2 of the first.
mod control;
mod rings;
mod session;

pub use control::{Card, Hardware, Link, REGISTER_PAGES};
pub use session::{Access, Sent, Session};
pub use virtio_core::Error;

/// Bytes of one memory page.
pub const PAGE_BYTES: usize = 4096;
/// Shortest frame at the interface: two addresses and a type.
pub const MIN_FRAME_BYTES: usize = 14;
/// Longest frame at the interface, without its checksum.
pub const MAX_FRAME_BYTES: usize = 1514;
/// Bytes of one frame buffer. Two of them fill a page.
pub const BUFFER_BYTES: usize = 2048;
/// Entries of the receive ring. Its length in bytes must be a multiple of 128 (RDLEN).
pub const RECEIVE_ENTRIES: u32 = 16;
/// Entries of the transmit ring, the fewest that the card takes (TDLEN).
pub const TRANSMIT_ENTRIES: u32 = 8;
/// Pages of the receive buffers, which lie next to each other. The card writes them.
pub const RECEIVE_PAGES: usize = RECEIVE_ENTRIES as usize * BUFFER_BYTES / PAGE_BYTES;
/// Where the transmit ring starts in the ring page; the receive ring starts at 0.
const TRANSMIT_RING: usize = 2048;

/// Addresses of the pool as the card sees them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pool {
    /// One page with both rings. The card reads and writes it.
    pub rings: u64,
    /// [`RECEIVE_PAGES`] pages that the card only writes.
    pub receive: u64,
    /// One page that the card only reads, with the frame to send at its start.
    pub transmit: u64,
}
impl Pool {
    fn checked(self) -> Result<Self, Error> {
        let parts = [
            (self.rings, 1),
            (self.receive, RECEIVE_PAGES as u64),
            (self.transmit, 1),
        ];
        let page = PAGE_BYTES as u64;
        for (i, &(start, pages)) in parts.iter().enumerate() {
            let end = start.checked_add(pages * page).ok_or(Error::Range)?;
            let overlaps =
                |&(other, pages): &(u64, u64)| start < other + pages * page && other < end;
            if start == 0 || !start.is_multiple_of(page) || parts[..i].iter().any(overlaps) {
                return Err(Error::Range);
            }
        }
        Ok(self)
    }
}
