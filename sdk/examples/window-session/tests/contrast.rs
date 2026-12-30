//! WCAG 2.x contrast of main's trusted dock/header roles with the Veld
//! additions, measured against backgrounds sampled from the actual raster.
use nieuw_os_graphics::{theme, Rect};
use nieuw_os_window_session::scene::{Scene, HEADER_TEXT, MAX_PIXELS};
use nieuw_os_window_session::shell::{DOCK_ACCENT, DOCK_ICON, DOCK_MARKER, DOCK_TEXT};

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
fn contrast(a: u32, b: u32) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn light_shell_text_and_focus_meet_contrast_on_each_trusted_surface() {
    use nieuw_os_graphics::blend;
    use nieuw_os_window_session::shell::Chrome;
    let k = Chrome::LIGHT;
    let p = k.palette;
    for bg in [
        p.background,
        p.desktop_start,
        p.surface,
        k.raised,
        p.accent_soft,
    ] {
        for ink in [p.text, p.muted, k.danger] {
            assert!(contrast(ink, bg) >= 4.5, "shell {ink:06x} on {bg:06x}");
        }
        assert!(contrast(p.accent, bg) >= 3.0);
    }
    let focus = |bg| blend(k.mist, bg, (k.mist >> 24) as u8);
    for bg in [
        k.dock_bar,
        focus(k.dock_bar),
        k.dock_hover,
        k.title_bar,
        focus(k.title_bar),
        k.title_pressed,
    ] {
        for ink in [k.dock_text, k.dock_icon, k.dock_accent] {
            assert!(contrast(ink, bg) >= 4.5, "Horizon {ink:06x} on {bg:06x}");
        }
        assert!(contrast(k.dock_marker, bg) >= 3.0);
    }
}

#[test]
fn dock_and_header_roles_meet_wcag_on_the_actual_dark_desktop() {
    let backing = vec![0; MAX_PIXELS];
    for (w, h, s) in [(1280, 720, 1), (1920, 1080, 2), (800, 500, 1)] {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        scene.shell.hidden[1] = true;
        let hover = scene.task_button(1);
        scene.pointer = (
            (hover.x + hover.width as i32 - 8) as u32,
            (hover.y + 4) as u32,
        );
        assert_eq!(scene.hovered_task(), Some(1));
        let mut pixels = vec![0; (w * h) as usize];
        scene
            .render_reference(Rect::new(0, 0, w, h), &mut pixels, &backing)
            .unwrap();
        let at = |x: i32, y: i32| pixels[(y as u32 * w + x as u32) as usize];
        let active = scene.task_button(0);
        let bar = at(
            scene.dock().x + 32 * s as i32,
            scene.dock().y + 4 * s as i32,
        );
        let hovered = at(hover.x + 6 * s as i32, hover.y + 16 * s as i32);
        let focused = at(active.x + 6 * s as i32, active.y + 16 * s as i32);
        let header = at(4, 4);
        // The sampled pixels are the real dock/header, not the wallpaper.
        assert_ne!(bar, hovered);
        assert_ne!(bar, focused);
        for background in [bar, hovered, focused] {
            assert!(
                contrast(DOCK_TEXT, background) >= 4.5,
                "text {background:06x}"
            );
            // Icons, minimized marker and focus underline: non-text 3:1.
            for role in [DOCK_ICON, DOCK_MARKER, DOCK_ACCENT] {
                assert!(
                    contrast(role, background) >= 3.0,
                    "{role:06x} on {background:06x}"
                );
            }
        }
        // The minimized marker is actually painted on the hovered button.
        let marker = at(hover.x + hover.width as i32 / 2, hover.y + 29 * s as i32);
        assert_eq!(marker, DOCK_MARKER);
        assert_eq!(
            at(active.x + active.width as i32 / 2, scene.dock().y),
            DOCK_ACCENT
        );
        assert!(contrast(DOCK_ACCENT, focused) >= 4.5);
        assert!(contrast(DOCK_ICON, bar) >= 4.5);
        // Veld text inside main's header (notice/placeholder/move hint).
        assert!(contrast(HEADER_TEXT, header) >= 4.5);
        // Shared shell roles also hold over the darker header itself.
        for role in [theme::SHELL_TEXT, theme::SHELL_MUTED] {
            assert!(contrast(role, header) >= 4.5);
        }

        // Showing the desktop hides Files without minimizing it.
        use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
        let key = KeyboardEvent {
            key: PhysicalKey::D,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers {
                left_super: true,
                ..Default::default()
            },
        };
        assert!(scene.shell.key(key, w, h, s).changed);
        scene
            .render_reference(Rect::new(0, 0, w, h), &mut pixels, &backing)
            .unwrap();
        let at = |x: i32, y: i32| pixels[(y as u32 * w + x as u32) as usize];
        let marker = |b: Rect| at(b.x + b.width as i32 / 2, b.y + 29 * s as i32);
        assert_ne!(marker(active), DOCK_MARKER);
        assert_eq!(marker(hover), DOCK_MARKER);
        assert_ne!(
            at(active.x + active.width as i32 / 2, scene.dock().y),
            DOCK_ACCENT
        );
    }
}
