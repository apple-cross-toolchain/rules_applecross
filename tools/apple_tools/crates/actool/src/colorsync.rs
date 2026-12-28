//! sRGB to Generic RGB and back, bit for bit as macOS converts them
//! (docs/clean-room/actool.md, "Gradients"). Found black-box: float images of
//! our own colours drawn into float bitmaps through CoreGraphics' public API,
//! some 3 million values of curves and 600,000 colours, none of them a bit
//! off. Every step is in single precision:
//!
//! - A power is `exp2(g · log2(x))`, both polynomials below. Their
//!   coefficients are fits of ours to those outputs.
//! - A curve's scale and offset go inside its power: sRGB's is
//!   `(x · 1/1.055 + 0.055/1.055)^2.4`, fused, and back `(k·y)^(1/2.4) -
//!   0.055`, `k` 1.055^2.4. Generic RGB's is a gamma of 1.8 with a line of
//!   slope 16 at its foot.
//! - The matrix takes green first, then red and blue, fused. Its coefficients
//!   are those of the two profiles' colorants up to the last bits.

const fn f(bits: u32) -> f32 {
    f32::from_bits(bits)
}

/// Of linear green, red and blue.
pub type Matrix = [[f32; 3]; 3];

/// The curves of other spaces whose colours were measured on their way to
/// sRGB: sRGB's own, a gamma of 2.2, and one of 1.8 with a foot (also where a
/// profile says 461/256).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Curve {
    Srgb,
    Gamma22,
    Gamma18,
}

/// Of `t`, a significand from √½ to √2 less one: below 0, then from it on.
const LOG2: [[f32; 7]; 2] = [
    [f(0x3fb8aa3b), f(0xbf38a9f3), f(0x3ef6559b), f(0xbeb66ff3), f(0x3ea80bd4), f(0xbd7a7ec7), f(0x3f126e04)],
    [f(0x3fb8aa3b), f(0xbf38aa06), f(0x3ef62766), f(0xbeb7a5bf), f(0x3e8c16d1), f(0xbe383a67), f(0x3d8c36cf)],
];
const EXP2: [f32; 6] = [f(0x3f317218), f(0x3e75fe20), f(0x3d634f9d), f(0x3c1e264e), f(0x3aa648ee), f(0x395a873d)];

/// Of linear sRGB's green, red and blue in linear Generic RGB, and back.
const TO_GENERIC: [[f32; 3]; 3] = [[f(0x3cdf972b), f(0x3f799066), f(0xbb0d2060)], [f(0x3f86f105), f(0xbca3e80d), f(0xbd0c2ca2)], [f(0x3acbdf7a), f(0x3adcb14b), f(0x3f7f2bb8)]];
const TO_SRGB: [[f32; 3]; 3] = [[f(0xbcd97569), f(0x3f833b1f), f(0x3aaadbf7)], [f(0x3f72b0b5), f(0x3c9eee5a), f(0x3d057d76)], [f(0xbabc059f), f(0xbae6f748), f(0x3f8068bf)]];

/// Of a positive, normal number.
fn log2(x: f32) -> f32 {
    let bits = x.to_bits();
    let mut e = (bits >> 23) as i32 - 127;
    let mut m = f(bits & 0x007f_ffff | 0x3f80_0000);
    if m >= std::f32::consts::SQRT_2 {
        m /= 2.0;
        e += 1;
    }
    let t = m - 1.0;
    let u = t * t;
    let c = &LOG2[usize::from(t >= 0.0)];
    let even = c[6].mul_add(u, c[4]).mul_add(u, c[2]).mul_add(u, c[0]);
    let odd = c[5].mul_add(u, c[3]).mul_add(u, c[1]);
    odd.mul_add(t, even) * t + e as f32
}

/// Of a number whose power is normal.
fn exp2(p: f32) -> f32 {
    let i = p.floor();
    let t = p - i;
    let q = EXP2[..5].iter().rev().fold(EXP2[5], |q, c| q.mul_add(t, *c));
    (q * t + 1.0) * f(((i as i32 + 127) as u32) << 23)
}

fn power(x: f32, g: f32) -> f32 {
    exp2(g * log2(x))
}

fn apply(m: &[[f32; 3]; 3], [r, g, b]: [f32; 3]) -> [f32; 3] {
    m.map(|c| b.mul_add(c[2], r.mul_add(c[1], g * c[0])))
}

/// An sRGB colour, 0 to 1, in Generic RGB, clipped to it.
pub fn to_generic(c: [f32; 3]) -> [f32; 3] {
    let linear = c.map(|v| if v <= 0.04045 { v * (1.0 / 12.92) } else { power(v.mul_add((1.0 / 1.055f64) as f32, (0.055 / 1.055f64) as f32), 2.4) });
    let out = |v: f32| if v <= 0.001 { v * 16.0 } else { power(v, 1.0 / 1.8).min(v * 16.0) };
    apply(&TO_GENERIC, linear).map(|v| out(v).clamp(0.0, 1.0))
}

/// And back.
pub fn to_srgb(c: [f32; 3]) -> [f32; 3] {
    let linear = c.map(|v| if v <= 0.001 { v * 0.0625 } else { power(v, 1.8).max(v * 0.0625) });
    let k = f(0x3f918d1e);
    let out = |v: f32| if v <= 0.0031308 { v * 12.92 } else { power(v * k, 1.0 / 2.4) - 0.055 };
    apply(&TO_SRGB, linear).map(|v| out(v).clamp(0.0, 1.0))
}

fn decode(v: f32) -> f32 {
    if v <= 0.04045 { v * (1.0 / 12.92) } else { power(v.mul_add((1.0 / 1.055f64) as f32, (0.055 / 1.055f64) as f32), 2.4) }
}

/// Linear light in sRGB's curve, negative light mirrored, above 1 going on.
pub fn encode(v: f32) -> f32 {
    let a = v.abs();
    let e = if a <= 0.0031308 { a * 12.92 } else { power(a * f(0x3f918d1e), 1.0 / 2.4) - 0.055 };
    e.copysign(v)
}

/// sRGB's and Display P3's colorants, by row.
const SRGB: [[i32; 3]; 3] = [[28578, 25241, 9376], [14581, 46981, 3972], [912, 6362, 46799]];
const P3: [[i32; 3]; 3] = [[33759, 19135, 10296], [15807, 45367, 4363], [-69, 2745, 51385]];

/// From a space to another, by their colorants: the first's rows scaled so
/// that white stays white.
fn between(from: &[[i32; 3]; 3], to: &[[i32; 3]; 3]) -> Matrix {
    let [from, to] = [from, to].map(|m| m.map(|row| row.map(|v| f64::from(v) / 65536.0)));
    let inverse = crate::colour::invert(&to);
    let sum = |row: &[f64; 3]| row[0] + row[1] + row[2];
    let scaled: [[f64; 3]; 3] = std::array::from_fn(|r| from[r].map(|v| v * sum(&to[r]) / sum(&from[r])));
    let entry = |r: usize, c: usize| (0..3).map(|k| inverse[r][k] * scaled[k][c]).sum::<f64>() as f32;
    std::array::from_fn(|r| [entry(r, 1), entry(r, 0), entry(r, 2)])
}

/// The matrix to linear sRGB from a space of `colorants` (red's, green's and
/// blue's).
pub fn to_srgb_from(colorants: &[[i32; 3]; 3]) -> Matrix {
    between(&std::array::from_fn(|r| std::array::from_fn(|c| colorants[c][r])), &SRGB)
}

/// A colour of another space in sRGB, not clipped.
pub fn convert(curve: Curve, to_srgb: &Matrix, c: [f32; 3]) -> [f32; 3] {
    let linear = c.map(|v| match curve {
        Curve::Srgb => decode(v),
        _ if v <= 0.0 => 0.0,
        Curve::Gamma22 => power(v, 2.2),
        Curve::Gamma18 if v <= 0.001 => v * 0.0625,
        Curve::Gamma18 => power(v, 1.8).max(v * 0.0625),
    });
    apply(to_srgb, linear).map(encode)
}

/// A colour in sRGB, also one outside it, in Display P3.
pub fn srgb_to_p3(c: [f32; 3]) -> [f32; 3] {
    static MATRIX: std::sync::OnceLock<Matrix> = std::sync::OnceLock::new();
    apply(MATRIX.get_or_init(|| between(&SRGB, &P3)), c.map(|v| decode(v.abs()).copysign(v))).map(encode)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(convert: fn([f32; 3]) -> [f32; 3], colours: &[([u32; 3], [u32; 3])]) {
        for (from, to) in colours {
            let ours = convert(from.map(f32::from_bits)).map(f32::to_bits);
            assert_eq!(ours, *to, "{from:08x?}: {ours:08x?}, not {to:08x?}");
        }
    }

    /// Colours of ours as CoreGraphics converted them (macOS 27.0.1): the
    /// first four of each are ones a power with its coefficients a few last
    /// bits off gets wrong; the others are clipped or at a curve's foot.
    #[test]
    fn colours_as_core_graphics() {
        check(
            to_generic,
            &[
                ([0x3f703d36, 0x3f7496a7, 0x3eaa4ca5], [0x3f6cadd2, 0x3f75e466, 0x3e88d7b7]),
                ([0x3ebca5be, 0x3ee3ef39, 0x3eccc196], [0x3e98aecf, 0x3ebeb3e2, 0x3ea6cda6]),
                ([0x3f7ef3c7, 0x3f1ed3a1, 0x3f38ee9d], [0x3f7c4cb1, 0x3f092961, 0x3f2a8231]),
                ([0x3f76f607, 0x3d862350, 0x3f1c704c], [0x3f711ec0, 0x00000000, 0x3f0ac569]),
                ([0x3e92548f, 0x3d5ce671, 0x3ec448ed], [0x3e5f80c2, 0x00000000, 0x3e9e8d68]),
                ([0x3ed12366, 0x3d39727b, 0x3d47b62a], [0x3ea8a5b8, 0x3c532dd5, 0x3d3ffeb2]),
                ([0x3f653c19, 0x3f5f4834, 0x3c97b16c], [0x3f5ed0e8, 0x3f5b6c4c, 0x3d3b6d7a]),
                ([0x3f70e571, 0x3f7dde86, 0x3f3942d9], [0x3f6dac23, 0x3f800000, 0x3f2b09cc]),
            ],
        );
        check(
            to_srgb,
            &[
                ([0x3f52c0a5, 0x3e2108a2, 0x3ecf6917], [0x3f5daf52, 0x3e83f2fa, 0x3ef5bb8e]),
                ([0x3f51fa53, 0x3dcdee3f, 0x3e7304c6], [0x3f5d1587, 0x3e467026, 0x3e9a7729]),
                ([0x3de49f11, 0x3f541a40, 0x3ec02400], [0x3c6b1e6b, 0x3f5824a7, 0x3ee68294]),
                ([0x3e4efc63, 0x3f7f3c1b, 0x3daa4d1f], [0x3e46b978, 0x3f79a2c5, 0x3dcaed25]),
                ([0x3f653c19, 0x3f5f4834, 0x3c97b16c], [0x3f6a8657, 0x3f626f59, 0x00000000]),
                ([0x3d6a87fe, 0x3b33e8ec, 0x3e47d7e6], [0x3d900df7, 0x3cd34cc1, 0x3e82a466]),
                ([0x3f7fca02, 0x3f2701a9, 0x3e702371], [0x3f800000, 0x3f358e6f, 0x3e97974c]),
            ],
        );
        // White comes back with its green a last bit short, as there.
        let white = (to_generic([1.0; 3]), to_srgb([1.0; 3]));
        assert_eq!(white, ([1.0; 3], [1.0, 1.0 - f32::EPSILON / 2.0, 1.0]));
        assert_eq!((to_generic([0.0; 3]), to_srgb([0.0; 3])), ([0.0; 3], [0.0; 3]));
    }
}
