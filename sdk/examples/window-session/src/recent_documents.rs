//! The six document names on the desktop (ADR-DESKTOP-RECENT-DOCUMENTS-20261230). Files
//! sends them; this process has no right on a document. The list lives only while the
//! desktop may show it.
use crate::{
    input::Queue,
    session::{AccountId, AuthBroker},
    shell::{Page, ProfileEnrolment, Shell, TextBuf},
};
use nieuw_os_input_core::Error;
use nieuw_os_surface_protocol::{Documents, Opened, MAX_DOCUMENTS, MAX_DOCUMENT_NAME};

/// The window of Files.
pub const FILES: usize = 0;

/// For [`RecentDocuments::turn`]. `only` is the one account of this computer and `files` the
/// process of Files. A guest gets no names.
pub fn source<B: AuthBroker, E: ProfileEnrolment>(
    shell: &Shell<B, E>,
    only: Option<AccountId>,
    files: Option<u64>,
) -> Option<u64> {
    // Behind a window nobody sees them, and the next view gets a new list.
    let in_view = (shell.page() == Page::Desktop || shell.shows_desktop())
        && shell.desktop_is_bare()
        && shell.wants_documents();
    let theirs = shell.authenticated_session() && shell.local_account() == only;
    files.filter(|_| in_view && theirs && only.is_some())
}

/// What an answer to a click asks of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answered {
    Nothing,
    /// The document is gone, and so are the names that are still on the screen.
    Repaint,
    /// Files comes to the front.
    Front,
}

pub struct RecentDocuments {
    /// The process of Files while the desktop may show names.
    source: Option<u64>,
    /// The only list that is taken. It goes up at every start and every end.
    list: u64,
    taken: bool,
    /// Plain text and not the message: the program for the pages before a session has the
    /// drawing of the desktop too, and nothing that reads the messages of apps (#1717).
    names: [TextBuf<MAX_DOCUMENT_NAME>; MAX_DOCUMENTS],
    /// The line that the person chose, from 1, and the window that was in front then.
    chosen: Option<(usize, usize)>,
}
impl Default for RecentDocuments {
    fn default() -> Self {
        Self::new()
    }
}
impl RecentDocuments {
    pub const fn new() -> Self {
        Self {
            source: None,
            list: 0,
            taken: false,
            names: [const { TextBuf::new() }; MAX_DOCUMENTS],
            chosen: None,
        }
    }
    /// Once per turn, before anything is drawn. `source` is the process of Files, and `None`
    /// when the screen is locked, the desktop is not in view, the setting is off, Files does
    /// not run, or the computer has another number of accounts than one or an unknown one.
    /// Returns whether the names changed.
    pub fn turn(&mut self, source: Option<u64>, files: &mut Queue) -> Result<bool, Error> {
        let lost = files.lost_documents();
        if source == self.source {
            if lost {
                // A click that got lost does nothing; the question for the names comes again.
                self.chosen = None;
                if source.is_some() && !self.taken {
                    return self.renew(files);
                }
            }
            return Ok(false);
        }
        self.source = source;
        self.renew(files)
    }
    fn renew(&mut self, files: &mut Queue) -> Result<bool, Error> {
        // A click that Files has not taken yet ends here, and so does every late answer.
        files.forget_documents();
        self.chosen = None;
        self.list = self.list.checked_add(1).ok_or(Error::CounterExhausted)?;
        if self.source.is_some() {
            files.ask_documents(self.list, 0)?;
        }
        let shown = self.names().next().is_some();
        self.names.iter_mut().for_each(TextBuf::clear);
        self.taken = false;
        Ok(shown)
    }
    /// The list of Files. Returns whether the names changed.
    pub fn take(&mut self, list: u64, names: Documents) -> bool {
        let wanted = self.source.is_some() && list == self.list && !self.taken;
        if wanted {
            self.taken = true;
            for (kept, name) in self.names.iter_mut().zip(names.names()) {
                kept.set(name);
            }
        }
        wanted && names != Documents::EMPTY
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        let names = self.names.iter().map(TextBuf::as_str);
        names.take_while(|name| !name.is_empty())
    }
    /// The person chose line `line`, from 1, with window `front` in front (`Scene::focused`).
    /// A later choice takes the place of an earlier one.
    pub fn open(&mut self, line: usize, front: usize, files: &mut Queue) -> Result<(), Error> {
        if (1..=self.names().count()).contains(&line) {
            files.forget_documents();
            files.ask_documents(self.list, line as u8)?;
            self.chosen = Some((line, front));
        }
        Ok(())
    }
    /// What Files did. Only an answer to the last choice since the desktop came into view does
    /// anything. A person who went on in another
    /// window keeps that one in front.
    pub fn opened(
        &mut self,
        list: u64,
        line: usize,
        opened: Opened,
        front: usize,
        files: &mut Queue,
    ) -> Result<Answered, Error> {
        let Some((_, then)) = self
            .chosen
            .take_if(|(chosen, _)| list == self.list && *chosen == line)
        else {
            return Ok(Answered::Nothing);
        };
        if opened == Opened::Gone {
            self.renew(files)?;
            return Ok(Answered::Repaint);
        }
        Ok(if front == then {
            Answered::Front
        } else {
            Answered::Nothing
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nieuw_os_input_core::Event;

    const FILES: u64 = 40;

    fn queue() -> Queue {
        Queue::new(FILES, 1, 7).unwrap()
    }
    fn list(names: &[&str]) -> Documents {
        let mut list = Documents::EMPTY;
        assert!(names.iter().all(|name| list.push(name)));
        list
    }
    fn asked(queue: &Queue) -> std::vec::Vec<(u64, u8)> {
        queue
            .waiting()
            .filter_map(|event| match event {
                Event::Documents { list, line } => Some((list, line)),
                _ => None,
            })
            .collect()
    }
    fn shown(recent: &RecentDocuments) -> std::vec::Vec<&str> {
        recent.names().collect()
    }

    #[test]
    fn names_end_at_the_lock_and_come_back_only_with_a_new_list() {
        let (mut recent, mut files) = (RecentDocuments::new(), queue());
        assert_eq!(recent.turn(None, &mut files), Ok(false));
        assert!(!recent.take(0, list(&["early"])));
        recent.turn(Some(FILES), &mut files).unwrap();
        assert_eq!(asked(&files), [(1, 0)]);
        assert!(recent.take(1, list(&["a", "b"])));
        assert_eq!(shown(&recent), ["a", "b"]);
        assert!(!recent.take(1, list(&["again"])));

        assert_eq!(recent.turn(None, &mut files), Ok(true));
        assert!(shown(&recent).is_empty());
        // One that was on its way during the lock, then one from before it.
        assert!(!recent.take(1, list(&["late"])) && !recent.take(2, list(&["guessed"])));
        recent.turn(Some(FILES), &mut files).unwrap();
        assert_eq!(asked(&files), [(3, 0)]);
        assert!(!recent.take(1, list(&["late"])) && !recent.take(2, list(&["late"])));
        assert!(shown(&recent).is_empty());
        assert!(recent.take(3, list(&["c"])));
    }

    #[test]
    fn another_process_of_files_starts_with_an_empty_list() {
        let (mut recent, mut files) = (RecentDocuments::new(), queue());
        recent.turn(Some(FILES), &mut files).unwrap();
        assert!(recent.take(1, list(&["a"])));
        assert_eq!(recent.turn(Some(FILES + 1), &mut files), Ok(true));
        assert!(!recent.take(1, list(&["a"])));
        assert!(shown(&recent).is_empty());
    }

    #[test]
    fn a_choice_from_before_the_lock_never_brings_files_to_the_front() {
        let (mut recent, mut files) = (RecentDocuments::new(), queue());
        recent.turn(Some(FILES), &mut files).unwrap();
        recent.open(1, 1, &mut files).unwrap();
        assert_eq!(asked(&files), [(1, 0)]);
        assert!(recent.take(1, list(&["a", "b"])));
        for line in [0, 3, usize::MAX] {
            recent.open(line, 1, &mut files).unwrap();
        }
        assert_eq!(asked(&files), [(1, 0)]);
        recent.open(2, 1, &mut files).unwrap();
        assert_eq!(asked(&files), [(1, 2)]);
        recent.turn(None, &mut files).unwrap();
        assert!(asked(&files).is_empty());
        let answer = |recent: &mut RecentDocuments, files: &mut Queue, list, line| {
            recent.opened(list, line, Opened::Opened, 1, files) == Ok(Answered::Front)
        };
        assert!(!answer(&mut recent, &mut files, 1, 2));
        recent.turn(Some(FILES), &mut files).unwrap();
        assert!(!answer(&mut recent, &mut files, 1, 2));
        // Nor does an answer that nobody asked for.
        assert!(recent.take(3, list(&["a", "b"])));
        assert!(!answer(&mut recent, &mut files, 3, 2));
        recent.open(2, 1, &mut files).unwrap();
        assert!(!answer(&mut recent, &mut files, 3, 1));
        assert!(answer(&mut recent, &mut files, 3, 2));
        assert!(!answer(&mut recent, &mut files, 3, 2));
    }

    #[test]
    fn a_question_that_an_end_of_the_input_took_comes_again() {
        use nieuw_os_input_core::CancelReason::Resync;
        let (mut recent, mut files) = (RecentDocuments::new(), queue());
        recent.turn(Some(FILES), &mut files).unwrap();
        files.cancel(Resync).unwrap();
        assert!(asked(&files).is_empty());
        for _ in 0..2 {
            recent.turn(Some(FILES), &mut files).unwrap();
            assert_eq!(asked(&files), [(2, 0)]);
        }
        assert!(recent.take(2, list(&["a"])));
        // A lost click stays lost, and the names stay.
        recent.open(1, 1, &mut files).unwrap();
        files.cancel(Resync).unwrap();
        assert_eq!(recent.turn(Some(FILES), &mut files), Ok(false));
        assert!(asked(&files).is_empty());
        assert_eq!(
            recent.opened(2, 1, Opened::Opened, 1, &mut files),
            Ok(Answered::Nothing)
        );
        assert_eq!(shown(&recent), ["a"]);
        // Nor does anything come again after the lock.
        recent.turn(None, &mut files).unwrap();
        files.cancel(Resync).unwrap();
        recent.turn(None, &mut files).unwrap();
        assert!(asked(&files).is_empty());
    }

    #[test]
    fn a_full_queue_keeps_what_was_typed_and_the_question_waits() {
        use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};
        let (mut recent, mut files) = (RecentDocuments::new(), queue());
        let mut typed = 0;
        loop {
            let action = [KeyAction::Press, KeyAction::Release][typed % 2];
            let key = Event::Key(KeyboardEvent {
                key: PhysicalKey::A,
                action,
                modifiers: Default::default(),
            });
            if files.waiting().count() == crate::input::CAPACITY {
                break;
            }
            files.push(key).unwrap();
            typed += 1;
        }
        for _ in 0..3 {
            recent.turn(Some(FILES), &mut files).unwrap();
            assert_eq!(files.waiting().count(), typed);
            assert!(asked(&files).is_empty());
        }
        // Room again.
        files
            .cancel(nieuw_os_input_core::CancelReason::Resync)
            .unwrap();
        recent.turn(Some(FILES), &mut files).unwrap();
        assert_eq!(asked(&files).len(), 1);
    }

    #[test]
    fn a_person_who_went_on_in_another_window_stays_there() {
        for (front, shown) in [(1, Answered::Front), (2, Answered::Nothing)] {
            let (mut recent, mut files) = (RecentDocuments::new(), queue());
            recent.turn(Some(FILES), &mut files).unwrap();
            assert!(recent.take(1, list(&["a"])));
            recent.open(1, 1, &mut files).unwrap();
            let answer = recent.opened(1, 1, Opened::Opened, front, &mut files);
            assert_eq!(answer, Ok(shown));
        }
    }

    #[test]
    fn a_document_that_is_gone_asks_for_a_new_list() {
        let (mut recent, mut files) = (RecentDocuments::new(), queue());
        recent.turn(Some(FILES), &mut files).unwrap();
        assert!(recent.take(1, list(&["a"])));
        recent.open(1, 1, &mut files).unwrap();
        // The new list can be empty, so this answer itself takes the name off the screen.
        assert_eq!(
            recent.opened(1, 1, Opened::Gone, 1, &mut files),
            Ok(Answered::Repaint)
        );
        assert!(shown(&recent).is_empty());
        assert_eq!(asked(&files), [(2, 0)]);
        // Files says why it did not open this one.
        assert!(recent.take(2, list(&["b"])));
        recent.open(1, 1, &mut files).unwrap();
        assert_eq!(
            recent.opened(2, 1, Opened::Refused, 1, &mut files),
            Ok(Answered::Front)
        );
        assert_eq!(shown(&recent), ["b"]);
    }
}
