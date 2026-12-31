#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]
#[cfg(all(target_os = "none", target_arch = "aarch64"))]
#[path = "../../../experiments/hardware/arm64-virtio-net/guest.rs"]
mod guest;
#[cfg(not(target_os = "none"))]
fn main() {
    eprintln!("Build the isolated AArch64 fixture.");
}
