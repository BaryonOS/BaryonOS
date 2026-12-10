//! Launcher app slots (S2). A slot only names what the trusted shell can
//! already reach: a window of a process that init spawned from this boot
//! image, or a start request for a windowless job of this boot image. The
//! launcher never spawns a process itself, so it adds no capability use.
use nieuw_os_graphics::Icon;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Launch {
    /// Activates boot-image window `index` (the existing dock path).
    Window(usize),
    /// The app is not in this boot image: the launcher shows `row` and a
    /// notice, and never starts or activates anything.
    Missing { row: &'static str },
    /// Asks for windowless job `id`: no window, no focus change. The shell
    /// shows `started` at once and refuses a second start with `busy`.
    Job {
        id: &'static str,
        started: &'static str,
        busy: &'static str,
    },
}

/// Start refused because the job still runs; never queued.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Busy;

/// The one launcher job that may run at a time.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Jobs {
    running: Option<&'static str>,
}

impl Jobs {
    pub const fn running(&self) -> Option<&'static str> {
        self.running
    }
    pub fn start(&mut self, id: &'static str) -> Result<(), Busy> {
        if self.running.is_some() {
            return Err(Busy);
        }
        self.running = Some(id);
        Ok(())
    }
    /// Ends `id`; returns false (and changes nothing) for any other id.
    pub fn finish(&mut self, id: &str) -> bool {
        let ours = self.running == Some(id);
        if ours {
            self.running = None;
        }
        ours
    }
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
            Launch::Window(_) | Launch::Job { .. } => self.label,
            Launch::Missing { row } => row,
        }
    }
}

/// Launcher rows in order. Slots for other apps (Tabellen) are added by their
/// owners. The Kwantumsimulator row exists only in `qsim-job` images, the
/// only ones whose init can answer its start request (FR-L04, #1009).
pub const APP_SLOTS: &[AppSlot] = &[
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
    #[cfg(feature = "qsim-job")]
    QSIM_SLOT,
];

/// Local state-vector simulator job; "simulatie" stays in every visible and
/// announced text, as no QPU hardware is involved.
// shortcut: Icon::Apps until ui/graphics has a simulator icon.
pub const QSIM_SLOT: AppSlot = AppSlot {
    id: "kwantumsimulator",
    label: "Kwantumsimulator (simulatie)",
    icon: Icon::Apps,
    launch: Launch::Job {
        id: "kwantumsimulator",
        started: "Kwantumsimulator gestart (simulatie)",
        busy: "Kwantumsimulator loopt al (simulatie)",
    },
};
