//! One disk that takes requests only after its identity was checked, at the first start and
//! after each later one.
//!
//! Firmware may have left the controller running, with queues in memory that now belongs to
//! something else. It is therefore stopped with bus mastering off before each start.

#[cfg(not(feature = "look-only"))]
use crate::{access::PAGE_BYTES, Completion, Operation, SECTOR_BYTES};
use crate::{Access, Device, Disk, Error, Identity};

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
    /// where the header of its partition table is. With `look-only` it is empty: no sector is read.
    #[must_use]
    fn expected(&mut self, disk: &Disk, namespace: u32, header: &[u8]) -> bool;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Stopping,
    Starting,
    #[cfg(not(feature = "look-only"))]
    Checking,
    Ready,
    /// Without bus mastering, but its registers still answer.
    #[cfg(feature = "look-only")]
    Failed,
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
        #[cfg(not(feature = "look-only"))]
        if result.is_err() {
            self.close(now_ms);
        }
        #[cfg(feature = "look-only")]
        if result.is_err() && self.phase != Phase::Closed {
            self.fail();
        }
        result
    }

    /// The caller still tells the controller that the power goes off, and then closes it.
    #[cfg(feature = "look-only")]
    fn fail(&mut self) {
        self.phase = Phase::Failed;
        // `close` does this again and says whether it worked.
        let _ = self.host.bus_mastering(false);
    }

    /// The disk, while it takes requests. It can still close itself after a fault: then call
    /// [`Self::restart`]. A controller that tried to reach other memory is closed for good.
    pub fn device(&mut self) -> Option<&mut Device<H::Access>> {
        if self.phase == Phase::Ready && !self.host.contained() {
            // Nothing waits for this controller any more, so the time does not matter.
            #[cfg(not(feature = "look-only"))]
            self.close(self.since);
            #[cfg(feature = "look-only")]
            self.fail();
        }
        self.device.as_mut().filter(|_| self.phase == Phase::Ready)
    }

    /// The controller, also after a failed start, until [`Self::close`]: to ask how far it is
    /// and to stop it in order.
    #[cfg(feature = "look-only")]
    pub fn controller(&mut self) -> Option<&mut Device<H::Access>> {
        self.device.as_mut().filter(|_| self.phase != Phase::Closed)
    }

    /// The result of the request. A controller that tried to reach other memory gives none: the
    /// sectors can be somewhere else than the result says.
    #[cfg(not(feature = "look-only"))]
    pub fn completion(
        &mut self,
        now_ms: u64,
        output: &mut [u8],
    ) -> Result<Option<Completion>, Error> {
        let device = self.device().ok_or(Error::Offline)?;
        let result = device.poll_into(now_ms, output)?;
        if result.is_some() && self.device().is_none() {
            output.fill(0);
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

    /// Closes the disk for good. After the notice of a shutdown the controller stays as it
    /// is: a reset could wake it just before the power goes off.
    pub fn close(&mut self, now_ms: u64) {
        if self.phase == Phase::Closed {
            return;
        }
        self.phase = Phase::Closed;
        // Also without an answer: it may still be saving its own tables.
        let running = |device: &&mut Device<H::Access>| !device.told();
        if let Some(device) = self.device.as_mut().filter(running) {
            device.begin_reset(now_ms);
        }
        self.revoked = self.host.close();
        // Only now: before this the controller could write them again.
        if let Some(device) = self.device.as_mut().filter(|_| self.revoked) {
            device.forget_range();
        }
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

    /// The disk started. It is open when it is still the same one and the expected one.
    fn accept(&mut self, header: &[u8]) -> Result<bool, Error> {
        let device = self.device.as_ref().ok_or(Error::Offline)?;
        let disk = device.disk().ok_or(Error::Offline)?;
        let names = *device.identity().ok_or(Error::Offline)?;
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
        Ok(true)
    }

    fn step(&mut self, now_ms: u64) -> Result<bool, Error> {
        match self.phase {
            Phase::Ready => return Ok(true),
            Phase::Closed => return Err(Error::Offline),
            #[cfg(feature = "look-only")]
            Phase::Failed => return Err(Error::Offline),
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
            #[cfg(feature = "look-only")]
            _ => {
                if device.poll_start(now_ms)? {
                    return self.accept(&[]);
                }
            }
            #[cfg(not(feature = "look-only"))]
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
            #[cfg(not(feature = "look-only"))]
            _ => {
                let mut header = [0; PAGE_BYTES];
                match device.poll_into(now_ms, &mut header)? {
                    None => {}
                    Some(Completion::Success) => {
                        let disk = device.disk().ok_or(Error::Offline)?;
                        return self.accept(&header[..disk.sector_bytes as usize]);
                    }
                    Some(_) => return Err(Error::Io),
                }
            }
        }
        Ok(false)
    }
}
