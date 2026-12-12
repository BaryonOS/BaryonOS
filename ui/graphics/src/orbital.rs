//! Orbital v2 symbols. The source IDs in comments belong to the design system.
//! Regenerate with `python3 -B ui/graphics/scripts/generate_orbital.py`.
use crate::{Canvas, Rect};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
#[rustfmt::skip]
pub enum Symbol {
    Search, // zoeken
    Files, // bestanden
    Notes, // notities
    Settings, // instellingen
    Haven, // haven
    Device, // device
    Nas, // nas
    Versions, // versies
    Access, // toegang
    Internet, // internet
    Power, // power
    Lock, // lock
    Assistant, // assistent
    Minimize, // min
    Maximize, // max
    Close, // close
    Back, // back
    Forward, // fwd
    Add, // plus
    Check, // check
    Recent, // recent
    Desktop, // desk desktop
    Document, // doc note documents
    Image, // image fotos
    Download, // download downloads
    Trash, // trash
    Warning, // warn
    Drawing, // draw drawing
    List, // list
    Pdf, // pdf
    Location, // loc
    NoFiles, // nofiles
    Window, // window
    Chevron, // chev
    Projects, // coll
    Home, // huis
    Archive, // archief
    Browser, // web browser
    Clock, // klok
    Apps, // apps
    User, // user
    Accessibility, // a11y
    Calculator, // rekenmachine
    Music, // muziek
    Sheet, // sheet
    Dot, // dot
    Always, // altijd
    Camera, // camera
    Microphone, // microfoon
    EmptyFiles,
}

impl super::Icon {
    /// Resolve existing action identifiers without changing their wire values.
    pub fn symbol(self) -> Symbol {
        match self {
            Self::Folder => Symbol::Files,
            Self::Material => Symbol::Document,
            Self::Apps => Symbol::Apps,
            Self::Search => Symbol::Search,
            Self::Close => Symbol::Close,
            Self::Minimize => Symbol::Minimize,
            Self::Maximize => Symbol::Maximize,
            Self::Lock | Self::Shield => Symbol::Lock,
            Self::User | Self::Fingerprint => Symbol::User,
            Self::Key => Symbol::Access,
            Self::ChevronLeft => Symbol::Back,
            Self::ChevronRight => Symbol::Forward,
            Self::Check => Symbol::Check,
            Self::Settings => Symbol::Settings,
            Self::Power => Symbol::Power,
            Self::Add => Symbol::Add,
            Self::Refresh => Symbol::Versions,
            Self::Network => Symbol::Internet,
        }
    }
}

impl Canvas<'_> {
    /// Render a tinted design symbol in absolute coordinates, including its particle.
    pub fn symbol(&mut self, r: Rect, symbol: Symbol, color: u32) {
        const N: usize = Symbol::EmptyFiles as usize + 1;
        static ATLAS: &[u8; N * 48 * 48] = include_bytes!("../assets/orbital-icons.a8");
        let (masks, _) = ATLAS.as_chunks::<{ 48 * 48 }>();
        paint(self, r, color, &masks[symbol as usize]);
    }
}

// In a common integer grid a destination pixel spans 48 units, a source
// pixel spans size units. Every footprint has exactly 48 * 48 units of area.
fn spans(pixel: u32, size: u32) -> impl Iterator<Item = (usize, u32)> {
    let start = pixel * 48;
    let end = start + 48;
    (start / size..end.div_ceil(size)).map(move |i| {
        let overlap = end.min((i + 1) * size) - start.max(i * size);
        (i as usize, overlap)
    })
}

fn paint(c: &mut Canvas<'_>, r: Rect, color: u32, mask: &[u8; 48 * 48]) {
    if r.width == 0 || r.height == 0 || r.width > 256 || r.height > 256 || !r.intersects(c.bounds())
    {
        return;
    }

    let side = r.width.min(r.height);
    let ox = i64::from(r.x) + (i64::from(r.width) - i64::from(side)) / 2;
    let oy = i64::from(r.y) + (i64::from(r.height) - i64::from(side)) / 2;

    let b = c.bounds();
    let vx0 = ox.max(i64::from(b.x));
    let vy0 = oy.max(i64::from(b.y));
    let vx1 = (ox + i64::from(side)).min(i64::from(b.x) + i64::from(b.width));
    let vy1 = (oy + i64::from(side)).min(i64::from(b.y) + i64::from(b.height));

    for y in vy0..vy1 {
        for x in vx0..vx1 {
            let mut sum = 0;
            for (sy, h) in spans((y - oy) as u32, side) {
                for (sx, w) in spans((x - ox) as u32, side) {
                    sum += u32::from(mask[sy * 48 + sx]) * w * h;
                }
            }
            c.blend_pixel(x as i32, y as i32, color, ((sum + 1152) / 2304) as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_area_and_centering_even_at_extreme_origins() {
        for side in 1..=256 {
            for x in 0..side {
                let mut total = 0;
                for (i, w) in spans(x, side) {
                    assert!(i < 48 && w > 0);
                    total += w;
                }
                assert_eq!(total, 48);
            }
        }
        let mut pixels = [0; 9];
        let r = Rect::new(i32::MAX - 3, i32::MIN, 3, 3);
        let mut c = Canvas::new(r, &mut pixels).unwrap();
        paint(&mut c, Rect::new(r.x, r.y, 3, 1), 0xffffff, &[255; 2304]);
        paint(
            &mut c,
            Rect::new(r.x, r.y + 1, 257, 3),
            0xffffff,
            &[255; 2304],
        );
        assert_eq!(pixels, [0, 0xffffff, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn search_particle_and_antialiasing_survive_tiled_repaint() {
        for size in [16, 23, 24, 31, 48, 62] {
            let r = Rect::new(-8, -6, size, size);
            let mut full = [0; 62 * 62];
            Canvas::new(r, &mut full)
                .unwrap()
                .symbol(r, Symbol::Search, 0xffffff);
            let at = size * 19 / 24;
            assert!(full[(at * size + at) as usize] & 255 > 180);
            assert!(full.iter().any(|&v| v != 0 && v != 0xffffff));
            for x in [0, size / 2] {
                let width = if x == 0 { size / 2 } else { size - x };
                let tile = Rect::new(r.x + x as i32, r.y, width, size);
                let mut part = [0; 62 * 62];
                Canvas::new(tile, &mut part)
                    .unwrap()
                    .symbol(r, Symbol::Search, 0xffffff);
                for y in 0..size {
                    for dx in 0..width {
                        assert_eq!(
                            part[(y * width + dx) as usize],
                            full[(y * size + x + dx) as usize]
                        );
                    }
                }
            }
        }
    }
}
