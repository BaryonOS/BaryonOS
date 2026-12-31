//! The driver against the NVMe controller of QEMU, without a guest: the test reaches
//! ports, memory and registers through QEMU's qtest protocol. Only new, sparse disk
//! images in the target directory are used.
//!
//! `cargo +1.101.0 test --locked -p nvme-driver --test qemu -- --ignored`; the program
//! is `qemu-system-x86_64` or the value of `NVME_TEST_QEMU`.
#![cfg(not(feature = "look-only"))]
use nvme_driver::{
    Access, Completion, Device, Error, Operation, Page, WriteCache, DMA_PAGES, PAGE_BYTES,
};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::rc::Rc;
use std::time::Instant;
use std::{fs, path::PathBuf};

const DISK_BYTES: u64 = 64 << 20;
const REGISTERS: u32 = 0xe000_0000;
/// Where the pages lie in the memory of the machine, not next to each other.
const PAGES: u64 = 0x10_0000;

struct Qtest {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}
impl Qtest {
    fn ask(&mut self, line: &str) -> String {
        writeln!(self.input, "{line}").unwrap();
        let mut answer = String::new();
        self.output.read_line(&mut answer).unwrap();
        let answer = answer.trim_end();
        let value = answer
            .strip_prefix("OK")
            .unwrap_or_else(|| panic!("{line}: {answer}"));
        value.trim_start().to_string()
    }
    fn number(&mut self, line: &str) -> u32 {
        let answer = self.ask(line);
        let digits = answer.trim_start_matches("0x");
        if digits.is_empty() {
            return 0;
        }
        u64::from_str_radix(digits, 16).unwrap() as u32
    }
    fn config(&mut self, bus: u32, device: u32, offset: u32) -> u32 {
        self.ask(&format!(
            "outl 0xcf8 {:#x}",
            1 << 31 | bus << 16 | device << 11 | offset
        ));
        self.number("inl 0xcfc")
    }
    fn set_config(&mut self, bus: u32, device: u32, offset: u32, value: u32) {
        self.ask(&format!(
            "outl 0xcf8 {:#x}",
            1 << 31 | bus << 16 | device << 11 | offset
        ));
        self.ask(&format!("outl 0xcfc {value:#x}"));
    }
}
impl Drop for Qtest {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A new machine, whose processor never runs, with one disk behind a root port, and what a kernel does before the
/// driver starts: bus numbers, one BAR, memory decoding and bus mastering.
#[derive(Clone)]
struct Machine {
    qtest: Rc<RefCell<Qtest>>,
    register_bytes: u64,
}
impl Machine {
    fn new(image: &str, sector: u32, cache: bool, inject: &str) -> Self {
        let program = std::env::var("NVME_TEST_QEMU").unwrap_or("qemu-system-x86_64".into());
        let switch = if cache { "on" } else { "off" };
        let mut child = Command::new(program)
            .args([
                "-nodefaults",
                "-display",
                "none",
                "-machine",
                "q35",
                "-accel",
                "tcg",
                "-S",
            ])
            .args(["-m", "64", "-qtest", "stdio", "-qtest-log", "none"])
            .args(["-device", "pcie-root-port,id=root0,addr=3,chassis=1"])
            .arg("-blockdev")
            .arg(format!(
                "{{\"driver\":\"raw\",\"node-name\":\"disk\",\"file\":{{\"driver\":\"blkdebug\",\
                 {inject}\"image\":{{\"driver\":\"file\",\"filename\":\"{image}\"}}}}}}"
            ))
            .arg("-device")
            .arg(format!(
                "nvme,bus=root0,addr=0,serial=TEST,drive=disk,write-cache={switch},\
                 logical_block_size={sector},physical_block_size={sector}"
            ))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("QEMU does not start");
        let mut qtest = Qtest {
            input: child.stdin.take().unwrap(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
        };
        qtest.set_config(0, 3, 0x18, 0x0001_0100);
        qtest.set_config(0, 3, 0x20, REGISTERS | REGISTERS >> 16);
        qtest.set_config(0, 3, 0x04, 6);
        assert_eq!(
            qtest.config(1, 0, 0x08) >> 8,
            0x01_0802,
            "class of an NVMe disk"
        );
        qtest.set_config(1, 0, 0x10, u32::MAX);
        let register_bytes = u64::from(!(qtest.config(1, 0, 0x10) & !0xf)) + 1;
        qtest.set_config(1, 0, 0x10, REGISTERS);
        qtest.set_config(1, 0, 0x14, 0);
        qtest.set_config(1, 0, 0x04, 0x406);
        Self {
            qtest: Rc::new(RefCell::new(qtest)),
            register_bytes,
        }
    }
}
impl Access for Machine {
    fn register_bytes(&self) -> u64 {
        self.register_bytes
    }
    fn read32(&self, offset: u64) -> u32 {
        let line = format!("readl {:#x}", u64::from(REGISTERS) + offset);
        self.qtest.borrow_mut().number(&line)
    }
    fn write32(&mut self, offset: u64, value: u32) {
        let line = format!("writel {:#x} {value:#x}", u64::from(REGISTERS) + offset);
        self.qtest.borrow_mut().ask(&line);
    }
    fn physical(&self, page: Page) -> u64 {
        PAGES + page as u64 * 0x2000
    }
    fn load32(&self, page: Page, offset: usize) -> u32 {
        let line = format!("readl {:#x}", self.physical(page) + offset as u64);
        self.qtest.borrow_mut().number(&line)
    }
    fn load(&self, page: Page, offset: usize, bytes: &mut [u8]) {
        if bytes.is_empty() {
            return;
        }
        let at = self.physical(page) + offset as u64;
        let answer = self
            .qtest
            .borrow_mut()
            .ask(&format!("read {at:#x} {:#x}", bytes.len()));
        let digits = answer.trim_start_matches("0x").as_bytes().chunks(2);
        assert_eq!(digits.len(), bytes.len());
        for (byte, pair) in bytes.iter_mut().zip(digits) {
            *byte = u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
        }
    }
    fn store(&mut self, page: Page, offset: usize, bytes: &[u8]) {
        let at = self.physical(page) + offset as u64;
        let digits: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        self.qtest
            .borrow_mut()
            .ask(&format!("write {at:#x} {:#x} 0x{digits}", bytes.len()));
    }
    fn clear(&mut self, page: Page) {
        let at = self.physical(page);
        self.qtest
            .borrow_mut()
            .ask(&format!("memset {at:#x} {PAGE_BYTES:#x} 0x0"));
    }
    fn barrier(&self) {}
}

struct Image(PathBuf);
impl Image {
    fn new(name: &str) -> Self {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("nvme-{name}-{}.img", std::process::id()));
        fs::File::create(&path)
            .unwrap()
            .set_len(DISK_BYTES)
            .unwrap();
        Self(path)
    }
    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
    fn bytes(&self, sector: u64, count: usize) -> Vec<u8> {
        let mut file = fs::File::open(&self.0).unwrap();
        file.seek(SeekFrom::Start(sector * 512)).unwrap();
        let mut bytes = vec![0; count];
        file.read_exact(&mut bytes).unwrap();
        bytes
    }
}
impl Drop for Image {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn now(since: Instant) -> u64 {
    since.elapsed().as_millis() as u64
}
fn start(machine: &Machine, clock: Instant) -> Device<Machine> {
    let mut device = Device::start(machine.clone(), now(clock)).unwrap_or_else(|e| panic!("{e:?}"));
    while !device.poll_start(now(clock)).unwrap() {}
    device
}
fn run(
    device: &mut Device<Machine>,
    clock: Instant,
    operation: Operation,
    data: &mut [u8],
) -> Result<Completion, Error> {
    let input = matches!(operation, Operation::Write { .. }).then(|| data.to_vec());
    device.submit(operation, input.as_deref(), now(clock))?;
    loop {
        if let Some(outcome) = device.poll_into(now(clock), data)? {
            return Ok(outcome);
        }
    }
}
fn pattern(seed: u64) -> Vec<u8> {
    (0..PAGE_BYTES as u64)
        .map(|i| (i * 31 + i / 256 + seed * 7) as u8)
        .collect()
}

#[test]
#[ignore = "needs qemu-system-x86_64"]
fn stores_and_returns_sectors() {
    for sector_bytes in [512, 4096] {
        for cache in [true, false] {
            let image = Image::new(&format!("{sector_bytes}-{cache}"));
            let machine = Machine::new(image.path(), sector_bytes, cache, "");
            let clock = Instant::now();
            let mut device = start(&machine, clock);
            let disk = device.disk().unwrap();
            assert_eq!(
                (disk.capacity, disk.sector_bytes),
                (DISK_BYTES / 512, sector_bytes)
            );
            assert_ne!(disk.write_cache, WriteCache::Absent);
            assert_eq!(disk.write_cache == WriteCache::On, cache);
            assert!(!disk.write_protected);
            assert_eq!(&device.identity().unwrap().serial[..5], b"TEST ");
            // The first and last sectors, and more requests than a queue has entries.
            let places: Vec<u64> = (0..20)
                .chain([disk.capacity / 8 - 1])
                .map(|i| i * 8)
                .collect();
            for sector in &places {
                let write = Operation::Write {
                    sector: *sector,
                    count: 8,
                };
                let outcome = run(&mut device, clock, write, &mut pattern(*sector));
                assert_eq!(outcome, Ok(Completion::Success));
            }
            for sector in &places {
                let read = Operation::Read {
                    sector: *sector,
                    offset: 0,
                    length: 4096,
                };
                let mut data = vec![0; PAGE_BYTES];
                assert_eq!(
                    run(&mut device, clock, read, &mut data),
                    Ok(Completion::Success)
                );
                assert!(data == pattern(*sector));
            }
            let part = Operation::Write {
                sector: 9,
                count: 3,
            };
            let outcome = run(&mut device, clock, part, &mut [0xee; 1536]);
            assert_eq!(outcome, Ok(Completion::Success));
            // Over the boundary of two large sectors.
            let across = Operation::Write {
                sector: 21,
                count: 7,
            };
            let outcome = run(&mut device, clock, across, &mut [0xdd; 3584]);
            assert_eq!(outcome, Ok(Completion::Success));
            let read = Operation::Read {
                sector: 20,
                offset: 0,
                length: 4096,
            };
            let mut data = vec![0; PAGE_BYTES];
            let outcome = run(&mut device, clock, read, &mut data);
            assert_eq!(outcome, Ok(Completion::Success));
            assert!(data[..512] == pattern(16)[2048..2560]);
            assert!(data[512..] == [0xdd; 3584]);
            let flushed = run(&mut device, clock, Operation::Flush, &mut []);
            assert_eq!(flushed, Ok(Completion::Success));

            let mut serial = [0xff; 20];
            assert_eq!(
                run(&mut device, clock, Operation::Identity, &mut serial),
                Ok(Completion::Success)
            );
            assert_eq!(&serial, b"TEST\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0");

            // A reset and a second start on the same pages find the data again.
            device.begin_reset(now(clock));
            while !device.poll_reset(now(clock)).unwrap() {}
            let mut device = start(&machine, clock);
            let read = Operation::Read {
                sector: 32,
                offset: 0,
                length: 4096,
            };
            let mut data = vec![0; PAGE_BYTES];
            assert_eq!(
                run(&mut device, clock, read, &mut data),
                Ok(Completion::Success)
            );
            assert!(data == pattern(32));
            device.begin_shutdown(now(clock)).unwrap();
            while !device.poll_shutdown(now(clock)).unwrap() {}
            drop((device, machine));

            assert!(image.bytes(disk.capacity - 8, 4096) == pattern(disk.capacity - 8));
            let mut second = pattern(8);
            second[512..2048].fill(0xee);
            assert!(image.bytes(8, 4096) == second);
            let mut third = [pattern(16), pattern(24)].concat();
            third[5 * 512..12 * 512].fill(0xdd);
            assert!(image.bytes(16, 8192) == third);
        }
    }
}

#[test]
#[ignore = "needs qemu-system-x86_64"]
fn reports_errors_of_the_medium() {
    let error = |kind: &str| {
        format!("\"inject-error\":[{{\"event\":\"none\",\"iotype\":\"{kind}\",\"errno\":5,\"once\":true}}],")
    };
    for kind in ["read", "write", "flush"] {
        let image = Image::new(&format!("error-{kind}"));
        let machine = Machine::new(image.path(), 512, true, &error(kind));
        let clock = Instant::now();
        let mut device = start(&machine, clock);
        let mut outcomes = Vec::new();
        for _ in 0..2 {
            for operation in [
                Operation::Read {
                    sector: 0,
                    offset: 0,
                    length: 512,
                },
                Operation::Write {
                    sector: 0,
                    count: 1,
                },
                Operation::Flush,
            ] {
                outcomes.push(run(&mut device, clock, operation, &mut [1; 512]));
            }
        }
        let (good, bad) = (Ok(Completion::Success), Ok(Completion::Io));
        let closed = Err(Error::Offline);
        let expected = match kind {
            "read" => [bad, good, good, good, good, good],
            "write" => [good, bad, good, good, good, good],
            _ => [good, good, Ok(Completion::Unknown), closed, closed, closed],
        };
        assert_eq!(outcomes, expected, "{kind}");
    }
}

#[test]
#[ignore = "needs qemu-system-x86_64"]
fn a_disk_that_leaves_the_bus_is_offline() {
    let image = Image::new("removed");
    let machine = Machine::new(image.path(), 512, true, "");
    let clock = Instant::now();
    let mut device = start(&machine, clock);
    let write = Operation::Write {
        sector: 0,
        count: 1,
    };
    device.prepare_operation(write, Some(&[1; 512])).unwrap();
    // The bridge forwards nothing more.
    machine.qtest.borrow_mut().set_config(0, 3, 0x04, 0);
    assert_eq!(device.publish_prepared(now(clock)), Err(Error::Offline));
    assert_eq!(device.fault(), Some(Error::Offline));
    drop((device, machine));
    assert_eq!(image.bytes(0, 512), [0; 512]);
    assert_eq!(DMA_PAGES, Page::ALL.len());
}
