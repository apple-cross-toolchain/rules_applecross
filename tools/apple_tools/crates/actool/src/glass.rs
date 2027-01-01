//! The derived renderer of an Icon Composer document's glass icon: Xcode's
//! Metal passes modelled in half precision, draw by draw
//! (docs/clean-room/icon-renderer.md). Not yet used by the compiler: the
//! strict path is the document's `Flattened/` folder. This module holds the
//! Any appearance of a one-layer document: iOS at 1024 px, and macOS at its
//! six canvases with their captured per-size tables (`data/glass`). Its tests
//! compare it with captured pass dumps when `GLASS_DUMPS` names their folder.
#![allow(dead_code)]

use crate::colour::{half_to_f64, to_half};
use crate::glass_data as d;

/// `x` rounded to the nearest half (ties to even), as a value.
pub fn h(x: f64) -> f64 {
    half_to_f64(to_half(x))
}

/// `x` rounded to f32.
pub fn f(x: f64) -> f64 {
    x as f32 as f64
}

fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

/// The noise texel (r, g, b) under pixel (x, y): the 32x32 texture tiles the canvas.
pub fn noise(x: usize, y: usize) -> [u8; 3] {
    let i = ((y % 32) * 32 + x % 32) * 4;
    [d::NOISE[i + 2], d::NOISE[i + 1], d::NOISE[i]]
}

/// A channel dithered as the fill draw does: c + H(f32(H(n/255) - 0.5) * H(2/255)), of a translucent paint times its opacity as `c` is.
pub fn dith(c: f64, n: u8, opacity: f64) -> f64 {
    h(c + dither(n) * opacity)
}

/// What a noise texel adds.
fn dither(n: u8) -> f64 {
    h(f(h(n as f64 / 255.0) - 0.5) * h(2.0 / 255.0))
}

/// mix(a, b, t) in half, by the order that fits Xcode's images: two fused steps, b t + (a - a t).
pub fn mix(a: f64, b: f64, t: f64) -> f64 {
    h(h(a - a * t) + b * t)
}

/// The field's distances are in units of the canvas over this (0.4 x 1024), about a half.
pub const FIELD_SCALE: f64 = 409.6;

/// A table lookup indexed by the half's bits >> 3, sign carried through.
fn look(table: &[u16; 4096], v: f64) -> f64 {
    let bits = to_half(v);
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    sign * half_to_f64(table[((bits & 0x7fff) >> 3) as usize])
}

/// A row of a half matrix times a vector, in the order that fits Xcode's images: FMA in the order 1, 0, 2, each rounded to half.
fn hdot(row: [u16; 3], v: [f64; 3]) -> f64 {
    let r = row.map(half_to_f64);
    let acc = h(r[1] * v[1]);
    let acc = h(r[0] * v[0] + acc);
    h(r[2] * v[2] + acc)
}

/// A row of an f32 matrix times a vector, FMA order 1, 0, 2 in f32.
fn fdot(row: [f32; 3], v: [f64; 3]) -> f64 {
    let acc = f(row[1] as f64 * v[1]);
    let acc = f(row[0] as f64 * v[0] + acc);
    f(row[2] as f64 * v[2] + acc)
}

/// The Any appearance's colour filter: A[TOS . clamp01(TOP . B[x])].
pub fn filter_any(x: [f64; 3]) -> [f64; 3] {
    let l = x.map(|v| look(&d::FILTER_B, v));
    let p = [0, 1, 2].map(|i| clamp01(hdot(d::TOP_H[i], l)));
    [0, 1, 2].map(|i| look(&d::FILTER_A, hdot(d::TOS_H[i], p)))
}

/// A premultiplied colour laid over another in one of Icon Composer's blend modes (CGBlendMode's numbers), over what is
/// transparent as it is. The sums of the last two aren't cut at 0 or 1: what goes past them is cut in Display P3, in the filter, and so reaches
/// the other channels. The order of the steps is what leaves none of our sheets' boxes off (docs/clean-room/icon-renderer.md); `group` says that
/// a group's image is laid over what is below it, which rounds once more in two modes.
pub fn blended(mode: u32, under: [f64; 4], over: [f64; 4], group: bool) -> [f64; 4] {
    let ([.., d], [.., s]) = (under, over);
    let alpha = if mode == PLUS_DARKER || mode == PLUS_LIGHTER { h(s + d).min(1.0) } else if mode == SCREEN { h(s + h(d * h(1.0 - s))) } else { h(s + d * h(1.0 - s)) };
    let channel = |b: f64, c: f64| {
        // noise can take a black background below 0
        let b = if mode == SOFT_LIGHT { b.max(0.0) } else { b };
        // what shows of each past the other
        let rest = |v: f64| if s == 1.0 && d == 1.0 { v } else { h(h(v + b * h(1.0 - s)) + c * h(1.0 - d)) };
        match mode {
            MULTIPLY => rest(h(b * c)),
            SCREEN if group => h(c + h(b * h(1.0 - c))),
            SCREEN => h(c + b * h(1.0 - c)),
            OVERLAY if 2.0 * b <= d => rest(h(2.0 * b * c)),
            OVERLAY if group => h(h(2.0 * b * h(s - c) + 2.0 * c) + h(b * h(1.0 - s)) - s),
            OVERLAY => h(h(h(h(2.0 * b * h(s - c)) + c * h(1.0 + d)) + b * h(1.0 - s)) - s * d),
            DARKEN => rest(h(b * s).min(h(c * d))),
            LIGHTEN => rest(h(b * s).max(h(c * d))),
            SOFT_LIGHT if d > 0.0 => h(h(2.0 * b * c + h(h(h(s - 2.0 * c) * h(b * h(b / d))) + b * h(1.0 - s))) + c * h(1.0 - d)),
            HARD_LIGHT if 2.0 * c <= s => rest(h(2.0 * b * c)),
            HARD_LIGHT => rest(h(h(s * d) - 2.0 * h(d - b) * h(s - c))),
            PLUS_DARKER => h(h(b + c) + h(alpha - h(s + d))),
            PLUS_LIGHTER => h(b + c),
            _ => h(c + b * h(1.0 - s)),
        }
    };
    [channel(under[0], over[0]), channel(under[1], over[1]), channel(under[2], over[2]), alpha]
}

const MULTIPLY: u32 = 1;
const SCREEN: u32 = 2;
const OVERLAY: u32 = 3;
const DARKEN: u32 = 4;
const LIGHTEN: u32 = 5;
const SOFT_LIGHT: u32 = 8;
const HARD_LIGHT: u32 = 9;
const PLUS_DARKER: u32 = 26;
const PLUS_LIGHTER: u32 = 27;

/// An SVG's colour to encoded Display P3, as Xcode stores the 8-bit textures it draws from a layer: through the filter's tables, but the
/// matrix between them in single precision, as a fill's stops have it. In halves the green of #2060E0 is 95 of 255, not Xcode's 94.
pub fn to_p3(c: [f64; 3]) -> [f64; 3] {
    let l = c.map(|v| look(&d::FILTER_B, v));
    [0, 1, 2].map(|i| look(&d::FILTER_A, clamp01(fdot(d::M1[i], l))))
}

/// And back: a component may fall outside 0 to 1.
pub fn from_p3(c: [f64; 3]) -> [f64; 3] {
    let l = c.map(|v| look(&d::FILTER_B, h(v)));
    [0, 1, 2].map(|i| look(&d::FILTER_A, hdot(d::TOS_H[i], l)))
}

/// Tintable's pass over a layer's image, a texel in 255ths (premultiplied) to its grey: the luma of its colour, divided by its
/// alpha, in linear light and encoded again, through the filter's tables, times its alpha, in 255ths. That image is then divided
/// by its alpha and multiplied again in whole numbers, a reciprocal of 16 bits, which costs some translucent texels a level. Every
/// texel of our probes of greys (docs/clean-room/icon-renderer.md).
pub fn grey(c: [u8; 4]) -> u8 {
    let whole = c[3].max(1) as u32;
    let a = h(whole as f64 / 255.0);
    let l = [c[0], c[1], c[2]].map(|v| look(&d::FILTER_B, h(h(v as f64 / 255.0) / a).min(1.0)));
    // sRGB's luminance as ICC profiles have it, under D50
    let luma = hdot([0.2225, 0.7169, 0.0606].map(to_half), l);
    let grey = (h(look(&d::FILTER_A, luma) * a) * 255.0).round() as u32;
    let divided = ((grey * 255 * (65536 / whole) + 32768) >> 16).min(255);
    ((divided * whole + 127) / 255) as u8
}

/// `grey` over an image in halves, which none of the 8-bit steps cut.
pub fn grey_in_halves(c: [f64; 4]) -> f64 {
    if c[3] <= 0.0 {
        return 0.0;
    }
    let l = [c[0], c[1], c[2]].map(|v| look(&d::FILTER_B, h(v / c[3])));
    h(look(&d::FILTER_A, hdot([0.2225, 0.7169, 0.0606].map(to_half), l)) * c[3])
}

/// The grey Tintable draws a shape of a plain colour in: its Rec. 709 luma, summed in halves.
pub fn solid_grey(c: [f64; 3]) -> f64 {
    h(h(h(h(0.2126) * h(c[0])) + h(0.7152) * h(c[1])) + h(0.0722) * h(c[2]))
}

/// The same luma of a picture's colour, premultiplied, green first (45,796 colours of a picture of our own, all but 23, where red first
/// misses 770).
pub fn picture_grey(c: [f64; 3]) -> f64 {
    h(h(h(h(0.7152) * h(c[1])) + h(0.2126) * h(c[0])) + h(0.0722) * h(c[2]))
}

/// A linear-light component as the gradients' stops are encoded: rounded to a half, then the filter's own table.
fn encoded_stop(l: f64) -> f64 {
    look(&d::FILTER_A, h(l))
}

/// The colour a gradient's stop is drawn in, from its linear light (`gradient_stop`). Fitted to 49 swatches: 110 of 114 middling
/// channels come out within half a half's step of what reproduces Xcode's pixels, where the plain colour is up to three off.
pub fn stop_colour(l: [f64; 3]) -> [f64; 3] {
    l.map(encoded_stop)
}

/// The grey Tintable draws a gradient's stop in: its linear light summed as `solid_grey` sums a plain colour, encoded the same way.
pub fn stop_grey(l: [f64; 3]) -> [f64; 3] {
    [encoded_stop(solid_grey(l)); 3]
}

/// The sRGB curve's inverse and the curve, odd about zero.
fn linear(v: f64) -> f64 {
    let a = v.abs();
    (if a <= 0.04045 { a / 12.92 } else { ((a + 0.055) / 1.055).powf(2.4) }).copysign(v)
}
fn encoded(v: f64) -> f64 {
    let a = v.abs();
    (if a <= 0.0031308 { a * 12.92 } else { 1.055 * a.powf(1.0 / 2.4) - 0.055 }).copysign(v)
}
fn apply(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}

/// The grey Tintable draws a Display P3 colour of a layer's own fill in: `solid_grey` of its components, where an SVG's colour takes
/// its sRGB ones, through the fill's chain, whose tables cut it to a step of a level or so.
pub fn p3_grey(p3: [f64; 3]) -> [f64; 3] {
    p3_grey_off(p3, 0.0)
}

/// `p3_grey` with `p3_stop_off`.
pub fn p3_grey_off(p3: [f64; 3], off: f64) -> [f64; 3] {
    p3_stop_off([solid_grey(p3); 3], off)
}

/// How a gradient runs from its first colour to its last.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ramp {
    /// An automatic gradient's, over the upper 70% of the way: the lower 70% for a light colour.
    Automatic { light: bool },
    /// Two colours', over all of it.
    Even,
}

/// A document's colour in encoded Display P3, from its components as written: its own, or sRGB's converted.
pub fn document_colour(rgb: [&str; 3], p3: bool) -> [f64; 3] {
    if p3 { rgb.map(|s| q3(s).min(1.0)) } else { doc_p3(rgb) }
}

/// The grey Tintable draws a layer's own solid fill in.
#[cfg(test)]
pub fn fill_grey(doc_rgb: [&str; 3]) -> f64 {
    p3_grey(doc_p3(doc_rgb))[0]
}

/// The two stops Tintable draws a layer's automatic gradient between: the greys of the colour's own two, which a saturated colour's
/// clipping makes others than the gradient of its grey (30 icons of random colours: 41 of 42 layers' fills to a twentieth of a
/// level, 12 of which that and a rounded luma left up to 3 levels off).
#[cfg(test)]
pub fn automatic_greys(doc_rgb: [&str; 3]) -> ([f64; 3], [f64; 3], bool) {
    automatic(doc_p3(doc_rgb), p3_grey)
}

/// An SVG gradient's stop colour in linear light, as Xcode draws it: clipped to the gamut of the Generic RGB colour space (pure red becomes
/// 255, 38, 0). The matrix is the published profile's colorants, sRGB's inverse to linear Generic RGB; of 109
/// swatches all but a few within a fifth of a level. Five decimals of them leave pure blue's red half a level low.
pub fn gradient_stop(c: [f64; 3]) -> [f64; 3] {
    // the two profiles' colorants, in their 65536ths
    const SRGB: [[f64; 3]; 3] = [[28578.0, 25241.0, 9376.0], [14581.0, 46981.0, 3972.0], [912.0, 6362.0, 46799.0]];
    const GENERIC: [[f64; 3]; 3] = [[29773.0, 23157.0, 10266.0], [15854.0, 44147.0, 5535.0], [976.0, 5940.0, 47158.0]];
    let c = c.map(linear);
    let g = apply(&inverse(&GENERIC), apply(&SRGB, c));
    // the two whites differ in the fifth decimal; below 0 there is no such leeway (#0C0000, whose green is 0.00007 under, is clipped)
    if g.iter().all(|v| (0.0..=1.0001).contains(v)) {
        return c;
    }
    apply(&inverse(&SRGB), apply(&GENERIC, g.map(clamp01)))
}

fn inverse(m: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let c = |i: usize, j: usize| {
        let (a, b, p, q) = ((i + 1) % 3, (i + 2) % 3, (j + 1) % 3, (j + 2) % 3);
        m[a][p] * m[b][q] - m[a][q] * m[b][p]
    };
    let det = m[0][0] * c(0, 0) + m[0][1] * c(0, 1) + m[0][2] * c(0, 2);
    [0, 1, 2].map(|i| [0, 1, 2].map(|j| c(j, i) / det))
}

/// An SVG's Display P3 colour in sRGB, outside it where it lies there: the way a document's colour goes to Display P3, back. Of 504
/// flat colours of ours each square's mean is Xcode's to 0.4 of a level.
pub fn p3_in_srgb(p3: [f64; 3]) -> [f64; 3] {
    converted(&d::M2, p3.map(|v| v.clamp(0.0, 1.0)))
}

/// Whether a Display P3 colour lies so far outside sRGB that Xcode draws its group's grey image in halves, not in 8 bits: a component of
/// it in sRGB, as a half, under -0.25 (red), -0.2 (green) or -0.1 (blue), or over 1.03 (red) or 1.02 (blue); Display P3's greens end at
/// 1.017, which doesn't. Where each limit lies was halved in on along 84 lines of colours, to a 2,000th of the line.
pub fn beyond_8_bits(p3: [f64; 3]) -> bool {
    let c = p3_in_srgb(p3).map(h);
    c.iter().zip([-0.25, -0.2, -0.1]).any(|(v, low)| *v < h(low)) || c[0] > h(1.03) || c[2] > h(1.02)
}

/// The document's colour component (as written, e.g. "0.80000") kept to 3 decimals, half up, as f32.
fn q3(s: &str) -> f64 {
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    let mut digits: Vec<u32> = frac.chars().filter_map(|c| c.to_digit(10)).collect();
    digits.resize(4, 0);
    let mut thousandths = int.parse::<i64>().unwrap_or(0) * 1000 + digits[..3].iter().fold(0i64, |a, &c| a * 10 + c as i64);
    if digits[3] >= 5 {
        thousandths += 1;
    }
    let v = thousandths as f64 / 1000.0;
    f(if neg { -v } else { v })
}

/// The parametric curve of the sRGB and Display P3 ICC profiles, with its s15Fixed16 parameters: g, a, b, c and d.
fn icc_curve() -> [f64; 5] {
    [2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045].map(|v: f64| (v * 65536.0).round() / 65536.0)
}

/// The curve's encode.
fn p3_encode(y: f64) -> f64 {
    let [g, a, b, c, dd] = icc_curve();
    if y < c * dd { y / c } else { (y.powf(1.0 / g) - b) / a }
}

/// A colour from sRGB to Display P3 or back (`matrix`), as a document's colours go: sRGB's textbook formulas, which are Display P3's too, with
/// 1/2.4 cut to five digits, in single precision. All of 471 colours, most of them picked beside the steps of the filter's
/// tables, come out right as fills; 1/2.4 misses 59 of them, and the profile's decode 60. Decoding in double precision has 9 of 180
/// other colours a level off, picked where the two disagree.
fn converted(matrix: &[[f32; 3]; 3], colour: [f64; 3]) -> [f64; 3] {
    // 1 / 1.055 and 0.055 / 1.055, as single precision has them
    let decode = |v: f32| if v <= 0.04045 { v / 12.92 } else { (v.mul_add(0.9478673, 0.0521327) as f64).powf(2.4f32 as f64) as f32 };
    let encode = |y: f32| if y <= 0.0031308 { 12.92 * y } else { (1.055 * (y as f64).powf(0.41667) - 0.055) as f32 };
    let l = colour.map(|v| decode(v as f32));
    matrix.map(|r| {
        let y = r[2].mul_add(l[2], r[1].mul_add(l[1], r[0] * l[0]));
        encode(y.abs()).copysign(y) as f64
    })
}

/// How far off a colour's components in Display P3 are taken to be at most, as part of them: 2^-21. The 12 of 968 untouched values that
/// weren't Xcode's (seed 90533, docs/clean-room/icon-renderer.md) all lie within a quarter of it of a step of the filter's tables.
const LAST_PLACES: f64 = 1.0 / 2097152.0;

/// How far from a step the product with the matrix can be and Xcode's still be on its other side, in parts (`p3_stop_off`): the three
/// colours known to be are 0.6, 2.0 and 2.6 parts off, of 54 drawn within 4 (seed 38113) and one background.
const PARTS: f64 = 4.0;

/// Whether what `draw` makes of a document's colour hangs on the last places of its components, or of the matrix's product (`p3_stop_off`,
/// how far `draw` is told): which side of a step they are on. A colour in Display P3 has its components as they are.
pub fn beside_a_step<T: PartialEq>(rgb: [&str; 3], in_p3: bool, draw: impl Fn([f64; 3], f64) -> T) -> bool {
    // the colours with nothing between 0 and 1 are measured
    if rgb.iter().all(|s| [0.0, 1.0].contains(&q3(s).min(1.0))) {
        return false;
    }
    let c = document_colour(rgb, in_p3);
    let drawn = draw(c, 0.0);
    [PARTS, -PARTS].iter().any(|off| draw(c, *off) != drawn) || !in_p3 && near_a_step(c, |c| draw(c, 0.0))
}

/// The same of an SVG's Display P3 colour drawn flat; `grey_image` is for Tintable, and whether its group's image is in halves there
/// (`beyond_8_bits` of any of its colours). Of 216 colours picked beside a step it names the 28 that weren't Xcode's and 186 that
/// were (seed 33143, docs/clean-room/icon-renderer.md), and by calculation 66 of 100,000 random ones.
pub fn p3_beside_a_step(p3: [f64; 3], grey_image: Option<bool>) -> bool {
    near_a_step(p3_in_srgb(p3), |c| {
        let Some(halves) = grey_image else { return filter_any(c.map(h)) };
        let g = clamp01(solid_grey(c));
        let byte = (g * 255.0).round() as u8;
        [if halves { look(&d::FILTER_B, grey_in_halves([g, g, g, 1.0])) } else { grey([byte, byte, byte, 255]) as f64 }; 3]
    })
}

/// Whether what `draw` makes of a converted colour is another one where a component is off by its last places.
fn near_a_step<T: PartialEq>(c: [f64; 3], draw: impl Fn([f64; 3]) -> T) -> bool {
    // the curve's 0.055 is taken off a rounded number, so what is left of it is as far off as that was
    let off = c.map(|v| LAST_PLACES * if v.abs() > 0.04045 { v.abs() + 0.055 } else { v.abs() });
    let drawn = draw(c);
    (1..27).any(|i| draw([0, 1, 2].map(|k| c[k] + [0.0, 1.0, -1.0][i / [1, 3, 9][k] % 3] * off[k])) != drawn)
}

/// The document's colour in Display P3 (gamma encoded), as the CPU stop colours start from.
fn doc_p3(doc_rgb: [&str; 3]) -> [f64; 3] {
    // a component over 1 counts as 1 (1.05 thrice is drawn as white is)
    converted(&d::M1, doc_rgb.map(|s| q3(s).min(1.0)))
}

/// A Display P3 colour to the stop the fill draw reads: A[M2 . B[p3]].
pub fn p3_stop(p3: [f64; 3]) -> [f64; 3] {
    p3_stop_off(p3, 0.0)
}

/// `p3_stop` with the product off by `off` times as much as rounding its three terms can come to: half a place of single precision of each. Three
/// colours of our own are up to three places below a step where Xcode's are above it, in whatever order the terms are added.
pub fn p3_stop_off(p3: [f64; 3], off: f64) -> [f64; 3] {
    let l = p3.map(|v| look(&d::FILTER_B, v));
    [0, 1, 2].map(|k| {
        let terms: f64 = (0..3).map(|i| (d::M2[k][i] as f64 * l[i]).abs()).sum();
        look(&d::FILTER_A, fdot(d::M2[k], l) + off * terms / 16777216.0)
    })
}

/// The CPU stop colour of a solid fill given the document's sRGB components as written.
#[cfg(test)]
pub fn stop(doc_rgb: [&str; 3]) -> [f64; 3] {
    p3_stop(doc_p3(doc_rgb))
}

/// An automatic gradient's two stops, top then bottom, and whether the colour is light (the gradient then runs over
/// the lower 70% of the band instead of the upper). Derived black-box from the fill draw's uniforms over 426 colours
/// (docs/clean-room/icon-renderer.md, "Automatic gradients"): in Display P3, Y' = Rec. 709 weights of the encoded
/// components, the chroma about Y' raised by 1.2, then mixed toward white by 0.2, 0.25 or 0.3 (Y' up to 0.25, 0.5,
/// 0.75); above 0.75 the colour itself is the top stop and the bottom one is that saturated colour times 0.9. The
/// colour itself goes through the solid fill's chain.
#[cfg(test)]
pub fn automatic_stops(doc_rgb: [&str; 3]) -> ([f64; 3], [f64; 3], bool) {
    automatic(doc_p3(doc_rgb), p3_stop)
}

/// An SVG gradient's stop in Display P3, from its linear light (`gradient_stop`).
pub fn stop_colour_p3(l: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|k| p3_encode(clamp01(fdot(d::M1[k], l))))
}

/// `automatic_stops` of a colour in encoded Display P3, each stop made by `stop`.
pub fn automatic(p: [f64; 3], stop: impl Fn([f64; 3]) -> [f64; 3]) -> ([f64; 3], [f64; 3], bool) {
    // In single precision, which puts greys on a step of Y' (0.5, 0.75) at its lower side.
    let p = p.map(f);
    let y = f(f(f(f(0.2126) * p[0]) + f(f(0.7152) * p[1])) + f(f(0.0722) * p[2]));
    let s = p.map(|v| y + 1.2 * (v - y));
    let base = stop(p);
    if y > 0.75 {
        return (base, stop(s.map(|v| clamp01(0.9 * v))), true);
    }
    let t = if y <= 0.25 { 0.2 } else if y <= 0.5 { 0.25 } else { 0.3 };
    (stop(s.map(|v| clamp01(v + t * (1.0 - v)))), base, false)
}

/// A texture of RGBA16F texels.
#[derive(Clone)]
pub struct HalfImage<'a> {
    pub width: usize,
    pub height: usize,
    pub data: &'a [u8],
}

impl HalfImage<'_> {
    pub fn px(&self, x: usize, y: usize) -> [f64; 4] {
        let o = (y * self.width + x) * 8;
        [0, 1, 2, 3].map(|i| half_to_f64(u16::from_le_bytes([self.data[o + 2 * i], self.data[o + 2 * i + 1]])))
    }
}

/// What a rim adds `t` pixels into its band, for its strength there: both ends are anti-aliased on how far `t` steps to the pixel's neighbours
/// in its 2x2 block (factor 1.2, as the glow's), and between them it falls off.
fn rim_light(t: f64, step: f64, ang: f64, amp: f64, p: RimParams) -> f64 {
    let slope = h(h(1.2) / if step > 0.0 { step } else { 1.0 });
    let inner = h(clamp01(0.5 + h(t * slope)));
    let outer = h(clamp01(0.5 + h(h(p.width - t) * slope)));
    let left = h(1.0 - clamp01(h(t * f(1.0 / p.width))));
    let fall = h(h(1.0 - h(p.decay)) + h(p.decay) * left);
    h(h(h(inner * outer) * h(fall * ang)) * h(amp))
}

/// How far down the fill's band a row is, a half: the band is a canvas's eight tenths from a tenth down, and the row's place in it is worked out
/// in 32 bits from the bottom up. Every other order of the steps we tried puts rows half-way between two halves on the wrong one: this gives
/// 819 rows of a 1,024-pixel canvas and 1,157 of the five macOS canvases down to 52 as Xcode's images have them.
fn band(y: usize, canvas: usize) -> f64 {
    let up = f(1.0 - (y as f64 + 0.5) / canvas as f64);
    h(f(f(f(0.9) - up) / f(0.8)))
}

/// The other texel of a field texel's quad on one axis: the quads are the canvas's, and the field starts a texel before it.
/// Where the picture has a margin (`Glass::margin`) they are the field's own.
pub fn partner(i: usize, margin: bool) -> usize {
    if margin { i ^ 1 } else if i % 2 == 1 { i + 1 } else { i.saturating_sub(1) }
}

/// The widest step a rim's ends are smoothed over, in pixels. (Of 1.5, 2, 2.5, 3, 4, 5, 6, 8 and 12, 2 leaves by far the fewest pixels of two sheets of squares in
/// several layers more than a level off on each of the canvases of 208, 104, 52 and 28, where a rim starts at the edge or next to it.)
const STEP: f64 = 2.0;

/// The layer's distance field: RGBA16F (iOS, and macOS canvases of 412 and 824) or RGB10A2 (smaller macOS canvases).
#[derive(Clone)]
pub enum Field<'a> {
    Half(HalfImage<'a>),
    /// `derived`'s: what `across` gives is in A.
    Derived(HalfImage<'a>),
    Rgb10 { width: usize, data: &'a [u8] },
}

impl Field<'_> {
    fn width(&self) -> usize {
        match self {
            Field::Half(i) | Field::Derived(i) => i.width,
            Field::Rgb10 { width, .. } => *width,
        }
    }

    /// (R, G, B) at a texel.
    fn rgb(&self, x: usize, y: usize) -> [f64; 3] {
        match self {
            Field::Half(i) => {
                let p = i.px(x, y);
                [p[0], p[1], p[2]]
            }
            Field::Derived(i) => {
                let p = i.px(x, y);
                [0, 1, 2].map(|k| crate::derived::stored(p[k], i.width))
            }
            Field::Rgb10 { width, data } => {
                let o = (y * width + x) * 4;
                let w = u32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]);
                [(w & 1023) as f64 / 1023.0, ((w >> 10) & 1023) as f64 / 1023.0, ((w >> 20) & 1023) as f64 / 1023.0]
            }
        }
    }

    /// How far R steps to the other texels of a texel's 2 x 2 quad, across and down.
    fn across(&self, x: usize, y: usize) -> f64 {
        match self {
            Field::Derived(i) => i.px(x, y)[3],
            _ => {
                let last = self.width() - 1;
                let r = |x: usize, y: usize| self.rgb(x.min(last), y.min(last))[0];
                (r(partner(x, false), y) - r(x, y)).abs() + (r(x, partner(y, false)) - r(x, y)).abs()
            }
        }
    }

    /// `across` in the field of the texel's own layer, where the texels here have another's beside it.
    fn across_alone(&self, x: usize, y: usize) -> f64 {
        match self {
            Field::Derived(i) => {
                let at = (i.width * i.height * 4 + y * i.width + x) * 2;
                i.data.get(at..at + 2).map_or_else(|| self.across(x, y), |b| half_to_f64(u16::from_le_bytes([b[0], b[1]])))
            }
            _ => self.across(x, y),
        }
    }

    /// How far `of` R steps to the same two texels, each step and their sum a half: `STEP` at most, as beside a lower layer's texel; none for a
    /// lower layer's own beside an upper one's, whose layer's steps (A) the texels here don't give any more.
    fn steps(&self, x: usize, y: usize, margin: bool, of: impl Fn(f64) -> f64) -> Option<f64> {
        let last = self.width() - 1;
        let r = |x: usize, y: usize| self.rgb(x.min(last), y.min(last))[0];
        let (here, right, below) = (r(x, y), r(partner(x, margin), y), r(x, partner(y, margin)));
        let own = h((right - here).abs() + (below - here).abs()) == h(self.across(x, y));
        own.then(|| h(h((of(right) - of(here)).abs()) + h((of(below) - of(here)).abs())).min(STEP))
    }
}

/// A captured per-size table: sparse (x, y, half) entries over a w x h texture (`data/glass/*.bin`, "GLS1").
pub struct Table {
    pub width: usize,
    pub height: usize,
    pub values: Vec<u16>,
    /// mask tables: the opaque canvas rect (x, y, size).
    pub canvas: Option<(usize, usize, usize)>,
}

impl Table {
    pub fn parse(bytes: &[u8], with_canvas: bool) -> Table {
        assert_eq!(&bytes[..4], b"GLS1");
        let u16_at = |o: usize| u16::from_le_bytes([bytes[o], bytes[o + 1]]) as usize;
        let (w, hgt) = (u16_at(4), u16_at(6));
        let n = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
        let mut o = 12;
        let canvas = with_canvas.then(|| {
            let c = (u16_at(o), u16_at(o + 2), u16_at(o + 4));
            o += 6;
            c
        });
        let mut values = vec![0u16; w * hgt];
        for _ in 0..n {
            let (x, y, v) = (u16_at(o), u16_at(o + 2), u16_at(o + 4) as u16);
            values[y * w + x] = v;
            o += 6;
        }
        Table { width: w, height: hgt, values, canvas }
    }

    pub fn at(&self, x: usize, y: usize) -> f64 {
        half_to_f64(self.values[y * self.width + x])
    }

    /// The mask's value: 1 inside the canvas rect but for the stored partial pixels, 0 outside.
    pub fn mask_at(&self, x: usize, y: usize) -> f64 {
        let v = self.values[y * self.width + x];
        if v != 0 {
            return half_to_f64(v);
        }
        let (ox, oy, s) = self.canvas.expect("a mask table");
        let on = x >= ox && x < ox + s && y >= oy && y < oy + s;
        // beyond the partly covered pixels of its row, towards the nearer side, lies what the corner leaves out
        let row = &self.values[y * self.width..][..self.width];
        let beyond = if 2 * x < 2 * ox + s { row[x..ox + s / 2].iter().any(|v| *v != 0) } else { row[ox + s / 2..=x].iter().any(|v| *v != 0) };
        if on && !beyond { 1.0 } else { 0.0 }
    }
}

macro_rules! table {
    ($name:literal) => {
        include_bytes!(concat!("../data/glass/", $name, ".bin"))
    };
}

/// The captured macOS tables for one output size.
pub struct MacTables {
    pub rims: [Table; 3],
    /// The rounds' captured source fields (every size); exact where the alpha tables are not.
    pub fields: Option<IosFields>,
    pub mask: Table,
    pub shadow: Table,
}

/// Half the line's width in pixels at 1024.
const LINE_HALF: f64 = 1.33458;

fn mask_size(b: &[u8]) -> usize {
    Table::parse(b, true).canvas.unwrap().2
}

impl MacTables {
    /// The tables of the macOS output size `out` (32 to 1024), an image for `points` points: that of 1024 pixels for 512 points has the line of 512 pixels. Those of 32 are not captures: they are worked out from Xcode's images of six icons of our
    /// own of one plain fill each (docs/clean-room/icon-renderer.md, "macOS"), its three rounds as one.
    pub fn of(out: usize, points: usize) -> MacTables {
        if out == 32 {
            let none = || RimField { width: 28, values: vec![[0; 4]; 28 * 28] };
            let empty = || Table { width: 28, height: 28, values: vec![0; 28 * 28], canvas: None };
            return MacTables {
                rims: [empty(), empty(), empty()],
                fields: Some(IosFields { rounds: [RimField::parse(table!("mac-rim-32-fields")), none(), none()], hairline: None, line: Some(edge_line(28, LINE_HALF, 0.15)), mac_weights: Some([1.0; 3]) }),
                mask: Table::parse(table!("mac-mask-32"), true),
                shadow: Table::parse(table!("mac-shadow-32"), false),
            };
        }
        let (rims, mask, shadow): (&[&[u8]; 3], &[u8], &[u8]) = match out {
            64 => (&[table!("mac-rim-64-r1"), table!("mac-rim-64-r2"), table!("mac-rim-64-r3")], table!("mac-mask-64"), table!("mac-shadow-64")),
            128 => (&[table!("mac-rim-128-r1"), table!("mac-rim-128-r2"), table!("mac-rim-128-r3")], table!("mac-mask-128"), table!("mac-shadow-128")),
            256 => (&[table!("mac-rim-224-r1"), table!("mac-rim-224-r2"), table!("mac-rim-224-r3")], table!("mac-mask-256"), table!("mac-shadow-256")),
            512 => (&[table!("mac-rim-416-r1"), table!("mac-rim-416-r2"), table!("mac-rim-416-r3")], table!("mac-mask-512"), table!("mac-shadow-512")),
            1024 => (&[table!("mac-rim-832-r1"), table!("mac-rim-832-r2"), table!("mac-rim-832-r3")], table!("mac-mask-1024"), table!("mac-shadow-1024")),
            _ => panic!("no macOS tables for {out}"),
        };
        let fields: Option<[&[u8]; 3]> = match out {
            64 => Some([table!("mac-rim-64-r1-fields"), table!("mac-rim-64-r2-fields"), table!("mac-rim-64-r3-fields")]),
            128 => Some([table!("mac-rim-128-r1-fields"), table!("mac-rim-128-r2-fields"), table!("mac-rim-128-r3-fields")]),
            256 => Some([table!("mac-rim-224-r1-fields"), table!("mac-rim-224-r2-fields"), table!("mac-rim-224-r3-fields")]),
            512 => Some([table!("mac-rim-416-r1-fields"), table!("mac-rim-416-r2-fields"), table!("mac-rim-416-r3-fields")]),
            1024 => Some([table!("mac-rim-832-r1-fields"), table!("mac-rim-832-r2-fields"), table!("mac-rim-832-r3-fields")]),
            _ => None,
        };
        let weights = if out <= 128 { [0.5, 0.3, 0.06] } else { [0.6, 0.4, 0.08] };
        let fields = fields.map(|f| IosFields { rounds: [RimField::parse(f[0]), RimField::parse(f[1]), RimField::parse(f[2])], hairline: None, line: Some(edge_line(mask_size(mask), LINE_HALF * match (out, points) { (512, _) | (1024, 512) => 2.0, (256, _) => 1.5, _ => 1.0 }, 0.15)), mac_weights: Some(weights.map(h)) });
        MacTables {
            rims: [Table::parse(rims[0], false), Table::parse(rims[1], false), Table::parse(rims[2], false)],
            fields,
            mask: Table::parse(mask, true),
            shadow: Table::parse(shadow, false),
        }
    }
}

/// A captured canvas-rim round's source: the premultiplied colour and alpha Xcode draws it from (its colour2 scratch
/// target after the alpha effect), sparse over the canvas. The same three fields serve Any and Dark (byte-identical captures);
/// only the rounds' weights differ. Stored as `data/glass/ios-rim-1024-r{1,2,3}.bin`: a u32 size, then an LZFSE stream of
/// "GLS2", u16 w, u16 h, u32 n and n entries (u16 x, u16 y, u16 r, g, b, a as halves).
pub struct RimField {
    width: usize,
    values: Vec<[u16; 4]>,
}

impl RimField {
    pub fn parse(bytes: &[u8]) -> RimField {
        let size = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
        let raw = lzfse::decode(&bytes[4..], size).expect("a GLS2 rim field");
        assert_eq!(&raw[..4], b"GLS2");
        let u16_at = |o: usize| u16::from_le_bytes([raw[o], raw[o + 1]]);
        let (w, hgt) = (u16_at(4) as usize, u16_at(6) as usize);
        let n = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
        let mut values = vec![[0u16; 4]; w * hgt];
        for i in 0..n {
            let o = 12 + i * 12;
            let (x, y) = (u16_at(o) as usize, u16_at(o + 2) as usize);
            values[y * w + x] = [u16_at(o + 4), u16_at(o + 6), u16_at(o + 8), u16_at(o + 10)];
        }
        RimField { width: w, values }
    }

    /// The source's premultiplied (r, g, b, a) at a pixel, None where it draws nothing.
    pub fn at(&self, x: usize, y: usize) -> Option<[f64; 4]> {
        let v = self.values[y * self.width + x];
        (v != [0; 4]).then(|| v.map(half_to_f64))
    }
}

/// Three canvas-rim rounds from their captured source fields: two lit rims over 1.1 white and the white rim, drawn in the pass
/// before the filter (iOS at 1024; macOS at its 832 texture).
pub struct IosFields {
    pub rounds: [RimField; 3],
    /// iOS: the hairline Xcode draws along the squircle edge over a dark fill (Any) and in Dark, in the
    /// pass after the rounds: a white source with alpha 0.15 on the edge row, 0.0392 on the next, a ramp round the corners, blended at
    /// weight 1 like a round (every straight-edge pixel of Visor's capture exact; 201 corner pixels of 329k a half ulp off).
    pub hairline: Option<RimField>,
    /// macOS: the same line's alpha at each pixel of the canvas.
    pub line: Option<Vec<f64>>,
    /// macOS: the rounds' weights K per size (0.5, 0.3, 0.06 at the 64 and 128 textures; 0.6, 0.4, 0.08 above): the first two
    /// fitted exactly on the replay pairs of each round, the third at 64 likewise and above by the composite score (0.06 loses
    /// 4,000 pixels there); None on iOS, where they follow the appearance.
    pub mac_weights: Option<[f64; 3]>,
}

impl IosFields {
    pub fn load() -> IosFields {
        IosFields { rounds: [RimField::parse(table!("ios-rim-1024-r1")), RimField::parse(table!("ios-rim-1024-r2")), RimField::parse(table!("ios-rim-1024-r3"))], hairline: Some(RimField::parse(table!("ios-hairline-1024"))), line: None, mac_weights: None }
    }

    /// The rounds' weights K: Any 0.6, 0.4, 0.08; Dark 0.4, 0.25, 0.05 (as halves).
    fn weights(appearance: Appearance) -> [f64; 3] {
        match appearance {
            Appearance::Dark => [0.4, 0.25, 0.05],
            _ => [0.6, 0.4, 0.08],
        }
        .map(h)
    }
}

/// The layer rims' band in canvas pixels, from the rim draws' uniform block.
#[derive(Clone, Copy)]
pub struct RimParams {
    /// Band width and start in pixels of the canvas.
    pub width: f64,
    pub start: f64,
    /// The decay over the band (0.8 for outputs of 512 and up, 0 below).
    pub decay: f64,
    /// Amplitude factors of the rim light (0.3) and rim (0.08).
    pub light: f64,
    pub rim: f64,
}

impl RimParams {
    /// iOS at 1024, and macOS 1024 and 512: 12 units wide from 6 units in, decay 0.8.
    pub fn standard(canvas: usize) -> RimParams {
        let u = canvas as f64 / 1024.0;
        RimParams { width: 12.0 * u, start: 6.0 * u, decay: 0.8, light: 1.0, rim: 1.0 }
    }

    /// iOS over a white fill in Any: 0.2 and 0.04, where they are 0.3 and 0.08.
    pub fn over_white(canvas: usize) -> RimParams {
        RimParams { light: 0.2 / 0.3, rim: 0.5, ..RimParams::standard(canvas) }
    }

    /// The macOS canvases' values as captured (28, 52, 104, 208, 412, 824).
    pub fn mac(canvas: usize) -> RimParams {
        match canvas {
            824 | 412 => RimParams::standard(canvas),
            208 => RimParams { width: 2.4375, start: 0.0, decay: 0.0, light: 0.6, rim: 0.625 },
            104 => RimParams { width: 1.0156, start: 0.20312, decay: 0.0, light: 0.2 / 0.3, rim: 0.625 },
            52 => RimParams { width: 0.50781, start: 0.10156, decay: 0.0, light: 0.2 / 0.3, rim: 0.625 },
            28 => RimParams { width: 0.27344, start: 0.082031, decay: 0.0, light: 0.2 / 0.3, rim: 0.375 },
            _ => panic!("no macOS rim parameters for a {canvas} canvas"),
        }
    }
}

/// The part of the hairline's alpha that the captured half doesn't have, where a pixel shows it: the pixel's distances from the nearest two
/// edges, the smaller first, its captured alpha, and what is missing, in 32nds of that half's last place. One minus the alpha is rounded to a
/// half from the whole alpha, so at these places the missing part decides. A place whose captured alpha is another has none. The values are
/// measured, not calculated: each is the middle of the range that gives Xcode's pixels in 39 icons over 15 dark backgrounds, over ten
/// white ones and over the system's dark (docs/clean-room/icon-renderer.md, "The edge's line").
const HAIRLINE_REST: [(usize, usize, u16, i8); 40] = [
    (0, 242, 0x2DF5, 13), (1, 274, 0x2FFC, -8), (1, 275, 0x2F9C, -8), (1, 282, 0x2CD4, 8), (1, 284, 0x2C24, 8),
    (2, 211, 0x2C51, 12), (3, 202, 0x2CFC, -8), (3, 228, 0x3076, -8), (4, 197, 0x30AE, -4), (4, 213, 0x30C2, 8),
    (4, 215, 0x303B, -12), (4, 216, 0x2F9C, -8), (7, 176, 0x2C1C, -8), (7, 179, 0x30C2, 8), (8, 173, 0x301E, -8),
    (11, 170, 0x2D23, 13), (12, 155, 0x28A8, 8), (13, 161, 0x2FAC, -8), (15, 154, 0x2FAC, -8), (24, 125, 0x304E, -8),
    (24, 129, 0x30BE, -8), (32, 114, 0x2E8B, 14), (33, 108, 0x3012, 8), (35, 105, 0x3086, -11), (36, 107, 0x2F74, 8),
    (41, 96, 0x308E, -8), (41, 99, 0x3062, 8), (44, 96, 0x2808, 8), (47, 88, 0x30A2, 8), (48, 90, 0x2DD7, 13),
    (49, 89, 0x2C15, 12), (54, 79, 0x2EC7, 14), (54, 82, 0x308A, 8), (55, 82, 0x28A8, 8), (59, 74, 0x30AE, -4),
    (63, 72, 0x30A6, -8), (64, 68, 0x2D41, 13), (65, 70, 0x308A, 8), (66, 66, 0x2D64, 8), (67, 68, 0x307E, -8),
];

/// The hairline's alpha at a pixel of the 1024 canvas, None where it draws nothing. Its colour is white, times the alpha.
fn hairline_strength(line: &RimField, x: usize, y: usize) -> Option<f64> {
    let alpha = line.at(x, y)?[3];
    let (u, v) = (x.min(1023 - x), y.min(1023 - y));
    let rest = HAIRLINE_REST.iter().find(|t| (t.0, t.1) == (u.min(v), u.max(v)) && half_to_f64(t.2) == alpha);
    Some(rest.map_or(alpha, |t| alpha + t.3 as f64 / 32.0 * (half_to_f64(t.2 + 1) - alpha)))
}

/// How much of its alpha the hairline has in black, over a white fill (0.12 of 0.15 on the edge's row), as a half.
const WHITE_HAIRLINE: f64 = 0.8;

/// The colour of the first two canvas rims, about 1.1: with it 78% of the captured values are the alpha times this, dithered.
const RIM_WHITE: f64 = 1125.0 / 1024.0;

/// How the canvas rims are drawn.
#[derive(Clone)]
pub enum CanvasRims<'a> {
    /// iOS: two rounds over 1.1 white from the ring geometry, and a white rim after the filter (the geometric model, 68% exact).
    Ios,
    /// iOS at 1024: the three rounds from their captured source fields, exact: one = H(1 - a K), out = H(one c + H(src K)).
    Fields(&'a IosFields),
    /// macOS: three captured rounds (the third the white rim), before the filter.
    Tables(&'a [Table; 3]),
}

/// How the body's per-row weight k is found.
#[derive(Clone, Copy)]
pub enum BodyWeight {
    /// The rows measured on the 1024 iOS disc document (exact for that document only).
    Measured,
    /// The rule: k = smoothstep(y), y = mix(mix(1, 1 - v, t), mix(1 - 0.8 v, 0.61, t), e), v the group's translucency (0 when
    /// disabled: an opaque body), t the row's position over the layer's own bounds (not rounded to pixels) measured in field
    /// texels: t = (y + 1.5 - y0 FW/1024) / (h FW/1024), FW = canvas + 2, and e = clamp(1 - d/25.8) by the layer's edge
    /// (measured over translucencies 0.07 to 1.0).
    Formula { translucency: f64, y0_doc: f64, h_doc: f64 },
}

/// The appearance drawn: Any (light), Dark or Tintable.
#[derive(Clone, Copy, PartialEq)]
pub enum Appearance {
    Any,
    Dark,
    Tintable,
}

/// A colour with a layer-colour shadow's texel over it, its colour not times its alpha. The alpha is taken away as a neutral
/// shadow's is, by 1024ths, and the colour given back, times the alpha's share and added in one step: a white layer's shadow
/// (Overcast) is what the first step rounds off.
fn cast(c: [f64; 3], t: [f64; 4], opacity: f64) -> [f64; 3] {
    let share = h(0.5 * opacity) * t[3];
    let q = (f(share) * 1024.0).round_ties_even() / 1024.0;
    [0, 1, 2].map(|j| h(h(c[j] - q) + t[j] * h(share)))
}

/// The inputs of the one-layer glass composite of one canvas.
#[derive(Clone)]
pub struct Glass<'a> {
    pub appearance: Appearance,
    pub body: BodyWeight,
    /// The group's shadow opacity (0.5 when the document sets none): the shadow draw subtracts round(1024 F(H(0.1 o) H(a/255)))/1024.
    pub shadow_opacity: f64,
    /// The group's opacity, by which its shadow, its image and its light are each taken before they are laid over what is below.
    pub opacity: f64,
    /// The group's blend mode (`blended`), in which its image is laid over what is below.
    pub blend: u32,
    /// Dark: a light layer takes the fill colour as its body (actool.md); false keeps the raster's colour.
    pub dark_takes_fill: bool,
    /// Whether a fourth canvas-rim round draws the light hairline, before the filter: Dark's own, and over a dark fill of the
    /// document's.
    pub dark_fill: bool,
    /// Over a white fill of the document's: that round draws the hairline in black, at `WHITE_HAIRLINE`.
    pub white_fill: bool,
    /// The canvas size S (the icon body) and the render target's size (S on iOS, S + 4..16 on macOS).
    pub canvas: usize,
    pub tex: usize,
    pub layer: HalfImage<'a>,
    /// The same without the pictures that hide nothing of the icon's hairline, where it has any.
    pub cover: Option<HalfImage<'a>>,
    /// The layer rect's origin on the target.
    pub layer_origin: (usize, usize),
    /// The distance field of the topmost layer at each texel, S + 2 texels: R = 0.5 + d/409.6 (d in 1024-unit canvas space), G, B the normal.
    pub field: Field<'a>,
    /// The shadow mask, R8, S x S (unread at opacity 0).
    pub shadow: &'a [u8],
    /// A layer-colour shadow's RGBA texels, S x S, the colour not times its alpha, drawn instead of `shadow`:
    /// c - 0.5 o a (1 - rgb), the same darkening a neutral shadow makes with black at 0.1 o (white casts none).
    pub colour_shadow: Option<&'a [[f64; 4]]>,
    /// The fill's CPU stop colour (an automatic gradient's top stop).
    pub stops: [f64; 3],
    /// A gradient's bottom stop, and how it runs.
    pub gradient: Option<([f64; 3], Ramp)>,
    /// Whether Dark's fill is the document's own, drawn as Any's is, and not the system's.
    pub own_dark: bool,
    /// The group's layers have glass off: the composite draws their raster as an image (premultiplied source-over) after
    /// the shadow, with no body, glow or layer rims.
    pub flat: bool,
    /// The group's specular: without it the layers have no rims.
    pub specular: bool,
    /// How far the fill's noise is moved, up and to the left: a pixel where a group's glass blurs what is below it.
    pub margin: usize,
    /// What lies below it, blurred: what its glass lets through, and whether the 2x2 blocks of its mask begin at an odd pixel, across and down.
    pub backdrop: Option<(std::rc::Rc<Vec<[f64; 3]>>, [bool; 2])>,
    /// The layer or group under this one, whose result this one draws over in place of the fill; its canvas rims are not drawn.
    pub below: Option<Box<Glass<'a>>>,
    pub rim: RimParams,
    pub canvas_rims: CanvasRims<'a>,
}

/// k(t) over the layer's height from the 1024 document's rows (nearest sample); the cubic outside the sampled range.
fn k_of_t(t: f64) -> f64 {
    let first = d::BODY_K_FIRST_ROW as f64;
    let row = t * 600.0 + 212.0 - 0.5;
    let i = (row - first).round();
    if i < 0.0 || i as usize >= d::BODY_K.len() {
        return h(1.0 - 0.27 * t * t * (1.0 - 0.2 * t));
    }
    half_to_f64(d::BODY_K[i as usize])
}

/// The body's edge falloff for distance `dd` (1024 units) and normal y `ny`: the measured table where it has a cell, else the fit.
fn edge_falloff(dd: f64, ny: f64) -> f64 {
    if dd > 0.0 && dd < 28.0 {
        let key = ((dd * 4.0).round() as i16, (ny * 20.0).round() as i8);
        if let Some(cell) = d::EDGE_TABLE.iter().find(|c| (c.0, c.1) == key) {
            return cell.2 as f64;
        }
    }
    let r = (1.0 - dd / 27.0).max(0.0);
    1.0 - r * (0.1139 + 0.0564 * ny - 0.0492 * ny * ny) - r * r * (0.0754 - 0.0513 * ny + 0.0175 * ny * ny)
}

/// Corner-local coordinates (1024-unit space) and the one-pixel shift of the mirrored sides.
fn corner(xx: f64, yy: f64) -> (f64, f64, f64, f64) {
    let cx = if xx < 512.0 { xx } else { 1024.0 - xx };
    let cy = if yy < 512.0 { yy } else { 1024.0 - yy };
    (cx, cy, if xx < 512.0 { 0.0 } else { 1.0 }, if yy < 512.0 { 0.0 } else { 1.0 })
}

/// Distance from (xx, yy) to the canvas ring's outer edge; negative in the cut corners.
fn canvas_edge_distance(xx: f64, yy: f64) -> f64 {
    let mut dist = xx.min(yy).min(1024.0 - xx).min(1024.0 - yy);
    let (cx, cy, sx, sy) = corner(xx, yy);
    if cx < 130.0 && cy < 130.0 {
        let (ix, iy) = (cx as usize, cy as usize);
        let b = &d::RING_BOUNDARY;
        let inside = cx >= b[iy] as f64 + sx && cy >= b[ix] as f64 + sy;
        let mut dc = f64::INFINITY;
        for r in 0..130 {
            let (bx, by) = (b[r] as f64, r as f64 + 0.5);
            dc = dc.min(((cx - bx).powi(2) + (cy - by).powi(2)).sqrt());
            dc = dc.min(((cx - by).powi(2) + (cy - bx).powi(2)).sqrt());
        }
        dist = dist.min(if inside { dc } else { -dc });
    }
    dist
}

/// 1 at the ring's outer edge, 0 at its inner edge (21.75 units in; the measured inner curve near the corners).
fn ring_band(xx: f64, yy: f64) -> f64 {
    if canvas_edge_distance(xx, yy) < 0.0 {
        return 0.0;
    }
    let (cx, cy, _, _) = corner(xx, yy);
    let mut din = 21.75 - cx.min(cy);
    if cx < 420.0 && cy < 420.0 {
        let inner = |row: usize| d::RING_INNER.iter().find(|c| c.0 as usize == row).map(|c| c.1 as f64);
        let mut cand = f64::INFINITY;
        if let Some(rx) = inner(cy as usize) {
            cand = cand.min(rx - cx);
        }
        if let Some(ry) = inner(cx as usize) {
            cand = cand.min(ry - cy);
        }
        if cand.is_finite() {
            din = cand;
        }
    }
    clamp01(din / 21.75)
}

/// The icon's outline near a corner, in 1024ths of the canvas: how far its point lies from the corner along both sides together (x + y),
/// at every ninth of x - y from 0, the last at 300, a natural cubic spline between. Fitted to the edges of the macOS masks of three sizes and
/// to the iPhone's line, which agree on it to a thousandth of a pixel's cover (docs/clean-room/icon-renderer.md, "macOS").
const OUTLINE: [f64; 34] = [
    134.8028, 134.8981, 135.2048, 135.7496, 136.5549, 137.6380, 139.0138, 140.6952, 142.6930, 145.0165, 147.6743, 150.6744, 154.0236,
    157.7282, 161.7942, 166.2264, 171.0288, 176.2033, 181.7502, 187.6667, 193.9467, 200.5781, 207.5444, 214.8203, 222.3739, 230.1654,
    238.1477, 246.2720, 254.4907, 262.7717, 271.1044, 279.5157, 288.0969, 299.9545,
];

/// How much larger than it is the distance to that outline comes out in Xcode's line, by |x - y| in 15ths of 300.
const OUTLINE_STRETCH: [f64; 15] = [
    0.00088, 0.00098, 0.00131, 0.00289, 0.00557, 0.00910, 0.01329, 0.01723, 0.01975, 0.01995, 0.01653, 0.01060, 0.00255, -0.00062,
    0.00000,
];

/// The outline of `OUTLINE` as points half a 1024th apart, from the diagonal to where it meets the side, then the side's middle: (x, y) with x >= y.
fn outline() -> Vec<[f64; 2]> {
    // the spline over the values mirrored at 0, by its second derivatives (Thomas's algorithm)
    let at = |i: usize| if i + 1 == OUTLINE.len() { 300.0 } else { 9.0 * i as f64 };
    let n = OUTLINE.len();
    let (mut diagonal, mut right) = (vec![1.0; n], vec![0.0; n]);
    // at 0 both neighbours are the next value
    diagonal[0] = 4.0 * at(1);
    right[0] = 12.0 * (OUTLINE[1] - OUTLINE[0]) / at(1);
    let above = |i: usize| if i == 0 { 2.0 * at(1) } else if i + 1 < n { at(i + 1) - at(i) } else { 0.0 };
    for i in 1..n {
        let below = if i + 1 < n { at(i) - at(i - 1) } else { 0.0 };
        if i + 1 < n {
            diagonal[i] = 2.0 * (at(i + 1) - at(i - 1));
            right[i] = 6.0 * ((OUTLINE[i + 1] - OUTLINE[i]) / above(i) - (OUTLINE[i] - OUTLINE[i - 1]) / below);
        }
        let k = below / diagonal[i - 1];
        diagonal[i] -= k * above(i - 1);
        right[i] -= k * right[i - 1];
    }
    let mut second = vec![0.0; n];
    for i in (0..n).rev() {
        second[i] = (right[i] - if i + 1 < n { above(i) * second[i + 1] } else { 0.0 }) / diagonal[i];
    }
    (0..=600)
        .map(|k| {
            let u = k as f64 / 2.0;
            let i = ((u / 9.0) as usize).min(n - 2);
            let (step, a, b) = (at(i + 1) - at(i), at(i + 1) - u, u - at(i));
            let v = (second[i] * a * a * a + second[i + 1] * b * b * b) / (6.0 * step) + (OUTLINE[i] / step - second[i] * step / 6.0) * a + (OUTLINE[i + 1] / step - second[i + 1] * step / 6.0) * b;
            let v = v.max(u);
            [(v + u) / 2.0, (v - u) / 2.0]
        })
        // and on along the side, which is nearer than where it starts to a pixel of a small canvas past there
        .chain([[512.0, 0.0]])
        .collect()
}

/// The line along the outline of a canvas of `size`, `half` pixels to each side of it: each pixel's alpha, 0.15 where it is covered. The edge
/// is soft over what the distance changes by over the pixel's 2 x 2 block, as a stroke's is.
fn edge_line(size: usize, half: f64, strength: f64) -> Vec<f64> {
    let outline = outline();
    let unit = 1024.0 / size as f64;
    let away = |x: usize, y: usize| {
        let side = |v: usize| (v.min(size - 1 - v) as f64 + 0.5) * unit;
        let (x, y) = (side(x), side(y));
        let (x, y) = (x.max(y), x.min(y));
        if x - y >= 300.0 {
            return y / unit;
        }
        let near = outline
            .windows(2)
            .map(|w| {
                let (e, q) = ([w[1][0] - w[0][0], w[1][1] - w[0][1]], [x - w[0][0], y - w[0][1]]);
                let t = clamp01((q[0] * e[0] + q[1] * e[1]) / (e[0] * e[0] + e[1] * e[1]));
                (q[0] - t * e[0]).hypot(q[1] - t * e[1])
            })
            .fold(f64::INFINITY, f64::min);
        let at = (x - y) / 20.0;
        let (i, t) = (at as usize, at.fract());
        let stretch = |i: usize| OUTLINE_STRETCH.get(i).copied().unwrap_or(0.0);
        near / unit * (1.0 + stretch(i) * (1.0 - t) + stretch(i + 1) * t)
    };
    let mut out = vec![0.0; size * size];
    for y in 0..size {
        for x in 0..size {
            let fold = |v: usize| (v.min(size - 1 - v) as f64 + 0.5) * unit;
            let (a, b) = (fold(x).max(fold(y)), fold(x).min(fold(y)));
            // far from the outline by its height above or below the pixel
            let u = a - b;
            let far = if u >= 300.0 { b } else { let p = outline[(2.0 * u).round() as usize]; (a + b - p[0] - p[1]).abs() / std::f64::consts::SQRT_2 };
            if far > 5.0 * unit {
                continue;
            }
            let here = away(x, y);
            let soft = (away(x ^ 1, y) - here).abs() + (away(x, y ^ 1) - here).abs();
            let t = clamp01(0.5 + (half - here) / soft);
            out[y * size + x] = strength * t * t * (3.0 - 2.0 * t);
        }
    }
    out
}

/// Dark's white hairline along the icon mask: the measured top-left corner, mirrored; 0.1508 / 0.0392 on the straight edges.
fn hairline_alpha(u: f64, v: f64) -> f64 {
    let (cx, cy, _, _) = corner(u, v);
    let (ix, iy) = (cx as u16, cy as u16);
    if ix < 320 && iy < 320 {
        d::DARK_HAIRLINE.iter().filter(|c| (c.0, c.1) == (iy, ix) || (c.0, c.1) == (ix, iy)).map(|c| c.2 as f64).fold(0.0, f64::max)
    } else {
        match ix.min(iy) {
            0 => 0.1508,
            1 => 0.0392,
            _ => 0.0,
        }
    }
}

/// The body's weight a share `t` down its layer where the field holds `rf`, inside the edge.
fn body_weight(translucency: f64, t: f64, rf: f64) -> f64 {
    let inside = mix(1.0, h(1.0 - translucency), t);
    let rim = mix(h(1.0 - 0.8 * translucency), h(0.61), t);
    // the edge fades over 25.8 units: a mix from the rim's to the inside's, never the other way about, which
    // rounds differently: rows of Visor's 250 to 490 pixels off are exact with this
    let d = h(h(rf - 0.5) * FIELD_SCALE);
    let y = clamp01(mix(rim, inside, clamp01(h(d / 25.8))));
    h(h(y * y) * h(3.0 - 2.0 * y))
}

impl Glass<'_> {
    /// The composite at target pixel (x, y) of the canvas before the colour filter; None off the canvas.
    pub fn composite(&self, x: usize, y: usize) -> Option<[f64; 3]> {
        if x >= self.canvas || y >= self.canvas {
            return None;
        }
        let c = self.rims(x, y, self.groups(x, y));
        // the icon's own hairline shows where its layers leave it bare
        let bare = self.bare(x, y);
        Some(if bare == 1.0 { self.hairline(x, y, c) } else if bare == 0.0 { c } else { let l = self.hairline(x, y, c); [0, 1, 2].map(|j| h(mix(c[j], l[j], bare))) })
    }

    /// The icon's fill alone, dithered.
    pub fn fill(&self, x: usize, y: usize) -> [f64; 3] {
        let n = noise(x + self.margin, y + self.margin);
        match self.appearance {
            Appearance::Any | Appearance::Dark if self.appearance == Appearance::Any || self.own_dark => match self.gradient {
                None => [0, 1, 2].map(|j| dith(self.stops[j], n[j], 1.0)),
                // the uniforms map the band (`band`, as Dark's ramp) to 1.4287 u, or 1.4287 u - 0.4285 for a
                // light colour: the top stop to 70% down, or from 30% down to the bottom. With u and t halves and
                // `mix`, the fill beside the glyph is Xcode's at every pixel of eleven of our twelve documents
                // two colours run over the band as Dark's do, whichever way the document turns them (nine directions of one)
                Some((bottom, ramp)) => {
                    let u = band(y, self.canvas);
                    let t = clamp01(match ramp {
                        Ramp::Automatic { light } => h(h(1.4287109375) * u - if light { h(0.428466796875) } else { 0.0 }),
                        Ramp::Even => u,
                    });
                    [0, 1, 2].map(|j| dith(mix(h(self.stops[j]), h(bottom[j]), t), n[j], 1.0))
                }
            },
            // Dark: a vertical grey gradient 0.1921 -> 0.078 down the `band`, then the dither (the
            // ramp pinned on the disc's Dark replay: 628 of its 686 pinned rows, against 587 with 102.5 and 819.1)
            Appearance::Any | Appearance::Dark => {
                let t = clamp01(band(y, self.canvas));
                let g = mix(h(0.1921), h(0.078), t);
                [0, 1, 2].map(|j| dith(g, n[j], 1.0))
            }
            Appearance::Tintable => [0, 1, 2].map(|j| dith(0.0, n[j], 1.0)),
        }
    }

    /// How much of a pixel this group's layers and those below leave bare: a PNG layer within the icon all of it.
    fn bare(&self, x: usize, y: usize) -> f64 {
        let (lx, ly) = self.layer_origin;
        let on = x >= lx && x < lx + self.layer.width && y >= ly && y < ly + self.layer.height;
        let own = if on { 1.0 - h(self.cover.as_ref().unwrap_or(&self.layer).px(x - lx, y - ly)[3] * h(self.opacity)) } else { 1.0 };
        own * self.below.as_ref().map_or(1.0, |g| g.bare(x, y))
    }

    /// The icon's own hairline.
    fn hairline(&self, x: usize, y: usize, mut c: [f64; 3]) -> [f64; 3] {
        // the hairline comes before the filter in Dark too: Xcode's images are exact with it there, and off by one on half of the
        // hairline's pixels with it after
        if let (true, CanvasRims::Fields(IosFields { hairline: Some(line), .. })) = (self.white_fill, &self.canvas_rims) {
            if let Some(alpha) = hairline_strength(line, x, y) {
                c = c.map(|v| h(h(1.0 - alpha * h(WHITE_HAIRLINE)) * v));
            }
        }
        if self.dark_fill {
            match &self.canvas_rims {
                CanvasRims::Fields(f) if f.hairline.is_some() => {
                    if let Some(alpha) = hairline_strength(f.hairline.as_ref().unwrap(), x, y) {
                        c = c.map(|v| h(h(1.0 - alpha) * v + h(alpha)));
                    }
                }
                CanvasRims::Fields(IosFields { line: Some(line), .. }) => {
                    let alpha = line[y * self.canvas + x];
                    if alpha > 0.0 {
                        c = c.map(|v| h(h(1.0 - alpha) * v + h(alpha)));
                    }
                }
                _ => {
                    let al = hairline_alpha(x as f64 + 0.5, y as f64 + 0.5);
                    if al > 0.0 {
                        c = c.map(|w| h(w + al * (1.0 - w)));
                    }
                }
            }
        }
        c
    }

    /// What lies below the group, its own shadow on it.
    pub fn under(&self, x: usize, y: usize) -> [f64; 3] {
        let c = match &self.below {
            Some(g) => g.groups(x, y),
            None => self.fill(x, y),
        };
        let at = y * self.canvas + x;
        // shadow: plain subtraction of q from the R8 texel, no clamp
        if let Some(t) = self.colour_shadow {
            cast(c, t[at], h(self.shadow_opacity * self.opacity))
        } else if self.shadow_opacity > 0.0 {
            let q = (f(h(0.1 * self.shadow_opacity * self.opacity) * h(self.shadow[at] as f64 / 255.0)) * 1024.0).round_ties_even() / 1024.0;
            c.map(|v| h(v - q))
        } else {
            c
        }
    }

    /// The fill and every group from the lowest to this one: shadow, body, glow and layer rims.
    fn groups(&self, x: usize, y: usize) -> [f64; 3] {
        let s = self.canvas;
        let op = h(self.opacity);
        let mut c = self.under(x, y);
        let fw = self.field.width();
        let [rf, _, bf] = self.field.rgb((x + 1).min(fw - 1), (y + 1).min(fw - 1));
        let (lx, ly) = self.layer_origin;
        let on_layer = x >= lx && x < lx + self.layer.width && y >= ly && y < ly + self.layer.height;
        if let Some((b, odd)) = &self.backdrop {
            let b = b[y * s + x];
            // the mask is the outline's own: a pixel's distance from it, over how much that changes to the next ones
            let far = |x: usize, y: usize| h(f(self.field.rgb(x.min(fw - 1), y.min(fw - 1))[0] - 0.5) * FIELD_SCALE);
            let other = |v: usize, odd: bool| if odd { (v + 1) ^ 1 } else { (v ^ 1) + 1 };
            let d = far(x + 1, y + 1);
            let wide = (far(other(x, odd[0]), y + 1) - d).abs() + (far(x + 1, other(y, odd[1])) - d).abs();
            let m = if wide > 0.0 { h(clamp01(0.5 + d / wide)) } else if d >= 0.0 { 1.0 } else { 0.0 };
            if m > 0.0 { c = [0, 1, 2].map(|j| mix(c[j], b[j], m)); }
        }
        if on_layer {
            let p = self.layer.px(x - lx, y - ly);
            if (p[3] > 0.0 || self.blend != 0) && self.flat {
                let one = h(1.0 - h(p[3] * op));
                c = if self.blend != 0 {
                    let v = blended(self.blend, [c[0], c[1], c[2], 1.0], p.map(|v| h(v * op)), true);
                    [v[0], v[1], v[2]]
                } else {
                    [0, 1, 2].map(|j| h(h(p[j] * op) + h(c[j] * one)))
                };
            } else if p[3] > 0.0 {
                let dd = (rf - 0.5) * FIELD_SCALE;
                let weight = match self.body {
                    BodyWeight::Measured => k_of_t((y as f64 + 0.5 - ly as f64) / self.layer.height as f64) * edge_falloff(dd, 1.0 - 2.0 * bf),
                    // a disabled group's body is opaque
                    BodyWeight::Formula { translucency: 0.0, .. } => 1.0,
                    BodyWeight::Formula { translucency, y0_doc, h_doc } => {
                        // the weight is smoothstep(y), y falling down the layer from 1 to 1 - v and, by its edge, from 1 - 0.8 v to
                        // 0.61: `mix` in half, exact on every interior row six of our documents' images pin
                        let fw = (s + 2) as f64 / 1024.0;
                        let t = h(f((y as f64 + 1.5 - f(y0_doc * fw)) / f(h_doc * fw)));
                        let k = body_weight(translucency, t, rf);
                        // outside the edge the body turns opaque again over one pixel of the canvas: k + (1 - k) |d|. The factor once fitted
                        // on a disc (1.17, 1.31 and 1.51 at its top, middle and bottom, a pixel out) is 1/k there, and a dark
                        // dot over a white card, where the factor fails by 12 levels, is exact on nearly every pixel with this
                        h(k + (1.0 - k) * (-dd * s as f64 / 1024.0).clamp(0.0, 1.0))
                    }
                };
                // the raster's texel, premultiplied, is weighted whole, its colour as its alpha; in Dark a light layer takes the
                // fill colour
                let colour = match (self.appearance, self.dark_takes_fill) {
                    (Appearance::Dark, true) => self.stops.map(|v| h(h(v) * p[3])),
                    _ => [p[0], p[1], p[2]],
                };
                let weight = h(weight * op);
                let one = h(1.0 - h(p[3] * weight));
                c = if self.blend != 0 {
                    let v = blended(self.blend, [c[0], c[1], c[2], 1.0], [colour[0], colour[1], colour[2], p[3]].map(|v| h(v * weight)), true);
                    [v[0], v[1], v[2]]
                } else {
                    [0, 1, 2].map(|j| h(h(colour[j] * weight) + h(c[j] * one)))
                };
            }
        }
        if self.flat {
            return c;
        }
        self.light(x, y).into_iter().filter(|v| *v != 0.0).fold(c, |c, v| c.map(|w| h(w + h(v * op))))
    }

    /// What the group's light adds at the pixel: the glow, the rim light and the rim.
    fn light(&self, x: usize, y: usize) -> [f64; 3] {
        let scale = 1024.0 / self.canvas as f64;
        let field = &self.field;
        let fw = field.width();
        let [rf, gf, bf] = field.rgb((x + 1).min(fw - 1), (y + 1).min(fw - 1));
        let across = field.across((x + 1).min(fw - 1), (y + 1).min(fw - 1));
        let mut out = [0.0; 3];
        if rf > 0.0 && rf < 0.95 {
            let dist = f(f(rf - 0.5) * FIELD_SCALE);
            // the glow is anti-aliased on the field's distance with its screen-space derivative width (the 2x2 pixel
            // quad's partner texels, |ddx| + |ddy|, capped at 85): factor clamp(0.5 + 1.2 d / width), 1 beyond 0.42 px
            // inside, 0 beyond 0.42 px outside. Measured on a disc, an axis-aligned rectangle and Visor (every pixel
            // within one ulp; 99.9% of the disc's and rectangle's ramp pixels exact). Where Xcode leaves the neighbouring
            // texel at zero (its field is zero over most of the outside) the capped width gives 0.5 + d/70.8: Visor's
            // hard edges, 2136/2136 exact with the cap at 85 (none without it).
            let width = f(across * FIELD_SCALE).min(85.0);
            let u = if width > 0.0 { dist / width } else if dist > 0.0 { 1.0 } else { -1.0 };
            let aa = h(clamp01(f(0.5 + f(1.2 * u))));
            // the glow's value per field level is a single half: d in half, the Gaussian's argument in f32 with sigma
            // 59.935, exp rounded to half, times H(0.03)
            let dh = h(f(rf - 0.5) * FIELD_SCALE);
            let e = h((-f(f(dh * dh) / f(59.935 * 59.935))).exp());
            let glow = h(h(h(0.03) * e) * aa);
            out[0] = glow;
        }
        if rf > 0.0 && rf < 0.95 {
            let (nx, ny) = (1.0 - 2.0 * gf, 1.0 - 2.0 * bf);
            // the light's direction, its x first, each step in halves
            let k = -h(0.7071);
            let ndl = h(h(nx * k) + ny * k);
            let p = self.rim;
            // how far into the band, a half, which all that follows is worked out from
            let into = |r: f64| h(f(f(r - 0.5) * FIELD_SCALE) / scale - p.start);
            let t = into(rf);
            let wr = field.steps((x + 1).min(fw - 1), (y + 1).min(fw - 1), self.margin > 0, into).unwrap_or_else(|| h(f(field.across_alone((x + 1).min(fw - 1), (y + 1).min(fw - 1)) * FIELD_SCALE) / scale));
            for (i, (amp, cut)) in [(0.3 * p.light, 0.309_017), (0.08 * p.rim, 1000.0)].into_iter().enumerate().filter(|_| self.specular) {
                // From the normals' own pixels in the four closest of our own icons: those with one normal share an angle, and the
                // ranges their pixels allow meet in this one, not rounded again. The first rim faces the light to 108 degrees
                // from it (0.309017 is the cosine of 72).
                let ang = clamp01((ndl + cut) / h(1.0 + cut));
                out[1 + i] = rim_light(t, wr, ang, amp, p);
            }
        }
        out
    }

    /// The canvas rims over the last group.
    fn rims(&self, x: usize, y: usize, mut c: [f64; 3]) -> [f64; 3] {
        match &self.canvas_rims {
            CanvasRims::Tables(rims) => {
                for (r, w) in rims.iter().zip([1.1, 1.1, 1.0]) {
                    let al = r.at(x, y);
                    if al != 0.0 {
                        c = c.map(|v| h(v + al * (w - v)));
                    }
                }
            }
            CanvasRims::Fields(f) if self.appearance != Appearance::Tintable => {
                for (i, (round, k)) in f.rounds.iter().zip(f.mac_weights.unwrap_or(IosFields::weights(self.appearance))).enumerate() {
                    if let Some(mut src) = round.at(x, y) {
                        if self.margin > 0 {
                            // the rounds are dithered as the fill is, times their alpha, and were captured without a margin
                            let (was, is) = (noise(x, y), noise(x + self.margin, y + self.margin));
                            for j in 0..3 {
                                let paint = h(if i == 2 { 1.0 } else { RIM_WHITE } * src[3]);
                                src[j] = if dith(paint, was[j], src[3]) == src[j] {
                                    dith(paint, is[j], src[3])
                                } else {
                                    h(src[j] + (dither(is[j]) - dither(was[j])) * src[3])
                                };
                            }
                        }
                        let one = h(1.0 - src[3] * k);
                        c = [0, 1, 2].map(|j| h(one * c[j] + h(src[j] * k)));
                    }
                }
            }
            CanvasRims::Fields(_) => {}
            CanvasRims::Ios if self.appearance != Appearance::Tintable => {
                // two rounds of 1.1 white over the ring, alpha = op * clamp(u * band), u from the angle about the centre
                let (xx, yy) = (x as f64 + 0.5, y as f64 + 0.5);
                let band = ring_band(xx, yy);
                if band > 0.0 {
                    let th = (-(yy - 512.0)).atan2(xx - 512.0);
                    let rounds = match self.appearance {
                        Appearance::Dark => [(135.0f64, 0.21, 0.4), (-45.0, 0.42, 0.25)],
                        _ => [(135.0f64, 0.21, 0.6), (-45.0, 0.425, 0.4)],
                    };
                    for (th_l, cut, op) in rounds {
                        let g = ((th - th_l.to_radians()).cos() - cut) / (1.0 - cut);
                        let al = op * clamp01(g.max(0.0) * band);
                        if al > 0.0 {
                            c = c.map(|v| h(v + al * (1.1 - v)));
                        }
                    }
                    // Dark draws its white ring in the pass: alpha 0.05 * band over 1.0
                    if self.appearance == Appearance::Dark {
                        c = c.map(|v| h(v + 0.05 * band * (1.0 - v)));
                    }
                }
            }
            CanvasRims::Ios => {}
        }
        c
    }

    /// The flattened canvas pixel: the composite through the colour filter (and, on iOS, the post-pass white rim).
    pub fn pixel(&self, x: usize, y: usize) -> Option<[f64; 3]> {
        // what the filter gives below 0 or above 1 is cut: with that, all 3,072 values of Tintable's dithered black (32x32 texels of
        // noise, three channels) are Xcode's, each measured to a unit or two of 65,535 from its thousand places in the image
        Some(self.filtered(x, y)?.map(clamp01))
    }

    /// The pixel as the filter gives it, which can go below 0 and above 1.
    fn filtered(&self, x: usize, y: usize) -> Option<[f64; 3]> {
        let mut m = filter_any(self.composite(x, y)?);
        if let (CanvasRims::Ios, Appearance::Any) = (&self.canvas_rims, self.appearance) {
            let band = ring_band(x as f64 + 0.5, y as f64 + 0.5);
            if band > 0.0 {
                let al = 0.078 * band;
                m = m.map(|v| h(v + al * (1.0 - v)));
            }
        }
        Some(m)
    }
}

/// macOS: the canvas placed in the output with the squircle mask and the drop shadow, premultiplied:
/// (comp * m, m + s * (1 - m)). What the filter gives below 0 is cut before that, what it gives above
/// 1 only after: where the mask is partly clear and the shadow shows below it, a bright channel keeps it.
pub fn mac_final(glass: &Glass, tables: &MacTables, x: usize, y: usize) -> [f64; 4] {
    let (ox, oy, s) = tables.mask.canvas.expect("a mask table");
    let m = tables.mask.mask_at(x, y);
    let sh = tables.shadow.at(x, y);
    let comp = if x >= ox && x < ox + s && y >= oy && y < oy + s { glass.filtered(x - ox, y - oy).map(|c| c.map(|v| v.max(0.0))) } else { None };
    let c = comp.unwrap_or([0.0; 3]);
    [h(c[0] * m), h(c[1] * m), h(c[2] * m), h(m + sh * (1.0 - m))]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first pair of colours of our sheets B00 and B02 in each mode, opaque and at a half: with these every box of both comes out as Xcode's.
    #[test]
    fn blend_modes() {
        let of = |c: [u8; 3], a: f64| [c[0], c[1], c[2]].map(|v| h(h(v as f64 / 255.0) * a));
        let (below, above) = (of([0xF7, 0xFA, 0x9D], 1.0), [1.0, 0.5].map(|a| of([0x2B, 0x2C, 0x9A], a)));
        for (mode, want) in [
            (MULTIPLY, [[0.163330078125, 0.371826171875], [0.56591796875, 0.49365234375]]),
            (SCREEN, [[0.97412109375, 0.84765625], [0.97119140625, 0.73193359375]]),
            (OVERLAY, [[0.9482421875, 0.6953125], [0.958984375, 0.6552734375]]),
            (DARKEN, [[0.1685791015625, 0.60400390625], [0.56884765625, 0.60986328125]]),
            (LIGHTEN, [[0.96875, 0.61572265625], [0.96875, 0.61572265625]]),
            (SOFT_LIGHT, [[0.94873046875, 0.6650390625], [0.95849609375, 0.640625]]),
            (HARD_LIGHT, [[0.32666015625, 0.69580078125], [0.6474609375, 0.65576171875]]),
            (PLUS_DARKER, [[0.1376953125, 0.2197265625], [0.552734375, 0.41796875]]),
            // past 1, which only the filter cuts
            (PLUS_LIGHTER, [[1.1376953125, 1.2197265625], [1.052734375, 0.91796875]]),
        ] {
            let got = [0, 1].map(|i| blended(mode, [below[0], below[1], below[2], 1.0], [above[i][0], above[i][1], above[i][2], [1.0, 0.5][i]], false)).map(|g| [g[0], g[2]]);
            assert_eq!(got, want, "mode {mode}");
        }
    }

    /// A picture's grey adds green first: a colour of our sheet P08 at which red first, a fill's order, gives another half.
    #[test]
    fn a_picture_s_grey() {
        let c = [3, 198, 128].map(|v| h(v as f64 / 255.0));
        assert_eq!((picture_grey(c), solid_grey(c)), (0.59375, 0.59423828125));
    }

    /// Xcode's 8-bit values for swatches of our own: an SVG gradient's constant stop, a layer fill's Tintable grey, and an
    /// SVG colour's.
    #[test]
    fn swatches() {
        let of = |c: [u8; 3]| c.map(|v| v as f64 / 255.0);
        for (c, want) in [([255, 0, 0], [255, 38, 0]), ([0, 0, 255], [4, 51, 255]), ([255, 0, 255], [254, 64, 255]), ([203, 25, 113], [203, 35, 113]), ([214, 73, 60], [214, 73, 60])] {
            let got = stop_colour(gradient_stop(of(c))).map(|v| v * 255.0);
            assert!((0..3).all(|j| (got[j] - want[j] as f64).abs() < 1.0), "{c:?}: {got:?}");
        }
        for (c, want) in [([255, 0, 0], 89.0), ([0, 255, 0], 210.0), ([0, 0, 255], 18.0), ([255, 255, 255], 255.0), ([214, 35, 123], 90.0)] {
            let doc = c.map(|v| format!("{:.5}", v as f64 / 255.0));
            assert_eq!((fill_grey([&doc[0], &doc[1], &doc[2]]) * 255.0).round(), want, "{c:?}");
        }
        // a luma of 220.1 and one of 210.4, which the chain's tables cut to a step above
        for (doc, want) in [(["0.10920", "1.00000", "0.80081"], 221.0), (["0.07315", "1.00000", "0.00000"], 211.0), (["0.35232", "0.93599", "0.00206"], 202.0)] {
            assert_eq!((fill_grey(doc) * 255.0).round(), want, "{doc:?}");
        }
        // solid SVG colours in Tintable: every one measured
        let greys = [
            ([15, 122, 67], 95.0), ([235, 235, 235], 234.0), ([241, 241, 241], 242.0), ([255, 255, 255], 255.0), ([64, 64, 64], 64.0),
            ([192, 192, 192], 192.0), ([32, 32, 32], 32.0), ([224, 224, 224], 224.0), ([128, 0, 0], 27.0), ([255, 52, 59], 96.0),
            ([244, 241, 233], 242.0), ([237, 186, 111], 191.0), ([165, 77, 202], 105.0), ([24, 37, 48], 35.0), ([214, 35, 123], 79.0),
            ([46, 217, 30], 167.0), ([63, 114, 31], 97.0), ([203, 25, 113], 69.0), ([23, 68, 148], 64.0), ([96, 190, 49], 160.0),
            ([32, 30, 105], 36.0), ([254, 218, 160], 222.0), ([238, 232, 185], 229.0), ([153, 127, 92], 130.0), ([147, 37, 60], 62.0),
            ([214, 84, 175], 118.0), ([77, 250, 215], 211.0), ([20, 39, 160], 44.0), ([174, 179, 254], 183.0),
        ];
        for (c, want) in greys {
            let g = (solid_grey(of(c)) * 255.0).round() as u8;
            assert_eq!(grey([g, g, g, 255]) as f64, want, "{c:?}");
        }
    }

    /// Tintable's pass where alpha is not whole: a white of an alpha comes out a level under it for these alphas and no other
    /// from 128 on, by the 16-bit reciprocal; and three opaque greys either side of a table's step.
    #[test]
    fn translucent_greys_are_the_measured_ones() {
        let under = [145, 150, 166, 169, 173, 189, 190, 194, 197, 198, 200, 203, 205, 213, 215, 218, 220, 223, 226, 227, 230, 231, 235, 236, 241, 242, 243, 244];
        for a in 128..=254u8 {
            assert_eq!(grey([a; 4]), a - under.contains(&a) as u8, "{a}");
        }
        // greys of an alpha, by what they come out as
        for (g, a, want) in [(169, 253, 170), (163, 253, 162), (172, 253, 173), (171, 253, 171), (210, 250, 211), (177, 222, 178), (179, 224, 178), (69, 128, 69)] {
            assert_eq!(grey([g, g, g, a]), want, "{g} {a}");
        }
        // unequal channels, where the weights of 0.213, 0.715 and 0.072 are a level off
        for (c, want) in [([176, 177, 177], 176), ([182, 183, 182], 182), ([184, 185, 184], 185), ([166, 167, 167], 167), ([159, 160, 159], 160)] {
            assert_eq!(grey([c[0], c[1], c[2], 255]), want, "{c:?}");
        }
        for (g, want) in [(212, 212), (225, 225), (226, 225)] {
            assert_eq!(grey([g, g, g, 255]), want);
        }
    }

    /// The body's weight a pixel and a half above the lower side of a shape of Visor's (row 426), where mixing the other way about
    /// gives 0.66650390625, and Xcode's image has 250 pixels against it.
    #[test]
    fn body_weights() {
        assert_eq!(body_weight(0.35, 0.994140625, 0.50341796875), 0.666015625);
    }

    /// What the rims add at pixels of six icons of our own, between the least and the most that gives Xcode's three channels there: for how
    /// far into the band, that way's step to the neighbours, and the rim's strength in its direction.
    #[test]
    fn rims_as_xcode_draws_them() {
        let p = RimParams::standard(1024);
        for (t, step, ang, amp, least, most) in [
            // the ends, where depths and steps that aren't rounded give another half
            (0.199951171875, 1.19921875, 0.947338342666626, 0.3, 0.1964111328125, 0.196533203125),
            (11.796875, 1.6015625, 0.9648756980895996, 0.3, 0.040313720703125, 0.040374755859375),
            (0.199951171875, 1.0, 0.998315155506134, 0.08, 0.058349609375, 0.058441162109375),
            (11.6015625, 1.3984375, 0.9980542063713074, 0.08, 0.0152130126953125, 0.01525115966796875),
            // and between them
            (1.2001953125, 1.19921875, 0.947338342666626, 0.3, 0.261474609375, 0.261962890625),
            (2.0, 1.400390625, 0.31641486287117004, 0.3, 0.082275390625, 0.08233642578125),
            (2.400390625, 1.798828125, 0.9868906140327454, 0.3, 0.24853515625, 0.2486572265625),
            (3.400390625, 1.0, 0.77644282579422, 0.3, 0.18017578125, 0.18017578125),
            (2.400390625, 1.0, 0.9982946515083313, 0.08, 0.06683349609375, 0.06707763671875),
            (4.3984375, 1.0, 0.9982946515083313, 0.08, 0.056396484375, 0.056488037109375),
            (7.19921875, 1.00390625, 0.9982858896255493, 0.08, 0.041534423828125, 0.04156494140625),
            (6.6015625, 1.40234375, 0.9980571269989014, 0.08, 0.044677734375, 0.0447998046875),
        ] {
            let got = rim_light(t, step, ang, amp, p);
            assert!((least..=most).contains(&got), "{t} in: {got}, not {least} to {most}");
        }
    }

    /// A white layer's shadow is only what the 1024ths round off, either way, and a red one's leaves the red.
    #[test]
    fn coloured_shadows() {
        let grey = 0.25;
        let over = |colour: [f64; 3], a: f64| cast([grey; 3], [colour[0], colour[1], colour[2], h(a / 255.0)], 0.4).map(|v| (v - grey) * 8192.0);
        assert_eq!([40.0, 41.0, 42.0].map(|a| over([1.0; 3], a)[0]), [0.0, -1.0, -2.0]);
        assert_eq!(over([1.0, 0.0, 0.0], 40.0), [0.0, -256.0, -256.0]);
    }

    /// The line a dark fill gets on the smallest macOS canvas: 38 and 10 of 255 on the rows along a side, as Xcode's image of a black icon has it, and
    /// from the corner on, where a pixel's nearest point of the outline is on the side and not where the corner ends.
    #[test]
    fn the_line_of_the_smallest_canvas() {
        let t = MacTables::of(32, 16);
        assert_eq!((t.mask.width, t.mask.canvas), (32, Some((2, 2, 28))));
        let line = t.fields.unwrap().line.unwrap();
        for x in 9..19 {
            assert!((line[x] * 255.0 - 38.0).abs() < 0.5 && (line[28 + x] * 255.0 - 10.0).abs() < 0.5 && line[56 + x] == 0.0, "{x}: {} {}", line[x], line[28 + x]);
        }
    }

    #[test]
    fn half_rounding_matches_ieee() {
        assert_eq!(h(0.05), 0.04998779296875);
        assert_eq!(to_half(2.0 / 255.0), 0x2004);
        assert_eq!(h(1.1), 1.099609375);
    }

    /// The greys of two layers' automatic gradients, as Xcode's images show them to a twentieth of a level: the gradient's
    /// own colours, made grey.
    #[test]
    fn automatic_greys_are_the_measured_ones() {
        for (doc, top, bottom) in [(["1.00000", "0.49327", "0.47400"], 184.67, 154.89), (["1.00000", "0.60000", "0.35000"], 196.72, 171.70)] {
            let (t, b, light) = automatic_greys(doc);
            assert!((t[0] * 255.0 - top).abs() < 0.05 && (b[0] * 255.0 - bottom).abs() < 0.05 && !light, "{doc:?}: {t:?} {b:?}");
        }
        // a blue whose top stop is clipped: two levels under the gradient of its grey
        let (t, _, _) = automatic_greys(["0.05840", "0.00000", "1.00000"]);
        assert!((t[0] * 255.0 - 65.5).abs() < 0.3, "{t:?}");
    }

    /// Stops read from the fill draw's uniforms (Xcode 27.2): a grey, a colour in each of the lower steps, and light
    /// colours where the gradient turns (white, sRGB green, a cream).
    #[test]
    fn automatic_gradient_stops_are_the_measured_ones() {
        let cases: [([&str; 3], [f64; 3], [f64; 3], bool); 7] = [
            (["0.13000", "0.08000", "0.30000"], [0.31005859375, 0.2607421875, 0.47412109375], [0.13037109375, 0.0802001953125, 0.300537109375], false),
            (["0.50000", "0.50000", "0.50000"], [0.62646484375; 3], [0.50244140625; 3], false),
            (["0.20000", "0.40000", "0.60000"], [0.381591796875, 0.55322265625, 0.73681640625], [0.1990966796875, 0.400634765625, 0.6005859375], false),
            (["0.18039", "0.45098", "0.98039"], [0.3603515625, 0.59033203125, 1.0322265625], [0.1806640625, 0.450927734375, 0.98193359375], false),
            (["1.00000", "1.00000", "1.00000"], [1.0; 3], [0.89990234375; 3], true),
            (["0.00000", "1.00000", "0.00000"], [-0.01200103759765625, 1.0, -0.004817962646484375], [-0.280029296875, 0.9306640625, -0.2156982421875], true),
            (["0.92147", "0.89767", "0.75428"], [0.91943359375, 0.89990234375, 0.751953125], [0.83544921875, 0.80908203125, 0.65283203125], true),
        ];
        for (doc, top, bottom, light) in cases {
            assert_eq!(automatic_stops(doc), (top, bottom, light), "{doc:?}");
        }
    }

    /// Colours a last digit of the curves decides, as Xcode's fill draw has them (the last four from its images).
    #[test]
    fn stops_next_to_a_step_are_the_measured_ones() {
        for (doc, want) in [
            (["0.43200", "0.50000", "0.50000"], [0.43115234375, 0.499267578125, 0.50048828125]),
            (["0.20000", "0.49800", "0.80000"], [0.199951171875, 0.498291015625, 0.79736328125]),
            (["0.20000", "0.58400", "0.80000"], [0.1983642578125, 0.58349609375, 0.79736328125]),
            (["0.82318", "0.20962", "0.70794"], [0.82470703125, 0.2083740234375, 0.70849609375]),
            (["0.02317", "0.76712", "0.81787"], [0.031646728515625, 0.7666015625, 0.81591796875]),
            (["0.66858", "0.80207", "0.94228"], [0.666015625, 0.80224609375, 0.93994140625]),
            (["0.00851", "0.15056", "0.01218"], [0.00939178466796875, 0.1505126953125, 0.01204681396484375]),
            // off with 1/2.4 for the exponent, or the profile's curve
            (["0.00283", "0.37910", "0.90379"], [0.003437042236328125, 0.3779296875, 0.90576171875]),
            (["0.16060", "0.34649", "0.00000"], [0.1622314453125, 0.3447265625, 0.0005884170532226562]),
        ] {
            assert_eq!(stop(doc), want, "{doc:?}");
        }
        // Tintable's grey of a fill; the first two are off without the rounding to single precision
        for (doc, want) in [
            (["0.00467", "0.62247", "0.33751"], 133.0),
            (["0.19002", "0.87556", "0.23496"], 187.0),
            (["0.86642", "0.47344", "0.43600"], 143.0),
            (["0.12304", "0.42941", "0.29659"], 94.0),
            (["0.61663", "0.29638", "0.62181"], 99.0),
        ] {
            assert_eq!((fill_grey(doc) * 255.0).round(), want, "{doc:?}");
        }
    }

    /// Flat colours of an SVG in Display P3, by the mean of each square in Xcode's image: with the profile's curve, or 1/2.4 for the
    /// exponent, a channel is about a level off.
    #[test]
    fn display_p3_colours_are_the_measured_ones() {
        for (p3, want) in [
            ([0.3836, 0.0227, 0.7364], [107.34, 0.0, 196.1]),
            ([0.5724, 0.7247, 0.4265], [134.85, 185.71, 98.37]),
            ([0.6895, 0.249, 0.7431], [191.08, 51.98, 196.12]),
            ([0.708, 0.6061, 0.8216], [185.66, 153.13, 213.66]),
            // off with a decode in double precision
            ([0.5862, 0.1207, 0.1299], [162.97, 4.59, 25.1]),
        ] {
            let got = filter_any(p3_in_srgb(p3).map(h)).map(|v| clamp01(v) * 255.0);
            assert!((0..3).all(|k| (got[k] - want[k]).abs() < 0.2), "{p3:?}: {got:?}, not {want:?}");
        }
    }

    /// Colours picked beside a step that weren't Xcode's, and some that are nowhere near one.
    #[test]
    fn display_p3_colours_beside_steps() {
        for c in [[0.9467, 0.2827, 0.332], [0.8045, 0.296, 0.5353], [0.2486, 0.3949, 0.3605], [0.3252, 0.8608, 0.0235], [0.0002, 0.4194, 0.0371], [0.2775, 0.6497, 0.4326]] {
            assert!(p3_beside_a_step(c, None), "{c:?}");
        }
        for c in [[0.2, 0.7, 0.4], [0.3836, 0.0227, 0.7364], [1.0, 0.5, 0.0]] {
            assert!(!p3_beside_a_step(c, None), "{c:?}");
        }
        // a grey that wasn't Xcode's, in an image in halves
        assert!(p3_beside_a_step([0.2775, 0.6497, 0.4326], Some(true)));
    }

    /// Colours a step to either side of where Xcode turns to halves.
    #[test]
    fn colours_beyond_8_bits() {
        for (inside, outside) in [
            ([0.1603, 0.6232, 0.4149], [0.1600, 0.6232, 0.4149]),
            ([0.9585, 0.5154, 0.5007], [0.9680, 0.5154, 0.5007]),
            ([0.2029, 0.6540, 0.9910], [0.4161, 0.6194, 0.9923]),
            ([0.98, 1.0, 0.45], [0.98, 1.0, 0.2]),
            ([0.9, 0.05, 0.9], [0.9, 0.0, 0.9]),
        ] {
            assert!(!beyond_8_bits(inside) && beyond_8_bits(outside), "{inside:?} {outside:?}");
        }
    }

    /// What the table adds stays within the captured half, and changes what one minus the alpha rounds to; the line's colour is its alpha.
    #[test]
    fn hairline_rests_are_within_the_half() {
        let fields = IosFields::load();
        let line = fields.hairline.as_ref().unwrap();
        for (a, b, half, _) in HAIRLINE_REST {
            let half = half_to_f64(half);
            let mut places = 0;
            for (x, y) in [(a, b), (1023 - a, b), (a, 1023 - b), (1023 - a, 1023 - b)].into_iter().flat_map(|(x, y)| [(x, y), (y, x)]) {
                let (src, alpha) = (line.at(x, y).unwrap(), hairline_strength(line, x, y).unwrap());
                if src[3] != half {
                    assert_eq!(alpha, src[3], "{x} {y}");
                    continue;
                }
                places += 1;
                assert_eq!(src, [half; 4]);
                assert_eq!(h(alpha), half, "{x} {y}");
                assert!([1.0, h(WHITE_HAIRLINE)].iter().any(|k| h(1.0 - alpha * k) != h(1.0 - half * k)), "{x} {y}");
            }
            assert!(places > 0, "{a} {b}");
        }
        assert_eq!(hairline_strength(line, 500, 0), Some(line.at(500, 0).unwrap()[3]));
    }

    #[test]
    fn dither_and_filter_are_the_measured_ones() {
        let s = stop(["0.20000", "0.40000", "0.60000"]);
        let n = noise(0, 0);
        let c = [0, 1, 2].map(|j| dith(s[j], n[j], 1.0));
        let out = filter_any(c);
        assert!(out.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0));
    }

    #[test]
    fn mac_tables_parse() {
        let t = MacTables::of(1024, 1024);
        assert_eq!((t.mask.width, t.mask.canvas), (1024, Some((100, 100, 824))));
        assert_eq!(t.mask.mask_at(512, 512), 1.0);
        assert_eq!(t.mask.mask_at(0, 0), 0.0);
        assert!(t.shadow.at(512, 940) > 0.05);
        assert_eq!(t.rims[0].width, 832);
    }

    fn read(dir: &str, pat: &str) -> Vec<u8> {
        let p = std::fs::read_dir(dir).unwrap().filter_map(Result::ok).map(|e| e.path()).find(|p| p.file_name().unwrap().to_str().unwrap().starts_with(pat)).unwrap_or_else(|| panic!("{pat} in {dir}"));
        std::fs::read(p).unwrap()
    }

    /// Counts (exact half, within one 8-bit level, total) of the model against a target texture, every `step` pixels of the canvas.
    fn score(g: &Glass, target: &HalfImage, step: usize) -> (usize, usize, usize) {
        let (mut exact, mut within1, mut total) = (0, 0, 0);
        for y in (0..g.canvas).step_by(step) {
            for x in (0..g.canvas).step_by(step) {
                let m = g.pixel(x, y).unwrap();
                let t = target.px(x, y);
                total += 1;
                if m == [t[0], t[1], t[2]] {
                    exact += 1;
                }
                let d8 = (0..3).map(|j| ((m[j] * 255.0).round() - (t[j] * 255.0).round()).abs() as i32).max().unwrap();
                if d8 <= 1 {
                    within1 += 1;
                }
            }
        }
        (exact, within1, total)
    }

    /// Against Xcode's captured iOS passes when `GLASS_DUMPS` names the 1024 document's capture folder:
    /// pass001 layer, pass018 field; Any: pass022 shadow, pass023 composite; Dark: pass046, pass047; Tintable: pass070, pass071.
    #[test]
    fn ios_composites_match_capture() {
        let Ok(dir) = std::env::var("GLASS_DUMPS") else { return };
        let (layer, field) = (read(&dir, "pass001-"), read(&dir, "pass018-"));
        let fields = IosFields::load();
        // the Python model with the rim fields, 2026-12-06 (step 4, of 65536): Any 64355 exact half, 99.55% within one level
        // the Python model, 2026-12-06: Any 64841 exact half, 99.02% exact in 8 bits, 99.75% within one level
        let cases = [(Appearance::Any, "pass022-", "pass023-", 65100, 65450), (Appearance::Dark, "pass046-", "pass047-", 62700, 65450), (Appearance::Tintable, "pass070-", "pass071-", 65100, 65450)];
        for (appearance, shadow_p, target_p, min_exact, min_within) in cases {
            let (shadow, target) = (read(&dir, shadow_p), read(&dir, target_p));
            let g = Glass {
                appearance,
                body: BodyWeight::Formula { translucency: 0.3, y0_doc: 212.0, h_doc: 600.0 },
                shadow_opacity: 0.5,
                opacity: 1.0,
                blend: 0,
                colour_shadow: None,
                dark_takes_fill: true,
                dark_fill: appearance == Appearance::Dark,
                white_fill: false,
                canvas: 1024,
                tex: 1024,
                layer: HalfImage { width: 600, height: 600, data: &layer },
                cover: None,
                backdrop: None,
                margin: 0,
                layer_origin: (212, 212),
                field: Field::Half(HalfImage { width: 1026, height: 1026, data: &field }),
                shadow: &shadow,
                stops: stop(["0.20000", "0.40000", "0.60000"]),
                gradient: None,
                own_dark: false,
                flat: false,
                specular: true,
            below: None,
                rim: RimParams::standard(1024),
                canvas_rims: CanvasRims::Fields(&fields),
            };
            let (exact, within1, total) = score(&g, &HalfImage { width: 1024, height: 1024, data: &target }, 4);
            let name = match appearance { Appearance::Any => "Any", Appearance::Dark => "Dark", Appearance::Tintable => "Tintable" };
            eprintln!("iOS 1024 {name}: exact half {exact}/{total}; within one 8-bit level {within1}/{total}");
            assert!(exact >= min_exact && within1 >= min_within, "iOS {name}");
        }
    }

    /// Visor's own document (three layers, cream and red, group shadow 0.22, translucency 0.35, a dark fill) against its iOS Any
    /// capture when `GLASS_DUMPS_VISOR` names it: pass001 the union raster (616x624 at (204,204)), pass034 field, pass038 shadow,
    /// pass039 composite.
    #[test]
    fn visor_matches_capture() {
        let Ok(dir) = std::env::var("GLASS_DUMPS_VISOR") else { return };
        let (layer, field, shadow, target) = (read(&dir, "pass001-"), read(&dir, "pass034-"), read(&dir, "pass038-"), read(&dir, "pass039-"));
        let fields = IosFields::load();
        let g = Glass {
            appearance: Appearance::Any,
            body: BodyWeight::Formula { translucency: 0.35, y0_doc: 204.0, h_doc: 624.0 },
            shadow_opacity: 0.22,
            opacity: 1.0,
            blend: 0,
            colour_shadow: None,
            dark_takes_fill: true,
            dark_fill: true,
            white_fill: false,
            canvas: 1024,
            tex: 1024,
            layer: HalfImage { width: 616, height: 624, data: &layer },
            cover: None,
            backdrop: None,
            margin: 0,
            layer_origin: (204, 204),
            field: Field::Half(HalfImage { width: 1026, height: 1026, data: &field }),
            shadow: &shadow,
            stops: stop(["0.07059", "0.08235", "0.10588"]),
            gradient: None,
                own_dark: false,
            flat: false,
            specular: true,
            below: None,
            rim: RimParams::standard(1024),
            canvas_rims: CanvasRims::Fields(&fields),
        };
        let target = HalfImage { width: 1024, height: 1024, data: &target };
        let (exact, within1, total) = score(&g, &target, 4);
        // the Python model, 2026-12-06: exact half 63780/65536, 97.89% exact in 8 bits, 99.31% within one level
        eprintln!("Visor iOS Any: exact half {exact}/{total}; within one 8-bit level {within1}/{total}");
        assert!(exact >= 64800 && within1 >= 65400);
        // the same with this actool's raster of the three SVG layers in place of Xcode's pass 1
        let modelled = crate::pathraster::raster(&crate::pathraster::probe::visor(), (204, 204, 616, 624), (0, 0));
        let g = Glass { layer: HalfImage { width: 616, height: 624, data: &modelled }, ..g };
        let (exact, within1, total) = score(&g, &target, 4);
        eprintln!("Visor iOS Any from this actool's raster: exact half {exact}/{total}; within one 8-bit level {within1}/{total}");
        assert!(exact >= 64800 && within1 >= 65400);
        // and with the field and the shadow derived from the polygons too: nothing read from Xcode but the target
        let polys = crate::pathraster::probe::visor();
        let (field, shadow) = (crate::derived::field(&polys, 1024, (204, 204), false, false), crate::derived::shadow(&crate::pathraster::probe::visor_layers(&|x, y| crate::derived::shadow_point((x, y), 1024)).map(|l| (l, 1.0, 0)), 1024));
        let g = Glass { field: Field::Derived(HalfImage { width: 1026, height: 1026, data: &field }), shadow: &shadow, ..g };
        let (exact, within1, total) = score(&g, &target, 4);
        eprintln!("Visor iOS Any fully derived: exact half {exact}/{total}; within one 8-bit level {within1}/{total}");
        assert!(exact >= 63300 && within1 >= 65000);
    }

    /// Against Xcode's captured macOS passes when `GLASS_DUMPS_MAC` names the 1024 document's macOS capture folder:
    /// per output size the layer, field, shadow mask, composite and placed output passes.
    #[test]
    fn mac_sizes_match_capture() {
        let Ok(dir) = std::env::var("GLASS_DUMPS_MAC") else { return };
        // (output, canvas, target, layer size, layer origin, layer, field, field is RGB10A2, shadow, composite, output, step, min exact, min within one level)
        let cases = [
            (1024, 824, 832, 484, 170, "pass096-", "pass113-", false, "pass117-", "pass118-", "pass119-", 4, 41900, 42350),
            (512, 412, 416, 242, 85, "pass075-", "pass089-", false, "pass093-", "pass094-", "pass095-", 2, 41900, 42150),
            (256, 208, 224, 122, 43, "pass055-", "pass068-", true, "pass072-", "pass073-", "pass074-", 1, 42500, 42950),
            (128, 104, 128, 62, 21, "pass036-", "pass048-", true, "pass052-", "pass053-", "pass054-", 1, 10500, 10600),
            (64, 52, 64, 32, 10, "pass018-", "pass029-", true, "pass033-", "pass034-", "pass035-", 1, 2580, 2610),
        ];
        for (out, canvas, tex, lsz, lo, layer_p, field_p, rgb10, shadow_p, comp_p, out_p, step, min_exact, min_within) in cases {
            let (layer, field, shadow, target, output) = (read(&dir, layer_p), read(&dir, field_p), read(&dir, shadow_p), read(&dir, comp_p), read(&dir, out_p));
            let tables = MacTables::of(out, out);
            let g = Glass {
                canvas,
                tex,
                layer: HalfImage { width: lsz, height: lsz, data: &layer },
                cover: None,
                backdrop: None,
                margin: 0,
                layer_origin: (lo, lo),
                field: if rgb10 { Field::Rgb10 { width: canvas + 2, data: &field } } else { Field::Half(HalfImage { width: canvas + 2, height: canvas + 2, data: &field }) },
                shadow: &shadow,
                stops: stop(["0.20000", "0.40000", "0.60000"]),
                gradient: None,
                own_dark: false,
                flat: false,
                specular: true,
            below: None,
                rim: RimParams::mac(canvas),
                appearance: Appearance::Any,
                body: BodyWeight::Formula { translucency: 0.3, y0_doc: 212.0, h_doc: 600.0 },
                shadow_opacity: 0.5,
                opacity: 1.0,
                blend: 0,
                colour_shadow: None,
                dark_takes_fill: true,
                dark_fill: false,
                white_fill: false,
                canvas_rims: match &tables.fields {
                    Some(f) => CanvasRims::Fields(f),
                    None => CanvasRims::Tables(&tables.rims),
                },
            };
            let (exact, within1, total) = score(&g, &HalfImage { width: tex, height: tex, data: &target }, step);
            let o = HalfImage { width: out, height: out, data: &output };
            let (mut same, mut n) = (0, 0);
            for y in (0..out).step_by(step * 2) {
                for x in (0..out).step_by(step * 2) {
                    n += 1;
                    if mac_final(&g, &tables, x, y) == o.px(x, y) {
                        same += 1;
                    }
                }
            }
            // with the rounds' source fields, 2026-12-06: 1024: 41849/42436 exact half, 42290 within one; 512: 41848, 42146;
            // 256: 42214/43264, 42791; 128: 10405/10816, 10593; 64: 2552/2704, 2603
            eprintln!("macOS {out}: composite exact half {exact}/{total}, within one 8-bit level {within1}/{total}; output exact {same}/{n}");
            assert!(exact >= min_exact && within1 >= min_within, "macOS {out}");
            assert!(same as f64 / n as f64 > 0.85, "macOS {out} output");
        }
    }
}
