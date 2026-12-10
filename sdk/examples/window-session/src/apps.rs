//! Launcher app slots (S2). A slot only names what the trusted shell can
//! already reach: a window of a process that init spawned from this boot
//! image. The launcher never spawns a process, so it adds no capability use.
use nieuw_os_graphics::Icon;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Launch {
    /// Activates boot-image window `index` (the existing dock path).
    Window(usize),
    /// The app is not in this boot image: the launcher shows `row` and a
    /// notice, and never starts or activates anything.
    Missing { row: &'static str },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppSlot {
    /// Stable identifier, independent of the Dutch label.
    pub id: &'static str,
    pub label: &'static str,
    pub icon: Icon,
    pub launch: Launch,
}

impl AppSlot {
    /// Launcher row text: the label, or the missing-app explanation.
    pub const fn row(&self) -> &'static str {
        match self.launch {
            Launch::Window(_) => self.label,
            Launch::Missing { row } => row,
        }
    }
}

/// Launcher rows in order. Slots for other apps (Tabellen, Kwantumsimulator)
/// are added by their owners.
pub const APP_SLOTS: [AppSlot; 2] = [
    // shortcut: activates Materiaal (window 0) as it is; the app has no
    // editor-mode request yet, add one when Materiaal accepts it.
    AppSlot {
        id: "materiaal.tekst",
        label: "Tekst",
        icon: Icon::Material,
        launch: Launch::Window(0),
    },
    // shortcut: Icon::Apps until ui/graphics has an image icon.
    AppSlot {
        id: "afbeeldingen",
        label: "Afbeeldingen",
        icon: Icon::Apps,
        launch: Launch::Missing {
            row: "Afbeeldingen · niet in deze testversie",
        },
    },
];
