//! H06-T3: read-only native hardware inventory (protocol HW-INV v2).
//!
//! Reports CPUID, the loader's `SecureBoot` observation, the ACPI DMAR
//! discovery result, what the firmware says about the TPM, and the identity dwords of every segment-0 PCI function
//! as `HWINV:` markers. Nothing is written to any device, except pixels to the
//! picture that the firmware already shows (`crate::screen`). Of the Intel IOMMUs it reads
//! four registers that say what they can do. Of the ports on bus 0 it also reads the extended
//! configuration space, through the memory that the MCFG table names. Of a USB controller it
//! reads who owns it, from a few of its registers. No other BAR beside the picture
//! is mapped, no command register or bus master is enabled and no driver starts. The profile
//! ends in a CLI/HLT loop instead of QEMU's isa-debug-exit port, which is
//! undefined on physical PCs. A DMAR table is never evidence of containment.
use super::{
    paging::{Paging, IOMMU_BYTES, IOMMU_MMIO, NVME_MMIO, XHCI_BYTES, XHCI_MMIO},
    FRAME_COUNT,
};
use crate::serial::{self, Line};
use boot_protocol::{
    acpi::{Availability, Discovery, PhysicalRead, TpmTable, MAX_DMAR_UNITS},
    dmar::{Abilities, Refusal, Unfit},
    firmware::{self, SecureBoot, FACTS_OFFSET, FACTS_SIZE},
    registers, BootInfo, MemoryMap,
};
use core::{arch::asm, ptr};
use kernel_core::{Frames, PAGE};
use nieuw_os_xhci::{controller::ownership, is_controller};
use pci_core::{
    acs::{settings, AcsError, ExtendedConfig},
    inventory,
    route::{awake, capability},
    windows::pages_free,
    ConfigError, InventoryFunction, Mechanism1, PciAddress, PciConfigAccess,
};

// Every profile that runs a process, so every product kernel, has milestone-m3.
#[cfg(feature = "milestone-m3")]
compile_error!("native-hw-inventory is a kernel of its own, never part of a product kernel");

/// Upper bound shared with `tools/hw_evidence.py` (inventory.pci <= 1024).
const MAX_FUNCTIONS: u32 = 1024;
/// Functions with more lines than one: those on bus 0, disks and USB controllers.
const MAX_DETAILS: usize = 64;
/// Pages of the window for the disk registers, which this profile never maps.
const PORT_PAGES: u64 = 16;
/// How far the inventory follows the list of capabilities of a USB controller.
const MOST_REGISTERS: u64 = 0x1_0000;

/// The DMAR table as it was read, and its length.
static mut DMAR: ([u8; 4096], usize) = ([0; 4096], 0);

/// Copies the DMAR table while the ACPI tables can be read. A failed read leaves no lines of it.
pub(super) fn keep_dmar(reader: &mut impl PhysicalRead, address: u64) {
    // SAFETY: Called once, by the only processor with interrupts off, and `run` reads it later.
    let (bytes, length) = unsafe { &mut *ptr::addr_of_mut!(DMAR) };
    let mut head = [0; 8];
    if address == 0 || reader.read(address, &mut head).is_err() {
        return;
    }
    let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    if let Some(table) = bytes.get_mut(..size) {
        if reader.read(address, table).is_ok() {
            *length = size;
        }
    }
}

pub(super) fn run(
    info: &BootInfo,
    discovery: &Discovery,
    map: &MemoryMap,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut Paging,
) -> ! {
    serial::write(b"HWINV:BEGIN\n");
    if cfg!(feature = "test-hwinv-fail") {
        halt(b"HWINV:FAIL:FIXTURE\n");
    }
    #[cfg(feature = "test-hwinv-serial-timeout")]
    {
        serial::write(b"HWINV:FIXTURE:SERIAL_TIMEOUT_ARMED\n");
        serial::inject_timeout();
    }
    let Some(vendor) = cpu_vendor() else {
        halt(b"HWINV:FAIL:CPUID\n")
    };
    let mut line = Line::new();
    line.push(b"HWINV:CPUID:VENDOR=")
        .push(&vendor)
        .push(b":HYPERVISOR=")
        .push(if super::arch::hypervisor_bit() {
            b"1\n"
        } else {
            b"0\n"
        });
    serial::write(line.as_bytes());

    match secure_boot(info) {
        Some(SecureBoot::Disabled) => serial::write(b"HWINV:SECUREBOOT=0\n"),
        Some(SecureBoot::Enabled) => serial::write(b"HWINV:SECUREBOOT=1\n"),
        Some(SecureBoot::Absent) => serial::write(b"HWINV:SECUREBOOT=ABSENT\n"),
        Some(SecureBoot::Unreadable) | None => halt(b"HWINV:FAIL:SECUREBOOT\n"),
    }

    let Some((present, units)) = dmar(discovery) else {
        halt(b"HWINV:FAIL:ACPI\n")
    };
    let mut line = Line::new();
    line.push(b"HWINV:ACPI:DMAR=")
        .push(if present { b"PRESENT" } else { b"ABSENT" })
        .push(b":DRHD=");
    line.decimal(u64::from(units));
    serial::write(line.push(b"\n").as_bytes());

    let mut line = Line::new();
    line.push(b"HWINV:ACPI:TPM2=");
    match discovery.tpm {
        TpmTable::Absent => line.push(b"ABSENT"),
        TpmTable::Unclear => line.push(b"UNCLEAR"),
        TpmTable::Found {
            start_method,
            control_area,
        } => {
            line.decimal(u64::from(start_method));
            line.push(b":");
            push_wide(&mut line, control_area);
            &mut line
        }
    }
    .push(b"\n");
    serial::write(line.as_bytes());

    let mut line = Line::new();
    let mut units = [None; MAX_DMAR_UNITS];
    line.push(b"HWINV:ACPI:INTERRUPTS=")
        .push(interrupts(discovery, frames, paging, &mut units))
        .push(b"\n");
    serial::write(line.as_bytes());

    // SAFETY: CPL0 on the single BSP with IF clear; this profile starts no AP,
    // driver or service, so nothing else uses CF8/CFC while the adapter lives.
    let mut access = unsafe { Mechanism1::new() };
    let mut listed = 0u32;
    let mut details = [None; MAX_DETAILS];
    let mut kept = 0;
    let result = inventory(&mut access, |function| {
        listed += 1;
        if listed <= MAX_FUNCTIONS {
            report(&function);
        }
        if function.address.bus == 0 || function.class == 1 || is_controller(&function) {
            if let Some(place) = details.get_mut(kept) {
                *place = Some(function);
            }
            kept += 1;
        }
    });
    match result {
        Ok(0) => halt(b"HWINV:FAIL:PCI_EMPTY\n"),
        Ok(count) if count <= MAX_FUNCTIONS => {
            let mut line = Line::new();
            line.push(b"HWINV:PCI:COUNT=");
            line.decimal(u64::from(count));
            serial::write(line.push(b"\n").as_bytes());
        }
        Ok(_) => halt(b"HWINV:FAIL:PCI_LIMIT\n"),
        Err(_) => halt(b"HWINV:FAIL:PCI_CONFIG\n"),
    }
    for (index, (cap, ecap)) in units.iter().flatten().enumerate() {
        for (name, value) in [(b":CAP=" as &[u8], cap), (b":ECAP=", ecap)] {
            let mut line = Line::new();
            line.push(b"HWINV:UNIT:").decimal(index as u64);
            line.push(name);
            push_wide(&mut line, *value);
            serial::write(line.push(b"\n").as_bytes());
        }
    }
    // SAFETY: `keep_dmar` was the only writer and has ended.
    let (bytes, length) = unsafe { &*ptr::addr_of!(DMAR) };
    // Without the common header, which names the maker.
    for (index, part) in bytes[..*length].chunks(12).enumerate().skip(3) {
        let mut line = Line::new();
        line.push(b"HWINV:DMAR:");
        push_hex(&mut line, index as u32 * 12, 3);
        line.push(b":");
        for &byte in part {
            push_hex(&mut line, byte.into(), 2);
        }
        serial::write(line.push(b"\n").as_bytes());
    }
    for function in details.iter().flatten() {
        detail(
            function,
            &details,
            &mut access,
            discovery,
            map,
            frames,
            paging,
        );
    }
    // Last, because these are the only registers of a device that the inventory reads: if the
    // computer stops at one of them, all other lines are there.
    for function in details
        .iter()
        .flatten()
        .filter(|found| is_controller(found))
    {
        let mut line = named(b"LEGACY", function.address);
        match legacy(function, &mut access, discovery, map, frames, paging) {
            Ok(Some([owner, interrupts])) => {
                push_hex(&mut line, owner, 8);
                line.push(b":");
                push_hex(&mut line, interrupts, 8);
            }
            Ok(None) => {
                line.push(b"ABSENT");
            }
            Err(()) => {
                line.push(b"UNCLEAR");
            }
        }
        serial::write(line.push(b"\n").as_bytes());
    }
    if kept > MAX_DETAILS {
        serial::write(b"HWINV:MORE\n");
    }
    serial::write(b"HWINV:PASS\n");
    halt(b"")
}

/// The 12-byte CPUID leaf-0 vendor string; `None` unless printable ASCII.
fn cpu_vendor() -> Option<[u8; 12]> {
    let leaf = core::arch::x86_64::__cpuid(0);
    let mut vendor = [0u8; 12];
    vendor[..4].copy_from_slice(&leaf.ebx.to_le_bytes());
    vendor[4..8].copy_from_slice(&leaf.edx.to_le_bytes());
    vendor[8..].copy_from_slice(&leaf.ecx.to_le_bytes());
    vendor
        .iter()
        .all(|byte| (b' '..=b'~').contains(byte))
        .then_some(vendor)
}

/// Copies and validates the loader's firmware-facts extension.
fn secure_boot(info: &BootInfo) -> Option<SecureBoot> {
    let address = info.bootinfo_start.checked_add(FACTS_OFFSET)?;
    let end = address.checked_add(FACTS_SIZE as u64)?;
    if end > info.bootinfo_start.checked_add(info.bootinfo_len)? {
        return None;
    }
    // SAFETY: BootInfo validation established an aligned, retained, identity-
    // mapped one-page handoff allocation; the 16 bytes lie within it and are
    // copied by value before parsing. A loader without the extension left them zero.
    let bytes = unsafe { ptr::read_unaligned(address as *const [u8; FACTS_SIZE]) };
    firmware::decode(&bytes).ok()
}

/// (DMAR table present, DRHD units) from the completed discovery; `None` when
/// discovery stopped before the DMAR table could be observed.
fn dmar(discovery: &Discovery) -> Option<(bool, u8)> {
    match discovery.availability {
        Availability::MissingDmar => Some((false, 0)),
        Availability::DmarWithoutUnits => Some((true, 0)),
        Availability::DiscoveryComplete if discovery.dmar_count > 0 => {
            Some((true, discovery.dmar_count))
        }
        _ => None,
    }
}

/// Whether the kernel could refuse the interrupts of every device, or the first reason why not
/// (#1857). The product asks the same of the one unit that it uses. Nothing is turned on.
fn interrupts(
    discovery: &Discovery,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut Paging,
    read: &mut [Option<(u64, u64)>; MAX_DMAR_UNITS],
) -> &'static [u8] {
    let units = &discovery.dmar[..usize::from(discovery.dmar_count)];
    if units.is_empty() {
        return b"NO_UNIT";
    }
    if !discovery.dmar_structures.placed {
        return b"UNUSABLE";
    }
    for (index, unit) in units.iter().enumerate() {
        let window = IOMMU_MMIO + index as u64 * PAGE;
        if paging
            .map_native_device(frames, window, unit.register_base)
            .is_err()
        {
            return b"UNUSABLE";
        }
        // SAFETY: `place_units` found nothing else at these registers. The page is mapped
        // UC/NX for the supervisor, the aligned offsets lie in it, and reading them changes
        // nothing in the unit.
        let (version, status, cap, ecap) = unsafe {
            (
                ptr::read_volatile(window as *const u32),
                ptr::read_volatile((window + 0x1c) as *const u32),
                ptr::read_volatile((window + 8) as *const u64),
                ptr::read_volatile((window + 16) as *const u64),
            )
        };
        read[index] = Some((cap, ecap));
        // The product looks no further than this into the registers.
        let bytes = unit.register_bytes.min(IOMMU_BYTES);
        match Abilities::new(version, cap, ecap, status, bytes) {
            Ok(found) if found.remaps_interrupts => {}
            Ok(_) => return b"HARDWARE",
            Err(Unfit::InUse) => return b"IN_USE",
            Err(Unfit::Hardware) => return b"UNUSABLE",
        }
    }
    // As in the product, only a unit that could do it makes the word of the firmware matter.
    if discovery.dmar_structures.interrupts {
        b"CLOSABLE"
    } else {
        b"FIRMWARE"
    }
}

/// `HWINV:PCI:<ssss>:<bb>:<dd>.<f>:<vendor>:<device>:<class>:<subclass>:<prog_if>:<revision>`
fn report(function: &InventoryFunction) {
    let address = function.address;
    let mut line = Line::new();
    line.push(b"HWINV:PCI:");
    push_hex(&mut line, u32::from(address.segment), 4);
    line.push(b":");
    push_hex(&mut line, u32::from(address.bus), 2);
    line.push(b":");
    push_hex(&mut line, u32::from(address.device), 2);
    line.push(b".");
    push_hex(&mut line, u32::from(address.function), 1);
    for (value, digits) in [
        (u32::from(function.vendor), 4),
        (u32::from(function.device), 4),
        (u32::from(function.class), 2),
        (u32::from(function.subclass), 2),
        (u32::from(function.prog_if), 2),
        (u32::from(function.revision), 2),
    ] {
        line.push(b":");
        push_hex(&mut line, value, digits);
    }
    serial::write(line.push(b"\n").as_bytes());
}

/// What the kernel needs to know of a port, a disk or a USB controller, from registers that are
/// only read. A line starts with the place of the function, as in its `HWINV:PCI` line.
fn detail(
    function: &InventoryFunction,
    all: &[Option<InventoryFunction>],
    pci: &mut Mechanism1,
    discovery: &Discovery,
    map: &MemoryMap,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut Paging,
) {
    let at = function.address;
    // Reads of a function that answered before; all ones stands for a failed one.
    let word = |pci: &mut Mechanism1, offset| pci.read_u32(at, offset).unwrap_or(u32::MAX);
    let mut line = named(b"CFG", at);
    push_hex(&mut line, function.header_type.into(), 2);
    line.push(b":");
    push_hex(&mut line, word(pci, 4), 8);
    serial::write(line.push(b"\n").as_bytes());

    if function.header_type == 1 {
        let mut line = named(b"PORT", at);
        push_hex(&mut line, word(pci, 0x18) & 0xff_ffff, 6);
        if let Ok(Some(express)) = capability(pci, at, 0x10) {
            // The kind of port and whether it has a slot; what the slot can do is not asked.
            line.push(b":");
            push_hex(&mut line, word(pci, express) >> 20 & 0x1f, 2);
            line.push(b":");
            // Presence detect, which means something only with a slot.
            let slot = express.checked_add(0x18).map_or(0, |slot| word(pci, slot));
            push_hex(&mut line, slot >> 22 & 1, 1);
            serial::write(line.push(b"\n").as_bytes());
            // What the port does with an error: the bridge, the device and the root port.
            line = named(b"ERRORS", at);
            push_hex(&mut line, word(pci, 0x3c) >> 16, 4);
            for place in [8, 0x1c] {
                line.push(b":");
                let control = express.checked_add(place).map_or(0, |at| word(pci, at));
                push_hex(&mut line, control & 0xffff, 4);
            }
            serial::write(line.push(b"\n").as_bytes());
            line = named(b"ACS", at);
            match port_checks(at, pci, discovery, map, frames, paging) {
                Ok(both) => {
                    push_hex(&mut line, both & 0xffff, 4);
                    line.push(b":");
                    push_hex(&mut line, both >> 16, 4);
                }
                Err(AcsError::Absent) => {
                    line.push(b"ABSENT");
                }
                Err(_) => {
                    line.push(b"UNCLEAR");
                }
            }
        }
        serial::write(line.push(b"\n").as_bytes());
    }

    if function.class != 1 && !is_controller(function) {
        return;
    }
    let mut line = named(b"IOMMU", at);
    line.push(iommu(at, all, pci, discovery)).push(b"\n");
    serial::write(line.as_bytes());
    if function.header_type != 0 {
        return;
    }
    if let Ok(Some(place @ ..=0xf4)) = capability(pci, at, 0x11) {
        let mut line = named(b"MSIX", at);
        push_hex(&mut line, word(pci, place) >> 16, 4);
        for offset in [4, 8] {
            line.push(b":");
            push_hex(&mut line, word(pci, place + offset), 8);
        }
        serial::write(line.push(b"\n").as_bytes());
    }
    // As the firmware left them: only a write would tell how long they are.
    for index in 0..6 {
        let value = word(pci, 0x10 + 4 * index);
        if value != 0 {
            let mut line = named(b"BAR", at);
            push_hex(&mut line, index.into(), 1);
            line.push(b":");
            push_hex(&mut line, value, 8);
            serial::write(line.push(b"\n").as_bytes());
        }
    }
}

/// Whether the firmware uses this USB controller. It reads the start of the registers and the list
/// of capabilities, where a read changes nothing. A controller that does not answer could make the
/// computer report an error, so it must be on bus 0, awake and with its memory decoding on.
fn legacy(
    function: &InventoryFunction,
    pci: &mut Mechanism1,
    discovery: &Discovery,
    map: &MemoryMap,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut Paging,
) -> Result<Option<[u32; 2]>, ()> {
    let mut word = |offset| pci.read_u32(function.address, offset).map_err(|_| ());
    let (command, low) = (word(4)?, word(0x10)?);
    let high = match low & 7 {
        0 => 0,
        4 => word(0x14)?,
        _ => return Err(()),
    };
    let base = u64::from(high) << 32 | u64::from(low & !15);
    if function.address.bus != 0
        || command & 2 == 0
        || base == 0
        || awake(pci, function.address) != Ok(true)
    {
        return Err(());
    }
    // The size stays unknown, but registers start at a multiple of it, and an ordinary
    // controller has no more than 64 KiB.
    let most = MOST_REGISTERS.min(1 << base.trailing_zeros());
    let mut mapped = None;
    ownership(|offset| {
        let page = base.checked_add(offset)? & !(PAGE - 1);
        if offset >= most || !offset.is_multiple_of(4) {
            return None;
        }
        let window = match mapped {
            Some((known, window)) if known == page => window,
            _ => {
                if !registers::free(map, page, PAGE) || discovery.names(page, PAGE) {
                    return None;
                }
                // A window in use is refused, so each page gets the first free one.
                let window = (XHCI_MMIO..XHCI_MMIO + XHCI_BYTES)
                    .step_by(PAGE as usize)
                    .find(|&at| paging.map_native_device(frames, at, page).is_ok())?;
                mapped = Some((page, window));
                window
            }
        };
        // SAFETY: The page is mapped UC/NX for the supervisor and lies outside memory, and the
        // aligned register lies in it.
        Some(unsafe { ((window + offset % PAGE) as *const u32).read_volatile() })
    })
    .map_err(|_| ())
}

/// `HWINV:<name>:<bb>:<dd>.<f>:`
fn named(name: &[u8], at: PciAddress) -> Line {
    let mut line = Line::new();
    line.push(b"HWINV:").push(name).push(b":");
    push_hex(&mut line, at.bus.into(), 2);
    line.push(b":");
    push_hex(&mut line, at.device.into(), 2);
    line.push(b".");
    push_hex(&mut line, at.function.into(), 1);
    line.push(b":");
    line
}

/// The answer that a driver of this function would get about its IOMMU.
fn iommu(
    at: PciAddress,
    all: &[Option<InventoryFunction>],
    pci: &mut Mechanism1,
    discovery: &Discovery,
) -> &'static [u8] {
    let found = if at.bus == 0 {
        discovery.intel_unit(at.device, at.function, None)
    } else {
        let above = all.iter().flatten().find(|port| {
            let buses = pci.read_u32(port.address, 0x18).unwrap_or(0);
            port.address.bus == 0
                && port.header_type == 1
                && ((buses >> 8) as u8..=(buses >> 16) as u8).contains(&at.bus)
        });
        match above {
            Some(port) => {
                discovery.intel_unit_behind([port.address.device, port.address.function], None)
            }
            None => return b"NO_PORT",
        }
    };
    match found {
        Ok(_) => b"OK",
        Err(Refusal::Table) => b"TABLE",
        Err(Refusal::Width) => b"WIDTH",
        Err(Refusal::Structure) => b"STRUCTURE",
        Err(Refusal::Unit) => b"UNIT",
        Err(Refusal::Registers) => b"REGISTERS",
        Err(Refusal::Special) => b"SPECIAL",
        Err(Refusal::Reserved) => b"RESERVED",
    }
}

/// Which checks a port offers and which are on.
fn port_checks(
    port: PciAddress,
    pci: &mut Mechanism1,
    discovery: &Discovery,
    map: &MemoryMap,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut Paging,
) -> Result<u32, AcsError> {
    let place = [port.bus, port.device, port.function];
    let page = discovery.configuration_page(map, place);
    // As for the product: the table is of the firmware, and a device could have its registers there.
    if page.is_none() || !pages_free(pci, [page]) {
        return Err(AcsError::Mismatch);
    }
    let window = (NVME_MMIO..)
        .step_by(PAGE as usize)
        .take(PORT_PAGES as usize);
    let mapped = page.and_then(|page| {
        // A window in use is refused, so each port gets the first free one.
        { window }.find(|&at| paging.map_native_device(frames, at, page).is_ok())
    });
    let window = mapped.ok_or(AcsError::Mismatch)?;
    settings(&mut ReadOnly { pci, port, window }, port)
}

/// The configuration space of one port in both ways. It refuses every write.
struct ReadOnly<'a> {
    pci: &'a mut Mechanism1,
    port: PciAddress,
    window: u64,
}

impl PciConfigAccess for ReadOnly<'_> {
    fn read_u32(&mut self, address: PciAddress, offset: u8) -> Result<u32, ConfigError> {
        self.pci.read_u32(address, offset)
    }
    fn write_u32(&mut self, _: PciAddress, _: u8, _: u32) -> Result<(), ConfigError> {
        Err(ConfigError::WrongFunction)
    }
    fn write_u16(&mut self, _: PciAddress, _: u8, _: u16) -> Result<(), ConfigError> {
        Err(ConfigError::WrongFunction)
    }
}

impl ExtendedConfig for ReadOnly<'_> {
    fn read_extended(&mut self, address: PciAddress, offset: u16) -> Result<u32, ConfigError> {
        if address != self.port {
            return Err(ConfigError::WrongFunction);
        }
        if !offset.is_multiple_of(4) || u64::from(offset) >= PAGE {
            return Err(ConfigError::InvalidOffset);
        }
        let value: u32;
        // SAFETY: `port_checks` mapped the page of this port here, supervisor, uncached and never
        // executable, and the aligned register lies in it. Some processors reach this space only
        // through EAX, so the instruction is fixed.
        unsafe {
            asm!("mov eax, dword ptr [{at}]", at = in(reg) self.window + u64::from(offset),
                out("eax") value, options(nostack, preserves_flags, readonly));
        }
        Ok(value)
    }
    fn write_extended(&mut self, _: PciAddress, _: u16, _: u16) -> Result<(), ConfigError> {
        Err(ConfigError::WrongFunction)
    }
}

fn push_wide(line: &mut Line, value: u64) {
    push_hex(line, (value >> 32) as u32, 8);
    push_hex(line, value as u32, 8);
}

fn push_hex(line: &mut Line, value: u32, digits: u32) {
    for index in (0..digits).rev() {
        let digit = ((value >> (index * 4)) & 15) as u8;
        line.push(&[if digit < 10 {
            b'0' + digit
        } else {
            b'a' + digit - 10
        }]);
    }
}

/// Writes `marker` and stops this CPU without touching port 0xF4.
fn halt(marker: &[u8]) -> ! {
    serial::write(marker);
    crate::screen::finish(marker.is_empty());
    loop {
        // SAFETY: Terminal CPL0 path of a read-only profile; IF stays clear.
        unsafe {
            asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}
