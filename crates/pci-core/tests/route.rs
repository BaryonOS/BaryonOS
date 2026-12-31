//! Opening and closing the way to a function, on a model of its registers.
use pci_core::bridge::PciPath;
use pci_core::route::{awake, Registers, Route, RouteError};
use pci_core::{ConfigError, PciAddress, PciConfigAccess};

const DISK: [u8; 3] = [0x01, 0x08, 0x02];
const BASE: u64 = 0xfe20_0000;
/// Command: I/O, memory, bus master, INTx off.
const COMMAND: usize = 1;

#[derive(Clone)]
struct Function {
    registers: [u32; 64],
    /// Bits that a write changes.
    writable: [u32; 64],
}
impl Function {
    fn new(header: u32, class: [u8; 3]) -> Self {
        let [base, sub, interface] = class;
        let mut registers = [0; 64];
        registers[0] = 0x0001_1234;
        // Firmware left it running: I/O, memory and DMA on, with a capability list.
        registers[COMMAND] = 0x0010_0007;
        registers[2] = u32::from_le_bytes([0, interface, sub, base]);
        registers[3] = header << 16;
        let mut writable = [0; 64];
        writable[COMMAND] = 0x407;
        Self {
            registers,
            writable,
        }
    }
    fn command(&self) -> u32 {
        self.registers[COMMAND] & 0x407
    }
}

/// Function n sits on bus n, at device 1, behind the bridge n - 1.
struct Model {
    chain: Vec<Function>,
    sibling: Option<u8>,
    /// Each write to a command register: function and value.
    commands: Vec<(usize, u32)>,
    accesses: u32,
    fail_at: Option<u32>,
}
impl Model {
    fn new(bridges: u8) -> Self {
        let mut chain = vec![];
        for number in 0..bridges {
            let mut bridge = Function::new(1, [6, 4, 0]);
            bridge.registers[6] = u32::from_le_bytes([0, number + 1, bridges, 0]);
            // The first window is closed; the second passes BASE and what follows.
            bridge.registers[8] = 0x0000_fff0;
            bridge.registers[9] = 0xfe31_fe21;
            chain.push(bridge);
        }
        let mut disk = Function::new(0, DISK);
        disk.registers[4] = BASE as u32 | 4;
        disk.writable[4] = !0x3fff;
        disk.writable[5] = u32::MAX;
        // MSI-X at 0x40, MSI at 0x50 and another one at 0x60; both kinds of interrupt on.
        disk.registers[0x34 / 4] = 0x40;
        disk.registers[0x40 / 4] = 0x8003_5011;
        disk.writable[0x40 / 4] = 0xc000_0000;
        disk.registers[0x50 / 4] = 0x0081_6005;
        disk.writable[0x50 / 4] = 0x0071_0000;
        disk.registers[0x60 / 4] = 0x0003_0001;
        chain.push(disk);
        Self {
            chain,
            sibling: None,
            commands: vec![],
            accesses: 0,
            fail_at: None,
        }
    }
    fn route(&mut self) -> Route {
        let last = self.chain.len() - 1;
        let path = PciPath::new(&vec![0x08; last + 1]).unwrap();
        let route = Route::new(self, last as u8, &path, DISK).unwrap();
        assert!(self.commands.is_empty());
        self.accesses = 0;
        route
    }
    fn disk(&mut self) -> &mut Function {
        self.chain.last_mut().unwrap()
    }
    fn states(&self) -> Vec<u32> {
        self.chain.iter().map(Function::command).collect()
    }
    fn at(&mut self, address: PciAddress) -> Result<Option<usize>, ConfigError> {
        self.accesses += 1;
        if self.fail_at == Some(self.accesses) {
            return Err(ConfigError::InvalidOffset);
        }
        let bus = usize::from(address.bus);
        let here = (address.device, address.function) == (1, 0) && bus < self.chain.len();
        Ok(here.then_some(bus))
    }
}
impl PciConfigAccess for Model {
    fn read_u32(&mut self, address: PciAddress, offset: u8) -> Result<u32, ConfigError> {
        assert_eq!(offset % 4, 0);
        let at = self.at(address)?;
        if self.sibling == Some(address.bus) && (address.device, address.function) == (2, 0) {
            return Ok(match offset {
                0 => 0x0001_1234,
                4 => 2,
                0x10 => BASE as u32,
                _ => 0,
            });
        }
        Ok(at.map_or(u32::MAX, |at| {
            self.chain[at].registers[usize::from(offset / 4)]
        }))
    }
    fn write_u32(
        &mut self,
        address: PciAddress,
        offset: u8,
        value: u32,
    ) -> Result<(), ConfigError> {
        let at = self.at(address)?.expect("a write to nobody");
        assert_eq!(at, self.chain.len() - 1, "a wide write to a bridge");
        assert!(matches!(offset, 0x10 | 0x14 | 0x40..), "{offset:#x}");
        let function = &mut self.chain[at];
        assert_eq!(function.command() & 7, 0, "a write while it runs");
        let register = usize::from(offset / 4);
        let mask = function.writable[register];
        let old = function.registers[register];
        function.registers[register] = old & !mask | value & mask;
        Ok(())
    }
    fn write_u16(
        &mut self,
        address: PciAddress,
        offset: u8,
        value: u16,
    ) -> Result<(), ConfigError> {
        assert_eq!(offset, 4);
        let at = self.at(address)?.expect("a write to nobody");
        let function = &mut self.chain[at];
        let mask = function.writable[COMMAND] & 0xffff;
        let new = function.registers[COMMAND] & !mask | u32::from(value) & mask;
        function.registers[COMMAND] = new;
        self.commands.push((at, new & 0x407));
        Ok(())
    }
}

#[test]
fn opens_from_the_root_down_and_closes_from_the_function_up() {
    for bridges in [0, 1, 7] {
        let mut model = Model::new(bridges);
        let last = usize::from(bridges);
        let route = model.route();
        assert_eq!(usize::from(route.function().bus), last);
        let expected = Registers {
            base: BASE,
            size: 0x4000,
        };
        assert_eq!(route.open(&mut model, |_| true), Ok(expected));
        // Nothing masters the bus, and the function was stopped before anything else.
        let mut states = vec![0x003; last];
        states.push(0x402);
        assert_eq!(model.states(), states);
        assert_eq!(model.commands[0], (last, 0x400));
        assert_eq!(model.commands.last(), Some(&(last, 0x402)));
        let disk = model.disk();
        assert_eq!(disk.registers[4..6], [BASE as u32 | 4, 0]);
        assert_eq!(disk.registers[0x40 / 4], 0x4003_5011);
        assert_eq!(disk.registers[0x50 / 4], 0x0080_6005);

        model.commands.clear();
        route.set_bus_mastering(&mut model, true).unwrap();
        assert!(model.states().iter().all(|state| state & 6 == 6));
        assert!(model.commands.is_sorted_by_key(|(at, _)| *at));
        model.commands.clear();
        route.set_bus_mastering(&mut model, false).unwrap();
        assert!(model.states().iter().all(|state| state & 6 == 2));
        assert!(model.commands.is_sorted_by_key(|(at, _)| last - at));
        route.set_bus_mastering(&mut model, true).unwrap();
        model.commands.clear();
        route.close(&mut model).unwrap();
        assert!(model.states().iter().all(|state| state & 7 == 0));
        assert!(model.commands.is_sorted_by_key(|(at, _)| last - at));
        // It opens again in the same place.
        assert_eq!(route.open(&mut model, |_| true), Ok(expected));
    }
}

#[test]
fn registers_must_be_whole_pages_of_memory_at_an_aligned_address() {
    let open = |low: u32, high: u32, mask: [u32; 2]| {
        let mut model = Model::new(0);
        let disk = model.disk();
        disk.registers[4] = low;
        disk.registers[5] = high;
        disk.writable[4] = mask[0];
        disk.writable[5] = mask[1];
        let result = model.route().open(&mut model, |_| true);
        if result.is_err() {
            assert_eq!(model.states(), [0x400]);
        }
        // The probe leaves the address as it was.
        assert_eq!(model.disk().registers[4..6], [low, high]);
        result.map(|registers| (registers.base, registers.size))
    };
    let base = BASE as u32;
    let all = u32::MAX;
    assert_eq!(open(base, 0, [!0xfff, 0]), Ok((BASE, 0x1000)));
    // The next register belongs to the address only for a wide one.
    assert_eq!(open(base, 0x77, [!0xfff, 0]), Ok((BASE, 0x1000)));
    // Wide, and also when it is marked as prefetchable.
    for kind in [4, 0xc] {
        let wide = open(kind | base, 3, [!0xfff, all]);
        assert_eq!(wide, Ok((3 << 32 | BASE, 0x1000)));
    }
    assert_eq!(open(4, 1, [0, all]), Ok((1 << 32, 1 << 32)));
    for (low, high, mask) in [
        (0, 0, [!0xfff, 0]),
        (base, 0, [0, 0]),
        (4, 0, [0, 0]),
        (base, 0, [!0x7ff, 0]),
        (base | 0x1000, 0, [!0x1000, 0]),
        (0xc000_0000, 0, [!0x2fff, 0]),
        (base | 1, 0, [!0xfff, 0]),
        (base | 2, 0, [!0xfff, 0]),
        (4, 0x8000_0000, [0, 0x8000_0000]),
    ] {
        let result = open(low, high, mask);
        assert_eq!(result, Err(RouteError::Registers), "{low:#x} {mask:x?}");
    }
}

#[test]
fn nothing_opens_at_a_place_that_the_caller_refuses() {
    let mut model = Model::new(2);
    let route = model.route();
    let mut asked = None;
    let result = route.open(&mut model, |registers| {
        asked = Some(*registers);
        false
    });
    assert_eq!(result, Err(RouteError::Place));
    assert_eq!(asked.unwrap().base, BASE);
    // No bridge was touched, and the function got no memory decoding.
    assert!(model
        .commands
        .iter()
        .all(|(at, value)| *at == 2 && value & 7 == 0));
}

#[test]
fn every_bridge_must_pass_all_registers() {
    // Memory window, prefetchable window and its upper halves.
    type Windows = [u32; 4];
    const CLOSED: u32 = 0x0000_fff0;
    let passes = |windows: Windows, at: usize, high: u32| {
        let mut model = Model::new(3);
        model.chain[at].registers[8..12].copy_from_slice(&windows);
        if high != 0 {
            for bridge in &mut model.chain[..3] {
                bridge.registers[9] = 0xfe31_fe21;
                bridge.registers[10..12].fill(high);
            }
            model.chain[at].registers[8..12].copy_from_slice(&windows);
            model.disk().registers[5] = high;
        }
        // From 0xfe200000 to 0xfe3fffff, so two units of 1 MiB.
        model.disk().writable[4] = !0x1f_ffff;
        let result = model.route().open(&mut model, |_| true);
        if result.is_err() {
            assert_eq!(result, Err(RouteError::Window));
            // Refused before a bridge was touched.
            assert!(model.commands.iter().all(|(at, _)| *at == 3));
            assert_eq!(model.states()[3], 0x400);
        }
        result.is_ok()
    };
    for at in 0..3 {
        assert!(passes([0xfe30_fe20, CLOSED, 0, 0], at, 0));
        assert!(passes([0xfff0_0000, CLOSED, 0, 0], at, 0));
        assert!(!passes([0xfe20_fe20, CLOSED, 0, 0], at, 0));
        assert!(!passes([0xfe30_fe30, CLOSED, 0, 0], at, 0));
        assert!(!passes([CLOSED, CLOSED, 0, 0], at, 0));
        // The prefetchable window, with 32 and with 64 bits.
        assert!(passes([CLOSED, 0xfe30_fe20, 9, 9], at, 0));
        assert!(passes([CLOSED, 0xfe31_fe21, 0, 0], at, 0));
        assert!(passes([CLOSED, 0xfe31_fe21, 0, 1], at, 0));
        assert!(!passes([CLOSED, 0xfe31_fe21, 1, 1], at, 0));
        assert!(!passes([CLOSED, 0xfe30_fe21, 0, 0], at, 0));
        assert!(!passes([CLOSED, 0xfe31_fe20, 0, 0], at, 0));
        assert!(!passes([CLOSED, 0xfe21_fe21, 0, 0], at, 0));
        // Registers above 4 GiB fit only in a window with 64 bits.
        assert!(passes([CLOSED, 0xfe31_fe21, 2, 2], at, 2));
        assert!(!passes([0xfe30_fe20, 0xfe30_fe20, 2, 2], at, 2));
        assert!(!passes([CLOSED, 0xfe31_fe21, 3, 3], at, 2));
        assert!(!passes([CLOSED, 0xfe31_fe21, 0, 1], at, 2));
    }
}

#[test]
fn a_bit_that_does_not_change_is_reported() {
    // Function, register and the bit that keeps its value.
    for (at, register, bit) in [
        (2, COMMAND, 1 << 2),
        (2, COMMAND, 1 << 10),
        (0, COMMAND, 1 << 2),
        (1, COMMAND, 1 << 2),
        (2, 0x40 / 4, 1 << 31),
        (2, 0x40 / 4, 1 << 30),
        (2, 0x50 / 4, 1 << 16),
    ] {
        let mut model = Model::new(2);
        model.chain[at].writable[register] &= !bit;
        let route = model.route();
        assert_eq!(route.open(&mut model, |_| true), Err(RouteError::Refused));
        // Everything else still closes.
        let closed = route.close(&mut model);
        assert_eq!(closed.is_err(), register == COMMAND && bit == 1 << 2);
        for (other, state) in model.states().iter().enumerate() {
            assert!(other == at || state & 7 == 0);
        }
    }
    for at in 0..3 {
        let mut model = Model::new(2);
        let route = model.route();
        route.open(&mut model, |_| true).unwrap();
        model.chain[at].writable[COMMAND] &= !4;
        let result = route.set_bus_mastering(&mut model, true);
        assert_eq!(result, Err(RouteError::Refused));
    }
}

#[test]
fn a_malformed_list_of_capabilities_ends() {
    for (offset, value, expected) in [
        (0x34, 0x00, None),
        // The reserved low bits do not count.
        (0x34, 0x43, None),
        (0x34, 0x3c, Some(RouteError::Capabilities)),
        (0x60, 0x0003_6001, Some(RouteError::Capabilities)),
        (0x60, 0x0003_0401, Some(RouteError::Capabilities)),
    ] {
        let mut model = Model::new(0);
        model.disk().registers[offset / 4] = value;
        let result = model.route().open(&mut model, |_| true);
        assert_eq!(result.err(), expected, "{offset:#x} {value:#x}");
    }
    // A list that fills all the space behind the header has an end too, and one longer has none.
    for (end, expected) in [(0x00, None), (0x40, Some(RouteError::Capabilities))] {
        let mut model = Model::new(0);
        for at in 0x10..0x40 {
            let next = if at == 0x3f { end } else { (at as u32 + 1) * 4 };
            model.disk().registers[at] = next << 8 | 1;
        }
        let result = model.route().open(&mut model, |_| true);
        assert_eq!(result.err(), expected, "{end:#x}");
    }
    // Without a list the pointer means nothing.
    let mut model = Model::new(0);
    model.disk().registers[COMMAND] &= !(1 << 20);
    model.disk().registers[0x34 / 4] = 0x3c;
    assert!(model.route().open(&mut model, |_| true).is_ok());
}

#[test]
fn closing_goes_on_after_a_failed_access() {
    let mut total = 0;
    for fail_at in 1.. {
        let mut model = Model::new(2);
        let route = model.route();
        route.open(&mut model, |_| true).unwrap();
        route.set_bus_mastering(&mut model, true).unwrap();
        model.accesses = 0;
        model.fail_at = Some(fail_at);
        let result = route.close(&mut model);
        if result.is_ok() {
            break;
        }
        total += 1;
        let open = model
            .states()
            .iter()
            .filter(|state| *state & 7 != 0)
            .count();
        assert!(open <= 1, "access {fail_at}: {open} stay open");
    }
    assert_eq!(total, 9);
}

#[test]
fn a_failed_access_never_leaves_an_open_function() {
    for fail_at in 1.. {
        let mut model = Model::new(2);
        let route = model.route();
        model.fail_at = Some(fail_at);
        let result = route.open(&mut model, |_| true);
        if result.is_ok() {
            assert!(fail_at > 20);
            break;
        }
        assert!(matches!(result, Err(RouteError::Config(_))));
        model.fail_at = None;
        route.close(&mut model).unwrap();
        assert!(model.states().iter().all(|state| state & 7 == 0));
    }
}

#[test]
fn shared_bridges_are_refused_before_any_command() {
    for bus in [1, 2] {
        let mut model = Model::new(2);
        model.sibling = Some(bus);
        let path = PciPath::new(&[8, 8, 8]).unwrap();
        assert_eq!(
            Route::new(&mut model, 2, &path, DISK),
            Err(RouteError::Shared)
        );
        assert!(model.commands.is_empty());
    }
}

#[test]
fn a_forwarding_bridge_does_not_hide_an_overlapping_bar() {
    for on_bridge in [false, true] {
        let mut model = Model::new(1);
        if on_bridge {
            model.chain[0].registers[4] = BASE as u32;
        } else {
            model.sibling = Some(0);
        }
        let route = model.route();
        assert_eq!(route.open(&mut model, |_| true), Err(RouteError::Place));
        assert_eq!(model.disk().command(), 0x400);
    }
}

#[test]
fn an_initially_disabled_bar_is_checked_before_enabling_memory() {
    for index in [0, 1] {
        let mut model = Model::new(1);
        model.chain[index].registers[COMMAND] &= !2;
        model.chain[index].registers[if index == 0 { 4 } else { 6 }] = BASE as u32;
        let route = model.route();
        assert_eq!(route.open(&mut model, |_| true), Err(RouteError::Place));
        assert_eq!(model.chain[index].command() & 2, 0);
        model.chain[index].registers[if index == 0 { 4 } else { 6 }] = 0;
        route.open(&mut model, |_| true).unwrap();
        assert!(model.states().iter().all(|command| command & 2 != 0));
    }
}

#[test]
fn the_assigned_bar_bounds_the_previous_window() {
    let mut model = Model::new(1);
    model.chain[0].registers[4] = 0xfe00_0000;
    let route = model.route();
    route.open(&mut model, |_| true).unwrap();
}

/// Adds the capability of PCI Express, for this kind of device or port.
fn express(function: &mut Function, kind: u32) {
    let next = function.registers[0x34 / 4];
    function.registers[0x34 / 4] = 0x80;
    function.registers[0x80 / 4] = kind << 20 | 2 << 16 | next << 8 | 0x10;
}

#[test]
fn only_whole_switches_behind_a_root_port_keep_the_requester() {
    const ANY: u32 = 16;
    for (kinds, good) in [
        // On bus 0 the function stands before the unit itself.
        (vec![ANY], true),
        (vec![9], true),
        (vec![4, 0], true),
        (vec![4, 1], true),
        (vec![4, 5, 6, 0], true),
        (vec![4, 5, 6, 5, 6, 1], true),
        // A bridge or device without PCI Express, a bridge to the older bus.
        (vec![ANY, 0], false),
        (vec![4, ANY], false),
        (vec![4, 7, 0], false),
        (vec![4, 5, 7, 0], false),
        (vec![4, 5, 8, 0], false),
        // Half a switch, the wrong order, two root ports, no root port.
        (vec![4, 5, 0], false),
        (vec![4, 6, 5, 0], false),
        (vec![4, 5, 6, 5, 0], false),
        (vec![4, 4, 0], false),
        (vec![5, 6, 0], false),
        (vec![6, 0], false),
        // The function is not an ordinary one.
        (vec![4, 9], false),
        (vec![4, 4], false),
    ] {
        let mut model = Model::new(kinds.len() as u8 - 1);
        for (function, &kind) in model.chain.iter_mut().zip(&kinds) {
            if kind != ANY {
                express(function, kind);
            }
        }
        let route = model.route();
        assert_eq!(route.keeps_requester(&mut model), Ok(good), "{kinds:?}");
        assert!(model.commands.is_empty());
        for fail_at in 1..=model.accesses {
            model.accesses = 0;
            model.fail_at = Some(fail_at);
            let result = route.keeps_requester(&mut model);
            assert!(matches!(result, Err(RouteError::Config(_))), "{kinds:?}");
        }
    }
}

#[test]
fn only_an_intel_controller_on_bus_0_counts_as_built_in() {
    let ask = |bridges: u8, change: &dyn Fn(&mut Function)| {
        let mut model = Model::new(bridges);
        let usb = model.chain.last_mut().unwrap();
        usb.registers[0] = 0xa0ed_8086;
        usb.registers[2] = 0x0c03_3011;
        change(usb);
        let class = usb.registers[2].to_le_bytes();
        let steps = vec![8; usize::from(bridges) + 1];
        let path = PciPath::new(&steps).unwrap();
        let route = Route::new(&mut model, bridges, &path, [class[3], class[2], class[1]]);
        let route = route.unwrap();
        let answer = route.built_in_usb(&mut model);
        // No failed read gives a yes.
        for fail_at in 1.. {
            model.accesses = 0;
            model.fail_at = Some(fail_at);
            let again = route.built_in_usb(&mut model);
            if model.accesses < fail_at {
                break;
            }
            assert!(again.is_err(), "{fail_at}");
        }
        answer
    };
    assert_eq!(ask(0, &|_| ()), Ok(true));
    assert_eq!(ask(0, &|usb| express(usb, 9)), Ok(true));
    // The status register says that there is no list.
    assert_eq!(ask(0, &|usb| usb.registers[COMMAND] &= 0xffff), Ok(true));
    for kind in (0..16).filter(|kind| *kind != 9) {
        assert_eq!(ask(0, &|usb| express(usb, kind)), Ok(false), "{kind}");
    }
    // A card behind a port, also one that says that it is integrated.
    assert_eq!(ask(1, &|_| ()), Ok(false));
    assert_eq!(ask(1, &|usb| express(usb, 9)), Ok(false));
    // Another maker, an older kind of USB, and a disk.
    assert_eq!(ask(0, &|usb| usb.registers[0] = 0x000d_1b36), Ok(false));
    assert_eq!(ask(0, &|usb| usb.registers[2] = 0x0c03_2011), Ok(false));
    assert_eq!(ask(0, &|usb| usb.registers[2] = 0x0108_0211), Ok(false));
    // Two answers, and a list without an end.
    let twice = |usb: &mut Function| {
        express(usb, 9);
        let good = usb.registers[0x80 / 4];
        usb.registers[0x80 / 4] = good & !0xff00 | 0x9000;
        usb.registers[0x90 / 4] = good;
    };
    assert_eq!(ask(0, &twice), Ok(false));
    let endless = |usb: &mut Function| usb.registers[0x40 / 4] = 0x4005;
    assert!(ask(0, &endless).is_err());
}

#[test]
fn a_loop_or_a_second_capability_of_pci_express_is_no_answer() {
    for at in 0..2 {
        let mut model = Model::new(1);
        express(&mut model.chain[0], 4);
        express(&mut model.chain[1], 0);
        let route = model.route();
        assert_eq!(route.keeps_requester(&mut model), Ok(true));
        // The list leads back to its own start.
        let good = model.chain[at].registers[0x80 / 4];
        model.chain[at].registers[0x80 / 4] = good & !0xff00 | 0x8000;
        assert_eq!(
            route.keeps_requester(&mut model),
            Err(RouteError::Capabilities)
        );
        model.chain[at].registers[0x80 / 4] = good & !0xff00 | 0x9000;
        model.chain[at].registers[0x90 / 4] = good & !0xff00;
        assert_eq!(route.keeps_requester(&mut model), Ok(false));
    }
}

#[test]
fn a_changed_bus_number_is_seen() {
    let mut model = Model::new(3);
    let route = model.route();
    assert_eq!(route.unchanged(&mut model), Ok(true));
    for bridge in 0..3 {
        let old = model.chain[bridge].registers[6];
        // The model still answers on the old bus: only the number in the bridge counts.
        model.chain[bridge].registers[6] = old ^ 0x100;
        assert_eq!(route.unchanged(&mut model), Ok(false), "{bridge}");
        model.chain[bridge].registers[6] = old;
    }
    let mut model = Model::new(0);
    let route = model.route();
    assert_eq!(route.unchanged(&mut model), Ok(true));
    assert_eq!(route.root_bridge(), None);
}

#[test]
fn bridges_open_without_a_change_to_the_function() {
    let mut model = Model::new(2);
    for function in &mut model.chain {
        function.registers[COMMAND] = 0;
    }
    let route = model.route();
    let registers = Registers {
        base: BASE,
        size: 0x4000,
    };
    assert_eq!(route.passes_on(&mut model, registers), Ok(()));
    let outside = Registers {
        base: BASE + 0x0100_0000 * 2,
        size: 0x4000,
    };
    assert_eq!(
        route.passes_on(&mut model, outside),
        Err(RouteError::Window)
    );
    assert!(model.commands.is_empty());
    assert_eq!(route.open_bridges(&mut model), Ok(()));
    assert_eq!(
        model.commands.iter().map(|c| c.0).collect::<Vec<_>>(),
        [0, 1]
    );
    assert_eq!(model.states()[2], 0, "the function stays off");
    assert!(model.states()[..2].iter().all(|state| state & 7 == 2));
    assert_eq!(route.root_bridge().map(|b| (b.bus, b.device)), Some((0, 1)));
}

#[test]
fn only_a_function_in_its_working_state_is_awake() {
    let mut model = Model::new(0);
    let address = PciAddress {
        segment: 0,
        bus: 0,
        device: 1,
        function: 0,
    };
    // One list with only the power management capability, at 0x40.
    model.disk().registers[1] |= 1 << 20;
    model.disk().registers[0x34 / 4] = 0x40;
    model.disk().registers[0x40 / 4] = 1;
    for (state, wanted) in [(0, true), (1, false), (2, false), (3, false)] {
        // The other bits of the register do not count.
        model.disk().registers[0x44 / 4] = 0x8108 | state;
        assert_eq!(awake(&mut model, address), Ok(wanted));
    }
    model.disk().registers[0x40 / 4] = 5;
    assert_eq!(awake(&mut model, address), Ok(true));
    // Two of them, or a list that cannot be read, is no answer.
    model.disk().registers[0x40 / 4] = 0x5001;
    model.disk().registers[0x50 / 4] = 1;
    assert_eq!(awake(&mut model, address), Err(RouteError::Capabilities));
    model.fail_at = Some(model.accesses + 1);
    assert!(awake(&mut model, address).is_err());
}
