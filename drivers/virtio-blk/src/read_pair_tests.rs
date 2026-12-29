//! Synthetic RAM only: no PCI/port I/O or real device DMA is executed.
extern crate std;
use super::*;
use std::vec::Vec;
unsafe extern "C" {
    fn mmap(
        address: *mut u8,
        length: usize,
        protection: i32,
        flags: i32,
        fd: i32,
        offset: i64,
    ) -> *mut u8;
    fn munmap(address: *mut u8, length: usize) -> i32;
}
struct Ram(*mut u8);
impl Ram {
    fn new() -> Self {
        // SAFETY: Private anonymous test RAM. NOREPLACE refuses existing mappings.
        let address = unsafe { mmap(0x0800_0000 as *mut u8, 8 * 4096, 3, 0x100022, -1, 0) };
        assert_eq!(address as usize, 0x0800_0000);
        Self(address)
    }
    fn snapshot(&self) -> Vec<u8> {
        // SAFETY: Exclusive live mapping; snapshots run with no concurrent writer.
        unsafe { std::slice::from_raw_parts(self.0, 8 * 4096).to_vec() }
    }
}
impl Drop for Ram {
    fn drop(&mut self) {
        // SAFETY: Every model object retired; no actual DMA was ever authorized.
        assert_eq!(unsafe { munmap(self.0, 8 * 4096) }, 0);
    }
}
fn pool() -> DmaPool {
    DmaPool {
        descriptors: 0x0800_1000,
        available: 0x0800_2000,
        used: 0x0800_3000,
        request: 0x0800_4000,
        bounce: 0x0800_5000,
    }
}
fn pages(pool: DmaPool) -> ReadPairPages {
    // SAFETY: Owned mapping remains live through all model operations; no physical DMA.
    unsafe {
        ReadPairPages::from_owned_pages(pool, pool.bounce, pool.bounce + 4096, pool.bounce + 4096)
            .unwrap()
    }
}
fn device(pair: bool) -> Device {
    Device {
        function: Function::Primary,
        common: 0,
        notify: 0,
        config: 0,
        pool: pool(),
        read_pair: pair.then(|| pages(pool())),
        pair_active: false,
        capacity: 32,
        available: 0,
        used: 0,
        pending: false,
        ready: true,
        operation: virtio_core::Operation::Flush,
        prepared: false,
        negotiated: Negotiated {
            offered: virtio_core::VERSION_1 | virtio_core::READ_ONLY,
            features: virtio_core::VERSION_1 | virtio_core::READ_ONLY,
            queue_max: QUEUE_SIZE,
            notify_offset: 0,
            capacity: 32,
            block_size: 512,
        },
    }
}
#[test]
fn pair_refusals_completion_canaries_and_retention() {
    let ram = Ram::new();
    let before = ram.snapshot();
    let p = pool();
    for (first, phys, cpu) in [
        (p.bounce + 1, p.bounce + 4096, p.bounce + 4096),
        (p.bounce, p.bounce + 8192, p.bounce + 8192),
        (p.bounce, p.bounce + 4096, p.bounce + 8192),
    ] {
        // SAFETY: Invalid shape rejected before access; test owns the mapped pages.
        assert!(matches!(
            unsafe { ReadPairPages::from_owned_pages(p, first, phys, cpu) },
            Err(Error::Range)
        ));
    }
    let mut default = device(false);
    assert_eq!(default.prepare_read_pair(0), Err(Error::Unsupported));
    for enabled in [false, true] {
        let mut d = device(enabled);
        assert_eq!(
            d.prepare_operation(
                virtio_core::Operation::Read {
                    sector: 0,
                    offset: 0,
                    length: 8192
                },
                None,
                false
            ),
            Err(Error::Range)
        );
    }
    assert_eq!(ram.snapshot(), before);
    let mut d = device(true);
    for sector in [17, u64::MAX] {
        assert_eq!(d.prepare_read_pair(sector), Err(Error::Range));
    }
    assert_eq!(ram.snapshot(), before);
    d.prepare_read_pair(16).unwrap();
    assert_eq!(d.prepare_read_pair(0), Err(Error::Busy));
    assert_eq!(d.submit(0, true, false), Err(Error::Busy));
    let prepared = ram.snapshot();
    assert_eq!(d.poll_into(0, &mut [0; 8192]), Err(Error::Invalid));
    assert_eq!(ram.snapshot(), prepared);
    d.publish_prepared(true).unwrap(); // suppressed notify, no actual device/PCI access
    assert_eq!(d.prepare_read_pair(0), Err(Error::Busy));
    let mut output = [0xa6; 8194];
    assert_eq!(
        d.poll_read_pair_into(0, &mut output[1..8192]),
        Err(Error::Range)
    );
    assert_eq!(d.poll_read_pair_into(0, &mut output[1..8193]), Ok(None));
    // SAFETY: Synthetic device writes within exclusive host pages, no actual DMA.
    unsafe {
        for i in 0..8192 {
            write8(p.bounce + i, (i % 251) as u8);
        }
        write8(p.request + 16, 0);
        write32(p.used + 4, 0);
        write32(p.used + 8, 8193);
        write16(p.used + 2, 1);
    }
    for injection in [5, 6, 7, 8, 9, 20] {
        assert_eq!(
            d.poll_read_pair_into(injection, &mut output[1..8193]),
            Err(Error::Protocol)
        );
        assert_eq!(output, [0xa6; 8194]);
        assert!(d.pending());
    }
    assert_eq!(d.poll_into(0, &mut output), Err(Error::Invalid));
    assert_eq!(
        d.poll_read_pair_into(0, &mut output[1..8193]),
        Ok(Some(Completion::Success))
    );
    assert_eq!((output[0], output[8193]), (0xa6, 0xa6));
    for (i, b) in output[1..8193].iter().enumerate() {
        assert_eq!(*b, (i % 251) as u8);
    }
    assert!(!d.pending());
    let last = ram.snapshot();
    assert!(last[..4096].iter().all(|v| *v == 0));
    assert!(last[7 * 4096..].iter().all(|v| *v == 0));
    d.prepare_read_pair(0).unwrap();
    d.publish_prepared(true).unwrap();
    output.fill(0xa6);
    // SAFETY: Model completion for the second request, within the owned used ring.
    unsafe {
        write32(p.used + 12, 0);
        write32(p.used + 16, 8193);
        write16(p.used + 2, 2);
    }
    assert_eq!(
        d.poll_read_pair_into(10, &mut output),
        Ok(Some(Completion::Io))
    );
    assert_eq!(output, [0xa6; 8194]);
    d.prepare_operation(
        virtio_core::Operation::Read {
            sector: 0,
            offset: 0,
            length: 512,
        },
        None,
        false,
    )
    .unwrap();
    assert_eq!(d.poll_read_pair_into(0, &mut output), Err(Error::Invalid));
    assert!(d.prepared && !d.pending);
    d.publish_prepared(true).unwrap();
    // Finish this ordinary request before modeling reset of another pair.
    // SAFETY: Third synthetic used entry; no real DMA or concurrent access.
    unsafe {
        write32(p.used + 20, 0);
        write32(p.used + 24, 513);
        write8(p.request + 16, 0);
        write16(p.used + 2, 3);
    }
    assert_eq!(d.poll_into(0, &mut output), Ok(Some(Completion::Success)));
    d.prepare_read_pair(0).unwrap();
    d.publish_prepared(true).unwrap();
    d.ready = false; // admission stopped: no actual reset/BME proof.
    assert_eq!(d.prepare_read_pair(0), Err(Error::Offline));
    assert_eq!(d.poll_read_pair_into(0, &mut output), Err(Error::Offline));
    assert!(d.read_pair.is_some());
    assert_eq!(d.pool(), p);
}
