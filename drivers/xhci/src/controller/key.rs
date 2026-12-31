//! A security key: packets of 64 bytes, each way at most one at a time. Nothing here reads them.
use super::*;
use nieuw_os_usb_core::security_key::{select, PACKET, REPORT_START};

/// Keys that are known at the same time. The next one is no key.
pub(super) const KEYS: usize = if cfg!(feature = "security-key") { 2 } else { 0 };

/// Places for a mark, one for each device.
pub(super) const MARKS: usize = if cfg!(feature = "security-key") {
    DEVICES
} else {
    0
};

/// One packet of the key protocol.
#[cfg(feature = "security-key")]
pub type Packet = [u8; PACKET_BYTES];
#[cfg(feature = "security-key")]
const PACKET_BYTES: usize = PACKET as usize;
/// In the first page of the device: the report buffer of the mouse, and its second half.
#[cfg(feature = "security-key")]
const FROM: usize = REPORTS + REPORT_BYTES;
#[cfg(feature = "security-key")]
const TO: usize = FROM + REPORT_BYTES / 2;

/// The key left, or it broke the protocol. Its lifetime never comes back.
#[cfg(feature = "security-key")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Gone;

#[derive(Debug)]
pub(super) struct Key {
    /// Its place in `devices`.
    index: usize,
    interface: u8,
    from: Pipe,
    to: Pipe,
    /// A packet of the device waits in its buffer.
    full: bool,
}

#[derive(Debug)]
struct Pipe {
    /// Device context index of the endpoint (4.5.1).
    endpoint: u8,
    interval: u8,
    ring: Ring,
    pending: Option<u64>,
}

impl Key {
    pub(super) fn find(configuration: &[u8], speed: Speed, index: usize) -> Option<Self> {
        let found = select(configuration, speed)?;
        let pipe = |endpoint: u8, interval, ring| Pipe {
            endpoint,
            interval,
            ring: Ring::new(FIRST_DEVICE + 2 * index + 1, RING_BYTES * ring),
            pending: None,
        };
        Some(Self {
            index,
            interface: found.interface_number,
            from: pipe((found.input.address & 15) * 2 + 1, found.input.interval, 2),
            to: pipe(found.output.address * 2, found.output.interval, 3),
            full: false,
        })
    }
    pub(super) fn is_of(&self, index: usize) -> bool {
        self.index == index
    }
    pub(super) fn endpoints(&self) -> [(u8, u16, Ring, u8); 2] {
        [&self.from, &self.to].map(|pipe| (pipe.endpoint, PACKET, pipe.ring, pipe.interval))
    }
    pub(super) fn numbers(&self) -> [u8; 2] {
        [self.from.endpoint, self.to.endpoint]
    }
}

impl<A: Access> Controller<A> {
    pub(super) fn forget_key(&mut self, index: usize) {
        for key in &mut self.keys {
            if key.as_ref().is_some_and(|key| key.is_of(index)) {
                *key = None;
            }
        }
    }
    pub(super) fn is_marked(&self, index: usize) -> bool {
        self.marks.get(index) == Some(&true)
    }
    fn key_of(&mut self, index: usize) -> Option<&mut Key> {
        self.keys.iter_mut().flatten().find(|key| key.is_of(index))
    }
    /// Asks for the start of the report descriptor (HID 1.11, 7.1.1). False when there is no key.
    pub(super) fn ask_report(&mut self, job: &mut Job, now: u64) -> bool {
        let Some(interface) = self
            .key_of(usize::from(job.slot) - 1)
            .map(|key| key.interface)
        else {
            return false;
        };
        let length = REPORT_START.len() as u8;
        self.control(job, now, [0x81, 6, 0, 0x22, interface, 0, length, 0]);
        job.step = Step::Report;
        true
    }
    /// The report descriptor starts as that of a key.
    pub(super) fn is_key(&self, length: usize) -> bool {
        let mut start = [0; 8];
        load(&self.access, DATA, 0, &mut start);
        length == REPORT_START.len() && start.starts_with(&REPORT_START)
    }

    /// The end of a transfer of a key. False when it belongs to something else.
    pub(super) fn key_packet(
        &mut self,
        index: usize,
        endpoint: u8,
        pointer: u64,
        code: u8,
        left: usize,
    ) -> bool {
        let Some(key) = self.key_of(index) else {
            return false;
        };
        let from = key.from.endpoint == endpoint;
        let pipe = if from { &mut key.from } else { &mut key.to };
        if pipe.endpoint != endpoint || pipe.pending != Some(pointer) {
            return false;
        }
        pipe.pending = None;
        key.full |= from;
        let Some(Some(device)) = self.devices.get_mut(index) else {
            return true;
        };
        // Every packet has its full length (CTAP 2.3, 11.2.4).
        if code != SUCCESS || left != 0 {
            device.leaving = true;
        } else if !device.leaving {
            let place = device.place;
            if let Some(failures) = self.failures(place) {
                *failures = 0;
            }
        }
        true
    }
}

#[cfg(feature = "security-key")]
impl<A: Access> Controller<A> {
    /// The first key that came after the one with this generation.
    pub fn key_after(&self, generation: u64) -> Option<Lifetime> {
        let ready = |device: &&Device| {
            device.ready && !device.leaving && device.lifetime.generation > generation
        };
        let keys = self.keys.iter().flatten();
        keys.filter_map(|key| self.devices[key.index].as_ref())
            .filter(ready)
            .map(|device| device.lifetime)
            .min_by_key(|lifetime| lifetime.generation)
    }
    fn key(&mut self, lifetime: Lifetime) -> Result<(usize, &mut Key), Gone> {
        let index = self.devices.iter().position(|device| {
            device.as_ref().is_some_and(|device| {
                device.ready && !device.leaving && device.lifetime == lifetime
            })
        });
        let index = index.ok_or(Gone)?;
        Ok((index, self.key_of(index).ok_or(Gone)?))
    }
    /// Gives the key a packet. False while the last one is still under way.
    pub fn key_send(&mut self, lifetime: Lifetime, packet: &Packet) -> Result<bool, Gone> {
        let (index, key) = self.key(lifetime)?;
        if key.to.pending.is_some() {
            return Ok(false);
        }
        let page = FIRST_DEVICE + 2 * index;
        for (word, bytes) in packet.as_chunks::<4>().0.iter().enumerate() {
            let at = TO + word * 4;
            self.access.store32(page, at, u32::from_le_bytes(*bytes));
        }
        self.transfer(index, false);
        Ok(true)
    }
    /// Takes the packet that came, or asks the key for one.
    pub fn key_receive(&mut self, lifetime: Lifetime) -> Result<Option<Packet>, Gone> {
        let (index, key) = self.key(lifetime)?;
        if core::mem::take(&mut key.full) {
            let mut packet = [0; PACKET_BYTES];
            self.access.barrier();
            load(&self.access, FIRST_DEVICE + 2 * index, FROM, &mut packet);
            return Ok(Some(packet));
        }
        if key.from.pending.is_none() {
            self.transfer(index, true);
        }
        Ok(None)
    }
    /// Its owner ends: a packet that waits is for nobody else.
    pub fn key_forget(&mut self, lifetime: Lifetime) {
        let Ok((index, key)) = self.key(lifetime) else {
            return;
        };
        if core::mem::take(&mut key.full) {
            for at in (0..PACKET_BYTES).step_by(4) {
                self.access.store32(FIRST_DEVICE + 2 * index, FROM + at, 0);
            }
        }
    }
    fn transfer(&mut self, index: usize, from: bool) {
        let buffer = if from { FROM } else { TO };
        let buffer = self.access.address(FIRST_DEVICE + 2 * index) + buffer as u64;
        let mut keys = self.keys.iter_mut().flatten();
        let Some(key) = keys.find(|key| key.is_of(index)) else {
            return;
        };
        let pipe = if from { &mut key.from } else { &mut key.to };
        let entry = pipe
            .ring
            .push(&mut self.access, buffer, PACKET.into(), INTERRUPT_TRANSFER);
        pipe.pending = Some(entry);
        let endpoint = pipe.endpoint;
        self.ring_doorbell(index as u8 + 1, endpoint);
    }
}
