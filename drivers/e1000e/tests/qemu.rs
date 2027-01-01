//! Both halves against the 82574L of QEMU, without a kernel: the test does what the kernel does
//! (PCI, bus mastering, memory). The network is a pair of Unix sockets in the build directory, so
//! no packet leaves the computer.
#![cfg(target_os = "linux")]
use e1000e_driver::*;
use std::cell::RefCell;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::ops::Range;
use std::os::unix::net::{UnixDatagram, UnixStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

const BAR: u64 = 0xe000_0000;
const POOL: Pool = Pool {
    rings: 0x10_0000,
    receive: 0x10_1000,
    transmit: 0x10_9000,
};
const POOL_BYTES: usize = 10 * PAGE_BYTES;
const FACTORY: &str = "02:00:00:00:00:99";
const ADDRESS: [u8; 6] = [2, 0, 0, 0, 0, 7];
const PEER: [u8; 6] = [2, 0, 0, 0, 0, 8];

struct Machine {
    _qemu: Qemu,
    qtest: BufReader<UnixStream>,
    monitor: UnixStream,
    wire: UnixDatagram,
    directory: PathBuf,
}
impl Drop for Machine {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}
/// QEMU makes its sockets a moment after its start.
fn connect<T>(mut try_it: impl FnMut() -> std::io::Result<T>) -> T {
    until("socket of QEMU", || try_it().ok())
}
struct Qemu(Child);
impl Drop for Qemu {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl Machine {
    fn start(name: &str) -> Self {
        // A Unix socket address has at most 108 bytes.
        let base = std::env::var_os("NOS_BUILD_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
        let directory = base.join(format!("e1000e-{}-{name}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let wire = UnixDatagram::bind(directory.join("here")).unwrap();
        wire.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        // The network of QEMU needs a processor that runs: cli, hlt, jump back, at the reset vector.
        let mut firmware = vec![0; 65_536];
        firmware[65_520..65_524].copy_from_slice(&[0xfa, 0xf4, 0xeb, 0xfd]);
        fs::write(directory.join("halt"), firmware).unwrap();
        let child = Command::new("qemu-system-x86_64")
            .current_dir(&directory)
            .args(["-no-user-config", "-nodefaults", "-display", "none"])
            .args([
                "-machine", "q35", "-m", "64", "-accel", "tcg", "-bios", "halt",
            ])
            .args(["-qtest", "unix:q,server=on,wait=off", "-qtest-log", "none"])
            .args(["-monitor", "unix:m,server=on,wait=off"])
            .args([
                "-netdev",
                "dgram,id=n,local.type=unix,local.path=card,remote.type=unix,remote.path=here",
            ])
            .args([
                "-device",
                &format!("e1000e,id=card,netdev=n,addr=5,mac={FACTORY},romfile="),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        // From here on a failure also ends QEMU.
        let qemu = Qemu(child);
        let stream = |name| {
            let stream = connect(|| UnixStream::connect(directory.join(name)));
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            stream
        };
        let qtest = BufReader::new(stream("q"));
        let monitor = stream("m");
        connect(|| wire.connect(directory.join("card")));
        let mut machine = Self {
            _qemu: qemu,
            qtest,
            monitor,
            wire,
            directory,
        };
        machine.answer_of_monitor();
        assert_eq!(machine.config(0, None), 0x10d3_8086, "82574L");
        machine.config(0x10, Some(BAR as u32));
        machine.bus_master(false);
        machine
    }
    fn ask(&mut self, line: &str) -> String {
        writeln!(self.qtest.get_mut(), "{line}").unwrap();
        let mut answer = String::new();
        assert_ne!(self.qtest.read_line(&mut answer).unwrap(), 0);
        let answer = answer.trim_end().strip_prefix("OK");
        answer.unwrap_or_else(|| panic!("{line}")).trim().to_owned()
    }
    fn number(&mut self, line: &str) -> u32 {
        u32::from_str_radix(self.ask(line).trim_start_matches("0x"), 16).unwrap()
    }
    fn config(&mut self, at: u32, value: Option<u32>) -> u32 {
        self.ask(&format!("outl 0xcf8 {:#x}", 0x8000_2800 | at));
        match value {
            Some(value) => {
                self.ask(&format!("outl 0xcfc {value:#x}"));
                value
            }
            None => self.number("inl 0xcfc"),
        }
    }
    /// Memory on, I/O ports off, no interrupt line, and bus mastering as asked.
    fn bus_master(&mut self, on: bool) {
        let command = 0x402 | u32::from(on) << 2;
        self.config(4, Some(command));
        assert_eq!(self.config(4, None) & 0x407, command);
    }
    fn answer_of_monitor(&mut self) {
        let mut text = Vec::new();
        while !text.ends_with(b"(qemu) ") {
            let mut byte = [0];
            self.monitor.read_exact(&mut byte).unwrap();
            text.push(byte[0]);
        }
    }
    fn monitor(&mut self, line: &str) {
        writeln!(self.monitor, "{line}").unwrap();
        self.answer_of_monitor();
    }
    fn write(&mut self, at: u64, bytes: &[u8]) {
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        self.ask(&format!("write {at:#x} {:#x} 0x{hex}", bytes.len()));
    }
    fn read(&mut self, at: u64, count: usize) -> Vec<u8> {
        let hex = self.ask(&format!("read {at:#x} {count:#x}"));
        let hex = hex.strip_prefix("0x").unwrap();
        (0..count)
            .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
            .collect()
    }
}

#[derive(Clone)]
struct Bus(Rc<RefCell<Machine>>);
impl Registers for Bus {
    fn read(&self, offset: u32) -> u32 {
        assert!(REGISTER_PAGES.contains(&(offset & !0xfff)));
        self.0
            .borrow_mut()
            .number(&format!("readl {:#x}", BAR + u64::from(offset)))
    }
    fn write(&mut self, offset: u32, value: u32) {
        assert!(REGISTER_PAGES.contains(&(offset & !0xfff)));
        self.0
            .borrow_mut()
            .ask(&format!("writel {:#x} {value:#x}", BAR + u64::from(offset)));
    }
}
type Kernel = Rc<RefCell<Control<Bus>>>;
struct Process(Bus, Kernel);
impl Card for Process {
    fn load(&self, offset: usize) -> u32 {
        (self.0 .0.borrow_mut()).number(&format!("readl {:#x}", POOL.rings + offset as u64))
    }
    fn store(&mut self, offset: usize, value: u32) {
        (self.0 .0.borrow_mut()).ask(&format!(
            "writel {:#x} {value:#x}",
            POOL.rings + offset as u64
        ));
    }
    fn clear(&mut self, bytes: Range<usize>) {
        let at = POOL.transmit + bytes.start as u64;
        self.0 .0.borrow_mut().write(at, &vec![0; bytes.len()]);
    }
    fn barrier(&self) {}
    fn tail(&mut self, ring: Ring, index: u32) -> Result<(), Error> {
        self.1.borrow_mut().tail(ring, index)
    }
}

/// What the kernel does at a start and at each replacement of the driver process.
fn open(bus: &Bus, kernel: &Kernel) -> Rings<Process> {
    let clock = Instant::now();
    let now = || clock.elapsed().as_millis() as u64;
    let mut control = kernel.borrow_mut();
    control.begin_reset(now()).unwrap();
    while !control.quiet(now()).unwrap() {}
    bus.0.borrow_mut().bus_master(false);
    control.reset(now()).unwrap();
    while !control.reset_acknowledged(now()).unwrap() {}
    bus.0.borrow_mut().write(POOL.rings, &vec![0; POOL_BYTES]);
    control.start(ADDRESS, POOL).unwrap();
    bus.0.borrow_mut().bus_master(true);
    drop(control);
    Rings::start(Process(bus.clone(), kernel.clone()), POOL).unwrap()
}
fn machine(name: &str) -> (Bus, Kernel) {
    let bus = Bus(Rc::new(RefCell::new(Machine::start(name))));
    let kernel = Rc::new(RefCell::new(Control::new(bus.clone())));
    (bus, kernel)
}
fn until<T>(what: &str, mut step: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(value) = step() {
            return value;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}
fn link_up(kernel: &Kernel) {
    until("link", || {
        kernel.borrow_mut().link().unwrap().up.then_some(())
    });
}
fn frame(to: [u8; 6], length: usize, mark: u8) -> Vec<u8> {
    let mut frame = [to, PEER].concat();
    frame.extend([0x88, 0xb5]);
    frame.extend((14..length).map(|i| i as u8 ^ mark));
    frame
}
fn receive(bus: &Bus, rings: &mut Rings<Process>) -> Vec<u8> {
    let frame = until("frame", || rings.received().unwrap());
    let range = received_frame(frame.slot, frame.length).unwrap();
    let bytes = (bus.0.borrow_mut()).read(POOL.receive + range.start as u64, range.len());
    rings.release().unwrap();
    bytes
}
fn send(bus: &Bus, rings: &mut Rings<Process>, bytes: &[u8]) -> Vec<u8> {
    bus.0.borrow_mut().write(POOL.transmit, bytes);
    rings.send(bytes.len(), 0, 1).unwrap();
    until("sent", || rings.sent(0).unwrap().then_some(()));
    let mut wire = [0; 2048];
    let length = bus.0.borrow().wire.recv(&mut wire).unwrap();
    wire[..length].to_vec()
}

#[test]
#[ignore = "requires QEMU"]
fn frames_pass_both_ways_around_both_rings() {
    let (bus, kernel) = machine("frames");
    let mut rings = open(&bus, &kernel);
    link_up(&kernel);
    for n in 0..40u8 {
        // The emulated card fills short frames up to 60 bytes, as a real sender does.
        let length = [60, 61, 590, 1514][usize::from(n % 4)];
        let to = if n % 8 == 3 { [0xff; 6] } else { ADDRESS };
        let sent = frame(to, length, n);
        bus.0.borrow().wire.send(&sent).unwrap();
        assert_eq!(receive(&bus, &mut rings), sent, "frame {n}");
        let sent = frame(PEER, [14, 59, 60, 1514][usize::from(n % 4)], n);
        let wire = send(&bus, &mut rings, &sent);
        assert_eq!(wire[..sent.len()], sent, "frame {n}");
        assert_eq!(wire.len(), sent.len().max(60));
        assert!(
            wire[sent.len()..].iter().all(|b| *b == 0),
            "no old bytes on the wire"
        );
    }
    assert_eq!(rings.dropped(), 0);
}

#[test]
#[ignore = "requires QEMU"]
fn only_frames_for_the_given_address_arrive() {
    let (bus, kernel) = machine("filter");
    let mut rings = open(&bus, &kernel);
    link_up(&kernel);
    // The address from the factory, a neighbour, a group and a frame that is too long.
    for (to, length) in [
        ([2, 0, 0, 0, 0, 0x99], 100),
        (PEER, 100),
        ([1, 0, 0x5e, 0, 0, 1], 100),
        (ADDRESS, 1600),
    ] {
        bus.0.borrow().wire.send(&frame(to, length, 1)).unwrap();
    }
    let last = frame(ADDRESS, 100, 2);
    bus.0.borrow().wire.send(&last).unwrap();
    assert_eq!(receive(&bus, &mut rings), last);
    assert_eq!(rings.received(), Ok(None));
    assert_eq!(rings.dropped(), 0);
}

#[test]
#[ignore = "requires QEMU"]
fn a_full_ring_keeps_fifteen_frames_and_then_goes_on() {
    let (bus, kernel) = machine("full");
    let mut rings = open(&bus, &kernel);
    link_up(&kernel);
    for n in 0..15 {
        bus.0.borrow().wire.send(&frame(ADDRESS, 1514, n)).unwrap();
    }
    for round in 0..3 {
        for n in 0..15 {
            assert_eq!(
                receive(&bus, &mut rings),
                frame(ADDRESS, 1514, n),
                "round {round}"
            );
            bus.0.borrow().wire.send(&frame(ADDRESS, 1514, n)).unwrap();
        }
    }
}

#[test]
#[ignore = "requires QEMU"]
fn the_cable_and_a_replaced_driver() {
    let (bus, kernel) = machine("replace");
    let mut rings = open(&bus, &kernel);
    link_up(&kernel);
    bus.0.borrow_mut().monitor("set_link card off");
    assert!(!kernel.borrow_mut().link().unwrap().up);
    bus.0.borrow_mut().monitor("set_link card on");
    link_up(&kernel);
    let secret = frame(ADDRESS, 1514, 7);
    bus.0.borrow().wire.send(&secret).unwrap();
    until("frame", || rings.received().unwrap());

    // The driver process is gone with a frame unread and one under way.
    bus.0.borrow_mut().write(POOL.transmit, &frame(PEER, 60, 1));
    rings.send(60, 0, 1).unwrap();
    drop(rings);
    let mut rings = open(&bus, &kernel);
    let pool = bus.0.borrow_mut().read(POOL.receive, 9 * PAGE_BYTES);
    assert!(
        pool.iter().all(|b| *b == 0),
        "nothing left for the next driver"
    );
    link_up(&kernel);
    let sent = frame(ADDRESS, 64, 9);
    bus.0.borrow().wire.send(&sent).unwrap();
    assert_eq!(receive(&bus, &mut rings), sent);

    // Without bus mastering the card fetches nothing, and the limit ends the wait.
    bus.0.borrow_mut().bus_master(false);
    rings.send(60, 0, 5).unwrap();
    assert_eq!(rings.sent(4), Ok(false));
    assert_eq!(rings.sent(5), Err(Error::Timeout));
}
