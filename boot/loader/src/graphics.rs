//! GOP is used only in live firmware preparation, before final memory-map freeze.
use super::{aligned, check, Failure, Firmware, Result};
use boot_protocol::display_modes;
use boot_protocol::graphics::{FramebufferInfo, FRAMEBUFFER_MAGIC};
use core::{ffi::c_void, mem::size_of, ptr};
use r_efi::{efi, protocols::graphics_output as gop};

fn pixel_format(info: &gop::ModeInformation) -> Option<u32> {
    let mask = info.pixel_information;
    display_modes::gop_pixel_format(
        info.pixel_format,
        [
            mask.red_mask,
            mask.green_mask,
            mask.blue_mask,
            mask.reserved_mask,
        ],
    )
}

pub fn prepare(fw: &Firmware) -> Result<FramebufferInfo> {
    let mut raw: *mut c_void = ptr::null_mut();
    let mut guid = gop::PROTOCOL_GUID;
    // SAFETY: Live BootServices; valid GUID and output slot. Firmware owns the
    // protocol and is trusted for its function pointers, only before EBS.
    check(
        unsafe { (fw.services().locate_protocol)(&mut guid, ptr::null_mut(), &mut raw) },
        b"GOP_LOCATE",
    )?;
    let protocol = raw.cast::<gop::Protocol>();
    if !aligned(protocol) {
        return Err(b"GOP_POINTER");
    }
    // SAFETY: The GUID identifies GOP, whose mode pointer is live firmware data.
    let mode = unsafe { (*protocol).mode };
    if !aligned(mode) {
        return Err(b"GOP_MODE_POINTER");
    }
    // SAFETY: Exclusive firmware preparation; copy integer mode count only.
    let count = unsafe { (*mode).max_mode };
    if count == 0 || count > 128 {
        return Err(b"GOP_MODE_COUNT");
    }
    let preferences: &[(u32, u32)] = if cfg!(feature = "desktop-hidpi") {
        &display_modes::HIDPI_MODES
    } else if cfg!(feature = "desktop-product") {
        &display_modes::PRODUCT_MODES
    } else if cfg!(feature = "desktop-mode") {
        &display_modes::DESKTOP_MODES
    } else {
        &[(800, 600)]
    };
    // (rank, mode number) of the best approved mode seen so far.
    let mut selected: Option<(usize, u32)> = None;
    for number in 0..count {
        let mut size = 0;
        let mut information = ptr::null_mut();
        // SAFETY: Valid live GOP and output slots; QueryMode allocates the info
        // buffer. No allocation or protocol pointer survives the freeze phase.
        let status =
            unsafe { ((*protocol).query_mode)(protocol, number, &mut size, &mut information) };
        if status != efi::Status::SUCCESS {
            continue;
        }
        if !aligned(information) || size < size_of::<gop::ModeInformation>() {
            return Err(b"GOP_QUERY_POINTER");
        }
        // SAFETY: Successful QueryMode initialized a full aligned info record.
        let copy = unsafe { information.read() };
        // SAFETY: QueryMode's allocated buffer belongs to this one call; after
        // copying it there are no references and FreePool receives the exact base.
        check(
            unsafe { (fw.services().free_pool)(information.cast()) },
            b"GOP_FREE",
        )?;
        if copy.version != 0 || pixel_format(&copy).is_none() {
            continue;
        }
        let rank = display_modes::gop_mode_rank(
            preferences,
            copy.horizontal_resolution,
            copy.vertical_resolution,
            copy.pixels_per_scan_line,
        );
        if let Some(rank) = rank {
            if selected.is_none_or(|(best, _)| rank < best) {
                selected = Some((rank, number));
            }
            if rank == 0 {
                break;
            }
        }
    }
    let (rank, selected) = selected.ok_or(b"GOP_REQUESTED_MODE" as Failure)?;
    // SAFETY: Mode came from bounded QueryMode, still before final map capture.
    check(
        unsafe { ((*protocol).set_mode)(protocol, selected) },
        b"GOP_SET_MODE",
    )?;
    #[cfg(feature = "product-boot-test")]
    super::screen::RESIZED.store(true, core::sync::atomic::Ordering::Relaxed);
    // SAFETY: SetMode leaves the protocol and its new mode record live; copy
    // metadata only, never the firmware's BLT callbacks or mode/info pointers.
    let (mode, information) = unsafe {
        let mode = (*protocol).mode;
        if !aligned(mode) {
            return Err(b"GOP_MODE_POINTER");
        }
        let info = (*mode).info;
        if !aligned(info) || (*mode).size_of_info < size_of::<gop::ModeInformation>() {
            return Err(b"GOP_INFO_POINTER");
        }
        ((*mode), *info)
    };
    if mode.mode != selected
        || information.version != 0
        || !display_modes::matches_selected_mode(
            preferences,
            rank,
            information.horizontal_resolution,
            information.vertical_resolution,
        )
    {
        return Err(b"GOP_MODE_CHANGED");
    }
    let result = FramebufferInfo {
        magic: FRAMEBUFFER_MAGIC,
        base: mode.frame_buffer_base,
        byte_len: mode.frame_buffer_size as u64,
        width: information.horizontal_resolution,
        height: information.vertical_resolution,
        stride: information.pixels_per_scan_line,
        pixel_format: pixel_format(&information).ok_or(b"GOP_GEOMETRY" as Failure)?,
        reserved: [0; 3],
    };
    result.validate().map_err(|_| b"GOP_GEOMETRY" as Failure)?;
    Ok(result)
}
