use super::*;
fn luminance(color: u32) -> f64 {
    let linear = |shift: u32| {
        let c = f64::from((color >> shift) & 255) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
}
fn ratio(a: u32, b: u32) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
#[test]
fn shell_text_and_lines_meet_wcag_on_orbitaal_surfaces() {
    // Header, lock/backdrop, panel, controls (unfocused, focused) and dock.
    let surfaces = [
        P.background,
        P.desktop_start,
        P.surface,
        RAISED,
        P.accent_soft,
        DOCK_BAR,
    ];
    for bg in surfaces {
        for text in [P.text, P.muted, opaque(dark::COLOR_DANGER)] {
            assert!(ratio(text, bg) >= 4.5, "text {text:06x} on {bg:06x}");
        }
        for line in [P.accent, DOCK_ICON, DOCK_MARKER] {
            assert!(ratio(line, bg) >= 3.0, "line {line:06x} on {bg:06x}");
        }
    }
}
