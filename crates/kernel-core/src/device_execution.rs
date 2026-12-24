//! Kernel-owned device lease and resource-lifecycle policy.
//!
//! This module contains no PCI, MMIO, interrupt-controller, IOMMU, or reset
//! hardware implementation. Its `DeviceControl` implementation must remain
//! kernel-trusted and report observed readbacks, not driver assertions.
//!
//! Trust inputs: `KernelPciSnapshot`, `PciFunction::from_kernel_probe`,
//! `DriverMatch::new` and `LeaseRegistry::new` are public only so the kernel
//! crate can feed its own probe results and driver table in. They must never
//! be built from driver-supplied data. The kernel keeps exactly one
//! `LeaseRegistry`; it is the only way to obtain a `DeviceLease`.
use crate::{Alias, DmaPin, Error as FrameError, Frames, Owner, PAGE};
use core::{
    ops::Range,
    sync::atomic::{AtomicU64, Ordering},
};

pub const MAX_DMA_GRANTS: usize = 16;
/// Most pages in one grant.
pub const MAX_DMA_PAGES: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PciAddress {
    segment: u16,
    bus: u8,
    device: u8,
    function: u8,
}

impl PciAddress {
    pub fn new(segment: u16, bus: u8, device: u8, function: u8) -> Result<Self, Error> {
        if device > 31 || function > 7 {
            return Err(Error::InvalidAddress);
        }
        Ok(Self {
            segment,
            bus,
            device,
            function,
        })
    }

    pub const fn segment(self) -> u16 {
        self.segment
    }

    pub const fn bus(self) -> u8 {
        self.bus
    }

    pub const fn device(self) -> u8 {
        self.device
    }

    pub const fn function(self) -> u8 {
        self.function
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DriverId(u64);

impl DriverId {
    pub const fn new(value: u64) -> Result<Self, Error> {
        if value == 0 {
            Err(Error::InvalidDriver)
        } else {
            Ok(Self(value))
        }
    }

    pub const fn value(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PciBar {
    base: u64,
    size: u64,
    memory: bool,
}

impl PciBar {
    pub const NONE: Self = Self {
        base: 0,
        size: 0,
        memory: false,
    };

    pub const fn new(base: u64, size: u64, memory: bool) -> Result<Self, Error> {
        if base == 0 || size == 0 || !size.is_power_of_two() || !base.is_multiple_of(size) {
            return Err(Error::InvalidBar);
        }
        if base.checked_add(size).is_none() {
            return Err(Error::InvalidBar);
        }
        Ok(Self { base, size, memory })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PciFunction {
    address: PciAddress,
    vendor_id: u16,
    device_id: u16,
    class: u8,
    subclass: u8,
    programming_interface: u8,
    generation: u64,
    bars: [PciBar; 6],
}

/// Kernel-only trust input: the kernel's own config-space probe result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelPciSnapshot {
    pub address: PciAddress,
    pub vendor_id: u16,
    pub device_id: u16,
    pub class: u8,
    pub subclass: u8,
    pub programming_interface: u8,
    pub generation: u64,
    pub bars: [PciBar; 6],
}

impl PciFunction {
    /// Kernel-only trust input. Rejects BARs that overlap within the same
    /// (memory or I/O) address space, so no two BAR grants alias each other.
    pub const fn from_kernel_probe(snapshot: KernelPciSnapshot) -> Result<Self, Error> {
        if snapshot.vendor_id == 0
            || snapshot.vendor_id == u16::MAX
            || snapshot.device_id == u16::MAX
            || snapshot.generation == 0
        {
            return Err(Error::InvalidFunction);
        }
        let bars = &snapshot.bars;
        let mut i = 0;
        while i < bars.len() {
            let mut j = i + 1;
            while j < bars.len() {
                let (a, b) = (bars[i], bars[j]);
                // PciBar::new rules out base + size overflow; NONE has size 0.
                if a.size != 0
                    && b.size != 0
                    && a.memory == b.memory
                    && a.base < b.base + b.size
                    && b.base < a.base + a.size
                {
                    return Err(Error::InvalidBar);
                }
                j += 1;
            }
            i += 1;
        }
        Ok(Self {
            address: snapshot.address,
            vendor_id: snapshot.vendor_id,
            device_id: snapshot.device_id,
            class: snapshot.class,
            subclass: snapshot.subclass,
            programming_interface: snapshot.programming_interface,
            generation: snapshot.generation,
            bars: snapshot.bars,
        })
    }

    pub const fn address(self) -> PciAddress {
        self.address
    }

    pub const fn generation(self) -> u64 {
        self.generation
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DriverMatch {
    id: DriverId,
    vendor_id: u16,
    device_id: u16,
    class: u8,
    subclass: u8,
    programming_interface: u8,
}

impl DriverMatch {
    /// Kernel-only trust input: an entry of the kernel's driver table.
    pub const fn new(
        id: DriverId,
        vendor_id: u16,
        device_id: u16,
        class: u8,
        subclass: u8,
        programming_interface: u8,
    ) -> Self {
        Self {
            id,
            vendor_id,
            device_id,
            class,
            subclass,
            programming_interface,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FunctionKey {
    address: PciAddress,
    vendor_id: u16,
    device_id: u16,
    generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Matched,
    Authorized,
    Initializing,
    Ready,
    Revoking,
    Quiesced,
    Quarantined,
    Released,
}

/// Recorded on the grant for the future IOMMU/driver contract. Nothing in
/// this module enforces it: there is no IOMMU hook, so a device with bus
/// master enabled can access all physical memory, not only granted pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaDirection {
    DeviceReads,
    DeviceWrites,
    /// Hardware-maintained contexts that the device both reads and updates.
    /// Native domains must map this explicitly; it is not the buffer default.
    DeviceReadsWrites,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterruptMode {
    Msi,
    Msix,
    Intx,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarRange {
    function: FunctionKey,
    driver: DriverId,
    lease: u64,
    generation: u64,
    bar: u8,
    base: u64,
    size: u64,
    read: bool,
    write: bool,
}

impl BarRange {
    fn check_access(&self, offset: u64, length: u64, write: bool) -> Result<(), Error> {
        if length == 0 || write && !self.write || !write && !self.read {
            return Err(Error::Permission);
        }
        let end = offset.checked_add(length).ok_or(Error::Range)?;
        if end > self.size {
            return Err(Error::Range);
        }
        self.base.checked_add(end).ok_or(Error::Range)?;
        Ok(())
    }

    pub const fn bar_index(self) -> u8 {
        self.bar
    }

    pub const fn size(self) -> u64 {
        self.size
    }

    pub const fn physical_base(self) -> u64 {
        self.base
    }

    pub const fn function_address(self) -> PciAddress {
        self.function.address
    }

    pub const fn vendor_device_ids(self) -> (u16, u16) {
        (self.function.vendor_id, self.function.device_id)
    }

    pub const fn driver_id(self) -> u64 {
        self.driver.value()
    }

    pub const fn generation(self) -> u64 {
        self.generation
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DmaRecord {
    id: u64,
    start: u64,
    pages: u32,
    length: u32,
    direction: DmaDirection,
    live: bool,
}

impl DmaRecord {
    fn range(&self) -> Range<u64> {
        self.start..self.start + u64::from(self.pages) * PAGE
    }

    fn check_unmapped<const N: usize>(&self, frames: &Frames<N>, lease: u64) -> Result<(), Error> {
        let owner = Owner::Dma(DmaPin {
            lease,
            record: self.id,
        });
        for address in self.range().step_by(PAGE as usize) {
            if frames.owner(address).map_err(Error::Frame)? != owner
                || frames.alias(address).map_err(Error::Frame)?
                    != (Alias {
                        writable: 0,
                        executable: 0,
                        total: 0,
                    })
            {
                return Err(Error::Frame(FrameError::Owner));
            }
        }
        Ok(())
    }

    fn free<const N: usize>(
        &self,
        frames: &mut Frames<N>,
        lease: u64,
        mut zero: impl FnMut(u64),
    ) -> Result<(), Error> {
        for address in self.range().step_by(PAGE as usize) {
            frames
                .free_dma_page(
                    address,
                    DmaPin {
                        lease,
                        record: self.id,
                    },
                    &mut zero,
                )
                .map_err(Error::Frame)?;
        }
        Ok(())
    }
}

const EMPTY_DMA: DmaRecord = DmaRecord {
    id: 0,
    start: 0,
    pages: 0,
    length: 0,
    direction: DmaDirection::DeviceReads,
    live: false,
};

#[derive(Debug, PartialEq, Eq)]
pub struct DmaGrant {
    function: FunctionKey,
    driver: DriverId,
    lease: u64,
    generation: u64,
    slot: u8,
    id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfigRange {
    function: FunctionKey,
    driver: DriverId,
    lease: u64,
    generation: u64,
    offset: u16,
    length: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InterruptGrant {
    function: FunctionKey,
    driver: DriverId,
    lease: u64,
    generation: u64,
    vector: u8,
    mode: InterruptMode,
}

impl InterruptGrant {
    pub const fn vector(self) -> u8 {
        self.vector
    }

    pub const fn mode(self) -> InterruptMode {
        self.mode
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidAddress,
    InvalidDriver,
    InvalidBar,
    InvalidFunction,
    NoMatch,
    StaleGeneration,
    InvalidState,
    Permission,
    Range,
    Exhausted,
    Duplicate,
    Hardware,
    Quarantined,
    Frame(FrameError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlError {
    Unsupported,
    Failed,
}

/// Trusted kernel hardware adapter. Implementations must address only the
/// supplied function/driver/generation, bound every operation, and keep
/// reset/readback waits bounded. `bind_interrupt` returns only after binding a
/// masked route; partial binding is rolled back on error. A successful
/// `synchronize_unbind_interrupt` means the route is released and no handler is
/// still running.
pub trait DeviceControl {
    fn read_config(
        &mut self,
        function: PciAddress,
        driver: DriverId,
        generation: u64,
        offset: u16,
        width: u8,
    ) -> Result<u32, ControlError>;
    fn read_bar(&mut self, grant: &BarRange, offset: u64, width: u8) -> Result<u64, ControlError>;
    fn write_bar(
        &mut self,
        grant: &BarRange,
        offset: u64,
        width: u8,
        value: u64,
    ) -> Result<(), ControlError>;
    fn set_bus_master(
        &mut self,
        function: PciAddress,
        driver: DriverId,
        generation: u64,
        enabled: bool,
    ) -> Result<(), ControlError>;
    fn bus_master_enabled(
        &mut self,
        function: PciAddress,
        driver: DriverId,
        generation: u64,
    ) -> Result<bool, ControlError>;
    fn reset_and_wait(
        &mut self,
        function: PciAddress,
        driver: DriverId,
        generation: u64,
    ) -> Result<bool, ControlError>;
    fn bind_interrupt(
        &mut self,
        function: PciAddress,
        driver: DriverId,
        generation: u64,
    ) -> Result<(u8, InterruptMode), ControlError>;
    fn mask_interrupt(
        &mut self,
        function: PciAddress,
        driver: DriverId,
        generation: u64,
        vector: u8,
        mode: InterruptMode,
    ) -> Result<(), ControlError>;
    fn unmask_interrupt(
        &mut self,
        function: PciAddress,
        driver: DriverId,
        generation: u64,
        vector: u8,
        mode: InterruptMode,
    ) -> Result<(), ControlError>;
    fn acknowledge_interrupt(
        &mut self,
        function: PciAddress,
        driver: DriverId,
        generation: u64,
        vector: u8,
        mode: InterruptMode,
    ) -> Result<(), ControlError>;
    fn synchronize_unbind_interrupt(
        &mut self,
        function: PciAddress,
        driver: DriverId,
        generation: u64,
        vector: u8,
        mode: InterruptMode,
    ) -> Result<bool, ControlError>;
}

/// Lease nonces are unique across every registry, so a grant can never be
/// accepted by a lease from another registry even if one is misused.
static NEXT_LEASE_NONCE: AtomicU64 = AtomicU64::new(1);

/// Kernel-owned issuer of device leases (one per kernel). It allows at most
/// one live lease per PCI address, whatever the generation, and stamps each
/// lease with a never-reused, globally unique nonce that every grant carries
/// and every use checks. Address exclusivity holds within one registry only;
/// it does not compare BARs between different functions, which the kernel
/// probe must keep disjoint. A lease frees its address only via `retire`
/// after `Released`; a quarantined lease keeps the address claimed (fail
/// closed).
pub struct LeaseRegistry<const N: usize> {
    live: [Option<(PciAddress, u64)>; N],
}

impl<const N: usize> Default for LeaseRegistry<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> LeaseRegistry<N> {
    /// Kernel-only trust input; see the module documentation.
    pub const fn new() -> Self {
        Self { live: [None; N] }
    }

    pub fn lease(
        &mut self,
        function: PciFunction,
        driver: DriverMatch,
    ) -> Result<DeviceLease, Error> {
        if self
            .live
            .iter()
            .flatten()
            .any(|(address, _)| *address == function.address)
        {
            return Err(Error::Duplicate);
        }
        let slot = self
            .live
            .iter()
            .position(Option::is_none)
            .ok_or(Error::Exhausted)?;
        let nonce = NEXT_LEASE_NONCE
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| Error::Exhausted)?;
        let lease = DeviceLease::matched(function, driver, nonce)?;
        self.live[slot] = Some((function.address, nonce));
        Ok(lease)
    }

    /// Frees the lease's PCI address for a new lease. Only a `Released`
    /// lease, which rejects every further operation, can be retired.
    pub fn retire(&mut self, lease: &DeviceLease) -> Result<(), Error> {
        if lease.phase != Phase::Released {
            return Err(Error::InvalidState);
        }
        let entry = self
            .live
            .iter_mut()
            .find(|entry| **entry == Some((lease.function.address, lease.lease)))
            .ok_or(Error::InvalidState)?;
        *entry = None;
        Ok(())
    }
}

pub struct DeviceLease {
    function: FunctionKey,
    driver: DriverId,
    lease: u64,
    phase: Phase,
    bars: [PciBar; 6],
    dma: [DmaRecord; MAX_DMA_GRANTS],
    next_dma_id: u64,
    bus_master: bool,
    interrupt: Option<InterruptGrant>,
    interrupt_masked: bool,
}

impl DeviceLease {
    fn matched(function: PciFunction, driver: DriverMatch, lease: u64) -> Result<Self, Error> {
        if function.vendor_id != driver.vendor_id
            || function.device_id != driver.device_id
            || function.class != driver.class
            || function.subclass != driver.subclass
            || function.programming_interface != driver.programming_interface
        {
            return Err(Error::NoMatch);
        }
        Ok(Self {
            function: FunctionKey {
                address: function.address,
                vendor_id: function.vendor_id,
                device_id: function.device_id,
                generation: function.generation,
            },
            driver: driver.id,
            lease,
            phase: Phase::Matched,
            bars: function.bars,
            dma: [EMPTY_DMA; MAX_DMA_GRANTS],
            next_dma_id: 1,
            bus_master: false,
            interrupt: None,
            interrupt_masked: true,
        })
    }

    pub const fn phase(&self) -> Phase {
        self.phase
    }

    pub const fn generation(&self) -> u64 {
        self.function.generation
    }

    /// Read-only requester identity from the kernel's matched PCI snapshot.
    pub const fn function_address(&self) -> PciAddress {
        self.function.address
    }

    pub fn authorize(&mut self, driver: DriverId, generation: u64) -> Result<(), Error> {
        if self.phase != Phase::Matched {
            return Err(Error::InvalidState);
        }
        self.check_binding(driver, generation)?;
        self.phase = Phase::Authorized;
        Ok(())
    }

    pub fn begin_initialization(&mut self) -> Result<(), Error> {
        if self.phase != Phase::Authorized {
            return Err(Error::InvalidState);
        }
        self.phase = Phase::Initializing;
        Ok(())
    }

    pub fn bar_range(&self, bar: u8, read: bool, write: bool) -> Result<BarRange, Error> {
        if bar >= self.bars.len() as u8 {
            return Err(Error::Range);
        }
        if !matches!(self.phase, Phase::Initializing | Phase::Ready) || !read && !write {
            return Err(Error::InvalidState);
        }
        let selected = self.bars[bar as usize];
        if !selected.memory {
            return Err(Error::Permission);
        }
        Ok(BarRange {
            function: self.function,
            driver: self.driver,
            lease: self.lease,
            generation: self.function.generation,
            bar,
            base: selected.base,
            size: selected.size,
            read,
            write,
        })
    }

    fn check_bar(
        &self,
        grant: &BarRange,
        offset: u64,
        width: u8,
        write: bool,
    ) -> Result<(), Error> {
        if !matches!(self.phase, Phase::Initializing | Phase::Ready) {
            return Err(Error::InvalidState);
        }
        if grant.function != self.function
            || grant.driver != self.driver
            || grant.lease != self.lease
            || grant.generation != self.function.generation
        {
            return Err(Error::StaleGeneration);
        }
        if !matches!(width, 1 | 2 | 4 | 8) || !offset.is_multiple_of(u64::from(width)) {
            return Err(Error::Range);
        }
        grant.check_access(offset, u64::from(width), write)
    }

    pub fn read_bar<C: DeviceControl>(
        &self,
        control: &mut C,
        grant: &BarRange,
        offset: u64,
        width: u8,
    ) -> Result<u64, Error> {
        self.check_bar(grant, offset, width, false)?;
        control
            .read_bar(grant, offset, width)
            .map_err(|_| Error::Hardware)
    }

    pub fn write_bar<C: DeviceControl>(
        &self,
        control: &mut C,
        grant: &BarRange,
        offset: u64,
        width: u8,
        value: u64,
    ) -> Result<(), Error> {
        self.check_bar(grant, offset, width, true)?;
        control
            .write_bar(grant, offset, width, value)
            .map_err(|_| Error::Hardware)
    }

    pub fn config_range(
        &self,
        offset: u16,
        length: u16,
        write: bool,
    ) -> Result<ConfigRange, Error> {
        if !matches!(self.phase, Phase::Initializing | Phase::Ready)
            || length == 0
            || write
            || offset.checked_add(length).is_none_or(|end| end > 256)
        {
            return Err(Error::Permission);
        }
        Ok(ConfigRange {
            function: self.function,
            driver: self.driver,
            lease: self.lease,
            generation: self.function.generation,
            offset,
            length,
        })
    }

    pub fn config_offset(
        &self,
        grant: &ConfigRange,
        offset: u16,
        length: u16,
    ) -> Result<u16, Error> {
        if !matches!(self.phase, Phase::Initializing | Phase::Ready) {
            return Err(Error::InvalidState);
        }
        if grant.function != self.function
            || grant.driver != self.driver
            || grant.lease != self.lease
            || grant.generation != self.function.generation
        {
            return Err(Error::StaleGeneration);
        }
        if length == 0
            || offset
                .checked_add(length)
                .is_none_or(|end| end > grant.length)
        {
            return Err(Error::Range);
        }
        grant.offset.checked_add(offset).ok_or(Error::Range)
    }

    pub fn read_config<C: DeviceControl>(
        &self,
        control: &mut C,
        grant: &ConfigRange,
        offset: u16,
        width: u8,
    ) -> Result<u32, Error> {
        if !matches!(width, 1 | 2 | 4) {
            return Err(Error::Range);
        }
        let absolute = self.config_offset(grant, offset, u16::from(width))?;
        if !absolute.is_multiple_of(u16::from(width)) {
            return Err(Error::Range);
        }
        control
            .read_config(
                self.function.address,
                self.driver,
                self.function.generation,
                absolute,
                width,
            )
            .map_err(|_| Error::Hardware)
    }

    /// Allocates zeroed, lease/record-pinned frames that lie next to each other. Generic free, allocation,
    /// re-admission and user/executable mapping cannot repurpose live DMA pages.
    /// Release requires this lease's confirmed quiescence and no tracked CPU
    /// aliases. Direction is only recorded (see `DmaDirection`); IOMMU mapping,
    /// completed translation invalidation and device address-width enforcement
    /// remain the native adapter's duties, not properties of a pin.
    pub fn allocate_dma<const N: usize>(
        &mut self,
        frames: &mut Frames<N>,
        length: usize,
        direction: DmaDirection,
        zero: impl FnMut(u64),
    ) -> Result<DmaGrant, Error> {
        if length > u32::MAX as usize {
            return Err(Error::Range);
        }
        if self.phase != Phase::Initializing || length == 0 {
            return Err(Error::InvalidState);
        }
        let pages = length.checked_add(PAGE as usize - 1).ok_or(Error::Range)? / PAGE as usize;
        if pages > MAX_DMA_PAGES {
            return Err(Error::Exhausted);
        }
        let slot = self
            .dma
            .iter()
            .position(|record| !record.live)
            .ok_or(Error::Exhausted)?;
        let id = self.next_dma_id;
        let next_id = id.checked_add(1).ok_or(Error::Exhausted)?;
        let start = frames
            .allocate_dma_range(
                DmaPin {
                    lease: self.lease,
                    record: id,
                },
                pages,
                zero,
            )
            .map_err(Error::Frame)?;
        self.next_dma_id = next_id;
        self.dma[slot] = DmaRecord {
            id,
            start,
            pages: pages as u32,
            length: length as u32,
            direction,
            live: true,
        };
        Ok(DmaGrant {
            function: self.function,
            driver: self.driver,
            lease: self.lease,
            generation: self.function.generation,
            slot: slot as u8,
            id,
        })
    }

    /// The physical addresses of a grant, in whole pages.
    pub fn dma_range(&self, grant: &DmaGrant) -> Result<Range<u64>, Error> {
        if !matches!(self.phase, Phase::Initializing | Phase::Ready) {
            return Err(Error::InvalidState);
        }
        Ok(self.record(grant)?.range())
    }

    pub fn dma_length(&self, grant: &DmaGrant) -> Result<u32, Error> {
        if !matches!(self.phase, Phase::Initializing | Phase::Ready) {
            return Err(Error::InvalidState);
        }
        Ok(self.record(grant)?.length)
    }

    pub fn dma_direction(&self, grant: &DmaGrant) -> Result<DmaDirection, Error> {
        if !matches!(self.phase, Phase::Initializing | Phase::Ready) {
            return Err(Error::InvalidState);
        }
        Ok(self.record(grant)?.direction)
    }

    // Test-only bus mastering model: real drivers must require enforced IOMMU isolation.
    // Not compiled into production until a kernel-issued DMA-containment proof exists.
    #[cfg(test)]
    fn enable_bus_master<C: DeviceControl>(&mut self, control: &mut C) -> Result<(), Error> {
        if self.phase != Phase::Initializing
            || self.bus_master
            || !self.dma.iter().any(|record| record.live)
        {
            return Err(Error::InvalidState);
        }
        let address = self.function.address;
        let driver = self.driver;
        let generation = self.function.generation;
        if control
            .set_bus_master(address, driver, generation, true)
            .is_ok()
            && control
                .bus_master_enabled(address, driver, generation)
                .is_ok_and(|enabled| enabled)
        {
            self.bus_master = true;
            return Ok(());
        }
        let disabled = control
            .set_bus_master(address, driver, generation, false)
            .is_ok()
            && control
                .bus_master_enabled(address, driver, generation)
                .is_ok_and(|enabled| !enabled);
        if !disabled {
            self.phase = Phase::Quarantined;
        }
        Err(if disabled {
            Error::Hardware
        } else {
            Error::Quarantined
        })
    }

    pub fn bind_interrupt<C: DeviceControl>(&mut self, control: &mut C) -> Result<u8, Error> {
        if self.phase != Phase::Initializing || self.interrupt.is_some() {
            return Err(Error::InvalidState);
        }
        let (vector, mode) = control
            .bind_interrupt(self.function.address, self.driver, self.function.generation)
            .map_err(|_| Error::Hardware)?;
        self.interrupt = Some(InterruptGrant {
            function: self.function,
            driver: self.driver,
            lease: self.lease,
            generation: self.function.generation,
            vector,
            mode,
        });
        self.interrupt_masked = true;
        if !(32..=254).contains(&vector) || vector == 128 {
            let masked = control
                .mask_interrupt(
                    self.function.address,
                    self.driver,
                    self.function.generation,
                    vector,
                    mode,
                )
                .is_ok();
            let drained = control
                .synchronize_unbind_interrupt(
                    self.function.address,
                    self.driver,
                    self.function.generation,
                    vector,
                    mode,
                )
                .unwrap_or(false);
            // A drained route is released even if masking failed.
            if drained {
                self.interrupt = None;
            }
            if !masked || !drained {
                self.phase = Phase::Quarantined;
                return Err(Error::Quarantined);
            }
            return Err(Error::Hardware);
        }
        Ok(vector)
    }

    pub fn unmask_interrupt<C: DeviceControl>(&mut self, control: &mut C) -> Result<(), Error> {
        let grant = self.interrupt.ok_or(Error::InvalidState)?;
        self.check_interrupt(&grant)?;
        if !matches!(self.phase, Phase::Initializing | Phase::Ready) || !self.interrupt_masked {
            return Err(Error::InvalidState);
        }
        control
            .unmask_interrupt(
                self.function.address,
                self.driver,
                self.function.generation,
                grant.vector,
                grant.mode,
            )
            .map_err(|_| Error::Hardware)?;
        self.interrupt_masked = false;
        Ok(())
    }

    pub fn acknowledge_interrupt<C: DeviceControl>(
        &self,
        control: &mut C,
        grant: &InterruptGrant,
    ) -> Result<(), Error> {
        self.check_interrupt(grant)?;
        if self.phase != Phase::Ready || self.interrupt_masked {
            return Err(Error::InvalidState);
        }
        control
            .acknowledge_interrupt(
                self.function.address,
                self.driver,
                self.function.generation,
                grant.vector,
                grant.mode,
            )
            .map_err(|_| Error::Hardware)
    }

    pub fn interrupt_grant(&self) -> Result<InterruptGrant, Error> {
        self.interrupt.ok_or(Error::InvalidState)
    }

    pub fn ready(&mut self) -> Result<(), Error> {
        if self.phase != Phase::Initializing || !self.bus_master {
            return Err(Error::InvalidState);
        }
        self.phase = Phase::Ready;
        Ok(())
    }

    /// A `Matched` lease has issued no grant and touched no hardware, so it
    /// goes straight to `Released` (an abandoned match must not pin the
    /// address); later phases must quiesce.
    pub fn revoke(&mut self) -> Result<(), Error> {
        if self.phase == Phase::Matched {
            self.phase = Phase::Released;
            return Ok(());
        }
        if !matches!(
            self.phase,
            Phase::Authorized | Phase::Initializing | Phase::Ready
        ) {
            return Err(Error::InvalidState);
        }
        self.phase = Phase::Revoking;
        Ok(())
    }

    /// Stops the device in a fixed order: bus master off (confirmed by
    /// readback) so no DMA runs during the reset wait, then reset and wait,
    /// then mask and drain the interrupt. Any unconfirmed step quarantines the
    /// lease and keeps its DMA frames pinned. With no DMA left it is `Released`.
    pub fn quiesce<C: DeviceControl>(&mut self, control: &mut C) -> Result<(), Error> {
        if !matches!(self.phase, Phase::Revoking | Phase::Quarantined) {
            return Err(Error::InvalidState);
        }
        self.phase = Phase::Revoking;
        let disabled = control
            .set_bus_master(
                self.function.address,
                self.driver,
                self.function.generation,
                false,
            )
            .is_ok()
            && control
                .bus_master_enabled(self.function.address, self.driver, self.function.generation)
                .is_ok_and(|enabled| !enabled);
        let reset = control
            .reset_and_wait(self.function.address, self.driver, self.function.generation)
            .unwrap_or(false);
        let mut safe = disabled && reset;
        if let Some(interrupt) = self.interrupt {
            let masked = control
                .mask_interrupt(
                    self.function.address,
                    self.driver,
                    self.function.generation,
                    interrupt.vector,
                    interrupt.mode,
                )
                .is_ok();
            let drained = control
                .synchronize_unbind_interrupt(
                    self.function.address,
                    self.driver,
                    self.function.generation,
                    interrupt.vector,
                    interrupt.mode,
                )
                .unwrap_or(false);
            safe &= masked && drained;
            // A drained route is released even if masking failed; a later
            // quiesce must not act on it again.
            if drained {
                self.interrupt = None;
                self.interrupt_masked = true;
            }
        }
        if safe {
            self.bus_master = false;
            self.phase = if self.dma.iter().any(|record| record.live) {
                Phase::Quiesced
            } else {
                Phase::Released
            };
            Ok(())
        } else {
            self.phase = Phase::Quarantined;
            Err(Error::Quarantined)
        }
    }

    pub fn release_dma<const N: usize>(
        &mut self,
        grant: &DmaGrant,
        frames: &mut Frames<N>,
        mut zero: impl FnMut(u64),
    ) -> Result<(), Error> {
        if self.phase != Phase::Quiesced {
            return Err(Error::InvalidState);
        }
        let record = self.record(grant)?;
        record.check_unmapped(frames, self.lease)?;
        record.free(frames, self.lease, &mut zero)?;
        self.dma[grant.slot as usize] = EMPTY_DMA;
        if self.dma.iter().all(|entry| !entry.live) {
            self.phase = Phase::Released;
        }
        Ok(())
    }

    /// Kernel recovery for lost `DmaGrant`s: only after confirmed quiescence,
    /// frees every live DMA record and releases the lease. Every record is
    /// checked before any page is freed, so a refused check frees nothing.
    pub fn release_all_dma<const N: usize>(
        &mut self,
        frames: &mut Frames<N>,
        mut zero: impl FnMut(u64),
    ) -> Result<(), Error> {
        if self.phase != Phase::Quiesced {
            return Err(Error::InvalidState);
        }
        for record in self.dma.iter().filter(|record| record.live) {
            record.check_unmapped(frames, self.lease)?;
        }
        for record in self.dma.iter_mut().filter(|record| record.live) {
            record.free(frames, self.lease, &mut zero)?;
            *record = EMPTY_DMA;
        }
        self.phase = Phase::Released;
        Ok(())
    }

    fn check_binding(&self, driver: DriverId, generation: u64) -> Result<(), Error> {
        if generation != self.function.generation {
            return Err(Error::StaleGeneration);
        }
        if driver != self.driver {
            return Err(Error::Permission);
        }
        Ok(())
    }

    fn check_interrupt(&self, grant: &InterruptGrant) -> Result<(), Error> {
        if grant.generation != self.function.generation {
            return Err(Error::StaleGeneration);
        }
        if grant.function != self.function
            || grant.driver != self.driver
            || grant.lease != self.lease
        {
            return Err(Error::Permission);
        }
        if self.interrupt != Some(*grant) {
            return Err(Error::InvalidState);
        }
        Ok(())
    }

    fn record<'a>(&'a self, grant: &DmaGrant) -> Result<&'a DmaRecord, Error> {
        if grant.generation != self.function.generation {
            return Err(Error::StaleGeneration);
        }
        if grant.function != self.function
            || grant.driver != self.driver
            || grant.lease != self.lease
        {
            return Err(Error::Permission);
        }
        let record = self
            .dma
            .get(grant.slot as usize)
            .filter(|record| record.live && record.id == grant.id)
            .ok_or(Error::InvalidState)?;
        Ok(record)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::Range;

    const DRIVER: DriverId = DriverId(0x4e56_4d45);
    const OTHER_DRIVER: DriverId = DriverId(0x5848_4349);
    const GENERATION: u64 = 9;
    const ADDRESS: PciAddress = PciAddress {
        segment: 0,
        bus: 0,
        device: 4,
        function: 0,
    };

    fn function() -> PciFunction {
        function_with_generation(GENERATION)
    }

    fn function_with_generation(generation: u64) -> PciFunction {
        let mut bars = [PciBar::NONE; 6];
        bars[0] = PciBar::new(0x8000_0000, 0x4000, true).unwrap();
        PciFunction::from_kernel_probe(KernelPciSnapshot {
            address: ADDRESS,
            vendor_id: 0x1234,
            device_id: 0x5678,
            class: 1,
            subclass: 8,
            programming_interface: 2,
            generation,
            bars,
        })
        .unwrap()
    }

    const MATCH: DriverMatch = DriverMatch::new(DRIVER, 0x1234, 0x5678, 1, 8, 2);

    fn matched() -> DeviceLease {
        LeaseRegistry::<1>::new().lease(function(), MATCH).unwrap()
    }

    fn snapshot_with_bars(bars: [PciBar; 6]) -> KernelPciSnapshot {
        KernelPciSnapshot {
            address: ADDRESS,
            vendor_id: 0x1234,
            device_id: 0x5678,
            class: 1,
            subclass: 8,
            programming_interface: 2,
            generation: GENERATION,
            bars,
        }
    }

    struct Control {
        bus_master: bool,
        fail_enable_readback: bool,
        fail_disable_readback: bool,
        reset_ack: bool,
        irq_vector: u8,
        irq_mode: InterruptMode,
        fail_irq_sync: bool,
        fail_irq_mask: bool,
        calls: [u8; 11],
        log: [u8; 32],
        log_len: usize,
    }

    impl Control {
        fn note(&mut self, call: usize) {
            self.calls[call] += 1;
            if self.log_len < self.log.len() {
                self.log[self.log_len] = call as u8;
                self.log_len += 1;
            }
        }
    }

    impl Default for Control {
        fn default() -> Self {
            Self {
                bus_master: false,
                fail_enable_readback: false,
                fail_disable_readback: false,
                reset_ack: false,
                irq_vector: 0,
                irq_mode: InterruptMode::Msi,
                fail_irq_sync: false,
                fail_irq_mask: false,
                calls: [0; 11],
                log: [0; 32],
                log_len: 0,
            }
        }
    }

    impl DeviceControl for Control {
        fn read_config(
            &mut self,
            function: PciAddress,
            driver: DriverId,
            generation: u64,
            offset: u16,
            width: u8,
        ) -> Result<u32, ControlError> {
            assert_eq!(function, ADDRESS);
            assert_eq!(driver, DRIVER);
            assert_eq!(generation, GENERATION);
            assert!(matches!(width, 1 | 2 | 4));
            self.note(10);
            Ok(u32::from(offset))
        }

        fn read_bar(
            &mut self,
            grant: &BarRange,
            offset: u64,
            width: u8,
        ) -> Result<u64, ControlError> {
            assert_eq!(grant.function.address, ADDRESS);
            assert_eq!(grant.driver, DRIVER);
            assert_eq!(grant.generation, GENERATION);
            assert_eq!(grant.bar_index(), 0);
            assert_eq!(grant.physical_base(), 0x8000_0000);
            assert!(matches!(width, 1 | 2 | 4 | 8));
            self.note(8);
            Ok(offset + u64::from(width))
        }

        fn write_bar(
            &mut self,
            grant: &BarRange,
            offset: u64,
            width: u8,
            value: u64,
        ) -> Result<(), ControlError> {
            assert_eq!(grant.function.address, ADDRESS);
            assert_eq!(grant.driver, DRIVER);
            assert_eq!(grant.generation, GENERATION);
            assert_eq!(grant.bar_index(), 0);
            assert!(matches!(width, 1 | 2 | 4 | 8));
            assert_eq!(offset + u64::from(width), 0x14);
            assert_eq!(value, 0x1234);
            self.note(9);
            Ok(())
        }

        fn set_bus_master(
            &mut self,
            function: PciAddress,
            driver: DriverId,
            generation: u64,
            enabled: bool,
        ) -> Result<(), ControlError> {
            assert_eq!(function, ADDRESS);
            assert_eq!(driver, DRIVER);
            assert_eq!(generation, GENERATION);
            self.note(0);
            self.bus_master = enabled;
            Ok(())
        }

        fn bus_master_enabled(
            &mut self,
            function: PciAddress,
            driver: DriverId,
            generation: u64,
        ) -> Result<bool, ControlError> {
            assert_eq!(function, ADDRESS);
            assert_eq!(driver, DRIVER);
            assert_eq!(generation, GENERATION);
            self.note(1);
            if self.bus_master && self.fail_enable_readback
                || !self.bus_master && self.fail_disable_readback
            {
                return Err(ControlError::Failed);
            }
            Ok(self.bus_master)
        }

        fn reset_and_wait(
            &mut self,
            function: PciAddress,
            driver: DriverId,
            generation: u64,
        ) -> Result<bool, ControlError> {
            assert_eq!(function, ADDRESS);
            assert_eq!(driver, DRIVER);
            assert_eq!(generation, GENERATION);
            self.note(2);
            Ok(self.reset_ack)
        }

        fn bind_interrupt(
            &mut self,
            function: PciAddress,
            driver: DriverId,
            generation: u64,
        ) -> Result<(u8, InterruptMode), ControlError> {
            assert_eq!(function, ADDRESS);
            assert_eq!(driver, DRIVER);
            assert_eq!(generation, GENERATION);
            self.note(3);
            Ok((self.irq_vector, self.irq_mode))
        }

        fn mask_interrupt(
            &mut self,
            function: PciAddress,
            driver: DriverId,
            generation: u64,
            vector: u8,
            mode: InterruptMode,
        ) -> Result<(), ControlError> {
            assert_eq!(function, ADDRESS);
            assert_eq!(driver, DRIVER);
            assert_eq!(generation, GENERATION);
            assert_eq!(vector, self.irq_vector);
            assert_eq!(mode, self.irq_mode);
            self.note(4);
            if self.fail_irq_mask {
                Err(ControlError::Failed)
            } else {
                Ok(())
            }
        }

        fn unmask_interrupt(
            &mut self,
            function: PciAddress,
            driver: DriverId,
            generation: u64,
            vector: u8,
            mode: InterruptMode,
        ) -> Result<(), ControlError> {
            assert_eq!(function, ADDRESS);
            assert_eq!(driver, DRIVER);
            assert_eq!(generation, GENERATION);
            assert_eq!(vector, self.irq_vector);
            assert_eq!(mode, self.irq_mode);
            self.note(5);
            Ok(())
        }

        fn acknowledge_interrupt(
            &mut self,
            function: PciAddress,
            driver: DriverId,
            generation: u64,
            vector: u8,
            mode: InterruptMode,
        ) -> Result<(), ControlError> {
            assert_eq!(function, ADDRESS);
            assert_eq!(driver, DRIVER);
            assert_eq!(generation, GENERATION);
            assert_eq!(vector, self.irq_vector);
            assert_eq!(mode, self.irq_mode);
            self.note(6);
            Ok(())
        }

        fn synchronize_unbind_interrupt(
            &mut self,
            function: PciAddress,
            driver: DriverId,
            generation: u64,
            vector: u8,
            mode: InterruptMode,
        ) -> Result<bool, ControlError> {
            assert_eq!(function, ADDRESS);
            assert_eq!(driver, DRIVER);
            assert_eq!(generation, GENERATION);
            assert_eq!(vector, self.irq_vector);
            assert_eq!(mode, self.irq_mode);
            self.note(7);
            Ok(!self.fail_irq_sync)
        }
    }

    fn frames<const N: usize>() -> Frames<N> {
        let mut frames = Frames::new();
        frames.admit(Range::pages(0, N as u64).unwrap(), 7, 8, &[]);
        frames
    }

    fn pages(lease: &DeviceLease, grant: &DmaGrant) -> std::vec::Vec<u64> {
        let range = lease.dma_range(grant).unwrap();
        range.step_by(PAGE as usize).collect()
    }

    fn free_count<const N: usize>(frames: &Frames<N>) -> usize {
        (1..N)
            .filter(|index| frames.owner(*index as u64 * PAGE) == Ok(Owner::Free))
            .count()
    }

    #[test]
    fn bidirectional_context_grant_does_not_change_other_buffer_directions() {
        let mut registry = LeaseRegistry::<1>::new();
        let mut lease = registry.lease(function(), MATCH).unwrap();
        lease.authorize(DRIVER, GENERATION).unwrap();
        lease.begin_initialization().unwrap();
        let mut frames = frames::<8>();
        let read = lease
            .allocate_dma(&mut frames, 4096, DmaDirection::DeviceReads, |_| {})
            .unwrap();
        let write = lease
            .allocate_dma(&mut frames, 4096, DmaDirection::DeviceWrites, |_| {})
            .unwrap();
        let context = lease
            .allocate_dma(&mut frames, 4096, DmaDirection::DeviceReadsWrites, |_| {})
            .unwrap();
        for (grant, direction) in [
            (&read, DmaDirection::DeviceReads),
            (&write, DmaDirection::DeviceWrites),
            (&context, DmaDirection::DeviceReadsWrites),
        ] {
            assert_eq!(lease.dma_direction(grant), Ok(direction));
            let page = pages(&lease, grant)[0];
            assert!(matches!(frames.owner(page), Ok(Owner::Dma(_))));
            assert_eq!(
                frames.free(page, frames.owner(page).unwrap(), |_| panic!("pinned")),
                Err(FrameError::Owner)
            );
            assert_eq!(frames.map(page, true, false, true), Err(FrameError::Owner));
            assert_eq!(
                frames.map(page, false, true, false),
                Err(FrameError::Permission)
            );
        }
    }

    #[test]
    fn live_dma_cannot_be_freed_reallocated_or_readmitted_by_generic_frame_operations() {
        let mut registry = LeaseRegistry::<1>::new();
        let mut lease = registry.lease(function(), MATCH).unwrap();
        lease.authorize(DRIVER, GENERATION).unwrap();
        lease.begin_initialization().unwrap();
        let mut frames = frames::<4>();
        let grant = lease
            .allocate_dma(&mut frames, 64, DmaDirection::DeviceWrites, |_| {})
            .unwrap();
        let page = pages(&lease, &grant)[0];
        let owner = frames.owner(page).unwrap();
        let zeroed = core::cell::Cell::new(0);
        assert_eq!(
            frames.free(page, owner, |_| zeroed.set(zeroed.get() + 1)),
            Err(FrameError::Owner)
        );
        assert_eq!(zeroed.get(), 0);
        assert_eq!(frames.owner(page), Ok(owner));
        assert_eq!(
            frames.free(page, Owner::Kernel, |_| panic!(
                "wrong owner cannot release DMA"
            )),
            Err(FrameError::Owner)
        );
        assert_eq!(
            frames.allocate(owner, |_| panic!("copied DMA owner cannot allocate")),
            Err(FrameError::Owner)
        );
        let mut output = [u64::MAX];
        assert_eq!(
            frames.allocate_many(owner, &mut output, |_| panic!("DMA owner cannot allocate")),
            Err(FrameError::Owner)
        );
        assert_eq!(output, [u64::MAX]);
        frames.admit(Range::pages(0, 4).unwrap(), 7, 8, &[]);
        assert_eq!(frames.owner(page), Ok(owner));
        assert_eq!(
            frames.map(page, false, true, false),
            Err(FrameError::Permission)
        );
        assert_eq!(frames.map(page, true, false, true), Err(FrameError::Owner));
        frames.map(page, true, false, false).unwrap();
        lease.revoke().unwrap();
        let mut control = Control {
            reset_ack: true,
            ..Control::default()
        };
        lease.quiesce(&mut control).unwrap();
        assert_eq!(
            lease.release_dma(&grant, &mut frames, |_| panic!("mapped DMA cannot release")),
            Err(Error::Frame(FrameError::Owner))
        );
        assert_eq!(frames.owner(page), Ok(owner));
        frames.unmap(page, true, false).unwrap();
        lease
            .release_dma(&grant, &mut frames, |_| zeroed.set(zeroed.get() + 1))
            .unwrap();
        assert_eq!(zeroed.get(), 1);
        assert_eq!(frames.owner(page), Ok(Owner::Free));
        assert_eq!(frames.allocate(Owner::Kernel, |_| {}).unwrap(), page);
    }

    #[test]
    fn dma_resource_failure_preserves_existing_pins_records_and_zero_count() {
        let mut lease = matched();
        lease.authorize(DRIVER, GENERATION).unwrap();
        lease.begin_initialization().unwrap();
        let mut frames = frames::<4>();
        let kept = lease
            .allocate_dma(&mut frames, 4097, DmaDirection::DeviceWrites, |_| {})
            .unwrap();
        let taken: [u64; 2] = pages(&lease, &kept).try_into().unwrap();
        let owners = frames.owners;
        let aliases = frames.aliases;
        let records = lease.dma;
        let next_id = lease.next_dma_id;
        assert_eq!(
            lease.allocate_dma(&mut frames, 8192, DmaDirection::DeviceReads, |_| {
                panic!("resource failure must precede zeroing")
            }),
            Err(Error::Frame(FrameError::Exhausted))
        );
        assert_eq!(frames.owners, owners);
        assert_eq!(frames.aliases, aliases);
        assert_eq!(lease.dma, records);
        assert_eq!(lease.next_dma_id, next_id);
        assert_eq!(pages(&lease, &kept), taken);
        for page in taken {
            let owner = frames.owner(page).unwrap();
            assert!(matches!(owner, Owner::Dma(_)));
            assert_eq!(
                frames.free(page, owner, |_| panic!()),
                Err(FrameError::Owner)
            );
        }
    }

    #[test]
    fn dma_release_checks_record_identity_even_when_frame_addresses_match() {
        let mut lease = matched();
        lease.authorize(DRIVER, GENERATION).unwrap();
        lease.begin_initialization().unwrap();
        let mut first = frames::<4>();
        let mut second = frames::<4>();
        let first_grant = lease
            .allocate_dma(&mut first, 4096, DmaDirection::DeviceReads, |_| {})
            .unwrap();
        let second_grant = lease
            .allocate_dma(&mut second, 4096, DmaDirection::DeviceReads, |_| {})
            .unwrap();
        let page = pages(&lease, &first_grant)[0];
        assert_eq!(pages(&lease, &second_grant), [page]);
        let first_owner = first.owner(page).unwrap();
        let second_owner = second.owner(page).unwrap();
        assert_ne!(first_owner, second_owner);
        lease.revoke().unwrap();
        lease
            .quiesce(&mut Control {
                reset_ack: true,
                ..Control::default()
            })
            .unwrap();
        assert_eq!(
            lease.release_dma(&first_grant, &mut second, |_| panic!("wrong record")),
            Err(Error::Frame(FrameError::Owner))
        );
        assert_eq!(
            lease.release_all_dma(&mut first, |_| panic!("all records must preflight")),
            Err(Error::Frame(FrameError::Owner))
        );
        assert_eq!(first.owner(page), Ok(first_owner));
        assert_eq!(second.owner(page), Ok(second_owner));
        lease.release_dma(&first_grant, &mut first, |_| {}).unwrap();
        lease
            .release_dma(&second_grant, &mut second, |_| {})
            .unwrap();
        assert_eq!(first.owner(page), Ok(Owner::Free));
        assert_eq!(second.owner(page), Ok(Owner::Free));
        assert_eq!(lease.phase(), Phase::Released);
    }

    fn initialize<const N: usize>(
        lease: &mut DeviceLease,
        control: &mut Control,
        frames: &mut Frames<N>,
    ) -> DmaGrant {
        lease.authorize(DRIVER, GENERATION).unwrap();
        lease.begin_initialization().unwrap();
        let grant = lease
            .allocate_dma(frames, 4097, DmaDirection::DeviceWrites, |_| {})
            .unwrap();
        assert_eq!(pages(lease, &grant).len(), 2);
        if control.irq_vector != 0 {
            lease.bind_interrupt(control).unwrap();
            lease.unmask_interrupt(control).unwrap();
        }
        lease.enable_bus_master(control).unwrap();
        lease.ready().unwrap();
        grant
    }

    #[test]
    fn exact_match_generation_and_function_bounds() {
        assert_eq!(PciAddress::new(0, 0, 32, 0), Err(Error::InvalidAddress));
        assert_eq!(PciAddress::new(0, 0, 1, 8), Err(Error::InvalidAddress));
        let mut registry = LeaseRegistry::<1>::new();
        assert_eq!(
            registry
                .lease(
                    function(),
                    DriverMatch::new(OTHER_DRIVER, 0x1235, 0x5678, 1, 8, 2)
                )
                .err(),
            Some(Error::NoMatch)
        );
        // A refused match does not claim the function.
        let mut lease = registry.lease(function(), MATCH).unwrap();
        assert_eq!(lease.function_address(), ADDRESS);
        assert_eq!(lease.generation(), GENERATION);
        assert_eq!(
            lease.authorize(OTHER_DRIVER, GENERATION),
            Err(Error::Permission)
        );
        assert_eq!(
            lease.authorize(DRIVER, GENERATION + 1),
            Err(Error::StaleGeneration)
        );
        lease.authorize(DRIVER, GENERATION).unwrap();
    }

    #[test]
    fn stale_dma_and_mmio_grants_do_not_cross_device_generations() {
        let mut registry = LeaseRegistry::<1>::new();
        let mut old = registry.lease(function(), MATCH).unwrap();
        old.authorize(DRIVER, GENERATION).unwrap();
        old.begin_initialization().unwrap();
        let mut frames = frames::<8>();
        let dma = old
            .allocate_dma(&mut frames, 64, DmaDirection::DeviceReads, |_| {})
            .unwrap();
        let bar = old.bar_range(0, true, false).unwrap();
        let mut control = Control {
            reset_ack: true,
            ..Control::default()
        };
        old.revoke().unwrap();
        old.quiesce(&mut control).unwrap();
        old.release_dma(&dma, &mut frames, |_| {}).unwrap();
        registry.retire(&old).unwrap();

        let mut next_generation = registry
            .lease(function_with_generation(GENERATION + 1), MATCH)
            .unwrap();
        next_generation.authorize(DRIVER, GENERATION + 1).unwrap();
        next_generation.begin_initialization().unwrap();
        next_generation
            .allocate_dma(&mut frames, 64, DmaDirection::DeviceReads, |_| {})
            .unwrap();
        assert_eq!(next_generation.dma_range(&dma), Err(Error::StaleGeneration));
        assert_eq!(
            next_generation.read_bar(&mut control, &bar, 0, 4),
            Err(Error::StaleGeneration)
        );
        assert_eq!(control.calls[8], 0);
    }

    #[test]
    fn bar_and_config_grants_are_bounded_and_read_only() {
        let mut lease = matched();
        lease.authorize(DRIVER, GENERATION).unwrap();
        lease.begin_initialization().unwrap();
        let bar = lease.bar_range(0, true, false).unwrap();
        assert_eq!(bar.function_address(), ADDRESS);
        assert_eq!(bar.vendor_device_ids(), (0x1234, 0x5678));
        assert_eq!(bar.driver_id(), DRIVER.value());
        assert_eq!(bar.generation(), GENERATION);
        assert_eq!(
            lease.read_bar(&mut Control::default(), &bar, 0x3ffc, 8),
            Err(Error::Range)
        );
        let mut control = Control::default();
        assert_eq!(lease.read_bar(&mut control, &bar, 0x10, 4), Ok(0x14));
        assert_eq!(control.calls[8], 1);
        assert_eq!(
            lease.write_bar(&mut control, &bar, 0x10, 4, 0x1234),
            Err(Error::Permission)
        );
        assert_eq!(control.calls[9], 0);
        assert_eq!(
            lease.read_bar(&mut control, &bar, u64::MAX - 1, 4),
            Err(Error::Range)
        );
        let writable = lease.bar_range(0, true, true).unwrap();
        assert_eq!(
            lease.write_bar(&mut control, &writable, 0x10, 4, 0x1234),
            Ok(())
        );
        assert_eq!(control.calls[9], 1);
        assert_eq!(lease.bar_range(1, true, false), Err(Error::Permission));
        let config = lease.config_range(0xfc, 4, false).unwrap();
        assert_eq!(lease.config_offset(&config, 0, 4), Ok(0xfc));
        assert_eq!(lease.config_offset(&config, 0, 8), Err(Error::Range));
        assert_eq!(lease.config_range(0xfc, 8, false), Err(Error::Permission));
        assert_eq!(lease.config_range(0x10, 4, true), Err(Error::Permission));
        let config = lease.config_range(0x10, 4, false).unwrap();
        assert_eq!(lease.read_config(&mut control, &config, 0, 4), Ok(0x10));
        assert_eq!(control.calls[10], 1);
    }

    #[test]
    fn config_reads_align_the_absolute_register_not_the_grant_offset() {
        let mut lease = matched();
        lease.authorize(DRIVER, GENERATION).unwrap();
        lease.begin_initialization().unwrap();
        let config = lease.config_range(0x11, 7, false).unwrap();
        let mut control = Control::default();
        assert_eq!(
            lease.read_config(&mut control, &config, 0, 4),
            Err(Error::Range)
        );
        assert_eq!(control.calls[10], 0);
        assert_eq!(lease.read_config(&mut control, &config, 3, 4), Ok(0x14));
        assert_eq!(control.calls[10], 1);
    }

    #[test]
    fn invalid_interrupt_routes_remain_tracked_until_teardown_succeeds() {
        for vector in [0, 31, 128, 255] {
            let mut lease = matched();
            lease.authorize(DRIVER, GENERATION).unwrap();
            lease.begin_initialization().unwrap();
            let mut frames = frames::<8>();
            let before = free_count(&frames);
            let dma = lease
                .allocate_dma(&mut frames, 32, DmaDirection::DeviceReads, |_| {})
                .unwrap();
            let mut control = Control {
                irq_vector: vector,
                fail_irq_sync: true,
                reset_ack: true,
                ..Control::default()
            };
            assert_eq!(lease.bind_interrupt(&mut control), Err(Error::Quarantined));
            assert_eq!(lease.quiesce(&mut control), Err(Error::Quarantined));
            assert_eq!(control.calls[7], 2);
            assert_eq!(
                lease.release_dma(&dma, &mut frames, |_| {}),
                Err(Error::InvalidState)
            );
            assert_eq!(free_count(&frames), before - 1);
            control.fail_irq_sync = false;
            lease.quiesce(&mut control).unwrap();
            assert_eq!(control.calls[7], 3);
            assert!(lease.interrupt.is_none());
            lease.release_dma(&dma, &mut frames, |_| {}).unwrap();
            assert_eq!(free_count(&frames), before);
        }
    }

    #[test]
    fn dma_is_allocator_issued_direction_tagged_and_pinned_until_quiescence() {
        let mut lease = matched();
        lease.authorize(DRIVER, GENERATION).unwrap();
        lease.begin_initialization().unwrap();
        let mut frames = frames::<16>();
        let initial_free = free_count(&frames);
        let zeroed = core::cell::Cell::new(0);
        let grant = lease
            .allocate_dma(&mut frames, 4097, DmaDirection::DeviceWrites, |_| {
                zeroed.set(zeroed.get() + 1)
            })
            .unwrap();
        assert_eq!(zeroed.get(), 2);
        assert_eq!(free_count(&frames), initial_free - 2);
        assert_eq!(lease.dma_direction(&grant), Ok(DmaDirection::DeviceWrites));
        assert_eq!(lease.dma_length(&grant), Ok(4097));
        assert!(pages(&lease, &grant).iter().all(|pa| *pa != 0));
        assert_eq!(
            lease.release_dma(&grant, &mut frames, |_| {}),
            Err(Error::InvalidState)
        );
        assert_eq!(free_count(&frames), initial_free - 2);
        assert_eq!(lease.phase(), Phase::Initializing);
        assert_eq!(
            lease.allocate_dma(
                &mut frames,
                PAGE as usize * (MAX_DMA_PAGES + 1),
                DmaDirection::DeviceReads,
                |_| {}
            ),
            Err(Error::Exhausted)
        );
    }

    #[test]
    fn a_large_grant_is_one_range_and_fails_without_a_trace() {
        const N: usize = 2 * MAX_DMA_PAGES + 5;
        let whole = PAGE as usize * MAX_DMA_PAGES;
        let mut frames = Frames::<N>::new();
        // The last page stays reserved, as firmware memory does.
        frames.admit(Range::pages(0, N as u64 - 1).unwrap(), 7, 8, &[]);
        let at = |index: usize| (index as u64 * PAGE, Owner::Kernel);
        // A taken page in the first part makes the range start behind it.
        let mut taken = [0; 4];
        frames
            .allocate_many(Owner::Kernel, &mut taken, |_| {})
            .unwrap();
        for index in 1..4 {
            frames.free(at(index).0, at(index).1, |_| {}).unwrap();
        }
        let initial = free_count(&frames);
        let mut lease = matched();
        lease.authorize(DRIVER, GENERATION).unwrap();
        lease.begin_initialization().unwrap();
        let mut zeroed = std::vec::Vec::new();
        let grant = lease
            .allocate_dma(&mut frames, whole, DmaDirection::DeviceReads, |page| {
                zeroed.push(page)
            })
            .unwrap();
        assert_eq!(lease.dma_range(&grant), Ok(5 * PAGE..(5 + 256) * PAGE));
        assert_eq!(zeroed, pages(&lease, &grant));
        // Enough pages are free, but not next to each other: only the reserved page
        // would complete the second range.
        assert!(free_count(&frames) >= MAX_DMA_PAGES);
        let left = free_count(&frames);
        let refused = lease.allocate_dma(&mut frames, whole, DmaDirection::DeviceReads, |_| {
            panic!("zeroed a page of a refused range")
        });
        assert_eq!(refused, Err(Error::Frame(FrameError::Exhausted)));
        assert_eq!(free_count(&frames), left);
        assert_eq!(left, initial - MAX_DMA_PAGES);
    }

    #[test]
    fn bus_master_requires_match_authority_and_dma_and_rolls_back() {
        let mut lease = matched();
        let mut control = Control::default();
        assert_eq!(
            lease.enable_bus_master(&mut control),
            Err(Error::InvalidState)
        );
        lease.authorize(DRIVER, GENERATION).unwrap();
        lease.begin_initialization().unwrap();
        assert_eq!(
            lease.enable_bus_master(&mut control),
            Err(Error::InvalidState)
        );
        let mut frames = frames::<8>();
        let grant = lease
            .allocate_dma(&mut frames, 32, DmaDirection::DeviceReads, |_| {})
            .unwrap();
        let second_grant = lease
            .allocate_dma(&mut frames, 32, DmaDirection::DeviceWrites, |_| {})
            .unwrap();
        assert_eq!(
            lease.dma_direction(&second_grant),
            Ok(DmaDirection::DeviceWrites)
        );
        control.fail_enable_readback = true;
        assert_eq!(lease.enable_bus_master(&mut control), Err(Error::Hardware));
        assert!(!control.bus_master);
        assert_eq!(lease.phase(), Phase::Initializing);
        control.fail_disable_readback = true;
        assert_eq!(
            lease.enable_bus_master(&mut control),
            Err(Error::Quarantined)
        );
        assert_eq!(lease.phase(), Phase::Quarantined);
        assert_eq!(lease.dma_range(&grant), Err(Error::InvalidState));
    }

    #[test]
    fn interrupt_binding_is_device_bound_and_teardown_must_drain() {
        let mut lease = matched();
        lease.authorize(DRIVER, GENERATION).unwrap();
        lease.begin_initialization().unwrap();
        let mut control = Control {
            reset_ack: true,
            irq_vector: 64,
            irq_mode: InterruptMode::Msi,
            ..Control::default()
        };
        let vector = lease.bind_interrupt(&mut control).unwrap();
        assert_eq!(vector, 64);
        let grant = lease.interrupt_grant().unwrap();
        assert_eq!(
            lease.acknowledge_interrupt(&mut control, &grant),
            Err(Error::InvalidState)
        );
        let mut frames = frames::<8>();
        lease
            .allocate_dma(&mut frames, 32, DmaDirection::DeviceReads, |_| {})
            .unwrap();
        lease.enable_bus_master(&mut control).unwrap();
        lease.unmask_interrupt(&mut control).unwrap();
        lease.ready().unwrap();
        lease.acknowledge_interrupt(&mut control, &grant).unwrap();
        lease.revoke().unwrap();
        control.fail_irq_sync = true;
        assert_eq!(lease.quiesce(&mut control), Err(Error::Quarantined));
        assert_eq!(lease.phase(), Phase::Quarantined);
        assert_eq!(control.calls[7], 1);
        assert_eq!(lease.interrupt, Some(grant));
    }

    #[test]
    fn only_observed_reset_busmaster_off_and_irq_drain_allow_reuse() {
        let mut lease = matched();
        let mut control = Control {
            reset_ack: true,
            irq_vector: 65,
            irq_mode: InterruptMode::Msix,
            ..Control::default()
        };
        let mut frames = frames::<16>();
        let before = free_count(&frames);
        let grant = initialize(&mut lease, &mut control, &mut frames);
        assert_eq!(pages(&lease, &grant).len(), 2);
        lease.revoke().unwrap();
        lease.quiesce(&mut control).unwrap();
        assert_eq!(lease.phase(), Phase::Quiesced);
        assert_eq!(lease.dma_range(&grant), Err(Error::InvalidState));
        assert!(lease.interrupt.is_none());
        lease.release_dma(&grant, &mut frames, |_| {}).unwrap();
        assert_eq!(free_count(&frames), before);
        assert_eq!(lease.phase(), Phase::Released);
    }

    #[test]
    fn failed_quiescence_keeps_dma_pages_quarantined() {
        let mut lease = matched();
        lease.authorize(DRIVER, GENERATION).unwrap();
        lease.begin_initialization().unwrap();
        let mut frames = frames::<8>();
        let before = free_count(&frames);
        let grant = lease
            .allocate_dma(&mut frames, 4096, DmaDirection::DeviceReads, |_| {})
            .unwrap();
        let page = pages(&lease, &grant)[0];
        let owner = frames.owner(page).unwrap();
        let mut control = Control {
            reset_ack: false,
            ..Control::default()
        };
        lease.enable_bus_master(&mut control).unwrap();
        lease.ready().unwrap();
        lease.revoke().unwrap();
        assert_eq!(lease.quiesce(&mut control), Err(Error::Quarantined));
        assert_eq!(
            lease.release_dma(&grant, &mut frames, |_| {}),
            Err(Error::InvalidState)
        );
        assert_eq!(free_count(&frames), before - 1);
        assert_eq!(
            frames.free(page, owner, |_| panic!("quarantined pin")),
            Err(FrameError::Owner)
        );
        assert_eq!(frames.owner(page), Ok(owner));
        control.reset_ack = true;
        control.fail_disable_readback = true;
        assert_eq!(lease.quiesce(&mut control), Err(Error::Quarantined));
        assert_eq!(free_count(&frames), before - 1);
        assert_eq!(
            frames.free(page, owner, |_| panic!("unconfirmed disable")),
            Err(FrameError::Owner)
        );
        control.fail_disable_readback = false;
        lease.quiesce(&mut control).unwrap();
        lease.release_dma(&grant, &mut frames, |_| {}).unwrap();
        assert_eq!(free_count(&frames), before);
    }

    #[test]
    fn completed_quiescence_releases_only_the_original_grant_once() {
        let mut lease = matched();
        lease.authorize(DRIVER, GENERATION).unwrap();
        lease.begin_initialization().unwrap();
        let mut frames = frames::<8>();
        let before = free_count(&frames);
        let grant = lease
            .allocate_dma(&mut frames, 4096, DmaDirection::DeviceReads, |_| {})
            .unwrap();
        let mut control = Control {
            reset_ack: true,
            ..Control::default()
        };
        lease.enable_bus_master(&mut control).unwrap();
        lease.ready().unwrap();
        lease.revoke().unwrap();
        lease.quiesce(&mut control).unwrap();
        lease.release_dma(&grant, &mut frames, |_| {}).unwrap();
        assert_eq!(free_count(&frames), before);
        assert_eq!(lease.phase(), Phase::Released);
        assert_eq!(
            lease.release_dma(&grant, &mut frames, |_| {}),
            Err(Error::InvalidState)
        );
    }

    #[test]
    fn second_live_lease_for_the_same_function_is_refused() {
        let mut registry = LeaseRegistry::<2>::new();
        let mut first = registry.lease(function(), MATCH).unwrap();
        assert_eq!(
            registry.lease(function(), MATCH).err(),
            Some(Error::Duplicate)
        );
        assert_eq!(
            registry
                .lease(function_with_generation(GENERATION + 1), MATCH)
                .err(),
            Some(Error::Duplicate)
        );
        assert_eq!(registry.retire(&first), Err(Error::InvalidState));
        first.authorize(DRIVER, GENERATION).unwrap();
        first.revoke().unwrap();
        first
            .quiesce(&mut Control {
                reset_ack: true,
                ..Control::default()
            })
            .unwrap();
        registry.retire(&first).unwrap();
        assert_eq!(registry.retire(&first), Err(Error::InvalidState));
        registry.lease(function(), MATCH).unwrap();
    }

    #[test]
    fn grants_do_not_cross_leases_from_different_registries() {
        let mut one = LeaseRegistry::<1>::new();
        let mut two = LeaseRegistry::<1>::new();
        let mut frames = frames::<16>();
        let mut control = Control {
            reset_ack: true,
            irq_vector: 64,
            ..Control::default()
        };
        let mut first = one.lease(function(), MATCH).unwrap();
        let mut second = two.lease(function(), MATCH).unwrap();
        let first_dma = initialize(&mut first, &mut control, &mut frames);
        let _second_dma = initialize(&mut second, &mut control, &mut frames);
        let first_bar = first.bar_range(0, true, true).unwrap();
        assert!(matches!(
            second.dma_range(&first_dma),
            Err(Error::Permission)
        ));
        assert!(matches!(
            second.read_bar(&mut control, &first_bar, 0, 4),
            Err(Error::StaleGeneration)
        ));
        assert_eq!(two.retire(&first), Err(Error::InvalidState));
    }

    #[test]
    fn grants_from_a_retired_lease_are_rejected_by_its_successor() {
        let mut registry = LeaseRegistry::<1>::new();
        let mut frames = frames::<16>();
        let mut control = Control {
            reset_ack: true,
            irq_vector: 64,
            ..Control::default()
        };
        let mut first = registry.lease(function(), MATCH).unwrap();
        let old_dma = initialize(&mut first, &mut control, &mut frames);
        let old_bar = first.bar_range(0, true, true).unwrap();
        let old_config = first.config_range(0x10, 4, false).unwrap();
        let old_irq = first.interrupt_grant().unwrap();
        first.revoke().unwrap();
        first.quiesce(&mut control).unwrap();
        first.release_dma(&old_dma, &mut frames, |_| {}).unwrap();
        registry.retire(&first).unwrap();

        // Same function and generation, so slot 0 / DMA id 1 / vector 64 recur.
        let mut second = registry.lease(function(), MATCH).unwrap();
        let new_dma = initialize(&mut second, &mut control, &mut frames);
        let held = free_count(&frames);
        let calls = control.calls;
        assert!(matches!(second.dma_range(&old_dma), Err(Error::Permission)));
        assert!(matches!(
            second.read_bar(&mut control, &old_bar, 0, 4),
            Err(Error::StaleGeneration)
        ));
        assert!(matches!(
            second.write_bar(&mut control, &old_bar, 0x10, 4, 0x1234),
            Err(Error::StaleGeneration)
        ));
        assert!(matches!(
            second.read_config(&mut control, &old_config, 0, 4),
            Err(Error::StaleGeneration)
        ));
        assert!(matches!(
            second.acknowledge_interrupt(&mut control, &old_irq),
            Err(Error::Permission)
        ));
        assert_eq!(control.calls, calls);
        second.revoke().unwrap();
        second.quiesce(&mut control).unwrap();
        assert!(second.release_dma(&old_dma, &mut frames, |_| {}).is_err());
        assert_eq!(free_count(&frames), held);
        second.release_dma(&new_dma, &mut frames, |_| {}).unwrap();
        assert_eq!(second.phase(), Phase::Released);
    }

    #[test]
    fn lease_without_dma_reaches_released_after_quiescence() {
        let mut registry = LeaseRegistry::<1>::new();
        let mut lease = registry.lease(function(), MATCH).unwrap();
        lease.authorize(DRIVER, GENERATION).unwrap();
        lease.begin_initialization().unwrap();
        lease.revoke().unwrap();
        lease
            .quiesce(&mut Control {
                reset_ack: true,
                ..Control::default()
            })
            .unwrap();
        assert_eq!(lease.phase(), Phase::Released);
        registry.retire(&lease).unwrap();
    }

    #[test]
    fn quiesce_disables_bus_master_before_reset_and_interrupt_drain() {
        let mut lease = matched();
        let mut control = Control {
            reset_ack: true,
            irq_vector: 64,
            ..Control::default()
        };
        let mut frames = frames::<16>();
        initialize(&mut lease, &mut control, &mut frames);
        lease.revoke().unwrap();
        let start = control.log_len;
        lease.quiesce(&mut control).unwrap();
        // set_bus_master(false), readback, reset_and_wait, mask, drain.
        assert_eq!(&control.log[start..control.log_len], &[0, 1, 2, 4, 7]);
    }

    #[test]
    fn kernel_probe_rejects_overlapping_bars_in_one_address_space() {
        let mut bars = [PciBar::NONE; 6];
        bars[0] = PciBar::new(0x8000_0000, 0x4000, true).unwrap();
        bars[2] = PciBar::new(0x8000_2000, 0x1000, true).unwrap();
        assert_eq!(
            PciFunction::from_kernel_probe(snapshot_with_bars(bars)),
            Err(Error::InvalidBar)
        );
        bars[2] = bars[0];
        assert_eq!(
            PciFunction::from_kernel_probe(snapshot_with_bars(bars)),
            Err(Error::InvalidBar)
        );
        bars[2] = PciBar::new(0x8000_4000, 0x1000, true).unwrap();
        bars[3] = PciBar::new(0x8000_0000, 0x100, false).unwrap();
        assert!(PciFunction::from_kernel_probe(snapshot_with_bars(bars)).is_ok());
    }

    #[test]
    fn abandoned_match_releases_its_address_without_hardware() {
        let mut registry = LeaseRegistry::<1>::new();
        let mut abandoned = registry.lease(function(), MATCH).unwrap();
        abandoned.revoke().unwrap();
        assert_eq!(abandoned.phase(), Phase::Released);
        registry.retire(&abandoned).unwrap();
        let mut next = registry.lease(function(), MATCH).unwrap();
        // The abandoned lease stays dead: it can never be authorized again.
        assert_eq!(
            abandoned.authorize(DRIVER, GENERATION),
            Err(Error::InvalidState)
        );
        assert_eq!(abandoned.revoke(), Err(Error::InvalidState));
        assert_eq!(registry.retire(&abandoned), Err(Error::InvalidState));
        next.authorize(DRIVER, GENERATION).unwrap();
    }

    #[test]
    fn lost_dma_grants_are_freed_only_after_quiescence() {
        let mut registry = LeaseRegistry::<1>::new();
        let mut lease = registry.lease(function(), MATCH).unwrap();
        let mut control = Control {
            reset_ack: true,
            ..Control::default()
        };
        let mut frames = frames::<16>();
        let before = free_count(&frames);
        let mapped = {
            let lost = initialize(&mut lease, &mut control, &mut frames);
            pages(&lease, &lost)[1]
        }; // The only DmaGrant is gone here.
        lease.revoke().unwrap();
        assert_eq!(
            lease.release_all_dma(&mut frames, |_| {}),
            Err(Error::InvalidState)
        );
        control.reset_ack = false;
        assert_eq!(lease.quiesce(&mut control), Err(Error::Quarantined));
        assert_eq!(
            lease.release_all_dma(&mut frames, |_| {}),
            Err(Error::InvalidState)
        );
        assert_eq!(free_count(&frames), before - 2);
        control.reset_ack = true;
        lease.quiesce(&mut control).unwrap();
        assert_eq!(lease.phase(), Phase::Quiesced);
        // A still-mapped page refuses the whole release and frees nothing.
        frames.map(mapped, false, false, false).unwrap();
        assert_eq!(
            lease.release_all_dma(&mut frames, |_| {}),
            Err(Error::Frame(FrameError::Owner))
        );
        assert_eq!(free_count(&frames), before - 2);
        assert_eq!(lease.phase(), Phase::Quiesced);
        frames.unmap(mapped, false, false).unwrap();
        let zeroed = core::cell::Cell::new(0);
        lease
            .release_all_dma(&mut frames, |_| zeroed.set(zeroed.get() + 1))
            .unwrap();
        assert_eq!(zeroed.get(), 2);
        assert_eq!(free_count(&frames), before);
        assert_eq!(lease.phase(), Phase::Released);
        registry.retire(&lease).unwrap();
    }

    #[test]
    fn release_all_dma_preflights_every_record_before_freeing_any() {
        let mut registry = LeaseRegistry::<1>::new();
        let mut lease = registry.lease(function(), MATCH).unwrap();
        let mut control = Control {
            reset_ack: true,
            ..Control::default()
        };
        let mut frames = frames::<16>();
        let before = free_count(&frames);
        lease.authorize(DRIVER, GENERATION).unwrap();
        lease.begin_initialization().unwrap();
        let kept = lease
            .allocate_dma(&mut frames, 4096, DmaDirection::DeviceWrites, |_| {})
            .unwrap();
        let mapped = {
            let second = lease
                .allocate_dma(&mut frames, 4096, DmaDirection::DeviceReads, |_| {})
                .unwrap();
            pages(&lease, &second)[0]
        }; // Only the first grant survives.
        lease.enable_bus_master(&mut control).unwrap();
        lease.ready().unwrap();
        lease.revoke().unwrap();
        lease.quiesce(&mut control).unwrap();
        // A mapped page in the SECOND record must stop the release before the
        // first record is freed: no half-freed state.
        frames.map(mapped, false, false, false).unwrap();
        assert_eq!(
            lease.release_all_dma(&mut frames, |_| {}),
            Err(Error::Frame(FrameError::Owner))
        );
        assert_eq!(free_count(&frames), before - 2);
        assert_eq!(lease.phase(), Phase::Quiesced);
        frames.unmap(mapped, false, false).unwrap();
        lease.release_all_dma(&mut frames, |_| {}).unwrap();
        assert_eq!(free_count(&frames), before);
        assert_eq!(lease.phase(), Phase::Released);
        // The still-held grant is dead: no double free or reuse.
        assert_eq!(
            lease.release_dma(&kept, &mut frames, |_| {}),
            Err(Error::InvalidState)
        );
        assert!(lease.dma_range(&kept).is_err());
        assert_eq!(free_count(&frames), before);
        registry.retire(&lease).unwrap();
    }

    #[test]
    fn release_all_dma_is_refused_while_ready() {
        let mut lease = matched();
        let mut control = Control::default();
        let mut frames = frames::<16>();
        let before = free_count(&frames);
        initialize(&mut lease, &mut control, &mut frames);
        assert_eq!(
            lease.release_all_dma(&mut frames, |_| {}),
            Err(Error::InvalidState)
        );
        assert_eq!(free_count(&frames), before - 2);
        assert_eq!(lease.phase(), Phase::Ready);
    }

    #[test]
    fn drained_route_is_forgotten_even_when_masking_failed() {
        let mut lease = matched();
        let mut control = Control {
            reset_ack: true,
            irq_vector: 64,
            ..Control::default()
        };
        let mut frames = frames::<16>();
        let grant = initialize(&mut lease, &mut control, &mut frames);
        lease.revoke().unwrap();
        control.fail_irq_mask = true;
        assert_eq!(lease.quiesce(&mut control), Err(Error::Quarantined));
        assert_eq!(
            lease.release_dma(&grant, &mut frames, |_| {}),
            Err(Error::InvalidState)
        );
        assert!(lease.interrupt.is_none());
        let (masks, drains) = (control.calls[4], control.calls[7]);
        lease.quiesce(&mut control).unwrap();
        assert_eq!((control.calls[4], control.calls[7]), (masks, drains));
        lease.release_dma(&grant, &mut frames, |_| {}).unwrap();
    }

    #[test]
    fn drained_invalid_route_is_forgotten_even_when_masking_failed() {
        let mut lease = matched();
        lease.authorize(DRIVER, GENERATION).unwrap();
        lease.begin_initialization().unwrap();
        let mut control = Control {
            reset_ack: true,
            irq_vector: 128,
            fail_irq_mask: true,
            ..Control::default()
        };
        assert_eq!(lease.bind_interrupt(&mut control), Err(Error::Quarantined));
        assert!(lease.interrupt.is_none());
        lease.quiesce(&mut control).unwrap();
        assert_eq!((control.calls[4], control.calls[7]), (1, 1));
        assert_eq!(lease.phase(), Phase::Released);
    }

    #[test]
    fn out_of_range_arguments_report_range() {
        let mut lease = matched();
        lease.authorize(DRIVER, GENERATION).unwrap();
        lease.begin_initialization().unwrap();
        assert_eq!(lease.bar_range(6, true, false), Err(Error::Range));
        let mut frames = frames::<8>();
        assert_eq!(
            lease.allocate_dma(
                &mut frames,
                u32::MAX as usize + 1,
                DmaDirection::DeviceReads,
                |_| {}
            ),
            Err(Error::Range)
        );
    }
}
