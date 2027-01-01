#![no_std]
#![forbid(unsafe_code)]

//! The stable M1 wire ABI remains the default; the isolated legacy SMP wire
//! layout is selected only by the explicit opt-in loader/kernel feature.

pub mod acpi;
pub mod boot_disk;
pub mod disk;
pub mod display_modes;
pub mod dmar;
#[cfg(not(feature = "smp-legacy-wire"))]
pub mod endorsement;
pub mod firmware;
pub mod floor;
pub mod gpt;
#[cfg(not(feature = "smp-legacy-wire"))]
pub mod graphics;
#[cfg(feature = "smp-legacy-wire")]
#[path = "graphics_legacy.rs"]
pub mod graphics;
pub mod install;
#[cfg(not(feature = "smp-legacy-wire"))]
pub mod language;
#[cfg(feature = "smp-legacy-wire")]
mod legacy;
#[cfg(not(feature = "smp-legacy-wire"))]
pub mod medium;
#[cfg(not(feature = "smp-legacy-wire"))]
pub mod pci_bar;
#[cfg(not(feature = "smp-legacy-wire"))]
pub mod pci_root;
#[cfg(not(feature = "smp-legacy-wire"))]
pub mod recovery;
#[cfg(not(feature = "smp-legacy-wire"))]
pub mod recovery_start;
#[cfg(feature = "smp-legacy-wire")]
pub mod smp;
#[cfg(not(feature = "smp-legacy-wire"))]
mod stable;
#[cfg(feature = "smp-legacy-wire")]
pub use legacy::*;
#[cfg(not(feature = "smp-legacy-wire"))]
pub use stable::*;
pub mod ivrs;
pub mod picture;
pub mod pm_timer;
pub mod registers;
pub mod session;
pub mod trial;
pub mod wdat;
