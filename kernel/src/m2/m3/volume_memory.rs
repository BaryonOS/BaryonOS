//! The start that tries the desktop (#667, row 6): the volume disk is a block of kernel
//! memory. No disk is looked for, so none can be read or written. The volume service finds
//! an empty disk and makes a volume on it, and all of that is gone when the power goes.
use super::*;

/// The volume range of a start without a disk record: the marker, the head and the volume.
const SECTORS: usize = 4 + super::super::window_session::VOLUME_SECTORS as usize;

static mut DISK: [[u8; 512]; SECTORS] = [[0; 512]; SECTORS];

pub(super) fn prepare(lane: &mut Lane) {
    lane.policy.reset_completed(true).unwrap();
    serial::write(b"TRY:MEMORY_DISK\n");
}

pub(super) const fn capacity() -> u64 {
    SECTORS as u64
}

/// A request that is complete at once.
pub(super) fn copy_request(
    r: &mut Runtime,
    binding: Binding,
    op: Operation,
    input: Option<&[u8]>,
    now: u64,
) -> Result<u64, i64> {
    let lane = &mut r.lanes[0];
    if matches!(op, Operation::Identity | Operation::Zero { .. })
        || input.is_some() != matches!(op, Operation::Write { .. })
    {
        return Err(-5);
    }
    let request = lane
        .policy
        .prepare(binding, op, capacity(), now, TIMEOUT)
        .map_err(err)?;
    // SAFETY: KERNEL held, IF=0, one processor; no borrow outlives this call, and nothing
    // else names this static.
    let disk = unsafe { &mut *ptr::addr_of_mut!(DISK) };
    // `prepare` took the range, and the caller checked the length of the input.
    match op {
        Operation::Read { sector, .. } => {
            let from = &disk[sector as usize..][..op.sectors() as usize];
            lane.data[..from.len() * 512].copy_from_slice(from.as_flattened());
        }
        Operation::Write { sector, count } => disk[sector as usize..][..count as usize]
            .as_flattened_mut()
            .copy_from_slice(input.unwrap()),
        _ => {}
    }
    lane.policy.publish(request.epoch, request.ticket).unwrap();
    lane.policy
        .complete(request.epoch, request.ticket, Completion::Success)
        .unwrap();
    r.publications[operation_index(op)] += 1;
    r.completions[operation_index(op)] += 1;
    r.device_ops[0][operation_index(op)] += 1;
    Ok(request.ticket)
}
