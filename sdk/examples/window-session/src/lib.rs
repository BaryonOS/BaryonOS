#![no_std]
//! Trusted userspace window policy. No hardware, storage or address-space access.
#![forbid(unsafe_code)]
#[cfg(test)]
extern crate std;
pub mod app_exit;
pub mod apps;
// Its tests include the file: the host tests run without the feature.
#[cfg(any(test, feature = "document-apps"))]
pub mod app_questions;
#[cfg(any(test, feature = "document-apps"))]
pub mod app_window;
#[cfg(feature = "sign-in")]
pub mod auth_broker;
#[cfg(feature = "auth-principal")]
pub mod auth_service;
#[cfg(any(feature = "sign-in", all(test, feature = "auth-principal")))]
pub mod auth_store;
pub mod boot;
pub mod clipboard;
pub mod consent;
#[cfg(any(test, feature = "document-apps"))]
pub mod documents;
pub mod front;
pub mod idle;
pub mod input;
pub mod install;
pub mod keyboard;
pub mod network;
pub mod no_input;
pub mod orbit;
pub mod personal_pins;
pub mod places;
#[cfg(any(test, feature = "session-issue"))]
pub mod principal;
#[cfg(any(test, feature = "project-keys"))]
pub mod project_keys;
pub mod quantum;
pub mod question;
pub mod recent_documents;
pub mod recovery;
pub mod retirement;
pub mod scene;
pub mod starts;
pub mod surface;
pub mod unlock;
#[cfg(any(test, feature = "sign-in"))]
pub mod view;
pub mod window_size;
// One interaction contract shared with the existing native preview. This is
// not an authentication provider and confers no kernel authority.
#[path = "../../../../ui/native/src/session.rs"]
pub mod session;
pub mod settings;
pub mod shell;
#[cfg(any(test, feature = "sign-in"))]
pub mod sign_in;
pub mod sticky;
pub mod typing;
