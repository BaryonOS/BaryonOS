use super::ToRgb;
#[cfg(feature = "std")]
use super::icc::ICCProfile;
// Only `CoreFloat` is used; std's inherent float methods win when std is in the graph.
#[cfg(not(feature = "std"))]
#[allow(unused_imports)]
use crate::prelude::*;
use hayro_syntax::object::Dict;
use hayro_syntax::object::dict::keys::{BLACK_POINT, RANGE, WHITE_POINT};
#[cfg(feature = "std")]
use moxcms::{ColorProfile, Xyzd};

#[derive(Debug, Clone)]
pub(crate) struct Lab {
    pub(super) range: [f32; 4],
    #[cfg(feature = "std")]
    profile: ICCProfile,
    #[cfg(not(feature = "std"))]
    to_srgb: [[f32; 3]; 3],
    #[cfg(not(feature = "std"))]
    white_point: [f32; 3],
}

impl Lab {
    pub(super) fn new(dict: &Dict<'_>) -> Option<Self> {
        let white_point = dict.get::<[f32; 3]>(WHITE_POINT).unwrap_or([1.0, 1.0, 1.0]);
        let _black_point = dict.get::<[f32; 3]>(BLACK_POINT).unwrap_or([0.0, 0.0, 0.0]);
        let range = dict
            .get::<[f32; 4]>(RANGE)
            .unwrap_or([-100.0, 100.0, -100.0, 100.0]);

        #[cfg(feature = "std")]
        let profile = {
            let mut profile =
                ColorProfile::new_from_slice(include_bytes!("../../assets/LAB.icc")).ok()?;
            profile.white_point = Xyzd::new(
                white_point[0] as f64,
                white_point[1] as f64,
                white_point[2] as f64,
            );

            ICCProfile::new_from_src_profile(profile, false, 3)?
        };

        Some(Self {
            range,
            #[cfg(feature = "std")]
            profile,
            #[cfg(not(feature = "std"))]
            to_srgb: xyz_to_linear_srgb(white_point)?,
            #[cfg(not(feature = "std"))]
            white_point,
        })
    }
}

impl ToRgb for Lab {
    #[cfg(feature = "std")]
    fn convert(&self, input: &[u8], output: &mut [u8]) -> Option<()> {
        self.profile.convert(input, output)
    }

    #[cfg(feature = "std")]
    fn convert_in_place(&self, input: &mut [u8]) -> Option<()> {
        self.profile.convert_in_place(input)
    }

    // Fork (no_std): `LAB.icc` needs `moxcms`; convert by formula instead.
    #[cfg(not(feature = "std"))]
    fn convert(&self, input: &[u8], output: &mut [u8]) -> Option<()> {
        lab_to_srgb(&self.to_srgb, self.white_point, input, output);
        Some(())
    }
}

/// Fork (no_std): the XYZ (relative to `white_point`) to linear sRGB matrix, with a Bradford
/// adaptation from `white_point` to D65. `None` for a white point that is not positive.
#[cfg(any(test, not(feature = "std")))]
fn xyz_to_linear_srgb(white_point: [f32; 3]) -> Option<[[f32; 3]; 3]> {
    const BRADFORD: [[f32; 3]; 3] = [
        [0.8951, 0.2664, -0.1614],
        [-0.7502, 1.7135, 0.0367],
        [0.0389, -0.0685, 1.0296],
    ];
    const BRADFORD_INVERSE: [[f32; 3]; 3] = [
        [0.986_993, -0.147_054, 0.159_963],
        [0.432_305, 0.518_360, 0.049_291],
        [-0.008_529, 0.040_043, 0.968_487],
    ];
    // XYZ (D65) to linear sRGB, IEC 61966-2-1.
    const SRGB: [[f32; 3]; 3] = [
        [3.240_454, -1.537_139, -0.498_531],
        [-0.969_266, 1.876_011, 0.041_556],
        [0.055_643, -0.204_026, 1.057_225],
    ];
    const D65: [f32; 3] = [0.950_47, 1.0, 1.088_83];

    if white_point.iter().any(|v| v.is_nan() || *v <= 0.0) {
        return None;
    }
    let apply = |m: &[[f32; 3]; 3], v: [f32; 3]| {
        [0, 1, 2].map(|r| m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2])
    };
    let multiply =
        |a: &[[f32; 3]; 3], b: &[[f32; 3]; 3]| [0, 1, 2].map(|r| [0, 1, 2].map(|c| {
            a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c]
        }));
    let source = apply(&BRADFORD, white_point);
    let target = apply(&BRADFORD, D65);
    if source.iter().any(|v| v.abs() < f32::EPSILON) {
        return None;
    }
    let scale = [0, 1, 2].map(|r| BRADFORD[r].map(|v| v * target[r] / source[r]));
    Some(multiply(&SRGB, &multiply(&BRADFORD_INVERSE, &scale)))
}

/// Fork (no_std): 8-bit Lab (L in 0..=100 scaled to 0..=255, a and b offset by 128) to sRGB.
#[cfg(any(test, not(feature = "std")))]
fn lab_to_srgb(to_srgb: &[[f32; 3]; 3], white_point: [f32; 3], input: &[u8], output: &mut [u8]) {
    const DELTA: f32 = 6.0 / 29.0;
    let inverse = |t: f32| {
        if t > DELTA {
            t * t * t
        } else {
            3.0 * DELTA * DELTA * (t - 4.0 / 29.0)
        }
    };
    let encode = |linear: f32| {
        let linear = linear.clamp(0.0, 1.0);
        let gamma = if linear <= 0.003_130_8 {
            12.92 * linear
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        (gamma * 255.0 + 0.5) as u8
    };

    for (src, dst) in input.chunks_exact(3).zip(output.chunks_exact_mut(3)) {
        let l = f32::from(src[0]) * 100.0 / 255.0;
        let a = f32::from(src[1]) - 128.0;
        let b = f32::from(src[2]) - 128.0;
        let fy = (l + 16.0) / 116.0;
        let xyz = [
            white_point[0] * inverse(fy + a / 500.0),
            white_point[1] * inverse(fy),
            white_point[2] * inverse(fy - b / 200.0),
        ];
        for (channel, row) in dst.iter_mut().zip(to_srgb) {
            *channel = encode(row[0] * xyz[0] + row[1] * xyz[1] + row[2] * xyz[2]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{lab_to_srgb, xyz_to_linear_srgb};

    const D50: [f32; 3] = [0.9642, 1.0, 0.8249];
    const D65: [f32; 3] = [0.950_47, 1.0, 1.088_83];

    fn convert(white_point: [f32; 3], lab: [u8; 3]) -> [u8; 3] {
        let mut out = [0; 3];
        lab_to_srgb(&xyz_to_linear_srgb(white_point).unwrap(), white_point, &lab, &mut out);
        out
    }

    #[test]
    fn white_and_black_map_to_white_and_black_for_d50_and_d65() {
        for white_point in [D50, D65] {
            for (channel, expected) in convert(white_point, [255, 128, 128]).iter().zip([255; 3]) {
                assert!(channel.abs_diff(expected) <= 1, "{white_point:?}");
            }
            assert_eq!(convert(white_point, [0, 128, 128]), [0, 0, 0]);
        }
    }

    #[test]
    fn positive_a_is_reddish() {
        let [r, g, b] = convert(D50, [128, 200, 128]);
        assert!(r > g && r > b);
    }

    #[test]
    fn a_non_positive_white_point_is_refused() {
        assert!(xyz_to_linear_srgb([0.0, 1.0, 1.0]).is_none());
        assert!(xyz_to_linear_srgb([f32::NAN, 1.0, 1.0]).is_none());
    }
}
