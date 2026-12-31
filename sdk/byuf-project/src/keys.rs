use baryon_format::{Domain, Envelope, Error, Head, Keyring, Result, Secret};
use nieuw_os_keyring_client::{
    Error as KeyError, KeyIndex, Operation, RecordContext, RecordKind, Reply, Session,
    Status as KeyStatus, Transport,
};
use nieuw_os_keyring_random_client as random;

/// A trusted adapter owns this session exclusively. Never pass the underlying
/// channel to a search worker. Numeric indices cannot grant kernel authority.
pub struct Broker<T: Transport> {
    session: Session<T>,
    domain: u8,
    pub(super) object: u64,
    metadata: KeyIndex,
    content: Option<KeyIndex>,
    search: Option<KeyIndex>,
}
impl<T: Transport> Broker<T> {
    pub fn new(
        session: Session<T>,
        domain: u8,
        object: u64,
        metadata: KeyIndex,
        content: Option<KeyIndex>,
        search: Option<KeyIndex>,
    ) -> Result<Self> {
        let mut broker = Self {
            session,
            domain,
            object,
            metadata,
            content,
            search,
        };
        if content == search || content == Some(metadata) || search == Some(metadata) {
            broker.lock()?;
            return Err(Error::Authorization);
        }
        Ok(broker)
    }
    /// Restrict this broker to another object. Only the trusted owner of the
    /// broker may call this, after it has authorised that object.
    pub fn select(&mut self, object: u64) {
        self.object = object;
    }
    pub(super) fn check_object(&self, object: u64) -> Result<()> {
        if self.object != object {
            return Err(Error::Authorization);
        }
        Ok(())
    }
    pub fn lock(&mut self) -> Result<()> {
        self.content = None;
        self.search = None;
        self.session.close().map_err(|_| Error::Locked)
    }
    /// The key session ended, by `lock` or by a failure. It never opens again.
    pub fn is_closed(&self) -> bool {
        self.session.is_closed()
    }
    pub(super) fn ready(&mut self) -> Result<()> {
        if self.session.is_closed() || self.session.is_uncertain() {
            return Err(Error::Locked);
        }
        let current = self.session.exchange(Operation::Status);
        if matches!(current, Ok(Reply::Status(s)) if s.state == nieuw_os_keyring_client::State::Ready)
        {
            Ok(())
        } else {
            self.lock()?;
            Err(Error::Locked)
        }
    }
    fn index(&self, role: Domain) -> Result<KeyIndex> {
        if self.session.is_closed() {
            return Err(Error::Locked);
        }
        match role {
            Domain::Content => self.content,
            Domain::Metadata => Some(self.metadata),
            Domain::Search => self.search,
        }
        .ok_or(Error::Authorization)
    }
    pub(super) fn permit(&mut self, role: Domain) -> Result<()> {
        self.index(role)?;
        self.ready()
    }
}
impl<T: Transport> Drop for Broker<T> {
    fn drop(&mut self) {
        let _ = self.lock();
    }
}

/// Native entropy must come from the already authorised random service.
/// `Io` means that its rate limit was reached: the caller may try again later.
pub fn fill<T: Transport>(random: &mut random::Session<T>, out: &mut [u8]) -> Result<()> {
    random.begin(out.len()).map_err(|_| Error::Locked)?;
    loop {
        match random.poll().map_err(|_| Error::Locked)? {
            None => continue,
            Some(random::Outcome::Bytes(b)) if b.as_slice().len() == out.len() => {
                out.copy_from_slice(b.as_slice());
                return Ok(());
            }
            // The rate limit ends by itself, so this is not a locked service.
            Some(random::Outcome::Service(random::ServiceStatus::Quota)) => return Err(Error::Io),
            _ => return Err(Error::Locked),
        }
    }
}

type Fill<'a> = &'a mut dyn FnMut(&mut [u8]) -> Result<()>;
pub(super) struct Bound<'a, T: Transport> {
    pub broker: &'a mut Broker<T>,
    pub version: u64,
    pub head: Option<Head>,
    pub rng: Option<Fill<'a>>,
}

impl<T: Transport> Bound<'_, T> {
    fn context(&self, id: &[u8; 16], role: Domain) -> RecordContext {
        RecordContext {
            volume: *id,
            domain: self.broker.domain,
            object: self.broker.object,
            revision: self.version,
            chunk: 0,
            length: 32,
            kind: match role {
                Domain::Content => RecordKind::Content,
                Domain::Metadata => RecordKind::ObjectMetadata,
                Domain::Search => RecordKind::SearchIndex,
            },
            schema: 0x4259,
        }
    }
}
impl<T: Transport> Keyring for Bound<'_, T> {
    fn random(&mut self, out: &mut [u8]) -> Result<()> {
        self.rng.as_mut().ok_or(Error::Locked)?(out)
    }
    fn wrap_new(&mut self, id: &[u8; 16]) -> Result<alloc::vec::Vec<Envelope>> {
        let mut slots = alloc::vec::Vec::with_capacity(3);
        for role in [Domain::Content, Domain::Metadata, Domain::Search] {
            let key = self.broker.index(role)?;
            let context = self.context(id, role);
            let mut secret = Secret::new([0; 32]);
            self.random(&mut *secret)?;
            match self.broker.session.exchange(Operation::SealRecord {
                key,
                context,
                plaintext: &*secret,
            }) {
                Ok(Reply::Sealed(s)) => {
                    slots.push(s.as_bytes().try_into().map_err(|_| Error::Bounds)?)
                }
                _ => return Err(Error::Authorization),
            }
        }
        Ok(slots)
    }
    fn key(&mut self, id: &[u8; 16], env: &[Envelope], role: Domain) -> Result<Secret> {
        let key = self.broker.index(role)?;
        let context = self.context(id, role);
        let [content, metadata, search] = env else {
            return Err(Error::Unsupported);
        };
        let sealed = match role {
            Domain::Content => content,
            Domain::Metadata => metadata,
            Domain::Search => search,
        };
        match self.broker.session.exchange(Operation::UnsealRecord {
            key,
            context,
            sealed,
        }) {
            Ok(Reply::Plaintext(p)) => Ok(Secret::new(
                p.as_bytes().try_into().map_err(|_| Error::Bounds)?,
            )),
            // Only this answer says something about the record. Any other one
            // is about the key service, and the caller can try again.
            Err(KeyError::Service(KeyStatus::Auth)) => Err(Error::Authorization),
            _ => Err(Error::Locked),
        }
    }
    fn current(&self) -> Result<Option<Head>> {
        if self.broker.session.is_closed() {
            return Err(Error::Locked);
        }
        Ok(self.head)
    }
    fn publish(&mut self, old: Option<Head>, new: Head) -> Result<()> {
        if old.is_some() || self.head.is_some() || new.revision != 1 {
            return Err(Error::Stale);
        }
        self.head = Some(new);
        Ok(())
    }
}
