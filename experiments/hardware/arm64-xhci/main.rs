#![cfg_attr(all(target_arch = "aarch64", target_os = "none"), no_std, no_main)]

#[cfg(all(target_arch = "aarch64", target_os = "none"))]
mod guest;

#[cfg(not(all(target_arch = "aarch64", target_os = "none")))]
fn main() -> Result<(), &'static str> {
    Err("This QEMU guest requires aarch64-unknown-none and the supplied linker script")
}
