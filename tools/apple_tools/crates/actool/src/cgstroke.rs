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
        // Between two points that are one it must give that point to the bit:
        // a missing handle stays missing.
        let l = |p: P, r: P| (p.0 + (r.0 - p.0) * t, p.1 + (r.1 - p.1) * t);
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

/// How far a handle must be from parallel to the curve's middle tangent, as
/// the cross product of the two in square pixels.
const PARALLEL: f64 = 1e-4;
/// How close a piece must be to the true offset, in pixels.
const TOLERANCE: f64 = 0.1;
/// CoreGraphics leaves out a line shorter than this: what comes next starts
/// where it did.
const SHORT: f64 = 1e-4;
/// The parameters a piece is compared with the true offset at.
const SAMPLES: [f64; 5] = [0.1, 0.3, 0.5, 0.7, 0.9];

fn cross(a: P, b: P) -> f64 {
    a.0 * b.1 - a.1 * b.0
}
fn minus(a: P, b: P) -> P {
    (a.0 - b.0, a.1 - b.1)
}
fn legs(q: &[P; 4]) -> [P; 3] {
    [minus(q[1], q[0]), minus(q[2], q[1]), minus(q[3], q[2])]
}

/// One offset piece of a cubic, from its start point: the zero-width refit
/// through the start, middle and end tangent lines, with handle lengths
/// linear in d. A handle all but parallel to the middle tangent has no such
/// refit and ends at the point X with which a cubic C1 = C2 = X passes
/// through the offset middle. Also whether neither handle is near that limit.
fn piece(q: &[P; 4], d: f64) -> ([P; 4], bool) {
    let (u0, u3) = seg_dirs(&Seg::Cubic(*q));
    let p0 = (q[0].0 - u0.1 * d, q[0].1 + u0.0 * d);
    let p3 = (q[3].0 - u3.1 * d, q[3].1 + u3.0 * d);
    let mut v = d1(q, 0.5);
    if v == (0.0, 0.0) {
        v = minus(q[3], q[0]);
    }
    let um = norm(v);
    let m = bez(q, 0.5);
    let middle = (m.0 - um.1 * d, m.1 + um.0 * d);
    let x = ((8.0 * middle.0 - p0.0 - p3.0) / 6.0, (8.0 * middle.1 - p0.1 - p3.1) / 6.0);
    let half = |a: P, b: P| (cross(a, b).atan2(a.0 * b.0 + a.1 * b.1) / 2.0).tan();
    let (t1, t2) = (half(u0, um), half(um, u3));
    let g = |a: f64, b: f64| 4.0 / 3.0 * a + (b * b - a * a) / (6.0 * a * (1.0 + b * b));
    let mut clear = true;
    // The handle from the end `p`, whose offset is `o`, along `u`.
    let mut handle = |p: P, o: P, u: P, near: P, far: P, slope: f64| {
        let h = minus(near, p);
        let along = cross(if h == (0.0, 0.0) { minus(far, p) } else { h }, v).abs();
        clear &= (along - PARALLEL).abs() > PARALLEL / 1e3;
        if along <= PARALLEL {
            return x;
        }
        let Some(at) = inter(p, u, m, um) else { return x };
        let l = 2.0 * ((at.0 - p.0) * u.0 + (at.1 - p.1) * u.1) - (h.0 * u.0 + h.1 * u.1) / 2.0 - slope * d;
        (o.0 + u.0 * l, o.1 + u.1 * l)
    };
    let c1 = handle(q[0], p0, u0, q[1], q[2], g(t1, t2));
    let c2 = handle(q[3], p3, (-u3.0, -u3.1), q[2], q[1], g(t2, t1));
    ([p0, c1, c2, p3], clear)
}
/// Whether the control polygon turns more than a right angle at a corner,
/// and whether neither corner is all but a right angle.
fn sharp(q: &[P; 4]) -> (bool, bool) {
    let l = legs(q);
    let dot = |a: P, b: P| a.0 * b.0 + a.1 * b.1;
    let (a, b) = (dot(l[0], l[1]), dot(l[1], l[2]));
    let least = 1e-7 * l.iter().map(|&v| dot(v, v)).fold(0.0, f64::max);
    // With a handle missing there is no corner, whatever the rounding.
    let clear = |c: f64, i: usize| c.abs() > least || l[i] == (0.0, 0.0) || l[i + 1] == (0.0, 0.0);
    (a < 0.0 || b < 0.0, clear(a, 0) && clear(b, 1))
}
/// Whether the piece `c` is close enough to the true offset of `q`, and
/// whether that's beyond doubt. At each sample the search for the nearest
/// point of the piece starts from the same parameter; an end of the piece
/// that is nearer than that is taken as it is. Where the distance has more
/// than one minimum inside the piece, which one CoreGraphics' search finds
/// isn't known: 10 of 6,711 such curves weren't divided as here, and none of
/// 41,691 with one minimum.
fn fits(q: &[P; 4], d: f64, c: &[P; 4]) -> (bool, bool) {
    let (mut fit, mut clear) = (true, true);
    for t in SAMPLES {
        let p = off(q, t, d);
        let start = dist(bez(c, t), p);
        let end = dist(c[0], p).min(dist(c[3], p));
        clear &= (start - TOLERANCE).abs() > 1e-6 && (end - TOLERANCE).abs() > 1e-6;
        if start <= TOLERANCE || end <= TOLERANCE {
            continue;
        }
        clear &= (end - start).abs() > 2e-5;
        if end < start {
            fit = false;
            continue;
        }
        let at: Vec<f64> = (0..=64).map(|i| dist(bez(c, i as f64 / 64.0), p)).collect();
        let minima = at.windows(3).filter(|v| v[1] < v[0] && v[1] <= v[2]).count();
        let least = nearest(|x| bez(c, x), p);
        clear &= (least - TOLERANCE).abs() > 1e-5 && minima < 2;
        fit &= least <= TOLERANCE;
    }
    (fit, clear)
}
/// Whether `q` has a bend tighter than 0.04 px. Around one CoreGraphics puts
/// runs of short lines instead of curves. Towards an end whose handle is
/// missing every curve bends without limit; that's one only if it also turns
/// there, by 9 degrees or more in the part tighter than 0.1 px (the least of
/// four that were drawn so turned 57).
fn tight(q: &[P; 4]) -> bool {
    const N: usize = 1000;
    let l = legs(q);
    let (a, b) = (minus(l[1], l[0]), minus(l[2], l[1]));
    let missing = [l[0] == (0.0, 0.0), l[2] == (0.0, 0.0)];
    let mut way = vec![if missing[0] { l[1] } else { l[0] }];
    let mut bend = vec![if missing[0] { f64::INFINITY } else { 0.0 }];
    for i in 1..N {
        let t = i as f64 / N as f64;
        let v = d1(q, t);
        let w = (6.0 * ((1.0 - t) * a.0 + t * b.0), 6.0 * ((1.0 - t) * a.1 + t * b.1));
        way.push(v);
        bend.push((cross(v, w) / v.0.hypot(v.1).powi(3)).abs());
    }
    way.push(if missing[1] { l[1] } else { l[2] });
    bend.push(if missing[1] { f64::INFINITY } else { 0.0 });
    // Not a number, where the curve stands still, counts as a bend.
    if (1..N).any(|i| !(bend[i] < 25.0 || bend[i] < bend[i - 1] || bend[i] < bend[i + 1])) {
        return true;
    }
    let turn = |i: usize| cross(way[i], way[i + 1]).atan2(way[i].0 * way[i + 1].0 + way[i].1 * way[i + 1].1).abs();
    let first: f64 = (0..N).take_while(|&i| bend[i] > 10.0).map(turn).sum();
    let last: f64 = (0..N).rev().take_while(|&i| bend[i + 1] > 10.0).map(turn).sum();
    let limit = 9f64.to_radians();
    missing[0] && first >= limit || missing[1] && last >= limit
}
/// Whether the control polygon's two turns, as the curve is drawn, aren't the
/// same way, and whether that's sure. Where three points are in line but for
/// their rounding the sign hangs on how the product is rounded: once for both
/// its terms, the second being rounded before. With that all 31 of 160,000
/// outlines are right that come out otherwise with both terms rounded, and none
/// is wrong that was right; but it was found on those, so where the two signs
/// differ it isn't sure. Nor is a curve all in one line that goes back over
/// itself: 15 weren't cut as here.
fn turns_both_ways(q: &[P; 4]) -> (bool, bool) {
    let l = legs(q);
    let once = |a: P, b: P| a.0.mul_add(b.1, -(a.1 * b.0));
    let turns = |of: &dyn Fn(P, P) -> f64| of(l[0], l[1]) * of(l[1], l[2]) <= 0.0;
    let cut = turns(&once);
    let all = |f: &dyn Fn(P, P) -> bool| [(0, 1), (1, 2), (0, 2)].iter().all(|&(i, j)| f(l[i], l[j]));
    let back = all(&|a, b| cross(a, b).abs() < 1e-9) && !all(&|a, b| a.0 * b.0 + a.1 * b.1 >= 0.0);
    (cut, cut == turns(&cross) && !back)
}

/// How near two cuts' parameters count as the same.
const TIED: f64 = 1e-6;
/// How near the points of two cuts leave out the piece between them, in pixels.
const NO_PIECE: f64 = 3e-4;
/// The parameters where x'' or y'' changes sign, in order, to the bit: where
/// three points are evenly spaced along an axis the sign is one of rounding,
/// and CoreGraphics cuts there all the same. A cut all but at the curve's end
/// is left out, and with one all but at its start none are made. Two less than
/// 1e-6 apart count as the same: x's stays the first.
fn coord_inflections(q: &[P; 4]) -> Vec<f64> {
    let l = legs(q);
    let mut ts = Vec::new();
    for c in [|p: P| p.0, |p: P| p.1] {
        let a = c(l[1]) - c(l[0]);
        let b = c(l[2]) - c(l[1]);
        if (a > 0.0 && b < 0.0) || (a < 0.0 && b > 0.0) {
            ts.push(a / (a - b));
        }
    }
    if ts.iter().any(|&t| t < 1e-9) {
        return Vec::new();
    }
    ts.retain(|&t| t <= 1.0 - 1e-9);
    if ts.len() == 2 && ts[0] - ts[1] >= TIED {
        ts.swap(0, 1);
    }
    ts.dedup();
    ts
}
/// Leaves out of a curve's own cuts, in order, each one whose point is all but
/// that of the cut before it, which leaves no piece of its own. Says too
/// whether that's sure: at the limits, and beside the curve's own ends, too
/// few were measured.
fn without_short_pieces(q: &[P; 4], cuts: &mut Vec<f64>) -> bool {
    let mut sure = cuts.iter().all(|&t| [q[0], q[3]].iter().all(|&e| dist(bez(q, t), e) > NO_PIECE * 1.01));
    if let [a, b] = cuts[..] {
        let apart = dist(bez(q, a), bez(q, b));
        sure &= (b >= a || apart < NO_PIECE) && ((b - a).abs() - TIED).abs() > TIED * 0.01;
        sure &= (apart - NO_PIECE).abs() > NO_PIECE * 0.01;
        if apart < NO_PIECE {
            cuts.pop();
        }
    }
    sure
}
/// Whether the rounding of its points decides where `s` is cut: three points
/// in a row are all but in line, which decides whether it's cut at all, or all
/// but evenly spaced along an axis on a curve not wholly bent one way. Points
/// that coincide do so however they are rounded.
fn rounding_decides(s: &Seg) -> bool {
    let Seg::Cubic(q) = s else { return false };
    let l = legs(q);
    let (a, b) = (cross(l[0], l[1]), cross(l[1], l[2]));
    let missing = |i: usize| l[i] == (0.0, 0.0);
    let line = |c: f64, i: usize| c.abs() < 1e-9 && !missing(i) && !missing(i + 1);
    let even = |a: f64, b: f64, c: f64| (b - a).abs() < 1e-9 || (c - b).abs() < 1e-9;
    line(a, 0) || line(b, 1) || a * b <= 0.0 && (even(l[0].0, l[1].0, l[2].0) || even(l[0].1, l[1].1, l[2].1))
}
/// A cubic being offset by `d`, piece by piece.
struct Offset<'a> {
    q: &'a [P; 4],
    d: f64,
    sure: &'a mut bool,
    out: Vec<El>,
}
impl Offset<'_> {
    /// Halves [a, b] until no corner of its control polygon is sharp.
    fn blunt(&mut self, a: f64, b: f64, depth: u32) {
        let (sharp, clear) = sharp(&sub(self.q, a, b));
        *self.sure &= clear;
        if sharp && depth < 16 {
            let m = (a + b) / 2.0;
            self.blunt(a, m, depth + 1);
            self.blunt(m, b, depth + 1);
        } else {
            self.fit(a, b, 0);
        }
    }
    /// Halves [a, b] until each piece fits, four times at most. The halves'
    /// own corners no longer matter.
    fn fit(&mut self, a: f64, b: f64, depth: u32) {
        let q = sub(self.q, a, b);
        let (c, clear) = piece(&q, self.d);
        let (fit, certain) = fits(&q, self.d, &c);
        *self.sure &= clear && certain;
        if fit || depth == 4 {
            self.out.push(El::C(c[1], c[2], c[3]));
            return;
        }
        let m = (a + b) / 2.0;
        self.fit(a, m, depth + 1);
        self.fit(m, b, depth + 1);
    }
}
/// The offset of one segment on the side at d, without its start point.
/// `reversed` says that it's drawn backwards: its cuts are its own way's.
fn seg_off(s: &Seg, d: f64, reversed: bool, sure: &mut bool) -> Vec<El> {
    let q = match *s {
        Seg::Line(a, b) => {
            let u = unit(a, b);
            return vec![El::L((b.0 - u.1 * d, b.1 + u.0 * d))];
        }
        Seg::Cubic(q) => q,
    };
    let mut cuts = vec![0.0];
    // A curve 1e-4 px long that goes back on itself wasn't cut as here.
    *sure &= !tight(&q) && legs(&q).iter().map(|v| v.0.hypot(v.1)).sum::<f64>() >= 1e-2;
    let way = if reversed { [q[3], q[2], q[1], q[0]] } else { q };
    let (cut, certain) = turns_both_ways(&way);
    *sure &= certain;
    if cut {
        let mut own = coord_inflections(&way);
        *sure &= without_short_pieces(&way, &mut own);
        if reversed {
            cuts.extend(own.iter().rev().map(|t| 1.0 - t));
        } else {
            cuts.extend(own);
        }
    }
    cuts.push(1.0);
    let mut offset = Offset { q: &q, d, sure, out: Vec::new() };
    for w in cuts.windows(2) {
        offset.blunt(w[0], w[1], 0);
    }
    offset.out
}

fn side(segs: &[Seg], d: f64, jt: &Style, rev_: bool, sure: &mut bool) -> (P, Vec<El>) {
    let mut out = Vec::new();
    for (i, s) in segs.iter().enumerate() {
        out.extend(seg_off(s, d, rev_, sure));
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
/// CoreGraphics': none of its decisions near a limit, and no bend all but a
/// corner. Where three points are evenly spaced along an axis, what's cut
/// depends on their last bits, so those are accepted only if the points are
/// CoreGraphics' own `to_the_bit`.
pub fn stroke(path: &[Element], width: f64, style: &Style, to_the_bit: bool) -> (Vec<Element>, bool) {
    let mut sure = true;
    let pt = |p: Point| (p.x, p.y);
    // Subpaths; one without segments is a point, where it is.
    let mut subs: Vec<(Vec<Seg>, bool, P)> = Vec::new();
    let mut segs: Vec<Seg> = Vec::new();
    let (mut cur, mut start) = ((0.0, 0.0), (0.0, 0.0));
    // Whether the subpath has any element after its move, and since when.
    let (mut moved, mut drawn) = (false, false);
    // Whether a line of the subpath was too short to be one. What a subpath of
    // nothing else becomes isn't known.
    let mut dropped = false;
    for e in path {
        match *e {
            Element::Move(p) => {
                if drawn {
                    sure &= !(dropped && segs.is_empty());
                    subs.push((std::mem::take(&mut segs), false, start));
                }
                dropped = false;
                cur = pt(p);
                start = cur;
                (moved, drawn) = (true, false);
            }
            Element::Line(p) => {
                let p = pt(p);
                drawn = true;
                if dist(p, cur) >= SHORT {
                    segs.push(Seg::Line(cur, p));
                    cur = p;
                } else {
                    dropped |= p != cur;
                }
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
                if dist(cur, start) >= SHORT {
                    segs.push(Seg::Line(cur, start));
                }
                sure &= !(dropped && segs.is_empty());
                dropped = false;
                if drawn || moved {
                    subs.push((std::mem::take(&mut segs), true, start));
                }
                cur = start;
                (moved, drawn) = (false, false);
            }
        }
    }
    if drawn {
        sure &= !(dropped && segs.is_empty());
        subs.push((segs, false, start));
    }
    // Of lines a little longer than those left out, 36 of 3,116 weren't joined
    // as here.
    sure &= !subs.iter().flat_map(|s| &s.0).any(|s| matches!(s, Seg::Line(a, b) if (b.0 - a.0).hypot(b.1 - a.1) < 1e-3));
    // One line and back: 7 in about 1,000 were a level off in a pixel.
    sure &= !subs.iter().any(|(s, closed, _)| *closed && matches!(s[..], [Seg::Line(..), Seg::Line(..)]));
    if !to_the_bit {
        sure &= !subs.iter().flat_map(|s| &s.0).any(rounding_decides);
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

/// Whether a stroke `width` pixels wide, more than one, runs along a line that is
/// level or upright but for a hair, by 2/256 of a pixel at most over all of it,
/// and if so whether either of its edges is that near a pixel's. Of 7,200
/// strokes of ours like that 33 came out otherwise than Xcode's, by a whole row
/// or column of pixels where an edge is so near and by a level or two
/// elsewhere, and of 2,400 that don't lean at all none. One with round ends
/// counts as leaning where an edge is near a pixel's, and so does a leg that is
/// hardly there.
pub fn off_level(path: &[Element], width: f64, style: &Style) -> Option<bool> {
    const HAIR: std::ops::RangeInclusive<f64> = 1e-9..=2.5 / 256.0;
    if width <= 1.0 {
        return None;
    }
    let along = |p: &[Point], of: fn(&Point) -> f64, other: fn(&Point) -> f64| {
        let spread = |of: fn(&Point) -> f64| {
            let (lo, hi) = p.iter().map(of).fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
            hi - lo
        };
        let near = p.iter().flat_map(|p| [of(p) - width / 2.0, of(p) + width / 2.0]).any(|edge| HAIR.contains(&(edge - edge.round()).abs()));
        let (lean, long) = (spread(of), spread(other));
        let leans = long > lean && (HAIR.contains(&lean) || lean < *HAIR.start() && style.cap == Cap::Round && near);
        let short = long > *HAIR.start() && lean.max(long) <= 8.0 / 256.0;
        // (One that doesn't lean at all with an edge so near was a level off once
        // in 4,287.)
        leans.then_some(near).max((short || long > lean && lean < *HAIR.start() && near).then_some(false))
    };
    let (mut start, mut at, mut worst) = (Point { x: 0.0, y: 0.0 }, Point { x: 0.0, y: 0.0 }, None);
    for e in path {
        let side = match *e {
            Element::Move(p) => {
                (start, at) = (p, p);
                continue;
            }
            Element::Line(p) => vec![at, p],
            Element::Quadratic(a, p) => vec![at, a, p],
            Element::Cubic(a, b, p) => vec![at, a, b, p],
            Element::Close => vec![at, start],
        };
        at = side[side.len() - 1];
        worst = worst.max(along(&side, |p| p.y, |p| p.x)).max(along(&side, |p| p.x, |p| p.y));
    }
    worst
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line too short to be one is left out, and what follows starts before
    /// it; a subpath of nothing else is in doubt, as is a line just longer.
    #[test]
    fn short_lines_are_left_out() {
        let at = |x: f64, y: f64| Point { x, y };
        let style = Style { join: Join::Miter, cap: Cap::Square, miter_limit: 10.0 };
        let start = [Element::Move(at(1.0, 1.0)), Element::Line(at(9.0, 2.0))];
        let end = [Element::Cubic(at(12.0, 9.0), at(5.0, 14.0), at(2.0, 9.0)), Element::Close];
        let with = |line: &[Element]| stroke(&[&start[..], line, &end[..]].concat(), 2.0, &style, true);
        let (plain, sure) = with(&[]);
        assert!(sure);
        let (short, sure) = with(&[Element::Line(at(9.00005, 2.0))]);
        assert!(sure);
        assert_eq!(format!("{short:?}"), format!("{plain:?}"));
        let (longer, sure) = with(&[Element::Line(at(9.0002, 2.0))]);
        assert!(!sure);
        assert_ne!(longer.len(), plain.len());
        assert!(!stroke(&[Element::Move(at(1.0, 1.0)), Element::Line(at(1.00005, 1.0))], 2.0, &style, true).1);
    }

    /// Three points in line but for their rounding: at 1x and 2x the two ways of
    /// rounding their turn have the same sign, and at 3x one is nothing. The curve
    /// that goes back over itself is in one line.
    #[test]
    fn a_turn_that_hangs_on_rounding_is_not_known() {
        let curve = [(2.3028586, 0.8503632), (2.1228586, 1.0303632), (1.5028586, 1.6503632), (1.0628586, 2.3503632)];
        let at = |k: f64| curve.map(|(x, y)| (x * k, y * k));
        assert_eq!([1.0, 2.0, 3.0].map(|k| turns_both_ways(&at(k))), [(false, true), (false, true), (false, false)]);
        let line = |last: f64| turns_both_ways(&[(3.0, 1.5), (3.0, 2.5), (3.0, 4.0), (3.0, last)]).1;
        assert!(line(5.0) && !line(2.0));
    }

    /// Curves of every kind accepted, stroked with butt caps, against the
    /// outlines CoreGraphics' public `CGPath.copy(strokingWithWidth:)` returns
    /// for them. Each line is a width, a cubic, and the outline's elements.
    /// 60 curves have a missing handle, and the last 42 two cuts beside each
    /// other: of the same parameter all but 1e-6, or with points nearer than
    /// 0.0003 px or just farther.
    #[test]
    fn curves_are_as_coregraphics() {
        let (mut sure_ones, mut all) = (0, 0);
        for line in include_str!("../data/stroke_outlines.txt").lines() {
            let (curve, outline) = line.split_once(" | ").unwrap();
            let v: Vec<f64> = curve.split(' ').map(|n| n.parse().unwrap()).collect();
            let p = |i: usize| Point { x: v[i], y: v[i + 1] };
            let path = [Element::Move(p(1)), Element::Cubic(p(3), p(5), p(7))];
            let style = Style { join: Join::Round, cap: Cap::Butt, miter_limit: 10.0 };
            let (ours, sure) = stroke(&path, v[0], &style, true);
            all += 1;
            if !sure {
                continue;
            }
            sure_ones += 1;
            let mut words = Vec::new();
            for e in ours {
                let (name, points) = match e {
                    Element::Move(a) => ("m", vec![a]),
                    Element::Line(a) => ("l", vec![a]),
                    Element::Quadratic(a, b) => ("q", vec![a, b]),
                    Element::Cubic(a, b, c) => ("c", vec![a, b, c]),
                    Element::Close => ("h", vec![]),
                };
                words.push(Err(name));
                words.extend(points.into_iter().flat_map(|p| [Ok(p.x), Ok(p.y)]));
            }
            let theirs: Vec<&str> = outline.split(' ').collect();
            assert_eq!(theirs.len(), words.len(), "{line}");
            for (a, b) in theirs.iter().zip(&words) {
                match b {
                    Err(name) => assert_eq!(a, name, "{line}"),
                    Ok(x) => assert!((a.parse::<f64>().unwrap() - x).abs() < 1e-6, "{a} {x}: {line}"),
                }
            }
        }
        assert!(sure_ones * 10 >= all * 3, "{sure_ones} of {all}");
        println!("{sure_ones} of {all}");
    }
}
