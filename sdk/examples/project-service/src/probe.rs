//! The TEST client in place of Files. The name says which text belongs to the
//! stored revision, so any boot can check what an earlier boot or a power cut
//! left: revision n is `Saved n` with text n, or `Renamed n` with text n - 1.
use alloc::{format, string::String, vec::Vec};
use byuf_service::wire::{op, part, Header, Listed, Status, DATA, HEADER};

/// First object of the project domain.
pub const OBJECT: u64 = 24;
/// Startup words with the result.
pub const FOUND: u64 = 480;
pub const SAVED: u64 = 488;

pub trait Link {
    /// Send one frame and return its reply. Never repeats a request.
    fn call(&mut self, frame: &[u8]) -> Option<Vec<u8>>;
    fn report(&mut self, word: u64, value: u64);
}

/// More than one frame, and different for every revision.
pub fn text(revision: u64) -> String {
    (0..40)
        .map(|line| {
            format!(
                "Revision {revision}, line {line}: {}\n",
                revision * 7919 + line
            )
        })
        .collect()
}

struct Client<'a, L> {
    link: &'a mut L,
    request: u32,
    handle: u64,
    revision: u64,
}
impl<L: Link> Client<'_, L> {
    /// The reply, or its status. `None` when the reply is missing or malformed.
    fn exact(&mut self, mut h: Header, data: &[u8]) -> Option<Result<(Header, Vec<u8>), u8>> {
        self.request += 1;
        h.request = self.request;
        let reply = self.link.call(&[&h.encode()[..], data].concat())?;
        let (r, body) = Header::decode(&reply)?;
        if (r.op, r.request) != (h.op, h.request) {
            return None;
        }
        if r.status != 0 {
            // A refusal carries nothing but the reason.
            return (reply.len() == HEADER).then_some(Err(r.status));
        }
        Some(Ok((r, body.to_vec())))
    }
    fn call(&mut self, mut h: Header, data: &[u8]) -> Option<Result<(Header, Vec<u8>), u8>> {
        if !matches!(h.op, op::OPEN | op::NEW) {
            (h.handle, h.revision) = (self.handle, self.revision);
        }
        let result = self.exact(h, data)?;
        if let Ok((r, _)) = &result {
            (self.handle, self.revision) = (r.handle, r.revision);
        }
        Some(result)
    }
    fn must(&mut self, h: Header, data: &[u8]) -> Option<(Header, Vec<u8>)> {
        self.call(h, data)?.ok()
    }
    fn save(&mut self, revision: u64) -> Option<()> {
        let data = text(revision);
        for (i, chunk) in data.as_bytes().chunks(DATA).enumerate() {
            let h = Header {
                part: part::MARKDOWN,
                total: data.len() as u32,
                offset: (i * DATA) as u32,
                ..of(op::PUT)
            };
            self.must(h, chunk)?;
        }
        self.name("Saved", revision)
    }
    /// Store what was sent under a name with the new revision.
    fn name(&mut self, word: &str, revision: u64) -> Option<()> {
        self.must(of(op::SAVE), format!("{word} {revision}").as_bytes())?;
        (self.revision == revision).then_some(())
    }
    /// The stored text must be exactly the one that belongs to the name.
    fn check(&mut self) -> Option<()> {
        let (_, listed) = self.exact(at(op::LIST), b"")?.ok()?;
        let (_, name) = Listed::decode(&listed)?;
        let expected = [("Saved", 0), ("Renamed", 1)]
            .iter()
            .find(|(word, _)| name == format!("{word} {}.byuf", self.revision).as_bytes())
            .map(|(_, older)| text(self.revision - older))?;
        let mut all: Vec<u8> = Vec::new();
        loop {
            let h = Header {
                part: part::MARKDOWN,
                offset: all.len() as u32,
                ..of(op::READ)
            };
            let (r, data) = self.must(h, b"")?;
            all.extend(&data);
            if r.total as usize != expected.len() || data.is_empty() || all.len() > expected.len() {
                return None;
            }
            if all.len() == expected.len() {
                return (all == expected.as_bytes()).then_some(());
            }
        }
    }
    fn refused(&mut self, h: Header, status: Status) -> Option<()> {
        (self.exact(h, b"")?.err()? == status as u8).then_some(())
    }
}
fn of(op: u8) -> Header {
    Header {
        op,
        ..Header::default()
    }
}
fn at(op: u8) -> Header {
    Header {
        object: OBJECT,
        ..of(op)
    }
}

/// Values of the status word.
pub const PASSED: u64 = 1;
pub const UNAVAILABLE: u64 = 2;

/// One boot of the probe: its status, or the step that failed.
pub fn run(link: &mut impl Link) -> Result<u64, u64> {
    let mut c = Client {
        link,
        request: 0,
        handle: 0,
        revision: 0,
    };
    match c.call(at(op::OPEN), b"").ok_or(10u64)? {
        Ok(_) => {
            c.link.report(FOUND, c.revision);
            c.check().ok_or(11u64)?;
        }
        Err(status) if status == Status::Missing as u8 => {
            c.must(at(op::NEW), b"Probe").ok_or(12u64)?;
            c.save(1).ok_or(13u64)?;
        }
        // The service runs, but refuses because it has no usable keys.
        Err(status) if status == Status::Unavailable as u8 => return Ok(UNAVAILABLE),
        Err(status) => return Err(100 + u64::from(status)),
    }
    // Only the current handle with the current revision is accepted.
    let current = Header {
        handle: c.handle,
        revision: c.revision,
        part: part::MARKDOWN,
        ..of(op::READ)
    };
    let forged = Header {
        handle: c.handle ^ 1,
        ..current
    };
    c.refused(forged, Status::Stale).ok_or(14u64)?;
    let stale = Header {
        revision: c.revision - 1,
        ..current
    };
    c.refused(stale, Status::Stale).ok_or(15u64)?;
    // Without the trusted shell nobody can approve a restore.
    let restore = Header {
        part: 0,
        op: op::RESTORE,
        version: 1,
        ..current
    };
    c.refused(restore, Status::NotApproved).ok_or(16u64)?;

    let next = c.revision + 1;
    c.save(next).ok_or(17u64)?;
    let next = next + 1;
    c.name("Renamed", next).ok_or(23u64)?;
    c.link.report(SAVED, next);
    c.must(of(op::CLOSE), b"").ok_or(18u64)?;
    c.must(at(op::OPEN), b"").ok_or(19u64)?;
    if c.revision != next {
        return Err(20);
    }
    c.check().ok_or(21u64)?;
    c.must(of(op::CLOSE), b"").ok_or(22u64)?;
    Ok(PASSED)
}
