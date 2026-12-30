use baryon_os_ahci::{
    command::Range,
    reader::{Access, Error, InitError, Page, Reader, WriteAccess, WriteError, Writer},
};
use driver_core::{PciAddress, PciDeviceDescriptor};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Good,
    ColdReady,
    ColdAtapi,
    ColdStuck,
    LateCommand,
    LateFlags,
    LateDecode,
    LateReset,
    CompletionDecode,
    CompletionReset,
    PostCompletionDecode,
    PostCompletionReset,
    Count,
    Fis,
    Status,
    Sact,
    Timeout,
    PartialLoad,
    StopCr,
    StopFr,
    Bme,
}
struct State {
    regs: BTreeMap<u32, u32>,
    pages: [[u8; 4096]; 4],
    physical: [u64; 4],
    aperture: Range,
    mapped: u64,
    command: u16,
    command_reads: usize,
    mutations: usize,
    fail: Option<usize>,
    mode: Mode,
    trace: Vec<String>,
    authorized: bool,
    flush_supported: bool,
    logical_bytes: usize,
    writes: Vec<Vec<u8>>,
    flushes: usize,
    clock: i64,
    step: i64,
    /// Looks at the clock before it moves by one step.
    looks_for_step: usize,
    /// Milliseconds that the controller needs for a command, for a stop and for the first frame.
    command_ms: i64,
    stop_ms: i64,
    ready_ms: i64,
    due: Vec<(i64, Event)>,
    looks: usize,
    /// PxTFD shows a device fault after the command.
    fault_at_end: bool,
    /// Change the received frames after a good end.
    frames: Option<fn(&mut [u8; 4096])>,
}
#[derive(Clone, Copy)]
enum Event {
    Command,
    /// PxCMD without the running bits of the stopped engine.
    Stopped(u32),
    Ready,
}
impl State {
    fn after(&mut self, wait: i64, event: Event) {
        if wait == 0 {
            self.happen(event);
        } else {
            self.due.push((self.clock + wait, event));
        }
    }
    fn happen(&mut self, event: Event) {
        match event {
            Event::Command => self.complete(),
            Event::Stopped(running) => *self.regs.get_mut(&0x118).unwrap() &= !running,
            Event::Ready => {
                let signature = if self.mode == Mode::ColdAtapi {
                    0xeb14_0101
                } else {
                    0x101
                };
                self.regs.insert(0x124, signature);
                // A device fault from before the first command does not say that it is busy.
                self.regs.insert(0x120, 0x170);
            }
        }
    }
    fn mutate(&mut self, entry: String) -> bool {
        self.mutations += 1;
        self.trace.push(entry);
        self.fail != Some(self.mutations)
    }
    fn complete(&mut self) {
        if self.mode == Mode::Timeout {
            return;
        }
        let opcode = self.pages[2][2];
        let n = if opcode == 0xea {
            assert_eq!(&self.pages[0][..4], &[5, 0, 0, 0]);
            assert!(self.pages[2][128..].iter().all(|v| *v == 0));
            0
        } else {
            let flags = if opcode == 0x35 { 0x45 } else { 5 };
            assert_eq!(&self.pages[0][..4], &[flags, 0, 1, 0]);
            u32::from_le_bytes(self.pages[2][140..144].try_into().unwrap()) as usize + 1
        };
        self.regs.insert(0x120, 0x50);
        assert!(n <= 4096);
        match opcode {
            0xec => {
                assert_eq!(n, 512);
                let features = if self.flush_supported { 0x6400 } else { 0x4400 };
                let size = if self.logical_bytes == 4096 {
                    0x5000
                } else {
                    0x4000
                };
                for (i, v) in [(0, 0x40u16), (49, 0x300), (83, features), (106, size)] {
                    self.pages[3][i * 2..i * 2 + 2].copy_from_slice(&v.to_le_bytes());
                }
                if self.logical_bytes == 4096 {
                    self.pages[3][234..236].copy_from_slice(&2048u16.to_le_bytes());
                }
                self.pages[3][200..208].copy_from_slice(&1024u64.to_le_bytes());
            }
            0x25 => self.pages[3][..n].fill(0x6a),
            0x35 => {
                let count = u16::from_le_bytes(self.pages[2][12..14].try_into().unwrap());
                assert_eq!(n, usize::from(count) * self.logical_bytes);
                self.writes.push(self.pages[3][..n].to_vec());
            }
            0xea => self.flushes += 1,
            op => panic!("unexpected opcode {op:x}"),
        }
        let count = if self.mode == Mode::Count {
            n as u32 + 1
        } else {
            n as u32
        };
        self.pages[0][4..8].copy_from_slice(&count.to_le_bytes());
        // AHCI 1.3.1 sections 5.3.9 and 5.6.3.3: PIO data-in ends without a register frame.
        // PIO Setup: device to host, interrupt, DRQ set at first and clear at the end.
        if opcode == 0xec {
            self.pages[1][0x20..0x24].copy_from_slice(&[0x5f, 0x60, 0x58, 0]);
            self.pages[1][0x2f] = 0x50;
            self.pages[1][0x30..0x32].copy_from_slice(&512u16.to_le_bytes());
        } else {
            self.pages[1][0x40..0x44].copy_from_slice(&[0x34, 0x40, 0x50, 0]);
        }
        if self.mode == Mode::Fis {
            self.pages[1][0x42] = 1;
        }
        if let Some(change) = self.frames {
            change(&mut self.pages[1]);
        }
        if self.mode == Mode::Status {
            self.regs.insert(0x110, 1 << 30);
        }
        if self.mode == Mode::Sact {
            self.regs.insert(0x134, 1);
        }
        if self.fault_at_end {
            self.regs.insert(0x120, 0x70);
        }
        self.regs.insert(0x138, 0);
        if self.mode == Mode::CompletionDecode {
            self.command &= !2;
        }
        if self.mode == Mode::CompletionReset {
            self.regs.clear();
        }
    }
}
struct Fake {
    state: Rc<RefCell<State>>,
    drops: Rc<Cell<usize>>,
}
impl Drop for Fake {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}
impl WriteAccess for Fake {
    fn write_authorized(&self) -> bool {
        self.state.borrow().authorized
    }
}
impl Access for Fake {
    fn mapped_bytes(&self) -> u64 {
        self.state.borrow().mapped
    }
    fn aperture(&self) -> Range {
        self.state.borrow().aperture
    }
    fn physical(&self, p: Page) -> u64 {
        self.state.borrow().physical[p as usize]
    }
    fn command(&mut self) -> Option<u16> {
        let mut s = self.state.borrow_mut();
        s.command_reads += 1;
        if s.command_reads == 2 {
            if s.mode == Mode::LateCommand {
                s.command &= !2;
            }
            if s.mode == Mode::LateFlags {
                s.command |= 1;
            }
        }
        Some(s.command)
    }
    fn set_command(&mut self, v: u16) -> bool {
        let mut s = self.state.borrow_mut();
        if !s.mutate(format!("pci:{v:x}")) {
            return false;
        }
        if s.mode != Mode::Bme || v & 4 != 0 {
            s.command = v;
        }
        true
    }
    fn read32(&mut self, off: u32) -> Option<u32> {
        let s = self.state.borrow();
        if s.command & 2 == 0 {
            return Some(0);
        }
        Some(*s.regs.get(&off).unwrap_or(&0))
    }
    fn write32(&mut self, off: u32, v: u32) -> bool {
        let mut s = self.state.borrow_mut();
        if !s.mutate(format!("reg:{off:x}:{v:x}")) {
            return false;
        }
        if matches!(off, 0x110 | 0x130) {
            s.regs.insert(off, 0);
        } else if off == 0x118 {
            let before = s.regs.get(&off).copied().unwrap_or(0);
            let mut cmd = v & !0xc000;
            for (start, running, stuck) in
                [(1, 1 << 15, Mode::StopCr), (0x10, 1 << 14, Mode::StopFr)]
            {
                if v & start != 0 || s.mode == stuck {
                    cmd |= running;
                } else if before & running != 0 && s.stop_ms != 0 {
                    cmd |= running;
                    let wait = s.stop_ms;
                    s.after(wait, Event::Stopped(running));
                }
            }
            s.regs.insert(off, cmd);
            if v & 0x10 != 0 && matches!(s.mode, Mode::ColdReady | Mode::ColdAtapi) {
                let wait = s.ready_ms;
                s.after(wait, Event::Ready);
            }
        } else {
            s.regs.insert(off, v);
        }
        if off == 0x138 && v == 1 {
            let wait = s.command_ms;
            s.after(wait, Event::Command);
        }
        true
    }
    fn zero(&mut self, p: Page) -> bool {
        let mut s = self.state.borrow_mut();
        if !s.mutate(format!("zero:{p:?}")) {
            return false;
        }
        s.pages[p as usize].fill(0);
        true
    }
    fn load(&mut self, p: Page, off: usize, out: &mut [u8]) -> bool {
        let s = self.state.borrow();
        assert!(off + out.len() <= 4096);
        if s.mode == Mode::PartialLoad && p == Page::Data {
            out.fill(0xff);
            return false;
        }
        out.copy_from_slice(&s.pages[p as usize][off..off + out.len()]);
        true
    }
    fn store(&mut self, p: Page, off: usize, b: &[u8]) -> bool {
        let mut s = self.state.borrow_mut();
        assert!(off + b.len() <= 4096);
        if !s.mutate(format!("store:{p:?}")) {
            return false;
        }
        s.pages[p as usize][off..off + b.len()].copy_from_slice(b);
        true
    }
    fn publish(&mut self) {
        let mut s = self.state.borrow_mut();
        s.trace.push("publish".into());
        if s.mode == Mode::LateDecode {
            s.command &= !2;
        }
        if s.mode == Mode::LateReset {
            s.regs.clear();
        }
        if s.pages[1][0x40] == 0x34 && s.regs.get(&0x138) == Some(&0) {
            if s.mode == Mode::PostCompletionDecode {
                s.command &= !2;
            }
            if s.mode == Mode::PostCompletionReset {
                s.regs.clear();
            }
        }
    }
    fn now_ms(&mut self) -> u64 {
        let mut s = self.state.borrow_mut();
        s.looks += 1;
        if s.looks.is_multiple_of(s.looks_for_step) {
            s.clock += s.step;
        }
        let now = s.clock;
        while let Some(at) = s.due.iter().position(|(due, _)| *due <= now) {
            let (_, event) = s.due.remove(at);
            s.happen(event);
        }
        now as u64
    }
}
fn device() -> PciDeviceDescriptor {
    PciDeviceDescriptor {
        address: PciAddress {
            segment: 0,
            bus: 0,
            device: 31,
            function: 2,
        },
        vendor_id: 0x8086,
        device_id: 0x2922,
        class: 1,
        subclass: 6,
        programming_interface: 1,
        revision: 2,
        subsystem_vendor_id: None,
        subsystem_device_id: None,
    }
}
fn model() -> (Fake, Rc<RefCell<State>>, Rc<Cell<usize>>) {
    let state = Rc::new(RefCell::new(State {
        regs: BTreeMap::from([
            (0, 0x8000_0001),
            (4, 1 << 31),
            (0xc, 3),
            (0x10, 0x10000),
            (0x128, 0x133),
            (0x124, 0x101),
        ]),
        pages: [[0xa5; 4096]; 4],
        physical: [0x100000, 0x101000, 0x102000, 0x103000],
        aperture: Range {
            start: 0x100000,
            bytes: 0x4000,
        },
        mapped: 0x1100,
        command: 0x402,
        command_reads: 0,
        mutations: 0,
        fail: None,
        mode: Mode::Good,
        trace: vec![],
        authorized: false,
        flush_supported: false,
        logical_bytes: 512,
        writes: vec![],
        flushes: 0,
        clock: 5_000_000,
        step: 1,
        looks_for_step: 1,
        command_ms: 0,
        stop_ms: 0,
        ready_ms: 0,
        due: vec![],
        looks: 0,
        fault_at_end: false,
        frames: None,
    }));
    let drops = Rc::new(Cell::new(0));
    (
        Fake {
            state: state.clone(),
            drops: drops.clone(),
        },
        state,
        drops,
    )
}
fn attach(a: Fake) -> Reader<Fake> {
    match Reader::attach(a, device(), 0) {
        Ok(r) => r,
        Err(_) => panic!("unexpected attach failure"),
    }
}
fn writer(a: Fake) -> Writer<Fake> {
    let mut reader = attach(a);
    reader.identify().unwrap();
    match Writer::from_identified(reader) {
        Ok(writer) => writer,
        Err(_) => panic!("unexpected write conversion refusal"),
    }
}

#[test]
fn write_conversion_requires_explicit_grant_and_identified_flush_support_without_mutation() {
    for (authorized, support, identified, expected) in [
        (false, true, true, WriteError::Denied),
        (true, false, true, WriteError::Unsupported),
        (true, true, false, WriteError::Refused(Error::Geometry)),
    ] {
        let (a, state, drops) = model();
        state.borrow_mut().authorized = authorized;
        state.borrow_mut().flush_supported = support;
        let mut reader = attach(a);
        if identified {
            reader.identify().unwrap();
        }
        let before = state.borrow().pages;
        let mutations = state.borrow().mutations;
        let reader = match Writer::from_identified(reader) {
            Err((error, reader)) => {
                assert_eq!(error, expected);
                reader
            }
            Ok(_) => panic!("ungranted or unsupported writer"),
        };
        assert_eq!(state.borrow().pages, before);
        assert_eq!(state.borrow().mutations, mutations);
        assert!(state.borrow().writes.is_empty());
        assert_eq!(state.borrow().flushes, 0);
        let access = match reader.finish() {
            Ok(access) => access,
            Err(_) => panic!("refused conversion lost quiescence"),
        };
        drop(access);
        assert_eq!(drops.get(), 1);
    }
}

#[test]
fn granted_writes_copy_payload_before_publication_flush_and_recheck_grant() {
    for logical_bytes in [512, 4096] {
        let (a, state, drops) = model();
        state.borrow_mut().authorized = true;
        state.borrow_mut().flush_supported = true;
        state.borrow_mut().logical_bytes = logical_bytes;
        let mut writer = writer(a);
        let input: Vec<u8> = (0..logical_bytes).map(|i| (i * 37 + 19) as u8).collect();
        writer.write(1023, 1, &input).unwrap();
        assert_eq!(state.borrow().writes, vec![input.clone()]);
        let trace = state.borrow().trace.clone();
        let issue = trace.iter().rposition(|v| v == "reg:138:1").unwrap();
        let payload = trace[..issue]
            .iter()
            .rposition(|v| v == "store:Data")
            .unwrap();
        let publish = trace[..issue].iter().rposition(|v| v == "publish").unwrap();
        assert!(payload < publish && publish < issue);
        writer.flush().unwrap();
        assert_eq!(state.borrow().flushes, 1);
        let before = state.borrow().pages;
        let mutations = state.borrow().mutations;
        state.borrow_mut().authorized = false;
        assert_eq!(writer.write(0, 1, &input), Err(WriteError::Denied));
        assert_eq!(writer.flush(), Err(WriteError::Denied));
        assert_eq!(state.borrow().pages, before);
        assert_eq!(state.borrow().mutations, mutations);
        state.borrow_mut().authorized = true;
        writer.flush().unwrap();
        assert_eq!(state.borrow().flushes, 2);
        let access = match writer.finish() {
            Ok(access) => access,
            Err(_) => panic!("writer did not quiesce"),
        };
        assert_eq!(state.borrow().command & 4, 0);
        assert_eq!(state.borrow().regs[&0x118] & 0xc011, 0);
        drop(access);
        assert_eq!(drops.get(), 1);
    }
}

#[test]
fn malformed_writes_refuse_before_dma_and_leave_source_unchanged() {
    let (a, state, _) = model();
    state.borrow_mut().authorized = true;
    state.borrow_mut().flush_supported = true;
    let mut writer = writer(a);
    for (lba, count, bytes) in [
        (0, 0, 0),
        (0, 9, 4608),
        (1023, 2, 1024),
        (1024, 1, 512),
        (u64::MAX, 1, 512),
        (0, 1, 511),
    ] {
        let input = vec![0xc7; bytes];
        let before = state.borrow().pages;
        let mutations = state.borrow().mutations;
        assert_eq!(
            writer.write(lba, count, &input),
            Err(WriteError::Refused(Error::Request))
        );
        assert_eq!(input, vec![0xc7; bytes]);
        assert_eq!(state.borrow().pages, before);
        assert_eq!(state.borrow().mutations, mutations);
    }
    assert!(writer.finish().is_ok());
}

#[test]
fn uncertain_write_and_flush_latch_all_reuse_and_retain_until_quiescence() {
    for flush in [false, true] {
        for mode in [
            Mode::Count,
            Mode::Fis,
            Mode::Status,
            Mode::Sact,
            Mode::Timeout,
            Mode::LateDecode,
            Mode::LateReset,
            Mode::CompletionDecode,
            Mode::CompletionReset,
            Mode::PostCompletionDecode,
            Mode::PostCompletionReset,
        ] {
            let (a, state, drops) = model();
            state.borrow_mut().authorized = true;
            state.borrow_mut().flush_supported = true;
            let mut writer = writer(a);
            state.borrow_mut().mode = mode;
            let result = if flush {
                writer.flush()
            } else {
                writer.write(0, 1, &[0x7d; 512])
            };
            assert!(matches!(result, Err(WriteError::Uncertain(_))));
            let before = state.borrow().pages;
            let mutations = state.borrow().mutations;
            assert_eq!(
                writer.write(0, 1, &[0x7d; 512]),
                Err(WriteError::Refused(Error::Uncertain))
            );
            assert_eq!(writer.flush(), Err(WriteError::Refused(Error::Uncertain)));
            let mut output = [0xcc; 512];
            assert_eq!(writer.read(0, 1, &mut output), Err(Error::Uncertain));
            assert_eq!(output, [0xcc; 512]);
            assert_eq!(state.borrow().pages, before);
            assert_eq!(state.borrow().mutations, mutations);
            if matches!(
                mode,
                Mode::Sact
                    | Mode::Timeout
                    | Mode::LateDecode
                    | Mode::LateReset
                    | Mode::CompletionDecode
                    | Mode::CompletionReset
                    | Mode::PostCompletionDecode
                    | Mode::PostCompletionReset
            ) {
                match writer.finish() {
                    Err((_, retained)) => drop(retained),
                    Ok(_) => panic!("pending DMA was released"),
                }
                assert_eq!(drops.get(), 0);
            } else {
                let access = match writer.finish() {
                    Ok(access) => access,
                    Err(_) => panic!("acknowledged quiescence did not release"),
                };
                assert_eq!(state.borrow().command & 4, 0);
                drop(access);
                assert_eq!(drops.get(), 1);
            }
        }
    }
}

#[test]
fn payload_store_failure_is_uncertain_and_failed_finish_can_only_release_after_ack() {
    let (a, state, drops) = model();
    state.borrow_mut().authorized = true;
    state.borrow_mut().flush_supported = true;
    let mut writer = writer(a);
    let failure = state.borrow().mutations + 5;
    state.borrow_mut().fail = Some(failure);
    assert_eq!(
        writer.write(0, 1, &[0x7d; 512]),
        Err(WriteError::Uncertain(Error::Io))
    );
    assert!(state.borrow().writes.is_empty());
    state.borrow_mut().mode = Mode::StopCr;
    let writer = match writer.finish() {
        Err((_, writer)) => writer,
        Ok(_) => panic!("unacknowledged stop released access"),
    };
    assert_eq!(drops.get(), 0);
    state.borrow_mut().mode = Mode::Good;
    let access = match writer.finish() {
        Ok(access) => access,
        Err(_) => panic!("later acknowledged stop did not release"),
    };
    assert_eq!(state.borrow().command & 4, 0);
    drop(access);
    assert_eq!(drops.get(), 1);
}
#[test]
fn preflight_refuses_other_ports_firmware_identity_pool_and_extents_without_mutation() {
    for case in 0..23 {
        let (a, s, drops) = model();
        let mut dev = device();
        let mut port = 0;
        {
            let mut s = s.borrow_mut();
            match case {
                0 => {
                    s.regs.insert(0x198, 1);
                }
                1 => {
                    s.regs.insert(0x198, 0x10);
                }
                2 => {
                    s.regs.insert(0x1b8, 1);
                }
                3 => {
                    s.regs.insert(0x1b4, 1);
                }
                4..=6 => {
                    s.regs.insert(0x10, 0x10300);
                    s.regs.insert(0x24, 1);
                    s.regs.insert(0x28, [1, 2, 16][case - 4]);
                }
                7 => s.command |= 4,
                8 => s.command &= !2,
                9 => s.physical[1] = s.physical[0],
                10 => s.physical[0] += 1,
                11 => s.physical[0] = u64::MAX - 4095,
                12 => {
                    s.regs.insert(0, 1);
                    s.physical[3] = 1 << 32;
                    s.aperture.bytes = 1 << 33;
                }
                13 => s.mapped = 0x128,
                14 => dev.class = 2,
                15 => port = 32,
                16 => {
                    s.regs.insert(0x124, 0xeb140101);
                }
                17 => s.aperture.bytes = 0x3000,
                18 => {
                    s.regs.insert(0x198, 1 << 15);
                }
                19 => {
                    s.regs.insert(0x198, 1 << 14);
                }
                20 => {
                    s.regs.insert(0x124, 0);
                }
                21 => {
                    s.regs.insert(0x124, u32::MAX);
                }
                22 => {
                    s.regs.insert(0xc, 2);
                }
                _ => unreachable!(),
            }
        }
        match Reader::attach(a, dev, port) {
            Err(InitError::Refused(_, a)) => drop(a),
            _ => panic!("case {case}: must refuse before mutation"),
        }
        assert_eq!(s.borrow().mutations, 0, "case {case}");
        assert_eq!(drops.get(), 1);
    }
}
#[test]
fn successful_model_retains_order_and_releases_only_after_quiescence() {
    let (a, s, drops) = model();
    let mut r = attach(a);
    let trace = s.borrow().trace.clone();
    let bme = trace.iter().position(|v| v == "pci:406").unwrap();
    assert!(trace[..bme].iter().any(|v| v == "publish"));
    for p in [
        "zero:List",
        "zero:Fis",
        "zero:Table",
        "zero:Data",
        "reg:100:100000",
        "reg:108:101000",
    ] {
        assert!(trace[..bme].iter().any(|v| v == p));
    }
    assert_eq!(r.identify().unwrap().sectors(), 1024);
    let mut out = [0; 512];
    r.read(1023, 1, &mut out).unwrap();
    assert_eq!(out, [0x6a; 512]);
    let a = match r.finish() {
        Ok(a) => a,
        Err(_) => panic!("finish failed"),
    };
    assert_eq!(s.borrow().command & 4, 0);
    assert_eq!(s.borrow().regs[&0x118] & 0xc011, 0);
    assert_eq!(drops.get(), 0);
    drop(a);
    assert_eq!(drops.get(), 1);
}
#[test]
fn malformed_requests_leave_dma_and_output_unchanged() {
    let (a, s, _) = model();
    let mut r = attach(a);
    r.identify().unwrap();
    for (lba, count, len) in [
        (0, 0, 0),
        (0, 9, 512),
        (1023, 2, 1024),
        (1024, 1, 512),
        (u64::MAX, 1, 512),
        (0, 1, 511),
    ] {
        let before = s.borrow().pages;
        let mutations = s.borrow().mutations;
        let mut out = vec![0xcc; len];
        assert_eq!(r.read(lba, count, &mut out), Err(Error::Request));
        assert!(out.iter().all(|b| *b == 0xcc));
        assert_eq!(s.borrow().pages, before);
        assert_eq!(s.borrow().mutations, mutations);
    }
    assert!(r.finish().is_ok());
}
#[test]
fn partial_initialization_and_abandonment_quarantine_owned_access() {
    for fail in 1..=14 {
        let (a, s, drops) = model();
        s.borrow_mut().fail = Some(fail);
        match Reader::attach(a, device(), 0) {
            Err(InitError::Retained(_, r)) => drop(r),
            _ => panic!("mutation {fail} must retain"),
        }
        assert_eq!(drops.get(), 0);
    }
    let (a, _, drops) = model();
    drop(attach(a));
    assert_eq!(drops.get(), 0);
}
#[test]
fn completion_failures_never_expose_data_and_latch_uncertainty() {
    for mode in [
        Mode::Count,
        Mode::Fis,
        Mode::Status,
        Mode::Sact,
        Mode::Timeout,
        Mode::PartialLoad,
    ] {
        let (a, s, drops) = model();
        let mut r = attach(a);
        r.identify().unwrap();
        s.borrow_mut().mode = mode;
        let mut out = [0xcc; 512];
        assert!(r.read(0, 1, &mut out).is_err());
        assert_eq!(out, [0xcc; 512]);
        let mutations = s.borrow().mutations;
        assert_eq!(r.read(0, 1, &mut out), Err(Error::Uncertain));
        assert_eq!(s.borrow().mutations, mutations);
        drop(r);
        assert_eq!(drops.get(), 0);
    }
}
#[test]
fn unresponsive_stop_or_bus_master_readback_retains_adapter() {
    for mode in [Mode::StopCr, Mode::StopFr, Mode::Bme] {
        let (a, s, drops) = model();
        let r = attach(a);
        s.borrow_mut().mode = mode;
        match r.finish() {
            Err((_, r)) => drop(r),
            Ok(_) => panic!("unsafe release"),
        };
        assert_eq!(drops.get(), 0);
    }
}

#[test]
fn cold_reset_pair_receives_real_ata_before_start_or_retains() {
    for mode in [Mode::ColdReady, Mode::ColdAtapi, Mode::ColdStuck] {
        let (a, state, drops) = model();
        {
            let mut s = state.borrow_mut();
            s.mode = mode;
            s.regs.insert(0x124, u32::MAX);
            s.regs.insert(0x120, 0x7f);
        }
        match Reader::attach(a, device(), 0) {
            Ok(mut r) => {
                assert!(mode == Mode::ColdReady);
                assert_eq!(r.identify().unwrap().sectors(), 1024);
                assert!(r.finish().is_ok());
                assert_eq!(drops.get(), 1);
            }
            Err(InitError::Retained(_, r)) => {
                assert!(mode != Mode::ColdReady);
                assert_eq!(
                    state.borrow().regs[&0x118] & 1,
                    0,
                    "no ST before ATA readiness"
                );
                assert!(!state.borrow().trace.iter().any(|v| v == "reg:138:1"));
                drop(r);
                assert_eq!(drops.get(), 0);
            }
            Err(_) => panic!("documented cold pair must reach guarded initialization"),
        }
    }
}
#[test]
fn decode_loss_or_reset_cannot_prove_finish_with_mmio_zeroes() {
    for decode in [true, false] {
        let (a, state, drops) = model();
        let r = attach(a);
        if decode {
            state.borrow_mut().command &= !2;
        } else {
            state.borrow_mut().regs.insert(4, (1 << 31) | 1);
        }
        let mutations = state.borrow().mutations;
        match r.finish() {
            Err((Error::Uncertain, r)) => drop(r),
            _ => panic!("must retain"),
        }
        assert_eq!(state.borrow().mutations, mutations);
        assert_eq!(drops.get(), 0);
    }
}

fn late_stop_fault(mode: Mode) {
    let (a, state, drops) = model();
    let r = attach(a);
    let before = state.borrow().trace.len();
    {
        let mut s = state.borrow_mut();
        s.mode = mode;
        s.command_reads = 0;
    }
    let retained = match r.finish() {
        Err((_, reader)) => {
            drop(reader);
            true
        }
        Ok(adapter) => {
            drop(adapter);
            false
        }
    };
    assert!(
        retained,
        "late controller loss released adapter; drops={} trace={:?}",
        drops.get(),
        &state.borrow().trace[before..]
    );
    assert_eq!(drops.get(), 0);
    let s = state.borrow();
    let writes: Vec<_> = s.trace[before..]
        .iter()
        .filter(|v| v.starts_with("pci:"))
        .map(String::as_str)
        .collect();
    if matches!(mode, Mode::LateCommand | Mode::LateFlags) {
        assert!(writes.is_empty());
    } else {
        assert_eq!(writes, vec!["pci:402"]);
    }
}
#[test]
fn late_command_loss_before_bme_write_retains_without_pci_mutation() {
    late_stop_fault(Mode::LateCommand);
}
#[test]
fn late_command_flags_before_bme_write_retain_without_pci_mutation() {
    late_stop_fault(Mode::LateFlags);
}
#[test]
fn late_decode_loss_after_stop_does_not_make_zero_mmio_a_stop_proof() {
    late_stop_fault(Mode::LateDecode);
}
#[test]
fn late_reset_after_stop_does_not_make_zero_mmio_a_stop_proof() {
    late_stop_fault(Mode::LateReset);
}

#[test]
fn identify_ends_with_a_pio_setup_frame_and_no_register_frame() {
    let (a, state, _) = model();
    let mut r = attach(a);
    assert_eq!(r.identify().unwrap().sectors(), 1024);
    assert_eq!(state.borrow().pages[1][0x20], 0x5f);
    assert_eq!(state.borrow().pages[1][0x40..0x54], [0; 20]);
    let mut out = [0; 512];
    r.read(0, 1, &mut out).unwrap();
    assert_eq!(out, [0x6a; 512]);
    assert!(r.finish().is_ok());
}
#[test]
fn identify_accepts_the_extra_register_frame_of_an_emulated_controller() {
    let emulated: fn(&mut [u8; 4096]) = |f| {
        f[0x21] = 0x40; // No direction,
        f[0x2f] = 0x58; // and DRQ still set in E_Status.
        f[0x40..0x44].copy_from_slice(&[0x34, 0, 0x50, 0]);
    };
    let (a, state, _) = model();
    state.borrow_mut().frames = Some(emulated);
    assert!(attach(a).identify().is_ok());
}
#[test]
fn a_wrong_or_missing_frame_ends_no_command() {
    let bad_pio: [fn(&mut [u8; 4096]); 22] = [
        |f| f[0x20..0x34].fill(0),
        |f| f[0x20] = 0x34,
        |f| f[0x20] = 0x41,
        |f| f[0x21] |= 1,
        |f| f[0x21] &= !0x20,
        |f| f[0x22] |= 1,
        |f| f[0x22] |= 0x80,
        |f| f[0x23] = 4,
        |f| f[0x2f] |= 1,
        |f| f[0x2f] |= 8,
        |f| f[0x2f] |= 0x80,
        |f| f[0x31] = 0,
        |f| f[0x30] = 1,
        // Only a register frame, as after a DMA command.
        |f| {
            f[0x20..0x34].fill(0);
            f[0x40..0x44].copy_from_slice(&[0x34, 0x40, 0x50, 0]);
        },
        // A register frame with an error after a good PIO Setup frame.
        |f| f[0x40..0x44].copy_from_slice(&[0x34, 0x40, 0x51, 4]),
        |f| f[0x40..0x44].copy_from_slice(&[0x34, 0x40, 0x58, 0]),
        |f| f[0x40] = 0x5f,
        // Something in the place of a register frame is not "no frame".
        |f| f[0x40..0x44].copy_from_slice(&[0, 0x40, 0x51, 4]),
        |f| f[0x53] = 1,
        // Device fault without an error bit.
        |f| f[0x22] |= 0x20,
        |f| f[0x2f] |= 0x20,
        |f| f[0x40..0x44].copy_from_slice(&[0x34, 0x40, 0x70, 0]),
    ];
    for (case, change) in bad_pio.into_iter().enumerate() {
        let (a, state, drops) = model();
        let mut r = attach(a);
        state.borrow_mut().frames = Some(change);
        assert_eq!(r.identify(), Err(Error::Status), "case {case}");
        state.borrow_mut().frames = None;
        assert_eq!(r.identify(), Err(Error::Uncertain));
        drop(r);
        assert_eq!(drops.get(), 0);
    }
    let bad_dma: [fn(&mut [u8; 4096]); 7] = [
        |f| f[0x40..0x54].fill(0),
        // A PIO Setup frame does not end a DMA command.
        |f| {
            f[0x40..0x54].fill(0);
            f[0x20..0x24].copy_from_slice(&[0x5f, 0x60, 0x58, 0]);
            f[0x2f] = 0x50;
            f[0x31] = 2;
        },
        |f| f[0x41] |= 1,
        |f| f[0x42] |= 8,
        |f| f[0x42] |= 0x80,
        |f| f[0x43] = 4,
        |f| f[0x42] |= 0x20,
    ];
    for (case, change) in bad_dma.into_iter().enumerate() {
        let (a, state, _) = model();
        let mut r = attach(a);
        r.identify().unwrap();
        state.borrow_mut().frames = Some(change);
        let mut out = [0xcc; 512];
        assert_eq!(r.read(0, 1, &mut out), Err(Error::Status), "case {case}");
        assert_eq!(out, [0xcc; 512]);
    }
}
#[test]
fn a_device_fault_never_reports_a_flush_or_a_write_as_done() {
    for in_register in [false, true] {
        for flush in [false, true] {
            let (a, state, _) = model();
            state.borrow_mut().authorized = true;
            state.borrow_mut().flush_supported = true;
            let mut w = writer(a);
            if in_register {
                state.borrow_mut().fault_at_end = true;
            } else {
                state.borrow_mut().frames = Some(|f| f[0x42] = 0x70);
            }
            let result = if flush {
                w.flush()
            } else {
                w.write(0, 1, &[1; 512])
            };
            assert_eq!(result, Err(WriteError::Uncertain(Error::Status)));
        }
    }
}
#[test]
fn a_disk_that_announced_itself_before_fis_reception_is_not_refused() {
    // AHCI 1.3.1 sections 5.3.2.4, 5.3.2.7 and 5.3.2.8.
    for signature in [u32::MAX, 0x101] {
        for task in [0x80, 0xff] {
            let (a, state, _) = model();
            {
                let mut s = state.borrow_mut();
                s.mode = Mode::ColdReady;
                s.ready_ms = 100;
                s.regs.insert(0x124, signature);
                s.regs.insert(0x120, task);
            }
            assert!(attach(a).identify().is_ok());
        }
    }
    // Another kind of device and an error stay refused before any change.
    for (signature, task) in [(0xeb14_0101, 0x80), (0x101, 0x51)] {
        let (a, state, _) = model();
        state.borrow_mut().regs.insert(0x124, signature);
        state.borrow_mut().regs.insert(0x120, task);
        assert!(matches!(
            Reader::attach(a, device(), 0),
            Err(InitError::Refused(Error::Preflight, _))
        ));
        assert_eq!(state.borrow().mutations, 0);
    }
}
#[test]
fn a_wait_ends_by_time_and_not_by_the_number_of_looks() {
    // A slow disk that is asked every millisecond, and one that is asked very often.
    for (wait, ok) in [(5_000, true), (29_990, true), (30_010, false)] {
        let (a, state, _) = model();
        let mut r = attach(a);
        r.identify().unwrap();
        state.borrow_mut().command_ms = wait;
        let looks = state.borrow().looks;
        let mut out = [0; 512];
        let result = r.read(0, 1, &mut out);
        assert_eq!(result, if ok { Ok(()) } else { Err(Error::Timeout) });
        assert!(state.borrow().looks - looks > 1024);
    }
    let (a, state, _) = model();
    let mut r = attach(a);
    r.identify().unwrap();
    state.borrow_mut().command_ms = 5;
    state.borrow_mut().looks_for_step = 10_000;
    r.read(0, 1, &mut [0; 512]).unwrap();
    // ATA8-ACS section 7.15: a flush may take longer than 30 seconds.
    for (wait, ok) in [(45_000, true), (60_010, false)] {
        let (a, state, _) = model();
        state.borrow_mut().authorized = true;
        state.borrow_mut().flush_supported = true;
        let mut w = writer(a);
        state.borrow_mut().command_ms = wait;
        let expected = if ok {
            Ok(())
        } else {
            Err(WriteError::Uncertain(Error::Timeout))
        };
        assert_eq!(w.flush(), expected);
    }
    // AHCI 1.3.1 section 10.1.2: at least 500 ms for each engine.
    for (wait, ok) in [(499, true), (510, false)] {
        let (a, state, _) = model();
        let r = attach(a);
        state.borrow_mut().stop_ms = wait;
        match r.finish() {
            Ok(_) => assert!(ok),
            Err((error, _)) => assert!(!ok && error == Error::Timeout),
        }
    }
    for (wait, ok) in [(35_000, true), (40_010, false)] {
        let (a, state, _) = model();
        {
            let mut s = state.borrow_mut();
            s.mode = Mode::ColdReady;
            s.ready_ms = wait;
            s.regs.insert(0x124, u32::MAX);
            s.regs.insert(0x120, 0x7f);
        }
        match Reader::attach(a, device(), 0) {
            Ok(_) => assert!(ok),
            Err(InitError::Retained(error, _)) => assert!(!ok && error == Error::Timeout),
            Err(_) => panic!("a cold port is not refused"),
        }
    }
}
#[test]
fn a_caller_that_was_held_up_looks_once_more_and_a_clock_that_runs_back_ends_the_wait() {
    let (a, state, _) = model();
    let mut r = attach(a);
    r.identify().unwrap();
    state.borrow_mut().command_ms = 10;
    state.borrow_mut().step = 100_000;
    let mut out = [0; 512];
    r.read(0, 1, &mut out).unwrap();
    assert_eq!(out, [0x6a; 512]);
    state.borrow_mut().step = -1;
    assert_eq!(r.read(0, 1, &mut out), Err(Error::Timeout));
}
#[test]
fn a_clock_that_stands_still_ends_the_wait() {
    let (a, state, drops) = model();
    let mut r = attach(a);
    r.identify().unwrap();
    state.borrow_mut().mode = Mode::Timeout;
    state.borrow_mut().step = 0;
    assert_eq!(r.read(0, 1, &mut [0; 512]), Err(Error::Timeout));
    drop(r);
    assert_eq!(drops.get(), 0);
}
