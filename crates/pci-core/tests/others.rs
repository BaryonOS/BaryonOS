//! Closing the ports that the disk does not use, on a small model of configuration space.
use pci_core::bridge::PciPath;
use pci_core::route::{Route, RouteError};
use pci_core::{ConfigError, PciAddress, PciConfigAccess};
use std::collections::BTreeMap;

const DISK: [u8; 3] = [1, 8, 2];

#[derive(Clone, Copy)]
struct Function {
    header: u8,
    class: u32,
    buses: [u8; 2],
    command: u16,
    /// Bits of the command register that do not change.
    stuck: u16,
}
#[derive(Clone, Default)]
struct Model {
    functions: BTreeMap<(u8, u8), Function>,
    fails: Option<(u8, u8, u8)>,
    /// The functions that lost bus mastering, in order.
    stopped: Vec<(u8, u8)>,
}
impl Model {
    fn add(&mut self, bus: u8, step: u8, header: u8, buses: [u8; 2]) {
        let class = if header == 0 { 0x01_0802 } else { 0x06_0400 };
        let function = Function {
            header,
            class,
            buses,
            command: 7,
            stuck: 0,
        };
        self.functions.insert((bus, step), function);
    }
    /// The disk behind 1.0. A card with two functions behind 2.0, an empty port at 3.1 without
    /// buses, an ordinary function at 4.0 and one with an unknown header at 5.0.
    fn new() -> Self {
        let mut model = Self::default();
        model.add(0, 0x08, 1, [1, 1]);
        model.add(1, 0, 0, [0; 2]);
        model.add(0, 0x10, 1, [2, 3]);
        model.add(2, 0, 0x80, [0; 2]);
        model.add(2, 1, 0, [0; 2]);
        model.add(3, 0x18, 0, [0; 2]);
        model.add(0, 0x18, 0x80, [0; 2]);
        model.add(0, 0x19, 1, [0; 2]);
        model.add(0, 0x20, 0, [0; 2]);
        model.add(0, 0x28, 0x7f, [0; 2]);
        model
    }
    fn route(&mut self, steps: &[u8]) -> Route {
        Route::new(self, 3, &PciPath::new(steps).unwrap(), DISK).unwrap()
    }
    fn masters(&self) -> Vec<(u8, u8)> {
        let on = |function: &Function| function.command & 4 != 0;
        let all = self.functions.iter();
        all.filter(|(_, function)| on(function))
            .map(|(place, _)| *place)
            .collect()
    }
    fn at(&self, place: PciAddress, offset: u8) -> Result<Option<Function>, ConfigError> {
        let key = (place.bus, place.device << 3 | place.function);
        if self.fails == Some((key.0, key.1, offset)) {
            return Err(ConfigError::InvalidOffset);
        }
        Ok(self.functions.get(&key).copied())
    }
}
impl PciConfigAccess for Model {
    fn read_u32(&mut self, place: PciAddress, offset: u8) -> Result<u32, ConfigError> {
        let Some(function) = self.at(place, offset)? else {
            return Ok(u32::MAX);
        };
        Ok(match offset {
            0 => 0x0001_1234,
            4 => function.command.into(),
            8 => function.class << 8,
            0x0c => u32::from(function.header) << 16,
            0x18 => u32::from_le_bytes([0, function.buses[0], function.buses[1], 0]),
            _ => 0,
        })
    }
    fn write_u32(&mut self, _: PciAddress, _: u8, _: u32) -> Result<(), ConfigError> {
        panic!("only the command register changes")
    }
    fn write_u16(&mut self, place: PciAddress, offset: u8, value: u16) -> Result<(), ConfigError> {
        assert_eq!(offset, 4);
        let key = (place.bus, place.device << 3 | place.function);
        self.stopped.push(key);
        let function = self.functions.get_mut(&key).unwrap();
        function.command = value & !function.stuck | function.command & function.stuck;
        Ok(())
    }
}

#[test]
fn every_bridge_that_is_not_above_the_disk_closes() {
    let mut model = Model::new();
    let others = model.route(&[8, 0]).close_others(&mut model).unwrap();
    assert_eq!(others.count(), 3);
    // Left: the way to the disk, and the functions of bus 0 that are no bridge.
    assert_eq!(model.masters(), [(0, 0x08), (0, 0x18), (0, 0x20), (1, 0)]);
    assert_eq!(others.hold(&mut model), Ok(true));
    // Devices stop before the bridge above them.
    assert_eq!(model.stopped[..4], [(3, 0x18), (2, 0), (2, 1), (0, 0x10)]);
    // Memory decoding stays: a screen behind such a port still works.
    assert_eq!(model.functions[&(0, 0x10)].command, 3);

    // A disk on bus 0 has no port of its own, so its neighbour's port closes too.
    let mut model = Model::new();
    let others = model.route(&[0x20]).close_others(&mut model).unwrap();
    assert_eq!(others.count(), 4);
    assert_eq!(model.masters(), [(0, 0x18), (0, 0x20)]);
}

#[test]
fn a_port_that_stays_open_or_cannot_be_read_is_an_error() {
    for port in [0x10, 0x19, 0x28] {
        let mut model = Model::new();
        let route = model.route(&[8, 0]);
        model.functions.get_mut(&(0, port)).unwrap().stuck = 4;
        assert_eq!(route.close_others(&mut model), Err(RouteError::Refused));
        for offset in [0, 4, 0x0c] {
            let mut model = Model::new();
            model.fails = Some((0, port, offset));
            assert!(
                route.close_others(&mut model).is_err(),
                "{port:#x} {offset:#x}"
            );
        }
    }
    // What a card behind the port does with its own setting does not matter.
    let mut model = Model::new();
    model.functions.get_mut(&(2, 0)).unwrap().stuck = 4;
    let route = model.route(&[8, 0]);
    assert!(route.close_others(&mut model).is_ok());
    assert!(model.masters().contains(&(2, 0)) && !model.masters().contains(&(0, 0x10)));
}

#[test]
fn a_port_that_opens_again_or_is_gone_is_seen() {
    let mut model = Model::new();
    let others = model.route(&[8, 0]).close_others(&mut model).unwrap();
    for port in [0x10, 0x19, 0x28] {
        let mut open = model.clone();
        open.functions.get_mut(&(0, port)).unwrap().command |= 4;
        assert_eq!(others.hold(&mut open), Ok(false));
        let mut gone = model.clone();
        gone.functions.remove(&(0, port));
        assert_eq!(others.hold(&mut gone), Ok(false));
        let mut fails = model.clone();
        fails.fails = Some((0, port, 4));
        assert!(others.hold(&mut fails).is_err());
    }
    // The port of the disk and an ordinary function are not asked.
    model.functions.get_mut(&(0, 8)).unwrap().command = 7;
    assert_eq!(others.hold(&mut model), Ok(true));
}
