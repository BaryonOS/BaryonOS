//! FR-A04: the notice for skipped page content (U's spec on #1064,
//! c7585353366, amended in c7592713603).
//!
//! This is the only source of the two texts; the viewer must not compose its
//! own. The texts carry no document content and no counts. The viewer shows
//! [`Notice::text`] in a status line in its chrome and gives the same text to
//! a SEM1 `Role::Status` node, which `ui/native` announces with
//! `Live::Polite`. [`Announcer`] fires once per page change, never for a redraw.

use hayro::Refusals;

/// What the status line of the shown page says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// Nothing was refused: no status line.
    None,
    /// Something was refused, but part of the page was drawn.
    Partial,
    /// Nothing of the page could be drawn.
    Nothing,
}

const PARTIAL: &str = "Een deel van deze pagina kan niet worden weergegeven.";
const NOTHING: &str = "Deze pagina kan niet worden weergegeven.";

impl Notice {
    /// The notice for one rendered page. `drawn` is the renderer's own signal
    /// (see [`page_drawn`]), never derived here from the counters.
    pub fn of(refusals: Refusals, drawn: bool) -> Self {
        if refusals == Refusals::default() {
            Self::None
        } else if drawn {
            Self::Partial
        } else {
            Self::Nothing
        }
    }

    /// The visible text, which is also the SEM1 status text.
    pub fn text(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Partial => Some(PARTIAL),
            Self::Nothing => Some(NOTHING),
        }
    }
}

/// Whether anything of the page content was drawn, as the renderer knows it.
/// The fork refuses a page's content as a whole (B's decision c7592737982), so
/// a refused content stream means nothing was drawn.
// shortcut: a page whose only drawing is a refused image or a refused Form
// XObject counts as drawn, so it gets the partial text (U c7593452634);
// upgrade to a device-level "painted" flag if U asks.
pub fn page_drawn(refusals: &Refusals) -> bool {
    refusals.contents == 0
}

/// Announces a notice politely once per page change, not again on a redraw;
/// a changed notice on the same page (a later render that refused something)
/// is announced. Keep one `Announcer` per opened document: page numbers are
/// only unique within a document.
#[derive(Debug, Default)]
pub struct Announcer {
    shown: Option<(u32, Notice)>,
}

impl Announcer {
    /// Call on every draw of page `page`; returns the text to announce, if any.
    pub fn show(&mut self, page: u32, notice: Notice) -> Option<&'static str> {
        if self.shown == Some((page, notice)) {
            return None;
        }
        self.shown = Some((page, notice));
        notice.text()
    }
}
