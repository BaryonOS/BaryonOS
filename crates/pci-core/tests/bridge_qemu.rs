//! The search on the bridges of QEMU, with the bus numbers that its firmware assigned. The
//! test uses configuration space through the qtest protocol; no guest system is started
//! and the disks have no image behind them.
//!
//! `cargo +1.100.0 test --locked -p pci-core --test bridge_qemu -- --ignored`; the program
//! is `qemu-system-x86_64` or the value of `PCI_TEST_QEMU`.
use pci_core::acs::{AcsError, ExtendedConfig};
use pci_core::bridge::{find, resolve, PathError, PciPath};
use pci_core::route::{Route, RouteError};
use pci_core::{ConfigError, PciAddress, PciConfigAccess};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

const DISK: [u8; 3] = [0x01, 0x08, 0x02];

struct Machine {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}
impl Machine {
    fn new(devices: &[&str]) -> Self {
        let program = std::env::var("PCI_TEST_QEMU").unwrap_or("qemu-system-x86_64".into());
        let mut child = Command::new(program)
            .args(["-nodefaults", "-display", "none", "-machine", "q35"])
            .args(["-accel", "tcg", "-m", "64"])
            .args(["-qtest", "stdio", "-qtest-log", "none"])
            .args(["-chardev", "file,id=firmware,path=/dev/stderr"])
            .args(["-device", "isa-debugcon,iobase=0x402,chardev=firmware"])
            .args(devices.iter().flat_map(|device| ["-device", device]))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("QEMU does not start");
        // The firmware shares the configuration ports, so wait until it has given up.
        let log = BufReader::new(child.stderr.take().unwrap());
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let machine = Self {
            child,
            input,
            output,
        };
        let mut seen = vec![];
        for line in log.lines().map_while(Result::ok) {
            if line.contains("No bootable device") {
                return machine;
            }
            seen.push(line);
        }
        panic!("the firmware did not finish: {seen:#?}");
    }
    fn ask(&mut self, line: &str) -> String {
        writeln!(self.input, "{line}").unwrap();
        let mut answer = String::new();
        self.output.read_line(&mut answer).unwrap();
        answer
            .trim_end()
            .strip_prefix("OK")
            .unwrap_or_else(|| panic!("{line}: {answer}"))
            .trim_start()
            .to_string()
    }
}
impl Machine {
    fn select(&mut self, address: PciAddress, offset: u8) {
        let step = u32::from(address.device << 3 | address.function);
        let select = 1 << 31 | u32::from(address.bus) << 16 | step << 8 | u32::from(offset);
        self.ask(&format!("outl 0xcf8 {select:#x}"));
    }
    fn memory(&mut self, address: u64) -> u32 {
        let answer = self.ask(&format!("readl {address:#x}"));
        u64::from_str_radix(answer.trim_start_matches("0x"), 16).unwrap() as u32
    }
    /// Gives the bridge at `step` on bus 0 other bus numbers, as faulty firmware could.
    fn set_buses(&mut self, step: u32, secondary: u32, subordinate: u32) {
        self.ask(&format!("outl 0xcf8 {:#x}", 1 << 31 | step << 8 | 0x18));
        let buses = subordinate << 16 | secondary << 8;
        self.ask(&format!("outl 0xcfc {buses:#x}"));
    }
    fn disks(&mut self, last_bus: u8) -> (Vec<Vec<u8>>, u32) {
        let mut found = vec![];
        let refused = find(self, last_bus, DISK, |path, _| {
            found.push(path.steps().to_vec())
        });
        (found, refused.unwrap())
    }
}
impl Drop for Machine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl PciConfigAccess for Machine {
    fn read_u32(&mut self, address: PciAddress, offset: u8) -> Result<u32, ConfigError> {
        self.select(address, offset);
        let answer = self.ask("inl 0xcfc");
        let value = u64::from_str_radix(answer.trim_start_matches("0x"), 16).unwrap();
        Ok(value as u32)
    }
    fn write_u32(
        &mut self,
        address: PciAddress,
        offset: u8,
        value: u32,
    ) -> Result<(), ConfigError> {
        self.select(address, offset);
        self.ask(&format!("outl 0xcfc {value:#x}"));
        Ok(())
    }
    fn write_u16(
        &mut self,
        address: PciAddress,
        offset: u8,
        value: u16,
    ) -> Result<(), ConfigError> {
        self.select(address, offset & !3);
        self.ask(&format!(
            "outw {:#x} {value:#x}",
            0xcfc + u16::from(offset & 2)
        ));
        Ok(())
    }
}
impl Machine {
    /// Q35 PCIEXBAR at 0x60. Requires the 256 MiB window that the firmware enabled.
    fn ecam(&mut self) -> u64 {
        let host = PciAddress {
            segment: 0,
            bus: 0,
            device: 0,
            function: 0,
        };
        let low = self.read_u32(host, 0x60).unwrap();
        let high = self.read_u32(host, 0x64).unwrap();
        assert_eq!(low & 0x0fff_ffff, 1);
        u64::from(high) << 32 | u64::from(low & 0xf000_0000)
    }
    fn extended(&mut self, address: PciAddress, offset: u16) -> u64 {
        let step = u64::from(address.device << 3 | address.function);
        self.ecam() + (u64::from(address.bus) << 20 | step << 12 | u64::from(offset))
    }
}
impl ExtendedConfig for Machine {
    fn read_extended(&mut self, address: PciAddress, offset: u16) -> Result<u32, ConfigError> {
        let at = self.extended(address, offset);
        Ok(self.memory(at))
    }
    fn write_extended(
        &mut self,
        address: PciAddress,
        offset: u16,
        value: u16,
    ) -> Result<(), ConfigError> {
        let at = self.extended(address, offset);
        self.ask(&format!("writew {at:#x} {value:#x}"));
        Ok(())
    }
}

/// QEMU keeps the bits but does not act on them, so this shows the setting and no refusal of
/// a false number.
#[test]
#[ignore = "needs qemu-system-x86_64"]
fn a_root_port_takes_and_keeps_the_check_of_numbers() {
    let mut machine = Machine::new(&[
        "pcie-root-port,id=above,addr=3,chassis=3",
        "nvme,serial=A,bus=above",
        "nvme,serial=B,addr=5",
    ]);
    let mut route = |steps: &[u8]| {
        let path = PciPath::new(steps).unwrap();
        Route::new(&mut machine, 255, &path, DISK).unwrap()
    };
    let (behind, beside) = (route(&[0x18, 0]), route(&[0x28]));
    assert_eq!(behind.source_checked(&mut machine), Err(AcsError::Refused));
    assert_eq!(behind.check_source(&mut machine), Ok(0));
    assert_eq!(behind.source_checked(&mut machine), Ok(0));
    assert_eq!(beside.check_source(&mut machine), Err(AcsError::Ports));
}

#[test]
#[ignore = "needs qemu-system-x86_64"]
fn finds_disks_behind_the_bridges_of_an_emulated_computer() {
    let mut machine = Machine::new(&[
        "nvme,serial=A,addr=5",
        "pcie-root-port,id=empty,addr=2,chassis=1",
        "pcie-root-port,id=single,addr=3.0,multifunction=on,chassis=2",
        "nvme,serial=B,bus=single",
        "pcie-root-port,id=above,addr=3.1,chassis=3",
        "x3130-upstream,id=switch,bus=above",
        "xio3130-downstream,id=left,bus=switch,addr=1,chassis=4",
        "xio3130-downstream,id=right,bus=switch,addr=2,chassis=5",
        "nvme,serial=C,bus=right",
        "pcie-pci-bridge,id=old,bus=left",
        "nvme,serial=D,bus=old,addr=7",
    ]);
    let mut found = vec![];
    let refused = find(&mut machine, 255, DISK, |path, address| {
        found.push((path, address))
    });
    assert_eq!(refused, Ok(0));
    let paths: Vec<_> = found.iter().map(|(path, _)| path.steps()).collect();
    let expected: [&[u8]; 4] = [
        &[0x18, 0],
        &[0x19, 0, 0x08, 0, 0x38],
        &[0x19, 0, 0x10, 0],
        &[0x28],
    ];
    assert_eq!(paths, expected);
    for (path, address) in found {
        assert_eq!(resolve(&mut machine, 255, &path, DISK), Ok(address));
        assert_eq!(address.bus == 0, path.steps().len() == 1);
    }
    let empty = PciPath::new(&[0x10, 0]).unwrap();
    assert_eq!(
        resolve(&mut machine, 255, &empty, DISK),
        Err(PathError::Absent)
    );
}

#[test]
#[ignore = "needs qemu-system-x86_64"]
fn refuses_a_bus_that_a_bridge_with_reversed_numbers_also_answers_for() {
    let mut machine = Machine::new(&[
        "pcie-root-port,id=first,addr=2,chassis=1",
        "nvme,serial=A,bus=first",
        "pcie-root-port,id=second,addr=3,chassis=2",
        "nvme,serial=B,bus=second",
    ]);
    assert_eq!(machine.disks(255), (vec![vec![0x10, 0], vec![0x18, 0]], 0));
    machine.set_buses(0x10, 5, 6);
    machine.set_buses(0x18, 5, 1);
    assert_eq!(machine.disks(255), (vec![], 2));
    let first = PciPath::new(&[0x10, 0]).unwrap();
    let error = Err(PathError::SharedBus);
    assert_eq!(resolve(&mut machine, 255, &first, DISK), error);
}

#[test]
#[ignore = "needs qemu-system-x86_64"]
fn refuses_a_bridge_that_names_the_buses_of_another_root() {
    let mut machine = Machine::new(&[
        "pcie-root-port,id=first,addr=2,chassis=1",
        "nvme,serial=A,bus=first",
        "pxb-pcie,id=other,bus_nr=64,addr=4",
        "pcie-root-port,id=second,bus=other,addr=0,chassis=2",
        "nvme,serial=B,bus=second",
    ]);
    assert_eq!(machine.disks(63), (vec![vec![0x10, 0]], 0));
    machine.set_buses(0x10, 64, 70);
    // Without the right limit, the disk of the other root seems to be behind this port.
    assert_eq!(machine.disks(255), (vec![vec![0x10, 0, 0]], 0));
    assert_eq!(machine.disks(63), (vec![], 1));
    let wrong = PciPath::new(&[0x10, 0, 0]).unwrap();
    let error = Err(PathError::BusNumbers);
    assert_eq!(resolve(&mut machine, 63, &wrong, DISK), error);
}

#[test]
#[ignore = "needs qemu-system-x86_64"]
fn opens_and_closes_the_way_to_the_registers() {
    let mut machine = Machine::new(&[
        "pcie-root-port,id=above,addr=3,chassis=3",
        "x3130-upstream,id=switch,bus=above",
        "xio3130-downstream,id=below,bus=switch,addr=1,chassis=4",
        "nvme,serial=A,bus=below",
        "nvme,serial=B,addr=5",
    ]);
    for steps in [&[0x18, 0, 0x08, 0][..], &[0x28]] {
        let path = PciPath::new(steps).unwrap();
        let route = Route::new(&mut machine, 255, &path, DISK).unwrap();
        let command =
            |machine: &mut Machine| machine.read_u32(route.function(), 4).unwrap() as u16 & 0x407;
        let registers = route.open(&mut machine, |_| true).unwrap();
        assert!(registers.size >= 8192, "{registers:?}");
        assert_eq!(command(&mut machine), 0x402);
        // The version register of the controller: 1.0 or later.
        let version = machine.memory(registers.base + 8);
        assert!((0x1_0000..0x3_0000).contains(&version), "{version:#x}");
        route.set_bus_mastering(&mut machine, true).unwrap();
        assert_eq!(command(&mut machine), 0x406);
        route.set_bus_mastering(&mut machine, false).unwrap();
        assert_eq!(command(&mut machine), 0x402);
        route.close(&mut machine).unwrap();
        assert_eq!(command(&mut machine), 0x400);
        assert_ne!(machine.memory(registers.base + 8), version);
        // It opens again at the same place.
        assert_eq!(route.open(&mut machine, |_| true), Ok(registers));
        assert_eq!(machine.memory(registers.base + 8), version);
    }
    // A window that the firmware put elsewhere.
    let path = PciPath::new(&[0x18, 0, 0x08, 0]).unwrap();
    let route = Route::new(&mut machine, 255, &path, DISK).unwrap();
    let port = resolve(&mut machine, 255, &PciPath::new(&[0x18]).unwrap(), DISK);
    assert_eq!(port, Err(PathError::WrongClass));
    let port = PciAddress {
        segment: 0,
        bus: 0,
        device: 3,
        function: 0,
    };
    machine.write_u32(port, 0x20, 0x0000_fff0).unwrap();
    machine.write_u32(port, 0x24, 0x0000_fff0).unwrap();
    assert_eq!(route.open(&mut machine, |_| true), Err(RouteError::Window));
}

#[test]
#[ignore = "needs qemu-system-x86_64"]
fn ecam_starts_at_the_second_root_and_reaches_its_disk() {
    let mut machine = Machine::new(&[
        "nvme,serial=A,addr=5",
        "pxb-pcie,id=other,bus_nr=64,addr=4",
        "pcie-root-port,id=second,bus=other,addr=0,chassis=2",
        "nvme,serial=B,bus=second",
    ]);
    let slot = |bus| PciAddress {
        segment: 0,
        bus,
        device: 0,
        function: 0,
    };
    let base = machine.ecam();
    let mut found = vec![];
    let count = pci_core::inventory_ecam(
        0,
        64,
        65,
        2 << 20,
        |offset| {
            assert!(offset < 2 << 20);
            Ok(machine.memory(base + (64 << 20) + offset))
        },
        |entry| found.push(entry),
    );
    assert_eq!(count, Ok(2));
    for (entry, bus) in found.iter().zip([64, 65]) {
        assert_eq!(entry.address, slot(bus));
        let id = machine.read_u32(slot(bus), 0).unwrap();
        assert_eq!(id, u32::from(entry.vendor) | u32::from(entry.device) << 16);
    }
    assert_eq!(found[0].header_type, 1);
    let disk = found[1];
    assert_eq!([disk.class, disk.subclass, disk.prog_if], DISK);
}
