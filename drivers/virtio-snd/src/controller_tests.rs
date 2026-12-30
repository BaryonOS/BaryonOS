extern crate std;

use super::*;
use crate::queue::{Phase, TX_SLOTS};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, vec, vec::Vec};

const COMMON: u64 = 0x1000;
const NOTIFY: u64 = 0x2000;
const CONFIG: u64 = 0x3000;
const FIRST: u64 = 0x10000;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Io {
    Read(u64, u8, u64),
    Write(u64, u8, u64),
    PciRead(Result<u16, Fault>),
    PciWrite(u16),
    Barrier(Barrier),
    Clock(u64),
    Snapshot([u16; 3]),
    Trace(Vec<u8>),
}

struct State {
    io: Vec<Io>,
    memory: BTreeMap<u64, u8>,
    command: u16,
    status: u8,
    now: u64,
    snapshots: usize,
    change_at: Option<usize>,
    status_back_at: Option<usize>,
    bme_back_at: Option<usize>,
    status_delay: usize,
    bme_delay: usize,
    pci_read_fails: bool,
    pci_write_fails: bool,
    offered: u64,
    selected: u16,
    queue_registers: BTreeMap<(u16, u64), u64>,
    unstable_config: bool,
    generation: u8,
    complete: bool,
    drops: usize,
}

#[derive(Clone)]
struct Model(Rc<RefCell<State>>);

impl Model {
    fn new() -> Self {
        Self(Rc::new(RefCell::new(State {
            io: vec![],
            memory: BTreeMap::new(),
            command: MEMORY | BUS_MASTER | INT_DISABLE,
            status: STATUS_LIVE,
            now: 0,
            snapshots: 0,
            change_at: None,
            status_back_at: None,
            bme_back_at: None,
            status_delay: 0,
            bme_delay: 0,
            pci_read_fails: false,
            pci_write_fails: false,
            offered: 1 << 32,
            selected: 0,
            queue_registers: BTreeMap::new(),
            unstable_config: false,
            generation: 0,
            complete: true,
            drops: 0,
        })))
    }

    fn read(&self, address: u64, width: u8) -> u64 {
        let mut state = self.0.borrow_mut();
        let value = if address == COMMON + u64::from(DEVICE_STATUS) {
            if state.status_delay != 0 {
                state.status_delay -= 1;
                u64::from(STATUS_LIVE)
            } else {
                u64::from(state.status)
            }
        } else if address == COMMON + u64::from(DEVICE_FEATURE) {
            let high = *state
                .memory
                .get(&(COMMON + u64::from(DEVICE_FEATURE_SELECT)))
                .unwrap_or(&0)
                != 0;
            if high {
                state.offered >> 32
            } else {
                state.offered & u64::from(u32::MAX)
            }
        } else if address == COMMON + u64::from(NUM_QUEUES) {
            QUEUES.into()
        } else if address == COMMON + u64::from(CONFIG_GENERATION) {
            if state.unstable_config {
                state.generation = state.generation.wrapping_add(1);
            }
            state.generation.into()
        } else if address == CONFIG + 4 {
            1
        } else if (COMMON + u64::from(QUEUE_SIZE_REG)..COMMON + 0x38).contains(&address) {
            let offset = address - COMMON;
            *state
                .queue_registers
                .get(&(state.selected, offset))
                .unwrap_or(&match offset {
                    0x18 => u64::from(QUEUE_SIZE),
                    0x1e => u64::from(state.selected) * 2,
                    _ => 0,
                })
        } else {
            (0..width).fold(0, |value, byte| {
                value
                    | u64::from(*state.memory.get(&(address + u64::from(byte))).unwrap_or(&0))
                        << (byte * 8)
            })
        };
        state.io.push(Io::Read(address, width, value));
        value
    }

    fn write(&self, address: u64, width: u8, value: u64) {
        let mut state = self.0.borrow_mut();
        state.io.push(Io::Write(address, width, value));
        if address == COMMON + u64::from(DEVICE_STATUS) {
            state.status = value as u8;
        } else if address == COMMON + u64::from(QUEUE_SELECT) {
            state.selected = value as u16;
            for byte in 0..width {
                state
                    .memory
                    .insert(address + u64::from(byte), (value >> (byte * 8)) as u8);
            }
        } else if (COMMON + u64::from(QUEUE_SIZE_REG)..COMMON + 0x38).contains(&address) {
            let selected = state.selected;
            state
                .queue_registers
                .insert((selected, address - COMMON), value);
        } else {
            for byte in 0..width {
                state
                    .memory
                    .insert(address + u64::from(byte), (value >> (byte * 8)) as u8);
            }
        }
        if state.complete
            && (NOTIFY..NOTIFY + 0x100).contains(&address)
            && width == 2
            && (value == 0 || value == 2)
        {
            let q = value as u16;
            let pool = pool();
            let available = pool.available(q).unwrap();
            let count = load(&state.memory, available + 2, 2);
            let head = load(
                &state.memory,
                available + 4 + ((count - 1) % u64::from(QUEUE_SIZE)) * 2,
                2,
            );
            if q == 0 {
                let request = load(&state.memory, pool.request(), 4);
                store(&mut state.memory, pool.response(), 4, u64::from(pcm::S_OK));
                if request == 0x100 {
                    // One output-only stereo S16/48kHz PCM_INFO record.
                    store(&mut state.memory, pool.response() + 4 + 8, 8, 1 << 5);
                    store(&mut state.memory, pool.response() + 4 + 16, 8, 1 << 7);
                    store(&mut state.memory, pool.response() + 4 + 25, 1, 1);
                    store(&mut state.memory, pool.response() + 4 + 26, 1, 2);
                }
            } else {
                store(
                    &mut state.memory,
                    pool.tx_status(head as u16 / 2).unwrap(),
                    4,
                    u64::from(pcm::S_OK),
                );
            }
            let used = pool.used(q).unwrap();
            let previous = load(&state.memory, used + 2, 2);
            let entry = used + 4 + previous % u64::from(QUEUE_SIZE) * 8;
            store(&mut state.memory, entry, 4, head);
            store(&mut state.memory, entry + 4, 4, if q == 0 { 4 } else { 8 });
            store(&mut state.memory, used + 2, 2, previous + 1);
        }
    }
}

fn load(memory: &BTreeMap<u64, u8>, address: u64, width: u8) -> u64 {
    (0..width).fold(0, |value, byte| {
        value | u64::from(*memory.get(&(address + u64::from(byte))).unwrap_or(&0)) << (byte * 8)
    })
}

fn store(memory: &mut BTreeMap<u64, u8>, address: u64, width: u8, value: u64) {
    for byte in 0..width {
        memory.insert(address + u64::from(byte), (value >> (byte * 8)) as u8);
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        self.0.borrow_mut().drops += 1;
    }
}

impl Access for Model {
    fn pci_command(&mut self) -> Result<u16, Fault> {
        let mut state = self.0.borrow_mut();
        let value = if state.pci_read_fails {
            Err(Fault::Pci)
        } else if state.bme_delay != 0 {
            state.bme_delay -= 1;
            Ok(MEMORY | BUS_MASTER | INT_DISABLE)
        } else {
            Ok(state.command)
        };
        state.io.push(Io::PciRead(value));
        value
    }

    fn pci_write_command(&mut self, value: u16) -> Result<(), Fault> {
        let mut state = self.0.borrow_mut();
        state.io.push(Io::PciWrite(value));
        if state.pci_write_fails {
            Err(Fault::Pci)
        } else {
            state.command = value;
            Ok(())
        }
    }

    fn read8(&self, address: u64) -> u8 {
        self.read(address, 1) as u8
    }
    fn read16(&self, address: u64) -> u16 {
        self.read(address, 2) as u16
    }
    fn read32(&self, address: u64) -> u32 {
        self.read(address, 4) as u32
    }
    fn write8(&self, address: u64, value: u8) {
        self.write(address, 1, value.into());
    }
    fn write16(&self, address: u64, value: u16) {
        self.write(address, 2, value.into());
    }
    fn write32(&self, address: u64, value: u32) {
        self.write(address, 4, value.into());
    }
    fn dma_read8(&self, address: u64) -> u8 {
        self.read(address, 1) as u8
    }
    fn dma_read16(&self, address: u64) -> u16 {
        self.read(address, 2) as u16
    }
    fn dma_read32(&self, address: u64) -> u32 {
        self.read(address, 4) as u32
    }
    fn dma_write8(&self, address: u64, value: u8) {
        self.write(address, 1, value.into());
    }
    fn dma_write16(&self, address: u64, value: u16) {
        self.write(address, 2, value.into());
    }
    fn dma_write32(&self, address: u64, value: u32) {
        self.write(address, 4, value.into());
    }
    fn dma_write64(&self, address: u64, value: u64) {
        self.write(address, 8, value);
    }
    fn barrier(&self, kind: Barrier) {
        self.0.borrow_mut().io.push(Io::Barrier(kind));
    }
    fn ticks(&self) -> u64 {
        let mut state = self.0.borrow_mut();
        let now = state.now;
        state.now = now.saturating_add(10);
        state.io.push(Io::Clock(now));
        now
    }
    fn used_snapshot(&self, used_page: u64, offsets: [u64; 3]) -> [u16; 3] {
        assert_eq!(used_page, FIRST + queue::PAGE);
        assert_eq!(offsets, [2, 0x102, 0x202]);
        let mut state = self.0.borrow_mut();
        state.snapshots += 1;
        let current = state.snapshots;
        if state.status_back_at == Some(current) {
            state.status = STATUS_LIVE;
        }
        if state.bme_back_at == Some(current) {
            state.command |= BUS_MASTER;
        }
        let values = [
            u16::from(state.change_at.is_some_and(|at| current >= at)),
            0,
            0,
        ];
        state.io.push(Io::Snapshot(values));
        values
    }
    fn trace(&self, bytes: &[u8]) {
        self.0.borrow_mut().io.push(Io::Trace(bytes.to_vec()));
    }
}

fn pool() -> Pool {
    Pool::new(
        core::array::from_fn(|i| FIRST + i as u64 * queue::PAGE),
        FIRST + 6 * queue::PAGE,
    )
    .unwrap()
}

fn regions() -> Regions {
    Regions {
        common: Region {
            base: COMMON,
            length: 0x38,
        },
        notify: Region {
            base: NOTIFY,
            length: 0x100,
        },
        device: Region {
            base: CONFIG,
            length: 12,
        },
        notify_multiplier: 2,
    }
}

fn live() -> (Controller<Model>, Model) {
    let model = Model::new();
    let mut device = Controller::new(model.clone(), regions(), pool(), 1).unwrap();
    device.life.go_live().unwrap();
    (device, model)
}

fn acknowledged(model: &Model) -> bool {
    model
        .0
        .borrow()
        .io
        .iter()
        .any(|io| matches!(io, Io::Trace(bytes) if bytes == b"ACK\n"))
}

#[test]
fn shape_constructor_performs_no_io() {
    let model = Model::new();
    let device = Controller::new(model.clone(), regions(), pool(), 1).unwrap();
    assert!(model.0.borrow().io.is_empty());
    assert_eq!(device.pool(), pool());
    let mut bad = regions();
    bad.common.base = u64::MAX - 3;
    assert!(Controller::new(model.clone(), bad, pool(), 1).is_err());
    assert!(Controller::new(model.clone(), regions(), pool(), 0).is_err());
    assert!(model.0.borrow().io.is_empty());
    assert_eq!(model.0.borrow().drops, 0);
}

#[test]
fn acknowledged_fence_brackets_readback_and_advances_epoch_once() {
    let (mut device, model) = live();
    let pages = device.pool().pages();
    assert_eq!(device.fence(100, b"ACK\n"), Ok(1));
    assert_eq!(device.life().phase(), Phase::Offline);
    assert!(acknowledged(&model));
    assert_eq!(device.pool().pages(), pages);
    let io = &model.0.borrow().io;
    let reset = io
        .iter()
        .position(|v| *v == Io::Write(COMMON + u64::from(DEVICE_STATUS), 1, 0))
        .unwrap();
    let bme = io
        .iter()
        .position(|v| *v == Io::PciWrite(MEMORY | INT_DISABLE))
        .unwrap();
    let first = io
        .iter()
        .position(|v| matches!(v, Io::Snapshot(_)))
        .unwrap();
    assert!(reset < bme && bme < first);
    assert!(io.iter().filter(|v| matches!(v, Io::Snapshot(_))).count() >= 4);
    assert!(!io
        .iter()
        .any(|v| matches!(v, Io::Write(address, _, _) if *address >= FIRST)));
}

#[test]
fn independent_delayed_acknowledgements_are_both_required() {
    for (status, bme) in [(2, 0), (0, 2), (1, 2)] {
        let (mut device, model) = live();
        model.0.borrow_mut().status_delay = status;
        model.0.borrow_mut().bme_delay = bme;
        assert_eq!(device.fence(200, b"ACK\n"), Ok(1));
        assert!(acknowledged(&model));
        assert!(model.0.borrow().snapshots >= 4);
    }
}

#[test]
fn used_changes_in_bracket_window_or_final_observation_quarantine() {
    let (mut good, model) = live();
    good.fence(100, b"ACK\n").unwrap();
    let last = model.0.borrow().snapshots;
    for at in [2, 3, last] {
        let (mut device, model) = live();
        model.0.borrow_mut().change_at = Some(at);
        assert_eq!(device.fence(100, b"ACK\n"), Err(Fault::Quarantined));
        assert_eq!(device.life().phase(), Phase::Quarantined);
        assert_eq!(device.life().epoch(), 0);
        assert!(!acknowledged(&model));
    }
}

#[test]
fn returned_status_or_bme_and_unreadable_pci_never_acknowledge() {
    for kind in 0..4 {
        let (mut device, model) = live();
        match kind {
            0 => model.0.borrow_mut().status_back_at = Some(3),
            1 => model.0.borrow_mut().bme_back_at = Some(3),
            2 => model.0.borrow_mut().pci_read_fails = true,
            _ => model.0.borrow_mut().pci_write_fails = true,
        }
        assert_eq!(device.fence(100, b"ACK\n"), Err(Fault::Quarantined));
        assert!(!acknowledged(&model));
    }
}

#[test]
fn zero_budget_overflow_and_existing_quarantine_retain_adapter() {
    for kind in 0..3 {
        let (mut device, model) = live();
        if kind == 1 {
            model.0.borrow_mut().now = u64::MAX - 10;
        }
        if kind == 2 {
            device.life.quarantine();
        }
        assert_eq!(
            device.fence(if kind == 0 { 0 } else { 100 }, b"ACK\n"),
            Err(Fault::Quarantined)
        );
        let count = model.0.borrow().io.len();
        assert!(device.initialize().is_err());
        let mut out = [0; 4];
        assert!(device.control(&[0; 8], 4, &mut out, false).is_err());
        assert_eq!(model.0.borrow().io.len(), count);
        {
            let _retained_until_here = device;
        }
        assert_eq!(model.0.borrow().drops, 0);
        assert!(!acknowledged(&model));
    }
}

#[test]
fn real_controller_initializes_output_and_completes_control_and_tx() {
    let model = Model::new();
    let mut device = Controller::new(model.clone(), regions(), pool(), 1).unwrap();
    assert_eq!(device.initialize(), Ok(true));
    let mut stream = device.open_stream().unwrap();
    device.configure(&mut stream).unwrap();
    let mut words = vec![];
    device
        .publish_tx(&stream, 0, FIXTURE_PERIOD_BYTES as usize, |offset| {
            words.push(offset);
            offset as u32 ^ 0xabad_cafe
        })
        .unwrap();
    device.start_stream(&mut stream).unwrap();
    assert_eq!(device.poll_tx(&mut stream), Ok(Some(0)));
    assert_eq!(device.poll_tx(&mut stream), Ok(None));
    device.stop_stream(&mut stream).unwrap();
    device.release_stream(&mut stream).unwrap();
    let before = model.0.borrow().io.clone();
    assert!(device.release_stream(&mut stream).is_err());
    assert_eq!(model.0.borrow().io, before);
    assert_eq!(
        words,
        (0..FIXTURE_PERIOD_BYTES as usize)
            .step_by(4)
            .collect::<Vec<_>>()
    );
    let s = model.0.borrow();
    assert!(!s.io.iter().any(|io| matches!(io, Io::Write(address, 2, 3) if *address >= NOTIFY && *address < NOTIFY + 0x100)));
    assert_eq!(s.queue_registers.get(&(RXQ, u64::from(QUEUE_ENABLE))), None);
    assert_eq!(
        load(&s.memory, pool().tx_slot(0).unwrap() + 4, 4),
        0xabad_cafe
    );
    assert_eq!(
        load(
            &s.memory,
            pool().tx_slot(0).unwrap() + 4 + u64::from(FIXTURE_PERIOD_BYTES) - 4,
            4
        ),
        (u64::from(FIXTURE_PERIOD_BYTES) - 4) ^ 0xabad_cafe
    );
}

#[test]
fn unsupported_features_never_enable_bus_master_and_unstable_config_never_goes_live() {
    for offered in [0, (1 << 32) | (1 << 33)] {
        let model = Model::new();
        model.0.borrow_mut().offered = offered;
        let mut device = Controller::new(model.clone(), regions(), pool(), 1).unwrap();
        assert_eq!(device.initialize(), Ok(false));
        assert!(!model
            .0
            .borrow()
            .io
            .iter()
            .any(|io| matches!(io, Io::PciWrite(value) if value & BUS_MASTER != 0)));
    }
    let model = Model::new();
    model.0.borrow_mut().unstable_config = true;
    let mut device = Controller::new(model.clone(), regions(), pool(), 1).unwrap();
    assert_eq!(
        device.initialize(),
        Err(Fault::Queue(queue::Error::Unstable))
    );
    assert_eq!(device.life().phase(), Phase::Offline);
    assert!(!model
        .0
        .borrow()
        .io
        .iter()
        .any(|io| matches!(io, Io::PciWrite(value) if value & BUS_MASTER != 0)));
}

#[test]
fn publication_refuses_invalid_or_busy_requests_before_copy_and_dma() {
    let model = Model::new();
    let mut device = Controller::new(model.clone(), regions(), pool(), 1).unwrap();
    device.initialize().unwrap();
    let mut stream = device.open_stream().unwrap();
    device.configure(&mut stream).unwrap();
    for (slot, length) in [(TX_SLOTS, 4), (0, 3), (0, usize::MAX)] {
        let before = model.0.borrow().io.clone();
        assert!(device
            .publish_tx(&stream, slot, length, |_| panic!("invalid caller copy"))
            .is_err());
        assert_eq!(model.0.borrow().io, before);
    }
    model.0.borrow_mut().complete = false;
    device.publish_tx(&stream, 0, 4, |_| 1).unwrap();
    let before = model.0.borrow().io.clone();
    assert!(device
        .publish_tx(&stream, 0, 4, |_| panic!("busy caller copy"))
        .is_err());
    assert_eq!(model.0.borrow().io, before);
}

#[test]
fn control_timeout_keeps_request_owned_and_fence_does_not_authorize_reinit() {
    let model = Model::new();
    let mut device = Controller::new(model.clone(), regions(), pool(), 1).unwrap();
    device.initialize().unwrap();
    model.0.borrow_mut().complete = false;
    assert!(matches!(
        device.open_stream(),
        Err(Fault::Timeout(b"CONTROL_TIMEOUT"))
    ));
    assert_eq!(device.rings()[CONTROL].outstanding(), 1);
    let pages = device.pool().pages();
    assert_eq!(device.fence(100, b"ACK\n"), Ok(1));
    let before = model.0.borrow().io.clone();
    assert_eq!(device.initialize(), Err(Fault::State));
    assert_eq!(model.0.borrow().io, before);
    assert_eq!(device.pool().pages(), pages);
    {
        let _retained_until_here = device;
    }
    assert_eq!(model.0.borrow().drops, 0);
}

#[test]
fn malformed_device_tx_completion_never_releases_the_published_slot() {
    for (id, length, expected) in [
        (7, 8, queue::Error::UnknownId),
        (0, 7, queue::Error::Length),
    ] {
        let model = Model::new();
        let mut device = Controller::new(model.clone(), regions(), pool(), 1).unwrap();
        device.initialize().unwrap();
        let mut stream = device.open_stream().unwrap();
        device.configure(&mut stream).unwrap();
        device.publish_tx(&stream, 0, 4, |_| 0x1234).unwrap();
        device.start_stream(&mut stream).unwrap();
        let entry = pool().used(queue::TXQ).unwrap() + 4;
        store(&mut model.0.borrow_mut().memory, entry, 4, id);
        store(&mut model.0.borrow_mut().memory, entry + 4, 4, length);
        assert_eq!(device.poll_tx(&mut stream), Err(Fault::Queue(expected)));
        assert_eq!(device.rings()[TX].outstanding(), 1);
        assert_eq!(device.rings()[TX].used_index(), 0);
    }
}
