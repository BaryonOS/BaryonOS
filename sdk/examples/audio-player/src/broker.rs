//! `Sink` over the session audio broker wire, behind a small IPC transport so
//! host tests drive it with a fake broker. The client holds one send right to
//! the broker and nothing else: no AUDIO right, no window, no shared memory.
use crate::wire::{self, MAX_PAYLOAD, MAX_QUEUE_PERIODS, MAX_WRITE, PERIOD_BYTES};
use crate::{Error, Format, Sink};

/// Broker send right in the session bootstrap words; read from there, never
/// from a payload.
// shortcut: slot pending H A-989-c, set when H fixes the bootstrap word
pub const BROKER_BOOTSTRAP_SLOT: Option<usize> = None;

/// The bootstrap slot for the native transport. `NoSys` until H fixes it, so
/// the native player stays unwired rather than reading an arbitrary word.
pub fn broker_slot() -> Result<usize, Error> {
    BROKER_BOOTSTRAP_SLOT.ok_or(Error::NoSys)
}

/// The IPC call failed in the kernel (for example `Error::Kernel(_)` after
/// broker exit). There is no wire status; the adapter maps it to `Io`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallFailed;

/// DRAIN gives up this long after the first DRAIN: a full queue of 10 ms
/// periods, four times over (AUDIO-BROKER-WIRE.md).
pub const DRAIN_BOUND_MS: u64 = MAX_QUEUE_PERIODS as u64 * 10 * 4;

pub trait Transport {
    /// One synchronous call on the broker send right. Writes the reply into
    /// `reply` and returns its length.
    fn call(&mut self, request: &[u8], reply: &mut [u8; MAX_PAYLOAD]) -> Result<usize, CallFailed>;
    /// Give up the CPU between retries.
    fn yield_now(&mut self);
    /// Monotonic milliseconds; only differences are used.
    fn now_ms(&mut self) -> u64;
}

pub struct BrokerSink<T: Transport> {
    transport: T,
    /// A full period is staged after a `Busy` COMMIT: only COMMIT is retried.
    staged: bool,
    /// Set on `Io` or `Revoked`: no further call reaches the broker.
    stopped: bool,
}

impl<T: Transport> BrokerSink<T> {
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            staged: false,
            stopped: false,
        }
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    fn call<R>(
        &mut self,
        request: &[u8],
        decode: impl FnOnce(&[u8]) -> Result<R, Error>,
    ) -> Result<R, Error> {
        if self.stopped {
            return Err(Error::Io);
        }
        let mut reply = [0u8; MAX_PAYLOAD];
        let result = match self.transport.call(request, &mut reply) {
            Ok(len) if len <= MAX_PAYLOAD => decode(&reply[..len]),
            _ => Err(Error::Io),
        };
        if let Err(Error::Io | Error::Revoked) = result {
            self.stopped = true;
        }
        result
    }

    fn stage_and_commit(&mut self, handle: u32, period: &[u8]) -> Result<(), Error> {
        if !self.staged {
            let mut request = [0u8; MAX_PAYLOAD];
            for (index, chunk) in period.chunks(MAX_WRITE).enumerate() {
                let len = wire::write_request(handle, index * MAX_WRITE, chunk, &mut request)?;
                // WRITE is never Busy on the wire: a Busy reply is a protocol error.
                if let Err(error) = self.call(&request[..len], wire::decode_empty) {
                    return Err(self.protocol(error));
                }
            }
            self.staged = true;
        }
        let result = self.call(
            &wire::handle_request(wire::OP_COMMIT, handle),
            wire::decode_commit,
        );
        // The broker keeps the staging only on a Busy COMMIT.
        self.staged = matches!(result, Err(Error::Busy));
        result.map(|_| ())
    }

    /// A Busy where the wire allows none is `Io` and stops the sink.
    fn protocol(&mut self, error: Error) -> Error {
        if error == Error::Busy {
            self.stopped = true;
            return Error::Io;
        }
        error
    }

    fn retry_later(&mut self, result: Result<(), Error>) -> Result<(), Error> {
        if result == Err(Error::Busy) {
            self.transport.yield_now();
        }
        result
    }
}

impl<T: Transport> Sink for BrokerSink<T> {
    type Stream = u32;

    fn open(&mut self, format: Format) -> Result<u32, Error> {
        let Format::S16LeStereo48k = format;
        self.staged = false;
        self.call(&wire::open_request(), wire::decode_open)
            .map(|opened| opened.handle)
    }

    fn period_frames(&self) -> usize {
        usize::from(wire::PERIOD_FRAMES)
    }

    /// Eight WRITEs then one COMMIT. An `Invalid` WRITE or COMMIT discards the
    /// broker's staging; the period restarts at offset 0 once, then `Invalid`
    /// is reported. `Busy` keeps the staging and yields; the player retries.
    fn submit(&mut self, handle: u32, period: &[u8]) -> Result<(), Error> {
        if period.len() != PERIOD_BYTES {
            return Err(Error::Invalid);
        }
        let mut result = self.stage_and_commit(handle, period);
        if result == Err(Error::Invalid) {
            result = self.stage_and_commit(handle, period);
        }
        self.retry_later(result)
    }

    /// Retries `Busy` with a yield between tries until the queue is empty or
    /// [`DRAIN_BOUND_MS`] has passed since the first DRAIN, then `Io`. Never
    /// returns `Busy`, so the player's own retry bound does not apply here.
    fn drain(&mut self, handle: u32) -> Result<(), Error> {
        let start = self.transport.now_ms();
        loop {
            let result = self.call(
                &wire::handle_request(wire::OP_DRAIN, handle),
                wire::decode_empty,
            );
            if result != Err(Error::Busy) {
                return result;
            }
            if self.transport.now_ms().saturating_sub(start) >= DRAIN_BOUND_MS {
                return Err(Error::Io);
            }
            self.transport.yield_now();
        }
    }

    fn close(&mut self, handle: u32) -> Result<(), Error> {
        self.staged = false;
        self.call(
            &wire::handle_request(wire::OP_CLOSE, handle),
            wire::decode_empty,
        )
    }

    fn stat(&mut self, handle: u32) -> Result<u64, Error> {
        self.call(
            &wire::handle_request(wire::OP_STAT, handle),
            wire::decode_stat,
        )
        .map(|stat| u64::from(stat.underruns))
    }
}
