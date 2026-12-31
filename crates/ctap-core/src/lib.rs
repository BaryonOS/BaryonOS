#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Bounded messages of the FIDO2 security key protocol. See README.md.

pub mod cbor;
pub mod hid;
pub mod message;
