//! Fixed lines in English for a person when the start cannot go on and no desktop can say why.

/// Draw `lines` at the top left, over what is there. Without a screen only the serial
/// line of the caller remains.
pub fn show(lines: &[&[u8]]) {
    const SCALE: usize = 2;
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
                    let _ = crate::framebuffer::write_pixels(x as u32, y as u32, &pixels);
                }
            }
        }
    }
}
