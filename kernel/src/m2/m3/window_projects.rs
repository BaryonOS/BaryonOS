
/// Disturb the questions to the user, each once it has waited two seconds, in the
/// name of the process that could do the same:
/// 1. the service withdraws it from the screen, and both endpoints of the link
///    are full; the messages for the service allow a question of another number;
/// 2. the compositor allows the first question once more, and ends;
/// 3. nothing;
/// 4. the service ends.
///
/// With `-closed` the service closes its handle for new links during the first
/// one, and the compositor ends.
#[cfg(feature = "test-window-session-projects-files-shell")]
pub(super) fn disturb(s: &mut State) {
    /// The question, and when it was first seen; no time once it was disturbed.
    static mut SEEN: (u64, Option<u64>) = (0, None);
    // SAFETY: KERNEL held, IF=0, nonreentrant poll callback; the borrow ends
    // before any scheduling.
    let seen = unsafe { &mut *ptr::addr_of_mut!(SEEN) };
    if !alive(s) {
        return;
    }
    let asking = word(s, SLOT, 496);
    if asking != seen.0 {
        *seen = (asking, Some(s.ticks));
    }
    if asking == 0 || seen.1.is_none_or(|since| s.ticks - since < 200) {
        return;
    }
    // Only a waiting process can be ended by its saved registers.
    if [SLOT, COMP].map(|slot| s.processes[slot].status) != [Status::Waiting; 2] {
        return;
    }
    // `byuf_client::wire`: operation, kind or outcome, and the number.
    let message = |operation: u8, part: u8, number: u8| {
        let mut m = capability_core::Message::new();
        (m.tag, m.len) = (u64::from_le_bytes(*b"BYUFSV01"), 48);
        (m.data[0], m.data[1], m.data[32]) = (operation, part, number);
        m
    };
    let [service, comp] = [SLOT, COMP].map(|slot| s.processes[slot].pid);
    let to_shell = linked().to_shell;
    let e = m4::engine();
    let end = match asking {
        1 if cfg!(feature = "test-window-session-projects-files-closed") => {
            require(e.close(service, linked().grant).is_ok(), b"PROJECT_CLOSE");
            Some(COMP)
        }
        1 => {
            let to_service = word(s, COMP, PLACE + 16);
            require(
                e.send(service, to_shell, &message(21, 0, 1)).is_ok(),
                b"PROJECT_WITHDRAW",
            );
            for (from, to) in [(service, to_shell), (comp, to_service)] {
                let mut sent = 0;
                while e.send(from, to, &message(22, 1, 0)).is_ok() {
                    sent += 1;
                }
                print_number(b"WINDOW:PROJECTS:FILLED:", sent);
            }
            None
        }
        2 => {
            let old = message(22, 1, 1);
            require(
                e.send(comp, word(s, COMP, PLACE + 16), &old).is_ok(),
                b"PROJECT_OLD",
            );
            Some(COMP)
        }
        4 => Some(SLOT),
        _ => None,
    };
    if let Some(slot) = end {
        s.processes[slot].context[17] = 0;
    }
    seen.1 = None;
    print_number(b"WINDOW:PROJECTS:DISTURBED:", asking);
}
