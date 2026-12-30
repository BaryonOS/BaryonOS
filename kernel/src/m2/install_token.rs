//! First start, before any grant. The caller has verified the disk and supplies
//! the start of its store in 512-byte sectors. Only confirmed I/O returns Some.
use install_plan::{INBOX, SECTOR, TOKEN_MAGIC};
use virtio_core::Operation;

/// True only after a confirmed write, flush and readback. A different inbox
/// (for example an update manifest) must stay untouched.
pub(super) fn erase(
    store: u64,
    mut request: impl FnMut(Operation, Option<&[u8]>) -> Option<[u8; SECTOR]>,
) -> Result<bool, &'static [u8]> {
    let Some(sector) = store.checked_add(INBOX) else {
        return Err(b"RANGE");
    };
    let read = Operation::Read {
        sector,
        offset: 0,
        length: SECTOR as u64,
    };
    let Some(mut found) = request(read, None) else {
        return Err(b"READ");
    };
    let ours = found.starts_with(&TOKEN_MAGIC);
    // SAFETY: The whole local array is live, aligned and exclusively owned.
    unsafe { core::ptr::write_volatile(&mut found, [0; SECTOR]) };
    if !ours {
        return Ok(false);
    }
    if request(Operation::Write { sector, count: 1 }, Some(&[0; SECTOR])).is_none() {
        return Err(b"WRITE");
    }
    if request(Operation::Flush, None).is_none() {
        return Err(b"FLUSH");
    }
    if request(read, None) != Some([0; SECTOR]) {
        return Err(b"READ_BACK");
    }
    Ok(true)
}
