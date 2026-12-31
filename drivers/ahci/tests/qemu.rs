//! Host-prepared descriptors in a virtual HBA, not a native guest driver.
//! CPU stopped, no network/host devices; only a newly created synthetic disk.
#![cfg(target_os = "linux")]
use baryon_os_ahci::command::{self, Descriptor, Layout, Range};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
const BAR: u64 = 0xe000_0000;
const CLB: u64 = 0x100000;
const FIS: u64 = 0x101000;
const TABLE: u64 = 0x102000;
const DATA: u64 = 0x103000;
const DISK: usize = 8 << 20;
struct Qtest {
    child: Child,
    io: Option<BufReader<UnixStream>>,
}
impl Drop for Qtest {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Qtest {
    fn ask(&mut self, line: &str) -> String {
        let io = self.io.as_mut().unwrap();
        writeln!(io.get_mut(), "{line}").unwrap();
        let mut answer = String::new();
        assert_ne!(io.read_line(&mut answer).unwrap(), 0, "qtest EOF");
        answer
            .trim_end()
            .strip_prefix("OK")
            .unwrap_or_else(|| panic!("{line}: {answer}"))
            .trim()
            .to_owned()
    }
    fn number(&mut self, line: &str) -> u32 {
        u32::from_str_radix(self.ask(line).trim_start_matches("0x"), 16).unwrap()
    }
    fn config(&mut self, at: u32, v: Option<u32>) -> u32 {
        // Exclusive synthetic ICH9 AHCI 00:1f.2.
        self.ask(&format!("outl 0xcf8 {:#x}", 0x8000_fa00 | at));
        if let Some(v) = v {
            self.ask(&format!("outl 0xcfc {v:#x}"));
            0
        } else {
            self.number("inl 0xcfc")
        }
    }
    fn reg(&mut self, at: u64) -> u32 {
        self.number(&format!("readl {:#x}", BAR + at))
    }
    fn set(&mut self, at: u64, v: u32) {
        self.ask(&format!("writel {:#x} {v:#x}", BAR + at));
    }
    fn store(&mut self, at: u64, b: &[u8]) {
        let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
        self.ask(&format!("write {at:#x} {:#x} 0x{hex}", b.len()));
    }
    fn load(&mut self, at: u64, n: usize) -> Vec<u8> {
        if n == 0 {
            return vec![];
        }
        let answer = self.ask(&format!("read {at:#x} {n:#x}"));
        let hex = answer.strip_prefix("0x").unwrap();
        assert_eq!(hex.len(), n * 2);
        (0..n)
            .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
            .collect()
    }
    fn execute(&mut self, d: Descriptor, n: usize) -> Vec<u8> {
        assert_eq!(self.reg(0x138), 0);
        assert_eq!(self.reg(0x120) & 0x89, 0, "ready");
        self.ask(&format!("memset {DATA:#x} 0x1000 0xa5"));
        self.store(CLB, &d.header);
        self.store(TABLE, &d.table);
        self.set(0x110, u32::MAX);
        self.set(0x138, 1);
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.reg(0x138) & 1 != 0 {
            assert!(
                Instant::now() < deadline,
                "AHCI timeout TFD={:#x} IS={:#x}",
                self.reg(0x120),
                self.reg(0x110)
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            self.reg(0x110) & 0x7d00_0000,
            0,
            "no HBA/interface/taskfile error"
        );
        assert_eq!(self.reg(0x120) & 0x89, 0);
        assert_eq!(
            self.number(&format!("readl {:#x}", CLB + 4)),
            n as u32,
            "PRDBC"
        );
        let fis = self.load(FIS + 0x40, 20);
        assert_eq!(fis[0], 0x34);
        assert_eq!(fis[2] & 0x89, 0);
        assert_eq!(fis[3], 0);
        let bytes = self.load(DATA, n);
        assert!(
            self.load(DATA + n as u64, 4096 - n)
                .iter()
                .all(|b| *b == 0xa5),
            "no excess DMA"
        );
        bytes
    }
}
fn layout(bytes: u64) -> Layout {
    Layout {
        aperture: Range {
            start: TABLE,
            bytes: 0x2000,
        },
        table: Range {
            start: TABLE,
            bytes: 144,
        },
        data: Range { start: DATA, bytes },
        supports_64_bit: false,
    }
}
#[test]
#[ignore = "requires QEMU; executes read-only descriptors in synthetic HBA"]
fn identify_and_read_boundaries() {
    for sector in [512usize] {
        let (mut q, expected, path, dir) = machine();
        assert_eq!(q.config(0, None), 0x2922_8086);
        assert_eq!(q.config(8, None) >> 8, 0x010601);
        q.config(4, Some(0));
        q.config(0x24, Some(u32::MAX));
        assert_eq!(q.config(0x24, None) & !0xf, 0xffff_f000, "BAR5 length");
        q.config(0x24, Some(BAR as u32));
        q.config(4, Some(0x402));
        q.set(4, 1 << 31);
        assert_ne!(q.reg(0xc) & 1, 0);
        assert_eq!(q.reg(0x128) & 0xf, 3);
        assert_eq!(q.reg(0x118) & 0xc011, 0, "engine stopped");
        assert_eq!(q.reg(0x138), 0, "no issued commands");
        assert_eq!(q.reg(0x134), 0, "no active NCQ commands");
        q.ask(&format!("memset {CLB:#x} 0x4000 0x0"));
        q.set(0x100, CLB as u32);
        q.set(0x104, 0);
        q.set(0x108, FIS as u32);
        q.set(0x10c, 0);
        q.set(0x114, 0);
        q.set(0x130, u32::MAX);
        q.config(4, Some(0x406)); // BME only after the retained pool is initialized.
        q.set(0x118, 0x11);
        let id = q.execute(command::identify(layout(512)).unwrap(), 512);
        let g = command::parse_identify(id.as_slice().try_into().unwrap()).unwrap();
        assert_eq!(g.sector_bytes(), sector as u32);
        assert_eq!(g.sectors(), (DISK / sector) as u64);
        for (lba, count) in [
            (0, 1),
            ((DISK / sector - 1) as u64, 1),
            (0, (4096 / sector) as u16),
        ] {
            let n = sector * usize::from(count);
            let data = q.execute(command::read(layout(n as u64), g, lba, count).unwrap(), n);
            assert_eq!(
                data,
                expected[lba as usize * sector..lba as usize * sector + n]
            );
        }
        drop(q);
        assert_eq!(fs::read(path).unwrap(), expected, "whole disk unchanged");
        println!(
            "sector={sector} IDENTIFY+first+last+4096 bytes verified; {}",
            dir.display()
        );
    }
}

fn machine() -> (Qtest, Vec<u8>, PathBuf, PathBuf) {
    // The tests run in parallel in one process, and two of them can read the same time.
    static MACHINES: AtomicU32 = AtomicU32::new(0);
    let sector = 512usize;
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build/ahci-read");
    fs::create_dir_all(&base).unwrap();
    let dir = base.join(format!(
        "{}-{}-{}-{sector}",
        std::process::id(),
        MACHINES.fetch_add(1, Ordering::Relaxed),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("disk.raw");
    let expected: Vec<u8> = (0..DISK)
        .map(|i| ((i / sector) * 17 + i % sector) as u8)
        .collect();
    let mut disk = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&path)
        .unwrap();
    disk.write_all(&expected).unwrap();
    disk.sync_all().unwrap();
    drop(disk);
    // Socket path is relative to the fixture directory, within AF_UNIX's limit.
    let stderr = fs::File::create(dir.join("qemu.log")).unwrap();
    let program = std::env::var("AHCI_TEST_QEMU").unwrap_or("qemu-system-x86_64".into());
    let child=Command::new(program).current_dir(&dir).args(["-no-user-config","-nodefaults","-display","none","-machine","q35","-accel","tcg","-S","-m","64","-nic","none"])
    .args(["-qtest","unix:q,server=on,wait=off","-qtest-log","none"])
    .args(["-drive","file=disk.raw,format=raw,if=none,id=disk"])
    .args(["-device",&format!("ide-hd,drive=disk,bus=ide.0,logical_block_size={sector},physical_block_size={sector},discard_granularity={sector}")])
    .stdin(Stdio::null()).stdout(Stdio::null()).stderr(stderr).spawn().unwrap();
    let mut q = Qtest { child, io: None };
    let deadline = Instant::now() + Duration::from_secs(5);
    let directory = fs::File::open(&dir).unwrap();
    let socket = format!("/proc/self/fd/{}/q", directory.as_raw_fd());
    let stream = loop {
        if let Ok(s) = UnixStream::connect(&socket) {
            break s;
        }
        assert!(
            q.child.try_wait().unwrap().is_none(),
            "QEMU exited; inspect {}",
            dir.display()
        );
        assert!(Instant::now() < deadline, "qtest startup timeout");
        std::thread::sleep(Duration::from_millis(10));
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    q.io = Some(BufReader::new(stream));
    (q, expected, path, dir)
}

// The fixture owns VM power independently of a possibly quarantined adapter.
struct PowerOff(std::rc::Rc<std::cell::RefCell<Qtest>>);
impl Drop for PowerOff {
    fn drop(&mut self) {
        let mut q = self.0.borrow_mut();
        let _ = q.child.kill();
        let _ = q.child.wait();
    }
}
struct Adapter {
    q: std::rc::Rc<std::cell::RefCell<Qtest>>,
    zeroed: u8,
    write_authorized: std::rc::Rc<std::cell::Cell<bool>>,
    mutations: std::rc::Rc<std::cell::Cell<usize>>,
}
fn page_address(page: baryon_os_ahci::reader::Page) -> u64 {
    use baryon_os_ahci::reader::Page;
    match page {
        Page::List => CLB,
        Page::Fis => FIS,
        Page::Table => TABLE,
        Page::Data => DATA,
    }
}
impl baryon_os_ahci::reader::Access for Adapter {
    fn mapped_bytes(&self) -> u64 {
        0x1000
    }
    fn aperture(&self) -> Range {
        Range {
            start: CLB,
            bytes: 0x4000,
        }
    }
    fn physical(&self, page: baryon_os_ahci::reader::Page) -> u64 {
        page_address(page)
    }
    fn command(&mut self) -> Option<u16> {
        Some(self.q.borrow_mut().config(4, None) as u16)
    }
    fn set_command(&mut self, value: u16) -> bool {
        self.mutations.set(self.mutations.get() + 1);
        let mut q = self.q.borrow_mut();
        q.ask("outl 0xcf8 0x8000fa04");
        q.ask(&format!("outw 0xcfc {value:#x}"));
        true
    }
    fn read32(&mut self, offset: u32) -> Option<u32> {
        if offset & 3 != 0 || offset >= 0x1000 {
            return None;
        }
        Some(self.q.borrow_mut().reg(u64::from(offset)))
    }
    fn write32(&mut self, offset: u32, value: u32) -> bool {
        if offset & 3 != 0 || offset >= 0x1000 {
            return false;
        }
        self.mutations.set(self.mutations.get() + 1);
        self.q.borrow_mut().set(u64::from(offset), value);
        true
    }
    fn zero(&mut self, page: baryon_os_ahci::reader::Page) -> bool {
        self.mutations.set(self.mutations.get() + 1);
        let address = page_address(page);
        let bit = 1 << ((address - CLB) / 4096);
        let mut q = self.q.borrow_mut();
        if self.zeroed & bit == 0 {
            assert_eq!(q.config(4, None) & 4, 0, "initial page zero before BME");
            self.zeroed |= bit;
        }
        q.ask(&format!("memset {address:#x} 0x1000 0"));
        true
    }
    fn load(&mut self, page: baryon_os_ahci::reader::Page, offset: usize, out: &mut [u8]) -> bool {
        if offset.checked_add(out.len()).is_none_or(|end| end > 4096) {
            return false;
        }
        out.copy_from_slice(
            &self
                .q
                .borrow_mut()
                .load(page_address(page) + offset as u64, out.len()),
        );
        true
    }
    fn store(&mut self, page: baryon_os_ahci::reader::Page, offset: usize, bytes: &[u8]) -> bool {
        if offset.checked_add(bytes.len()).is_none_or(|end| end > 4096) {
            return false;
        }
        if !bytes.is_empty() {
            self.mutations.set(self.mutations.get() + 1);
            self.q
                .borrow_mut()
                .store(page_address(page) + offset as u64, bytes);
        }
        true
    }
    fn publish(&mut self) {
        self.mutations.set(self.mutations.get() + 1);
        // Every qtest write is acknowledged before the next synchronous command.
        std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
    }
    fn now_ms(&mut self) -> u64 {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START
            .get_or_init(std::time::Instant::now)
            .elapsed()
            .as_millis() as u64
    }
}
#[test]
#[ignore = "requires QEMU; executes the read engine in a disposable virtual HBA"]
fn owned_reader_reads_and_quiesces() {
    use baryon_os_ahci::reader::{InitError, Reader};
    let (q, descriptor, expected, path, dir) = configured_machine();
    let q = std::rc::Rc::new(std::cell::RefCell::new(q));
    let power = PowerOff(q.clone());
    let adapter = Adapter {
        q: q.clone(),
        zeroed: 0,
        write_authorized: std::rc::Rc::new(std::cell::Cell::new(false)),
        mutations: std::rc::Rc::new(std::cell::Cell::new(0)),
    };
    let mut reader = match Reader::attach(adapter, descriptor, 0) {
        Ok(reader) => reader,
        Err(InitError::Refused(error, _)) => panic!("attach refused: {error:?}"),
        Err(InitError::Retained(error, _)) => panic!("attach retained: {error:?}"),
    };
    let geometry = reader.identify().unwrap();
    assert_eq!(
        (geometry.sectors(), geometry.sector_bytes()),
        ((DISK / 512) as u64, 512)
    );
    for (lba, count) in [(0, 1), ((DISK / 512 - 1) as u64, 1), (3, 8)] {
        let mut out = vec![0xa5; usize::from(count) * 512];
        reader.read(lba, count, &mut out).unwrap();
        assert_eq!(
            &out,
            &expected[lba as usize * 512..lba as usize * 512 + out.len()]
        );
    }
    let before = q.borrow_mut().load(CLB, 0x4000);
    let mut out = [0x5a; 512];
    assert!(reader.read((DISK / 512) as u64, 1, &mut out).is_err());
    assert_eq!(out, [0x5a; 512]);
    assert_eq!(
        q.borrow_mut().load(CLB, 0x4000),
        before,
        "refused request cannot mutate pool"
    );
    let adapter = match reader.finish() {
        Ok(adapter) => adapter,
        Err((error, _)) => panic!("finish: {error:?}"),
    };
    assert_eq!(q.borrow_mut().config(4, None) & 4, 0);
    assert_eq!(q.borrow_mut().reg(0x118) & 0xc011, 0);
    assert_eq!(q.borrow_mut().reg(0x138), 0);
    assert_eq!(q.borrow_mut().reg(0x134), 0);
    drop(adapter);
    drop(power);
    assert_eq!(fs::read(path).unwrap(), expected, "whole disk unchanged");
    println!(
        "reader IDENTIFY/first/last/eight-sector/refusal/quiescence verified; {}",
        dir.display()
    );
}

fn configured_machine() -> (
    Qtest,
    driver_core::PciDeviceDescriptor,
    Vec<u8>,
    PathBuf,
    PathBuf,
) {
    use driver_core::PciAddress;
    let (mut q, expected, path, dir) = machine();
    assert_eq!(q.config(0, None), 0x2922_8086);
    assert_eq!(q.config(8, None) >> 8, 0x010601);
    q.config(4, Some(0));
    q.config(0x24, Some(u32::MAX));
    assert_eq!(q.config(0x24, None) & !0xf, 0xffff_f000);
    q.config(0x24, Some(BAR as u32));
    q.config(4, Some(0x402));
    let mut pci = [0; 256];
    for offset in (0..256).step_by(4) {
        pci[offset..offset + 4].copy_from_slice(&q.config(offset as u32, None).to_le_bytes());
    }
    let descriptor = baryon_os_ahci::validate_abar(
        PciAddress {
            segment: 0,
            bus: 0,
            device: 31,
            function: 2,
        },
        &pci,
        BAR..BAR + 0x1000,
    )
    .unwrap();
    q.set(4, 1 << 31);
    let sample: Vec<_> = [
        0u64, 4, 0xc, 0x10, 0x24, 0x28, 0x118, 0x120, 0x124, 0x128, 0x134, 0x138,
    ]
    .into_iter()
    .map(|offset| (offset, q.reg(offset)))
    .collect();
    println!(
        "cold AHCI preflight: {sample:x?}; command={:x}",
        q.config(4, None) & 0xffff
    );
    assert_eq!(q.reg(0x124), u32::MAX, "cold signature not yet received");
    assert_eq!(q.reg(0x120), 0x7f, "cold taskfile reset state");
    (q, descriptor, expected, path, dir)
}
#[test]
#[ignore = "requires QEMU; verifies whole-controller BME refusal before pool mutation"]
fn other_live_port_refuses_before_mutation() {
    use baryon_os_ahci::reader::{InitError, Reader};
    let (mut q, descriptor, expected, path, dir) = configured_machine();
    assert_ne!(q.reg(0xc) & 2, 0, "second port implemented");
    q.ask(&format!("memset {CLB:#x} 0x4000 0xa5"));
    let before = q.load(CLB, 0x4000);
    q.set(0x198, 1);
    assert_ne!(q.reg(0x198) & 1, 0, "another command engine active");
    let q = std::rc::Rc::new(std::cell::RefCell::new(q));
    let power = PowerOff(q.clone());
    let adapter = Adapter {
        q: q.clone(),
        zeroed: 0,
        write_authorized: std::rc::Rc::new(std::cell::Cell::new(false)),
        mutations: std::rc::Rc::new(std::cell::Cell::new(0)),
    };
    let adapter = match Reader::attach(adapter, descriptor, 0) {
        Err(InitError::Refused(_, adapter)) => adapter,
        Err(InitError::Retained(error, _)) => {
            panic!("other-port rejection mutated resources: {error:?}")
        }
        Ok(_) => panic!("active other port accepted"),
    };
    assert_eq!(adapter.zeroed, 0);
    assert_eq!(q.borrow_mut().config(4, None) & 4, 0);
    assert_eq!(q.borrow_mut().load(CLB, 0x4000), before);
    drop(adapter);
    drop(power);
    assert_eq!(fs::read(path).unwrap(), expected);
    println!(
        "other-port active: BME remained off and pool unchanged; {}",
        dir.display()
    );
}

impl baryon_os_ahci::reader::WriteAccess for Adapter {
    fn write_authorized(&self) -> bool {
        self.write_authorized.get()
    }
}

#[test]
#[ignore = "requires QEMU; explicit writes only to a newly created synthetic disk"]
fn owned_writer_flushes_reads_back_and_quiesces() {
    use baryon_os_ahci::reader::{InitError, Reader, WriteError, Writer};
    let (q, descriptor, mut expected, path, dir) = configured_machine();
    let q = std::rc::Rc::new(std::cell::RefCell::new(q));
    // VM power is owned separately, including when a failed engine retains DMA.
    let power = PowerOff(q.clone());
    let grant = std::rc::Rc::new(std::cell::Cell::new(false));
    let mutations = std::rc::Rc::new(std::cell::Cell::new(0));
    let adapter = Adapter {
        q: q.clone(),
        zeroed: 0,
        write_authorized: grant.clone(),
        mutations: mutations.clone(),
    };
    let mut reader = match Reader::attach(adapter, descriptor, 0) {
        Ok(reader) => reader,
        Err(InitError::Refused(error, _)) => panic!("attach refused: {error:?}"),
        Err(InitError::Retained(error, _)) => panic!("attach retained: {error:?}"),
    };
    grant.set(true);
    let before = mutations.get();
    let pool = q.borrow_mut().load(CLB, 0x4000);
    reader = match Writer::from_identified(reader) {
        Err((WriteError::Refused(_), reader)) => reader,
        Err((error, _)) => panic!("unexpected unidentified-writer refusal: {error:?}"),
        Ok(_) => panic!("unidentified disk accepted for writing"),
    };
    assert_eq!(
        mutations.get(),
        before,
        "identification refusal made no DMA/MMIO writes"
    );
    assert_eq!(q.borrow_mut().load(CLB, 0x4000), pool);
    grant.set(false);
    let geometry = reader.identify().unwrap();
    assert_eq!(
        (geometry.sectors(), geometry.sector_bytes()),
        ((DISK / 512) as u64, 512)
    );
    assert!(
        geometry.write_flush_supported(),
        "real IDENTIFY must advertise write/flush support"
    );
    let before = mutations.get();
    let pool = q.borrow_mut().load(CLB, 0x4000);
    let reader = match Writer::from_identified(reader) {
        Err((WriteError::Denied, reader)) => reader,
        Err((error, _)) => panic!("unexpected writer refusal: {error:?}"),
        Ok(_) => panic!("default read-only adapter accepted for writing"),
    };
    assert_eq!(
        mutations.get(),
        before,
        "denied conversion made no DMA/MMIO writes"
    );
    assert_eq!(q.borrow_mut().load(CLB, 0x4000), pool);
    // This grant is for this exact freshly created disposable disk, not its address.
    grant.set(true);
    let mut writer = match Writer::from_identified(reader) {
        Ok(writer) => writer,
        Err((error, _)) => panic!("writer conversion: {error:?}"),
    };
    grant.set(false);
    let before = mutations.get();
    let pool = q.borrow_mut().load(CLB, 0x4000);
    assert_eq!(writer.write(0, 1, &[0x6d; 512]), Err(WriteError::Denied));
    assert_eq!(writer.flush(), Err(WriteError::Denied));
    assert_eq!(
        mutations.get(),
        before,
        "revoked grant made no DMA/MMIO writes"
    );
    assert_eq!(q.borrow_mut().load(CLB, 0x4000), pool);
    let mut readback = [0xa5; 512];
    writer.read(0, 1, &mut readback).unwrap();
    assert_eq!(
        &readback,
        &expected[..512],
        "revocation does not grant writes or disable reads"
    );
    grant.set(true);
    for (lba, count, bytes) in [
        ((DISK / 512) as u64, 1, 512),
        (0, 0, 0),
        (0, 9, 4608),
        (0, 1, 511),
        (0, 8, 4097),
    ] {
        let before = mutations.get();
        let pool = q.borrow_mut().load(CLB, 0x4000);
        assert!(matches!(
            writer.write(lba, count, &vec![0x6d; bytes]),
            Err(WriteError::Refused(_))
        ));
        assert_eq!(
            mutations.get(),
            before,
            "invalid write made no DMA/MMIO writes"
        );
        assert_eq!(q.borrow_mut().load(CLB, 0x4000), pool);
    }
    for (lba, count) in [(3u64, 8u16), ((DISK / 512 - 1) as u64, 1)] {
        let bytes: Vec<_> = (0..usize::from(count) * 512)
            .map(|i| (i.wrapping_mul(29) ^ (i >> 8) ^ 0x5b) as u8)
            .collect();
        let before = mutations.get();
        writer.write(lba, count, &bytes).unwrap();
        assert!(
            mutations.get() > before,
            "write exercised real adapter callbacks"
        );
        writer.flush().unwrap();
        let mut readback = vec![0xa5; bytes.len()];
        writer.read(lba, count, &mut readback).unwrap();
        assert_eq!(readback, bytes, "WRITE -> FLUSH -> READBACK");
        let start = lba as usize * 512;
        expected[start..start + bytes.len()].copy_from_slice(&bytes);
    }
    let adapter = match writer.finish() {
        Ok(adapter) => adapter,
        Err((error, _)) => panic!("writer finish: {error:?}"),
    };
    assert_eq!(q.borrow_mut().config(4, None) & 4, 0, "BME off");
    assert_eq!(q.borrow_mut().reg(0x118) & 0xc011, 0, "engine stopped");
    assert_eq!(q.borrow_mut().reg(0x138), 0, "no issued commands");
    assert_eq!(q.borrow_mut().reg(0x134), 0, "no active NCQ commands");
    grant.set(false);
    let mut reader = match Reader::attach(adapter, descriptor, 0) {
        Ok(reader) => reader,
        Err(InitError::Refused(error, _)) => panic!("reattach refused: {error:?}"),
        Err(InitError::Retained(error, _)) => panic!("reattach retained: {error:?}"),
    };
    assert_eq!(reader.identify().unwrap(), geometry);
    let mut readback = [0xa5; 4096];
    reader.read(3, 8, &mut readback).unwrap();
    assert_eq!(&readback, &expected[3 * 512..3 * 512 + 4096]);
    let adapter = match reader.finish() {
        Ok(adapter) => adapter,
        Err((error, _)) => panic!("reattached reader finish: {error:?}"),
    };
    assert_eq!(q.borrow_mut().config(4, None) & 4, 0);
    assert_eq!(q.borrow_mut().reg(0x118) & 0xc011, 0);
    assert_eq!(q.borrow_mut().reg(0x138), 0);
    assert_eq!(q.borrow_mut().reg(0x134), 0);
    drop(adapter);
    drop(power);
    assert_eq!(
        fs::read(path).unwrap(),
        expected,
        "only the requested disk ranges changed"
    );
    println!(
        "writer denied/invalid requests, max/last writes, flush/readback, quiescence and whole-disk oracle verified; {}",
        dir.display()
    );
}
