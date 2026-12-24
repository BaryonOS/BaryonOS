//! A stand-in for the confined project service. It keeps the wire protocol and
//! the states, without cryptography. `sdk/byuf-service/tests/client.rs` runs
//! the same document session against the real service.
#![allow(dead_code)]
use byuf_client::{
    wire::{ask, op, outcome, state, Header, Listed, Status, DATA, TAG},
    Client,
};
use nieuw_os_sdk_runtime::{
    Error as RuntimeError, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint, Transport,
};
use std::collections::BTreeMap;

pub const SEND_HANDLE: u64 = (1 << 32) | 61;
pub const RECEIVE_HANDLE: u64 = (1 << 32) | 62;
const SERVICE: u64 = 9;

#[derive(Clone, Debug, PartialEq)]
pub struct Stored {
    pub revision: u64,
    pub name: String,
    pub text: Vec<u8>,
    pub trash: bool,
    /// Older versions, newest first.
    pub older: Vec<(u64, Vec<u8>)>,
}
#[derive(Default)]
pub struct Fake {
    pub stored: BTreeMap<u64, Stored>,
    /// The process has ended.
    pub ended: bool,
    /// Every request gets this answer.
    pub refuse: Option<Status>,
    /// Looks for a reply that find nothing, for each SAVE.
    pub delay: usize,
    /// The last question: its version and one of `outcome`.
    pub question: Option<(u64, u8)>,
    waiting: usize,
    open: Option<(u64, u64, Option<String>)>,
    handles: u64,
    staged: Option<Vec<u8>>,
    reply: Option<Vec<u8>>,
}

pub fn client<T: Transport>(transport: T) -> Client<T> {
    client_of(transport, SERVICE)
}

/// As Files makes it while there is no service.
pub fn nobody<T: Transport>(transport: T) -> Client<T> {
    client_of(transport, 0)
}

fn client_of<T: Transport>(transport: T, service: u64) -> Client<T> {
    let handle = |raw| Handle::from_raw(raw).unwrap();
    Client::new(
        transport,
        service,
        SendEndpoint::from_handle(handle(SEND_HANDLE)),
        ReceiveEndpoint::from_handle(handle(RECEIVE_HANDLE)),
        20,
    )
}

impl Fake {
    pub fn add(&mut self, object: u64, name: &str, text: &[u8]) {
        let stored = Stored {
            revision: 1,
            name: name.into(),
            text: text.into(),
            trash: false,
            older: Vec::new(),
        };
        self.stored.insert(object, stored);
    }
    /// A new process. Only what was stored is left.
    pub fn restart(&mut self) {
        *self = Self {
            stored: std::mem::take(&mut self.stored),
            ..Self::default()
        };
    }
    pub fn send(&mut self, out: &Outgoing) -> Result<(), RuntimeError> {
        if self.ended {
            return Err(RuntimeError::Kernel(-10));
        }
        let m = capability_core::Message::decode(out.as_bytes()).unwrap();
        assert_eq!(m.tag, TAG);
        let (h, data) = Header::decode(&m.data[..m.len as usize]).unwrap();
        let result = match self.refuse {
            Some(status) if h.op != op::CLOSE => Err(status),
            _ => self.answer(&h, data),
        };
        let (mut reply, body) = result.unwrap_or_else(|status| {
            let status = status as u8;
            let refused = Header {
                status,
                ..Default::default()
            };
            (refused, Vec::new())
        });
        (reply.op, reply.request) = (h.op, h.request);
        self.waiting = if h.op == op::SAVE { self.delay } else { 0 };
        self.reply = Some([&reply.encode()[..], &body].concat());
        Ok(())
    }
    pub fn receive(&mut self) -> Result<Received, RuntimeError> {
        if self.waiting > 0 {
            self.waiting -= 1;
            return Err(RuntimeError::Kernel(-8));
        }
        let b = self.reply.take().ok_or(RuntimeError::Kernel(-8))?;
        let mut m = capability_core::Message::new();
        (m.sender_pid, m.tag, m.len) = (SERVICE, TAG, b.len() as u32);
        m.data[..b.len()].copy_from_slice(&b);
        Received::from_bytes(m.encode(), b.len() as u64)
    }
    fn issue(&mut self, object: u64, revision: u64, title: Option<String>) -> Header {
        self.handles += 1;
        self.open = Some((object, revision, title));
        Header {
            handle: self.handles,
            revision,
            ..Default::default()
        }
    }
    fn answer(&mut self, h: &Header, data: &[u8]) -> Result<(Header, Vec<u8>), Status> {
        let text = || String::from_utf8(data.to_vec()).unwrap();
        let mut reply = Header::default();
        let at = |s: &mut Self| {
            let found = s.stored.get(&h.object).cloned().ok_or(Status::Missing)?;
            let same = found.revision == h.revision;
            same.then_some(found).ok_or(Status::Stale)
        };
        let recover = h.op == op::ASK && h.part == ask::RECOVER;
        if !recover && matches!(h.op, op::PUT | op::SAVE | op::READ | op::ASK | op::RESTORE) {
            let open = self.open.as_ref().ok_or(Status::Stale)?;
            assert_eq!((h.handle, h.revision), (self.handles, open.1));
        }
        match h.op {
            op::LIST => {
                let Some(s) = self.stored.get(&h.object) else {
                    return Ok((reply, Vec::new()));
                };
                reply.part = if s.trash { state::TRASH } else { state::STORED };
                (reply.revision, reply.version) = (s.revision, s.revision);
                reply.total = s.text.len() as u32;
                let mut listed = Listed::default();
                for (to, from) in listed.retained.iter_mut().zip(&s.older) {
                    *to = from.0;
                }
                let body = [&listed.encode()[..], s.name.as_bytes()].concat();
                return Ok((reply, body));
            }
            op::SEARCH => {
                let s = self.stored.get(&h.object).ok_or(Status::Missing)?;
                if s.text == b"damaged" {
                    return Err(Status::Damaged);
                }
                reply.total = s.text.windows(data.len()).any(|part| part == data).into();
            }
            op::OPEN => {
                assert!(self.open.is_none());
                let s = self.stored.get(&h.object).ok_or(Status::Missing)?;
                reply = self.issue(h.object, s.revision, None);
            }
            op::NEW => {
                assert!(self.open.is_none());
                reply = self.issue(h.object, 0, Some(text()));
            }
            op::READ => {
                let s = &self.stored[&self.open.as_ref().unwrap().0];
                let all = match h.version {
                    0 => &s.text,
                    version => &s.older.iter().find(|v| v.0 == version).unwrap().1,
                };
                if all == b"damaged" {
                    return Err(Status::Damaged);
                }
                if all == b"other layout" {
                    return Err(Status::Unsupported);
                }
                let from = h.offset as usize;
                reply.total = all.len() as u32;
                (reply.handle, reply.revision) = (h.handle, h.revision);
                let end = all.len().min(from + DATA);
                return Ok((reply, all[from..end].to_vec()));
            }
            op::PUT => {
                if h.offset == 0 {
                    self.staged = Some(Vec::new());
                }
                let staged = self.staged.as_mut().unwrap();
                assert_eq!(staged.len(), h.offset as usize);
                staged.extend_from_slice(data);
                (reply.handle, reply.revision) = (h.handle, h.revision);
            }
            op::SAVE => {
                let (object, revision, _) = self.open.take().unwrap();
                // Files always sends the name, and no text when only that changed.
                let text = match self.staged.take() {
                    Some(text) => text,
                    None => self.stored[&object].text.clone(),
                };
                let mut older = Vec::new();
                if let Some(s) = self.stored.get(&object) {
                    older = s.older.clone();
                    older.insert(0, (s.revision, s.text.clone()));
                    older.truncate(2);
                }
                let stored = Stored {
                    older,
                    revision: revision + 1,
                    name: String::from_utf8(data.to_vec()).unwrap(),
                    text,
                    trash: false,
                };
                self.stored.insert(object, stored);
                reply = self.issue(object, revision + 1, None);
            }
            op::ASK => {
                assert_eq!(h.part == ask::EXPORT, h.version == 0);
                if matches!(self.question, Some((_, outcome::WAITING))) {
                    return Err(Status::Busy);
                }
                self.question = Some((h.version, outcome::WAITING));
                reply.total = 7;
            }
            op::ASKED => {
                assert_eq!(h.total, 7);
                reply.part = self.question.unwrap().1;
            }
            op::RESTORE | op::RECOVER => {
                if self.question.take() != Some((h.version, outcome::ALLOWED)) {
                    return Err(Status::NotApproved);
                }
                let object = match h.op {
                    op::RECOVER => h.object,
                    _ => self.open.take().unwrap().0,
                };
                let s = self.stored.get_mut(&object).unwrap();
                if h.op == op::RECOVER && s.text != b"damaged" {
                    return Err(Status::Invalid);
                }
                let old = s.older.iter().find(|v| v.0 == h.version).unwrap().1.clone();
                if old == b"damaged" {
                    return Err(Status::Damaged);
                }
                if old == b"other layout" {
                    return Err(Status::Unsupported);
                }
                let now = std::mem::replace(&mut s.text, old);
                s.older.insert(0, (s.revision, now));
                s.older.truncate(2);
                s.revision += 1;
                let revision = s.revision;
                reply = self.issue(object, revision, None);
            }
            op::CLOSE => self.open = None,
            op::PURGE => {
                at(self)?;
                self.stored.remove(&h.object);
                reply.revision = h.revision + 1;
            }
            op::TRASH | op::UNTRASH => {
                let mut s = at(self)?;
                s.revision += 1;
                s.trash = h.op == op::TRASH;
                reply.revision = s.revision;
                self.stored.insert(h.object, s);
                if h.op == op::UNTRASH {
                    reply = self.issue(h.object, reply.revision, None);
                }
            }
            other => panic!("operation {other}"),
        }
        Ok((reply, Vec::new()))
    }
}
