//! Launcher app slots (S2). A slot only names what the trusted shell can
//! already reach: a window of a process that init spawned from this boot
//! image. The launcher never spawns a process, so it adds no capability use.
use nieuw_os_graphics::text::labels::{Labels, UI};
use nieuw_os_graphics::Icon;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Launch {
    /// Activates boot-image window `index` (the existing dock path).
    Window(usize),
    /// The app is not in this boot image: the launcher shows `row` and a
    /// notice, and never starts or activates anything.
    Missing { row: &'static str },
}

#[derive(Clone, Copy, Debug)]
pub struct AppSlot {
    /// Stable identifier, independent of the localized label.
    pub id: &'static str,
    name: fn(&Labels) -> &'static str,
    pub icon: Icon,
    pub launch: Launch,
}

impl AppSlot {
    pub fn label(&self) -> &'static str {
        (self.name)(&UI)
    }
    /// Launcher row text: the label, or the missing-app explanation.
    pub fn row(&self) -> &'static str {
        match self.launch {
            Launch::Window(_) => self.label(),
            Launch::Missing { row } => row,
        }
    }
}

/// Whether the kernel starts this app again after it ended (`window_reopen.rs`).
/// Files also needs fresh links to the project service in images that include it.
pub const fn opens_again(index: usize, active_count: usize) -> bool {
    // Only the manifest with Sheets (slot 3) links init to the volume
    // service for process replacement. The two-app image has no such link.
    match index {
        0 => active_count > 3 && !cfg!(feature = "project-keys"),
        1..=4 => index < active_count,
        _ => false,
    }
}

/// Maximum app records in WINCOMP1. Capacity does not mean installed apps.
pub const MAX_APPS: usize = 8;

/// Canonical window order shared with the kernel image manifest. The shell
/// exposes only the active prefix supplied by the validated boot record.
/// A catalogue entry alone grants no capability and launches no process.
pub const APP_SLOTS: [AppSlot; 6] = [
    AppSlot {
        id: "materiaal",
        name: |l| l.files(),
        icon: Icon::Material,
        launch: Launch::Window(0),
    },
    AppSlot {
        id: "rekenmachine",
        name: |l| l.calculator(),
        icon: Icon::Apps,
        launch: Launch::Window(1),
    },
    AppSlot {
        id: "afbeeldingen",
        name: |l| l.photos(),
        icon: Icon::Apps,
        launch: Launch::Window(2),
    },
    AppSlot {
        id: "tabellen",
        name: |l| l.sheets(),
        icon: Icon::Apps,
        launch: Launch::Window(3),
    },
    AppSlot {
        id: "diagnostiek",
        name: |l| l.diagnostics(),
        icon: Icon::Apps,
        launch: Launch::Window(4),
    },
    AppSlot {
        id: "downloads",
        name: |l| l.downloads(),
        icon: Icon::Apps,
        launch: Launch::Window(5),
    },
];

/// The places in `APP_SLOTS` of the apps that can ask for a document, in the order of the
/// volume service: Sheets and Photos.
pub const DOCUMENT_WINDOWS: [usize; 2] = [3, 2];

pub fn window_slot(index: usize) -> Option<&'static AppSlot> {
    APP_SLOTS.get(index)
}

pub(crate) fn symbol(index: usize) -> nieuw_os_graphics::icon::orbital::Symbol {
    use nieuw_os_graphics::icon::orbital::Symbol;
    match index {
        0 => Symbol::Files,
        1 => Symbol::Calculator,
        2 => Symbol::Image,
        3 => Symbol::Sheet,
        4 => Symbol::Device,
        5 => Symbol::Download,
        _ => Symbol::Apps,
    }
}
