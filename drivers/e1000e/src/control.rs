//! Reset, settings and link.
use crate::{Error, Pool, RECEIVE_ENTRIES, TRANSMIT_ENTRIES, TRANSMIT_RING};
use core::ops::Range;

/// The only pages of the register region that are used. The kernel maps no other page of it, and
/// never the flash or I/O regions. Page 0x1000, left out here, can write the permanent memory
/// without any check (EEWR).
pub const REGISTER_PAGES: [u32; 4] = [0x0000, 0x2000, 0x3000, 0x5000];

/// Registers, ring page and transmit page of one card. Every value read is untrusted.
pub trait Hardware {
    /// One 32-bit read at an offset inside [`REGISTER_PAGES`], a multiple of 4.
    fn read(&self, offset: u32) -> u32;
    /// One 32-bit write at an offset inside [`REGISTER_PAGES`], a multiple of 4.
    fn write(&mut self, offset: u32, value: u32);
    /// One 32-bit read of the ring page, in a single access, at a multiple of 4.
    fn load(&self, offset: usize) -> u32;
    /// One 32-bit write of the ring page, at a multiple of 4.
    fn store(&mut self, offset: usize, value: u32);
    /// Writes zero to bytes of the transmit page.
    fn clear(&mut self, bytes: Range<usize>);
    /// Orders all earlier memory and register accesses before all later ones.
    fn barrier(&self);
    /// Waits at least 10 microseconds without any access to the card. It needs 1 after the reset
    /// bit arrives, and the write is still under way when the processor goes on.
    fn pause(&self);
}

// Device control
const CTRL: u32 = 0x0000;
const MASTER_DISABLE: u32 = 1 << 2;
const RESET: u32 = 1 << 26;
/// Full duplex as the start value, link up allowed, and the two reserved bits that must be one.
/// Speed and duplex come from the link itself (4.6.3.2); pause frames and VLAN tags are off.
const CTRL_RUN: u32 = 1 | 1 << 3 | 1 << 6 | 1 << 20;
// Device status
const STATUS: u32 = 0x0008;
const MASTER_ENABLED: u32 = 1 << 19;
/// Permanent memory. Only read, for the one bit that says that the card has loaded its
/// start values, or has none to load.
const EEC: u32 = 0x0010;
const LOADED: u32 = 1 << 9;
/// Flow control addresses, type and timer: zero while pause frames are off (4.6.2).
const FLOW: [u32; 4] = [0x0028, 0x002c, 0x0030, 0x0170];
/// Causes of interrupts. A read clears them, because all of them are masked (ICR, case 1).
const ICR: u32 = 0x00c0;
const LINK_CHANGED: u32 = 1 << 2;
// Interrupt mask clear. All of them stay masked, which erratum 12 asks for before a read of ICR.
const IMC: u32 = 0x00d8;
// Receive control: on, broadcast accepted, pause frames dropped, checksum removed,
// 2,048-byte buffers. Not set: bad frames, every address, long frames, loopback.
const RCTL: u32 = 0x0100;
const RCTL_RUN: u32 = 1 << 1 | 1 << 15 | 1 << 22 | 1 << 26;
// 4.6.6 and its own text, transmit control: on, padding, collision values of full duplex
const TCTL: u32 = 0x0400;
const TCTL_ON: u32 = 1 << 1;
const TCTL_RUN: u32 = TCTL_ON | 1 << 3 | 0x0f << 4 | 0x3f << 12;
// 4.6.6 and the text of TIPG itself advise different gaps. Both are legal; this is the longer one.
const TIPG: u32 = 0x0410;
const TIPG_RUN: u32 = 8 | 2 << 10 | 10 << 20;
// Receive ring
const RDBAL: u32 = 0x2800;
const RDBAH: u32 = 0x2804;
const RDLEN: u32 = 0x2808;
const RDH: u32 = 0x2810;
pub(crate) const RDT: u32 = 0x2818;
const RXDCTL: u32 = 0x2828;
// Transmit ring
const TDBAL: u32 = 0x3800;
const TDBAH: u32 = 0x3804;
const TDLEN: u32 = 0x3808;
const TDH: u32 = 0x3810;
pub(crate) const TDT: u32 = 0x3818;
const TXDCTL: u32 = 0x3828;
/// Write back each descriptor at once: threshold one, counted in descriptors.
const WRITE_BACK: u32 = 1 << 16 | 1 << 24;
// Change 3 of the update: bit 26 must be one
const TARC: u32 = 0x3840;
const TARC_FIX: u32 = 1 << 26;
// Checksum help is on after a reset
const RXCSUM: u32 = 0x5000;
// Zero is the plain receive descriptor
const RFCTL: u32 = 0x5008;
/// Multicast table, 128 words.
const MTA: u32 = 0x5200;
// 16 addresses; the last one is for the management firmware
const RAL: u32 = 0x5400;
const RAH: u32 = 0x5404;
const ADDRESS_VALID: u32 = 1 << 31;
// Wake
const WUC: u32 = 0x5800;
const WUFC: u32 = 0x5808;
/// Bit 22 must be set by software. The lower six let the card pass the caches of the processor by.
const GCR: u32 = 0x5b00;
const NO_SNOOP: u32 = 0x3f;
const GCR_FIX: u32 = 1 << 22;

/// What a card that is gone answers to every read.
const GONE: u32 = u32::MAX;
/// Longest wait for the card to end its memory requests. The data sheet gives no limit. This is a
/// choice: the card repeats a request without an answer after 21 to 42 ms (clarification 1).
const QUIET_MS: u64 = 100;
/// Longest wait for the end of a reset. The data sheet gives no limit.
const RESET_MS: u64 = 1_000;

/// State of the cable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    /// The other side answers.
    pub up: bool,
    /// Both sides can send at the same time.
    pub full_duplex: bool,
    /// Megabits per second. Only meaningful while `up`.
    pub megabits: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Unknown,
    Quieting {
        until: u64,
    },
    Quiet,
    Resetting {
        since: u64,
    },
    Ready,
    Started,
    Running,
    /// Closed until a reset.
    Stopped(Error),
    /// Closed until the computer restarts.
    Quarantined(Error),
}

/// A group address, or none at all, is no address of a card.
pub(crate) fn unicast(address: [u8; 6]) -> bool {
    address[0] & 1 == 0 && address != [0; 6]
}

/// One card. Its frames are in `rings.rs`.
pub struct Card<H> {
    pub(crate) hardware: H,
    pub(crate) pool: Pool,
    pub(crate) state: State,
    /// The link was up at the last look, and it counts as up.
    seen: bool,
    up: bool,
    /// Next receive entry to look at.
    pub(crate) receive: u32,
    /// Bytes of the frame in that entry, until it is released.
    pub(crate) held: Option<usize>,
    /// Transmit entry in use, or the next one.
    pub(crate) transmit: u32,
    /// shortcut: one frame is under way at a time, as the client has one; use the other seven
    /// entries when a measurement asks for it.
    pub(crate) until: Option<u64>,
    pub(crate) dropped: u64,
}
impl<H: Hardware> Card<H> {
    /// A card in an unknown state, perhaps still running for the firmware. Nothing is written.
    pub fn new(hardware: H, pool: Pool) -> Result<Self, Error> {
        Ok(Self {
            hardware,
            pool: pool.checked()?,
            state: State::Unknown,
            seen: false,
            up: false,
            receive: 0,
            held: None,
            transmit: 0,
            until: None,
            dropped: 0,
        })
    }

    /// Starts a reset, from any state but quarantine. Bus mastering stays as it is: the card must
    /// be able to end the requests that it has begun (3.1.3.10). Reception is not turned off,
    /// because that can hang the card (erratum 18).
    pub fn begin_reset(&mut self, now_ms: u64) -> Result<(), Error> {
        match self.state {
            State::Quarantined(error) => return Err(error),
            State::Quieting { .. } | State::Quiet | State::Resetting { .. } => {
                return Err(Error::Pending)
            }
            _ => {}
        }
        let control = self.hardware.read(CTRL);
        if control == GONE {
            return Err(self.quarantine(Error::Offline));
        }
        self.hardware.write(IMC, u32::MAX);
        self.silence();
        self.hardware.write(CTRL, CTRL_RUN | MASTER_DISABLE);
        self.state = State::Quieting {
            until: now_ms.saturating_add(QUIET_MS),
        };
        (self.seen, self.up) = (false, false);
        self.held = None;
        self.until = None;
        Ok(())
    }

    /// True once the card has ended its memory requests. Then, and after any error, the caller
    /// turns bus mastering off and reads that back.
    pub fn quiet(&mut self, now_ms: u64) -> Result<bool, Error> {
        match self.state {
            State::Quiet => Ok(true),
            State::Quarantined(error) => Err(error),
            State::Quieting { until } => {
                let status = self.hardware.read(STATUS);
                if status == GONE {
                    Err(self.quarantine(Error::Offline))
                } else if status & MASTER_ENABLED == 0 {
                    self.state = State::Quiet;
                    Ok(true)
                } else if now_ms >= until {
                    Err(self.quarantine(Error::Timeout))
                } else {
                    Ok(false)
                }
            }
            _ => Err(Error::Invalid),
        }
    }

    /// Resets the quiet card. Bus mastering is off.
    pub fn reset(&mut self, now_ms: u64) -> Result<(), Error> {
        match self.state {
            State::Quiet => {}
            State::Quarantined(error) => return Err(error),
            _ => return Err(Error::Invalid),
        }
        self.hardware.write(CTRL, CTRL_RUN | MASTER_DISABLE | RESET);
        // The card takes no access right after the reset bit (CTRL).
        self.hardware.pause();
        self.state = State::Resetting { since: now_ms };
        Ok(())
    }

    /// True once the reset is over and the card has loaded its start values. Until then no page
    /// of the pool may be used again; after an error never, until the computer restarts.
    pub fn reset_acknowledged(&mut self, now_ms: u64) -> Result<bool, Error> {
        match self.state {
            State::Ready => Ok(true),
            State::Quarantined(error) => Err(error),
            State::Resetting { since } => {
                let control = self.hardware.read(CTRL);
                // All ones has the reset bit too: a card that is gone ends at the limit. Loading
                // later would put the address from the factory over ours (RAH).
                if control & RESET == 0 && self.hardware.read(EEC) & LOADED != 0 {
                    self.hardware.write(IMC, u32::MAX);
                    self.state = State::Ready;
                    Ok(true)
                } else if now_ms.saturating_sub(since) >= RESET_MS {
                    Err(self.quarantine(Error::Timeout))
                } else {
                    Ok(false)
                }
            }
            _ => Err(Error::Invalid),
        }
    }

    /// Sets the card and both rings up after a reset. `address` replaces the address from the
    /// factory, which is never returned or kept. Afterwards the caller turns bus mastering on and
    /// calls [`Self::open`]; without a buffer the card drops what it receives.
    pub fn start(&mut self, address: [u8; 6]) -> Result<(), Error> {
        match self.state {
            State::Ready => {}
            State::Quarantined(error) => return Err(error),
            _ => return Err(Error::Invalid),
        }
        if !unicast(address) {
            return Err(Error::Invalid);
        }
        self.fill_rings();
        let pool = self.pool;
        let [a, b, c, d, e, f] = address;
        let low = u32::from_le_bytes([a, b, c, d]);
        let high = u32::from(u16::from_le_bytes([e, f])) | ADDRESS_VALID;
        let transmit = pool.rings + TRANSMIT_RING as u64;
        let card = &mut self.hardware;

        card.write(CTRL, CTRL_RUN);
        let strap = card.read(GCR);
        card.write(GCR, strap & !NO_SNOOP | GCR_FIX);
        for register in FLOW.into_iter().chain([WUC, WUFC, RXCSUM, RFCTL]) {
            card.write(register, 0);
        }
        for entry in 0..128 {
            card.write(MTA + entry * 4, 0);
        }
        // Entry 15 belongs to the management firmware (RAH).
        for entry in 1..15 {
            card.write(RAH + entry * 8, 0);
        }
        let kept = [
            (RAL, low),
            (RAH, high),
            (RDBAL, pool.rings as u32),
            (RDBAH, (pool.rings >> 32) as u32),
            (RDLEN, RECEIVE_ENTRIES * 16),
            (RDH, 0),
            (RDT, 0),
            (TDBAL, transmit as u32),
            (TDBAH, (transmit >> 32) as u32),
            (TDLEN, TRANSMIT_ENTRIES * 16),
            (TDH, 0),
            (TDT, 0),
        ];
        for (register, value) in kept {
            card.write(register, value);
        }
        // A card that keeps another address or ring would use memory or frames that are not ours.
        if kept.iter().any(|&(at, value)| card.read(at) != value) {
            return Err(self.quarantine(Error::Io));
        }
        card.write(RXDCTL, WRITE_BACK);
        card.write(TXDCTL, WRITE_BACK);
        let arbitration = card.read(TARC);
        card.write(TARC, arbitration | TARC_FIX);
        card.write(TIPG, TIPG_RUN);
        card.write(TCTL, TCTL_RUN);
        card.write(RCTL, RCTL_RUN);
        self.state = State::Started;
        Ok(())
    }

    /// Gives the card its first buffers. Bus mastering is on.
    pub fn open(&mut self) -> Result<(), Error> {
        match self.state {
            State::Started => {}
            State::Quarantined(error) => return Err(error),
            _ => return Err(Error::Invalid),
        }
        self.hardware.barrier();
        // A tail equal to the head means an empty ring, so one entry stays ours.
        self.hardware.write(RDT, RECEIVE_ENTRIES - 1);
        self.state = State::Running;
        Ok(())
    }

    /// The cable. A link that was up and is lost, however short, closes the card until a reset:
    /// the card may still hold a frame and would send it when the cable returns, perhaps to
    /// another network. Between the return and this call it can do so, so call this often. A new
    /// link counts as up at the first call without a change before it. If it changes earlier and a
    /// frame came in, that is a loss too.
    pub fn link(&mut self) -> Result<Link, Error> {
        self.running()?;
        // First the state, then the changes: what happens in between is seen now, what comes
        // later at the next call.
        let status = self.hardware.read(STATUS);
        let causes = self.hardware.read(ICR);
        if status == GONE {
            return Err(self.quarantine(Error::Offline));
        }
        let (up, changed) = (status & 2 != 0, causes & LINK_CHANGED != 0);
        // Before a link counts as up nothing was sent, but a frame can have come over another one.
        let lost = if self.up {
            changed || !up
        } else {
            self.arrived() && (!up || changed && self.seen)
        };
        if lost {
            return Err(self.stop(Error::Offline));
        }
        (self.seen, self.up) = (up, up && !changed);
        Ok(Link {
            up: self.up,
            full_duplex: status & 1 != 0,
            megabits: [10, 100, 1000, 1000][(status >> 6 & 3) as usize],
        })
    }

    pub(crate) fn running(&self) -> Result<(), Error> {
        match self.state {
            State::Running => Ok(()),
            State::Stopped(error) | State::Quarantined(error) => Err(error),
            _ => Err(Error::Invalid),
        }
    }
    /// The transmitter goes off after the frame on the cable, if any; other frames stay in the card
    /// until the reset.
    pub(crate) fn stop(&mut self, error: Error) -> Error {
        self.silence();
        self.state = State::Stopped(error);
        error
    }
    fn silence(&mut self) {
        self.hardware.write(TCTL, TCTL_RUN & !TCTL_ON);
    }
    fn quarantine(&mut self, error: Error) -> Error {
        self.state = State::Quarantined(error);
        error
    }
}
