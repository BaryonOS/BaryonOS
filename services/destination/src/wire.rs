//! Destination wire v1 (spec 2.2, 2.3): a 224-byte body inside `Message320`,
//! a 64-byte header and at most 160 data bytes. Check 2 of 2.2 is
//! [`validate`]; it never depends on service state.
use crate::{get32, get64, put32, put64, Status, ID, LABEL};

pub const SIZE: usize = 224;
pub const DATA: usize = 160;
pub const VERSION: u16 = 1;
/// LIST record size and records per reply (2.3).
pub const LIST_RECORD: usize = 80;
pub const LIST_MAX: usize = 2;
pub const INFO_LENGTH: usize = 48;

pub const INFO: u16 = 1;
pub const LIST: u16 = 2;
pub const CREATE: u16 = 3;
pub const APPEND: u16 = 4;
pub const SEAL: u16 = 5;
pub const ABORT: u16 = 6;
pub const VERIFY: u16 = 7;
pub const READ: u16 = 8;
pub const BIND: u16 = 9;
pub const UNBIND: u16 = 10;
pub const FORMAT: u16 = 11;

/// Lanes: 0 is the control lane, 1..=3 the operation lanes (4.3).
pub const CONTROL: usize = 0;
pub const LANES: usize = 4;

/// BIND operation codes in `name_length` (2.3).
pub const BIND_EXPORT: u32 = 1;
pub const BIND_VERIFY: u32 = 2;
pub const BIND_RESTORE: u32 = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Header {
    pub operation: u16,
    pub request_id: u64,
    pub epoch: u64,
    pub entry: u64,
    pub offset: u64,
    pub length: u32,
    pub status: i32,
    pub name_length: u32,
    pub count: u32,
    pub aux: u64,
}

impl Header {
    pub const fn new(operation: u16, request_id: u64, epoch: u64, entry: u64) -> Self {
        Self {
            operation,
            request_id,
            epoch,
            entry,
            offset: 0,
            length: 0,
            status: 0,
            name_length: 0,
            count: 0,
            aux: 0,
        }
    }
}

/// Decode the fixed fields without trusting them.
pub fn header(body: &[u8; SIZE]) -> Header {
    Header {
        operation: u16::from_le_bytes([body[2], body[3]]),
        request_id: get64(body, 8),
        epoch: get64(body, 16),
        entry: get64(body, 24),
        offset: get64(body, 32),
        length: get32(body, 40),
        status: get32(body, 44) as i32,
        name_length: get32(body, 48),
        count: get32(body, 52),
        aux: get64(body, 56),
    }
}

pub fn encode(header: &Header, data: &[u8]) -> [u8; SIZE] {
    assert!(data.len() <= DATA && data.len() == header.length as usize);
    let mut body = [0; SIZE];
    body[..2].copy_from_slice(&VERSION.to_le_bytes());
    body[2..4].copy_from_slice(&header.operation.to_le_bytes());
    put64(&mut body, 8, header.request_id);
    put64(&mut body, 16, header.epoch);
    put64(&mut body, 24, header.entry);
    put64(&mut body, 32, header.offset);
    put32(&mut body, 40, header.length);
    put32(&mut body, 44, header.status as u32);
    put32(&mut body, 48, header.name_length);
    put32(&mut body, 52, header.count);
    put64(&mut body, 56, header.aux);
    body[64..64 + data.len()].copy_from_slice(data);
    body
}

pub fn data(body: &[u8; SIZE]) -> &[u8] {
    let length = (get32(body, 40) as usize).min(DATA);
    &body[64..64 + length]
}

/// META record size and records per reply (S09-CATALOG-V2 5.4).
pub const META_RECORD: usize = 32;
pub const META_MAX: usize = 5;
const _: () = assert!(META_RECORD * META_MAX <= DATA);

/// One META record (S09-CATALOG-V2 5.4): entry ID, backup time, verified
/// sequence, source, state (1 = `deleting`), six zero bytes. The verified
/// sequence is reported only on the control lane, 0 elsewhere; the record
/// never carries the owner. Not yet served: META waits for the v2 service.
pub fn meta_record(
    id: u64,
    entry: &crate::catalog::v2::Attributes,
    control_lane: bool,
) -> [u8; META_RECORD] {
    let mut out = [0; META_RECORD];
    put64(&mut out, 0, id);
    out[8..16].copy_from_slice(&entry.backup_time.to_le_bytes());
    put64(
        &mut out,
        16,
        if control_lane {
            entry.verified_sequence
        } else {
            0
        },
    );
    out[24] = entry.time_source;
    out[25] = u8::from(entry.deleting);
    out
}

/// Backup time and source of a SEAL at feature level 2 (S09-CATALOG-V2 5.4):
/// `aux` carries the time (i64 as u64) and `count` the source, under the rule
/// of 4.1; a v1 SEAL (both 0) gives "unknown" (0, 0). `None` is `Invalid`.
/// [`validate`] still admits only the v1 form until the service writes v2.
pub fn seal_time(h: &Header) -> Option<(i64, u8)> {
    let (time, source) = (h.aux as i64, u8::try_from(h.count).ok()?);
    crate::catalog::v2::time_valid(time, source).then_some((time, source))
}

/// Check 2 of 2.2: version, then operation (`NoSys`), then every other field
/// per the field-rule table (`Invalid`). `epoch` and `request_id` are check 5.
pub fn validate(body: &[u8; SIZE]) -> Result<Header, Status> {
    if u16::from_le_bytes([body[0], body[1]]) != VERSION {
        return Err(Status::Invalid);
    }
    let h = header(body);
    if !(INFO..=FORMAT).contains(&h.operation) {
        return Err(Status::NoSys);
    }
    let length = h.length as usize;
    if body[4..8] != [0; 4]
        || h.status != 0
        || length > DATA
        || body[64 + length..].iter().any(|byte| *byte != 0)
    {
        return Err(Status::Invalid);
    }
    let (entry, offset, name, count, aux) = (h.entry, h.offset, h.name_length, h.count, h.aux);
    let lane = (1..=3).contains(&count);
    let ok = match h.operation {
        INFO | FORMAT => entry == 0 && offset == 0 && length == 0 && name == 0 && count == 0,
        LIST => entry == 0 && offset == 0 && length == 0 && name == 0 && count < 16,
        CREATE => {
            entry == 0
                && offset == 0
                && (1..=LABEL).contains(&length)
                && name as usize == length
                && count == 0
        }
        APPEND => entry != 0 && (1..=DATA).contains(&length) && name == 0 && count == 0,
        SEAL => entry != 0 && length == 0 && name == 0 && count == 0,
        ABORT | VERIFY => entry != 0 && offset == 0 && length == 0 && name == 0 && count == 0,
        READ => {
            entry != 0 && length == 0 && name == 0 && count == 0 && (1..=DATA as u64).contains(&aux)
        }
        BIND => {
            (if name == BIND_EXPORT {
                entry == 0
            } else {
                entry != 0
            }) && offset == 0
                && length == ID
                && (BIND_EXPORT..=BIND_RESTORE).contains(&name)
                && lane
        }
        UNBIND => entry == 0 && offset == 0 && length == 0 && name == 0 && lane,
        _ => false,
    };
    // `aux` must be 0 except for READ (byte count) and BIND (generation).
    let aux_ok = matches!(h.operation, READ | BIND) || aux == 0;
    if ok && aux_ok {
        Ok(h)
    } else {
        Err(Status::Invalid)
    }
}

/// Catalog v2 control operations (S09-CATALOG-V2 5.4); not admitted by
/// [`validate`] until the service writes v2.
pub const DELETE: u16 = 12;
pub const RECORD_VERIFY: u16 = 14;

/// DELETE origins in `count` (S09-CATALOG-V2 6): the user confirmed the entry
/// in the trusted dialog, a retention policy, administrator space management.
pub const ORIGIN_USER: u32 = 1;
pub const ORIGIN_POLICY: u32 = 2;
pub const ORIGIN_ADMIN: u32 = 3;

/// Check 2 field rules of DELETE and RECORD-VERIFY at feature level 2
/// (S09-CATALOG-V2 5.4, 6). `false` is `Invalid` -1; any other operation is
/// `false`. DELETE carries the requester owner ID as its 16 data bytes.
pub fn control_v2_fields(h: &Header) -> bool {
    let common = h.entry != 0 && h.offset == 0 && h.name_length == 0 && h.aux == 0;
    match h.operation {
        DELETE => {
            common && h.length as usize == ID && (ORIGIN_USER..=ORIGIN_ADMIN).contains(&h.count)
        }
        RECORD_VERIFY => common && h.length == 0 && h.count == 0,
        _ => false,
    }
}
