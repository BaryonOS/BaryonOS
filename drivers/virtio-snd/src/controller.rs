//! Access-generic extraction of the existing kernel-only polling virtio-snd transport.
//!
//! Numeric regions and Pool describe shape, never PCI/MMIO/DMA authority. The trusted
//! caller supplies the same validated function, mapped capability regions and six
//! exclusively owned, permanently pinned pages as the kernel fixture. No capture is
//! enabled. This module does not establish DMA isolation or physical-device support.
use crate::{
    negotiate_features, pcm,
    queue::{
        self, Chain, FenceStep, Pool, Ring, ACTIVE, AVAIL_NO_INTERRUPT, EVENT_BUFFERS,
        FIXTURE_PERIODS, FIXTURE_PERIOD_BYTES, QUEUES, QUEUE_SIZE, RXQ, STATUS_ACKNOWLEDGE,
        STATUS_DRIVER, STATUS_DRIVER_OK, STATUS_FAILED, STATUS_FEATURES_OK, STATUS_LIVE,
    },
    Config, Error as CodecError, MAX_RESPONSE_BYTES,
};
use core::{hint::spin_loop, mem::ManuallyDrop};

/// The two ordering operations used by the original transport.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Barrier {
    Acquire,
    SeqCst,
}

/// Trusted adapter bound to one previously authorized PCI function and pinned pool.
/// MMIO and DMA methods must be volatile, bounded to those mappings and serialized.
/// `ticks` is monotonic, advancing even in polling loops. `used_snapshot` must read
/// through the independent supervisor RO/NX alias, never through the writable pool
/// alias. Barriers must implement the indicated memory and device ordering.
/// All six pool pages remain pinned on every error and after Controller Drop;
/// dropping this adapter must not release them. The controller exposes no Access.
pub trait Access {
    fn pci_command(&mut self) -> Result<u16, Fault>;
    fn pci_write_command(&mut self, value: u16) -> Result<(), Fault>;
    fn read8(&self, address: u64) -> u8;
    fn read16(&self, address: u64) -> u16;
    fn read32(&self, address: u64) -> u32;
    fn write8(&self, address: u64, value: u8);
    fn write16(&self, address: u64, value: u16);
    fn write32(&self, address: u64, value: u32);
    fn dma_read8(&self, address: u64) -> u8;
    fn dma_read16(&self, address: u64) -> u16;
    fn dma_read32(&self, address: u64) -> u32;
    fn dma_write8(&self, address: u64, value: u8);
    fn dma_write16(&self, address: u64, value: u16);
    fn dma_write32(&self, address: u64, value: u32);
    fn dma_write64(&self, address: u64, value: u64);
    fn barrier(&self, ordering: Barrier);
    fn ticks(&self) -> u64;
    fn used_snapshot(&self, used_page: u64, offsets: [u64; 3]) -> [u16; 3];
    fn trace(&self, _bytes: &[u8]) {}
    fn trace_decimal(&self, _value: u64) {}
    fn trace_hex(&self, _label: &[u8], _value: u64) {}
}

/// Mapped capability region; this shape is not a mapping or device grant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Region {
    pub base: u64,
    pub length: u32,
}
/// Caller converts the exact previously validated same-BAR capabilities to mapped bases.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Regions {
    pub common: Region,
    pub notify: Region,
    pub device: Region,
    pub notify_multiplier: u32,
}
impl Region {
    fn valid(self, width: u64, minimum: u32) -> bool {
        self.base != 0
            && self.base.is_multiple_of(width)
            && self.length >= minimum
            && self.base.checked_add(u64::from(self.length)).is_some()
    }
    fn at(self, offset: u32, width: u32) -> u64 {
        assert!(
            offset.is_multiple_of(width)
                && offset
                    .checked_add(width)
                    .is_some_and(|end| end <= self.length),
            "virtio-snd MMIO access outside capability region"
        );
        self.base + u64::from(offset)
    }
    fn r8(self, access: &impl Access, offset: u32) -> u8 {
        access.read8(self.at(offset, 1))
    }
    fn r16(self, access: &impl Access, offset: u32) -> u16 {
        access.read16(self.at(offset, 2))
    }
    fn r32(self, access: &impl Access, offset: u32) -> u32 {
        access.read32(self.at(offset, 4))
    }
    fn w8(self, access: &impl Access, offset: u32, value: u8) {
        access.write8(self.at(offset, 1), value)
    }
    fn w16(self, access: &impl Access, offset: u32, value: u16) {
        access.write16(self.at(offset, 2), value)
    }
    fn w32(self, access: &impl Access, offset: u32, value: u32) {
        access.write32(self.at(offset, 4), value)
    }
}

const IO: u16 = 1;
const MEMORY: u16 = 2;
const BUS_MASTER: u16 = 4;
const INT_DISABLE: u16 = 1 << 10;
const NO_VECTOR: u16 = 0xffff;
// struct virtio_pci_common_cfg (§4.1.4.3).
const DEVICE_FEATURE_SELECT: u32 = 0x00;
const DEVICE_FEATURE: u32 = 0x04;
const DRIVER_FEATURE_SELECT: u32 = 0x08;
const DRIVER_FEATURE: u32 = 0x0c;
const CONFIG_MSIX_VECTOR: u32 = 0x10;
const NUM_QUEUES: u32 = 0x12;
const DEVICE_STATUS: u32 = 0x14;
const CONFIG_GENERATION: u32 = 0x15;
const QUEUE_SELECT: u32 = 0x16;
const QUEUE_SIZE_REG: u32 = 0x18;
const QUEUE_MSIX_VECTOR: u32 = 0x1a;
const QUEUE_ENABLE: u32 = 0x1c;
const QUEUE_NOTIFY_OFF: u32 = 0x1e;
const QUEUE_DESC: u32 = 0x20;
const QUEUE_DRIVER: u32 = 0x28;
const QUEUE_DEVICE: u32 = 0x30;
// Ring indices into `ACTIVE`.
const CONTROL: usize = 0;
const EVENTS: usize = 1;
const TX: usize = 2;
// Deadlines in milliseconds of the PIT-calibrated TSC (virtual time under
// `-icount`). The drain lets QEMU's audio timer write the accepted samples.
const RESET_MS: u64 = 100;
const CONTROL_MS: u64 = 200;
const STABLE_MS: u64 = 50;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fault {
    Pci,
    Profile,
    Mapping,
    Timeout(&'static [u8]),
    Status(u8),
    State,
    Queue(queue::Error),
    Pcm(pcm::Error),
    Codec,
    TxIo,
    Quarantined,
}

impl Fault {
    pub fn code(self) -> &'static [u8] {
        match self {
            Self::Pci => b"PCI",
            Self::Profile => b"PROFILE",
            Self::Mapping => b"MAPPING",
            Self::Timeout(what) => what,
            Self::Status(_) => b"DEVICE_STATUS",
            Self::State => b"STATE",
            Self::Queue(error) if error.requires_fence() => b"USED_RING_VIOLATION",
            Self::Queue(_) => b"QUEUE",
            Self::Pcm(error) if error.requires_fence() => b"PCM_VIOLATION",
            Self::Pcm(_) => b"PCM",
            Self::Codec => b"CODEC",
            Self::TxIo => b"TX_IO_ERROR",
            Self::Quarantined => b"QUARANTINED",
        }
    }
}

impl From<queue::Error> for Fault {
    fn from(error: queue::Error) -> Self {
        Self::Queue(error)
    }
}
impl From<pcm::Error> for Fault {
    fn from(error: pcm::Error) -> Self {
        Self::Pcm(error)
    }
}
impl From<CodecError> for Fault {
    fn from(_: CodecError) -> Self {
        Self::Codec
    }
}

#[derive(Clone, Copy)]
struct Dma {
    pages: [u64; Pool::PAGES],
}
impl Dma {
    fn check(self, address: u64, width: u64) -> u64 {
        assert!(
            address.is_multiple_of(width)
                && self.pages.iter().any(|page| {
                    *page <= address
                        && address
                            .checked_add(width)
                            .is_some_and(|end| end <= *page + queue::PAGE)
                }),
            "virtio-snd DMA access outside pinned pool"
        );
        address
    }
    fn r8(self, access: &impl Access, address: u64) -> u8 {
        access.dma_read8(self.check(address, 1))
    }
    fn r16(self, access: &impl Access, address: u64) -> u16 {
        access.dma_read16(self.check(address, 2))
    }
    fn r32(self, access: &impl Access, address: u64) -> u32 {
        access.dma_read32(self.check(address, 4))
    }
    fn w8(self, access: &impl Access, address: u64, value: u8) {
        access.dma_write8(self.check(address, 1), value)
    }
    fn w16(self, access: &impl Access, address: u64, value: u16) {
        access.dma_write16(self.check(address, 2), value)
    }
    fn w32(self, access: &impl Access, address: u64, value: u32) {
        access.dma_write32(self.check(address, 4), value)
    }
    fn w64(self, access: &impl Access, address: u64, value: u64) {
        access.dma_write64(self.check(address, 8), value)
    }
}

/// Polling executor. Access is deliberately retained, including when this object is
/// dropped; no reset/error/Drop path frees or hands back any of the six DMA pages.
pub struct Controller<A: Access> {
    access: ManuallyDrop<A>,
    common: Region,
    device_config: Region,
    notify_window: Region,
    notify_multiplier: u32,
    notify: [u32; 3],
    pool: Pool,
    dma: Dma,
    rings: [Ring; 3],
    life: queue::Lifecycle,
    config: Option<Config>,
    ticks_per_ms: u64,
    budget: pcm::EventBudget,
}
impl<A: Access> Controller<A> {
    /// I/O-free numeric validation only. The adapter is retained before validation;
    /// no constructor error or later Drop implicitly releases it or any page pin.
    pub fn new(access: A, regions: Regions, pool: Pool, ticks_per_ms: u64) -> Result<Self, Fault> {
        let access = ManuallyDrop::new(access);
        if ticks_per_ms == 0
            || !regions.common.valid(4, 0x38)
            || !regions.notify.valid(2, 2)
            || !regions.device.valid(4, queue::CONFIG_BYTES as u32)
        {
            return Err(Fault::Profile);
        }
        Ok(Self {
            access,
            common: regions.common,
            device_config: regions.device,
            notify_window: regions.notify,
            notify_multiplier: regions.notify_multiplier,
            notify: [0; 3],
            pool,
            dma: Dma {
                pages: pool.pages(),
            },
            rings: [Ring::new(); 3],
            life: queue::Lifecycle::new(),
            config: None,
            ticks_per_ms,
            budget: pcm::EventBudget::new(),
        })
    }
    pub const fn pool(&self) -> Pool {
        self.pool
    }
    pub const fn rings(&self) -> &[Ring; 3] {
        &self.rings
    }
    pub const fn life(&self) -> &queue::Lifecycle {
        &self.life
    }
    pub fn invalid_events(&self) -> u32 {
        self.budget.invalid()
    }
    pub fn deadline_after(&self, ms: u64) -> u64 {
        self.access
            .ticks()
            .saturating_add(ms.saturating_mul(self.ticks_per_ms))
    }
    pub fn deadline_passed(&self, deadline: u64) -> bool {
        self.access.ticks() >= deadline
    }
    fn decimal(&self, label: &[u8], value: u64, suffix: &[u8]) {
        self.access.trace(label);
        self.access.trace_decimal(value);
        self.access.trace(suffix);
    }
    fn set_command(&mut self, value: u16) -> Result<(), Fault> {
        self.access.pci_write_command(value)?;
        if self.access.pci_command()? & (IO | MEMORY | BUS_MASTER | INT_DISABLE) != value {
            return Err(Fault::Pci);
        }
        Ok(())
    }
    fn bus_master(&mut self) -> bool {
        self.access
            .pci_command()
            .map_or(true, |command| command & BUS_MASTER != 0)
    }
    fn used_snapshot(&self) -> [u16; 3] {
        let offsets =
            ACTIVE.map(|queue| Pool::used_index_offset(queue).expect("fixed active queue"));
        self.access.barrier(Barrier::SeqCst);
        let used = self.access.used_snapshot(self.pool.used_page(), offsets);
        self.access.barrier(Barrier::SeqCst);
        used
    }
    pub fn status(&self) -> u8 {
        self.common.r8(&*self.access, DEVICE_STATUS)
    }

    fn set_status(&self, value: u8) -> Result<(), Fault> {
        self.common.w8(&*self.access, DEVICE_STATUS, value);
        let status = self.status();
        if status != value {
            return Err(Fault::Status(status));
        }
        Ok(())
    }

    fn select(&self, queue: u16) -> Result<(), Fault> {
        self.common.w16(&*self.access, QUEUE_SELECT, queue);
        if self.common.r16(&*self.access, QUEUE_SELECT) != queue {
            return Err(Fault::Profile);
        }
        Ok(())
    }

    fn write_address(&self, register: u32, address: u64) -> Result<(), Fault> {
        self.common.w32(&*self.access, register, address as u32);
        self.common
            .w32(&*self.access, register + 4, (address >> 32) as u32);
        let read = u64::from(self.common.r32(&*self.access, register))
            | u64::from(self.common.r32(&*self.access, register + 4)) << 32;
        if read != address {
            return Err(Fault::Profile);
        }
        Ok(())
    }

    /// Zeroes every pool page. Only called with the device reset (status 0
    /// read back) and bus mastering off, so no DMA can race the clearing.
    fn clear_pool(&self) {
        for page in self.pool.pages() {
            for offset in (0..queue::PAGE).step_by(8) {
                self.dma.w64(&*self.access, page + offset, 0);
            }
        }
        self.access.barrier(Barrier::SeqCst);
    }

    /// §3.1.1 and §5.14.5. `Ok(false)`: the device offered a feature set the
    /// policy refuses (F2); it stays offline without bus mastering.
    pub fn initialize(&mut self) -> Result<bool, Fault> {
        // Local guard, not call order: Offline and no control or TX request
        // outstanding, so the ring reset below never forgets a live request.
        if self
            .life
            .check_initialize(&self.rings[CONTROL], &self.rings[TX])
            .is_err()
        {
            return Err(Fault::State);
        }
        self.set_command(MEMORY | INT_DISABLE)?;
        self.common.w8(&*self.access, DEVICE_STATUS, 0);
        let deadline = self.deadline_after(RESET_MS);
        while self.status() != 0 {
            if self.deadline_passed(deadline) {
                return Err(Fault::Timeout(b"RESET"));
            }
            spin_loop();
        }
        self.clear_pool();
        self.rings = [Ring::new(); 3];
        self.notify = [0; 3];
        self.config = None;
        self.set_status(STATUS_ACKNOWLEDGE)?;
        self.set_status(STATUS_ACKNOWLEDGE | STATUS_DRIVER)?;
        self.common.w32(&*self.access, DEVICE_FEATURE_SELECT, 0);
        let low = self.common.r32(&*self.access, DEVICE_FEATURE);
        self.common.w32(&*self.access, DEVICE_FEATURE_SELECT, 1);
        let high = self.common.r32(&*self.access, DEVICE_FEATURE);
        let offered = u64::from(low) | u64::from(high) << 32;
        self.access.trace_hex(b"SND:FEATURES:", offered);
        let Ok(negotiated) = negotiate_features(offered) else {
            self.refuse_features()?;
            return Ok(false);
        };
        self.access
            .trace_hex(b"SND:DRIVER_FEATURES:", negotiated.bits());
        self.common.w32(&*self.access, DRIVER_FEATURE_SELECT, 0);
        self.common
            .w32(&*self.access, DRIVER_FEATURE, negotiated.bits() as u32);
        self.common.w32(&*self.access, DRIVER_FEATURE_SELECT, 1);
        self.common.w32(
            &*self.access,
            DRIVER_FEATURE,
            (negotiated.bits() >> 32) as u32,
        );
        self.set_status(STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK)?;
        if self.common.r16(&*self.access, NUM_QUEUES) != QUEUES {
            return Err(Fault::Profile);
        }
        let device = self.device_config;
        let common = self.common;
        let bytes = queue::stable_config(
            || {
                let before = common.r8(&*self.access, CONFIG_GENERATION);
                let mut bytes = [0u8; queue::CONFIG_BYTES];
                for (index, chunk) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    *chunk = device.r32(&*self.access, index as u32 * 4).to_le_bytes();
                }
                (before, bytes, common.r8(&*self.access, CONFIG_GENERATION))
            },
            16,
        )?;
        let config = Config::parse(negotiated, &bytes)?;
        self.decimal(b"SND:CONFIG:JACKS=", config.jacks().into(), b"");
        self.decimal(b":STREAMS=", config.streams().into(), b"");
        self.decimal(b":CHMAPS=", config.chmaps().into(), b"\n");
        self.config = Some(config);
        for (index, queue) in ACTIVE.into_iter().enumerate() {
            self.setup_queue(index, queue)?;
        }
        // B5: the capture queue is never enabled and never gets a buffer.
        self.select(RXQ)?;
        self.common.w16(&*self.access, QUEUE_MSIX_VECTOR, NO_VECTOR);
        if self.common.r16(&*self.access, QUEUE_ENABLE) != 0
            || self.common.r16(&*self.access, QUEUE_MSIX_VECTOR) != NO_VECTOR
        {
            return Err(Fault::Profile);
        }
        self.access.trace(b"SND:RXQ:DISABLED\n");
        self.common
            .w16(&*self.access, CONFIG_MSIX_VECTOR, NO_VECTOR);
        if self.common.r16(&*self.access, CONFIG_MSIX_VECTOR) != NO_VECTOR {
            return Err(Fault::Profile);
        }
        // Population before DRIVER_OK (§3.1.1 step 7). Bus mastering is still
        // off and nothing is notified, so the device cannot touch them yet.
        for buffer in 0..EVENT_BUFFERS {
            let chain = queue::event_chain(&self.pool, buffer)?;
            self.place(EVENTS, &chain)?;
        }
        self.access.barrier(Barrier::SeqCst);
        // Bus mastering only right before DRIVER_OK; both read back.
        self.set_command(MEMORY | BUS_MASTER | INT_DISABLE)?;
        self.set_status(STATUS_LIVE)?;
        self.life.go_live()?;
        self.notify(EVENTS)?;
        self.decimal(b"SND:DRIVER_OK:EPOCH=", self.life.epoch(), b"\n");
        Ok(true)
    }

    /// F2: refuse without DRIVER_OK; bus mastering was never enabled.
    fn refuse_features(&mut self) -> Result<(), Fault> {
        self.common.w8(
            &*self.access,
            DEVICE_STATUS,
            STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FAILED,
        );
        let status = self.status();
        if self.bus_master() || status & STATUS_DRIVER_OK != 0 {
            return Err(Fault::Status(status));
        }
        self.access
            .trace(b"SND:OFFLINE:FEATURES\nSND:OFFLINE:BUS_MASTER=0:DRIVER_OK=0\n");
        self.common.w8(&*self.access, DEVICE_STATUS, 0);
        let deadline = self.deadline_after(RESET_MS);
        while self.status() != 0 {
            if self.deadline_passed(deadline) {
                return Err(Fault::Timeout(b"RESET"));
            }
            spin_loop();
        }
        Ok(())
    }

    fn setup_queue(&mut self, index: usize, queue: u16) -> Result<(), Fault> {
        self.select(queue)?;
        if self.common.r16(&*self.access, QUEUE_SIZE_REG) < QUEUE_SIZE
            || self.common.r16(&*self.access, QUEUE_ENABLE) != 0
        {
            return Err(Fault::Profile);
        }
        self.common.w16(&*self.access, QUEUE_SIZE_REG, QUEUE_SIZE);
        self.common.w16(&*self.access, QUEUE_MSIX_VECTOR, NO_VECTOR);
        if self.common.r16(&*self.access, QUEUE_SIZE_REG) != QUEUE_SIZE
            || self.common.r16(&*self.access, QUEUE_MSIX_VECTOR) != NO_VECTOR
        {
            return Err(Fault::Profile);
        }
        let available = self.pool.available(queue)?;
        self.dma.w16(&*self.access, available, AVAIL_NO_INTERRUPT);
        self.write_address(QUEUE_DESC, self.pool.descriptors(queue)?)?;
        self.write_address(QUEUE_DRIVER, available)?;
        self.write_address(QUEUE_DEVICE, self.pool.used(queue)?)?;
        let offset = u64::from(self.common.r16(&*self.access, QUEUE_NOTIFY_OFF))
            .checked_mul(u64::from(self.notify_multiplier))
            .ok_or(Fault::Profile)?;
        if offset
            .checked_add(2)
            .is_none_or(|end| end > u64::from(self.notify_window.length))
            || !(self.notify_window.base + offset).is_multiple_of(2)
        {
            return Err(Fault::Profile);
        }
        self.notify[index] = u32::try_from(offset).map_err(|_| Fault::Profile)?;
        self.common.w16(&*self.access, QUEUE_ENABLE, 1);
        if self.common.r16(&*self.access, QUEUE_ENABLE) != 1 {
            return Err(Fault::Profile);
        }
        Ok(())
    }

    fn notify(&self, index: usize) -> Result<(), Fault> {
        if !self.life.may_publish() {
            return Err(Fault::State);
        }
        self.notify_window
            .w16(&*self.access, self.notify[index], ACTIVE[index]);
        Ok(())
    }

    /// Writes one chain and publishes its head. The bookkeeping is updated
    /// first, so an outstanding head's descriptors are never rewritten.
    ///
    /// F8 before publication: the device's used index is read after the
    /// earlier request/response/PCM stores and checked against the requests
    /// outstanding before this one, so a stale completion that arrived while
    /// the queue was idle cannot later pass as this request's completion. The
    /// few instructions between that read and the available-index store remain
    /// a window inherent to polling, which this check narrows but cannot close.
    /// Used elements already visible at that read are validated (outstanding,
    /// distinct heads with an acceptable length) before the new head is
    /// registered, so none of them can later pass as its completion.
    fn place<const N: usize>(&mut self, index: usize, chain: &Chain<N>) -> Result<(), Fault> {
        let queue = ACTIVE[index];
        self.access.barrier(Barrier::SeqCst);
        let device_index = self.used_index(index)?;
        self.access.barrier(Barrier::Acquire);
        let elements = self.pool.used(queue)? + 4;
        let dma = &self.dma;
        self.rings[index]
            .check_visible(device_index, |entry| {
                let element = elements + u64::from(entry) * 8;
                (
                    dma.r32(&*self.access, element),
                    dma.r32(&*self.access, element + 4),
                )
            })
            .inspect_err(|_| {
                // Every visible-element fault names its queue and device index.
                self.decimal(b"SND:FAULT:USED:QUEUE=", index as u64, b"");
                self.decimal(b":INDEX=", device_index.into(), b"\n");
            })?;
        let publication = self.rings[index].publish_checked(device_index, chain)?;
        let table = self.pool.descriptors(queue)?;
        for (slot, descriptor) in chain.entries {
            let entry = table + u64::from(slot) * 16;
            let bytes = descriptor.encode();
            for (word, chunk) in bytes.as_chunks::<8>().0.iter().enumerate() {
                self.dma.w64(
                    &*self.access,
                    entry + word as u64 * 8,
                    u64::from_le_bytes(*chunk),
                );
            }
        }
        let available = self.pool.available(queue)?;
        self.dma.w16(
            &*self.access,
            available + 4 + u64::from(publication.entry) * 2,
            chain.head,
        );
        self.access.barrier(Barrier::SeqCst);
        self.dma
            .w16(&*self.access, available + 2, publication.index);
        self.access.barrier(Barrier::SeqCst);
        Ok(())
    }

    fn used_index(&self, index: usize) -> Result<u16, Fault> {
        Ok(self
            .dma
            .r16(&*self.access, self.pool.used(ACTIVE[index])? + 2))
    }

    /// Consumes one validated used element: a published head, an index move
    /// bounded by the outstanding requests and the exact used length, except
    /// for event heads published with `accept_short`, which may complete
    /// shorter and are then counted by `pcm::handle_event`. Returns the head
    /// and the reported used length.
    fn take_used(&mut self, index: usize) -> Result<Option<(u16, u32)>, Fault> {
        let device_index = self.used_index(index)?;
        if self.rings[index].pending(device_index)? == 0 {
            return Ok(None);
        }
        self.access.barrier(Barrier::Acquire);
        let element =
            self.pool.used(ACTIVE[index])? + 4 + u64::from(self.rings[index].used_entry()) * 8;
        let id = self.dma.r32(&*self.access, element);
        let length = self.dma.r32(&*self.access, element + 4);
        let head = self.rings[index].complete(id, length).inspect_err(|_| {
            self.decimal(b"SND:FAULT:USED:QUEUE=", index as u64, b"");
            self.decimal(b":ID=", id.into(), b"");
            self.decimal(b":LEN=", length.into(), b"\n");
        })?;
        self.access.barrier(Barrier::Acquire);
        Ok(Some((head, length)))
    }

    /// F8/F10: any used-index move beyond the outstanding requests (also on
    /// an idle queue) and any status other than live are violations.
    pub fn check_device(&self) -> Result<(), Fault> {
        let status = self.status();
        if status != STATUS_LIVE {
            return Err(Fault::Status(status));
        }
        for index in 0..ACTIVE.len() {
            let device_index = self.used_index(index)?;
            self.rings[index].pending(device_index).inspect_err(|_| {
                self.decimal(b"SND:FAULT:USED:QUEUE=", index as u64, b"");
                self.decimal(b":INDEX=", device_index.into(), b"\n");
            })?;
        }
        Ok(())
    }

    /// One control request; `out` receives the whole zeroed-then-written
    /// response buffer. Returns the used length the device reported.
    fn control(
        &mut self,
        request: &[u8],
        response_len: usize,
        out: &mut [u8],
        pcm_info: bool,
    ) -> Result<usize, Fault> {
        if !self.life.may_publish() {
            return Err(Fault::State);
        }
        if self.rings[CONTROL].outstanding() != 0 || out.len() < response_len {
            return Err(Fault::Queue(queue::Error::Busy));
        }
        let chain = if pcm_info {
            queue::pcm_info_chain(&self.pool, request.len(), response_len)?
        } else {
            queue::control_chain(&self.pool, request.len(), response_len)?
        };
        for (offset, byte) in request.iter().enumerate() {
            self.dma
                .w8(&*self.access, self.pool.request() + offset as u64, *byte);
        }
        for offset in 0..response_len as u64 {
            self.dma.w8(&*self.access, self.pool.response() + offset, 0);
        }
        self.place(CONTROL, &chain)?;
        self.notify(CONTROL)?;
        let deadline = self.deadline_after(CONTROL_MS);
        loop {
            self.check_device()?;
            if let Some((_, reported)) = self.take_used(CONTROL)? {
                for (offset, byte) in out[..response_len].iter_mut().enumerate() {
                    *byte = self
                        .dma
                        .r8(&*self.access, self.pool.response() + offset as u64);
                }
                return Ok(reported as usize);
            }
            if self.deadline_passed(deadline) {
                return Err(Fault::Timeout(b"CONTROL_TIMEOUT"));
            }
            spin_loop();
        }
    }

    fn stream_control(
        &mut self,
        stream: &mut pcm::Stream,
        request: pcm::Request,
    ) -> Result<(), Fault> {
        let mut status = [0u8; pcm::CONTROL_STATUS_BYTES];
        let length = self.control(
            request.as_bytes(),
            request.response_len(),
            &mut status,
            false,
        )?;
        stream.complete_control(&status[..length])?;
        Ok(())
    }

    /// Generates and completes the request for this stream in one operation.
    pub fn start_stream(&mut self, stream: &mut pcm::Stream) -> Result<(), Fault> {
        let request = stream.start()?;
        self.stream_control(stream, request)
    }

    pub fn stop_stream(&mut self, stream: &mut pcm::Stream) -> Result<(), Fault> {
        let request = stream.stop()?;
        self.stream_control(stream, request)
    }

    pub fn release_stream(&mut self, stream: &mut pcm::Stream) -> Result<(), Fault> {
        let request = stream.release()?;
        self.stream_control(stream, request)
    }

    /// PCM_INFO for every advertised stream; B6: any capture stream rejects
    /// the profile, and only an output stream with stereo S16 48 kHz is used.
    pub fn open_stream(&mut self) -> Result<pcm::Stream, Fault> {
        let config = self.config.ok_or(Fault::State)?;
        let query = config.query_streams(0, config.streams())?;
        let length = query.response_len()?;
        let mut response = [0u8; MAX_RESPONSE_BYTES];
        let reported = self.control(&query.encode(), length, &mut response, true)?;
        self.decimal(b"SND:PCM_INFO:USED_LEN=", reported as u64, b"");
        self.decimal(b":RECORDS_LEN=", length as u64, b"\n");
        let infos = query.parse_response(&response[..length])?;
        if infos.as_slice().iter().any(|info| !info.is_output()) {
            return Err(Fault::Profile);
        }
        let selection = infos.first_stereo_s16_48000()?;
        let info = infos
            .as_slice()
            .iter()
            .find(|info| info.id() == selection.stream_id())
            .copied()
            .ok_or(Fault::Profile)?;
        let stream = pcm::Stream::new(info)?;
        self.decimal(b"SND:STREAM:", stream.id().into(), b":OUTPUT\n");
        Ok(stream)
    }

    pub fn configure(&mut self, stream: &mut pcm::Stream) -> Result<(), Fault> {
        let request = stream.set_params(FIXTURE_PERIODS, FIXTURE_PERIOD_BYTES)?;
        self.stream_control(stream, request)?;
        let params = stream.params().ok_or(Fault::State)?;
        self.decimal(b"SND:PARAMS:BUFFER=", params.buffer_bytes().into(), b"");
        self.decimal(b":PERIOD=", params.period_bytes().into(), b"");
        self.decimal(b":FEATURES=", params.features().into(), b"");
        self.access.trace(b":CHANNELS=2:FORMAT=S16:RATE=48000\n");
        let request = stream.prepare()?;
        self.stream_control(stream, request)?;
        self.access.trace(b"SND:PREPARE:OK\n");
        Ok(())
    }

    /// Re-posts consumed event buffers. F17 and the PR #197 advisory: every
    /// invalid event, including CTL_NOTIFY (`Unsupported`, CTLS is never
    /// negotiated) and a used length below 8, counts against the bound; the
    /// bound itself fences (`pcm::handle_event`). At most `EVENTS_PER_POLL`
    /// completions per call, so a device that keeps completing the re-posted
    /// buffers cannot keep the caller from its TX-progress or drain deadline.
    pub fn poll_events(&mut self, mut stream: Option<&mut pcm::Stream>) -> Result<(), Fault> {
        if !self.life.may_publish() {
            return Err(Fault::State);
        }
        let config = self.config.ok_or(Fault::State)?;
        queue::bounded_poll(queue::EVENTS_PER_POLL, || -> Result<bool, Fault> {
            let Some((head, length)) = self.take_used(EVENTS)? else {
                return Ok(false);
            };
            let address = self.pool.event(head)?;
            let mut bytes = [0u8; pcm::EVENT_BYTES];
            for (offset, byte) in bytes.iter_mut().enumerate() {
                *byte = self.dma.r8(&*self.access, address + offset as u64);
            }
            pcm::handle_event(
                config,
                stream.as_deref_mut(),
                length,
                &bytes,
                &mut self.budget,
            )?;
            self.dma.w64(&*self.access, address, 0);
            let chain = queue::event_chain(&self.pool, head)?;
            self.place(EVENTS, &chain)?;
            self.notify(EVENTS)?;
            Ok(true)
        })?;
        Ok(())
    }

    /// Fence (`TRANSPORT.md` §5 and its security correction): publication is
    /// frozen first, then status 0 and BME off are both read back before the
    /// deadline. The used-ring baseline is bracketed around that acknowledging
    /// read-back (a sample before every read-back, one after the acknowledging
    /// one; any difference is F11), the used rings stay unchanged for a
    /// window, and a final observation after the window must still match
    /// before the epoch advances. Every miss quarantines; nothing is released
    /// selectively, and no acknowledgement marker is written for a fence that
    /// quarantines.
    pub fn fence(&mut self, budget_ms: u64, acknowledged: &[u8]) -> Result<u64, Fault> {
        let budget = budget_ms.saturating_mul(self.ticks_per_ms);
        // Reset and bus mastering off before any bookkeeping, so even a
        // quarantine from `begin_fence` leaves the device stopped. Raw write:
        // the acknowledgement below reads it back (and retries it).
        self.common.w8(&*self.access, DEVICE_STATUS, 0);
        let _ = self.access.pci_write_command(MEMORY | INT_DISABLE);
        if self.life.begin_fence(self.access.ticks(), budget).is_err() {
            self.life.quarantine();
            return Err(Fault::Quarantined);
        }
        loop {
            // Only after `poll_fence` is it known which read-back acknowledged,
            // so every iteration samples first.
            let before = self.used_snapshot();
            let status = self.status();
            let bus_master = self.bus_master();
            match self
                .life
                .poll_fence(self.access.ticks(), status, bus_master)
            {
                FenceStep::Pending => {
                    if bus_master {
                        let _ = self.access.pci_write_command(MEMORY | INT_DISABLE);
                    }
                    spin_loop();
                }
                FenceStep::Acknowledged => {
                    let after = self.used_snapshot();
                    if self.life.record_snapshot(before, after).is_err() {
                        return Err(Fault::Quarantined);
                    }
                    break;
                }
                FenceStep::Quarantined => return Err(Fault::Quarantined),
            }
        }
        let end = self.deadline_after(STABLE_MS);
        loop {
            let used = self.used_snapshot();
            let status = self.status();
            let bus_master = self.bus_master();
            if self.life.check_snapshot(used, status, bus_master).is_err() {
                return Err(Fault::Quarantined);
            }
            if self.deadline_passed(end) {
                break;
            }
            spin_loop();
        }
        // The final observation is read once the window has ended.
        let used = self.used_snapshot();
        let status = self.status();
        let bus_master = self.bus_master();
        let epoch = self
            .life
            .finish_fence(used, status, bus_master)
            .map_err(|_| Fault::Quarantined)?;
        // The marker only after the stability check, never for a fence that
        // quarantined in the window.
        self.access.trace(acknowledged);
        if !acknowledged.is_empty() {
            self.access.trace(b"SND:USED:STABLE\n");
        }
        Ok(epoch)
    }

    /// Copies whole PCM frames from one already-bound caller source exactly once per
    /// word. Stream, slot, length and software publication state are checked before
    /// the first callback or DMA write. The caller grants no new memory authority here.
    pub fn publish_tx(
        &mut self,
        stream: &pcm::Stream,
        slot: u16,
        length: usize,
        mut read_word: impl FnMut(usize) -> u32,
    ) -> Result<(), Fault> {
        if !self.life.may_publish() {
            return Err(Fault::State);
        }
        let header = stream.tx_header(length)?;
        let chain = queue::tx_chain(&self.pool, slot, length)?;
        let mut preflight = self.rings[TX];
        preflight.publish_checked(preflight.used_index(), &chain)?;
        let base = self.pool.tx_slot(slot)?;
        self.dma
            .w32(&*self.access, base, u32::from_le_bytes(header));
        for offset in (0..length).step_by(4) {
            self.dma
                .w32(&*self.access, base + 4 + offset as u64, read_word(offset));
        }
        self.dma.w64(&*self.access, self.pool.tx_status(slot)?, 0);
        self.place(TX, &chain)?;
        self.notify(TX)
    }
    /// Takes one validated TX completion, returning its released slot. Consumption
    /// does not acknowledge audible playback or an external backend's final output.
    pub fn poll_tx(&mut self, stream: &mut pcm::Stream) -> Result<Option<u16>, Fault> {
        if !self.life.may_publish() {
            return Err(Fault::State);
        }
        let Some((head, _)) = self.take_used(TX)? else {
            return Ok(None);
        };
        let slot = head / 2;
        let address = self.pool.tx_status(slot)?;
        let mut status = [0u8; pcm::TX_STATUS_BYTES];
        for (offset, byte) in status.iter_mut().enumerate() {
            *byte = self.dma.r8(&*self.access, address + offset as u64);
        }
        match stream.tx_completed(&status)? {
            pcm::TxCompletion::Ok { .. } => Ok(Some(slot)),
            pcm::TxCompletion::IoError { .. } => Err(Fault::TxIo),
        }
    }
}
#[cfg(test)]
#[path = "controller_tests.rs"]
mod tests;
