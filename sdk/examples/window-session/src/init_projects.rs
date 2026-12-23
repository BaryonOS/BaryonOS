//! Native links of `project_keys`: the volume's second domain, the Key
//! Service's management ingress and one control endpoint to the project
//! service. A failure makes only projects unavailable. Silence delays the
//! desktop by at most `TICKS` for each exchange.
use super::{handle, support, tick, try_send};
use nieuw_os_sdk_runtime::{native, Outgoing, ReceiveEndpoint, Received, SendEndpoint};
use nieuw_os_window_session::{
    boot::CONTROL,
    project_keys::{commit, restore, Admin, Next},
};
use volume_core::{
    client::{Client, Transport},
    wire as vw, Status,
};

/// Bound of one exchange, in 100 Hz ticks. The volume answers only after it has
/// read every sector of a blank disk: 30 to 40 s on a slow emulated machine.
const TICKS: u64 = 6000;
/// The last `Next` value, for the kernel's report.
const STATE: u64 = 656;

struct Link {
    send: SendEndpoint,
    receive: ReceiveEndpoint,
    peer: u64,
    tag: u64,
}
impl Link {
    /// Startup words: send, receive, peer PID.
    fn read(at: u64, tag: u64) -> Self {
        Self {
            send: SendEndpoint::from_handle(handle(at)),
            receive: ReceiveEndpoint::from_handle(handle(at + 8)),
            peer: support::word(at + 16),
            tag,
        }
    }
    /// `Unknown` once the request was queued: it may have been processed.
    fn exchange<const N: usize>(&self, request: &[u8; N]) -> Result<[u8; N], Status> {
        let out = Outgoing::new(self.tag, request).map_err(|_| Status::Protocol)?;
        let start = tick();
        while let Err(error) = native::send(self.send, &out) {
            if !error.is_again() || tick() - start > TICKS {
                return Err(Status::Timeout);
            }
            let _ = native::yield_now();
        }
        loop {
            match native::receive(self.receive) {
                Ok(reply) => {
                    if reply.cap_count() != 0 {
                        let _ = native::close_received_caps(&reply);
                    } else if reply.sender() == self.peer && reply.tag() == self.tag {
                        return reply.payload().try_into().map_err(|_| Status::Unknown);
                    }
                    return Err(Status::Unknown);
                }
                Err(error) if error.is_again() && tick() - start <= TICKS => {
                    let _ = native::yield_now();
                }
                Err(_) => return Err(Status::Unknown),
            }
        }
    }
}
struct Volume(Link);
impl Transport for Volume {
    fn call(&mut self, request: &[u8; vw::SIZE]) -> Result<[u8; vw::SIZE], Status> {
        self.0.exchange(request)
    }
}
struct Keys(Link);
impl Admin for Keys {
    fn call(
        &mut self,
        request: &[u8; keyring_core::wire::SIZE],
    ) -> Option<[u8; keyring_core::wire::SIZE]> {
        self.0.exchange(request).ok()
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
        let mut store = Client::new(Volume(Link::read(608, vw::TAG)), support::word(664), 1);
        let mut keys = Keys(Link::read(632, keyring_core::wire::TAG));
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
    /// gives up the key management and volume links for the rest of the session.
    fn tell(&mut self, next: Next) {
        self.next = next;
        let closed = next == Next::Provision
            || [608, 616, 632, 640].map(|at| native::close(handle(at)).is_ok()) == [true; 4];
        support::put(STATE, if closed { next as u64 } else { u64::MAX });
        let _ = try_send(self.control, &[next as u8]);
    }
}
