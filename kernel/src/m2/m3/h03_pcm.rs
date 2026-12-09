//! H03-T3b row 6 (`test-h03-audio-pcm`): the broker's one-page PCM window
//! and its call-time lookup (B1-a). The `0xC1` arm and the M3 transport
//! bring-up build on these items.
use super::*;
use nieuw_os_virtio_snd::pcm::PCM_WINDOW_LEN;

/// The first page after the `ipc_probe` image: its text, data and rodata end
/// at `DATA + 0x4000`, which `userspace/ipc_linker.ld` asserts. Spec rev1's
/// `DATA + 0x1000` is the probe's own message page.
pub const PCM_WINDOW: u64 = DATA + 0x4000;
const _: () = assert!(PCM_WINDOW_LEN == PAGE && PCM_WINDOW.is_multiple_of(PAGE));

/// B1-a: the physical page behind the caller's own window, present,
/// writable and NX, or `None`; never a panic. Invariant (K3): the window
/// mapping is immutable after spawn, so any mapping syscall added to this
/// profile must revisit this lookup. B1-c: the profile is IF=0 on one CPU
/// (`native-smp*` is excluded in `m3.rs`), so nothing changes the mapping
/// between this lookup and the copy that follows it.
pub fn window(p: &Process) -> Option<u64> {
    p.mappings()
        .iter()
        .find(|m| m.va == PCM_WINDOW && m.kind == Kind::Data && m.writable && !m.executable)
        .map(|m| m.pa)
}

/// Step 5: map one zeroed user RW/NX page at `PCM_WINDOW` in the broker at
/// manifest time, before any user start, then require the lookup to find it.
pub fn map_window(state: &mut State, slot: usize) {
    let mut p = replace(&mut state.processes[slot], Process::new());
    if p.mappings().iter().any(|m| m.va == PCM_WINDOW) {
        serial::write(b"H03:PCM:WINDOW_TAKEN\n");
        serial::exit(0x11);
    }
    state.add_user(&mut p, PCM_WINDOW, Kind::Data, true, false, true);
    let found = window(&p).is_some();
    state.processes[slot] = p;
    if !found {
        serial::write(b"H03:PCM:WINDOW_MISSING\n");
        serial::exit(0x11);
    }
    serial::write(b"H03:PCM:WINDOW:OK\n");
}
