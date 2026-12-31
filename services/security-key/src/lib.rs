#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! The process between a security key and sign-in. See README.md.

pub mod ask;
pub mod service;
pub mod wire;
