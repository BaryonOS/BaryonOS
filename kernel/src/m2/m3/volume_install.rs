//! Installer start (issues 1623 and 1824): what a disk says about itself, the check of
//! the target right before the kernel lets the installer write it, and the copy of the
//! medium that the loader left in memory.
use super::*;

/// Bytes of the answer to 0x45.
pub(in super::super) const DRIVE: usize = 128;

fn named(text: &[u8]) -> [u8; 24] {
    let mut name = [0; 24];
    name[..text.len()].copy_from_slice(text);
    name
}

/// What the device answered, or was initialised with. Never what a process says.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) struct Drive {
    pub capacity: u64,
    pub sector_size: u32,
    identity: [u8; virtio_core::IDENTITY_BYTES],
    /// What the screen calls it; zeros behind it.
    name: [u8; 24],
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
            let name = match device.identity()?.label() {
                [0, ..] => named(b"NVMe disk"),
                name => name,
            };
            return Some(Self {
                name,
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
            // virtio-blk has no model name.
            name: named(b"Virtual disk"),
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
        let identity = self.identity();
        let flags = u32::from(self.sector_size == 512) | u32::from(!identity.is_empty()) << 1;
        let mut bytes = [0; DRIVE];
        bytes[..8].copy_from_slice(&self.capacity.to_le_bytes());
        bytes[8..12].copy_from_slice(&flags.to_le_bytes());
        bytes[12..16].copy_from_slice(&(identity.len() as u32).to_le_bytes());
        bytes[16..16 + identity.len()].copy_from_slice(identity);
        bytes[80..104].copy_from_slice(&self.name);
        bytes
    }
}

#[cfg(feature = "native-window-session-installer")]
mod check {
    use super::*;
    use boot_protocol::medium::MEDIUM_SECTORS;

    /// No capability has this object, so no process can poll the request.
    fn binding(init: u64) -> Binding {
        Binding {
            pid: init,
            object_key: u64::MAX,
        }
    }
    pub(in super::super::super) fn target_sector_mismatch() -> bool {
        runtime().target_sector_mismatch
    }

    /// Sectors of the target, when that disk works.
    pub(in super::super::super) fn sectors() -> Option<u64> {
        let lane = &runtime().lanes[0];
        (lane.offline == 0).then_some(lane.capacity()?)
    }
    /// Lane 1 answers from memory. Without a copy it stays off.
    pub(in super::super) fn prepare_copy(lane: &mut Lane) {
        lane.offline = -14;
        if crate::m2::medium().is_some() {
            lane.policy.reset_completed(true).unwrap();
            lane.offline = 0;
        }
    }
    /// A read of the copy of the medium, complete at once. Every other request is refused,
    /// so nothing in the kernel can write the copy.
    pub(in super::super) fn read_medium(
        lane: &mut Lane,
        binding: Binding,
        op: Operation,
        now: u64,
    ) -> Result<u64, i64> {
        let (Some(medium), Operation::Read { sector, .. }) = (crate::m2::medium(), op) else {
            return Err(-5);
        };
        let request = lane
            .policy
            .prepare(binding, op, MEDIUM_SECTORS, now, TIMEOUT)
            .map_err(err)?;
        // `prepare` took the range, so every sector of it has a place.
        for (at, out) in (sector..sector + op.sectors()).zip(lane.data.as_chunks_mut::<512>().0) {
            let (page, offset) = medium.sector(at).unwrap();
            crate::m2::paging::medium_read(page, |bytes| {
                // SAFETY: One whole sector inside the page that is mapped for this call; the
                // target is our own buffer.
                unsafe { ptr::copy_nonoverlapping(bytes.add(offset), out.as_mut_ptr(), 512) }
            });
        }
        lane.policy.publish(request.epoch, request.ticket).unwrap();
        lane.policy
            .complete(request.epoch, request.ticket, Completion::Success)
            .unwrap();
        Ok(request.ticket)
    }
    /// TEST: past every grant, the broker itself refuses to write the medium.
    #[cfg(feature = "test-window-session-installer")]
    pub(in super::super::super) fn medium_refuses_writes(s: &State, init: u64) -> bool {
        let write = Operation::Write {
            sector: 0,
            count: 1,
        };
        [
            (write, Some(&[0u8; 512][..])),
            (Operation::Flush, None),
            (Operation::Identity, None),
        ]
        .into_iter()
        .all(|(operation, input)| submit(s, 1, binding(init), operation, input) == Err(-5))
    }
    /// Ask the target who it is. -8: busy, ask again.
    pub(in super::super::super) fn ask(s: &State, init: u64) -> Result<u64, i64> {
        submit(s, 0, binding(init), Operation::Identity, None)
    }
    /// Read one sector of the target. -8: busy, ask again.
    pub(in super::super::super) fn read_sector(
        s: &State,
        init: u64,
        sector: u64,
    ) -> Result<u64, i64> {
        let header = Operation::Read {
            sector,
            offset: 0,
            length: 512,
        };
        submit(s, 0, binding(init), header, None)
    }
    /// The answer to `ask`, once. `None`: not there yet.
    pub(in super::super::super) fn answer(init: u64, ticket: u64) -> Option<Result<Drive, i64>> {
        finished(init, ticket, Drive::of)
    }
    /// The answer to `read_sector`: the GUID when a partition table has its header there.
    pub(in super::super::super) fn table(
        init: u64,
        ticket: u64,
    ) -> Option<Result<Option<[u8; 16]>, i64>> {
        finished(init, ticket, |lane| {
            Some(install_plan::table_guid(lane.data.first_chunk()?))
        })
    }
    fn finished<T>(
        init: u64,
        ticket: u64,
        read: impl FnOnce(&mut Lane) -> Option<T>,
    ) -> Option<Result<T, i64>> {
        let lane = &mut runtime().lanes[0];
        if let Some((_, code)) = lane.error.take_if(|(q, _)| q.ticket == ticket) {
            return Some(Err(code));
        }
        match lane.policy.peek(binding(init), ticket) {
            Err(virtio_core::Error::Pending) => None,
            Err(e) => Some(Err(err(e))),
            Ok(request) => {
                let value = read(lane);
                lane.policy.consume(binding(init), ticket).unwrap();
                Some(match (request.completion, value) {
                    (Some(Completion::Success), Some(value)) => Ok(value),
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
