use crate::bit_reader::BitWriter;
use crate::filter::FilterResult;
use crate::object::stream::{ImageColorSpace, ImageData, ImageDecodeParams};
use alloc::borrow::Cow;
use alloc::vec;
use alloc::vec::Vec;
use hayro_jpeg2000::{ColorSpace, DecodeSettings};

impl ImageColorSpace {
    fn num_components(&self) -> u8 {
        match self {
            Self::Gray => 1,
            Self::Rgb => 3,
            Self::Cmyk => 4,
            Self::Unknown(num) => *num,
        }
    }
}

/// Fork (limits): the image size and component count from the SIZ marker of the codestream
/// hayro-jpeg2000 decodes: a bare codestream, or the one `jp2c` box of a JP2 file. `None`
/// (refused) when there is none.
pub(crate) fn codestream_size(data: &[u8]) -> Option<(u32, u32, u16)> {
    let codestream = if data.starts_with(&[0xFF, 0x4F]) {
        data
    } else {
        only_jp2c(data)?
    };
    // SOC, then SIZ: marker, Lsiz, Rsiz, Xsiz, Ysiz, XOsiz, YOsiz, four tile fields, Csiz.
    let siz = codestream.get(2..42)?;
    if siz[..2] != [0xFF, 0x51] {
        return None;
    }
    let word = |at: usize| u32::from_be_bytes([siz[at], siz[at + 1], siz[at + 2], siz[at + 3]]);
    let width = word(6).checked_sub(word(14))?;
    let height = word(10).checked_sub(word(18))?;
    Some((width, height, u16::from_be_bytes([siz[38], siz[39]])))
}

/// Fork (limits): the body of the only `jp2c` box, with the boxes read as hayro-jpeg2000 reads
/// them without `strict`: a box longer than the file runs to its end, and a box whose header
/// cannot be read ends the file. Upstream decodes the last `jp2c` box, so a file with more than
/// one is refused rather than guessing which one is decoded.
fn only_jp2c(mut data: &[u8]) -> Option<&[u8]> {
    let mut found = None;
    while !data.is_empty() {
        let word = |at: usize| {
            let bytes = data.get(at..at + 4)?;
            Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        };
        let (Some(length), Some(kind)) = (word(0), word(4)) else {
            break;
        };
        let (header, body_length) = match length {
            0 => (8, None),
            1 => {
                let (Some(high), Some(low)) = (word(8), word(12)) else {
                    break;
                };
                let Some(body) = (u64::from(high) << 32 | u64::from(low)).checked_sub(16) else {
                    break;
                };
                (16, Some(body))
            }
            _ => {
                let Some(body) = length.checked_sub(8) else {
                    break;
                };
                (8, Some(u64::from(body)))
            }
        };
        let rest = &data[header..];
        let body_length = body_length
            .and_then(|body| usize::try_from(body).ok())
            .filter(|&body| body <= rest.len())
            .unwrap_or(rest.len());
        let (body, next) = rest.split_at(body_length);
        if kind == u32::from_be_bytes(*b"jp2c") && found.replace(body).is_some() {
            return None;
        }
        data = next;
    }
    found
}

pub(crate) fn decode(data: &[u8], params: &ImageDecodeParams) -> Option<FilterResult<'static>> {
    use crate::object::stream::ImageColorSpace;

    let settings = DecodeSettings {
        resolve_palette_indices: false,
        strict: false,
        target_resolution: params.target_dimension,
        cancel: None,
    };

    let image = params
        .num_components
        .filter(|_| !params.is_indexed)
        .and_then(|channels| hayro_jpeg2000::Image::from_codestream(data, channels, &settings).ok())
        .or_else(|| hayro_jpeg2000::Image::new(data, &settings).ok())?;

    let width = image.width();
    let height = image.height();
    let bpc = if params.is_indexed {
        image.original_bit_depth()
    } else {
        8
    };
    let cs = match image.color_space() {
        ColorSpace::Gray => ImageColorSpace::Gray,
        ColorSpace::RGB => ImageColorSpace::Rgb,
        ColorSpace::CMYK => ImageColorSpace::Cmyk,
        ColorSpace::Unknown { num_channels } => ImageColorSpace::Unknown(*num_channels),
        ColorSpace::Icc {
            num_channels: num_components,
            ..
        } => match num_components {
            1 => ImageColorSpace::Gray,
            3 => ImageColorSpace::Rgb,
            4 => ImageColorSpace::Cmyk,
            _ => return None,
        },
    };
    let has_alpha = image.has_alpha();
    // Fork (limits): the decoded size from the codestream header (8 bits per channel, alpha
    // included), before the decoder allocates. The full size is checked even when a
    // smaller target resolution is requested.
    let channels = u32::from(cs.num_components()) + u32::from(has_alpha);
    if !crate::filter::decode_fits(width, height, channels) {
        return None;
    }
    // Fork (limits): the decoder's working memory, which its API does not expose: one `f32`
    // plane per codestream component at the full image size, plus per tile an `f32`
    // coefficient plane, the IDWT output and the IDWT scratch (about a quarter), bounded here
    // by three more full-size planes.
    let (full_width, full_height, components) = codestream_size(data)?;
    if !crate::filter::working_fits(full_width, full_height, u32::from(components) + 3) {
        return None;
    }
    let mut decoder_context = hayro_jpeg2000::DecoderContext::default();
    let bitmap = image.decode(&mut decoder_context).ok()?.data_u8().ok()?;

    let (mut data, mut alpha) = if !has_alpha {
        (bitmap, None)
    } else {
        let total_channels = cs.num_components() + 1;
        let mut color_channels = Vec::with_capacity(
            (bitmap.len() / total_channels as usize) * cs.num_components() as usize,
        );
        let mut alpha_channel = Vec::with_capacity(bitmap.len() / total_channels as usize);

        for sample in bitmap.chunks_exact(total_channels as usize) {
            let (alpha, color) = sample.split_last()?;
            alpha_channel.push(*alpha);
            color_channels.extend_from_slice(color);
        }

        (color_channels, Some(alpha_channel))
    };

    // The decoder always outputs 8 bits.
    if bpc != 8 {
        data = scale(&data, bpc, cs.num_components(), width, height)?;
        alpha = alpha.and_then(|alpha| scale(&alpha, bpc, cs.num_components(), width, height));
    }

    Some(FilterResult {
        data: Cow::Owned(data),
        image_data: Some(ImageData {
            alpha,
            color_space: Some(cs),
            bits_per_component: bpc,
            width,
            height,
        }),
    })
}

fn scale(
    data: &[u8],
    bit_per_component: u8,
    num_components: u8,
    width: u32,
    height: u32,
) -> Option<Vec<u8>> {
    if bit_per_component == 0 || bit_per_component > 32 {
        return None;
    }

    let div_factor = ((1 << 8) - 1) as f32;
    let mul_factor = ((1_u32 << bit_per_component) - 1) as f32;

    let bits_per_row = (width as usize)
        .checked_mul(num_components as usize)?
        .checked_mul(bit_per_component as usize)?;
    let input_len = bits_per_row.div_ceil(8).checked_mul(height as usize)?;
    let mut input = vec![0; input_len];
    let mut writer = BitWriter::new(&mut input, bit_per_component)?;
    let components_per_row = (num_components as usize).checked_mul(width as usize)?;

    for bytes in data.chunks_exact(components_per_row) {
        for byte in bytes {
            let scaled = ((*byte as f32 / div_factor) * mul_factor + 0.5) as u32;
            writer.write(scaled)?;
        }

        writer.align();
    }

    let final_pos = writer.cur_pos();
    input.truncate(final_pos);

    Some(input)
}
