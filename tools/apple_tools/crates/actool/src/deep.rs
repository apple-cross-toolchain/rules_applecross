//! Colours of a PDF's in Display P3 and like spaces, and a page with some of
//! them outside sRGB drawn as Xcode draws it: into a 16-bit Display P3 bitmap,
//! from which come the image in 8 bits, dithered, and a second one in half
//! floats (docs/clean-room/actool.md, "Colours outside sRGB in PDFs"). Found
//! from Xcode's outputs for PDFs of our own.

use crate::colorsync::Matrix;

/// Red's, green's and blue's colorants, in 65,536ths, of the spaces above.
const SRGB: [[i32; 3]; 3] = [[28578, 14581, 912], [25241, 46981, 6362], [9376, 3972, 46799]];
const P3: [[i32; 3]; 3] = [[33759, 15807, -69], [19135, 45367, 2745], [10296, 4363, 51385]];
const GENERIC: [[i32; 3]; 3] = [[0x744d, 0x3dee, 0x03d0], [0x5a75, 0xac73, 0x1734], [0x281a, 0x159f, 0xb836]];
const ADOBE: [[i32; 3]; 3] = [[39960, 20389, 1276], [13453, 41004, 3989], [9777, 4143, 48796]];

/// Rounded to the nearest, halves up.
const fn over(n: u64, d: u64) -> u64 {
    (2 * n + d) / (2 * d)
}

/// An RGB space whose colours' way to sRGB is known.
pub struct Space {
    curve: crate::colorsync::Curve,
    to_srgb: Matrix,
    /// Its colorants' own name, where white was measured.
    kind: Option<Kind>,
    /// Whether it's Display P3.
    p3: bool,
    /// Whether a page with its colours can have the second bitmap.
    wide: bool,
}

/// Colorants translucent white was measured of: one of its channels can be
/// just under 1 in sRGB, and so a level down where the product with alpha is at
/// a half (45 images of ours, of five spaces and nine alphas).
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// sRGB itself, whose colours stay as they are.
    Srgb,
    /// Red is.
    P3,
    /// Green is.
    Generic,
    /// None is.
    Adobe,
}

/// A painting's colour in 16 bits of Display P3.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Colour {
    /// Premultiplied; none where it isn't known.
    pub p3: Option<[u16; 4]>,
    /// Whether it's far enough outside sRGB for a second bitmap, where it covers
    /// a pixel whole.
    pub outside: bool,
}

/// Of a 12-bit value outside 0 to 1, the least that brings the second bitmap
/// (240 pages of ours on either side: -102.54 and 4110.23 did, -102.36 and
/// 4109.40 didn't, and between those isn't known).
fn beyond(v: f32) -> (bool, bool) {
    let v = f64::from(v) * 4096.0;
    (v <= -102.5 || v >= 4109.5, (-102.6..-102.3).contains(&v) || (4109.3..4110.3).contains(&v))
}

fn sixteen(v: f32, alpha: f64) -> u16 {
    (v.clamp(0.0, 1.0) * (alpha as f32 * 65535.0) + 0.5).floor() as u16
}

impl Space {
    /// The space of an ICC profile, where it's one of a matrix and one of three
    /// curves (or grey, with an end at 0 and at 1).
    pub fn of(profile: &[u8]) -> Option<Space> {
        let (colorants, curve) = crate::colour::plain_space(profile)?;
        let kind = [(Kind::Srgb, SRGB), (Kind::P3, P3), (Kind::Generic, GENERIC), (Kind::Adobe, ADOBE)].into_iter().find(|(_, c)| *c == colorants).map(|(k, _)| k);
        Some(Space { kind, curve, to_srgb: crate::colorsync::to_srgb_from(&colorants), p3: crate::colour::is_display_p3(profile), wide: crate::colour::wide_gamut(&colorants)? })
    }

    /// A colour in sRGB, clipped, and in 16 bits. None where it isn't known.
    pub fn colour(&self, c: [f64; 3], alpha: f64) -> Option<([f64; 3], Option<Colour>)> {
        let c = c.map(|v| v as f32);
        let mut srgb = crate::colorsync::convert(self.curve, &self.to_srgb, c);
        if self.kind == Some(Kind::Srgb) && self.curve == crate::colorsync::Curve::Srgb {
            srgb = c;
        } else if c == [1.0; 3] {
            let under = 1.0 - f32::EPSILON / 2.0;
            srgb = match self.kind {
                Some(Kind::P3) => [under, 1.0, 1.0],
                Some(Kind::Generic) => [1.0, under, 1.0],
                Some(_) => [1.0; 3],
                // (Of others only where it makes no difference.)
                None if ((alpha as f32 * 255.0).fract() - 0.5).abs() > 1e-4 => [1.0; 3],
                None => return None,
            };
        }
        let outside = self.wide && srgb.iter().any(|v| beyond(*v).0 || beyond(*v).1);
        let p3 = self.p3.then(|| [c[0], c[1], c[2], 1.0].map(|v| sixteen(v, alpha)));
        Some((srgb.map(|v| f64::from(v.clamp(0.0, 1.0))), Some(Colour { p3, outside })))
    }
}

impl Colour {
    /// One in sRGB.
    pub fn srgb(c: [f64; 3], alpha: f64) -> Colour {
        let [r, g, b] = crate::colorsync::srgb_to_p3(c.map(|v| v.clamp(0.0, 1.0) as f32));
        Colour { p3: Some([r, g, b, 1.0].map(|v| sixteen(v, alpha))), outside: false }
    }
}

/// Whether any of `fills` is outside sRGB.
pub fn outside(fills: &[crate::pdf::Fill]) -> bool {
    fills.iter().any(|f| f.deep.is_some_and(|d| d.outside) || f.layer.as_ref().is_some_and(|l| outside(&l.fills) || l.mask.as_ref().is_some_and(|m| outside(&m.fills))))
}

/// A page in 16 bits, rows top first.
pub struct Page {
    /// Premultiplied Display P3.
    pub pixels: Vec<[u16; 4]>,
    pub width: usize,
}

impl Page {
    pub fn new(width: usize, height: usize) -> Page {
        Page { pixels: vec![[0; 4]; width * height], width }
    }

    /// Paints with a colour through an 8-bit coverage: both products rounded.
    pub fn paint(&mut self, colour: [u16; 4], coverage: impl Iterator<Item = u8>) {
        for (d, a) in self.pixels.iter_mut().zip(coverage).filter(|(_, a)| *a != 0) {
            let s = colour.map(|c| over(u64::from(c) * u64::from(a), 255));
            for k in 0..4 {
                d[k] = (s[k] + over(u64::from(d[k]) * (65535 - s[3]), 65535)).min(65535) as u16;
            }
        }
    }

    /// The bitmap in 8 bits, premultiplied, the one in halves, and whether both
    /// are certain. None if no pixel is far enough outside sRGB for them.
    pub fn bitmaps(&self) -> (Option<(Vec<u8>, Vec<u16>)>, bool) {
        let output = crate::output::Output::load();
        let (mut bytes, mut halves) = (Vec::with_capacity(4 * self.pixels.len()), Vec::with_capacity(4 * self.pixels.len()));
        let (mut wide, mut near) = (false, false);
        // (A page has few colours.)
        let mut known = std::collections::HashMap::new();
        for (at, p) in self.pixels.iter().enumerate() {
            let (codes, half) = known.entry(*p).or_insert_with(|| {
                let alpha = u64::from(p[3]);
                if alpha == 0 {
                    return ([0; 4], [0; 4]);
                }
                let straight = [p[0], p[1], p[2]].map(|c| over(u64::from(c) * 65535, alpha).min(65535) as u16);
                let (linear, codes) = output.p3_as_srgb(straight);
                let a = p[3] as f32 / 65535.0;
                let v = linear.map(|l| crate::colorsync::encode(l) * a);
                wide |= v.iter().any(|v| beyond(*v).0);
                near |= v.iter().any(|v| beyond(*v).1);
                let [r, g, b] = codes.map(|c| over(u64::from(c) * alpha, 65535) as u16);
                let half = |v: f32| crate::colour::to_half(f64::from(v));
                ([r, g, b, p[3]], [half(v[0]), half(v[1]), half(v[2]), half(a)])
            });
            let (x, y) = (at % self.width, at / self.width);
            bytes.extend(codes.map(|c| output.dither_8(c, x, y)));
            halves.extend(*half);
        }
        (wide.then_some((bytes, halves)), wide || !near)
    }
}
