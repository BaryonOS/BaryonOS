//! The picture memory an earlier boot stage left behind, as a `simple-framebuffer` node.
//!
//! Only pixels are written. Starting frames, clocks, power and panel commands stay with the
//! hardware: a display that already repeats its picture can be corrupted by a second sender.

use crate::{fdt, overlaps};

const MAX_RANGES: usize = 32;
/// The smallest cache line the architecture permits.
const LINE: u64 = 16;
const SIDES: core::ops::RangeInclusive<u32> = 320..=8192;

/// A validated 32-bit picture buffer. [`Screen::find`] is the only constructor, so every field
/// satisfies what the SAFETY comment in `Screen::dot` relies on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    base: u64,
    stride: u64,
    width: u64,
    height: u64,
}

/// Physical ranges named by the tree. One that no longer fits is dropped: `holds` then only
/// becomes stricter.
struct Ranges([(u64, u64); MAX_RANGES], usize);

impl Ranges {
    fn add(&mut self, node: &fdt::Node) -> Result<(), fdt::Error> {
        let mut i = 0;
        while let Some((base, size)) = node.reg(i)? {
            if let (Some(end), Some(slot)) = (base.checked_add(size), self.0.get_mut(self.1)) {
                *slot = (base, end);
                self.1 += 1;
            }
            i += 1;
        }
        Ok(())
    }

    fn holds(&self, base: u64, end: u64) -> bool {
        self.0[..self.1]
            .iter()
            .any(|&(from, to)| from <= base && end <= to)
    }
}

impl Screen {
    /// The single enabled framebuffer in the untrusted tree, or `None` for anything unexpected:
    /// more than one, another pixel format, sizes that do not fit its own range, or a range that
    /// touches this program or the tree, or is not wholly inside one reserved region of RAM.
    // shortcut: picture memory outside RAM is refused too; accept it once a board needs it.
    ///
    /// # Safety
    /// The drawing methods write to the address this returns. `blob` must be the tree handed over
    /// for the machine this runs on, with physical addresses in use (MMU off or an identity map), and `image` and
    /// `tree` the ranges this program and the blob really occupy. The checks here bound what a
    /// wrong tree can do; they cannot know whether the memory it names exists.
    pub unsafe fn find(blob: &[u8], image: (u64, u64), tree: (u64, u64)) -> Option<Screen> {
        let mut ram = Ranges([(0, 0); MAX_RANGES], 0);
        let mut reserved = Ranges([(0, 0); MAX_RANGES], 0);
        let mut parent: &[u8] = b"";
        let (mut found, mut count) = (None, 0u32);
        fdt::Fdt::new(blob)
            .and_then(|parsed| {
                parsed.visit(|node| {
                    if node.depth == 1 {
                        parent = node.name;
                    }
                    // `/chosen` is no bus: the framebuffer binding puts CPU addresses there
                    // without requiring `ranges`.
                    let chosen = node.depth == 2 && parent == b"chosen";
                    // "reserved" and "fail" mean that somebody else owns it or that it is broken.
                    let available =
                        matches!(node.property(b"status")?, None | Some(b"okay\0" | b"ok\0"));
                    if !(node.identity || chosen) || !available {
                        return Ok(());
                    }
                    if node.property(b"device_type")? == Some(b"memory\0") {
                        ram.add(node)?;
                    }
                    if node.depth == 2 && parent == b"reserved-memory" {
                        reserved.add(node)?;
                    }
                    if node.compatible(b"simple-framebuffer")? {
                        count += 1;
                        found = Self::read(node)?;
                    }
                    Ok(())
                })
            })
            .ok()?;
        let (screen, end) = found.filter(|_| count == 1)?;
        let covered = ram.holds(screen.base, end) && reserved.holds(screen.base, end);
        let clear = !overlaps(screen.base, end, image.0, image.1)
            && !overlaps(screen.base, end, tree.0, tree.1);
        (covered && clear).then_some(screen)
    }

    /// The buffer a node describes and the end of its pixels, when its numbers fit together.
    fn read(node: &fdt::Node) -> Result<Option<(Screen, u64)>, fdt::Error> {
        let Some((base, size)) = node.reg(0)? else {
            return Ok(None);
        };
        let (width, height) = (
            node.cell_count(b"width", 0)?,
            node.cell_count(b"height", 0)?,
        );
        let stride = node.cell_count(b"stride", 0)?;
        let format = node.property(b"format")?;
        let fits = SIDES.contains(&width)
            && SIDES.contains(&height)
            && stride % 4 == 0
            && stride >= width * 4
            && base != 0
            && base % 4 == 0
            && (format == Some(b"a8r8g8b8\0") || format == Some(b"x8r8g8b8\0"));
        let (stride, height) = (u64::from(stride), u64::from(height));
        let end = base.checked_add(stride * height);
        Ok(end.filter(|_| fits && stride * height <= size).map(|end| {
            let width = u64::from(width);
            (
                Screen {
                    base,
                    stride,
                    width,
                    height,
                },
                end,
            )
        }))
    }

    /// The first byte of the picture and the one after its last.
    pub fn range(&self) -> (u64, u64) {
        (self.base, self.base + self.stride * self.height)
    }

    /// An address in every cache line that holds a part of the picture.
    pub fn lines(&self) -> impl Iterator<Item = u64> {
        let (_, end) = self.range();
        (self.base & !(LINE - 1)..end).step_by(LINE as usize)
    }

    fn dot(&self, x: u64, y: u64, colour: u32) {
        if x < self.width && y < self.height {
            let at = self.base + y * self.stride + x * 4;
            // SAFETY: `find` checked that the buffer is aligned, lies in one reserved region of RAM and
            // is clear of this program and the tree; x and y are inside it. Only the firmware
            // calls this, with physical addresses (MMU off or an identity map).
            unsafe { (at as *mut u32).write_volatile(colour) };
        }
    }

    /// Fill a rectangle; the part outside the screen is skipped.
    pub fn block(&self, x: u64, y: u64, width: u64, height: u64, colour: u32) {
        for row in y..y.saturating_add(height).min(self.height) {
            for column in x..x.saturating_add(width).min(self.width) {
                self.dot(column, row, colour);
            }
        }
    }

    /// The sign of life: a dark ground with one light line across the middle third.
    pub fn sign_of_life(&self) {
        self.block(0, 0, self.width, self.height, 0xFF09_0B12);
        self.block(
            self.width / 3,
            self.height / 2,
            self.width / 3,
            8,
            0xFFD7_DCE3,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMAGE: (u64, u64) = (0x4008_0000, 0x4010_0000);
    const TREE: (u64, u64) = (0x4800_0000, 0x4801_0000);
    const BASE: u64 = 0x4C00_0000;
    const NAMES: &[u8] = b"#address-cells\0#size-cells\0ranges\0reg\0compatible\0width\0height\0stride\0format\0status\0device_type\0";

    #[derive(Default)]
    struct Tree(Vec<u8>);

    impl Tree {
        fn words(mut self, words: &[u32]) -> Self {
            self.0.extend(words.iter().flat_map(|w| w.to_be_bytes()));
            self
        }
        fn bytes(mut self, bytes: &[u8]) -> Self {
            self.0.extend(bytes);
            self.0.resize(self.0.len().next_multiple_of(4), 0);
            self
        }
        fn open(self, name: &str) -> Self {
            self.words(&[1]).bytes(format!("{name}\0").as_bytes())
        }
        fn close(self) -> Self {
            self.words(&[2])
        }
        fn prop(self, name: &str, value: &[u8]) -> Self {
            let key = format!("{name}\0");
            let at = NAMES
                .windows(key.len())
                .position(|w| w == key.as_bytes())
                .unwrap();
            self.words(&[3, value.len() as u32, at as u32]).bytes(value)
        }
        fn cell(self, name: &str, value: u32) -> Self {
            self.prop(name, &value.to_be_bytes())
        }
        fn reg(self, base: u64, size: u64) -> Self {
            self.prop("reg", &[base.to_be_bytes(), size.to_be_bytes()].concat())
        }
        fn bare() -> Self {
            Self::default()
                .open("")
                .cell("#address-cells", 2)
                .cell("#size-cells", 2)
        }
        fn memory(self, base: u64, size: u64) -> Self {
            let node = self.open("memory").prop("device_type", b"memory\0");
            node.reg(base, size).close()
        }
        fn root() -> Self {
            Self::bare().memory(0x4000_0000, 0x1000_0000)
        }
        fn reserve(self, base: u64, size: u64) -> Self {
            self.open("reserved-memory")
                .cell("#address-cells", 2)
                .cell("#size-cells", 2)
                .prop("ranges", b"")
                .open("picture")
                .reg(base, size)
                .close()
                .close()
        }
        fn screen(self, f: &Node) -> Self {
            let node = self
                .open("framebuffer")
                .prop("compatible", b"simple-framebuffer\0");
            let node = node
                .reg(f.base, f.size)
                .cell("width", f.width)
                .cell("height", f.height);
            let node = node.cell("stride", f.stride).prop("format", f.format);
            node.prop("status", f.status).close()
        }
        fn find(self) -> Option<Screen> {
            let body = self.close().words(&[9]).0;
            let (at, strings) = (56u32, 56 + body.len() as u32);
            let total = strings + NAMES.len() as u32;
            let head = [
                fdt::MAGIC,
                total,
                at,
                strings,
                40,
                17,
                16,
                0,
                NAMES.len() as u32,
                body.len() as u32,
            ];
            let blob = [
                Tree::default().words(&head).words(&[0; 4]).0,
                body,
                NAMES.to_vec(),
            ]
            .concat();
            // SAFETY: these tests only compare the result; nothing is drawn through it.
            unsafe { Screen::find(&blob, IMAGE, TREE) }
        }
    }

    #[derive(Clone, Copy)]
    struct Node {
        base: u64,
        size: u64,
        width: u32,
        height: u32,
        stride: u32,
        format: &'static [u8],
        status: &'static [u8],
    }

    const GOOD: Node = Node {
        base: BASE,
        size: 0x20_0000,
        width: 640,
        height: 480,
        stride: 2624,
        format: b"a8r8g8b8\0",
        status: b"okay\0",
    };

    fn find(node: Node) -> Option<Screen> {
        Tree::root().reserve(BASE, 0x20_0000).screen(&node).find()
    }

    #[test]
    fn accepts_a_reserved_buffer_in_either_order() {
        let want = Some(Screen {
            base: BASE,
            stride: 2624,
            width: 640,
            height: 480,
        });
        assert_eq!(find(GOOD), want);
        let other = Tree::root().screen(&GOOD).reserve(BASE, 0x20_0000).find();
        assert_eq!(other, want);
    }

    #[test]
    fn accepts_a_framebuffer_under_chosen_but_not_behind_a_bus() {
        for (parent, accepted) in [("chosen", true), ("soc", false)] {
            let tree = Tree::root().reserve(BASE, 0x20_0000).open(parent);
            let tree = tree.cell("#address-cells", 2).cell("#size-cells", 2);
            assert_eq!(tree.screen(&GOOD).close().find().is_some(), accepted);
        }
    }

    #[test]
    fn refuses_a_screen_that_is_not_available() {
        for status in ["disabled\0", "reserved\0", "fail\0", "fail-sss\0", ""] {
            let status = status.as_bytes();
            assert_eq!(find(Node { status, ..GOOD }), None);
        }
        let status = b"ok\0";
        assert!(find(Node { status, ..GOOD }).is_some());
    }

    #[test]
    fn refuses_memory_outside_ram() {
        for tree in [
            Tree::bare(),
            Tree::bare().memory(0x4000_0000, 0x0C00_0000),
            Tree::bare().memory(BASE, 2624 * 480 - 4),
        ] {
            let tree = tree.reserve(BASE, 0x20_0000).screen(&GOOD);
            assert_eq!(tree.find(), None);
        }
    }

    #[test]
    fn visits_every_cache_line_of_an_unaligned_buffer() {
        let screen = Screen {
            base: 0x4C00_000C,
            stride: 1284,
            width: 321,
            height: 334,
        };
        let last = screen.base + 1284 * 334 - 1;
        for size in [16, 64, 128] {
            let mut lines: Vec<u64> = screen.lines().map(|at| at / size).collect();
            lines.dedup();
            assert!(lines.into_iter().eq(screen.base / size..=last / size));
        }
    }

    #[test]
    fn refuses_numbers_that_do_not_fit() {
        for bad in [
            Node {
                size: 2624 * 480 - 1,
                ..GOOD
            },
            Node {
                stride: 2556,
                ..GOOD
            },
            Node {
                stride: 2626,
                ..GOOD
            },
            Node {
                stride: u32::MAX - 3,
                ..GOOD
            },
            Node { width: 0, ..GOOD },
            Node {
                height: 8193,
                ..GOOD
            },
            Node {
                base: BASE + 2,
                ..GOOD
            },
            Node {
                base: u64::MAX - 3,
                ..GOOD
            },
            Node {
                format: b"r5g6b5\0",
                ..GOOD
            },
        ] {
            assert_eq!(find(bad), None);
        }
    }

    #[test]
    fn refuses_memory_that_is_not_set_aside() {
        assert_eq!(Tree::root().screen(&GOOD).find(), None);
        assert_eq!(
            Tree::root()
                .reserve(BASE, 2624 * 480 - 4)
                .screen(&GOOD)
                .find(),
            None
        );
        assert_eq!(
            Tree::root()
                .reserve(BASE + 4, 0x20_0000)
                .screen(&GOOD)
                .find(),
            None
        );
    }

    #[test]
    fn refuses_our_own_memory_and_two_screens() {
        for base in [IMAGE.0, TREE.0 - 0x1000] {
            let tree = Tree::root().reserve(0x4000_0000, 0x1000_0000);
            assert_eq!(tree.screen(&Node { base, ..GOOD }).find(), None);
        }
        let two = Tree::root()
            .reserve(BASE, 0x20_0000)
            .screen(&GOOD)
            .screen(&GOOD);
        assert_eq!(two.find(), None);
    }

    #[test]
    fn draws_only_inside_the_visible_picture() {
        let mut memory = vec![0u32; 700 * 482];
        let at = memory[700..].as_mut_ptr() as u64;
        let screen = Screen {
            base: at,
            stride: 2800,
            width: 640,
            height: 480,
        };
        screen.sign_of_life();
        screen.block(630, 470, u64::MAX, u64::MAX, 1);
        for (i, &pixel) in memory.iter().enumerate() {
            let inside = (1..=480).contains(&(i / 700)) && i % 700 < 640;
            assert_eq!(pixel != 0, inside, "word {i}");
        }
        assert_eq!(memory[700 * 241 + 320], 0xFFD7_DCE3);
    }
}
