#![no_std]
#![forbid(unsafe_code)]
//! Bounded QEMU TPM2 CRB transport core. No MMIO adapter, crypto or trust-anchor
//! policy lives here. Host Io models and crosscompilation are not native proof.
//! `event_log` parses the firmware TCG2 event log for the REL-05 loader.
//! `o2` is the fixed command sequence of each kernel-composed sign-in operation.
//! `orderly` decides when the TPM is told that the power may go.
pub mod codec;
pub mod event_log;
pub mod o2;
pub mod orderly;
pub mod transport;
/// For the command and response buffers that a caller of `o2` must erase.
pub use zeroize;
