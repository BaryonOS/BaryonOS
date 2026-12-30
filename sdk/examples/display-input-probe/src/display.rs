#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
mod common;
use common::*;
use nieuw_os_display_client::{
    wire::{Blit, FrameTile, Rectangle},
    DisplayClient, DisplaySource, NativeTransport,
};
use nieuw_os_sdk_runtime::native;

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    main()
}
#[inline(never)]
fn main() -> ! {
    boot();
    for offset in (FRAME_PHASE..=FRAME_CLOSED).step_by(8) {
        put(offset, 0);
    }
    let source = handle(SOURCE);
    if word(GENERATION) == 2 {
        output_denied(0x80, word(OLD_SOURCE), -4, OLD_DENIED, 10);
    }
    output_denied(0x80, word(WRONG_TYPE), -6, CAP_DENIED, 12);
    // No INPUT grant exists in this PID, including the stolen peer integer.
    denied(0x82, [word(PEER_INPUT), 0, 0, 0, 0, 0], -4, CAP_DENIED, 14);
    cap_restrictions(source, 4096);
    let mut client = DisplayClient::new(NativeTransport, DisplaySource::from_handle(source));
    let geometry = client.geometry().unwrap_or_else(|_| fail(40));
    check(
        u64::from(geometry.width) == DEV_WIDTH && u64::from(geometry.height) == DEV_HEIGHT,
        39,
    );
    put(WIDTH, u64::from(geometry.width));
    put(HEIGHT, u64::from(geometry.height));
    put(EPOCH, geometry.epoch);
    let (x, y) = tile_position(word(GENERATION));
    let rect = Rectangle {
        x,
        y,
        width: TILE_WIDTH as u16,
        height: TILE_HEIGHT as u16,
    };
    let mut pixels = [0u8; TILE_BYTES];
    for row in 0..TILE_HEIGHT {
        for col in 0..TILE_WIDTH {
            let at = (row * TILE_WIDTH + col) * 4;
            pixels[at..at + 4].copy_from_slice(&pixel(word(GENERATION), col, row).to_le_bytes());
        }
    }
    client.blit(rect, &pixels).unwrap_or_else(|_| fail(41));
    bump(BLITS);
    let good = Blit {
        epoch: geometry.epoch,
        rectangle: rect,
    }
    .encode()
    .unwrap_or_else(|_| fail(42));
    let mut malformed = good;
    malformed[..8].copy_from_slice(&(geometry.epoch + 1).to_le_bytes());
    denied(
        0x81,
        [
            source.raw(),
            malformed.as_ptr() as u64,
            pixels.as_ptr() as u64,
            TILE_BYTES as u64,
            0,
            0,
        ],
        -1,
        DISPLAY_DENIED,
        43,
    );
    malformed = good;
    malformed[8..12].copy_from_slice(&(geometry.width - 1).to_le_bytes());
    denied(
        0x81,
        [
            source.raw(),
            malformed.as_ptr() as u64,
            pixels.as_ptr() as u64,
            TILE_BYTES as u64,
            0,
            0,
        ],
        -1,
        DISPLAY_DENIED,
        44,
    );
    malformed = good;
    malformed[20] = 1;
    denied(
        0x81,
        [
            source.raw(),
            malformed.as_ptr() as u64,
            pixels.as_ptr() as u64,
            TILE_BYTES as u64,
            0,
            0,
        ],
        -1,
        DISPLAY_DENIED,
        45,
    );
    malformed = good;
    malformed[16..18].copy_from_slice(&33u16.to_le_bytes());
    denied(
        0x81,
        [
            source.raw(),
            malformed.as_ptr() as u64,
            pixels.as_ptr() as u64,
            TILE_BYTES as u64,
            0,
            0,
        ],
        -1,
        DISPLAY_DENIED,
        46,
    );
    // Last alpha byte invalid: no row may be stored before full validation.
    let rejected = [0x00ee_eeeeu32.to_le_bytes(); TILE_WIDTH * TILE_HEIGHT];
    for (destination, value) in pixels.chunks_exact_mut(4).zip(rejected) {
        destination.copy_from_slice(&value);
    }
    pixels[TILE_BYTES - 1] = 1;
    denied(
        0x81,
        [
            source.raw(),
            good.as_ptr() as u64,
            pixels.as_ptr() as u64,
            TILE_BYTES as u64,
            0,
            0,
        ],
        -1,
        DISPLAY_DENIED,
        47,
    );
    denied(
        0x81,
        [
            source.raw(),
            good.as_ptr() as u64,
            pixels.as_ptr() as u64,
            TILE_BYTES as u64 - 4,
            0,
            0,
        ],
        -1,
        DISPLAY_DENIED,
        48,
    );
    denied(
        0x81,
        [
            source.raw(),
            BAD_POINTER,
            pixels.as_ptr() as u64,
            TILE_BYTES as u64,
            0,
            0,
        ],
        -3,
        DISPLAY_DENIED,
        49,
    );
    denied(
        0x81,
        [
            source.raw(),
            good.as_ptr() as u64,
            PARTIAL_PIXELS,
            TILE_BYTES as u64,
            0,
            0,
        ],
        -3,
        DISPLAY_DENIED,
        50,
    );
    denied(
        0x81,
        [
            source.raw(),
            good.as_ptr() as u64,
            pixels.as_ptr() as u64,
            TILE_BYTES as u64,
            1,
            0,
        ],
        -1,
        DISPLAY_DENIED,
        51,
    );
    denied(
        0x80,
        [source.raw(), BAD_POINTER, 32, 0, 0, 0],
        -3,
        DISPLAY_DENIED,
        52,
    );
    prefix_unchanged();
    let mut out = [SENTINEL; 32];
    denied(
        0x80,
        [source.raw(), out.as_mut_ptr() as u64, 31, 0, 0, 0],
        -1,
        DISPLAY_DENIED,
        53,
    );
    check(out == [SENTINEL; 32], 54);
    bump(UNCHANGED);
    batch_probe(source, geometry.epoch);
    wait();
    check(native::close(source).is_ok(), 55);
    put(FRAME_CLOSED, 1);
    // Observe successful-close cleanup before a refused syscall could clean up.
    loop {
        let control = word(CONTROL);
        if control == 5 {
            break;
        }
        check(control == 1, 141);
        check(native::yield_now().is_ok(), 142);
    }
    output_denied(0x80, source.raw(), -4, CLOSED, 56);
    refused_frame(
        source.raw(),
        geometry.epoch,
        word(FRAME_TOKEN),
        -4,
        FRAME_DENIED,
        140,
    );
    finish()
}
// Successes use the native SDK transport; only stale/closed receipts use raw injection.
fn begin(source: nieuw_os_sdk_runtime::Handle, epoch: u64) -> u64 {
    let token = native::display_begin_frame(source, epoch).unwrap_or_else(|_| fail(100));
    bump(FRAME_BEGINS);
    token
}
fn stage(source: nieuw_os_sdk_runtime::Handle, epoch: u64, token: u64, alternate: bool) {
    let descriptor = FrameTile {
        epoch,
        token,
        rectangle: Rectangle {
            x: 64,
            y: 64,
            width: 32,
            height: 8,
        },
    }
    .encode()
    .unwrap_or_else(|_| fail(101));
    let mut pixels = [0; TILE_BYTES];
    for y in 0..TILE_HEIGHT {
        for x in 0..TILE_WIDTH {
            let color = if alternate {
                frame_pixel(x, y)
            } else {
                pixel(1, x, y)
            };
            let at = (y * TILE_WIDTH + x) * 4;
            pixels[at..at + 4].copy_from_slice(&color.to_le_bytes());
        }
    }
    check(
        native::display_stage_tile(source, &descriptor, &pixels) == Ok(256),
        102,
    );
    bump(FRAME_STAGES);
}
fn present(source: nieuw_os_sdk_runtime::Handle, epoch: u64, token: u64) {
    check(
        native::display_present_frame(source, epoch, token) == Ok(0),
        103,
    );
    bump(FRAME_PRESENTS);
}
fn refused_frame(source: u64, epoch: u64, token: u64, error: i64, counter: u64, step: u64) {
    denied(0x88, [source, epoch, token, 0, 0, 0], error, counter, step);
}
fn phase(number: u64, next_control: u64) {
    put(FRAME_PHASE, number);
    loop {
        let control = word(CONTROL);
        if control == next_control {
            break;
        }
        check(
            (number > 1 && control == number) || (number == 1 && control == 0),
            104,
        );
        check(native::yield_now().is_ok(), 105);
    }
}
fn batch_probe(source: nieuw_os_sdk_runtime::Handle, epoch: u64) {
    if word(GENERATION) == 2 {
        refused_frame(
            word(OLD_SOURCE),
            word(OLD_FRAME_EPOCH),
            word(OLD_FRAME_TOKEN),
            -4,
            FRAME_OLD_DENIED,
            106,
        );
    }
    let first = begin(source, epoch);
    put(STAGE, 1);
    phase(1, 2); // The host captures the untouched framebuffer before staging.
    stage(source, epoch, first, true);
    phase(2, 3);
    check(native::display_abort_frame(source, epoch) == Ok(0), 107);
    bump(FRAME_ABORTS);
    refused_frame(source.raw(), epoch, first, -5, FRAME_DENIED, 108);
    let superseded = begin(source, epoch);
    stage(source, epoch, superseded, true);
    let discarded = begin(source, epoch);
    check(discarded > superseded && superseded > first, 109);
    refused_frame(source.raw(), epoch, superseded, -5, FRAME_DENIED, 110);
    // Refusing a stale receipt also retires the current batch.
    refused_frame(source.raw(), epoch, discarded, -5, FRAME_DENIED, 111);
    let visible = begin(source, epoch);
    stage(source, epoch, visible, true);
    phase(3, 4);
    present(source, epoch, visible);
    refused_frame(source.raw(), epoch, visible, -5, FRAME_DENIED, 112);
    phase(4, 5);
    let restore = begin(source, epoch);
    stage(source, epoch, restore, false);
    present(source, epoch, restore);
    let closing = begin(source, epoch);
    stage(source, epoch, closing, true);
    put(FRAME_TOKEN, closing);
    // The host observes restored pixels before the final real mouse-up ACK.
    phase(5, 1);
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(999)
}
