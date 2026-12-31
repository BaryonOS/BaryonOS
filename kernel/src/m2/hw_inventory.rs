//! H06-T3: read-only native hardware inventory (protocol HW-INV v2).
//!
//! Reports CPUID, the loader's `SecureBoot` observation, the ACPI DMAR
//! discovery result, what the firmware says about the TPM, and the identity dwords of every segment-0 PCI function
//! as `HWINV:` markers. Nothing is written to any device, except pixels to the
//! picture that the firmware already shows (`crate::screen`). Of the Intel IOMMUs it reads
//! four registers that say what they can do. No BAR beside the picture is mapped, no command register or bus master is enabled and no driver starts. The profile
//! ends in a CLI/HLT loop instead of QEMU's isa-debug-exit port, which is
//! undefined on physical PCs. A DMAR table is never evidence of containment.
use super::{
    paging::{Paging, IOMMU_BYTES, IOMMU_MMIO},
    FRAME_COUNT,
};
use crate::serial::{self, Line};
use boot_protocol::{
    acpi::{Availability, Discovery, TpmTable},
    dmar::{Abilities, Unfit},
    firmware::{self, SecureBoot, FACTS_OFFSET, FACTS_SIZE},
    BootInfo,
};
use core::{arch::asm, ptr};
use kernel_core::{Frames, PAGE};
use pci_core::{inventory, InventoryFunction, Mechanism1};

// Every profile that runs a process, so every product kernel, has milestone-m3.
#[cfg(feature = "milestone-m3")]
compile_error!("native-hw-inventory is a kernel of its own, never part of a product kernel");

/// Upper bound shared with `tools/hw_evidence.py` (inventory.pci <= 1024).
const MAX_FUNCTIONS: u32 = 1024;

pub(super) fn run(
    info: &BootInfo,
    discovery: &Discovery,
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
            push_hex(&mut line, (control_area >> 32) as u32, 8);
            push_hex(&mut line, control_area as u32, 8);
            &mut line
        }
    }
    .push(b"\n");
    serial::write(line.as_bytes());

    let mut line = Line::new();
    line.push(b"HWINV:ACPI:INTERRUPTS=")
        .push(interrupts(discovery, frames, paging))
        .push(b"\n");
    serial::write(line.as_bytes());

    // SAFETY: CPL0 on the single BSP with IF clear; this profile starts no AP,
    // driver or service, so nothing else uses CF8/CFC while the adapter lives.
    let mut access = unsafe { Mechanism1::new() };
    let mut listed = 0u32;
    let result = inventory(&mut access, |function| {
        listed += 1;
        if listed <= MAX_FUNCTIONS {
            report(&function);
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
