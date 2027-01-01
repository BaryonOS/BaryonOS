//! The driver against a model of a controller with devices, which can break every rule.
use nieuw_os_usb_core::boot_session::Changes;
use nieuw_os_xhci_probe::controller::{
    ownership, pages_needed, written, Access, Controller, Error, Event, Reason, Takeover,
    PAGE_BYTES,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

const LEGACY: usize = 0x500; // extended capabilities, behind the port registers
const RUNTIME: usize = 0x600;
const DOORBELLS: usize = 0x700;
const OPERATIONAL: usize = 0x40;
const STATUS: usize = OPERATIONAL + 4;
const CRCR: usize = OPERATIONAL + 0x18;
const PORTS: usize = 4; // 1 and 2 are USB 3, 3 and 4 are USB 2
const REGISTERS: usize = 0x1000;
/// Three for the scratchpad, and one for the blocks of a stick.
const PAGES: usize = 40 + cfg!(feature = "usb-storage") as usize;

#[derive(Clone)]
struct Usb {
    speed: u32,
    device: [u8; 8],
    configuration: Vec<u8>,
    short_header: Option<[u8; 9]>,
    /// Request and completion code: that request fails once for each entry. With code
    /// `SILENT` it is never answered.
    faults: Vec<(u8, u8)>,
    /// The start of the report descriptor of its security key, or the completion code instead.
    report: Result<Vec<u8>, u8>,
}
const SILENT: u8 = 255;
fn interface(number: u8, protocol: u8, endpoint: u8, packet: u8) -> Vec<u8> {
    let mut bytes = vec![9, 4, number, 0, 1, 3, 1, protocol, 0];
    bytes.extend([9, 0x21, 0x11, 1, 0, 1, 0x22, 63, 0]);
    bytes.extend([7, 5, 0x80 | endpoint, 3, packet, 0, 10]);
    bytes
}
fn usb(speed: u32, packet: u8, interfaces: &[Vec<u8>]) -> Usb {
    let total = 9 + interfaces.iter().map(Vec::len).sum::<usize>();
    let count = interfaces.len() as u8;
    let mut configuration = vec![9, 2, total as u8, 0, count, 1, 0, 0x80, 50];
    configuration.extend(interfaces.concat());
    Usb {
        speed,
        device: [18, 1, 0, 2, 0, 0, 0, packet],
        configuration,
        short_header: None,
        faults: Vec::new(),
        report: Err(6),
    }
}
fn keyboard() -> Usb {
    usb(2, 8, &[interface(0, 1, 1, 8)])
}
/// A wireless receiver: keyboard, mouse and something else, with large packets.
fn receiver() -> Usb {
    let mut other = interface(2, 0, 3, 32);
    other[6] = 0;
    usb(
        1,
        64,
        &[interface(0, 1, 1, 8), interface(1, 2, 2, 16), other],
    )
}

fn hub(speed: u32) -> Usb {
    let mut configuration = vec![9, 2, 25, 0, 1, 1, 0, 0xe0, 0, 9, 4, 0, 0, 1, 9, 0, 0, 0];
    configuration.extend([7, 5, 0x81, 3, 1, 0, 12]);
    Usb {
        speed,
        device: [18, 1, 0, 2, 9, 0, 0, 64],
        configuration,
        short_header: None,
        faults: Vec::new(),
        report: Err(6),
    }
}
/// The place of a device is its root port and then, in steps of 4 bits from bit 8, the port
/// of each hub on the way: 0x213 is port 2 of the hub on port 1 of the hub on root port 3.
///
fn behind(place: usize, port: usize) -> usize {
    place | port << (8 + 4 * depth(place))
}
fn depth(place: usize) -> usize {
    (0..5)
        .take_while(|tier| place >> (8 + 4 * tier) != 0)
        .count()
}
/// The hub of a place and the port on it, or the root port.
fn parent(place: usize) -> Option<(usize, usize)> {
    let shift = 4 + 4 * depth(place);
    (place > 0xff).then(|| (place & ((1 << shift) - 1), place >> shift))
}
fn is_behind(place: usize, hub: usize) -> bool {
    let mut next = parent(place);
    while let Some((at, _)) = next {
        if at == hub {
            return true;
        }
        next = parent(at);
    }
    false
}
const HUB_PORTS: usize = 4;

/// A slot of the controller: its port and, for each endpoint, the place in its ring.
#[derive(Clone)]
struct Slot {
    port: usize,
    /// Number of ports, when the driver said that this is a hub.
    ports: u32,
    rings: [Option<(u64, u32)>; 32],
    /// Entry, buffer and length of a transfer that waits for a report.
    waiting: [Option<(u64, u64, u32)>; 32],
    halted: [bool; 32],
    /// The next packet of a bulk endpoint is an odd one.
    odd: [bool; 32],
}

struct World {
    forbid_writes: bool,
    registers: Vec<u32>,
    dma_pages: Vec<usize>,
    memory: Vec<[u32; PAGE_BYTES / 4]>,
    usb: BTreeMap<usize, Usb>,
    /// State and changes of the hub ports that have power.
    hub_ports: BTreeMap<usize, u32>,
    hub_resets: Vec<(usize, u64)>,
    /// The next device on this hub port comes at the worst moment.
    race: usize,
    /// What a hub says about its number of ports.
    hub_count: u8,
    /// wHubStatus and wHubChange, independent of the individual port flags.
    hub_status: BTreeMap<usize, u32>,
    /// Change the enabled port reply without changing the simulated wire.
    reset_reply_xor: u32,
    reset_reply_seen: bool,
    /// Bytes of a port status that arrive.
    status_bytes: usize,
    /// When a hub turned its last port on.
    hub_power: BTreeMap<usize, u64>,
    power_requests: Vec<usize>,
    /// The reset of this hub port never ends.
    endless: usize,
    slots: Vec<Option<Slot>>,
    command: (u64, u32),
    event: (usize, u32),
    /// Every event comes twice.
    double: bool,
    dead_commands: bool,
    wrong_slot: Option<u32>,
    /// The device on this port never answers when it gets its address.
    silent: usize,
    /// Entry of the command that waits for that device.
    hung: Option<u64>,
    /// The ring was aborted, and its last event has not come yet.
    stopped: bool,
    aborted: Option<u64>,
    /// Until then, the controller does no command.
    busy: u64,
    clock: u64,
    /// A port reset takes time, and its start too.
    slow_reset: bool,
    resetting: Option<(usize, u64)>,
    /// The firmware keeps the controller.
    firmware: bool,
    /// The interrupts of the firmware cannot be turned off.
    fixed_control: bool,
    /// The controller does not halt, reset or start.
    stuck: bool,
    /// Changes about one in this many values that the driver reads.
    noise: u64,
    seed: u64,
    commands: usize,
    /// A failed split control occupies the nearest high-speed hub's shared TT.
    tt_dirty: BTreeMap<usize, (u8, u8)>,
    tt_clears: Vec<(usize, [u8; 8])>,
    control_log: Vec<(usize, [u8; 8])>,
    tt_resets: Vec<(usize, (u8, u8))>,
    tt_assert_clean: bool,
    clear_fault: Option<(u8, u8)>,
    clear_wrong_slot: bool,
    slot_context_override: Option<u32>,
    stop_delay: u64,
    stop_missing: bool,
    stop_wrong_slot: bool,
    stop_reply: Option<(u8, u32)>,
    tt_stops: Vec<(usize, u32, u32, u64)>,
    /// The next command of this kind fails with this code.
    fail_command: Option<(u32, u32)>,
    #[cfg(feature = "usb-storage")]
    sticks: BTreeMap<usize, usb_stick::Stick>,
}
#[derive(Clone)]
struct Model(Rc<RefCell<World>>);

fn port_register(port: usize) -> usize {
    (OPERATIONAL + 0x400 + (port - 1) * 16) / 4
}
fn transfer_event(slot: usize, target: usize) -> u32 {
    32 << 10 | (target as u32) << 16 | (slot as u32) << 24
}

impl World {
    fn random(&mut self) -> u64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed
    }
    fn disturb(&mut self, value: u32) -> u32 {
        if self.noise == 0 || !self.random().is_multiple_of(self.noise) {
            return value;
        }
        match self.random() % 4 {
            0 => 0,
            1 => value ^ 1 << (self.random() % 32),
            2 => value ^ 1 << (24 + self.random() % 8),
            _ => self.random() as u32,
        }
    }
    /// The controller must never get an address outside the pages of the driver.
    fn at(&self, address: u64) -> (usize, usize) {
        let page = (address >> 13) as usize - 1;
        let offset = (address & 0x1fff) as usize;
        assert!(page < self.memory.len() && offset < PAGE_BYTES && offset.is_multiple_of(4));
        (page, offset / 4)
    }
    fn word(&self, address: u64) -> u32 {
        let (page, word) = self.at(address);
        self.memory[page][word]
    }
    fn long(&self, address: u64) -> u64 {
        u64::from(self.word(address)) | u64::from(self.word(address + 4)) << 32
    }
    fn bytes(&mut self, address: u64, bytes: &[u8]) {
        for (i, byte) in bytes.iter().enumerate() {
            let (page, word) = self.at((address + i as u64) & !3);
            let shift = (address as usize + i) % 4 * 8;
            assert!(written(page), "the controller writes page {page}");
            let old = &mut self.memory[page][word];
            *old = *old & !(0xff << shift) | u32::from(*byte) << shift;
        }
    }
    fn endpoint_state_address(&self, slot: usize) -> u64 {
        self.long(self.register64(OPERATIONAL + 0x30) + slot as u64 * 8) + 64
    }
    fn ep0_state(&self, slot: usize) -> u32 {
        self.word(self.endpoint_state_address(slot)) & 7
    }
    fn ep0_set_state(&mut self, slot: usize, state: u32) {
        self.bytes(self.endpoint_state_address(slot), &state.to_le_bytes());
    }
    fn register64(&self, offset: usize) -> u64 {
        u64::from(self.registers[offset / 4]) | u64::from(self.registers[offset / 4 + 1]) << 32
    }
    fn event(&mut self, event: [u32; 3]) {
        for _ in 0..1 + usize::from(self.double) {
            let table = self.register64(RUNTIME + 0x30);
            let entry = self.long(table) + self.event.0 as u64 * 16;
            let (page, word) = self.at(entry);
            assert!(written(page), "the controller writes page {page}");
            self.memory[page][word..word + 3].copy_from_slice(&[event[0], 0, event[1]]);
            self.memory[page][word + 3] = event[2] | self.event.1;
            self.event.0 += 1;
            if self.event.0 == self.word(table + 8) as usize {
                self.event = (0, self.event.1 ^ 1);
            }
        }
    }
    /// The next entry of a ring; follows a link.
    fn entry(&self, ring: &mut (u64, u32)) -> Option<(u64, [u32; 4])> {
        loop {
            let at = ring.0;
            let entry = [0, 4, 8, 12].map(|offset| self.word(at + offset));
            if entry[3] & 1 != ring.1 {
                return None;
            }
            if entry[3] >> 10 & 63 == 6 {
                ring.0 = u64::from(entry[0]) | u64::from(entry[1]) << 32;
                ring.1 ^= entry[3] >> 1 & 1;
                continue;
            }
            ring.0 += 16;
            return Some((at, entry));
        }
    }
    fn port(&mut self, port: usize, set: u32) {
        self.registers[port_register(port)] |= set;
        if self.registers[STATUS / 4] & 1 == 0 {
            self.event([(port as u32) << 24, 1 << 24, 34 << 10]);
        }
    }
    fn plug(&mut self, port: usize, device: Usb) {
        self.usb.insert(port, device);
        if parent(port).is_none() {
            self.port(port, 1 | 1 << 17);
        } else if let Some(state) = self.hub_ports.get_mut(&port) {
            *state |= 1 | 1 << 16;
        }
    }
    /// Two devices with the same address would both answer.
    fn check_alone(&self, except: usize) {
        let used = |at: usize| self.slots.iter().flatten().any(|slot| slot.port == at);
        let on = |root: usize| self.registers[port_register(root)] & 2 != 0;
        let behind = self.hub_ports.iter().filter(|port| port.1 & 2 != 0);
        let behind = behind.map(|(at, _)| *at).filter(|at| on(at & 0xff));
        let mut enabled = behind.chain((1..=4).filter(|root| on(*root)));
        let alone = enabled.all(|at| at == except || used(at));
        assert!(self.noise != 0 || alone, "an old device still listens");
    }
    /// The answer of a hub to a request of its own kind.
    fn hub_answer(&mut self, hub: usize, setup: [u8; 8]) -> Vec<u8> {
        if setup[1] == 8 {
            let active = self
                .slots
                .iter()
                .flatten()
                .any(|slot| slot.waiting[1].is_some() && is_behind(slot.port, hub));
            // A live non-periodic TD can issue another split immediately after a clear.
            if active {
                if let Some((_, directions)) = self.tt_dirty.get_mut(&hub) {
                    *directions = 0;
                }
            }
            assert!(!active, "CLEAR_TT_BUFFER before active child EP0 stopped");
            if self.tt_assert_clean {
                let address = self.tt_dirty.get(&hub).map(|(address, _)| *address);
                assert!(
                    self.tt_stops.iter().any(|(slot, code, state, _)| {
                        address == Some((36 + slot) as u8)
                            && ((*code == 1 && *state == 3)
                                || (*code == 19 && matches!(*state, 2..=4)))
                    }),
                    "CLEAR_TT_BUFFER before validated child STOP acknowledgement"
                );
            }
            if let Some((address, directions)) = self.tt_dirty.get_mut(&hub) {
                let [lo, hi] = (u16::from(*address) << 4).to_le_bytes();
                assert!(
                    setup == [0x23, 8, lo, hi, 1, 0, 0, 0]
                        || setup == [0x23, 8, lo, hi | 0x80, 1, 0, 0, 0],
                    "wrong TT request: {setup:?}"
                );
                *directions |= 1 << (setup[3] >> 7);
                if *directions == 3 {
                    self.tt_dirty.remove(&hub);
                }
            }
            return Vec::new();
        }
        let place = behind(hub, setup[4].into());
        let state = self.hub_ports.get_mut(&place);
        let bit = 1 << (setup[2] % 32);
        match (setup[0], setup[1], setup[2]) {
            (0xa0, 6, _) => return vec![9, 0x29, self.hub_count, 0x60, 0, 75, 0, 0, 0xff],
            (0xa0, 0, _) => {
                return self
                    .hub_status
                    .get(&hub)
                    .copied()
                    .unwrap_or(0)
                    .to_le_bytes()
                    .to_vec()
            }
            (0x20, 1, 1) => {
                assert_eq!(setup[4], 0);
                *self.hub_status.get_mut(&hub).unwrap() &= !(1 << 17);
            }
            (0xa3, 0, _) => {
                let ready = self.hub_power[&hub] + 150;
                assert!(self.clock >= ready, "the power is not good yet");
                let mut status = state.map_or(0, |state| *state);
                if status & 2 != 0 {
                    self.reset_reply_seen = true;
                    status ^= self.reset_reply_xor;
                }
                let state = status.to_le_bytes();
                return state[..self.status_bytes].to_vec();
            }
            (0x23, 3, 8) => {
                self.hub_power.insert(hub, self.clock);
                self.power_requests.push(place);
                let status = self.hub_ports.entry(place).or_default();
                if *status & PORT_POWER == 0 {
                    *status |= PORT_POWER;
                    if self.usb.contains_key(&place) {
                        *status |= 0x1_0001;
                    }
                }
            }
            (0x23, 3, 4) => {
                self.check_alone(hub);
                let state = self.hub_ports.get_mut(&place);
                *state.unwrap() |= bit;
                self.hub_resets.push((place, self.clock));
            }
            (0x23, 1, 1 | 16..=20) => {
                if self.race == place && setup[2] == 16 {
                    // The device comes back just before the change is cleared.
                    self.race = 0;
                    self.plug(place, keyboard());
                }
                *self.hub_ports.get_mut(&place).unwrap() &= !bit;
            }
            _ => panic!("request {setup:?}"),
        }
        Vec::new()
    }
    fn tick_hubs(&mut self) {
        let clock = self.clock;
        let (done, wait) = std::mem::take(&mut self.hub_resets)
            .into_iter()
            .partition::<Vec<_>, _>(|(at, since)| *at != self.endless && clock >= since + 15);
        self.hub_resets = wait;
        for (place, _) in done {
            let speed = self.usb.get(&place).map(|device| device.speed);
            if let (Some(state), Some(speed)) = (self.hub_ports.get_mut(&place), speed) {
                let speed = [0, 0, 1 << 9, 1 << 10][speed as usize];
                *state = *state & !(1 << 4) | 2 | speed | 1 << 20;
                self.unpower(place);
            }
        }
        // A hub reports its changes at its interval.
        if clock.is_multiple_of(8) {
            let mut reports = BTreeMap::new();
            for (&hub, &status) in &self.hub_status {
                if status >> 16 != 0 {
                    reports.insert(hub, 1);
                }
            }
            for (place, _) in self.hub_ports.iter().filter(|port| *port.1 >> 16 != 0) {
                let (hub, port) = parent(*place).unwrap();
                *reports.entry(hub).or_insert(0) |= 1 << port;
            }
            for (hub, ports) in reports {
                self.report(hub, 1, &[ports], 1, 0);
            }
        }
    }
    /// A hub that is reset or gone gives no power.
    fn unpower(&mut self, hub: usize) {
        if let Some(dirty) = self.tt_dirty.remove(&hub) {
            self.tt_resets.push((hub, dirty));
        }
        self.hub_ports.retain(|place, _| !is_behind(*place, hub));
    }
    fn reset_done(&mut self, port: usize) {
        if let Some(device) = self.usb.get(&port) {
            self.registers[port_register(port)] |= 2 | device.speed << 10;
            self.unpower(port);
            self.port(port, 1 << 21);
        }
    }
    fn tick(&mut self, now: u64) {
        self.clock = now;
        self.tick_hubs();
        #[cfg(feature = "usb-storage")]
        self.tick_sticks();
        if self.registers[STATUS / 4] & 1 == 0 && self.command.0 != 0 && now >= self.busy {
            self.run_commands();
        }
        if let Some((port, since)) = self.resetting {
            let register = &mut self.registers[port_register(port)];
            match now - since {
                2 => *register = *register & !2 | 1 << 4,
                20 => {
                    *register &= !(1 << 4);
                    self.resetting = None;
                    self.reset_done(port);
                }
                _ => {}
            }
        }
    }
    fn pull(&mut self, port: usize) {
        self.usb
            .retain(|place, _| *place != port && !is_behind(*place, port));
        self.unpower(port);
        self.hub_resets.retain(|reset| reset.0 != port);
        if parent(port).is_some() {
            if let Some(state) = self.hub_ports.get_mut(&port) {
                *state = 1 << 8 | 1 << 16;
            }
            return;
        }
        self.registers[port_register(port)] &= !(0xf << 10 | 3);
        self.port(port, 1 << 17);
    }
    fn run_commands(&mut self) {
        let mut ring = self.command;
        while let (None, Some((at, entry))) = (self.hung, self.entry(&mut ring)) {
            // The events of an aborted ring can come late, and the last one can name a new
            // command, which is done a little later.
            if entry[3] >> 10 & 63 == 10 {
                if let Some(old) = self.aborted.take() {
                    self.busy = self.clock + 3;
                    return self.event([old as u32, 25 << 24, 33 << 10]);
                }
            }
            if entry[3] >> 10 & 63 == 9 && std::mem::take(&mut self.stopped) {
                self.busy = self.clock + 3;
                return self.event([at as u32, 24 << 24, 33 << 10]);
            }
            let tt_stop =
                entry[3] >> 10 & 63 == 15 && entry[3] >> 16 & 31 == 1 && !self.tt_dirty.is_empty();
            if tt_stop && self.stop_delay != 0 {
                self.busy = self.clock + std::mem::take(&mut self.stop_delay);
                return;
            }
            self.command = ring;
            self.commands += 1;
            if tt_stop && std::mem::take(&mut self.stop_missing) {
                continue;
            }
            if self.dead_commands {
                continue;
            }
            if entry[3] >> 10 & 63 == 11 && self.silent != 0 {
                let input = u64::from(entry[0]) | u64::from(entry[1]) << 32;
                if self.word(input + 68) >> 16 & 0xff == self.silent as u32 {
                    self.hung = Some(at);
                    self.registers[CRCR / 4] = 1 << 3;
                    return;
                }
            }
            let (code, slot) = self.execute(entry);
            let slot = if tt_stop && std::mem::take(&mut self.stop_wrong_slot) {
                slot + 1
            } else {
                slot
            };
            let slot = self.wrong_slot.unwrap_or(slot as u32);
            self.event([at as u32, code << 24, 33 << 10 | slot << 24]);
        }
    }
    fn execute(&mut self, entry: [u32; 4]) -> (u32, usize) {
        let strict = self.noise == 0;
        let slot = (entry[3] >> 24) as usize;
        let input = u64::from(entry[0]) | u64::from(entry[1]) << 32;
        let endpoint = |index: u64| input + (index + 1) * 64;
        let kind = entry[3] >> 10 & 63;
        if kind == 9 {
            let slot_type = entry[3] >> 16; // Reserved bits must stay zero.
            assert!(!strict || slot_type == 5, "slot type of the USB 2 ports");
            let limit = self.registers[(OPERATIONAL + 0x38) / 4] as usize;
            let Some(free) = (1..=limit).find(|slot| self.slots[*slot].is_none()) else {
                return (9, 0);
            };
            self.slots[free] = Some(Slot {
                port: 0,
                ports: 0,
                rings: [None; 32],
                waiting: [None; 32],
                halted: [false; 32],
                odd: [false; 32],
            });
            return (1, free);
        }
        let Some(mut state) = self.slots[slot].take() else {
            return (11, slot);
        };
        let mut code = 1;
        if let Some((_, code)) = self.fail_command.take_if(|(failing, _)| *failing == kind) {
            self.slots[slot] = Some(state);
            return (code, slot);
        }
        match kind {
            10 => {
                let left = |other: &Slot| parent(other.port).is_some_and(|p| p.0 == state.port);
                let alone = !self.slots.iter().flatten().any(left);
                assert!(!strict || alone, "a hub leaves after its devices");
                let quiet = state.waiting[2..].iter().all(Option::is_none);
                assert!(!strict || quiet, "a transfer can still reach the pages");
                return (1, slot);
            }
            11 => {
                let route = self.word(input + 64) & 0xf_ffff;
                let root = self.word(input + 64 + 4) >> 16 & 0xff;
                state.port = (root | route << 8) as usize;
                let speed = self.word(input + 64) >> 20 & 15;
                match self.usb.get(&state.port) {
                    Some(device) => {
                        assert!(!strict || speed == device.speed);
                        if strict && device.speed == 7 {
                            assert_eq!(self.word(endpoint(1) + 4) >> 16, 64);
                        }
                    }
                    None => code = 4,
                }
                if let Some((hub, _)) = parent(state.port) {
                    assert_eq!(self.reset_reply_xor & 1, 0, "address after disconnect");
                    let enabled = |port: &u32| port & 0x13 == 3;
                    if !self.hub_ports.get(&state.port).is_some_and(enabled) {
                        code = 4;
                    }
                    let slots = || self.slots.iter().flatten();
                    let known = slots().any(|s| s.port == hub && s.ports == HUB_PORTS as u32);
                    assert!(!strict || known, "the hub comes first");
                }
                let translator = self.word(input + 64 + 8) & 0xffff;
                // Nothing is known here about a device that was just pulled.
                let gone = !self.usb.contains_key(&state.port);
                assert!(!strict || gone || translator == self.translator(state.port, speed));
                if self.tt_assert_clean && translator & 0xff != 0 {
                    let hub = self.slots[translator as usize & 0xff]
                        .as_ref()
                        .unwrap()
                        .port;
                    assert!(
                        !self.tt_dirty.contains_key(&hub),
                        "dirty TT reused before reset"
                    );
                }
                if self.resetting.is_some() {
                    code = 4;
                }
                let dequeue = self.long(endpoint(1) + 8);
                state.rings[1] = Some((dequeue & !1, dequeue as u32 & 1));
                if code == 1 {
                    let output = self.long(self.register64(OPERATIONAL + 0x30) + slot as u64 * 8);
                    // Controller-assigned addresses deliberately differ from slot IDs.
                    let context = self
                        .slot_context_override
                        .unwrap_or(2u32 << 27 | (36 + slot) as u32);
                    self.bytes(output + 12, &context.to_le_bytes());
                    self.ep0_set_state(slot, 1);
                }
            }
            12 => {
                let added = self.word(input + 4);
                // A device that was just pulled can have been a hub.
                let is_hub = self.usb.get(&state.port).is_none_or(|d| d.device[4] == 9);
                if self.word(input + 64) >> 26 & 1 == 1 {
                    assert!(!strict || is_hub && added == 1);
                    state.ports = self.word(input + 64 + 4) >> 24;
                    let think = self.word(input + 64 + 8) >> 16 & 3;
                    let high = self.word(input + 64) >> 20 & 15 == 3;
                    assert!(!strict || think == u32::from(high) * 3);
                }
                let dropped = self.word(input);
                for index in (2..32).filter(|index| dropped >> index & 1 == 1) {
                    let quiet = state.waiting[index].is_none();
                    assert!(!strict || quiet, "an endpoint goes while it runs");
                    assert!(!strict || !state.halted[index], "it is reset first");
                    state.rings[index] = None;
                    state.odd[index] = false;
                }
                for index in (2..32).filter(|index| added >> index & 1 == 1) {
                    let dequeue = self.long(endpoint(index) + 8);
                    let bulk = if index % 2 == 1 { 6 } else { 2 };
                    if self.word(endpoint(index) + 4) >> 3 & 7 == bulk {
                        assert!(!strict || self.word(input + 64) >> 27 >= index as u32);
                        assert!(!strict || state.rings[index as usize].is_none());
                        assert!(!strict || self.word(endpoint(index) + 4) >> 16 == 512);
                        assert_eq!(self.word(endpoint(index)), 0);
                        state.rings[index as usize] = Some((dequeue & !1, dequeue as u32 & 1));
                        continue;
                    }
                    let kind = if index % 2 == 1 { 7 } else { 3 };
                    assert_eq!(self.word(endpoint(index) + 4) >> 3 & 7, kind);
                    let interval = self.word(endpoint(index)) >> 16;
                    if strict && !is_hub {
                        // bInterval 10 is an exponent at high speed, milliseconds otherwise.
                        let high = matches!(self.usb[&state.port].speed, 3 | 7);
                        assert_eq!(interval, if high { 9 } else { 6 });
                    }
                    state.rings[index as usize] = Some((dequeue & !1, dequeue as u32 & 1));
                }
            }
            13 => assert!(!strict || self.word(endpoint(1) + 4) >> 16 == 64),
            14 => {
                let index = (entry[3] >> 16 & 31) as usize;
                if !std::mem::take(&mut state.halted[index]) {
                    code = 19;
                }
            }
            15 => {
                let index = (entry[3] >> 16 & 31) as usize;
                if state.halted[index] {
                    code = 19;
                } else if index == 1 {
                    let recovery = !self.tt_dirty.is_empty();
                    let (reply, endpoint_state) = if recovery {
                        self.stop_reply.take().unwrap_or_else(|| {
                            let state = self.ep0_state(slot);
                            if state == 1 {
                                (1, 3)
                            } else {
                                (19, state)
                            }
                        })
                    } else {
                        (1, 3)
                    };
                    code = u32::from(reply);
                    self.ep0_set_state(slot, endpoint_state);
                    if recovery {
                        self.tt_stops.push((slot, code, endpoint_state, self.clock));
                    }
                    if matches!(endpoint_state, 2..=4) {
                        if let Some((at, _, length)) = state.waiting[index].take() {
                            self.event([at as u32, 26 << 24 | length, transfer_event(slot, index)]);
                        }
                    }
                } else if let Some((at, _, length)) = state.waiting[index].take() {
                    self.event([at as u32, 26 << 24 | length, transfer_event(slot, index)]);
                }
            }
            _ => panic!("command {kind}"),
        }
        self.slots[slot] = Some(state);
        (code, slot)
    }
    /// Slot and port of the nearest high-speed hub, for a slower device.
    fn translator(&self, place: usize, speed: u32) -> u32 {
        let mut next = parent(place).filter(|_| speed != 3);
        while let Some((hub, port)) = next {
            if self.usb.get(&hub).is_some_and(|device| device.speed == 3) {
                let is_hub = |slot: &Option<Slot>| slot.as_ref().is_some_and(|s| s.port == hub);
                let slot = self.slots.iter().position(is_hub).unwrap_or(0);
                return (slot | port << 8) as u32;
            }
            next = parent(hub);
        }
        0
    }
    fn doorbell(&mut self, slot: usize, target: usize) {
        if slot == 0 {
            return self.run_commands();
        }
        let Some(mut state) = self.slots[slot].take() else {
            return;
        };
        let mut ring = state.rings[target].expect("a ring");
        let mut event = transfer_event(slot, target);
        let (mut length, mut fault, mut setup) = (0, None, [0; 8]);
        while let Some((at, entry)) = self.entry(&mut ring) {
            let buffer = u64::from(entry[0]) | u64::from(entry[1]) << 32;
            let kind = entry[3] >> 10 & 63;
            if kind == 2 {
                self.ep0_set_state(slot, 1);
            }
            let device = self.usb.get_mut(&state.port);
            match kind {
                // A halted endpoint does nothing.
                1 if state.halted[target] => break,
                1 => state.waiting[target] = Some((at, buffer, entry[2] & 0x1_ffff)),
                2 => {
                    setup = buffer.to_le_bytes();
                    self.control_log.push((state.port, setup));
                    if setup[1] == 8 {
                        self.tt_clears.push((state.port, setup));
                        if std::mem::take(&mut self.clear_wrong_slot) {
                            event = transfer_event(slot + 1, target);
                        }
                    }
                    fault = Some(4);
                    if let Some(device) = device {
                        let found = device.faults.iter().position(|fault| fault.0 == setup[1]);
                        fault = found.map(|index| device.faults.remove(index).1);
                        if setup[..4] == [0x81, 6, 0, 0x22] {
                            fault = device.report.as_ref().err().copied();
                        }
                        if self.clear_fault.is_some_and(|(direction, _)| {
                            setup[1] == 8 && setup[3] >> 7 == direction
                        }) {
                            fault = self.clear_fault.take().map(|(_, code)| code);
                        }
                        let speed = device.speed;
                        let translator = self.translator(state.port, speed) as usize & 0xff;
                        if translator != 0 {
                            let hub = self.slots[translator].as_ref().unwrap().port;
                            match self.tt_dirty.entry(hub) {
                                std::collections::btree_map::Entry::Occupied(_) => fault = Some(6),
                                std::collections::btree_map::Entry::Vacant(entry) => {
                                    if fault.is_some() {
                                        entry.insert(((36 + slot) as u8, 0));
                                    }
                                }
                            }
                        }
                    }
                }
                3 => {
                    length = entry[2] as usize & 0x1_ffff;
                    let (Some(device), None) = (device, fault) else {
                        continue;
                    };
                    let bytes = match setup[3] {
                        _ if setup[0] & 0x60 != 0 => self.hub_answer(state.port, setup),
                        1 => device.device.to_vec(),
                        0x22 => device.report.clone().unwrap(),
                        2 if length == 9 => device
                            .short_header
                            .map_or_else(|| device.configuration.clone(), |header| header.to_vec()),
                        _ => device.configuration.clone(),
                    };
                    let sent = bytes.len().min(length);
                    self.bytes(buffer, &bytes[..sent]);
                    if sent < length {
                        self.event([at as u32, 13 << 24 | (length - sent) as u32, event]);
                    }
                }
                4 => match fault {
                    Some(SILENT) => state.waiting[1] = Some((at, 0, length as u32)),
                    Some(code) => {
                        self.ep0_set_state(slot, 2);
                        self.event([at as u32, u32::from(code) << 24 | length as u32, event]);
                    }
                    None => {
                        if matches!(setup[0], 0x20 | 0x23) {
                            self.hub_answer(state.port, setup);
                        }
                        #[cfg(feature = "usb-storage")]
                        if let Some(stick) = self.sticks.get_mut(&state.port) {
                            stick.request(setup);
                        }
                        self.event([at as u32, 1 << 24, event]);
                    }
                },
                kind => panic!("transfer {kind}"),
            }
        }
        state.rings[target] = Some(ring);
        self.slots[slot] = Some(state);
    }
    /// A device sends a report. `code` and `left` are what the controller says about it.
    /// Returns `false` when nobody asked for a report.
    fn report(
        &mut self,
        port: usize,
        endpoint: usize,
        report: &[u8],
        code: u32,
        left: u32,
    ) -> bool {
        let target = endpoint * 2 + 1;
        for slot in 1..self.slots.len() {
            let Some(state) = self.slots[slot].as_mut().filter(|s| s.port == port) else {
                continue;
            };
            if let Some((at, buffer, _)) = state.waiting[target].take() {
                self.bytes(buffer, report);
                self.event([at as u32, code << 24 | left, transfer_event(slot, target)]);
                return true;
            }
        }
        false
    }
    /// A device takes a packet. `code` is what the controller says about it.
    #[cfg(feature = "security-key")]
    fn take(&mut self, port: usize, endpoint: usize, code: u32) -> Option<[u8; 64]> {
        let slot = (1..self.slots.len())
            .find(|slot| self.slots[*slot].as_ref().is_some_and(|s| s.port == port))?;
        let (at, buffer, length) = self.slots[slot].as_mut()?.waiting[endpoint * 2].take()?;
        assert_eq!(length, 64);
        let mut packet = [0; 64];
        for (i, bytes) in packet.chunks_mut(4).enumerate() {
            bytes.copy_from_slice(&self.word(buffer + i as u64 * 4).to_le_bytes());
        }
        self.event([at as u32, code << 24, transfer_event(slot, endpoint * 2)]);
        Some(packet)
    }
    fn write(&mut self, offset: usize, value: u32) {
        let index = offset / 4;
        match offset {
            OPERATIONAL => {
                self.registers[index] = value;
                if self.stuck {
                    return;
                }
                self.registers[STATUS / 4] = value & 1 ^ 1;
                if value & 2 != 0 {
                    self.registers[index] = 0;
                }
                if value & 1 != 0 {
                    let ring = self.register64(OPERATIONAL + 0x18);
                    self.command = (ring & !0x3f, ring as u32 & 1);
                    self.event = (0, 1);
                }
            }
            // While the ring runs, only an abort has an effect.
            CRCR if self.hung.is_some() => {
                if value & 1 << 2 != 0 {
                    self.aborted = self.hung.take();
                    self.registers[index] = value & !0x3e;
                    self.stopped = true;
                }
            }
            0x440..0x480 if offset.is_multiple_of(16) => {
                let port = (offset - 0x440) / 16 + 1;
                // A 1 in the enabled bit turns the port off.
                self.registers[index] &= !(value & (0x7f << 17 | 2));
                if value & 1 << 4 != 0 {
                    self.check_alone(port);
                    if self.slow_reset {
                        self.resetting = Some((port, self.clock));
                    } else {
                        self.reset_done(port);
                    }
                }
            }
            DOORBELLS..0x800 => self.doorbell((offset - DOORBELLS) / 4, value as usize),
            0x5c => {
                self.registers[index] = value;
                if self.registers[STATUS / 4] & 1 == 0 && self.hung.is_none() {
                    let ring = self.register64(CRCR);
                    self.command = (ring & !0x3f, ring as u32 & 1);
                }
            }
            0x504 if self.fixed_control => {}
            LEGACY if !self.firmware => self.registers[index] = value & !(1 << 16),
            _ => self.registers[index] = value,
        }
    }
}

impl Model {
    fn new() -> Self {
        let mut registers = vec![0; REGISTERS / 4];
        let mut set = |offset: usize, values: &[u32]| {
            registers[offset / 4..offset / 4 + values.len()].copy_from_slice(values);
        };
        // 32 slots, three scratchpad pages, 64-byte contexts and 64-bit addresses.
        set(
            0,
            &[0x0110_0040, (PORTS as u32) << 24 | 1 << 8 | 32, 3 << 27],
        );
        set(0x10, &[(LEGACY as u32 / 4) << 16 | 5]);
        set(0x14, &[DOORBELLS as u32, RUNTIME as u32]);
        set(STATUS, &[1, 1]);
        // The firmware owns the controller and gets interrupts from it.
        set(LEGACY, &[1 << 16 | 8 << 8 | 1, 0xe000_e011]);
        let name = 0x2042_5355;
        set(LEGACY + 32, &[3 << 24 | 8 << 8 | 2, name, 2 << 8 | 1, 0]);
        set(LEGACY + 64, &[2 << 24 | 2, name, 2 << 8 | 3, 5]);
        for port in 1..=PORTS {
            set(port_register(port) * 4, &[1 << 9]);
        }
        Self(Rc::new(RefCell::new(World {
            forbid_writes: false,
            registers,
            dma_pages: (0..PAGES).collect(),
            memory: vec![[0xaaaa_aaaa; PAGE_BYTES / 4]; PAGES],
            usb: BTreeMap::new(),
            hub_ports: BTreeMap::new(),
            hub_resets: Vec::new(),
            race: 0,
            hub_count: HUB_PORTS as u8,
            hub_status: BTreeMap::new(),
            reset_reply_xor: 0,
            reset_reply_seen: false,
            status_bytes: 4,
            hub_power: BTreeMap::new(),
            power_requests: Vec::new(),
            endless: 0,
            slots: vec![None; 33],
            command: (0, 0),
            event: (0, 1),
            double: false,
            dead_commands: false,
            wrong_slot: None,
            silent: 0,
            hung: None,
            stopped: false,
            aborted: None,
            busy: 0,
            clock: 0,
            slow_reset: false,
            resetting: None,
            firmware: false,
            fixed_control: false,
            stuck: false,
            noise: 0,
            seed: 1,
            commands: 0,
            tt_dirty: BTreeMap::new(),
            tt_clears: Vec::new(),
            control_log: Vec::new(),
            tt_resets: Vec::new(),
            tt_assert_clean: false,
            clear_fault: None,
            clear_wrong_slot: false,
            slot_context_override: None,
            stop_delay: 0,
            stop_missing: false,
            stop_wrong_slot: false,
            stop_reply: None,
            tt_stops: Vec::new(),
            fail_command: None,
            #[cfg(feature = "usb-storage")]
            sticks: BTreeMap::new(),
        })))
    }
    fn set<T>(&self, change: impl FnOnce(&mut World) -> T) -> T {
        change(&mut self.0.borrow_mut())
    }
}
impl Access for Model {
    fn register_bytes(&self) -> u64 {
        REGISTERS as u64
    }
    fn read32(&self, offset: u64) -> u32 {
        assert!(offset.is_multiple_of(4) && offset < REGISTERS as u64);
        self.set(|world| world.disturb(world.registers[offset as usize / 4]))
    }
    fn write32(&mut self, offset: u64, value: u32) {
        assert!(!self.0.borrow().forbid_writes);
        assert!(offset.is_multiple_of(4) && offset < REGISTERS as u64);
        self.set(|world| world.write(offset as usize, value));
    }
    fn pages(&self) -> usize {
        self.0.borrow().memory.len()
    }
    fn address(&self, page: usize) -> u64 {
        assert!(page < self.pages());
        (self.0.borrow().dma_pages[page] as u64 + 1) << 13
    }
    fn load32(&self, page: usize, offset: usize) -> u32 {
        assert!(offset.is_multiple_of(4));
        self.set(|world| world.disturb(world.memory[page][offset / 4]))
    }
    fn store32(&mut self, page: usize, offset: usize, value: u32) {
        assert!(!self.0.borrow().forbid_writes);
        assert!(offset.is_multiple_of(4));
        self.set(|world| world.memory[page][offset / 4] = value);
    }
    fn barrier(&self) {}
}

/// Takes the controller over, and says how long that took.
fn take_over(model: &Model) -> (Result<bool, Error>, u64) {
    let mut access = model.clone();
    let mut takeover = Takeover::start(&mut access, 0).unwrap();
    for now in 0.. {
        let result = takeover.poll(&mut access, now);
        if result != Ok(false) {
            return (result, now);
        }
    }
    unreachable!()
}

struct Run {
    model: Model,
    controller: Controller<Model>,
    now: u64,
}
impl Run {
    fn new(model: Model) -> Self {
        assert_eq!(pages_needed(&model), Ok(PAGES));
        assert_eq!(take_over(&model).0, Ok(true));
        Self {
            controller: Controller::start(model.clone(), 7, 0).unwrap(),
            model,
            now: 0,
        }
    }
    fn with(port: usize, device: Usb) -> Self {
        let model = Model::new();
        model.set(|world| world.plug(port, device));
        Self::new(model)
    }
    fn poll(&mut self, milliseconds: u64) -> Result<Vec<Event>, Error> {
        let mut events = Vec::new();
        for _ in 0..milliseconds {
            self.model.set(|world| world.tick(self.now));
            while let Some(event) = self.controller.poll(self.now)? {
                events.push(event);
            }
            self.now += 1;
        }
        Ok(events)
    }
    fn events(&mut self, milliseconds: u64) -> Vec<Event> {
        self.poll(milliseconds).unwrap()
    }
    /// Starts the only device.
    fn ready(&mut self) {
        let events = self.events(400);
        assert!(matches!(events[..], [Event::Ready(_)]), "{events:?}");
    }
    fn report(&mut self, endpoint: usize, report: &[u8], code: u32, left: u32) -> Vec<Event> {
        let asked = self
            .model
            .set(|world| world.report(3, endpoint, report, code, left));
        assert!(asked, "the driver did not ask for a report");
        self.events(1)
    }
}
const KEY_A: [u8; 8] = [0, 0, 4, 0, 0, 0, 0, 0];
fn keys(event: &Event) -> (&[u8], &[u8]) {
    match event {
        Event::Input {
            changes: Changes::Keyboard(changes),
            ..
        } => (changes.pressed(), changes.released()),
        other => panic!("{other:?}"),
    }
}
fn mouse(event: &Event) -> (i8, i8, u8, u8) {
    match event {
        Event::Input {
            changes: Changes::Mouse(c),
            ..
        } => (c.dx, c.dy, c.buttons_pressed, c.buttons_released),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_receiver_is_a_keyboard_and_a_mouse_also_when_every_event_comes_twice() {
    for double in [false, true] {
        let model = Model::new();
        model.set(|world| {
            world.double = double;
            world.plug(3, receiver());
        });
        let mut run = Run::new(model);
        run.ready();
        let events = run.report(1, &KEY_A, 1, 0);
        assert_eq!(events.len(), 1);
        assert_eq!(keys(&events[0]), (&[4][..], &[][..]));
        // The same report again changes nothing.
        assert_eq!(run.report(1, &KEY_A, 1, 0), []);
        // A fast mouse with a wheel and a button that is down.
        let events = run.report(2, &[1, 0x80, 5, 1], 13, 12);
        assert_eq!(events.len(), 1);
        assert_eq!(mouse(&events[0]), (-127, 5, 1, 0));
        // Both release what they hold before the device is gone.
        run.model.set(|world| world.pull(3));
        let events = run.events(1);
        assert_eq!(events.len(), 2);
        assert_eq!(keys(&events[0]), (&[][..], &[4][..]));
        assert_eq!(mouse(&events[1]), (0, 0, 0, 1));
        let events = run.events(20);
        assert!(matches!(events[..], [Event::Removed(_)]), "{events:?}");
        assert!(run
            .model
            .set(|world| world.slots.iter().all(Option::is_none)));
        // The controller has no address of the old device any more.
        let cleared = |w: &mut World| w.memory[0][2..66].iter().all(|word| *word == 0);
        assert!(run.model.set(cleared));
    }
}

#[test]
fn firmware_hands_over_the_controller_before_it_stops() {
    let model = Model::new();
    let running = |world: &mut World| {
        world.registers[OPERATIONAL / 4] = 1;
        world.registers[STATUS / 4] = 0;
    };
    model.set(running);
    assert_eq!(take_over(&model).0, Ok(true));
    model.set(|world| {
        assert_eq!(world.registers[LEGACY / 4] >> 16 & 0x101, 0x100);
        let control = world.registers[LEGACY / 4 + 1];
        assert_eq!(control & 0xe011, 0, "no more firmware interrupts");
        assert_eq!(world.registers[OPERATIONAL / 4] & 1, 0);
        assert_eq!(world.memory[0][0], 0xaaaa_aaaa);
    });

    // Firmware that does not answer keeps it, and it goes on as it was.
    let model = Model::new();
    model.set(|world| {
        running(world);
        world.firmware = true;
    });
    assert_eq!(take_over(&model), (Err(Error::Firmware), 1_001));
    model.set(|world| {
        assert_ne!(world.registers[LEGACY / 4] & 1 << 16, 0);
        assert_eq!(world.registers[LEGACY / 4 + 1], 0xe000_e011);
        assert_eq!(world.registers[OPERATIONAL / 4], 1);
    });

    // Without the ownership register nobody else has it.
    let model = Model::new();
    model.set(|world| {
        running(world);
        world.registers[LEGACY / 4] = 8 << 8 | 9;
    });
    assert_eq!(take_over(&model).0, Ok(true));
    model.set(|world| assert_eq!(world.registers[LEGACY / 4 + 1], 0xe000_e011));
}

/// What the kernel asks before and while a disk relies on it.
#[test]
fn only_a_finished_hand_over_shows_that_the_firmware_left() {
    let finished = |change: fn(&mut World)| {
        let mut model = Model::new();
        model.set(change);
        let mut takeover = Takeover::start(&mut model, 0).unwrap();
        assert!(!takeover.given_away(&model), "not before the end");
        while !takeover.poll(&mut model, 0).unwrap() {}
        (model, takeover)
    };
    let (model, takeover) = finished(|_| {});
    assert!(takeover.given_away(&model) && takeover.stands_still(&model));
    assert!(!takeover.back_at_firmware(&model));
    let after = |register: usize, value: u32| {
        let old = model.set(|w| std::mem::replace(&mut w.registers[register / 4], value));
        let answers = (takeover.given_away(&model), takeover.stands_still(&model));
        assert_eq!(takeover.back_at_firmware(&model), !answers.0);
        model.set(|w| w.registers[register / 4] = old);
        answers
    };
    let ours = 1 << 24 | 1;
    assert_eq!(after(LEGACY, ours), (true, true));
    // The firmware owns it too, nobody does, or an interrupt of the firmware is on again.
    for owner in [ours | 1 << 16, 1 << 16 | 1, 1, u32::MAX] {
        assert_eq!(after(LEGACY, owner), (false, true), "{owner:#x}");
    }
    for interrupt in [1, 1 << 4, 1 << 13, 1 << 14, 1 << 15] {
        assert_eq!(
            after(LEGACY + 4, interrupt),
            (false, true),
            "{interrupt:#x}"
        );
    }
    // It runs again, or it is gone.
    for status in [0, u32::MAX] {
        assert_eq!(after(STATUS, status), (true, false), "{status:#x}");
    }

    // Without the ownership register nothing shows it, and nothing shows that it came back.
    let (model, takeover) = finished(|world| world.registers[LEGACY / 4] = 8 << 8 | 9);
    assert!(!takeover.given_away(&model) && takeover.stands_still(&model));
    assert!(!takeover.back_at_firmware(&model));
}

#[test]
fn a_takeover_without_proof_is_an_error() {
    let refused = |change: fn(&mut World)| {
        let model = Model::new();
        model.set(change);
        take_over(&model).0
    };
    // Its interrupts stay on, it does not stop, it is never ready, or it is gone.
    assert_eq!(refused(|w| w.fixed_control = true), Err(Error::Firmware));
    let stuck = |w: &mut World| {
        w.stuck = true;
        w.registers[STATUS / 4] = 0;
    };
    assert_eq!(refused(stuck), Err(Error::Timeout));
    let never_ready = |w: &mut World| w.registers[STATUS / 4] = 1 << 11 | 1;
    assert_eq!(refused(never_ready), Err(Error::Timeout));
    let gone = |w: &mut World| w.registers[STATUS / 4] = u32::MAX;
    assert_eq!(refused(gone), Err(Error::Fault));

    // A list that goes on behind the registers can hide the ownership register.
    let model = Model::new();
    model.set(|world| world.registers[LEGACY / 4..].fill(0xffff_ff03));
    let before = model.set(|world| world.registers.clone());
    let result = Takeover::start(&mut model.clone(), 0);
    assert_eq!(result.err(), Some(Error::Unsupported));
    model.set(|world| assert_eq!(world.registers, before));
}

#[test]
fn a_look_at_the_ownership_only_reads() {
    let look = |registers: &[(u64, u32)]| {
        ownership(|offset| {
            let found = registers.iter().find(|register| register.0 == offset);
            found.map(|register| register.1)
        })
    };
    let first = (0x10, 0x140 << 16); // the list starts at 0x500
                                     // The firmware owns the controller, and its interrupts are on.
    let owned = [
        first,
        (0x500, 0x0402),
        (0x510, 0x0001_0001),
        (0x514, 0xe001),
    ];
    assert_eq!(look(&owned), Ok(Some([0x0001_0001, 0xe001])));
    assert_eq!(look(&[first, (0x500, 2)]), Ok(None));
    assert_eq!(look(&[(0x10, 0)]), Ok(None));
    // A register out of reach, a controller that is gone, and a list that does not end soon.
    assert_eq!(look(&[first]), Err(Error::Fault));
    assert_eq!(look(&owned[..3]), Err(Error::Fault));
    assert_eq!(look(&[(0x10, u32::MAX)]), Err(Error::Fault));
    let endless = ownership(|_| Some(0x0001_0102));
    assert_eq!(endless, Err(Error::Unsupported));
}

fn takeover_refused_before_writes(change: impl FnOnce(&mut World)) {
    let model = Model::new();
    model.set(change);
    let before = model.set(|world| world.registers.clone());
    let result = Takeover::start(&mut model.clone(), 0);
    model.set(|world| {
        assert!(world.registers == before, "takeover changed registers");
        assert_eq!(world.memory[0][0], 0xaaaa_aaaa);
    });
    assert!(matches!(result, Err(Error::Unsupported | Error::Layout(_))));
}

#[test]
fn malformed_tail_after_legacy_prevents_takeover() {
    takeover_refused_before_writes(|w| w.registers[LEGACY / 4 + 8..].fill(0xffff_ff03));
}

#[test]
fn a_later_header_cannot_start_inside_runtime_or_doorbell_registers() {
    for next in [RUNTIME, DOORBELLS] {
        takeover_refused_before_writes(|w| {
            let distance = ((next - LEGACY) / 4) as u32;
            w.registers[LEGACY / 4] = 1 << 16 | distance << 8 | 1;
        });
    }
}

#[test]
fn the_legacy_control_word_cannot_overlap_the_operational_registers() {
    takeover_refused_before_writes(|w| {
        let header = OPERATIONAL / 4 - 1;
        w.registers[0x10 / 4] = (header as u32) << 16 | 5;
        w.registers[header] = 1 << 16 | 1;
    });
}

#[test]
fn duplicate_legacy_capabilities_prevent_takeover() {
    takeover_refused_before_writes(|w| {
        w.registers[LEGACY / 4 + 8] = 1 << 16 | 1;
    });
}

#[test]
fn both_legacy_words_fit_exactly_before_the_operational_registers() {
    let model = Model::new();
    let header = OPERATIONAL / 4 - 2;
    model.set(|w| {
        w.registers[0x10 / 4] = (header as u32) << 16 | 5;
        w.registers[header] = 1;
        w.registers[header + 1] = 0xe000_e011;
    });
    assert_eq!(take_over(&model).0, Ok(true));
    model.set(|w| {
        assert_ne!(w.registers[header] & (1 << 24), 0);
        assert_eq!(w.registers[header + 1] & 0xe011, 0);
    });
}

const USB2: usize = (LEGACY + 64) / 4;

fn append_usb2(world: &mut World, first: u8, count: u8) {
    let registers = &mut world.registers;
    registers.copy_within(USB2..USB2 + 4, USB2 + 8);
    registers[USB2] |= 8 << 8;
    registers[USB2 + 8 + 2] = u32::from(count) << 8 | u32::from(first);
}

fn high_speed_only_model(device: Usb) -> Model {
    let model = Model::new();
    model.set(|w| {
        append_usb2(w, 4, 1);
        w.registers[USB2 + 2] = 1 << 17 | 1 << 8 | 3;
        w.plug(3, device);
    });
    model
}

#[test]
fn high_speed_only_rejects_direct_low_and_full_speed() {
    for device in [keyboard(), receiver()] {
        let mut run = Run::new(high_speed_only_model(device));
        let events = run.events(1200);
        assert!(
            matches!(events[..], [Event::Refused { port: 3, .. }]),
            "{events:?}"
        );
        run.model
            .set(|w| assert!(w.slots.iter().all(Option::is_none)));
    }
}

#[test]
fn high_speed_only_allows_slower_hub_children_and_other_root_ports() {
    let model = high_speed_only_model(hub(3));
    model.set(|w| {
        w.plug(behind(3, 1), keyboard());
        w.plug(behind(3, 2), receiver());
        w.plug(4, keyboard());
    });
    let events = Run::new(model).events(3000);
    assert_eq!(ready(&events), 3, "{events:?}");
    assert_eq!(events.len(), 3);
}

fn usb2_with_speed(world: &mut World, count: u32) {
    let r = &mut world.registers;
    r.copy_within(USB2..USB2 + 4, USB2 + 5);
    r[USB2 + 7] = 1 << 8 | 4;
    r[USB2] |= 5 << 8;
    r[USB2 + 2] = count << 28 | 1 << 8 | 3;
    r[USB2 + 4] = 480 << 16 | 2 << 4 | 3;
}

fn explicit_speed_run(port: usize, speed: u32, packet: u8) -> Run {
    let model = Model::new();
    model.set(|w| {
        usb2_with_speed(w, 1);
        w.registers[USB2 + 4] = 480 << 16 | 2 << 4 | 7;
        w.plug(port, usb(speed, packet, &[interface(0, 1, 1, 8)]));
    });
    Run::new(model)
}

#[test]
fn explicit_speed_high_id_is_local_to_its_root_port() {
    explicit_speed_run(3, 7, 64).ready();
}

#[test]
fn explicit_speed_other_port_keeps_default_full_speed() {
    explicit_speed_run(4, 1, 8).ready();
}

#[test]
fn explicit_speed_table_excludes_undeclared_default_ids() {
    let mut run = explicit_speed_run(3, 1, 8);
    let events = run.events(1200);
    assert!(
        matches!(events[..], [Event::Refused { port: 3, .. }]),
        "{events:?}"
    );
    run.model
        .set(|w| assert!(w.slots.iter().all(Option::is_none)));
}

fn invalid_speed_id(change: impl FnOnce(&mut World)) {
    let model = Model::new();
    model.set(|w| {
        change(w);
        w.forbid_writes = true;
    });
    assert!(matches!(
        Controller::start(model, 7, 0),
        Err(Error::Unsupported)
    ));
}

#[test]
fn explicit_speed_id_zero_is_invalid() {
    invalid_speed_id(|w| {
        usb2_with_speed(w, 1);
        w.registers[USB2 + 4] &= !15;
    });
}

#[test]
fn explicit_speed_id_duplicate_is_invalid() {
    invalid_speed_id(|w| {
        w.registers[USB2 + 2] |= 2 << 28;
        w.registers[USB2 + 4] = 480 << 16 | 2 << 4 | 7;
        w.registers[USB2 + 5] = 12 << 16 | 2 << 4 | 7;
    });
}

#[test]
fn explicit_speed_accepts_both_full_speed_units_and_low_speed() {
    for rate in [12 << 16 | 2 << 4, 12000 << 16 | 1 << 4, 1500 << 16 | 1 << 4] {
        let model = Model::new();
        model.set(|w| {
            usb2_with_speed(w, 1);
            w.registers[USB2 + 4] = rate | 9;
            w.plug(3, usb(9, 8, &[interface(0, 1, 1, 8)]));
        });
        Run::new(model).ready();
    }
}

#[test]
fn explicit_speed_rejects_ambiguous_rates_and_invalid_link_fields() {
    for extra in [1 << 6, 1 << 8, 1 << 14, 1 << 16] {
        invalid_speed_id(|w| {
            usb2_with_speed(w, 1);
            w.registers[USB2 + 4] |= extra;
        });
    }
    invalid_speed_id(|w| {
        w.registers[USB2 + 2] |= 2 << 28;
        w.registers[USB2 + 4] = 12 << 16 | 2 << 4 | 7;
        w.registers[USB2 + 5] = 12000 << 16 | 1 << 4 | 8;
    });
}

#[test]
fn protocol_speed_table_fits_exactly_before_next_header() {
    let model = Model::new();
    model.set(|w| usb2_with_speed(w, 1));
    assert!(Takeover::start(&mut model.clone(), 0).is_ok());
    assert!(Controller::start(model, 7, 0).is_ok());
}

fn speed_table_refused(change: fn(&mut World)) {
    let model = Model::new();
    model.set(|w| {
        change(w);
        w.forbid_writes = true;
    });
    let controller = Controller::start(model.clone(), 7, 0);
    let takeover = Takeover::start(&mut model.clone(), 0);
    assert!(matches!(controller, Err(Error::Unsupported)));
    assert!(matches!(takeover, Err(Error::Unsupported)));
}

#[test]
fn protocol_speed_table_cannot_cover_next_header() {
    speed_table_refused(|w| usb2_with_speed(w, 2));
}

#[test]
fn protocol_speed_table_cannot_cross_mapping_end() {
    speed_table_refused(|w| {
        // Legacy support followed by exactly the four fixed protocol words.
        let legacy = REGISTERS / 4 - 6;
        let r = &mut w.registers;
        r[0x10 / 4] = (legacy as u32) << 16 | 5;
        r[legacy] = 1 << 16 | 2 << 8 | 1;
        r.copy_within(USB2..USB2 + 4, legacy + 2);
        r[legacy + 4] |= 1 << 28;
    });
}

#[test]
fn disjoint_usb2_ranges_each_admit_a_keyboard() {
    for port in [3, 4] {
        let model = Model::new();
        model.set(|world| {
            world.registers[USB2 + 2] = 1 << 8 | 3;
            append_usb2(world, 4, 1);
            world.plug(port, keyboard());
        });
        Run::new(model).ready();
    }
}

#[test]
fn distinct_dma_pages_need_no_order_and_spare_pages_do_not_count() {
    let model = Model::new();
    model.set(|w| {
        w.registers[2] = 2 << 27; // Only two scratchpads, so the last page is spare.
        w.dma_pages.swap(0, PAGES - 2);
        w.dma_pages[PAGES - 1] = w.dma_pages[0];
    });
    assert_eq!(pages_needed(&model), Ok(PAGES - 1));
    assert!(Controller::start(model, 7, 0).is_ok());
}

#[test]
fn a_controller_that_cannot_be_used_is_left_alone() {
    let refused = |change: fn(&mut World)| {
        let model = Model::new();
        model.set(change);
        let before = model.set(|world| world.registers.clone());
        let error = Controller::start(model.clone(), 7, 0).err().unwrap();
        model.set(|world| {
            assert_eq!(world.registers, before);
            assert_eq!(world.memory[0][0], 0xaaaa_aaaa);
        });
        error
    };
    assert_eq!(refused(|w| w.memory.truncate(23)), Error::Pages);
    assert_eq!(refused(|w| w.dma_pages[1] = 0), Error::Pages);
    assert_eq!(refused(|w| w.dma_pages[4] = 2), Error::Pages);
    assert_eq!(refused(|w| w.dma_pages[PAGES - 1] = 2), Error::Pages);
    assert_eq!(refused(|w| w.registers[2] = u32::MAX), Error::Unsupported);
    let no_small_pages = |w: &mut World| w.registers[(OPERATIONAL + 8) / 4] = 2;
    assert_eq!(refused(no_small_pages), Error::Unsupported);
    assert_eq!(
        refused(|w| w.registers[LEGACY / 4 + 16] = 0),
        Error::Unsupported
    );
    // A list of capabilities that goes on behind the registers.
    let endless = |w: &mut World| w.registers[LEGACY / 4 + 16..].fill(0xffff_ff03);
    assert_eq!(refused(endless), Error::Unsupported);
    // Finding usable ports does not excuse a malformed tail.
    let broken_tail = |w: &mut World| {
        w.registers[USB2] |= 8 << 8;
        w.registers[USB2 + 8..].fill(0xffff_ff03);
    };
    assert_eq!(refused(broken_tail), Error::Unsupported);
    let short_header = |w: &mut World| w.registers[USB2] |= 3 << 8;
    assert_eq!(refused(short_header), Error::Unsupported);
    assert_eq!(refused(|w| append_usb2(w, 0, 1)), Error::Unsupported);
    assert_eq!(refused(|w| append_usb2(w, 3, 0)), Error::Unsupported);
    assert_eq!(refused(|w| append_usb2(w, 5, 1)), Error::Unsupported);
    assert_eq!(refused(|w| append_usb2(w, 3, 2)), Error::Unsupported);
    assert_eq!(refused(|w| append_usb2(w, 4, 1)), Error::Unsupported);
    let past_last_port = |w: &mut World| w.registers[USB2 + 2] = 3 << 8 | 3;
    assert_eq!(refused(past_last_port), Error::Unsupported);
    let gone = refused(|w| w.registers.fill(u32::MAX));
    assert!(matches!(gone, Error::Layout(_)));
}

#[test]
fn a_controller_that_does_not_answer_ends_in_an_error() {
    let mut run = Run::new(Model::new());
    run.model.set(|world| {
        world.stuck = true;
        world.registers[STATUS / 4] = 0;
    });
    assert_eq!(run.poll(3_000), Err(Error::Timeout));
    assert_eq!(run.poll(1), Err(Error::Stopped));
    run.controller.begin_stop(run.now);
    assert_eq!(run.controller.poll_stop(run.now), Ok(false));
    let late = run.controller.poll_stop(run.now + 1_001);
    assert_eq!(late, Err(Error::Timeout));

    let mut run = Run::with(3, keyboard());
    run.model.set(|world| world.dead_commands = true);
    assert_eq!(run.poll(6_000), Err(Error::Timeout));
    run.controller.begin_stop(run.now);
    // The status can still be the old one directly after the request.
    assert_eq!(run.controller.poll_stop(run.now), Ok(false));
    assert_eq!(run.controller.poll_stop(run.now + 16), Ok(true));

    // It halts, reports a fault, or is gone.
    for status in [1, 1 << 2, 1 << 12, u32::MAX] {
        let mut run = Run::with(3, keyboard());
        run.ready();
        run.model.set(|world| world.registers[STATUS / 4] = status);
        assert_eq!(run.poll(1), Err(Error::Fault));
    }
    // It lost events.
    let mut run = Run::with(3, keyboard());
    run.ready();
    run.model.set(|world| world.event([0, 21 << 24, 37 << 10]));
    assert_eq!(run.poll(1), Err(Error::Fault));
    // A controller that is gone never counts as stopped.
    run.controller.begin_stop(run.now);
    run.model
        .set(|world| world.registers[STATUS / 4] = u32::MAX);
    assert_eq!(run.controller.poll_stop(run.now), Err(Error::Fault));
}

#[test]
fn a_device_that_never_takes_an_address_blocks_no_other_device() {
    let mut run = Run::with(3, keyboard());
    run.ready();
    run.report(1, &KEY_A, 1, 0);
    run.model.set(|world| {
        world.silent = 4;
        world.plug(4, keyboard());
    });
    // The other keyboard works in the meantime.
    let mut events = run.events(600);
    let input = run.report(1, &[0; 8], 1, 0);
    assert_eq!(keys(&input[0]), (&[][..], &[4][..]));
    events.extend(run.events(6_000));
    let reason = Reason::Transfer;
    assert_eq!(events, [Event::Refused { port: 4, reason }]);
    let used = run.model.set(|w| w.slots.iter().flatten().count());
    assert_eq!(used, 1);
    // The command ring goes round many times.
    for _ in 0..30 {
        run.model.set(|world| world.pull(4));
        run.events(1);
        run.model.set(|world| world.plug(4, keyboard()));
        assert_eq!(run.events(6_000), [Event::Refused { port: 4, reason }]);
    }
    // Plugged in again, it answers.
    run.model.set(|world| {
        world.silent = 0;
        world.pull(4);
    });
    run.events(1);
    run.model.set(|world| world.plug(4, keyboard()));
    run.ready();
    assert_eq!(run.report(1, &KEY_A, 1, 0).len(), 1);
}

#[test]
fn a_slot_that_is_not_free_breaks_the_protocol() {
    for slot in [0, 9, 255] {
        let mut run = Run::with(3, keyboard());
        run.model.set(|world| world.wrong_slot = Some(slot));
        assert_eq!(run.poll(400), Err(Error::Protocol));
    }
    let mut run = Run::with(3, keyboard());
    run.ready();
    run.model.set(|world| {
        world.wrong_slot = Some(1);
        world.plug(4, keyboard());
    });
    assert_eq!(run.poll(400), Err(Error::Protocol));
}

#[test]
fn a_device_gets_three_attempts_and_a_new_chance_when_it_is_plugged_in_again() {
    // Descriptor, configuration and protocol: two failures of any kind are no problem.
    for code in [4, 6, SILENT] {
        for request in [6, 9, 11] {
            let mut device = keyboard();
            device.faults = vec![(request, code); 2];
            let events = Run::with(3, device).events(4_000);
            assert!(matches!(events[..], [Event::Ready(_)]), "{events:?}");
        }
    }
    let mut device = keyboard();
    device.faults = vec![(6, 6); 1_000];
    let mut run = Run::with(3, device);
    let reason = Reason::Transfer;
    assert_eq!(run.events(5_000), [Event::Refused { port: 3, reason }]);
    let commands = run.model.set(|world| world.commands);
    assert_eq!(run.events(5_000), []);
    assert_eq!(run.model.set(|world| world.commands), commands);
    run.model.set(|world| world.pull(3));
    run.events(1);
    run.model.set(|world| world.plug(3, keyboard()));
    run.ready();
}

fn reject_changed_configuration_header(index: usize) {
    let mut device = keyboard();
    let mut header: [u8; 9] = device.configuration[..9].try_into().unwrap();
    header[index] += 1;
    device.short_header = Some(header);
    let events = Run::with(3, device).events(5_000);
    let reason = Reason::Descriptor;
    assert_eq!(events, [Event::Refused { port: 3, reason }]);
}

#[test]
fn configuration_header_must_keep_its_configuration_value() {
    reject_changed_configuration_header(5);
}

#[test]
fn configuration_header_cannot_shrink_a_valid_second_reply() {
    reject_changed_configuration_header(2);
}

#[test]
fn device_descriptor_length_must_cover_the_standard_fields() {
    for length in [8, 17] {
        let mut device = keyboard();
        device.device[0] = length;
        let events = Run::with(3, device).events(5_000);
        let reason = Reason::Descriptor;
        assert_eq!(
            events,
            [Event::Refused { port: 3, reason }],
            "bLength={length}"
        );
    }
}

#[test]
fn device_descriptor_length_may_include_extensions() {
    let mut device = keyboard();
    device.device[0] = 19;
    Run::with(3, device).ready();
}

#[test]
fn lies_in_descriptors_refuse_the_device() {
    type Lie = fn(&mut Usb);
    let lies: [(Lie, Reason); 12] = [
        (|d| d.device[1] = 2, Reason::Descriptor),
        (|d| d.device[7] = 64, Reason::Descriptor),
        (|d| d.device[7] = 0, Reason::Descriptor),
        // A slow hub, and a hub without a hub interface.
        (|d| d.device[4] = 9, Reason::Hub),
        (|d| (d.device[4], d.speed) = (9, 1), Reason::Descriptor),
        (|d| d.configuration[1] = 1, Reason::Descriptor),
        (|d| d.configuration[2] = 8, Reason::Descriptor),
        (|d| d.configuration[2] = 200, Reason::Descriptor),
        (|d| d.configuration[3] = 5, Reason::Descriptor),
        (|d| drop(d.configuration.split_off(4)), Reason::Descriptor),
        (|d| d.configuration[9] = 0, Reason::NoInput),
        (|d| d.configuration[15] = 0, Reason::NoInput),
    ];
    for (index, (lie, reason)) in lies.into_iter().enumerate() {
        let mut device = keyboard();
        lie(&mut device);
        let events = Run::with(3, device).events(5_000);
        assert_eq!(events, [Event::Refused { port: 3, reason }], "lie {index}");
    }
}

#[test]
fn a_wrong_report_releases_the_keys_and_starts_the_device_again() {
    // Too much left, an error, a report that is too short, and one key twice.
    let twice = [0, 0, 4, 4, 0, 0, 0, 0];
    for (report, code, left) in [(KEY_A, 1, 9), (KEY_A, 4, 0), (KEY_A, 13, 6), (twice, 1, 0)] {
        let mut run = Run::with(3, keyboard());
        run.ready();
        run.report(1, &[0, 0, 7, 0, 0, 0, 0, 0], 1, 0);
        let events = run.report(1, &report, code, left);
        assert_eq!(keys(&events[0]), (&[][..], &[7][..]));
        let events = run.events(400);
        let [Event::Removed(old), Event::Ready(new)] = events[..] else {
            panic!("{events:?}");
        };
        assert!(new.generation > old.generation);
        assert_eq!((old.device, new.device), (7, 7));
    }
    // A device that only does this is given up.
    let mut run = Run::with(3, keyboard());
    for _ in 0..3 {
        assert!(matches!(run.events(400)[..], [.., Event::Ready(_)]));
        run.report(1, &twice, 1, 0);
    }
    let events = run.events(400);
    let reason = Reason::Transfer;
    assert_eq!(events[1..], [Event::Refused { port: 3, reason }]);
}

#[test]
fn events_that_belong_to_nothing_have_no_effect() {
    let mut run = Run::with(3, keyboard());
    run.ready();
    run.model.set(|world| {
        for slot in [0, 1, 2, 9, 255] {
            for endpoint in [0, 1, 3, 5, 31] {
                for pointer in [0, 0x10, 0xffff_fff0] {
                    let kind = endpoint << 16 | slot << 24;
                    world.event([pointer, 1 << 24, 32 << 10 | kind]);
                    world.event([pointer, 1 << 24, 33 << 10 | kind]);
                }
            }
        }
        for port in [0, 5, 255] {
            world.event([port << 24, 1 << 24, 34 << 10]);
        }
        world.event([0, 0, 63 << 10]);
    });
    assert_eq!(run.events(400), []);
    // More events than the ring has entries.
    for turn in 0..700 {
        let report = if turn % 2 == 0 { KEY_A } else { [0; 8] };
        assert_eq!(run.report(1, &report, 1, 0).len(), 1);
    }
}

#[test]
fn a_slow_port_reset_costs_no_attempt() {
    let commands = |slow| {
        let model = Model::new();
        let mut device = keyboard();
        device.faults = vec![(9, 6)];
        model.set(|world| {
            world.slow_reset = slow;
            world.plug(3, device);
        });
        let mut run = Run::new(model);
        let events = run.events(1_000);
        assert!(matches!(events[..], [Event::Ready(_)]), "{events:?}");
        run.model.set(|world| world.commands)
    };
    assert_eq!(commands(true), commands(false));
}

#[test]
fn an_event_without_an_entry_does_not_disturb_the_start() {
    let commands = |noise: bool| {
        let mut run = Run::with(3, receiver());
        let mut ready = 0;
        for _ in 0..400 {
            if noise {
                run.model.set(|world| {
                    if world.registers[STATUS / 4] & 1 != 0 {
                        return;
                    }
                    for endpoint in [3, 5] {
                        world.event([0, 1 << 24, transfer_event(1, endpoint)]);
                    }
                });
            }
            ready += run.events(1).len();
        }
        assert_eq!(ready, 1);
        run.model.set(|world| world.commands)
    };
    assert_eq!(commands(true), commands(false));
}

#[test]
fn a_device_can_be_pulled_at_every_moment() {
    let mut ready = 0;
    for polls in 0..220 {
        let mut run = Run::with(3, receiver());
        let mut events = Vec::new();
        for _ in 0..polls {
            events.extend(run.controller.poll(run.now).unwrap());
            run.now += 1;
        }
        run.model.set(|world| world.pull(3));
        events.extend(run.events(1_200));
        ready += events.len() / 2;
        match events[..] {
            [] => {}
            [Event::Ready(one), Event::Removed(other)] => assert_eq!(one, other),
            _ => panic!("{polls}: {events:?}"),
        }
        let free = run
            .model
            .set(|world| world.slots.iter().all(Option::is_none));
        assert!(free, "{polls}");
        run.model.set(|world| world.plug(3, receiver()));
        run.ready();
        // Another device is there before the driver looked at the port.
        run.model.set(|world| {
            world.pull(3);
            world.plug(3, keyboard());
        });
        let events = run.events(400);
        assert!(matches!(events[..], [Event::Removed(_), Event::Ready(_)]));
    }
    assert!(
        ready > 0 && ready < 220,
        "both sides of the start were tested"
    );
}

#[test]
fn random_values_never_break_the_driver() {
    let (mut starts, mut errors, mut inputs) = (0, 0, 0);
    for seed in 1..600 {
        let model = Model::new();
        model.set(|world| {
            world.seed = seed * 0x9e37_79b9;
            world.plug(3, receiver());
            world.plug(4, keyboard());
        });
        // The layout of a real controller never changes, so its registers get noise only
        // in starts that go no further.
        let other = Model::new();
        other.set(|world| (world.seed, world.noise) = (seed * 0x9e37_79b9, 2 + seed % 30));
        let _ = Controller::start(other, 7, 0);
        let mut controller = Controller::start(model.clone(), 7, 0).unwrap();
        model.set(|world| world.noise = [300, 3_000, 30_000][seed as usize % 3]);
        let mut now = 0;
        for _ in 0..1_500 {
            now += model.set(|world| world.random() % 4);
            model.set(|world| world.tick(now));
            match controller.poll(now) {
                Ok(Some(Event::Ready(_))) => starts += 1,
                Ok(Some(Event::Input { .. })) => inputs += 1,
                Ok(_) => {}
                Err(_) => {
                    errors += 1;
                    assert_eq!(controller.poll(now), Err(Error::Stopped));
                    controller.begin_stop(now);
                    let _ = controller.poll_stop(now);
                    break;
                }
            }
            model.set(|world| {
                let port = 3 + (world.random() % 2) as usize;
                match world.random() % 60 {
                    0 if world.usb.contains_key(&port) => world.pull(port),
                    1 if !world.usb.contains_key(&port) => {
                        world.plug(port, hub(3));
                        world.plug(behind(port, 2), receiver());
                    }
                    2..20 => {
                        let report = world.random().to_le_bytes();
                        let endpoint = 1 + (world.random() % 2) as usize;
                        world.report(port, endpoint, &report, 1, 0);
                        world.report(behind(port, 2), endpoint, &report, 1, 0);
                    }
                    _ => {}
                }
            });
        }
    }
    // The numbers show that the random runs also reach the work with devices.
    assert!(
        starts > 100 && errors > 100 && inputs > 100,
        "{starts} {errors} {inputs}"
    );
}

fn removed(events: &[Event]) -> usize {
    let removed = |event: &&Event| matches!(event, Event::Removed(_));
    events.iter().filter(removed).count()
}
fn ready(events: &[Event]) -> usize {
    let ready = |event: &&Event| matches!(event, Event::Ready(_));
    events.iter().filter(ready).count()
}

fn hub_reset_keyboard(mask: u32) -> Run {
    let model = Model::new();
    model.set(|w| {
        w.reset_reply_xor = mask;
        w.plug(3, hub(3));
        w.plug(behind(3, 1), keyboard());
    });
    Run::new(model)
}

#[test]
fn hub_reset_low_speed_takes_priority_over_high_speed() {
    let mut run = hub_reset_keyboard(1 << 10);
    assert_eq!(ready(&run.events(3000)), 1);
    assert!(run.model.set(|w| w.report(behind(3, 1), 1, &KEY_A, 1, 0)));
    assert_eq!(keys(&run.events(1)[0]), (&[4][..], &[][..]));
}

#[test]
fn hub_reset_enabled_without_connection_never_addresses_the_child() {
    let mut run = hub_reset_keyboard(1);
    assert_eq!(ready(&run.events(3000)), 0);
    assert!(run.model.set(|w| w.reset_reply_seen));
}

const PORT_POWER: u32 = 1 << 8;
const OVER_CURRENT: u32 = 1 << 3;

#[test]
fn hub_power_fault_after_reset_prevents_activation() {
    for fault in [PORT_POWER, OVER_CURRENT] {
        let mut run = hub_reset_keyboard(fault);
        assert_eq!(ready(&run.events(3_000)), 0, "fault={fault:#x}");
        assert!(run.model.set(|w| w.reset_reply_seen));
    }
}

#[test]
fn hub_power_fault_releases_only_the_affected_keyboard() {
    let child = behind(3, 1);
    let sibling = behind(3, 2);
    for fault in [PORT_POWER, OVER_CURRENT] {
        let mut run = hub_reset_keyboard(0);
        run.model.set(|w| w.plug(sibling, keyboard()));
        assert_eq!(ready(&run.events(3_000)), 2);
        assert!(run.model.set(|w| w.report(child, 1, &KEY_A, 1, 0)));
        let pressed = run.events(1);
        assert_eq!(keys(&pressed[0]), (&[4][..], &[][..]));
        let Event::Input { device, .. } = pressed[0] else {
            unreachable!()
        };
        run.model.set(|w| {
            let status = w.hub_ports.get_mut(&child).unwrap();
            assert_eq!(*status & (PORT_POWER | OVER_CURRENT), PORT_POWER);
            // Keep connection and enable set. Signal the over-current change.
            *status ^= fault;
            *status |= 1 << 19;
        });
        let events = run.events(3_000);
        let [release, Event::Removed(old)] = &events[..] else {
            panic!("fault={fault:#x}: {events:?}");
        };
        assert_eq!(keys(release), (&[][..], &[4][..]));
        assert_eq!(*old, device);
        assert!(run.model.set(|w| w.report(sibling, 1, &KEY_A, 1, 0)));
        assert_eq!(keys(&run.events(1)[0]), (&[4][..], &[][..]));

        // The hub reports recovery without unplugging the keyboard.
        run.model.set(|w| {
            let status = w.hub_ports.get_mut(&child).unwrap();
            *status ^= fault;
            *status |= 1 << 19;
        });
        let recovered = run.events(3_000);
        assert!(matches!(recovered[..], [Event::Ready(new)] if new != device));
        assert!(run.model.set(|w| w.report(child, 1, &KEY_A, 1, 0)));
        assert_eq!(keys(&run.events(1)[0]), (&[4][..], &[][..]));
    }
}

#[test]
fn hub_overcurrent_releases_input_and_blocks_children_until_recovery() {
    let child = behind(3, 1);
    let sibling = behind(3, 2);
    let mut run = hub_reset_keyboard(0);
    let [Event::Ready(first)] = run.events(3_000)[..] else {
        panic!("keyboard missing");
    };
    assert!(run.model.set(|w| w.report(child, 1, &KEY_A, 1, 0)));
    assert_eq!(keys(&run.events(1)[0]), (&[4][..], &[][..]));

    run.model.set(|w| {
        w.hub_status.insert(3, 1 << 1 | 1 << 17);
    });
    let events = run.events(3_000);
    let [release, Event::Removed(old)] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!(keys(release), (&[][..], &[4][..]));
    assert_eq!(*old, first);
    run.model.set(|w| {
        assert_eq!(w.hub_status[&3], 1 << 1);
        w.plug(sibling, keyboard());
    });
    assert_eq!(ready(&run.events(3_000)), 0);

    // Only the hub change bit signals recovery. Both ports still have power.
    run.model.set(|w| {
        for port in [child, sibling] {
            assert_eq!(w.hub_ports[&port] & (PORT_POWER | OVER_CURRENT), PORT_POWER);
        }
        w.hub_status.insert(3, 1 << 17);
    });
    let recovered = run.events(3_000);
    assert_eq!(ready(&recovered), 2, "{recovered:?}");
    assert!(!recovered.contains(&Event::Ready(first)));
    run.model.set(|w| {
        assert_eq!(w.hub_status[&3], 0);
        assert!(w.report(child, 1, &KEY_A, 1, 0));
        assert!(w.report(sibling, 1, &KEY_A, 1, 0));
    });
    assert_eq!(run.events(1).len(), 2);
}

#[test]
fn hub_overcurrent_releases_a_held_key_below_a_nested_hub() {
    let nested = behind(3, 1);
    let child = behind(nested, 2);
    let model = Model::new();
    model.set(|w| {
        w.plug(3, hub(3));
        w.plug(nested, hub(3));
        w.plug(child, keyboard());
    });
    let mut run = Run::new(model);
    let [Event::Ready(first)] = run.events(3_000)[..] else {
        panic!("nested keyboard missing");
    };
    assert!(run.model.set(|w| w.report(child, 1, &KEY_A, 1, 0)));
    assert_eq!(keys(&run.events(1)[0]), (&[4][..], &[][..]));

    run.model.set(|w| w.hub_status.insert(3, 1 << 1 | 1 << 17));
    let events = run.events(3_000);
    let [release @ Event::Input { device, .. }, Event::Removed(old)] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!((*device, *old), (first, first));
    assert_eq!(keys(release), (&[][..], &[4][..]));
    run.model.set(|w| {
        assert_eq!(w.hub_status[&3], 1 << 1);
        assert!(w
            .slots
            .iter()
            .flatten()
            .all(|slot| slot.port != nested && slot.port != child));
    });
}

#[test]
fn simultaneous_hub_and_port_overcurrent_changes_repower_once() {
    let child = behind(3, 1);
    let mut run = hub_reset_keyboard(0);
    assert_eq!(ready(&run.events(3_000)), 1);
    run.model.set(|w| {
        w.power_requests.clear();
        w.hub_status.insert(3, 1 << 1 | 1 << 17);
        w.hub_ports.insert(child, OVER_CURRENT | 1 << 19);
        assert!(w.report(3, 1, &[0b11], 1, 0));
    });
    assert!(matches!(run.events(3_000)[..], [Event::Removed(_)]));

    run.model.set(|w| {
        assert!(w.power_requests.is_empty());
        assert_eq!(w.hub_status[&3], 1 << 1);
        assert_eq!(w.hub_ports[&child], OVER_CURRENT);
        w.hub_status.insert(3, 1 << 17);
        w.hub_ports.insert(child, 1 << 19);
        assert!(w.report(3, 1, &[0b11], 1, 0));
    });
    let events = run.events(3_000);
    assert!(matches!(events[..], [Event::Ready(_)]), "{events:?}");
    run.model.set(|w| {
        assert_eq!(w.hub_status[&3], 0);
        assert_eq!(w.hub_ports[&child] >> 16, 0);
        assert_eq!(w.power_requests, [child]);
        assert!(w.report(child, 1, &KEY_A, 1, 0));
    });
    assert_eq!(keys(&run.events(1)[0]), (&[4][..], &[][..]));
}

#[test]
fn replacement_during_hub_overcurrent_gets_its_own_attempts() {
    let child = behind(3, 1);
    let mut run = hub_reset_keyboard(0);
    run.model
        .set(|w| w.usb.get_mut(&child).unwrap().faults = vec![(6, 6); 3]);
    let events = run.events(5_000);
    assert!(matches!(events[..], [Event::Refused { .. }]), "{events:?}");

    run.model.set(|w| w.hub_status.insert(3, 1 << 1 | 1 << 17));
    assert!(run.events(2_000).is_empty());
    run.model.set(|w| w.plug(child, keyboard()));
    assert!(run.events(2_000).is_empty());
    run.model.set(|w| {
        assert_eq!(w.hub_ports[&child] & (1 << 16), 0);
        w.hub_status.insert(3, 1 << 17);
    });
    assert_eq!(ready(&run.events(3_000)), 1);
}

fn check_repower(hub_wide: bool) {
    let child = behind(3, 1);
    let mut run = hub_reset_keyboard(0);
    assert_eq!(ready(&run.events(3_000)), 1);

    // Loss of port power hides the physical connection until power returns.
    run.model.set(|w| {
        w.power_requests.clear();
        if hub_wide {
            w.hub_ports.insert(child, 0);
            w.hub_status.insert(3, 1 << 1 | 1 << 17);
        } else {
            w.hub_ports.insert(child, OVER_CURRENT | 1 << 19);
            w.hub_ports.insert(behind(3, 2), 0);
        }
    });
    let events = run.events(3_000);
    assert!(matches!(events[..], [Event::Removed(_)]), "{events:?}");

    run.model.set(|w| {
        assert!(w.power_requests.is_empty());
        assert_eq!(w.hub_ports[&child] & PORT_POWER, 0);
        if hub_wide {
            assert_eq!(w.hub_status[&3], 1 << 1);
            w.hub_status.insert(3, 1 << 17);
        } else {
            assert_eq!(w.hub_ports[&child], OVER_CURRENT);
            w.hub_ports.insert(child, 1 << 19);
        }
    });
    let recovered = run.events(3_000);
    run.model.set(|w| assert_eq!(w.power_requests, [child]));
    assert!(matches!(recovered[..], [Event::Ready(_)]), "{recovered:?}");
    assert!(run.model.set(|w| w.report(child, 1, &KEY_A, 1, 0)));
    assert_eq!(keys(&run.events(1)[0]), (&[4][..], &[][..]));
}

#[test]
fn repower_after_hub_overcurrent_clears() {
    check_repower(true);
}

#[test]
fn repower_only_the_port_whose_overcurrent_cleared() {
    check_repower(false);
}

fn hub_configuration(speed: u32, packet: u16, value: u8, tail: &[u8], accepted: bool) {
    let model = Model::new();
    let child = behind(3, 1);
    model.set(|w| {
        let mut device = hub(speed);
        let config = &mut device.configuration;
        config[22..24].copy_from_slice(&packet.to_le_bytes());
        config[5] = value;
        config.extend_from_slice(tail);
        config[2] = u8::try_from(config.len()).unwrap();
        w.plug(3, device);
        w.plug(child, keyboard());
    });
    let mut run = Run::new(model);
    let events = run.events(3000);
    if accepted {
        assert!(matches!(events[..], [Event::Ready(_)]), "{events:?}");
        assert!(run.model.set(|w| w.report(child, 1, &KEY_A, 1, 0)));
        assert_eq!(keys(&run.events(1)[0]), (&[4][..], &[][..]));
    } else {
        let reason = Reason::Descriptor;
        assert_eq!(events, [Event::Refused { port: 3, reason }]);
    }
}

#[test]
fn hub_configuration_limits_packets_by_speed() {
    hub_configuration(1, 64, 1, &[], true);
    hub_configuration(3, 1024, 1, &[], true);
    hub_configuration(3, 1025, 1, &[], false);
    hub_configuration(1, 65, 1, &[], false);
}

#[test]
fn hub_configuration_zero_cannot_enable_a_hub() {
    hub_configuration(3, 1, 0, &[], false);
}

#[test]
fn hub_configuration_checks_the_tail_but_keeps_alternate_zero() {
    let alternate = [9, 4, 0, 1, 1, 9, 0, 0, 0, 7, 5, 0x82, 3, 1, 0, 12];
    hub_configuration(3, 1, 1, &alternate, true);
    hub_configuration(3, 1, 1, &[9, 4], false);
    hub_configuration(3, 1, 1, &alternate[..9], false);
    hub_configuration(3, 1, 1, &alternate[9..], false);
    let mut duplicate = alternate;
    duplicate[3] = 0;
    hub_configuration(3, 1, 1, &duplicate, false);
}

#[test]
fn hubs_of_both_speeds_carry_devices_of_all_speeds() {
    for speeds in [[3, 3], [3, 1], [1, 1]] {
        let model = Model::new();
        let (first, second) = (behind(3, 1), behind(behind(3, 1), 4));
        model.set(|world| {
            world.plug(3, hub(speeds[0]));
            world.plug(first, hub(speeds[1]));
            world.plug(behind(3, 2), receiver());
        });
        let mut run = Run::new(model);
        let events = run.events(3_000);
        assert!(matches!(events[..], [Event::Ready(_)]), "{events:?}");
        for _ in 0..40 {
            run.model.set(|world| world.plug(second, keyboard()));
            let events = run.events(500);
            assert!(matches!(events[..], [Event::Ready(_)]), "{events:?}");
            assert!(run.model.set(|w| w.report(second, 1, &KEY_A, 1, 0)));
            assert_eq!(keys(&run.events(1)[0]), (&[4][..], &[][..]));
            run.model.set(|world| world.pull(second));
            let events = run.events(50);
            assert_eq!(keys(&events[0]), (&[][..], &[4][..]));
            assert_eq!((events.len(), removed(&events)), (2, 1));
        }
        // Pulled and plugged in between two reports.
        run.model.set(|world| {
            world.pull(behind(3, 2));
            world.plug(behind(3, 2), keyboard());
        });
        let events = run.events(500);
        assert!(matches!(events[..], [Event::Removed(_), Event::Ready(_)]));
    }
}

#[test]
fn a_hub_leaves_with_everything_behind_it_at_every_moment() {
    let (first, second) = (behind(3, 1), behind(behind(3, 1), 4));
    let plug = |world: &mut World| {
        world.plug(3, hub(3));
        world.plug(first, hub(3));
        world.plug(second, keyboard());
        world.plug(behind(3, 3), keyboard());
    };
    let (mut before, mut after) = (0, 0);
    for polls in (0..1_800).step_by(7) {
        let model = Model::new();
        model.set(plug);
        let mut run = Run::new(model);
        let mut events = run.events(polls);
        let held = run.model.set(|w| w.report(second, 1, &KEY_A, 1, 0));
        run.model.set(|world| world.pull(3));
        events.extend(run.events(1_500));
        assert_eq!(ready(&events), removed(&events), "{polls}: {events:?}");
        assert_eq!(events.len(), 2 * ready(&events) + 2 * usize::from(held));
        if ready(&events) == 2 {
            after += 1;
        } else {
            before += 1;
        }
        let free = |w: &mut World| w.slots.iter().all(Option::is_none);
        assert!(run.model.set(free), "{polls}");
        run.model.set(plug);
        assert_eq!(ready(&run.events(3_000)), 2);
    }
    assert!(
        before > 0 && after > 0,
        "both sides of the start were tested"
    );
}

#[test]
fn a_hub_that_fails_a_request_starts_again_or_is_refused() {
    for (request, limit) in [(0, 30), (1, 12), (3, 7), (6, 5), (9, 3)] {
        for code in [4, 6, SILENT] {
            for count in [1, limit] {
                let model = Model::new();
                model.set(|world| {
                    let mut hub = hub(3);
                    hub.faults = vec![(request, code); count];
                    world.plug(3, hub);
                    world.plug(behind(3, 2), keyboard());
                });
                let mut run = Run::new(model);
                let events = run.events(40_000);
                let refused = matches!(events[..], [Event::Refused { port: 3, .. }]);
                let works = matches!(events[..], [Event::Ready(_)]);
                assert!(
                    works || refused && count > 1,
                    "{request} {code} {count}: {events:?}"
                );
            }
        }
    }
}

#[test]
fn a_noisy_hub_does_not_stop_other_ports() {
    let model = Model::new();
    model.set(|world| {
        world.plug(3, hub(3));
        world.plug(behind(3, 1), keyboard());
    });
    let mut run = Run::new(model);
    assert_eq!(ready(&run.events(1_500)), 1);
    run.model.set(|world| world.plug(4, keyboard()));
    let mut events = Vec::new();
    for _ in 0..1_000 {
        // Ports 2 to 4 always say that something changed.
        run.model.set(|world| {
            for port in 2..=4 {
                *world.hub_ports.get_mut(&behind(3, port)).unwrap() |= 0x1f << 16;
            }
            world.report(3, 1, &[0b1_1100], 1, 0);
        });
        events.extend(run.events(1));
    }
    assert!(matches!(events[..], [Event::Ready(_)]), "{events:?}");
}

#[test]
fn a_hub_that_reports_a_wrong_length_starts_again() {
    let model = Model::new();
    model.set(|world| {
        world.plug(3, hub(3));
        world.plug(behind(3, 1), keyboard());
    });
    let mut run = Run::new(model);
    assert_eq!(ready(&run.events(1_500)), 1);
    // More bytes are left than were asked for.
    assert!(run.model.set(|world| world.report(3, 1, &[2], 1, 2)));
    let events = run.events(3_000);
    assert!(
        matches!(events[..], [Event::Removed(_), Event::Ready(_)]),
        "{events:?}"
    );
}

#[test]
fn only_five_hubs_fit_in_one_line() {
    let model = Model::new();
    model.set(|world| {
        let mut place = 3;
        for _ in 0..5 {
            world.plug(place, hub(3));
            place = behind(place, 4);
        }
        world.plug(place, hub(3));
    });
    let reason = Reason::Hub;
    let events = Run::new(model).events(9_000);
    assert_eq!(events, [Event::Refused { port: 3, reason }]);
}

#[test]
fn a_hub_that_works_again_gets_all_its_attempts_back() {
    let place = behind(3, 2);
    let model = Model::new();
    model.set(|world| world.plug(3, hub(3)));
    let mut run = Run::new(model);
    run.events(1_000);
    for _ in 0..6 {
        run.model.set(|world| {
            world.usb.get_mut(&3).unwrap().faults = vec![(0, 4)];
            world.plug(place, keyboard());
        });
        let events = run.events(11_000);
        assert!(matches!(events[..], [Event::Ready(_)]), "{events:?}");
        run.model.set(|world| world.pull(place));
        assert_eq!(removed(&run.events(100)), 1);
    }
    // It still reports changes, but does not say which. That is no reason to go on.
    run.model.set(|world| {
        world.status_bytes = 2;
        world.plug(place, keyboard());
    });
    let reason = Reason::Transfer;
    let refused = [Event::Refused { port: 3, reason }];
    assert_eq!(run.events(10_000), refused);
}

#[test]
fn a_hub_port_gets_a_new_chance_with_a_new_device() {
    let place = behind(3, 2);
    let reason = Reason::Transfer;
    let refused = [Event::Refused { port: 3, reason }];
    let model = Model::new();
    model.set(|world| {
        world.endless = place;
        world.plug(3, hub(3));
        world.plug(place, keyboard());
    });
    let mut run = Run::new(model);
    assert_eq!(run.events(6_000), refused);
    // Between two looks at the port, so only the change tells it.
    run.model.set(|world| {
        world.endless = 0;
        world.pull(place);
        world.plug(place, keyboard());
    });
    let events = run.events(1_000);
    assert!(matches!(events[..], [Event::Ready(_)]), "{events:?}");
    // The contact bounces: open when the driver asks, closed before it clears the change.
    run.model.set(|world| world.pull(place));
    assert_eq!(removed(&run.events(100)), 1);
    run.model.set(|world| {
        world.race = place;
        world.plug(place, keyboard());
        world.pull(place);
    });
    let events = run.events(1_000);
    assert!(matches!(events[..], [Event::Ready(_)]), "{events:?}");
    run.model.set(|world| world.pull(place));
    assert_eq!(removed(&run.events(100)), 1);
    // It bounces during the wait for a stable contact.
    run.model.set(|world| world.plug(place, keyboard()));
    assert_eq!(run.events(50), []);
    run.model.set(|world| {
        world.pull(place);
        world.plug(place, keyboard());
    });
    let events = run.events(1_000);
    assert!(matches!(events[..], [Event::Ready(_)]), "{events:?}");
}

#[test]
fn a_hub_that_keeps_failing_is_refused_after_three_attempts() {
    // The status endpoint gives an error each time that the keyboard behind the hub works.
    let model = Model::new();
    model.set(|world| {
        world.plug(3, hub(3));
        world.plug(behind(3, 1), keyboard());
    });
    let mut run = Run::new(model);
    for attempt in 1..=3 {
        assert_eq!(ready(&run.events(2_000)), 1, "{attempt}");
        run.model.set(|world| world.report(3, 1, &[0], 4, 0));
    }
    let events = run.events(5_000);
    let reason = Reason::Transfer;
    let [Event::Removed(_), refused] = events[..] else {
        panic!("{events:?}");
    };
    assert_eq!(refused, Event::Refused { port: 3, reason });
}

#[test]
fn a_refused_device_does_not_listen_beside_the_next_one() {
    // The model checks this at each reset of a hub port.
    let model = Model::new();
    model.set(|world| {
        world.plug(3, hub(3));
        let mut stick = keyboard();
        stick.configuration[15] = 0;
        world.plug(behind(3, 1), stick);
        let mut mute = keyboard();
        mute.faults = vec![(6, 4); 3];
        world.plug(behind(3, 2), mute);
        world.plug(behind(3, 3), keyboard());
    });
    let events = Run::new(model).events(5_000);
    assert_eq!((events.len(), ready(&events)), (3, 1), "{events:?}");
}

#[test]
fn a_device_behind_a_lost_hub_does_not_listen_beside_the_next_one() {
    // The model checks this at each reset of a port.
    let model = Model::new();
    model.set(|world| world.plug(4, hub(3)));
    let mut run = Run::new(model);
    run.events(1_000);
    run.model.set(|world| {
        world.silent = 4;
        world.plug(behind(4, 1), keyboard());
    });
    while run.model.set(|world| world.hung.is_none()) {
        assert_eq!(run.events(1), []);
    }
    run.model.set(|world| {
        world.plug(3, keyboard());
        assert!(world.report(4, 1, &[0], 4, 0));
    });
    assert_eq!(ready(&run.events(4_000)), 1);
}

#[test]
fn a_hub_that_cannot_turn_a_port_off_starts_again() {
    let place = behind(3, 1);
    let model = Model::new();
    model.set(|world| {
        world.plug(3, hub(3));
        let mut stick = keyboard();
        stick.configuration[15] = 0;
        world.plug(place, stick);
    });
    let mut run = Run::new(model);
    let used = |world: &mut World| world.slots.iter().flatten().any(|slot| slot.port == place);
    while !run.model.set(used) {
        assert_eq!(run.events(1), []);
    }
    run.model.set(|world| {
        world.usb.get_mut(&3).unwrap().faults = vec![(1, 6)];
        world.plug(behind(3, 2), keyboard());
    });
    assert_eq!(ready(&run.events(5_000)), 1);
    assert!(run.model.set(|world| world.usb[&3].faults.is_empty()));
}

#[test]
fn a_port_that_its_hub_turned_off_starts_again() {
    let place = behind(3, 1);
    let model = Model::new();
    model.set(|world| {
        world.plug(3, hub(3));
        world.plug(place, keyboard());
    });
    let mut run = Run::new(model);
    assert_eq!(ready(&run.events(1_000)), 1);
    run.model.set(|world| {
        let state = world.hub_ports.get_mut(&place).unwrap();
        *state = *state & !2 | 1 << 17;
    });
    let events = run.events(1_000);
    let good = matches!(events[..], [Event::Removed(_), Event::Ready(_)]);
    assert!(good, "{events:?}");
}

#[test]
fn a_refusal_is_not_repeated_when_the_hub_goes() {
    let place = behind(3, 1);
    let model = Model::new();
    model.set(|world| {
        world.plug(3, hub(3));
        let mut stick = keyboard();
        stick.configuration[15] = 0;
        world.plug(place, stick);
    });
    let mut run = Run::new(model);
    assert_eq!(run.events(2_000).len(), 1);
    run.model.set(|world| {
        *world.hub_ports.get_mut(&place).unwrap() |= 1 << 19;
        world.usb.get_mut(&3).unwrap().faults = vec![(0, SILENT)];
    });
    assert_eq!(run.events(12), []);
    run.model.set(|world| world.pull(3));
    assert_eq!(run.events(1_500), []);
}

#[test]
fn hub_bitmap_limits_power_to_ports_that_can_report_changes() {
    // Bit zero belongs to the hub, so port eight needs a second byte.
    for (packet, powered) in [(2, 8), (1, 7)] {
        let model = Model::new();
        model.set(|world| {
            world.hub_count = 8;
            let mut device = hub(3);
            device.configuration[22] = packet;
            world.plug(3, device);
        });
        let mut run = Run::new(model);
        assert!(run.events(3_000).is_empty());
        run.model.set(|world| {
            assert_eq!(world.hub_ports.len(), powered, "packet={packet}");
            for port in 1..=powered {
                assert_ne!(world.hub_ports[&behind(3, port)] & 0x100, 0);
            }
        });
    }
}

#[test]
fn a_hub_with_a_strange_number_of_ports_is_harmless() {
    for count in [0, 1, 16, 255] {
        let model = Model::new();
        model.set(|world| {
            world.hub_count = count;
            world.noise = u64::MAX;
            world.plug(3, hub(3));
            world.plug(behind(3, 1), keyboard());
        });
        let events = Run::new(model).events(6_000);
        match count {
            0 => assert!(matches!(events[..], [Event::Refused { port: 3, .. }])),
            _ => assert!(matches!(events[..], [Event::Ready(_)]), "{events:?}"),
        }
    }
}

#[test]
fn the_controller_runs_only_after_the_kernel_can_turn_on_bus_mastering() {
    let mut run = Run::with(3, keyboard());
    let halted = |world: &mut World| world.registers[STATUS / 4] & 1 != 0;
    let mut polls = 0;
    while !run.controller.prepared() {
        run.now += 1;
        run.model.set(|world| world.tick(run.now));
        assert_eq!(run.controller.poll(run.now), Ok(None));
        polls += 1;
        assert!(polls < 100);
    }
    assert!(
        run.model.set(halted),
        "it runs before its memory is allowed"
    );
    // It may read the event table as soon as it knows the address.
    let addresses = run.model.set(|world| {
        [
            OPERATIONAL + 0x18,
            OPERATIONAL + 0x30,
            RUNTIME + 0x30,
            RUNTIME + 0x38,
        ]
        .map(|register| world.register64(register))
    });
    assert_eq!(addresses, [0; 4], "it knows its memory already");
    run.controller.poll(run.now + 1).unwrap();
    assert!(!run.model.set(halted));
}

/// The TT's port is 3, not the single-TT request's index 1. Its child is two hubs deep.
fn tt_recovery(speed: u32, request: u8, code: u8) -> (Run, usize, usize) {
    let nested = behind(3, 3);
    let child = behind(nested, 2);
    let sibling = behind(3, 2);
    let model = Model::new();
    model.set(|w| {
        w.tt_assert_clean = true;
        w.plug(3, hub(3));
        w.plug(sibling, keyboard());
    });
    let mut run = Run::new(model);
    assert_eq!(ready(&run.events(3_000)), 1);
    run.model.set(|w| {
        let mut device = keyboard();
        device.speed = speed;
        device.faults.push((request, code));
        w.plug(nested, hub(1));
        w.plug(child, device);
    });
    (run, child, sibling)
}

#[test]
fn split_enumeration_clears_both_ep0_directions_at_nearest_single_tt() {
    for speed in [1, 2] {
        for (request, completion) in [(6, 4), (6, 6), (6, SILENT), (9, 6), (11, 6)] {
            let (mut run, child, sibling) = tt_recovery(speed, request, completion);
            assert!(run.model.set(|w| w.report(sibling, 1, &KEY_A, 1, 0)));
            let Event::Input { device: old, .. } = run.events(1)[0] else {
                panic!("working input missing")
            };
            let events = run.events(5_000);
            assert_eq!(ready(&events), 1, "{events:?}");
            assert_eq!(
                removed(&events),
                0,
                "working sibling was removed: {events:?}"
            );
            run.model.set(|w| {
                assert_eq!(w.tt_clears.len(), 2);
                assert!(w.tt_resets.is_empty(), "successful cleanup reset a hub");
                assert!(w.tt_dirty.is_empty());
                let [(first_hub, out), (second_hub, input)] = w.tt_clears[..] else {
                    unreachable!()
                };
                assert_eq!((first_hub, second_hub), (3, 3));
                assert_eq!(input[3], out[3] | 0x80);
                let address = u16::from_le_bytes([out[2], out[3]]) >> 4;
                assert!((37..=68).contains(&address), "slot ID used as USB address");
                assert!(w.report(child, 1, &KEY_A, 1, 0));
                assert!(w.report(sibling, 1, &[0; 8], 1, 0));
            });
            let events = run.events(1);
            assert!(events
                .iter()
                .any(|e| matches!(e, Event::Input { device, .. } if *device == old)));
        }
    }
}

#[test]
fn failed_or_missing_tt_cleanup_retires_the_hub_before_reusing_its_tt() {
    for direction in [0, 1] {
        for code in [6, SILENT] {
            let (mut run, _, _) = tt_recovery(2, 6, 6);
            run.model.set(|w| w.clear_fault = Some((direction, code)));
            let events = run.events(8_000);
            assert!(
                removed(&events) >= 1,
                "uncertain hub was reused: {events:?}"
            );
            run.model.set(|w| {
                assert!(w
                    .tt_resets
                    .iter()
                    .any(|(hub, (_, mask))| *hub == 3 && *mask == direction));
                assert!(w.tt_dirty.is_empty());
            });
        }
    }
}

#[test]
fn wrong_slot_cleanup_completion_is_not_accepted() {
    let (mut run, _, _) = tt_recovery(2, 6, 6);
    run.model.set(|w| w.clear_wrong_slot = true);
    let events = run.events(8_000);
    assert!(removed(&events) >= 1);
    assert!(run.model.set(|w| w
        .tt_resets
        .iter()
        .any(|(hub, (_, mask))| *hub == 3 && *mask == 1)));
}

#[test]
fn invalid_controller_assigned_address_or_slot_state_never_clears_another_buffer() {
    for context in [2 << 27, 2 << 27 | 128, 2 << 27 | 255, 1 << 27 | 37] {
        let (mut run, _, _) = tt_recovery(2, 6, 6);
        run.model.set(|w| w.slot_context_override = Some(context));
        run.events(5_000);
        run.model.set(|w| {
            assert!(w.tt_clears.is_empty());
            assert!(!w.tt_resets.is_empty(), "uncertain translator was reused");
        });
    }
}

#[test]
fn losing_the_tt_hub_during_cleanup_or_original_control_never_reuses_it() {
    for during_cleanup in [false, true] {
        let (mut run, child, _) = tt_recovery(2, 6, if during_cleanup { 6 } else { SILENT });
        if during_cleanup {
            run.model.set(|w| w.clear_fault = Some((0, SILENT)));
        }
        for _ in 0..3_000 {
            run.events(1);
            let pending = run.model.set(|w| {
                if during_cleanup {
                    !w.tt_clears.is_empty()
                } else {
                    !w.tt_dirty.is_empty()
                }
            });
            if pending {
                break;
            }
        }
        run.model.set(|w| {
            assert!(!w.tt_dirty.is_empty());
            if !during_cleanup {
                assert!(w.tt_clears.is_empty());
            }
            w.pull(3);
        });
        let events = run.events(5_000);
        assert_eq!(ready(&events), 0, "{events:?}");
        assert_eq!(
            removed(&events),
            1,
            "working sibling was not removed: {events:?}"
        );
        run.model.set(|w| {
            assert!(!w.tt_resets.is_empty());
            assert!(!w.slots.iter().flatten().any(|s| s.port == child));
        });
    }
}

#[test]
fn direct_full_speed_and_high_speed_failures_do_not_request_tt_cleanup() {
    for (parent_speed, child_speed) in [(0, 2), (1, 2), (3, 3)] {
        let model = Model::new();
        model.set(|w| {
            let mut device = keyboard();
            device.speed = child_speed;
            if child_speed == 3 {
                device.device[7] = 64;
            }
            device.faults.push((6, 6));
            if parent_speed == 0 {
                w.plug(3, device);
            } else {
                w.plug(3, hub(parent_speed));
                w.plug(behind(3, 2), device);
            }
        });
        let mut run = Run::new(model);
        assert_eq!(ready(&run.events(5_000)), 1);
        assert!(run.model.set(|w| w.tt_clears.is_empty()));
    }
}

#[test]
fn descriptor_validation_and_periodic_interrupt_failure_do_not_clear_tt() {
    let (mut run, child, _) = tt_recovery(2, 6, 6);
    run.model.set(|w| {
        let device = w.usb.get_mut(&child).unwrap();
        device.faults.clear();
        device.device[0] = 0;
    });
    assert_eq!(ready(&run.events(5_000)), 0);
    assert!(run.model.set(|w| w.tt_clears.is_empty()));

    let (mut run, child, _) = tt_recovery(2, 6, 6);
    run.model
        .set(|w| w.usb.get_mut(&child).unwrap().faults.clear());
    assert_eq!(ready(&run.events(5_000)), 1);
    assert!(run.model.set(|w| w.report(child, 1, &KEY_A, 6, 0)));
    run.events(5_000);
    assert!(run.model.set(|w| w.tt_clears.is_empty()));
}

#[test]
fn alternate_zero_must_prove_single_tt_mode() {
    for (speed, protocol, accepted) in [(3, 0, true), (3, 1, true), (3, 2, false), (1, 1, false)] {
        let model = Model::new();
        model.set(|w| {
            let mut device = hub(speed);
            device.configuration[16] = protocol;
            w.plug(3, device);
            w.plug(behind(3, 2), keyboard());
        });
        let mut run = Run::new(model);
        assert_eq!(ready(&run.events(5_000)), usize::from(accepted));
    }
}

#[test]
fn a_completed_control_observed_after_the_deadline_is_not_a_transfer_timeout() {
    let (mut run, child, _) = tt_recovery(2, 6, 6);
    run.model
        .set(|w| w.usb.get_mut(&child).unwrap().faults.clear());
    let mut submitted = false;
    for _ in 0..3_000 {
        run.events(1);
        submitted = run.model.set(|w| {
            w.control_log
                .last()
                .is_some_and(|(place, setup)| *place == child && setup[1] == 6)
        });
        if submitted {
            break;
        }
    }
    assert!(submitted, "no child descriptor transfer was submitted");
    run.now += 2_000; // Its successful status event is already in the controller's ring.
    assert_eq!(ready(&run.events(3_000)), 1);
    assert!(run.model.set(|w| w.tt_clears.is_empty()));
}

#[test]
fn hidden_child_disconnect_can_finish_cleanup_without_claiming_ready() {
    let (mut run, child, _) = tt_recovery(2, 6, SILENT);
    for _ in 0..3_000 {
        run.events(1);
        if run.model.set(|w| !w.tt_dirty.is_empty()) {
            break;
        }
    }
    run.model.set(|w| {
        assert!(!w.tt_dirty.is_empty());
        w.pull(child);
    });
    assert_eq!(ready(&run.events(5_000)), 0);
    run.model.set(|w| {
        assert_eq!(w.tt_clears.len(), 2);
        assert!(w.tt_dirty.is_empty());
        assert!(w.tt_resets.is_empty());
        assert!(!w.slots.iter().flatten().any(|s| s.port == child));
    });
}

#[test]
fn a_timed_out_td_stays_active_until_stop_executes_before_any_clear() {
    let (mut run, child, sibling) = tt_recovery(2, 6, SILENT);
    run.model.set(|w| w.stop_delay = 250);
    let mut delayed = false;
    for _ in 0..4_000 {
        run.events(1);
        delayed = run.model.set(|w| w.stop_delay == 0 && w.busy > w.clock);
        if delayed {
            break;
        }
    }
    assert!(
        delayed,
        "the recovery Stop Endpoint command was never submitted"
    );
    run.model.set(|w| {
        let slot = w.slots.iter().flatten().find(|s| s.port == child).unwrap();
        assert!(
            slot.waiting[1].is_some(),
            "silent EP0 TD was prematurely consumed"
        );
        assert!(w.tt_stops.is_empty());
        assert!(w.tt_clears.is_empty());
        assert!(w.report(sibling, 1, &KEY_A, 1, 0));
    });
    let events = run.events(100);
    assert!(events.iter().any(|e| matches!(e, Event::Input { .. })));
    run.model.set(|w| {
        assert!(
            w.tt_clears.is_empty(),
            "cleanup raced the delayed Stop Endpoint"
        );
        assert!(w
            .slots
            .iter()
            .flatten()
            .find(|s| s.port == child)
            .unwrap()
            .waiting[1]
            .is_some());
    });
    assert_eq!(ready(&run.events(5_000)), 1);
    run.model.set(|w| {
        assert_eq!(w.tt_clears.len(), 2);
        assert_eq!((w.tt_stops[0].1, w.tt_stops[0].2), (1, 3));
        assert!(w.tt_resets.is_empty());
        assert!(w.tt_dirty.is_empty());
    });
}

#[test]
fn context_state_error_requires_a_proven_quiescent_output_endpoint() {
    for state in [2, 3, 4] {
        let (mut run, _, _) = tt_recovery(2, 6, SILENT);
        run.model.set(|w| w.stop_reply = Some((19, state)));
        assert_eq!(ready(&run.events(5_000)), 1);
        run.model.set(|w| {
            assert_eq!(w.tt_clears.len(), 2);
            assert!(w.tt_resets.is_empty());
            assert!(w.tt_dirty.is_empty());
            assert_eq!((w.tt_stops[0].1, w.tt_stops[0].2), (19, state));
        });
    }
}

#[test]
fn failed_stop_or_inconsistent_endpoint_state_never_clears_the_tt() {
    for (code, state) in [
        (6, 1),
        (6, 3),
        (1, 2),
        (1, 4),
        (19, 0),
        (19, 1),
        (19, 5),
        (19, 6),
        (19, 7),
    ] {
        let (mut run, _, _) = tt_recovery(2, 6, SILENT);
        run.model.set(|w| w.stop_reply = Some((code, state)));
        let events = run.events(8_000);
        assert!(
            removed(&events) >= 1,
            "unproven stop reused its TT: {code}/{state}: {events:?}"
        );
        run.model.set(|w| {
            assert!(
                w.tt_clears.is_empty(),
                "invalid stop result caused cleanup: {code}/{state}"
            );
            assert!(!w.tt_resets.is_empty());
            assert!(w.tt_dirty.is_empty());
        });
    }
}

#[test]
fn wrong_slot_stop_acknowledgement_never_authorizes_tt_cleanup() {
    let (mut run, _, _) = tt_recovery(2, 6, SILENT);
    run.model.set(|w| w.stop_wrong_slot = true);
    let events = run.events(8_000);
    assert!(removed(&events) >= 1);
    run.model.set(|w| {
        assert!(w.tt_clears.is_empty());
        assert!(!w.tt_resets.is_empty());
    });
}

#[test]
fn a_missing_stop_acknowledgement_retains_the_active_td_and_fails_the_controller() {
    let (mut run, child, _) = tt_recovery(2, 6, SILENT);
    run.model.set(|w| w.stop_missing = true);
    // Enumeration's transfer timeout precedes the separate existing 5-second command bound.
    assert_eq!(run.poll(10_000), Err(Error::Timeout));
    assert_eq!(run.controller.poll(run.now), Err(Error::Stopped));
    run.model.set(|w| {
        assert!(w.tt_clears.is_empty());
        assert!(w.tt_stops.is_empty());
        assert!(w
            .slots
            .iter()
            .flatten()
            .find(|s| s.port == child)
            .unwrap()
            .waiting[1]
            .is_some());
        assert!(!w.tt_dirty.is_empty());
    });
}

#[cfg(feature = "security-key")]
mod security_key {
    use super::*;
    use nieuw_os_usb_core::boot_session::Lifetime;
    use nieuw_os_usb_core::security_key::REPORT_START;
    use nieuw_os_xhci_probe::controller::Gone;

    fn key_interface(number: u8) -> Vec<u8> {
        let mut bytes = vec![9, 4, number, 0, 2, 3, 0, 0, 0];
        bytes.extend([9, 0x21, 0x11, 1, 0, 1, 0x22, 34, 0]);
        bytes.extend([7, 5, 4, 3, 64, 0, 10, 7, 5, 0x84, 3, 64, 0, 10]);
        bytes
    }
    fn with_key(mut device: Usb) -> Usb {
        device.report = Ok(REPORT_START.to_vec());
        device
    }
    fn key() -> Usb {
        with_key(usb(1, 64, &[key_interface(0)]))
    }
    /// A keyboard, a mouse and a key in one device.
    fn all() -> Usb {
        with_key(usb(
            1,
            64,
            &[
                interface(0, 1, 1, 8),
                interface(1, 2, 2, 8),
                key_interface(2),
            ],
        ))
    }
    fn found(run: &Run) -> Lifetime {
        run.controller.key_after(0).expect("a key")
    }
    impl Run {
        fn answer(&mut self, packet: &[u8], code: u32, left: u32) -> bool {
            let asked = self.model.set(|w| w.report(3, 4, packet, code, left));
            self.events(1);
            asked
        }
        fn taken(&mut self, code: u32) -> Option<[u8; 64]> {
            let packet = self.model.set(|w| w.take(3, 4, code));
            self.events(1);
            packet
        }
    }

    #[test]
    fn packets_pass_one_at_a_time_and_only_when_asked() {
        let mut run = Run::with(3, key());
        // A key alone is no input.
        assert_eq!(run.events(400), []);
        let key = found(&run);
        assert_eq!(run.controller.key_after(key.generation), None);
        assert!(!run.answer(&[1; 64], 1, 0), "nobody asked");
        // More than one round of each ring.
        for round in 0..150 {
            assert_eq!(run.controller.key_send(key, &[round; 64]), Ok(true));
            assert_eq!(run.controller.key_send(key, &[9; 64]), Ok(false));
            assert_eq!(run.taken(1), Some([round; 64]));
            assert_eq!(run.controller.key_receive(key), Ok(None));
            assert_eq!(run.controller.key_receive(key), Ok(None));
            assert!(run.answer(&[round ^ 1; 64], 1, 0));
            assert!(!run.answer(&[7; 64], 1, 0), "the last one still waits");
            assert_eq!(run.controller.key_receive(key), Ok(Some([round ^ 1; 64])));
        }
    }

    #[test]
    fn a_waiting_packet_is_not_for_the_next_owner() {
        let mut run = Run::with(3, key());
        run.events(400);
        let key = found(&run);
        assert_eq!(run.controller.key_receive(key), Ok(None));
        assert!(run.answer(&[5; 64], 1, 0));
        let left = |w: &mut World| {
            let mut words = w.memory.iter().flatten();
            words.any(|word| *word == u32::from_le_bytes([5; 4]))
        };
        assert!(run.model.set(left));
        run.controller.key_forget(key);
        assert!(!run.model.set(left), "it is erased");
        assert_eq!(run.controller.key_receive(key), Ok(None));
        run.controller.key_forget(key);
        assert!(run.answer(&[6; 64], 1, 0), "the transfer goes on");
        assert_eq!(run.controller.key_receive(key), Ok(Some([6; 64])));
    }

    #[test]
    fn a_keyboard_beside_the_key_works_and_says_so() {
        let mut run = Run::with(3, all());
        run.ready();
        let key = found(&run);
        let events = run.report(1, &KEY_A, 1, 0);
        assert!(matches!(events[..], [Event::Input { key: true, .. }]));
        // The key has the place of the mouse.
        assert!(!run.model.set(|world| world.report(3, 2, &[1, 1, 1], 1, 0)));
        assert_eq!(run.controller.key_receive(key), Ok(None));
        assert!(run.answer(&[3; 64], 1, 0));
        assert_eq!(run.controller.key_receive(key), Ok(Some([3; 64])));
        // It leaves with a packet under way each way, and what it held goes up.
        assert_eq!(run.controller.key_receive(key), Ok(None));
        assert_eq!(run.controller.key_send(key, &[1; 64]), Ok(true));
        run.model.set(|world| world.pull(3));
        let events = run.events(1);
        assert_eq!(keys(&events[0]), (&[][..], &[4][..]));
        assert_eq!(run.controller.key_receive(key), Err(Gone));
        assert_eq!(run.controller.key_send(key, &[1; 64]), Err(Gone));
        let events = run.events(50);
        assert!(matches!(events[..], [Event::Removed(_)]), "{events:?}");
        assert!(run
            .model
            .set(|world| world.slots.iter().all(Option::is_none)));
        // The next device has another number.
        run.model.set(|world| world.plug(3, all()));
        run.ready();
        assert!(found(&run).generation > key.generation);
        assert_eq!(run.controller.key_receive(key), Err(Gone));

        let mut run = Run::with(3, keyboard());
        run.ready();
        let events = run.report(1, &KEY_A, 1, 0);
        assert!(matches!(events[..], [Event::Input { key: false, .. }]));
        assert_eq!(run.controller.key_after(0), None);
    }

    #[test]
    fn what_does_not_start_as_a_key_is_none_and_the_keyboard_stays() {
        let mut other = REPORT_START;
        other[6] = 2;
        for report in [
            Ok(other.to_vec()),
            Ok(REPORT_START[..6].to_vec()),
            Ok(Vec::new()),
            Err(6), // stall
            Err(4),
            Err(SILENT),
        ] {
            for alone in [false, true] {
                let mut device = if alone { key() } else { all() };
                device.report = report.clone();
                let mut run = Run::with(3, device);
                let events = run.events(5_000);
                if alone {
                    let reason = Reason::NoInput;
                    assert_eq!(events, [Event::Refused { port: 3, reason }]);
                } else {
                    assert!(matches!(events[..], [Event::Ready(_)]), "{events:?}");
                    // It has the form of a key, so what it types is marked.
                    let events = run.report(1, &KEY_A, 1, 0);
                    assert!(matches!(events[..], [Event::Input { key: true, .. }]));
                    assert_eq!(run.report(2, &[1, 1, 1], 1, 0).len(), 1, "the mouse");
                }
                assert_eq!(run.controller.key_after(0), None);
                let asked = |world: &mut World| {
                    let log = world.control_log.iter();
                    log.filter(|entry| entry.1[3] == 0x22).count()
                };
                assert_eq!(run.model.set(asked), 1, "{report:?}: one attempt");
            }
        }
    }

    #[test]
    fn a_failed_question_behind_a_hub_is_asked_once() {
        let place = behind(3, 1);
        let model = Model::new();
        model.set(|world| {
            let mut device = all();
            device.report = Err(6);
            world.plug(3, hub(3));
            world.plug(place, device);
        });
        let mut run = Run::new(model);
        let events = run.events(5_000);
        assert!(matches!(events[..], [Event::Ready(_)]), "{events:?}");
        assert_eq!(run.controller.key_after(0), None);
        let asked = |world: &mut World| {
            let log = world.control_log.iter();
            log.filter(|entry| entry.1[3] == 0x22).count()
        };
        assert_eq!(run.model.set(asked), 1);
    }

    #[test]
    fn a_broken_transfer_ends_the_device() {
        // Code, and what is missing from the packet.
        for (code, left) in [(4, 0), (6, 0), (13, 1), (1, 1), (1, 64), (3, 0)] {
            for from in [false, true] {
                if !from && left != 0 {
                    continue;
                }
                let mut run = Run::with(3, key());
                run.events(400);
                let key = found(&run);
                if from {
                    assert_eq!(run.controller.key_receive(key), Ok(None));
                    assert!(run.answer(&[1; 64], code, left));
                } else {
                    assert_eq!(run.controller.key_send(key, &[1; 64]), Ok(true));
                    assert!(run.taken(code).is_some());
                }
                assert_eq!(run.controller.key_receive(key), Err(Gone));
                // It gets another attempt, with another number.
                run.events(400);
                assert!(found(&run).generation > key.generation);
            }
        }
    }

    #[test]
    fn two_keys_are_found_in_turn() {
        let model = Model::new();
        model.set(|world| {
            world.plug(3, key());
            world.plug(4, all());
        });
        let mut run = Run::new(model);
        run.events(800);
        let first = found(&run);
        let second = run.controller.key_after(first.generation).unwrap();
        assert!(second.generation > first.generation);
        assert_eq!(run.controller.key_after(second.generation), None);
        // A third is no key, but what it types is still marked.
        let place = |port| behind(3, port);
        let model = Model::new();
        model.set(|world| {
            world.plug(3, hub(3));
            (1..=3).for_each(|port| world.plug(place(port), all()));
        });
        let mut run = Run::new(model);
        assert_eq!(ready(&run.events(5_000)), 3);
        let keys = [0; 3].iter().scan(0, |last, _| {
            let key = run.controller.key_after(*last)?;
            *last = key.generation;
            Some(key)
        });
        assert_eq!(keys.count(), 2);
        for port in 1..=3 {
            assert!(run.model.set(|w| w.report(place(port), 1, &KEY_A, 1, 0)));
            let events = run.events(1);
            assert!(matches!(events[..], [Event::Input { key: true, .. }]));
        }
    }

    #[test]
    fn noise_never_breaks_the_limits() {
        for seed in 1..40 {
            let model = Model::new();
            model.set(|world| {
                world.plug(3, all());
                world.seed = seed;
            });
            let mut run = Run::new(model);
            run.events(400);
            run.model.set(|world| world.noise = 60);
            let mut key = run.controller.key_after(0);
            for _ in 0..300 {
                if run.poll(1).is_err() {
                    break;
                }
                key = key.or_else(|| run.controller.key_after(0));
                if let Some(at) = key {
                    if run.controller.key_receive(at).is_err()
                        || run.controller.key_send(at, &[1; 64]).is_err()
                    {
                        key = None;
                    }
                }
                run.model.set(|world| {
                    world.report(3, 4, &[5; 64], 1, 0);
                    world.take(3, 4, 1);
                });
            }
        }
    }
}

#[cfg(feature = "usb-storage")]
mod usb_stick {
    use super::*;
    use nieuw_os_usb_core::boot_session::Lifetime;
    use nieuw_os_xhci_probe::controller::{Size, StickFault, StickGone};
    use std::collections::VecDeque;

    /// What a stick does with a command.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Mode {
        Good,
        /// It says that it is not ready.
        Busy,
        /// It answers nothing any more until a reset.
        Silent,
        /// It halts in place of each answer.
        Stall,
        /// It halts in place of the data, and its status comes late.
        StallData,
        /// It halts both endpoints and forgets the command.
        Refuse,
        /// It does not take the command until a reset.
        Deaf,
        /// It says that this place on the disk is bad.
        Bad,
        /// Half of the data comes, and the status says so.
        Short,
        /// The last byte of the status, which would say how it ended, is missing.
        ShortStatus,
        /// The status comes in place of the data.
        NoData,
        /// The transfer of the data ends with this code and so many missing bytes.
        Code(u32, u32),
    }
    /// By the number of the command, and its first byte.
    type Behaviour = fn(usize, u8) -> Mode;
    enum Reply {
        Bytes(Vec<u8>),
        Halt,
        Code(u32, u32),
    }
    pub struct Stick {
        mode: Behaviour,
        commands: usize,
        replies: VecDeque<Reply>,
        /// To the device, and from it.
        halted: [bool; 2],
        odd: [bool; 2],
        requests: Vec<[u8; 8]>,
        bad: bool,
    }
    const BLOCKS: u32 = 1000;
    const OUT: usize = 4; // endpoint 2 to the device
    const IN: usize = 3; // endpoint 1 from the device

    fn block(number: u32) -> Vec<u8> {
        (0..512)
            .map(|i| (number * 31 + i * 7 + i / 256 + 1) as u8)
            .collect()
    }
    impl Stick {
        pub fn request(&mut self, setup: [u8; 8]) {
            match setup {
                // A new configuration starts all over (USB 2.0, 9.1.1.5).
                [0, 9, ..] => {
                    (self.halted, self.odd) = ([false; 2], [false; 2]);
                    return self.replies.clear();
                }
                [0x21, 0xff, 0, 0, 0, 0, 0, 0] => {
                    self.replies.clear();
                    self.commands += usize::from(self.is_deaf());
                }
                [2, 1, 0, 0, address @ (0x81 | 2), 0, 0, 0] => {
                    let from = usize::from(address >> 7);
                    (self.halted[from], self.odd[from]) = (false, false);
                }
                _ => return,
            }
            self.requests.push(setup);
        }
        fn is_deaf(&self) -> bool {
            (self.mode)(self.commands + 1, u8::MAX) == Mode::Deaf
        }
        fn command(&mut self, bytes: &[u8]) {
            assert_eq!((&bytes[..4], bytes.len()), (&b"USBC"[..], 31));
            self.commands += 1;
            let length = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
            let mut data = match bytes[15] {
                0x12 => vec![0; 36],
                0 => vec![],
                0x25 => [(BLOCKS - 1).to_be_bytes(), 512u32.to_be_bytes()].concat(),
                3 => {
                    let mut sense = vec![0; 18];
                    (sense[0], sense[2], sense[12]) = (0x70, 2 + u8::from(self.bad), 4);
                    sense
                }
                0x28 => {
                    let first = u32::from_be_bytes(bytes[17..21].try_into().unwrap());
                    let count = u32::from(bytes[22]) << 8 | u32::from(bytes[23]);
                    (first..first + count).flat_map(block).collect()
                }
                other => panic!("command {other:#x}"),
            };
            assert_eq!(data.len(), length);
            let mode = (self.mode)(self.commands, bytes[15]);
            let mut status = [&b"USBS"[..], &bytes[4..8], &[0; 5]].concat();
            if mode == Mode::StallData {
                status[8..12].copy_from_slice(&(length as u32).to_le_bytes());
            }
            if mode == Mode::Busy && bytes[15] == 0 {
                status[12] = 1;
            }
            self.bad = mode == Mode::Bad;
            if self.bad {
                status[12] = 1;
            }
            if mode == Mode::Short {
                data.truncate(length / 2);
                status[8..12].copy_from_slice(&(length as u32 / 2).to_le_bytes());
            }
            match mode {
                Mode::Silent => return,
                Mode::NoData => {}
                Mode::Code(code, left) => self.replies.push_back(Reply::Code(code, left)),
                Mode::Stall => return self.replies.extend([Reply::Halt, Reply::Halt, Reply::Halt]),
                Mode::Refuse => return self.halted = [true; 2],
                Mode::StallData | Mode::Bad if length != 0 => self.replies.push_back(Reply::Halt),
                _ if length != 0 => self
                    .replies
                    .push_back(Reply::Bytes(std::mem::take(&mut data))),
                _ => {}
            }
            status.truncate(13 - usize::from(mode == Mode::ShortStatus));
            self.replies.push_back(Reply::Bytes(status));
        }
    }

    impl World {
        /// Each stick does one transfer in a millisecond.
        pub fn tick_sticks(&mut self) {
            let ports: Vec<_> = self.sticks.keys().copied().collect();
            for port in ports {
                let here = |s: &Option<Slot>| s.as_ref().is_some_and(|s| s.port == port);
                let Some(number) = self.slots.iter().position(here) else {
                    continue;
                };
                let mut slot = self.slots[number].take().unwrap();
                let mut stick = self.sticks.remove(&port).unwrap();
                for (from, target) in [OUT, IN].into_iter().enumerate() {
                    let Some((at, buffer, length)) = slot.waiting[target] else {
                        continue;
                    };
                    let strict = self.noise == 0;
                    assert!(
                        !strict || slot.odd[target] == stick.odd[from],
                        "lost packets"
                    );
                    let reply = match from {
                        _ if stick.halted[from] => Reply::Halt,
                        0 if stick.is_deaf() => continue,
                        0 => {
                            let words = (0..8).map(|i| self.word(buffer + i * 4).to_le_bytes());
                            let bytes = words.collect::<Vec<_>>().concat();
                            if strict || bytes.starts_with(b"USBC") && length == 31 {
                                stick.command(&bytes[..length as usize]);
                            }
                            Reply::Bytes(vec![0; length as usize])
                        }
                        _ => match stick.replies.pop_front() {
                            Some(reply) => reply,
                            None => continue,
                        },
                    };
                    slot.waiting[target] = None;
                    let (code, left) = match reply {
                        Reply::Halt => {
                            stick.halted[from] = true;
                            slot.halted[target] = true;
                            (6, length)
                        }
                        // 4.10.2: after one of these the endpoint is halted.
                        Reply::Code(code, left) => {
                            slot.halted[target] = matches!(code, 3 | 4);
                            (code, left)
                        }
                        Reply::Bytes(bytes) => {
                            let odd = bytes.len().div_ceil(512).max(1) % 2 == 1;
                            slot.odd[target] ^= odd;
                            stick.odd[from] ^= odd;
                            let sent = bytes.len().min(length as usize);
                            if from == 1 {
                                self.bytes(buffer, &bytes[..sent]);
                            }
                            let left = length - sent as u32;
                            (if left == 0 { 1 } else { 13 }, left)
                        }
                    };
                    self.event([at as u32, code << 24 | left, transfer_event(number, target)]);
                    break;
                }
                self.slots[number] = Some(slot);
                self.sticks.insert(port, stick);
            }
        }
        fn plug_stick(&mut self, port: usize, mode: Behaviour) {
            let stick = Stick {
                mode,
                commands: 0,
                replies: VecDeque::new(),
                halted: [false; 2],
                odd: [false; 2],
                requests: Vec::new(),
                bad: false,
            };
            self.sticks.insert(port, stick);
            self.plug(port, storage(3));
        }
        fn pull_stick(&mut self, port: usize) {
            self.sticks.remove(&port);
            self.pull(port);
        }
    }

    fn storage(speed: u32) -> Usb {
        let mut bytes = vec![9, 4, 0, 0, 2, 8, 6, 0x50, 0];
        bytes.extend([7, 5, 0x81, 2, 0, 2, 0, 7, 5, 2, 2, 0, 2, 0]);
        usb(speed, 64, &[bytes])
    }
    fn good(_: usize, _: u8) -> Mode {
        Mode::Good
    }
    /// The start takes three commands, so the fourth is the first read.
    fn first_read(mode: Mode, command: usize) -> Mode {
        if command == 4 {
            mode
        } else {
            Mode::Good
        }
    }
    fn first(mode: Mode, command: usize) -> Mode {
        if command == 1 {
            mode
        } else {
            Mode::Good
        }
    }
    fn with_stick(mode: Behaviour) -> Run {
        let model = Model::new();
        model.set(|world| world.plug_stick(3, mode));
        Run::new(model)
    }
    /// Blocks of the stick that are anywhere in the memory of the controller.
    fn traces(run: &Run) -> usize {
        let word =
            |at: usize, bytes: &[u8]| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        run.model.set(|world| {
            let mut found = 0;
            for number in 0..16 {
                let block = block(number);
                let start: Vec<_> = (0..8).map(|i| word(i * 4, &block)).collect();
                found += world
                    .memory
                    .iter()
                    .flat_map(|page| page.windows(8))
                    .filter(|w| **w == start)
                    .count();
            }
            found
        })
    }
    impl Run {
        fn stick(&mut self) -> Lifetime {
            assert_eq!(self.events(400), []);
            let (stick, size) = self.controller.stick().expect("a stick");
            let (blocks, block_bytes) = (BLOCKS, 512);
            assert_eq!(
                size,
                Size {
                    blocks,
                    block_bytes
                }
            );
            stick
        }
        /// Reads, and waits for the end.
        fn blocks(
            &mut self,
            stick: Lifetime,
            first: u32,
            count: u16,
        ) -> Result<Vec<u8>, StickGone> {
            assert_eq!(self.controller.stick_read(stick, first, count), Ok(true));
            let mut bytes = [0; PAGE_BYTES];
            for _ in 0..40_000 {
                if let Some(length) = self.controller.stick_take(stick, &mut bytes)? {
                    return Ok(bytes[..length].to_vec());
                }
                self.events(1);
            }
            panic!("no end");
        }
    }

    #[test]
    fn a_stick_is_read_long_after_its_rings_wrap() {
        for hub_first in [false, true] {
            let mut run = if hub_first {
                let mut run = Run::with(3, hub(3));
                assert_eq!(run.events(1_000), []);
                run.model.set(|world| world.plug_stick(behind(3, 2), good));
                run
            } else {
                with_stick(good)
            };
            let stick = run.stick();
            for first in 0..150 {
                let count = (first % 8 + 1) as u16;
                let wanted: Vec<_> = (first..first + u32::from(count)).flat_map(block).collect();
                assert!(run.blocks(stick, first, count) == Ok(wanted));
            }
            assert!(run.blocks(stick, BLOCKS - 1, 1) == Ok(block(BLOCKS - 1)));
            for (first, count) in [(0, 0), (0, 9), (BLOCKS, 1), (BLOCKS - 1, 2), (u32::MAX, 1)] {
                assert_eq!(run.controller.stick_read(stick, first, count), Ok(false));
            }
            // One at a time, and the last one must be taken.
            assert_eq!(run.controller.stick_read(stick, 1, 1), Ok(true));
            assert_eq!(run.controller.stick_read(stick, 2, 1), Ok(false));
            run.events(10);
            assert_eq!(run.controller.stick_read(stick, 2, 1), Ok(false));
            let mut bytes = [0; PAGE_BYTES];
            assert_eq!(run.controller.stick_take(stick, &mut bytes), Ok(Some(512)));
            assert!(bytes[..512] == block(1) && bytes[512..] == [0; PAGE_BYTES - 512]);
            assert_eq!(run.controller.stick_take(stick, &mut bytes), Ok(None));
        }
    }

    #[test]
    fn the_end_of_another_entry_is_not_the_end_of_this_one() {
        let mut run = with_stick(|command, _| first_read(Mode::Silent, command));
        let stick = run.stick();
        assert_eq!(run.controller.stick_read(stick, 5, 1), Ok(true));
        run.events(20);
        let waiting = |world: &World| {
            let slots = world.slots.iter().enumerate();
            let mut found = slots.filter_map(|(at, slot)| Some((at, slot.as_ref()?.waiting[IN]?)));
            found.next().expect("the stick owes the data")
        };
        let (number, entry) = run.model.set(|world| waiting(world));
        for pointer in [entry.0 - 16, entry.0 + 16, 0] {
            run.model
                .set(|world| world.event([pointer as u32, 1 << 24, transfer_event(number, IN)]));
            run.events(5);
            assert_eq!(run.model.set(|world| waiting(world)), (number, entry));
            let mut bytes = [0; PAGE_BYTES];
            assert_eq!(run.controller.stick_take(stick, &mut bytes), Ok(None));
        }
    }

    #[test]
    fn a_recovery_has_the_order_of_the_standard_and_the_stick_goes_on() {
        const RESET: [u8; 8] = [0x21, 0xff, 0, 0, 0, 0, 0, 0];
        const FROM: [u8; 8] = [2, 1, 0, 0, 0x81, 0, 0, 0];
        const TO: [u8; 8] = [2, 1, 0, 0, 2, 0, 0, 0];
        const PLAIN: &[[u8; 8]] = &[RESET, FROM, TO];
        const AFTER_HALT: &[[u8; 8]] = &[FROM, RESET, FROM, TO];
        // In the first command, so that the same stick can go on.
        let starts: [(Behaviour, &[[u8; 8]]); 13] = [
            (|n, _| first(Mode::Silent, n), PLAIN),
            (|n, _| first(Mode::Deaf, n), PLAIN),
            (|n, _| first(Mode::Refuse, n), AFTER_HALT),
            (|n, _| first(Mode::StallData, n), AFTER_HALT),
            (|n, _| first(Mode::Stall, n), &[FROM, FROM, RESET, FROM, TO]),
            (|n, _| first(Mode::NoData, n), PLAIN),
            (|n, _| first(Mode::ShortStatus, n), PLAIN),
            (|n, _| first(Mode::Code(3, 36), n), AFTER_HALT),
            (|n, _| first(Mode::Code(4, 36), n), AFTER_HALT),
            (|n, _| first(Mode::Code(5, 36), n), PLAIN),
            (|n, _| first(Mode::Code(1, 37), n), PLAIN),
            (|n, _| first(Mode::Code(13, 0xff_ffff), n), PLAIN),
            (|n, _| if n == 3 { Mode::Short } else { Mode::Good }, PLAIN),
        ];
        for (mode, requests) in starts {
            let mut run = with_stick(mode);
            assert_eq!(run.events(7_000), []);
            let stick = run.stick();
            assert!(run.blocks(stick, 3, 1) == Ok(block(3)));
            run.model
                .set(|world| assert_eq!(world.sticks[&3].requests, requests));
        }
    }

    #[test]
    fn a_bad_stick_takes_no_key_from_the_keyboard_beside_it() {
        let modes: [(Behaviour, StickFault); 6] = [
            (|_, _| Mode::Silent, StickFault::NotReady),
            (|_, _| Mode::Stall, StickFault::NotReady),
            (|_, _| Mode::Busy, StickFault::NotReady),
            (|n, _| first_read(Mode::Silent, n), StickFault::Changed),
            (
                |n, _| if n > 3 { Mode::Stall } else { Mode::Good },
                StickFault::Changed,
            ),
            (
                |n, _| if n > 3 { Mode::Refuse } else { Mode::Good },
                StickFault::Changed,
            ),
        ];
        for (case, (mode, fault)) in modes.into_iter().enumerate() {
            let mut run = with_stick(mode);
            run.model.set(|world| world.plug(4, keyboard()));
            let (mut refused, mut taps, mut asked) = (0, 0, false);
            let events = run.events(600);
            assert!(
                events.iter().any(|event| matches!(event, Event::Ready(_))),
                "{case} {events:?}"
            );
            for _ in 0..3_000 {
                if let Some((stick, _)) = run.controller.stick().filter(|_| !asked) {
                    assert_eq!(run.controller.stick_read(stick, 0, 8), Ok(true));
                    asked = true;
                }
                for (report, key) in [(KEY_A, (&[4][..], &[][..])), ([0; 8], (&[][..], &[4][..]))] {
                    assert!(run.model.set(|w| w.report(4, 1, &report, 1, 0)), "{case}");
                    let events = run.events(5);
                    let (input, other): (Vec<_>, Vec<_>) = events
                        .iter()
                        .partition(|event| matches!(event, Event::Input { .. }));
                    assert_eq!(input.len(), 1, "{case}");
                    assert_eq!(keys(input[0]), key);
                    for event in other {
                        let reason = Reason::Stick(fault);
                        assert_eq!(*event, Event::Refused { port: 3, reason }, "{case}");
                        refused += 1;
                    }
                }
                taps += 1;
            }
            assert_eq!((refused, taps), (1, 3_000), "{case}");
            assert_eq!(run.controller.stick(), None);
            // Only the keyboard has a slot, and the port can get another stick.
            assert_eq!(run.model.set(|w| w.slots.iter().flatten().count()), 1);
            run.model.set(|world| {
                world.pull_stick(3);
                world.plug_stick(3, good);
            });
            let stick = run.stick();
            assert!(run.blocks(stick, 9, 1) == Ok(block(9)));
        }
    }

    #[test]
    fn a_bad_place_gives_no_bytes_and_the_other_blocks_still_come() {
        // Also after the rings wrapped, when old entries are left in them.
        let mut run = with_stick(|n, _| if n % 7 == 0 { Mode::Bad } else { Mode::Good });
        run.events(1_000);
        let (stick, _) = run.controller.stick().unwrap();
        let (mut bad, mut good) = (0, 0);
        for first in 0..200 {
            match run.blocks(stick, first, 2).unwrap() {
                bytes if bytes.is_empty() => bad += 1,
                bytes => {
                    assert!(bytes == [block(first), block(first + 1)].concat());
                    good += 1;
                }
            }
        }
        assert!(bad > 20 && good > 100, "{bad} {good}");
    }

    #[test]
    fn blocks_that_are_not_complete_are_never_given() {
        for mode in [
            (|n, _| first_read(Mode::Short, n)) as Behaviour,
            |n, _| first_read(Mode::NoData, n),
            |n, _| first_read(Mode::Code(13, 512), n),
            |n, _| first_read(Mode::Code(5, 0), n),
        ] {
            let mut run = with_stick(mode);
            let stick = run.stick();
            assert_eq!(run.blocks(stick, 0, 8), Err(StickGone));
            let reason = Reason::Stick(StickFault::Changed);
            assert_eq!(run.events(100), [Event::Refused { port: 3, reason }]);
            assert_eq!(traces(&run), 0);
        }
    }

    #[test]
    fn a_recovery_that_fails_starts_the_stick_again() {
        // Stop, reset and configure the endpoint; then the request to the stick.
        for (kind, code) in [(15, 17), (12, 17), (0, 6)] {
            for mode in [(|n, _| first_read(Mode::Bad, n)) as Behaviour, |n, _| {
                first_read(Mode::Silent, n)
            }] {
                let mut run = with_stick(mode);
                let old = run.stick();
                run.model.set(|world| {
                    world.fail_command = Some((kind, code));
                    if kind == 0 {
                        let faults = &mut world.usb.get_mut(&3).unwrap().faults;
                        faults.extend([(1, code as u8), (0xff, code as u8)]);
                    }
                });
                assert_eq!(run.blocks(old, 0, 8), Err(StickGone));
                let model = &run.model;
                model.set(|world| world.usb.get_mut(&3).unwrap().faults.clear());
                let stick = run.stick();
                assert!(stick.generation > old.generation);
                assert!(run.blocks(stick, 1, 1) == Ok(block(1)));
            }
        }
    }

    #[test]
    fn a_stick_that_works_again_gets_all_its_attempts_back() {
        let mut run = with_stick(good);
        for _ in 0..8 {
            let stick = run.stick();
            assert!(run.blocks(stick, 1, 1) == Ok(block(1)));
            // The port turns itself off.
            run.model.set(|world| {
                world.registers[port_register(3)] &= !2;
                world.port(3, 1 << 18);
            });
        }
    }

    #[test]
    fn a_stick_that_leaves_during_a_read_disturbs_no_key() {
        for root in [false, true] {
            for wait in 0..8 {
                let mut run = Run::with(4, hub(3));
                run.events(1_000);
                let at = if root { 3 } else { behind(4, 2) };
                run.model.set(|world| {
                    world.plug(behind(4, 1), keyboard());
                    world.plug_stick(at, good);
                });
                let events = run.events(1_500);
                assert!(matches!(events[..], [Event::Ready(_)]), "{events:?}");
                let (stick, _) = run.controller.stick().unwrap();
                assert_eq!(run.controller.stick_read(stick, 0, 8), Ok(true));
                run.events(wait);
                run.model.set(|world| world.pull_stick(at));
                for turn in 0..200 {
                    let report = if turn % 2 == 0 { KEY_A } else { [0; 8] };
                    assert!(run.model.set(|w| w.report(behind(4, 1), 1, &report, 1, 0)));
                    let events = run.events(2);
                    assert_eq!(events.len(), 1, "{wait} {turn} {events:?}");
                    assert_eq!(keys(&events[0]).0.len(), 1 - turn % 2);
                }
                assert_eq!(traces(&run), 0);
            }
        }
    }

    #[test]
    fn a_busy_stick_gets_its_time_and_a_stopped_controller_gives_nothing() {
        // Five times not ready, with a pause after each.
        let mut run = with_stick(|n, _| if n < 15 { Mode::Busy } else { Mode::Good });
        assert_eq!(run.events(600), []);
        assert_eq!(run.controller.stick(), None);
        run.events(400);
        let stick = run.stick();
        // The limit of the start says nothing about later.
        run.events(21_000);
        assert!(run.blocks(stick, 1, 1) == Ok(block(1)));
        assert_ne!(traces(&run), 0);
        assert_eq!(run.controller.stick_read(stick, 1, 1), Ok(true));
        run.controller.begin_stop(run.now);
        assert_eq!(run.controller.stick(), None);
        assert_eq!(run.controller.stick_read(stick, 1, 1), Err(StickGone));
        run.controller.stick_forget(stick);
        assert_eq!(traces(&run), 0);
    }

    #[test]
    fn a_stick_can_leave_at_every_moment() {
        for moment in (0..330).step_by(3) {
            let mut run = with_stick(if moment % 2 == 0 {
                good
            } else {
                |n, _| first_read(Mode::Stall, n)
            });
            let mut old = None;
            for _ in 0..moment {
                run.events(1);
                old = run.controller.stick().map(|stick| stick.0).or(old);
                if let Some(stick) = old {
                    let _ = run.controller.stick_read(stick, 0, 8);
                }
            }
            run.model.set(|world| world.pull_stick(3));
            run.events(100);
            assert_eq!(run.controller.stick(), None);
            assert_eq!(traces(&run), 0, "the buffer is wiped");
            assert!(run.model.set(|w| w.slots.iter().all(Option::is_none)));
            run.model.set(|world| world.plug_stick(3, good));
            let stick = run.stick();
            if let Some(old) = old {
                assert_eq!(run.controller.stick_read(old, 0, 1), Err(StickGone));
                assert_eq!(
                    run.controller.stick_take(old, &mut [0; PAGE_BYTES]),
                    Err(StickGone)
                );
            }
            assert!(run.blocks(stick, 0, 8) == Ok((0..8).flat_map(block).collect()));
        }
    }

    #[test]
    fn what_was_read_is_not_for_the_next_user() {
        let mut run = with_stick(good);
        let stick = run.stick();
        for wait in 0..12 {
            assert_eq!(run.controller.stick_read(stick, 0, 8), Ok(true));
            run.events(wait);
            run.controller.stick_forget(stick);
            run.events(12);
            assert_eq!(traces(&run), 0, "{wait}");
            assert_eq!(
                run.controller.stick_take(stick, &mut [0; PAGE_BYTES]),
                Ok(None)
            );
            assert!(run.blocks(stick, 5, 1) == Ok(block(5)));
            run.controller.stick_forget(stick);
        }
    }

    #[test]
    fn a_second_stick_a_slow_stick_and_a_stick_that_types_are_no_stick() {
        let mut run = with_stick(good);
        let stick = run.stick();
        run.model.set(|world| world.plug_stick(4, good));
        let reason = Reason::SecondStick;
        assert_eq!(run.events(400), [Event::Refused { port: 4, reason }]);
        assert!(run.blocks(stick, 1, 1) == Ok(block(1)));

        let mut run = Run::with(3, storage(1));
        let reason = Reason::NoInput;
        assert_eq!(run.events(400), [Event::Refused { port: 3, reason }]);

        let mut both = vec![9, 4, 1, 0, 2, 8, 6, 0x50, 0];
        both.extend([7, 5, 0x82, 2, 0, 2, 0, 7, 5, 3, 2, 0, 2, 0]);
        let mut run = Run::with(3, usb(3, 64, &[interface(0, 1, 1, 8), both]));
        run.ready();
        assert_eq!(run.controller.stick(), None);
        let events = run.report(1, &KEY_A, 1, 0);
        assert_eq!(keys(&events[0]), (&[4][..], &[][..]));
    }

    #[test]
    fn without_a_confirmed_stop_the_controller_ends() {
        let mut run = with_stick(|n, _| first_read(Mode::Silent, n));
        let stick = run.stick();
        assert_eq!(run.controller.stick_read(stick, 0, 8), Ok(true));
        run.model.set(|world| world.dead_commands = true);
        assert_eq!(run.events(4_990), []);
        assert_eq!(run.poll(6_000), Err(Error::Timeout));
    }

    #[test]
    fn noise_never_reaches_memory_outside_the_pages() {
        for seed in 1..60 {
            let mut run = with_stick(good);
            let stick = run.stick();
            run.model
                .set(|world| (world.noise, world.seed) = (400, seed));
            for first in 0..200 {
                let _ = run.controller.stick_read(stick, first, 8);
                let _ = run.controller.stick_take(stick, &mut [0; PAGE_BYTES]);
                if run.poll(4).is_err() {
                    break;
                }
            }
        }
    }
}
