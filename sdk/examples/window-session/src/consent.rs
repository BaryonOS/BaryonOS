//! The consent to write the system to a disk, from the screen through init to the kernel.

/// One request at a time. The kernel gives the right to write once in a start.
/// A screen is known by its generation, which is never 0.
pub struct Consent<D> {
    pub asked: Option<D>,
    /// The screen of the last request.
    asker: u64,
    given: bool,
    refused: bool,
    /// The screen that heard that the installer ended.
    told: u64,
}

impl<D> Default for Consent<D> {
    fn default() -> Self {
        Self {
            asked: None,
            asker: 0,
            given: false,
            refused: false,
            told: 0,
        }
    }
}

impl<D> Consent<D> {
    /// `false` while an earlier request of this screen waits. The request of a new screen
    /// takes the place of an older one; the kernel refuses when that names another disk.
    pub fn ask(&mut self, disk: D, screen: u64) -> bool {
        let free = self.asked.is_none() || self.asker != screen;
        if free {
            (self.asked, self.asker, self.refused) = (Some(disk), screen, false);
        }
        free
    }

    /// Refuse without asking the kernel. `false` while it still has a request: only the
    /// kernel then knows whether the right was given.
    pub fn deny(&mut self, screen: u64) -> bool {
        let free = self.asked.is_none();
        if free {
            self.asker = screen;
            self.answered(false);
        }
        free
    }

    /// The answer of the kernel. After the right was given, the installer reports for itself,
    /// also to a new screen that does not know of the consent and sends it again. A refusal
    /// would then say that the disk is unchanged while it is written.
    pub fn answered(&mut self, given: bool) {
        self.asked = None;
        self.given |= given;
        self.refused = !self.given;
    }

    /// Whether this screen must hear now that nothing will be written: for its own consent,
    /// or because the installer ended before it had the right. The first goes first, and a
    /// new screen does not hear the answer to a consent that it does not know.
    pub fn refuse(&self, screen: u64, ended: impl FnOnce() -> bool) -> bool {
        self.answers(screen)
            || !self.given && self.asked.is_none() && self.told != screen && ended()
    }

    /// This screen heard it.
    pub fn heard(&mut self, screen: u64) {
        if self.answers(screen) {
            self.refused = false;
        } else {
            self.told = screen;
        }
    }

    fn answers(&self, screen: u64) -> bool {
        self.refused && self.asker == screen
    }
}
