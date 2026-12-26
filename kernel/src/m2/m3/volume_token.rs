//! First start of an installed disk (issue 1623): the token of the installation
//! goes away before any process exists that could get a right to a disk. While it
//! is there, an installation medium offers the disk again. So no desktop may ever
//! have run on a disk that still has it, also after a power cut.
use super::*;
use boot_protocol::boot_disk::{BootDisk, Drive};

/// `install_plan::{INBOX, TOKEN_MAGIC}`: the first sector of the update inbox.
const TOKEN_AT: u64 = 65_551;
const TOKEN_MAGIC: &[u8] = b"BARYON-INSTALL-1";
/// For one request, in cycles of the time stamp counter: at least 5 s at 6 GHz.
/// No timer runs yet.
const LIMIT: u64 = 1 << 35;

const HEADER: Operation = Operation::Read {
    sector: 1,
    offset: 0,
    length: 512,
};

fn matches(device: &Device, header: &[u8; 512]) -> bool {
    let BootDisk::Captured { drive, .. } = crate::m2::disk() else {
        return false;
    };
    let live = device.negotiated();
    drive
        .identity
        .matches_disk(live.block_size, live.capacity, header)
}

/// The broker cannot wait for the disk on a timer tick. Keep the lane in reset
/// until the new device has answered the same identity check as at boot.
pub(super) fn check_after_reset(lane: &mut Lane, now: u64) {
    let device = lane.device.as_mut().unwrap();
    let valid = if now >= lane.reset_deadline {
        false
    } else if lane.checking_header {
        device_access();
        match device.poll(0) {
            Ok(None) => return,
            Ok(Some((header, Completion::Success))) => matches(device, &header),
            _ => false,
        }
    } else {
        if publish(device, HEADER, None).is_some() {
            lane.checking_header = true;
            return;
        }
        false
    };
    lane.checking_header = false;
    if !valid {
        device_access();
        device.begin_reset();
    }
    lane.finish_reset(valid);
}

/// At every start from an installed disk. Never the medium or another disk: only
/// the disk that the loader recorded has a store range.
pub(super) fn erase() -> Option<Drive> {
    let BootDisk::Captured {
        store, drive, data, ..
    } = crate::m2::disk()
    else {
        return None;
    };
    if data.count == 0 || !runtime().lanes[0].matches_drive(&drive) {
        return None;
    }
    // The slot and capacity alone also match a replacement of the same size.
    let Some(header) = request(HEADER, None) else {
        stop(b"IDENTITY_READ")
    };
    if !matches(runtime().lanes[0].device.as_ref().unwrap(), &header) {
        stop(b"IDENTITY")
    }
    let sector = store.first + TOKEN_AT;
    let read = || {
        request(
            Operation::Read {
                sector,
                offset: 0,
                length: 512,
            },
            None,
        )
    };
    let Some(mut found) = read() else {
        stop(b"READ")
    };
    let ours = found.starts_with(TOKEN_MAGIC);
    // SAFETY: A live local array. The buffer of the driver gets the zeros of the read below.
    unsafe { core::ptr::write_volatile(&mut found, [0; 512]) };
    if !ours {
        return Some(drive);
    }
    if request(Operation::Write { sector, count: 1 }, Some(&[0; 512])).is_none() {
        stop(b"WRITE")
    }
    if request(Operation::Flush, None).is_none() {
        stop(b"FLUSH")
    }
    if read() != Some([0; 512]) {
        stop(b"READ_BACK")
    }
    serial::write(b"INSTALL_TOKEN:ERASED\n");
    Some(drive)
}

fn publish(device: &mut Device, operation: Operation, input: Option<&[u8]>) -> Option<()> {
    device_access();
    device.prepare_operation(operation, input, false).ok()?;
    device_access();
    device.publish_prepared(false).ok()
}

/// One request, before the broker has any. The content of a sector that was read.
fn request(operation: Operation, input: Option<&[u8]>) -> Option<[u8; 512]> {
    let device = runtime().lanes[0].device.as_mut()?;
    publish(device, operation, input)?;
    // SAFETY: RDTSC exists on every x86-64 processor and reads a counter only.
    let now = || unsafe { core::arch::x86_64::_rdtsc() };
    let start = now();
    while now().wrapping_sub(start) < LIMIT {
        device_access();
        match device.poll(0) {
            Ok(None) => core::hint::spin_loop(),
            Ok(Some((data, Completion::Success))) => return Some(data),
            _ => return None,
        }
    }
    None
}

/// The next start tries again. The text stays when the machine may not restart.
fn stop(reason: &[u8]) -> ! {
    // No broker will run to revoke bus mastering after this boot failure.
    if let Some(device) = runtime().lanes[0].device.as_mut() {
        device_access();
        device.begin_reset();
    }
    const TEXT: [&[u8]; 4] = [
        b"Baryon OS did not start.",
        b"The disk did not accept a change.",
        b"Switch the computer off and on again.",
        b"If this comes back, the disk may be broken.",
    ];
    const SCALE: usize = 2;
    for (row, line) in TEXT.iter().enumerate() {
        for (column, byte) in line.iter().enumerate() {
            for (y, bits) in ui_core::glyph(*byte).into_iter().enumerate() {
                let pixels: [u32; 6 * SCALE] = core::array::from_fn(|x| {
                    let lit = x / SCALE < 5 && bits >> (4 - x / SCALE) & 1 != 0;
                    u32::from(lit) * 0x00ff_ffff
                });
                for copy in 0..SCALE {
                    let x = 40 + column * pixels.len();
                    let y = 40 + row * 12 * SCALE + y * SCALE + copy;
                    // Without a screen the serial line below remains.
                    let _ = crate::framebuffer::write_pixels(x as u32, y as u32, &pixels);
                }
            }
        }
    }
    serial::fail_in(b"INSTALL_TOKEN", reason)
}
