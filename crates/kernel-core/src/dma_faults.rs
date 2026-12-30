//! What the devices behind one IOMMU tried to reach without a right to it.
//!
//! The IOMMU has one list of faults for all devices. Reading it for one device must not lose
//! the fault of another, so each fault goes to the device that it belongs to and stays there.

/// One refused access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault {
    pub requester: u16,
    pub address: u64,
    /// The page is not there or does not have this right.
    pub denied: bool,
    /// None when the IOMMU does not say, as AMD for a page that is not there.
    pub write: Option<bool>,
}

/// The first fault of each of at most `N` devices. `E` says why it is not known whether a
/// device has one, and counts as a fault.
pub struct Faults<E, const N: usize> {
    devices: [Option<Device<E>>; N],
}

#[derive(Clone, Copy)]
struct Device<E> {
    requester: u16,
    found: Result<Option<Fault>, E>,
}

impl<E: Copy, const N: usize> Default for Faults<E, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<E: Copy, const N: usize> Faults<E, N> {
    pub const fn new() -> Self {
        Self { devices: [None; N] }
    }

    /// Follows this device from now on. `false`: there is no room, or it is already followed.
    #[must_use]
    pub fn follow(&mut self, requester: u16) -> bool {
        if self.of(requester).is_some() {
            return false;
        }
        let Some(free) = self.devices.iter_mut().find(|device| device.is_none()) else {
            return false;
        };
        *free = Some(Device {
            requester,
            found: Ok(None),
        });
        true
    }

    /// Keeps the first fault of a device that is followed. Others can have faults too: some
    /// graphics units are known to record them although the IOMMU was told not to.
    pub fn record(&mut self, fault: Fault) {
        for device in self.devices.iter_mut().flatten() {
            if device.requester == fault.requester && matches!(device.found, Ok(None)) {
                device.found = Ok(Some(fault));
            }
        }
    }

    /// A fault was lost or cannot be read. It can be of any device, so it counts for all.
    pub fn unclear(&mut self, reason: E) {
        for device in self.devices.iter_mut().flatten() {
            if matches!(device.found, Ok(None)) {
                device.found = Err(reason);
            }
        }
    }

    /// The same answer every time. `None`: this device is not followed.
    pub fn of(&self, requester: u16) -> Option<Result<Option<Fault>, E>> {
        self.devices
            .iter()
            .flatten()
            .find(|device| device.requester == requester)
            .map(|device| device.found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn fault(requester: u16, address: u64) -> Fault {
        Fault {
            requester,
            address,
            denied: true,
            write: Some(true),
        }
    }

    #[test]
    fn every_device_keeps_its_own_first_fault() {
        let mut faults = Faults::<u8, 2>::new();
        assert!(faults.follow(0x28) && faults.follow(0x100));
        assert!(!faults.follow(0x28), "twice");
        assert!(!faults.follow(0x30), "no room");
        faults.record(fault(0x30, 1));
        assert_eq!(faults.of(0x28), Some(Ok(None)), "of another device");
        faults.record(fault(0x100, 2));
        faults.record(fault(0x100, 3));
        assert_eq!(faults.of(0x28), Some(Ok(None)));
        for _ in 0..2 {
            assert_eq!(faults.of(0x100), Some(Ok(Some(fault(0x100, 2)))));
        }
        assert_eq!(faults.of(0x30), None);
    }

    #[test]
    fn a_lost_fault_counts_for_every_device() {
        let mut faults = Faults::<u8, 3>::new();
        assert!(faults.follow(1) && faults.follow(2));
        faults.record(fault(1, 7));
        faults.unclear(9);
        faults.unclear(8);
        faults.record(fault(2, 7));
        assert_eq!(faults.of(1), Some(Ok(Some(fault(1, 7)))));
        assert_eq!(faults.of(2), Some(Err(9)));
        // One that comes later did not lose anything.
        assert!(faults.follow(3));
        assert_eq!(faults.of(3), Some(Ok(None)));
    }
}
