//! TEST (`test-window-session-console`, #1717, ADR-SECRET-ENTRY-20261231): the kernel decides
//! whether ENTRY, which will ask for every secret, or the desktop has the screen and the
//! keyboard. `kernel_core::console` holds the rules; this module applies them.
//!
//! A rule changes at once and closes every way in. The work of a change (drop messages and
//! the unfinished picture, blank the screen, wake who sleeps) follows in `poll`, which runs in
//! the same kernel entry, before any process. This rests on one processor with IF=0.
//!
//! Not here yet: a real sign-in. ENTRY opens the "session" with a TEST call, and a lock takes
//! back only the console, because this profile has no session with keys.
use super::*;
use kernel_core::console::{Console, Input, Refused, Side};

pub(super) const ELF: &[u8] = include_bytes!(env!("NOS_WINDOW_ENTRY_ELF"));
/// Lines that one kernel entry blanks: the screen is slow memory.
const ROWS: u32 = 16;
const SPAN: usize = 64;
/// Everyone who can ask for the console, in the order of `State::seen`.
const PARTIES: [usize; 4] = [SOURCE, POLICY, COMP, ENTRY];
const GONE: u64 = u64::MAX;

/// The endpoints between POLICY and the two sides, as `endpoint_key`. Objects, not handles: a
/// derived handle leads to the same one.
#[derive(Clone, Copy)]
struct Ends {
    focus: u64,
    focus_reply: u64,
    /// Requests of both sides.
    input: u64,
    desktop_reply: u64,
    entry_reply: u64,
}
struct Place {
    console: Console,
    ends: Ends,
    /// Who of the group ended, by `PARTIES`. It ends and starts again together, but the
    /// others can end before that.
    ended: [bool; PARTIES.len()],
    /// The number for which the work is done.
    done: u64,
    /// The word that the parties know, and what each last looked at.
    told: u64,
    seen: [u64; PARTIES.len()],
    /// The next line to blank.
    row: u32,
    /// TEST: `Plan`, and when the change was complete.
    plan: Option<Plan>,
    /// TEST: the answer of this input process does not get through at a change to this side.
    mute: Option<(Input, Side)>,
    /// TEST: who ends as soon as the first of the group did.
    second: Option<usize>,
    ready: u64,
}
/// TEST: who ends at which point of the next change to one side.
#[derive(Clone, Copy)]
struct Plan {
    party: usize,
    point: u64,
    side: Side,
    /// Not the turn in which it was asked.
    after: u64,
}
const POINTS: u64 = 4;
/// The process goes on at an address that the kernel refuses, as after a fault.
fn point(s: &mut State, at: u64) {
    let p = place();
    if let Some(plan) = p.plan {
        if plan.point == at && plan.side == p.console.side() && plan.after != p.done {
            p.plan = None;
            print_number(b"CONSOLE:END:", plan.party as u64);
            super::wait::end(s, plan.party);
            s.processes[plan.party].context[17] = 0;
        }
    }
}
static mut PLACE: Place = Place {
    console: Console::new(),
    ends: Ends {
        focus: GONE,
        focus_reply: GONE,
        input: GONE,
        desktop_reply: GONE,
        entry_reply: GONE,
    },
    ended: [true; PARTIES.len()],
    done: 0,
    told: 0,
    seen: [0; PARTIES.len()],
    row: 0,
    plan: None,
    mute: None,
    second: None,
    ready: 0,
};
fn place() -> &'static mut Place {
    // SAFETY: KERNEL held, IF=0, one processor; every borrow ends before the next accessor.
    unsafe { &mut *ptr::addr_of_mut!(PLACE) }
}
fn changed(result: Result<(), Refused>) -> Result<(), i64> {
    match result {
        Ok(()) => Ok(()),
        Err(Refused::Entry) => Err(-5),
        // An old number may never count again.
        Err(Refused::Exhausted) => fail(b"CONSOLE_NUMBER"),
    }
}

/// One endpoint of POLICY for the requests of both sides. It knows them by their sender.
pub(super) fn shared(e: &mut Engine, policy: u64, sides: [u64; 2]) -> (u64, [u64; 2]) {
    let root = e.create_endpoint(policy).unwrap();
    let receive = e.derive(policy, root, RECV).unwrap();
    let send = sides.map(|side| e.bootstrap_delegate(policy, root, side, SEND).unwrap());
    e.close(policy, root).unwrap();
    (receive, send)
}
/// A new group: the channel of ENTRY, and the console at that new process. After the pages
/// of the others, which this completes.
pub(super) fn start(s: &State, ends: [u64; 4], send: u64) {
    let [comp, policy, entry] = [COMP, POLICY, ENTRY].map(|slot| s.processes[slot].pid);
    let e = m4::engine();
    let display = e.create_display(entry).unwrap();
    let [focus, focus_reply, input, desktop_reply] = ends;
    let (receive, reply) = channel(e, entry, policy);
    let object = |pid, handle| m4::engine().endpoint_key(pid, handle).unwrap();
    let p = place();
    p.ends = Ends {
        focus: object(policy, focus),
        focus_reply: object(comp, focus_reply),
        input: object(policy, input),
        desktop_reply: object(comp, desktop_reply),
        entry_reply: object(entry, receive),
    };
    p.ended = [false; PARTIES.len()];
    p.seen = [0; PARTIES.len()];
    let _ = changed(p.console.take_back(s.ticks));
    let _ = changed(p.console.entry_runs(true, s.ticks));
    for (slot, at, value) in [
        (POLICY, 160, 2),
        (POLICY, 192, 101),
        (POLICY, 200, entry),
        (POLICY, 208, reply),
        (ENTRY, 32, u64::from_le_bytes(*b"NOSENTR1")),
        (ENTRY, 40, runtime().generation),
        (ENTRY, 48, display),
        (ENTRY, 56, send),
        (ENTRY, 64, receive),
        (ENTRY, 72, policy),
        (ENTRY, 80, runtime().input_epoch),
        (ENTRY, 88, display_scale()),
    ] {
        put(s, slot, at, value);
    }
    // The desktop learns the size of the screen here: the display does not answer it yet.
    let geometry = crate::framebuffer::descriptor();
    put(
        s,
        COMP,
        152,
        u64::from(geometry.width) << 32 | u64::from(geometry.height),
    );
}

fn side(slot: usize) -> Option<Side> {
    match slot {
        ENTRY => Some(Side::Entry),
        COMP => Some(Side::Desktop),
        _ => None,
    }
}
/// The display calls of this process answer -8.
pub(in crate::m2::m3) fn may_draw(slot: usize) -> bool {
    side(slot).is_some_and(|side| place().console.may_draw(side))
}
/// A message through this handle belongs to a side that does not have the console now. An
/// invalid handle is not withheld: the call itself refuses it. Only reads.
pub(in crate::m2::m3) fn withheld(engine: &Engine, pid: u64, slot: usize, handle: u64) -> bool {
    let Ok(object) = engine.endpoint_key(pid, handle) else {
        return false;
    };
    let p = place();
    let ends = p.ends;
    let whose = if object == ends.input && slot == POLICY {
        Some(p.console.side())
    } else if object == ends.input {
        side(slot)
    } else if [ends.focus, ends.focus_reply, ends.desktop_reply].contains(&object) {
        Some(Side::Desktop)
    } else if object == ends.entry_reply {
        Some(Side::Entry)
    } else {
        return false;
    };
    !whose.is_some_and(|side| p.console.may_talk(side))
}
/// The console changed after this process last looked, so it does not sleep yet.
pub(in crate::m2::m3) fn missed(slot: usize) -> bool {
    let p = place();
    PARTIES
        .iter()
        .zip(p.seen)
        .any(|(party, seen)| *party == slot && seen != p.console.word())
}
/// This process handles what someone types for ENTRY, or what is left of that.
pub(in crate::m2::m3) fn secret(slot: usize) -> bool {
    let console = &place().console;
    (console.side() == Side::Entry || console.word() & 4 == 0) && PARTIES.contains(&slot)
}

/// 0x97. 0: look. 1, SOURCE and POLICY: clean up to this number. 2, POLICY:
/// Ctrl+Alt+Delete. 3, ENTRY, TEST only: open the session. 4, ENTRY, TEST only: `Plan`.
pub(in crate::m2::m3) fn syscall(s: &State, slot: usize, a: [u64; 6]) -> (i64, u64) {
    let Some(party) = PARTIES.iter().position(|party| *party == slot) else {
        return (-5, 0);
    };
    if a[2..] != [0; 4] || !matches!(a[0], 1 | 4) && a[1] != 0 {
        return (-1, 0);
    }
    let p = place();
    match (a[0], slot) {
        (0, _) => {
            p.seen[party] = p.console.word();
            (0, p.console.word())
        }
        (1, SOURCE | POLICY) => {
            let input = if slot == SOURCE {
                Input::Source
            } else {
                Input::Policy
            };
            if p.mute != Some((input, p.console.side())) {
                p.console.cleaned(input, a[1]);
            }
            (0, 0)
        }
        (2, POLICY) => {
            p.console.ask_attention();
            if p.console.lock_due() {
                serial::write(b"CONSOLE:ATTENTION\n");
                let _ = changed(p.console.take_back(s.ticks));
            }
            (0, 0)
        }
        // Only the whole group can show a desktop.
        (3, ENTRY) if p.ended.contains(&true) => (-5, 0),
        (3, ENTRY) => (
            changed(p.console.session_opened(s.ticks))
                .err()
                .unwrap_or(0),
            0,
        ),
        // After the plans with one end: four late answers, then sixteen pairs of ends.
        (4, ENTRY) if a[1] >= 8 * POINTS + 4 => {
            let pair = (a[1] - 8 * POINTS - 4) as usize % 16;
            p.second = Some(PARTIES[pair % 4]);
            p.plan = Some(Plan {
                party: PARTIES[pair / 4],
                point: 3,
                side: Side::Desktop,
                after: p.done,
            });
            (0, 0)
        }
        (4, ENTRY) if a[1] >= 8 * POINTS => {
            let input = if a[1] & 1 == 0 {
                Input::Source
            } else {
                Input::Policy
            };
            let side = if a[1] & 2 == 0 {
                Side::Desktop
            } else {
                Side::Entry
            };
            p.mute = Some((input, side));
            (0, 0)
        }
        (4, ENTRY) => {
            let (party, rest) = (a[1] % 4, a[1] / 4);
            p.plan = Some(Plan {
                party: PARTIES[party as usize],
                point: rest % POINTS,
                after: p.done,
                side: if rest / POINTS == 0 {
                    Side::Desktop
                } else {
                    Side::Entry
                },
            });
            (0, 0)
        }
        _ => (-5, 0),
    }
}

fn runs(s: &State, slot: usize) -> bool {
    !matches!(s.processes[slot].status, Status::Dead | Status::Dying)
}
pub(super) fn poll(s: &mut State) {
    let p = place();
    for (index, slot) in PARTIES.into_iter().enumerate() {
        if p.ended[index] || runs(s, slot) {
            continue;
        }
        p.ended[index] = true;
        if slot == ENTRY {
            let _ = changed(p.console.entry_runs(false, s.ticks));
        }
        let _ = changed(p.console.take_back(s.ticks));
        let ends = &mut p.ends;
        match slot {
            COMP => (ends.focus_reply, ends.desktop_reply) = (GONE, GONE),
            POLICY => (ends.focus, ends.input) = (GONE, GONE),
            ENTRY => ends.entry_reply = GONE,
            _ => {}
        }
        if let Some(second) = p.second.take() {
            print_number(b"CONSOLE:END:", second as u64);
            super::wait::end(s, second);
            s.processes[second].context[17] = 0;
        }
    }
    if !p.ended.contains(&true) && p.console.overdue(s.ticks) {
        print_number(b"CONSOLE:OVERDUE:", p.console.number());
        p.mute = None;
        runtime().group_end = Some((POLICY, PROCESS_FAULTED, 0));
        return;
    }
    if p.done != p.console.number() {
        p.done = p.console.number();
        p.row = 0;
        let ends = p.ends;
        for end in [
            ends.focus,
            ends.focus_reply,
            ends.input,
            ends.desktop_reply,
            ends.entry_reply,
        ] {
            if end != GONE {
                m4::engine().discard_queued_at(end);
            }
        }
        display::release(s.frames);
        serial::write(match p.console.side() {
            Side::Entry => b"CONSOLE:ENTRY:",
            Side::Desktop => b"CONSOLE:DESKTOP:",
        });
        print_number(b"", p.done);
        point(s, 0);
    }
    let screen = crate::framebuffer::descriptor();
    if p.row < screen.height {
        let end = (p.row + ROWS).min(screen.height);
        for y in p.row..end {
            for x in (0..screen.width).step_by(SPAN) {
                let width = SPAN.min((screen.width - x) as usize);
                crate::framebuffer::write_pixels(x, y, &[0; SPAN][..width])
                    .unwrap_or_else(|()| fail(b"CONSOLE_BLANK"));
            }
        }
        p.row = end;
        if end == screen.height {
            p.console.blanked(p.done);
        } else {
            point(s, 1);
        }
    }
    if p.told != p.console.word() {
        p.told = p.console.word();
        for slot in PARTIES {
            super::wait::end(s, slot);
        }
        if p.console.word() & 4 != 0 {
            print_number(b"CONSOLE:READY:", p.done);
            p.ready = s.ticks;
            point(s, 2);
        }
    }
    if p.console.word() & 4 != 0 && s.ticks > p.ready + 5 {
        point(s, 3);
    }
}
