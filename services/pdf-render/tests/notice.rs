//! U's host tests for the skipped-content notice (#1064 c7585353366, amended in
//! c7592713603 and in U's reply to A, 10 Dec). Host evidence only: U accepts the notice
//! for FR-A04 when the native viewer shows it.

use pdf_render::hayro::hayro_interpret::InterpreterSettings;
use pdf_render::hayro::hayro_syntax::Pdf;
use pdf_render::hayro::{PixmapSettings, Refusals, RenderCache};
use pdf_render::notice::{Announcer, Notice, page_drawn};
use pdf_render::render_page;

const PARTIAL: &str = "Een deel van deze pagina kan niet worden weergegeven.";
const NOTHING: &str = "Deze pagina kan niet worden weergegeven.";
const TITLE: &str = "UNIQUE-TITLE-9c2e41";
const TEXT: &str = "UNIQUE-TEXT-7f3a08";

fn stream(dict: &str, body: &[u8]) -> Vec<u8> {
    let mut s = format!("<< {dict} /Length {} >>\nstream\n", body.len()).into_bytes();
    s.extend(body);
    s.extend(b"\nendstream");
    s
}

/// A 10×10 page titled [`TITLE`] with the given `/Contents` and `/Resources`; objects
/// from 4 on.
fn doc(contents: &str, resources: &str, objects: &[(u32, Vec<u8>)]) -> Pdf {
    let mut data = format!(
        "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
         2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
         3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Contents {contents} \
         /Resources << {resources} >> >>\nendobj\n"
    )
    .into_bytes();
    for (num, body) in objects {
        data.extend(format!("{num} 0 obj\n").as_bytes());
        data.extend(body);
        data.extend(b"\nendobj\n");
    }
    data.extend(
        format!("trailer\n<< /Root 1 0 R /Info << /Title ({TITLE}) >> >>\n%%EOF\n").as_bytes(),
    );
    Pdf::new(data).unwrap()
}

/// Content that shows [`TEXT`] and fills the page red.
fn content() -> Vec<u8> {
    stream(
        "",
        format!("BT ({TEXT}) Tj ET 1 0 0 rg 0 0 10 10 re f").as_bytes(),
    )
}

/// A RunLength content stream one run past the 64 MiB filter cap, so it is refused.
fn content_over_the_cap() -> Vec<u8> {
    let mut data = [129, b' '].repeat(64 * 1024 * 1024 / 128 + 1);
    data.push(128);
    stream("/Filter /RunLengthDecode", &data)
}

/// A 1×65537 image drawn 4096 wide: its resize is over the work bound, so it is refused
/// while the rest of the page draws (as in `image_limits.rs`).
fn refused_image() -> Vec<u8> {
    stream(
        "/Type /XObject /Subtype /Image /Width 1 /Height 65537 \
         /ColorSpace /DeviceGray /BitsPerComponent 1",
        &[0],
    )
}

fn render(pdf: &Pdf) -> Refusals {
    let pages = pdf.pages();
    let cache = RenderCache::new();
    render_page(
        &pages[0],
        &cache,
        &InterpreterSettings::default(),
        &PixmapSettings::default(),
    )
    .unwrap()
    .1
}

fn notice(pdf: &Pdf) -> Notice {
    let refusals = render(pdf);
    Notice::of(refusals, page_drawn(&refusals))
}

/// The page with a refused image, the page whose only content stream is refused, and a
/// clean page.
fn image_page() -> Pdf {
    let image = stream(
        "",
        format!("BT ({TEXT}) Tj ET q 4096 0 0 1 0 0 cm /Im1 Do Q").as_bytes(),
    );
    doc(
        "4 0 R",
        "/XObject << /Im1 5 0 R >>",
        &[(4, image), (5, refused_image())],
    )
}
fn refused_page() -> Pdf {
    doc("4 0 R", "", &[(4, content_over_the_cap())])
}
fn clean_page() -> Pdf {
    doc("4 0 R", "", &[(4, content())])
}

/// Test 1: the notice appears exactly when a refusal count of the page is above 0, for
/// every counter, including a refused content stream.
#[test]
fn the_notice_shows_exactly_when_something_was_refused() {
    assert_eq!(Notice::of(Refusals::default(), true), Notice::None);
    assert_eq!(Notice::of(Refusals::default(), true).text(), None);
    let one = |set: fn(&mut Refusals)| {
        let mut r = Refusals::default();
        set(&mut r);
        Notice::of(r, true).text()
    };
    assert!(one(|r| r.images = 1).is_some());
    assert!(one(|r| r.sub_pixmaps = 1).is_some());
    assert!(one(|r| r.undecoded = 1).is_some());
    assert!(one(|r| r.contents = 1).is_some());
    // End to end through the renderer.
    assert_eq!(notice(&clean_page()), Notice::None);
    assert_eq!(notice(&image_page()).text(), Some(PARTIAL));
    assert_eq!(notice(&refused_page()).text(), Some(NOTHING));
}

/// Test 2: the text holds no bytes of the document, only one of the two fixed texts.
#[test]
fn the_text_holds_no_document_content() {
    for pdf in [image_page(), refused_page()] {
        let text = notice(&pdf).text().unwrap();
        assert!(text == PARTIAL || text == NOTHING);
        for unique in [TITLE, TEXT] {
            assert!(!text.contains(unique));
        }
        // No count and no internal name either.
        assert!(!text.bytes().any(|b| b.is_ascii_digit()));
    }
}

/// Test 3: the announcement fires once per page change, not on a redraw; turning back
/// announces again, and a page without refusals announces nothing.
#[test]
fn the_announcement_fires_once_per_page_change() {
    let mut a = Announcer::default();
    assert_eq!(a.show(1, Notice::Partial), Some(PARTIAL));
    assert_eq!(a.show(1, Notice::Partial), None);
    assert_eq!(a.show(2, Notice::None), None);
    assert_eq!(a.show(1, Notice::Partial), Some(PARTIAL));
    assert_eq!(a.show(3, Notice::Nothing), Some(NOTHING));
    assert_eq!(a.show(3, Notice::Nothing), None);
    // U's R1: a notice that appears on a redraw of the same page is announced once.
    assert_eq!(a.show(4, Notice::None), None);
    assert_eq!(a.show(4, Notice::Partial), Some(PARTIAL));
    assert_eq!(a.show(4, Notice::Partial), None);
}

/// Test 4: the whole-page text when nothing was drawn: the page's only content stream
/// was refused.
#[test]
fn the_whole_page_text_is_used_when_nothing_was_drawn() {
    let refusals = render(&refused_page());
    assert_eq!(refusals.contents, 1);
    assert!(!page_drawn(&refusals));
    assert_eq!(Notice::of(refusals, false).text(), Some(NOTHING));
}

/// Test 5 (U's addition): the text follows the renderer's `drawn` signal, not the
/// counter. Presenter level: a refused stream with something drawn gives the partial
/// text. Renderer fact: under B's per-page rule, two streams with one refused draw
/// nothing, so the renderer passes `drawn = false`.
#[test]
fn the_text_follows_the_drawn_signal_not_the_counter() {
    let contents = Refusals {
        contents: 1,
        ..Refusals::default()
    };
    assert_eq!(Notice::of(contents, true).text(), Some(PARTIAL));
    assert_eq!(Notice::of(contents, false).text(), Some(NOTHING));

    let two = doc(
        "[4 0 R 5 0 R]",
        "",
        &[(4, content()), (5, content_over_the_cap())],
    );
    let refusals = render(&two);
    assert_eq!(refusals.contents, 1);
    assert!(!page_drawn(&refusals));
    assert_eq!(
        Notice::of(refusals, page_drawn(&refusals)).text(),
        Some(NOTHING)
    );
}
