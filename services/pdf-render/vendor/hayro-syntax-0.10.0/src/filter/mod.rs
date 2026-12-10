mod ascii_85;
pub(crate) mod ascii_hex;
#[cfg(feature = "images")]
mod ccitt;
#[cfg(feature = "images")]
mod dct;
#[cfg(feature = "images")]
mod jbig2;
#[cfg(feature = "images")]
mod jpx;
mod lzw_flate;
mod png;
mod predictor;
mod run_length;

use crate::object::Dict;
use crate::object::Name;
use crate::object::dict::keys::*;
use crate::object::stream::{DecodeFailure, FilterResult, ImageDecodeParams};
use core::ops::Deref;

/// Fork (limits): the most bytes one filter stage, or one decoded image, may produce
/// (64 MiB). A small compressed stream cannot inflate past it; over it the stream or image
/// is refused, not truncated.
pub(crate) const MAX_OUTPUT: usize = 64 * 1024 * 1024;

/// Fork (limits): whether `more` bytes still fit after `have` bytes of filter output.
pub(crate) fn output_fits(have: usize, more: usize) -> bool {
    have.checked_add(more)
        .is_some_and(|total| total <= MAX_OUTPUT)
}

/// Fork (limits): whether a decoded image of `width`×`height`×`channels` bytes fits the
/// decode budget. Called with the dimensions from the codec header, before the decoder
/// allocates; `checked_mul` in `u64`, so an absurd header is refused, never wrapped.
/// Public for hayro-interpret, which checks its sample expansion against the same budget.
pub fn decode_fits(width: u32, height: u32, channels: u32) -> bool {
    let fits = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|pixels| pixels.checked_mul(u64::from(channels)))
        .is_some_and(|bytes| bytes <= MAX_OUTPUT as u64);
    #[cfg(all(test, feature = "std"))]
    if !fits {
        fork_limit_tests::BUDGET_REFUSALS.with(|n| n.set(n.get() + 1));
    }
    fits
}

/// Fork (limits): the working memory a decoder may hold besides its output, 4 × `MAX_OUTPUT`
/// (256 MiB), the same factor as the renderer's cumulative budgets.
pub(crate) const MAX_WORKING: u64 = 4 * MAX_OUTPUT as u64;

/// Fork (limits): whether `planes` planes of `f32` samples at `width`×`height` fit
/// `MAX_WORKING`; `checked_mul` in `u64`, like `decode_fits`.
#[cfg_attr(not(feature = "images"), allow(dead_code))]
pub(crate) fn working_fits(width: u32, height: u32, planes: u32) -> bool {
    let fits = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|pixels| pixels.checked_mul(u64::from(planes)))
        .and_then(|samples| samples.checked_mul(4))
        .is_some_and(|bytes| bytes <= MAX_WORKING);
    #[cfg(all(test, feature = "std"))]
    if !fits {
        fork_limit_tests::BUDGET_REFUSALS.with(|n| n.set(n.get() + 1));
    }
    fits
}

/// A data filter.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Filter {
    /// ASCII hexadecimal encoding.
    AsciiHexDecode,
    /// ASCII base-85 encoding.
    Ascii85Decode,
    /// Lempel-Ziv-Welch (LZW) compression.
    LzwDecode,
    /// DEFLATE compression (zlib/gzip).
    FlateDecode,
    /// Run-length encoding compression.
    RunLengthDecode,
    /// CCITT Group 3 or Group 4 fax compression.
    CcittFaxDecode,
    /// JBIG2 compression for bi-level images.
    Jbig2Decode,
    /// JPEG (DCT) compression.
    DctDecode,
    /// JPEG 2000 compression.
    JpxDecode,
    /// Encryption filter.
    Crypt,
}

impl Filter {
    pub(crate) fn from_name(name: Name<'_>) -> Option<Self> {
        match name.deref() {
            ASCII_HEX_DECODE | ASCII_HEX_DECODE_ABBREVIATION => Some(Self::AsciiHexDecode),
            ASCII85_DECODE | ASCII85_DECODE_ABBREVIATION => Some(Self::Ascii85Decode),
            LZW_DECODE | LZW_DECODE_ABBREVIATION => Some(Self::LzwDecode),
            FLATE_DECODE | FLATE_DECODE_ABBREVIATION => Some(Self::FlateDecode),
            RUN_LENGTH_DECODE | RUN_LENGTH_DECODE_ABBREVIATION => Some(Self::RunLengthDecode),
            CCITTFAX_DECODE | CCITTFAX_DECODE_ABBREVIATION => Some(Self::CcittFaxDecode),
            JBIG2_DECODE => Some(Self::Jbig2Decode),
            DCT_DECODE | DCT_DECODE_ABBREVIATION => Some(Self::DctDecode),
            JPX_DECODE => Some(Self::JpxDecode),
            CRYPT => Some(Self::Crypt),
            _ => None,
        }
    }

    pub(crate) fn apply(
        &self,
        data: &[u8],
        params: &Dict<'_>,
        #[cfg_attr(not(feature = "images"), allow(unused))] image_params: &ImageDecodeParams,
    ) -> Result<FilterResult<'static>, DecodeFailure> {
        // Fork (limits): no stage may return more than `MAX_OUTPUT` bytes. The decoders
        // stop earlier; this is the check for every stage, including the shrinking ones.
        self.apply_unbounded(data, params, image_params)
            .and_then(|result| {
                if result.data.len() <= MAX_OUTPUT {
                    Ok(result)
                } else {
                    Err(DecodeFailure::StreamDecode)
                }
            })
    }

    fn apply_unbounded(
        &self,
        data: &[u8],
        params: &Dict<'_>,
        #[cfg_attr(not(feature = "images"), allow(unused))] image_params: &ImageDecodeParams,
    ) -> Result<FilterResult<'static>, DecodeFailure> {
        match self {
            Self::AsciiHexDecode => ascii_hex::decode(data)
                .map(FilterResult::from_data)
                .ok_or(DecodeFailure::StreamDecode),
            Self::Ascii85Decode => ascii_85::decode(data)
                .map(FilterResult::from_data)
                .ok_or(DecodeFailure::StreamDecode),
            Self::RunLengthDecode => run_length::decode(data)
                .map(FilterResult::from_data)
                .ok_or(DecodeFailure::StreamDecode),
            Self::LzwDecode => lzw_flate::lzw::decode(data, params)
                .map(FilterResult::from_data)
                .ok_or(DecodeFailure::StreamDecode),
            Self::FlateDecode => lzw_flate::flate::decode(data, params)
                .map(FilterResult::from_data)
                .ok_or(DecodeFailure::StreamDecode),
            #[cfg(feature = "images")]
            Self::DctDecode => {
                dct::decode(data, params, image_params).ok_or(DecodeFailure::ImageDecode)
            }
            #[cfg(feature = "images")]
            Self::CcittFaxDecode => {
                ccitt::decode(data, params, image_params).ok_or(DecodeFailure::ImageDecode)
            }
            #[cfg(feature = "images")]
            Self::Jbig2Decode => {
                jbig2::decode(data, params, image_params).ok_or(DecodeFailure::ImageDecode)
            }
            #[cfg(feature = "images")]
            Self::JpxDecode => jpx::decode(data, image_params).ok_or(DecodeFailure::ImageDecode),
            #[cfg(not(feature = "images"))]
            Self::DctDecode | Self::CcittFaxDecode | Self::Jbig2Decode | Self::JpxDecode => {
                Err(DecodeFailure::ImageDecode)
            }
            _ => Err(DecodeFailure::StreamDecode),
        }
    }
}

// Fork (limits): the filter-output cap and the per-codec decode budget, each just within and
// over the limit. A refusal counted by `decode_fits` (per test thread) shows the budget, not
// another decode failure, refused the image.
#[cfg(all(test, feature = "std"))]
mod fork_limit_tests {
    use super::{MAX_OUTPUT, decode_fits, lzw_flate::flate, output_fits, run_length, working_fits};
    use crate::object::Dict;
    use crate::object::stream::ImageDecodeParams;
    use alloc::vec;
    use alloc::vec::Vec;
    use core::cell::Cell;

    std::thread_local! {
        pub(crate) static BUDGET_REFUSALS: Cell<u32> = const { Cell::new(0) };
    }

    fn refusals() -> u32 {
        BUDGET_REFUSALS.with(Cell::get)
    }

    #[test]
    fn the_budget_helpers_refuse_overflow_instead_of_wrapping() {
        assert!(decode_fits(8192, 8192, 1));
        assert!(!decode_fits(8193, 8192, 1));
        assert!(!decode_fits(u32::MAX, u32::MAX, u32::MAX));
        assert!(working_fits(4096, 4096, 4));
        assert!(!working_fits(4096, 4097, 4));
        assert!(!working_fits(u32::MAX, u32::MAX, u32::MAX));
        assert!(output_fits(MAX_OUTPUT - 1, 1));
        assert!(!output_fits(MAX_OUTPUT, 1));
        assert!(!output_fits(usize::MAX, 1));
    }

    #[test]
    fn a_flate_bomb_is_refused_past_the_output_cap() {
        let at_cap = miniz_oxide::deflate::compress_to_vec(&vec![0; MAX_OUTPUT], 6);
        assert_eq!(
            flate::decode(&at_cap, &Dict::default()).map(|d| d.len()),
            Some(MAX_OUTPUT)
        );
        let over = miniz_oxide::deflate::compress_to_vec(&vec![0; MAX_OUTPUT + 1], 6);
        // A small stream that would inflate one byte past the cap.
        assert!(over.len() < 1 << 20);
        assert_eq!(flate::decode(&over, &Dict::default()), None);
    }

    #[test]
    fn run_length_output_is_refused_past_the_cap() {
        let runs = |n: usize| {
            let mut data: Vec<u8> = [129, 0].repeat(n);
            data.push(128);
            data
        };
        // Each [129, 0] pair repeats 0 for 128 bytes.
        assert_eq!(
            run_length::decode(&runs(MAX_OUTPUT / 128)).map(|d| d.len()),
            Some(MAX_OUTPUT)
        );
        assert_eq!(run_length::decode(&runs(MAX_OUTPUT / 128 + 1)), None);
    }

    fn params(width: u32, height: u32, num_components: Option<u8>) -> ImageDecodeParams {
        ImageDecodeParams {
            is_indexed: false,
            bpc: None,
            num_components,
            target_dimension: None,
            width,
            height,
        }
    }

    /// A baseline greyscale JPEG with one all-grey block per 8×8 of its declared size; for
    /// a large declared size the scan data runs out after the header.
    #[cfg(feature = "images")]
    fn jpeg(width: u16, height: u16) -> Vec<u8> {
        let [h1, h0] = height.to_be_bytes();
        let [w1, w0] = width.to_be_bytes();
        let mut data = vec![0xFF, 0xD8, 0xFF, 0xDB, 0x00, 0x43, 0x00];
        data.extend([1; 64]);
        data.extend([
            0xFF, 0xC0, 0x00, 0x0B, 0x08, h1, h0, w1, w0, 0x01, 0x01, 0x11, 0x00,
        ]);
        for class in [0x00, 0x10] {
            // One Huffman code of length 1 for symbol 0 (DC difference 0, or AC end of block).
            data.extend([0xFF, 0xC4, 0x00, 0x14, class, 1]);
            data.extend([0; 15]);
            data.push(0);
        }
        data.extend([0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00]);
        data.extend([0x3F, 0xFF, 0xD9]);
        data
    }

    #[cfg(feature = "images")]
    #[test]
    fn dct_checks_the_header_size_before_decoding() {
        let before = refusals();
        let small = super::dct::decode(&jpeg(8, 8), &Dict::default(), &params(8, 8, None));
        assert_eq!(small.map(|r| r.data.len()), Some(64));
        assert_eq!(refusals(), before);
        // 16384×16384 grey = 256 MiB, declared in the header and the dictionary: refused.
        let large = params(16384, 16384, None);
        assert!(super::dct::decode(&jpeg(16384, 16384), &Dict::default(), &large).is_none());
        assert_eq!(refusals(), before + 1);
        // A small dictionary patches the oversized header down first (upstream), so the
        // decoder allocates only the dictionary size.
        let patched =
            super::dct::decode(&jpeg(16384, 16384), &Dict::default(), &params(8, 8, None));
        assert_eq!(patched.map(|r| r.data.len()), Some(64));
        assert_eq!(refusals(), before + 1);
    }

    /// An embedded JBIG2 stream with only a page information segment.
    #[cfg(feature = "images")]
    fn jbig2(width: u32, height: u32) -> Vec<u8> {
        let mut data = vec![0, 0, 0, 0, 0x30, 0x00, 0x01, 0, 0, 0, 19];
        data.extend(width.to_be_bytes());
        data.extend(height.to_be_bytes());
        data.extend([0; 8]);
        data.extend([0, 0, 0]);
        data
    }

    /// An immediate generic region (MMR) of `width`×`height` placed at the page origin.
    #[cfg(feature = "images")]
    fn jbig2_region(width: u32, height: u32) -> Vec<u8> {
        let mut data = vec![0, 0, 0, 1, 0x26, 0x00, 0x01, 0, 0, 0, 22];
        data.extend(width.to_be_bytes());
        data.extend(height.to_be_bytes());
        data.extend([0; 9]);
        data.extend([0x01, 0, 0, 0, 0]);
        data
    }

    #[cfg(feature = "images")]
    #[test]
    fn jbig2_bounds_what_a_decode_holds_with_its_own_budget() {
        // An 8×8 page with a 32768×16385 region: 64 MiB of packed bitmap words plus the
        // bitmap header, just over hayro-jbig2's budget, which the fork sets to `MAX_OUTPUT`
        // (upstream: 1 GiB). The page itself passes `decode_fits`.
        let mut data = jbig2(8, 8);
        data.extend(jbig2_region(32768, 16385));
        let page = hayro_jbig2::Page::new_embedded(&data, None, &super::jbig2::settings());
        assert_eq!(
            page.and_then(|page| page.decode()).err(),
            Some(hayro_jbig2::DecodeError::MemoryLimitExceeded)
        );
        let before = refusals();
        assert!(super::jbig2::decode(&data, &Dict::default(), &params(8, 8, None)).is_none());
        assert_eq!(refusals(), before);
    }

    #[cfg(feature = "images")]
    #[test]
    fn jbig2_checks_the_page_size_before_decoding() {
        let before = refusals();
        let _ = super::jbig2::decode(&jbig2(8, 8), &Dict::default(), &params(8, 8, None));
        assert_eq!(refusals(), before);
        // 16384×16384 one byte per pixel = 256 MiB from the segment header, under JBIG2's own
        // 65535² limit, with a small dictionary: refused by the budget.
        let large =
            super::jbig2::decode(&jbig2(16384, 16384), &Dict::default(), &params(8, 8, None));
        assert!(large.is_none());
        assert_eq!(refusals(), before + 1);
    }

    /// A JPEG 2000 codestream main header (one greyscale component, one tile) and an empty
    /// tile part.
    #[cfg(feature = "images")]
    fn jpx(width: u32, height: u32) -> Vec<u8> {
        let mut data = vec![0xFF, 0x4F, 0xFF, 0x51, 0x00, 0x29, 0x00, 0x00];
        for value in [width, height, 0, 0, width, height, 0, 0] {
            data.extend(value.to_be_bytes());
        }
        data.extend([0x00, 0x01, 0x07, 0x01, 0x01]);
        data.extend([
            0xFF, 0x52, 0x00, 0x0C, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x04, 0x04, 0x00, 0x01,
        ]);
        data.extend([0xFF, 0x5C, 0x00, 0x04, 0x00, 0x40]);
        data.extend([
            0xFF, 0x90, 0x00, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0E, 0x00, 0x01,
        ]);
        data.extend([0xFF, 0x93, 0xFF, 0xD9]);
        data
    }

    /// `codestream` wrapped in a minimal JP2 file (signature, file type, greyscale header).
    #[cfg(feature = "images")]
    fn jp2(codestream: &[u8], width: u32, height: u32) -> Vec<u8> {
        let mut data = vec![0, 0, 0, 12, b'j', b'P', b' ', b' ', 0x0D, 0x0A, 0x87, 0x0A];
        data.extend([0, 0, 0, 20]);
        data.extend(*b"ftypjp2 \0\0\0\0jp2 ");
        data.extend([0, 0, 0, 45]);
        data.extend(*b"jp2h");
        data.extend([0, 0, 0, 22]);
        data.extend(*b"ihdr");
        data.extend(height.to_be_bytes());
        data.extend(width.to_be_bytes());
        data.extend([0, 1, 7, 7, 0, 0]);
        data.extend([0, 0, 0, 15]);
        data.extend(*b"colr");
        data.extend([1, 0, 0, 0, 0, 0, 17]);
        data.extend(jp2_box(b"jp2c", codestream));
        data
    }

    /// A JP2 box of `kind` around `body`.
    #[cfg(feature = "images")]
    fn jp2_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut data = u32::try_from(body.len() + 8)
            .unwrap()
            .to_be_bytes()
            .to_vec();
        data.extend(kind);
        data.extend(body);
        data
    }

    #[cfg(feature = "images")]
    #[test]
    fn jpx_reads_the_component_count_from_the_decoded_codestream() {
        use super::jpx::codestream_size;
        assert_eq!(codestream_size(&jpx(8, 8)), Some((8, 8, 1)));
        assert_eq!(
            codestream_size(&jp2(&jpx(300, 200), 300, 200)),
            Some((300, 200, 1))
        );
        // An XL box length, a box that runs to the end, and a box longer than the file (as
        // upstream without `strict`: its body runs to the end).
        let mut xl = vec![0, 0, 0, 1, b'j', b'p', b'2', b'c', 0, 0, 0, 0, 0, 0, 0, 0];
        xl.extend(jpx(5, 6));
        let len = xl.len() as u64;
        xl[8..16].copy_from_slice(&len.to_be_bytes());
        assert_eq!(codestream_size(&xl), Some((5, 6, 1)));
        let mut open = vec![0, 0, 0, 0, b'j', b'p', b'2', b'c'];
        open.extend(jpx(7, 9));
        assert_eq!(codestream_size(&open), Some((7, 9, 1)));
        let mut overlong = vec![0, 0, 0x10, 0, b'j', b'p', b'2', b'c'];
        overlong.extend(jpx(3, 4));
        assert_eq!(codestream_size(&overlong), Some((3, 4, 1)));
        // An unreadable box header ends the file, as upstream; the codestream before it counts.
        let mut trailing = jp2_box(b"jp2c", &jpx(6, 2));
        trailing.extend([0, 0, 0, 4, b'f', b'r']);
        assert_eq!(codestream_size(&trailing), Some((6, 2, 1)));
        // Upstream decodes the last of several `jp2c` boxes: more than one is refused.
        let mut two = jp2_box(b"jp2c", &jpx(8, 8));
        two.extend(jp2_box(b"jp2c", &jpx(8192, 4097)));
        assert_eq!(codestream_size(&two), None);
        // Truncated SIZ and no codestream: refused.
        assert_eq!(codestream_size(&jpx(8, 8)[..20]), None);
        assert_eq!(codestream_size(&jp2_box(b"free", &[])), None);
    }

    #[cfg(feature = "images")]
    #[test]
    fn jpx_refuses_a_file_with_several_codestreams() {
        // J's probe: a small first `jp2c` and a last one just over the working bound, which
        // upstream decodes.
        let mut data = jp2(&jpx(8, 8), 8, 8);
        data.extend(jp2_box(b"jp2c", &jpx(4096, 4097)));
        assert!(super::jpx::decode(&data, &params(8, 8, None)).is_none());
    }

    #[cfg(feature = "images")]
    #[test]
    fn jpx_bounds_its_working_planes_before_decoding() {
        let before = refusals();
        // Grey 4096×4097: 16 MiB of output fits `decode_fits`, but one f32 plane for the
        // component plus three for the tile (coefficients, IDWT output and scratch) is just
        // over 256 MiB: refused.
        assert!(super::jpx::decode(&jpx(4096, 4097), &params(8, 8, Some(1))).is_none());
        assert_eq!(refusals(), before + 1);
        // The same codestream inside a JP2 file.
        let wrapped = jp2(&jpx(4096, 4097), 4096, 4097);
        assert!(super::jpx::decode(&wrapped, &params(8, 8, None)).is_none());
        assert_eq!(refusals(), before + 2);
    }

    #[cfg(feature = "images")]
    #[test]
    fn jpx_checks_the_codestream_size_before_decoding() {
        let before = refusals();
        let _ = super::jpx::decode(&jpx(8, 8), &params(8, 8, Some(1)));
        assert_eq!(refusals(), before);
        // 16384×16384 grey = 256 MiB from the SIZ marker, with a small dictionary: refused.
        assert!(super::jpx::decode(&jpx(16384, 16384), &params(8, 8, Some(1))).is_none());
        assert_eq!(refusals(), before + 1);
    }

    /// CCITT Group 3 1-D rows that are all white at the default 1728 columns, 17 bits each
    /// (make-up code 1728 and terminating code 0).
    #[cfg(feature = "images")]
    fn white_rows(rows: usize) -> Vec<u8> {
        let row = "01001101100110101";
        let bits: Vec<u8> = row.repeat(rows).bytes().map(|b| b - b'0').collect();
        bits.chunks(8)
            .map(|chunk| {
                chunk
                    .iter()
                    .enumerate()
                    .fold(0, |byte, (i, bit)| byte | bit << (7 - i))
            })
            .collect()
    }

    #[cfg(feature = "images")]
    #[test]
    fn ccitt_checks_known_rows_and_stops_unknown_rows_at_the_cap() {
        let before = refusals();
        // Known rows: 1728 × 40000 bytes is over the budget, refused before allocation.
        let known = super::ccitt::decode(&white_rows(1), &Dict::default(), &params(0, 40000, None));
        assert!(known.is_none());
        assert_eq!(refusals(), before + 1);
        // Unknown rows (height 0): the output grows per row up to the cap and no further.
        let within = MAX_OUTPUT / 1728;
        let at = super::ccitt::decode(&white_rows(within), &Dict::default(), &params(0, 0, None));
        assert_eq!(at.map(|r| r.data.len()), Some(within * 1728));
        let over = super::ccitt::decode(
            &white_rows(within + 1),
            &Dict::default(),
            &params(0, 0, None),
        );
        assert!(over.is_none());
        // Indexed images keep one bit per pixel: 216 bytes per row, the same cap.
        let indexed = |rows| {
            let params = ImageDecodeParams {
                is_indexed: true,
                ..params(0, 0, None)
            };
            super::ccitt::decode(&white_rows(rows), &Dict::default(), &params)
        };
        let within = MAX_OUTPUT / 216;
        assert_eq!(indexed(within).map(|r| r.data.len()), Some(within * 216));
        assert!(indexed(within + 1).is_none());
    }
}
