//! A PDF's images, drawn as CoreGraphics draws them.
//!
//! Every rule here was measured from what the public CGContextDrawPDFPage
//! draws of images of our own, noise and single pixels, at 1x, 2x and 3x
//! (docs/clean-room/actool.md, "Images in PDFs").

use std::rc::Rc;

use crate::photo::Photo;

/// An image of a page's: 8 bits a component, one or three of them, and maybe a
/// mask of its own size.
#[derive(PartialEq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    /// Its colour space's number in the page's resources.
    pub space: usize,
    pub components: usize,
    pub data: Vec<u8>,
    pub interpolate: bool,
    pub mask: Option<Mask>,
    /// The JPEG its pixels are from.
    pub photo: Option<Photo>,
    /// How many rows may be hidden above, and below, before a JPEG of its size
    /// is drawn from fewer than all.
    pub hidden: Option<f64>,
    /// And that file, where it's stored as it is.
    pub file: Option<Vec<u8>>,
}

#[derive(PartialEq)]
pub struct Mask {
    pub data: Vec<u8>,
    pub interpolate: bool,
}

/// The pixels an output pixel takes along an axis: two next to each other, how
/// many eighths of the way it is, and whether the second is the nearer.
#[derive(Clone, Copy, PartialEq)]
struct Tap {
    first: usize,
    second: usize,
    eighths: u32,
    nearer: bool,
}

/// The rows of a JPEG that may be hidden at an end with all of them still there
/// (900 JPEGs and other images of ours, 1 to 52 rows hidden at either end or
/// both: none different below 16, all from 17 on, and at 16 either).
pub const HIDDEN: f64 = 16.0;

/// How far down the farther pixel is shifted, by eighths.
const SHIFTS: [u32; 8] = [0, 4, 3, 2, 1, 2, 3, 4];

impl Tap {
    /// What it takes of which pixels, all of one being the same as none of the
    /// next.
    fn takes(&self) -> (usize, usize, u32, bool) {
        match self.eighths {
            0 => (self.first, self.first, 0, false),
            8 => (self.second, self.second, 0, false),
            _ if self.first == self.second => (self.first, self.first, 0, false),
            e => (self.first, self.second, e, self.nearer),
        }
    }

    fn of(self, (a, b): (u8, u8)) -> u8 {
        if self.eighths == 0 {
            return a;
        }
        if self.eighths == 8 {
            return b;
        }
        let (near, far) = if self.nearer { (b, a) } else { (a, b) };
        let k = SHIFTS[self.eighths as usize];
        near - (near >> k) + (far >> k)
    }
}

/// An axis of an image as it's drawn: its edge in the bitmap, a pixel's size
/// there (less than 0 for backwards), the pixels an output pixel steps over,
/// and the output pixels seen.
#[derive(Clone, Copy)]
struct Axis {
    n: usize,
    edge: f64,
    size: f64,
    step: f64,
    seen: (i64, i64),
}

impl Axis {
    /// The whole output pixels its box is of, but for 1/256 of one.
    fn pixels(&self) -> (f64, f64) {
        let far = self.edge + self.n as f64 * self.size;
        ((self.edge.min(far) + 1.0 / 256.0).floor(), (self.edge.max(far) - 1.0 / 256.0).ceil())
    }

    /// Whether the seen ends of it are the output pixels' own, but for 1/512
    /// of one, or of a pixel of its own where those are the larger.
    fn whole(&self) -> bool {
        let far = self.edge + self.n as f64 * self.size;
        let (from, to) = self.pixels();
        let ends = |short: f64| short * self.step.abs().min(1.0) < 1.0 / 512.0;
        (from < self.seen.0 as f64 || ends(self.edge.min(far) - from)) && (to > self.seen.1 as f64 || ends(to - self.edge.max(far)))
    }
}

impl Axis {
    /// The first and last of the image's rows that are there where only these
    /// are seen, and whether that is sure: those far above and below go in
    /// sixteens, but for 1/256 of a row as in `pixels`, by the numbers found
    /// here (images of 40 to 161 rows, each cut at every row above and below).
    fn kept(&self) -> ((i64, i64), bool) {
        let n = self.n as i64;
        let (from, _) = self.pixels();
        let off = (self.edge - from) as f32 as f64;
        let source = |v: i64| ((v as f64 - (from + off)) * self.step).clamp(0.0, n as f64);
        let (a, b) = if self.step > 0.0 { (source(self.seen.0), source(self.seen.1)) } else { (source(self.seen.1), source(self.seen.0)) };
        let left = |a: f64, b: f64| {
            let (above, kept) = ((a + 1.0 / 256.0).floor() as i64, (b - 1.0 / 256.0).ceil() as i64);
            let below = n - kept;
            let first = if above >= 48 || above >= 32 && below >= 17.max(16 + n % 16) { above / 16 * 16 } else { 0 };
            let last = if below >= 33 || below >= 17 && above >= 17 { ((kept + 15) / 16 * 16).min(n) - 1 } else { n - 1 };
            if first > last { (0, n - 1) } else { (first, last) }
        };
        let rows = left(a, b);
        (rows, [-1e-4, 1e-4].iter().all(|p| [-1e-4, 1e-4].iter().all(|q| left(a + p, b + q) == rows)))
    }
}

/// How far the walk over a JPEG that's cut may start from where it does here, in
/// its own units, and by how much an output pixel may leave the rows there are.
const CUT_BITS: i64 = 1 << 12;
const TIE: i64 = 1 << 19;

/// The taps of `n` pixels drawn from `edge` on, each of `size` output pixels
/// (less than 0 for backwards) and `step` of them an output pixel, and the
/// output pixel the first is of. The box is taken out to whole pixels, but for
/// 1/256 of one. The walk is in 32 bits below the point, cut off there, from
/// the middle of the first output pixel, which is worked out in the doubles
/// written here: where the image is as large as a power of two of the bitmap's
/// pixels each one lies on a tie, and the last bits decide it (4,700 images of
/// that kind and of others, mirrored or not, 1 with a pixel wrong).
///
/// Where both axes are `whole` an output pixel at an end of the image takes
/// the pixel nearest its middle, and else the image's outermost one; `nearest`
/// is whether all of them take the nearest (25,788 images, none wrong). A step
/// of just one or two pixels counts as that if `exact`.
///
/// Only the `seen` output pixels are painted, and the walk starts at the first
/// of them. Of a JPEG's `rows` those far above and below aren't there, each end
/// by itself and to the row, and what is left ends as an image does: the last of
/// what is given is whether it is known, which it isn't where the number of
/// rows or a last bit decides a pixel, and not at all where `hidden` has that
/// it wasn't measured. (Of another image: `Image::cut`.)
fn taps(Axis { n, edge, size, step, seen }: Axis, whole: bool, nearest: bool, exact: bool, rows: bool, hidden: Option<f64>) -> Option<(i64, Vec<Tap>, bool)> {
    const ONE: i64 = 1 << 32;
    let (from, to) = Axis { n, edge, size, step, seen }.pixels();
    if !(1e-4..1e4).contains(&size.abs()) || !(1e-4..1e4).contains(&step.abs()) || !(0.0..1048576.0).contains(&(to - from)) {
        return None;
    }
    let off = (edge - from) as f32 as f64;
    let begin = from.max(seen.0 as f64);
    let start = (((begin + 0.5) * step - (from + off) * step) * ONE as f64) as i64 - ONE / 2;
    let end = off + n as f64 * (size as f32 as f64);
    // Exactly one or two pixels a step.
    let coarse = exact && (step.abs() == 1.0 || step.abs() == 2.0);
    let all = (0, n as i64 - 1);
    let (mut first, mut last, mut settled) = (all.0, all.1, true);
    if let Some(most) = hidden.filter(|_| rows) {
        let source = |v: i64| ((v as f64 - (from + off)) * step).clamp(0.0, n as f64);
        let (a, b) = if step > 0.0 { (source(seen.0), source(seen.1)) } else { (source(seen.1), source(seen.0)) };
        // Of a JPEG just the seen rows are there, but for 1/256 of one as in
        // `pixels`, once there are 17 hidden at that end.
        let ends = [a, n as f64 - b].map(|v| v + 1.0 / 256.0);
        settled = ends.iter().all(|v| *v < most || most == HIDDEN && *v >= most + 1.0 && (v - v.round()).abs() > 1e-4);
        let [above, below] = ends.map(|v| if v >= most + 1.0 { v.floor() as i64 } else { 0 });
        (first, last) = (above, all.1 - below);
        if first > last {
            (first, last, settled) = (all.0, all.1, false);
        }
    }
    let step = (step * ONE as f64) as i64;
    // (`tie` is how far past the rows that are left an output pixel may go.)
    let walk = |start: i64, step: i64, tie: i64| -> Vec<Tap> {
        let pixel = |i: i64| i.clamp(first, last) as usize;
        let one = |i: usize| Tap { first: i, second: i, eighths: 0, nearer: false };
        (0..(to - begin).max(0.0) as i64)
            .map(|k| {
                let at = start + k * step;
                let middle = one(pixel((at + ONE / 2) >> 32));
                // One that isn't wholly the image's.
                let from_first = k + (begin - from) as i64;
                if at + ONE / 2 - step.abs() / 2 < first * ONE - tie {
                    return if whole { middle } else { one(first as usize) };
                }
                if if step > 0 { (from_first + 1) as f64 > end } else { (from_first as f64) < end } {
                    return if whole { middle } else { one(pixel(last)) };
                }
                if last + 1 < n as i64 && at + ONE / 2 + step.abs() / 2 > (last + 1) * ONE + tie {
                    return if whole { middle } else { one(last as usize) };
                }
                if nearest {
                    return middle;
                }
                let (i, f) = (at >> 32, at & (ONE - 1));
                let eighths = match ((8 * f + ONE / 2) >> 32) as u32 {
                    1 if coarse => 0,
                    7 if coarse => 8,
                    e => e,
                };
                Tap { first: pixel(i), second: pixel(i + 1), eighths, nearer: 2 * f >= ONE }
            })
            .collect()
    };
    let taps = walk(start, step, 0);
    // A JPEG that's cut is known where its last bits change no pixel.
    let cut = (first, last) != all;
    let same = |by: i64, tie: i64| walk(start + by * CUT_BITS, step + by, tie).iter().map(Tap::takes).eq(taps.iter().map(Tap::takes));
    let known = !cut || [-1, 0, 1].iter().all(|by| [-TIE, 0, TIE].iter().all(|tie| same(*by, *tie)));
    Some((begin as i64, taps, settled && known))
}

/// Whether each axis takes the nearest pixel (`taps`): one of four pixels a step
/// and more, by itself, but in a whole image both have to be that or have
/// nothing to go between, as with a step of one pixel if `exact`. Of those that
/// start within a pixel, `loose` counts a step of one or two as that as well.
fn nearest(axes: [Axis; 2], exact: [bool; 2], whole: bool, loose: bool) -> [bool; 2] {
    let far = axes.map(|a| a.step.abs() >= 4.0);
    let still = [0, 1].map(|i| axes[i].step.abs() == 1.0 && exact[i] || axes[i].n == 1 || loose && !exact[i] && [1.0, 2.0].contains(&axes[i].step.abs()));
    if whole { [(far[0] || far[1]) && (far[0] || still[0]) && (far[1] || still[1]); 2] } else { far }
}

type Taps = (i64, Vec<Tap>);

/// The taps across and down (`taps`) of an image cut to its rows from `first`
/// to `last`, `wide` output pixels wide: a smaller image, whose place is worked
/// out anew from its own top and foot. What rounding leaves of the left side
/// is what one fused step leaves of it, 1e-15 of a pixel or so, which is enough
/// to make the first column one the image isn't all of. In a whole image a step
/// of one or two pixels is only taken for just that if it starts on a pixel's
/// edge, or across where the pixels are that large. Found from the pixels of
/// 4,152 bitmaps of ours that were cut, of which 6 differ; `known` is whether
/// all would be the same with those roundings a little larger or smaller, which
/// they weren't in 5 of the 6 and 126 more, nor counts the kind of the sixth.
fn cut((across, wide): (Axis, f64), down: Axis, (first, last): (i64, i64), whole: bool) -> Option<(Taps, Taps, bool)> {
    let single = |v: f64| v as f32 as f64;
    let n = (last + 1 - first) as usize;
    let size = wide / across.n as f64;
    let [top, foot] = [first, last + 1].map(|r| down.edge + r as f64 * down.size);
    let high = (foot - top) / n as f64;
    let over = 1.0 / (single(size) * single(high));
    let far = across.edge + wide;
    let edge = (-(across.n as f64)).mul_add(size, far);
    let even = |size: f64| size.abs() == 1.0 || size.abs() == 0.5;
    let exact = if whole { [even(size), top == top.round()] } else { [true; 2] };
    let ulp = |v: f64| (v.abs() * f64::EPSILON).max(f64::MIN_POSITIVE);
    let (dx, dy) = (ulp(far.abs().max(wide.abs())), 4.0 * ulp(top.abs().max(foot.abs()).max(down.seen.1 as f64)));
    // (Neither moves where nothing was rounded.)
    let (dx, dy) = (if size.mul_add(across.n as f64, -wide) == 0.0 { 0.0 } else { dx }, if top == top.round() && down.size.mul_add(down.n as f64, down.edge - (down.edge + down.n as f64 * down.size)) == 0.0 && down.size.mul_add(n as f64, top - foot) == 0.0 { 0.0 } else { dy });
    // (Upside down a tie between two eighths went the other way in one of ours,
    // so there one within what single precision leaves of a place isn't known.)
    let dy = if down.size < 0.0 && single(high) != high { dy.max(1.0 / 65536.0) } else { dy };
    let drawn = |x: f64, y: f64, exact: [bool; 2], loose: bool| {
        let across = Axis { edge: edge + x, size, step: single(high) * over, ..across };
        let down = Axis { n, edge: top + y, size: high, step: single(size) * over, seen: down.seen };
        let nearest = nearest([across, down], exact, whole, loose);
        let (left, across, _) = taps(across, whole, nearest[0], exact[0], false, None)?;
        let (top, down, _) = taps(down, whole, nearest[1], exact[1], false, None)?;
        let moved = |i: usize| i + first as usize;
        Some(((left, across), (top, down.into_iter().map(|t| Tap { first: moved(t.first), second: moved(t.second), ..t }).collect::<Vec<_>>())))
    };
    let is = drawn(0.0, 0.0, exact, false)?;
    let takes = |t: &Taps| (t.0, t.1.iter().map(Tap::takes).collect::<Vec<_>>());
    let same = |x: f64, y: f64, exact: [bool; 2], loose: bool| drawn(x, y, exact, loose).is_some_and(|d| takes(&d.0) == takes(&is.0) && takes(&d.1) == takes(&is.1));
    // (Mirrored ones weren't measured, and one of a step of one or two that
    // starts inside a pixel is like an uncut one: `Image::drawn`.)
    let known = wide > 0.0 && same(0.0, 0.0, [exact[0], true], false) && same(0.0, 0.0, exact, true) && [-1.0, 1.0].iter().all(|x| [-1.0, 1.0].iter().all(|y| same(x * dx, y * dy, exact, false)));
    Some((is.0, is.1, known))
}

impl Image {
    /// Whether it's drawn with the pixels' means rather than from two of them
    /// each way, which isn't known: where it says to and is made smaller.
    pub fn averaged(&self, matrix: &[f64; 6]) -> bool {
        let smaller = matrix[0].abs() < self.width as f64 || matrix[3].abs() < self.height as f64;
        smaller && (self.interpolate || self.mask.as_ref().is_some_and(|m| m.interpolate))
    }

    /// A JPEG as it's decoded for a place: at a half, a quarter or an eighth of
    /// its size where at least so many of its pixels go to each drawn both ways.
    /// None where what's drawn isn't known.
    pub fn sized(self: &Rc<Self>, matrix: &[f64; 6], scale: f64) -> Option<Rc<Image>> {
        let Some(photo) = &self.photo else { return Some(self.clone()) };
        let step = (self.width as f64 / (matrix[0].abs() * scale)).min(self.height as f64 / (matrix[3].abs() * scale));
        let Some(smaller) = [8, 4, 2].into_iter().find(|n| step >= *n as f64) else { return Some(self.clone()) };
        let (width, height) = (self.width / smaller, self.height / smaller);
        // (Its colours go through a mask in another way there.)
        if self.mask.is_some() || width == 0 || height == 0 {
            return None;
        }
        let data = photo.pixels(smaller).ok()?;
        Some(Rc::new(Image { width, height, data, space: self.space, components: self.components, interpolate: false, mask: None, photo: None, hidden: Some(1.0), file: None }))
    }

    /// A pixel's colour times its alpha, and that.
    fn pixel(&self, i: usize) -> [u8; 4] {
        let c = &self.data[i * self.components..];
        let [r, g, b] = if self.components == 1 { [c[0]; 3] } else { [c[0], c[1], c[2]] };
        match &self.mask {
            None => [r, g, b, 255],
            Some(m) => {
                let a = m.data[i];
                let by = |c: u8| ((c as u32 * a as u32 + 127) / 255) as u8;
                [by(r), by(g), by(b), a]
            }
        }
    }

    /// It drawn on a canvas of so many pixels that has its lower left corner at
    /// `at` in the bitmap, `tall` pixels high, where `matrix` takes a square of 1 to the page, at
    /// `scale`: premultiplied, the top row first. What clips it touches the
    /// canvas' `columns` and `rows`, these from the lowest on, and is `hard`
    /// where no pixel is painted in part. And whether all of it is known.
    pub fn drawn(&self, matrix: &[f64; 6], scale: f64, (width, height): (usize, usize), at: (usize, usize), tall: usize, (columns, rows): ((usize, usize), (usize, usize)), hard: bool) -> Option<(Vec<[u8; 4]>, bool)> {
        let [a, b, c, d, e, f] = *matrix;
        if b != 0.0 || c != 0.0 {
            return None;
        }
        // A pixel's size each way, and in single precision turned over as the
        // two of a matrix are.
        let (wide, high) = (a * scale * (1.0 / self.width as f64), d * scale * (1.0 / self.height as f64));
        let (x, y) = (wide as f32 as f64, high as f32 as f64);
        let over = 1.0 / (x * y);
        let across = Axis { n: self.width, edge: e * scale, size: wide, step: y * over, seen: (at.0 as i64 + columns.0 as i64, at.0 as i64 + columns.1 as i64) };
        // What rounding leaves of its top decides a row where a step is a tie, and
        // is what one fused step leaves of it (348 of 348 uncut bitmaps, one of
        // them wrong otherwise). A JPEG's wasn't measured: either has to do.
        let tops = [(self.height as f64).mul_add(high, f * scale), f * scale + self.height as f64 * high];
        let seen = (tall as i64 - (at.1 + rows.1) as i64, tall as i64 - (at.1 + rows.0) as i64);
        let down = Axis { n: self.height, edge: tall as f64 - tops[0], size: high, step: x * over, seen };
        let whole = hard && across.whole() && down.whole();
        let all = (0, self.height as i64 - 1);
        let (kept, settled) = if self.hidden.is_none() { down.kept() } else { (all, true) };
        let ((left, across), (top, down), known) = if kept != all {
            let (across, down, known) = cut((across, a * scale), down, kept, whole)?;
            (across, down, known && settled)
        } else {
            let drawn = |edge: f64, exact: [bool; 2], loose: bool| {
                let down = Axis { edge, ..down };
                let nearest = nearest([across, down], exact, whole, loose);
                Some((taps(across, whole, nearest[0], exact[0], false, None)?, taps(down, whole, nearest[1], exact[1], true, self.hidden)?))
            };
            // A whole image that starts or ends beside the bitmap may do so
            // within a pixel. A step of one or two then counts as just that in
            // some of ours and not in others (nearest in 8 that started 0.1 to
            // 0.17 of a pixel off with two rows or more hidden, and in one of two
            // a step 0.24 off; between two rows in 3 with none hidden and those
            // from 0.2 on), so there the image is known only if it comes to the
            // same.
            let near = |v: f64| !whole || (v - v.round()).abs() < 1.0 / 512.0;
            let exact = [near(across.edge), near(down.edge) && near(down.edge + down.n as f64 * high)];
            let ((left, across), (top, down, known)) = drawn(down.edge, exact, false).map(|((l, a, _), d)| ((l, a), d))?;
            let takes = |t: &[Tap]| t.iter().map(Tap::takes).collect::<Vec<_>>();
            let same = |edge: f64, other: [bool; 2], loose: bool| drawn(edge, other, loose).is_some_and(|((_, a, _), (t, d, _))| t == top && takes(&a) == takes(&across) && takes(&d) == takes(&down));
            let feet = if self.hidden.is_none() { &tops[..1] } else { &tops[..] };
            let known = known && settled && feet.iter().all(|t| same(tall as f64 - t, exact, false) && same(tall as f64 - t, exact, true) && same(tall as f64 - t, [true; 2], false));
            ((left, across), (top, down), known)
        };
        let (left, top) = (left - at.0 as i64, top - (tall as i64 - at.1 as i64 - height as i64));
        let mut out = vec![[0; 4]; width * height];
        for (y, v) in down.iter().enumerate() {
            let Some(row) = usize::try_from(top + y as i64).ok().filter(|r| *r < height) else { continue };
            for (x, u) in across.iter().enumerate() {
                let Some(column) = usize::try_from(left + x as i64).ok().filter(|c| *c < width) else { continue };
                let two = |i: usize| {
                    let (p, q) = (self.pixel(v.first * self.width + i), self.pixel(v.second * self.width + i));
                    std::array::from_fn::<u8, 4, _>(|k| v.of((p[k], q[k])))
                };
                // Down first, then across.
                let (p, q) = (two(u.first), two(u.second));
                out[row * width + column] = std::array::from_fn(|k| u.of((p[k], q[k])));
            }
        }
        Some((out, known))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 85 rows on 90 points at 2x, seen through a clip of so many of the
    /// bitmap's rows from the top and the bottom.
    fn known(hidden: Option<f64>, (top, bottom): (usize, usize)) -> bool {
        let image = Image { width: 2, height: 85, space: 1, components: 3, data: vec![9; 2 * 85 * 3], interpolate: false, mask: None, photo: None, hidden, file: None };
        image.drawn(&[30.0, 0.0, 0.0, 90.0, 0.0, 0.0], 2.0, (60, 180), (0, 0), 180, ((0, 60), (bottom, 180 - top)), false).unwrap().1
    }

    #[test]
    fn an_image_is_cut_by_sixteens() {
        // 34 bitmap rows are 16.06 of its own and 36 are 17, which counts though
        // single precision says 16.99999.
        assert!((28..46).all(|n| known(None, (n, n))));
        let kept = |above: f64| Axis { n: 85, edge: 0.0, size: 1.0, step: above / 36.0, seen: (36, 180) }.kept();
        assert_eq!([31.9, 32.0, 48.0].map(|above| kept(above).0 .0), [0, 0, 48]);
        // Right at 1/256 of a row short it isn't known.
        assert_eq!([48.0, 48.0 - 1.0 / 256.0, 47.99].map(|above| kept(above)), [((48, 84), true), ((48, 84), false), ((0, 84), true)]);
    }

    /// Whether an image of so many rows, `high` points up from `foot`, is known
    /// on a bitmap of 20 rows.
    fn on_twenty(rows: usize, high: f64, foot: f64) -> bool {
        let image = Image { width: 4, height: rows, space: 1, components: 1, data: (0..4 * rows).map(|i| i as u8).collect(), interpolate: false, mask: None, photo: None, hidden: None, file: None };
        image.drawn(&[4.0, 0.0, 0.0, high, 0.0, foot], 1.0, (4, 20), (0, 0), 20, ((0, 4), (0, 20)), true).unwrap().1
    }

    #[test]
    fn a_whole_image_that_starts_inside_a_pixel_is_not_known() {
        // One pixel a step, from 4.1 or just 4 above the bitmap, and from 80.1
        // or 80, where it's cut.
        assert!(on_twenty(30, 30.0, -6.0) && !on_twenty(30, 30.0, -5.9));
        assert!(on_twenty(140, 140.0, -40.0) && !on_twenty(140, 140.0, -39.9));
        // One and a half, where two thirds 54 times is 36 rounded twice and a
        // little less rounded once.
        assert!(on_twenty(54, 36.0, -16.0) && on_twenty(48, 32.0, -12.0));
    }

    #[test]
    fn a_whole_image_of_two_rows_a_step_that_starts_inside_a_pixel_is_not_known() {
        // 38 x 312 on 8 x 156 points, from 86 or 86.238 below a page of 15.
        let image = Image { width: 38, height: 312, space: 1, components: 1, data: (0..38 * 312).map(|i| (i % 251) as u8).collect(), interpolate: false, mask: None, photo: None, hidden: None, file: None };
        let known = |foot: f64| image.drawn(&[8.0, 0.0, 0.0, 156.0, -2.0, foot], 1.0, (16, 15), (0, 0), 15, ((0, 16), (0, 15)), true).unwrap().1;
        assert!(known(-86.0) && !known(-86.238));
    }

    #[test]
    fn a_cut_image_upside_down_with_a_tie_is_not_known() {
        // 411 rows on 376: 23.5 of them are 25.6875 of its own.
        assert!(on_twenty(411, 376.0, -100.0) && !on_twenty(411, -376.0, 353.0 - 4.0));
        assert!(on_twenty(376, -376.0, 349.0));
    }

    #[test]
    fn a_jpeg_cut_at_one_end_is_known_past_16_rows() {
        // 33 bitmap rows are 15.6 of its own, 34 are 16.06, 37 are 17.5.
        for (most, last, next) in [(HIDDEN, 33, Some(37)), (1.0, 2, None)] {
            for ends in [|n| (n, 0), |n| (0, n), |n| (n, n)] {
                assert!(known(Some(most), (0, 0)) && known(Some(most), ends(last)) && !known(Some(most), ends(last + 1)));
                assert_eq!(known(Some(most), ends(37)), next.is_some());
            }
        }
        assert!(known(None, (36, 0)) && known(None, (0, 36)));
    }

    /// Of a JPEG with 17 rows hidden the first row seen isn't mixed with the one
    /// before it, and with 15 it is.
    #[test]
    fn a_cut_jpeg_ends_at_the_rows_seen() {
        let first = |hidden: Option<f64>, rows: usize| {
            let data = (0..85).flat_map(|y| [if y < rows { 0 } else { 200 }; 6]).collect();
            let image = Image { width: 2, height: 85, space: 1, components: 3, data, interpolate: false, mask: None, photo: None, hidden, file: None };
            let top = 3 * rows;
            image.drawn(&[30.0, 0.0, 0.0, 85.0, 0.0, 0.0], 3.0, (90, 255), (0, 0), 255, ((0, 90), (0, 255 - top)), false).unwrap().0[90 * top][0]
        };
        assert_eq!([first(Some(HIDDEN), 17), first(Some(HIDDEN), 15), first(None, 17)], [200, 150, 150]);
    }
}
