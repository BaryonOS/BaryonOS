//! The AMD form of the fixture in the parent module: one IOMMU, direct bus-zero
//! requesters, three-level translation and 4-KiB pages.
//!
//! Every entry of the device table is valid from the start. An entry without a grant
//! points to an empty page table and has no read or write right, so nothing depends on
//! what the hardware does with an entry that is not valid. The table covers bus 0. By
//! the specification the IOMMU refuses an ID beyond its size; QEMU 11.2 does not check that.
//!
//! Encodings: AMD I/O Virtualization Technology (IOMMU) Specification, document 48882,
//! revision 3.11 of April 2026, sections 2.2 (tables), 2.4 (commands), 2.5 (events) and
//! 3.4 (registers). Every constant here was compared with that text (issue #886). The
//! code has run only on the device model of QEMU 11.2, not on hardware.

use super::{
    flush_table, paging, ptr, table_write, Error, Fault, Faults, Frames, Granted, Ordering, Owner,
    Registers, DEVICES, FRAME_COUNT, PAGE, TIMER_LIMIT,
};
use boot_protocol::ivrs::Unit;
use core::{ops::Range, sync::atomic::fence};

const DEVICE_TABLE: u64 = 0x00;
const COMMAND_BASE: u64 = 0x08;
const EVENT_BASE: u64 = 0x10;
const CONTROL: u64 = 0x18;
/// A range that devices reach without translation, whatever their entries say.
const EXCLUSION: u64 = 0x20;
const FEATURES: u64 = 0x30;
const COMMAND_HEAD: u64 = 0x2000;
const COMMAND_TAIL: u64 = 0x2008;
const EVENT_HEAD: u64 = 0x2010;
const EVENT_TAIL: u64 = 0x2018;
const STATUS: u64 = 0x2020;

const ENABLE: u64 = 1;
const EVENT_LOG: u64 = 1 << 2;
const COHERENT: u64 = 1 << 10;
const COMMANDS: u64 = 1 << 12;
/// How requests travel, and the time limit of an invalidation. Firmware may set these.
const TRANSPORT: u64 = TUNNEL | 7 << 5 | 1 << 8 | 1 << 9 | COHERENT | 1 << 11;
/// Also translate what arrives through a HyperTransport tunnel.
const TUNNEL: u64 = 1 << 1;
/// Firmware may let only its own source ask for system management mode, and log the rest.
const SMI_FILTER: u64 = 1 << 22;
const SMI_LOG: u64 = 1 << 24;
/// Read-only; the value read means nothing, and 0 is right to write.
const IGNORED: u64 = 0xf << 18;
/// Set at reset. It drops stop markers of page requests, which stay off.
const NO_STOP_MARKERS: u64 = 1 << 41;
const RUN: u64 = ENABLE | EVENT_LOG | COMMANDS;

/// What to write to turn the IOMMU on, or nothing if it already runs in any mode or has a
/// bit that this driver does not know. The filter stays; its log goes off, because the
/// events here are those of the device.
const fn turned_on(found: u64, tunnel: bool) -> Option<u64> {
    if found & !(TRANSPORT | IGNORED | NO_STOP_MARKERS | SMI_FILTER | SMI_LOG) != 0 {
        return None;
    }
    let tunnel = if tunnel { TUNNEL } else { 0 };
    Some(found & !(IGNORED | SMI_LOG) | COHERENT | RUN | tunnel)
}
const _: () = {
    const BASE: u64 = COHERENT | RUN;
    const fn is(found: u64, tunnel: bool, wanted: u64) -> bool {
        matches!(turned_on(found, tunnel), Some(value) if value == wanted)
    }
    assert!(is(0, false, BASE) && is(0, true, BASE | TUNNEL));
    assert!(is(TUNNEL, false, BASE | TUNNEL));
    assert!(is(NO_STOP_MARKERS, false, BASE | NO_STOP_MARKERS));
    assert!(is(SMI_FILTER | SMI_LOG, false, BASE | SMI_FILTER));
    assert!(is(0xf << 18, false, BASE));
    // Every other bit refuses, as the unit itself, its logs, page requests, guests and
    // more than one table do.
    let mut bit = 0;
    while bit < 64 {
        let known = 0x0000_0200_017c_0fe2 & 1u64 << bit != 0;
        assert!(turned_on(1 << bit, false).is_some() == known);
        bit += 1;
    }
};
/// "Invalidate all" is one command.
const INVALIDATE_ALL: u64 = 1 << 6;
/// Event overflow, event log running, commands running.
const OVERFLOW: u64 = 1;
const RUNNING: u64 = 1 << 3 | 1 << 4;

/// 256 entries of 16 bytes: one page. For the command buffer and for the event log.
const LENGTH: u64 = 8 << 56;
const RING: u64 = PAGE;

const VALID: u64 = 1 | 1 << 1; // The entry, and its translation.
const READ: u64 = 1 << 61;
const WRITE: u64 = 1 << 62;
const PRESENT: u64 = 1;
/// Reads and writes of the device see the caches of the processor.
const SNOOP: u64 = 1 << 60;
const fn level(next: u64) -> u64 {
    next << 9
}
/// Interrupts of this device end here. Only one that asks for system management mode (SMI)
/// passes: an entry cannot stop it, only the SMI filter can, if the firmware set that up.
const NO_INTERRUPTS: u64 = 1;
const DENIED_DOMAIN: u64 = 1;
/// Of the first device of ours; the next ones count on.
const FIRST_DOMAIN: u64 = 2;

const FRAMES: usize = 6;

pub(super) struct Iommu {
    pub(super) registers: Registers,
    device_table: u64,
    empty: u64,
    commands: u64,
    events: u64,
    done: u64,
    /// Byte offset of the next command, and the number of the last completion.
    tail: u64,
    sequence: u64,
    /// Byte offset of the next event.
    head: u64,
    /// Number of the next domain.
    domain: u64,
    cache_line: usize,
}

impl Iommu {
    /// Turns translation on with every device refused. The registers are mapped.
    pub(super) fn start(
        registers: Registers,
        unit: &Unit,
        frames: &mut Frames<FRAME_COUNT>,
        cache_line: usize,
    ) -> Result<Self, Error> {
        // An IOMMU without this register gives no sure answer here. If it does not know the
        // command, it stops at it, and the start fails.
        if registers.read64(FEATURES) & INVALIDATE_ALL == 0 {
            return Err(Error::Unsupported);
        }
        // No takeover of an IOMMU that already runs, in any mode, or that lets a range
        // through.
        let control = turned_on(registers.read64(CONTROL), unit.tunnel).ok_or(Error::Busy)?;
        if registers.read64(STATUS) & RUNNING != 0 || registers.read64(EXCLUSION) != 0 {
            return Err(Error::Busy);
        }
        let mut owned = [0; FRAMES];
        frames
            .allocate_many(Owner::Kernel, &mut owned, paging::zero_dynamic)
            .map_err(|_| Error::Frame)?;
        // The device table is the only one that needs two pages next to each other. The
        // frames come in ascending order.
        let pair = owned
            .windows(2)
            .position(|pair| pair[1] == pair[0] + PAGE)
            .ok_or(Error::Frame)?;
        let device_table = owned[pair];
        owned.copy_within(pair + 2.., pair);
        let [empty, commands, events, done, ..] = owned;
        for id in 0..256u16 {
            let [a, b, c] = denied(empty, unit.sends_interrupts(id));
            for (word, value) in [a, b, c].into_iter().enumerate() {
                device_word(device_table, usize::from(id), word, value);
            }
        }
        for table in [
            device_table,
            device_table + PAGE,
            empty,
            commands,
            events,
            done,
        ] {
            flush_table(table, cache_line);
        }

        registers.write64(DEVICE_TABLE, device_table | 1); // Two pages.
        registers.write64(COMMAND_BASE, commands | LENGTH);
        registers.write64(EVENT_BASE, events | LENGTH);
        for register in [COMMAND_HEAD, COMMAND_TAIL, EVENT_HEAD, EVENT_TAIL] {
            registers.write64(register, 0);
        }
        // An overflow of before; writing the bit clears it.
        registers.write64(STATUS, OVERFLOW);
        if registers.read64(DEVICE_TABLE) != device_table | 1
            || registers.read64(COMMAND_BASE) != commands | LENGTH
            || registers.read64(EVENT_BASE) != events | LENGTH
        {
            return Err(Error::Status);
        }
        let mut iommu = Self {
            registers,
            device_table,
            empty,
            commands,
            events,
            done,
            tail: 0,
            sequence: 0,
            head: 0,
            domain: FIRST_DOMAIN,
            cache_line,
        };
        // The commands work only while the IOMMU is on. Until the first completion it may
        // still use what it kept from the firmware; no device of ours can send yet.
        iommu.registers.write64(CONTROL, control);
        if !iommu.enabled() {
            return Err(Error::Status);
        }
        iommu.invalidate(0..128)?;
        iommu.invalidate(128..256)?;
        if iommu.registers.read64(STATUS) & OVERFLOW != 0 || !iommu.enabled() {
            return Err(Error::Status);
        }
        Ok(iommu)
    }

    pub(super) fn enabled(&self) -> bool {
        self.registers.read64(CONTROL) & RUN == RUN
    }

    /// Makes the tables of one more device, while translation is on. It stays refused.
    pub(super) fn attach(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        requester: u16,
        grants: &[Granted],
    ) -> Result<[u64; 2], Error> {
        let mut tables = [0; 3];
        frames
            .allocate_many(Owner::Kernel, &mut tables, paging::zero_dynamic)
            .map_err(|_| Error::Frame)?;
        let [third, second, first] = tables;
        table_write(third, 0, second | PRESENT | level(2) | READ | WRITE);
        table_write(second, 0, first | PRESENT | level(1) | READ | WRITE);
        for grant in grants {
            let read = if grant.rights & 1 != 0 { READ } else { 0 };
            let write = if grant.rights & 2 != 0 { WRITE } else { 0 };
            for (at, page) in grant.entries() {
                table_write(first, at, page | PRESENT | SNOOP | read | write);
            }
        }
        for table in tables {
            flush_table(table, self.cache_line);
        }
        let entry = [third | VALID | level(3) | READ | WRITE, self.domain];
        self.domain += 1;
        self.change(requester, None)?;
        Ok(entry)
    }

    /// Whether the entry of this device leads to its pages.
    #[cfg(feature = "native-nvme-probe")]
    pub(super) fn open(&self, requester: u16) -> bool {
        let at = usize::from(requester) * 4;
        let table = self.device_table + (at / 512) as u64 * PAGE;
        super::table_read(table, at % 512) != denied(self.empty, false)[0]
    }

    /// Gives every event to its device, and makes room for the next ones.
    pub(super) fn collect(&mut self, faults: &mut Faults<Error, DEVICES>) {
        // The log stands still after this, so it stays unclear for good.
        if self.registers.read64(STATUS) & OVERFLOW != 0 {
            faults.unclear(Error::FaultOverflow);
        }
        let tail = self.registers.read64(EVENT_TAIL) % RING;
        while self.head != tail {
            // The tail can be visible before the event is. One that never comes is unclear.
            let mut event = [0; 2];
            for _ in 0..TIMER_LIMIT {
                fence(Ordering::Acquire);
                event = words(self.events, self.head);
                if event[0] >> 60 != 0 {
                    break;
                }
                core::hint::spin_loop();
            }
            let [event, address] = event;
            match event >> 60 {
                // A page fault: no page there, or not this right.
                2 => faults.record(Fault {
                    requester: event as u16,
                    address: address & !(PAGE - 1),
                    denied: true,
                    // The direction (bit 53) counts only for a page that is there (52), and
                    // not for an interrupt (51) or a translation request (56).
                    write: (event & (1 << 51 | 1 << 52 | 1 << 56) == 1 << 52)
                        .then_some(event & 1 << 53 != 0),
                }),
                _ => faults.unclear(Error::Status),
            }
            // So that this place does not look filled the next time around.
            table_write(self.events, self.head as usize / 8, 0);
            fence(Ordering::SeqCst);
            self.head = (self.head + 16) % RING;
            self.registers.write64(EVENT_HEAD, self.head);
        }
    }

    pub(super) fn change(&mut self, requester: u16, entry: Option<[u64; 2]>) -> Result<(), Error> {
        let [root, domain, _] = denied(self.empty, false);
        device_word(self.device_table, requester.into(), 0, root);
        device_word(self.device_table, requester.into(), 1, domain);
        // The number first, so that the pages never go with that of the refused devices.
        if let Some([root, domain]) = entry {
            device_word(self.device_table, requester.into(), 1, domain);
            device_word(self.device_table, requester.into(), 0, root);
        }
        flush_table(self.device_table, self.cache_line);
        flush_table(self.device_table + PAGE, self.cache_line);
        self.invalidate(requester..requester + 1)?;
        if self.enabled() {
            Ok(())
        } else {
            Err(Error::Status)
        }
    }

    /// Forget every kept entry and translation, and wait until that is done. The entries
    /// also have their own command: QEMU 11.2 looks at a new entry only then, and lets
    /// the device through until it does.
    fn invalidate(&mut self, entries: Range<u16>) -> Result<(), Error> {
        for id in entries {
            self.command([2 << 60 | u64::from(id), 0]);
        }
        self.sequence += 1;
        self.command([8 << 60, 0]);
        // Store the number at `done`, after everything before it.
        self.command([1 << 60 | self.done | 1, self.sequence]);
        self.registers.write64(COMMAND_TAIL, self.tail);
        for _ in 0..self.registers.limit {
            if words(self.done, 0)[0] == self.sequence {
                fence(Ordering::Acquire);
                return Ok(());
            }
            core::hint::spin_loop();
        }
        Err(Error::Timeout)
    }

    /// The caller waits for the end of every batch of at most 130, so the ring of 256
    /// never fills up.
    fn command(&mut self, words: [u64; 2]) {
        for (word, value) in words.into_iter().enumerate() {
            table_write(self.commands, self.tail as usize / 8 + word, value);
        }
        flush_table(self.commands, self.cache_line);
        self.tail = (self.tail + 16) % RING;
    }
}

/// The first three words of an entry that refuses all memory. An interrupt controller has
/// no other way to the processor, so its interrupts still pass.
const fn denied(empty: u64, sends_interrupts: bool) -> [u64; 3] {
    let interrupts = if sends_interrupts { 0 } else { NO_INTERRUPTS };
    [empty | VALID | level(1), DENIED_DOMAIN, interrupts]
}

/// One word of the entry of a device: 32 bytes each, over two pages.
fn device_word(table: u64, id: usize, word: usize, value: u64) {
    assert!(id < 256 && word < 4);
    let at = id * 4 + word;
    table_write(table + (at / 512) as u64 * PAGE, at % 512, value);
}

/// Two words from byte `at` of a page that the IOMMU writes.
fn words(page: u64, at: u64) -> [u64; 2] {
    assert!(at.is_multiple_of(16) && at < PAGE);
    paging::physical_read(page, |base| {
        let base = base.cast::<u64>().wrapping_add(at as usize / 8);
        // SAFETY: The page is owned by this module for good and stays mapped during the
        // callback. Both reads are aligned and inside it; volatile, because the IOMMU
        // writes it, and without a reference.
        unsafe { [ptr::read_volatile(base), ptr::read_volatile(base.add(1))] }
    })
}
