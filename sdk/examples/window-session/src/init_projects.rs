//! Native links of `project_keys`: the volume's second domain, on the link that
//! init keeps for the document apps (`documents`), the Key Service's management
//! ingress and one control endpoint to the project
//! service. A failure makes only projects unavailable. Silence delays the
//! desktop by at most `TICKS` for each exchange.
use super::{
    handle,
    link::{Link, Volume},
    support, try_send,
};
use nieuw_os_sdk_runtime::{native, Received, SendEndpoint, SYSTEM_REPLY_TICKS};
use nieuw_os_window_session::{
    boot::CONTROL,
    project_keys::{commit, restore, Admin, Next},
};
use volume_core::{client::Client, wire as vw};

/// Bound of one exchange, in 100 Hz ticks. The volume answers only after it has
/// read every sector of a blank disk: 30 to 40 s on a slow emulated machine. A save can
/// need three flushes of 30 s.
const TICKS: u64 = SYSTEM_REPLY_TICKS;
/// The last `Next` value, for the kernel's report.
const STATE: u64 = 656;

struct Keys(Link);
impl Admin for Keys {
    fn call(
        &mut self,
        request: &[u8; keyring_core::wire::SIZE],
    ) -> Option<[u8; keyring_core::wire::SIZE]> {
        let number = |body: &[u8; keyring_core::wire::SIZE]| {
            keyring_core::wire::Header::decode(body).map(|header| header.request)
        };
        self.0.exchange(request, number).ok()
    }
}

pub struct Projects {
    service: u64,
    control: SendEndpoint,
    store: Client<Volume>,
    keys: Keys,
    next: Next,
}
impl Projects {
    pub fn start() -> Self {
        let volume = Volume(Link::read(608, vw::TAG, TICKS));
        let mut store = Client::new(volume, support::word(664), 1);
        let mut keys = Keys(Link::read(632, keyring_core::wire::TAG, TICKS));
        let next = restore(&mut store, &mut keys);
        let mut projects = Self {
            service: support::word(592),
            control: SendEndpoint::from_handle(handle(600)),
            store,
            keys,
            next,
        };
        projects.tell(next);
        projects
    }
    /// Takes every message of the project service; `[1]` reports its keys.
    pub fn take(&mut self, message: &Received) -> bool {
        if message.sender() != self.service {
            return false;
        }
        if self.next == Next::Provision && message.tag() == CONTROL && message.payload() == [1] {
            let next = commit(&mut self.store, &mut self.keys);
            self.tell(next);
        }
        true
    }
    /// A service that ended needs no answer. Once its keys are settled, init
    /// gives up the key management link for the rest of the session. The volume link
    /// stays: init ends the rights of document apps and closes the volume with it.
    fn tell(&mut self, next: Next) {
        self.next = next;
        let closed = next == Next::Provision
            || [632, 640].map(|at| native::close(handle(at)).is_ok()) == [true; 2];
        support::put(STATE, if closed { next as u64 } else { u64::MAX });
        let _ = try_send(self.control, &[next as u8]);
    }
}
