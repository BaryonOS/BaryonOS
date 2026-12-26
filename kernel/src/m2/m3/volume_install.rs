//! Installer start (issue 1623): what a disk says about itself, and the check of
//! the target right before the kernel lets the installer write it.
use super::*;

/// Bytes of the answer to 0x45.
pub(in super::super) const DRIVE: usize = 128;

/// What the device answered, or was initialised with. Never what a process says.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) struct Drive {
    pub capacity: u64,
    pub sector_size: u32,
    identity: [u8; virtio_core::IDENTITY_BYTES],
}
impl Drive {
    /// Recheck that the disk is still live when consuming its identity.
    pub(super) fn of(lane: &mut Lane) -> Option<Self> {
        device_access();
        let identity = lane.data[..virtio_core::IDENTITY_BYTES].try_into().ok()?;
        #[cfg(feature = "native-window-session-net")]
        if let Some(port) = &mut lane.nvme {
            let device = port.device().ok()?;
            if !device.unchanged() {
                return None;
            }
            let disk = device.disk()?;
            return Some(Self {
                capacity: disk.capacity,
                sector_size: disk.sector_bytes,
                identity,
            });
        }
        let device = lane.device.as_ref()?;
        if !device.unchanged() {
            return None;
        }
        Some(Self {
            capacity: device.capacity,
            sector_size: device.negotiated().block_size,
            identity,
        })
    }
    /// Without the zero bytes behind it; empty when the disk has no identity.
    pub fn identity(&self) -> &[u8] {
        let end = self.identity.iter().position(|b| *b == 0);
        &self.identity[..end.unwrap_or(self.identity.len())]
    }
    /// 0 capacity, 8 flags (1: sectors of 512 bytes, 2: an identity), 12 length
    /// of the identity, 16 identity, 80 name; every other byte is zero.
    pub(super) fn encode(&self) -> [u8; DRIVE] {
        // virtio-blk has no model name.
        const NAME: &[u8] = b"Virtual disk";
        let identity = self.identity();
        let flags = u32::from(self.sector_size == 512) | u32::from(!identity.is_empty()) << 1;
        let mut bytes = [0; DRIVE];
        bytes[..8].copy_from_slice(&self.capacity.to_le_bytes());
        bytes[8..12].copy_from_slice(&flags.to_le_bytes());
        bytes[12..16].copy_from_slice(&(identity.len() as u32).to_le_bytes());
        bytes[16..16 + identity.len()].copy_from_slice(identity);
        bytes[80..80 + NAME.len()].copy_from_slice(NAME);
        bytes
    }
}

#[cfg(feature = "native-window-session-installer")]
mod check {
    use super::*;

    /// No capability has this object, so no process can poll the request.
    fn binding(init: u64) -> Binding {
        Binding {
            pid: init,
            object_key: u64::MAX,
        }
    }
    /// Sectors of a disk that works: 0 the target, 1 the medium.
    pub(in super::super::super) fn sectors(dev: usize) -> Option<u64> {
        let lane = &runtime().lanes[dev];
        (lane.offline == 0).then_some(lane.capacity()?)
    }
    /// TEST: past every grant, the driver itself refuses to write the medium.
    #[cfg(feature = "test-window-session-installer")]
    pub(in super::super::super) fn medium_refuses_writes() -> bool {
        let Some(device) = runtime().lanes[1].device.as_mut() else {
            return false;
        };
        let write = Operation::Write {
            sector: 0,
            count: 1,
        };
        [(write, Some(&[0u8; 512][..])), (Operation::Flush, None)]
            .into_iter()
            .all(|(operation, input)| {
                device.prepare_operation(operation, input, false)
                    == Err(virtio_core::Error::Unsupported)
            })
    }
    /// Ask the target who it is. -8: busy, ask again.
    pub(in super::super::super) fn ask(s: &State, init: u64) -> Result<u64, i64> {
        submit(s, 0, binding(init), Operation::Identity, None)
    }
    /// The answer, once. `None`: not there yet.
    pub(in super::super::super) fn answer(init: u64, ticket: u64) -> Option<Result<Drive, i64>> {
        let lane = &mut runtime().lanes[0];
        if let Some((_, code)) = lane.error.take_if(|(q, _)| q.ticket == ticket) {
            return Some(Err(code));
        }
        match lane.policy.peek(binding(init), ticket) {
            Err(virtio_core::Error::Pending) => None,
            Err(e) => Some(Err(err(e))),
            Ok(request) => {
                let drive = Drive::of(lane);
                lane.policy.consume(binding(init), ticket).unwrap();
                Some(match (request.completion, drive) {
                    (Some(Completion::Success), Some(drive)) => Ok(drive),
                    _ => Err(-14),
                })
            }
        }
    }
    /// The target may be written until the first reset of its lane.
    pub(in super::super::super) fn open() {
        runtime().target_writes = true;
    }
}
#[cfg(feature = "native-window-session-installer")]
pub(in super::super) use check::*;
