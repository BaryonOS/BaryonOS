//! The consent to write the system to a disk, from the screen through init to the kernel.

/// One request at a time. The kernel gives the right to write once in a start.
pub struct Consent<D> {
    pub asked: Option<D>,
    given: bool,
    /// The screen must still hear that nothing will be written.
    pub refused: bool,
    /// The screen that heard that the installer ended.
    told: u64,
}

impl<D> Default for Consent<D> {
    fn default() -> Self {
        Self {
            asked: None,
            given: false,
            refused: false,
            told: 0,
        }
    }
}

impl<D> Consent<D> {
    /// `false` while an earlier request waits.
    pub fn ask(&mut self, disk: D) -> bool {
        let free = self.asked.is_none();
        if free {
            self.asked = Some(disk);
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

    /// Whether this screen must still hear it when the installer has ended: not once the
    /// right was given, and after the answer to a consent.
    pub fn untold(&self, screen: u64) -> bool {
        !self.given && !self.refused && self.asked.is_none() && self.told != screen
    }

    pub fn told(&mut self, screen: u64) {
        self.told = screen;
    }
}
