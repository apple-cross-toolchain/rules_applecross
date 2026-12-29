//! Colours of a PDF's in Display P3 and like spaces, and a page with some of
//! them outside sRGB drawn as Xcode draws it: into a 16-bit Display P3 bitmap,
//! from which come the image in 8 bits, dithered, and a second one in half
//! floats (docs/clean-room/actool.md, "Colours of other profiles in PDFs"). Found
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
/// a half (25 pages of ours, of five spaces at five alphas).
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

    /// Paints another page, of the same size, through an alpha and an 8-bit
    /// coverage.
    pub fn paint_page(&mut self, page: &Page, alpha: f64, through: Option<&[u8]>) {
        let by = u64::from(sixteen(1.0, alpha));
        for (i, (d, s)) in self.pixels.iter_mut().zip(&page.pixels).enumerate().filter(|(_, (_, s))| s[3] != 0) {
            let a = through.map_or(255, |t| u64::from(t[i]));
            put(d, s.map(|c| over(u64::from(over(u64::from(c) * by, 65535)) * a, 255)));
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

#[cfg(test)]
mod tests {
    use super::*;

    /// An ICC profile of `colorants` and sRGB's curve.
    fn profile(colorants: [[i32; 3]; 3]) -> Vec<u8> {
        let xyz = |c: [i32; 3]| [b"XYZ \0\0\0\0".to_vec(), c.iter().flat_map(|v| v.to_be_bytes()).collect()].concat();
        let curve = [&b"para\0\0\0\0\0\x03\0\0"[..], &[157286i32, 62119, 3417, 5072, 2651].iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<_>>()].concat();
        let parts = [xyz(colorants[0]), xyz(colorants[1]), xyz(colorants[2]), curve];
        let mut tags = 6u32.to_be_bytes().to_vec();
        let start = |i: usize| 128 + 4 + 12 * 6 + parts[..i].iter().map(Vec::len).sum::<usize>();
        for (name, i) in [(b"rXYZ", 0), (b"gXYZ", 1), (b"bXYZ", 2), (b"rTRC", 3), (b"gTRC", 3), (b"bTRC", 3)] {
            tags.extend([&name[..], &(start(i) as u32).to_be_bytes(), &(parts[i].len() as u32).to_be_bytes()].concat());
        }
        let mut out = vec![0; 128];
        out[..4].copy_from_slice(&(start(4) as u32).to_be_bytes());
        out[12..24].copy_from_slice(b"mntrRGB XYZ ");
        out[36..40].copy_from_slice(b"acsp");
        out.extend(tags);
        out.extend(parts.concat());
        out
    }

    /// A page of 24 by 20 points; object 5 is `profile`, `more` from 6 on.
    fn page(content: &str, resources: &str, profile: &[u8], more: &[String]) -> Vec<u8> {
        let stream = |dict: &str, data: &[u8]| [format!("<< {dict} /Length {} >>\nstream\n", data.len()).as_bytes(), data, b"\nendstream"].concat();
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 24 20] /Contents 4 0 R /Resources << {resources} >> >>").into_bytes(),
            stream("", content.as_bytes()),
            stream("/N 3", profile),
        ];
        objects.extend(more.iter().map(|o| o.clone().into_bytes()));
        let (mut out, mut at) = (b"%PDF-1.4\n".to_vec(), Vec::new());
        for (i, o) in objects.iter().enumerate() {
            at.push(out.len());
            out.extend([format!("{} 0 obj\n", i + 1).as_bytes(), o, b"\nendobj\n"].concat());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1).bytes());
        at.iter().for_each(|o| out.extend(format!("{o:010} 00000 n \n").bytes()));
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", at.len() + 1).bytes());
        out
    }

    const LISTED: &str = "/ColorSpace << /P [/ICCBased 5 0 R] >>";

    fn drawn(file: &[u8]) -> (Vec<[u8; 4]>, Option<Vec<u16>>, bool) {
        let (image, halves, exact) = crate::vector::render(crate::vector::Kind::Pdf, file, (24.0, 20.0), 1.0, (24, 20), &mut false).unwrap();
        (image.data.chunks_exact(4).map(|p| p.try_into().unwrap()).collect(), halves, exact)
    }

    /// Blue over white in the device's colours beside a profile of Display
    /// P3's that nothing is painted in: Xcode's pixels of one row.
    #[test]
    fn a_blend_outside_srgb() {
        let content = "1 1 1 rg 2 2 20 16 re f 0 0 1 rg 4.3 3 m 19 5.6 l 11.7 16.4 l h f 0 1 0 rg 13.5 12.5 6.3 4.2 re f";
        let (pixels, halves, exact) = drawn(&page(content, LISTED, &profile(P3), &[]));
        let halves = halves.unwrap();
        for (x, eight, sixteen) in [
            (4, [255, 255, 255, 255], [0x3c00, 0x3c00, 0x3c00, 0x3c00]),
            (7, [221, 221, 255, 255], [0x3aef, 0x3aef, 0x3c06, 0x3c00]),
            (8, [6, 6, 255, 255], [0x2602, 0x2616, 0x3c01, 0x3c00]),
            (16, [162, 162, 255, 255], [0x3915, 0x3915, 0x3c0c, 0x3c00]),
        ] {
            let at = 10 * 24 + x;
            assert_eq!((pixels[at], &halves[4 * at..4 * at + 4]), (eight, &sixteen[..]), "{x}");
        }
        assert!(exact);
        // Beside sRGB's, or with none listed, it's one bitmap.
        for (resources, colorants) in [(LISTED, SRGB), ("", P3)] {
            let (_, halves, exact) = drawn(&page(content, resources, &profile(colorants), &[]));
            assert!(halves.is_none() && exact);
        }
    }

    #[test]
    fn where_a_profile_counts() {
        let form = |entries: &str| format!("<< /Type /XObject /Subtype /Form /BBox [0 0 9 9] {entries} /Length 0 >>\nstream\n\nendstream");
        let lists = |resources: &str, more: &[String]| crate::pdf::lists_wide(&page("0 g 1 1 2 2 re f", resources, &profile(P3), more));
        let object = "/XObject << /F 6 0 R >>";
        for (resources, more, want) in [
            ("", vec![], Some(false)),
            (LISTED, vec![], Some(true)),
            ("/ColorSpace << /P [/Indexed [/ICCBased 5 0 R] 0 <000000>] >>", vec![], Some(false)),
            ("/ColorSpace << /P /DeviceRGB /Q [/Pattern [/ICCBased 5 0 R]] >>", vec![], Some(false)),
            ("/ColorSpace << /P [/Lab << /WhitePoint [.9642 1 .8249] >>] >>", vec![], Some(true)),
            ("/ColorSpace << /P [/Another 5 0 R] >>", vec![], None),
            (object, vec![form(&format!("/Resources << {LISTED} >>"))], Some(true)),
            (object, vec![form("/Resources << >> /Group << /S /Transparency /CS [/ICCBased 5 0 R] >>")], Some(false)),
            (object, vec![form("/Resources << /XObject << /G 7 0 R >> >>"), form(&format!("/Resources << {LISTED} >>"))], None),
        ] {
            assert_eq!(lists(resources, &more), want, "{resources} {more:?}");
        }
        assert_eq!(crate::pdf::lists_wide(&page("", LISTED, &profile(SRGB), &[])), Some(false));
    }

    /// White of Display P3's is just under 1 in red, of Generic RGB's in green.
    #[test]
    fn translucent_white() {
        let content = "/A gs /P cs 1 1 1 sc 2 2 20 16 re f";
        let resources = format!("{LISTED} /ExtGState << /A << /ca .5 >> >>");
        for (colorants, straight) in [(P3, [254, 255, 255, 128]), (GENERIC, [255, 254, 255, 128]), (ADOBE, [255, 255, 255, 128]), (SRGB, [255, 255, 255, 128])] {
            let space = Space::of(&profile(colorants)).unwrap();
            let (c, _) = space.colour([1.0; 3], 0.5).unwrap();
            assert_eq!(c.map(|v| (v as f32 * 127.5 + 0.5).floor() as u8), straight.map(|v| if v == 254 { 127 } else { 128 })[..3], "{colorants:?}");
            let (pixels, halves, _) = drawn(&page(content, &resources, &profile(colorants), &[]));
            assert!(halves.is_none());
            assert_eq!(pixels[10 * 24 + 10][3], 128);
        }
    }
}
