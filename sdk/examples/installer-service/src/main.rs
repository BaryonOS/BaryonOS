#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! The installer process (issue #1623): the disks, the screen and the report behind
//! `Installer`. Every handle comes from the start page; the write right appears there
//! only after init named the disk that the person agreed to.
#[path = "../../system/src/support.rs"]
mod support;
use baryon_os_installer_service::{Host, Installer, Target, TAG};
use install_plan::{
    wire::{self, Message},
    DiskIdentity, Ids, Medium, Part, ReadOnlyTarget, WritableTarget, SECTOR,
};
use nieuw_os_sdk_runtime::{
    block::DRIVE_SIZE, entropy::EntropySource, native, BlockDevice, Error, Handle, Outgoing,
    ReceiveEndpoint, SendEndpoint, WaitCondition,
};

const MEDIUM: u64 = 40;
const TARGET: u64 = 48;
const RECEIVE: u64 = 56;
const ENTROPY: u64 = 64;
const SEND: u64 = 72;
const SCREEN: u64 = 80;
const FIRMWARE_AT: u64 = 96;
const STORE_AT: u64 = 104;
/// Zero until the kernel gives the right. That is the order to begin.
const WRITE: u64 = 112;
const LENGTH: u64 = 128;
const IDENTITY: u64 = 136;
const PHASE: u64 = 200;
const DONE: u64 = 208;
const TOTAL: u64 = 216;
const WHY: u64 = 224;
const LEFT: u64 = 232;
/// Why the loader gave no token: 0 when it gave one. Any other number is a refusal.
const REASON: u64 = 248;
const TOKEN: u64 = 256;
/// In ticks of 10 ms: how often the write right is looked for.
const PASS: u64 = 10;
/// How long another request on the same disk may hold it, for example that of init.
const BUSY: u64 = 1000;

fn handle(at: u64) -> Option<Handle> {
    Handle::from_raw(support::word(at)).ok()
}
fn now() -> u64 {
    native::monotonic_ticks().unwrap_or_else(|_| native::exit(2))
}

/// One request, from the ticket to its answer. The kernel ends a request that the disk
/// does not answer, so the wait has no limit of its own.
fn request(
    disk: BlockDevice,
    out: &mut [u8],
    mut ask: impl FnMut() -> Result<u64, Error>,
) -> Option<()> {
    let start = now();
    loop {
        match ask() {
            Ok(ticket) => return native::block_wait(disk, ticket, out, usize::MAX).ok(),
            Err(e) if e.is_again() && now() - start < BUSY => {
                native::ipc_wait(&[], now() + 1).ok()?
            }
            Err(_) => return None,
        };
    }
}
fn read(disk: BlockDevice, first: u64, out: &mut [u8]) -> Option<usize> {
    let length = out.len() as u64;
    request(disk, out, || native::block_read(disk, first, 0, length))?;
    Some(out.len())
}

/// What a disk says about itself.
struct Drive {
    sectors: u64,
    identity: Option<DiskIdentity>,
    name: wire::Name,
}
fn describe(disk: BlockDevice) -> Option<Drive> {
    let mut out = [0; DRIVE_SIZE];
    let start = now();
    let mut ticket = None;
    loop {
        let answer = match ticket {
            None => native::block_describe(disk, &mut out).map(|new| ticket = Some(new)),
            Some(ticket) => match native::block_described(disk, ticket, &mut out) {
                Ok(()) => break,
                Err(e) => Err(e),
            },
        };
        match answer {
            Ok(()) => {}
            // An accepted request always gets its answer.
            Err(e) if e.is_again() && (ticket.is_some() || now() - start < BUSY) => {
                native::ipc_wait(&[], now() + 1).ok()?;
            }
            Err(_) => return None,
        }
    }
    let flags = u32::from_le_bytes(out[8..12].try_into().ok()?);
    let length = u32::from_le_bytes(out[12..16].try_into().ok()?) as usize;
    let name = out[80..104].split(|byte| *byte == 0).next()?;
    Some(Drive {
        sectors: u64::from_le_bytes(out[..8].try_into().ok()?),
        // Everything here counts sectors of 512 bytes. Without an identity the disk is
        // shown, but nobody can choose it.
        identity: (flags & 3 == 3)
            .then(|| DiskIdentity::new(out[16..80].get(..length)?))
            .flatten(),
        name: core::str::from_utf8(name)
            .ok()
            .and_then(|name| wire::Name::new(name.trim()))
            .or_else(|| wire::Name::new("Disk"))?,
    })
}

#[derive(Clone)]
struct Disk(BlockDevice);
impl ReadOnlyTarget for Disk {
    fn binding(&self) -> Option<(DiskIdentity, u64)> {
        let drive = describe(self.0)?;
        Some((drive.identity?, drive.sectors))
    }
    fn read(&mut self, first: u64, out: &mut [u8]) -> Option<usize> {
        read(self.0, first, out)
    }
}
impl WritableTarget for Disk {
    /// The kernel ends the right when the disk is replaced.
    fn write(&mut self, first: u64, bytes: &[u8]) -> Option<()> {
        debug_assert!(bytes.len().is_multiple_of(SECTOR));
        let disk = BlockDevice::from_handle(handle(WRITE)?);
        request(disk, &mut [], || native::block_write(disk, first, bytes))
    }
    fn flush(&mut self) -> Option<()> {
        let disk = BlockDevice::from_handle(handle(WRITE)?);
        request(disk, &mut [], || native::block_flush(disk))
    }
}
impl Target for Disk {
    fn name(&self) -> Option<(wire::Name, u64)> {
        describe(self.0).map(|drive| (drive.name, drive.sectors))
    }
}

struct Stick(BlockDevice);
impl Medium for Stick {
    fn read(&mut self, part: Part, first: u64, out: &mut [u8]) -> Option<usize> {
        let start = support::word(match part {
            Part::Firmware => FIRMWARE_AT,
            Part::Store => STORE_AT,
        });
        read(self.0, start.checked_add(first)?, out)
    }
}

/// The page is read for every message: a new screen gets a new link.
struct Page;
impl Host for Page {
    fn ticks(&self) -> u64 {
        now()
    }
    fn receive(&mut self) -> Option<Message> {
        loop {
            let from = ReceiveEndpoint::from_handle(handle(RECEIVE)?);
            let message = native::receive(from).ok()?;
            let _ = native::close_received_caps(&message);
            if message.sender() == support::word(SCREEN) && message.tag() == TAG {
                if let Some(message) = Message::decode(message.payload()) {
                    return Some(message);
                }
            }
        }
    }
    fn send(&mut self, message: &Message) -> bool {
        let Some(to) = handle(SEND).map(SendEndpoint::from_handle) else {
            return false;
        };
        Outgoing::new(TAG, &message.encode()).is_ok_and(|out| native::send(to, &out).is_ok())
    }
    /// The numbers are those of the message. The kernel shows only the phase and the reason.
    fn report(&mut self, state: &Message) {
        let bytes = state.encode();
        let phase = match state {
            Message::Working(progress) => {
                support::put(DONE, progress.done);
                support::put(TOTAL, progress.total);
                bytes[1]
            }
            Message::Complete => 5,
            Message::Stopped(_) => {
                support::put(WHY, bytes[1].into());
                support::put(LEFT, bytes[2].into());
                6
            }
            _ => return,
        };
        support::put(PHASE, phase.into());
    }
}

/// The disk that the kernel gave the right for.
fn confirmed() -> Option<DiskIdentity> {
    let mut bytes = [0; 64];
    for (i, part) in bytes.chunks_exact_mut(8).enumerate() {
        part.copy_from_slice(&support::word(IDENTITY + i as u64 * 8).to_le_bytes());
    }
    DiskIdentity::new(bytes.get(..support::word(LENGTH) as usize)?)
}

/// Goes only to the installed disk: never into a message or a log.
fn token() -> [u8; 32] {
    let mut token = [0; 32];
    for (i, part) in token.chunks_exact_mut(8).enumerate() {
        part.copy_from_slice(&support::word(TOKEN + i as u64 * 8).to_le_bytes());
    }
    token
}

/// Everything that holds the token is in this frame, or in one below it.
#[inline(never)]
fn work(installer: &mut Installer<Disk, Stick>, random: [u8; 64]) {
    let ids = Ids::from_random(random, token()).unwrap_or_else(|| native::exit(4));
    // Without a readable identity the right fits no disk and nothing is written.
    let disk = confirmed().unwrap_or_else(|| native::exit(7));
    installer.install(&disk, ids, &mut Page);
}
/// After the work the token is only on the disk. This clears the start page and the
/// stack that the frames of [`work`] used, with the buffers of the writer.
#[inline(never)]
fn forget_token() {
    for at in (TOKEN..TOKEN + 32).step_by(8) {
        support::put(at, 0);
    }
    // Half of the stack; the writer uses a few buffers of 4 KiB.
    core::hint::black_box(&mut [0u8; 32 * 1024]);
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    run()
}
#[inline(never)]
fn run() -> ! {
    if native::check_abi().is_err() {
        native::exit(1);
    }
    // Without a token no installed disk could start, so no disk is shown.
    let reason = support::word(REASON);
    let no_token = (reason != 0).then(|| u8::try_from(reason).unwrap_or(u8::MAX));
    let mut random = [0; 64];
    if no_token.is_none() {
        let entropy =
            EntropySource::from_handle(handle(ENTROPY).unwrap_or_else(|| native::exit(3)));
        native::entropy_request(entropy, random.len())
            .and_then(|ticket| native::entropy_wait(entropy, ticket, &mut random, usize::MAX))
            .unwrap_or_else(|_| native::exit(4));
    }
    let medium = BlockDevice::from_handle(handle(MEDIUM).unwrap_or_else(|| native::exit(5)));
    let drive = describe(medium).unwrap_or_else(|| native::exit(6));
    let target = handle(TARGET).map(|disk| Disk(BlockDevice::from_handle(disk)));
    let mut installer = Installer::new(target, Stick(medium), drive.name, drive.sectors, no_token);
    let mut given = false;
    loop {
        // Before the messages: from the right on, a screen that looks hears of the work.
        if !given && support::word(WRITE) != 0 {
            given = true;
            work(&mut installer, random);
            forget_token();
        }
        installer.poll(&mut Page);
        let messages = handle(RECEIVE).map(ReceiveEndpoint::from_handle);
        let messages = messages.map(WaitCondition::receive);
        if native::ipc_wait(messages.as_slice(), now() + PASS).is_err() {
            // The link of a screen that ended. The kernel sets the next one.
            let _ = native::ipc_wait(&[], now() + PASS);
        }
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    native::exit(99)
}
