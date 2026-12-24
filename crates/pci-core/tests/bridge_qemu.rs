//! The search on the bridges of QEMU, with the bus numbers that its firmware assigned. The
//! test reads configuration space through the qtest protocol; no guest system is started
//! and the disks have no image behind them.
//!
//! `cargo +1.100.0 test --locked -p pci-core --test bridge_qemu -- --ignored`; the program
//! is `qemu-system-x86_64` or the value of `PCI_TEST_QEMU`.
use pci_core::bridge::{find, resolve, PathError, PciPath};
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
        let step = u32::from(address.device << 3 | address.function);
        let select = 1 << 31 | u32::from(address.bus) << 16 | step << 8 | u32::from(offset);
        self.ask(&format!("outl 0xcf8 {select:#x}"));
        let answer = self.ask("inl 0xcfc");
        let value = u64::from_str_radix(answer.trim_start_matches("0x"), 16).unwrap();
        Ok(value as u32)
    }
    fn write_u32(&mut self, _: PciAddress, _: u8, _: u32) -> Result<(), ConfigError> {
        panic!("a write")
    }
    fn write_u16(&mut self, _: PciAddress, _: u8, _: u16) -> Result<(), ConfigError> {
        panic!("a write")
    }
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
