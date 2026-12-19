//! Test-only restore and verify portals (S09-DESTINATION-SERVICE.md 2.3, 4.3, 7).
//! Only the restore lane can read the sealed v1 record.

use crate::export::{bind_request, checked_reply, Lane};
use destination_core::{
    get64,
    wire::{self, Header, DATA, SIZE},
    Status, MAX_ARCHIVE, MIN_ARCHIVE,
};
use volume_core::{
    archive::{self, Report, Source},
    client::{Client, Transport},
    Status as VolumeStatus, MAX_LENGTH,
};

/// The dialog selects the entry on the control lane before transferring SEND.
pub fn bind(request_id: u64, lane: u32, generation: u64, entry: u64) -> [u8; SIZE] {
    bind_request(request_id, lane, generation, wire::BIND_RESTORE, entry)
}

pub fn bind_verify(request_id: u64, lane: u32, generation: u64, entry: u64) -> [u8; SIZE] {
    bind_request(request_id, lane, generation, wire::BIND_VERIFY, entry)
}

pub fn bound(body: &[u8; SIZE], request_id: u64, entry: u64) -> Result<(), Status> {
    checked_reply(body, Header::new(wire::BIND, request_id, 0, entry)).map(|_| ())
}

/// Case 43 keeps the two sealed entries and only binds lane 1.
pub fn verify_info(body: &[u8; SIZE], request_id: u64, scope: u64, generation: u64) -> bool {
    verify_info_with_entries(body, request_id, scope, generation, 2)
}

/// The TEST profile pins the sealed entry count before and after binding lane 1.
pub fn verify_info_with_entries(
    body: &[u8; SIZE],
    request_id: u64,
    scope: u64,
    generation: u64,
    entries: u32,
) -> bool {
    let mut expected = Header::new(wire::INFO, request_id, 0, 0);
    expected.offset = destination_core::service::CATALOG_LEVEL;
    expected.length = wire::INFO_LENGTH as u32;
    expected.count = entries;
    expected.aux = wire::header(body).aux;
    let mut data = [0; wire::INFO_LENGTH];
    data[..16].copy_from_slice(&crate::TEST_ID);
    data[16..24].copy_from_slice(&scope.to_le_bytes());
    data[24..32].copy_from_slice(&generation.to_le_bytes());
    matches!(entries, 2 | 11)
        && scope
            .checked_sub(expected.aux)
            .is_some_and(|next| next >= destination_core::DATA_START + u64::from(entries))
        && *body == wire::encode(&expected, &data)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifyError {
    Append,
    Read,
    Destination(Status),
}

/// N3: neither refusal consumes ID 1. N7: only the service verifies the bytes.
pub fn verify(lane: &mut impl Lane, epoch: u64, entry: u64) -> Result<Header, VerifyError> {
    let protocol = VerifyError::Destination(Status::Protocol);
    let request = Header::new(wire::VERIFY, 1, epoch, entry);
    for (operation, error) in [
        (wire::APPEND, VerifyError::Append),
        (wire::READ, VerifyError::Read),
    ] {
        let mut probe = Header::new(operation, 1, epoch, entry);
        let mut denied = probe;
        denied.status = Status::Access as i32;
        let body = if operation == wire::APPEND {
            probe.length = 1;
            wire::encode(&probe, &[0])
        } else {
            probe.aux = 1;
            wire::encode(&probe, &[])
        };
        let reply = lane.call(&body).map_err(|_| protocol)?;
        if reply != wire::encode(&denied, &[]) {
            return Err(error);
        }
    }

    let body = lane
        .call(&wire::encode(&request, &[]))
        .map_err(|_| protocol)?;
    let reply = wire::header(&body);
    if reply.offset != 0
        || reply.length != 0
        || reply.name_length != 0
        || reply.count as usize > volume_core::PER_DOMAIN
        || (reply.status != 0 && (reply.count != 0 || reply.aux != 0))
    {
        return Err(protocol);
    }
    checked_reply(&body, request).map_err(VerifyError::Destination)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Destination(Status),
    Verify(VolumeStatus),
    Restore(VolumeStatus, Report),
}

fn receive(lane: &mut impl Lane, request: Header, out: &mut [u8]) -> Result<(), Status> {
    let body = lane.call(&wire::encode(&request, &[]))?;
    let reply = checked_reply(&body, request)?;
    let expected = Header {
        offset: request.offset + request.aux,
        length: out.len() as u32,
        aux: 0,
        ..request
    };
    if reply != expected {
        return Err(Status::Protocol);
    }
    out.copy_from_slice(wire::data(&body));
    Ok(())
}

fn read<'a>(
    lane: &mut impl Lane,
    epoch: u64,
    entry: u64,
    bytes: &'a mut [u8],
) -> Result<&'a [u8], Status> {
    if epoch == 0 || entry == 0 {
        return Err(Status::Invalid);
    }
    let list = Header::new(wire::LIST, 1, epoch, 0);
    let mut record = [0; wire::LIST_RECORD];
    receive(lane, list, &mut record)?;
    if get64(&record, 0) != entry {
        return Err(Status::Protocol);
    }
    let length = get64(&record, 16);
    if !(MIN_ARCHIVE..=MAX_ARCHIVE).contains(&length) {
        return Err(Status::Protocol);
    }
    let bytes = bytes.get_mut(..length as usize).ok_or(Status::Range)?;
    let mut request = Header::new(wire::READ, list.request_id, epoch, entry);
    for chunk in bytes.chunks_mut(DATA) {
        request.request_id += 1;
        request.aux = chunk.len() as u64;
        receive(lane, request, chunk)?;
        request.offset += request.aux;
    }
    if get64(bytes, bytes.len() - 8) != get64(&record, 24) {
        return Err(Status::Corrupt);
    }
    Ok(bytes)
}

struct Snapshot<'a>(&'a [u8]);

impl Source for Snapshot<'_> {
    fn get(&mut self, buffer: &mut [u8]) -> Result<usize, VolumeStatus> {
        let n = buffer.len().min(self.0.len());
        buffer[..n].copy_from_slice(&self.0[..n]);
        self.0 = &self.0[n..];
        Ok(n)
    }
}

/// Verify before contacting the volume endpoint. Both passes read
/// the same immutable bytes, even if the destination medium changes.
pub fn restore(
    lane: &mut impl Lane,
    epoch: u64,
    entry: u64,
    bytes: &mut [u8],
    scratch: &mut [u8; MAX_LENGTH],
    client: &mut Client<impl Transport>,
    domain: usize,
) -> Result<Report, Error> {
    let bytes = read(lane, epoch, entry, bytes).map_err(Error::Destination)?;
    archive::verify(&mut Snapshot(bytes), scratch).map_err(Error::Verify)?;
    archive::restore(&mut Snapshot(bytes), scratch, client, domain)
        .map_err(|(status, report)| Error::Restore(status, report))
}
