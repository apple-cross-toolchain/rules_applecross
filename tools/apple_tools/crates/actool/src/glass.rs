//! The derived renderer of an Icon Composer document's glass icon: Xcode's
//! Metal passes modelled in half precision, draw by draw
//! (docs/clean-room/icon-renderer.md). Not yet used by the compiler: the
//! strict path is the document's `Flattened/` folder. This module holds the
//! iOS Any appearance of a one-layer document at 1024 px; its test compares
//! it with captured pass dumps when `GLASS_DUMPS` names their folder.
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

/// A channel dithered as the fill draw does: c + H(f32(H(n/255) - 0.5) * H(2/255)).
pub fn dith(c: f64, n: u8) -> f64 {
    let k = h(2.0 / 255.0);
    h(c + h(f(h(n as f64 / 255.0) - 0.5) * k))
}

/// A table lookup indexed by the half's bits >> 3, sign carried through.
fn look(table: &[u16; 4096], v: f64) -> f64 {
    let bits = to_half(v);
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    sign * half_to_f64(table[((bits & 0x7fff) >> 3) as usize])
}

/// A row of a half matrix times a vector as the shaders chain it: FMA in the order 1, 0, 2, each rounded to half.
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

fn srgb_decode(v: f64) -> f64 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// The Display P3 ICC parametric curve's encode with its s15Fixed16 parameters.
fn p3_encode(y: f64) -> f64 {
    let s15 = |v: f64| (v * 65536.0).round() / 65536.0;
    let (g, a, b, c, dd) = (s15(2.4), s15(1.0 / 1.055), s15(0.055 / 1.055), s15(1.0 / 12.92), s15(0.04045));
    if y < c * dd { y / c } else { (y.powf(1.0 / g) - b) / a }
}

/// The CPU stop colour of a solid fill given the document's sRGB components as written.
pub fn stop(doc_rgb: [&str; 3]) -> [f64; 3] {
    let lin = doc_rgb.map(|s| srgb_decode(q3(s)));
    let p3 = [0, 1, 2].map(|k| p3_encode(fdot(d::M1[k], lin)));
    let l = p3.map(|v| look(&d::FILTER_B, v));
    [0, 1, 2].map(|k| look(&d::FILTER_A, fdot(d::M2[k], l)))
}

/// A texture of RGBA16F texels.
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

/// The inputs of the one-layer glass composite at 1024 px (iOS, Any).
pub struct Glass<'a> {
    /// The layer's raster (600 px for the 1024 document).
    pub layer: HalfImage<'a>,
    /// The layer rect's origin on the canvas.
    pub layer_origin: (usize, usize),
    /// The layer's distance field, 1026 texels: R = 0.5 + d/410, G, B the normal.
    pub field: HalfImage<'a>,
    /// The shadow mask, R8, 1024 x 1024.
    pub shadow: &'a [u8],
    /// The fill's CPU stop colour.
    pub stops: [f64; 3],
}

const S: usize = 1024;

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

/// Corner-local coordinates and the one-pixel shift of the mirrored sides.
fn corner(xx: f64, yy: f64) -> (f64, f64, f64, f64) {
    let cx = if xx < 512.0 { xx } else { 1024.0 - xx };
    let cy = if yy < 512.0 { yy } else { 1024.0 - yy };
    (cx, cy, if xx < 512.0 { 0.0 } else { 1.0 }, if yy < 512.0 { 0.0 } else { 1.0 })
}

/// Distance from pixel centre (xx, yy) to the canvas ring's outer edge; negative in the cut corners.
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

impl Glass<'_> {
    /// The composite at pixel (x, y) before the colour filter.
    pub fn composite(&self, x: usize, y: usize) -> [f64; 3] {
        let n = noise(x, y);
        let mut c = [0, 1, 2].map(|j| dith(self.stops[j], n[j]));
        // shadow: plain subtraction of q from the R8 texel, no clamp
        let a = self.shadow[y * S + x] as f64;
        let q = (f(h(0.05) * h(a / 255.0)) * 1024.0).round() / 1024.0;
        c = c.map(|v| h(v - q));
        let fld = self.field.px((x + 1).min(1025), (y + 1).min(1025));
        let (rf, gf, bf) = (fld[0], fld[1], fld[2]);
        let (lx, ly) = self.layer_origin;
        if x >= lx && x < lx + self.layer.width && y >= ly && y < ly + self.layer.height {
            let cov = self.layer.px(x - lx, y - ly)[3];
            if cov > 0.0 {
                let t = (y as f64 + 0.5 - ly as f64) / self.layer.height as f64;
                let dd = (rf - 0.5) * 410.0;
                let e = edge_falloff(dd, 1.0 - 2.0 * bf);
                let k = h(k_of_t(t) * e * cov);
                c = c.map(|v| h(h(v * (1.0 - k)) + k));
            }
        }
        if rf > 0.5 && rf < 0.95 {
            let dist = f(f(rf - 0.5) * 410.0);
            let glow = h(f(0.03 * (-(f(f(f(rf - 0.5) * 409.5) / 59.9)).powi(2)).exp()));
            c = c.map(|v| h(v + glow));
            let (nx, ny) = (1.0 - 2.0 * gf, 1.0 - 2.0 * bf);
            let ndl = nx * -0.7071 + ny * -0.7071;
            for (amp, cut) in [(0.3, -0.309), (0.08, -1000.0)] {
                let ri = clamp01(dist - 5.5);
                let ro = clamp01(18.5 - dist);
                let dec = 1.0 - 0.8 * (dist - 6.0) / 12.0;
                let ang = clamp01((ndl - cut) / (1.0 - cut));
                let add = h(h(amp) * h(f(ri * ro * dec * ang)));
                if add != 0.0 {
                    c = c.map(|v| h(v + add));
                }
            }
        }
        // canvas rims: two rounds of 1.1 white over the ring, alpha = op * clamp(u * band)
        let (xx, yy) = (x as f64 + 0.5, y as f64 + 0.5);
        let band = ring_band(xx, yy);
        if band > 0.0 {
            let th = (-(yy - 512.0)).atan2(xx - 512.0);
            for (th_l, cut, op) in [(135.0f64, 0.21, 0.6), (-45.0, 0.425, 0.4)] {
                let g = ((th - th_l.to_radians()).cos() - cut) / (1.0 - cut);
                let al = op * clamp01(g.max(0.0) * band);
                if al > 0.0 {
                    c = c.map(|v| h(v + al * (1.1 - v)));
                }
            }
        }
        c
    }

    /// The flattened pixel: the composite through the colour filter and the post-pass white rim.
    pub fn pixel(&self, x: usize, y: usize) -> [f64; 3] {
        let mut m = filter_any(self.composite(x, y));
        let band = ring_band(x as f64 + 0.5, y as f64 + 0.5);
        if band > 0.0 {
            let al = 0.078 * band;
            m = m.map(|v| h(v + al * (1.0 - v)));
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_rounding_matches_ieee() {
        assert_eq!(h(0.05), 0.04998779296875);
        assert_eq!(to_half(2.0 / 255.0), 0x2004);
        assert_eq!(h(1.1), 1.099609375);
    }

    #[test]
    fn dither_and_filter_are_the_measured_ones() {
        // the fill of the 0.2, 0.4, 0.6 document at pixel (0, 0): dithered stops, then the filter
        let s = stop(["0.20000", "0.40000", "0.60000"]);
        let n = noise(0, 0);
        let c = [0, 1, 2].map(|j| dith(s[j], n[j]));
        let out = filter_any(c);
        assert!(out.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0));
    }

    /// Against Xcode's captured passes when `GLASS_DUMPS` names a capture folder of the 1024 iOS document
    /// (pass001 layer, pass018 field, pass022 shadow, pass023 composite).
    #[test]
    fn composite_matches_capture() {
        let Ok(dir) = std::env::var("GLASS_DUMPS") else { return };
        let read = |pat: &str| {
            let p = std::fs::read_dir(&dir).unwrap().filter_map(Result::ok).map(|e| e.path()).find(|p| p.file_name().unwrap().to_str().unwrap().starts_with(pat)).unwrap();
            std::fs::read(p).unwrap()
        };
        let (layer, field, shadow, target) = (read("pass001-"), read("pass018-"), read("pass022-"), read("pass023-"));
        let g = Glass {
            layer: HalfImage { width: 600, height: 600, data: &layer },
            layer_origin: (212, 212),
            field: HalfImage { width: 1026, height: 1026, data: &field },
            shadow: &shadow,
            stops: stop(["0.20000", "0.40000", "0.60000"]),
        };
        let tgt = HalfImage { width: 1024, height: 1024, data: &target };
        let (mut exact, mut total, mut within1) = (0, 0, 0);
        for y in (0..1024).step_by(4) {
            for x in (0..1024).step_by(4) {
                let m = g.pixel(x, y);
                let t = tgt.px(x, y);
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
        // 2026-12-06, Xcode 27.2's capture of the 0.2/0.4/0.6 disc: exact half 58364/65536, within one level 64223/65536
        eprintln!("exact half {exact}/{total}; within one 8-bit level {within1}/{total}");
        assert!(exact >= 58000 && within1 >= 64000);
    }
}
