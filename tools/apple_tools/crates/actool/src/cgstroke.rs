//! Stroke outlines as CoreGraphics' public `CGPath.copy(strokingWithWidth:)`
//! builds them, found black-box from the outlines it returns: offsets of
//! lines and cubics on each side, joins, caps and closed contours. A stroke
//! wider than one pixel is drawn as the nonzero fill of its outline
//! (docs/clean-room/actool.md, "Strokes"; the research is on the branch
//! `coregraphics-fills-research`).

use crate::cgraster::{Element, Point};

type P = (f64, f64);
const KAPPA: f64 = 0.5522847498307935;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Join {
    Miter,
    Round,
    Bevel,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub join: Join,
    pub cap: Cap,
    pub miter_limit: f64,
}

#[derive(Clone, Copy, Debug)]
enum Seg {
    Line(P, P),
    Cubic([P; 4]),
}

#[derive(Clone, Copy, Debug)]
enum El {
    M(P),
    L(P),
    C(P, P, P),
    H,
}

fn dist(a: P, b: P) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}
fn norm(v: P) -> P {
    let l = v.0.hypot(v.1);
    (v.0 / l, v.1 / l)
}
fn unit(a: P, b: P) -> P {
    norm((b.0 - a.0, b.1 - a.1))
}
fn bez(q: &[P; 4], t: f64) -> P {
    let u = 1.0 - t;
    let f = |i: usize| {
        let c = |p: P| if i == 0 { p.0 } else { p.1 };
        u * u * u * c(q[0]) + 3.0 * u * u * t * c(q[1]) + 3.0 * u * t * t * c(q[2]) + t * t * t * c(q[3])
    };
    (f(0), f(1))
}
fn d1(q: &[P; 4], t: f64) -> P {
    let u = 1.0 - t;
    let f = |i: usize| {
        let c = |p: P| if i == 0 { p.0 } else { p.1 };
        3.0 * u * u * (c(q[1]) - c(q[0])) + 6.0 * u * t * (c(q[2]) - c(q[1])) + 3.0 * t * t * (c(q[3]) - c(q[2]))
    };
    (f(0), f(1))
}
/// The true offset point at t: the curve point moved d along the left normal.
fn off(q: &[P; 4], t: f64, d: f64) -> P {
    let n = norm(d1(q, t));
    let p = bez(q, t);
    (p.0 - n.1 * d, p.1 + n.0 * d)
}
fn inter(p: P, u: P, q: P, v: P) -> Option<P> {
    let det = u.0 * v.1 - u.1 * v.0;
    if det.abs() < 1e-14 {
        return None;
    }
    let s = ((q.0 - p.0) * v.1 - (q.1 - p.1) * v.0) / det;
    Some((p.0 + s * u.0, p.1 + s * u.1))
}
/// The sub-curve on [a, b], by de Casteljau.
fn sub(q: &[P; 4], a: f64, b: f64) -> [P; 4] {
    let split = |q: &[P; 4], t: f64| -> ([P; 4], [P; 4]) {
        let l = |p: P, r: P| ((1.0 - t) * p.0 + t * r.0, (1.0 - t) * p.1 + t * r.1);
        let (a1, b1, c1) = (l(q[0], q[1]), l(q[1], q[2]), l(q[2], q[3]));
        let (d1, e1) = (l(a1, b1), l(b1, c1));
        let f = l(d1, e1);
        ([q[0], a1, d1, f], [f, e1, c1, q[3]])
    };
    let r = if b < 1.0 { split(q, b).0 } else { *q };
    if a > 0.0 { split(&r, a / b).1 } else { r }
}
/// Distance from p to the curve f on [0, 1]: a sampled minimum refined by
/// ternary search.
fn nearest(f: impl Fn(f64) -> P, p: P) -> f64 {
    let n = 400;
    let best = (0..=n).min_by(|&i, &j| dist(f(i as f64 / n as f64), p).total_cmp(&dist(f(j as f64 / n as f64), p))).unwrap();
    let (mut lo, mut hi) = (((best as f64 - 1.0) / n as f64).max(0.0), ((best as f64 + 1.0) / n as f64).min(1.0));
    for _ in 0..80 {
        let (a, b) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
        if dist(f(a), p) < dist(f(b), p) {
            hi = b;
        } else {
            lo = a;
        }
    }
    dist(f((lo + hi) / 2.0), p)
}

fn seg_end(s: &Seg) -> P {
    match *s {
        Seg::Line(_, b) => b,
        Seg::Cubic(q) => q[3],
    }
}
fn seg_start(s: &Seg) -> P {
    match *s {
        Seg::Line(a, _) => a,
        Seg::Cubic(q) => q[0],
    }
}
fn rev(s: &Seg) -> Seg {
    match *s {
        Seg::Line(a, b) => Seg::Line(b, a),
        Seg::Cubic(q) => Seg::Cubic([q[3], q[2], q[1], q[0]]),
    }
}
/// Unit tangents at the start and end, falling back past coincident
/// control points.
fn seg_dirs(s: &Seg) -> (P, P) {
    match *s {
        Seg::Line(a, b) => {
            let u = unit(a, b);
            (u, u)
        }
        Seg::Cubic(q) => {
            let zero = |v: P| v.0.hypot(v.1) == 0.0;
            let mut a = d1(&q, 0.0);
            let mut b = d1(&q, 1.0);
            if zero(a) { a = (q[2].0 - q[0].0, q[2].1 - q[0].1); }
            if zero(a) { a = (q[3].0 - q[0].0, q[3].1 - q[0].1); }
            if zero(b) { b = (q[3].0 - q[1].0, q[3].1 - q[1].1); }
            if zero(b) { b = (q[3].0 - q[0].0, q[3].1 - q[0].1); }
            if zero(a) { a = (1.0, 0.0); }
            if zero(b) { b = a; }
            (norm(a), norm(b))
        }
    }
}
/// The length a join at the segment's start compares with the half width:
/// a line's, or a cubic's first handle's (its first that has one).
fn seg_len(s: &Seg) -> f64 {
    match *s {
        Seg::Line(a, b) => dist(a, b),
        Seg::Cubic(q) => (1..4).map(|i| dist(q[0], q[i])).find(|&l| l > 0.0).unwrap_or(0.0),
    }
}
fn start_off(s: &Seg, d: f64) -> P {
    let (u, _) = seg_dirs(s);
    let p = seg_start(s);
    (p.0 - u.1 * d, p.1 + u.0 * d)
}

/// The join at v on the side at signed distance d: the points after the
/// incoming segment's end offset, up to the next segment's start offset.
fn join(v: P, u1: P, u2: P, d: f64, jt: &Style, l1: f64, l2: f64, rev: bool) -> Vec<El> {
    let n1 = (-u1.1 * d, u1.0 * d);
    let n2 = (-u2.1 * d, u2.0 * d);
    let p1 = (v.0 + n1.0, v.1 + n1.1);
    let p2 = (v.0 + n2.0, v.1 + n2.1);
    let cross = u1.0 * u2.1 - u1.1 * u2.0;
    let dot = u1.0 * u2.0 + u1.1 * u2.1;
    let mut outer = if d > 0.0 { cross < 0.0 } else { cross > 0.0 };
    if jt.join == Join::Round && dot < 0.0 && cross.abs() < 1e-3 {
        outer = rev;
    }
    let gap2 = (p1.0 - p2.0).powi(2) + (p1.1 - p2.1).powi(2);
    if gap2 < 0.01 {
        return vec![];
    }
    if !outer || (cross == 0.0 && dot > 0.0) {
        if !outer && cross != 0.0 && l1.min(l2) < d.abs() {
            return vec![El::L(v), El::L(p2)];
        }
        return vec![El::L(p2)];
    }
    if jt.join == Join::Miter {
        if 2.0 / (1.0 + dot) <= jt.miter_limit * jt.miter_limit && gap2 >= 0.05 {
            let s = (n1.0 + n2.0, n1.1 + n2.1);
            let f = 2.0 / (1.0 + dot) / 2.0;
            return vec![El::L((v.0 + s.0 * f, v.1 + s.1 * f)), El::L(p2)];
        }
        return vec![El::L(p2)];
    }
    if jt.join == Join::Round && gap2 >= 0.05 {
        let th = if dot < 0.0 && cross.abs() < 1e-3 { std::f64::consts::PI } else { dot.clamp(-1.0, 1.0).acos() };
        let k = 4.0 / 3.0 * (th / 4.0).tan() * d.abs();
        return vec![El::C((p1.0 + u1.0 * k, p1.1 + u1.1 * k), (p2.0 - u2.0 * k, p2.1 - u2.1 * k), p2)];
    }
    vec![El::L(p2)]
}

/// The cap at end point v with outward direction u, from the left offset to
/// the right one.
fn cap(v: P, u: P, d: f64, ct: Cap) -> Vec<El> {
    let n = (-u.1 * d, u.0 * d);
    let pl = (v.0 + n.0, v.1 + n.1);
    let pr = (v.0 - n.0, v.1 - n.1);
    match ct {
        Cap::Butt => vec![El::L(pr)],
        Cap::Square => {
            let e = (u.0 * d, u.1 * d);
            vec![El::L((pl.0 + e.0, pl.1 + e.1)), El::L((pr.0 + e.0, pr.1 + e.1)), El::L(pr)]
        }
        Cap::Round => {
            let k = KAPPA * d;
            let tip = (v.0 + u.0 * d, v.1 + u.1 * d);
            vec![
                El::C((pl.0 + u.0 * k, pl.1 + u.1 * k), (tip.0 + n.0 * KAPPA, tip.1 + n.1 * KAPPA), tip),
                El::C((tip.0 - n.0 * KAPPA, tip.1 - n.1 * KAPPA), (pr.0 + u.0 * k, pr.1 + u.1 * k), pr),
            ]
        }
    }
}

/// One offset piece of a cubic: the zero-width refit through the start,
/// midpoint and end tangent lines, with handle lengths linear in d.
fn piece_one(q: &[P; 4], d: f64) -> El {
    let (u0, u3) = seg_dirs(&Seg::Cubic(*q));
    let p0 = (q[0].0 - u0.1 * d, q[0].1 + u0.0 * d);
    let p3 = (q[3].0 - u3.1 * d, q[3].1 + u3.0 * d);
    let mut t = d1(q, 0.5);
    if t.0.hypot(t.1) == 0.0 {
        t = (q[3].0 - q[0].0, q[3].1 - q[0].1);
    }
    let um = norm(t);
    let m = bez(q, 0.5);
    let ang = |a: P, b: P| (a.0 * b.1 - a.1 * b.0).atan2(a.0 * b.0 + a.1 * b.1);
    let t1 = (ang(u0, um) / 2.0).tan();
    let t2 = (ang(um, u3) / 2.0).tan();
    if t1.abs() < 1e-12 || t2.abs() < 1e-12 {
        let mid = ((q[1].0 + q[2].0) / 2.0, (q[1].1 + q[2].1) / 2.0);
        let c = (mid.0 - um.1 * d, mid.1 + um.0 * d);
        return El::C(c, c, p3);
    }
    let (Some(x1), Some(x2)) = (inter(q[0], u0, m, um), inter(q[3], u3, m, um)) else {
        return fallback(q, d);
    };
    let h1 = (q[1].0 - q[0].0, q[1].1 - q[0].1);
    let h2 = (q[2].0 - q[3].0, q[2].1 - q[3].1);
    let mut l1 = (2.0 * (x1.0 - q[0].0) - h1.0 / 2.0) * u0.0 + (2.0 * (x1.1 - q[0].1) - h1.1 / 2.0) * u0.1;
    let mut l2 = -((2.0 * (x2.0 - q[3].0) - h2.0 / 2.0) * u3.0 + (2.0 * (x2.1 - q[3].1) - h2.1 / 2.0) * u3.1);
    let g = |a: f64, b: f64| 4.0 / 3.0 * a + (b * b - a * a) / (6.0 * a * (1.0 + b * b));
    let (neg1, neg2) = (l1 < 0.0, l2 < 0.0);
    l1 -= g(t1, t2) * d;
    l2 -= g(t2, t1) * d;
    let mut c1 = (p0.0 + u0.0 * l1, p0.1 + u0.1 * l1);
    let mut c2 = (p3.0 - u3.0 * l2, p3.1 - u3.1 * l2);
    if neg1 || neg2 {
        let fb = fallback_point(d, p0, p3, m, um);
        if neg1 { c1 = fb; }
        if neg2 { c2 = fb; }
    }
    El::C(c1, c2, p3)
}
/// Whether the zero-width refit gives either handle a negative length.
fn negative_handle(q: &[P; 4]) -> bool {
    let (u0, u3) = seg_dirs(&Seg::Cubic(*q));
    let mut t = d1(q, 0.5);
    if t.0.hypot(t.1) == 0.0 { t = (q[3].0 - q[0].0, q[3].1 - q[0].1); }
    let um = norm(t);
    let m = bez(q, 0.5);
    let (Some(x1), Some(x2)) = (inter(q[0], u0, m, um), inter(q[3], u3, m, um)) else { return false };
    let h1 = (q[1].0 - q[0].0, q[1].1 - q[0].1);
    let h2 = (q[2].0 - q[3].0, q[2].1 - q[3].1);
    let l1 = (2.0 * (x1.0 - q[0].0) - h1.0 / 2.0) * u0.0 + (2.0 * (x1.1 - q[0].1) - h1.1 / 2.0) * u0.1;
    let l2 = -((2.0 * (x2.0 - q[3].0) - h2.0 / 2.0) * u3.0 + (2.0 * (x2.1 - q[3].1) - h2.1 / 2.0) * u3.1);
    l1 < 0.0 || l2 < 0.0
}
/// The point X with which a cubic C1 = C2 = X passes through the offset
/// midpoint.
fn fallback_point(d: f64, p0: P, p3: P, m: P, um: P) -> P {
    let mo = (m.0 - um.1 * d, m.1 + um.0 * d);
    ((8.0 * mo.0 - p0.0 - p3.0) / 6.0, (8.0 * mo.1 - p0.1 - p3.1) / 6.0)
}
fn fallback(q: &[P; 4], d: f64) -> El {
    let (u0, u3) = seg_dirs(&Seg::Cubic(*q));
    let p0 = (q[0].0 - u0.1 * d, q[0].1 + u0.0 * d);
    let p3 = (q[3].0 - u3.1 * d, q[3].1 + u3.0 * d);
    let mut t = d1(q, 0.5);
    if t.0.hypot(t.1) == 0.0 {
        t = (q[3].0 - q[0].0, q[3].1 - q[0].1);
    }
    let fb = fallback_point(d, p0, p3, bez(q, 0.5), norm(t));
    El::C(fb, fb, p3)
}
/// How far one side's piece is from close enough, over 1 when it isn't: the
/// true offset at five parameters within 0.1 px of it, and its own points
/// within 0.15 px of the true offset, which splits it down into a cusp.
fn misfit(q: &[P; 4], d: f64, piece: El) -> f64 {
    let El::C(c1, c2, c3) = piece else { return f64::MAX };
    let (u0, _) = seg_dirs(&Seg::Cubic(*q));
    let c = [(q[0].0 - u0.1 * d, q[0].1 + u0.0 * d), c1, c2, c3];
    [0.1, 0.3, 0.5, 0.7, 0.9]
        .iter()
        .map(|&t| (nearest(|x| bez(&c, x), off(q, t, d)) / 0.1).max(nearest(|x| off(q, x.clamp(1e-9, 1.0 - 1e-9), d), bez(&c, t)) / 0.15))
        .fold(0.0, f64::max)
}
/// Whether `piece`, `misfit` from the true offset, is of a kind that matched
/// CoreGraphics' (see `stroke`): near enough a circle's arc, no handle
/// shorter than 0.1 px, and of a radius over half the stroke's width unless
/// it is all but exactly an arc. Of random ones with a misfit up to 0.06, 1
/// in 175,000 didn't; from there to 0.08, 4 in 13,442; of the exact ones
/// none in 20,320.
fn near_arc(q: &[P; 4], d: f64, piece: El, misfit: f64) -> bool {
    let El::C(c1, c2, c3) = piece else { return false };
    let (u0, u3) = seg_dirs(&Seg::Cubic(*q));
    let m = bez(q, 0.5);
    let um = norm(d1(q, 0.5));
    let (Some(x1), Some(x2)) = (inter(q[0], u0, m, um), inter(q[3], u3, m, um)) else { return false };
    let c0 = (q[0].0 - u0.1 * d, q[0].1 + u0.0 * d);
    let (a1, a2) = (dist(q[0], x1), dist(q[3], x2));
    let (h1, h2) = (dist(q[0], q[1]), dist(q[2], q[3]));
    // The offset's handles, along its own (less than 0 where the stroke is
    // wider than the bend).
    let (o1, o2) = ((c1.0 - c0.0) * u0.0 + (c1.1 - c0.1) * u0.1, (c3.0 - c2.0) * u3.0 + (c3.1 - c2.1) * u3.1);
    // Both turns between the handles, so that a loop counts as the whole of
    // it.
    let across = norm((q[2].0 - q[1].0, q[2].1 - q[1].1));
    let angle = |a: P, b: P| (a.0 * b.1 - a.1 * b.0).atan2(a.0 * b.0 + a.1 * b.1).abs();
    let turn = angle(u0, across) + angle(across, u3);
    let alike = |a: f64, b: f64, least: f64| a.min(b) >= least * a.max(b);
    let (short, long) = ((h1 / a1).min(h2 / a2), (h1 / a1).max(h2 / a2));
    // An arc's handles are 4/3 of the way to its middle's tangent.
    let like = |least: f64, off: f64| alike(a1, a2, least) && alike(h1, h2, least) && (short - 4.0 / 3.0).abs().max((long - 4.0 / 3.0).abs()) <= off;
    turn <= 2.4 && misfit <= 0.08 && h1.min(h2) >= 0.1 && (like(0.995, 0.005) || like(0.85, 0.15) && o1.min(o2) >= 0.0)
}
/// The parameters where x'' or y'' changes sign, in order.
fn coord_inflections(q: &[P; 4]) -> Vec<f64> {
    let mut ts = Vec::new();
    for i in 0..2 {
        let c = |p: P| if i == 0 { p.0 } else { p.1 };
        let a = c(q[0]) - 2.0 * c(q[1]) + c(q[2]);
        let b = c(q[1]) - 2.0 * c(q[2]) + c(q[3]);
        if (a > 0.0 && b < 0.0) || (a < 0.0 && b > 0.0) {
            ts.push(a / (a - b));
        }
    }
    ts.retain(|&t| t > 0.0 && t < 1.0);
    ts.sort_by(f64::total_cmp);
    ts.dedup();
    ts
}
/// The offset of one segment on the side at d, without its start point.
fn seg_off(s: &Seg, d: f64, sure: &mut bool) -> Vec<El> {
    let q = match *s {
        Seg::Line(a, b) => {
            let u = unit(a, b);
            return vec![El::L((b.0 - u.1 * d, b.1 + u.0 * d))];
        }
        Seg::Cubic(q) => q,
    };
    let cr = |a: P, b: P| a.0 * b.1 - a.1 * b.0;
    let l0 = (q[1].0 - q[0].0, q[1].1 - q[0].1);
    let l1 = (q[2].0 - q[1].0, q[2].1 - q[1].1);
    let l2 = (q[3].0 - q[2].0, q[3].1 - q[2].1);
    let inflected = cr(l0, l1) * cr(l1, l2) <= 0.0;
    *sure &= !inflected;
    let pre = if inflected { coord_inflections(&q) } else { Vec::new() };
    let mut out = Vec::new();
    #[allow(clippy::too_many_arguments)]
    fn rec(q: &[P; 4], d: f64, a: f64, b: f64, depth: u32, pre: &[f64], sure: &mut bool, out: &mut Vec<El>) {
        if b - a < 1e-9 {
            return;
        }
        let sq = sub(q, a, b);
        let chord = dist(sq[0], sq[3]);
        let degenerate = chord > 1.0 && (sq[1] == sq[0] || sq[2] == sq[3]);
        // The piece between the two coordinate inflections.
        let middle = pre.len() == 2 && (a - pre[0]).abs() < 1e-12 && (b - pre[1]).abs() < 1e-12;
        let negative = !middle && chord >= 0.1 && negative_handle(&sq);
        let piece = if (middle && chord < 0.5) || chord < 0.1 { fallback(&sq, d) } else { piece_one(&sq, d) };
        let misfit = misfit(&sq, d, piece);
        let fits = !degenerate && !negative && misfit <= 1.0;
        *sure &= !degenerate && !negative && near_arc(&sq, d, piece, misfit);
        if depth >= 8 || fits {
            out.push(piece);
            return;
        }
        let m = (a + b) / 2.0;
        rec(q, d, a, m, depth + 1, pre, sure, out);
        rec(q, d, m, b, depth + 1, pre, sure, out);
    }
    let mut cuts = vec![0.0];
    cuts.extend(&pre);
    cuts.push(1.0);
    for w in cuts.windows(2) {
        rec(&q, d, w[0], w[1], 0, &pre, sure, &mut out);
    }
    out
}

fn side(segs: &[Seg], d: f64, jt: &Style, rev_: bool, sure: &mut bool) -> (P, Vec<El>) {
    let mut out = Vec::new();
    for (i, s) in segs.iter().enumerate() {
        out.extend(seg_off(s, d, sure));
        if i + 1 < segs.len() {
            let (_, u1) = seg_dirs(s);
            let (u2, _) = seg_dirs(&segs[i + 1]);
            out.extend(join(seg_end(s), u1, u2, d, jt, seg_len(&rev(s)), seg_len(&segs[i + 1]), rev_));
        }
    }
    (start_off(&segs[0], d), out)
}

/// A subpath of no length: with round caps a circle, with square ones a
/// square, both as of a line going up and right, and with butt ones nothing.
fn dot(v: P, d: f64, ct: Cap) -> Vec<El> {
    let u = std::f64::consts::FRAC_1_SQRT_2;
    let start = (v.0 - u * d, v.1 + u * d);
    let r = 2.0 * u * d;
    match ct {
        Cap::Butt => Vec::new(),
        Cap::Round => [vec![El::M(start)], cap(v, (u, u), d, ct), cap(v, (-u, -u), d, ct), vec![El::H]].concat(),
        Cap::Square => vec![El::M((v.0 - r, v.1)), El::L((v.0, v.1 + r)), El::L((v.0 + r, v.1)), El::L((v.0, v.1 - r)), El::H],
    }
}
fn stroke_sub(segs: &[Seg], w: f64, jt: &Style, closed: bool, sure: &mut bool) -> Vec<El> {
    let d = w / 2.0;
    let mut res = Vec::new();
    let r: Vec<Seg> = segs.iter().rev().map(rev).collect();
    if !closed {
        let (s, o) = side(segs, d, jt, false, sure);
        res.push(El::M(s));
        res.extend(o);
        let (_, ue) = seg_dirs(segs.last().unwrap());
        res.extend(cap(seg_end(segs.last().unwrap()), ue, d, jt.cap));
        let (_, o2) = side(&r, d, jt, true, sure);
        res.extend(o2);
        let (_, ue2) = seg_dirs(r.last().unwrap());
        res.extend(cap(seg_end(r.last().unwrap()), ue2, d, jt.cap));
        res.push(El::H);
        return res;
    }
    let (s, o) = side(segs, d, jt, false, sure);
    res.push(El::M(s));
    res.extend(o);
    let (_, u1) = seg_dirs(segs.last().unwrap());
    let (u2, _) = seg_dirs(&segs[0]);
    res.extend(join(seg_start(&segs[0]), u1, u2, d, jt, seg_len(&rev(segs.last().unwrap())), seg_len(&segs[0]), false));
    res.push(El::H);
    let (s2, o2) = side(&r, d, jt, true, sure);
    let (uf, _) = seg_dirs(&segs[0]);
    let n = (uf.1 * d, -uf.0 * d);
    let (_, ur) = seg_dirs(r.last().unwrap());
    let (ur2, _) = seg_dirs(&r[0]);
    let p0 = seg_start(&segs[0]);
    let j0 = join(p0, ur, ur2, d, jt, seg_len(&segs[0]), seg_len(&r[0]), true);
    if j0.is_empty() {
        res.push(El::M(s2));
    } else {
        res.push(El::M((p0.0 + n.0, p0.1 + n.1)));
        res.extend(j0);
    }
    res.extend(o2);
    res.push(El::H);
    res
}

/// The outline of `path` stroked at `width` (over 1 px), a path in pixels,
/// and whether every curve in it is of the kind that always matched
/// CoreGraphics' (`near_arc`). Of others some are split where this doesn't
/// split them, or the other way round.
pub fn stroke(path: &[Element], width: f64, style: &Style) -> (Vec<Element>, bool) {
    let mut sure = true;
    let pt = |p: Point| (p.x, p.y);
    // Subpaths; one without segments is a point, where it is.
    let mut subs: Vec<(Vec<Seg>, bool, P)> = Vec::new();
    let mut segs: Vec<Seg> = Vec::new();
    let (mut cur, mut start) = ((0.0, 0.0), (0.0, 0.0));
    // Whether the subpath has any element after its move, and since when.
    let (mut moved, mut drawn) = (false, false);
    for e in path {
        match *e {
            Element::Move(p) => {
                if drawn {
                    subs.push((std::mem::take(&mut segs), false, start));
                }
                cur = pt(p);
                start = cur;
                (moved, drawn) = (true, false);
            }
            Element::Line(p) => {
                let p = pt(p);
                drawn = true;
                if p != cur {
                    segs.push(Seg::Line(cur, p));
                }
                cur = p;
            }
            Element::Quadratic(..) => unreachable!("raised to a cubic first"),
            Element::Cubic(c1, c2, p) => {
                let p = pt(p);
                drawn = true;
                if [pt(c1), pt(c2), p] != [cur; 3] {
                    segs.push(Seg::Cubic([cur, pt(c1), pt(c2), p]));
                }
                cur = p;
            }
            Element::Close => {
                if cur != start {
                    segs.push(Seg::Line(cur, start));
                }
                if drawn || moved {
                    subs.push((std::mem::take(&mut segs), true, start));
                }
                cur = start;
                (moved, drawn) = (false, false);
            }
        }
    }
    if drawn {
        subs.push((segs, false, start));
    }
    let mut out = Vec::new();
    let p = |v: P| Point { x: v.0, y: v.1 };
    for (segs, closed, at) in subs {
        for e in if segs.is_empty() { dot(at, width / 2.0, style.cap) } else { stroke_sub(&segs, width, style, closed, &mut sure) } {
            out.push(match e {
                El::M(a) => Element::Move(p(a)),
                El::L(a) => Element::Line(p(a)),
                El::C(a, b, c) => Element::Cubic(p(a), p(b), p(c)),
                El::H => Element::Close,
            });
        }
    }
    (out, sure)
}
