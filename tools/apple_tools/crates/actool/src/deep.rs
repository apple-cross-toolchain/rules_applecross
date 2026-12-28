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
const fn over(n: u64, d: u64) -> u32 {
    ((2 * n + d) / (2 * d)) as u32
}

/// An RGB space whose colours' way to sRGB is known.
pub struct Space {
    curve: crate::colorsync::Curve,
    to_srgb: Matrix,
    /// Its colorants' own name, where white was measured.
    kind: Option<Kind>,
    /// Whether it's Display P3.
    p3: bool,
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

/// A painting's colour in 16 bits, premultiplied: of Display P3, and of sRGB,
/// where a group of sRGB's own is painted.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Colour {
    pub p3: [u16; 4],
    pub srgb: [u16; 4],
    /// Whether the last bit of the first is certain: sRGB's way to it is known
    /// but for the matrix' last bits.
    pub known: bool,
}

/// Of a 12-bit value outside 0 to 1, the least that brings the second bitmap
/// (240 pages of ours on either side: -102.54 and 4110.23 did, -102.36 and
/// 4109.40 didn't, and between those isn't known).
///
/// Also whether it's `doubt` or less from that.
fn beyond(v: f32, doubt: f64) -> (bool, bool) {
    let v = f64::from(v) * 4096.0;
    (v <= -102.5 || v >= 4109.5, v < -102.3 + doubt && v > -102.6 || v > 4109.3 - doubt && v < 4110.3)
}

fn sixteen(v: f32, alpha: f64) -> u16 {
    (v.clamp(0.0, 1.0) * (alpha as f32 * 65535.0) + 0.5).floor() as u16
}

fn whole([r, g, b]: [f32; 3], alpha: f64) -> [u16; 4] {
    [r, g, b, 1.0].map(|v| sixteen(v, alpha))
}

impl Space {
    /// The space of an ICC profile, where it's one of a matrix and one of three
    /// curves (or grey, with an end at 0 and at 1).
    pub fn of(profile: &[u8]) -> Option<Space> {
        let (colorants, curve) = crate::colour::plain_space(profile)?;
        let kind = [(Kind::Srgb, SRGB), (Kind::P3, P3), (Kind::Generic, GENERIC), (Kind::Adobe, ADOBE)].into_iter().find(|(_, c)| *c == colorants).map(|(k, _)| k);
        Some(Space { kind, curve, to_srgb: crate::colorsync::to_srgb_from(&colorants), p3: crate::colour::is_display_p3(profile) })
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
        let clipped = srgb.map(|v| v.clamp(0.0, 1.0));
        // (Of another space than Display P3 a few halves are off that go through
        // it so.)
        let p3 = if self.p3 { c } else { crate::colorsync::srgb_to_p3(srgb) };
        let deep = Colour { p3: whole(p3, alpha), srgb: whole(clipped, alpha), known: self.p3 };
        Some((clipped.map(f64::from), Some(deep)))
    }
}

impl Colour {
    /// One in sRGB.
    pub fn srgb(c: [f64; 3], alpha: f64) -> Colour {
        let c = c.map(|v| v.clamp(0.0, 1.0) as f32);
        let p3 = crate::colorsync::srgb_to_p3(c);
        let known = c == [0.0; 3] || c == [1.0; 3] || p3.iter().all(|v| ((v.clamp(0.0, 1.0) * (alpha as f32 * 65535.0)).fract() - 0.5).abs() > 0.02);
        Colour { p3: whole(p3, alpha), srgb: whole(c, alpha), known }
    }
}

/// One premultiplied colour over another.
fn put(d: &mut [u16; 4], s: [u32; 4]) {
    for k in 0..4 {
        d[k] = (s[k] + over(u64::from(d[k]) * u64::from(65535 - s[3].min(65535)), 65535)).min(65535) as u16;
    }
}

/// A page in 16 bits, rows top first.
pub struct Page {
    /// Premultiplied Display P3, or sRGB in a group of its own.
    pub pixels: Vec<[u16; 4]>,
    pub width: usize,
    /// Whether all of it is as Xcode draws it, rather than about so.
    pub known: bool,
}

impl Page {
    pub fn new(width: usize, height: usize) -> Page {
        Page { pixels: vec![[0; 4]; width * height], width, known: true }
    }

    /// Paints with a colour through an 8-bit coverage: both products rounded.
    pub fn paint(&mut self, colour: [u16; 4], coverage: impl Iterator<Item = u8>) {
        for (d, a) in self.pixels.iter_mut().zip(coverage).filter(|(_, a)| *a != 0) {
            put(d, colour.map(|c| over(u64::from(c) * u64::from(a), 255)));
        }
    }

    /// Paints another page, of the same size, through an alpha.
    pub fn paint_page(&mut self, page: &Page, alpha: f64) {
        let by = u64::from(sixteen(1.0, alpha));
        for (d, s) in self.pixels.iter_mut().zip(&page.pixels).filter(|(_, s)| s[3] != 0) {
            put(d, s.map(|c| over(u64::from(c) * by, 65535)));
        }
    }

    /// The page, which is in sRGB, in Display P3, about as Xcode has it (a
    /// pixel in some 10,000 was off).
    pub fn into_p3(mut self) -> Page {
        let mut made = std::collections::HashMap::new();
        for p in self.pixels.iter_mut().filter(|p| p[3] != 0) {
            *p = *made.entry(*p).or_insert_with(|| {
                let straight = [p[0], p[1], p[2]].map(|c| over(u64::from(c) * 65535, u64::from(p[3])).min(65535) as f32 / 65535.0);
                let [r, g, b] = crate::colorsync::srgb_to_p3(straight).map(|v| over(u64::from(sixteen(v, 1.0)) * u64::from(p[3]), 65535) as u16);
                [r, g, b, p[3]]
            });
        }
        self.known = false;
        self
    }

    /// The bitmap in 8 bits, premultiplied, the one in halves, and whether both
    /// are certain. None if no pixel is far enough outside sRGB for them.
    pub fn bitmaps(&self) -> (Option<(Vec<u8>, Vec<u16>)>, bool) {
        let doubt = if self.known { 0.0 } else { 12.0 };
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
                wide |= v.iter().any(|v| beyond(*v, doubt).0);
                near |= v.iter().any(|v| beyond(*v, doubt).1);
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
