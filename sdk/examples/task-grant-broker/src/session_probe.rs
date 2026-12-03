//! A03 slice K ring-3 session probes (#536, spec issuecomment-7378277262 §3;
//! word layout agreed with A on #536). Dormant unless the kernel asks before
//! start: broker word 16 == 1 or helper word 24 != 0, both written only by the
//! kernel under `test-task-grant-volume-session-observe`. The kernel judges
//! every result from its own call log; nothing here reports success.
use core::arch::asm;

use nieuw_os_sdk_runtime::{native, Capability, Error, Handle, Outgoing, Rights, SendEndpoint};
use nieuw_os_task_grant_broker_example::TAG;

use crate::support;

/// Broker: kernel-written gate, 1 = run, 2 = N3 acknowledged. Never written here.
const GATE: u64 = 16;
/// Broker: raw kernel code of the refused N3 send.
const N3_CODE: u64 = 24;
/// Helper: the broker's observe handle value, planted by the kernel.
const FORGED: u64 = 24;
/// Helper: the 40-byte N2 output, words 272..=304, sentinel-filled.
const N2_OUT: u64 = 272;
/// Broker: its `SESSION_OBSERVE` handle.
const OBSERVE: u64 = 480;
/// Virtual address of the startup words (support.rs).
const STARTUP: u64 = 0x4001_0000;

// A's condition (c): clear of the scheduler counter (8) and the kernel startup
// words (32 and up), and for the helper of the reply statuses 192..272 and the
// read bytes from 320.
const _: () = assert!(GATE < 32 && GATE != 8 && N3_CODE < 32 && N3_CODE != 8 && GATE != N3_CODE);
const _: () = assert!(FORGED + 8 <= 192 && FORGED != 8 && N2_OUT >= 272 && N2_OUT + 40 <= 320);

/// P1-P5 and N3, once, before the broker serves its first request.
#[allow(dead_code)] // Shared by both binaries; each uses one probe.
pub fn broker() -> Result<(), ()> {
    if support::word(GATE) != 1 {
        return Ok(());
    }
    let observe = support::word(OBSERVE);
    // P1 owner and P2 helper (bound), P3 the helper's key, P4 the unbound
    // volume service (Type), P5 an issuer call this profile lacks (NoSys).
    let _ = native::session_of(observe, support::word(176));
    let key = native::session_of(observe, support::word(184)).map_or(0, |record| record[0]);
    let _ = native::session_query(observe, key);
    let _ = native::session_of(observe, support::word(408));
    let _ = native::session_open(0, 0);
    // N3: the observe handle as an attached capability on the owner's reply
    // endpoint; the right is not transferable.
    let mut message = Outgoing::new(TAG, &[]).map_err(|_| ())?;
    message
        .push_cap(Capability {
            handle: Handle::from_raw(observe).map_err(|_| ())?,
            rights: Rights::SESSION_OBSERVE,
        })
        .map_err(|_| ())?;
    let reply = SendEndpoint::from_handle(Handle::from_raw(support::word(64)).map_err(|_| ())?);
    let code = match native::send(reply, &message) {
        Err(Error::Kernel(code)) => code as u64,
        // Accepted, or refused before the kernel: never the expected code.
        Ok(()) => 1,
        Err(_) => 2,
    };
    support::put(N3_CODE, code);
    for _ in 0..100_000 {
        if support::word(GATE) == 2 {
            return Ok(());
        }
        support::tick();
        native::yield_now().map_err(|_| ())?;
    }
    Err(())
}

/// N2, once, before the helper's first wait: `0xD0` with the planted value,
/// writing straight into the sentinel words so the kernel can see that a
/// refused call wrote nothing.
#[allow(dead_code)] // Shared by both binaries; each uses one probe.
pub fn helper() {
    let forged = support::word(FORGED);
    if forged == 0 {
        return;
    }
    let owner = support::word(184);
    // SAFETY: The OS ABI preserves every GPR except RAX/RDX across int 0x80
    // (as `native::call`). The output names this process's own startup words
    // 272..=304, inside the linker-reserved 1024-byte area; the kernel
    // validates all 40 bytes before it writes, and writes nothing on refusal.
    // No Rust reference to those words exists; support.rs reads them volatile.
    unsafe {
        asm!("int 0x80", inout("rax") 0xd0u64 => _, in("rdi") forged, in("rsi") owner,
             inout("rdx") STARTUP + N2_OUT => _, in("r10") 0u64, in("r8") 0u64,
             in("r9") 0u64, options(nostack));
    }
}
