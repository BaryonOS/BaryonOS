//! What both processes share: entry, heap, startup page and bounded waits.
#[path = "../../system/src/support.rs"]
pub mod support;

use core::{mem::MaybeUninit, ptr::addr_of_mut};
use nieuw_os_heap_allocator::UserAllocator;
use nieuw_os_project_service::peer_gone;
use nieuw_os_sdk_runtime::{
    native, supports_ipc_wait, Outgoing, ReceiveEndpoint, Received, SendEndpoint, WaitCondition,
};

#[global_allocator]
static ALLOCATOR: UserAllocator = UserAllocator::new();
static mut ARENA: [MaybeUninit<u8>; super::ARENA_BYTES] =
    [MaybeUninit::uninit(); super::ARENA_BYTES];

core::arch::global_asm!(
    r#"
.section .text.entry,"ax",@progbits
.global _start
_start:
    cld
    mov rax, rsp
    and eax, 15
    cmp eax, 8
    jne .Lproject_bad_entry
    jmp project_main
.Lproject_bad_entry:
    ud2
"#
);

#[no_mangle]
pub extern "C" fn project_main() -> ! {
    // SAFETY: ARENA is referenced only here, once, before any allocation; the
    // allocator takes exclusive ownership of this private RW/NX BSS range.
    let arena = unsafe { &mut *addr_of_mut!(ARENA) };
    ALLOCATOR.initialize(arena).unwrap_or_else(|_| fail(1));
    if !native::abi_info().is_ok_and(supports_ipc_wait) {
        fail(2)
    }
    super::main()
}

pub fn fail(step: u64) -> ! {
    support::put(240, step);
    native::exit(1)
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(999)
}

fn after(ticks: u64) -> u64 {
    native::monotonic_ticks()
        .ok()
        .and_then(|now| now.checked_add(ticks))
        .unwrap_or_else(|| fail(3))
}
/// Sleep until a condition may hold. `false` after `ticks` without one.
pub fn wait(conditions: &[WaitCondition], ticks: u64) -> bool {
    native::ipc_wait(conditions, after(ticks)).unwrap_or_else(|_| fail(4)) != 0
}
/// `false` when the peer has ended or left its queue full for a second. One
/// lost peer must not end the service for the others.
pub fn send(to: SendEndpoint, message: &Outgoing) -> bool {
    let end = after(100);
    loop {
        match native::send(to, message) {
            Ok(()) => return true,
            Err(e) if e.is_again() => {}
            Err(e) if peer_gone(e) => return false,
            Err(_) => fail(5),
        }
        if after(0) >= end {
            return false;
        }
        // This fails when the peer ends meanwhile. The next send tells why.
        let _ = native::ipc_wait(&[WaitCondition::send(to)], after(10));
    }
}
/// The next message, without waiting. Attached capabilities are closed; the
/// caller still sees their count and must drop such a message.
pub fn receive(from: ReceiveEndpoint) -> Option<Received> {
    match native::receive(from) {
        Ok(message) => {
            if message.cap_count() != 0 && native::close_received_caps(&message).is_err() {
                fail(6)
            }
            Some(message)
        }
        Err(e) if e.is_again() => None,
        Err(_) => fail(7),
    }
}
