//! The loader side of `boot_protocol::session`: count the automatic restarts
//! of the image that starts now, and tell the kernel.
use super::{Firmware, PAGE_SIZE};
use boot_protocol::session::{
    beat, Handoff, Previous, BEAT_OFFSET, PAGE, PAGE_USED, RECORD_SIZE, SESSION_OFFSET,
    SESSION_SIZE,
};
use core::{arch::asm, ptr};

pub struct Session(Option<Previous>);

impl Session {
    /// Call before other allocations. `None`: the page is not free here, and
    /// the kernel then never resets the machine by itself.
    pub fn claim(fw: &Firmware) -> Option<Self> {
        fw.pages(1, r_efi::efi::RESERVED_MEMORY_TYPE, Some(PAGE)).ok()?;
        // SAFETY: Own identity-mapped page of RAM. Any bytes are a valid array,
        // and `Previous::read` trusts none of them.
        let left = unsafe { (PAGE as *const [u8; PAGE_USED]).read_volatile() };
        Some(Self(Previous::read(&left)))
    }

    /// This image was restarted too often: prefer another one.
    #[cfg(feature = "product-boot-test")]
    pub fn exhausted(&self, image: u64) -> bool {
        boot_protocol::session::start(self.0.as_ref(), image).restarts
            > boot_protocol::session::MAX_RESTARTS
    }

    /// The new record, and the message in the zeroed BootInfo page.
    pub fn begin(&self, image: u64, info: u64) {
        let mut handoff = Handoff::new(self.0.as_ref(), image);
        handoff.watchdog = super::watchdog::prepare().unwrap_or(0);
        // SAFETY: Own reserved page, and the retained BootInfo page that has
        // room for this extension (checked where the offset is defined). The
        // flushes name addresses in that page only and use no stack.
        unsafe {
            ptr::write_bytes(PAGE as *mut u8, 0, PAGE_SIZE as usize);
            (PAGE as *mut [u8; RECORD_SIZE]).write_volatile(handoff.current.encode());
            ((PAGE + BEAT_OFFSET as u64) as *mut [u8; 8]).write_volatile(beat(0));
            ((info + SESSION_OFFSET) as *mut [u8; SESSION_SIZE]).write(handoff.encode());
            // The kernel uses the page uncached, and a reset may drop cached lines.
            // shortcut: assumes CLFLUSH and lines of 64 bytes or more, read CPUID
            // leaf 1 before the first physical machine.
            for line in (PAGE..PAGE + PAGE_SIZE).step_by(64) {
                asm!("clflush [{}]", in(reg) line, options(nostack, preserves_flags));
            }
            asm!("mfence", options(nostack, preserves_flags));
        }
    }
}
