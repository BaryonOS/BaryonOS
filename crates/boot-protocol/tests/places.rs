//! Each record of the BootInfo page has its own bytes. A new record that takes the place of
//! another one compiles, and the kernel then sees no record at all.
use boot_protocol::{
    acpi, boot_disk, disk, endorsement, firmware, floor, graphics, install, language, medium,
    pci_bar, pci_root, picture, recovery, session, trial,
};

#[test]
fn no_two_records_share_a_place() {
    let mut places = [
        (
            graphics::EXTENSION_OFFSET,
            core::mem::size_of::<graphics::FramebufferInfo>(),
        ),
        (acpi::HANDOFF_OFFSET, acpi::HANDOFF_SIZE),
        (firmware::FACTS_OFFSET, firmware::FACTS_SIZE),
        (picture::PICTURE_OFFSET, picture::PICTURE_SIZE),
        (floor::FLOOR_OFFSET, floor::FLOOR_SIZE),
        (trial::TRIAL_OFFSET, trial::TRIAL_SIZE),
        (session::SESSION_OFFSET, session::SESSION_SIZE),
        (disk::DISK_OFFSET, boot_disk::BOOT_DISK_SIZE),
        (install::INSTALL_OFFSET, install::INSTALL_SIZE),
        (medium::MEDIUM_OFFSET, medium::MEDIUM_SIZE),
        (boot_disk::VOLUME_ID_OFFSET, 16),
        (pci_bar::ABAR_OFFSET, pci_bar::ABAR_SIZE),
        (pci_root::PCI_ROOT_OFFSET, pci_root::PCI_ROOT_SIZE),
        (recovery::RECOVERY_OFFSET, recovery::RECOVERY_SIZE),
        (
            endorsement::ENDORSEMENT_OFFSET,
            endorsement::ENDORSEMENT_SIZE,
        ),
        (language::LANGUAGE_OFFSET, language::LANGUAGE_SIZE),
    ];
    places.sort();
    for pair in places.windows(2) {
        assert!(pair[0].0 + pair[0].1 as u64 <= pair[1].0, "{pair:?}");
    }
}
