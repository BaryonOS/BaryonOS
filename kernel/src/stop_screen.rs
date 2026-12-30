//! Fixed lines in English for a person when the computer stops and no desktop can say why.
use crate::framebuffer::{descriptor, write_pixels, MAX_PIXEL_SPAN};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

const SCALE: usize = 2;

/// Draw `lines` on an empty screen. The first text stays: it is the more precise one.
/// Without a screen only the serial line of the caller remains. This also runs while the
/// kernel fails: no lock, no allocation, no panic.
pub fn show(lines: &[&[u8]]) {
    static SHOWN: AtomicBool = AtomicBool::new(false);
    if SHOWN.swap(true, Relaxed) || write_pixels(0, 0, &[0]).is_err() {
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
