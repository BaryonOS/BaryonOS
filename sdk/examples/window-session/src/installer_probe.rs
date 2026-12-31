#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! TEST only (issue 1623): takes the place of the installer. It tries what the kernel
//! must refuse, waits for the right to write, and writes one marked sector.
//! It exits with 0, with 100 when no right came, or with the number of a failed check.
#[allow(dead_code)]
#[path = "../../system/src/support.rs"]
mod support;
use nieuw_os_sdk_runtime::{
    block::DRIVE_SIZE, native, BlockDevice, ChildProcess, Error, Handle, Outgoing, SendEndpoint,
};

const MEDIUM: u64 = 40;
const TARGET: u64 = 48;
const WRITE: u64 = 112;
const PHASE: u64 = 200;
const LINK: u64 = 240;
/// Sectors of the target for which the runner replaces the screen during the writing.
const REPLACED: u64 = 4 << 20;
/// Sectors of the target for which the installer ends as soon as it has the right.
const ENDS: u64 = 6 << 20;
/// A target of this size: end right after the last word.
const AT_ONCE: u64 = 1 << 18;
/// A target of this size: a step of the writing that takes long, on a slow disk.
const LONG: u64 = 1 << 17;
/// Writes in that step, and the 100 Hz ticks that they take at least.
const WRITES: usize = 24;
const LONG_ENOUGH: u64 = 1600;
const MARK: &[u8; 16] = b"INSTALLER-PROBE1";
const SECTOR: u64 = 2048;
/// The sectors of the image of the system, and from bit 32 on those of the recovery.
const IMAGES: u64 = 472;
/// Most bytes of one question whether a range is zero; 0: the target takes none.
const ZERO_LIMIT: u64 = 480;
/// In 100 Hz ticks, longer than init waits.
const LIMIT: u64 = 1500;

fn check(good: bool, step: u64) {
    if !good {
        native::exit(step);
    }
}
fn refused<T>(result: Result<T, Error>, step: u64) {
    check(matches!(result, Err(e) if !e.is_again()), step);
}
fn device(at: u64) -> Option<BlockDevice> {
    Handle::from_raw(support::word(at))
        .ok()
        .map(BlockDevice::from_handle)
}
fn sleep(ticks: u64) {
    let now = native::monotonic_ticks().unwrap_or_else(|_| native::exit(2));
    if native::ipc_wait(&[], now + ticks).is_err() {
        native::exit(3);
    }
}
/// Until the disk is free; init asks it for its name as well.
fn retry<T>(step: u64, mut call: impl FnMut() -> Result<T, Error>) -> T {
    for _ in 0..500 {
        match call() {
            Ok(value) => return value,
            Err(e) if e.is_again() => sleep(1),
            Err(_) => native::exit(step),
        }
    }
    native::exit(step)
}
fn describe(disk: BlockDevice, step: u64) -> [u8; DRIVE_SIZE] {
    let mut out = [0xa5; DRIVE_SIZE];
    let ticket = retry(step, || native::block_describe(disk, &mut out));
    retry(step + 1, || native::block_described(disk, ticket, &mut out));
    out
}
fn read(disk: BlockDevice, sector: u64, out: &mut [u8], step: u64) {
    let length = out.len() as u64;
    let ticket = retry(step, || native::block_read(disk, sector, 0, length));
    if native::block_wait(disk, ticket, out, 1_000_000).is_err() {
        native::exit(step + 1);
    }
}
/// Whether a range is zero: only an NVMe target says so, and only of whole pages of itself.
fn zero(medium: BlockDevice, target: BlockDevice, capacity: u64) {
    const PAGE: u64 = 4096;
    let limit = support::word(ZERO_LIMIT);
    let denied = |disk, sector, length, step| loop {
        match native::block_zero(disk, sector, length) {
            Err(e) if e.is_again() => sleep(1),
            result => return refused(result, step),
        }
    };
    denied(medium, 0, PAGE, 57);
    for (sector, length) in [
        (0, 0),
        (0, 512),
        (0, limit + PAGE),
        (capacity, PAGE),
        (capacity - 1, PAGE),
        (u64::MAX, PAGE),
    ] {
        denied(target, sector, length, 58);
    }
    if limit == 0 {
        return denied(target, 0, PAGE, 59);
    }
    let mut answer = [0];
    let ticket = retry(60, || native::block_zero(target, 0, limit));
    check(
        native::block_wait(target, ticket, &mut answer, 1_000_000).is_ok() && answer == [1],
        61,
    );
}
fn word(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    check(native::check_abi().is_ok(), 1);
    // A report written before the grant must not survive it.
    support::put(PHASE, 5);
    let mut sectors = [0u8; 9 * 512];
    let Some(medium) = device(MEDIUM) else {
        // Not the disk of the record: nothing to install from, so also no right.
        (0..LIMIT / 10).for_each(|_| sleep(10));
        check(support::word(WRITE) == 0, 10);
        native::exit(100);
    };
    read(medium, 0, &mut sectors[..512], 11);
    check(sectors[510..512] == [0x55, 0xaa], 13);
    // Its last sector is there, and nothing behind it.
    let images = support::word(IMAGES);
    let pieces = install_plan::pieces([images as u32, (images >> 32) as u32]);
    let copy: u64 = pieces.iter().map(|piece| piece.2).sum();
    read(medium, copy - 1, &mut sectors[..512], 14);
    refused(native::block_read(medium, copy, 0, 512), 16);
    refused(native::block_read(medium, copy - 1, 0, 1024), 16);
    refused(native::block_read(medium, u64::MAX, 0, 512), 16);
    // The size of the whole medium, and the GUID of its partition table.
    check(support::word(96) > copy && support::word(288) != 0, 17);
    refused(native::block_describe(medium, &mut [0; DRIVE_SIZE]), 18);
    // The token or one of the ten reasons, and never both. The token goes only to
    // the target, where the runner compares it with the hash in the firmware.
    let mut mark = [0u8; 512];
    mark[..16].copy_from_slice(MARK);
    for (i, bytes) in mark[16..48].chunks_exact_mut(8).enumerate() {
        bytes.copy_from_slice(&support::word(256 + i as u64 * 8).to_le_bytes());
    }
    let reason = support::word(248);
    check(
        matches!(reason, 0..=7 | 9..=13) && (reason == 0) == mark[16..48].iter().any(|b| *b != 0),
        12,
    );
    refused(native::block_write(medium, 0, &sectors[..512]), 20);
    refused(native::block_flush(medium), 21);
    // Only init may ask for the right.
    let me = ChildProcess::from_handle(medium.handle());
    check(
        native::grant_install(me, b"BARYON-TEST-TARGET") == Err(Error::Kernel(-5)),
        22,
    );

    let Some(target) = device(TARGET) else {
        // The kernel refuses one wait of this length.
        (0..LIMIT / 10).for_each(|_| sleep(10));
        check(support::word(WRITE) == 0, 23);
        // A service's own status words cannot establish a grant or completion.
        support::put(WRITE, 1);
        native::exit(100);
    };
    check(support::word(WRITE) == 0, 24);
    let drive = describe(target, 25);
    refused(native::block_write(target, SECTOR, &sectors[..512]), 27);
    refused(native::block_flush(target), 28);
    zero(medium, target, word(&drive, 0));
    let mut waited = 0;
    while support::word(WRITE) == 0 {
        if waited >= LIMIT {
            refused(native::block_write(target, SECTOR, &sectors[..512]), 29);
            native::exit(100);
        }
        sleep(10);
        waited += 10;
    }
    let write = device(WRITE).unwrap_or_else(|| native::exit(30));
    check(support::word(PHASE) == 0, 9);
    let capacity = word(&drive, 0);
    if capacity == ENDS {
        native::exit(101);
    }
    let length = word(&drive, 8) >> 32;
    check(word(&drive, 8) & 3 == 3, 31);
    check(support::word(128) == length, 32);
    for i in 0..8 {
        check(
            support::word(136 + i * 8) == word(&drive, 16 + i as usize * 8),
            33,
        );
    }

    support::put(PHASE, 1);
    sleep(5);
    refused(native::block_write(write, SECTOR, &[]), 34);
    refused(native::block_write(write, SECTOR, &sectors), 35);
    refused(native::block_write(write, capacity, &sectors[..512]), 36);
    refused(
        native::block_write(write, capacity - 1, &sectors[..1024]),
        37,
    );
    refused(native::block_read(write, 0, 0, 512), 38);
    refused(native::block_write(medium, 0, &sectors[..512]), 39);
    sectors[..512].copy_from_slice(&mark);
    support::put(PHASE, 2);
    let ticket = retry(40, || native::block_write(write, SECTOR, &sectors[..512]));
    check(
        native::block_wait(write, ticket, &mut [], 1_000_000).is_ok(),
        41,
    );
    if capacity == LONG {
        let ticks = || native::monotonic_ticks().unwrap_or_else(|_| native::exit(2));
        let before = ticks();
        for _ in 0..WRITES {
            let ticket = retry(54, || native::block_write(write, SECTOR, &sectors[..512]));
            check(
                native::block_wait(write, ticket, &mut [], 1_000_000).is_ok(),
                55,
            );
        }
        check(ticks() - before >= LONG_ENOUGH, 56);
    }
    if capacity == REPLACED {
        // The runner ends the screen now. The right and the medium stay; the link is new.
        let old = support::word(LINK);
        let mut waited = 0;
        while support::word(LINK) == old {
            check(waited < LIMIT, 47);
            sleep(10);
            waited += 10;
        }
        let screen = Handle::from_raw(support::word(72)).map(SendEndpoint::from_handle);
        let Ok(message) = Outgoing::new(0, &[0; 128]) else {
            native::exit(48)
        };
        check(
            screen.is_ok_and(|to| native::send(to, &message).is_ok()),
            49,
        );
        read(medium, 0, &mut sectors[..512], 50);
        sectors[..512].copy_from_slice(&mark);
        let ticket = retry(52, || native::block_write(write, SECTOR, &sectors[..512]));
        check(
            native::block_wait(write, ticket, &mut [], 1_000_000).is_ok(),
            53,
        );
    }
    let ticket = retry(42, || native::block_flush(write));
    check(
        native::block_wait(write, ticket, &mut [], 1_000_000).is_ok(),
        43,
    );
    support::put(PHASE, 3);
    sleep(5);
    sectors.fill(0);
    read(target, SECTOR, &mut sectors[..512], 44);
    check(sectors[..512] == mark, 46);
    support::put(PHASE, 5);
    if capacity != AT_ONCE {
        sleep(5);
    }
    native::exit(0)
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    native::exit(99)
}
