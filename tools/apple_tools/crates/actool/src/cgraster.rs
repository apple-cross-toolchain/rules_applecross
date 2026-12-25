//! Path filling as CoreGraphics does it for a vector image's bitmap, found
//! black-box from its public drawing API (docs/clean-room/actool.md, "Vector
//! images' bitmaps"): an 8-bit coverage mask from a fixed-point
//! scan converter.
//!
//! - Coordinates go through float32, curves are divided, the canvas cuts each
//!   edge (`clip`), and then points round half up to 1/4096 of a pixel. A path
//!   at most 30/4096 px wide or high draws nothing.
//! - Each edge is stepped from its lower end by two DDAs whose slopes are
//!   truncated to 1/4096: x at each integer y (rows), and y at each integer x
//!   (columns). The first crossing is the vertex plus the floor of the
//!   fraction times the slope; the stepper keeps that fraction, so any x on
//!   the edge is the floor of the line through the lower vertex at the
//!   truncated slope. The edge ends there at its top y, not at the vertex,
//!   and gets such a point at every vertex y of the path inside its span, and
//!   at every y where two edges change places (`crossings`).
//! - An edge either of whose slopes truncates to nothing is drawn as a
//!   vertical one at its middle x, rounded down (56 near-level and
//!   near-vertical edges, swept in 1/4096 px). It no longer shares its corners
//!   then, so it may cross the edges it joined.
//! - A column crossing belongs to the row whose two neighbouring points
//!   bracket it in x, wherever its own y drifted. An edge that goes left from a
//!   pixel's side has that side's crossing in the row it starts in.
//! - Each row is swept in bands cut at those ys; in each band the winding
//!   rule picks the edges that bound filled spans, and only those add their
//!   area (Green's theorem) to the pixels. A piece of an edge belongs to the
//!   band of the stretch between the two points it was cut from, not to that
//!   of its own middle. In a row with a vertex or crossing in it or at its
//!   upper side, the box over the band from an opening edge's top x to its
//!   pixel's right side, as high as from the band's bottom, is rounded up to
//!   1/4096 px², unless the closing edge tops out in the same pixel. Then the
//!   box between their tops is exact, and nothing (not less) if rounding put
//!   them the wrong way round, over as many pixels as that spans. Alpha is floor(256 · area), at most 255.
//! - Edges that start at one point and have the same stepped slope count as one
//!   edge with the sum of their windings (`Twins` has when not), as an outline
//!   that turns straight back has them, or two that share a side.
//! - A lone axis-aligned rectangle takes a path of its own (`rect_fast`).
//! - Cubics are halved at t = 1/2 until the largest second difference of
//!   their control points, per coordinate, is at most 1/15 of a pixel (`FLAT`).
//!
//! Measured against CoreGraphics' own drawing of shapes this was not made
//! from: exact for 160,000 random triangles, polygons and rounded shapes, 1 of
//! 180,000 polygons over the canvas' top and bottom wrong by a level, none of
//! 6,000 curved ones there, and 8 of 160,000 strokes' outlines. A cut is in
//! doubt where three edges or more all but meet; `coverage` then tries the
//! drawing with and without it, and reports the shape if a pixel changes (1 in
//! 200 random strokes, nearly all of them right). It reports too a vertex
//! beside the canvas level with one of its rows: about 1 such shape in 100 is
//! wrong. Strict mode refuses both, and warns where a pixel hangs on how two
//! edges on or nearly on each other are taken (`twins_in_doubt`).

use std::collections::HashMap;

/// 1/4096 of a pixel.
const UNIT: i64 = 4096;

/// A cubic is halved while a second difference of its control points is over
/// this many pixels, a quadratic while its own is over three times it. Curves
/// exactly on 1/15 differ by their last bits alone, and place the limit between
/// 3.5e-8 and 3.6e-8 of itself above that (5,971 such cubics and as many
/// quadratics, all right with this).
const FLAT: f64 = (1.0 + 3.55e-8) / 15.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rule {
    NonZero,
    EvenOdd,
}

/// A path element in pixels, y up.
#[derive(Clone, Copy, Debug)]
pub enum Element {
    Move(Point),
    Line(Point),
    Cubic(Point, Point, Point),
    Quadratic(Point, Point),
    Close,
}

/// The subpaths of `path` as polygons, cubics flattened.
pub fn polygons(path: &[Element]) -> Vec<Vec<Point>> {
    let mut out = Vec::new();
    let mut current: Vec<Point> = Vec::new();
    let finish = |current: &mut Vec<Point>, out: &mut Vec<Vec<Point>>| {
        if current.len() > 1 && current.first() == current.last() {
            current.pop();
        }
        if current.len() > 1 {
            out.push(std::mem::take(current));
        }
        current.clear();
    };
    // Ends and control points go through float32; the points between them stay
    // as they come out, to be rounded to 1/4096 once the canvas has cut them.
    let f = |p: Point| Point { x: (p.x as f32) as f64, y: (p.y as f32) as f64 };
    for e in path {
        match *e {
            Element::Move(p) => {
                finish(&mut current, &mut out);
                current.push(f(p));
            }
            Element::Line(p) => current.push(f(p)),
            Element::Cubic(c1, c2, p) => {
                let p0 = *current.last().unwrap_or(&f(p));
                flatten([p0, f(c1), f(c2), f(p)], 0, &mut current);
                current.push(f(p));
            }
            Element::Quadratic(c, p) => {
                let p0 = *current.last().unwrap_or(&f(p));
                flatten_quadratic([p0, f(c), f(p)], 0, &mut current);
                current.push(f(p));
            }
            Element::Close => finish(&mut current, &mut out),
        }
    }
    finish(&mut current, &mut out);
    out
}

/// Pushes the points a quadratic is halved at: where the cubic it is would
/// be, but for rounding.
fn flatten_quadratic(q: [Point; 3], depth: u32, out: &mut Vec<Point>) {
    let d = (q[0].x - 2.0 * q[1].x + q[2].x).abs().max((q[0].y - 2.0 * q[1].y + q[2].y).abs());
    if d <= 3.0 * FLAT || depth > 12 {
        return;
    }
    let mid = |a: Point, b: Point| Point { x: (a.x + b.x) / 2.0, y: (a.y + b.y) / 2.0 };
    let (a, b) = (mid(q[0], q[1]), mid(q[1], q[2]));
    let m = mid(a, b);
    flatten_quadratic([q[0], a, m], depth + 1, out);
    out.push(m);
    flatten_quadratic([m, b, q[2]], depth + 1, out);
}

/// Pushes the points a cubic is halved at, in order, between its ends.
fn flatten(q: [Point; 4], depth: u32, out: &mut Vec<Point>) {
    let d = |a: Point, b: Point, c: Point| (a.x - 2.0 * b.x + c.x).abs().max((a.y - 2.0 * b.y + c.y).abs());
    if d(q[0], q[1], q[2]).max(d(q[1], q[2], q[3])) <= FLAT || depth > 12 {
        return;
    }
    let mid = |a: Point, b: Point| Point { x: (a.x + b.x) / 2.0, y: (a.y + b.y) / 2.0 };
    let (a, b, c) = (mid(q[0], q[1]), mid(q[1], q[2]), mid(q[2], q[3]));
    let (l, r) = (mid(a, b), mid(b, c));
    let f = mid(l, r);
    flatten([q[0], a, l, f], depth + 1, out);
    out.push(f);
    flatten([f, r, c, q[3]], depth + 1, out);
}

/// A coordinate in units, to the nearest.
fn fixed(v: f64) -> i64 {
    (v * UNIT as f64 + 0.5).floor() as i64
}

/// Whether two points are one to CoreGraphics' eye: the same once rounded to
/// 1/4096 of a pixel. The pixels are those drawn, after any scaling, so what a
/// path's own additions leave between its last point and its first counts for
/// as much as it is at 3x.
fn same_place(a: &Point, b: &Point) -> bool {
    fixed(a.x) == fixed(b.x) && fixed(a.y) == fixed(b.y)
}

fn floor_div(a: i64, b: i64) -> i64 {
    a.div_euclid(b) - if b < 0 && a.rem_euclid(b) != 0 { 1 } else { 0 }
}

/// Rounded up to 1/4096.
fn ceil_unit(v: f64) -> f64 {
    (v * 4096.0 - 1e-7).ceil() / 4096.0
}

/// The path cut off at the canvas and rounded to units: each edge on its own,
/// from its own unrounded ends, in the path's order (60,000 random polygons
/// over the top, the bottom and both each: 1 pixel wrong in all, and none of
/// 6,000 curved shapes; cutting at one side after the other, starting the path
/// elsewhere or rounding first, 1 shape in 200 to 600). What lies beside the
/// canvas runs along its side, and its vertices cut no rows (a quarter of the
/// wrong polygons without that).
fn clip(poly: &[Point], w: f64, h: f64) -> Vec<Fixed> {
    // c at `at` along an edge from (ta, ca) to (tb, cb).
    let meet = |ta: f64, ca: f64, tb: f64, cb: f64, at: f64| ca + (cb - ca) * (at - ta) / (tb - ta);
    // Points, and whether from beside the canvas.
    let mut out: Vec<(Fixed, bool)> = Vec::with_capacity(poly.len() + 4);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if a.y.max(b.y) < 0.0 || a.y.min(b.y) > h {
            continue;
        }
        let end = |p: Point| match p.y.clamp(0.0, h) {
            y if y == p.y => p,
            y => Point { x: meet(a.y, a.x, b.y, b.x, y), y },
        };
        let (from, to) = (end(a), end(b));
        let mut points = vec![from];
        for x in if from.x < to.x { [0.0, w] } else { [w, 0.0] } {
            if from.x.min(to.x) < x && x < from.x.max(to.x) {
                points.push(Point { x, y: meet(a.x, a.y, b.x, b.y, x) });
            }
        }
        points.push(to);
        for p in points {
            let p = ((fixed(p.x.clamp(0.0, w)), fixed(p.y)), p.x < 0.0 || p.x > w);
            if out.last() != Some(&p) {
                out.push(p);
            }
        }
    }
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    let n = out.len();
    let along = |i: usize| {
        let x = out[i].0 .0;
        out[i].1 && out[(i + n - 1) % n].0 .0 == x && out[(i + 1) % n].0 .0 == x
    };
    (0..n).filter(|&i| !along(i)).map(|i| out[i].0).collect()
}

/// A point of an edge's polyline in units.
type Fixed = (i64, i64);

/// An edge's ends as it is stepped: its own, or for one whose slope either
/// way truncates to nothing, those of a vertical edge at its middle x.
fn stepped(bottom: Fixed, top: Fixed) -> (Fixed, Fixed) {
    let (dx, dy) = ((top.0 - bottom.0).abs(), top.1 - bottom.1);
    if dx != 0 && (dx * UNIT < dy || dy * UNIT < dx) {
        let x = floor_div(bottom.0 + top.0, 2);
        return ((x, bottom.1), (x, top.1));
    }
    (bottom, top)
}

/// Values of b at each integer a strictly between the ends, stepping from
/// (pa, pb) towards qa: (a in pixels, b in units).
fn stepper(pa: i64, pb: i64, qa: i64, qb: i64) -> Vec<(i64, i64)> {
    if pa == qa {
        return Vec::new();
    }
    let up = qa > pa;
    let m = (qb - pb) * UNIT / (qa - pa).abs();
    let k0 = if up { floor_div(pa, UNIT) + 1 } else { -floor_div(-pa, UNIT) - 1 };
    let frac = (k0 * UNIT - pa).abs();
    let b0 = pb + floor_div(frac * m, UNIT);
    let mut out = Vec::new();
    let (mut k, mut b) = (k0, b0);
    while if up { k * UNIT < qa } else { k * UNIT > qa } {
        out.push((k, b));
        k += if up { 1 } else { -1 };
        b += m;
    }
    out
}

/// An edge's pieces bottom to top, each with its row and the y halfway up
/// the stretch between points it is of (its own ends can drift past those): from the lower vertex
/// through its row crossings, the points at `breaks` (ys in units) and its
/// column crossings to where the row stepper ends.
fn pieces(bottom: Fixed, top: Fixed, breaks: &[i64]) -> Vec<(Fixed, Fixed, i64, f64)> {
    let ((bx, by), (tx, ty)) = (bottom, top);
    let rows = stepper(by, bx, ty, tx);
    let cols: HashMap<i64, i64> = stepper(bx, by, tx, ty).into_iter().collect();
    let mr = (tx - bx) * UNIT / (ty - by);
    // Any other x on the edge is stepped from the stepper's exact state: the
    // floor of the line through the lower vertex at the truncated slope.
    let xat = |yv: i64| floor_div(bx * UNIT + (yv - by) * mr, UNIT);
    let mut ends: Vec<Fixed> = Vec::with_capacity(rows.len() + 2);
    ends.push((bx, by));
    ends.extend(rows.iter().map(|&(k, x)| (x, k * UNIT)));
    ends.push((xat(ty), ty));
    for &yv in breaks {
        if by < yv && yv < ty {
            ends.push((xat(yv), yv));
        }
    }
    ends.sort_by_key(|p| p.1);
    let mut out = Vec::new();
    for w in ends.windows(2) {
        let (a, b) = (w[0], w[1]);
        let row = floor_div(a.1, UNIT);
        let middle = (a.1 + b.1) as f64 / 2.0 / UNIT as f64;
        let (lo, hi) = (a.0.min(b.0), a.0.max(b.0));
        let mut ks: Vec<i64> = ((floor_div(lo, UNIT) + 1)..=(-floor_div(-hi, UNIT) - 1)).filter(|k| cols.contains_key(k)).collect();
        if b.0 < a.0 {
            // An edge going left from a pixel's side has its column
            // crossing there in this row, at the column stepper's own y.
            if a.0.rem_euclid(UNIT) == 0 && cols.contains_key(&(a.0 / UNIT)) {
                ks.push(a.0 / UNIT);
            }
            ks.reverse();
        }
        let mut prev = a;
        for k in ks {
            let p = (k * UNIT, cols[&k]);
            out.push((prev, p, row, middle));
            prev = p;
        }
        out.push((prev, b, row, middle));
    }
    out
}

/// The integral of min(x, X) dy along a -> b, in pixels.
fn integral(a: (f64, f64), b: (f64, f64), x: f64) -> f64 {
    let ((x0, y0), (x1, y1)) = (a, b);
    if y0 == y1 {
        return 0.0;
    }
    if x0 <= x && x1 <= x {
        return (x0 + x1) / 2.0 * (y1 - y0);
    }
    if x0 >= x && x1 >= x {
        return x * (y1 - y0);
    }
    let t = (x - x0) / (x1 - x0);
    let ym = y0 + t * (y1 - y0);
    integral(a, (x, ym), x) + integral((x, ym), b, x)
}

/// A lone axis-aligned rectangle's coverage, CoreGraphics' rectangle path:
/// per axis, in 1/8192 of a pixel, the start edge snapped down to its 1/256
/// step and coverage (w - 1) >> 5; alpha floor(ax · ay / 255). A clip's
/// coverage is multiplied in on each axis first, each product so too (3 of
/// 182,000 pixels along random clips' edges a level off; every other order
/// of the four has 7 in 100 off or more).
fn rect_fast(polys: &[Vec<Point>], w: usize, h: usize, clip: Option<(f64, f64)>) -> Option<Vec<Vec<u8>>> {
    if polys.len() != 1 {
        return None;
    }
    // Without points along its level sides, as a square-capped level line's
    // outline has (one along an upright side makes it no rectangle).
    // Nor a point where the one before is, or a last one where the first is:
    // CoreGraphics drew as one each of 270,714 rectangles with such a point, at
    // a corner or the path's end, and often didn't once the two were in
    // different places.
    let mut all = polys[0].clone();
    all.dedup_by(|b, a| same_place(a, b));
    while all.len() > 1 && same_place(&all[0], &all[all.len() - 1]) {
        all.pop();
    }
    let n = all.len();
    let along = |i: usize| {
        let (a, b, c) = (all[(i + n - 1) % n], all[i], all[(i + 1) % n]);
        a.y == b.y && b.y == c.y
    };
    let p: Vec<Point> = (0..n).filter(|&i| !along(i)).map(|i| all[i]).collect();
    if p.len() != 4 {
        return None;
    }
    // Axis-aligned once slopes are truncated to 1/4096: a nearly vertical
    // side whose width times 4096 is under its height counts as vertical (a
    // nearly level one doesn't count as level).
    let axis = (0..4).all(|i| {
        let (a, b) = (p[i], p[(i + 1) % 4]);
        let (dx, dy) = ((fixed(b.x) - fixed(a.x)).abs(), (fixed(b.y) - fixed(a.y)).abs());
        dx == 0 || dy == 0 || dx * 4096 < dy
    });
    // Not one with a side from one side of the canvas' left edge to the other,
    // by however little: a path's own additions leave a symbol's left side 1e-16
    // each way of it (all 18 such bitmaps of 3,124 of our own rectangles; the
    // rest are drawn as this has it).
    let crosses = (0..4).any(|i| {
        let (a, b) = (p[i].x, p[(i + 1) % 4].x);
        a.min(b) < 0.0 && a.max(b) > 0.0 && a.abs().max(b.abs()) < 1e-6
    });
    let axis = axis && !crosses;
    let (x0, x1) = p.iter().fold((f64::MAX, f64::MIN), |(lo, hi), q| (lo.min(q.x), hi.max(q.x)));
    let (y0, y1) = p.iter().fold((f64::MAX, f64::MIN), |(lo, hi), q| (lo.min(q.y), hi.max(q.y)));
    if !axis || x0 == x1 || y0 == y1 {
        return None;
    }
    let q = |v: f64| ((v as f32) as f64 * 8192.0).floor() as i64;
    let cov = |lo: f64, hi: f64, n: usize| -> Vec<i64> {
        let (l, r) = (q(lo.max(0.0)), q(hi.min(n as f64)));
        let sl = (l + 1).div_euclid(32) * 32;
        (0..n as i64)
            .map(|i| {
                let (a, b) = (sl.max(i * 8192), r.min((i + 1) * 8192));
                if b <= a { 0 } else { ((b - a - 1) >> 5).clamp(0, 255) }
            })
            .collect()
    };
    let (mut cx, mut cy) = (cov(x0, x1, w), cov(y0, y1, h));
    if let Some(clip) = clip {
        for (axis, edge) in [(&mut cx, clip.0), (&mut cy, clip.1)] {
            for (i, a) in axis.iter_mut().enumerate() {
                *a = *a * clipped(edge, i) / 255;
            }
        }
    }
    Some(cy.iter().map(|&ay| cx.iter().map(|&ax| (ax * ay / 255) as u8).collect()).collect())
}

/// The rectangle a shape is once the canvas has cut it, if it is one that isn't
/// already: CoreGraphics takes `rect_fast` for it too, but not where the
/// outline goes over the top's or bottom's height beside the canvas (14,000
/// shapes past each side of a canvas). And whether that is in doubt: where a
/// side leans within a unit of what still counts as upright, or a level one by
/// less than a unit (28 of 6,000 made to come near those were a level off).
fn cut_to_rect(polys: &[Vec<Point>], w: usize, h: usize) -> (Option<Vec<Vec<Point>>>, bool) {
    let Some(rect) = cut_to_corners(polys, w, h) else { return (None, false) };
    let doubt = (0..4).any(|i| {
        let (a, b) = (rect[i], rect[(i + 1) % 4]);
        let (dx, dy) = ((a.x - b.x).abs() * UNIT as f64, (a.y - b.y).abs() * UNIT as f64);
        if dy > dx { dx > 0.01 && (dx * UNIT as f64 - dy).abs() <= 1.5 * UNIT as f64 } else { dy > 0.01 && dy < 1.5 }
    });
    let rect = vec![rect];
    (rect_fast(&rect, w, h, None).map(|_| rect), doubt)
}

/// The corners of a shape cut to four by the canvas, two of its sides level.
fn cut_to_corners(polys: &[Vec<Point>], w: usize, h: usize) -> Option<Vec<Point>> {
    let inside = |p: &Point| (0.0..=w as f64).contains(&p.x) && (0.0..=h as f64).contains(&p.y);
    if polys.iter().flatten().all(inside) {
        return None;
    }
    let over = |a: &Point, b: &Point| {
        [0.0, h as f64].iter().any(|&y| {
            let x = a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y);
            a.y.min(b.y) < y && y < a.y.max(b.y) && (x < 0.0 || x > w as f64)
        })
    };
    if polys.iter().any(|p| (0..p.len()).any(|i| over(&p[i], &p[(i + 1) % p.len()]))) {
        return None;
    }
    let mut cut = polys.iter().map(|p| clip(p, w as f64, h as f64)).filter(|p| p.iter().any(|q| q.0 != p[0].0) && p.iter().any(|q| q.1 != p[0].1));
    let (rect, None) = (cut.next()?, cut.next()) else { return None };
    // A corner's own place, finer than the units it was cut in: a vertex or
    // where an edge meets a side of the canvas.
    let own = |v: &Fixed| {
        let mut places = Vec::new();
        for p in polys {
            for i in 0..p.len() {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                let at = |t: f64| Point { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t };
                places.push(a);
                places.extend([0.0, h as f64].map(|y| Point { y, ..at((y - a.y) / (b.y - a.y)) }));
                places.extend([0.0, w as f64].map(|x| Point { x, ..at((x - a.x) / (b.x - a.x)) }));
            }
        }
        let off = |p: &Point| (p.x * UNIT as f64 - v.0 as f64).abs().max((p.y * UNIT as f64 - v.1 as f64).abs());
        places.into_iter().filter(|p| p.x.is_finite() && p.y.is_finite()).min_by(|a, b| off(a).total_cmp(&off(b))).filter(|p| off(p) < 2.0)
    };
    let n = rect.len();
    let along = |i: usize| rect[(i + n - 1) % n].1 == rect[i].1 && rect[i].1 == rect[(i + 1) % n].1;
    let corners: Vec<Fixed> = (0..n).filter(|&i| !along(i)).map(|i| rect[i]).collect();
    if corners.len() != 4 {
        return None;
    }
    // Whether its sides are upright enough is `rect_fast`'s to say, but one
    // that leans isn't taken past the left or right (it was in none of 1,460).
    let level = (0..4).filter(|&i| corners[i].1 == corners[(i + 1) % 4].1).count();
    if level != 2 {
        return None;
    }
    corners.iter().map(own).collect()
}

/// Whether a rectangle's sides are all within 1/128 of a pixel of a pixel's
/// edge without all being on one, or what the canvas leaves of it is no
/// thicker than that: CoreGraphics may then draw it as if it were on them (at
/// 63/8192, but not always; `rect_fast` was right for each of 37,736 others).
/// Where the path's first side goes up or down, the level side it starts on
/// may be anywhere: of 400,000 rectangles drawn from every corner both ways,
/// 341,169 were neither and `rect_fast` was right for each. Xcode draws
/// `M0 2.4V12H12.9945V2.4z` so, and not the same started on its level side.
fn nearly_aligned(polys: &[Vec<Point>], w: usize, h: usize) -> bool {
    let bounds = |of: fn(&Point) -> f64, n: usize| {
        let (lo, hi) = polys.iter().flatten().fold((f64::MAX, f64::MIN), |b, p| (b.0.min(of(p)), b.1.max(of(p))));
        [lo, hi].map(|v| v.clamp(0.0, n as f64) * 8192.0)
    };
    let sides = [bounds(|p| p.x, w), bounds(|p| p.y, h)];
    let off = |v: f64| (v - (v / 8192.0).round() * 8192.0).abs();
    let near = |sides: &[f64]| {
        let most = sides.iter().map(|&v| off(v)).fold(0.0, f64::max);
        most > 1.0 && most <= 64.0
    };
    let [[left, right], [low, high]] = sides;
    // The level side a path that first goes up or down doesn't start on.
    let end = polys.first().and_then(|p| {
        let start = p.first()?;
        let next = p.iter().find(|q| !same_place(q, start))?;
        let upright = (next.y - start.y).abs() > (next.x - start.x).abs();
        upright.then_some(if next.y > start.y { high } else { low })
    });
    near(&[left, right, low, high]) || end.is_some_and(|end| near(&[left, right, end])) || sides.iter().any(|[lo, hi]| hi > lo && hi - lo <= 64.0)
}

/// Whether an outline of upright and level sides alone, of any number of
/// corners, is that near pixels' edges (`nearly_aligned`): CoreGraphics may
/// draw it too as if it were on them.
fn nearly_aligned_outline(p: &[Point], w: usize, h: usize) -> bool {
    let n = p.len();
    if n < 4 || !(0..n).all(|i| p[i].x == p[(i + 1) % n].x || p[i].y == p[(i + 1) % n].y) {
        return false;
    }
    let off = |v: f64, n: usize| {
        let v = v.clamp(0.0, n as f64) * 8192.0;
        (v - (v / 8192.0).round() * 8192.0).abs()
    };
    let start = p[0];
    let upright = p.iter().find(|q| !same_place(q, &start)).is_some_and(|q| (q.y - start.y).abs() > (q.x - start.x).abs());
    let near = |sides: &mut dyn Iterator<Item = f64>| {
        let most = sides.fold(0.0, f64::max);
        most > 1.0 && most <= 64.0
    };
    let xs = || p.iter().map(|q| off(q.x, w));
    near(&mut xs().chain(p.iter().map(|q| off(q.y, h)))) || upright && near(&mut xs().chain(p.iter().filter(|q| q.y != start.y).map(|q| off(q.y, h))))
}

/// A path clipped to, as a gradient's shape is, inside a clip rectangle from
/// the origin to `clip`, when CoreGraphics takes it for a rectangle: closed,
/// of four corners (the first again at most) and exactly upright (2,500
/// rectangles, each drawn from several paths; any other path's coverage is
/// that of its fill). Its sides are rounded to 1/256 of a pixel, and what is
/// left inside the clip covers each axis by 255/256 of itself, truncated,
/// and both by their product over 255, truncated. Gives its lower left and
/// upper right too, and whether it is sure to be one.
pub fn clip_rect(path: &[Element], w: usize, h: usize, clip: Option<(f64, f64)>) -> Option<(Vec<Vec<u8>>, [f64; 4], bool)> {
    let (Some(Element::Close), Some(Element::Move(first))) = (path.last(), path.first()) else { return None };
    let mut p = vec![*first];
    for e in &path[1..path.len() - 1] {
        let Element::Line(q) = *e else { return None };
        p.push(q);
    }
    if p.len() == 5 && (p[4].x, p[4].y) == (p[0].x, p[0].y) {
        p.pop();
    }
    let [a, b, c, d] = p[..] else { return None };
    let upright = |near: f64| {
        let same = |a: f64, b: f64| (a - b).abs() <= near;
        (same(a.x, b.x) && same(b.y, c.y) && same(c.x, d.x) && same(d.y, a.y)) || (same(a.y, b.y) && same(b.x, c.x) && same(c.y, d.y) && same(d.x, a.x))
    };
    if !upright(1e-6) {
        return None;
    }
    let round = |v: f64| (v * 256.0).round();
    let (x0, x1) = (round(a.x.min(c.x)).max(0.0), round(a.x.max(c.x)));
    let (y0, y1) = (round(a.y.min(c.y)).max(0.0), round(a.y.max(c.y)));
    let (x1, y1) = clip.map_or((x1, y1), |(x, y)| (x1.min(round(x)), y1.min(round(y))));
    let axis = |from: f64, to: f64, n: usize| -> Vec<i64> {
        (0..n).map(|i| ((to.min(i as f64 * 256.0 + 256.0) - from.max(i as f64 * 256.0)).max(0.0) as i64) * 255 / 256).collect()
    };
    let (cx, cy) = (axis(x0, x1, w), axis(y0, y1, h));
    let rows = cy.iter().map(|&ay| cx.iter().map(|&ax| (ax * ay / 255) as u8).collect()).collect();
    Some((rows, [x0, y0, x1, y1].map(|v| v / 256.0), upright(0.0)))
}

/// How much a clip rectangle from 0 to `edge` covers of pixel `at` along an
/// axis, of 255: its edge rounded to 1/256 of a pixel, times 255/256,
/// truncated.
fn clipped(edge: f64, at: usize) -> i64 {
    ((edge * 256.0).round() as i64 - at as i64 * 256).clamp(0, 256) * 255 / 256
}

/// `coverage` inside a clip rectangle from the origin to `clip`: each
/// pixel's coverage times the clip's (its two axes' product over 255,
/// truncated), again over 255 and truncated (two pixels off of 1.7 million
/// along the edges of random polygons' and curves' clips); a lone
/// rectangle's as `rect_fast` has it. And whether it is of a kind measured
/// exact. The clip is the shapes' `own` box where they're a glyph's.
pub fn coverage_in(polys: &[Vec<Point>], w: usize, h: usize, rule: Rule, clip: (f64, f64), own: bool) -> (Vec<Vec<u8>>, bool) {
    if sliver(polys) {
        return (vec![vec![0; w]; h], true);
    }
    let (cut, doubt) = cut_to_rect(polys, w, h);
    let polys = cut.as_deref().unwrap_or(polys);
    if let Some(r) = rect_fast(polys, w, h, Some(clip)) {
        // Not sure where a side is in the pixel the clip ends inside: the
        // rectangles a level off are of those. A glyph's outer sides are on
        // its end, but for rounding and a side a little off upright (0.001).
        let on = if own { 1.0 / 512.0 } else { 0.0 };
        let beside = |v: f64, end: f64| end.fract() != 0.0 && v > end.floor() && v < end - on;
        let sure = !polys.iter().flatten().any(|p| beside(p.x, clip.0) || beside(p.y, clip.1));
        return (r, sure && !doubt && !nearly_aligned(polys, w, h));
    }
    let (mut rows, known) = coverage(polys, w, h, rule);
    for (y, row) in rows.iter_mut().enumerate() {
        for (x, a) in row.iter_mut().enumerate() {
            *a = (*a as i64 * (clipped(clip.0, x) * clipped(clip.1, y) / 255) / 255) as u8;
        }
    }
    (rows, known)
}

/// Two edges (by their place among the polygons' that aren't level) that
/// cross at `from` and change places at `at`.
#[derive(Clone, Copy)]
struct Swap {
    edges: (usize, usize),
    from: f64,
    at: i64,
}

/// The block of CoreGraphics' edge store the edge `i` of a path is in: they
/// hold 39, 78, 156 and so on, and are read last first (860,000 corners of
/// outlines of 3 to 300 edges).
fn block(mut i: usize) -> u32 {
    let (mut at, mut size) = (0, 39);
    while i >= size {
        (at, i, size) = (at + 1, i - size, size * 2);
    }
    at
}

/// Where the rows are cut besides at the path's vertices.
struct Cuts {
    ys: Vec<i64>,
    swaps: Vec<Swap>,
    /// Ys near which CoreGraphics may cut otherwise than here.
    doubtful: Vec<i64>,
}

/// The x a line through `from` at the slope `m` has at `y`, in 1/4096 units.
fn along(from: Fixed, m: i64, y: i64) -> i64 {
    from.0 * UNIT + (y - from.1) * m
}

/// The ys (in units) where two edges change places: where the lines through
/// each edge's lower vertex at its truncated slope cross, the next unit up. Two
/// that share their lower vertex and lean the same way start in the order of
/// their store (`block`), and change places 1 unit up when the earlier one is
/// the left one; so do two where one starts right on the other, the older
/// one first. An edge drawn upright for its slope's sake (`stepped`) that
/// goes on from one below has a cut 1 unit up if another passes between its
/// middle and its top.
fn crossings(polys: &[Vec<Fixed>]) -> Cuts {
    let mut edges: Vec<(Fixed, Fixed)> = Vec::new();
    for p in polys {
        for i in 0..p.len() {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            if a.1 != b.1 {
                edges.push(if a.1 < b.1 { (a, b) } else { (b, a) });
            }
        }
    }
    let slope = |(a, b): (Fixed, Fixed)| (b.0 - a.0) * UNIT / (b.1 - a.1);
    let bent = |(a, b): (Fixed, Fixed)| stepped(a, b) != (a, b);
    let (mut ys, mut swaps, mut doubtful) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..edges.len() {
        for j in i + 1..edges.len() {
            let (p, q) = if block(i) != block(j) { (edges[j], edges[i]) } else { (edges[i], edges[j]) };
            let upright = bent(p) || bent(q);
            if p.0 == q.0 && !upright {
                // Left of the later edge just above the shared vertex.
                if (p.1 .0 - p.0 .0) * (q.1 .0 - q.0 .0) > 0 && slope(p) < slope(q) {
                    ys.push(p.0 .1 + 1);
                }
                continue;
            }
            if (p.0 == q.1 || p.1 == q.0) && !upright {
                continue;
            }
            let ((p0, p1), (q0, q1)) = (stepped(p.0, p.1), stepped(q.0, q.1));
            let (start, end) = (p0.1.max(q0.1), p1.1.min(q1.1));
            let (m1, m2) = (slope((p0, p1)), slope((q0, q1)));
            if start >= end || m1 == m2 {
                continue;
            }
            if (p0.1 != q0.1 || upright) && m1 != 0 && m2 != 0 && along(p0, m1, start) == along(q0, m2, start) {
                let (older, newer) = if p0.1 < q0.1 { (m1, m2) } else { (m2, m1) };
                if older > newer {
                    ys.push(start + 1);
                    swaps.push(Swap { edges: (i, j), from: start as f64, at: start + 1 });
                }
                continue;
            }
            let y = ((q0.0 - p0.0) as f64 * UNIT as f64 + p0.1 as f64 * m1 as f64 - q0.1 as f64 * m2 as f64) / (m1 - m2) as f64;
            if y > start as f64 && y < end as f64 {
                let at = y.floor() as i64 + 1;
                ys.push(at);
                swaps.push(Swap { edges: (i, j), from: y, at });
            }
        }
    }
    for &(b, t) in edges.iter().filter(|&&e| bent(e) && (e.1 .1 - e.0 .1) * UNIT < (e.1 .0 - e.0 .0).abs()) {
        doubtful.push(b.1 + 1);
        let middle = floor_div(b.0 + t.0, 2) as f64;
        let (lo, hi) = (middle.min(t.0 as f64), middle.max(t.0 as f64));
        let passes = |&(c, u): &(Fixed, Fixed)| {
            let x = c.0 as f64 + (u.0 - c.0) as f64 * (b.1 - c.1) as f64 / (u.1 - c.1) as f64;
            c.1 < b.1 && b.1 < u.1 && lo < x && x < hi
        };
        if edges.iter().any(|e| e.1 == b) && edges.iter().any(passes) {
            ys.push(b.1 + 1);
        }
    }
    // Three edges or more through one point: a vertex on another edge, and two
    // crossings of an edge within a unit.
    for (b, t) in edges.iter().map(|&(b, t)| stepped(b, t)) {
        let m = slope((b, t));
        for &v in polys.iter().flatten() {
            if b.1 <= v.1 && v.1 <= t.1 && v != b && v != t && floor_div(along(b, m, v.1), UNIT) == v.0 {
                doubtful.extend([v.1 - 1, v.1 + 1, v.1 + 2]);
            }
        }
    }
    for (i, a) in swaps.iter().enumerate() {
        for b in &swaps[i + 1..] {
            let shared = [a.edges.0, a.edges.1].iter().any(|e| *e == b.edges.0 || *e == b.edges.1);
            if (a.at - b.at).abs() <= 1 && shared {
                doubtful.extend(a.at - 2..=a.at + 2);
            }
        }
    }
    doubtful.sort_unstable();
    doubtful.dedup();
    Cuts { ys, swaps, doubtful }
}

/// The 8-bit coverage of `polys` filled by `rule` on a `w` x `h` canvas,
/// rows bottom first, and whether it is of the kind measured exact (see the
/// module's comment): a lone rectangle, or one with no vertex beside the canvas
/// and no pixel that hangs on a cut in doubt.
pub fn coverage(polys: &[Vec<Point>], w: usize, h: usize, rule: Rule) -> (Vec<Vec<u8>>, bool) {
    if sliver(polys) {
        return (vec![vec![0; w]; h], true);
    }
    let (cut, doubt) = cut_to_rect(polys, w, h);
    let polys = cut.as_deref().unwrap_or(polys);
    if let Some(r) = rect_fast(polys, w, h, None) {
        return (r, !doubt && !nearly_aligned(polys, w, h));
    }
    // About 1 shape in 100 with a vertex beside the canvas, level with one of
    // its rows, is a level off somewhere; past its top or bottom doesn't matter.
    let beside = |p: &Point| (fixed(p.x) < 0 || fixed(p.x) > w as i64 * UNIT) && p.y >= 0.0 && p.y <= h as f64;
    let known = !doubt && !polys.iter().flatten().any(beside) && !polys.iter().any(|p| nearly_aligned_outline(p, w, h));
    let polys: Vec<Vec<Fixed>> = polys
        .iter()
        .map(|p| clip(p, w as f64, h as f64))
        .filter(|p| !p.is_empty())
        .collect();
    let cuts = crossings(&polys);
    let (rows, _) = sweep(&polys, w, h, rule, &cuts.ys, &cuts.swaps, Twins::Known, |_| true);
    // A cut in doubt matters if a byte changes with it made or not made.
    let sure = known
        && cuts.doubtful.iter().all(|&y| {
            let near = |row: usize| [floor_div(y - 1, UNIT), floor_div(y, UNIT)].contains(&(row as i64));
            let made: Vec<i64> = cuts.ys.iter().copied().chain([y]).collect();
            let left: Vec<i64> = cuts.ys.iter().copied().filter(|&v| v != y).collect();
            let others: Vec<Swap> = cuts.swaps.iter().filter(|s| s.at != y).copied().collect();
            [(made, &cuts.swaps), (left, &others)].iter().all(|(ys, swaps)| {
                let (other, _) = sweep(&polys, w, h, rule, ys, swaps, Twins::Known, near);
                (0..h).filter(|&row| near(row)).all(|row| other[row] == rows[row])
            })
        });
    (rows, sure)
}

/// Whether CoreGraphics draws nothing of the path: at most 30/4096 of a pixel
/// wide or high in all (36,000 thin shapes, none wider missing).
fn sliver(polys: &[Vec<Point>]) -> bool {
    let extent = |c: fn(&Point) -> f64| {
        let (lo, hi) = polys.iter().flatten().map(|p| fixed(c(p))).fold((i64::MAX, i64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        hi.saturating_sub(lo)
    };
    extent(|p| p.x) <= 30 || extent(|p| p.y) <= 30
}

/// Whether a pixel hangs on two edges on each other, or nearly, where which
/// way CoreGraphics takes them (`Twins`) isn't certain. Of 72,000 shapes drawn
/// from such a pair 221 are a level off somewhere, and one drawn from none
/// can't be for this.
pub fn twins_in_doubt(polys: &[Vec<Point>], w: usize, h: usize, rule: Rule) -> bool {
    let polys: Vec<Vec<Fixed>> = polys.iter().map(|p| clip(p, w as f64, h as f64)).filter(|p| !p.is_empty()).collect();
    let cuts = crossings(&polys);
    let drawn = |twins| sweep(&polys, w, h, rule, &cuts.ys, &cuts.swaps, twins, |_| true);
    let (rows, unsure) = drawn(Twins::Known);
    unsure && [Twins::Near, Twins::Otherwise].into_iter().any(|t| drawn(t).0 != rows)
}

/// How edges on each other bound a span. CoreGraphics takes two from one point
/// at one stepped slope as one edge with the sum of their windings (14,400
/// shapes with the two next to each other in the path, none a level off).
/// Where others from that point are read between them, it does when the first
/// of those has them on its right or on it, and mostly doesn't when it has them
/// on its left (1,300 shapes that tell; 1 in 6 are otherwise).
#[derive(Clone, Copy, PartialEq)]
enum Twins {
    Known,
    /// As one too when they are within 2/4096 of a pixel along the band.
    Near,
    /// The other way round where others come between them.
    Otherwise,
}

/// The coverage of the rows `wanted`, cut at the vertices and at `cuts`, and
/// whether `Twins`' other ways to take a pair may differ.
#[allow(clippy::too_many_arguments)]
fn sweep(polys: &[Vec<Fixed>], w: usize, h: usize, rule: Rule, cuts: &[i64], swaps: &[Swap], twins: Twins, wanted: impl Fn(usize) -> bool) -> (Vec<Vec<u8>>, bool) {
    let mut unsure = false;
    // The order edges are read in: the last block of them first (`block`).
    let read = |i: usize| (std::cmp::Reverse(block(i)), i);
    let mut breaks: Vec<i64> = polys.iter().flatten().map(|p| p.1).collect();
    breaks.extend(cuts);
    breaks.sort_unstable();
    breaks.dedup();
    // Edges bottom to top, each with its direction in the path.
    struct Edge {
        bottom: (f64, f64),
        top: (f64, f64),
        /// dx/dy, truncated to 1/4096.
        slope: f64,
        dir: i32,
        pieces: Vec<((f64, f64), (f64, f64), i64, f64)>,
    }
    let u = UNIT as f64;
    let to_f = |p: Fixed| (p.0 as f64 / u, p.1 as f64 / u);
    let mut edges = Vec::new();
    for p in polys {
        for i in 0..p.len() {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            if a.1 == b.1 {
                continue;
            }
            let (bottom, top, dir) = if b.1 > a.1 { (a, b, 1) } else { (b, a, -1) };
            let (bottom, top) = stepped(bottom, top);
            let pieces = pieces(bottom, top, &breaks).into_iter().map(|(a, b, r, m)| (to_f(a), to_f(b), r, m)).collect();
            let slope = ((top.0 - bottom.0) * UNIT / (top.1 - bottom.1)) as f64 / u;
            edges.push(Edge { slope, bottom: to_f(bottom), top: to_f(top), dir, pieces });
        }
    }
    let vbreaks: Vec<f64> = breaks.iter().map(|&b| b as f64 / u).collect();
    let mut acc = vec![vec![0.0f64; w]; h];
    for (y, row) in acc.iter_mut().enumerate().filter(|(y, _)| wanted(*y)) {
        let yf = y as f64;
        let mut bands = vec![yf];
        bands.extend(vbreaks.iter().copied().filter(|&b| yf < b && b < yf + 1.0));
        bands.push(yf + 1.0);
        let banded = bands.len() > 2 || vbreaks.contains(&(yf + 1.0));
        for bi in 0..bands.len() - 1 {
            let (v0, v1) = (bands[bi], bands[bi + 1]);
            let ym = (v0 + v1) / 2.0;
            let mut active: Vec<(f64, usize)> = edges
                .iter()
                .enumerate()
                .filter(|(_, e)| e.bottom.1 < ym && ym < e.top.1)
                .map(|(i, e)| (e.bottom.0 + e.slope * (ym - e.bottom.1), i))
                .collect();
            active.sort_by(|a, b| a.0.total_cmp(&b.0));
            // Those that have crossed but not changed places, or the other
            // way round.
            for s in swaps.iter().filter(|s| (s.from < ym * u) != ((s.at as f64) < ym * u)) {
                if let Some(i) = active.windows(2).position(|w| (w[0].1, w[1].1) == s.edges || (w[1].1, w[0].1) == s.edges) {
                    active.swap(i, i + 1);
                }
            }
            // Per pixel: the opening edges' area to the right, and the closing
            // edges'.
            let mut opening = vec![0.0f64; w];
            let mut closing = vec![0.0f64; w];
            let mut winding = 0;
            // The open span: the pixel its edge tops out in, its height in
            // the row and its top x.
            let mut span: Option<(usize, f64, f64)> = None;
            // On one place, the last read first.
            for on_one_place in active.chunk_by_mut(|a, b| a.0 == b.0) {
                on_one_place.sort_by_key(|a| std::cmp::Reverse(read(a.1)));
            }
            // The edges with their windings, those that count as one as the
            // first of them.
            let mut bounds: Vec<(usize, i32)> = Vec::new();
            let mut last = None;
            for &(_, i) in &active {
                let e = &edges[i];
                let one = last.replace(i).is_some_and(|j: usize| {
                    let l = &edges[j];
                    if l.bottom == e.bottom && l.slope == e.slope {
                        let ends = (read(i).min(read(j)), read(i).max(read(j)));
                        let between = (0..edges.len()).filter(|&b| edges[b].bottom == e.bottom && ends.0 < read(b) && read(b) < ends.1).min_by_key(|&b| read(b)).map(|b| &edges[b]);
                        unsure |= between.is_some();
                        return between.is_none_or(|b| (b.slope <= e.slope) != (twins == Twins::Otherwise));
                    }
                    let x = |e: &Edge, y: f64| e.bottom.0 + e.slope * (y - e.bottom.1);
                    let near = [v0, v1].iter().all(|&y| (x(l, y) - x(e, y)).abs() <= 2.0 / u);
                    unsure |= near;
                    near && twins == Twins::Near
                });
                match bounds.last_mut() {
                    Some(b) if one => b.1 += e.dir,
                    _ => bounds.push((i, e.dir)),
                }
            }
            for (i, dir) in bounds {
                let e = &edges[i];
                let before = winding;
                winding += dir;
                if dir == 0 {
                    continue;
                }
                let opens = match rule {
                    Rule::NonZero if before == 0 && winding != 0 => true,
                    Rule::NonZero if before != 0 && winding == 0 => false,
                    Rule::NonZero => continue,
                    Rule::EvenOdd if dir % 2 == 0 => continue,
                    Rule::EvenOdd => before % 2 == 0,
                };
                let in_band = |r: i64, m: f64| r == y as i64 && v0 <= m && m < v1;
                let mut right_of: Vec<(usize, f64)> = Vec::new();
                let (mut top_pt, mut bottom_y) = ((0.0f64, f64::MIN), f64::MAX);
                for &(a, b, r, m) in &e.pieces {
                    if !in_band(r, m) || a.1 == b.1 {
                        continue;
                    }
                    let d = b.1 - a.1;
                    let x0 = a.0.min(b.0).floor().max(0.0) as usize;
                    let x1 = (a.0.max(b.0).floor() as i64).min(w as i64 - 1);
                    if x1 >= 0 {
                        for x in x0..=(x1 as usize) {
                            let xf = x as f64;
                            let right = d - (integral(a, b, xf + 1.0) - integral(a, b, xf));
                            if opens {
                                right_of.push((x, right));
                            } else if banded {
                                closing[x] -= right;
                            } else {
                                row[x] -= right;
                            }
                        }
                    }
                    if opens {
                        let (lo, hi) = if a.1 <= b.1 { (a, b) } else { (b, a) };
                        if hi.1 > top_pt.1 {
                            top_pt = hi;
                        }
                        bottom_y = bottom_y.min(lo.1);
                    }
                    let sign = if opens { 1.0 } else { -1.0 };
                    for v in row.iter_mut().skip((x1 + 1).max(0) as usize) {
                        *v += sign * d;
                    }
                }
                if !opens {
                    // Its top point, the first of equals.
                    let top = e.pieces.iter().filter(|p| in_band(p.2, p.3)).flat_map(|p| [p.0, p.1]).fold(None, |t: Option<(f64, f64)>, p| if t.is_none_or(|t| p.1 > t.1) { Some(p) } else { t });
                    if let (true, Some((pixel, height, x)), Some((end, _))) = (banded, span.take(), top) {
                        if end < x {
                            // Tops the wrong way round: nothing between them,
                            // in whichever pixels that is.
                            for q in end.floor().max(0.0) as usize..=(x.floor() as usize).min(w - 1) {
                                opening[q] += height * (x.min(q as f64 + 1.0) - end.max(q as f64)).max(0.0);
                            }
                        } else if (end.floor().max(0.0) as usize) != pixel {
                            let rect = height * ((pixel + 1) as f64 - x);
                            opening[pixel] += ceil_unit(rect) - rect;
                        }
                    }
                } else if !right_of.is_empty() {
                    let pt = (top_pt.0 - 1e-12).floor().max(0.0) as usize;
                    span = Some((pt, top_pt.1 - bottom_y.max(v0), top_pt.0));
                    for (x, r) in right_of {
                        opening[x] += r;
                    }
                }
            }
            for x in 0..w {
                row[x] += opening[x] + closing[x];
            }
        }
    }
    let rows = acc.into_iter().map(|r| r.into_iter().map(|v| ((v.clamp(0.0, 1.0) * 256.0 + 1e-9).floor() as i64).min(255) as u8).collect()).collect();
    (rows, unsure)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    #[test]
    fn pixel_aligned_rectangle_is_solid() {
        let path = [Element::Move(p(1.0, 1.0)), Element::Line(p(3.0, 1.0)), Element::Line(p(3.0, 3.0)), Element::Line(p(1.0, 3.0)), Element::Close];
        let (cov, _) = coverage(&polygons(&path), 4, 4, Rule::NonZero);
        assert_eq!(cov, vec![vec![0, 0, 0, 0], vec![0, 255, 255, 0], vec![0, 255, 255, 0], vec![0, 0, 0, 0]]);
    }

    /// Two edges on each other, there and back, count as none (as
    /// CoreGraphics' own drawing of these has it; each on its own is a level
    /// off).
    #[test]
    fn edges_on_each_other_are_one() {
        let at = |ps: &[(i32, i32)]| ps.iter().map(|&(x, y)| p(f64::from(x) / 4096.0 + 1.0, f64::from(y) / 4096.0 + 2.0)).collect::<Vec<_>>();
        let one = at(&[(4545, 3574), (-4096, 2305), (-4096, 12), (1596, -5089)]);
        let other = at(&[(1596, -5089), (5493, -4159), (-4384, -1814), (4545, 3574)]);
        let (rows, _) = coverage(&[one, other], 4, 4, Rule::NonZero);
        assert_eq!(rows, vec![vec![0, 34, 4, 0], vec![55, 45, 2, 0], vec![154, 71, 0, 0], vec![0, 0, 0, 0]]);
    }

    /// An outline of upright and level sides near pixels' edges, as a
    /// rectangle's (a T of 24 points drawn at 24.004 has all of its sides so).
    #[test]
    fn outlines_near_pixel_edges_are_in_doubt() {
        let t = |d: f64| [(1.0, 1.0), (4.0 + d, 1.0), (4.0 + d, 2.0), (3.0, 2.0), (3.0, 5.0 + d), (2.0, 5.0 + d), (2.0, 2.0), (1.0, 2.0)].map(|(x, y)| p(x, y));
        assert!(coverage(&[t(0.0).to_vec()], 8, 8, Rule::NonZero).1);
        assert!(!coverage(&[t(0.004).to_vec()], 8, 8, Rule::NonZero).1);
        assert!(coverage(&[t(0.02).to_vec()], 8, 8, Rule::NonZero).1);
    }

    /// A shape the canvas' top cuts to a rectangle is drawn as one (63, where
    /// its exact area is 64/256), as is one its left side does.
    #[test]
    fn cut_to_a_rectangle() {
        let stem = vec![p(0.0, 5.0), p(1.0, 3.0), p(1.0, 1.0), p(2.25, 1.0), p(2.25, 3.0), p(4.0, 5.0)];
        assert_eq!(coverage(&[stem.clone()], 4, 3, Rule::NonZero).0, vec![vec![0; 4], vec![0, 255, 63, 0], vec![0, 255, 63, 0]]);
        assert_eq!(coverage(&[stem.clone()], 4, 4, Rule::NonZero).0[1], vec![0, 255, 64, 0]);
        let house = vec![p(-1.0, 1.0), p(2.25, 1.0), p(2.25, 3.0), p(-1.0, 3.0), p(-2.0, 2.0)];
        assert_eq!(coverage(&[house], 4, 3, Rule::NonZero).0[1], vec![255, 255, 63, 0]);
    }

    /// Three sides near pixels' edges are enough where the path starts up or
    /// down, the one it starts on left out; on a level side it takes all four.
    #[test]
    fn rectangles_near_pixel_edges_are_in_doubt() {
        let (left, right, near, off) = (0.0, 12.9945, 0.0, 9.6);
        let doubt = |path: &[(f64, f64)]| nearly_aligned(&[path.iter().map(|&(x, y)| p(x, y)).collect()], 13, 12);
        assert!(doubt(&[(left, off), (left, near), (right, near), (right, off)]));
        assert!(doubt(&[(right, off), (right, near), (left, near), (left, off)]));
        assert!(doubt(&[(left, off), (left, off), (left, near), (right, near), (right, off)]));
        assert!(!doubt(&[(left, near), (left, off), (right, off), (right, near)]));
        assert!(!doubt(&[(left, off), (right, off), (right, near), (left, near)]));
        assert!(!doubt(&[(left, off), (left, near), (12.99, near), (12.99, off)]));
        assert!(!doubt(&[(left, off), (left, near), (13.0, near), (13.0, off)]));
        assert!(doubt(&[(left, near), (right, near), (right, 12.0), (left, 12.0)]));
    }

    /// A point on its neighbour once rounded to 1/4096 of a pixel is no corner.
    #[test]
    fn a_rectangle_may_end_beside_its_start() {
        let corners = [(1.3, 1.2), (4.7, 1.2), (4.7, 3.6), (1.3, 3.6)].map(|(x, y)| p(x, y));
        let with = |at: usize, q: Point| {
            let mut points = corners.to_vec();
            points.insert(at, q);
            rect_fast(&[points], 6, 5, None)
        };
        let plain = rect_fast(&[corners.to_vec()], 6, 5, None);
        assert!(plain.is_some());
        assert_eq!(with(4, p(1.3, 1.2 + 1e-15)), plain);
        assert_eq!(with(4, p(1.3 - 1e-6, 1.2)), plain);
        assert_eq!(with(2, p(4.7, 1.2 + 1e-6)), plain);
        assert_eq!(with(4, p(1.3, 1.2 + 1.0 / 2048.0)), None);
    }

    /// As CoreGraphics covers a rectangle it clips to; a path left open is
    /// covered as its fill.
    #[test]
    fn clip_rectangles_truncate() {
        let mut path = vec![Element::Move(p(0.5, 0.5)), Element::Line(p(2.0, 0.5)), Element::Line(p(2.0, 2.0)), Element::Line(p(0.5, 2.0)), Element::Close];
        let (rows, sides, sure) = clip_rect(&path, 3, 2, None).unwrap();
        assert_eq!((rows, sides, sure), (vec![vec![63, 127, 0], vec![127, 255, 0]], [0.5, 0.5, 2.0, 2.0], true));
        path.pop();
        assert!(clip_rect(&path, 3, 2, None).is_none());
    }

    #[test]
    fn half_pixel_triangle_covers_half() {
        // The lower-right half of one pixel.
        let path = [Element::Move(p(0.0, 0.0)), Element::Line(p(1.0, 0.0)), Element::Line(p(1.0, 1.0)), Element::Close];
        let (cov, _) = coverage(&polygons(&path), 1, 1, Rule::NonZero);
        assert_eq!(cov, vec![vec![128]]);
    }

    /// Shapes whose pixels need each of the rules above, as CoreGraphics
    /// draws them.
    #[test]
    fn fills_are_coregraphics() {
        let mut n = 0;
        for line in include_str!("../data/fills.txt").lines().filter(|l| !l.starts_with('#')) {
            let (head, path) = line.split_once('|').unwrap();
            let head: Vec<&str> = head.split(' ').collect();
            let point = |t: &str| {
                let (x, y) = t.trim_start_matches(char::is_alphabetic).split_once(',').unwrap();
                p(x.parse().unwrap(), y.parse().unwrap())
            };
            let mut tokens = path.split(' ');
            let mut elements = Vec::new();
            while let Some(t) = tokens.next() {
                elements.push(match t.as_bytes()[0] {
                    b'M' => Element::Move(point(t)),
                    b'L' => Element::Line(point(t)),
                    b'Q' => Element::Quadratic(point(t), point(tokens.next().unwrap())),
                    b'C' => Element::Cubic(point(t), point(tokens.next().unwrap()), point(tokens.next().unwrap())),
                    _ => Element::Close,
                });
            }
            let size = head[0].parse().unwrap();
            let (rows, sure) = coverage(&polygons(&elements), size, size, if head[1] == "1" { Rule::EvenOdd } else { Rule::NonZero });
            let hex: String = rows.iter().flatten().map(|v| format!("{v:02x}")).collect();
            assert_eq!(hex, head[2], "{path}");
            assert!(sure, "{path}");
            n += 1;
        }
        assert_eq!(n, 26);
    }
}
