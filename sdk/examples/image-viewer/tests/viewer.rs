use nieuw_os_image_codec::{Cancellation, Format, Image, Limits, Orientation, Pixels};
use nieuw_os_image_viewer::{Command, Error, Failure, Selection, State, Viewer, Zoom};
use nieuw_os_input_core::{CancelReason, Event};
use nieuw_os_surface_protocol::{Geometry, Rectangle};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, MouseButtons, MouseEvent, PhysicalKey};

const PNG: &[u8] = include_bytes!("../../../../services/image-codec/fixtures/alpha.png");
const JPEG: &[u8] = include_bytes!("../../../../services/image-codec/fixtures/progressive.jpg");

const ORIENTATIONS: [(Orientation, u16, u16, [u32; 6]); 8] = [
    (Orientation::Normal, 3, 2, [1, 2, 3, 4, 5, 6]),
    (Orientation::MirrorHorizontal, 3, 2, [3, 2, 1, 6, 5, 4]),
    (Orientation::Rotate180, 3, 2, [6, 5, 4, 3, 2, 1]),
    (Orientation::MirrorVertical, 3, 2, [4, 5, 6, 1, 2, 3]),
    (Orientation::Transpose, 2, 3, [1, 4, 2, 5, 3, 6]),
    (Orientation::Rotate90, 2, 3, [4, 1, 5, 2, 6, 3]),
    (Orientation::Transverse, 2, 3, [6, 3, 5, 2, 4, 1]),
    (Orientation::Rotate270, 2, 3, [3, 6, 2, 5, 1, 4]),
];

#[test]
fn exif_tiles_follow_all_eight_asymmetric_matrices_without_mutating_raw_samples() {
    for (orientation, width, height, expected) in ORIENTATIONS {
        for sixteen_bit in [false, true] {
            let raw = (1..=6).flat_map(|red| [red, 0, 0, 128]).collect::<Vec<_>>();
            let pixels = if sixteen_bit {
                Pixels::Rgba16(raw.iter().map(|value| u16::from(*value) * 257).collect())
            } else {
                Pixels::Rgba8(raw.clone())
            };
            let mut decoded = image(3, 2, pixels);
            decoded.orientation = Some(orientation);
            decoded.display_width = usize::from(width);
            decoded.display_height = usize::from(height);
            let mut viewer = Viewer::new(geometry(width, height), 1).unwrap();
            let ticket = viewer.begin(selection()).unwrap();
            viewer.decoded(ticket, selection(), decoded).unwrap();
            assert_eq!(
                viewer.semantics().image_size,
                Some((width.into(), height.into()))
            );
            let mut tile = [0xdeadbeef; 7];
            viewer.render_tile(0, 0xff, &mut tile).unwrap();
            let blended = expected.map(|red| (((red * 128 + 127) / 255) << 16) | 127);
            assert_eq!(&tile[..6], &blended, "{orientation:?}, 16bit={sixteen_bit}");
            assert_eq!(tile[6], 0xdeadbeef);
            match &viewer.image().unwrap().pixels {
                Pixels::Rgba8(actual) => assert_eq!(actual, &raw),
                Pixels::Rgba16(actual) => assert_eq!(
                    actual,
                    &raw.iter()
                        .map(|value| u16::from(*value) * 257)
                        .collect::<Vec<_>>()
                ),
            }
            assert_eq!(viewer.image().unwrap().source, b"original");
        }
    }
}

fn jpeg_with_orientation(value: u8) -> Vec<u8> {
    // One little-endian IFD0 SHORT entry; the JPEG scan bytes stay untouched.
    let payload = [
        b'E', b'x', b'i', b'f', 0, 0, b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 1, 3, 0, 1, 0, 0,
        0, value, 0, 0, 0, 0, 0, 0, 0,
    ];
    let mut bytes = JPEG[..2].to_vec();
    bytes.extend_from_slice(&[0xff, 0xe1, 0, 34]);
    bytes.extend_from_slice(&payload);
    bytes.extend_from_slice(&JPEG[2..]);
    bytes
}

#[test]
fn actual_exif_jpeg_decode_to_all_tiles_matches_codec_display_and_preserves_source() {
    for value in 1..=8 {
        let bytes = jpeg_with_orientation(value);
        let surface = if value <= 4 {
            geometry(193, 113)
        } else {
            geometry(113, 193)
        };
        let mut viewer = Viewer::new(surface, 1).unwrap();
        let ticket = viewer.begin(selection()).unwrap();
        viewer
            .decode(
                ticket,
                selection(),
                &bytes,
                limits(),
                &Cancellation::default(),
            )
            .unwrap();
        viewer.command(Command::Actual).unwrap();
        let decoded = viewer.image().unwrap();
        let (width, height) = (decoded.display_width, decoded.display_height);
        let mut expected = vec![0; width * height * 4];
        decoded.rgba8_into(&mut expected).unwrap();
        assert_eq!(decoded.source, bytes);
        assert_eq!(viewer.semantics().image_size, Some((width, height)));
        let mut tile = [0xdeadbeef; 257];
        for index in 0..surface.tiles() {
            let rendered = viewer.render_tile(index, 0x123456, &mut tile).unwrap();
            let rect = rendered.rectangle();
            for y in 0..usize::from(rect.height) {
                for x in 0..usize::from(rect.width) {
                    let at = ((rect.y as usize + y) * width + rect.x as usize + x) * 4;
                    let expected_pixel = (u32::from(expected[at]) << 16)
                        | (u32::from(expected[at + 1]) << 8)
                        | u32::from(expected[at + 2]);
                    assert_eq!(
                        tile[y * usize::from(rect.width) + x],
                        expected_pixel,
                        "EXIF {value}, tile {index}"
                    );
                }
            }
            assert_eq!(tile[256], 0xdeadbeef);
        }
        assert_eq!(viewer.image().unwrap().source, bytes);
    }
}

#[test]
fn decoded_display_dimensions_must_match_orientation_before_any_render() {
    for orientation in [None, Some(Orientation::Normal), Some(Orientation::Rotate90)] {
        for (width, height) in [(0, 0), (3, 0), (usize::MAX, 1), (2, 2), (3, 3)] {
            let mut decoded = image(3, 2, Pixels::Rgba8(vec![255; 24]));
            decoded.orientation = orientation;
            decoded.display_width = width;
            decoded.display_height = height;
            let mut viewer = viewer();
            let ticket = viewer.begin(selection()).unwrap();
            assert_eq!(
                viewer.decoded(ticket, selection(), decoded),
                Err(Error::Load(Failure::Corrupt))
            );
            assert!(viewer.image().is_none());
            let mut tile = [0xdeadbeef; 256];
            assert_eq!(viewer.render_tile(0, 0, &mut tile), Err(Error::NoImage));
            assert_eq!(tile, [0xdeadbeef; 256]);
        }
    }
}

#[test]
fn rotated_fit_zoom_scale_and_pan_use_display_axes() {
    for scale in [1, 2] {
        let mut decoded = image(6, 2, Pixels::Rgba8(vec![255; 48]));
        decoded.orientation = Some(Orientation::Rotate90);
        decoded.display_width = 2;
        decoded.display_height = 6;
        let mut viewer = Viewer::new(geometry(4, 4), scale).unwrap();
        let ticket = viewer.begin(selection()).unwrap();
        viewer.decoded(ticket, selection(), decoded).unwrap();
        let mut tile = [0; 16];
        viewer.render_tile(0, 0x123456, &mut tile).unwrap();
        assert_eq!(
            tile,
            [
                0x123456, 0xffffff, 0x123456, 0x123456, 0x123456, 0xffffff, 0x123456, 0x123456,
                0x123456, 0xffffff, 0x123456, 0x123456, 0x123456, 0xffffff, 0x123456, 0x123456,
            ]
        );
        viewer.command(Command::ZoomIn).unwrap();
        assert_eq!(
            viewer.semantics().zoom,
            Zoom::Percent(if scale == 1 { 100 } else { 50 })
        );
        viewer.command(Command::Actual).unwrap();
        viewer
            .command(Command::Pan {
                x: i32::MAX,
                y: i32::MAX,
            })
            .unwrap();
        assert_eq!(viewer.pan(), (0, 6 * scale - 4));
        viewer.command(Command::Fit).unwrap();
        assert_eq!(viewer.pan(), (0, 0));
    }
}

fn geometry(width: u16, height: u16) -> Geometry {
    Geometry {
        width: 1920,
        height: 1080,
        epoch: 7,
        assigned: Rectangle {
            x: 100,
            y: 80,
            width,
            height,
        },
    }
}
fn selection() -> Selection {
    Selection {
        object: 0,
        revision: 3,
        byte_budget: 1024 * 1024,
        pixel_budget: 1_000_000,
    }
}
fn limits() -> Limits {
    Limits {
        input_bytes: 1024 * 1024,
        width: 4096,
        height: 4096,
        pixels: 1_000_000,
        work_bytes: 4 * 1024 * 1024,
        metadata_bytes: 65536,
        png_chunks: 1024,
        jpeg_scans: 100,
    }
}
fn viewer() -> Viewer<'static> {
    Viewer::new(geometry(128, 96), 1).unwrap()
}

#[test]
fn language_change_redraws_empty_text_without_invalidating_a_load() {
    let mut v = viewer();
    let empty = v.generation();
    v.language_changed().unwrap();
    assert_ne!(v.generation(), empty);
    let load = v.begin(selection()).unwrap();
    let pending = v.generation();
    v.language_changed().unwrap();
    assert_eq!(v.generation(), pending);
    v.fail(load, Failure::Denied).unwrap();
}

#[test]
fn semantic_status_follows_the_ui_language_through_open_failure_and_close() {
    if cfg!(feature = "locale-nl") {
        assert_eq!(nieuw_os_graphics::text::labels::UI.language_tag(), "nl");
    }
    let mut v = viewer();
    let empty = v.semantics().status;
    let load = v.begin(selection()).unwrap();
    let opening = v.semantics().status;
    v.fail(load, Failure::Denied).unwrap();
    let denied = v.semantics().status;
    v.close().unwrap();
    let statuses = [
        empty,
        opening,
        denied,
        v.semantics().status,
        loaded().semantics().status,
    ];
    let ui = &nieuw_os_graphics::text::labels::UI;
    let expected = [
        ui.photos_empty(),
        ui.photos_opening(),
        if cfg!(feature = "locale-nl") {
            "Toegang tot deze afbeelding is geweigerd."
        } else {
            "Access to this image was denied."
        },
        ui.photos_closed(),
        ui.photos_opened(),
    ];
    assert_eq!(statuses, expected);
}

fn loaded() -> Viewer<'static> {
    let mut viewer = viewer();
    let load = viewer.begin(selection()).unwrap();
    viewer
        .decode(load, selection(), PNG, limits(), &Cancellation::default())
        .unwrap();
    viewer
}
fn image(width: usize, height: usize, pixels: Pixels) -> Image<'static> {
    Image {
        source: b"original",
        format: Format::Png,
        width,
        height,
        display_width: width,
        display_height: height,
        orientation: None,
        pixels,
        has_exif: true,
        has_icc: true,
        metadata_transforms_applied: false,
        icc_color_transform_applied: false,
    }
}
fn mouse(x: u32, y: u32, down: bool, changed: bool) -> Event {
    Event::Mouse {
        input: MouseEvent {
            dx: 0,
            dy: 0,
            buttons: MouseButtons::checked(u8::from(down)).unwrap(),
            changed: MouseButtons::checked(u8::from(changed)).unwrap(),
            x_overflow: false,
            y_overflow: false,
        },
        x,
        y,
    }
}
fn key(key: PhysicalKey, action: KeyAction) -> Event {
    Event::Key(KeyboardEvent {
        key,
        action,
        modifiers: KeyboardModifiers::default(),
    })
}

#[test]
fn actual_png_and_jpeg_decode_keep_original_samples_and_metadata() {
    for (bytes, format, dimensions) in [
        (PNG, Format::Png, (128, 96)),
        (JPEG, Format::Jpeg, (193, 113)),
    ] {
        let mut v = viewer();
        let ticket = v.begin(selection()).unwrap();
        assert_eq!(v.state(), State::Loading);
        v.decode(
            ticket,
            selection(),
            bytes,
            limits(),
            &Cancellation::default(),
        )
        .unwrap();
        let decoded = v.image().unwrap();
        assert_eq!(decoded.format, format);
        assert_eq!(decoded.source.as_ptr(), bytes.as_ptr());
        assert_eq!((decoded.width, decoded.height), dimensions);
        assert_eq!(v.semantics().image_size, Some(dimensions));
        assert!(!v.semantics().metadata_transforms_applied);
        assert!(!v.semantics().presented);
    }
}

#[test]
fn stale_object_revision_budget_or_late_reply_never_decode_or_replace_current_image() {
    for observed in [
        Selection {
            object: 1,
            ..selection()
        },
        Selection {
            revision: 4,
            ..selection()
        },
        Selection {
            byte_budget: 1,
            ..selection()
        },
        Selection {
            pixel_budget: 1,
            ..selection()
        },
    ] {
        let mut v = viewer();
        let ticket = v.begin(selection()).unwrap();
        assert_eq!(
            v.decode(ticket, observed, PNG, limits(), &Cancellation::default()),
            Err(Error::Load(Failure::Stale))
        );
        assert!(v.image().is_none());
    }
    let mut v = viewer();
    let old = v.begin(selection()).unwrap();
    let current = v
        .begin(Selection {
            revision: 4,
            ..selection()
        })
        .unwrap();
    assert_eq!(
        v.decode(old, selection(), PNG, limits(), &Cancellation::default()),
        Err(Error::ObsoleteLoad)
    );
    v.decode(
        current,
        Selection {
            revision: 4,
            ..selection()
        },
        PNG,
        limits(),
        &Cancellation::default(),
    )
    .unwrap();
    assert_eq!(v.fail(old, Failure::Io), Err(Error::ObsoleteLoad));
    assert_eq!(v.state(), State::Ready);
}

#[test]
fn real_decode_failures_are_explicit_and_never_publish_pixels() {
    for (bytes, bounded, expected) in [
        (b"not an image".as_slice(), limits(), Failure::Unsupported),
        (&PNG[..PNG.len() / 2], limits(), Failure::Corrupt),
        (
            PNG,
            Limits {
                pixels: 1,
                ..limits()
            },
            Failure::TooLarge,
        ),
        (
            PNG,
            Limits {
                work_bytes: 1,
                ..limits()
            },
            Failure::TooLarge,
        ),
    ] {
        let mut v = loaded();
        let ticket = v.begin(selection()).unwrap();
        assert!(v.image().is_none());
        assert_eq!(
            v.decode(
                ticket,
                selection(),
                bytes,
                bounded,
                &Cancellation::default()
            ),
            Err(Error::Load(expected))
        );
        assert_eq!(v.state(), State::Failed(expected));
        let mut out = [0xdeadbeef; 256];
        assert_eq!(v.render_tile(0, 0, &mut out), Err(Error::NoImage));
        assert_eq!(out, [0xdeadbeef; 256]);
        assert!(!v.semantics().status.is_empty());
        let retry = v.begin(selection()).unwrap();
        v.decode(retry, selection(), PNG, limits(), &Cancellation::default())
            .unwrap();
        assert_eq!(v.state(), State::Ready);
    }
}

#[test]
fn selected_input_and_decoded_pixel_budgets_are_enforced() {
    for selected in [
        Selection {
            byte_budget: 8,
            ..selection()
        },
        Selection {
            pixel_budget: 4,
            ..selection()
        },
    ] {
        let mut v = viewer();
        let ticket = v.begin(selected).unwrap();
        assert_eq!(
            v.decode(ticket, selected, PNG, limits(), &Cancellation::default()),
            Err(Error::Load(Failure::TooLarge))
        );
    }
    let mut v = viewer();
    let selected = Selection {
        pixel_budget: 1,
        ..selection()
    };
    let ticket = v.begin(selected).unwrap();
    assert_eq!(
        v.decoded(ticket, selected, image(2, 1, Pixels::Rgba8(vec![0; 8]))),
        Err(Error::Load(Failure::TooLarge))
    );
}

#[test]
fn malformed_decoded_result_rejected_before_render() {
    for (w, h, pixels) in [
        (0, 1, Pixels::Rgba8(vec![])),
        (1, 1, Pixels::Rgba8(vec![0; 3])),
        (usize::MAX, 2, Pixels::Rgba16(vec![])),
        (1, 1, Pixels::Rgba16(vec![0; 5])),
    ] {
        let mut v = viewer();
        let ticket = v.begin(selection()).unwrap();
        assert_eq!(
            v.decoded(ticket, selection(), image(w, h, pixels)),
            Err(Error::Load(Failure::Corrupt))
        );
        assert!(v.image().is_none());
    }
}

#[test]
fn failure_cancel_revoke_close_clear_pixels_and_invalidate_old_work() {
    for failure in [Failure::Denied, Failure::Io, Failure::OutOfMemory] {
        let mut v = viewer();
        let ticket = v.begin(selection()).unwrap();
        v.fail(ticket, failure).unwrap();
        assert_eq!(v.state(), State::Failed(failure));
        assert!(v.image().is_none());
        assert_eq!(v.fail(ticket, failure), Err(Error::ObsoleteLoad));
    }
    let mut v = viewer();
    let ticket = v.begin(selection()).unwrap();
    v.command(Command::Cancel).unwrap();
    assert_eq!(v.state(), State::Failed(Failure::Cancelled));
    assert_eq!(
        v.decode(ticket, selection(), PNG, limits(), &Cancellation::default()),
        Err(Error::ObsoleteLoad)
    );
    let ticket = v.begin(selection()).unwrap();
    let cancelled = Cancellation::default();
    cancelled.cancel();
    assert_eq!(
        v.decode(ticket, selection(), PNG, limits(), &cancelled),
        Err(Error::Load(Failure::Cancelled))
    );
    let mut v = loaded();
    v.revoke().unwrap();
    assert_eq!(v.state(), State::Failed(Failure::Revoked));
    assert!(v.image().is_none());
    assert!(v.selection().is_none());
    v.close().unwrap();
    v.close().unwrap();
    assert_eq!(v.begin(selection()), Err(Error::Closed));
    assert_eq!(v.command(Command::ZoomIn), Err(Error::Closed));
}

#[test]
fn scalar_rgba8_and_rgba16_pixels_alpha_and_letterbox_match_independent_values() {
    for pixels in [
        Pixels::Rgba8(vec![255, 0, 0, 255, 0, 255, 0, 128]),
        Pixels::Rgba16(vec![65535, 0, 0, 65535, 0, 65535, 0, 32896]),
    ] {
        let mut v = Viewer::new(geometry(4, 4), 1).unwrap();
        let ticket = v.begin(selection()).unwrap();
        v.decoded(ticket, selection(), image(2, 1, pixels)).unwrap();
        let mut out = [0xdeadbeef; 17];
        let tile = v.render_tile(0, 0x0000ff, &mut out).unwrap();
        assert_eq!(tile.rectangle().bytes(), 64);
        assert_eq!(&out[..4], &[0x0000ff; 4]);
        assert_eq!(&out[4..8], &[0xff0000, 0xff0000, 0x00807f, 0x00807f]);
        assert_eq!(&out[8..12], &out[4..8]);
        assert_eq!(&out[12..16], &[0x0000ff; 4]);
        assert_eq!(out[16], 0xdeadbeef);
        assert_eq!(v.image().unwrap().source, b"original");
        assert!(!v.semantics().metadata_transforms_applied);
    }
}

#[test]
fn appearance_changes_the_matte_without_replacing_the_load_or_image() {
    let mut v = Viewer::new(geometry(4, 4), 1).unwrap();
    let ticket = v.begin(selection()).unwrap();
    let appearance = |high_contrast| Event::Appearance { high_contrast };
    v.input(appearance(true)).unwrap();
    assert_eq!(v.state(), State::Loading);
    assert_eq!(v.selection(), Some(selection()));
    let pixels = Pixels::Rgba8(vec![255, 0, 0, 255, 0, 255, 0, 128]);

    v.decoded(ticket, selection(), image(2, 1, pixels)).unwrap();
    let mut out = [0; 16];
    assert_eq!(
        v.render_tile(0, 0xff00_0000, &mut out),
        Err(Error::Configuration)
    );
    let stale = v.render_tile(0, 0xff, &mut out).unwrap();
    assert_eq!(&out[..4], &[0; 4]);
    assert_eq!(&out[4..8], &[0xff0000, 0xff0000, 0x008000, 0x008000]);
    v.input(appearance(true)).unwrap();
    v.acknowledge(stale).unwrap();
    assert!(v.semantics().presented);
    v.input(appearance(false)).unwrap();
    assert!(!v.semantics().presented);
    assert_eq!(v.acknowledge(stale), Err(Error::ObsoleteFrame));
    v.render_tile(0, 0xff, &mut out).unwrap();
    assert_eq!(&out[..4], &[0xff; 4]);
    assert_eq!(&out[4..8], &[0xff0000, 0xff0000, 0x00807f, 0x00807f]);
    assert_eq!(v.state(), State::Ready);
    assert_eq!(v.selection(), Some(selection()));
    let Pixels::Rgba8(bytes) = &v.image().unwrap().pixels else {
        panic!("appearance changed the pixel format");
    };
    assert_eq!(bytes, &[255, 0, 0, 255, 0, 255, 0, 128]);
}

#[test]
fn first_window_tile_never_inherits_a_normal_matte_from_an_old_session() {
    use nieuw_os_graphics::theme::{ORBITAAL_CONTRAST, ORBITAAL_DARK};

    let old = geometry(4, 4);
    let mut v = Viewer::new(old, 1).unwrap();
    let load = v.begin(selection()).unwrap();
    v.decoded(
        load,
        selection(),
        image(1, 1, Pixels::Rgba8(vec![255, 255, 255, 0])),
    )
    .unwrap();
    let mut pixels = [0; 16];
    let initial = v.render_tile(0, v.window_matte(), &mut pixels).unwrap();
    assert_eq!(pixels[0], ORBITAAL_CONTRAST.background);
    let normal = Event::Appearance {
        high_contrast: false,
    };
    v.input(normal).unwrap();
    assert_eq!(v.acknowledge(initial), Err(Error::ObsoleteFrame));
    let dark = v.render_tile(0, v.window_matte(), &mut pixels).unwrap();
    assert_eq!(pixels[0], ORBITAAL_DARK.background);
    v.input(normal).unwrap();
    v.acknowledge(dark).unwrap();
    v.detach_presentation().unwrap();
    assert_eq!(v.input(normal), Err(Error::Detached));
    v.rebind_presentation(Geometry {
        epoch: old.epoch + 1,
        ..old
    })
    .unwrap();
    v.render_tile(0, v.window_matte(), &mut pixels).unwrap();
    assert_eq!(pixels[0], ORBITAAL_CONTRAST.background);
    v.input(normal).unwrap();
    v.render_tile(0, v.window_matte(), &mut pixels).unwrap();
    assert_eq!(pixels[0], ORBITAAL_DARK.background);
}

#[test]
fn contrast_is_replayed_only_by_the_new_presentation() {
    let old = geometry(4, 4);
    let mut v = Viewer::new(old, 1).unwrap();
    let ticket = v.begin(selection()).unwrap();
    v.decoded(
        ticket,
        selection(),
        image(2, 1, Pixels::Rgba8(vec![255; 8])),
    )
    .unwrap();
    let contrast = Event::Appearance {
        high_contrast: true,
    };
    let mut out = [0; 16];
    let stale = v.render_tile(0, 0xff, &mut out).unwrap();
    v.detach_presentation().unwrap();
    assert_eq!(v.input(contrast), Err(Error::Detached));
    v.rebind_presentation(Geometry {
        epoch: old.epoch + 1,
        ..old
    })
    .unwrap();
    assert_eq!(v.acknowledge(stale), Err(Error::ObsoleteFrame));
    v.render_tile(0, 0xff, &mut out).unwrap();
    assert_eq!(&out[..4], &[0xff; 4]);
    v.input(contrast).unwrap();
    v.render_tile(0, 0xff, &mut out).unwrap();
    assert_eq!(&out[..4], &[0; 4]);
    assert_eq!(v.selection(), Some(selection()));
}

#[test]
fn invalid_tile_capacity_and_background_do_not_touch_output() {
    let v = loaded();
    let mut out = [0xdeadbeef; 256];
    assert_eq!(v.render_tile(u64::MAX, 0, &mut out), Err(Error::Tile));
    assert_eq!(
        v.render_tile(0, 0xff000000, &mut out),
        Err(Error::Configuration)
    );
    assert_eq!(v.render_tile(0, 0, &mut out[..2]), Err(Error::Capacity));
    assert_eq!(out, [0xdeadbeef; 256]);
}

#[test]
fn full_frame_requires_ordered_real_ack_hook_and_current_generation() {
    let mut v = loaded();
    let mut out = [0; 256];
    let first = v.render_tile(0, 0, &mut out).unwrap();
    let second = v.render_tile(1, 0, &mut out).unwrap();
    assert_eq!(v.acknowledge(second), Err(Error::ObsoleteFrame));
    v.acknowledge(first).unwrap();
    assert_eq!(v.acknowledge(first), Err(Error::ObsoleteFrame));
    assert!(!v.semantics().presented);
    v.command(Command::ZoomIn).unwrap();
    assert_eq!(v.acknowledge(second), Err(Error::ObsoleteFrame));
    for index in 0..geometry(128, 96).tiles() {
        let tile = v.render_tile(index, 0, &mut out).unwrap();
        v.acknowledge(tile).unwrap();
    }
    assert!(v.semantics().presented);
    v.command(Command::Pan { x: 1, y: 0 }).unwrap();
    assert!(!v.semantics().presented);
}

#[test]
fn zoom_pan_extremes_remain_bounded_and_scale_changes_actual_size() {
    for scale in [1, 2] {
        let mut v = Viewer::new(geometry(32, 24), scale).unwrap();
        let ticket = v.begin(selection()).unwrap();
        v.decoded(
            ticket,
            selection(),
            image(16, 16, Pixels::Rgba8(vec![255; 1024])),
        )
        .unwrap();
        v.command(Command::Actual).unwrap();
        assert_eq!(v.semantics().zoom, Zoom::Percent(100));
        for _ in 0..20 {
            v.command(Command::ZoomIn).unwrap();
        }
        assert_eq!(v.semantics().zoom, Zoom::Percent(800));
        v.command(Command::Pan {
            x: i32::MAX,
            y: i32::MAX,
        })
        .unwrap();
        assert_eq!(v.pan(), (16 * 8 * scale - 32, 16 * 8 * scale - 24));
        v.command(Command::Pan {
            x: i32::MIN,
            y: i32::MIN,
        })
        .unwrap();
        assert_eq!(v.pan(), (0, 0));
        for _ in 0..20 {
            v.command(Command::ZoomOut).unwrap();
        }
        assert_eq!(v.semantics().zoom, Zoom::Percent(25));
        v.command(Command::Fit).unwrap();
        assert_eq!(v.pan(), (0, 0));
        let mut out = [0; 256];
        v.render_tile(0, 0, &mut out).unwrap();
    }
}

#[test]
fn keyboard_only_navigation_and_focus_cancel_never_close_or_invent_drag() {
    let mut v = loaded();
    v.input(key(PhysicalKey::Equal, KeyAction::Press)).unwrap();
    assert_eq!(v.semantics().zoom, Zoom::Percent(200));
    v.input(key(PhysicalKey::Right, KeyAction::Repeat)).unwrap();
    assert!(v.pan().0 > 64);
    v.input(key(PhysicalKey::Home, KeyAction::Release)).unwrap();
    assert_eq!(v.semantics().zoom, Zoom::Percent(200));
    v.input(Event::Cancel(CancelReason::FocusLost)).unwrap();
    assert!(!v.semantics().focused);
    assert_eq!(v.state(), State::Ready);
    v.input(key(PhysicalKey::Home, KeyAction::Press)).unwrap();
    assert_eq!(v.semantics().zoom, Zoom::Fit);
    v.input(key(PhysicalKey::Escape, KeyAction::Press)).unwrap();
    assert_eq!(v.state(), State::Closed);
}

#[test]
fn global_mouse_coordinates_drag_offsets_and_outside_reentry_are_not_clamped_clicks() {
    let mut v = loaded();
    v.command(Command::ZoomIn).unwrap();
    let start = v.pan();
    v.input(mouse(150, 100, true, true)).unwrap();
    v.input(mouse(140, 90, true, false)).unwrap();
    assert_eq!(v.pan(), (start.0 + 10, start.1 + 10));
    v.input(mouse(99, 90, true, false)).unwrap();
    v.input(mouse(180, 90, true, false)).unwrap();
    assert_eq!(v.pan(), (start.0 + 10, start.1 + 10));
    v.input(Event::Cancel(CancelReason::QueueFull)).unwrap();
    v.input(mouse(170, 90, true, false)).unwrap();
    assert_eq!(v.pan(), (start.0 + 10, start.1 + 10));
}

#[test]
fn pointer_leave_drops_drag_without_changing_focus_or_image_state() {
    let mut v = loaded();
    v.command(Command::ZoomIn).unwrap();
    v.input(mouse(150, 100, true, true)).unwrap();
    v.input(mouse(140, 90, true, false)).unwrap();
    let pan = v.pan();
    let zoom = v.semantics().zoom;
    assert!(v.semantics().focused);
    v.input(Event::PointerLeave).unwrap();
    assert!(v.semantics().focused);
    assert_eq!(v.state(), State::Ready);
    assert_eq!(v.semantics().zoom, zoom);
    v.input(mouse(130, 90, true, false)).unwrap();
    assert_eq!(v.pan(), pan);
}

#[test]
fn geometry_selection_and_scale_are_checked() {
    assert!(matches!(
        Viewer::new(geometry(0, 1), 1),
        Err(Error::Configuration)
    ));
    assert!(matches!(
        Viewer::new(geometry(32, 24), 3),
        Err(Error::Configuration)
    ));
    let mut v = viewer();
    for selected in [
        Selection {
            revision: 0,
            ..selection()
        },
        Selection {
            byte_budget: 0,
            ..selection()
        },
        Selection {
            pixel_budget: 0,
            ..selection()
        },
    ] {
        assert_eq!(v.begin(selected), Err(Error::Configuration));
    }
    assert_eq!(v.command(Command::ZoomIn), Err(Error::NoImage));
}

#[test]
fn zoom_direction_from_fit_uses_actual_ratio_including_limits_and_ui_scale() {
    for (width, height, scale, command, expected) in [
        (32, 24, 1, Command::ZoomIn, Zoom::Percent(800)),
        (1024, 768, 1, Command::ZoomOut, Zoom::Fit),
        (32, 24, 2, Command::ZoomIn, Zoom::Percent(400)),
        (32, 24, 2, Command::ZoomOut, Zoom::Percent(100)),
        (1, 1, 1, Command::ZoomIn, Zoom::Fit),
        (1, 1, 1, Command::ZoomOut, Zoom::Percent(800)),
    ] {
        let mut v = Viewer::new(geometry(128, 96), scale).unwrap();
        let ticket = v.begin(selection()).unwrap();
        v.decoded(
            ticket,
            selection(),
            image(width, height, Pixels::Rgba8(vec![255; width * height * 4])),
        )
        .unwrap();
        assert_eq!(v.semantics().zoom, Zoom::Fit);
        v.command(command).unwrap();
        assert_eq!(
            v.semantics().zoom,
            expected,
            "{width}x{height}, {scale}, {command:?}"
        );
    }
}

#[test]
fn detach_rebind_preserves_image_selection_zoom_and_pan_at_both_scales() {
    for scale in [1, 2] {
        let old_geometry = geometry(64, 48);
        let mut viewer = Viewer::new(old_geometry, scale).unwrap();
        let ticket = viewer.begin(selection()).unwrap();
        viewer
            .decode(ticket, selection(), PNG, limits(), &Cancellation::default())
            .unwrap();
        viewer.command(Command::Actual).unwrap();
        viewer.command(Command::ZoomIn).unwrap();
        viewer.command(Command::Pan { x: 7, y: -3 }).unwrap();
        let pixels_address = match &viewer.image().unwrap().pixels {
            Pixels::Rgba8(pixels) => pixels.as_ptr() as usize,
            Pixels::Rgba16(_) => panic!("the real PNG is RGBA8"),
        };
        let pan = viewer.pan();
        let zoom = viewer.semantics().zoom;
        let selected = viewer.selection();
        let mut pixels = [0; 256];
        let stale = viewer.render_tile(0, 0x202020, &mut pixels).unwrap();
        for index in 0..old_geometry.tiles() {
            let tile = viewer.render_tile(index, 0x202020, &mut pixels).unwrap();
            viewer.acknowledge(tile).unwrap();
        }
        assert!(viewer.semantics().presented);
        viewer.input(mouse(120, 100, true, true)).unwrap();
        assert!(viewer.semantics().focused);
        viewer.detach_presentation().unwrap();
        let detached_generation = viewer.generation();
        viewer.detach_presentation().unwrap();
        assert_eq!(
            viewer.generation(),
            detached_generation,
            "loss followed by [7] is idempotent"
        );
        assert_eq!(viewer.state(), State::Ready);
        assert!(!viewer.semantics().focused);
        assert!(!viewer.semantics().presented);
        assert_eq!(viewer.acknowledge(stale), Err(Error::ObsoleteFrame));
        assert_eq!(viewer.render_tile(0, 0, &mut pixels), Err(Error::Detached));
        assert_eq!(
            viewer.input(key(PhysicalKey::Escape, KeyAction::Press)),
            Err(Error::Detached)
        );
        let next = Geometry {
            epoch: old_geometry.epoch + 1,
            ..old_geometry
        };
        viewer.rebind_presentation(next).unwrap();
        assert_eq!(viewer.selection(), selected);
        assert_eq!(viewer.pan(), pan);
        assert_eq!(viewer.semantics().zoom, zoom);
        assert_eq!(viewer.image().unwrap().source.as_ptr(), PNG.as_ptr());
        match &viewer.image().unwrap().pixels {
            Pixels::Rgba8(pixels) => assert_eq!(pixels.as_ptr() as usize, pixels_address),
            Pixels::Rgba16(_) => unreachable!(),
        }
        // A held button across detach is not a new press and cannot revive drag.
        viewer.input(mouse(116, 96, true, false)).unwrap();
        assert_eq!(viewer.pan(), pan);
        assert_eq!(viewer.acknowledge(stale), Err(Error::ObsoleteFrame));
        for index in 0..next.tiles() {
            let tile = viewer.render_tile(index, 0x202020, &mut pixels).unwrap();
            viewer.acknowledge(tile).unwrap();
        }
        assert!(viewer.semantics().presented);
    }
}

#[test]
fn rebind_requires_detach_valid_fresh_geometry_and_never_reopens_a_closed_viewer() {
    let mut viewer = loaded();
    let mut next = geometry(128, 96);
    next.epoch += 1;
    assert_eq!(viewer.rebind_presentation(next), Err(Error::Configuration));
    viewer.detach_presentation().unwrap();
    let before = viewer.generation();
    assert_eq!(
        viewer.rebind_presentation(geometry(128, 96)),
        Err(Error::Configuration)
    );
    for invalid in [
        Geometry { epoch: 0, ..next },
        Geometry { width: 0, ..next },
        Geometry {
            assigned: Rectangle {
                width: 0,
                ..next.assigned
            },
            ..next
        },
    ] {
        assert_eq!(
            viewer.rebind_presentation(invalid),
            Err(Error::Configuration)
        );
        assert_eq!(viewer.generation(), before);
        assert!(viewer.image().is_some());
    }
    viewer.close().unwrap();
    assert_eq!(viewer.detach_presentation(), Err(Error::Closed));
    assert_eq!(viewer.rebind_presentation(next), Err(Error::Closed));
    assert_eq!(viewer.state(), State::Closed);
    assert!(viewer.image().is_none());
    assert_eq!(viewer.selection(), None);
}

#[test]
fn rebind_clamps_pan_only_when_a_larger_viewport_requires_it() {
    let mut viewer = Viewer::new(geometry(32, 24), 1).unwrap();
    let ticket = viewer.begin(selection()).unwrap();
    viewer
        .decode(ticket, selection(), PNG, limits(), &Cancellation::default())
        .unwrap();
    viewer.command(Command::Actual).unwrap();
    viewer
        .command(Command::Pan {
            x: i32::MAX,
            y: i32::MAX,
        })
        .unwrap();
    assert_eq!(viewer.pan(), (96, 72));
    viewer.detach_presentation().unwrap();
    let mut larger = geometry(96, 80);
    larger.epoch += 1;
    viewer.rebind_presentation(larger).unwrap();
    assert_eq!(viewer.pan(), (32, 16));
    assert_eq!(viewer.semantics().zoom, Zoom::Percent(100));
    assert_eq!(viewer.selection(), Some(selection()));
}

type Matrix = Vec<Vec<u32>>;
/// A key, whether Shift is held, and what it does to the rows.
type Turn = (PhysicalKey, bool, fn(&Matrix) -> Matrix);

/// Oracle for the four view keys, on rows of pixels and without viewer or codec code.
const TURNS: [Turn; 4] = [
    (PhysicalKey::R, false, |m| {
        let column = |x: usize| m.iter().rev().map(|row| row[x]).collect();
        (0..m[0].len()).map(column).collect()
    }),
    (PhysicalKey::R, true, |m| {
        let column = |x: usize| m.iter().map(|row| row[x]).collect();
        (0..m[0].len()).rev().map(column).collect()
    }),
    (PhysicalKey::H, false, |m| {
        m.iter()
            .map(|row| row.iter().rev().copied().collect())
            .collect()
    }),
    (PhysicalKey::V, false, |m| m.iter().rev().cloned().collect()),
];
const MATTE: u32 = 0xabcdef;

fn press(viewer: &mut Viewer, (physical, shift, _): Turn) {
    viewer
        .input(Event::Key(KeyboardEvent {
            key: physical,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers {
                right_shift: shift,
                ..Default::default()
            },
        }))
        .unwrap();
}

/// Every pixel is opaque and names its raw position, so it never equals the matte.
fn numbered(width: usize, height: usize, orientation: Option<Orientation>) -> Image<'static> {
    let pixels = (0..width * height)
        .flat_map(|n| [(n % width) as u8, (n / width) as u8, 1, 255])
        .collect();
    let mut image = image(width, height, Pixels::Rgba8(pixels));
    let shown = orientation.unwrap_or(Orientation::Normal);
    (image.display_width, image.display_height) = shown.display_dimensions(width, height);
    image.orientation = orientation;
    image
}

fn showing(image: Image<'static>, width: u16, height: u16) -> Viewer<'static> {
    let mut viewer = Viewer::new(geometry(width, height), 1).unwrap();
    let load = viewer.begin(selection()).unwrap();
    viewer.decoded(load, selection(), image).unwrap();
    viewer
}

fn frame(viewer: &Viewer, width: u16, height: u16) -> Matrix {
    let mut frame = vec![vec![0; width.into()]; height.into()];
    let mut tile = [0; 256];
    for index in 0..geometry(width, height).tiles() {
        let r = viewer
            .render_tile(index, MATTE, &mut tile)
            .unwrap()
            .rectangle();
        for (y, row) in tile[..r.bytes() / 4].chunks(r.width.into()).enumerate() {
            frame[r.y as usize + y][r.x as usize..][..row.len()].copy_from_slice(row);
        }
    }
    frame
}

fn without_matte(frame: Matrix) -> Matrix {
    let picture = |row: Vec<u32>| row.into_iter().filter(|p| *p != MATTE).collect();
    let rows = frame.into_iter().map(picture);
    rows.filter(|row: &Vec<u32>| !row.is_empty()).collect()
}

#[test]
fn view_keys_follow_a_matrix_oracle_from_every_exif_orientation_and_keep_the_image() {
    let starts = ORIENTATIONS.map(|(orientation, width, _, order)| {
        let pixel = |n: &u32| (((n - 1) % 3) << 16) | (((n - 1) / 3) << 8) | 1;
        let rows = order.chunks(width.into());
        let rows: Matrix = rows.map(|row| row.iter().map(pixel).collect()).collect();
        (Some(orientation), rows)
    });
    let plain = (None, starts[0].1.clone());
    for (orientation, start) in starts.into_iter().chain([plain]) {
        for first in TURNS {
            for second in TURNS {
                let mut viewer = showing(numbered(3, 2, orientation), 5, 5);
                viewer.command(Command::Actual).unwrap();
                let address = match &viewer.image().unwrap().pixels {
                    Pixels::Rgba8(pixels) => pixels.as_ptr(),
                    Pixels::Rgba16(_) => unreachable!(),
                };
                let mut expected = start.clone();
                assert_eq!(without_matte(frame(&viewer, 5, 5)), expected);
                for turn in [first, second] {
                    press(&mut viewer, turn);
                    expected = turn.2(&expected);
                    assert_eq!(
                        without_matte(frame(&viewer, 5, 5)),
                        expected,
                        "{orientation:?}, {:?} then {:?}",
                        (first.0, first.1),
                        (second.0, second.1)
                    );
                    assert_eq!(
                        viewer.semantics().image_size,
                        Some((expected[0].len(), expected.len()))
                    );
                }
                let (kept, original) = (viewer.image().unwrap(), numbered(3, 2, orientation));
                assert_eq!(kept.source, original.source);
                assert_eq!(kept.orientation, original.orientation);
                assert_eq!(
                    (
                        kept.width,
                        kept.height,
                        kept.display_width,
                        kept.display_height
                    ),
                    (3, 2, original.display_width, original.display_height)
                );
                match (&kept.pixels, &original.pixels) {
                    (Pixels::Rgba8(kept), Pixels::Rgba8(original)) => {
                        assert_eq!((kept.as_ptr(), kept), (address, original));
                    }
                    _ => unreachable!(),
                }
            }
        }
    }
}

#[test]
fn opposite_turns_restore_the_exact_view_and_every_turn_keeps_its_middle() {
    let [right, left, sideways, upside_down] = TURNS;
    for (orientation, ..) in ORIENTATIONS {
        // An odd difference between the view sides would show a rounding drift.
        for (width, height) in [(31, 23), (31, 24)] {
            let mut viewer = showing(numbered(60, 50, Some(orientation)), width, height);
            viewer.command(Command::Actual).unwrap();
            viewer.command(Command::Pan { x: 2, y: -3 }).unwrap();
            let (pan, start) = (viewer.pan(), frame(&viewer, width, height));
            for turns in [
                &[right, right, right, right][..],
                &[right, left],
                &[left, right],
                &[sideways, sideways],
                &[upside_down, upside_down],
            ] {
                for turn in turns {
                    press(&mut viewer, *turn);
                    if height == 23 {
                        assert_eq!(frame(&viewer, width, height)[11][15], start[11][15]);
                    }
                }
                assert_eq!(viewer.pan(), pan);
                assert_eq!(frame(&viewer, width, height), start, "{orientation:?}");
            }
        }
    }
    // The middle would need pan (20, 11), but the turned picture ends at x = 9.
    let mut viewer = showing(numbered(40, 40, None), 31, 9);
    viewer.command(Command::Actual).unwrap();
    let to_corner = Command::Pan {
        x: i32::MIN,
        y: i32::MIN,
    };
    viewer.command(to_corner).unwrap();
    press(&mut viewer, right);
    assert_eq!(viewer.pan(), (9, 11));
    assert!(!frame(&viewer, 31, 9).concat().contains(&MATTE));
}

#[test]
fn a_quarter_turn_fits_again_and_zooms_from_the_turned_size() {
    let mut viewer = showing(numbered(8, 2, None), 16, 4);
    assert!(!frame(&viewer, 16, 4).concat().contains(&MATTE));
    press(&mut viewer, TURNS[0]);
    assert_eq!(viewer.semantics().zoom, Zoom::Fit);
    assert_eq!(viewer.pan(), (0, 0));
    let shown = frame(&viewer, 16, 4);
    for row in &shown {
        let at: Vec<_> = (0..16).filter(|x| row[*x] != MATTE).collect();
        assert_eq!(at, [7], "2x8 fits as 1x4 in the middle of 16x4");
    }
    viewer.command(Command::ZoomIn).unwrap();
    assert_eq!(viewer.semantics().zoom, Zoom::Percent(100));

    for (width, height) in [(200, 1), (1, 200)] {
        let mut viewer = showing(numbered(width, height, None), 32, 8);
        for turn in TURNS {
            press(&mut viewer, turn);
            let (w, h) = viewer.semantics().image_size.unwrap();
            assert_eq!(w * h, 200);
            let picture = without_matte(frame(&viewer, 32, 8));
            let expected = if w > h { (32, 1) } else { (1, 8) };
            assert_eq!((picture[0].len(), picture.len()), expected);
        }
    }
}

#[test]
fn a_turn_withdraws_the_frame_and_stays_with_its_own_picture() {
    let mut viewer = viewer();
    let empty = viewer.generation();
    let mut untouched = [0xdeadbeef; 256];
    for turn in TURNS {
        press(&mut viewer, turn);
    }
    assert_eq!(viewer.command(Command::TurnRight), Err(Error::NoImage));
    assert_eq!(viewer.generation(), empty);
    let load = viewer.begin(selection()).unwrap();
    for turn in TURNS {
        press(&mut viewer, turn);
    }
    assert_eq!(
        viewer.render_tile(0, 0, &mut untouched),
        Err(Error::NoImage)
    );
    assert_eq!(untouched, [0xdeadbeef; 256]);
    // Keys during loading neither ended the ticket nor turned the picture beforehand.
    viewer
        .decoded(load, selection(), numbered(3, 2, None))
        .unwrap();
    assert_eq!(viewer.semantics().image_size, Some((3, 2)));

    let mut tile = [0; 256];
    for turn in TURNS {
        let stale = viewer.render_tile(0, 0, &mut tile).unwrap();
        for index in 0..geometry(128, 96).tiles() {
            let shown = viewer.render_tile(index, 0, &mut tile).unwrap();
            viewer.acknowledge(shown).unwrap();
        }
        let before = viewer.generation();
        for ignored in [
            KeyboardModifiers {
                left_control: true,
                ..Default::default()
            },
            KeyboardModifiers {
                right_alt: true,
                ..Default::default()
            },
            KeyboardModifiers {
                left_super: true,
                right_shift: true,
                ..Default::default()
            },
        ] {
            let chord = KeyboardEvent {
                key: turn.0,
                action: KeyAction::Press,
                modifiers: ignored,
            };
            viewer.input(Event::Key(chord)).unwrap();
        }
        for action in [KeyAction::Repeat, KeyAction::Release] {
            viewer.input(key(turn.0, action)).unwrap();
        }
        assert!(viewer.semantics().presented);
        assert_eq!(viewer.generation(), before);
        press(&mut viewer, turn);
        assert!(!viewer.semantics().presented);
        assert_eq!(viewer.generation(), before + 1);
        assert_eq!(viewer.acknowledge(stale), Err(Error::ObsoleteFrame));
    }

    // Right, left and both mirrors make a half turn; one more adds a quarter.
    viewer.input(key(PhysicalKey::R, KeyAction::Press)).unwrap();
    assert_eq!(viewer.semantics().image_size, Some((2, 3)));
    let turned = without_matte(frame(&viewer, 128, 96));
    assert_eq!(
        viewer.decoded(load, selection(), numbered(3, 2, None)),
        Err(Error::ObsoleteLoad)
    );
    viewer.detach_presentation().unwrap();
    let mut next = geometry(128, 96);
    next.epoch += 1;
    viewer.rebind_presentation(next).unwrap();
    assert_eq!(without_matte(frame(&viewer, 128, 96)), turned);

    for (orientation, size) in [(None, (3, 2)), (Some(Orientation::Rotate90), (2, 3))] {
        let load = viewer.begin(selection()).unwrap();
        viewer
            .decoded(load, selection(), numbered(3, 2, orientation))
            .unwrap();
        assert_eq!(viewer.semantics().image_size, Some(size));
        let fresh = showing(numbered(3, 2, orientation), 128, 96);
        assert_eq!(frame(&viewer, 128, 96), frame(&fresh, 128, 96));
        press(&mut viewer, TURNS[0]);
    }
}

#[test]
fn an_empty_window_says_so_and_counts_as_a_whole_frame() {
    for scale in [1, 2] {
        let mut v = Viewer::new(geometry(640, 400), scale).unwrap();
        let mut drawn = 0;
        for index in 0..geometry(640, 400).tiles() {
            let mut out = [0xdeadbeef; 256];
            let tile = v.render_tile(index, 0x10203, &mut out).unwrap();
            let count = tile.rectangle().bytes() / 4;
            assert!(out[count..].iter().all(|p| *p == 0xdeadbeef));
            if index == 0 {
                assert_eq!(out[0], v.window_matte());
            }
            drawn += out[..count]
                .iter()
                .filter(|p| **p != v.window_matte())
                .count();
            v.acknowledge(tile).unwrap();
        }
        assert!(drawn > 200, "{drawn}");
        assert!(v.semantics().presented);
        // Another contrast has another background, so the text is drawn again.
        v.input(Event::Appearance {
            high_contrast: true,
        })
        .unwrap();
        assert!(!v.semantics().presented);
        // A picture that opens replaces the text; its frame starts again.
        let load = v.begin(selection()).unwrap();
        assert!(!v.semantics().presented && !v.drawable());
        v.decode(load, selection(), PNG, limits(), &Cancellation::default())
            .unwrap();
        assert!(!v.semantics().presented && v.drawable());
    }
}

/// Whether a click at this place in the window does something.
fn pressed(viewer: &mut Viewer, x: u32, y: u32) -> bool {
    let before = viewer.generation();
    viewer.input(mouse(100 + x, 80 + y, true, true)).unwrap();
    viewer.input(mouse(100 + x, 80 + y, false, true)).unwrap();
    viewer.generation() != before
}

fn row_top(viewer: &Viewer, width: u16, height: u16) -> u32 {
    // At 100 % a picture larger than the window fills everything above the row.
    let picture = |row: &Vec<u32>| row.iter().all(|p| p & 0xff == 1);
    let rows = frame(viewer, width, height);
    rows.iter().take_while(|row| picture(row)).count() as u32
}

#[test]
fn the_buttons_do_what_the_keys_do_and_leave_the_picture_whole() {
    for (width, height, scale, percent) in [
        (320, 234, 1, 100),
        (900, 600, 1, 100),
        (640, 468, 2, 100),
        (1800, 900, 2, 100),
        (320, 260, 1, 200),
        (640, 520, 2, 200),
    ] {
        let start = || {
            let mut viewer = Viewer::new(geometry(width, height), scale).unwrap();
            viewer.set_text_percent(percent).unwrap();
            let load = viewer.begin(selection()).unwrap();
            let image = numbered(250, 200, None);
            viewer.decoded(load, selection(), image).unwrap();
            viewer
        };
        let mut viewer = start();
        let whole = without_matte(frame(&viewer, width, height));
        assert!(whole.len() > 100);
        viewer.command(Command::ZoomIn).unwrap();
        while viewer.pan().0 == 0 || viewer.pan().1 == 0 {
            viewer.command(Command::ZoomIn).unwrap();
        }
        let top = row_top(&viewer, width, height);
        let high = u32::from(height) - top;
        assert!((52 * scale..=140 * scale).contains(&high), "{high}");

        // Every place in the row either does nothing or what one of four keys does.
        let shown = |viewer: &Viewer| (viewer.semantics().zoom, viewer.semantics().image_size);
        let keys = [
            PhysicalKey::Equal,
            PhysicalKey::Minus,
            PhysicalKey::R,
            PhysicalKey::Digit0,
        ];
        let by_key = keys.map(|code| {
            let mut viewer = start();
            viewer.command(Command::Actual).unwrap();
            viewer.input(key(code, KeyAction::Press)).unwrap();
            shown(&viewer)
        });
        let mut found = [false; 4];
        let mut viewer = start();
        for y in (top..u32::from(height)).step_by(9) {
            for x in (0..u32::from(width)).step_by(9) {
                viewer.command(Command::Actual).unwrap();
                let before = viewer.semantics().image_size;
                if !pressed(&mut viewer, x, y) {
                    continue;
                }
                let same = by_key.iter().position(|key| *key == shown(&viewer));
                found[same.expect("a button without a key")] = true;
                if viewer.semantics().image_size != before {
                    viewer.command(Command::TurnLeft).unwrap();
                }
            }
        }
        assert_eq!(found, [true; 4], "{width}x{height}@{scale}");
    }
}

#[test]
fn a_drag_starts_only_on_the_picture_and_continues_over_the_buttons() {
    let mut viewer = showing(numbered(250, 200, None), 320, 234);
    for _ in 0..3 {
        viewer.command(Command::ZoomIn).unwrap();
    }
    let top = row_top(&viewer, 320, 234);
    let pan = viewer.pan();
    // Between the buttons and the edge: no button and no drag.
    viewer.input(mouse(101, 80 + top + 1, true, true)).unwrap();
    viewer
        .input(mouse(101, 80 + top - 30, true, false))
        .unwrap();
    assert_eq!(viewer.pan(), pan);
    viewer
        .input(mouse(101, 80 + top - 30, false, true))
        .unwrap();
    viewer.input(mouse(130, 80 + top - 10, true, true)).unwrap();
    viewer
        .input(mouse(130, 80 + top + 20, true, false))
        .unwrap();
    assert_eq!(viewer.pan(), (pan.0, pan.1 - 30));
}

#[test]
fn tab_walks_the_available_buttons_and_enter_presses_once() {
    let mut viewer = showing(numbered(250, 200, None), 320, 234);
    let plain = frame(&viewer, 320, 234);
    let tab = |viewer: &mut Viewer, shift| press(viewer, (PhysicalKey::Tab, shift, |m| m.clone()));
    // Enter without a chosen button does nothing.
    viewer
        .input(key(PhysicalKey::Enter, KeyAction::Press))
        .unwrap();
    assert_eq!(frame(&viewer, 320, 234), plain);
    // Backwards: not Fit, because it fits already, but Rotate.
    tab(&mut viewer, true);
    assert_ne!(frame(&viewer, 320, 234), plain);
    viewer
        .input(key(PhysicalKey::Space, KeyAction::Press))
        .unwrap();
    viewer
        .input(key(PhysicalKey::Space, KeyAction::Repeat))
        .unwrap();
    assert_eq!(viewer.semantics().image_size, Some((200, 250)));
    tab(&mut viewer, false);
    viewer
        .input(key(PhysicalKey::Enter, KeyAction::Press))
        .unwrap();
    let Zoom::Percent(first) = viewer.semantics().zoom else {
        panic!("Tab went on from Rotate to Zoom in")
    };
    // Until the largest size: the button stays chosen, and does nothing any more.
    for _ in 0..8 {
        viewer
            .input(key(PhysicalKey::Enter, KeyAction::Press))
            .unwrap();
    }
    assert!(first < 800);
    assert_eq!(viewer.semantics().zoom, Zoom::Percent(800));
    // A disabled button has no focus ring. Tab continues to Zoom out.
    let mut unmarked = showing(numbered(250, 200, None), 320, 234);
    unmarked.command(Command::TurnRight).unwrap();
    for _ in 0..8 {
        unmarked.command(Command::ZoomIn).unwrap();
    }
    assert!(frame(&viewer, 320, 234) == frame(&unmarked, 320, 234));
    tab(&mut viewer, false);
    viewer
        .input(key(PhysicalKey::Enter, KeyAction::Press))
        .unwrap();
    assert_eq!(viewer.semantics().zoom, Zoom::Percent(400));
    // Another window gets the keys: the mark goes away.
    let marked = frame(&viewer, 320, 234);
    viewer
        .input(Event::Cancel(CancelReason::FocusLost))
        .unwrap();
    assert_ne!(frame(&viewer, 320, 234), marked);
}

/// `PICTURE_BODY` in tools/run_image_viewer.py: the picture above one row of buttons.
#[test]
fn the_native_probe_expects_the_picture_above_one_row() {
    let mut viewer = showing(numbered(250, 200, None), 320, 484);
    for _ in 0..3 {
        viewer.command(Command::ZoomIn).unwrap();
    }
    assert_eq!(row_top(&viewer, 320, 484), 432);
}

#[test]
fn confirmed_light_repaints_the_empty_window_and_survives_a_load() {
    use nieuw_os_graphics::theme::{ORBITAAL_CONTRAST, ORBITAAL_DARK, ORBITAAL_LIGHT};
    let mut v = Viewer::new(geometry(4, 4), 1).unwrap();
    let normal = Event::Appearance {
        high_contrast: false,
    };
    v.input(normal).unwrap();
    let mut pixels = [0; 16];
    let dark = v.render_tile(0, v.window_matte(), &mut pixels).unwrap();
    v.input_with_theme(normal, true).unwrap();
    assert_eq!(v.window_matte(), ORBITAAL_LIGHT.background);
    assert_eq!(v.acknowledge(dark), Err(Error::ObsoleteFrame));
    // The matte for transparent image samples must not recolour the status.
    v.render_tile(0, ORBITAAL_DARK.background, &mut pixels)
        .unwrap();
    assert_eq!(pixels[0], ORBITAAL_LIGHT.background);
    let load = v.begin(selection()).unwrap();
    v.input(normal).unwrap();
    assert_eq!(v.window_matte(), ORBITAAL_DARK.background);
    v.input_with_theme(normal, true).unwrap();
    v.decoded(
        load,
        selection(),
        image(1, 1, Pixels::Rgba8(vec![255, 0, 0, 0])),
    )
    .unwrap();
    let light = v.render_tile(0, v.window_matte(), &mut pixels).unwrap();
    assert_eq!(pixels[0], ORBITAAL_LIGHT.background);
    v.input_with_theme(normal, true).unwrap();
    v.acknowledge(light).unwrap();
    v.input_with_theme(
        Event::Appearance {
            high_contrast: true,
        },
        true,
    )
    .unwrap();
    assert_eq!(v.window_matte(), ORBITAAL_CONTRAST.background);
    v.input_with_theme(normal, true).unwrap();
    v.detach_presentation().unwrap();
    assert_eq!(v.window_matte(), ORBITAAL_CONTRAST.background);
}

#[test]
fn text_size_reflows_the_controls_without_replacing_the_picture_or_load() {
    let mut v = Viewer::new(geometry(320, 260), 1).unwrap();
    let empty = frame(&v, 320, 260);
    v.set_text_percent(200).unwrap();
    assert_ne!(frame(&v, 320, 260), empty);
    let load = v.begin(selection()).unwrap();
    let pending = v.generation();
    v.set_text_percent(100).unwrap();
    assert_eq!(v.generation(), pending);
    v.decoded(load, selection(), numbered(250, 200, None))
        .unwrap();
    v.command(Command::TurnRight).unwrap();
    let before = frame(&v, 320, 260);
    let zoom = v.semantics().zoom;
    let size = v.semantics().image_size;
    v.set_text_percent(200).unwrap();
    assert_ne!(frame(&v, 320, 260), before);
    let generation = v.generation();
    v.set_text_percent(200).unwrap();
    assert_eq!(v.generation(), generation);
    assert_eq!(v.semantics().zoom, zoom);
    assert_eq!(v.semantics().image_size, size);
    v.set_text_percent(100).unwrap();
    assert_eq!(frame(&v, 320, 260), before);
}

#[test]
fn one_tab_press_selects_one_action_even_when_held() {
    for shift in [false, true] {
        let mut viewer = showing(numbered(250, 200, None), 320, 234);
        press(&mut viewer, (PhysicalKey::Tab, shift, |m| m.clone()));
        let selected = frame(&viewer, 320, 234);
        viewer
            .input(Event::Key(KeyboardEvent {
                key: PhysicalKey::Tab,
                action: KeyAction::Repeat,
                modifiers: KeyboardModifiers {
                    right_shift: shift,
                    ..Default::default()
                },
            }))
            .unwrap();
        assert!(
            frame(&viewer, 320, 234) == selected,
            "repeat moved focus, shift={shift}"
        );
    }
}

#[test]
fn reverse_tab_does_not_turn_the_picture_until_shift_is_released() {
    for button in [
        PhysicalKey::Enter,
        PhysicalKey::KeypadEnter,
        PhysicalKey::Space,
    ] {
        let mut viewer = showing(numbered(250, 200, None), 320, 234);
        press(&mut viewer, (PhysicalKey::Tab, true, |m| m.clone()));
        press(&mut viewer, (button, true, |m| m.clone()));
        assert_eq!(viewer.semantics().image_size, Some((250, 200)));
        viewer.input(key(button, KeyAction::Release)).unwrap();
        viewer.input(key(button, KeyAction::Press)).unwrap();
        assert_eq!(viewer.semantics().image_size, Some((200, 250)));
    }
}

#[test]
fn empty_focus_poll_restores_only_the_previous_toolbar_mark_without_acting() {
    let mut viewer = showing(numbered(250, 200, None), 320, 234);
    let enter = key(PhysicalKey::Enter, KeyAction::Press);
    let plain = frame(&viewer, 320, 234);
    viewer.visual_focus(true).unwrap();
    viewer.input(enter).unwrap();
    assert_eq!(frame(&viewer, 320, 234), plain);

    // Mark Rotate, then open a shell overlay. Neither a cancellation nor
    // pending input may use the old choice as an activation target.
    press(&mut viewer, (PhysicalKey::Tab, true, |m| m.clone()));
    let marked = frame(&viewer, 320, 234);
    assert_ne!(plain, marked);
    for reason in [CancelReason::Resync, CancelReason::FocusLost] {
        viewer.input(Event::Cancel(reason)).unwrap();
        viewer.visual_focus(false).unwrap();
    }
    viewer.input(enter).unwrap();
    assert_eq!(frame(&viewer, 320, 234), plain);
    viewer.visual_focus(true).unwrap();
    assert_eq!(frame(&viewer, 320, 234), marked);
    viewer.visual_focus(false).unwrap();
    assert_eq!(frame(&viewer, 320, 234), plain);
    viewer.visual_focus(true).unwrap();
    assert_eq!(frame(&viewer, 320, 234), marked);
    let generation = viewer.generation();
    viewer.visual_focus(true).unwrap();
    assert_eq!(viewer.generation(), generation);
    viewer.input(enter).unwrap();
    assert_eq!(viewer.semantics().image_size, Some((200, 250)));
}

#[test]
fn tab_after_focus_loss_does_not_depend_on_an_intervening_empty_poll() {
    for reverse in [false, true] {
        let traverse = |poll| {
            let mut viewer = showing(numbered(250, 200, None), 320, 234);
            press(&mut viewer, (PhysicalKey::Tab, reverse, |m| m.clone()));
            viewer
                .input(Event::Cancel(CancelReason::FocusLost))
                .unwrap();
            if poll {
                viewer.visual_focus(true).unwrap();
            }
            press(&mut viewer, (PhysicalKey::Tab, reverse, |m| m.clone()));
            viewer.visual_focus(true).unwrap();
            frame(&viewer, 320, 234)
        };
        assert!(traverse(false) == traverse(true), "reverse={reverse}");
    }
}

#[test]
fn suspended_action_expires_on_loading_resizing_or_becoming_unavailable() {
    for case in ["load", "resize", "disabled"] {
        let mut viewer = showing(numbered(250, 200, None), 320, 234);
        viewer
            .input(key(PhysicalKey::Tab, KeyAction::Press))
            .unwrap();
        viewer.input(Event::Cancel(CancelReason::Resync)).unwrap();
        match case {
            "load" => {
                let ticket = viewer.begin(selection()).unwrap();
                viewer.visual_focus(true).unwrap();
                viewer
                    .decoded(ticket, selection(), numbered(250, 200, None))
                    .unwrap();
            }
            "resize" => {
                viewer.detach_presentation().unwrap();
                assert_eq!(viewer.visual_focus(true), Err(Error::Detached));
                viewer
                    .rebind_presentation(Geometry {
                        epoch: 8,
                        ..geometry(340, 250)
                    })
                    .unwrap();
            }
            _ => {
                for _ in 0..8 {
                    viewer.command(Command::ZoomIn).unwrap();
                }
                assert_eq!(viewer.semantics().zoom, Zoom::Percent(800));
                viewer.visual_focus(true).unwrap();
                viewer.command(Command::Fit).unwrap();
            }
        }
        let generation = viewer.generation();
        viewer.visual_focus(true).unwrap();
        viewer
            .input(key(PhysicalKey::Enter, KeyAction::Press))
            .unwrap();
        assert_eq!(viewer.generation(), generation, "{case}");
        assert_eq!(viewer.semantics().zoom, Zoom::Fit);
    }
}

#[test]
fn returning_visual_focus_after_cancel_never_resumes_a_drag() {
    let mut viewer = loaded();
    viewer.command(Command::ZoomIn).unwrap();
    viewer.input(mouse(150, 100, true, true)).unwrap();
    let pan = viewer.pan();
    viewer.input(Event::Cancel(CancelReason::Resync)).unwrap();
    viewer.visual_focus(true).unwrap();
    assert!(!viewer.semantics().focused);
    viewer.input(mouse(140, 90, true, false)).unwrap();
    assert_eq!(viewer.pan(), pan);
}
