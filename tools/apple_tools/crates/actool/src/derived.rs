//! Derived stand-ins for the two inputs of the glass passes that the
//! renderer otherwise reads from Xcode's captures: the layer's distance
//! field (the jump-flood passes' output, `pass034` of Visor's capture) and
//! its drop shadow (`pass038`), both from the layers' polygons alone
//! (docs/clean-room/icon-renderer.md).
//!
//! Field (S + 2 texels, texel (tx, ty) at canvas (tx - 0.5, ty - 0.5)):
//! R = H(clamp(0.5 + d/410)) with d the exact signed distance to the layer's
//! outline (+ inside), G = H(0.5 - nx/2), B = H(0.5 - ny/2) with n the
//! outward unit vector at the nearest boundary point, A = 1. Against Visor's
//! capture inside the shape: R exact on 92% of texels, the rest one half ulp
//! (Xcode's jump flood seeds sub-pixel edge points from the raster's alphas
//! by a rule not established); the normals exact on 68% (Xcode's are
//! smoothed). Xcode leaves most texels outside the shape at zero; the glass
//! passes never read them.
//!
//! Shadow (R8, the canvas): Xcode box-downsamples each layer's mask into a
//! tile of an 8-bit atlas at scale s = 0.2342 (tile texel tx covers canvas
//! [L + (tx - 18.55)/s, ...) from the layer's bound L), blurs it with a
//! 23-tap Gaussian of sigma 5.15 texels horizontally then vertically, 8-bit
//! between stages, and samples the tiles back bilinearly at canvas
//! (X + 0.5 - 16, Y + 0.5 - 16), layers over one another. These parameters
//! are an end-to-end fit on the 0.2/0.4/0.6 disc document's shadow (its
//! centre lines within 0.32 levels on average); Visor's shadow comes out
//! within one level on 92.5% of its pixels and within two on 99.1% (max 4).
//! The downsample is softer than a box in Xcode (not established) and the
//! kernel's exact taps are not measured.
#![allow(dead_code)]

use crate::colour::{half_to_f64, to_half};
use crate::glass::h;
use crate::pathraster::{inside, raster, Polygon};

fn nearest(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> (f64, (f64, f64)) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    let q = (a.0 + t * dx, a.1 + t * dy);
    (((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt(), q)
}

type Segment = ((f64, f64), (f64, f64));

/// The outline of the polygons' union: their edges, cut where they cross one another, less every piece with the union on
/// both of its sides.
fn outline(polys: &[Polygon]) -> Vec<Segment> {
    let filled = |x: f64, y: f64| polys.iter().any(|p| inside(&p.rings, x, y, p.even_odd));
    let edges: Vec<Segment> = polys
        .iter()
        .flat_map(|p| &p.rings)
        .flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()])))
        .filter(|(a, b)| a != b)
        .collect();
    let mut out = Vec::new();
    for &(a, b) in &edges {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let mut cuts = vec![0.0, 1.0];
        for &(c, d) in &edges {
            let (ex, ey) = (d.0 - c.0, d.1 - c.1);
            let det = dx * ey - dy * ex;
            let (cx, cy) = (c.0 - a.0, c.1 - a.1);
            if det.abs() > 1e-12 {
                let (t, u) = ((cx * ey - cy * ex) / det, (cx * dy - cy * dx) / det);
                if t > 0.0 && t < 1.0 && (0.0..=1.0).contains(&u) {
                    cuts.push(t);
                }
            } else if (cx * dy - cy * dx).abs() < 1e-9 {
                // on one line: cut where the other edge starts and ends
                let l2 = dx * dx + dy * dy;
                for q in [c, d] {
                    let t = ((q.0 - a.0) * dx + (q.1 - a.1) * dy) / l2;
                    if t > 0.0 && t < 1.0 {
                        cuts.push(t);
                    }
                }
            }
        }
        cuts.sort_by(f64::total_cmp);
        let l = (dx * dx + dy * dy).sqrt();
        let (nx, ny) = (-dy / l * 1e-4, dx / l * 1e-4);
        let at = |t: f64| (a.0 + t * dx, a.1 + t * dy);
        for w in cuts.windows(2) {
            if (w[1] - w[0]) * l < 1e-9 {
                continue;
            }
            let m = at((w[0] + w[1]) / 2.0);
            if filled(m.0 + nx, m.1 + ny) != filled(m.0 - nx, m.1 - ny) {
                out.push((at(w[0]), at(w[1])));
            }
        }
    }
    out
}

/// The distance field of the polygons for a canvas of `size` pixels: (size + 2)² RGBA16F texels.
pub fn field(polys: &[Polygon], size: usize) -> Vec<u8> {
    let w = size + 2;
    let edges = outline(polys);
    let mut out = Vec::with_capacity(w * w * 8);
    for ty in 0..w {
        for tx in 0..w {
            let (u, v) = (tx as f64 - 0.5, ty as f64 - 0.5);
            // the signed distance (+ inside) to the union's outline and the nearest point on it
            let (l, q) = edges.iter().map(|e| nearest((u, v), e.0, e.1)).fold((f64::INFINITY, (0.0, 0.0)), |m, c| if c.0 < m.0 { c } else { m });
            let d = if polys.iter().any(|p| inside(&p.rings, u, v, p.even_odd)) { l } else { -l };
            let r = h((0.5 + d / 410.0).clamp(0.0, 1.0));
            let (mut nx, mut ny) = if l > 1e-9 { ((u - q.0) / l, (v - q.1) / l) } else { (0.0, 0.0) };
            if d > 0.0 {
                nx = -nx;
                ny = -ny;
            }
            for c in [r, h(0.5 - nx / 2.0), h(0.5 - ny / 2.0), 1.0] {
                out.extend_from_slice(&to_half(c).to_le_bytes());
            }
        }
    }
    out
}

/// The distance field of a group of glass layers (each its fills and strokes, and its shapes, `pathraster::svg_shapes`; the
/// lowest first): at each texel that of the topmost layer that covers the pixel or whose shape holds its centre. The steps
/// where one layer ends over another are what Xcode's rims show there: hidden in the upper layer's anti-aliased edge, and
/// widened by the jump in the distance one pixel on.
pub fn group_field(layers: &[Vec<Polygon>], shapes: &[Vec<Polygon>], size: usize) -> Vec<u8> {
    let mut out = field(&shapes.concat(), size);
    if layers.len() < 2 {
        return out;
    }
    let w = size + 2;
    for (layer, shape) in layers.iter().zip(shapes) {
        let own = field(shape, size);
        let raster = raster(layer, (0, 0, size, size), (0, 0));
        for ty in 0..w {
            for tx in 0..w {
                let o = (ty * w + tx) * 8;
                let half = |b: &[u8]| half_to_f64(u16::from_le_bytes([b[0], b[1]]));
                let covered = (1..=size).contains(&tx) && (1..=size).contains(&ty) && half(&raster[((ty - 1) * size + tx - 1) * 8 + 6..]) > 0.0;
                if covered || half(&own[o..]) > 0.5 {
                    out[o..o + 8].copy_from_slice(&own[o..o + 8]);
                }
            }
        }
    }
    out
}

const SHADOW_SCALE: f64 = 0.2342;
const SHADOW_TILE_ORIGIN: f64 = 18.55;
const SHADOW_SIGMA: f64 = 5.15;
const SHADOW_OFFSET: f64 = 16.0;
const SHADOW_TAPS: i64 = 11;

/// The drop shadow of the layers (each its polygons, drawn in order) on a `size` canvas, as R8 texels. A layer's mask is its
/// alpha: a translucent fill casts a lighter shadow.
pub fn shadow(layers: &[Vec<Polygon>], size: usize) -> Vec<u8> {
    blurred(layers, size, |p, _, _| [p.opacity]).into_iter().flatten().collect()
}

/// The layer-colour shadow: the same blur of the layers' own colours, as premultiplied RGBA8 texels.
pub fn colour_shadow(layers: &[Vec<Polygon>], size: usize) -> Vec<[u8; 4]> {
    blurred(layers, size, |p, x, y| {
        let c = p.gradient.as_ref().map_or(p.colour, |g| g.at(x, y));
        [c[0] * p.opacity, c[1] * p.opacity, c[2] * p.opacity, p.opacity]
    })
}

/// The shadow's downsample and blur of what `paint` gives each polygon at a point: premultiplied components, the last of
/// them alpha.
fn blurred<const N: usize>(layers: &[Vec<Polygon>], size: usize, paint: impl Fn(&Polygon, f64, f64) -> [f64; N]) -> Vec<[u8; N]> {
    let (s, x0, off) = (SHADOW_SCALE, SHADOW_TILE_ORIGIN, SHADOW_OFFSET);
    let weights: Vec<f64> = (-SHADOW_TAPS..=SHADOW_TAPS).map(|i| (-(i * i) as f64 / (2.0 * SHADOW_SIGMA * SHADOW_SIGMA)).exp()).collect();
    let total: f64 = weights.iter().sum();
    let k: Vec<f64> = weights.iter().map(|w| w / total).collect();
    let mut acc = vec![[0.0f64; N]; size * size];
    for layer in layers {
        let pts: Vec<(f64, f64)> = layer.iter().flat_map(|p| p.rings.iter().flatten()).copied().collect();
        let (minx, miny) = (pts.iter().map(|p| p.0).fold(f64::INFINITY, f64::min).floor(), pts.iter().map(|p| p.1).fold(f64::INFINITY, f64::min).floor());
        let (maxx, maxy) = (pts.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max).ceil(), pts.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max).ceil());
        let (tw, th) = (((maxx - minx) * s).ceil() as usize + 38, ((maxy - miny) * s).ceil() as usize + 38);
        // the mask box-downsampled by 6x6 supersampling, 8-bit
        let n = 6;
        let mut tile = vec![[0u8; N]; tw * th];
        for ty in 0..th {
            for tx in 0..tw {
                let mut sum = [0.0; N];
                for j in 0..n {
                    for i in 0..n {
                        let cx = minx + (tx as f64 + (i as f64 + 0.5) / n as f64 - x0) / s;
                        let cy = miny + (ty as f64 + (j as f64 + 0.5) / n as f64 - x0) / s;
                        let mut v = [0.0; N];
                        for p in layer.iter().filter(|p| inside(&p.rings, cx, cy, p.even_odd)) {
                            v = over(paint(p, cx, cy), v);
                        }
                        sum = std::array::from_fn(|c| sum[c] + v[c]);
                    }
                }
                tile[ty * tw + tx] = sum.map(|s| (255.0 * s / (n * n) as f64).round_ties_even() as u8);
            }
        }
        let at = |t: &[[u8; N]], x: i64, y: i64| t[(y.clamp(0, th as i64 - 1) as usize) * tw + x.clamp(0, tw as i64 - 1) as usize];
        let taps = |tap: &dyn Fn(i64) -> [u8; N]| -> [u8; N] {
            let mut v = [0.0; N];
            for i in -SHADOW_TAPS..=SHADOW_TAPS {
                let t = tap(i);
                v = std::array::from_fn(|c| v[c] + k[(i + SHADOW_TAPS) as usize] * t[c] as f64);
            }
            v.map(|v| v.round_ties_even() as u8)
        };
        let mut hb = vec![[0u8; N]; tw * th];
        for y in 0..th as i64 {
            for x in 0..tw as i64 {
                hb[y as usize * tw + x as usize] = taps(&|i| at(&tile, x + i, y));
            }
        }
        let mut vb = vec![[0u8; N]; tw * th];
        for y in 0..th as i64 {
            for x in 0..tw as i64 {
                vb[y as usize * tw + x as usize] = taps(&|i| at(&hb, x, y + i));
            }
        }
        let sample = |u: f64, v: f64| {
            let (x, y) = (u - 0.5, v - 0.5);
            let (xi, yi) = (x.floor(), y.floor());
            let (fx, fy) = (x - xi, y - yi);
            let g = |a: f64, b: f64| at(&vb, a as i64, b as i64).map(|v| v as f64 / 255.0);
            let (g00, g10, g01, g11) = (g(xi, yi), g(xi + 1.0, yi), g(xi, yi + 1.0), g(xi + 1.0, yi + 1.0));
            std::array::from_fn(|c| g00[c] * (1.0 - fx) * (1.0 - fy) + g10[c] * fx * (1.0 - fy) + g01[c] * (1.0 - fx) * fy + g11[c] * fx * fy)
        };
        for y in 0..size {
            let v = x0 + (y as f64 + 0.5 - off - miny) * s;
            if v < -1.0 || v > th as f64 + 1.0 {
                continue;
            }
            for x in 0..size {
                let u = x0 + (x as f64 + 0.5 - off - minx) * s;
                if u < -1.0 || u > tw as f64 + 1.0 {
                    continue;
                }
                let t: [f64; N] = sample(u, v);
                if t[N - 1] > 0.0 {
                    let o = y * size + x;
                    acc[o] = over(t, acc[o]);
                }
            }
        }
    }
    acc.iter().map(|t| t.map(|v| (v * 255.0).round_ties_even().clamp(0.0, 255.0) as u8)).collect()
}

/// Premultiplied source-over, alpha last.
fn over<const N: usize>(top: [f64; N], under: [f64; N]) -> [f64; N] {
    std::array::from_fn(|c| top[c] + under[c] * (1.0 - top[N - 1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(dir: &str, pat: &str) -> Vec<u8> {
        let p = std::fs::read_dir(dir).unwrap().filter_map(Result::ok).map(|e| e.path()).find(|p| p.file_name().unwrap().to_str().unwrap().starts_with(pat)).unwrap_or_else(|| panic!("{pat} in {dir}"));
        std::fs::read(p).unwrap()
    }

    /// Two overlapping squares' outline is their union's, and one inside another leaves nothing.
    #[test]
    fn union_outline() {
        let sq = |x: f64, y: f64, w: f64| Polygon { colour: [0.0; 3], rings: vec![vec![(x, y), (x + w, y), (x + w, y + w), (x, y + w)]], even_odd: false, gradient: None, opacity: 1.0 };
        let length = |p: &[Polygon]| outline(p).iter().map(|(a, b)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()).sum::<f64>();
        assert!((length(&[sq(0.0, 0.0, 10.0), sq(5.0, 5.0, 10.0)]) - 60.0).abs() < 1e-6);
        assert!((length(&[sq(0.0, 0.0, 10.0), sq(2.0, 2.0, 5.0)]) - 40.0).abs() < 1e-6);
    }

    /// The derived field and shadow against Visor's captured pass034 and pass038 when `GLASS_DUMPS_VISOR` names the folder.
    #[test]
    fn visor_field_and_shadow_near_capture() {
        let Ok(dir) = std::env::var("GLASS_DUMPS_VISOR") else { return };
        let polys = crate::pathraster::probe::visor();
        let (field_cap, shadow_cap) = (read(&dir, "pass034-"), read(&dir, "pass038-"));
        let f = field(&polys, 1024);
        assert_eq!(f.len(), field_cap.len());
        // R inside the shape (captured R >= 0.5 - 3/410): exact or one half ulp
        let (mut inside_n, mut exact, mut within1) = (0, 0, 0);
        for i in (0..f.len()).step_by(8) {
            let cap = crate::colour::half_to_f64(u16::from_le_bytes([field_cap[i], field_cap[i + 1]]));
            if cap < 0.5 - 3.0 / 410.0 {
                continue;
            }
            let got = crate::colour::half_to_f64(u16::from_le_bytes([f[i], f[i + 1]]));
            inside_n += 1;
            exact += (got == cap) as usize;
            within1 += ((got - cap).abs() <= 1.0 / 2048.0 + 1e-9) as usize;
        }
        eprintln!("Visor field R inside: exact {exact}/{inside_n}, within one half ulp {within1}/{inside_n}");
        assert!(exact * 100 >= inside_n * 90 && within1 * 1000 >= inside_n * 995);
        let sh = shadow(&crate::pathraster::probe::visor_layers(), 1024);
        assert_eq!(sh.len(), shadow_cap.len());
        let (mut n, mut e0, mut e1, mut e2) = (0, 0, 0, 0);
        for (a, b) in sh.iter().zip(&shadow_cap) {
            if *a == 0 && *b == 0 {
                continue;
            }
            n += 1;
            let d = (*a as i32 - *b as i32).abs();
            e0 += (d == 0) as usize;
            e1 += (d <= 1) as usize;
            e2 += (d <= 2) as usize;
        }
        eprintln!("Visor shadow: exact {e0}/{n}, within 1 {e1}/{n}, within 2 {e2}/{n}");
        assert!(e1 * 100 >= n * 90 && e2 * 100 >= n * 98);
    }
}
