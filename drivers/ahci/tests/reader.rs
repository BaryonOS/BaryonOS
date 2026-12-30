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
}
impl State {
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
        self.pages[1][0x40] = 0x34;
        if self.mode == Mode::Fis {
            self.pages[1][0x42] = 1;
        }
        if self.mode == Mode::Status {
            self.regs.insert(0x110, 1 << 30);
        }
        if self.mode == Mode::Sact {
            self.regs.insert(0x134, 1);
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
            let mut cmd = v & !0xc000;
            if v & 1 != 0 || s.mode == Mode::StopCr {
                cmd |= 1 << 15;
            }
            if v & 0x10 != 0 || s.mode == Mode::StopFr {
                cmd |= 1 << 14;
            }
            s.regs.insert(off, cmd);
            if v & 0x10 != 0 && matches!(s.mode, Mode::ColdReady | Mode::ColdAtapi) {
                let signature = if s.mode == Mode::ColdAtapi {
                    0xeb14_0101
                } else {
                    0x101
                };
                s.regs.insert(0x124, signature);
                s.regs.insert(0x120, 0);
            }
        } else {
            s.regs.insert(off, v);
        }
        if off == 0x138 && v == 1 {
            s.complete();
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
