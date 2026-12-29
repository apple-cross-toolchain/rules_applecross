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
#[derive(Clone, Copy)]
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
/// of them. Of its `rows` those far above and below aren't there: they go in
/// sixteens, by the numbers found here (images of 40 to 161 rows, each cut at
/// every row above and below), and what is left ends as an image does. Such an
/// image has its last bits worked out anew, in a way not found (1 in 100 had a
/// row or a column wrong): the last of what is given is whether it isn't one,
/// and wouldn't be with its ends a rounding away. A JPEG is cut from fewer rows
/// on, each end by itself and to the row: it is known but where the number of
/// rows or a last bit decides a pixel, and not at all where `hidden` has that
/// it wasn't measured.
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
    // The rows left where the seen ones are from `a` to `b` of the image's.
    let left = |a: f64, b: f64| {
        let (mut first, mut last) = all;
        let (above, kept) = (a.floor() as i64, b.ceil() as i64);
        let below = n as i64 - kept;
        if above >= 48 || above >= 32 && below >= 17.max(16 + n as i64 % 16) {
            first = above / 16 * 16;
        }
        if below >= 33 || below >= 17 && above >= 17 {
            last = last.min((kept + 15) / 16 * 16 - 1);
        }
        if first > last {
            all
        } else {
            (first, last)
        }
    };
    let (mut first, mut last, mut settled) = (all.0, all.1, true);
    if rows {
        let source = |v: i64| ((v as f64 - (from + off)) * step).clamp(0.0, n as f64);
        let (a, b) = if step > 0.0 { (source(seen.0), source(seen.1)) } else { (source(seen.1), source(seen.0)) };
        if let Some(most) = hidden {
            // Of a JPEG just the seen rows are there, but for 1/256 of one as in
            // `pixels`, once there are 17 hidden at that end.
            let ends = [a, n as f64 - b].map(|v| v + 1.0 / 256.0);
            settled = ends.iter().all(|v| *v < most || most == HIDDEN && *v >= most + 1.0 && (v - v.round()).abs() > 1e-4);
            let [above, below] = ends.map(|v| if v >= most + 1.0 { v.floor() as i64 } else { 0 });
            (first, last) = (above, all.1 - below);
            if first > last {
                (first, last, settled) = (all.0, all.1, false);
            }
        } else {
            (first, last) = left(a, b);
            // One cut right on a row of its own may be cut there or not.
            settled = [-1e-4, 1e-4].iter().all(|p| [-1e-4, 1e-4].iter().all(|q| left(a + p, b + q) == (first, last)));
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
    let known = !cut || hidden.is_some() && [-1, 0, 1].iter().all(|by| [-TIE, 0, TIE].iter().all(|tie| same(*by, *tie)));
    Some((begin as i64, taps, settled && known))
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
        let seen = (tall as i64 - (at.1 + rows.1) as i64, tall as i64 - (at.1 + rows.0) as i64);
        // Its top, rounded once or, as two operations are, twice.
        let tops = [(self.height as f64).mul_add(high, f * scale), f * scale + self.height as f64 * high];
        let drawn = |edge: f64, fine: bool| {
            let down = Axis { n: self.height, edge: tall as f64 - edge, size: high, step: x * over, seen };
            let whole = hard && across.whole() && down.whole();
            // Whether a step of one or two pixels counts as just that. A whole
            // image that starts beside the bitmap may do so inside a pixel.
            let exact = [across, down].map(|a| !(fine && whole) || (a.edge - a.edge.round()).abs() < 1.0 / 512.0);
            // Four pixels a step and more: an axis by itself, but in a whole image
            // both have to, or have nothing to go between.
            let far = [across, down].map(|a| a.step.abs() >= 4.0);
            let still = [0, 1].map(|i| [across, down][i].step.abs() == 1.0 && exact[i] || [across, down][i].n == 1);
            let nearest = if whole { [(far[0] || far[1]) && (far[0] || still[0]) && (far[1] || still[1]); 2] } else { far };
            let (left, across, _) = taps(across, whole, nearest[0], exact[0], false, None)?;
            let (top, down, known) = taps(down, whole, nearest[1], exact[1], true, self.hidden)?;
            Some(((left, across), (top, down), known))
        };
        let ((left, across), (top, down), known) = drawn(tops[0], true)?;
        // 3 of 348 bitmaps of ours that an image reaches past at the top or foot
        // were other than with its top rounded twice and any step as it is: two
        // where it started 0.0866 and 0.1 of a pixel above, one pixel a step, and
        // one for the rounding. How those are drawn was only seen there, so it
        // isn't known.
        let takes = |t: &[Tap]| t.iter().map(Tap::takes).collect::<Vec<_>>();
        let known = known
            && [(tops[0], false), (tops[1], true), (tops[1], false)]
                .into_iter()
                .all(|(edge, fine)| drawn(edge, fine).is_some_and(|((_, a), (t, d), _)| t == top && takes(&a) == takes(&across) && takes(&d) == takes(&down)));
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
    fn an_image_cut_right_on_a_row_is_not_known() {
        // 34 bitmap rows are 16.06 of its own and 36 are 17, from where on it
        // is cut, where single precision says 16.99999.
        assert!(known(None, (0, 0)) && known(None, (30, 30)) && known(None, (34, 34)));
        assert!(!known(None, (36, 36)) && !known(None, (38, 38)));
    }

    /// Whether an image of so many rows, `high` points up from `foot`, is known
    /// on a bitmap of 20 rows.
    fn on_twenty(rows: usize, high: f64, foot: f64) -> bool {
        let image = Image { width: 4, height: rows, space: 1, components: 1, data: (0..4 * rows).map(|i| i as u8).collect(), interpolate: false, mask: None, photo: None, hidden: None, file: None };
        image.drawn(&[4.0, 0.0, 0.0, high, 0.0, foot], 1.0, (4, 20), (0, 0), 20, ((0, 4), (0, 20)), true).unwrap().1
    }

    #[test]
    fn a_whole_image_that_starts_inside_a_pixel_is_not_known() {
        // One pixel a step, from 4.1 or just 4 above the bitmap.
        assert!(on_twenty(30, 30.0, -6.0) && !on_twenty(30, 30.0, -5.9));
        // One and a half, where two thirds 54 times is 36 rounded twice and a
        // little less rounded once.
        assert!(!on_twenty(54, 36.0, -16.0) && on_twenty(48, 32.0, -12.0));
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
