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
//! - A fill of upright and level sides, all of them within 31/4096 px of
//!   pixels' edges, is drawn in whole pixels (`in_whole_pixels`).
//! - Cubics are halved at t = 1/2 until the largest second difference of
//!   their control points, per coordinate, is at most 1/15 of a pixel (`FLAT`).
//!
//! Measured against CoreGraphics' own drawing of shapes this was not made
//! from: exact for 160,000 random triangles, polygons and rounded shapes, 1 of
//! 180,000 polygons over the canvas' top and bottom wrong by a level, none of
//! 6,000 curved ones there, and 8 of 160,000 strokes' outlines. A cut is in
//! doubt where three edges or more all but meet; `cuts_in_doubt` tries the
//! drawing with and without it, and reports the shape if a pixel changes (1 in
//! 200 random strokes, nearly all of them right). Strict mode warns of those,
//! and where a pixel hangs on how two edges on or nearly on each other
//! are taken (`twins_in_doubt`). Of 72,000 pages of polygons and boxes that go
//! over the canvas' sides, or lie beside it, none is wrong, and none of 32,000
//! of such polygons drawn through one another (`coverage_through`).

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
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Element {
    Move(Point),
    Line(Point),
    Cubic(Point, Point, Point),
    Quadratic(Point, Point),
    Close,
}

/// The subpaths of `path` as polygons, cubics flattened. One drawn back to its
/// start before it closes has that point again at its end (`whole_pixels`).
pub fn polygons(path: &[Element]) -> Vec<Vec<Point>> {
    let mut out = Vec::new();
    let mut current: Vec<Point> = Vec::new();
    let finish = |current: &mut Vec<Point>, out: &mut Vec<Vec<Point>>| {
        if current.iter().any(|p| *p != current[0]) {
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

/// The subpaths of `path` as lines, cubics flattened, and whether each is closed.
pub fn lines(path: &[Element]) -> Vec<(Vec<Point>, bool)> {
    let mut out: Vec<(Vec<Point>, bool)> = Vec::new();
    let f = |p: Point| Point { x: (p.x as f32) as f64, y: (p.y as f32) as f64 };
    for e in path {
        let p = match *e {
            Element::Move(p) | Element::Line(p) | Element::Cubic(_, _, p) | Element::Quadratic(_, p) => f(p),
            Element::Close => {
                if let Some(last) = out.last_mut() {
                    last.1 = true;
                }
                continue;
            }
        };
        // One goes on from the start of a closed one.
        match out.last().map(|(points, closed)| (points[0], *closed)) {
            Some((_, false)) if !matches!(e, Element::Move(_)) => {}
            Some((start, true)) if !matches!(e, Element::Move(_)) => out.push((vec![start], false)),
            _ => out.push((vec![p], false)),
        }
        let current = &mut out.last_mut().unwrap().0;
        let from = current[current.len() - 1];
        match *e {
            Element::Cubic(a, b, _) => flatten([from, f(a), f(b), p], 0, current),
            Element::Quadratic(a, _) => flatten_quadratic([from, f(a), p], 0, current),
            _ => {}
        }
        if !matches!(e, Element::Move(_)) {
            current.push(p);
        }
    }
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
/// canvas runs along its side, and its vertices there cut no rows, but for the
/// path's first point and where the canvas' top or bottom cuts an edge (found
/// from the canvases that clips of 26 outlines make; 28,000 pages of polygons
/// over the sides, none wrong). An outline wholly beside the canvas, within
/// its height, draws nothing at all.
fn clip(poly: &[Point], w: f64, h: f64) -> Vec<Fixed> {
    // c at `at` along an edge from (ta, ca) to (tb, cb).
    let meet = |ta: f64, ca: f64, tb: f64, cb: f64, at: f64| ca + (cb - ca) * (at - ta) / (tb - ta);
    // Points, and whether they are vertices beside the canvas.
    let mut out: Vec<(Fixed, bool)> = Vec::with_capacity(poly.len() + 4);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if a.y.max(b.y) < 0.0 || a.y.min(b.y) > h {
            continue;
        }
        // An end, and whether it is a vertex.
        let end = |p: Point| match p.y.clamp(0.0, h) {
            y if y == p.y => (p, true),
            y => (Point { x: meet(a.y, a.x, b.y, b.x, y), y }, false),
        };
        let ((from, starts), (to, ends)) = (end(a), end(b));
        let mut points = vec![(from, starts)];
        for x in if from.x < to.x { [0.0, w] } else { [w, 0.0] } {
            if from.x.min(to.x) < x && x < from.x.max(to.x) {
                points.push((Point { x, y: meet(a.x, a.y, b.x, b.y, x) }, true));
            }
        }
        points.push((to, ends));
        for (p, vertex) in points {
            let p = ((fixed(p.x.clamp(0.0, w)), fixed(p.y)), (p.x < 0.0 || p.x > w) && vertex);
            if out.last() != Some(&p) {
                out.push(p);
            }
        }
    }
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    let n = out.len();
    // Wholly beside the canvas, and neither over nor under it.
    if out.iter().all(|p| p.1) && out.iter().all(|p| p.0 .0 == out[0].0 .0) {
        return vec![];
    }
    let along = |i: usize| {
        let x = out[i].0 .0;
        out[i].1 && out[(i + n - 1) % n].0 .0 == x && out[(i + 1) % n].0 .0 == x
    };
    (0..n).filter(|&i| i == 0 || !along(i)).map(|i| out[i].0).collect()
}

/// `clip` for telling a rectangle: without the points a unit beside the one
/// before, as a start beside the canvas and where its edge meets the side.
fn clip_rounded(poly: &[Point], w: f64, h: f64) -> Vec<Fixed> {
    let mut p = clip(poly, w, h);
    let near = |a: &Fixed, b: &Fixed| (a.0 - b.0).abs() <= 1 && (a.1 - b.1).abs() <= 1;
    p.dedup_by(|b, a| near(a, b));
    while p.len() > 1 && near(&p[0], &p[p.len() - 1]) {
        p.pop();
    }
    p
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

/// What becomes of a column crossing that lies below the cut its piece starts
/// from, its steps having drifted down: it keeps its y (so CoreGraphics has it,
/// but for a few beside a near-level edge), or, to see what hangs on it, is
/// left out, or the steps start anew at a cut.
#[derive(Clone, Copy)]
enum Drift {
    Kept,
    Dropped,
    Restarted(i64),
}

/// An edge's pieces bottom to top, each with its row and the y halfway up
/// the stretch between points it is of (its own ends can drift past those): from the lower vertex
/// through its row crossings, the points at `breaks` (ys in units) and its
/// column crossings to where the row stepper ends.
fn pieces(bottom: Fixed, top: Fixed, breaks: &[i64], drift: Drift) -> Vec<(Fixed, Fixed, i64, f64)> {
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
            let y = match drift {
                Drift::Kept => cols[&k],
                Drift::Dropped if cols[&k] < a.1 => continue,
                Drift::Dropped => cols[&k],
                Drift::Restarted(cut) if cut > a.1 => cols[&k],
                Drift::Restarted(cut) => cut - 1 + floor_div((k * UNIT - xat(cut)).abs() * ((ty - by) * UNIT / (tx - bx).abs()), UNIT),
            };
            let p = (k * UNIT, y);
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
fn rect_fast(polys: &[Vec<Point>], w: usize, h: usize, clip: Option<(&[i64], &[i64])>) -> Option<Vec<Vec<u8>>> {
    let (mut cx, mut cy) = rect_axes(polys, w, h)?;
    if let Some(clip) = clip {
        for (axis, clip) in [(&mut cx, clip.0), (&mut cy, clip.1)] {
            for (a, c) in axis.iter_mut().zip(clip) {
                *a = *a * c / 255;
            }
        }
    }
    Some(cy.iter().map(|&ay| cx.iter().map(|&ax| (ax * ay / 255) as u8).collect()).collect())
}

/// `rect_fast`'s coverage along each axis.
fn rect_axes(polys: &[Vec<Point>], w: usize, h: usize) -> Option<(Vec<i64>, Vec<i64>)> {
    let [x, y] = rect_spans(polys, w, h)?;
    Some((covered(x, w), covered(y, h)))
}

/// What a rectangle from `start` to `end`, in 1/8192 of a pixel, covers of each
/// pixel along an axis, of 255.
fn covered((start, end): (i64, i64), n: usize) -> Vec<i64> {
    (0..n as i64)
        .map(|i| {
            let (a, b) = (start.max(i * 8192), end.min((i + 1) * 8192));
            if b <= a { 0 } else { ((b - a - 1) >> 5).clamp(0, 255) }
        })
        .collect()
}

/// An outline's points as the canvas leaves them, in units.
fn held(p: &[Point], w: usize, h: usize) -> Vec<Fixed> {
    p.iter().map(|q| (fixed(q.x.clamp(0.0, w as f64)), fixed(q.y.clamp(0.0, h as f64)))).collect()
}

/// Whether an outline is all on the canvas.
fn held_whole(p: &[Point], w: usize, h: usize) -> bool {
    p.iter().all(|q| (0.0..=w as f64).contains(&q.x) && (0.0..=h as f64).contains(&q.y))
}

/// The ends along each axis (`rect_spans`) of the rectangle the outlines are
/// once rounded to units, if they are one: points along its level sides and
/// outlines without a height don't count, and an end that leans by so little
/// that it's drawn upright (`rect_spans`) is upright, where the canvas holds
/// all of the outline.
fn rounded_rect(polys: &[Vec<Point>], w: usize, h: usize) -> Option<[(i64, i64); 2]> {
    let mut tall = polys.iter().map(|p| (p, held(p, w, h))).filter(|(_, at)| at.iter().any(|q| q.1 != at[0].1));
    let (Some((p, at)), None) = (tall.next(), tall.next()) else { return None };
    let mut corners = at.clone();
    loop {
        corners.dedup();
        while corners.len() > 1 && corners[0] == corners[corners.len() - 1] {
            corners.pop();
        }
        let n = corners.len();
        let Some(i) = (0..n).find(|&i| corners[(i + n - 1) % n].1 == corners[i].1 && corners[i].1 == corners[(i + 1) % n].1) else { break };
        corners.remove(i);
    }
    // Four, each across from another.
    let lean = if held_whole(p, w, h) { UNIT } else { i64::MAX / 2 };
    let upright = |i: usize| (corners[i].0 - corners[(i + 1) % 4].0).abs().saturating_mul(lean) < (corners[i].1 - corners[(i + 1) % 4].1).abs();
    let level = |i: usize| corners[i].1 == corners[(i + 1) % 4].1 && corners[i].0 != corners[(i + 1) % 4].0;
    if corners.len() != 4 || !(0..2).any(|i| upright(i) && level(i + 1) && upright(i + 2) && level((i + 3) % 4)) {
        return None;
    }
    // Its sides, from the points that are on them once rounded.
    let q = |v: f64| ((v as f32) as f64 * 8192.0).floor() as i64;
    let side = |of: fn(&Fixed) -> i64, exact: &dyn Fn(&Point) -> f64| {
        let (lo, hi) = corners.iter().fold((i64::MAX, i64::MIN), |(lo, hi), c| (lo.min(of(c)), hi.max(of(c))));
        let on = |side: i64| p.iter().zip(&at).filter(move |(_, c)| of(c) == side).map(|(p, _)| exact(p));
        ((q(on(lo).fold(f64::MAX, f64::min)) + 1).div_euclid(32) * 32, q(on(hi).fold(f64::MIN, f64::max)))
    };
    Some([side(|c| c.0, &|p| p.x.clamp(0.0, w as f64)), side(|c| c.1, &|p| p.y.clamp(0.0, h as f64))])
}

/// Whether CoreGraphics draws the outlines in whole pixels: all are of upright
/// and level sides, each from 31 units before a pixel's edge to 30 past it. Of
/// the points as rounded to units, so one whose ends then have one height is
/// level. The side that closes an outline by itself isn't looked at where it's
/// level, unless the canvas' left or right cuts it: an outline drawn from up or
/// down first may start anywhere, and not where its start is drawn again at
/// its end.
fn in_whole_pixels(polys: &[Vec<Point>], w: usize, h: usize) -> bool {
    let near = |v: i64| (-31..=30).contains(&((v + UNIT / 2).rem_euclid(UNIT) - UNIT / 2));
    polys.iter().all(|p| {
        let (at, n) = (held(p, w, h), p.len());
        let again = p[0] == p[n - 1];
        (0..n).all(|i| {
            let j = (i + 1) % n;
            let (a, b) = (at[i], at[j]);
            if a.1 != b.1 {
                return (j == 0 && again) || a.0 == b.0 && near(a.0);
            }
            j == 0 && (again || [&p[i], &p[0], &p[1]].iter().all(|q| (0.0..=w as f64).contains(&q.x))) || near(a.1)
        })
    })
}

/// Whether a side that is upright once rounded to units crosses the canvas'
/// left or right by less than that: cut there it has a corner more, and the
/// outline is no rectangle.
fn crossed(polys: &[Vec<Point>], w: usize) -> bool {
    let sides = |p: &Vec<Point>| (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).collect::<Vec<_>>();
    let over = |a: f64, b: f64| a < 0.0 && b > 0.0 || a > w as f64 && b < w as f64;
    polys.iter().flat_map(sides).any(|(a, b)| fixed(a.y) != fixed(b.y) && fixed(a.x) == fixed(b.x) && (over(a.x, b.x) || over(b.x, a.x)))
}

/// The outlines but those wholly beside the canvas and within its height, which
/// CoreGraphics leaves out.
fn not_beside(polys: &[Vec<Point>], w: usize, h: usize) -> Vec<Vec<Point>> {
    let beside = |p: &Vec<Point>| (p.iter().all(|q| q.x <= 0.0) || p.iter().all(|q| q.x > w as f64)) && p.iter().all(|q| (0.0..=h as f64).contains(&q.y));
    polys.iter().filter(|p| !beside(p)).cloned().collect()
}

/// A side with its end on a pixel's edge where it's up to 63/8192 before it.
fn on_edge((start, end): (i64, i64)) -> (i64, i64) {
    (start, if (-63..0).contains(&((end + 4096).rem_euclid(8192) - 4096)) { (end + 63).div_euclid(8192) * 8192 } else { end })
}

/// The ends along each axis (`rect_spans`) of the rectangle a fill is drawn as
/// (`coverage`), if it's drawn as one.
fn fill_spans(polys: &[Vec<Point>], w: usize, h: usize) -> Option<[(i64, i64); 2]> {
    let polys = &not_beside(polys, w, h)[..];
    if crossed(polys, w) {
        return None;
    }
    let (cut, _) = cut_to_rect(polys, w, h);
    let cut = cut.as_deref().unwrap_or(polys);
    let spans = rect_spans(cut, w, h).or_else(|| rounded_rect(cut, w, h));
    if in_whole_pixels(polys, w, h) { spans.map(|[x, y]| [on_edge(x), on_edge(y)]) } else { spans }
}

/// The coverage of outlines drawn `in_whole_pixels`. What is a rectangle once
/// rounded to units, points along its level sides aside, is drawn as
/// `rect_fast` does, but its right and top sides up to 63/8192 before a pixel's
/// edge are on it. Of the rest every pixel touched is covered whole: along a
/// row by 16 units or more, up and down by one.
fn whole_pixels(polys: &[Vec<Point>], w: usize, h: usize, rule: Rule, cut: bool) -> Vec<Vec<u8>> {
    if let Some([x, y]) = rect_spans(polys, w, h).or_else(|| rounded_rect(polys, w, h)).filter(|_| !cut) {
        return box_of(&covered(on_edge(x), w), &covered(on_edge(y), h));
    }
    // The upright sides, each with its foot, its top and its way.
    let mut sides: Vec<(i64, i64, i64, i32)> = Vec::new();
    for p in polys {
        let at = held(p, w, h);
        let ends = (0..at.len()).map(|i| (at[i], at[(i + 1) % at.len()]));
        sides.extend(ends.filter(|(a, b)| a.1 != b.1).map(|(a, b)| (a.0, a.1.min(b.1), a.1.max(b.1), if b.1 > a.1 { 1 } else { -1 })));
    }
    sides.sort_unstable();
    let mut heights: Vec<i64> = sides.iter().flat_map(|s| [s.1, s.2]).collect();
    heights.sort_unstable();
    heights.dedup();
    let mut rows = vec![vec![0u8; w]; h];
    for band in heights.windows(2) {
        let (mut winding, mut from) = (0, 0);
        for &(x, _, _, way) in sides.iter().filter(|s| s.1 <= band[0] && band[1] <= s.2) {
            let filled = |winding: i32| if rule == Rule::EvenOdd { winding % 2 != 0 } else { winding != 0 };
            let was = filled(winding);
            winding += way;
            if !was && filled(winding) {
                from = x;
            }
            if was && !filled(winding) && from < x {
                let (left, right) = (((from + 15).div_euclid(UNIT)).max(0) as usize, ((x - 16).div_euclid(UNIT) + 1).clamp(0, w as i64) as usize);
                for row in &mut rows[band[0].div_euclid(UNIT) as usize..(band[1] - 1).div_euclid(UNIT) as usize + 1] {
                    row[left.min(right)..right].fill(255);
                }
            }
        }
    }
    rows
}

/// The ends of the rectangle `rect_fast` draws along each axis, in 1/8192 of
/// a pixel.
fn rect_spans(polys: &[Vec<Point>], w: usize, h: usize) -> Option<[(i64, i64); 2]> {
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
    let span = |lo: f64, hi: f64, n: usize| ((q(lo.max(0.0)) + 1).div_euclid(32) * 32, q(hi.min(n as f64)));
    Some([span(x0, x1, w), span(y0, y1, h)])
}

/// The rectangle a shape is once the canvas has cut it, if it is one that isn't
/// already: CoreGraphics takes `rect_fast` for it too, but not where the
/// outline goes over the top's or bottom's height beside the canvas (14,000
/// shapes past each side of a canvas). And whether that is in doubt: where a
/// side leans within a unit of what still counts as upright, or a level one by
/// less than a unit (28 of 6,000 made to come near those were a level off).
fn cut_to_rect(polys: &[Vec<Point>], w: usize, h: usize) -> (Option<Vec<Vec<Point>>>, bool) {
    let Some(rect) = cut_to_corners(polys, w, h) else { return (cut_to_box(polys, w, h).map(|rect| vec![rect]), false) };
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
    let mut cut = polys.iter().map(|p| clip_rounded(p, w as f64, h as f64)).filter(|p| p.iter().any(|q| q.1 != p[0].1));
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
    let p = if p.first() == p.last() { &p[..p.len() - 1] } else { p };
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

/// Whether outlines are near pixels' edges in either of those ways. A
/// fill by itself is drawn as `in_whole_pixels` says; of others it isn't known.
fn nearly_aligned_to(polys: &[Vec<Point>], w: usize, h: usize) -> bool {
    let (cut, _) = cut_to_rect(polys, w, h);
    let polys = cut.as_deref().unwrap_or(polys);
    if rect_spans(polys, w, h).is_some() { nearly_aligned(polys, w, h) } else { polys.iter().any(|p| nearly_aligned_outline(p, w, h)) }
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

/// How much a clip rectangle's two sides along an axis leave of pixel `at`, of
/// 255.
pub fn side(from: f64, to: f64, at: usize) -> i64 {
    let round = |v: f64| (v * 256.0).round() as i64;
    let at = at as i64 * 256;
    (round(to).min(at + 256) - round(from).max(at)).max(0) * 255 / 256
}

/// How much a clip rectangle from 0 to `edge` covers of pixel `at` along an
/// axis, of 255: its edge rounded to 1/256 of a pixel, times 255/256,
/// truncated.
fn clipped(edge: f64, at: usize) -> i64 {
    ((edge * 256.0).round() as i64 - at as i64 * 256).clamp(0, 256) * 255 / 256
}

/// `clipped` for one from `edge` on.
fn starts(edge: f64, at: usize) -> i64 {
    (at as i64 * 256 + 256 - (edge * 256.0).round() as i64).clamp(0, 256) * 255 / 256
}

/// `coverage` inside a clip rectangle from the origin to `clip`: each
/// pixel's coverage times the clip's (its two axes' product over 255,
/// truncated), again over 255 and truncated; a lone rectangle's as
/// `rect_fast` has it. And whether it is of a kind measured
/// exact. The clip is the shapes' `own` box where they're a glyph's.
pub fn coverage_in(polys: &[Vec<Point>], w: usize, h: usize, rule: Rule, clip: (f64, f64), own: bool) -> (Vec<Vec<u8>>, bool) {
    if sliver(polys) {
        return (vec![vec![0; w]; h], true);
    }
    let (cut, doubt) = cut_to_rect(polys, w, h);
    let polys = cut.as_deref().unwrap_or(polys);
    let axis = |edge: f64, n: usize| (0..n).map(|i| clipped(edge, i)).collect::<Vec<_>>();
    if let Some(r) = rect_fast(polys, w, h, Some((&axis(clip.0, w), &axis(clip.1, h)))) {
        // Not sure where a side is in the pixel the clip ends inside: the
        // rectangles a level off are of those. A glyph's outer sides are on
        // its end, but for rounding and a side a little off upright (0.001).
        let on = if own { 1.0 / 512.0 } else { 0.0 };
        let beside = |v: f64, end: f64| end.fract() != 0.0 && v > end.floor() && v < end - on;
        let sure = !polys.iter().flatten().any(|p| beside(p.x, clip.0) || beside(p.y, clip.1));
        return (r, sure && !doubt && !nearly_aligned(polys, w, h));
    }
    // Drawn on the pixels the rounded clip touches: where it ends less than
    // 1/512 of a pixel into the last, that one's left out, and edges are cut
    // at its near side.
    let touched = |edge: f64, n: usize| (((edge * 256.0).round() / 256.0).ceil() as usize).clamp(1, n);
    let (across, up) = (touched(clip.0, w), touched(clip.1, h));
    let (mut rows, known) = coverage_of_other(polys, across, up, rule);
    rows.iter_mut().for_each(|row| row.resize(w, 0));
    rows.resize(h, vec![0; w]);
    (levels_in(rows, clip), known)
}

/// The levels `rows` through a `clip` that ends inside a pixel.
pub fn levels_in(mut rows: Vec<Vec<u8>>, clip: (f64, f64)) -> Vec<Vec<u8>> {
    for (y, row) in rows.iter_mut().enumerate() {
        for (x, a) in row.iter_mut().enumerate() {
            *a = (*a as i64 * (clipped(clip.0, x) * clipped(clip.1, y) / 255) / 255) as u8;
        }
    }
    rows
}

/// What a rectangle's side alone covers of each pixel along an axis, of 255:
/// its start and its end (`rect_spans`).
fn sides((start, end): (i64, i64), n: usize) -> Vec<(i64, i64)> {
    let of = |v: i64| ((v - 1) >> 5).clamp(0, 255);
    (0..n as i64).map(|i| (of((i + 1) * 8192 - start.max(i * 8192)), of(end.min((i + 1) * 8192) - i * 8192))).collect()
}

/// A rectangle painted through one along an axis: in each pixel the starts'
/// product, over 255 and truncated, plus the ends', less 255. That is a plain
/// product where one side is in the pixel, and what the two share where one's
/// start faces the other's end.
fn through(fill: (i64, i64), clip: &[(i64, i64)]) -> Vec<i64> {
    let whole = |(start, end): (i64, i64), i: i64| ((end.min((i + 1) * 8192) - start.max(i * 8192) - 1) >> 5).clamp(0, 255);
    sides(fill, clip.len())
        .iter()
        .zip(clip)
        .enumerate()
        .map(|(i, (f, c))| if *c == (255, 255) { whole(fill, i as i64) } else { (f.0 * c.0 / 255 + f.1 * c.1 / 255 - 255).max(0) })
        .collect()
}

/// The rectangle the canvas leaves of a single outline, if it's one once what
/// runs along itself is dropped, as a part beside the canvas does along its side
/// (within a unit of it counts), and it isn't taken for one as it is.
fn box_left(polys: &[Vec<Point>], w: usize, h: usize) -> Option<Vec<Vec<Point>>> {
    let [p] = polys else { return None };
    if rect_spans(polys, w, h).is_some() {
        return None;
    }
    let on = |v: f64, end: f64| if v * UNIT as f64 <= 1.0 { 0.0 } else if (end - v) * UNIT as f64 <= 1.0 { end } else { v };
    let mut p: Vec<Point> = p.iter().map(|q| Point { x: on(q.x, w as f64), y: on(q.y, h as f64) }).collect();
    while let Some(i) = (0..p.len()).find(|&i| {
        let (a, b, c) = (p[(i + p.len() - 1) % p.len()], p[i], p[(i + 1) % p.len()]);
        a.x == b.x && b.x == c.x || a.y == b.y && b.y == c.y
    }) {
        p.remove(i);
    }
    (p.len() == 4 && (0..4).all(|i| p[i].x == p[(i + 1) % 4].x || p[i].y == p[(i + 1) % 4].y)).then(|| vec![p])
}

/// The pixels the box of `polys` touches, as columns and rows: of what `clip`
/// leaves of them (a clip's tip off the page would make the canvas of what it
/// cuts larger, and an edge a level off).
pub fn pixel_box(polys: &[Vec<Point>], w: usize, h: usize) -> ((usize, usize), (usize, usize)) {
    pixel_box_to(1, polys, w, h)
}

/// `pixel_box` of a box whose sides are rounded to so many units.
fn pixel_box_to(units: i64, polys: &[Vec<Point>], w: usize, h: usize) -> ((usize, usize), (usize, usize)) {
    let points: Vec<Fixed> = polys.iter().flat_map(|p| clip(p, w as f64, h as f64)).collect();
    let span = |c: fn(&Fixed) -> i64| {
        let round = |v: i64| (v + units / 2).div_euclid(units) * units;
        let (lo, hi) = points.iter().map(c).map(round).fold((i64::MAX, 0), |(lo, hi), v| (lo.min(v), hi.max(v)));
        ((lo / UNIT) as usize, ((hi + UNIT - 1) / UNIT) as usize)
    };
    (span(|p| p.0), span(|p| p.1))
}

/// Whether CoreGraphics takes a shape on this canvas for a rectangle.
pub fn is_rect(polys: &[Vec<Point>], w: usize, h: usize) -> bool {
    let (cut, _) = cut_to_rect(polys, w, h);
    rect_spans(cut.as_deref().unwrap_or(polys), w, h).is_some()
}

/// The coverage of `polys` painted through a path, with its rule and whether
/// CoreGraphics has it as a rectangle: the fill is drawn
/// on a canvas cut to the pixels the clip's box touches, and each pixel is the
/// product of the two over 255, truncated where either is taken for a
/// rectangle and to the nearest otherwise; two rectangles are taken an axis at
/// a time (`through`). A mask (`veil`, a level for each pixel) comes between
/// the two, each product rounded as the coverage in it is. And whether both
/// are of a kind measured exact. The boxes `around` it count as clips too, `first`
/// or after the shape. A `fill` is drawn as one by itself (`coverage`) on that
/// canvas; a stroke or a gradient's shape isn't known near pixels' edges.
pub fn coverage_through(clip: (&[Element], Rule, bool), veil: Option<&Veil>, shape: (&[Vec<Point>], Rule, bool), w: usize, h: usize, around: (&[[f64; 4]], bool)) -> (Vec<Vec<u8>>, bool) {
    let outline = polygons(clip.0);
    let touched = veil.map_or_else(|| pixel_box(&outline, w, h), |v| v.touched);
    let (rows, sure) = coverage_through_on(touched, clip, veil, shape, w, h, around);
    // (A clip whose side is over a pixel's edge by less than 1/512 of one may have
    // the shape cut at that edge: seen where `d="M16 25.99985V23L23.5 9L31 23"` is
    // painted at 2x through a rectangle from 13.0001, a level off otherwise.)
    let nearer = veil.map_or_else(|| pixel_box_to(UNIT / 256, &outline, w, h), |v| v.touched);
    let same = nearer == touched || coverage_through_on(nearer, clip, veil, shape, w, h, around).0 == rows;
    (rows, sure && same)
}

/// `coverage_through`, the shape cut to the pixels `touched`.
fn coverage_through_on(((x0, x1), (y0, y1)): ((usize, usize), (usize, usize)), (clip, clip_rule, rect): (&[Element], Rule, bool), veil: Option<&Veil>, (polys, rule, fill): (&[Vec<Point>], Rule, bool), w: usize, h: usize, (around, first): (&[[f64; 4]], bool)) -> (Vec<Vec<u8>>, bool) {
    let outline = polygons(clip);
    // The clip's sides along each axis, where it's taken for a rectangle.
    let (axes, (mut rows, mut sure)) = match rect.then(|| clip_rect(clip, w, h, None)).flatten() {
        Some((rows, [x0, y0, x1, y1], sure)) => {
            let axis = |lo: f64, hi: f64, n: usize| -> Vec<(i64, i64)> { (0..n).map(|i| (starts(lo, i), clipped(hi, i))).collect() };
            (Some((axis(x0, x1, w), axis(y0, y1, h))), (rows, sure))
        }
        None => {
            let (cut, _) = cut_to_rect(&outline, w, h);
            let axes = rect_spans(cut.as_deref().unwrap_or(&outline), w, h).map(|[x, y]| (sides(x, w), sides(y, h)));
            (axes, coverage_of_other(&outline, w, h, clip_rule))
        }
    };
    if let Some(veil) = veil {
        through_veil(&mut rows, &veil.levels, axes.is_some());
    }
    if x0 >= x1 || y0 >= y1 {
        return (vec![vec![0; w]; h], sure);
    }
    let moved: Vec<Vec<Point>> = polys.iter().map(|p| p.iter().map(|p| Point { x: p.x - x0 as f64, y: p.y - y0 as f64 }).collect()).collect();
    let (whole, cut) = (&moved, cut_to_rect(&moved, x1 - x0, y1 - y0).0);
    let moved = cut.as_deref().unwrap_or(&moved);
    // (A clip of outlines with sides a hair apart isn't known: one of two boxes,
    // the first's right side 1/66 of a pixel past the other's left, let more through.)
    sure &= !fill || axes.is_some() || !sides_beside(&outline);
    // (What isn't drawn by itself isn't through a clip.)
    if fill && (sliver(whole) || left_a_sliver(whole, x1 - x0, y1 - y0)) {
        return (vec![vec![0; w]; h], sure);
    }
    let (within, known) = if fill { coverage(whole, x1 - x0, y1 - y0, rule) } else { coverage_of_other(moved, x1 - x0, y1 - y0, rule) };
    sure &= known && (!fill || settled(&not_beside(whole, x1 - x0, y1 - y0), x1 - x0, y1 - y0, rule, &within));
    let square = if fill {
        fill_spans(whole, x1 - x0, y1 - y0)
    } else {
        rect_spans(moved, x1 - x0, y1 - y0)
    };
    if let (Some([x, y]), Some((cx, cy)), None) = (square, &axes, veil) {
        // (A sliver, which by itself isn't drawn at all, isn't known through one:
        // the four seen weren't drawn.)
        sure &= fill || !sliver(moved);
        // (Where the shape and the clip both end in one pixel, what they share
        // isn't known.)
        let both = |f: Vec<(i64, i64)>, c: &[(i64, i64)]| f.iter().zip(c).any(|(f, c)| *f != (255, 255) && *c != (255, 255) && (f.0 == 255) != (c.0 == 255));
        sure &= around.is_empty() || !both(sides(x, x1 - x0), &cx[x0..x1]) && !both(sides(y, y1 - y0), &cy[y0..y1]);
        let (cx, cy) = if first {
            // Those around it go with the clip, before the shape.
            let with = |axis: &[(i64, i64)], from: usize, k: usize| -> Vec<(i64, i64)> {
                let all = |own: i64, of: fn(f64, usize) -> i64, k: usize, i: usize| around.iter().fold(own, |a, b| a * of(b[k], i) / 255);
                axis.iter().enumerate().map(|(i, (start, end))| (all(*start, starts, k, from + i), all(*end, clipped, k + 2, from + i))).collect()
            };
            (through(x, &with(&cx[x0..x1], x0, 0)), through(y, &with(&cy[y0..y1], y0, 1)))
        } else {
            let (mut cx, mut cy) = (through(x, &cx[x0..x1]), through(y, &cy[y0..y1]));
            for [l, b, r, t] in around {
                for (axis, lo, hi, from) in [(&mut cx, l, r, x0), (&mut cy, b, t, y0)] {
                    axis.iter_mut().enumerate().for_each(|(i, a)| *a = *a * side(*lo, *hi, from + i) / 255);
                }
            }
            (cx, cy)
        };
        let mut rows = vec![vec![0; w]; h];
        for (row, ay) in rows[y0..y1].iter_mut().zip(cy) {
            for (a, ax) in row[x0..x1].iter_mut().zip(&cx) {
                *a = (ax * ay / 255) as u8;
            }
        }
        return (rows, sure);
    }
    // (A shape whose rest in the clip's pixels is a rectangle but for what runs
    // along their sides may be taken for one: seen where an L's step is right on
    // the pixels' edge the clip's box ends at, up to 73 levels off. A row or
    // column the clip leaves nothing of doesn't count.)
    if let (None, Some((cx, cy))) = (square, &axes) {
        let held = |axis: &[(i64, i64)], from: usize, to: usize| {
            let some = |i: &usize| axis[*i].0 > 0 && axis[*i].1 > 0;
            (from..to).find(some).zip((from..to).rfind(some)).map(|(a, b)| (a, b + 1))
        };
        if let Some(((a, b), (c, d))) = held(cx, x0, x1).zip(held(cy, y0, y1)) {
            let inside: Vec<Vec<Point>> = moved.iter().map(|p| p.iter().map(|p| Point { x: p.x - (a - x0) as f64, y: p.y - (c - y0) as f64 }).collect()).collect();
            if let Some(left) = box_left(&inside, b - a, d - c) {
                let drawn = rect_spans(&left, b - a, d - c).map(|[x, y]| (through(x, &cx[a..b]), through(y, &cy[c..d])));
                sure &= !nearly_aligned(&left, b - a, d - c)
                    && drawn.is_some_and(|(cx, cy)| (c..d).all(|j| (a..b).all(|i| rows[j][i] as i64 * within[j - y0][i - x0] as i64 / 255 == cx[i - a] * cy[j - c] / 255)));
            }
        }
    }
    // (Which way the product is rounded, for one that may be taken for a
    // rectangle.)
    if square.is_none() && axes.is_none() && (box_left(moved, x1 - x0, y1 - y0).is_some() || fill && left_a_box(whole, x1 - x0, y1 - y0)) {
        sure &= (y0..y1).all(|j| (x0..x1).all(|i| (rows[j][i] as u32 * within[j - y0][i - x0] as u32) % 255 <= 127));
    }
    let truncated = square.is_some() || axes.is_some() && veil.is_none() || fill && left_a_box(whole, x1 - x0, y1 - y0);
    let around: Vec<[Vec<i64>; 2]> = around.iter().map(|b| [(0, w), (1, h)].map(|(k, n)| (0..n).map(|i| side(b[k], b[k + 2], i)).collect())).collect();
    for (y, row) in rows.iter_mut().enumerate() {
        for (x, a) in row.iter_mut().enumerate() {
            let f = if (x0..x1).contains(&x) && (y0..y1).contains(&y) { within[y - y0][x - x0] as u32 } else { 0 };
            let with = |a: u8| around.iter().fold(a, |a, [across, up]| (a as i64 * (across[x] * up[y] / 255) / 255) as u8);
            let shaped = |a: u8| ((a as u32 * f + if truncated { 0 } else { 127 }) / 255) as u8;
            *a = if first { shaped(with(*a)) } else { with(shaped(*a)) };
        }
    }
    (rows, sure)
}

/// Whether the canvas leaves one outline of upright and level sides, of four
/// corners.
fn left_a_box(polys: &[Vec<Point>], w: usize, h: usize) -> bool {
    let mut left = polys.iter().map(|p| clip_rounded(p, w as f64, h as f64)).filter(|p| p.iter().any(|q| q.1 != p[0].1));
    let (Some(p), None) = (left.next(), left.next()) else { return false };
    let n = p.len();
    let along = |i: usize| p[(i + n - 1) % n].1 == p[i].1 && p[i].1 == p[(i + 1) % n].1;
    let corners: Vec<Fixed> = (0..n).filter(|&i| !along(i)).map(|i| p[i]).collect();
    corners.len() == 4 && (0..4).all(|i| corners[i].0 == corners[(i + 1) % 4].0 || corners[i].1 == corners[(i + 1) % 4].1)
}

/// A mask painted through: a level for each pixel, from the bottom row up, and
/// the pixels its box and the clip's both touch.
pub struct Veil {
    pub levels: Vec<Vec<u8>>,
    pub touched: ((usize, usize), (usize, usize)),
}

/// Coverage through a mask: their product over 255, truncated for a rectangle
/// and to the nearest otherwise (108,000 pixels of each kind of ours).
pub fn through_veil(rows: &mut [Vec<u8>], veil: &[Vec<u8>], upright: bool) {
    for (row, veil) in rows.iter_mut().zip(veil) {
        for (a, v) in row.iter_mut().zip(veil) {
            *a = ((*a as u32 * *v as u32 + if upright { 0 } else { 127 }) / 255) as u8;
        }
    }
}

/// The upright rectangle the canvas leaves, if it does, of the one outline it
/// leaves anything of (one flat against its side counts, one with no height
/// doesn't): found in the very points of the cut (`clip`), so one that
/// starts beside the canvas has a point there, and none if that is along an
/// upright side; nor if the outline goes past a corner out there (none of
/// 16,000 boxes over the sides wrong, with round corners, points along their
/// sides or a second outline beside).
fn cut_to_box(polys: &[Vec<Point>], w: usize, h: usize) -> Option<Vec<Point>> {
    if polys.iter().flatten().all(|p| (0.0..=w as f64).contains(&p.x) && (0.0..=h as f64).contains(&p.y)) {
        return None;
    }
    let mut left = polys.iter().map(|p| (p, clip_rounded(p, w as f64, h as f64))).filter(|(_, p)| p.iter().any(|q| q.1 != p[0].1));
    let (Some((only, p)), None) = (left.next(), left.next()) else { return None };
    let n = p.len();
    let along = |i: usize| {
        let (a, b, c) = (p[(i + n - 1) % n], p[i], p[(i + 1) % n]);
        let between = |a: i64, b: i64, c: i64| a.min(c) <= b && b <= a.max(c);
        // (A point along an upright side makes it no rectangle, `rect_spans`.)
        a.1 == b.1 && b.1 == c.1 && between(a.0, b.0, c.0)
    };
    let corners: Vec<Fixed> = (0..n).filter(|&i| !along(i)).map(|i| p[i]).collect();
    let upright = corners.len() == 4 && (0..4).all(|i| corners[i].0 == corners[(i + 1) % 4].0 || corners[i].1 == corners[(i + 1) % 4].1);
    // (The cut has lost where it goes beside the canvas.)
    let (lo, hi) = corners.iter().fold((i64::MAX, i64::MIN), |(lo, hi), q| (lo.min(q.1), hi.max(q.1)));
    let past = |p: &Point| (p.x < 0.0 || p.x > w as f64) && !(lo - 1..=hi + 1).contains(&fixed(p.y.clamp(0.0, h as f64)));
    (upright && !only.iter().any(past)).then(|| corners.iter().map(|&(x, y)| Point { x: x as f64 / UNIT as f64, y: y as f64 / UNIT as f64 }).collect())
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
    /// Those of edges that cross right on a unit.
    on_units: Vec<i64>,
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
    let (mut ys, mut swaps, mut doubtful, mut on_units) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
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
                if y.fract() == 0.0 {
                    on_units.push(at);
                }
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
    Cuts { ys, swaps, doubtful, on_units }
}

/// The 8-bit coverage of `polys` filled by `rule` on a `w` x `h` canvas,
/// rows bottom first, and whether it is of the kind measured exact (see the
/// module's comment). A pixel may still hang on a cut in doubt
/// (`cuts_in_doubt`).
pub fn coverage(polys: &[Vec<Point>], w: usize, h: usize, rule: Rule) -> (Vec<Vec<u8>>, bool) {
    if sliver(polys) {
        return (vec![vec![0; w]; h], true);
    }
    let polys = &not_beside(polys, w, h)[..];
    if polys.is_empty() {
        return (vec![vec![0; w]; h], true);
    }
    let (cut, doubt) = cut_to_rect(polys, w, h);
    let known = !doubt && !unit_in_doubt(polys, w, h);
    let hair = left_a_sliver(polys, w, h);
    let crossed = crossed(polys, w);
    let whole = in_whole_pixels(polys, w, h);
    let polys = cut.as_deref().unwrap_or(polys);
    let rows = if whole {
        whole_pixels(polys, w, h, rule, crossed)
    } else if crossed && (rect_spans(polys, w, h).is_some() || rounded_rect(polys, w, h).is_some()) {
        swept(polys, w, h, rule)
    } else {
        nearly_box(polys, w, h).unwrap_or_else(|| by_edges(polys, w, h, rule))
    };
    // (A sliver the canvas leaves isn't drawn through a clip; by itself it isn't known.)
    let known = known && !(hair && rows.iter().flatten().any(|a| *a != 0));
    (rows, known)
}

/// The coverage of what isn't a fill of its own: a clip, what's painted through
/// one, a stroke, a gradient's shape. It's drawn by its edges wherever they
/// are, and isn't known near pixels' edges, nor where a fill drawn in whole
/// pixels would have others.
pub fn coverage_of_other(polys: &[Vec<Point>], w: usize, h: usize, rule: Rule) -> (Vec<Vec<u8>>, bool) {
    if sliver(polys) {
        return (vec![vec![0; w]; h], true);
    }
    let (cut, doubt) = cut_to_rect(polys, w, h);
    let whole = in_whole_pixels(polys, w, h);
    let known = !doubt && !nearly_aligned_to(polys, w, h);
    let polys = cut.as_deref().unwrap_or(polys);
    let rows = by_edges(polys, w, h, rule);
    let known = known && (!whole || whole_pixels(polys, w, h, rule, false) == rows) && nearly_box(polys, w, h).is_none_or(|b| b == rows);
    (rows, known)
}

/// What `coverage` has of outlines that are a rectangle only once they are
/// rounded to units, but not of one with a corner more at the canvas' side.
fn nearly_box(polys: &[Vec<Point>], w: usize, h: usize) -> Option<Vec<Vec<u8>>> {
    let [x, y] = rounded_rect(polys, w, h).filter(|_| rect_spans(polys, w, h).is_none() && !crossed(polys, w))?;
    Some(box_of(&covered(x, w), &covered(y, h)))
}

/// The coverage of a stroke, as `coverage_of_other`'s, but that one whose
/// outline is a rectangle once it's rounded to units is drawn as that: a level
/// line's, its long sides in several pieces a hair off level. Not one that goes
/// past the canvas, which came out either way: that is known where it comes to
/// the same (`either_way`).
pub fn coverage_of_stroke(polys: &[Vec<Point>], w: usize, h: usize, rule: Rule) -> (Vec<Vec<u8>>, bool) {
    let (cut, doubt) = cut_to_rect(polys, w, h);
    if !polys.iter().all(|p| held_whole(p, w, h)) {
        let (rows, known) = coverage_of_other(polys, w, h, rule);
        let known = known && either_way(polys, w, h, rule, &rows);
        return (rows, known);
    }
    if doubt || cut.is_some() || sliver(polys) || in_whole_pixels(polys, w, h) || nearly_aligned_to(polys, w, h) {
        return coverage_of_other(polys, w, h, rule);
    }
    nearly_box(polys, w, h).map_or_else(|| coverage_of_other(polys, w, h, rule), |rows| (rows, true))
}

/// Whether a stroke's outlines are drawn alike whichever way CoreGraphics takes
/// them: edge by edge, as a rectangle or in whole pixels.
fn either_way(polys: &[Vec<Point>], w: usize, h: usize, rule: Rule, rows: &[Vec<u8>]) -> bool {
    let whole = in_whole_pixels(polys, w, h);
    rows == swept(polys, w, h, rule) && nearly_box(polys, w, h).is_none_or(|b| b == rows) && canvas_box(polys, w, h).is_none_or(|b| b == rows) && (!whole || [false, true].iter().all(|cut| whole_pixels(polys, w, h, rule, *cut) == rows))
}

/// The coverage of the upright rectangle the canvas leaves of outlines, wherever
/// they go beside it (`cut_to_box` has none where one goes past a corner there; a
/// square cap whose curve went under the canvas beyond its side was drawn as one).
fn canvas_box(polys: &[Vec<Point>], w: usize, h: usize) -> Option<Vec<Vec<u8>>> {
    let mut left = polys.iter().map(|p| clip_rounded(p, w as f64, h as f64)).filter(|p| p.iter().any(|q| q.1 != p[0].1));
    let (Some(mut p), None) = (left.next(), left.next()) else { return None };
    while let Some(i) = (0..p.len()).find(|&i| {
        let (a, b, c) = (p[(i + p.len() - 1) % p.len()], p[i], p[(i + 1) % p.len()]);
        a.0 == b.0 && b.0 == c.0 || a.1 == b.1 && b.1 == c.1
    }) {
        p.remove(i);
    }
    if p.len() != 4 || !(0..4).all(|i| p[i].0 == p[(i + 1) % 4].0 || p[i].1 == p[(i + 1) % 4].1) {
        return None;
    }
    let ends = |of: fn(&Fixed) -> i64| (p.iter().map(of).min().unwrap_or(0) * 8192 / UNIT, p.iter().map(of).max().unwrap_or(0) * 8192 / UNIT);
    Some(box_of(&covered(ends(|c| c.0), w), &covered(ends(|c| c.1), h)))
}

/// A rectangle's coverage from what it covers along each axis.
fn box_of(cx: &[i64], cy: &[i64]) -> Vec<Vec<u8>> {
    cy.iter().map(|ay| cx.iter().map(|ax| (ax * ay / 255) as u8).collect()).collect()
}

/// The coverage of outlines wherever their sides are: a rectangle's, or edge by
/// edge.
fn by_edges(polys: &[Vec<Point>], w: usize, h: usize, rule: Rule) -> Vec<Vec<u8>> {
    if let Some(rows) = rect_fast(polys, w, h, None) {
        return rows;
    }
    swept(polys, w, h, rule)
}

/// The coverage drawn edge by edge, whatever the shape.
fn swept(polys: &[Vec<Point>], w: usize, h: usize, rule: Rule) -> Vec<Vec<u8>> {
    let polys: Vec<Vec<Fixed>> = polys
        .iter()
        .map(|p| clip(p, w as f64, h as f64))
        .filter(|p| !p.is_empty())
        .collect();
    let cuts = crossings(&polys);
    sweep(&polys, w, h, rule, &cuts.ys, &cuts.swaps, Twins::Known, |_| true).0
}

/// Whether what Xcode draws of the outlines near pixels' edges isn't certain:
/// where one of several is of upright and level sides and a single unit high
/// in all (16 of 171 made so were drawn otherwise; a speck of 30 units or less
/// across counts only where all is in whole pixels), where one by itself has a
/// side a unit high that another upright one goes on from (1 of 556 with a
/// side so), and where all sides are near those edges but one leans by a unit.
fn unit_in_doubt(polys: &[Vec<Point>], w: usize, h: usize) -> bool {
    let (mut leans, mut thin, mut goes_on) = (false, false, false);
    let whole = in_whole_pixels(polys, w, h);
    for p in polys {
        let mut at = held(p, w, h);
        at.dedup();
        let sides: Vec<(Fixed, Fixed)> = (0..at.len()).map(|i| (at[i], at[(i + 1) % at.len()])).filter(|(a, b)| a != b).collect();
        let most = sides.iter().filter(|(a, b)| a.1 != b.1).map(|(a, b)| (a.0 - b.0).abs()).max();
        leans |= most == Some(1);
        if most != Some(0) {
            continue;
        }
        let (lo, hi) = at.iter().fold((i64::MAX, i64::MIN), |(lo, hi), q| (lo.min(q.1), hi.max(q.1)));
        let (left, right) = at.iter().fold((i64::MAX, i64::MIN), |(lo, hi), q| (lo.min(q.0), hi.max(q.0)));
        thin |= hi - lo == 1 && (right - left > 30 || whole);
        let up = |(a, b): (Fixed, Fixed)| (b.1 - a.1).abs();
        goes_on |= (0..sides.len()).any(|i| {
            let (one, next) = (up(sides[i]), up(sides[(i + 1) % sides.len()]));
            one.min(next) == 1
        });
    }
    let box_too = || rect_spans(polys, w, h).or_else(|| rounded_rect(polys, w, h)).is_some();
    polys.len() > 1 && thin || polys.len() == 1 && goes_on && whole && !box_too() || leans && nearly_aligned_to(polys, w, h)
}

/// Whether the outlines are drawn some other way than edge by edge.
fn without_edges(polys: &[Vec<Point>], w: usize, h: usize) -> bool {
    sliver(polys) || in_whole_pixels(polys, w, h) || rect_spans(polys, w, h).or_else(|| rounded_rect(polys, w, h)).is_some()
}

/// Whether a pixel hangs on where two edges are cut that cross right on a
/// unit. CoreGraphics nearly always does it above the crossing, and at it in 4
/// or 5 of 100, whatever the edges' slopes (33,204 shapes). What sets those
/// apart isn't known.
fn crossing_in_doubt(polys: &[Vec<Fixed>], cuts: &Cuts, w: usize, h: usize, rule: Rule) -> bool {
    let mut tried = cuts.on_units.clone();
    tried.sort_unstable();
    tried.dedup();
    tried.into_iter().any(|at| {
        let near = |row: usize| (floor_div(at - 2, UNIT)..=floor_div(at, UNIT)).contains(&(row as i64));
        let rows = |ys: &[i64], swaps: &[Swap]| sweep(polys, w, h, rule, ys, swaps, Twins::Known, near).0;
        let lower = |y: i64| if y == at { at - 1 } else { y };
        // (Alone, and where another cut is there as well, beside it.)
        let ys: Vec<i64> = cuts.ys.iter().map(|&y| lower(y)).collect();
        let both: Vec<i64> = cuts.ys.iter().copied().chain([at - 1]).collect();
        let swaps: Vec<Swap> = cuts.swaps.iter().map(|s| Swap { at: lower(s.at), ..*s }).collect();
        let known = rows(&cuts.ys, &cuts.swaps);
        [rows(&ys, &swaps), rows(&both, &swaps)].iter().any(|other| (0..h).filter(|&row| near(row)).any(|row| other[row] != known[row]))
    })
}

/// Whether a pixel hangs on a cut in doubt: a byte changes with it made or not
/// made. Which of the two CoreGraphics does there isn't certain, though it's
/// nearly always what `coverage` has: of 5,456 shapes made to have edges cross
/// or touch at one place, and such a pixel, 59 are a level off, none more.
/// Also where two cross right on a unit (`crossing_in_doubt`).
pub fn cuts_in_doubt(polys: &[Vec<Point>], w: usize, h: usize, rule: Rule) -> bool {
    let (cut, _) = cut_to_rect(polys, w, h);
    let polys = cut.as_deref().unwrap_or(polys);
    if without_edges(polys, w, h) {
        return false;
    }
    let polys: Vec<Vec<Fixed>> = polys.iter().map(|p| clip(p, w as f64, h as f64)).filter(|p| !p.is_empty()).collect();
    let cuts = crossings(&polys);
    crossing_in_doubt(&polys, &cuts, w, h, rule) || cuts.doubtful.iter().any(|&y| {
        let near = |row: usize| [floor_div(y - 1, UNIT), floor_div(y, UNIT)].contains(&(row as i64));
        let (rows, _) = sweep(&polys, w, h, rule, &cuts.ys, &cuts.swaps, Twins::Known, near);
        let made: Vec<i64> = cuts.ys.iter().copied().chain([y]).collect();
        let left: Vec<i64> = cuts.ys.iter().copied().filter(|&v| v != y).collect();
        let others: Vec<Swap> = cuts.swaps.iter().filter(|s| s.at != y).copied().collect();
        [(made, &cuts.swaps), (left, &others)].iter().any(|(ys, swaps)| {
            let (other, _) = sweep(&polys, w, h, rule, ys, swaps, Twins::Known, near);
            (0..h).filter(|&row| near(row)).any(|row| other[row] != rows[row])
        })
    })
}

/// Whether a pixel hangs on how an edge is taken that is so near level that it
/// is drawn upright (`stepped`). Of 240,000 thin polygons 139 are a level off
/// or two, all of them with such an edge (6,662 have one): in a pixel by 1/4096
/// of its area, where the edge stands or another passes its ends, or by where
/// another's column crossings go that drifted below a cut. The rule isn't
/// known, so this tries those: 3 are neither this nor in another doubt.
pub fn level_edges_in_doubt(polys: &[Vec<Point>], w: usize, h: usize, rule: Rule) -> bool {
    let (cut, _) = cut_to_rect(polys, w, h);
    let polys = cut.as_deref().unwrap_or(polys);
    if without_edges(polys, w, h) {
        return false;
    }
    let polys: Vec<Vec<Fixed>> = polys.iter().map(|p| clip(p, w as f64, h as f64)).filter(|p| !p.is_empty()).collect();
    // In the order `areas` has them.
    let edges: Vec<(Fixed, Fixed)> = polys.iter().flat_map(|p| (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()]))).filter(|(a, b)| a.1 != b.1).map(|(a, b)| if a.1 < b.1 { (a, b) } else { (b, a) }).collect();
    let near_level = |&(b, t): &(Fixed, Fixed)| (t.1 - b.1) * UNIT < (t.0 - b.0).abs();
    let flat: Vec<(Fixed, Fixed)> = edges.iter().copied().filter(near_level).collect();
    if flat.is_empty() {
        return false;
    }
    let row_of = |y: i64| floor_div(y, UNIT).clamp(0, h as i64 - 1) as usize;
    let near = |row: usize| flat.iter().any(|&(b, t)| (row_of(b.1 - 1)..=row_of(t.1 + 1)).contains(&row));
    let cuts = crossings(&polys);
    let drawn = |drift: &dyn Fn(usize) -> Drift| areas(&polys, w, h, rule, &cuts.ys, &cuts.swaps, Twins::Known, drift, near).0;
    let known = drawn(&|_| Drift::Kept);
    let differs = |other: Vec<Vec<f64>>| other.iter().flatten().zip(known.iter().flatten()).any(|(a, b)| level(*a) != level(*b));
    // Where an edge passes the lower end of a near-level one that goes on from
    // one below, past its middle.
    let anew = |i: usize| {
        let (c, u) = edges[i];
        let passed = |&&(b, t): &&(Fixed, Fixed)| {
            let middle = floor_div(b.0 + t.0, 2) as f64;
            let x = c.0 as f64 + (u.0 - c.0) as f64 * (b.1 - c.1) as f64 / (u.1 - c.1) as f64;
            c.1 < b.1 && b.1 < u.1 && middle.min(t.0 as f64) < x && x < middle.max(t.0 as f64) && edges.iter().any(|e| e.1 == b)
        };
        flat.iter().filter(passed).map(|f| f.0 .1 + 1).max().map_or(Drift::Kept, Drift::Restarted)
    };
    if differs(drawn(&|_| Drift::Dropped)) || differs(drawn(&anew)) {
        return true;
    }
    let hangs = |x: i64, y: i64| {
        let (column, unit) = (floor_div(x, UNIT), 1.0 / UNIT as f64);
        (0..w as i64).contains(&column) && {
            let area = known[row_of(y)][column as usize];
            level(area + unit) != level(area) || area > unit && level(area - unit) != level(area)
        }
    };
    flat.iter().any(|&(b, t)| {
        [b.1 - 1, b.1, t.1 - 1, t.1].into_iter().any(|y| {
            let passing = edges.iter().filter(|e| !near_level(e) && e.0 .1 <= y + 1 && y <= e.1 .1);
            let mut at = passing.flat_map(|&(c, u)| [y, y + 1].map(|y| c.0 + (y.clamp(c.1, u.1) - c.1) * (u.0 - c.0) / (u.1 - c.1)));
            hangs(floor_div(b.0 + t.0, 2), y) || hangs(b.0, y) || hangs(t.0, y) || at.any(|x| hangs(x, y))
        })
    })
}

/// Whether a fill's coverage `rows` on a clip's canvas is the same whichever way it's
/// drawn: what the canvas leaves only upright and level sides of, near pixels' edges,
/// comes out in whole pixels in some bitmaps, though the outline has others beyond it.
fn settled(polys: &[Vec<Point>], w: usize, h: usize, rule: Rule, rows: &[Vec<u8>]) -> bool {
    if in_whole_pixels(polys, w, h) || polys.iter().all(|p| held_whole(p, w, h)) {
        return true;
    }
    let unit = |v: i64| v as f64 / UNIT as f64;
    let left = polys.iter().map(|p| clip_rounded(p, w as f64, h as f64)).filter(|p| p.iter().any(|q| q.0 != p[0].0) && p.iter().any(|q| q.1 != p[0].1));
    let left: Vec<Vec<Point>> = left.map(|p| p.iter().map(|&(x, y)| Point { x: unit(x), y: unit(y) }).collect()).collect();
    left.is_empty() || !in_whole_pixels(&left, w, h) || [false, true].iter().all(|cut| whole_pixels(&left, w, h, rule, *cut) == rows)
}

/// Whether upright or level sides of two outlines, half a pixel long or more, are
/// beside each other by a hair, 1/64 of a pixel at most, near a pixel's edge.
fn sides_beside(polys: &[Vec<Point>]) -> bool {
    let near = |v: i64| ((v + UNIT / 2).rem_euclid(UNIT) - UNIT / 2).abs() <= UNIT / 64;
    [false, true].iter().any(|level| {
        // Each side's place, and from where to where it goes.
        let of = |p: &Vec<Point>| -> Vec<(i64, i64, i64)> {
            let at = |q: &Point| if *level { (fixed(q.y), fixed(q.x)) } else { (fixed(q.x), fixed(q.y)) };
            let ends = (0..p.len()).map(|i| (at(&p[i]), at(&p[(i + 1) % p.len()])));
            ends.filter(|(a, b)| a.0 == b.0 && (a.1 - b.1).abs() >= UNIT / 2 && near(a.0)).map(|(a, b)| (a.0, a.1.min(b.1), a.1.max(b.1))).collect()
        };
        let sides: Vec<_> = polys.iter().map(of).collect();
        let hair = |a: &(i64, i64, i64), b: &(i64, i64, i64)| (1..=UNIT / 64).contains(&(a.0 - b.0).abs()) && a.1 < b.2 && b.1 < a.2;
        sides.iter().enumerate().any(|(i, a)| sides[..i].iter().flatten().any(|b| a.iter().any(|a| hair(a, b))))
    })
}

/// Whether what the canvas leaves of outlines that go past it is a `sliver`: an L
/// whose step is a hair inside the canvas, say.
fn left_a_sliver(polys: &[Vec<Point>], w: usize, h: usize) -> bool {
    let unit = |v: i64| v as f64 / UNIT as f64;
    let left: Vec<Vec<Point>> = polys.iter().map(|p| clip(p, w as f64, h as f64).into_iter().map(|(x, y)| Point { x: unit(x), y: unit(y) }).collect()).collect();
    !polys.iter().all(|p| held_whole(p, w, h)) && sliver(&left)
}

/// Whether CoreGraphics draws nothing of the path: at most 30/4096 of a pixel
/// wide or high in all (36,000 thin shapes, none wider missing).
fn sliver(polys: &[Vec<Point>]) -> bool {
    // (Of the edges that aren't level: one that goes over what is there and
    // back along a level side is no wider for it.)
    let edges = polys.iter().flat_map(|p| (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()]))).filter(|(a, b)| fixed(a.y) != fixed(b.y));
    let mut ends = [i64::MAX, i64::MIN, i64::MAX, i64::MIN];
    for p in edges.flat_map(|(a, b)| [a, b]) {
        let (x, y) = (fixed(p.x), fixed(p.y));
        ends = [ends[0].min(x), ends[1].max(x), ends[2].min(y), ends[3].max(y)];
    }
    ends[1].saturating_sub(ends[0]) <= 30 || ends[3].saturating_sub(ends[2]) <= 30
}

/// Whether a pixel hangs on two edges on each other, or nearly, where which
/// way CoreGraphics takes them (`Twins`) isn't certain. Of 72,000 shapes drawn
/// from such a pair 221 are a level off somewhere, and one drawn from none
/// can't be for this.
pub fn twins_in_doubt(polys: &[Vec<Point>], w: usize, h: usize, rule: Rule) -> bool {
    if without_edges(polys, w, h) {
        return false;
    }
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
    let (areas, unsure) = areas(polys, w, h, rule, cuts, swaps, twins, &|_| Drift::Kept, wanted);
    (areas.into_iter().map(|r| r.into_iter().map(level).collect()).collect(), unsure)
}

/// The alpha of a pixel so much of which is covered.
fn level(area: f64) -> u8 {
    ((area.clamp(0.0, 1.0) * 256.0 + 1e-9).floor() as i64).min(255) as u8
}

/// `sweep` before the areas become alphas; `drift` is for each edge that isn't
/// level, in the path's order.
#[allow(clippy::too_many_arguments)]
fn areas(polys: &[Vec<Fixed>], w: usize, h: usize, rule: Rule, cuts: &[i64], swaps: &[Swap], twins: Twins, drift: &dyn Fn(usize) -> Drift, wanted: impl Fn(usize) -> bool) -> (Vec<Vec<f64>>, bool) {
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
            let pieces = pieces(bottom, top, &breaks, drift(edges.len())).into_iter().map(|(a, b, r, m)| (to_f(a), to_f(b), r, m)).collect();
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
    (acc, unsure)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    /// What a clip's canvas leaves of a fill: an L's hair inside it isn't drawn, and a
    /// rectangle near pixels' edges all round comes out either way.
    #[test]
    fn fills_a_clip_cuts() {
        let path = |p: &[(f64, f64)]| -> Vec<Element> { p.iter().enumerate().map(|(i, &(x, y))| if i == 0 { Element::Move(Point { x, y }) } else { Element::Line(Point { x, y }) }).chain([Element::Close]).collect() };
        let through = |p: &[(f64, f64)], (w, h): (f64, f64)| coverage_through((&path(&[(2.0, 1.0), (2.0 + w, 1.0), (2.0 + w, 1.0 + h), (2.0, 1.0 + h)]), Rule::NonZero, true), None, (&polygons(&path(p)), Rule::NonZero, true), 12, 12, (&[], true));
        let step = |x: f64| through(&[(x, 1.0), (1.0, 1.0), (1.0, 11.0), (9.0, 11.0), (9.0, 8.0), (x, 8.0)], (5.0, 7.0));
        assert_eq!(step(2.0057), (vec![vec![0; 12]; 12], true));
        assert_ne!(step(2.02).0, vec![vec![0; 12]; 12]);
        // 1/200 of a pixel short of one above, and on beside the canvas through its foot.
        let across = |y: f64| through(&[(19.0, 2.0), (19.0, -5.0), (4.0, -5.0), (4.0, y), (22.0, y), (22.0, 2.0)], (4.0, 8.0)).1;
        assert!(!across(6.995));
        assert!(across(6.9));
    }

    /// A pixel that hangs on a vertex lying on another edge is in doubt (this
    /// one of ours is a level off in CoreGraphics' drawing), but not the same
    /// without the shape whose vertex it is, nor a plain one.
    #[test]
    fn edges_that_meet_at_one_place_are_in_doubt() {
        let shape = |points: &[(f64, f64)]| points.iter().map(|&(x, y)| p(x, y)).collect::<Vec<_>>();
        let whole = [
            shape(&[(8.0, 6.0), (4.0, 11.0), (2.0, 7.0), (10.0, 2.0), (7.0, 14.0), (14.0, 12.0)]),
            shape(&[(12.0, 9.0), (3.0, 7.0), (4.0, 8.0), (5.0, 4.0), (7.0, 15.0), (2.0, 5.0), (13.0, 4.0)]),
            shape(&[(13.0, 3.0), (1.0, 10.0), (3.0, 9.0), (3.0, 1.0)]),
        ];
        assert!(cuts_in_doubt(&whole, 16, 16, Rule::NonZero));
        assert!(!cuts_in_doubt(&whole[..1], 16, 16, Rule::NonZero));
        assert!(!cuts_in_doubt(&whole[2..], 16, 16, Rule::NonZero));
    }

    /// CoreGraphics draws this triangle's pixel (6, 1) a level lower than
    /// `coverage`: its upper edge is so near level that it is drawn upright.
    /// Not in doubt are the same a little steeper, and a plain near-level edge.
    #[test]
    fn near_level_edges_are_in_doubt() {
        let doubt = |points: &[(f64, f64)]| level_edges_in_doubt(&[points.iter().map(|&(x, y)| p(x / 4096.0, y / 4096.0)).collect()], 40, 12, Rule::NonZero);
        assert!(doubt(&[(25170.0, 6234.0), (161120.0, 5607.0), (145650.0, 6205.0)]));
        assert!(!doubt(&[(25170.0, 6236.0), (161120.0, 5607.0), (145650.0, 6205.0)]));
        assert!(!doubt(&[(8192.0, 8192.0), (40960.0, 8192.0), (40960.0, 24576.0), (8192.0, 24577.0)]));
    }

    #[test]
    fn pixel_aligned_rectangle_is_solid() {
        let path = [Element::Move(p(1.0, 1.0)), Element::Line(p(3.0, 1.0)), Element::Line(p(3.0, 3.0)), Element::Line(p(1.0, 3.0)), Element::Close];
        let (cov, _) = coverage(&polygons(&path), 4, 4, Rule::NonZero);
        assert_eq!(cov, vec![vec![0, 0, 0, 0], vec![0, 255, 255, 0], vec![0, 255, 255, 0], vec![0, 0, 0, 0]]);
    }

    /// The outlines of three level strokes of ours, off level or upright by
    /// less than a unit or by one, are drawn as a rectangle, by a fill as by a
    /// stroke (the levels are of Xcode 27.2's bitmaps of them).
    #[test]
    fn a_rectangle_but_for_units_is_one() {
        let of = |ps: &[(f64, f64)]| [ps.iter().map(|&(x, y)| p(x / 4096.0, y / 4096.0)).collect::<Vec<_>>()];
        for (outline, rows) in [
            (
                of(&[(30193.938, 31793.15), (62221.801, 31793.137), (68365.797, 31793.135), (68365.797, 19505.135), (62221.797, 19505.137), (30193.932, 19505.15), (24049.932, 19505.152), (24049.938, 31793.152), (30193.938, 31793.15)]),
                [(4, [7, 60, 41]), (5, [32, 255, 176]), (7, [24, 195, 134])],
            ),
            (
                of(&[(24017.393, 38238.586), (59487.309, 38239.082), (64607.309, 38239.152), (64607.453, 27999.154), (59487.453, 27999.082), (24017.537, 27998.586), (18897.537, 27998.516), (18897.393, 38238.516), (24017.393, 38238.586)]),
                [(6, [16, 42, 32]), (7, [98, 255, 197]), (9, [32, 85, 65])],
            ),
            (
                of(&[(27453.783, 25347.389), (74290.781, 25347.244), (79015.516, 25347.23), (79015.492, 15897.758), (74290.75, 15897.772), (27453.754, 15897.916), (22729.018, 15897.931), (22729.047, 25347.402), (27453.783, 25347.389)]),
                [(3, [13, 30, 8]), (4, [115, 255, 74]), (6, [21, 48, 13])],
            ),
        ] {
            let (stroke, known) = coverage_of_stroke(&outline, 28, 16, Rule::NonZero);
            assert!(known && stroke == coverage(&outline, 28, 16, Rule::NonZero).0);
            for (y, levels) in rows {
                let row: Vec<u8> = stroke[y].iter().copied().filter(|a| *a != 0).collect();
                assert_eq!([row[0], row[1], row[row.len() - 1]], levels, "row {y}");
            }
        }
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

    /// By the rule measured (`in_whole_pixels`): an outline of upright and level sides, all
    /// near pixels' edges, covers every pixel it touches whole (a T of 24
    /// points drawn at 24.004 has all of its sides so), and one with a side
    /// further off is drawn edge by edge.
    #[test]
    fn outlines_near_pixel_edges_cover_whole_pixels() {
        let t = |d: f64| [(1.0, 1.0), (4.0 + d, 1.0), (4.0 + d, 2.0), (3.0, 2.0), (3.0, 5.0 + d), (2.0, 5.0 + d), (2.0, 2.0), (1.0, 2.0)].map(|(x, y)| p(x, y));
        let drawn = |d: f64| coverage(&[t(d).to_vec()], 6, 7, Rule::NonZero);
        let whole = |right: u8, top: u8| {
            let mut rows = vec![vec![0; 6], vec![0, 255, 255, 255, right, 0]];
            rows.extend(vec![vec![0, 0, 255, 0, 0, 0]; 3]);
            rows.extend([vec![0, 0, top, 0, 0, 0], vec![0; 6]]);
            rows
        };
        assert_eq!(drawn(0.0), (whole(0, 0), true));
        assert_eq!(drawn(0.003), (whole(0, 255), true));
        assert_eq!(drawn(0.005), (whole(255, 255), true));
        assert_eq!(drawn(0.02), (whole(5, 5), true));
    }

    /// CoreGraphics' own drawing: a box whose left side crosses the canvas' by a
    /// hair isn't drawn as a rectangle (222 where one has 221).
    #[test]
    fn a_side_that_crosses_the_canvas() {
        let at = |left: f64| [(left, 36320.43359375), (12321.0830078125, 36320.43359375), (12321.0830078125, 20480.0), (-9.335068170912564e-05, 20480.0)].map(|(x, y)| p(x / 4096.0, y / 4096.0));
        let top = |left: f64| coverage(&[at(left).to_vec()], 5, 9, Rule::NonZero).0[8].clone();
        assert_eq!(top(3.1139313705352833e-06)[..3], [222; 3]);
        assert_eq!(top(-9.335068170912564e-05)[..3], [221; 3]);
    }

    /// Four corners make a rectangle only with their sides upright and level,
    /// and a box a unit high beside another shape isn't certain.
    #[test]
    fn rectangles_once_rounded() {
        let of = |points: &[(f64, f64)]| rounded_rect(&[points.iter().map(|&(x, y)| p(x, y)).collect()], 8, 8);
        assert_eq!(of(&[(1.0, 1.0), (3.5, 1.0), (3.5, 2.0), (2.0, 2.0), (1.0, 2.0)]), Some([(8192, 28672), (8192, 16384)]));
        assert_eq!(of(&[(1.0, 2.0), (2.0, 1.0), (3.0, 2.0), (2.0, 3.0)]), None);
        assert_eq!(of(&[(2.0, 1.0), (4.0, 1.0), (4.0, 4.0), (4.0, 1.0)]), None);
        let (square, thin) = ([(1.0, 1.0), (3.0, 1.0), (3.0, 3.0), (1.0, 3.0)], [(4.0, 4.0), (6.0, 4.0), (6.0, 4.0 + 1.0 / 4096.0), (4.0, 4.0 + 1.0 / 4096.0)]);
        let [square, thin] = [square, thin].map(|q| q.map(|(x, y)| p(x, y)).to_vec());
        assert!(coverage(&[square.clone()], 8, 8, Rule::NonZero).1);
        assert!(!coverage(&[square, thin], 8, 8, Rule::NonZero).1);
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

    /// CoreGraphics' own drawing: what the canvas' side leaves of a box is a
    /// rectangle if it starts at a corner, and none if it starts partway up its
    /// side.
    #[test]
    fn a_box_started_beside_the_canvas() {
        let mut path: Vec<Point> = [(-4.0, 0.5), (-4.0, 2.5), (1.75, 2.5), (1.75, 0.5)].map(|(x, y)| p(x, y)).to_vec();
        let drawn = |path: &[Point]| coverage(&[path.to_vec()], 4, 4, Rule::NonZero);
        assert_eq!(drawn(&path), (vec![vec![127, 95, 0, 0], vec![255, 191, 0, 0], vec![127, 95, 0, 0], vec![0; 4]], true));
        path.insert(0, p(-4.0, 1.5));
        path.push(path[1]);
        path.remove(1);
        assert_eq!(drawn(&path), (vec![vec![128, 96, 0, 0], vec![255, 192, 0, 0], vec![128, 96, 0, 0], vec![0; 4]], true));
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

    /// CoreGraphics' own drawing of three pages: a path's first point cuts a
    /// row beside the canvas and its others don't, and an outline beside it
    /// counts only if it goes over or under it too.
    #[test]
    fn beside_the_canvas_only_a_start_counts() {
        let of = |ps: &[(f64, f64)]| ps.iter().map(|&(x, y)| p(x, y)).collect::<Vec<_>>();
        let drawn = |polys: &[Vec<Point>]| coverage(polys, 6, 4, Rule::NonZero).0;
        let mut path = of(&[(-2.0, 3.4), (4.1, 0.5), (2.1, 0.8)]);
        let mut rows = vec![vec![0, 3, 65, 49, 0, 0], vec![50, 138, 66, 0, 0, 0], vec![50, 0, 0, 0, 0, 0], vec![0; 6]];
        assert_eq!(drawn(&[path.clone()]), rows);
        path.rotate_left(1);
        rows[0][2] = 66;
        assert_eq!(drawn(&[path]), rows);
        let shape = of(&[(4.8, 3.0), (1.9, 3.4), (1.8, 0.9)]);
        let mut rows = vec![vec![0, 1, 0, 0, 0, 0], vec![0, 44, 156, 12, 0, 0], vec![0, 34, 255, 220, 57, 0], vec![0, 10, 81, 45, 11, 0]];
        assert_eq!(drawn(&[shape.clone(), of(&[(-2.0, 2.7), (-2.3, 2.4), (-2.4, 3.4)])]), rows);
        rows[2][1] = 35;
        assert_eq!(drawn(&[shape, of(&[(-2.0, 2.7), (-2.3, 2.4), (-2.4, -1.5)])]), rows);
    }

    /// CoreGraphics' own drawing: a fill through a path is drawn on a canvas
    /// that ends where the clip does on the page, not at its tip below it (31
    /// at the first row's fifth pixel then), and through a rectangle its
    /// product is truncated.
    #[test]
    fn a_clip_cuts_the_canvas_of_its_fill() {
        let of = |ps: &[(f64, f64)]| ps.iter().map(|&(x, y)| p(x, y)).collect::<Vec<_>>();
        let path = |ps: &[(f64, f64)]| {
            let mut path: Vec<Element> = of(ps).into_iter().map(Element::Line).collect();
            path[0] = Element::Move(p(ps[0].0, ps[0].1));
            path.push(Element::Close);
            path
        };
        let fill = [of(&[(7.0, 1.7), (2.7, 0.1), (1.8, 4.2)])];
        let (rows, sure) = coverage_through((&path(&[(3.6, 3.1), (1.8, 1.8), (5.4, -2.0)]), Rule::NonZero, false), None, (&fill, Rule::NonZero, true), 6, 4, (&[], true));
        assert_eq!(rows, vec![vec![0, 0, 9, 133, 30, 0], vec![0, 0, 129, 255, 42, 0], vec![0, 0, 65, 188, 0, 0], vec![0, 0, 0, 1, 0, 0]]);
        assert!(sure);
        let square = [of(&[(0.5, 0.5), (2.5, 0.5), (2.5, 2.5), (0.5, 2.5)])];
        let (rows, _) = coverage_through((&path(&[(0.5, 0.5), (3.0, 0.5), (3.0, 3.0), (0.5, 3.0)]), Rule::NonZero, true), None, (&square, Rule::NonZero, true), 3, 3, (&[], true));
        assert_eq!(rows, vec![vec![15, 63, 31], vec![63, 255, 127], vec![31, 127, 63]]);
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
