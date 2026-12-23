//! One request at a time from init to another service, over the endpoints on
//! init's startup page. No exchange waits longer than the bound of its link.
//! The document fixture of sdk/examples/volume-docs uses this file too.
use super::{handle, native, support, tick};
use nieuw_os_sdk_runtime::{Outgoing, ReceiveEndpoint, SendEndpoint};
use volume_core::{client::Transport, wire as vw, Status};

pub struct Link {
    pub send: SendEndpoint,
    pub receive: ReceiveEndpoint,
    pub peer: u64,
    pub tag: u64,
    /// Bound of one exchange, in 100 Hz ticks.
    pub ticks: u64,
}
impl Link {
    /// Startup words: send, receive, peer PID.
    pub fn read(at: u64, tag: u64, ticks: u64) -> Self {
        Self {
            send: SendEndpoint::from_handle(handle(at)),
            receive: ReceiveEndpoint::from_handle(handle(at + 8)),
            peer: support::word(at + 16),
            tag,
            ticks,
        }
    }
    /// `Unknown` once the request was queued: it may have been processed.
    /// `number` reads the request number, which an answer repeats.
    pub fn exchange<const N: usize, K: PartialEq>(
        &self,
        request: &[u8; N],
        number: impl Fn(&[u8; N]) -> K,
    ) -> Result<[u8; N], Status> {
        let out = Outgoing::new(self.tag, request).map_err(|_| Status::Protocol)?;
        let start = tick();
        // Answers to earlier requests that came too late. More can follow below.
        while let Ok(late) = native::receive(self.receive) {
            let _ = native::close_received_caps(&late);
            if tick() - start > self.ticks {
                return Err(Status::Timeout);
            }
        }
        while let Err(error) = native::send(self.send, &out) {
            if !error.is_again() || tick() - start > self.ticks {
                return Err(Status::Timeout);
            }
            let _ = native::yield_now();
        }
        loop {
            match native::receive(self.receive) {
                Ok(reply) => {
                    if reply.cap_count() != 0 {
                        let _ = native::close_received_caps(&reply);
                        return Err(Status::Unknown);
                    }
                    if reply.sender() != self.peer || reply.tag() != self.tag {
                        return Err(Status::Unknown);
                    }
                    let body = reply.payload().try_into().map_err(|_| Status::Unknown)?;
                    if number(&body) == number(request) {
                        return Ok(body);
                    }
                }
                Err(error) if error.is_again() => {
                    let _ = native::yield_now();
                }
                Err(_) => return Err(Status::Unknown),
            }
            if tick() - start > self.ticks {
                return Err(Status::Unknown);
            }
        }
    }
}

pub struct Volume(pub Link);
impl Transport for Volume {
    fn call(&mut self, request: &[u8; vw::SIZE]) -> Result<[u8; vw::SIZE], Status> {
        self.0.exchange(request, |body| vw::header(body).request_id)
    }
}
