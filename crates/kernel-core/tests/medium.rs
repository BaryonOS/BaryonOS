//! The copy of an installation medium (issue 1824) is reserved by its own record. That it
//! lies above the frames that the kernel hands out today protects nothing: here they
//! reach far above it. This does not show that the kernel passes that record on: the trials of
//! the installer in QEMU do not show it either, because of those lower frames.
use boot_protocol::{medium::Medium, MemoryMap};
use kernel_core::{Error, Frames, Owner, Range, PAGE};
use std::sync::Mutex;

const START: u64 = 16 << 20;
const FRAMES: usize = 32768;
static POOL: Mutex<Frames<FRAMES>> = Mutex::new(Frames::new());

#[test]
fn no_page_of_the_copy_is_handed_out_when_the_limit_is_above_it() {
    let copy = Medium::new(START).unwrap();
    let mut entry = [0; 48];
    entry[0] = 2;
    entry[8..16].copy_from_slice(&START.to_le_bytes());
    entry[24..32].copy_from_slice(&Medium::PAGES.to_le_bytes());
    let map = MemoryMap::new(&entry, 48, 1).unwrap();
    let pages = Medium::decode(&copy.to_bytes(), &map, &[]).unwrap().pages();
    let reserved = Range {
        start: pages.start,
        end: pages.end,
    };
    assert!(pages.end < FRAMES as u64 * PAGE);

    let mut frames = POOL.lock().unwrap();
    // Even when the firmware calls all of it free.
    let all = Range::pages(0, FRAMES as u64).unwrap();
    frames.admit(all, 7, 8, &[reserved]);
    let mut given = 0;
    loop {
        match frames.allocate(Owner::Kernel, |_| {}) {
            Ok(page) => {
                assert!(!(pages.start..pages.end).contains(&page), "{page:x}");
                given += 1;
            }
            Err(error) => break assert_eq!(error, Error::Exhausted),
        }
    }
    // Page zero is never given.
    assert_eq!(given, FRAMES as u64 - Medium::PAGES - 1);
}
