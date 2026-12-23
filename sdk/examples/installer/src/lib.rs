#![no_std]
#![forbid(unsafe_code)]
//! The screens of the installer: your plan, the drive, the work and its end.
//!
//! This crate reads no drive and writes none. The caller supplies what a
//! read-only inventory found and carries out the [`Request`]s; what stands on
//! the screen during the work is only what the writer reported.
pub mod model;
pub mod render;
pub mod text;
