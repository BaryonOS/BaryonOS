use crate::prelude::*;
use crate::{GlobalState, Renderer, convert_blend_mode, derive_settings};
use hayro_interpret::{BlendMode, CacheKey, MaskType, SoftMask};
use kurbo::Rect;
use vello_cpu::color::palette::css::BLACK;
use vello_cpu::color::{AlphaColor, Srgb};
use vello_cpu::{Mask, Pixmap, RenderSettings};

impl Renderer<'_> {
    // Fork (limits): the rendered mask, or `None` if it was refused (cached either way).
    fn soft_mask(&mut self, m: &SoftMask<'_>) -> Option<Mask> {
        let settings = *self.ctx.render_settings();
        let global = self.global;
        let width = self.ctx.width();
        let height = self.ctx.height();
        self.soft_mask_cache
            .entry(m.cache_key())
            .or_insert_with(|| draw_soft_mask(m, settings, width, height, global))
            .clone()
    }

    /// Fork (limits): whether content drawn under `mask` must be skipped because the mask
    /// was refused. Fail closed: a soft mask may hide or redact content, so content is
    /// never drawn without its mask.
    pub(super) fn soft_mask_refused(&mut self, mask: Option<&SoftMask<'_>>) -> bool {
        mask.is_some_and(|m| self.soft_mask(m).is_none())
    }

    pub(super) fn apply_soft_mask(&mut self, mask: Option<&SoftMask<'_>>) {
        let mask = mask.and_then(|m| self.soft_mask(m));

        if let Some(mask) = mask {
            self.ctx.set_mask(mask);
        } else {
            self.ctx.reset_mask();
        }
    }

    pub(super) fn push_transparency_group(
        &mut self,
        opacity: f32,
        mask: Option<SoftMask<'_>>,
        blend_mode: BlendMode,
    ) {
        let rendered = mask.as_ref().and_then(|m| self.soft_mask(m));
        // Fork (limits): a group whose mask was refused is pushed fully transparent, so
        // nothing in it shows (fail closed) and the push/pop pairing is kept.
        let opacity = if mask.is_some() && rendered.is_none() {
            0.0
        } else {
            opacity
        };
        self.ctx.push_layer(
            None,
            Some(convert_blend_mode(blend_mode)),
            Some(opacity),
            rendered,
            None,
        );
    }

    pub(super) fn pop_transparency_group(&mut self) {
        self.ctx.pop_layer();
    }
}

fn draw_soft_mask(
    mask: &SoftMask<'_>,
    settings: RenderSettings,
    width: u16,
    height: u16,
    global: &GlobalState,
) -> Option<Mask> {
    // Fork (limits): a mask whose form did not decode is refused like one over the budget.
    if mask.is_refused() {
        global.count(|r| r.undecoded += 1);
        return None;
    }
    if !global.reserve_sub_pixmap(width, height) {
        return None;
    }
    let mut ctx = vello_cpu::RenderContext::new_with(width, height, derive_settings(&settings));
    ctx.set_aliasing_threshold(global.aliasing_threshold);
    let mut renderer = Renderer::new(&mut ctx, global);

    let bg_color = mask.background_color().to_rgba();
    let apply_bg = bg_color.to_rgba8() != BLACK.to_rgba8().to_u8_array();

    if apply_bg {
        renderer
            .ctx
            .set_paint(AlphaColor::<Srgb>::new(bg_color.components()));
        renderer
            .ctx
            .fill_rect(&Rect::new(0.0, 0.0, width as f64, height as f64));
        renderer.ctx.push_layer(None, None, None, None, None);
    }

    // Fork (limits): content inside the mask that was refused (an image over the budget,
    // a form that did not decode) leaves a half-drawn mask, which may expose what the
    // mask hides. Refuse the whole mask instead; the inner refusal stays counted.
    let before = global.refusals.get();
    mask.interpret(&mut renderer);
    if global.refusals.get() != before {
        return None;
    }

    if apply_bg {
        renderer.ctx.pop_layer();
    }

    let mut pix = Pixmap::new(width, height);
    renderer.ctx.flush();
    let mut resources = vello_cpu::Resources::default();
    renderer.ctx.render(&mut pix, &mut resources);

    let mut rendered_mask = match mask.mask_type() {
        MaskType::Luminosity => Mask::new_luminance(&pix),
        MaskType::Alpha => Mask::new_alpha(&pix),
    };

    if let Some(transfer_function) = mask.transfer_function() {
        // TODO: Allow deconstructing a mask in Vello CPU.
        let mut map = Vec::with_capacity(
            usize::from(rendered_mask.width()) * usize::from(rendered_mask.height()),
        );

        for y in 0..rendered_mask.height() {
            for x in 0..rendered_mask.width() {
                map.push(rendered_mask.sample(x, y));
            }
        }

        transfer_function.apply_to(&mut map);
        rendered_mask = Mask::from_parts(map, rendered_mask.width(), rendered_mask.height());
    }

    Some(rendered_mask)
}
