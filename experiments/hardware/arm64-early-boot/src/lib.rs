//! Device-tree-driven UART discovery for the AArch64 early-boot sign of life.
//!
//! The logic that parses the untrusted flattened device tree, validates a UART register
//! base and hands back a dereferenceable handle lives here, apart from the bare-metal
//! entry code, so it can be exercised by host `cargo test` with crafted device trees.
//!
//! The crate is `no_std` for the firmware target and `std` only under `cfg(test)`.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_op_in_unsafe_fn)]

pub mod fdt;
pub mod map;
pub mod screen;

/// Size of the PL011 register window that must be free of RAM and of our own memory.
const UART_WINDOW: u64 = 0x1000;

// PL011 register offsets.
const UART_DR: u64 = 0x00; // data register
const UART_FR: u64 = 0x18; // flag register; TXFF is bit 5
const UART_CR: u64 = 0x30; // control register
const UART_TXFF: u32 = 1 << 5;
const UART_CR_ENABLE: u32 = 0x301; // UARTEN | TXE | RXE

/// Most `/memory` ranges and candidate PL011 nodes kept while scanning; a tree with more
/// is refused (fail closed) rather than silently validated against a truncated picture.
const MAX_MEMORY_RANGES: usize = 8;
const MAX_UART_CANDIDATES: usize = 4;

fn overlaps(a: u64, a_end: u64, b: u64, b_end: u64) -> bool {
    a < b_end && b < a_end
}

/// The physical ranges a UART register window may not touch: this program's own image,
/// the device-tree blob, and every RAM range the tree describes in its `/memory` nodes.
pub struct Guard {
    image: (u64, u64),
    tree: (u64, u64),
    memory: [(u64, u64); MAX_MEMORY_RANGES],
    /// Number of valid `memory` entries, or `usize::MAX` when the tree overflowed the array
    /// (or a range overflowed): either way the guard then rejects every address.
    memory_len: usize,
}

impl Guard {
    fn rejects(&self, base: u64, end: u64) -> bool {
        if self.memory_len > MAX_MEMORY_RANGES {
            return true; // fail closed: we could not see all of RAM.
        }
        if overlaps(base, end, self.image.0, self.image.1)
            || overlaps(base, end, self.tree.0, self.tree.1)
        {
            return true;
        }
        self.memory[..self.memory_len]
            .iter()
            .any(|&(rb, re)| overlaps(base, end, rb, re))
    }
}

/// A validated PL011 UART register base. The only constructor, [`Uart::new`], checks every
/// invariant the SAFETY comments on the MMIO methods rely on, so a raw address can never
/// reach a volatile dereference without having been validated against the device tree.
#[derive(Clone, Copy)]
pub struct Uart(u64);

impl Uart {
    /// Validate `base` as a usable PL011 register block. Returns `None` for a null or
    /// misaligned base, a base whose `0x1000` window wraps the address space, or one that
    /// overlaps our image, the device tree, or any RAM range the tree describes.
    pub fn new(base: u64, guard: &Guard) -> Option<Uart> {
        if base == 0 || base % 4 != 0 {
            return None;
        }
        let end = base.checked_add(UART_WINDOW)?; // reject wraparound past the end of memory
        if guard.rejects(base, end) {
            return None;
        }
        Some(Uart(base))
    }

    pub fn base(&self) -> u64 {
        self.0
    }

    /// Enable the transmitter. Compiled for every target but only called on the firmware.
    pub fn init(&self) {
        // SAFETY: `self.0` is a PL011 register base validated by `Uart::new` (aligned, its
        // whole `0x1000` window outside our image, the tree and RAM); device MMIO write.
        unsafe { ((self.0 + UART_CR) as *mut u32).write_volatile(UART_CR_ENABLE) };
    }

    /// Transmit one byte, waiting a bounded number of spins for room in the FIFO so a wedged
    /// UART cannot wedge the boot.
    pub fn put(&self, byte: u8) {
        for _ in 0..1_000_000u32 {
            // SAFETY: as `init`; reads the PL011 flag register.
            let full = unsafe { ((self.0 + UART_FR) as *const u32).read_volatile() } & UART_TXFF;
            if full == 0 {
                break;
            }
        }
        // SAFETY: as `init`; writes the PL011 data register.
        unsafe { ((self.0 + UART_DR) as *mut u32).write_volatile(byte as u32) };
    }
}

/// What the device tree yields: a validated UART (`None` when the tree names no enabled,
/// identity-mapped PL011 whose register window validates against RAM, the image and the tree --
/// then the caller must stop silently, writing nowhere) and the PSCI conduit named by `/psci`
/// (`Some(true)` = `hvc`, `Some(false)` = `smc`, `None` = not stated).
pub struct Discovery {
    pub uart: Option<Uart>,
    pub hypervisor_call: Option<bool>,
}

/// Read the UART base and PSCI conduit from the untrusted device-tree `blob`. There is no
/// hardcoded fallback: a tree that names no usable PL011 yields `uart: None`, and the caller
/// must then stop without writing to any MMIO address (a guessed base only ever fits the
/// emulator; on real hardware it could be anything). `image` and `tree` are the physical ranges
/// this program and the blob occupy, kept clear of the chosen UART window.
///
/// Every access is bounds-checked by [`fdt`]; a malformed blob yields `uart: None` and never
/// panics. The walk is finite: the blob is at most `fdt::MAX_BLOB` (2 MiB) and every token is
/// visited once, so it cannot loop. It is not linear, though -- each property re-scans the
/// string block for its name -- so a maximal adversarial tree can take noticeably longer.
pub fn discover(blob: &[u8], image: (u64, u64), tree: (u64, u64)) -> Discovery {
    let mut memory = [(0u64, 0u64); MAX_MEMORY_RANGES];
    let mut memory_len = 0usize;
    let mut overflow = false;
    let mut candidates = [0u64; MAX_UART_CANDIDATES];
    let mut candidate_len = 0usize;
    let mut hypervisor_call: Option<bool> = None;

    let parsed = (|| -> Result<(), fdt::Error> {
        let tree = fdt::Fdt::new(blob)?;
        tree.visit(|node| {
            if node.depth == 1 && node.name == b"psci" {
                hypervisor_call = Some(node.property(b"method")? == Some(b"hvc\0"));
            }
            // RAM, so the chosen UART window may not fall inside it.
            if node.property(b"device_type")? == Some(b"memory\0") {
                let mut i = 0;
                while let Some((base, size)) = node.reg(i)? {
                    if size != 0 {
                        match base.checked_add(size) {
                            Some(end) if memory_len < MAX_MEMORY_RANGES => {
                                memory[memory_len] = (base, end);
                                memory_len += 1;
                            }
                            _ => overflow = true, // a range we cannot record; fail closed later.
                        }
                    }
                    i += 1;
                }
            }
            // Collect every enabled, identity-mapped PL011; a `status="disabled"` node is skipped.
            if candidate_len < MAX_UART_CANDIDATES
                && node.identity
                && node.property(b"status")? != Some(b"disabled\0")
                && node.compatible(b"arm,pl011")?
            {
                if let Some((base, _)) = node.reg(0)? {
                    candidates[candidate_len] = base;
                    candidate_len += 1;
                }
            }
            Ok(())
        })
    })();
    if parsed.is_err() {
        // The tree is refused as a whole: a walk that fails partway may have recorded a UART
        // candidate before reaching the `/memory` nodes that would reject it, so discard every
        // value gathered so far and fall back rather than validate against a partial view.
        candidate_len = 0;
        memory_len = 0;
        overflow = false;
        hypervisor_call = None;
    }

    let guard = Guard {
        image,
        tree,
        memory,
        memory_len: if overflow { usize::MAX } else { memory_len },
    };
    // The first tree-named UART that validates, or none at all: with no fallback, a tree that
    // names no usable PL011 leaves `uart: None` so the caller stops silently rather than writing
    // to a guessed address that only happens to fit the emulator.
    let uart = candidates[..candidate_len]
        .iter()
        .find_map(|&base| Uart::new(base, &guard));

    Discovery {
        uart,
        hypervisor_call,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAM_BASE: u64 = 0x4000_0000;
    const RAM_SIZE: u64 = 0x1000_0000;
    const REAL_UART: u64 = 0x0900_0000;
    // A second, non-default PL011 window well clear of RAM and the denylist.
    const OTHER_UART: u64 = 0x0904_0000;

    /// Minimal flattened-device-tree builder (Devicetree spec v0.4), enough to craft the
    /// trees the discovery logic must accept, reject or walk past. One `/memory` node and a
    /// flat list of child device nodes directly under the root.
    #[derive(Default)]
    struct Dtb {
        memory: Vec<(u64, u64)>,
        psci_method: Option<&'static [u8]>,
        nodes: Vec<Node>,
    }

    struct Node {
        name: &'static str,
        compatible: Option<&'static [u8]>,
        reg: Vec<(u64, u64)>,
        disabled: bool,
    }

    fn be32(v: u32) -> [u8; 4] {
        v.to_be_bytes()
    }

    impl Dtb {
        fn uart(mut self, name: &'static str, base: u64, disabled: bool) -> Self {
            self.nodes.push(Node {
                name,
                compatible: Some(b"arm,pl011\0"),
                reg: vec![(base, 0x1000)],
                disabled,
            });
            self
        }

        fn build(&self) -> Vec<u8> {
            // String block: unique, NUL-terminated property names; property -> offset.
            let mut strings: Vec<u8> = Vec::new();
            let off = |strings: &mut Vec<u8>, name: &[u8]| -> u32 {
                // Linear search keeps the builder tiny; the trees are small.
                let mut i = 0;
                while i < strings.len() {
                    let end = strings[i..].iter().position(|&b| b == 0).unwrap() + i;
                    if &strings[i..end] == name {
                        return i as u32;
                    }
                    i = end + 1;
                }
                let at = strings.len() as u32;
                strings.extend_from_slice(name);
                strings.push(0);
                at
            };

            let mut structure: Vec<u8> = Vec::new();
            let prop = |structure: &mut Vec<u8>, strings: &mut Vec<u8>, name: &[u8], val: &[u8]| {
                structure.extend_from_slice(&be32(3)); // FDT_PROP
                structure.extend_from_slice(&be32(val.len() as u32));
                structure.extend_from_slice(&be32(off(strings, name)));
                structure.extend_from_slice(val);
                while structure.len() % 4 != 0 {
                    structure.push(0);
                }
            };
            let begin = |structure: &mut Vec<u8>, name: &[u8]| {
                structure.extend_from_slice(&be32(1)); // FDT_BEGIN_NODE
                structure.extend_from_slice(name);
                structure.push(0);
                while structure.len() % 4 != 0 {
                    structure.push(0);
                }
            };
            let end_node = |structure: &mut Vec<u8>| structure.extend_from_slice(&be32(2));

            // Root.
            begin(&mut structure, b"");
            prop(&mut structure, &mut strings, b"#address-cells", &be32(2));
            prop(&mut structure, &mut strings, b"#size-cells", &be32(2));

            if let Some(method) = self.psci_method {
                begin(&mut structure, b"psci");
                prop(
                    &mut structure,
                    &mut strings,
                    b"compatible",
                    b"arm,psci-0.2\0",
                );
                prop(&mut structure, &mut strings, b"method", method);
                end_node(&mut structure);
            }

            if !self.memory.is_empty() {
                begin(&mut structure, b"memory@40000000");
                prop(&mut structure, &mut strings, b"device_type", b"memory\0");
                let mut reg = Vec::new();
                for &(base, size) in &self.memory {
                    reg.extend_from_slice(&base.to_be_bytes());
                    reg.extend_from_slice(&size.to_be_bytes());
                }
                prop(&mut structure, &mut strings, b"reg", &reg);
                end_node(&mut structure);
            }

            for node in &self.nodes {
                begin(&mut structure, node.name.as_bytes());
                if let Some(compatible) = node.compatible {
                    prop(&mut structure, &mut strings, b"compatible", compatible);
                }
                if !node.reg.is_empty() {
                    let mut reg = Vec::new();
                    for &(base, size) in &node.reg {
                        reg.extend_from_slice(&base.to_be_bytes());
                        reg.extend_from_slice(&size.to_be_bytes());
                    }
                    prop(&mut structure, &mut strings, b"reg", &reg);
                }
                if node.disabled {
                    prop(&mut structure, &mut strings, b"status", b"disabled\0");
                }
                end_node(&mut structure);
            }

            end_node(&mut structure); // close root
            structure.extend_from_slice(&be32(9)); // FDT_END

            // Header (40 bytes) + empty reservation block + structure + strings.
            let header_len = 40u32;
            let reserve_len = 16u32; // one terminating (0,0) entry
            let struct_off = header_len + reserve_len;
            let strings_off = struct_off + structure.len() as u32;
            let total = strings_off + strings.len() as u32;

            let mut blob = Vec::new();
            blob.extend_from_slice(&be32(0xd00d_feed)); // magic
            blob.extend_from_slice(&be32(total));
            blob.extend_from_slice(&be32(struct_off));
            blob.extend_from_slice(&be32(strings_off));
            blob.extend_from_slice(&be32(header_len)); // off_mem_rsvmap
            blob.extend_from_slice(&be32(17)); // version
            blob.extend_from_slice(&be32(16)); // last_comp_version
            blob.extend_from_slice(&be32(0)); // boot_cpuid_phys
            blob.extend_from_slice(&be32(strings.len() as u32));
            blob.extend_from_slice(&be32(structure.len() as u32));
            blob.extend_from_slice(&[0u8; 16]); // one empty reservation entry
            blob.extend_from_slice(&structure);
            blob.extend_from_slice(&strings);
            blob
        }
    }

    fn with_ram() -> Dtb {
        let mut dtb = Dtb::default();
        dtb.memory.push((RAM_BASE, RAM_SIZE));
        dtb
    }

    fn discover_base(blob: &[u8]) -> Option<u64> {
        discover(blob, (0, 0), (0, 0)).uart.map(|u| u.base())
    }

    #[test]
    fn selects_uart_node_from_tree() {
        let blob = with_ram().uart("pl011@9040000", OTHER_UART, false).build();
        assert_eq!(discover_base(&blob), Some(OTHER_UART));
    }

    #[test]
    fn skips_disabled_and_picks_the_enabled_node() {
        let blob = with_ram()
            .uart("pl011@a000000", 0x0a00_0000, true) // disabled: must be skipped
            .uart("pl011@9000000", REAL_UART, false)
            .build();
        assert_eq!(discover_base(&blob), Some(REAL_UART));
    }

    #[test]
    fn rejects_base_inside_ram_and_stops() {
        // A pl011 the tree places inside its own RAM must be refused, not dereferenced. It is the
        // only candidate and there is no fallback, so discovery yields no UART: the caller stops.
        let bad = RAM_BASE + 0x1000;
        let blob = with_ram().uart("pl011@bad", bad, false).build();
        assert_eq!(discover_base(&blob), None);
    }

    #[test]
    fn no_uart_node_means_no_uart() {
        // A well-formed tree with RAM but no serial node: discovery returns None (no fallback), so
        // the boot path writes no marker and stops silently rather than guessing an MMIO address.
        let blob = with_ram().build();
        assert_eq!(discover_base(&blob), None);
    }

    #[test]
    fn rejects_null_and_misaligned_bases() {
        let guard = Guard {
            image: (0, 0),
            tree: (0, 0),
            memory: [(0, 0); MAX_MEMORY_RANGES],
            memory_len: 0,
        };
        assert!(Uart::new(0, &guard).is_none());
        assert!(Uart::new(0x0900_0002, &guard).is_none());
        assert!(Uart::new(u64::MAX - 0x10, &guard).is_none()); // base + 0x1000 wraps
        assert!(Uart::new(REAL_UART, &guard).is_some());
    }

    #[test]
    fn picks_second_candidate_when_first_is_in_ram() {
        let blob = with_ram()
            .uart("pl011@bad", RAM_BASE + 0x2000, false) // valid node, but inside RAM
            .uart("pl011@9000000", REAL_UART, false)
            .build();
        assert_eq!(discover_base(&blob), Some(REAL_UART));
    }

    #[test]
    fn reads_the_psci_conduit() {
        let hvc = with_ram()
            .psci_hvc()
            .uart("pl011", REAL_UART, false)
            .build();
        assert_eq!(discover(&hvc, (0, 0), (0, 0)).hypervisor_call, Some(true));
        let smc = with_ram()
            .psci_smc()
            .uart("pl011", REAL_UART, false)
            .build();
        assert_eq!(discover(&smc, (0, 0), (0, 0)).hypervisor_call, Some(false));
    }

    #[test]
    fn malformed_trees_error_without_panicking() {
        // Every one of these must be refused as a whole and yield no UART (never a panic, never a
        // hang): a malformed tree gives the caller nothing to write to, so it stops silently.
        let good = with_ram().uart("pl011", OTHER_UART, false).build();
        let cases: Vec<Vec<u8>> = vec![
            Vec::new(),                      // empty
            vec![0u8; 4],                    // shorter than a header
            vec![0xff; 64],                  // bad magic
            good[..good.len() / 2].to_vec(), // truncated mid-tree
            {
                let mut b = good.clone();
                b[7] = b[7].wrapping_add(1); // totalsize longer than the blob
                b
            },
            {
                let mut b = good.clone();
                b[8..12].copy_from_slice(&be32(0xffff_ffff)); // struct offset out of bounds
                b
            },
        ];
        for case in cases {
            // No fallback: a refused tree yields no UART; the point is only that it returns.
            assert_eq!(discover_base(&case), None);
        }
    }

    #[test]
    fn partial_parse_before_failure_is_discarded() {
        // A valid pl011 at a non-default base, then a corrupted end token so the walk fails
        // only after that node has been seen. The candidate must be discarded, not used.
        let mut blob = Dtb::default()
            .uart("pl011@9040000", OTHER_UART, false)
            .build();
        let struct_off = u32::from_be_bytes([blob[8], blob[9], blob[10], blob[11]]) as usize;
        let struct_size = u32::from_be_bytes([blob[36], blob[37], blob[38], blob[39]]) as usize;
        let end = struct_off + struct_size - 4; // the FDT_END token
        blob[end..end + 4].copy_from_slice(&be32(5)); // not a valid FDT token
        assert_eq!(discover_base(&blob), None);
    }

    #[test]
    fn rejects_candidate_when_tree_claims_it_is_ram() {
        // A hostile tree marks the whole low range as RAM and names a pl011 inside it. The only
        // candidate overlaps RAM, so it is refused and no UART remains: fail closed, write nowhere.
        let mut dtb = Dtb::default();
        dtb.memory.push((0, 0x1_0000_0000));
        let blob = dtb.uart("pl011@9000000", REAL_UART, false).build();
        assert_eq!(discover_base(&blob), None);
    }

    impl Dtb {
        fn psci_hvc(mut self) -> Self {
            self.psci_method = Some(b"hvc\0");
            self
        }
        fn psci_smc(mut self) -> Self {
            self.psci_method = Some(b"smc\0");
            self
        }
    }
}
