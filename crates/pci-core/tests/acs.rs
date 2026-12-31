//! Turning on the check of requester numbers, on a model of the ports.
use pci_core::acs::{settings, AcsError, Checked, ExtendedConfig};
use pci_core::bridge::PciPath;
use pci_core::route::{Route, RouteError};
use pci_core::{ConfigError, PciAddress, PciConfigAccess};

const DISK: [u8; 3] = [1, 8, 2];
const ACS: usize = 0x148 / 4;
/// Every bit of the capability, and a vector size that is no business of ours.
const ALL: u32 = 0x087f;

struct Port {
    registers: [u32; 1024],
    /// Bits of the control register that keep a one.
    keeps: u16,
}
/// Function n sits on bus n at device 1. The two ways of access see the same registers.
struct Model {
    chain: Vec<Port>,
    writes: Vec<u8>,
    accesses: u32,
    fail_at: Option<u32>,
    /// A register that differs in the extended space.
    differs: Option<(u16, u32)>,
}
impl Model {
    fn new(kinds: &[u32]) -> Self {
        let last = kinds.len() as u32 - 1;
        let chain = (0..).zip(kinds).map(|(bus, &kind)| {
            let mut registers = [0; 1024];
            registers[0] = 0x0001_1234 + (bus << 16);
            registers[1] = 0x0010_0000;
            registers[0x34 / 4] = 0x40;
            registers[0x40 / 4] = kind << 20 | 0x10;
            if bus == last {
                registers[2] = 0x0108_0200;
            } else {
                registers[2] = 0x0604_0000;
                registers[3] = 0x0001_0000;
                registers[6] = last << 16 | (bus + 1) << 8 | bus;
                registers[0x100 / 4] = 0x1482_0001;
                registers[ACS] = 0x2001_000d;
                registers[ACS + 1] = ALL;
                registers[0x200 / 4] = 0x0001_0003;
            }
            Port {
                registers,
                keeps: 0x7f,
            }
        });
        Self {
            chain: chain.collect(),
            writes: vec![],
            accesses: 0,
            fail_at: None,
            differs: None,
        }
    }
    fn route(&mut self) -> Route {
        let last = self.chain.len() - 1;
        let path = PciPath::new(&vec![8; last + 1]).unwrap();
        Route::new(self, last as u8, &path, DISK).unwrap()
    }
    fn read(&mut self, address: PciAddress, offset: u16) -> Result<u32, ConfigError> {
        self.accesses += 1;
        if self.fail_at == Some(self.accesses) {
            return Err(ConfigError::InvalidOffset);
        }
        assert_eq!(offset % 4, 0);
        let here = (address.device, address.function) == (1, 0);
        let port = self.chain.get(usize::from(address.bus)).filter(|_| here);
        Ok(port.map_or(u32::MAX, |port| port.registers[usize::from(offset / 4)]))
    }
    fn control(&self, bus: usize) -> u32 {
        self.chain[bus].registers[ACS + 1] >> 16
    }
}
impl PciConfigAccess for Model {
    fn read_u32(&mut self, address: PciAddress, offset: u8) -> Result<u32, ConfigError> {
        self.read(address, offset.into())
    }
    fn write_u32(&mut self, _: PciAddress, _: u8, _: u32) -> Result<(), ConfigError> {
        panic!("a write to the usual space")
    }
    fn write_u16(&mut self, _: PciAddress, _: u8, _: u16) -> Result<(), ConfigError> {
        panic!("a write to the usual space")
    }
}
impl ExtendedConfig for Model {
    fn read_extended(&mut self, address: PciAddress, offset: u16) -> Result<u32, ConfigError> {
        let value = self.read(address, offset)?;
        let change = self.differs.filter(|(at, _)| *at == offset);
        Ok(value ^ change.map_or(0, |(_, bits)| bits))
    }
    fn write_extended(
        &mut self,
        address: PciAddress,
        at: u16,
        value: u16,
    ) -> Result<(), ConfigError> {
        assert_eq!(usize::from(at), ACS * 4 + 6);
        self.writes.push(address.bus);
        let port = &mut self.chain[usize::from(address.bus)];
        let word = &mut port.registers[ACS + 1];
        *word = *word & 0xffff | u32::from(value & (port.keeps | !0x7f)) << 16;
        Ok(())
    }
}
/// Sets the bits, then looks again without a write.
fn run(mut model: Model) -> (Result<Checked, AcsError>, Model) {
    let route = model.route();
    let result = route.check_source(&mut model);
    if let Ok(checked) = &result {
        let writes = model.writes.len();
        assert_eq!(checked.holds(&mut model), Ok(()));
        assert_eq!(model.writes.len(), writes, "a look must not write");
    }
    (result, model)
}
fn missing(result: Result<Checked, AcsError>) -> Vec<u16> {
    result.unwrap().missing().to_vec()
}

#[test]
fn the_root_port_and_each_downstream_port_check_and_redirect() {
    for (kinds, ports) in [
        (&[4, 0][..], &[0][..]),
        (&[4, 5, 6, 1], &[0, 2]),
        (&[4, 5, 6, 5, 6, 0], &[0, 2, 4]),
    ] {
        let mut model = Model::new(kinds);
        // Firmware left the two bits on that go around the IOMMU, and one that is not ours.
        model.chain[0].registers[ACS + 1] |= 0x01e0 << 16;
        let (result, model) = run(model);
        assert_eq!(missing(result), vec![0; kinds.len() - 1]);
        assert_eq!(model.writes, ports);
        assert_eq!(model.control(0), 0x019f);
        assert!(ports[1..].iter().all(|&p| model.control(p.into()) == 0x1f));
    }
}

#[test]
fn a_look_at_one_port_writes_nothing() {
    let mut model = Model::new(&[4, 0]);
    model.chain[0].registers[ACS + 1] = 0x0011_005f;
    let port = model.route().bridges()[0];
    assert_eq!(settings(&mut model, port), Ok(0x0011_005f));
    model.chain[0].registers[ACS] = 0x2001_000e;
    assert_eq!(settings(&mut model, port), Err(AcsError::Absent));
    model.differs = Some((0x18, 1 << 8));
    assert_eq!(settings(&mut model, port), Err(AcsError::Mismatch));
    assert!(model.writes.is_empty());
}

#[test]
fn a_capability_is_found_only_when_it_is_the_only_one() {
    use pci_core::route::capability;
    let mut model = Model::new(&[4, 0]);
    let port = model.route().bridges()[0];
    assert_eq!(capability(&mut model, port, 0x10), Ok(Some(0x40)));
    assert_eq!(capability(&mut model, port, 0x11), Ok(None));
    model.chain[0].registers[0x40 / 4] |= 0x50 << 8;
    model.chain[0].registers[0x50 / 4] = 0x10;
    let twice = capability(&mut model, port, 0x10);
    assert_eq!(twice, Err(RouteError::Capabilities));
}

#[test]
fn what_a_port_lacks_is_reported_and_the_rest_is_set() {
    let mut model = Model::new(&[4, 5, 6, 0]);
    model.chain[0].registers[ACS + 1] = 0b0_1101;
    model.chain[2].registers[ACS + 1] = 0b1_1011;
    let (result, model) = run(model);
    assert_eq!(missing(result), [0b1_0010, 0, 0b0_0100]);
    assert_eq!((model.control(0), model.control(2)), (0b0_1101, 0b1_1011));
}

#[test]
fn a_port_that_cannot_check_or_does_not_keep_the_bit_is_refused() {
    for port in [0, 2] {
        let model = || Model::new(&[4, 5, 6, 0]);
        for register in [
            (0x100 / 4, 0),
            (0x100 / 4, u32::MAX),
            (ACS, 0x2001_000e),
            (ACS + 1, ALL & !1),
        ] {
            let mut model = model();
            model.chain[port].registers[register.0] = register.1;
            assert_eq!(run(model).0, Err(AcsError::Absent), "{register:x?}");
        }
        for bit in 0..5 {
            let mut model = model();
            model.chain[port].keeps = !(1 << bit);
            assert_eq!(run(model).0, Err(AcsError::Refused), "{bit}");
        }
    }
}

#[test]
fn a_lost_setting_is_seen() {
    let mut model = Model::new(&[4, 0]);
    let route = model.route();
    let checked = route.check_source(&mut model).unwrap();
    let look = |model: &mut Model| checked.holds(model);
    for bit in 0..7 {
        model.chain[0].registers[ACS + 1] ^= 0x1_0000 << bit;
        assert_eq!(look(&mut model), Err(AcsError::Refused), "{bit}");
        model.chain[0].registers[ACS + 1] ^= 0x1_0000 << bit;
        assert_eq!(look(&mut model), Ok(()));
    }
    // The port says that it is another kind.
    model.chain[0].registers[0x40 / 4] ^= 3 << 20;
    assert_eq!(look(&mut model), Err(AcsError::Ports));
    model.chain[0].registers[0x40 / 4] ^= 3 << 20;
    // The port no longer offers what it lost.
    model.chain[0].registers[ACS + 1] = 0x1_0001;
    assert_eq!(look(&mut model), Err(AcsError::Refused));
}

#[test]
fn a_port_that_passes_other_buses_on_is_refused() {
    for port in [0, 1, 2] {
        // The secondary or the subordinate bus, before the bits are set and after.
        for change in [0x100, 0xfe_0000] {
            let mut model = Model::new(&[4, 5, 6, 0]);
            let route = model.route();
            let checked = route.check_source(&mut model).unwrap();
            model.chain[port].registers[6] ^= change;
            model.writes.clear();
            let error = AcsError::Changed;
            assert_eq!(checked.holds(&mut model), Err(error));
            assert_eq!(route.check_source(&mut model), Err(error));
            assert!(model.writes.is_empty());
        }
    }
}

#[test]
fn another_device_or_bus_in_the_extended_space_is_refused_before_a_write() {
    for differs in [
        (0, 1),
        (0, 1 << 16),
        (0x18, 1),
        (0x18, 1 << 8),
        (0x18, 1 << 16),
    ] {
        let mut model = Model::new(&[4, 0]);
        model.differs = Some(differs);
        let (result, model) = run(model);
        assert_eq!(result, Err(AcsError::Mismatch), "{differs:x?}");
        assert!(model.writes.is_empty());
    }
}

#[test]
fn a_malformed_list_is_refused_before_a_write() {
    // To the usual space, too near the end, to itself, back to the start, and ACS twice.
    for (at, head) in [
        (ACS, 0x0c01_000d),
        (ACS, 0xffc1_000d),
        (0x200 / 4, 0x2001_0003),
        (0x200 / 4, 0x1001_0003),
        (0x200 / 4, 0x0001_000d),
    ] {
        let mut model = Model::new(&[4, 0]);
        model.chain[0].registers[at] = head;
        let (result, model) = run(model);
        assert_eq!(result, Err(AcsError::Capabilities), "{head:x}");
        assert!(model.writes.is_empty());
    }
}

#[test]
fn a_way_without_ports_or_with_other_bridges_is_refused() {
    for kinds in [&[0][..], &[7, 0], &[4, 5, 0], &[4, 7, 6, 0]] {
        let (result, model) = run(Model::new(kinds));
        assert_eq!(result, Err(AcsError::Ports), "{kinds:?}");
        assert!(model.writes.is_empty());
    }
}

#[test]
fn every_failed_read_is_an_error() {
    let mut model = Model::new(&[4, 5, 6, 0]);
    let route = model.route();
    model.accesses = 0;
    route.check_source(&mut model).unwrap();
    for fail_at in 1..=model.accesses {
        model.accesses = 0;
        model.fail_at = Some(fail_at);
        let failed = AcsError::Route(RouteError::Config(ConfigError::InvalidOffset));
        assert_eq!(route.check_source(&mut model), Err(failed), "{fail_at}");
    }
}
