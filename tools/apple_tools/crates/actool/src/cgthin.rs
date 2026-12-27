//! Strokes at most a pixel wide as CoreGraphics draws them: not as the fill of
//! an outline (`cgstroke`), but each line on its own as one a pixel wide, its
//! levels times the width. Found from bitmaps of our own lines drawn through
//! the public calls, inputs and outputs only (docs/clean-room/actool.md,
//! "Thin strokes"):
//!
//! - Curves are halved as a fill's are, and a path is its lines, one by one.
//! - A line goes along its longer axis a row of pixels at a time (columns, for
//!   a flatter one), from its lower end. Places are in 1/4096 of a pixel, and
//!   every number is rounded by adding a half and cutting.
//! - In a row the line's two sides are taken to 1/256 of a pixel. The pixel
//!   each starts in is covered by a triangle or, where the side stays in it,
//!   by the mean of its ends; the pixels between have what is left of the
//!   width, which is the same in every row.
//! - The rows a line ends in are times the part it covers of them.
//! - Lines add up in the rows one starts and ends in; in others a pixel is the
//!   larger plus a quarter of the smaller.
//! - A line that turns from flat to steep or back, still to the same side and
//!   up or down as before, starts half a pixel early. A closed path that comes
//!   back to its start so has that half pixel drawn last.
//! - Joins and caps are not drawn, but for the caps of a lone line along the
//!   pixels or of a lone dot, which is a filled rectangle.
//!
//! What isn't certain is said to be so: a path that leaves the canvas, or one
//! where a pixel hangs on a rounding that isn't known.

use crate::cgraster::{lines, Element, Point};
use crate::cgstroke::Cap;

/// What a side of the box may be off by, in pixels.
const NEAR: f64 = 1e-5;

/// What half a line's width across may be off by, in 1/4096 of a pixel.
const TIE: f64 = 2e-4;

/// Rounded as every number here is, to the nearest and then towards zero for
/// one below zero (-5.3 is -4).
fn cut(v: f64) -> i64 {
    (v + 0.5) as i64
}
fn single(v: f64) -> f64 {
    v as f32 as f64
}

/// A line: its ends, and which way it goes.
#[derive(Clone, Copy)]
struct Line {
    a: Point,
    b: Point,
    dx: f64,
    dy: f64,
    /// Its ends before they're rounded to single precision.
    exact: (Point, Point),
}

impl Line {
    fn new(a: Point, b: Point) -> Option<Line> {
        let exact = (a, b);
        let [a, b] = [a, b].map(|p| Point { x: single(p.x), y: single(p.y) });
        let (dx, dy) = (single(b.x - a.x), single(b.y - a.y));
        (dx != 0.0 || dy != 0.0).then_some(Line { a, b, dx, dy, exact })
    }
    fn flat(&self) -> bool {
        self.dx.abs() > self.dy.abs()
    }
    /// How far it goes aside for each pixel along.
    fn slope(&self) -> f64 {
        let (along, aside) = if self.flat() { (self.dx, self.dy) } else { (self.dy, self.dx) };
        single(aside * single(1.0 / along))
    }
    /// Whether it turns from flat to steep, or back, on from `before`.
    fn turns(&self, before: &Line) -> bool {
        let same = |a: f64, b: f64| a * b != 0.0 && (a > 0.0) == (b > 0.0);
        self.flat() != before.flat() && same(self.dx, before.dx) && same(self.dy, before.dy)
    }
    /// Half a pixel before its start. (In one of some 400 such paths of curves
    /// a level hangs on whether that is in double precision, `exactly`.)
    fn early(&self, exactly: bool) -> Point {
        let (from, dx, dy) = if exactly { (self.exact.0, self.exact.1.x - self.exact.0.x, self.exact.1.y - self.exact.0.y) } else { (self.a, self.dx, self.dy) };
        let half = 0.5f64.copysign(if self.flat() { dx } else { dy });
        let slope = if !exactly { self.slope() } else if self.flat() { dy / dx } else { dx / dy };
        let (x, y) = if self.flat() { (half, slope * half) } else { (slope * half, half) };
        Point { x: single(from.x - x), y: single(from.y - y) }
    }
}

/// What a line covers of a row's pixels, in 1/256: from the pixel its left
/// side starts in on. `x` is where its middle is at the row's foot, `step` how
/// far it goes in the row and `half` half its width across the row, in 1/4096
/// of a pixel; `steep` 2^24 over the step.
fn row(x: i64, step: i64, half: i64, steep: i64) -> (i64, [i64; 4]) {
    let all = (2 * half) >> 4;
    let triangle = |t: i64| (t * t * steep) >> 21;
    let (left, left_end) = ((x - half) >> 4, (x + step - half) >> 4);
    let (low, high) = (left.min(left_end), left.max(left_end));
    let right = x.min(x + step) + half;
    let (start, end) = ((right >> 4) & 255, ((x.max(x + step) + half) >> 4) & 255);
    let first = low >> 8;
    let last = (x.max(x + step) + half - 1) >> 12;
    let n = (last - first).clamp(0, 3) as usize;
    let mut c = [0; 4];
    if n == 0 {
        return (first, [255, 0, 0, 0]);
    }
    c[0] = if first == high >> 8 || n == 1 { 256 - (((left & 255) + (left_end & 255) + 2) >> 1) } else { triangle(255 - (low & 255)) };
    if n > 1 {
        c[n] = if (right - 1) >> 12 == last { (start + end) >> 1 } else { triangle(end) };
    }
    if n == 3 {
        c[2] = ((start + end + 255) >> 1) - c[3];
    }
    c[1] = all - c.iter().sum::<i64>();
    if n == 2 {
        c[1] = c[1].min(255);
    }
    (first, c)
}

/// What is painted so far, in the pixels of a box (left, right, foot, top).
struct Canvas {
    rows: Vec<Vec<u8>>,
    touched: [i64; 4],
    /// The width in 1/65536 of a pixel.
    width: i64,
    /// What a line's half width across is off by, in 1/4096.
    off: f64,
}

impl Canvas {
    /// Draws from `a` to `b`, along `line`: `half` its half width across,
    /// where that isn't the line's own.
    fn draw(&mut self, line: &Line, a: Point, b: Point, half: Option<i64>) {
        let flat = line.flat();
        let turned = |p: Point| if flat { (p.y, p.x) } else { (p.x, p.y) };
        let (mut a, mut b) = (turned(a), turned(b));
        if b.1 < a.1 {
            std::mem::swap(&mut a, &mut b);
        }
        let slope = line.slope();
        let step = slope * 4096.0;
        let half = half.unwrap_or_else(|| cut(2048.0 * (1.0 + slope * slope).sqrt() + self.off));
        let steep = if step == 0.0 { 0 } else { cut(16_777_216.0 / step).abs().min(1 << 40) };
        let (from, to) = (cut(a.1 * 4096.0), cut(b.1 * 4096.0));
        let (bottom, top) = (from >> 12, (to + 4095) >> 12);
        let (x, step) = (cut(a.0 * 4096.0) + cut((bottom as f64 - a.1) * step), cut(step));
        for y in bottom..top {
            let (first, mut c) = row(x + (y - bottom) * step, step, half, steep);
            // The parts of the row above the start and below the end, one and
            // then the other where both are in it.
            let above = if y == bottom { ((y + 1) * 4096 - from) >> 4 } else { 256 };
            let below = if y + 1 == top { (to - y * 4096) >> 4 } else { 256 };
            c = c.map(|v| (v * above) >> 8);
            // In the first row the third pixel of four is the second again.
            if y == bottom && c_spans(x, step, half) {
                c[2] = (c[1] * above) >> 8;
            }
            for (i, v) in c.into_iter().enumerate() {
                let v = (((v * below) >> 8).min(255) * self.width) >> 16;
                let (x, y) = if flat { (y, first + i as i64) } else { (first + i as i64, y) };
                let [left, right, low, high] = self.touched;
                if v <= 0 || !(left..right).contains(&x) || !(low..high).contains(&y) {
                    continue;
                }
                let along = if flat { x } else { y };
                let to = &mut self.rows[y as usize][x as usize];
                let was = *to as i64;
                *to = if was == 0 || along == bottom || along + 1 == top { was + v } else { was.max(v) + ((was.min(v) + 2) >> 2) }.min(255) as u8;
            }
        }
    }
}

/// What a level line's rectangle covers of each of an axis' pixels, from `lo` to
/// `hi`: its start rounded down to 1/256 of a pixel, its end up to 1/8192, less
/// one, and cut to 1/256. And whether that's known: an end between 1/256 and
/// 1/128 short of a pixel's edge is as often taken for one on it (of 12,000
/// lines, half put near edges, all the 105 that weren't so were such).
fn level(lo: f64, hi: f64, n: usize) -> (Vec<i64>, bool) {
    let (start, end) = ((lo * 256.0).floor() as i64 * 32, (hi * 8192.0).ceil() as i64);
    let covered = (0..n as i64).map(|i| end.min((i + 1) * 8192) - start.max(i * 8192)).map(|v| if v <= 0 { 0 } else { ((v - 1) >> 5).min(255) });
    (covered.collect(), !(31..=65).contains(&(-end).rem_euclid(8192)))
}

/// Whether a row's line touches four pixels.
fn c_spans(x: i64, step: i64, half: i64) -> bool {
    ((x.max(x + step) + half - 1) >> 12) - ((x.min(x + step) - half) >> 12) == 3
}

/// The coverage of the path `path`, in pixels, y up, stroked `width` wide, at
/// most one, rows bottom first; and whether it is of a kind measured exact.
/// (One that leaves the canvas isn't: it is cut there first, some way not
/// known.)
pub fn coverage(path: &[Element], width: f64, turned: bool, cap: Cap, w: usize, h: usize) -> (Vec<Vec<u8>>, bool) {
    let paths = lines(path);
    let empty = vec![vec![0; w]; h];
    let points = || paths.iter().flat_map(|(p, _)| p);
    let inside = points().all(|p| (0.0..=w as f64).contains(&p.x) && (0.0..=h as f64).contains(&p.y));
    if points().next().is_none() {
        return (empty, true);
    }
    // A width a rounding away from another is in doubt, as one a turn may
    // have rounded (`turned`).
    let share = width * 65536.0;
    let plain = !turned && share == share.round() || (share - share.round()).abs() > 1e-6;
    if let [(p, false)] = &paths[..] {
        if let [a, b] = p[..] {
            // (So is one without a length, a dot, with a cap.)
            if a.x == b.x && (a.y != b.y || cap != Cap::Butt) || a.x != b.x && a.y == b.y {
                let (mut l, mut r, mut f, mut t) = (a.x.min(b.x), a.x.max(b.x), a.y.min(b.y), a.y.max(b.y));
                let (half, end) = (width / 2.0, if cap == Cap::Butt { 0.0 } else { width / 2.0 });
                let (across, up) = if a.y == b.y { (end, half) } else { (half, end) };
                (l, r, f, t) = (l - across, r + across, f - up, t + up);
                let ((across, one), (up, other)) = (level(single(l), single(r), w), level(single(f), single(t), h));
                let rows = up.iter().map(|v| across.iter().map(|u| (u * v / 255) as u8).collect()).collect();
                return (rows, inside && one && other && !turned);
            }
        }
    }
    let (l, r) = points().fold((f64::MAX, f64::MIN), |(l, r), p| (l.min(p.x), r.max(p.x)));
    let (f, t) = points().fold((f64::MAX, f64::MIN), |(l, r), p| (l.min(p.y), r.max(p.y)));
    // (Nothing is rounded where every number is a whole one of 1/1024.)
    let whole = |v: f64| v * 1024.0 == (v * 1024.0).round();
    let off = [l, r, f, t].map(|v| if whole(v) && whole(width / 2.0) { 0.0 } else { NEAR });
    let low = |v: f64| ((v - width / 2.0).floor() as i64).max(0);
    let high = |v: f64, n: usize| ((v + width / 2.0).ceil() as i64).min(n as i64);
    let short = std::cell::Cell::new(false);
    let draw = |exactly: bool, more: f64, tie: f64| {
        let mut canvas = Canvas { rows: empty.clone(), touched: [low(l - more * off[0]), high(r + more * off[1], w), low(f - more * off[2]), high(t + more * off[3], h)], width: share as i64, off: tie };
        for (p, closed) in &paths {
            let (start, end) = (p[0], p[p.len() - 1]);
            let back = (*closed && (single(start.x) != single(end.x) || single(start.y) != single(end.y))).then_some((end, start));
            // (One without a length isn't drawn, but the next doesn't go on from
            // the one before it.)
            let lines: Vec<Option<Line>> = p.windows(2).map(|w| (w[0], w[1])).chain(back).map(|(a, b)| Line::new(a, b)).collect();
            let mut before: Option<&Line> = None;
            for line in &lines {
                let Some(line) = line else {
                    before = None;
                    continue;
                };
                let a = if before.is_some_and(|b| line.turns(b)) { line.early(exactly) } else { line.a };
                // (Whether from there it has its own slope or the one it has
                // then decides a level in one of some 300 curves, too.)
                let own = Line::new(a, line.b).filter(|_| exactly).unwrap_or(*line);
                canvas.draw(&own, a, line.b, None);
                before = Some(line);
            }
            // Where a closed one comes back to its start so, the half pixel is
            // drawn last, as wide as a level line.
            if let (true, Some(Some(last)), Some(Some(first))) = (closed, lines.last(), lines.first()) {
                if first.turns(last) {
                    // (Where the first is short that piece is another width, of
                    // the four such of 170 two.)
                    short.set(short.get() || first.dx.abs().max(first.dy.abs()) < 0.35);
                    canvas.draw(first, first.early(exactly), first.a, Some(2048));
                }
            }
        }
        canvas.rows
    };
    // (A side of the box on a pixel's edge but for a rounding may take the
    // pixels beyond it or not.)
    // (Half a line's width across, a rounding from a half, may be rounded
    // either way: of 1,600 paths with a line made to be near one, 44 were a level
    // off, all of them that and by at most 1/10,000.)
    let rows = draw(false, 0.0, 0.0);
    let sure = inside && plain && rows == draw(true, 0.0, 0.0) && [1.0, -1.0].iter().all(|&v| rows == draw(false, v, 0.0) && rows == draw(false, 0.0, v * TIE));
    (rows, sure && !short.get() && !(turned && hangs(path, width, cap, w, h)))
}

/// `path` with each number that isn't a whole one of 1/1024 `by` roundings more
/// or less, the same for one number wherever it is: which, `way` picks.
fn nudged(path: &[Element], by: f64, way: u32) -> Vec<Element> {
    let off = |v: f64, axis: u64| {
        if v * 1024.0 == (v * 1024.0).round() {
            return v;
        }
        let bits = (((v * 4096.0).round() as i64 as u64) * 2 + axis).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40;
        v + v * f64::from(f32::EPSILON) * if bits >> way & 1 == 1 { by } else { -by }
    };
    let at = |p: Point| Point { x: off(p.x, 0), y: off(p.y, 1) };
    path.iter()
        .map(|e| match *e {
            Element::Move(p) => Element::Move(at(p)),
            Element::Line(p) => Element::Line(at(p)),
            Element::Cubic(a, b, c) => Element::Cubic(at(a), at(b), at(c)),
            Element::Quadratic(a, b) => Element::Quadratic(at(a), at(b)),
            Element::Close => Element::Close,
        })
        .collect()
}

/// Whether a level hangs on the last bit of the path's numbers.
fn hangs(path: &[Element], width: f64, cap: Cap, w: usize, h: usize) -> bool {
    let rows = coverage(path, width, false, cap, w, h).0;
    (0..12).any(|way| coverage(&nudged(path, 1.0 + f64::from(way % 2), way), width, false, cap, w, h).0 != rows)
}

/// Whether it does along curves, where which they are isn't certain: of 5,000
/// paths of ours scaled by a transform, 6 had a level off.
pub fn curves_in_doubt(path: &[Element], width: f64, cap: Cap, w: usize, h: usize) -> bool {
    path.iter().any(|e| matches!(e, Element::Cubic(..) | Element::Quadratic(..))) && hangs(path, width, cap, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines, curves and shapes of ours as CoreGraphics drew them.
    #[test]
    fn thin_strokes_are_coregraphics() {
        let mut n = 0;
        for line in include_str!("../data/thin_strokes.txt").lines().filter(|l| !l.starts_with('#')) {
            let (drawn, pixels) = line.split_once('|').unwrap();
            let t: Vec<&str> = drawn.split_whitespace().collect();
            let cap = [Cap::Butt, Cap::Round, Cap::Square][t[1].parse::<usize>().unwrap()];
            let at = |i: usize| Point { x: t[i].parse().unwrap(), y: t[i + 1].parse().unwrap() };
            let (mut path, mut i) = (Vec::new(), 3);
            while i < t.len() {
                let (e, len) = match t[i] {
                    "m" => (Element::Move(at(i + 1)), 3),
                    "l" => (Element::Line(at(i + 1)), 3),
                    "c" => (Element::Cubic(at(i + 1), at(i + 3), at(i + 5)), 7),
                    _ => (Element::Close, 1),
                };
                path.push(e);
                i += len;
            }
            let mut want = vec![vec![0u8; 40]; 40];
            let v: Vec<usize> = pixels.split_whitespace().map(|v| v.parse().unwrap()).collect();
            v.chunks_exact(3).for_each(|p| want[p[1]][p[0]] = p[2] as u8);
            let (rows, sure) = coverage(&path, t[2].parse().unwrap(), false, cap, 40, 40);
            assert!(!sure || rows == want, "{drawn}");
            n += sure as usize;
        }
        assert!(n >= 55, "{n}");
    }

    /// Not known: a path that leaves the canvas, a width a turn may have
    /// rounded, and a lone level line with an end just short of a pixel's edge.
    #[test]
    fn doubts() {
        let sure = |x: f64, width: f64, turned: bool| {
            let path = [Element::Move(Point { x, y: 3.3 }), Element::Line(Point { x: 6.25, y: 3.3 })];
            coverage(&path, width, turned, Cap::Butt, 8, 8).1
        };
        assert!(sure(1.5, 0.5, false));
        assert!(!sure(-1.0, 0.5, false) && !sure(1.5, 0.5, true) && !sure(7.995, 0.5, false));
    }
}
