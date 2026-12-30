//! A log on one screen, for a computer without a serial port (HW-INV, issue 2286).
//! It stands in columns, because no key works yet to turn a page.
use crate::glyph;

/// Characters of one column. Longer lines go on in the next row.
pub const COLUMN: usize = 48;
/// Lines above the log, over the whole width.
pub const HEADER: u32 = 3;
const CELL: u32 = 6;
const LINE: u32 = 9;
const MARGIN: u32 = 8;
/// Continued rows start with these.
const INDENT: usize = 2;

/// Places on a picture of this size, in one size of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    scale: u32,
    columns: u32,
    rows: u32,
}

impl Page {
    fn new(width: u32, height: u32, scale: u32) -> Option<Self> {
        let columns = width.saturating_sub(2 * MARGIN) / (Self::width() * scale);
        let rows = (height.saturating_sub(2 * MARGIN) / (LINE * scale)).saturating_sub(HEADER);
        (columns != 0 && rows != 0).then_some(Self {
            scale,
            columns,
            rows,
        })
    }

    const fn width() -> u32 {
        (COLUMN as u32 + 2) * CELL
    }

    /// The largest text that holds `count` rows. When none does, the smallest.
    /// `None`: not even the smallest text fits on the picture.
    pub fn fit(width: u32, height: u32, count: usize) -> Option<Self> {
        let mut page = Self::new(width, height, 1)?;
        for scale in 2..=(width / 640).clamp(1, 8) {
            match Self::new(width, height, scale) {
                Some(larger) if larger.capacity() >= count => page = larger,
                _ => break,
            }
        }
        Some(page)
    }

    pub const fn capacity(&self) -> usize {
        self.columns as usize * self.rows as usize
    }

    /// Draws a line of the header. `put` receives a place and whether it is text.
    pub fn header(&self, line: u32, text: &[u8], put: impl FnMut(u32, u32, bool)) {
        self.text(MARGIN, line, text, put);
    }

    /// Draws a row of the log; one that does not fit is left out.
    pub fn row(&self, index: usize, row: &Row<'_>, put: impl FnMut(u32, u32, bool)) {
        if index >= self.capacity() {
            return;
        }
        let (column, line) = (index as u32 / self.rows, index as u32 % self.rows);
        let indent = if row.continued { INDENT as u32 } else { 0 };
        let x = MARGIN + (column * Self::width() + indent * CELL) * self.scale;
        self.text(x, HEADER + line, row.text, put);
    }

    fn text(&self, x: u32, line: u32, text: &[u8], mut put: impl FnMut(u32, u32, bool)) {
        let y = MARGIN + line * LINE * self.scale;
        for (index, byte) in text.iter().enumerate() {
            let x = x + index as u32 * CELL * self.scale;
            for (row, bits) in glyph(*byte).into_iter().enumerate() {
                for column in 0..5 {
                    let lit = bits >> (4 - column) & 1 != 0;
                    for place in 0..self.scale * self.scale {
                        put(
                            x + column * self.scale + place % self.scale,
                            y + row as u32 * self.scale + place / self.scale,
                            lit,
                        );
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row<'a> {
    pub text: &'a [u8],
    pub continued: bool,
}

/// The rows of a log. A carriage return and an unfinished last line count as usual text.
pub fn rows(log: &[u8]) -> impl Iterator<Item = Row<'_>> {
    log.strip_suffix(b"\n")
        .unwrap_or(log)
        .split(|byte| *byte == b'\n')
        .flat_map(|line| {
            let (first, rest) = line.split_at(line.len().min(COLUMN));
            core::iter::once(Row {
                text: first,
                continued: false,
            })
            .chain(rest.chunks(COLUMN - INDENT).map(|text| Row {
                text,
                continued: true,
            }))
        })
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{format, string::String, vec, vec::Vec};

    /// A picture that refuses a second pixel on one place and any outside itself.
    struct Canvas {
        width: u32,
        height: u32,
        pixels: Vec<Option<bool>>,
    }

    impl Canvas {
        fn new(width: u32, height: u32) -> Self {
            let pixels = vec![None; (width * height) as usize];
            Self {
                width,
                height,
                pixels,
            }
        }
        fn put(&mut self, x: u32, y: u32, lit: bool) {
            assert!(x < self.width && y < self.height, "{x},{y}");
            let place = &mut self.pixels[(y * self.width + x) as usize];
            assert_eq!(*place, None, "drawn twice at {x},{y}");
            *place = Some(lit);
        }
        /// Reads back what stands at a row, from the pixels alone.
        fn read(&self, page: &Page, index: usize, length: usize, indent: usize) -> String {
            let scale = page.scale;
            let (column, line) = (index as u32 / page.rows, index as u32 % page.rows);
            (0..length as u32)
                .map(|at| {
                    let x = MARGIN
                        + (column * Page::width() + (indent as u32 + at) * CELL) * scale
                        + scale / 2;
                    let y = MARGIN + (HEADER + line) * LINE * scale + scale / 2;
                    let bits: [u8; 7] = core::array::from_fn(|row| {
                        (0..5).fold(0, |bits, column| {
                            let place = (y + row as u32 * scale) * self.width + x + column * scale;
                            bits << 1 | u8::from(self.pixels[place as usize] == Some(true))
                        })
                    });
                    (b' '..=b'~')
                        .find(|byte| glyph(*byte) == bits)
                        .map_or('?', char::from)
                })
                .collect()
        }
    }

    #[test]
    fn every_line_can_be_read_back_from_the_pixels() {
        let line = |n: usize| format!("HWINV:PCI:0000:{n:02X}:1F.7:8086:7AD0:0C:03:30:11");
        for (width, height) in [
            (640, 480),
            (800, 600),
            (1280, 800),
            (1366, 768),
            (1920, 1080),
            (2560, 1440),
            (3840, 2160),
        ] {
            for count in [1, 40, 90] {
                let page = Page::fit(width, height, count).unwrap();
                assert!(page.capacity() >= count, "{width}x{height} {count}");
                let mut canvas = Canvas::new(width, height);
                for n in 0..count {
                    let text = line(n);
                    let row = rows(text.as_bytes()).next().unwrap();
                    page.row(n, &row, |x, y, lit| canvas.put(x, y, lit));
                }
                for n in 0..count {
                    let text = line(n);
                    assert_eq!(canvas.read(&page, n, text.len(), 0), text);
                }
            }
        }
    }

    #[test]
    fn long_lines_go_on_without_a_loss() {
        for length in [0, 1, COLUMN, COLUMN + 1, 2 * COLUMN, 500] {
            let line: Vec<u8> = (0..length).map(|n| b'A' + (n % 26) as u8).collect();
            let log = [&line[..], b"\nNEXT\n"].concat();
            let found: Vec<_> = rows(&log).collect();
            let (last, own) = found.split_last().unwrap();
            assert_eq!((last.text, last.continued), (&b"NEXT"[..], false));
            let mut joined = Vec::new();
            for (index, row) in own.iter().enumerate() {
                assert_eq!(row.continued, index > 0);
                assert!(row.text.len() + if row.continued { INDENT } else { 0 } <= COLUMN);
                joined.extend_from_slice(row.text);
            }
            assert_eq!(joined, line);
        }
        assert_eq!(rows(b"OPEN").count(), 1);
    }

    #[test]
    fn text_shrinks_for_a_long_log_and_never_leaves_the_picture() {
        let short = Page::fit(1920, 1080, 10).unwrap();
        let long = Page::fit(1920, 1080, 200).unwrap();
        assert!(short.scale > long.scale && long.capacity() >= 200);
        let page = Page::fit(800, 600, usize::MAX).unwrap();
        assert_eq!(page.scale, 1);
        let mut canvas = Canvas::new(800, 600);
        let row = Row {
            text: &[b'8'; COLUMN - INDENT],
            continued: true,
        };
        for index in 0..page.capacity() + 9 {
            page.row(index, &row, |x, y, lit| canvas.put(x, y, lit));
        }
        for (width, height) in [(0, 0), (100, 600), (800, 40), (u32::MAX, 0)] {
            assert_eq!(Page::fit(width, height, 1), None);
        }
        assert!(Page::fit(16384, 16384, 1).unwrap().scale == 8);
    }
}
