//! Image limits of the Hayro fork, end to end through `render_page` (#1064 review).
//! An integration test so the counting allocator stays outside the
//! `forbid(unsafe_code)` library crate.

use pdf_render::hayro::hayro_interpret::InterpreterSettings;
use pdf_render::hayro::hayro_syntax::Pdf;
use pdf_render::hayro::{PixmapSettings, Refusals, RenderCache};
use pdf_render::render_page;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

/// Records the largest single allocation per thread, so parallel tests do not mix.
struct Largest;

std::thread_local! {
    static LARGEST: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: every call forwards to `System` with the caller's layout unchanged; the
// thread-local is a `const`-initialised `Cell<usize>`, which neither allocates nor
// registers a destructor, so recording it cannot re-enter the allocator.
unsafe impl GlobalAlloc for Largest {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LARGEST.with(|l| l.set(l.get().max(layout.size())));
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract for `layout`.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        LARGEST.with(|l| l.set(l.get().max(layout.size())));
        // SAFETY: as above, for `alloc_zeroed`.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` was allocated by `System` with `layout` (all paths above forward).
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        LARGEST.with(|l| l.set(l.get().max(new_size)));
        // SAFETY: `ptr` came from `System` with `layout`; the caller upholds `realloc`'s contract.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Largest = Largest;

const MIB: usize = 1024 * 1024;

/// A 10×10 page that draws `/Im1` with `cm`, plus the given extra objects (from 6 on).
fn pdf(cm: &str, image: (&str, &[u8]), extra: &[(&str, &[u8])]) -> Pdf {
    let mut objects = vec![image];
    objects.extend_from_slice(extra);
    page(
        &format!("q {cm} cm /Im1 Do Q"),
        "/XObject << /Im1 5 0 R >>",
        &objects,
    )
}

/// A 10×10 page with `content` and `resources`; `streams` are objects 5, 6, ...
fn page(content: &str, resources: &str, streams: &[(&str, &[u8])]) -> Pdf {
    let mut objects: Vec<(String, Vec<u8>)> = vec![
        ("<< /Type /Catalog /Pages 2 0 R >>".into(), vec![]),
        ("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(), vec![]),
        (
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Contents 4 0 R \
                 /Resources << {resources} >> >>"
            ),
            vec![],
        ),
        (String::new(), content.as_bytes().to_vec()),
    ];
    for (dict, data) in streams {
        objects.push(((*dict).into(), data.to_vec()));
    }
    let mut out = b"%PDF-1.7\n".to_vec();
    for (index, (dict, data)) in objects.iter().enumerate() {
        out.extend(format!("{} 0 obj\n", index + 1).bytes());
        if index >= 3 {
            let dict = dict.strip_suffix(">>").unwrap_or("<<");
            out.extend(format!("{dict} /Length {} >>\nstream\n", data.len()).bytes());
            out.extend(data);
            out.extend(b"\nendstream\nendobj\n");
        } else {
            out.extend(format!("{dict}\nendobj\n").bytes());
        }
    }
    out.extend(b"trailer\n<< /Root 1 0 R >>\n%%EOF\n");
    Pdf::new(out).unwrap()
}

/// Render at scale 1 and return the centre pixel's alpha, the refusals and the largest
/// single allocation made while rendering.
fn render(pdf: &Pdf) -> (u8, Refusals, usize) {
    let pages = pdf.pages();
    let cache = RenderCache::new();
    LARGEST.with(|l| l.set(0));
    let (pixmap, refusals) = render_page(
        &pages[0],
        &cache,
        &InterpreterSettings::default(),
        &PixmapSettings::default(),
    )
    .unwrap();
    let largest = LARGEST.with(Cell::get);
    (pixmap.data()[5 * 10 + 5].a, refusals, largest)
}

const BLACK_GREY: &str = "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 \
                          /ColorSpace /DeviceGray /BitsPerComponent 8 >>";

#[test]
fn an_image_whose_mask_is_over_the_budget_is_not_drawn_without_it() {
    // Control: the same black pixel without a mask is drawn opaque.
    let (alpha, _, _) = render(&pdf("10 0 0 10 0 0", (BLACK_GREY, &[0]), &[]));
    assert_eq!(alpha, 255);
    // An all-zero (fully transparent) 1×1 soft mask whose RunLength stream decodes past
    // the 64 MiB filter cap: the mask is refused, so the image must not appear.
    let masked = BLACK_GREY.replace(">>", "/SMask 6 0 R >>");
    let mut bomb = [129_u8, 0].repeat(64 * 8192 + 1);
    bomb.push(128);
    let mask = "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 \
                /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /RunLengthDecode >>";
    let (alpha, refusals, _) = render(&pdf("10 0 0 10 0 0", (&masked, &[0]), &[(mask, &bomb)]));
    assert_eq!(alpha, 0, "image drawn without its refused mask");
    assert_eq!(refusals.undecoded, 1, "refusal not reported");
}

#[test]
fn packed_samples_are_bounded_before_they_are_expanded() {
    // A 1-bit 32768×4096 raw image from one byte of data: its 8-bit expansion would be
    // 128 MiB. It is refused before that allocation.
    let image = "<< /Type /XObject /Subtype /Image /Width 32768 /Height 4096 \
                 /ColorSpace /DeviceGray /BitsPerComponent 1 >>";
    let (alpha, refusals, largest) = render(&pdf("10 0 0 10 0 0", (image, &[0]), &[]));
    assert!(largest < 64 * MIB, "largest allocation {largest} bytes");
    assert_eq!(alpha, 0);
    assert_eq!(refusals.undecoded, 1, "refusal not reported");
    // Just within the budget (one byte per sample, 64 MiB) the image still decodes.
    let image = "<< /Type /XObject /Subtype /Image /Width 16384 /Height 4096 \
                 /ColorSpace /DeviceGray /BitsPerComponent 1 >>";
    let (alpha, _, largest) = render(&pdf("10 0 0 10 0 0", (image, &[0]), &[]));
    assert_eq!(alpha, 255);
    assert!(largest <= 64 * MIB, "largest allocation {largest} bytes");
}

#[test]
fn the_rgb_copy_of_a_one_component_image_is_bounded_too() {
    // J F7: a 1-component Separation image passes the one-byte-per-sample check, but its
    // RGB copy is three bytes per pixel: 16384×4096 1-bit from one byte would allocate
    // 192 MiB. Refused before that copy; the 64 MiB sample expansion is the largest.
    let separation = "/ColorSpace [/Separation /Spot /DeviceRGB << /FunctionType 2 \
                      /Domain [0 1] /C0 [1 1 1] /C1 [0 0 0] /N 1 >>]";
    let image = |width: u32, height: u32| {
        format!(
            "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} \
             {separation} /BitsPerComponent 1 >>"
        )
    };
    let (alpha, refusals, largest) =
        render(&pdf("10 0 0 10 0 0", (&image(16384, 4096), &[0]), &[]));
    assert!(largest <= 64 * MIB, "largest allocation {largest} bytes");
    assert_eq!(alpha, 0);
    assert_eq!(refusals.undecoded, 1, "refusal not reported");
    // Control: a small Separation image is drawn and nothing is reported.
    let (alpha, refusals, _) = render(&pdf("10 0 0 10 0 0", (&image(8, 8), &[0; 8]), &[]));
    assert_eq!(alpha, 255);
    assert_eq!(refusals, Refusals::default());
    // The same for an Indexed image with an RGB palette (Codex on #1064).
    let indexed = "<< /Type /XObject /Subtype /Image /Width 16384 /Height 4096 \
                   /ColorSpace [/Indexed /DeviceRGB 1 <FF000000FF00>] /BitsPerComponent 1 >>";
    let (alpha, refusals, largest) = render(&pdf("10 0 0 10 0 0", (indexed, &[0]), &[]));
    assert!(largest <= 64 * MIB, "largest allocation {largest} bytes");
    assert_eq!(alpha, 0);
    assert_eq!(refusals.undecoded, 1, "refusal not reported");
}

#[test]
fn content_under_a_soft_mask_whose_form_is_refused_is_not_drawn() {
    // Control: the black fill is drawn without the graphics-state mask.
    let fill = "0 0 10 10 re f";
    let (alpha, _, _) = render(&page(fill, "", &[]));
    assert_eq!(alpha, 255);
    // An /Alpha soft mask whose /G form decodes past the 64 MiB filter cap (RunLength of
    // spaces). Upstream dropped the mask and drew the fill; the fork refuses the mask, so
    // nothing under it is drawn, and reports it.
    let mut bomb = [129_u8, b' '].repeat(64 * 8192 + 1);
    bomb.push(128);
    let form = "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] \
                /Group << /S /Transparency >> /Filter /RunLengthDecode >>";
    let resources = "/ExtGState << /GS1 << /SMask << /S /Alpha /G 5 0 R >> >> >>";
    let (alpha, refusals, _) = render(&page(
        &format!("/GS1 gs {fill}"),
        resources,
        &[(form, &bomb)],
    ));
    assert_eq!(alpha, 0, "content drawn without its refused soft mask");
    assert_eq!(refusals.undecoded, 1, "refusal not reported");
}

#[test]
fn a_mixed_resize_is_bounded_in_work_not_only_in_output() {
    // One axis up, the other down: 1×N drawn 4096 wide and 1 high. The box resize visits
    // 4096 × N source pixels for a 4096×1 output; the bound is 2^28 = 4096 × 65536.
    let column = |rows: u32| {
        let dict = format!(
            "<< /Type /XObject /Subtype /Image /Width 1 /Height {rows} \
             /ColorSpace /DeviceGray /BitsPerComponent 1 >>"
        );
        render(&pdf("4096 0 0 1 0 0", (&dict, &[0]), &[])).1
    };
    assert_eq!(
        column(65537),
        Refusals {
            images: 1,
            ..Refusals::default()
        }
    );
    assert_eq!(column(1024), Refusals::default());
}

#[test]
fn an_image_axis_beyond_u16_is_refused_and_counted() {
    // 65536×1 at native scale: within the pixel budget, but the pixmap's u16 width would
    // wrap to 0. Refused and counted; 65535 still fits.
    let wide = |width: usize| {
        let dict = format!(
            "<< /Type /XObject /Subtype /Image /Width {width} /Height 1 \
             /ColorSpace /DeviceGray /BitsPerComponent 8 >>"
        );
        render(&pdf(
            &format!("{width} 0 0 1 0 0"),
            (&dict, &vec![0; width]),
            &[],
        ))
        .1
    };
    assert_eq!(
        wide(65536),
        Refusals {
            images: 1,
            ..Refusals::default()
        }
    );
    assert_eq!(wide(65535), Refusals::default());
}

#[test]
fn raw_image_data_is_narrowed_before_it_is_copied() {
    // Codex P2 r4876043179: an unfiltered 1×1 8-bit image with 16 MiB of raw data. No
    // filter stage bounds it, and the direct 8-bit path copied the whole raw stream
    // before truncating it to one sample.
    let raw = vec![0_u8; 16 * MIB];
    let (alpha, refusals, largest) = render(&pdf("10 0 0 10 0 0", (BLACK_GREY, &raw), &[]));
    assert_eq!(alpha, 255);
    assert_eq!(refusals, Refusals::default());
    assert!(largest < MIB, "largest allocation {largest} bytes");
}

#[test]
fn raw_soft_mask_data_is_narrowed_before_it_is_copied() {
    // The same for the 8-bit fast path of a soft mask: one opaque sample, 16 MiB raw.
    let masked = BLACK_GREY.replace(">>", "/SMask 6 0 R >>");
    let mask = "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 \
                /ColorSpace /DeviceGray /BitsPerComponent 8 >>";
    let raw = vec![0xff_u8; 16 * MIB];
    let (alpha, refusals, largest) =
        render(&pdf("10 0 0 10 0 0", (&masked, &[0]), &[(mask, &raw)]));
    assert_eq!(alpha, 255);
    assert_eq!(refusals, Refusals::default());
    assert!(largest < MIB, "largest allocation {largest} bytes");
}

const HEX_FORM: &str = "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] \
                        /Filter /ASCIIHexDecode >>";

#[test]
fn ascii_hex_padding_reserves_no_memory() {
    // Codex P2 r4876702219: ASCIIHex reserved half its input before decoding, so a form
    // padded with 100 MiB of whitespace reserved 50 MiB for a few bytes of output.
    let mut hex: Vec<u8> = b"0 0 10 10 re f"
        .iter()
        .flat_map(|b| format!("{b:02X}").into_bytes())
        .collect();
    hex.extend(vec![b' '; 100 * MIB]);
    let doc = page("/Fm0 Do", "/XObject << /Fm0 5 0 R >>", &[(HEX_FORM, &hex)]);
    let (alpha, refusals, largest) = render(&doc);
    assert_eq!(alpha, 255);
    assert_eq!(refusals, Refusals::default());
    assert!(largest < MIB, "largest allocation {largest} bytes");
}

#[test]
fn ascii_hex_output_over_the_cap_is_refused_before_it_is_allocated() {
    // Codex P2 r4876702219: 64 MiB + 1 bytes of output from whitespace-free hex digits.
    let hex = b"00".repeat(64 * MIB + 1);
    let doc = page("/Fm0 Do", "/XObject << /Fm0 5 0 R >>", &[(HEX_FORM, &hex)]);
    let (alpha, refusals, largest) = render(&doc);
    assert_eq!(alpha, 0);
    assert_eq!(refusals.undecoded, 1);
    assert!(largest < MIB, "largest allocation {largest} bytes");
}

/// A black fill under an opaque alpha mask (object 5) whose `/TR` is the Type0 function
/// `samples` (object 6), one 8-bit sample per input step.
fn sampled_transfer(samples: &[u8]) -> Pdf {
    let function = format!(
        "<< /FunctionType 0 /Domain [0 1] /Range [0 1] /BitsPerSample 8 /Size [{}] >>",
        samples.len()
    );
    page(
        "/G0 gs 0 0 10 10 re f",
        "/ExtGState << /G0 << /Type /ExtGState /SMask << /S /Alpha /G 5 0 R /TR 6 0 R >> >> >>",
        &[
            (
                "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] \
                 /Group << /S /Transparency >> >>",
                b"0 0 10 10 re f",
            ),
            (&function, samples),
        ],
    )
}

#[test]
fn sampled_function_expansion_is_bounded_before_it_is_allocated() {
    // Codex P1 r4876819900: every sample of a Type0 function becomes an f32, so 16 MiB + 1
    // samples expanded to 64 MiB + 4 bytes, past the decode budget, before any check.
    let (alpha, refusals, _) = render(&sampled_transfer(&[255, 255]));
    assert_eq!((alpha, refusals), (255, Refusals::default()));
    let samples = vec![255_u8; 16 * MIB + 1];
    let (alpha, refusals, largest) = render(&sampled_transfer(&samples));
    assert_eq!(alpha, 0);
    assert_eq!(refusals.undecoded, 1);
    assert!(largest < MIB, "largest allocation {largest} bytes");
}

#[test]
fn slow_sample_paths_ignore_bytes_after_the_last_pixel() {
    let raw = vec![0_u8; 4 * MIB];
    for parameters in ["8 /Decode [0.1 0.9]", "16"] {
        let image = BLACK_GREY.replace("Component 8", &format!("Component {parameters}"));
        let (alpha, refusals, largest) = render(&pdf("10 0 0 10 0 0", (&image, &raw), &[]));
        assert_eq!(alpha, 255);
        assert_eq!(refusals, Refusals::default());
        assert!(largest < MIB, "{parameters}: allocated {largest} bytes");
    }
}

#[test]
fn device_n_bounds_the_widest_alternate_before_converting_samples() {
    // At 2049 rows, two and three bytes per pixel fit, but four exceed 64 MiB.
    let tint = "<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [1 1 1 1] /N 1 >>";
    let nested = format!("[/DeviceN [/A /B] /DeviceCMYK {tint}]");
    for alternate in ["/DeviceCMYK", nested.as_str()] {
        let image = |rows| {
            format!(
                "<< /Type /XObject /Subtype /Image /Width 8192 /Height {rows} \
                 /ColorSpace [/DeviceN [/C /D] {alternate} {tint}] /BitsPerComponent 1 >>"
            )
        };
        let (alpha, refusals, largest) = render(&pdf("10 0 0 10 0 0", (&image(2049), &[0]), &[]));
        assert_eq!(alpha, 0);
        assert_eq!(refusals.undecoded, 1);
        assert!(largest < MIB, "allocated {largest} bytes before refusal");
        let (alpha, refusals, _) = render(&pdf("10 0 0 10 0 0", (&image(1), &[0; 2048]), &[]));
        assert_eq!(alpha, 255);
        assert_eq!(refusals, Refusals::default());
    }
}

#[test]
fn a_mixed_resize_never_upscales_the_working_buffer() {
    for (width, height, matrix) in [(2, 1024, "8192 0 0 512 0 0"), (1024, 2, "512 0 0 8192 0 0")] {
        let dict = format!(
            "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} \
             /ColorSpace /DeviceGray /BitsPerComponent 8 >>"
        );
        let (alpha, refusals, largest) = render(&pdf(matrix, (&dict, &[0; 2048]), &[]));
        assert_eq!(alpha, 255);
        assert_eq!(refusals, Refusals::default());
        assert!(largest < MIB, "allocated {largest} bytes for {matrix}");
    }
}

#[test]
fn color_key_samples_stop_at_the_last_pixel() {
    let raw = vec![0_u8; 2 * MIB];
    for parameters in ["8 /Decode [0.1 0.9]", "16"] {
        let image = BLACK_GREY.replace(
            "Component 8",
            &format!("Component {parameters} /Mask [0 0]"),
        );
        let (alpha, refusals, largest) = render(&pdf("10 0 0 10 0 0", (&image, &raw), &[]));
        assert_eq!((alpha, refusals), (0, Refusals::default()));
        assert!(largest < MIB, "{parameters}: allocated {largest} bytes");
    }
}

#[test]
fn a_refused_graphics_transfer_invalidates_the_luminosity_mask() {
    // One f32 beyond the 64 MiB decoded limit. No large input is needed.
    let masked = |transfer: &str| {
        let form = format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] \
             /Group << /S /Transparency /CS /DeviceGray >> \
             /Resources << /ExtGState << /Ink << {transfer} >> >> >> >>"
        );
        page(
            "/G0 gs 0 0 10 10 re f",
            "/ExtGState << /G0 << /SMask << /S /Luminosity /G 5 0 R >> >> >>",
            &[
                (&form, b"/Ink gs 1 g 0 0 10 10 re f"),
                (
                    "<< /FunctionType 0 /Domain [0 1] /Range [0 1] /BitsPerSample 8 /Size [16777217] >>",
                    &[],
                ),
            ],
        )
    };
    let (alpha, refusals, _) = render(&masked("/TR /Identity"));
    assert_eq!((alpha, refusals), (255, Refusals::default()));
    for transfer in ["/TR 6 0 R", "/TR2 6 0 R", "/TR /Identity /TR2 6 0 R"] {
        let (alpha, refusals, _) = render(&masked(transfer));
        assert_eq!(alpha, 0, "{transfer}");
        assert_eq!(refusals.undecoded, 1, "{transfer}");
    }
}

#[test]
fn refused_stencil_pattern_counts_the_rejected_buffer_once() {
    use pdf_render::hayro::{RenderSettings, render};
    use std::num::NonZeroU64;

    let document = page(
        "/Pattern cs /P0 scn 10 0 0 10 0 0 cm /Im1 Do",
        "/Pattern << /P0 5 0 R >> /XObject << /Im1 6 0 R >>",
        &[
            (
                "<< /Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] /XStep 10 /YStep 10 /Resources << >> >>",
                b"0 0 10 10 re f",
            ),
            (
                "<< /Type /XObject /Subtype /Image /ImageMask true /Width 1 /Height 1 /BitsPerComponent 1 >>",
                &[0],
            ),
        ],
    );
    let pages = document.pages();
    for (limit, alpha, skipped) in [(100, 255, 0), (99, 0, 1)] {
        let settings = RenderSettings {
            max_pixels: NonZeroU64::new(limit),
            ..Default::default()
        };
        let cache = RenderCache::new();
        let image = render(
            &pages[0],
            &cache,
            &InterpreterSettings::default(),
            &settings,
            &PixmapSettings::default(),
        );
        assert_eq!(image.data()[55].a, alpha);
        assert_eq!(
            cache.take_refusals(),
            Refusals {
                sub_pixmaps: skipped,
                ..Refusals::default()
            }
        );
    }
}

#[test]
fn refused_tint_invalidates_luminosity_mask_for_both_paints() {
    for space in [
        "/DeviceGray",
        "[/Separation /Ink /DeviceGray 6 0 R]",
        "[/DeviceN [/Ink] /DeviceGray 6 0 R]",
    ] {
        let form = format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] \
             /Group << /S /Transparency /CS /DeviceGray >> \
             /Resources << /ColorSpace << /Spot {space} >> >> >>"
        );
        for content in [
            "/Spot cs 1 sc 0 0 10 10 re f",
            "/Spot CS 1 SC 10 w 0 5 m 10 5 l S",
        ] {
            let doc = page(
                "/G0 gs 0 0 10 10 re f",
                "/ExtGState << /G0 << /SMask << /S /Luminosity /G 5 0 R >> >> >>",
                &[
                    (&form, content.as_bytes()),
                    (
                        "<< /FunctionType 0 /Domain [0 1] /Range [0 1] /BitsPerSample 8 /Size [16777217] >>",
                        &[],
                    ),
                ],
            );
            let (alpha, refused, _) = render(&doc);
            let valid = space == "/DeviceGray";
            assert_eq!(alpha, if valid { 255 } else { 0 }, "{space} {content}");
            assert_eq!(
                refused.undecoded,
                if valid { 0 } else { 1 },
                "{space} {content}"
            );
        }
    }
}

#[test]
fn refused_resize_pair_leaves_the_full_budget_for_later_images() {
    use pdf_render::hayro::{RenderSettings, render};
    use std::num::NonZeroU64;
    let tall = BLACK_GREY.replace("/Height 1", "/Height 100");
    let square = tall
        .replace("/Height 100", "/Height 10")
        .replace("/Width 1 ", "/Width 10 ");
    for (image, mask) in [(BLACK_GREY, tall.as_str()), (tall.as_str(), BLACK_GREY)] {
        let paired = image.replace(">>", "/SMask 6 0 R >>");
        // Both working buffers fit, but the taller component exceeds the resize work bound.
        let doc = page(
            "q 100 0 0 1 0 0 cm /Pair Do Q q 10 0 0 10 0 0 cm /Good Do /Good Do /Good Do /Good Do Q",
            "/XObject << /Pair 5 0 R /Good 7 0 R >>",
            &[
                (&paired, &[0; 100]),
                (mask, &[255; 100]),
                (&square, &[0; 100]),
            ],
        );
        let cache = RenderCache::new();
        let image = render(
            &doc.pages()[0],
            &cache,
            &InterpreterSettings::default(),
            &RenderSettings {
                max_pixels: NonZeroU64::new(100),
                ..Default::default()
            },
            &PixmapSettings::default(),
        );
        assert_eq!(image.data()[55].a, 255);
        assert_eq!(
            cache.take_refusals(),
            Refusals {
                images: 1,
                ..Refusals::default()
            }
        );
    }
}

#[test]
fn refused_image_tints_cannot_brighten_a_luminosity_mask() {
    for space in [
        "/DeviceGray",
        "[/Separation /Ink /DeviceGray 7 0 R]",
        "[/DeviceN [/Ink] /DeviceGray 7 0 R]",
    ] {
        let form = format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] \
             /Group << /S /Transparency /CS /DeviceGray >> \
             /Resources << /ColorSpace << /Spot {space} >> /XObject << /Im 6 0 R >> >> >>"
        );
        for selected in [space, "/Spot"] {
            let image = BLACK_GREY.replace("/DeviceGray", selected);
            let doc = page(
                "/G0 gs 0 0 10 10 re f",
                "/ExtGState << /G0 << /SMask << /S /Luminosity /G 5 0 R >> >> >>",
                &[
                    (&form, b"10 0 0 10 0 0 cm /Im Do"),
                    (&image, &[255]),
                    (
                        "<< /FunctionType 0 /Domain [0 1] /Range [0 1] /BitsPerSample 8 /Size [16777217] >>",
                        &[],
                    ),
                ],
            );
            let (alpha, refused, _) = render(&doc);
            let valid = space == "/DeviceGray";
            assert_eq!(alpha, if valid { 255 } else { 0 }, "{space} {selected}");
            assert_eq!(
                refused.undecoded,
                if valid { 0 } else { 1 },
                "{space} {selected}"
            );
        }
    }
}

/// A 1×1 baseline JPEG of the image codec's fixtures.
const JPEG: &[u8] = include_bytes!("../../image-codec/fixtures/edge-1x1-baseline.jpg");

/// `/Im1` as a JPEG with this size in the PDF, over the left half; a black square in the right half.
fn beside_a_square(width: u32, height: u32, jpeg: &[u8]) -> Pdf {
    let image = format!(
        "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} \
         /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode >>"
    );
    page(
        "q 4 0 0 10 0 0 cm /Im1 Do Q 5 0 5 10 re f",
        "/XObject << /Im1 5 0 R >>",
        &[(&image, jpeg)],
    )
}

/// The start of the frame header: marker, length, precision, height, width.
fn frame() -> usize {
    JPEG.windows(2).position(|w| w == [0xff, 0xc0]).unwrap()
}

#[test]
fn a_jpeg_without_a_size_in_its_frame_header_is_refused() {
    for (height, width) in [([0, 0], 16384_u16.to_be_bytes()), ([0, 1], [0, 0])] {
        let mut jpeg = JPEG.to_vec();
        jpeg[frame() + 5..][..2].copy_from_slice(&height);
        jpeg[frame() + 7..][..2].copy_from_slice(&width);
        let (alpha, refusals, largest) = render(&beside_a_square(16384, 1, &jpeg));
        assert!(largest < MIB, "largest allocation {largest} bytes");
        assert_eq!(refusals.undecoded, 1, "refusal not reported");
        assert_eq!(alpha, 255, "the rest of the page is missing");
    }
}

#[test]
fn a_jpeg_without_its_end_marker_is_still_drawn() {
    let (body, end) = JPEG.split_at(JPEG.len() - 2);
    assert_eq!(end, [0xff, 0xd9]);
    for jpeg in [JPEG, body] {
        let image = "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 \
                     /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode >>";
        let (alpha, refusals, _) = render(&pdf("10 0 0 10 0 0", (image, jpeg), &[]));
        assert_eq!((alpha, refusals.undecoded), (255, 0));
    }
}
