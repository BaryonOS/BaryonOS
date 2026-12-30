//! Tells the compositor that no keyboard or mouse works, and why, so that it can say so on
//! the screen (#1854). One word in its private startup page; nothing flows back but the
//! report of what it shows, which is only printed.
use super::*;

/// In sdk/examples/window-session/src/no_input.rs, with the meaning of the number.
const FACT: u64 = 952;
const REPORT: u64 = 960;
/// The process that got the word, the word, and the last report.
static mut TOLD: (u64, u64, u64) = (0, 0, 0);

pub(super) fn poll(s: &State) {
    // SAFETY: KERNEL held with IF=0 in the nonreentrant poll; the value is copied.
    let (pid, before, shown) = unsafe { ptr::addr_of!(TOLD).read() };
    let fact = ps2::missing();
    let comp = &s.processes[COMP];
    let news = pid != comp.pid || fact != before;
    // Reading a page of a process is slow, and this runs at every kernel entry.
    if !news && (s.current != COMP || fact == 0 && shown == 0)
        || matches!(comp.status, Status::Dead | Status::Dying)
        // As for the network record: only after the compositor copied its startup page.
        || news && word(s, COMP, 472) != 1
    {
        return;
    }
    let mut last = if pid == comp.pid { shown } else { 0 };
    if news {
        put(s, COMP, FACT, fact);
        if fact != before {
            serial::hex(b"INPUT:MISSING:", fact);
        }
    } else {
        let report = word(s, COMP, REPORT);
        // Untrusted: only a number that the kernel could have given is printed.
        if report != last && (report == 0 || report == fact) {
            last = report;
            serial::hex(b"INPUT:SHOWN:", report);
        }
    }
    // SAFETY: as above.
    unsafe { ptr::addr_of_mut!(TOLD).write((comp.pid, fact, last)) };
}
