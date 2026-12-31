//! The search behind bridges, on a model that routes each read through the bridges.
use pci_core::bridge::{find, resolve, PathError, PciPath, MAX_PATH};
use pci_core::storage::{only_nvme, NoTarget};
use pci_core::{ConfigError, PciAddress, PciConfigAccess};
use std::cell::Cell;

const DISK: [u8; 3] = [0x01, 0x08, 0x02];
/// Gives a function that answers with the vendor number of an absent one.
const NOBODY: [u8; 3] = [0xff; 3];
const BRIDGE: [u8; 3] = [0x06, 0x04, 0x00];
/// A search of 256 buses reads each function twice, at most six registers each time.
const READ_LIMIT: u32 = 256 * 256 * 12;

#[derive(Clone, Debug)]
struct Node {
    step: u8,
    header: u8,
    class: [u8; 3],
    buses: [u8; 2],
    below: Vec<Node>,
}
fn disk(step: u8) -> Node {
    Node {
        step,
        header: 0,
        class: DISK,
        buses: [0; 2],
        below: vec![],
    }
}
fn bridge(step: u8, buses: [u8; 2], below: Vec<Node>) -> Node {
    Node {
        step,
        header: 1,
        class: BRIDGE,
        buses,
        below,
    }
}

struct Model {
    root: Vec<Node>,
    reads: u32,
    fail_at: Option<u32>,
}
impl Model {
    fn new(root: Vec<Node>) -> Self {
        Self {
            root,
            reads: 0,
            fail_at: None,
        }
    }
    /// What lies on a bus, as the bridges pass a request on.
    fn on_bus(&self, bus: u8) -> &[Node] {
        let mut here = &self.root;
        let mut number = 0;
        while number != bus {
            let mut takers = here.iter().filter(|node| {
                matches!(node.header, 1 | 2)
                    // A bridge also answers for its secondary bus when its last is lower.
                    && (node.buses[0] == bus || (node.buses[0]..=node.buses[1]).contains(&bus))
                    && (node.step & 7 == 0 || here.iter().any(|n| n.step == node.step & !7))
            });
            let Some(taker) = takers.next() else {
                return &[];
            };
            assert!(takers.next().is_none(), "two bridges answer for bus {bus}");
            assert!(taker.buses[0] > number, "a loop towards bus {bus}");
            (here, number) = (&taker.below, taker.buses[0]);
        }
        here
    }
}
impl PciConfigAccess for Model {
    fn read_u32(&mut self, address: PciAddress, offset: u8) -> Result<u32, ConfigError> {
        assert!(address.segment == 0 && address.device < 32 && address.function < 8);
        self.reads += 1;
        assert!(self.reads <= READ_LIMIT);
        if self.fail_at == Some(self.reads) {
            return Err(ConfigError::InvalidOffset);
        }
        let bus = self.on_bus(address.bus);
        let step = address.device << 3 | address.function;
        let Some(node) = bus.iter().find(|node| node.step == step) else {
            return Ok(u32::MAX);
        };
        // Function 0 tells truthfully whether there are more, except on device 30.
        let more = bus
            .iter()
            .any(|other| other.step >> 3 == step >> 3 && other.step & 7 != 0);
        let more = u8::from(more && address.device != 30) << 7;
        let [base, sub, interface] = node.class;
        Ok(match offset {
            0x00 if node.class == NOBODY => 0x0001_ffff,
            0x00 => 0x0001_1234,
            0x08 => u32::from_le_bytes([0, interface, sub, base]),
            0x0c => u32::from_le_bytes([0, 0, node.header | more, 0]),
            0x18 if node.header != 0 => u32::from_le_bytes([0xee, node.buses[0], node.buses[1], 0]),
            _ => panic!("register {offset:#x} is not needed"),
        })
    }
    fn write_u32(&mut self, _: PciAddress, _: u8, _: u32) -> Result<(), ConfigError> {
        panic!("a write")
    }
    fn write_u16(&mut self, _: PciAddress, _: u8, _: u16) -> Result<(), ConfigError> {
        panic!("a write")
    }
}

fn path(steps: &[u8]) -> PciPath {
    PciPath::new(steps).unwrap()
}
fn at(bus: u8, step: u8) -> PciAddress {
    PciAddress {
        segment: 0,
        bus,
        device: step >> 3,
        function: step & 7,
    }
}
fn all_to(last: u8, root: &[Node]) -> (Vec<(PciPath, PciAddress)>, u32) {
    let mut found = vec![];
    let refused = find(
        &mut Model::new(root.to_vec()),
        last,
        DISK,
        |path, address| found.push((path, address)),
    );
    (found, refused.unwrap())
}
fn all(root: &[Node]) -> (Vec<(PciPath, PciAddress)>, u32) {
    all_to(255, root)
}
fn follow_to(last: u8, root: &[Node], steps: &[u8]) -> Result<PciAddress, PathError> {
    resolve(&mut Model::new(root.to_vec()), last, &path(steps), DISK)
}
fn follow(root: &[Node], steps: &[u8]) -> Result<PciAddress, PathError> {
    follow_to(255, root, steps)
}

#[test]
fn a_path_has_one_to_eight_steps() {
    assert_eq!(PciPath::new(&[]), None);
    assert_eq!(PciPath::new(&[0; MAX_PATH + 1]), None);
    assert_eq!(PciPath::new(&[0; 256]), None);
    let steps = [1, 2, 3, 4, 5, 6, 7, 255];
    assert_eq!(path(&steps).steps(), steps);
}

#[test]
fn finds_disks_on_bus_0_and_behind_bridges() {
    let root = [
        disk(0x20),
        bridge(0x18, [1, 1], vec![disk(0)]),
        bridge(
            0x08,
            [2, 9],
            vec![bridge(
                0,
                [3, 8],
                vec![bridge(0x10, [5, 5], vec![disk(0)]), disk(0x29), disk(0x28)],
            )],
        ),
    ];
    let expected = [
        (path(&[0x08, 0, 0x10, 0]), at(5, 0)),
        (path(&[0x08, 0, 0x28]), at(3, 0x28)),
        (path(&[0x08, 0, 0x29]), at(3, 0x29)),
        (path(&[0x18, 0]), at(1, 0)),
        (path(&[0x20]), at(0, 0x20)),
    ];
    assert_eq!(all(&root), (expected.to_vec(), 0));
    for (path, address) in expected {
        assert_eq!(
            resolve(&mut Model::new(root.to_vec()), 255, &path, DISK),
            Ok(address)
        );
    }
    assert_eq!(follow(&root, &[0x20, 0]), Err(PathError::NotABridge));
    assert_eq!(follow(&root, &[0x18]), Err(PathError::WrongClass));
    assert_eq!(follow(&root, &[0x18, 8]), Err(PathError::Absent));
    assert_eq!(follow(&root, &[0x30, 0]), Err(PathError::Absent));
}

#[test]
fn refuses_bus_numbers_that_do_not_rise_or_leave_the_range_above() {
    // Behind a bridge with buses 4 to 8.
    for (buses, good) in [
        ([5, 8], true),
        ([8, 8], true),
        ([0, 0], false),
        ([0, 8], false),
        ([1, 8], false),
        ([4, 8], false),
        ([6, 5], false),
        ([5, 9], false),
        ([9, 9], false),
        ([255, 255], false),
    ] {
        let root = [bridge(8, [4, 8], vec![bridge(0, buses, vec![disk(0)])])];
        let expected = if good {
            Ok(at(buses[0], 0))
        } else {
            Err(PathError::BusNumbers)
        };
        assert_eq!(follow(&root, &[8, 0, 0]), expected, "{buses:?}");
        let (found, refused) = all(&root);
        assert_eq!(
            (found.len(), refused),
            (usize::from(good), 1 - u32::from(good))
        );
    }
    // The last bus number there is.
    let root = [bridge(8, [255, 255], vec![disk(0)])];
    assert_eq!(follow(&root, &[8, 0]), Ok(at(255, 0)));
}

#[test]
fn refuses_a_bus_that_two_bridges_claim() {
    let good = || bridge(8, [1, 2], vec![disk(0)]);
    for (other, shared) in [
        (bridge(0x10, [2, 3], vec![disk(0)]), true),
        (bridge(0x10, [0, 9], vec![]), true),
        (bridge(0x10, [1, 1], vec![]), true),
        (bridge(0x10, [3, 4], vec![]), false),
        (bridge(0x10, [0, 0], vec![]), false),
        (bridge(0x10, [9, 1], vec![]), false),
        // It still answers for its secondary bus.
        (bridge(0x10, [1, 0], vec![disk(0)]), true),
        (bridge(0x10, [2, 1], vec![]), true),
        // A CardBus bridge, and a bridge with another class.
        (
            Node {
                header: 2,
                ..bridge(0x10, [2, 2], vec![])
            },
            true,
        ),
        (
            Node {
                class: [6, 9, 0],
                ..bridge(0x10, [2, 2], vec![])
            },
            true,
        ),
        // Other headers have no bus numbers.
        (
            Node {
                header: 3,
                ..bridge(0x10, [2, 2], vec![])
            },
            false,
        ),
    ] {
        let root = [good(), other];
        let expected = if shared {
            Err(PathError::SharedBus)
        } else {
            Ok(at(1, 0))
        };
        assert_eq!(follow(&root, &[8, 0]), expected, "{:?}", root[1]);
        assert_eq!(all(&root).0.len(), usize::from(!shared));
    }
}

#[test]
fn refuses_buses_beyond_those_of_root_bus_0() {
    let root = [disk(0x20), bridge(8, [3, 5], vec![disk(0)])];
    assert_eq!(follow_to(5, &root, &[8, 0]), Ok(at(3, 0)));
    assert_eq!(all_to(5, &root).1, 0);
    for last in [0, 2, 3, 4] {
        let error = Err(PathError::BusNumbers);
        assert_eq!(follow_to(last, &root, &[8, 0]), error);
        assert_eq!(all_to(last, &root), (vec![(path(&[0x20]), at(0, 0x20))], 1));
    }
}

#[test]
fn the_last_possible_function_also_claims_buses() {
    let root = [
        bridge(8, [1, 1], vec![disk(0)]),
        disk(0xf8),
        bridge(0xff, [1, 1], vec![]),
    ];
    assert_eq!(follow(&root, &[8, 0]), Err(PathError::SharedBus));
}

#[test]
fn gives_only_the_wanted_class() {
    let other = |step, class| Node {
        class,
        ..disk(step)
    };
    let root = [
        // Another storage interface, another NVMe interface, another base class.
        other(0x08, [0x01, 0x06, 0x02]),
        other(0x10, [0x01, 0x08, 0x03]),
        other(0x18, [0x02, 0x08, 0x02]),
        other(0x20, NOBODY),
        // A bridge with subtractive decoding is followed like any other.
        Node {
            class: [0x06, 0x04, 0x01],
            ..bridge(0x28, [1, 1], vec![disk(0)])
        },
    ];
    assert_eq!(all(&root), (vec![(path(&[0x28, 0]), at(1, 0))], 0));
    assert_eq!(follow(&root, &[0x28, 0]), Ok(at(1, 0)));
    for step in [0x08, 0x10, 0x18] {
        assert_eq!(follow(&root, &[step]), Err(PathError::WrongClass));
    }
    assert_eq!(follow(&root, &[0x20]), Err(PathError::Absent));
}

#[test]
fn follows_only_pci_to_pci_bridges() {
    for wrong in [
        Node {
            header: 2,
            ..bridge(8, [1, 1], vec![disk(0)])
        },
        Node {
            header: 0,
            ..bridge(8, [1, 1], vec![disk(0)])
        },
        Node {
            header: 0x7f,
            ..bridge(8, [1, 1], vec![disk(0)])
        },
        Node {
            class: DISK,
            ..bridge(8, [1, 1], vec![disk(0)])
        },
    ] {
        let root = [wrong];
        assert_eq!(follow(&root, &[8, 0]), Err(PathError::NotABridge));
        assert_eq!(all(&root), (vec![], 0));
    }
}

#[test]
fn a_path_of_eight_is_found_and_a_longer_one_is_counted() {
    let chain = |bridges: u8| {
        (0..bridges)
            .rev()
            .fold(disk(0), |below, n| bridge(0, [n + 1, 100], vec![below]))
    };
    assert_eq!(all(&[chain(7)]), (vec![(path(&[0; 8]), at(7, 0))], 0));
    assert_eq!(all(&[chain(8)]), (vec![], 1));
}

#[test]
fn hidden_functions_are_not_found() {
    // Without function 0, and behind a function 0 that names no others (device 30).
    for root in [vec![disk(0x09)], vec![disk(0xf0), disk(0xf1)]] {
        let hidden = root.last().unwrap().step;
        assert_eq!(follow(&root, &[hidden]), Err(PathError::Absent));
        assert_eq!(all(&root).0.len(), root.len() - 1);
    }
}

#[test]
fn every_failed_read_ends_the_search() {
    let root = vec![bridge(8, [1, 1], vec![disk(0)])];
    let mut model = Model::new(root.clone());
    resolve(&mut model, 255, &path(&[8, 0]), DISK).unwrap();
    for read in 1..=model.reads {
        let mut model = Model::new(root.clone());
        model.fail_at = Some(read);
        let error = PathError::Config(ConfigError::InvalidOffset);
        assert_eq!(resolve(&mut model, 255, &path(&[8, 0]), DISK), Err(error));
    }
    let mut model = Model::new(root.clone());
    find(&mut model, 255, DISK, |_, _| ()).unwrap();
    for read in 1..=model.reads {
        let mut model = Model::new(root.clone());
        model.fail_at = Some(read);
        assert_eq!(
            find(&mut model, 255, DISK, |_, _| ()),
            Err(ConfigError::InvalidOffset)
        );
    }
}

/// xorshift64*: repeatable without a dependency.
struct Random(Cell<u64>);
impl Random {
    fn below(&self, limit: u64) -> u64 {
        let mut x = self.0.get();
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0.set(x);
        (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) % limit
    }
    /// Functions on one bus, with right bus numbers. `last` is the last number in use.
    fn bus(&self, depth: u8, last: &mut u8) -> Vec<Node> {
        let mut nodes: Vec<Node> = vec![];
        for _ in 0..1 + self.below(4) {
            let step = (self.below(6) * 8 + self.below(2)) as u8;
            if nodes.iter().any(|node| node.step == step) {
                continue;
            }
            if depth < 9 && *last < 200 && self.below(5) < 3 {
                *last += 1 + self.below(2) as u8;
                let first = *last;
                let below = self.bus(depth + 1, last);
                *last += self.below(2) as u8;
                nodes.push(bridge(step, [first, *last], below));
            } else {
                nodes.push(disk(step));
            }
        }
        nodes
    }
    /// Changes some bridges into something wrong.
    fn spoil(&self, nodes: &mut [Node]) {
        for node in nodes {
            if node.header == 1 && self.below(6) == 0 {
                match self.below(4) {
                    0 => node.buses[0] = self.below(256) as u8,
                    1 => node.buses[1] = self.below(256) as u8,
                    2 => node.buses = [self.below(12) as u8, self.below(12) as u8],
                    _ => node.header = self.below(4) as u8,
                }
            }
            self.spoil(&mut node.below);
        }
    }
}

/// The disks that may be reported, derived from the tree itself.
fn expected(nodes: &[Node], bus: u8, last: u8, steps: &[u8], out: &mut Vec<(PciPath, PciAddress)>) {
    let mut nodes: Vec<_> = nodes.iter().collect();
    nodes.sort_by_key(|node| node.step);
    for node in &nodes {
        let steps = [steps, &[node.step]].concat();
        if node.step & 7 != 0 && !nodes.iter().any(|other| other.step == node.step & !7) {
            continue;
        }
        if node.header == 0 && node.class == DISK && steps.len() <= MAX_PATH {
            out.push((path(&steps), at(bus, node.step)));
        }
        let [first, end] = node.buses;
        let alone = nodes.iter().all(|other| {
            other.step == node.step
                || !matches!(other.header, 1 | 2)
                || (other.step & 7 != 0 && !nodes.iter().any(|n| n.step == other.step & !7))
                || other.buses[1].max(other.buses[0]) < first
                || other.buses[0] > end
        });
        if node.header == 1 && bus < first && first <= end && end <= last && alone {
            expected(&node.below, first, end, &steps, out);
        }
    }
}

/// The path of every function in the tree, also of those that must not be found.
fn paths(nodes: &[Node], steps: &[u8], out: &mut Vec<PciPath>) {
    for node in nodes {
        let steps = [steps, &[node.step]].concat();
        out.extend(PciPath::new(&steps));
        paths(&node.below, &steps, out);
    }
}

#[test]
fn random_topologies_give_exactly_the_reachable_disks() {
    let (mut found_behind, mut refused_total, mut deepest) = (0, 0, 0);
    for seed in 1..=4000u64 {
        let random = Random(Cell::new(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1));
        let mut root = random.bus(0, &mut 0);
        if seed % 4 != 0 {
            random.spoil(&mut root);
        }
        let mut wanted = vec![];
        let last = if seed % 3 == 0 {
            random.below(12) as u8
        } else {
            255
        };
        expected(&root, 0, last, &[], &mut wanted);
        let (found, refused) = all_to(last, &root);
        assert_eq!(found, wanted, "seed {seed}: {root:?}");
        for (path, address) in &found {
            assert_eq!(
                resolve(&mut Model::new(root.clone()), last, path, DISK),
                Ok(*address)
            );
            found_behind += u32::from(address.bus != 0);
            deepest = deepest.max(path.steps().len());
        }
        let mut every = vec![];
        if seed % 8 < 2 {
            paths(&root, &[], &mut every);
        }
        for path in every {
            let resolved = resolve(&mut Model::new(root.clone()), last, &path, DISK).is_ok();
            assert_eq!(resolved, found.iter().any(|(other, _)| *other == path));
        }
        refused_total += refused;
    }
    let reached = (found_behind, refused_total, deepest);
    assert!(
        found_behind > 1000 && refused_total > 500 && deepest == MAX_PATH,
        "{reached:?}"
    );
}

/// Every read gives an unrelated value, also for the same register: the search ends, stays
/// within its limit and does not panic.
#[test]
fn a_configuration_space_that_changes_all_the_time_ends_the_search() {
    struct Noise(Random, u32);
    impl PciConfigAccess for Noise {
        fn read_u32(&mut self, _: PciAddress, offset: u8) -> Result<u32, ConfigError> {
            self.1 += 1;
            assert!(self.1 <= READ_LIMIT);
            Ok(match (offset, self.0.below(8)) {
                (0x08, 1..) => 0x0604_0000,
                (0x0c, 1..) => 0x0081_0000,
                (0x18, 1..) => (self.0.below(256) << 16 | self.0.below(40) << 8) as u32,
                _ => self.0.below(1 << 32) as u32,
            })
        }
        fn write_u32(&mut self, _: PciAddress, _: u8, _: u32) -> Result<(), ConfigError> {
            panic!("a write")
        }
        fn write_u16(&mut self, _: PciAddress, _: u8, _: u16) -> Result<(), ConfigError> {
            panic!("a write")
        }
    }
    for seed in 1..=20 {
        let mut noise = Noise(Random(Cell::new(seed)), 0);
        find(&mut noise, 255, DISK, |path, _| {
            assert!(!path.steps().is_empty())
        })
        .unwrap();
        let _ = resolve(&mut noise, 255, &path(&[8, 0, 0]), DISK);
    }
}

/// Bridges that claim nothing at first, and all the same buses when they are followed.
#[test]
fn bridges_that_change_their_buses_do_not_multiply_the_search() {
    struct Turning(std::collections::HashSet<(u8, u8, u8)>, u32);
    impl PciConfigAccess for Turning {
        fn read_u32(&mut self, address: PciAddress, offset: u8) -> Result<u32, ConfigError> {
            self.1 += 1;
            assert!(self.1 <= READ_LIMIT);
            let first = offset == 0x18
                && self
                    .0
                    .insert((address.bus, address.device, address.function));
            Ok(match offset {
                0x08 => 0x0604_0000,
                0x0c => 0x0081_0000,
                0x18 if !first => 0x00ff_0000 | u32::from(address.bus.saturating_add(1)) << 8,
                _ => 0,
            })
        }
        fn write_u32(&mut self, _: PciAddress, _: u8, _: u32) -> Result<(), ConfigError> {
            panic!("a write")
        }
        fn write_u16(&mut self, _: PciAddress, _: u8, _: u16) -> Result<(), ConfigError> {
            panic!("a write")
        }
    }
    let mut turning = Turning(Default::default(), 0);
    assert!(find(&mut turning, 255, DISK, |_, _| panic!("no disk")).unwrap() > 1000);
}

#[test]
fn only_one_visible_nvme_controller_is_a_target() {
    let other = |step, class| Node {
        class,
        ..disk(step)
    };
    let sata = || other(0xb8, [1, 6, 1]);
    let behind = |step, bus, below| bridge(step, [bus, bus], below);
    let only = |root: Vec<Node>| only_nvme(&mut Model::new(root), 255);
    // Any place, and other storage beside it changes nothing.
    assert_eq!(only(vec![disk(0x48), sata()]), Ok(path(&[0x48])));
    let port = behind(0xe0, 1, vec![disk(0)]);
    assert_eq!(only(vec![sata(), port.clone()]), Ok(path(&[0xe0, 0])));
    // SATA and virtio alone are no target.
    assert_eq!(only(vec![]), Err(NoTarget::Absent));
    assert_eq!(
        only(vec![sata(), other(0x28, [1, 0, 0])]),
        Err(NoTarget::Absent)
    );
    assert_eq!(
        only(vec![disk(0x48), port.clone()]),
        Err(NoTarget::Several(0))
    );
    // Also behind a bridge, a RAID controller can hide a disk.
    let raid = other(0, [1, 4, 0]);
    assert_eq!(
        only(vec![port.clone(), behind(0xe8, 2, vec![raid])]),
        Err(NoTarget::Raid)
    );
    let closed = bridge(0xe8, [0, 0], vec![]);
    assert_eq!(only(vec![closed.clone()]), Err(NoTarget::Absent));
    assert_eq!(
        only(vec![port.clone(), closed]),
        Err(NoTarget::Unvisited(1))
    );
    // A bus above those of root bus 0 belongs to another root.
    let far = |root| only_nvme(&mut Model::new(root), 1);
    let other_root = behind(0xe8, 2, vec![disk(0)]);
    assert_eq!(
        far(vec![disk(0x48), other_root.clone()]),
        Err(NoTarget::Several(1))
    );
    assert_eq!(far(vec![other_root]), Err(NoTarget::Unvisited(1)));
    // A bridge of another kind, such as CardBus, can hide a disk.
    let mut card = behind(0xe8, 2, vec![]);
    card.class = [6, 7, 0];
    assert_eq!(only(vec![disk(0x48), card]), Err(NoTarget::Unvisited(1)));
    // A failed read at any moment is never a target. Most places are empty and alike.
    let mut whole = Model::new(vec![port.clone()]);
    only_nvme(&mut whole, 255).unwrap();
    for read in (1..=1000).chain([whole.reads]) {
        let mut model = Model::new(vec![port.clone()]);
        model.fail_at = Some(read);
        let error = Err(NoTarget::Config(ConfigError::InvalidOffset));
        assert_eq!(only_nvme(&mut model, 255), error, "{read}");
    }
}

/// A disk on bus 9 that no bridge names, as behind a second root of the computer.
struct SecondRoot(Model);
impl PciConfigAccess for SecondRoot {
    fn read_u32(&mut self, address: PciAddress, offset: u8) -> Result<u32, ConfigError> {
        if (address.bus, address.device, address.function) != (9, 0, 0) {
            return self.0.read_u32(address, offset);
        }
        Model::new(vec![disk(0)]).read_u32(PciAddress { bus: 0, ..address }, offset)
    }
    fn write_u16(&mut self, _: PciAddress, _: u8, _: u16) -> Result<(), ConfigError> {
        panic!("nothing is written")
    }
    fn write_u32(&mut self, _: PciAddress, _: u8, _: u32) -> Result<(), ConfigError> {
        panic!("nothing is written")
    }
}

#[test]
fn a_disk_of_another_root_is_counted_and_never_chosen() {
    let with = |root| only_nvme(&mut SecondRoot(Model::new(root)), 255);
    assert_eq!(with(vec![]), Err(NoTarget::Elsewhere));
    assert_eq!(with(vec![disk(0x48)]), Err(NoTarget::Several(0)));
}
