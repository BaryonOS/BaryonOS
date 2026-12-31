//! Host checks of the loader with a counting substitute for UEFI FreePool.
use super::*;

#[test]
fn release_only_successful_allocations_even_when_inspection_fails() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    static FREES: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "efiapi" fn release(_: *mut core::ffi::c_void) -> efi::Status {
        FREES.fetch_add(1, SeqCst);
        efi::Status::SUCCESS
    }
    unsafe extern "efiapi" fn failed_release(_: *mut core::ffi::c_void) -> efi::Status {
        FREES.fetch_add(1, SeqCst);
        efi::Status::DEVICE_ERROR
    }
    // SAFETY: Mock ownership transfers use live stack arrays for successful results.
    unsafe {
        for (status, p) in [
            (efi::Status::SUCCESS, ptr::null_mut()),
            (efi::Status::DEVICE_ERROR, ptr::dangling_mut::<u8>()),
        ] {
            assert_eq!(
                with_pool(status, p, release, |_| -> Option<u8> { panic!() }),
                None
            );
        }
        assert_eq!(FREES.load(SeqCst), 0);
        let mut short = [0x8a, 42, 0];
        assert_eq!(
            with_pool(efi::Status::SUCCESS, short.as_mut_ptr(), release, |p| {
                copy_resource(p)
            }),
            None
        );
        assert_eq!(FREES.load(SeqCst), 1);
        let mut end = [0x79, 0];
        assert_eq!(
            with_pool(efi::Status::SUCCESS, end.as_mut_ptr(), release, |p| {
                copy_resource(p)
            }),
            None
        );
        assert_eq!(FREES.load(SeqCst), 2);
        let mut bytes = [0; 48];
        bytes[..7].copy_from_slice(&[0x8a, 43, 0, 0, 0, 0, 32]);
        bytes[14..22].copy_from_slice(&0xf0000000u64.to_le_bytes());
        bytes[22..30].copy_from_slice(&4095u64.to_le_bytes());
        bytes[38..46].copy_from_slice(&4096u64.to_le_bytes());
        let f = Function {
            segment: 0,
            bus: 0,
            devfn: 0xfa,
            vendor_id: 0x8086,
            device_id: 0x2922,
        };
        let copied = with_pool(efi::Status::SUCCESS, bytes.as_mut_ptr(), release, |p| {
            copy_resource(p)
        })
        .unwrap();
        assert!(Abar::from_uefi(f, &copied).is_none());
        assert_eq!(FREES.load(SeqCst), 3);
        bytes[46] = 0x79;
        assert_eq!(
            with_pool(efi::Status::SUCCESS, bytes.as_mut_ptr(), release, |p| {
                copy_resource(p)
            }),
            Some(bytes)
        );
        assert_eq!(FREES.load(SeqCst), 4);
        assert_eq!(
            with_pool(
                efi::Status::SUCCESS,
                bytes.as_mut_ptr(),
                failed_release,
                |p| copy_resource(p)
            ),
            None
        );
        assert_eq!(FREES.load(SeqCst), 5);
    }
}
#[test]
fn reject_ambiguous_bar5() {
    let mut valid = [0; 10];
    valid[0] = 0x29228086;
    valid[1] = 2;
    valid[2] = 0x01060101;
    valid[9] = 0xf0000000;
    let at = (0, 0, 0xfa);
    let (f, base) = snapshot(&valid, at).unwrap();
    assert_eq!(
        (f.devfn, f.vendor_id, f.device_id, base),
        (0xfa, 0x8086, 0x2922, 0xf0000000)
    );
    for (idx, bad) in [
        (1, 0),
        (2, 0x01060001),
        (3, 0x00010000),
        (8, 4),
        (8, 6),
        (9, 0),
        (9, 0xf0000008),
        (9, 1),
    ] {
        let mut config = valid;
        config[idx] = bad;
        assert_eq!(snapshot(&config, at), None);
    }
}
