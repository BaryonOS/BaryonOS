use super::form::FormXObject;
use crate::color::{Color, ColorComponents, ColorSpace};
use crate::context::{Context, InterpreterCache};
use crate::device::Device;
use crate::function::{Function, TransferFunction};
use crate::interpret::state::State;
use crate::util::hash128;
use crate::{CacheKey, InterpreterSettings};
use hayro_syntax::object::Name;
use hayro_syntax::object::Stream;
use hayro_syntax::object::dict::keys::*;
use hayro_syntax::object::{Dict, Object};
use hayro_syntax::page::Resources;
use hayro_syntax::xref::XRef;
use kurbo::Affine;
use smallvec::smallvec;
use core::fmt::Debug;
use core::hash::{Hash, Hasher};
use core::ops::Deref;
use alloc::rc::Rc;

/// The type of a soft mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaskType {
    /// A luminosity mask.
    Luminosity,
    /// An alpha mask.
    Alpha,
}

struct Repr<'a> {
    dict_key: u128,
    parent_resources_key: Option<u128>,
    // Fork (limits): `None` when the `/G` form did not decode (over the filter cap, or
    // invalid): a refused mask, under which nothing is drawn.
    group: Option<FormXObject<'a>>,
    mask_type: MaskType,
    parent_resources: Resources<'a>,
    root_transform: Affine,
    bbox: kurbo::Rect,
    interpreter_cache: InterpreterCache<'a>,
    transfer_function: Option<TransferFunction>,
    settings: InterpreterSettings,
    background: Color,
    xref: &'a XRef,
    nesting_depth: u32,
}

impl Hash for Repr<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.dict_key.hash(state);
        self.parent_resources_key.hash(state);
        self.root_transform.cache_key().hash(state);
        self.bbox.cache_key().hash(state);
    }
}

/// A soft mask.
#[derive(Clone, Hash)]
pub struct SoftMask<'a>(Rc<Repr<'a>>);

impl Debug for SoftMask<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "SoftMask({:032x})", self.0.dict_key)
    }
}

impl PartialEq for SoftMask<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cache_key() == other.cache_key()
    }
}

impl Eq for SoftMask<'_> {}

impl CacheKey for SoftMask<'_> {
    fn cache_key(&self) -> u128 {
        hash128(self)
    }
}

impl<'a> SoftMask<'a> {
    pub(crate) fn new(
        dict: &Dict<'a>,
        context: &Context<'a>,
        parent_resources: Resources<'a>,
    ) -> Option<Self> {
        let group_stream = dict.get::<Stream<'_>>(G)?;
        // Fork (limits): keep a mask whose form does not decode as a refused mask rather
        // than dropping it, so the content under it fails closed.
        let transfer_function = dict
            .get::<Object<'_>>(TR)
            .and_then(|o| Function::new(&o))
            .map(TransferFunction::new);
        // Fork (limits): a `/TR` that is present, not `/Identity`, and does not build (over
        // the filter cap or the sample budget, or invalid) refuses the mask instead of
        // applying no transfer function, which could expose what the mask hides.
        let transfer_refused = transfer_function.is_none()
            && dict.get::<Object<'_>>(TR).is_some()
            && dict
                .get::<Name<'_>>(TR)
                .is_none_or(|name| name.deref() != IDENTITY);
        let group = FormXObject::new(&group_stream).filter(|_| !transfer_refused);
        let (mask_type, background) = match dict.get::<Name<'_>>(S)?.deref() {
            LUMINOSITY => {
                let black = Color::new(ColorSpace::device_gray(), smallvec![0.0], 1.0);
                let color = match &group {
                    Some(group) => {
                        let cs = ColorSpace::new(
                            group.dict.get::<Dict<'_>>(GROUP)?.get::<Object<'_>>(CS)?,
                            &context.interpreter_cache.object_cache,
                        )?;
                        dict.get::<ColorComponents>(BC)
                            .map(|c| Color::new(cs, c, 1.0))
                            .unwrap_or(black)
                    }
                    // A refused mask is never drawn, so its background does not matter.
                    None => black,
                };

                (MaskType::Luminosity, color)
            }
            ALPHA => (
                MaskType::Alpha,
                // Background color attribute should only be used with luminosity masks.
                Color::new(ColorSpace::device_gray(), smallvec![0.0], 1.0),
            ),
            _ => return None,
        };
        let nesting_depth = context.nesting_depth().saturating_add(1);
        let parent_resources_key = group
            .as_ref()
            .is_some_and(|group| group.resources.is_none())
            .then(|| parent_resources.cache_key());

        Some(Self(Rc::new(Repr {
            dict_key: dict.cache_key(),
            parent_resources_key,
            group,
            mask_type,
            root_transform: context.ctm(),
            transfer_function,
            bbox: context.bbox(),
            interpreter_cache: context.interpreter_cache.clone(),
            settings: context.settings.clone(),
            xref: context.xref,
            background,
            parent_resources,
            nesting_depth,
        })))
    }

    /// Interpret the contents of the mask into the given device.
    pub fn interpret(&self, device: &mut impl Device<'a>) {
        let state = State::new(self.0.root_transform);
        let mut ctx = Context::new_with(
            self.0.root_transform,
            self.0.bbox,
            &self.0.interpreter_cache,
            self.0.xref,
            self.0.settings.clone(),
            state,
            self.0.nesting_depth,
        );
        if let Some(group) = &self.0.group {
            group.draw(&self.0.parent_resources, &mut ctx, device);
        }
    }

    /// Fork (limits): whether the mask's `/G` form or its `/TR` transfer function did not
    /// decode. Content under a refused
    /// mask must not be drawn (fail closed: a mask may hide or redact content).
    pub fn is_refused(&self) -> bool {
        self.0.group.is_none()
    }

    /// Return the underlying mask type.
    pub fn mask_type(&self) -> MaskType {
        self.0.mask_type
    }

    /// The background color against which the mask should be composited.
    pub fn background_color(&self) -> Color {
        self.0.background.clone()
    }

    /// Return the transfer function that should be used for the mask.
    pub fn transfer_function(&self) -> Option<&TransferFunction> {
        self.0.transfer_function.as_ref()
    }
}
