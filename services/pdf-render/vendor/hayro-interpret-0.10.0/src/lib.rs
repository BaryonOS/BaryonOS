/*!
A crate for interpreting PDF files.

This crate provides an abstraction to interpret the content of a PDF file and render them
into an abstract [`Device`], which clients can implement as needed. This allows you, for
example, to render PDF files to bitmaps (which is what the `hayro` crate does), or other formats
such as SVG.

It should be noted that this crate is still very much in development. Therefore it currently
lacks pretty much any documentation on how to use it. Its current API also only really makes it
useful for rendering to PNG or SVG, though this will be improved upon in the future.

# Examples
See the `examples` folder on the GitHub repository. Apart from that, you can also consult
the implementation of `hayro` and `hayro-svg` to get an idea on how to use this crate.

# Safety
This crate forbids unsafe code via a crate-level attribute.

# Cargo features
This crate has two default features:
- `embed-fonts`: PDF processors are required to support 14 predefined fonts that do not need to be
  embedded into a PDF file. If you enable this feature, hayro will embed a (permissively-licensed)
  substitute for each font, so that you don't have to implement your custom font loading logic. This
  will add around ~240KB to your binary.
- `embed-cmaps`: Embed the 61 predefined cmaps, so that you don't have to implement your custom
  cmap loading logic. This will add around ~250KB to your binary.
- `std` (fork): enabled by default. Without it the crate builds with `core` and `alloc` only,
  and ICC-based colour management (`moxcms`) is not available: `ICCBased` colour spaces fall
  back to `/Alternate` or the device space with the same number of components, and `DeviceCMYK`
  and `Lab` are converted by formula.
*/

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

extern crate alloc;

// Fork (no_std): heap items that the std prelude would otherwise provide.
#[allow(unused_imports)]
mod prelude {
    pub(crate) use alloc::borrow::ToOwned;
    pub(crate) use alloc::boxed::Box;
    pub(crate) use alloc::string::{String, ToString};
    pub(crate) use alloc::vec::Vec;
    pub(crate) use alloc::{format, vec};
    #[cfg(not(feature = "std"))]
    // `kurbo::common::FloatFuncs` disappears once any crate enables `kurbo/std`.
    pub(crate) use core_maths::CoreFloat;
}

// Fork (no_std): the same choices as hayro-syntax without std. With std nothing changes.
#[allow(unused_imports)]
mod sync {
    #[cfg(feature = "std")]
    pub(crate) use rustc_hash::FxHashMap;
    #[cfg(not(feature = "std"))]
    pub(crate) use alloc::collections::BTreeMap as FxHashMap;
    #[cfg(feature = "std")]
    pub(crate) use std::collections::HashSet;
    #[cfg(not(feature = "std"))]
    pub(crate) use alloc::collections::BTreeSet as HashSet;
    #[cfg(feature = "std")]
    pub(crate) use std::sync::OnceLock;
    #[cfg(not(feature = "std"))]
    pub(crate) use core::cell::OnceCell as OnceLock;

    /// `Send + Sync` with std; no bound without std, where hayro-syntax objects use `Rc`.
    #[cfg(feature = "std")]
    pub(crate) trait MaybeSendSync: Send + Sync {}
    #[cfg(feature = "std")]
    impl<T: Send + Sync> MaybeSendSync for T {}
    #[cfg(not(feature = "std"))]
    pub(crate) trait MaybeSendSync {}
    #[cfg(not(feature = "std"))]
    impl<T> MaybeSendSync for T {}
}

mod cache;
mod canvas;
mod context;
mod convert;
mod device;
mod function;
mod function_shading;
mod interpret;
mod mesh;
mod ocg;
mod types;
mod x_object;

pub mod color;
pub mod encode;
pub mod font;
pub mod gradient;
pub mod pattern;
pub mod shading;
pub mod util;

pub use cache::CacheKey;
pub use context::*;
pub use device::*;
pub use function::{Function, TransferFunction};
pub use hayro_cmap;
pub use hayro_syntax;
pub use interpret::*;
pub use kurbo;
pub use types::*;
pub use util::{RectExt, TransformExt};
pub use x_object::soft_mask::*;
