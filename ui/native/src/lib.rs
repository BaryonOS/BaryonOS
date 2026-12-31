//! Native Materiaal front-end building blocks, without device access.
//!
//! The adapter authenticates input and owns display capabilities. This crate
//! owns document interaction and produces bounded private-RAM tiles. Host
//! checks do not demonstrate a native compositor or complete product.
#![no_std]
#![forbid(unsafe_code)]

pub mod a11y;
pub mod compare;
pub mod controller;
pub mod design;
#[cfg(not(target_os = "none"))]
pub mod desktop;
pub mod render;
pub mod sem1;
pub mod session;
pub mod text;
pub mod undo;
pub mod workspace;
use nieuw_os_graphics::scale::Scale as Zoom;
pub use nieuw_os_graphics::text::labels::open_languages;

pub const TILE_WIDTH: u32 = 32;
pub const TILE_HEIGHT: u32 = 8;
pub const TILE_PIXELS: usize = (TILE_WIDTH * TILE_HEIGHT) as usize;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scale {
    Percent100,
    Percent200,
}
impl Scale {
    pub const fn factor(self) -> u32 {
        match self {
            Self::Percent100 => 1,
            Self::Percent200 => 2,
        }
    }
}

impl From<Scale> for Zoom {
    fn from(scale: Scale) -> Self {
        scale.factor().into()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GeometryError {
    Invalid,
    TooSmall,
}

/// Public display geometry, never a physical address or hardware stride.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Viewport {
    text_percent: u16,
    width: u32,
    height: u32,
    scale: Zoom,
    epoch: u64,
}
impl Viewport {
    pub fn new(
        width: u32,
        height: u32,
        scale: impl Into<Zoom>,
        epoch: u64,
    ) -> Result<Self, GeometryError> {
        let scale = scale.into();
        if epoch == 0 || width > ui_core::MAX_WIDTH || height > ui_core::MAX_HEIGHT {
            return Err(GeometryError::Invalid);
        }
        if width / scale < 320 || height / scale < 240 {
            return Err(GeometryError::TooSmall);
        }
        Ok(Self {
            text_percent: 100,
            width,
            height,
            scale,
            epoch,
        })
    }
    pub const fn width(self) -> u32 {
        self.width
    }
    pub const fn height(self) -> u32 {
        self.height
    }
    pub const fn scale(self) -> Zoom {
        self.scale
    }
    /// The pages with one task, such as Rename and Versions, and the questions grow as
    /// a whole: their layout already fits the smallest window, so larger text only
    /// makes it narrower.
    pub(crate) fn for_screen(mut self, screen: controller::Screen) -> Self {
        if !matches!(
            screen,
            controller::Screen::Material | controller::Screen::Editor
        ) {
            let size = (self.width, self.height);
            // Two texts and three choices need more room than one field.
            let least = match screen {
                controller::Screen::History | controller::Screen::Conflict => (480, 336),
                _ => (320, 240),
            };
            if let Some(scale) = Zoom::fitting(self.scale.display(), self.text_percent, size, least)
            {
                // What the window has no room for stays with the text itself.
                self.text_percent = (self.text_percent * 100).div_ceil(scale.percent());
                self.scale = scale;
            }
        }
        self
    }
    pub const fn epoch(self) -> u64 {
        self.epoch
    }
    pub fn logical_width(self) -> u32 {
        self.width / self.scale
    }
    pub fn logical_height(self) -> u32 {
        self.height / self.scale
    }
    pub const fn bounds(self) -> Rect {
        Rect {
            x: 0,
            y: 0,
            width: self.width,
            height: self.height,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}
impl Rect {
    pub fn contains(self, x: u32, y: u32) -> bool {
        u64::from(x) >= u64::from(self.x)
            && u64::from(y) >= u64::from(self.y)
            && u64::from(x) < u64::from(self.x) + u64::from(self.width)
            && u64::from(y) < u64::from(self.y) + u64::from(self.height)
    }
    pub fn intersects(self, other: Self) -> bool {
        self.width != 0
            && self.height != 0
            && other.width != 0
            && other.height != 0
            && u64::from(self.x) < u64::from(other.x) + u64::from(other.width)
            && u64::from(other.x) < u64::from(self.x) + u64::from(self.width)
            && u64::from(self.y) < u64::from(other.y) + u64::from(other.height)
            && u64::from(other.y) < u64::from(self.y) + u64::from(self.height)
    }
    pub fn physical(self, scale: impl Into<Zoom>) -> Self {
        let scale = scale.into();
        Self {
            x: self.x * scale,
            y: self.y * scale,
            width: scale.span(self.x, self.width),
            height: scale.span(self.y, self.height),
        }
    }
}
