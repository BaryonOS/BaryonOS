//! One disk that takes requests only after its identity was checked, at the first start and
//! after each later one.
//!
//! Firmware may have left the controller running, with queues in memory that now belongs to
//! something else. It is therefore stopped with bus mastering off before each start.

use crate::access::PAGE_BYTES;
use crate::{Access, Completion, Device, Disk, Error, Identity, Operation, State, SECTOR_BYTES};

/// What only the kernel can do, and what only it knows.
pub trait Host {
    /// Registers and DMA pages of the controller.
    type Access: Access;
    /// The registers and pages of this disk. An earlier value is no longer used when this is
    /// called: the controller confirmed its stop, or this is the first call.
    fn access(&mut self) -> Self::Access;
    /// Lets the controller reach memory, or stops that, for it and every bridge above it.
    /// `false`: that did not work.
    #[must_use]
    fn bus_mastering(&mut self, on: bool) -> bool;
    /// `false`: the controller tried to reach memory that is not its own, or that is unknown.
    /// The answer stays `false` from then on.
    #[must_use]
    fn contained(&mut self) -> bool;
    /// Takes DMA and the registers away from the controller for good. The pages stay
    /// reserved until the computer restarts. `false`: it may still reach memory.
    #[must_use]
    fn close(&mut self) -> bool;
    /// This is the disk that the kernel looks for. `header` is the second sector of the disk,
    /// where the header of its partition table is.
    #[must_use]
    fn expected(&mut self, disk: &Disk, namespace: u32, header: &[u8]) -> bool;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Stopping,
    Starting,
    Checking,
    Ready,
    Closed,
}

/// A disk that is open only while it is the expected one.
pub struct Guarded<H: Host> {
    host: H,
    device: Option<Device<H::Access>>,
    phase: Phase,
    since: u64,
    limit_ms: u64,
    revoked: bool,
    rejected_sector_bytes: Option<u32>,
    /// Names from the first start.
    names: Option<Identity>,
}

impl<H: Host> Guarded<H> {
    /// Nothing is sent before the first [`Self::poll`]. Each start may take `limit_ms`, also
    /// when the controller asks for more.
    pub fn new(host: H, now_ms: u64, limit_ms: u64) -> Self {
        Self {
            host,
            device: None,
            phase: Phase::Stopping,
            since: now_ms,
            limit_ms,
            revoked: false,
            rejected_sector_bytes: None,
            names: None,
        }
    }

    /// One step of the start. `true`: the disk is the expected one and takes requests. After
    /// an error it is closed for good.
    pub fn poll(&mut self, now_ms: u64) -> Result<bool, Error> {
        let result = self.step(now_ms);
        if result.is_err() {
            self.close(now_ms);
        }
        result
    }

    /// The disk, while it takes requests. It can still close itself after a fault: then call
    /// [`Self::restart`]. A controller that tried to reach other memory is closed for good.
    pub fn device(&mut self) -> Option<&mut Device<H::Access>> {
        if self.phase == Phase::Ready && !self.host.contained() {
            // Nothing waits for this controller any more, so the time does not matter.
            self.close(self.since);
        }
        self.device.as_mut().filter(|_| self.phase == Phase::Ready)
    }

    /// The result of the request. A controller that tried to reach other memory gives none: the
    /// sectors can be somewhere else than the result says.
    pub fn completion(
        &mut self,
        now_ms: u64,
        output: &mut [u8],
    ) -> Result<Option<Completion>, Error> {
        let device = self.device().ok_or(Error::Offline)?;
        let result = device.poll_into(now_ms, output)?;
        if result.is_some() && self.device().is_none() {
            return Err(Error::Io);
        }
        Ok(result)
    }

    /// Stops the controller and starts it again. A request that was with the controller has
    /// an unknown result. A closed disk stays closed.
    pub fn restart(&mut self, now_ms: u64) {
        if self.phase == Phase::Closed {
            return;
        }
        self.phase = Phase::Stopping;
        self.since = now_ms;
        if let Some(device) = &mut self.device {
            device.begin_reset(now_ms);
        }
        if !self.host.bus_mastering(false) {
            self.close(now_ms);
        }
    }

    /// Closes the disk for good. After an orderly shutdown the controller stays as it is: a
    /// reset could wake it just before the power goes off.
    pub fn close(&mut self, now_ms: u64) {
        if self.phase == Phase::Closed {
            return;
        }
        self.phase = Phase::Closed;
        let running = |device: &&mut Device<H::Access>| device.state != State::Halted;
        if let Some(device) = self.device.as_mut().filter(running) {
            device.begin_reset(now_ms);
        }
        self.revoked = self.host.close();
    }

    /// The disk is closed, and the controller and every bridge above it read back as closed. A
    /// controller that lies about that is not detected.
    pub fn revoked(&self) -> bool {
        self.revoked
    }

    /// Geometry for a refusal message only. A failed close must still stop the boot.
    pub fn rejected_sector_bytes(&self) -> Option<u32> {
        self.rejected_sector_bytes.filter(|_| self.revoked)
    }

    fn step(&mut self, now_ms: u64) -> Result<bool, Error> {
        match self.phase {
            Phase::Ready => return Ok(true),
            Phase::Closed => return Err(Error::Offline),
            _ if now_ms.saturating_sub(self.since) >= self.limit_ms => return Err(Error::Timeout),
            _ if !self.host.contained() => return Err(Error::Io),
            _ => {}
        }
        let Some(device) = &mut self.device else {
            if !self.host.bus_mastering(false) {
                return Err(Error::Io);
            }
            let mut device = Device::start(self.host.access(), now_ms)?;
            device.begin_reset(now_ms);
            self.device = Some(device);
            return Ok(false);
        };
        match self.phase {
            Phase::Stopping => {
                if device.poll_reset(now_ms)? {
                    *device = Device::start(self.host.access(), now_ms)?;
                    if !self.host.bus_mastering(true) {
                        return Err(Error::Io);
                    }
                    self.phase = Phase::Starting;
                }
            }
            Phase::Starting => {
                if device.poll_start(now_ms)? {
                    let disk = device.disk().ok_or(Error::Offline)?;
                    let length = u64::from(disk.sector_bytes);
                    let header = Operation::Read {
                        sector: length / SECTOR_BYTES as u64,
                        offset: 0,
                        length,
                    };
                    device.submit(header, None, now_ms)?;
                    self.phase = Phase::Checking;
                }
            }
            _ => {
                let mut header = [0; PAGE_BYTES];
                match device.poll_into(now_ms, &mut header)? {
                    None => {}
                    Some(Completion::Success) => {
                        let disk = device.disk().ok_or(Error::Offline)?;
                        let names = *device.identity().ok_or(Error::Offline)?;
                        let header = &header[..disk.sector_bytes as usize];
                        if *self.names.get_or_insert(names) != names {
                            return Err(Error::Invalid);
                        }
                        if !self.host.contained() {
                            return Err(Error::Io);
                        }
                        if !self.host.expected(&disk, device.namespace(), header) {
                            self.rejected_sector_bytes = Some(disk.sector_bytes);
                            return Err(Error::Invalid);
                        }
                        self.phase = Phase::Ready;
                        return Ok(true);
                    }
                    Some(_) => return Err(Error::Io),
                }
            }
        }
        Ok(false)
    }
}
