//! Fixed lines in English for a person when the computer stops and no desktop can say why.
use crate::framebuffer::{descriptor, write_pixels, MAX_PIXEL_SPAN};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

const SCALE: usize = 2;
static SHOWN: AtomicBool = AtomicBool::new(false);

/// Draw `lines` on an empty screen. The first text stays: it is the more precise one.
/// Without a screen only the serial line of the caller remains. This also runs while the
/// kernel fails: no lock, no allocation, no panic.
pub fn show(lines: &[&[u8]]) {
    if !SHOWN.swap(true, Relaxed) {
        draw(lines);
    }
}

fn draw(lines: &[&[u8]]) {
    if write_pixels(0, 0, &[0]).is_err() {
        return;
    }
    // What is there can look like a desktop that still works, or show somebody's document.
    let (width, height) = (descriptor().width, descriptor().height);
    for y in 0..height {
        for x in (0..width).step_by(MAX_PIXEL_SPAN) {
            let black = [0; MAX_PIXEL_SPAN];
            let _ = write_pixels(x, y, &black[..black.len().min((width - x) as usize)]);
        }
    }
    for (row, line) in lines.iter().enumerate() {
        for (column, byte) in line.iter().enumerate() {
            for (y, bits) in ui_core::glyph(*byte).into_iter().enumerate() {
                let pixels: [u32; 6 * SCALE] = core::array::from_fn(|x| {
                    let lit = x / SCALE < 5 && bits >> (4 - x / SCALE) & 1 != 0;
                    u32::from(lit) * 0x00ff_ffff
                });
                for copy in 0..SCALE {
                    let x = 40 + column * pixels.len();
                    let y = 40 + row * 12 * SCALE + y * SCALE + copy;
                    let _ = write_pixels(x as u32, y as u32, &pixels);
                }
            }
        }
    }
}

/// The computer stays stopped after a failure with this code.
#[cfg(feature = "automatic-reset")]
pub fn stopped(code: &[u8]) {
    show(&[
        b"Baryon OS stopped because of a fault.",
        b"Switch the computer off and on again.",
        b"If this comes back, write down this code:",
        code,
    ]);
}

/// The last picture. It stays when the computer does not turn itself off, which not every
/// computer does. `works`: the caller turns it off next. Each step replaces the code of the
/// step before, but not the text of a failure.
#[cfg(feature = "acpi-s5-core")]
pub fn power_off(works: bool, code: core::fmt::Arguments<'_>) {
    static MINE: AtomicBool = AtomicBool::new(false);
    if SHOWN.swap(true, Relaxed) && !MINE.load(Relaxed) {
        return;
    }
    MINE.store(true, Relaxed);
    struct Line([u8; 48], usize);
    impl core::fmt::Write for Line {
        fn write_str(&mut self, text: &str) -> core::fmt::Result {
            for byte in text.bytes() {
                *self.0.get_mut(self.1).ok_or(core::fmt::Error)? = byte;
                self.1 += 1;
            }
            Ok(())
        }
    }
    let mut line = Line([0; 48], 0);
    // A code that is too long loses its end.
    let _ = core::fmt::Write::write_fmt(&mut line, code);
    let first: [&[u8]; 2] = if works {
        [
            b"Baryon OS is turning the computer off.",
            b"If this screen stays, write down this code:",
        ]
    } else {
        [
            b"Baryon OS cannot turn this computer off by itself.",
            b"Everything is closed. Write down this code:",
        ]
    };
    draw(&[
        first[0],
        first[1],
        &line.0[..line.1],
        b"Then hold the power button until the computer is off.",
    ]);
}
