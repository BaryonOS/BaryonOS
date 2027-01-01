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

/// Whether the last pictures may be drawn: not over the text of a failure.
#[cfg(feature = "acpi-s5-core")]
fn last() -> bool {
    static MINE: AtomicBool = AtomicBool::new(false);
    if SHOWN.swap(true, Relaxed) && !MINE.load(Relaxed) {
        return false;
    }
    MINE.store(true, Relaxed);
    true
}

/// The computer waits for its disk, up to a minute. Someone who turns it off earlier disturbs
/// what the disk is saving, so this page says to wait. It asks for two minutes, so that nobody
/// cuts the power just before the end.
#[cfg(all(feature = "acpi-s5-core", feature = "native-window-session-net"))]
pub fn stopping_disk(restart: bool) {
    if last() {
        draw(&[
            if restart {
                b"Baryon OS is restarting the computer."
            } else {
                b"Baryon OS is turning the computer off."
            },
            b"The disk is saving its data. Wait two minutes.",
            b"If this screen is still here then, write down this code:",
            b"P0 STOPPING THE DISK",
            b"After that, hold the power button until the computer is off.",
        ]);
    }
}

/// The last picture. It stays when the computer does not turn itself off, which not every
/// computer does. `works`: the caller turns it off next. Each step replaces the code of the
/// step before, but not the text of a failure.
#[cfg(feature = "acpi-s5-core")]
pub fn power_off(works: bool, code: core::fmt::Arguments<'_>) {
    if !last() {
        return;
    }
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
            b"Write down this code:",
        ]
    };
    draw(&[
        first[0],
        first[1],
        &line.0[..line.1],
        b"Then hold the power button until the computer is off.",
    ]);
}
