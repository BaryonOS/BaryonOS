//! The one computer that a build setting names, by the places and the vendor and device numbers of
//! the port above the NVMe disk, of the disk and of the USB controller:
//! `ff:vvvvdddd/ff:vvvvdddd/ff:vvvvdddd` in hexadecimal, where `ff` is device * 8 + function. A disk
//! on bus 0 has `--:--------` for its port. The trial installation adds `/` and the number of
//! 512-byte sectors of the disk in 16 digits.
//!
//! This is a guard against a mistake and no protection: another computer of the same model passes.
//! No value is ever printed; each difference has a code of its own without one.
use super::{iommu, nvme, xhci};
use boot_protocol::acpi::Discovery;
use core::ptr;
use pci_core::{
    inventory,
    route::Route,
    storage::{only_nvme, NVME},
    PciAddress, PciConfigAccess,
};

const NONE: u32 = u32::MAX;
/// Port, disk and USB controller: the place, and the first word of its configuration space.
type Target = [[u32; 2]; 3];

const fn parse(text: &[u8]) -> Target {
    assert!(
        text.len()
            == if cfg!(feature = "trial-computer") {
                52
            } else {
                35
            },
        "the setting of the computer"
    );
    let mut target = [[NONE; 2]; 3];
    let mut part = 0;
    while part < 3 {
        let start = part * 12;
        assert!(text[start + 2] == b':' && (part == 2 || text[start + 11] == b'/'));
        if part != 0 || text[start] != b'-' {
            let place = number(text, start, 2);
            let device = number(text, start + 7, 4) << 16;
            target[part] = [place, device | number(text, start + 3, 4)];
        }
        part += 1;
    }
    target
}
const fn number(text: &[u8], start: usize, digits: usize) -> u32 {
    let (mut value, mut at) = (0, start);
    while at < start + digits {
        value = value << 4
            | match text[at] {
                digit @ b'0'..=b'9' => digit - b'0',
                digit @ b'a'..=b'f' => digit - b'a' + 10,
                _ => panic!("the setting of the computer"),
            } as u32;
        at += 1;
    }
    value
}
/// Read as volatile, so that two builds differ in these bytes only and not in their code.
static TARGET: Target = parse(SETTING);
#[cfg(not(feature = "trial-computer"))]
const SETTING: &[u8] = env!("BARYON_LOOK_TARGET").as_bytes();
#[cfg(feature = "trial-computer")]
const SETTING: &[u8] = include_bytes!(env!("BARYON_TRIAL_COMPUTER"));

/// The number of sectors that follows the three devices.
#[cfg(feature = "trial-computer")]
static SECTORS: [u32; 2] = {
    let text = SETTING;
    assert!(
        text.len() == 52 && text[35] == b'/',
        "BARYON_TRIAL_COMPUTER"
    );
    [number(text, 36, 8), number(text, 44, 8)]
};
/// The name of the endorsement key of its TPM, as the loader has it.
#[cfg(all(feature = "trial-computer", feature = "native-auth-tpm"))]
static NAME: [u8; 50] = *include_bytes!(env!("BARYON_TRIAL_EK_NAME"));

/// What step 1 found, before anything changed.
pub struct Found {
    pub place: iommu::Place,
    pub route: Route,
    pub usb: [u8; 2],
    /// The firmware reserved memory for the USB controller, beside the disk.
    pub needed: bool,
}

/// Whether this is the computer of the setting and the look can go on to its end. Only reads.
#[inline(never)]
pub fn find(discovery: &Discovery, last_bus: u8) -> Result<Found, &'static [u8]> {
    // SAFETY: The static is initialized, `Copy` and never written.
    let [port, disk, usb] = unsafe { ptr::addr_of!(TARGET).read_volatile() };
    let pci = &mut nvme::config();
    let path = only_nvme(pci, last_bus).map_err(|_| b"NVME_ROUTE" as &[u8])?;
    let route = Route::new(pci, last_bus, &path, NVME).map_err(|_| b"NVME_ROUTE" as &[u8])?;
    let place = nvme::place(path.steps()).ok_or(b"NVME_ROUTE" as &[u8])?;
    if route.keeps_requester(pci) != Ok(true) {
        return Err(b"NVME_NUMBER");
    }
    let wanted = [port[0], disk[0]];
    let wanted = &wanted[usize::from(port[0] == NONE)..];
    if !path
        .steps()
        .iter()
        .map(|&step| u32::from(step))
        .eq(wanted.iter().copied())
    {
        return Err(b"OTHER_PLACE");
    }
    if pci.read_u32(route.function(), 0) != Ok(disk[1]) {
        return Err(b"OTHER_DISK");
    }
    if port[0] != NONE && pci.read_u32(on_root(port[0]), 0) != Ok(port[1]) {
        return Err(b"OTHER_PORT");
    }
    let (mut controllers, mut same, mut older, mut unknown) = (0, false, false, false);
    inventory(pci, |found| {
        match (found.class, found.subclass, found.prog_if) {
            (0x0c, 3, 0x30) => {
                controllers += 1;
                same = found.address == on_root(usb[0])
                    && u32::from(found.device) << 16 | u32::from(found.vendor) == usb[1];
            }
            // An older kind of USB controller: nothing here stops it.
            (0x0c, 3, 0..0x30) => older = true,
            // A newer or unnamed kind, such as USB4: nothing here stops it either.
            (0x0c, 3, _) => unknown = true,
            _ => {}
        }
    })
    .map_err(|_| b"OTHER_USB" as &[u8])?;
    if controllers != 1 || !same || unknown && cfg!(feature = "trial-computer") {
        return Err(b"OTHER_USB");
    }
    if older && cfg!(feature = "trial-computer") {
        return Err(b"OLDER_USB");
    }
    let usb = [usb[0] as u8 >> 3, usb[0] as u8 & 7];
    // The answer that the disk will get once the firmware gave USB away.
    let needed = match discovery.reserved_beside(place.root, place.bridged) {
        None => false,
        Some(function) if function == usb => true,
        Some(_) => return Err(b"NVME_RESERVED"),
    };
    let released = needed.then_some(usb);
    let unit = if place.bridged {
        discovery.intel_unit_behind(place.root, released)
    } else {
        discovery.intel_unit(place.root[0], place.root[1], released)
    };
    unit.map_err(|_| b"NVME_UNIT" as &[u8])?;
    let bridge = place.bridged.then_some(place.root);
    if !has_picture()
        || xhci::stops_picture(discovery, route.function(), bridge, released) != Ok(false)
    {
        return Err(b"PICTURE");
    }
    Ok(Found {
        place,
        route,
        usb,
        needed,
    })
}

fn on_root(place: u32) -> PciAddress {
    PciAddress {
        segment: 0,
        bus: 0,
        device: place as u8 >> 3,
        function: place as u8 & 7,
    }
}

#[cfg(feature = "firmware-screen")]
fn has_picture() -> bool {
    crate::screen::base() != 0
}
/// The loader starts this kernel only with a picture.
#[cfg(not(feature = "firmware-screen"))]
fn has_picture() -> bool {
    true
}

/// The trial installation on this one computer, instead of both stops for physical computers: this
/// start ends before the first change to a device unless the disk, its port, USB, the IOMMU and the
/// picture are as the setting says. That also counts in a virtual machine. `disk`: the place that
/// the kernel is about to open. `asked`: the loader gave the token of an installation, which it does
/// only after the TPM proved the name of the image. An installed disk needs that name itself.
#[cfg(feature = "trial-computer")]
pub fn admit(discovery: &Discovery, disk: Option<&iommu::Place>, asked: bool) {
    let medium = super::from_medium();
    if medium && !asked {
        // The loader refused: the installer says why, and no disk is opened.
        return;
    }
    if !medium && !named() {
        nvme::stop(b"OTHER_TPM");
    }
    let found = find(discovery, super::pci_root().last_bus).unwrap_or_else(|code| nvme::stop(code));
    if disk.is_none_or(|disk| disk.path.steps() != found.place.path.steps()) {
        nvme::stop(b"OTHER_PLACE");
    }
    crate::serial::write(b"TRIAL_COMPUTER:SAME\n");
}
#[cfg(all(feature = "trial-computer", feature = "native-auth-tpm"))]
fn named() -> bool {
    // SAFETY: The static is initialized, `Copy` and never written.
    super::endorsement() == unsafe { ptr::addr_of!(NAME).read_volatile() }
}
/// This kernel has no sign-in, so it belongs to no installed disk of a trial.
#[cfg(all(feature = "trial-computer", not(feature = "native-auth-tpm")))]
fn named() -> bool {
    false
}
/// The disk has the size of the setting.
#[cfg(feature = "trial-computer")]
pub fn sectors(count: u64) -> bool {
    // SAFETY: The static is initialized, `Copy` and never written.
    let [high, low] = unsafe { ptr::addr_of!(SECTORS).read_volatile() };
    count == u64::from(high) << 32 | u64::from(low)
}
