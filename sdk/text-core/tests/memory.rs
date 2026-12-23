//! Every allocation fails once. One that cannot report that ends the process.
use nieuw_os_text_core::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local!(static LEFT: Cell<usize> = const { Cell::new(usize::MAX) });

struct Limited;
fn refused() -> bool {
    LEFT.with(|left| {
        let count = left.get();
        left.set(count.saturating_sub(usize::from(count != usize::MAX)));
        count == 0
    })
}
// SAFETY: every call goes to the system allocator unchanged, or gives null, which means "no memory".
unsafe impl GlobalAlloc for Limited {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if refused() {
            return core::ptr::null_mut();
        }
        // SAFETY: the caller keeps the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        // SAFETY: `at` came from the system allocator with this layout.
        unsafe { System.dealloc(at, layout) }
    }
    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if refused() {
            return core::ptr::null_mut();
        }
        // SAFETY: `at` came from the system allocator with this layout.
        unsafe { System.realloc(at, layout, size) }
    }
}
#[global_allocator]
static MEMORY: Limited = Limited;

/// Run with room for 0, 1, 2 ... allocations until it succeeds.
fn sweep<T>(document: &mut Document, mut run: impl FnMut(&mut Document) -> Result<T, Error>) {
    let before = format!("{document:?}");
    for left in 0..200 {
        LEFT.with(|cell| cell.set(left));
        let result = run(document);
        LEFT.with(|cell| cell.set(usize::MAX));
        match result {
            Ok(_) => return assert!(left > 0, "nothing was allocated"),
            Err(error) => assert_eq!(error, Error::Memory),
        }
        assert_eq!(format!("{document:?}"), before);
    }
    panic!("still no success");
}

#[test]
fn without_memory_nothing_changes_and_nothing_stops() {
    let utf8 = Encoding::Utf8 { mark: false };
    let wide = Encoding::Utf16Be { mark: true };
    let bytes = ["aé\r\nb\n日\r\n".repeat(40).as_bytes(), b"\xff"].concat();
    let open = |bytes: &[u8]| Document::open(bytes, utf8, Ending::Lf).unwrap();
    for encoding in [utf8, wide, Encoding::Western] {
        sweep(&mut open(&bytes), |_| {
            Document::open(&bytes, encoding, Ending::Lf)
        });
        sweep(&mut open(&bytes), |document| {
            document.save(encoding, Losses::Accept)
        });
    }
    let long = "x\n".repeat(900);
    sweep(&mut open(&bytes), |document| document.edit(0..3, &long));
    sweep(&mut open(b"a\rb\nc"), |document| document.edit(2..3, ""));
    sweep(&mut open(b"a\n\n\rb"), |document| document.edit(4..4, "\n"));
    sweep(&mut open(&bytes), |document| {
        document.set_ending(Ending::CrLf)
    });
    let mut document = open(&bytes);
    let mut change = Some(document.edit(0..3, &long).unwrap());
    sweep(&mut document, |document| {
        document.save(utf8, Losses::Accept)
    });
    sweep(&mut document, |document| {
        document
            .undo(change.take().unwrap())
            .map_err(|(kept, error)| {
                change = Some(kept);
                error
            })
    });
    assert_eq!(document.save(utf8, Losses::Refuse).unwrap(), bytes);
}
