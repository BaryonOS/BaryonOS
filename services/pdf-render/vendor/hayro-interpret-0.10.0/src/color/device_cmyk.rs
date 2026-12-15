use super::ToRgb;
#[cfg(feature = "std")]
use super::icc::ICCProfile;
#[cfg(feature = "std")]
use std::sync::LazyLock;

#[derive(Debug, Clone)]
pub(crate) struct DeviceCmyk;

impl ToRgb for DeviceCmyk {
    #[cfg(feature = "std")]
    fn convert(&self, input: &[u8], output: &mut [u8]) -> Option<()> {
        CMYK_TRANSFORM.convert(input, output)
    }

    // Fork (no_std): the CGATS ICC profile needs `moxcms`; convert by formula instead.
    #[cfg(not(feature = "std"))]
    fn convert(&self, input: &[u8], output: &mut [u8]) -> Option<()> {
        cmyk_to_rgb(input, output);
        Some(())
    }
}

#[cfg(feature = "std")]
static CMYK_TRANSFORM: LazyLock<ICCProfile> = LazyLock::new(|| {
    ICCProfile::new(
        include_bytes!("../../assets/CGATS001Compat-v2-micro.icc"),
        4,
    )
    .unwrap()
});

/// Fork (no_std): not colour-managed. `channel = (255 - c) * (255 - k) / 255`, rounded.
#[cfg(any(test, not(feature = "std")))]
fn cmyk_to_rgb(input: &[u8], output: &mut [u8]) {
    for (src, dst) in input.chunks_exact(4).zip(output.chunks_exact_mut(3)) {
        let k = 255 - u16::from(src[3]);
        for (channel, &value) in dst.iter_mut().zip(&src[..3]) {
            *channel = (((255 - u16::from(value)) * k + 127) / 255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::cmyk_to_rgb;

    #[test]
    fn formula_maps_the_corners() {
        let input = [0, 0, 0, 0, 0, 0, 0, 255, 255, 0, 0, 0, 0, 0, 255, 0];
        let mut output = [0; 12];
        cmyk_to_rgb(&input, &mut output);
        assert_eq!(output, [255, 255, 255, 0, 0, 0, 0, 255, 255, 255, 255, 0]);
    }
}
