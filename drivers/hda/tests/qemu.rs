//! Host-prepared HDA, with CPUs stopped before any firmware executes.
//! No disk, network, host audio, passthrough or product DMA authority.
#![cfg(target_os = "linux")]

use baryon_os_hda::{
    codec::{Kind, Map},
    Access, Budget, Controller, Layout, Parameter, Progress, Verb,
};
use std::cell::{Cell, RefCell};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{fence, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const BAR: u64 = 0xe000_0000;
const CORB: u64 = 0x20_0000;
const RIRB: u64 = 0x21_0000;
const GUARDS: [u64; 4] = [CORB - 64, CORB + 4096, RIRB - 64, RIRB + 4096];

struct Fixture {
    child: Child,
    io: BufReader<UnixStream>,
    started: Instant,
    writes: Cell<usize>,
    trace: fs::File,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // The driver never releases its adapter or pins. Terminate DMA first.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Fixture {
    fn start() -> RefCell<Self> {
        let base = std::env::var_os("NOS_BUILD_DIR").map_or_else(
            || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build/e299"),
            PathBuf::from,
        );
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = base
            .join("run")
            .join(format!("hda-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let qemu =
            std::env::var_os("QEMU_SYSTEM_X86_64").unwrap_or_else(|| "qemu-system-x86_64".into());
        let args = [
            "-machine",
            "pc-q35-8.2,accel=tcg",
            "-m",
            "32M",
            "-S",
            "-nodefaults",
            "-display",
            "none",
            "-monitor",
            "none",
            "-serial",
            "none",
            "-nic",
            "none",
            "-qtest",
            "unix:q,server=on,wait=off",
            "-qtest-log",
            "none",
            "-audiodev",
            "none,id=silent",
            "-device",
            "ich9-intel-hda,id=hda,addr=05.0,msi=off",
            "-device",
            "hda-duplex,bus=hda.0,audiodev=silent,cad=0",
        ];
        fs::write(dir.join("command.txt"), format!("{qemu:?} {args:?}\n")).unwrap();
        let version = Command::new(&qemu).arg("--version").output().unwrap();
        assert!(version.status.success());
        fs::write(dir.join("qemu-version.txt"), &version.stdout).unwrap();
        let child = Command::new(qemu)
            .args(args)
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(fs::File::create(dir.join("stderr.txt")).unwrap())
            .spawn()
            .unwrap();
        // Keep the child guarded even when socket startup fails.
        struct Starting(Option<Child>);
        impl Drop for Starting {
            fn drop(&mut self) {
                if let Some(child) = &mut self.0 {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
        }
        let mut starting = Starting(Some(child));
        let deadline = Instant::now() + Duration::from_secs(5);
        let stream = loop {
            if let Ok(stream) = UnixStream::connect(dir.join("q")) {
                break stream;
            }
            assert!(
                Instant::now() < deadline,
                "qtest startup timeout: {}",
                dir.display()
            );
            assert!(
                starting.0.as_mut().unwrap().try_wait().unwrap().is_none(),
                "QEMU exited"
            );
            std::thread::sleep(Duration::from_millis(1));
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut fixture = Self {
            child: starting.0.take().unwrap(),
            io: BufReader::new(stream),
            started: Instant::now(),
            writes: Cell::new(0),
            trace: fs::File::create(dir.join("qtest-protocol.log")).unwrap(),
        };
        assert_eq!(fixture.config32(0), 0x293e_8086);
        assert_eq!(fixture.config32(8) >> 8, 0x040300);
        assert_eq!(
            fixture.command() & 4,
            0,
            "fresh function has no bus mastering"
        );
        fixture.ask(&format!("outl 0xcf8 {:#x}", 0x8000_2800u32 | 0x10));
        fixture.ask(&format!("outl 0xcfc {BAR:#x}"));
        fixture.set_command(2); // Fixture-owned BAR decode only; BME remains off.
        for at in GUARDS {
            fixture.ask(&format!("memset {at:#x} 64 0xa5"));
        }
        fixture.check_guards();
        RefCell::new(fixture)
    }

    fn ask(&mut self, line: &str) -> String {
        writeln!(self.trace, "> {line}").unwrap();
        writeln!(self.io.get_mut(), "{line}").unwrap();
        let mut answer = String::new();
        assert_ne!(self.io.read_line(&mut answer).unwrap(), 0, "qtest EOF");
        writeln!(self.trace, "< {}", answer.trim_end()).unwrap();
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

    fn config32(&mut self, at: u32) -> u32 {
        self.ask(&format!("outl 0xcf8 {:#x}", 0x8000_2800 | at));
        self.number("inl 0xcfc")
    }

    fn command(&mut self) -> u16 {
        self.ask("outl 0xcf8 0x80002804");
        self.number("inw 0xcfc") as u16
    }

    fn set_command(&mut self, value: u16) {
        self.ask("outl 0xcf8 0x80002804");
        self.ask(&format!("outw 0xcfc {value:#x}"));
    }

    fn check_guards(&mut self) {
        for at in GUARDS {
            assert_eq!(
                self.ask(&format!("read {at:#x} 64")),
                format!("0x{}", "a5".repeat(64))
            );
        }
    }
}

struct Hardware<'a> {
    fixture: &'a RefCell<Fixture>,
}

impl Hardware<'_> {
    fn record_write(&self) {
        let fixture = self.fixture.borrow();
        fixture.writes.set(fixture.writes.get() + 1);
    }
}

impl Access for Hardware<'_> {
    fn owned(&self, generation: u64) -> bool {
        generation == 1
    }
    fn pci_command(&self) -> u16 {
        self.fixture.borrow_mut().command()
    }
    fn pci_write_command(&mut self, value: u16) {
        self.record_write();
        self.fixture.borrow_mut().set_command(value);
    }
    fn read8(&self, offset: u64) -> u8 {
        self.fixture
            .borrow_mut()
            .number(&format!("readb {:#x}", BAR + offset)) as u8
    }
    fn read16(&self, offset: u64) -> u16 {
        self.fixture
            .borrow_mut()
            .number(&format!("readw {:#x}", BAR + offset)) as u16
    }
    fn read32(&self, offset: u64) -> u32 {
        self.fixture
            .borrow_mut()
            .number(&format!("readl {:#x}", BAR + offset))
    }
    fn write8(&mut self, offset: u64, value: u8) {
        self.record_write();
        self.fixture
            .borrow_mut()
            .ask(&format!("writeb {:#x} {value:#x}", BAR + offset));
    }
    fn write16(&mut self, offset: u64, value: u16) {
        self.record_write();
        self.fixture
            .borrow_mut()
            .ask(&format!("writew {:#x} {value:#x}", BAR + offset));
    }
    fn write32(&mut self, offset: u64, value: u32) {
        self.record_write();
        self.fixture
            .borrow_mut()
            .ask(&format!("writel {:#x} {value:#x}", BAR + offset));
    }
    fn dma_read32(&self, address: u64) -> u32 {
        self.fixture
            .borrow_mut()
            .number(&format!("readl {address:#x}"))
    }
    fn dma_write32(&mut self, address: u64, value: u32) {
        self.record_write();
        self.fixture
            .borrow_mut()
            .ask(&format!("writel {address:#x} {value:#x}"));
    }
    fn barrier(&self) {
        fence(Ordering::SeqCst);
    }
    fn now_us(&self) -> u64 {
        self.fixture
            .borrow()
            .started
            .elapsed()
            .as_micros()
            .try_into()
            .unwrap()
    }
}

fn budget() -> Budget {
    Budget::new(5_000_000, 100_000).unwrap()
}

fn completion(controller: &mut Controller<Hardware<'_>>) -> Progress {
    loop {
        match controller.poll().unwrap() {
            Progress::Pending => std::thread::sleep(Duration::from_micros(20)),
            progress => return progress,
        }
    }
}

fn ask(controller: &mut Controller<Hardware<'_>>, node: u8, verb: Verb) -> u32 {
    controller.command(0, node, verb, budget()).unwrap();
    match completion(controller) {
        Progress::Response(value) => value,
        other => panic!("no answer to {verb:?}: {other:?}"),
    }
}

fn parameter(controller: &mut Controller<Hardware<'_>>, node: u8, parameter: Parameter) -> u32 {
    controller
        .command(0, node, Verb::Parameter(parameter), budget())
        .unwrap();
    match completion(controller) {
        Progress::Response(value) => value,
        other => panic!("missing parameter response: {other:?}"),
    }
}

#[test]
#[ignore = "isolated QEMU qtest; run serially under SSD admission and a shared test window"]
fn take_over_codec_map_and_route() {
    // First as the machine starts, then again over what the first one left running.
    let fixture = Fixture::start();
    for generation in [1, 2] {
        let mut controller = Controller::new(
            Hardware { fixture: &fixture },
            Layout::new(0x1000, CORB, RIRB).unwrap(),
            1,
        );
        controller.start(budget()).unwrap();
        assert_eq!(completion(&mut controller), Progress::Ready { codecs: 1 });
        let vendor = parameter(&mut controller, 0, Parameter::VendorId);
        let revision = parameter(&mut controller, 0, Parameter::RevisionId);
        let nodes = parameter(&mut controller, 0, Parameter::SubNodeCount);
        assert_ne!(vendor, 0);
        assert_ne!(vendor, u32::MAX);
        assert_ne!(revision, u32::MAX);
        let first = ((nodes >> 16) & 0x7f) as u8;
        let count = (nodes & 0xff) as u8;
        assert!(first > 0 && count > 0 && u16::from(first) + u16::from(count) <= 128);
        assert_eq!(
            parameter(&mut controller, first, Parameter::FunctionGroupType) & 0xff,
            1
        );
        // More than 256 operations exercise wrapping even with the largest rings.
        for _ in 0..260 {
            assert_eq!(parameter(&mut controller, 0, Parameter::VendorId), vendor);
        }
        println!("HDA codec0 vendor={vendor:08x} revision={revision:08x} nodes={nodes:08x}; wrapped GET_PARAMETER");
        let mut map = Map::new();
        while let Some((node, verb)) = map.question() {
            map.answer(ask(&mut controller, node, verb));
        }
        assert_eq!(map.route(Kind::Speaker), None);
        assert_eq!(map.route(Kind::Headphones), None);
        let route = map
            .route(Kind::Line)
            .expect("the emulated codec has one line output");
        for command in map
            .silence(&route)
            .chain(map.connect(&route))
            .chain(map.switch(&route, Some(1)))
            .chain(map.switch(&route, None))
        {
            let answer = ask(&mut controller, command.node, command.verb);
            if let Some((mask, value)) = command.expect {
                assert_eq!(answer & mask, value, "{command:?}");
            }
        }
        println!("HDA route {route:?}");
        fixture.borrow_mut().check_guards();
        if generation == 1 {
            // As firmware could: both rings and a stream still on, and another ring place.
            let mut fixture = fixture.borrow_mut();
            fixture.ask(&format!("writeb {:#x} 2", BAR + 0xa0));
            continue;
        }
        controller.stop(budget()).unwrap();
        assert_eq!(completion(&mut controller), Progress::Stopped);
        assert_eq!(fixture.borrow_mut().command() & 4, 0);
        assert_eq!(
            fixture
                .borrow_mut()
                .number(&format!("readb {:#x}", BAR + 0x4c))
                & 2,
            0
        );
        assert_eq!(
            fixture
                .borrow_mut()
                .number(&format!("readb {:#x}", BAR + 0x5c))
                & 2,
            0
        );
        fixture.borrow_mut().check_guards();
        // No release API: the outer fixture still owns RAM until child kill+wait.
    }
}
