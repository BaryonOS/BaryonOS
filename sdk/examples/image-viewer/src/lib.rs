//! App-local image state and scalar tiles; no object, input or display authority.
//! The future native adapter authenticates service replies and owns all handles.
#![no_std]
#![forbid(unsafe_code)]

mod controls;

use nieuw_os_graphics::text::labels::UI;
use nieuw_os_graphics::theme::{OrbitalTheme as Theme, Palette, ORBITAAL_CONTRAST};
use nieuw_os_graphics::{Canvas, Font, Rect, Size, Weight};
use nieuw_os_image_codec::{decode, Cancellation, Image, Limits, Orientation, Pixels};
use nieuw_os_input_core::Event;
use nieuw_os_surface_protocol::{Geometry, Rectangle};
use ui_core::{KeyAction, PhysicalKey};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Selection {
    pub object: u64,
    pub revision: u64,
    pub byte_budget: usize,
    pub pixel_budget: usize,
}

/// Correlation only, never a capability or proof of the selected object's origin.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Load {
    generation: u64,
    selection: Selection,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Denied,
    Revoked,
    Stale,
    Io,
    TooLarge,
    Corrupt,
    Unsupported,
    OutOfMemory,
    Cancelled,
    Decoder(nieuw_os_image_codec::Error),
}

impl Failure {
    pub fn label(self) -> &'static str {
        match self {
            Self::Denied => UI.photos_denied(),
            Self::Revoked => UI.photos_revoked(),
            Self::Stale => UI.photos_changed(),
            Self::Io => UI.photos_read_failed(),
            Self::TooLarge => UI.photos_too_large(),
            Self::Corrupt => UI.photos_damaged(),
            Self::Unsupported => UI.photos_unsupported(),
            Self::OutOfMemory => UI.photos_memory(),
            Self::Cancelled => UI.photos_cancelled(),
            Self::Decoder(_) => UI.photos_failed(),
        }
    }
}

impl From<nieuw_os_image_codec::Error> for Failure {
    fn from(error: nieuw_os_image_codec::Error) -> Self {
        use nieuw_os_image_codec::Error as E;
        match error {
            E::InputLimit | E::Dimensions | E::WorkLimit | E::MetadataLimit => Self::TooLarge,
            E::InvalidData | E::OutputSize => Self::Corrupt,
            E::UnknownFormat
            | E::UnsupportedAnimation
            | E::UnsupportedColor
            | E::UnsupportedPrecision => Self::Unsupported,
            E::Cancelled => Self::Cancelled,
            E::OutOfMemory => Self::OutOfMemory,
            _ => Self::Decoder(error),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Empty,
    Loading,
    Ready,
    Failed(Failure),
    Closed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Configuration,
    Closed,
    Detached,
    ObsoleteLoad,
    Exhausted,
    NoImage,
    Tile,
    Capacity,
    ObsoleteFrame,
    Load(Failure),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Zoom {
    Fit,
    Percent(u16),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    Fit,
    Actual,
    ZoomIn,
    ZoomOut,
    Pan { x: i32, y: i32 },
    TurnRight,
    TurnLeft,
    MirrorLeftRight,
    MirrorTopBottom,
    Cancel,
    Close,
}

/// Returned only after a tile has actually been rendered. The adapter may
/// acknowledge it ONLY after the real SUR1 blit/COMMIT has succeeded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tile {
    generation: u64,
    epoch: u64,
    index: u64,
    rectangle: Rectangle,
}

impl Tile {
    pub const fn frame(self) -> u64 {
        self.generation
    }
    pub const fn index(self) -> u64 {
        self.index
    }
    pub const fn rectangle(self) -> Rectangle {
        self.rectangle
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Semantics {
    pub state: State,
    pub status: &'static str,
    /// Dimensions as shown, after EXIF orientation and turns, not raw decoder dimensions.
    pub image_size: Option<(usize, usize)>,
    pub zoom: Zoom,
    pub focused: bool,
    pub presented: bool,
    /// Raw decoder metadata-transform flag; ICC is still unapplied.
    pub metadata_transforms_applied: bool,
}

fn turned_right(orientation: Orientation) -> Orientation {
    use Orientation as O;
    match orientation {
        O::Normal => O::Rotate90,
        O::Rotate90 => O::Rotate180,
        O::Rotate180 => O::Rotate270,
        O::Rotate270 => O::Normal,
        O::MirrorHorizontal => O::Transverse,
        O::Transverse => O::MirrorVertical,
        O::MirrorVertical => O::Transpose,
        O::Transpose => O::MirrorHorizontal,
    }
}

fn mirrored_left_right(orientation: Orientation) -> Orientation {
    use Orientation as O;
    match orientation {
        O::Normal => O::MirrorHorizontal,
        O::MirrorHorizontal => O::Normal,
        O::Rotate90 => O::Transpose,
        O::Transpose => O::Rotate90,
        O::Rotate180 => O::MirrorVertical,
        O::MirrorVertical => O::Rotate180,
        O::Rotate270 => O::Transverse,
        O::Transverse => O::Rotate270,
    }
}

pub struct Viewer<'a> {
    geometry: Geometry,
    scale: u32,
    text_percent: u16,
    state: State,
    selection: Option<Selection>,
    image: Option<Image<'a>>,
    /// The EXIF orientation of `image` followed by every turn and mirror on screen.
    orientation: Orientation,
    generation: u64,
    zoom: Zoom,
    pan_x: u32,
    pan_y: u32,
    drag: Option<(u32, u32)>,
    focused: bool,
    next_ack: u64,
    presented: bool,
    attached: bool,
    theme: Option<Theme>,
    /// The button that Enter and Space press, after Tab.
    control: Option<usize>,
    /// A mark hidden by the compositor. Never an Enter or Space target.
    suspended_control: Option<usize>,
}

impl<'a> Viewer<'a> {
    pub fn new(geometry: Geometry, scale: u32) -> Result<Self, Error> {
        geometry.validate().map_err(|_| Error::Configuration)?;
        if !matches!(scale, 1 | 2) {
            return Err(Error::Configuration);
        }

        Ok(Self {
            geometry,
            scale,
            text_percent: 100,
            state: State::Empty,
            selection: None,
            image: None,
            orientation: Orientation::Normal,
            generation: 1,
            zoom: Zoom::Fit,
            pan_x: 0,
            pan_y: 0,
            drag: None,
            focused: false,
            next_ack: 0,
            presented: false,
            attached: true,
            theme: None,
            control: None,
            suspended_control: None,
        })
    }

    pub const fn state(&self) -> State {
        self.state
    }
    pub const fn generation(&self) -> u64 {
        self.generation
    }
    pub const fn selection(&self) -> Option<Selection> {
        self.selection
    }
    pub const fn pan(&self) -> (u32, u32) {
        (self.pan_x, self.pan_y)
    }
    pub fn image(&self) -> Option<&Image<'a>> {
        self.image.as_ref()
    }

    /// Withdraw old frame acknowledgements and pointer/focus state while the
    /// native owner retires its channels. Image bytes, selection, orientation, zoom
    /// and pan stay owned by this viewer; this method grants no replacement channels.
    pub fn detach_presentation(&mut self) -> Result<(), Error> {
        self.live()?;
        if self.attached {
            self.changed()?;
            self.attached = false;
            self.theme = None;
        }
        self.drag = None;
        self.focused = false;
        self.clear_controls();
        Ok(())
    }

    /// Reattach only after detach, using authenticated INFO from a new SUR1
    /// epoch. A closed viewer is terminal and can never regain its image.
    pub fn rebind_presentation(&mut self, geometry: Geometry) -> Result<(), Error> {
        self.live()?;
        if self.attached || geometry.epoch == self.geometry.epoch {
            return Err(Error::Configuration);
        }
        geometry.validate().map_err(|_| Error::Configuration)?;
        self.changed()?;
        self.geometry = geometry;
        if self.image.is_some() {
            let (max_x, max_y) = self.pan_limits()?;
            self.pan_x = self.pan_x.min(max_x);
            self.pan_y = self.pan_y.min(max_y);
        }
        self.drag = None;
        self.focused = false;
        self.attached = true;
        Ok(())
    }

    fn changed(&mut self) -> Result<(), Error> {
        self.presented = false;
        self.next_ack = 0;
        self.generation = match self.generation.checked_add(1) {
            Some(next) => next,
            None => {
                self.image = None;
                self.selection = None;
                self.drag = None;
                self.state = State::Closed;
                return Err(Error::Exhausted);
            }
        };
        Ok(())
    }

    fn live(&self) -> Result<(), Error> {
        if self.state == State::Closed {
            Err(Error::Closed)
        } else {
            Ok(())
        }
    }

    pub fn begin(&mut self, selection: Selection) -> Result<Load, Error> {
        self.live()?;
        if selection.revision == 0 || selection.byte_budget == 0 || selection.pixel_budget == 0 {
            return Err(Error::Configuration);
        }
        self.changed()?;
        self.clear_controls();
        self.image = None;
        self.selection = Some(selection);
        self.state = State::Loading;
        self.zoom = Zoom::Fit;
        self.pan_x = 0;
        self.pan_y = 0;
        self.drag = None;
        Ok(Load {
            generation: self.generation,
            selection,
        })
    }

    fn current(&self, load: Load) -> Result<(), Error> {
        self.live()?;
        if self.state != State::Loading
            || load.generation != self.generation
            || self.selection != Some(load.selection)
        {
            Err(Error::ObsoleteLoad)
        } else {
            Ok(())
        }
    }

    pub fn fail(&mut self, load: Load, failure: Failure) -> Result<(), Error> {
        self.current(load)?;
        self.changed()?;
        self.image = None;
        self.drag = None;
        self.state = State::Failed(failure);
        Ok(())
    }

    /// Synchronous decode, not a responsive UI event loop. A native adapter
    /// still needs bounded private process memory and real job cancellation.
    pub fn decode(
        &mut self,
        load: Load,
        observed: Selection,
        bytes: &'a [u8],
        limits: Limits,
        cancellation: &Cancellation,
    ) -> Result<(), Error> {
        self.current(load)?;
        if observed != load.selection {
            return self.reject(load, Failure::Stale);
        }
        if bytes.len() > load.selection.byte_budget {
            return self.reject(load, Failure::TooLarge);
        }
        let limits = Limits {
            pixels: limits.pixels.min(load.selection.pixel_budget),
            ..limits
        };
        match decode(bytes, limits, cancellation) {
            Ok(image) => self.decoded(load, observed, image),
            Err(error) => self.reject(load, error.into()),
        }
    }

    fn reject(&mut self, load: Load, failure: Failure) -> Result<(), Error> {
        self.fail(load, failure)?;
        Err(Error::Load(failure))
    }

    /// Accept an already decoded result from the caller's isolated decoder.
    /// `observed` is correlation data, NOT authenticated storage provenance.
    pub fn decoded(
        &mut self,
        load: Load,
        observed: Selection,
        image: Image<'a>,
    ) -> Result<(), Error> {
        self.current(load)?;
        if observed != load.selection {
            return self.reject(load, Failure::Stale);
        }
        if image.source.len() > load.selection.byte_budget {
            return self.reject(load, Failure::TooLarge);
        }
        let samples = image
            .width
            .checked_mul(image.height)
            .and_then(|n| n.checked_mul(4));
        let actual = match &image.pixels {
            Pixels::Rgba8(pixels) => pixels.len(),
            Pixels::Rgba16(pixels) => pixels.len(),
        };
        if image.width == 0
            || image.height == 0
            || image.width > 16384
            || image.height > 16384
            || samples != Some(actual)
            || (image.display_width, image.display_height)
                != image
                    .orientation
                    .unwrap_or(Orientation::Normal)
                    .display_dimensions(image.width, image.height)
        {
            return self.reject(load, Failure::Corrupt);
        }
        if image.width * image.height > load.selection.pixel_budget {
            return self.reject(load, Failure::TooLarge);
        }
        self.changed()?;
        self.orientation = image.orientation.unwrap_or(Orientation::Normal);
        self.image = Some(image);
        self.state = State::Ready;
        Ok(())
    }

    /// Drop future access to held pixels. This does not revoke kernel grants
    /// or retract copies already displayed; the owner must retire its surface.
    pub fn revoke(&mut self) -> Result<(), Error> {
        self.live()?;
        self.changed()?;
        self.clear_controls();
        self.image = None;
        self.selection = None;
        self.drag = None;
        self.state = State::Failed(Failure::Revoked);
        Ok(())
    }

    pub fn close(&mut self) -> Result<(), Error> {
        if self.state == State::Closed {
            return Ok(());
        }
        self.changed()?;
        self.clear_controls();
        self.image = None;
        self.selection = None;
        self.drag = None;
        self.focused = false;
        self.state = State::Closed;
        Ok(())
    }

    pub fn semantics(&self) -> Semantics {
        Semantics {
            state: self.state,
            status: match self.state {
                State::Empty => UI.photos_empty(),
                State::Loading => UI.photos_opening(),
                State::Ready => UI.photos_opened(),
                State::Failed(failure) => failure.label(),
                State::Closed => UI.photos_closed(),
            },
            image_size: self.image_size(),
            zoom: self.zoom,
            focused: self.focused,
            presented: self.presented,
            metadata_transforms_applied: self
                .image
                .as_ref()
                .is_some_and(|image| image.metadata_transforms_applied),
        }
    }

    fn image_size(&self) -> Option<(usize, usize)> {
        let image = self.image.as_ref()?;
        Some(
            self.orientation
                .display_dimensions(image.width, image.height),
        )
    }

    fn dimensions(&self) -> Result<(u32, u32), Error> {
        let (w, h) = self.image_size().ok_or(Error::NoImage)?;
        let (w, h) = (w as u64, h as u64);
        let (vw, vh) = self.viewport();
        let (vw, vh) = (u64::from(vw), u64::from(vh));
        let (width, height) = match self.zoom {
            Zoom::Fit if vw * h <= vh * w => (vw, (h * vw / w).max(1)),
            Zoom::Fit => ((w * vh / h).max(1), vh),
            Zoom::Percent(percent) => (
                (w * u64::from(percent) * u64::from(self.scale) / 100).max(1),
                (h * u64::from(percent) * u64::from(self.scale) / 100).max(1),
            ),
        };
        Ok((
            u32::try_from(width).map_err(|_| Error::Configuration)?,
            u32::try_from(height).map_err(|_| Error::Configuration)?,
        ))
    }

    fn pan_limits(&self) -> Result<(u32, u32), Error> {
        let (w, h) = self.dimensions()?;
        let (vw, vh) = self.viewport();
        Ok((w.saturating_sub(vw), h.saturating_sub(vh)))
    }

    /// The next step in this direction, or none at the end of the steps.
    fn next_zoom(&self, larger: bool) -> Result<Option<u16>, Error> {
        let (numerator, denominator) = match self.zoom {
            Zoom::Percent(percent) => (u64::from(percent), 1),
            Zoom::Fit => {
                let (w, h) = self.image_size().ok_or(Error::NoImage)?;
                let (w, h) = (w as u64, h as u64);
                let (vw, vh) = self.viewport();
                let (vw, vh) = (u64::from(vw), u64::from(vh));
                if vw * h <= vh * w {
                    (vw * 100, w * u64::from(self.scale))
                } else {
                    (vh * 100, h * u64::from(self.scale))
                }
            }
        };
        let mut steps = [25u16, 50, 100, 200, 400, 800].into_iter();
        Ok(if larger {
            steps.find(|p| u64::from(*p) * denominator > numerator)
        } else {
            steps.rfind(|p| u64::from(*p) * denominator < numerator)
        })
    }

    pub fn command(&mut self, command: Command) -> Result<(), Error> {
        self.live()?;
        if command == Command::Close {
            return self.close();
        }
        if command == Command::Cancel {
            self.changed()?;
            self.clear_controls();
            self.image = None;
            self.selection = None;
            self.drag = None;
            self.state = State::Failed(Failure::Cancelled);
            return Ok(());
        }
        if self.state != State::Ready {
            return Err(Error::NoImage);
        }
        if let Command::Pan { x, y } = command {
            let (max_x, max_y) = self.pan_limits()?;
            let next_x = (i64::from(self.pan_x) + i64::from(x)).clamp(0, i64::from(max_x)) as u32;
            let next_y = (i64::from(self.pan_y) + i64::from(y)).clamp(0, i64::from(max_y)) as u32;
            if (next_x, next_y) != (self.pan_x, self.pan_y) {
                self.changed()?;
                self.pan_x = next_x;
                self.pan_y = next_y;
            }
            return Ok(());
        }
        let zoom = match command {
            Command::Fit => Zoom::Fit,
            Command::Actual => Zoom::Percent(100),
            Command::ZoomIn | Command::ZoomOut => {
                match self.next_zoom(command == Command::ZoomIn)? {
                    Some(percent) => Zoom::Percent(percent),
                    None => return Ok(()),
                }
            }
            _ => return self.turn(command),
        };
        if self.zoom != zoom {
            self.changed()?;
            self.zoom = zoom;
            let (x, y) = self.pan_limits()?;
            self.pan_x = x / 2;
            self.pan_y = y / 2;
            self.drag = None;
        }
        Ok(())
    }

    /// Only a confirmed appearance changes the controls, never the zoom of the image.
    pub fn set_text_percent(&mut self, percent: u16) -> Result<(), Error> {
        self.live()?;
        if !nieuw_os_input_core::wire::TEXT_STEPS.contains(&percent) {
            return Err(Error::Configuration);
        }
        if self.text_percent != percent {
            self.text_percent = percent;
            self.language_changed()?;
        }
        Ok(())
    }

    fn text_steps(&self) -> impl Iterator<Item = u16> {
        let percent = self.text_percent;
        nieuw_os_input_core::wire::TEXT_STEPS
            .into_iter()
            .rev()
            .filter(move |step| *step <= percent)
    }

    /// The words changed: draw all of it again and keep everything else.
    pub fn language_changed(&mut self) -> Result<(), Error> {
        // As for the contrast: a pending load carries the generation.
        if self.drawable() {
            self.changed()?;
        }
        if self.state == State::Ready {
            // Longer words can take another row from the picture.
            let (x, y) = self.pan_limits()?;
            self.pan_x = self.pan_x.min(x);
            self.pan_y = self.pan_y.min(y);
        }
        Ok(())
    }

    fn turn(&mut self, command: Command) -> Result<(), Error> {
        let (max_x, max_y) = self.pan_limits()?;
        let (x, y) = (self.pan_x, self.pan_y);
        let right = turned_right(self.orientation);
        let mirrored = mirrored_left_right(self.orientation);
        // Per new axis: the pan and limit of the old axis that it shows, and whether
        // it now runs the other way.
        let (orientation, x, y) = match command {
            Command::TurnRight => (right, (y, max_y, true), (x, max_x, false)),
            Command::TurnLeft => (
                turned_right(turned_right(right)),
                (y, max_y, false),
                (x, max_x, true),
            ),
            Command::MirrorLeftRight => (mirrored, (x, max_x, true), (y, max_y, false)),
            Command::MirrorTopBottom => (
                turned_right(turned_right(mirrored)),
                (x, max_x, false),
                (y, max_y, true),
            ),
            _ => return Err(Error::Configuration),
        };
        self.changed()?;
        self.orientation = orientation;
        let (max_x, max_y) = self.pan_limits()?;
        // Half the change of the limit keeps the middle of the view in the middle. The
        // two roundings make a turn and its opposite cancel out to the pixel.
        let centred = |(pan, old, reversed): (u32, u32, bool), new: u32| {
            let (pan, old, new) = (i64::from(pan), i64::from(old), i64::from(new));
            let moved = if reversed {
                old - pan + (new - old).div_euclid(2)
            } else {
                pan + (new - old) / 2
            };
            moved.clamp(0, new) as u32
        };
        self.pan_x = centred(x, max_x);
        self.pan_y = centred(y, max_y);
        self.drag = None;
        Ok(())
    }

    /// Only call with a real, validated INP1 offer. The adapter owns epoch,
    /// sequence, ACK and superseded-offer handling; this function grants none.
    pub fn input(&mut self, event: Event) -> Result<(), Error> {
        self.input_with_theme(event, false)
    }

    /// The base colour comes from the same acknowledged offer as the appearance.
    pub fn input_with_theme(&mut self, event: Event, light: bool) -> Result<(), Error> {
        self.live()?;
        if !self.attached {
            return Err(Error::Detached);
        }
        match event {
            Event::PointerLeave => self.drag = None,
            Event::Documents { .. } => {}
            Event::Appearance { high_contrast } => {
                let theme = Theme::from_appearance(high_contrast, light);
                if self.theme != Some(theme) {
                    // A pending load also carries the generation and must remain valid.
                    if self.drawable() {
                        self.changed()?;
                    }
                    self.theme = Some(theme);
                }
            }
            Event::Cancel(_) => {
                self.drag = None;
                self.focused = false;
                self.visual_focus(false)?;
            }
            Event::Key(key) => {
                self.focused = true;
                if matches!(key.action, KeyAction::Release)
                    || key.modifiers.alt()
                    || key.modifiers.super_key()
                    || key.modifiers.control()
                {
                    return Ok(());
                }
                let step = (32 * self.scale) as i32;
                let command = match key.key {
                    // A held Tab must not skip the chosen button. Shift belongs
                    // to reverse traversal, not to button activation.
                    PhysicalKey::Tab if key.action == KeyAction::Press => {
                        return self.focus_control(self.next_control(key.modifiers.shift()));
                    }
                    PhysicalKey::Enter | PhysicalKey::KeypadEnter | PhysicalKey::Space
                        if key.action == KeyAction::Press && !key.modifiers.shift() =>
                    {
                        self.control
                            .filter(|at| self.available(*at))
                            .map(|at| controls::COMMANDS[at])
                    }
                    PhysicalKey::Escape => Some(Command::Close),
                    PhysicalKey::Equal | PhysicalKey::KeypadAdd => Some(Command::ZoomIn),
                    PhysicalKey::Minus | PhysicalKey::KeypadSubtract => Some(Command::ZoomOut),
                    PhysicalKey::Digit0 | PhysicalKey::Home => Some(Command::Fit),
                    PhysicalKey::Digit1 => Some(Command::Actual),
                    PhysicalKey::Left => Some(Command::Pan { x: -step, y: 0 }),
                    PhysicalKey::Right => Some(Command::Pan { x: step, y: 0 }),
                    PhysicalKey::Up => Some(Command::Pan { x: 0, y: -step }),
                    PhysicalKey::Down => Some(Command::Pan { x: 0, y: step }),
                    // A held key turns or mirrors once, or the result would be chance.
                    PhysicalKey::R | PhysicalKey::H | PhysicalKey::V
                        if matches!(key.action, KeyAction::Repeat) =>
                    {
                        None
                    }
                    PhysicalKey::R if key.modifiers.shift() => Some(Command::TurnLeft),
                    PhysicalKey::R => Some(Command::TurnRight),
                    PhysicalKey::H => Some(Command::MirrorLeftRight),
                    PhysicalKey::V => Some(Command::MirrorTopBottom),
                    _ => None,
                };
                if let Some(command) = command {
                    if self.state == State::Ready || command == Command::Close {
                        self.command(command)?;
                    }
                }
            }
            Event::Mouse { input, x, y } => {
                let r = self.geometry.assigned;
                if input.x_overflow
                    || input.y_overflow
                    || x < r.x
                    || y < r.y
                    || x - r.x >= u32::from(r.width)
                    || y - r.y >= u32::from(r.height)
                {
                    self.drag = None;
                    return Ok(());
                }
                self.focused = true;
                if self.state != State::Ready || !input.buttons.left() {
                    self.drag = None;
                } else if input.changed.left() {
                    let (x_in, y_in) = (x - r.x, y - r.y);
                    if y_in < self.viewport().1 {
                        self.drag = Some((x, y));
                    } else {
                        self.drag = None;
                        if let Some(command) = self.control_at(x_in, y_in) {
                            self.command(command)?;
                        }
                    }
                } else if let Some((old_x, old_y)) = self.drag {
                    self.command(Command::Pan {
                        x: old_x as i32 - x as i32,
                        y: old_y as i32 - y as i32,
                    })?;
                    self.drag = Some((x, y));
                }
            }
        }
        Ok(())
    }

    /// The window session can present before its first confirmed INP1
    /// appearance. Keep the contrast matte until normal mode is confirmed.
    pub fn window_matte(&self) -> u32 {
        self.palette().background
    }

    fn palette(&self) -> Palette {
        self.theme.unwrap_or(Theme::Contrast).palette()
    }

    /// Render oriented source samples into one caller-owned BGRX tile. No
    /// whole-image conversion allocation; original 16-bit samples are retained.
    /// The caller supplies the matte for transparent samples. An empty window
    /// uses the theme for both the status text and its background.
    pub fn render_tile(&self, index: u64, background: u32, out: &mut [u32]) -> Result<Tile, Error> {
        if !self.drawable() {
            return Err(Error::NoImage);
        }
        if !self.attached {
            return Err(Error::Detached);
        }
        if background & 0xff00_0000 != 0 {
            return Err(Error::Configuration);
        }
        let background = if self.theme == Some(Theme::Contrast) {
            ORBITAAL_CONTRAST.background
        } else {
            background
        };
        let rectangle = self.geometry.rectangle(index).map_err(|_| Error::Tile)?;
        let count = rectangle.bytes() / 4;
        if out.len() < count {
            return Err(Error::Capacity);
        }
        if self.state == State::Empty {
            self.render_empty(rectangle, &mut out[..count])?;
            return Ok(Tile {
                generation: self.generation,
                epoch: self.geometry.epoch,
                index,
                rectangle,
            });
        }
        let image = self.image.as_ref().ok_or(Error::NoImage)?;
        let (image_w, image_h) = self.image_size().ok_or(Error::NoImage)?;
        let (w, h) = self.dimensions()?;
        let (vw, vh) = self.viewport();
        let left = i64::from(vw.saturating_sub(w) / 2) - i64::from(self.pan_x);
        let top = i64::from(vh.saturating_sub(h) / 2) - i64::from(self.pan_y);
        for row in 0..u32::from(rectangle.height) {
            for col in 0..u32::from(rectangle.width) {
                let x = i64::from(rectangle.x + col) - left;
                let y = i64::from(rectangle.y + row) - top;
                let pixel = if x < 0 || y < 0 || x >= i64::from(w) || y >= i64::from(h) {
                    background
                } else {
                    let display_x = x as usize * image_w / w as usize;
                    let display_y = y as usize * image_h / h as usize;
                    let (sx, sy) = self
                        .orientation
                        .source_position(display_x, display_y, image.width, image.height)
                        .ok_or(Error::Load(Failure::Corrupt))?;
                    let at = (sy * image.width + sx) * 4;
                    let sample = |channel: usize| -> u32 {
                        match &image.pixels {
                            Pixels::Rgba8(p) => u32::from(p[at + channel]),
                            Pixels::Rgba16(p) => (u32::from(p[at + channel]) + 128) / 257,
                        }
                    };
                    let alpha = sample(3);
                    let blend = |channel: usize, shift: u32| {
                        (sample(channel) * alpha
                            + ((background >> shift) & 255) * (255 - alpha)
                            + 127)
                            / 255
                    };
                    (blend(0, 16) << 16) | (blend(1, 8) << 8) | blend(2, 0)
                };
                out[(row * u32::from(rectangle.width) + col) as usize] = pixel;
            }
        }
        self.render_controls(rectangle, &mut out[..count])?;
        Ok(Tile {
            generation: self.generation,
            epoch: self.geometry.epoch,
            index,
            rectangle,
        })
    }

    /// States with a picture of their own on the surface.
    pub fn drawable(&self) -> bool {
        matches!(self.state, State::Empty | State::Ready)
    }

    fn render_empty(&self, tile: Rectangle, out: &mut [u32]) -> Result<(), Error> {
        let bounds = Rect::new(
            tile.x as i32,
            tile.y as i32,
            u32::from(tile.width),
            u32::from(tile.height),
        );
        let mut canvas = Canvas::new(bounds, out).map_err(|_| Error::Tile)?;
        let palette = self.palette();
        canvas.clear(palette.background);
        let font = Font::new(Size::Body, Weight::Regular, self.scale == 2);
        let text = self.semantics().status;
        let font = self
            .text_steps()
            .map(|step| font.percent(step))
            .find(|f| {
                f.measure(text) <= u32::from(self.geometry.assigned.width)
                    && f.height() <= u32::from(self.geometry.assigned.height)
            })
            .unwrap_or(font);
        let left = u32::from(self.geometry.assigned.width).saturating_sub(font.measure(text)) / 2;
        let top = u32::from(self.geometry.assigned.height).saturating_sub(font.height()) / 2;
        canvas.text(left as i32, top as i32, text, font, palette.text);
        Ok(())
    }

    pub fn acknowledge(&mut self, tile: Tile) -> Result<(), Error> {
        if !self.drawable()
            || !self.attached
            || tile.generation != self.generation
            || tile.epoch != self.geometry.epoch
            || tile.index != self.next_ack
            || self.geometry.rectangle(tile.index).ok() != Some(tile.rectangle)
        {
            return Err(Error::ObsoleteFrame);
        }
        self.next_ack += 1;
        self.presented = self.next_ack == self.geometry.tiles();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhausted_generation_fails_closed_without_wrapping() {
        let geometry = Geometry {
            width: 32,
            height: 24,
            assigned: Rectangle {
                x: 0,
                y: 0,
                width: 32,
                height: 24,
            },
            epoch: 1,
        };
        let mut viewer = Viewer::new(geometry, 1).unwrap();
        viewer.generation = u64::MAX;
        assert_eq!(
            viewer.begin(Selection {
                object: 0,
                revision: 1,
                byte_budget: 1,
                pixel_budget: 1,
            }),
            Err(Error::Exhausted)
        );
        assert_eq!(viewer.generation(), u64::MAX);
        assert_eq!(viewer.state(), State::Closed);
        assert!(viewer.image().is_none());
        assert!(!viewer.semantics().presented);
    }
}
