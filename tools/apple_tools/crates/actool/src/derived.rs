//! Derived stand-ins for the two inputs of the glass passes that the
//! renderer otherwise reads from Xcode's captures: the layer's distance
//! field (the jump-flood passes' output, `pass034` of Visor's capture) and
//! its drop shadow (`pass038`), both from the layers' polygons alone
//! (docs/clean-room/icon-renderer.md).
//!
//! Field (S + 2 texels, texel (tx, ty) at canvas (tx - 0.5, ty - 0.5)):
//! R = H(clamp(0.5 + d/409.6)) with d the signed distance to the layer's
//! outline (+ inside), G = H(0.5 - nx/2), B = H(0.5 - ny/2) with n the
//! outward normal, A = the steps of R to the other texels of its quad.
//! Inside, d is a jump flood's, from seeds the raster's alphas give;
//! outside, the exact distance scores better. The
//! normals are those of the distance blurred by a Gaussian of 4.5 texels
//! (measured on Xcode's images of six documents: 4.25 and 4.75 both score
//! lower), which is what rounds the rims at corners.
//!
//! Shadow (R8, the canvas): each layer is drawn again, by the rules of its
//! raster, into an 8-bit tile at 15/64 of its size: a curve is flattened for
//! that size, a rectangle's edges are those of an analytic shape. The tile
//! is blurred across then down and read back bilinearly 16 pixels down and
//! right, layers over one another. The blur's taps and the scale are the
//! draws' own parameters; the rest is read from Xcode's images of
//! rectangles, bars and thin marks of ours, whose straight sides give the
//! shadow's strength column by column.
#![allow(dead_code)]

use crate::colour::{binade, half_to_f64, to_half, two_to};
use crate::glass::{f, from_p3, h, mix, partner, FIELD_SCALE};
use crate::pathraster::{extent_of, inside, mask, tile, Polygon};

fn nearest(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> (f64, (f64, f64)) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    let q = (a.0 + t * dx, a.1 + t * dy);
    (((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt(), q)
}

type Segment = ((f64, f64), (f64, f64));
type Box4 = (f64, f64, f64, f64);

/// The outline of the polygons' union: their edges, cut where they cross one another, less every piece with the union on
/// both of its sides.
fn outline(polys: &[Polygon]) -> Vec<Segment> {
    // a hundredth of a pixel about them, more than rounding takes a point off a line
    let about = |(x0, y0, x1, y1): Box4| (x0 - 0.01, y0 - 0.01, x1 + 0.01, y1 + 0.01);
    let across = |(a, b): Segment| about((a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)));
    let apart = |a: Box4, b: Box4| a.0 > b.2 || b.0 > a.2 || a.1 > b.3 || b.1 > a.3;
    let shapes: Vec<_> = polys.iter().map(|p| (p.lit_rings(), p.even_odd)).map(|(rings, eo)| (about(extent_of(&rings)), rings, eo)).collect();
    let filled = |x: f64, y: f64| shapes.iter().any(|(b, rings, even_odd)| !apart(*b, (x, y, x, y)) && inside(rings, x, y, *even_odd));
    let edges: Vec<Vec<Segment>> = shapes
        .iter()
        .map(|(_, rings, _)| rings.iter().flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()]))).filter(|(a, b)| a != b).collect())
        .collect();
    let mut out = Vec::new();
    for &(a, b) in edges.iter().flatten() {
        let own = across((a, b));
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let mut cuts = vec![0.0, 1.0];
        for &(c, d) in shapes.iter().zip(&edges).filter(|(s, _)| !apart(s.0, own)).flat_map(|(_, e)| e).filter(|(c, d)| !apart(across((*c, *d)), own)) {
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

/// How far inside a straight edge a texel's centre is when the edge leaves `alpha` of the texel covered. `slope` is the
/// smaller component of the edge's normal over the larger.
fn edge_distance(slope: f64, alpha: f64) -> f64 {
    let u = 1.0 / (1.0 + slope * slope).sqrt();
    let v = slope * u;
    let c = alpha.min(1.0 - alpha);
    let d = if 0.5 - c <= (1.0 - slope) / 2.0 { (0.5 - c) * u } else { (u + v) / 2.0 - (2.0 * u * v * c).sqrt() };
    if alpha < 0.5 { -d } else { d }
}

/// What a read between texels of halves gives: the nearest half, but of two as near the one further from zero, where a store
/// takes the even one.
fn fetch(v: f64) -> f64 {
    let near = h(v);
    let twin = 2.0 * v - near;
    if twin.abs() > near.abs() && h(twin) == twin { twin } else { near }
}

/// What a read between texels of bytes gives: their weighted sum `v` to the nearest sixteenth of a byte, a tie up.
fn between_bytes(v: f64) -> f64 {
    (v * 16.0 + 0.5).floor() / 4080.0
}

/// What a read between texels of halves gives, from each texel and its weight.
fn between<const N: usize>(texels: [(f64, f64); N]) -> f64 {
    let place = |v: f64| if v == 0.0 { i32::MIN / 2 } else { binade(v.abs()) };
    let least = texels.iter().map(|(t, w)| place(*t) + place(*w)).max().unwrap();
    if least < -100 {
        return 0.0;
    }
    let unit = two_to(least - 17);
    fetch(texels.iter().map(|(t, w)| (t * w / unit).trunc()).sum::<f64>() * unit)
}

/// `edge_distance` as the seeds read it: from a table of 16 x 16 halves over the slope and the alpha, bilinearly, its outer
/// texels' centres (1/32 and 31/32) the least and the most of either. The table is read by 256ths of a texel.
fn seed_distance(slope: f64, alpha: f64) -> f64 {
    static TABLE: std::sync::LazyLock<[[f64; 16]; 16]> =
        std::sync::LazyLock::new(|| std::array::from_fn(|j| std::array::from_fn(|i| h(edge_distance((j as f64 + 0.5) / 16.0, (i as f64 + 0.5) / 16.0)))));
    let place = |t: f64| {
        let p = (t * 16.0 - 0.5).clamp(0.0, 15.0);
        (p as usize, (p as usize + 1).min(15), (p.fract() * 256.0).round() / 256.0)
    };
    let ((j, k, y), (i, l, x)) = (place(slope), place(alpha));
    between([(TABLE[j][i], (1.0 - x) * (1.0 - y)), (TABLE[j][l], x * (1.0 - y)), (TABLE[k][i], (1.0 - x) * y), (TABLE[k][l], x * y)])
}

/// The length under which a texel's distance is to its seed's edge, not to its seed.
const NEAR: f64 = 2.0;

/// How far along its seed's edge a texel is at most for that, in texels. Past it, beside a corner, the slanted edge of the corner's seed would
/// come too near. (On seven sheets of 36 squares just less than 1 is worse on all six macOS canvases, and 1.03 on five, the same on one.)
const ALONG: f64 = 1.0;

/// How far inside its texel's centre an edge is at most when distances to its seed are to the seed, not to the edge: a texel half
/// covered, 128 of 255 but not 127. (Between 0.0017 and 0.0020; slopes tell values in it apart.)
const CENTRE: f64 = 0.0018;

/// The Sobel gradient of the texels about one, each sum kept in a half as it is added up. The order is read off seeds of straight
/// sides, whose components along the side aren't quite zero.
fn sobel(at: impl Fn(i64, i64) -> f64) -> (f64, f64) {
    let sum = |order: [(i64, i64, f64); 6]| order.iter().fold(0.0, |sum, &(x, y, k)| h(sum + k * at(x, y)));
    (
        sum([(-1, 0, -2.0), (-1, -1, -1.0), (1, 0, 2.0), (1, -1, 1.0), (-1, 1, -1.0), (1, 1, 1.0)]),
        sum([(0, -1, -2.0), (-1, -1, -1.0), (1, -1, -1.0), (0, 1, 2.0), (-1, 1, 1.0), (1, 1, 1.0)]),
    )
}

/// The square of the Sobel gradient that a partly covered texel needs to be on an outline. Xcode's images have light at one of 0.706 and none
/// at one of 0.468.
const SEAM: f64 = 0.5;

/// The jump flood's distance to the edge at each texel of a w x w mask of alphas, None where it found no seed. A partly
/// covered texel's seed is the point of a straight edge that would leave its alpha, along the Sobel gradient of the
/// alphas, if the square of that gradient is over `SEAM`: what two shapes that meet leave open between them has less, and is no
/// outline. A full or an empty texel has one where the square of that gradient is over 15 of the 16 a straight side can have.
/// The vectors are halves at every step, and the first step is an eighth of the canvas, the next power of two: a seed that jumped further has
/// lost more of its places.
///
/// The distances are signed, + where at least half of the texel is covered. One of less than `NEAR` is to the seed's edge,
/// along its normal, not to the seed's point, where the texel is no further along that edge than `ALONG`.
fn flood(alpha: &[f64], w: usize) -> Vec<Option<f64>> {
    let n = w as i64;
    let within = |x: i64, y: i64| (0..n).contains(&x) && (0..n).contains(&y);
    let at = |x: i64, y: i64| alpha[(y.clamp(0, n - 1) * n + x.clamp(0, n - 1)) as usize];
    // each texel's vector to its nearest seed, and that seed's texel
    let mut seeds: Vec<Option<(f64, f64, usize)>> = vec![None; w * w];
    let mut normals = vec![(0.0, 0.0); w * w];
    for y in 0..n {
        for x in 0..n {
            let i = (y * n + x) as usize;
            let a = alpha[i];
            let (gx, gy) = sobel(|dx, dy| at(x + dx, y + dy));
            let square = h(h(gx * gx) + gy * gy);
            if square <= if a > 0.0 && a < 1.0 { SEAM } else { 15.0 } {
                continue;
            }
            let over = h(1.0 / square.sqrt());
            let normal = (h(gx * over), h(gy * over));
            let (u, v) = (normal.0.abs().max(normal.1.abs()), normal.0.abs().min(normal.1.abs()));
            let d = seed_distance(h(v / u), a);
            // the distance's own normal isn't rounded; a seed at its texel's centre has none
            if !(0.0..=CENTRE).contains(&d) {
                normals[i] = (gx / gx.hypot(gy), gy / gx.hypot(gy));
            }
            seeds[i] = Some((h(-d * normal.0), h(-d * normal.1), i));
        }
    }
    let first = w.saturating_sub(2).div_ceil(8).next_power_of_two() as i64;
    for step in std::iter::successors(Some(first), |s| Some(s / 2)).take_while(|s| *s > 0) {
        let from = seeds.clone();
        for y in 0..n {
            for x in 0..n {
                let mut best: Option<(f64, (f64, f64, usize))> = None;
                for (dx, dy) in (-1..=1).flat_map(|j| (-1..=1).map(move |i| (i * step, j * step))) {
                    if !within(x + dx, y + dy) {
                        continue;
                    }
                    let Some(v) = from[((y + dy) * n + x + dx) as usize] else { continue };
                    let c = (v.0 + dx as f64, v.1 + dy as f64, v.2);
                    let l = c.0 * c.0 + c.1 * c.1;
                    if best.is_none_or(|b| l < b.0) {
                        best = Some((l, c));
                    }
                }
                seeds[(y * n + x) as usize] = best.map(|(_, v)| (h(v.0), h(v.1), v.2));
            }
        }
    }
    let distance = |(x, y, seed): (f64, f64, usize), alpha: f64| {
        let (l, n) = (x.hypot(y), normals[seed]);
        if l < NEAR && n != (0.0, 0.0) && h((x * n.1 - y * n.0).abs()) <= ALONG {
            -(x * n.0 + y * n.1)
        } else if alpha >= 0.5 {
            l
        } else {
            -l
        }
    };
    seeds.iter().zip(alpha).map(|(s, a)| s.map(|v| distance(v, *a))).collect()
}

/// The Gaussian the normals' distance is blurred with, to the canvas's size, and the widest one pass takes, in texels.
const NORMAL_SIGMA: f64 = 0.005;
const PASS_SIGMA: f64 = 3.5;

/// The blur's passes, two at most: the widest there is, then what is left of the variance.
fn passes(sigma: f64) -> Vec<f64> {
    let left = sigma * sigma - PASS_SIGMA * PASS_SIGMA;
    if left > 0.0 {
        vec![PASS_SIGMA, left.sqrt().min(PASS_SIGMA)]
    } else {
        vec![sigma]
    }
}

/// A pass's taps on each side of a texel: the texel each is read from, how far on to the next, by 256ths, and its weight. Each
/// is two texels of the Gaussian, the first half of the texel itself and its neighbour; the first also takes what the others
/// leave of the half.
fn taps(sigma: f64) -> Vec<(usize, f64, f64)> {
    taps_of(sigma, (1.5 * sigma).ceil().min(4.0) as usize)
}

/// How many taps a pass over the image below a group is given on each side, each of two texels. Measured: one at a sigma of 0.52, two at 0.64 and
/// 1.143, three at 1.28 and 1.92, four at 1.95 and 3.25, six at 3.84; the bounds are the middles of what lies between.
fn pairs(sigma: f64) -> usize {
    match sigma {
        s if s <= 0.58 => 1,
        s if s <= 1.2115 => 2,
        s if s <= 1.935 => 3,
        s if s <= 3.545 => 4,
        _ => 6,
    }
}

/// `taps`, so many of them.
fn taps_of(sigma: f64, pairs: usize) -> Vec<(usize, f64, f64)> {
    let g = |k: usize| (-((k * k) as f64) / (2.0 * sigma * sigma)).exp() / (sigma * (2.0 * std::f64::consts::PI).sqrt());
    let mut out: Vec<(usize, f64, f64)> = (0..pairs)
        .map(|p| {
            let (near, far) = (if p == 0 { 0.5 * g(0) } else { g(2 * p) }, g(2 * p + 1));
            (2 * p, (256.0 * far / (near + far)).round() / 256.0, near + far)
        })
        .collect();
    out.iter_mut().for_each(|t| t.2 = f(t.2));
    out[0].2 = out[1..].iter().fold(0.5, |left, t| f(left - t.2));
    out
}

/// The distance the normals are taken from: a w x w plane of halves blurred across, then down, by each of the passes, its border
/// repeated. A tap is read into a half, and the sum stored in one; between, it is added up in 32 bits, a pair of taps at a time
/// from the middle out, each pair multiplied and added in one step. The order decides where an even slope puts the sum half-way
/// between two halves.
fn relax(mut plane: Vec<f64>, w: usize, sigma: f64) -> Vec<f64> {
    for (taps, step) in passes(sigma).into_iter().map(taps).flat_map(|t| [(t.clone(), 1), (t, w)]) {
        plane = (0..w * w)
            .map(|o| {
                let i = if step == 1 { o % w } else { o / w };
                let back = |k: usize| plane[o - k.min(i) * step];
                let on = |k: usize| plane[o + k.min(w - 1 - i) * step];
                let tap = |a: f64, b: f64, t: f64| between([(a, 1.0 - t), (b, t)]);
                h(taps.iter().fold(0.0, |sum, &(k, t, weight)| f(sum + weight * f(tap(back(k), back(k + 1), t) + tap(on(k), on(k + 1), t)))))
            })
            .collect();
    }
    plane
}

/// How many pixels in from the canvas's edge a side of a shape isn't lit: a shape there goes on beyond it, as far as its field is
/// concerned (ten probes with sides on the edge, over it and a pixel inside it; two pixels weren't tried).
const BORDER: f64 = 1.0;

/// The part of an outline's piece further in than `BORDER`.
fn off_the_edge((a, b): Segment, size: f64) -> Option<Segment> {
    let (low, high) = (BORDER + 1e-6, size - BORDER - 1e-6);
    let (d, mut from, mut to) = ((b.0 - a.0, b.1 - a.1), 0.0f64, 1.0f64);
    for (p, d) in [(a.0, d.0), (a.1, d.1)] {
        if d == 0.0 {
            if p < low || p > high {
                return None;
            }
            continue;
        }
        let (s, t) = ((low - p) / d, (high - p) / d);
        (from, to) = (from.max(s.min(t)), to.min(s.max(t)));
    }
    let at = |t: f64| (a.0 + d.0 * t, a.1 + d.1 * t);
    (from < to).then(|| (if from == 0.0 { a } else { at(from) }, if to == 1.0 { b } else { at(to) }))
}

/// The side of the blocks of texels whose nearest edges are looked for together.
const BLOCK: usize = 16;

/// The edges that can be the nearest to a texel of each block, in their order, for the blocks of a square of `side` of them from (x, y): no further from its middle
/// than the nearest one is by more than its diagonal. Found for all of the square, then of those for its quarters.
fn near_blocks(edges: &[Segment], (x, y): (usize, usize), side: usize, out: &mut [Vec<Segment>], blocks: usize) {
    if x >= blocks || y >= blocks {
        return;
    }
    let wide = (side * BLOCK) as f64;
    let middle = |i: usize| (i * BLOCK) as f64 + (wide - 1.0) / 2.0 - 0.5;
    let far: Vec<f64> = edges.iter().map(|e| nearest((middle(x), middle(y)), e.0, e.1).0).collect();
    // a hair more, for what rounding leaves between a square's distances and its quarters'
    let most = far.iter().copied().fold(f64::INFINITY, f64::min) + wide * std::f64::consts::SQRT_2 + if side > 1 { 1e-6 } else { 0.0 };
    let near: Vec<Segment> = edges.iter().zip(&far).filter(|(_, d)| **d <= most).map(|(e, _)| *e).collect();
    if side == 1 {
        out[y * blocks + x] = near;
        return;
    }
    let half = side / 2;
    for (i, j) in [(0, 0), (half, 0), (0, half), (half, half)] {
        near_blocks(&near, (x + i, y + j), half, out, blocks);
    }
}

/// The distance field of the polygons for a canvas of `size` pixels, (size + 2)² RGBA16F texels; `origin` is the corner of the
/// raster they are drawn in.
pub fn field(polys: &[Polygon], size: usize, origin: (usize, usize), alone: bool, margin: bool) -> Vec<u8> {
    field_on(polys, size, origin, (0, 0), alone, margin)
}

/// `field`, of a layer whose coverage lies at `place` on the sheet it shares with others.
fn field_on(polys: &[Polygon], size: usize, origin: (usize, usize), place: (i32, i32), alone: bool, margin: bool) -> Vec<u8> {
    let w = size + 2;
    let edges: Vec<Segment> = outline(&polys.iter().filter(|p| p.picture.is_none()).cloned().collect::<Vec<_>>()).into_iter().filter_map(|e| off_the_edge(e, size as f64)).collect();
    let blocks = w.div_ceil(BLOCK);
    let mut about = vec![Vec::new(); blocks * blocks];
    near_blocks(&edges, (0, 0), blocks.next_power_of_two(), &mut about, blocks);
    let boxes: Vec<_> = polys.iter().map(|p| extent_of(&p.rings)).collect();
    // a picture has no outline: what is further from its seeds than the flood reaches is as far as can be
    let picture = polys.iter().any(|p| p.picture.is_some());
    // the signed distance (+ inside) of a texel to the union's outline
    let exact = |i: usize| {
        let (u, v) = ((i % w) as f64 - 0.5, (i / w) as f64 - 0.5);
        let l = about[i / w / BLOCK * blocks + i % w / BLOCK].iter().map(|e| nearest((u, v), e.0, e.1).0).fold(f64::INFINITY, f64::min);
        let (iu, iv) = (u.clamp(BORDER + 0.5, size as f64 - BORDER - 0.5), v.clamp(BORDER + 0.5, size as f64 - BORDER - 0.5));
        if polys.iter().zip(&boxes).any(|(p, b)| iu >= b.0 && iu <= b.2 && iv >= b.1 && iv <= b.3 && inside(&p.rings, iu, iv, p.even_odd) && p.cut.is_none_or(|c| iu > c.0 && iu < c.2 && iv > c.1 && iv < c.3)) { l } else { -l }
    };
    // the distance is the flood's, from the coverage's own seeds. The coverage is drawn again a texel larger than
    // the raster on each side, so the quads its shapes are smoothed by are counted from one out of the raster's corner, on the sheet
    let (a, b) = ((origin.0 + place.0 as usize) & 1, (origin.1 + place.1 as usize) & 1);
    let mask: Vec<f64> = mask(polys, (-1 - a as i32, -1 - b as i32, w + a, w + b), place)
        .into_iter()
        .enumerate()
        .filter(|(i, _)| i % (w + a) >= a && i / (w + a) >= b)
        .map(|(_, v)| v)
        .collect();
    let kept = |k: usize| k.clamp(1 + BORDER as usize, w - 2 - BORDER as usize);
    let mask: Vec<f64> = (0..w * w).map(|i| mask[kept(i / w) * w + kept(i % w)]).collect();
    // a picture's edge is where its alpha is a half: that, over what it changes by to the other texels of the quad, a pixel wide
    let sharp = |i: usize| {
        let (a, x, y) = (mask[i], i % w, i / w);
        // the quads begin a texel out of the raster's corner, but not out of the icon's
        let other = |v: usize, from: usize| if (from & 1 == 0) != (from == 0 && alone) { v ^ 1 } else { partner(v, false) }.min(w - 1);
        let step = (mask[y * w + other(x, origin.0)] - a).abs() + (mask[other(y, origin.1) * w + x] - a).abs();
        if step > 0.0 { (0.5 + (a - 0.5) / step).clamp(0.0, 1.0) } else { a.round() }
    };
    let mask = if picture { (0..w * w).map(sharp).collect() } else { mask };
    let far = |i: usize| if picture { if mask[i] >= 0.5 { FIELD_SCALE } else { -FIELD_SCALE } } else { exact(i) };
    let distance: Vec<f64> = flood(&mask, w).into_iter().enumerate().map(|(i, d)| d.unwrap_or_else(|| far(i))).collect();
    // the normals are the gradient of a blurred distance, which a small canvas hasn't put in steps yet
    let red = |d: f64| f(0.5 + f(d * (1024.0 / size as f64) / FIELD_SCALE)).clamp(0.0, 1.0);
    let smooth = relax(distance.iter().map(|d| h(red(*d) - 0.5)).collect(), w, NORMAL_SIGMA * size as f64);
    let mut out = Vec::with_capacity(w * w * 8);
    for ty in 0..w {
        for tx in 0..w {
            let at = |x: usize, y: usize| smooth[y.min(w - 1) * w + x.min(w - 1)];
            let (gx, gy) = (h(at(tx + 1, ty) - at(tx.saturating_sub(1), ty)), h(at(tx, ty + 1) - at(tx, ty.saturating_sub(1))));
            let g = gx.hypot(gy);
            let part = |v: f64| if g > 0.0 { h(f(0.5 + 0.5 * f(v * f(1.0 / g)))) } else { 0.5 };
            for (k, c) in [h(red(stepped(distance[ty * w + tx], w))), part(gx), part(gy), 0.0].into_iter().enumerate() {
                out.extend_from_slice(&to_half(if k == 3 { c } else { stored(c, w) }).to_le_bytes());
            }
        }
    }
    steps(&mut out, w, margin, |_| true);
    out
}

/// Fills in A of the field's texels that are `own`: the steps of R to the other texels of the quad.
fn steps(field: &mut [u8], w: usize, margin: bool, own: impl Fn(usize) -> bool) {
    let red: Vec<f64> = field.chunks_exact(8).map(|t| stored(red(t), w)).collect();
    for i in (0..w * w).filter(|i| own(*i)) {
        let (x, y) = (i % w, i / w);
        let step = |x: usize, y: usize| (red[y.min(w - 1) * w + x.min(w - 1)] - red[i]).abs();
        field[i * 8 + 6..i * 8 + 8].copy_from_slice(&to_half(step(partner(x, margin), y) + step(x, partner(y, margin))).to_le_bytes());
    }
}

/// The widest field, in texels, that Xcode keeps in 10 bits a channel and not in halves: those of the macOS canvases of up to 208 pixels.
const TEN_BITS: usize = 210;

/// How many steps the flood's distances have in such a field to the most a field holds: a 10-bit format of values below 0 and above 1
/// has 510 to 1. (511.5 is worse in 34 of the 36 squares' phases together, and so are half steps; vectors stored in steps between the
/// flood's jumps are too.)
const FLOOD_STEPS: f64 = 510.0;

/// What a field of `w` texels a side keeps of a distance, in pixels: a small one steps from none, and what it steps is a half already. Where
/// no side of the glass lies on the canvas there is no distance to step: it is as far inside as can be. (On 144 sides of squares: 1.55 is a step, 2.58 two and 8.54 eight, but 0.69 is one, 7.66 eight and 8.62 nine.)
fn stepped(d: f64, w: usize) -> f64 {
    if w > TEN_BITS || d.is_infinite() {
        return d;
    }
    let most = FIELD_SCALE * (w - 2) as f64 / 1024.0;
    ((h(0.5 + d / most) - 0.5) * FLOOD_STEPS).round() / FLOOD_STEPS * most
}

/// What a field of `w` texels a side keeps of a value.
pub fn stored(v: f64, w: usize) -> f64 {
    if w > TEN_BITS { v } else { (v * 1023.0).round() / 1023.0 }
}

/// A field texel's R.
fn red(t: &[u8]) -> f64 {
    half_to_f64(u16::from_le_bytes([t[0], t[1]]))
}

/// How many pixels out from its raster the field of a group's lowest layer goes.
const REACH: i32 = 8;

/// The lower layers' share of a texel whose upper field is just at the limit, a pixel outside: measured on squares of all depths, in canvases of
/// 824 and 412 pixels to 0.002, where the texels a step of a half further in are the upper layer's alone and those a step further out the
/// lower one's. In the iPhone's canvas, whose limit is a texel's own, measured too, the texel is the lower layer's. In canvases of 208 pixels and less
/// no texel is at the limit: their distances are in steps, and a pixel is 6.1, 12.3, 24.5 or 45.5 of them. What the numbers come from isn't known.
fn at_limit(size: usize) -> f64 {
    match size {
        824 => 0.4085,
        412 => 0.2725,
        _ => 1.0,
    }
}

/// The sheet the coverage of a group's layers shares on a canvas this wide: 1280 texels wide and high on the iPhone's of 1024, 1024 on macOS's, all of them.
fn coverage_sheet(size: usize) -> i32 {
    if size == 1024 { 1280 } else { crate::sheet::SHEET }
}

/// Whether a group's lowest layer is large enough to be packed by its height, as the others; a smaller one comes last, whatever the canvas. The
/// bound is on its width and height together, and each sheet has its own. On 1,280 one of 462x462 texels comes last and one of 463x463 doesn't, nor do
/// ellipses of 381x558 and 561x379, which have less area than the first; on 1,024 one of 378x377 comes last, ones of 381x380 and 323x446
/// don't, and we take the middle. (Their diagonals would do as well.) What the two have in common isn't known.
fn lowest_in_order(b: &(i32, i32, usize, usize), sheet: i32) -> bool {
    b.2 + b.3 >= if sheet == crate::sheet::SHEET { 758 } else { 925 }
}

/// Where the coverage of each of a group's layers (the lowest first, `boxes` their rasters) lies on the sheet they share, a layer's as
/// `sheet::places` has the images of layers with a fill of their own, in the order the layers are listed. A small lowest layer comes last, however high. One drawn
/// `apart`, of several shapes that fade as one in a group with a shadow, takes its room there, but its blocks start at its own corner.
fn coverage_places(boxes: &[(i32, i32, usize, usize)], apart: &[bool], size: usize) -> Vec<(i32, i32)> {
    let sizes: Vec<_> = boxes.iter().rev().map(|b| (b.2 as i32, b.3 as i32)).collect();
    let sheet = coverage_sheet(size);
    let low_last = boxes.first().is_some_and(|b| !lowest_in_order(b, sheet));
    let places = crate::sheet::places_on(sheet, &sizes, low_last).into_iter().rev();
    places.zip(apart).map(|(p, apart)| p.filter(|_| !apart).map_or((0, 0), |p| (p.1, p.2))).collect()
}

/// The distance field of a group of glass layers' shapes (`pathraster::svg_shapes`; the lowest first): the lowest layer's
/// own (`origins` the corners of their rasters), and over it each other layer's wherever that is less than a pixel outside its shape. A pixel on, the field is a
/// lower layer's again, and the step between the two widens the anti-aliasing of the upper one's glow and rims, not of the
/// lower one's.
pub fn group_field(shapes: &[Vec<Polygon>], size: usize, origins: &[(usize, usize)], boxes: &[(i32, i32, usize, usize)], apart: &[bool], margin: bool) -> Vec<u8> {
    let places = coverage_places(boxes, apart, size);
    let mut fields = shapes.iter().zip(origins).zip(places).map(|((s, o), p)| field_on(s, size, *o, p, shapes.len() == 1, margin));
    let mut out = fields.next().expect("a group has layers");
    let steps_of = |f: &[u8]| f.chunks_exact(8).map(|t| [t[6], t[7]]).collect::<Vec<_>>();
    let mut alone = steps_of(&out);
    // there is none of it further out than that in the pixels the group takes, and the last texels step to none
    let w = size + 2;
    let far = |b: &[(i32, i32, usize, usize)], i: usize| {
        let out = |v: usize, from: i32, to: i32| (from - (v as i32 - 1)).max(v as i32 - to).max(0);
        (
            out(i % w, b.iter().map(|b| b.0).min().unwrap(), b.iter().map(|b| b.0 + b.2 as i32).max().unwrap()),
            out(i / w, b.iter().map(|b| b.1).min().unwrap(), b.iter().map(|b| b.1 + b.3 as i32).max().unwrap()),
        )
    };
    let within = |i: usize| far(boxes, i) == (0, 0);
    let own = |i: usize| { let (x, y) = far(&boxes[..1], i); x.max(y) <= REACH };
    if boxes.len() > 1 {
        (0..w * w).filter(|i| within(*i) && !own(*i)).for_each(|i| out[i * 8..i * 8 + 8].fill(0));
        steps(&mut out, w, margin, own);
    }
    for own in fields {
        let limit = h(0.5 - 1024.0 / size as f64 / FIELD_SCALE);
        let upper = |i: usize| red(&own[i * 8..]) > limit;
        let share = at_limit(size);
        let between = |i: usize| share < 1.0 && red(&own[i * 8..]) == limit;
        for i in (0..out.len() / 8).filter(|i| between(*i)) {
            for k in (0..6).step_by(2).map(|k| i * 8 + k) {
                let v = h((1.0 - share) * red(&own[k..]) + share * red(&out[k..]));
                out[k..k + 2].copy_from_slice(&to_half(v).to_le_bytes());
            }
        }
        for i in (0..out.len() / 8).filter(|i| upper(*i)) {
            out[i * 8..i * 8 + 8].copy_from_slice(&own[i * 8..i * 8 + 8]);
            alone[i] = [own[i * 8 + 6], own[i * 8 + 7]];
        }
        steps(&mut out, size + 2, margin, |i| upper(i) || between(i));
    }
    // after the texels, each one's steps in its own layer's field
    out.extend(alone.concat());
    out
}

/// How wide a group's glass blurs what is below it, as a part of its canvas, for a blur of 1, and the widest Gaussian its passes
/// take, in texels: a wider one is of a smaller copy.
const BACKDROP_SIGMA: f64 = 0.0625;
const BACKDROP_PASS: f64 = 5.25;
/// The most a copy is made smaller by in one step, a wider one in two, by a half in the second. On the iPhone a blur of 0.653, of 7.96 pixels to a
/// texel, is made in one and 0.66 in two; on macOS 0.81 and 0.82.
const BACKDROP_STEP: f64 = 8.0;
/// How much the halving widens what it makes, as a variance in the smaller copy's texels: a quadratic B-spline's 3/4. The passes are that much narrower.
const BACKDROP_HALVING: f64 = 0.75;
/// How many texels to each side a pass is made for, however narrow: how far around the glass the copy goes, and what its weights are parts of.
const BACKDROP_REACH: usize = 15;

/// What a group's glass lets through of the image below it (`size` pixels a side, a pixel's margin of it on each): drawn into a smaller copy
/// where the blur is wider than a pass, blurred across, then down, and read back through a quadratic B-spline.
///
/// The copy is of the part about the glass, whose first pixels and those after its last are in `glass` and may lie off the canvas (`copied_part`).
/// Its texels are counted from the corner of the whole image, `corner` pixels before the canvas's own.
pub fn blurred_below(image: &[[f64; 3]], size: usize, corner: usize, blur: f64, glass: [[i32; 2]; 2]) -> Vec<[f64; 3]> {
    let w = size + 2;
    let sigma = BACKDROP_SIGMA * size as f64 * blur;
    let wide = sigma / BACKDROP_PASS;
    let (small, halved) = (wide > 1.0, wide > BACKDROP_STEP);
    let halvings = if halved { 2 } else { 1 };
    let step = wide / halvings as f64;
    // the part's first texel and how many it has, across and down
    let part = [0, 1].map(|i| copied_part([glass[0][i], glass[1][i]], size, corner, step, halvings));
    // both in a square as wide as the longer
    let (n, lasts) = if small { (part[0].1.max(part[1].1), part.map(|p| p.1 - 1)) } else { (w, [w - 1; 2]) };
    let from = part.map(|p| p.0 as f64 * step - corner as f64);
    let margin = from.map(|v| v + 1.0);
    let mut tile = image.to_vec();
    if halved {
        tile = through_spline(&through_spline(&tile, w, 2 * n, margin, step), 2 * n, n, [0.0; 2], 2.0);
    } else if small {
        tile = through_spline(&tile, w, n, margin, wide);
    }
    let sigma = if halved { (BACKDROP_PASS * BACKDROP_PASS - BACKDROP_HALVING).sqrt() } else { sigma.min(BACKDROP_PASS) };
    let taps = whole_taps(sigma);
    for (step, last) in [(1, lasts[0]), (n, lasts[1])] {
        tile = (0..n * n).map(|o| {
            let i = if step == 1 { o % n } else { o / n };
            // the part's own ends are repeated
            let on = |k: i64| tile[o - i * step + (i as i64 + k).clamp(0, last as i64) as usize * step];
            std::array::from_fn(|c| {
                let tap = |k: i64, side: i64, t: f64| between([(on(side * k)[c], 1.0 - t), (on(side * (k + 1))[c], t)]);
                h(taps.iter().map(|&(k, t, weight)| weight * (tap(k as i64, -1, t) + tap(k as i64, 1, t))).sum())
            })
        }).collect();
    }
    if small {
        return through_spline(&tile, n, size, from.map(|v| -v / wide), 1.0 / wide);
    }
    (0..size * size).map(|i| tile[(i / size + 1) * w + i % size + 1]).collect()
}

/// The part of the image below a group that is copied, along one side: its first texel of the first step, `step` pixels wide, and how many texels the
/// copy has. That is the glass from its first pixel to the one after its last, a pixel more on each side and `BACKDROP_REACH` texels of the copy, but no
/// further than the margin, or that one pixel where the glass itself goes beyond it; on whole texels, and one more.
///
/// Beyond the margin the image only repeats its edge. What of glass far larger than the icon lies further out than a pass reaches is left out, by as many
/// whole texels of the copy as there are: none that is left changes, or moves.
fn copied_part(glass: [i32; 2], size: usize, corner: usize, step: f64, halvings: usize) -> (i64, usize) {
    let at = |v: f64| (v + corner as f64) / step;
    let [low, high] = glass.map(f64::from);
    let (margin, reach, whole) = ([at(-1.0), at(size as f64 + 1.0)], (BACKDROP_REACH * halvings) as f64, halvings as i64);
    let first = (at(low - 1.0) - reach).max(at(low.min(0.0) - 1.0)).floor() as i64 - 1;
    let end = (at(high + 1.0) + reach).min(at(high.max(size as f64) + 1.0)).ceil() as i64 + 1;
    let out = |texels: f64| (texels as i64).max(0) / whole * whole;
    let first = first + out((margin[0] - reach).floor() - 1.0 - first as f64);
    let end = end - out(end as f64 - (margin[1] + reach).ceil() - 1.0);
    (first, ((end - first) as usize).div_ceil(halvings))
}

/// The taps of a pass over the image below a group. Their weights are parts of what the Gaussian has on `BACKDROP_REACH` texels to each side, not of all
/// of it, as the normals' are: 0.9975 of it at 5.12 texels, all of it in the narrow ones.
fn whole_taps(sigma: f64) -> Vec<(usize, f64, f64)> {
    let g = |k: i64| (-((k * k) as f64) / (2.0 * sigma * sigma)).exp() / (sigma * (2.0 * std::f64::consts::PI).sqrt());
    let reach = BACKDROP_REACH as i64;
    let whole: f64 = (-reach..=reach).map(g).sum();
    let mut taps = taps_of(sigma, pairs(sigma));
    taps.iter_mut().for_each(|t| t.2 = f(t.2 / whole));
    taps[0].2 = taps[1..].iter().fold(0.5, |left, t| f(left - t.2));
    taps
}

/// A square image of `n` texels a side drawn into one of `m`, whose corner lies at the first's `from` and whose texels are `by` of the first's
/// apart, through a quadratic B-spline: three texels in two reads, as the shadow's.
fn through_spline(tile: &[[f64; 3]], n: usize, m: usize, from: [f64; 2], by: f64) -> Vec<[f64; 3]> {
    let place = |from: f64, p: usize| {
        let t = from + (p as f64 + 0.5) * by;
        let u = t - t.floor();
        let pair = h(1.0 - h(0.5 * u * u));
        (t.floor() as i64 - 1, ((0.75 - (u - 0.5) * (u - 0.5)) / pair * 256.0).round() / 256.0, pair)
    };
    let places: [Vec<_>; 2] = from.map(|from| (0..m).map(|p| place(from, p)).collect());
    let on = |v: i64| v.clamp(0, n as i64 - 1) as usize;
    (0..m * m).map(|o| {
        let ((i, u, across), (j, v, down)) = (places[0][o % m], places[1][o / m]);
        let read = |c: usize, right: i64, below: i64| {
            let (u, v) = (if right == 1 { 0.0 } else { u }, if below == 1 { 0.0 } else { v });
            let at = |k: i64, l: i64| tile[on(j + 2 * below + l) * n + on(i + 2 * right + k)][c];
            between([(at(0, 0), (1.0 - u) * (1.0 - v)), (at(1, 0), u * (1.0 - v)), (at(0, 1), (1.0 - u) * v), (at(1, 1), u * v)])
        };
        std::array::from_fn(|c| {
            let row = |below| crate::glass::mix(read(c, 1, below), read(c, 0, below), across);
            crate::glass::mix(row(1), row(0), down)
        })
    }).collect()
}

/// The tile's texels to a canvas pixel, and how far down and right of its layer a shadow falls, in pixels.
const SHADOW_TEXELS: f64 = 240.0;
fn shadow_scale(size: usize) -> f64 {
    SHADOW_TEXELS / size as f64
}
const SHADOW_OFFSET: f64 = 16.0;
/// The blur's taps on each side of a texel: their distance in texels and weight, each read bilinearly. They are a Gaussian of
/// 5.25 texels two texels a tap, but for the first, which both sides take of the texel itself and its neighbour.
const SHADOW_TAPS: [(f64, f64); 6] = [(0.6626, 0.1255789), (2.47734, 0.1356344), (4.459274, 0.1054561), (6.441315, 0.0710092), (8.423508, 0.04140896), (10.4059, 0.02091247)];
const SHADOW_REACH: usize = 11;

/// Where a canvas point's shadow lies in the tile its layer is drawn into, small, to be blurred: the tile's texels sit on one
/// grid whatever the layer.
pub fn shadow_point((x, y): (f64, f64), size: usize) -> (f64, f64) {
    let (by, off) = (shadow_scale(size), SHADOW_OFFSET * size as f64 / 1024.0);
    ((x + off) * by, (y + off) * by)
}

/// The drop shadow on a `size` canvas, as R8 texels, of layers whose polygons are laid out by `shadow_point`. A layer's mask is
/// its alpha: a translucent fill casts a lighter shadow.
pub fn shadow(layers: &[(Vec<Polygon>, f64, u32)], size: usize) -> Vec<u8> {
    blurred(layers, size, |t| [t[3]]).into_iter().flatten().collect()
}

/// The layer-colour shadow: the same blur of the layers' own colours, given in Display P3 (`Polygon::make_p3`), as RGBA, the colour not multiplied by its alpha. The tile
/// holds Display P3 and is taken back to sRGB as it is read, so its 8 bits leave each channel its own noise, but for greys'.
pub fn colour_shadow(layers: &[(Vec<Polygon>, f64, u32)], size: usize) -> Vec<[f64; 4]> {
    let back = |t: [u8; 4]| {
        let [r, g, b, a] = t.map(|v| h(v as f64 / 255.0));
        let [r, g, b] = if a > 0.0 { from_p3([h(r / a), h(g / a), h(b / a)]) } else { [0.0; 3] };
        [r, g, b, a]
    };
    blurred(layers, size, |t| t).into_iter().map(back).collect()
}

/// The layers' tiles, each with its layer's opacity and blend mode, blurred across then down, and read back over one another through a quadratic
/// B-spline: what `take` keeps of a texel, premultiplied, the last of it alpha. Every step is stored in 8 bits.
fn blurred<const N: usize>(layers: &[(Vec<Polygon>, f64, u32)], size: usize, take: impl Fn([u8; 4]) -> [u8; N]) -> Vec<[u8; N]> {
    const R: usize = SHADOW_REACH;
    // the tile's texel (0, 0) with room for the blur about it, an even number: edges are smoothed by quads of the tile
    const EDGE: usize = R + 3;
    let n = (size as f64 * shadow_scale(size)).ceil() as usize + 2 * EDGE;
    let round = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    let blur = |t: &[[u8; N]], step: usize| -> Vec<[u8; N]> {
        let mut out = vec![[0; N]; n * n];
        for y in R..n - R {
            for x in R..n - R {
                let o = y * n + x;
                out[o] = std::array::from_fn(|c| {
                    // a tap is read between two texels, by 256ths, into a half
                    let tap = |near: usize, far: usize, f: f64| h(between_bytes(t[near][c] as f64 * (1.0 - f) + t[far][c] as f64 * f));
                    let sum: f64 = SHADOW_TAPS.iter().map(|(at, w)| {
                        let (i, f) = (*at as usize, (at.fract() * 256.0).round() / 256.0);
                        w * (tap(o + i * step, o + (i + 1) * step, f) + tap(o - i * step, o - (i + 1) * step, f))
                    }).sum();
                    round(255.0 * sum)
                });
            }
        }
        out
    };
    let mut acc = vec![[0.0f64; N]; size * size];
    for (layer, opacity, blend) in layers {
        // the quads its edges are smoothed by start at the layer's corner, to the nearest texel
        let odd = |at: f64| (at.round() as i32).rem_euclid(2);
        let (l, t) = crate::pathraster::extent(layer.iter()).map_or((0, 0), |e| (odd(e.0), odd(e.1)));
        let (edge, wide) = (-(EDGE as i32), n + l as usize);
        let tile = tile(layer, (edge - l, edge - t, wide, n + t as usize));
        let tile: Vec<[u8; N]> = tile.chunks_exact(wide).skip(t as usize).flat_map(|row| &row[l as usize..]).map(|t| take(*t)).collect();
        let tile = blur(&blur(&tile, 1), n);
        let opacity = h(*opacity);
        // the spline's three texels in two reads: the one before the nearest and the nearest at once, by 256ths between them, and
        // the one after. For a pixel, the first texel, how far on to the next, and the weight of the two.
        let place = |p: usize| {
            let t = (p as f64 + 0.5) * shadow_scale(size) + EDGE as f64;
            let f = t.fract();
            let pair = h(1.0 - h(0.5 * f * f));
            let on = (0.75 - (f - 0.5) * (f - 0.5)) / pair;
            (t as usize - 1, (on * 256.0).round() / 256.0, pair)
        };
        for y in 0..size {
            let (j, v, down) = place(y);
            for x in 0..size {
                let (i, u, across) = place(x);
                if (0..9).all(|k| tile[(j + k / 3) * n + i + k % 3][N - 1] == 0) {
                    continue;
                }
                // a read of a pair of columns or the third, and of a pair of rows or the third
                let read = |c: usize, right: usize, below: usize| {
                    let (u, v) = (if right == 1 { 0.0 } else { u }, if below == 1 { 0.0 } else { v });
                    let at = |k: usize, l: usize| tile[(j + 2 * below + l).min(n - 1) * n + i + 2 * right + k][c] as f64;
                    h(between_bytes((at(0, 0) * (1.0 - u) + at(1, 0) * u) * (1.0 - v) + (at(0, 1) * (1.0 - u) + at(1, 1) * u) * v))
                };
                let t: [f64; N] = std::array::from_fn(|c| {
                    let row = |below| mix(read(c, 1, below), read(c, 0, below), across);
                    mix(row(1), row(0), down)
                });
                // a layer's is a half as it is read, there times its opacity, and the image it is drawn into has 8 bits
                let (t, d) = (t.map(|v| h(h(v) * opacity)), acc[y * size + x]);
                let blended = (*blend != 0).then(|| {
                    let whole = |v: [f64; N]| if N == 4 { [v[0], v[1], v[2], v[N - 1]] } else { [0.0, 0.0, 0.0, v[N - 1]] };
                    crate::glass::blended(*blend, whole(d.map(h)), whole(t), true)
                });
                acc[y * size + x] = std::array::from_fn(|c| round(255.0 * blended.map_or_else(|| h(t[c] + h(d[c]) * h(1.0 - t[N - 1])), |b| b[4 - N + c])) as f64 / 255.0);
            }
        }
    }
    acc.iter().map(|t| t.map(|v| round(255.0 * v))).collect()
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
        let sq = |x: f64, y: f64, w: f64| Polygon { colour: [0.0; 3], rings: vec![vec![(x, y), (x + w, y), (x + w, y + w), (x, y + w)]], even_odd: false, gradient: None, opacity: 1.0, clips: vec![], reach: None, points: None, primitive: None, within: None, cut: None, from: None, wide: None, past: false, even: false, faint: 1.0, about: None, outline: None, way: None, place: None, veil: None, blend: 0, layer: 0, path: None, picture: None };
        let length = |p: &[Polygon]| outline(p).iter().map(|(a, b)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()).sum::<f64>();
        assert!((length(&[sq(0.0, 0.0, 10.0), sq(5.0, 5.0, 10.0)]) - 60.0).abs() < 1e-6);
        assert!((length(&[sq(0.0, 0.0, 10.0), sq(2.0, 2.0, 5.0)]) - 40.0).abs() < 1e-6);
    }

    /// A straight edge's distance from the share of a texel it covers, and back.
    #[test]
    fn edge_distances() {
        assert!((edge_distance(0.0, 0.8) - 0.3).abs() < 1e-9);
        assert!(edge_distance(0.75, 0.5).abs() < 1e-9);
        // a corner of the texel: 1/32 of it, cut at 45 degrees, is 1/4 along each side
        let r = std::f64::consts::FRAC_1_SQRT_2;
        assert!((edge_distance(1.0, 1.0 / 32.0) - (0.25 * r - r)).abs() < 1e-9);
    }

    /// Half-way between two halves a read takes the one further from zero, whichever is even; elsewhere it is a store's.
    #[test]
    fn reads_between_texels() {
        let place = 2f64.powi(-10);
        assert_eq!([0.5, 1.5, -0.5, -1.5].map(|n: f64| fetch(n.signum() + n * place)), [1.0 + place, 1.0 + 2.0 * place, -1.0 - place, -1.0 - 2.0 * place]);
        assert_eq!([0.5, 1.5].map(|n| h(1.0 + n * place)), [1.0, 1.0 + 2.0 * place]);
        assert_eq!([0.4, 0.6, 1.0].map(|n| fetch(1.0 + n * place)), [1.0, 1.0 + place, 1.0 + place]);
    }

    /// Between texels of halves each one's part loses what lies past a half's last places at the larger part's size, which shows
    /// where their signs differ; between bytes the sum is kept to a sixteenth of one.
    #[test]
    fn parts_of_a_read() {
        let (a, b) = (1025.0 / 2048.0, -1025.0 / 262144.0);
        assert_eq!(between([(a, 0.75), (b, 0.25)]), 1534.0 / 4096.0);
        assert_eq!(fetch(a * 0.75 + b * 0.25), 1533.0 / 4096.0);
        assert_eq!(between([(0.0, 0.5), (0.0, 0.5)]), 0.0);
        assert_eq!([100.0, 100.03, 100.03125].map(|v: f64| between_bytes(v) * 4080.0), [1600.0, 1600.0, 1601.0]);
    }

    /// Along an upright side the gradient's sum isn't quite zero, as the halves it is added up in lose a place on the way; a level
    /// one's is.
    #[test]
    fn gradients_in_halves() {
        let alpha = h(0.9);
        let side = |x: i64| [0.0, alpha, 1.0][(x + 1) as usize];
        assert_eq!(sobel(|x, _| side(x)), (4.0, -1.0 / 1024.0));
        assert_eq!(sobel(|_, y| side(y)), (0.0, 4.0));
    }

    /// Seeds' lengths beside sides along an axis, as Xcode's of our squares: a half's last place short of 0.5 - a.
    #[test]
    fn seed_distances() {
        for (alpha, length) in [(0.34961, -0.15027), (0.64990, 0.14978), (0.78320, 0.28296), (0.21692, -0.28271), (1.0, 0.468506), (0.0, -0.468506)] {
            assert!((seed_distance(0.0, alpha) - length).abs() < 1e-5, "{alpha}: {}", seed_distance(0.0, alpha));
        }
    }

    /// A whole texel beside a side has a seed of its own while the side leaves next to nothing of the next one covered.
    #[test]
    fn whole_texels_seeds() {
        let inside = |alpha: f64| {
            let mask: Vec<f64> = (0..64).map(|i| [0.0, 0.0, 0.0, alpha, 1.0, 1.0, 1.0, 1.0][i % 8]).collect();
            flood(&mask, 8)[3 * 8 + 4].unwrap()
        };
        assert_eq!(inside(0.0075), 0.468505859375);
        assert!((inside(0.043) - (1.0 - 0.4568)).abs() < 1e-3, "{}", inside(0.043));
    }

    /// Beside a side at 45 degrees through the texels' corners, each half covered, the next texel out is a pixel from its seed and
    /// not 0.7071 from the side; with 127 of 255 covered it is that.
    #[test]
    fn half_covered_seeds() {
        let next = |alpha: f64| {
            let mask: Vec<f64> = (0..400i32).map(|i| match i % 20 + i / 20 - 20 { 0 => h(alpha / 255.0), d if d > 0 => 1.0, _ => 0.0 }).collect();
            flood(&mask, 20)[10 * 20 + 9].unwrap()
        };
        assert!((next(128.0) + 1.0).abs() < 3e-3, "{}", next(128.0));
        assert!((next(127.0) + 0.7071).abs() < 5e-3, "{}", next(127.0));
    }

    /// A large layer under 36 squares, each a layer: the odd columns and rows the squares' coverage starts on are those at which Xcode's corners come
    /// out right, on a canvas of 824 pixels, where the large one is on the sheet and the squares are in two rows, and on one of 412, where it isn't.
    #[test]
    fn coverage_on_its_sheet() {
        let odd = |large: usize, small: usize| {
            let boxes: Vec<_> = (0..37).map(|i| if i == 0 { (60, 60, large, large) } else { (100, 100, small, small) }).collect();
            let places = coverage_places(&boxes, &[false; 37], 824);
            places[1..].iter().rev().map(|p| (p.0 % 2 + 2 * (p.1 % 2)).to_string()).collect::<String>()
        };
        assert_eq!(odd(717, 47), "232323232323232323230101010101010101");
        assert_eq!([odd(717, 48), odd(359, 24)], ["2".repeat(36), "0".repeat(36)]);
        // the lowest is packed by its height only where it is large: one of 359x437 texels moves the others, one of 363x360 doesn't, nor one of
        // 325x496 on the iPhone, whose sheet is larger
        let first = |w: usize, h: usize, size: usize| coverage_places(&[(200, 200, w, h), (300, 300, 28, 28)], &[false; 2], size)[1];
        assert_eq!([first(359, 437, 824), first(363, 360, 412), first(325, 496, 1024), first(446, 543, 1024)], [(361, 0), (0, 0), (0, 0), (448, 0)]);
        // circles of one icon and the next: on the larger sheet one of a smaller share of it is packed by its height
        assert_eq!([first(378, 377, 824), first(381, 380, 824), first(462, 462, 1024), first(463, 463, 1024)], [(0, 0), (383, 0), (0, 0), (465, 0)]);
        // nor is it a layer's area: these ellipses of the iPhone's sheet have less than that circle of 462
        assert_eq!([first(323, 446, 824), first(381, 558, 1024), first(561, 379, 1024)], [(325, 0), (383, 0), (563, 0)]);
        // a circle 307 texels wide moves the layer listed before it, but not where that one's two shapes fade as one over a shadow
        let moved = |apart: bool| coverage_places(&[(615, 245, 178, 178), (253, 285, 307, 307), (446, 406, 242, 282)], &[false, false, apart], 824)[2];
        assert_eq!([moved(false), moved(true)], [(309, 0), (0, 0)]);
    }

    /// Beside a side at 45 degrees the distances are to the side: an odd row out from the seeds, theirs less a row's 0.7071,
    /// where the nearest seed is 0.83 away. Three rows in, where it is 2.49 away, they are to the seed.
    #[test]
    fn distances_to_a_diagonal() {
        let mask: Vec<f64> = (0..400i32).map(|i| match i % 20 + i / 20 - 20 { 0 => 0.8047, d if d > 0 => 1.0, _ => 0.0 }).collect();
        let distances = flood(&mask, 20);
        for (row, want) in [(-1, -0.441), (0, 0.267), (1, 0.973), (2, 1.680), (3, 2.490)] {
            let d = distances[(10 * 20 + 10 + row) as usize].unwrap();
            assert!((d - want).abs() < 2e-3, "{row}: {d}");
        }
    }

    /// The normals' blur at the sizes whose passes Xcode's images pin: a fraction of a tap is a whole number of 256ths.
    #[test]
    fn normals_blur() {
        let fractions = |sigma: f64| taps(sigma).iter().map(|t| (t.1 * 256.0) as u32).collect::<Vec<_>>();
        assert_eq!(taps(0.52), [(0, 61.0 / 256.0, 0.5)]);
        assert_eq!(fractions(1.04).len(), 2);
        assert_eq!(fractions(3.5), [168, 115, 105, 95]);
        assert!((passes(0.005 * 824.0)[1] - 2.173).abs() < 1e-3);
        assert_eq!(passes(0.005 * 1024.0), [3.5, 3.5]);
        // what the reach cuts off goes to the first tap
        assert!((taps(3.5).iter().map(|t| t.2).sum::<f64>() - 0.5).abs() < 1e-7 && taps(3.5)[0].2 > 0.18);
    }

    /// A square's field: distances inside from the coverage, normals straight at a side's middle and rounded near a corner; and
    /// two layers', where the upper one's reaches less than a pixel past its edge.
    #[test]
    fn square_fields() {
        let sq = |x: f64, w: f64| vec![Polygon { colour: [0.0; 3], rings: vec![vec![(x, x), (x + w, x), (x + w, x + w), (x, x + w)]], even_odd: false, gradient: None, opacity: 1.0, clips: vec![], reach: None, points: None, primitive: None, within: None, cut: None, from: None, wide: None, past: false, even: false, faint: 1.0, about: None, outline: None, way: None, place: None, veil: None, blend: 0, layer: 0, path: None, picture: None }];
        let at = |f: &[u8], x: usize, y: usize| {
            let o = ((y + 1) * 98 + x + 1) * 8;
            [0, 1, 2].map(|c| half_to_f64(u16::from_le_bytes([f[o + 2 * c], f[o + 2 * c + 1]])))
        };
        // the field's distances are in 1024ths of the canvas
        let distance = |t: [f64; 3]| (t[0] - 0.5) * FIELD_SCALE * 96.0 / 1024.0;
        let one = field(&sq(16.0, 64.0), 96, (16, 16), false, false);
        let side = at(&one, 48, 20);
        assert!((distance(side) - 4.5).abs() < 0.15, "{side:?}");
        assert!((side[1] - 0.5).abs() < 0.01 && side[2] > 0.999, "{side:?}");
        // beside the corner's diagonal the exact normal is the top side's; the blurred one leans, by a texel's reach at this size
        let corner = at(&one, 24, 23);
        assert!(corner[1] > 0.52 && corner[2] > 0.9, "{corner:?}");
        let straight = at(&one, 27, 22);
        assert!((straight[1] - 0.5).abs() < 0.001 && straight[2] == 1.0, "{straight:?}");
        let two = group_field(&[sq(16.0, 64.0), sq(40.0, 16.0)], 96, &[(16, 16), (40, 40)], &[(16, 16, 64, 64), (40, 40, 16, 16)], &[false; 2], false);
        assert!((distance(at(&two, 48, 39)) + 0.5).abs() < 0.11, "the pixel outside the upper square");
        assert_eq!(at(&two, 48, 38), at(&one, 48, 38));
    }

    /// The end of a wedge between two shapes, as two of our icons have it: Xcode's image of the first is lit from the texel in the middle, that of
    /// the second isn't.
    #[test]
    fn ends_of_wedges() {
        let middle = |alphas: [f64; 25]| flood(&alphas.map(h), 5)[12].unwrap();
        let lit = [1.0, 1.0, 0.518, 0.58, 1.0, 1.0, 1.0, 0.58, 1.0, 1.0, 1.0, 1.0, 0.823, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
        let dark = [1.0, 1.0, 0.82, 0.62, 1.0, 1.0, 1.0, 0.82, 0.89, 1.0, 1.0, 1.0, 0.839, 1.0, 1.0, 1.0, 1.0, 0.886, 1.0, 1.0, 1.0, 1.0, 0.941, 1.0, 1.0];
        // 0.323 inside its own edge; and its distance from the edge of the texel over it
        assert_eq!([middle(lit), middle(dark)], [0.322998046875, 0.8563790181173454]);
    }

    /// Two sides whose texels are 0.0471 and 0.894 covered, on a canvas of 208: how many steps inside the texels from there on are in Xcode's images.
    /// Distances rounded at the seeds, or between the flood's jumps, come to 15 in the fourth of the one and 14 in the third of the other. The second
    /// of the other, 8.52, is 8 by the half; the images can't tell it from 9, but the step to it from the first is 6.
    #[test]
    fn small_canvases_keep_distances_in_steps() {
        let steps = |alpha: f64| {
            let mask: Vec<f64> = (0..34 * 34).map(|i| match i % 34 { 0 | 1 => 0.0, 2 => alpha, _ => 1.0 }).collect();
            let d = flood(&mask, 34);
            [2, 3, 4, 5].map(|x| (stepped(d[4 * 34 + x].unwrap(), 210) / (FIELD_SCALE * 208.0 / 1024.0) * FLOOD_STEPS).round() as i32)
        };
        assert_eq!([steps(12.0 / 255.0), steps(0.894)], [[-3, 3, 9, 16], [2, 8, 15, 21]]);
        assert_eq!(stepped(0.3, 414), 0.3);
    }

    /// No distance in a small canvas's steps is just the limit up to which an upper layer's field counts, and one in a canvas of 824 pixels can be.
    #[test]
    fn no_step_is_the_limit() {
        let limit = |size: usize| h(0.5 - 1024.0 / size as f64 / FIELD_SCALE);
        for size in [208, 104, 52, 28] {
            let most = FIELD_SCALE * size as f64 / 1024.0;
            assert!((0..=510).all(|k| h(0.5 + stepped(-(k as f64) / FLOOD_STEPS * most, size + 2) / most) != limit(size)), "{size}");
            assert_eq!(at_limit(size), 1.0);
        }
        assert_eq!(h(0.5 + stepped(-1.0, 826) / (FIELD_SCALE * 824.0 / 1024.0)), limit(824));
    }

    /// A square whose top side covers 0.912 of its texels and its left side 0.012: two texels over the top, in the first whole column, a texel is 1.72
    /// from the corner's seed, and Xcode's image has nothing there. By that seed's slanted edge it would be 1.05.
    #[test]
    fn beside_a_corner() {
        let cover = |v: usize, edge: f64| match v { 0..=7 => 0.0, 8 => edge, _ => 1.0 };
        let mask: Vec<f64> = (0..400).map(|i| h((cover(i % 20, 0.012) * cover(i / 20, 0.912) * 255.0).round() / 255.0)).collect();
        let d = flood(&mask, 20);
        assert_eq!([d[6 * 20 + 9], d[6 * 20 + 10], d[7 * 20 + 9]], [Some(-1.7187239905036633), Some(-1.5859375), Some(-0.3175870164077955)]);
    }

    /// Two shapes that meet along a slanted line are lit as one: what their edges leave uncovered between them is no outline.
    #[test]
    fn a_seam_is_no_outline() {
        let of = |a: f64, b: f64, c: f64, d: f64| Polygon { colour: [0.0; 3], rings: vec![vec![(a, 16.0), (b, 16.0), (c, 80.0), (d, 80.0)]], ..crate::pathraster::filled(vec![]) };
        let one = |shapes: &[Polygon]| field(shapes, 256, (16, 16), false, false);
        let (whole, two) = (one(&[of(16.0, 80.0, 80.0, 16.0)]), one(&[of(16.0, 44.3, 51.9, 16.0), of(44.3, 80.0, 80.0, 51.9)]));
        let off = whole.chunks_exact(8).zip(two.chunks_exact(8)).map(|(a, b)| (red(a) - red(b)).abs() * FIELD_SCALE * 256.0 / 1024.0).fold(0.0, f64::max);
        // (red is a half, whose steps are 0.05 pixels here)
        assert!(off <= 0.25, "{off} pixels");
    }

    /// Glass larger than the canvas, no side of it on it, is all inside, on a small canvas as on a large one.
    #[test]
    fn no_side_on_the_canvas() {
        for size in [208, 412] {
            let side = size as f64 + 5.0;
            let over = Polygon { colour: [0.0; 3], rings: vec![vec![(-5.0, -5.0), (side, -5.0), (side, side), (-5.0, side)]], ..crate::pathraster::filled(vec![]) };
            assert!(field(&[over], size, (0, 0), true, false).chunks_exact(8).all(|t| red(t) == 1.0), "{size}");
        }
    }

    /// What a group's glass blurs: a plain image stays as it is, one white on its left half is a middling grey where the halves meet, and the blur
    /// is as wide as its setting says.
    #[test]
    fn blurs_below() {
        let size = 256;
        let image = |of: &dyn Fn(usize) -> f64| (0..(size + 2) * (size + 2)).map(|i| [of(i % (size + 2)); 3]).collect::<Vec<_>>();
        for (blur, want) in [(0.2, [0.79345703125, 0.5654296875, 0.4345703125, 0.126708984375]), (0.3, [0.775390625, 0.54443359375, 0.45556640625, 0.166015625]), (1.0, [0.8466796875, 0.513671875, 0.486328125, 0.1383056640625])] {
            let all = [[0; 2], [size as i32; 2]];
            let plain = blurred_below(&image(&|_| 0.5), size, 0, blur, all);
            let half = blurred_below(&image(&|x| if x < size / 2 + 1 { 1.0 } else { 0.0 }), size, 0, blur, all);
            let row = |x: usize| half[size / 2 * size + x][0];
            assert!(plain.iter().all(|p| *p == [0.5; 3]));
            let wide = (size as f64 / 16.0 * blur) as usize;
            assert_eq!([size / 2 - wide, size / 2 - 1, size / 2, size / 2 + wide].map(row), want);
        }
        // how far a pass reaches, as Xcode's images show it: the texel each side's last tap ends in
        assert_eq!([0.52, 0.64, 1.143, 1.28, 1.92, 1.95, 3.25, 3.84, 5.25].map(|sigma| 2 * pairs(sigma) - 1), [1, 3, 3, 5, 5, 7, 7, 11, 11]);
    }

    /// The copy of what is below glass 50 times as large as the icon is no larger than what a pass reaches, and gives the image that glass a little over the
    /// icon's edges does, whose copy is as large as it ever was.
    #[test]
    fn copies_of_bounded_size() {
        let part = |low: i32, high: i32, size: usize, corner: usize, blur: f64| {
            let wide = BACKDROP_SIGMA * size as f64 * blur / BACKDROP_PASS;
            let halvings = if wide > BACKDROP_STEP { 2 } else { 1 };
            (copied_part([low, high], size, corner, wide / halvings as f64, halvings), wide)
        };
        let little = [(-24, 319, 1024, 0, 1.0), (-17, 1041, 1024, 0, 1.0), (-60, 1084, 1024, 0, 1.0), (-17, 841, 824, 100, 1.0), (-17, 841, 824, 100, 0.12), (-17, 225, 208, 24, 1.0)];
        assert_eq!(little.map(|(low, high, size, corner, blur)| part(low, high, size, corner, blur).0), [(-6, 45), (-4, 88), (-12, 96), (15, 90), (68, 734), (1, 101)]);
        for (size, corner, blur) in [(1024, 0, 1.0), (1024, 0, 0.083), (824, 100, 1.0), (824, 100, 0.102), (208, 24, 1.0), (104, 12, 0.85)] {
            let far = 25 * size as i32;
            for (low, high) in [(-far, far), (-far, 40), (40, far), (i32::MIN, i32::MAX)] {
                let ((first, texels), wide) = part(low, high, size, corner, blur);
                assert!(wide > 1.0 && texels as f64 <= (size + 2) as f64 / wide + 2.0 * (BACKDROP_REACH + 3) as f64, "{size} {blur} {low}..{high}: {texels} texels from {first}");
            }
        }
        for (size, corner, blur) in [(208, 24, 1.0), (256, 0, 0.35), (824, 100, 1.0)] {
            let image: Vec<_> = (0..(size + 2) * (size + 2)).map(|i| { let (x, y) = (i % (size + 2), i / (size + 2)); [((x / 23 + y / 31) % 2) as f64, (x % 64) as f64 / 64.0, (y * 7 % 50) as f64 / 50.0] }).collect();
            let over = |by: i32| blurred_below(&image, size, corner, blur, [[-by; 2], [size as i32 + by; 2]]);
            // the one a little over the edges goes further out than a pass reaches, is copied whole, and begins at an even texel where the other does
            let (first, wide) = (|by: i32| part(-by, size as i32 + by, size, corner, blur).0.0, part(0, size as i32, size, corner, blur).1);
            let far = size as i32 * 25;
            let little = ((13.0 * wide) as i32..).find(|by| (first(*by) - first(far)) % 2 == 0).unwrap();
            assert!(first(far) < first(little), "{size}");
            assert!(over(far) == over(little), "{size}");
        }
    }

    /// The strength of a neutral shadow, in 1024ths of the canvas's white, beside a square of 600 pixels, as Xcode's image
    /// of it shows.
    #[test]
    fn shadows() {
        let cast = |d: &str| {
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><path d="{d}"/></svg>"##);
            let tile = crate::pathraster::svg_polygons(svg.as_bytes(), &|x, y| shadow_point((x, y), 1024)).unwrap();
            let s = shadow(&[(tile, 1.0, 0)], 1024);
            move |x: usize| (s[526 * 1024 + x] as f64 / 255.0 * 102.4).round() as i32
        };
        let square = cast("M212 212H812V812H212Z");
        assert_eq!([190, 200, 211, 812, 828, 848, 870, 890].map(&square), [4, 10, 22, 78, 50, 17, 1, 0]);
    }

    /// A shadow's 255ths beside a rectangle 400 by 300, where the spline taken exactly gives the other side of a tie, as Xcode's
    /// image of it in a colour shows.
    #[test]
    fn shadow_read_in_two() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><path d="M300 300H700V600H300Z"/></svg>"##;
        let tile = crate::pathraster::svg_polygons(svg, &|x, y| shadow_point((x, y), 1024)).unwrap();
        let s = shadow(&[(tile, 1.0, 0)], 1024);
        assert_eq!([s[450 * 1024 + 743], s[662 * 1024 + 500]], [26, 2]);
    }

    /// The derived field and shadow against Visor's captured pass034 and pass038 when `GLASS_DUMPS_VISOR` names the folder.
    #[test]
    fn visor_field_and_shadow_near_capture() {
        let Ok(dir) = std::env::var("GLASS_DUMPS_VISOR") else { return };
        let polys = crate::pathraster::probe::visor();
        let (field_cap, shadow_cap) = (read(&dir, "pass034-"), read(&dir, "pass038-"));
        let f = field(&polys, 1024, (204, 204), false, false);
        assert_eq!(f.len(), field_cap.len());
        // R inside the shape (captured R >= 0.5 - 3/409.6): exact or one half ulp
        let (mut inside_n, mut exact, mut within1) = (0, 0, 0);
        for i in (0..f.len()).step_by(8) {
            let cap = crate::colour::half_to_f64(u16::from_le_bytes([field_cap[i], field_cap[i + 1]]));
            if cap < 0.5 - 3.0 / FIELD_SCALE {
                continue;
            }
            let got = crate::colour::half_to_f64(u16::from_le_bytes([f[i], f[i + 1]]));
            inside_n += 1;
            exact += (got == cap) as usize;
            within1 += ((got - cap).abs() <= 1.0 / 2048.0 + 1e-9) as usize;
        }
        eprintln!("Visor field R inside: exact {exact}/{inside_n}, within one half ulp {within1}/{inside_n}");
        assert!(exact * 100 >= inside_n * 90 && within1 * 1000 >= inside_n * 995);
        let sh = shadow(&crate::pathraster::probe::visor_layers(&|x, y| shadow_point((x, y), 1024)).map(|l| (l, 1.0, 0)), 1024);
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

    /// A side on the canvas's edge or a pixel inside it lights nothing, and one that crosses it lights from there on.
    #[test]
    fn sides_at_the_canvas_s_edge() {
        let cut = |a, b| off_the_edge((a, b), 1024.0);
        assert_eq!(cut((0.0, 100.0), (0.0, 900.0)), None);
        assert_eq!(cut((1023.0, 100.0), (1023.0, 900.0)), None);
        assert_eq!(cut((2.0, 100.0), (2.0, 900.0)), Some(((2.0, 100.0), (2.0, 900.0))));
        let (a, b) = cut((-60.0, 300.0), (500.0, 300.0)).unwrap();
        assert!((a.0 - 1.0).abs() < 1e-5 && b == (500.0, 300.0));
    }
}
