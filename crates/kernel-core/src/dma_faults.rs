//! What the devices behind one IOMMU tried to reach without a right to it.
//!
//! The IOMMU has one list of faults for all devices. Reading it for one device must not lose
//! the fault of another, so each fault goes to the device that it belongs to and stays there.

/// One refused access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault {
    pub requester: u16,
    pub address: u64,
    /// The page is not there or does not have this right, or it was an interrupt.
    pub denied: bool,
    /// None when the IOMMU does not say, as AMD for a page that is not there.
    pub write: Option<bool>,
}

/// The first fault of each of at most `N` devices. `E` says why it is not known whether a
/// device has one, and counts as a fault.
pub struct Faults<E, const N: usize> {
    devices: [Option<Device<E>>; N],
    /// The first command that the IOMMU did not confirm.
    failed: Option<E>,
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
        Self {
            devices: [None; N],
            failed: None,
        }
    }

    /// Follows this device from now on. `false`: there is no room, or it is already followed.
    #[must_use]
    pub fn follow(&mut self, requester: u16) -> bool {
        if self.failed.is_some() || self.of(requester).is_some() {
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
    /// graphics units are known to record them although the IOMMU was told not to. A known fault
    /// says more than a lost one, so it takes that place and `forgive_lost` cannot remove it.
    pub fn record(&mut self, fault: Fault) {
        for device in self.devices.iter_mut().flatten() {
            if device.requester == fault.requester && !matches!(device.found, Ok(Some(_))) {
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

    /// This device had no access to memory yet, so a fault that was lost until now took nothing
    /// from it. A fault of its own stays.
    pub fn forgive_lost(&mut self, requester: u16) {
        for device in self.devices.iter_mut().flatten() {
            if device.requester == requester && device.found.is_err() {
                device.found = Ok(None);
            }
        }
    }

    /// The IOMMU did not confirm a command. What it still does is then unknown, so this is the
    /// answer for every device from now on, also for one that is not followed. Nothing takes
    /// it back.
    pub fn fail(&mut self, reason: E) {
        self.failed.get_or_insert(reason);
    }

    pub fn failed(&self) -> Option<E> {
        self.failed
    }

    /// The same answer every time, until a command fails. `None`: this device is not followed.
    pub fn of(&self, requester: u16) -> Option<Result<Option<Fault>, E>> {
        if let Some(reason) = self.failed {
            return Some(Err(reason));
        }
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
        assert_eq!(faults.of(1), Some(Ok(Some(fault(1, 7)))));
        assert_eq!(faults.of(2), Some(Err(9)));
        // One that comes later did not lose anything.
        assert!(faults.follow(3));
        assert_eq!(faults.of(3), Some(Ok(None)));
        // Nor one without access so far. A fault of its own stays, and so does a failed command.
        for requester in 1..=2 {
            faults.forgive_lost(requester);
        }
        assert_eq!(faults.of(1), Some(Ok(Some(fault(1, 7)))));
        assert_eq!(faults.of(2), Some(Ok(None)));
        // Its own fault also stays when it comes after the lost one.
        faults.unclear(5);
        faults.record(fault(3, 8));
        faults.forgive_lost(3);
        assert_eq!(faults.of(3), Some(Ok(Some(fault(3, 8)))));
        faults.fail(6);
        faults.forgive_lost(2);
        assert_eq!(faults.of(2), Some(Err(6)));
    }

    #[test]
    fn a_failed_command_refuses_every_device_for_good() {
        let mut faults = Faults::<u8, 3>::new();
        assert!(faults.follow(1) && faults.follow(2));
        faults.record(fault(1, 7));
        assert_eq!(faults.failed(), None);
        faults.fail(9);
        faults.fail(8);
        faults.unclear(7);
        faults.record(fault(2, 7));
        // The device of the command, its neighbour and one that comes later.
        assert!(!faults.follow(3), "added after the failure");
        for requester in 1..=3 {
            assert_eq!(faults.of(requester), Some(Err(9)));
        }
        assert_eq!(faults.failed(), Some(9));
    }
}
