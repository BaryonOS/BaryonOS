//! Audio player client behind a thin `Sink` adapter. Host model only: no
//! broker wire constants, no device, file or network rights. Only a `Sink`
//! implementation changes when the session audio broker fixes its IPC shape.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

use nieuw_os_audio_clip::{Error as WavError, Wave};

/// The only format the broker accepts; it does not resample or convert.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    S16LeStereo48k,
}

impl Format {
    pub const RATE: u32 = 48_000;
    pub const CHANNELS: u16 = 2;
    pub const FRAME_BYTES: usize = 4;
}

/// Sink errors stay distinct; none of them is ever treated as success.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Denied,
    Revoked,
    Busy,
    Invalid,
    Io,
    NoSys,
}

/// Adapter boundary to the session audio broker.
pub trait Sink {
    type Stream: Copy;
    fn open(&mut self, format: Format) -> Result<Self::Stream, Error>;
    fn period_frames(&self) -> usize;
    /// `period` is exactly `period_frames() * Format::FRAME_BYTES` bytes.
    /// `Busy` means "not accepted, retry"; the caller bounds the retries.
    /// One call per period; how a period is split on the wire is the
    /// adapter's job.
    fn submit(&mut self, stream: Self::Stream, period: &[u8]) -> Result<(), Error>;
    /// `Busy` while queued periods remain; the caller retries with a bound.
    fn drain(&mut self, stream: Self::Stream) -> Result<(), Error>;
    fn close(&mut self, stream: Self::Stream) -> Result<(), Error>;
    /// Underrun count of the open stream.
    fn stat(&mut self, stream: Self::Stream) -> Result<u64, Error>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayError {
    /// Not 48 kHz signed 16-bit stereo PCM.
    Unsupported,
    Wav(WavError),
    Sink(Error),
}

/// `Busy` is retried this many times per period before it is reported.
pub const BUSY_RETRIES: u32 = 8;
/// `drain` returning `Busy` is retried this many times, then reported as `Io`.
/// The adapter blocks or yields inside each call; the player never sleeps.
pub const DRAIN_RETRIES: u32 = 64;
/// Upper bound for the zero-padded final period, kept on the stack.
pub const MAX_PERIOD_FRAMES: usize = 4096;

pub struct Player<'a, S: Sink> {
    sink: S,
    stream: Option<S::Stream>,
    payload: &'a [u8],
    offset: usize,
    /// Read once at open so a changing adapter cannot overrun the pad buffer.
    period_bytes: usize,
}

impl<'a, S: Sink> Player<'a, S> {
    /// Parse and check the WAV, then open one stream.
    pub fn new(mut sink: S, wav: &'a [u8]) -> Result<Self, PlayError> {
        let wave = Wave::parse(wav).map_err(|error| match error {
            WavError::UnsupportedFormat => PlayError::Unsupported,
            other => PlayError::Wav(other),
        })?;
        if wave.sample_rate() != Format::RATE || wave.channels() != Format::CHANNELS {
            return Err(PlayError::Unsupported);
        }
        let payload = data_chunk(wav).ok_or(PlayError::Wav(WavError::Truncated))?;
        let period_frames = sink.period_frames();
        if !(1..=MAX_PERIOD_FRAMES).contains(&period_frames) {
            return Err(PlayError::Sink(Error::Invalid));
        }
        let stream = sink.open(Format::S16LeStereo48k).map_err(PlayError::Sink)?;
        Ok(Self {
            sink,
            stream: Some(stream),
            payload,
            offset: 0,
            period_bytes: period_frames * Format::FRAME_BYTES,
        })
    }

    /// Submit one period. Returns `Ok(true)` while more periods remain; after
    /// the last period it drains and closes and returns `Ok(false)`. On any
    /// error the player is finished and makes no further submit.
    pub fn step(&mut self) -> Result<bool, PlayError> {
        let Some(stream) = self.stream else {
            return Ok(false);
        };
        let result = self.submit_next(stream);
        if result.is_ok() && self.offset < self.payload.len() {
            return Ok(true);
        }
        self.stream = None;
        let result = result.and_then(|()| self.drain(stream));
        // Revoked/Denied: the stream is gone, so make no further call at all.
        // Otherwise always close; the first error is the one reported.
        let result = match result {
            Err(Error::Revoked | Error::Denied) => result,
            _ => result.and(self.sink.close(stream)),
        };
        result.map(|()| false).map_err(PlayError::Sink)
    }

    /// Play to the end.
    pub fn play(&mut self) -> Result<(), PlayError> {
        while self.step()? {}
        Ok(())
    }

    /// Stop at the current period boundary: close without draining.
    pub fn stop(&mut self) -> Result<(), PlayError> {
        match self.stream.take() {
            Some(stream) => self.sink.close(stream).map_err(PlayError::Sink),
            None => Ok(()),
        }
    }

    pub fn underruns(&mut self) -> Result<u64, PlayError> {
        let stream = self.stream.ok_or(PlayError::Sink(Error::Invalid))?;
        self.sink.stat(stream).map_err(PlayError::Sink)
    }

    pub fn sink(&self) -> &S {
        &self.sink
    }

    /// `Busy` means the queue is not empty yet; past the bound it is an `Io`
    /// failure, not success.
    fn drain(&mut self, stream: S::Stream) -> Result<(), Error> {
        for _ in 0..=DRAIN_RETRIES {
            match self.sink.drain(stream) {
                Err(Error::Busy) => {}
                result => return result,
            }
        }
        Err(Error::Io)
    }

    fn submit_next(&mut self, stream: S::Stream) -> Result<(), Error> {
        if self.offset == self.payload.len() {
            return Ok(()); // empty data chunk: nothing to submit
        }
        let period_bytes = self.period_bytes;
        let rest = &self.payload[self.offset..];
        let mut padded = [0u8; MAX_PERIOD_FRAMES * Format::FRAME_BYTES];
        let period = if rest.len() >= period_bytes {
            &rest[..period_bytes]
        } else {
            padded[..rest.len()].copy_from_slice(rest);
            &padded[..period_bytes]
        };
        let mut retries = 0;
        loop {
            match self.sink.submit(stream, period) {
                Err(Error::Busy) if retries < BUSY_RETRIES => retries += 1,
                result => break result?,
            }
        }
        self.offset += period_bytes.min(rest.len());
        Ok(())
    }
}

// shortcut: audio-clip keeps the validated data slice private; replace this
// walk with `Wave::samples()` once audio-clip exposes it. Runs only after
// `Wave::parse` validated every chunk bound, so it cannot read out of range.
fn data_chunk(wav: &[u8]) -> Option<&[u8]> {
    let mut at = 12usize;
    loop {
        let header = wav.get(at..at.checked_add(8)?)?;
        let length = usize::try_from(u32::from_le_bytes(header[4..8].try_into().ok()?)).ok()?;
        let body = at + 8;
        let end = body.checked_add(length)?;
        if &header[..4] == b"data" {
            return wav.get(body..end);
        }
        at = end.checked_add(length & 1)?;
    }
}
