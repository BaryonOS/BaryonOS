//! Bounded selected-principal preferences. Identity comes only from the kernel adapter.
use nieuw_os_settings_volume_example::VolumeMedia;
use volume_core::{client::Transport, Status, SYSTEM_DOMAIN};

/// No write of SET1 or AUTH may still be on its way: `auth_ok` and `media.settled()` say so.
/// Without a recovered SET1 store the volume must also give a definite answer about both
/// records. What is in them does not matter: a fresh system has none, and damaged settings
/// must not block the preferences.
pub fn system_settled<T: Transport>(
    media: &mut VolumeMedia<T>,
    generation_ok: bool,
    auth_ok: bool,
) -> bool {
    auth_ok
        && media.settled()
        && (generation_ok
            || (0..2).all(|side| {
                let object = media.object(side);
                matches!(
                    media.client.stat(object),
                    Ok(_) | Err((Status::NotFound, _))
                )
            }))
}
pub const USERS: usize = 8;
pub const MAX_VALUE: usize = 480;
pub const RECORD: usize = 4096;
pub const DATA: usize = 192;
const ENTRY: usize = 504;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Invalid,
    Unavailable,
    Unknown,
    Full,
    Stale,
    Busy,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Read,
    Begin,
    Part,
    Commit,
}
pub struct Request<'a> {
    pub op: Op,
    pub id: u64,
    pub epoch: u64,
    pub expected: u64,
    pub total: usize,
    pub offset: usize,
    pub data: &'a [u8],
}
#[derive(Debug, PartialEq, Eq)]
pub struct Answer {
    pub revision: u64,
    pub total: usize,
    pub length: usize,
    pub staged: bool,
    pub data: [u8; DATA],
}
impl Answer {
    fn new(revision: u64, total: usize, staged: bool) -> Self {
        Self {
            revision,
            total,
            length: 0,
            staged,
            data: [0; DATA],
        }
    }
}
fn word(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}
fn count(bytes: &[u8; RECORD]) -> usize {
    u16::from_le_bytes(bytes[6..8].try_into().unwrap()) as usize
}
fn entry(index: usize) -> usize {
    32 + index * ENTRY
}
fn blank(bytes: &mut [u8; RECORD]) {
    bytes.fill(0);
    bytes[..4].copy_from_slice(b"PPR1");
    bytes[4..6].copy_from_slice(&1u16.to_le_bytes());
}
pub fn validate(bytes: &[u8; RECORD]) -> Result<(), Fault> {
    let n = count(bytes);
    if &bytes[..4] != b"PPR1"
        || bytes[4..6] != [1, 0]
        || n > USERS
        || bytes[8..32].iter().any(|b| *b != 0)
        || bytes[entry(n)..].iter().any(|b| *b != 0)
    {
        return Err(Fault::Invalid);
    }
    for i in 0..n {
        let at = entry(i);
        let length = u16::from_le_bytes(bytes[at + 16..at + 18].try_into().unwrap()) as usize;
        if word(bytes, at) == 0
            || word(bytes, at + 8) == 0
            || length > MAX_VALUE
            || bytes[at + 18..at + 24].iter().any(|b| *b != 0)
            || bytes[at + 24 + length..at + ENTRY].iter().any(|b| *b != 0)
            || (0..i).any(|j| word(bytes, entry(j)) == word(bytes, at))
        {
            return Err(Fault::Invalid);
        }
    }
    Ok(())
}
fn selected(bytes: &[u8; RECORD], user: u64) -> Option<usize> {
    (0..count(bytes))
        .map(entry)
        .find(|at| word(bytes, *at) == user)
}
pub fn update(
    bytes: &mut [u8; RECORD],
    user: u64,
    expected: u64,
    value: &[u8],
) -> Result<u64, Fault> {
    validate(bytes)?;
    if user == 0 || value.len() > MAX_VALUE {
        return Err(Fault::Invalid);
    }
    let old = selected(bytes, user);
    let revision = old.map_or(0, |at| word(bytes, at + 8));
    if revision != expected {
        return Err(Fault::Stale);
    }
    let revision = revision.checked_add(1).ok_or(Fault::Full)?;
    let at = match old {
        Some(at) => at,
        None if count(bytes) < USERS => entry(count(bytes)),
        None => return Err(Fault::Full),
    };
    if old.is_none() {
        let n = count(bytes) + 1;
        bytes[6..8].copy_from_slice(&(n as u16).to_le_bytes());
    }
    bytes[at..at + ENTRY].fill(0);
    bytes[at..at + 8].copy_from_slice(&user.to_le_bytes());
    bytes[at + 8..at + 16].copy_from_slice(&revision.to_le_bytes());
    bytes[at + 16..at + 18].copy_from_slice(&(value.len() as u16).to_le_bytes());
    bytes[at + 24..at + 24 + value.len()].copy_from_slice(value);
    Ok(revision)
}
pub trait Store {
    /// Only explicit NotFound may yield an empty aggregate.
    fn load(&mut self, out: &mut [u8; RECORD]) -> Result<u64, Fault>;
    /// CAS plus durable readback; uncertain publication returns Unknown.
    fn save(&mut self, expected: u64, bytes: &[u8; RECORD]) -> Result<(), Fault>;
}
pub struct Volume<'a, T: Transport>(pub &'a mut VolumeMedia<T>);

/// AUTH may have published a side without receiving its answer. Keep this across
/// channel replacement; only a complete canonical read of that side settles it.
#[derive(Default)]
pub struct AuthSettlement {
    unknown: [bool; 2],
    reading: Option<(usize, u64, u64, u64, usize, usize)>,
}
impl AuthSettlement {
    pub fn settled(&self) -> bool {
        !self.unknown.iter().any(|unknown| *unknown)
    }
    pub fn rebind(&mut self) {
        self.reading = None;
    }
    pub fn observe(&mut self, request: &[u8], response: Option<&[u8]>) {
        use nieuw_os_settings_volume_example::records;
        let Some(request) = records::parse_request(request) else {
            return;
        };
        let Some(response) = response.and_then(|body| records::parse_reply(body, &request)) else {
            return;
        };
        let side = request.side;
        if response.status == records::UNCERTAIN {
            self.unknown[side] = true;
            self.reading = None;
        } else if request.op == records::OP_READ && response.status == records::DONE {
            let continuation = (
                side,
                request.id,
                request.epoch,
                response.revision,
                response.total,
                request.offset,
            );
            if request.offset == 0 || self.reading == Some(continuation) {
                let next = request.offset + response.data.len();
                if next == response.total {
                    self.unknown[side] = false;
                    self.reading = None;
                } else {
                    self.reading = Some((
                        side,
                        request.id,
                        request.epoch,
                        response.revision,
                        response.total,
                        next,
                    ));
                }
            } else {
                self.reading = None;
            }
        } else {
            self.reading = None;
        }
    }
}
impl<T: Transport> Volume<'_, T> {
    fn object(&self) -> Result<u64, Fault> {
        let object = self.0.object(5);
        (object == (SYSTEM_DOMAIN * volume_core::PER_DOMAIN + 5) as u64)
            .then_some(object)
            .ok_or(Fault::Unavailable)
    }
}
impl<T: Transport> Store for Volume<'_, T> {
    fn load(&mut self, out: &mut [u8; RECORD]) -> Result<u64, Fault> {
        out.fill(0);
        let object = self.object()?;
        let stat = match self.0.client.stat(object) {
            Ok(stat) => stat,
            Err((Status::NotFound, revision)) => {
                blank(out);
                return Ok(revision);
            }
            Err(_) => return Err(Fault::Unavailable),
        };
        if stat.length != RECORD {
            return Err(Fault::Invalid);
        }
        let got = self
            .0
            .client
            .read(object, stat.revision, RECORD, |at, part| {
                out[at..at + part.len()].copy_from_slice(part);
            })
            .map_err(|_| Fault::Unavailable)?;
        if got != RECORD
            || volume_core::checksum_update(volume_core::FNV_OFFSET, out) != stat.content_sum
        {
            return Err(Fault::Invalid);
        }
        validate(out)?;
        Ok(stat.revision)
    }
    fn save(&mut self, expected: u64, bytes: &[u8; RECORD]) -> Result<(), Fault> {
        validate(bytes)?;
        let object = self.object()?;
        let begin = self.0.client.next_request_id();
        let mut begun = false;
        let result =
            self.0
                .client
                .write_reply(object, expected, b"preferences", RECORD, |at, part| {
                    begun = true;
                    part.copy_from_slice(&bytes[at..at + part.len()]);
                });
        let revision = match result {
            Ok(reply) if reply.status == Status::Ok as i32 => reply.revision,
            Ok(reply) if reply.status == Status::Io as i32 => return Err(Fault::Unavailable),
            result => {
                let status = match result {
                    Ok(reply) => Status::from_code(i64::from(reply.status)),
                    Err(status) => status,
                };
                if status == Status::Unknown {
                    return Err(Fault::Unknown);
                }
                let aborted = self.0.client.abort(object, expected, begin).is_ok();
                if begun && !aborted {
                    return Err(Fault::Unknown);
                }
                return Err(match status {
                    Status::Stale => Fault::Stale,
                    Status::Quota | Status::Full => Fault::Full,
                    _ => Fault::Unavailable,
                });
            }
        };
        let mut readback = [0; RECORD];
        let same = expected.checked_add(1) == Some(revision)
            && self.load(&mut readback) == Ok(revision)
            && &readback == bytes;
        readback.fill(0);
        if same {
            Ok(())
        } else {
            Err(Fault::Unknown)
        }
    }
}
#[derive(Clone, Copy)]
struct Transfer {
    op: Op,
    id: u64,
    expected: u64,
    total: usize,
    at: usize,
}
pub struct Session {
    binding: Option<(u64, u64)>,
    last: u64,
    transfer: Option<Transfer>,
    value: [u8; MAX_VALUE],
    record: [u8; RECORD],
    uncertain: bool,
}
impl Session {
    pub const fn new() -> Self {
        Self {
            binding: None,
            last: 0,
            transfer: None,
            value: [0; MAX_VALUE],
            record: [0; RECORD],
            uncertain: false,
        }
    }
    pub fn bind(&mut self, binding: Option<(u64, u64)>) {
        if self.binding != binding {
            self.clear();
            self.last = 0;
            self.binding = binding.filter(|(epoch, user)| *epoch != 0 && *user != 0);
        }
    }
    fn clear(&mut self) {
        self.transfer = None;
        self.value.fill(0);
        self.record.fill(0);
    }
    pub fn handle(
        &mut self,
        store: &mut impl Store,
        request: Request<'_>,
        settled: bool,
    ) -> Result<Answer, Fault> {
        let (epoch, user) = self.binding.ok_or(Fault::Unavailable)?;
        if request.epoch != epoch
            || request.id == 0
            || request.total > MAX_VALUE
            || request.data.len() > DATA
        {
            return Err(Fault::Invalid);
        }
        if !settled {
            self.clear();
            return Err(Fault::Busy);
        }
        let fresh = request.offset == 0 && matches!(request.op, Op::Read | Op::Begin);
        if fresh {
            if request.id <= self.last {
                return Err(Fault::Invalid);
            }
            self.clear();
            self.last = request.id;
            if !request.data.is_empty()
                || request.op == Op::Read && (request.total != 0 || request.expected != 0)
            {
                return Err(Fault::Invalid);
            }
            if request.op == Op::Read {
                if let Err(error) = store
                    .load(&mut self.record)
                    .and_then(|_| validate(&self.record))
                {
                    self.clear();
                    return Err(error);
                }
                self.uncertain = false;
                let (revision, length) = selected(&self.record, user).map_or((0, 0), |at| {
                    let length =
                        u16::from_le_bytes(self.record[at + 16..at + 18].try_into().unwrap())
                            as usize;
                    self.value[..length].copy_from_slice(&self.record[at + 24..at + 24 + length]);
                    (word(&self.record, at + 8), length)
                });
                self.record.fill(0);
                self.transfer = Some(Transfer {
                    op: Op::Read,
                    id: request.id,
                    expected: revision,
                    total: length,
                    at: 0,
                });
            } else {
                if self.uncertain {
                    return Err(Fault::Unknown);
                }
                self.transfer = Some(Transfer {
                    op: Op::Begin,
                    id: request.id,
                    expected: request.expected,
                    total: request.total,
                    at: 0,
                });
                return Ok(Answer::new(0, request.total, true));
            }
        }
        let t = self.transfer.ok_or(Fault::Invalid)?;
        if t.id != request.id
            || (!fresh
                && (t.expected != request.expected
                    || t.total != request.total
                    || t.at != request.offset))
        {
            self.clear();
            return Err(Fault::Invalid);
        }
        match (t.op, request.op) {
            (Op::Read, Op::Read) if request.data.is_empty() => {
                let end = (t.at + DATA).min(t.total);
                let mut answer = Answer::new(t.expected, t.total, false);
                answer.length = end - t.at;
                answer.data[..answer.length].copy_from_slice(&self.value[t.at..end]);
                if end == t.total {
                    self.clear();
                } else {
                    self.transfer = Some(Transfer { at: end, ..t });
                }
                Ok(answer)
            }
            (Op::Begin, Op::Part)
                if !request.data.is_empty() && t.at + request.data.len() <= t.total =>
            {
                self.value[t.at..t.at + request.data.len()].copy_from_slice(request.data);
                self.transfer = Some(Transfer {
                    at: t.at + request.data.len(),
                    ..t
                });
                Ok(Answer::new(0, t.total, true))
            }
            (Op::Begin, Op::Commit) if t.at == t.total && request.data.is_empty() => {
                // Complete reception admits this immutable value once, even on Unknown.
                self.transfer = None;
                let result = (|| {
                    let global = store.load(&mut self.record)?;
                    let revision =
                        update(&mut self.record, user, t.expected, &self.value[..t.total])?;
                    store.save(global, &self.record)?;
                    Ok(Answer::new(revision, t.total, false))
                })();
                if result == Err(Fault::Unknown) {
                    self.uncertain = true;
                }
                self.clear();
                result
            }
            _ => {
                self.clear();
                Err(Fault::Invalid)
            }
        }
    }
}
impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod scrub_tests {
    use super::*;

    struct FilledThenFailed(bool);
    impl Store for FilledThenFailed {
        fn load(&mut self, out: &mut [u8; RECORD]) -> Result<u64, Fault> {
            blank(out);
            update(out, 2, 0, b"other principal canary").unwrap();
            if self.0 {
                Err(Fault::Unavailable)
            } else {
                out[RECORD - 1] = 1;
                Ok(1)
            }
        }
        fn save(&mut self, _: u64, _: &[u8; RECORD]) -> Result<(), Fault> {
            panic!("failed READ must not write")
        }
    }

    #[test]
    fn failed_read_scrubs_filled_aggregate_without_settling_unknown_commit() {
        for load_fails in [false, true] {
            let mut session = Session::new();
            session.bind(Some((2, 1)));
            session.uncertain = true;
            let result = session.handle(
                &mut FilledThenFailed(load_fails),
                Request {
                    op: Op::Read,
                    id: 1,
                    epoch: 2,
                    expected: 0,
                    total: 0,
                    offset: 0,
                    data: &[],
                },
                true,
            );
            assert_eq!(
                result,
                Err(if load_fails {
                    Fault::Unavailable
                } else {
                    Fault::Invalid
                })
            );
            assert!(session.record.iter().all(|b| *b == 0));
            assert!(session.value.iter().all(|b| *b == 0));
            assert!(session.transfer.is_none());
            assert!(
                session.uncertain,
                "failed read cannot settle an unknown commit"
            );
            assert_eq!(session.last, 1, "failed IDs remain consumed");
        }
    }
}
