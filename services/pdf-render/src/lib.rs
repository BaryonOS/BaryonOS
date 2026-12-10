//! FR-A04 consumer of the vendored Hayro fork.
//!
//! This crate only fixes the dependency graph (`Cargo.lock`) and proves that
//! the fork builds without `std`. Rendering, limits and the PDF process
//! boundary follow in later steps.
#![no_std]
#![forbid(unsafe_code)]

pub use hayro;
