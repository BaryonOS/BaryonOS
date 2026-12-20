//! FR-A04: the notice for skipped page content (U's spec on #1064,
//! c7585353366, amended in c7592713603).
//!
//! This is the only source of the two texts; the viewer must not compose its
//! own. The texts carry no document content and no counts. The viewer shows
//! [`Notice::text`] in a status line in its chrome and gives the same text to
//! a SEM1 `Role::Status` node, which `ui/native` announces with
//! `Live::Polite`. [`Announcer`] announces a nonempty notice when the page
//! or its notice changes. An unchanged redraw stays silent.

use crate::{InterpreterSettings, Page, Pixmap, PixmapSettings, RenderCache, RenderError};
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

const PARTIAL: &str = if cfg!(feature = "locale-nl") {
    "Een deel van deze pagina kan niet worden weergegeven."
} else {
    "Part of this page cannot be displayed."
};
const NOTHING: &str = if cfg!(feature = "locale-nl") {
    "Deze pagina kan niet worden weergegeven."
} else {
    "This page cannot be displayed."
};

impl Notice {
    /// The notice for one rendered page. `drawn` is the renderer's own signal
    /// (see [`render_with_notice`]), never derived here from the counters.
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

/// Render the document layer once, before the viewer adds its page background.
/// A refused object may be the only mark on a valid content stream. Only
/// inspect coverage after a refusal, without exposing document data to SEM1.
/// Keep the returned layer and notice together for repaints. Render again
/// when the page, its contents or the render settings change.
pub fn render_with_notice<'a>(
    page: &'a Page<'a>,
    cache: &RenderCache<'a>,
    interpreter: &InterpreterSettings,
    x_scale: f32,
    y_scale: f32,
) -> Result<(Pixmap, Notice), RenderError> {
    let settings = PixmapSettings {
        x_scale,
        y_scale,
        ..PixmapSettings::default() // Transparent, including on white pages.
    };
    let (layer, refusals) = crate::render_page(page, cache, interpreter, &settings)?;
    let notice = if refusals == Refusals::default() {
        Notice::None
    } else {
        Notice::of(refusals, layer.data().iter().any(|pixel| pixel.a != 0))
    };
    Ok((layer, notice))
}

/// Tracks a single visible page slot in an opened document. A two-page
/// spread uses two announcers, one per slot. Drop the state when a slot
/// leaves the view or the document closes. Returning to a page announces
/// its notice again, as does a change to the notice on the current page.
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
