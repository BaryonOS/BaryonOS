//! What a frame shows, compared with the same text drawn directly by `ui/graphics` at
//! the place where it belongs. Host only.
#![allow(dead_code)]
use nieuw_os_graphics::{
    text::{Font, Size, Weight},
    Canvas, Rect,
};
use nieuw_os_table_editor::{
    editor::Editor,
    render::{Frame, Look},
};

pub const LOOK: Look = Look::DARK;
/// At scale 1: the line above the grid, a row, and the names of 256 rows at most.
pub const LINE: u32 = 36;
pub const ROW: u32 = 24;

pub fn font(scale: u32) -> Font {
    Font::new(Size::Small, Weight::Regular, scale == 2)
}
/// Ten digits and a margin of four.
pub fn column(scale: u32) -> u32 {
    font(scale).measure("0000000000") + 8 * scale
}
pub fn gutter(scale: u32) -> u32 {
    font(scale).measure("000") + 8 * scale
}
/// The size that shows exactly this many rows and columns.
pub fn size(rows: u32, columns: u32, scale: u32) -> (u32, u32) {
    let height = (LINE + ROW * (rows + 1)) * scale;
    (gutter(scale) + columns * column(scale), height)
}

#[derive(Clone, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub pixels: Vec<u32>,
}
impl core::fmt::Debug for Picture {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let light = |pixel: &u32| (pixel >> 8 & 255) as usize * 4 / 256;
        for row in self.pixels.chunks(self.width as usize) {
            let row: String = row.iter().map(|p| [' ', '.', 'o', '#'][light(p)]).collect();
            write!(f, "\n|{row}|")?;
        }
        Ok(())
    }
}
impl Picture {
    pub fn new(width: u32, height: u32, background: u32, draw: impl Fn(&mut Canvas<'_>)) -> Self {
        let mut pixels = vec![background; (width * height) as usize];
        let rect = Rect::new(0, 0, width, height);
        draw(&mut Canvas::new(rect, &mut pixels).unwrap());
        Self { width, pixels }
    }
    pub fn of(frame: &Frame<'_>, (width, height): (u32, u32)) -> Self {
        Self::new(width, height, LOOK.palette.surface, |canvas| {
            frame.draw(canvas, 0, &LOOK)
        })
    }
    pub fn at(&self, x: u32, y: u32) -> u32 {
        self.pixels[(y * self.width + x) as usize]
    }
    pub fn part(&self, x: u32, y: u32, width: u32, height: u32) -> Self {
        let place = |i| self.at(x + i % width, y + i / width);
        let pixels = (0..width * height).map(place).collect();
        Self { width, pixels }
    }
    /// Whether all four sides of `place` have the outline of the selected cell.
    pub fn outlined(&self, place: Rect) -> bool {
        let (x, y) = (place.x as u32, place.y as u32);
        let (right, bottom) = (x + place.width - 1, y + place.height - 1);
        let accent = |x, y| self.at(x, y) == LOOK.palette.accent;
        (x..=right).all(|at| accent(at, y) && accent(at, bottom))
            && (y..=bottom).all(|at| accent(x, at) && accent(right, at))
    }
}

/// The selected cell is completely in the window, and only that one is outlined.
pub fn assert_selected(editor: &Editor, (width, height): (u32, u32), scale: u32) {
    let frame = Frame::new(editor, width, height, scale);
    let picture = Picture::of(&frame, (width, height));
    let mut found = 0;
    for (at, place) in frame.cells() {
        assert!(place.x as u32 + place.width <= width, "{at:?} {place:?}");
        assert!(place.y as u32 + place.height <= height, "{at:?} {place:?}");
        assert_eq!(picture.outlined(place), at == editor.cursor(), "{at:?}");
        found += u32::from(at == editor.cursor());
    }
    assert_eq!(found, 1, "{:?} at {width}x{height}", editor.cursor());
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Left,
    Right,
}
/// Text that a cell must show.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub text: String,
    pub cut: bool,
    pub side: Side,
}
/// The inside of a cell as it is drawn, without the outline and the line below.
#[derive(Debug)]
pub struct Cell {
    picture: Picture,
    scale: u32,
}
impl PartialEq<Text> for Cell {
    fn eq(&self, text: &Text) -> bool {
        let (scale, font) = (self.scale, font(self.scale));
        let (width, height) = (column(scale), ROW * scale);
        // Selected cells and the header row have another background.
        let background = self.picture.pixels[0];
        let expected = Picture::new(width, height, background, |canvas| {
            let all = font.measure(&text.text) + u32::from(text.cut) * font.measure("…");
            let x = match text.side {
                Side::Left => 4 * scale,
                Side::Right => width - 4 * scale - all,
            };
            let y = ((height - font.height()) / 2) as i32;
            let color = LOOK.palette.text;
            canvas.text(x as i32, y, &text.text, font, color);
            if text.cut {
                let x = x + font.measure(&text.text);
                canvas.text(x as i32, y, "…", font, color);
            }
        });
        let inside = expected.part(3 * scale, 3 * scale, width - 6 * scale, height - 6 * scale);
        inside == self.picture
    }
}
/// The cell in a place of the grid, counted from the first one in view.
pub fn place(frame: &Frame<'_>, window: (u32, u32), scale: u32, row: u32, slot: u32) -> Cell {
    let (width, height) = (column(scale), ROW * scale);
    let (x, y) = (
        gutter(scale) + slot * width,
        (LINE + ROW * (row + 1)) * scale,
    );
    let edge = 3 * scale;
    Cell {
        picture: Picture::of(frame, window).part(
            x + edge,
            y + edge,
            width - 2 * edge,
            height - 2 * edge,
        ),
        scale,
    }
}
