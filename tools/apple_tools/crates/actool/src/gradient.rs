//! Gradients as CoreGraphics draws an SVG's (docs/clean-room/actool.md,
//! "Gradients"), found black-box by drawing our own through its public API
//! into bitmaps, and from our own SVGs compiled by Xcode's actool:
//!
//! - CoreSVG gives the gradient no colour space, so its stops are sRGB
//!   colours converted to Generic RGB (clipped to it), interpolated there
//!   unmultiplied, and converted back.
//! - The colours are a table of as many entries as the axis (for a radial
//!   gradient, the radius and the way from the focus to the centre, along the
//!   gradient's own x) is pixels long
//!   and two more, rounded up to a multiple of 16, at most 4096 (`size`): the
//!   first and last the colours beyond the ends, each other's its middle's.
//!   A pixel whose centre is at `t` along the axis, 0 to 1, takes the entry
//!   `(t + 1/N) · (size - 1/256) / (1 + 2/N)`, rounded down, `N` the size less
//!   two, each step in single precision (`Table`).
//! - A linear gradient's `t` is linear in the pixel, its three factors found
//!   from the axis and stepped along the row in single precision (`Axis`).
//! - Each channel, premultiplied, is dithered into a byte by an ordered
//!   pattern of 16 by 16 thresholds from the top left pixel of the shape's
//!   box (`Pattern`).

use crate::colorsync::{to_generic, to_srgb};

/// The thresholds' order, 0 to 255: a value's fraction of a level is
/// rounded up from `(DITHER + 1/2) / 256` on.
const DITHER: [[u8; 16]; 16] = [
    [11, 67, 239, 105, 148, 56, 99, 12, 137, 79, 209, 101, 53, 248, 119, 39],
    [97, 191, 123, 6, 38, 183, 228, 120, 252, 157, 18, 145, 217, 75, 151, 177],
    [213, 49, 163, 204, 250, 71, 143, 26, 50, 202, 111, 35, 171, 1, 59, 227],
    [141, 83, 29, 134, 91, 176, 194, 84, 224, 64, 181, 233, 87, 195, 107, 21],
    [116, 242, 156, 58, 234, 113, 2, 130, 167, 96, 7, 127, 45, 135, 244, 165],
    [186, 8, 219, 104, 17, 210, 46, 247, 24, 154, 238, 190, 78, 222, 31, 70],
    [54, 94, 42, 198, 170, 76, 146, 68, 214, 106, 57, 162, 16, 149, 100, 208],
    [236, 180, 138, 254, 121, 32, 188, 118, 178, 40, 206, 90, 251, 174, 4, 124],
    [158, 80, 20, 66, 150, 230, 88, 14, 243, 136, 28, 142, 112, 62, 200, 37],
    [226, 110, 193, 218, 52, 0, 203, 102, 223, 74, 196, 232, 48, 216, 129, 73],
    [166, 15, 133, 95, 172, 126, 44, 160, 60, 122, 168, 10, 85, 184, 23, 240],
    [51, 211, 34, 245, 72, 225, 182, 144, 22, 255, 98, 152, 246, 117, 147, 103],
    [89, 153, 187, 140, 9, 108, 30, 82, 212, 192, 55, 33, 179, 65, 205, 3],
    [253, 61, 115, 47, 197, 249, 155, 237, 114, 5, 132, 229, 93, 221, 41, 169],
    [201, 25, 231, 173, 86, 128, 63, 36, 92, 175, 69, 161, 13, 139, 81, 109],
    [131, 159, 77, 215, 19, 207, 164, 220, 189, 43, 241, 125, 199, 27, 185, 235],
];

/// A colour of a gradient, sRGB unmultiplied and its opacity, 0 to 1, at
/// its place on the axis.
#[derive(Clone, Copy)]
pub struct Stop {
    pub colour: [f64; 4],
    pub at: f64,
}

/// How certain a pixel of a gradient is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Certain {
    Yes,
    /// The last bits of CoreGraphics' arithmetic decide it, between levels next
    /// to each other.
    Close,
    No,
}

/// A gradient drawn into pixels.
#[derive(Clone)]
pub struct Gradient {
    /// The entries' premultiplied channels, 0 to 255; before the axis'
    /// start; from its end on.
    entries: Vec<[f64; 4]>,
    before: [f64; 4],
    after: [f64; 4],
    axis: Axis,
    /// Scales its dithered pixels.
    pub opacity: u8,
    /// Whether CoreGraphics may take its shape for a rectangle to clip to
    /// (crate::cgraster::clip_rect): an SVG's `path`, but its `rect` only
    /// mirrored; None where that isn't known, as for a path not drawn along
    /// its top or bottom first, clockwise in the pixels.
    pub boxes: Option<bool>,
    /// Whether the table's size is sure: not where the axis is within the last
    /// bits of a length that starts a larger one, unless it is exactly that.
    sized: bool,
    circle: Option<Circle>,
    /// How far from a threshold a value has to be to be sure, in levels.
    margin: f64,
}

/// A linear gradient's axis in pixels, y up: its start, the way to its end,
/// and that way turned left by a right angle in the gradient's own space.
#[derive(Clone, Copy, Default)]
pub struct Axis {
    pub start: (f64, f64),
    pub along: (f64, f64),
    pub across: (f64, f64),
}

impl Axis {
    /// The place on the axis (0 to 1) of a point is `[0] x + [1] y + [2]`,
    /// with x and y from the top left of the pixel `corner` and y down. The
    /// axis is rounded to single precision, and what is found from it again:
    /// found from single pixels, moving the axis until each took its next
    /// entry. Then of 7,400 gradients (some 550 million pixels) of ours,
    /// scaled, turned, skewed and clipped, no pixel differed.
    fn factors(&self, height: usize, corner: (usize, usize)) -> [f32; 3] {
        let [x, y, dx, dy, px, py] = self.rounded(height, corner).map(|v| v as f32 as f64);
        let det = dx * py - dy * px;
        [(py / det) as f32, (-px / det) as f32, (-(x * py - y * px) / det) as f32]
    }

    fn rounded(&self, height: usize, corner: (usize, usize)) -> [f64; 6] {
        let (start, along, across) = (self.start, self.along, self.across);
        [start.0 - corner.0 as f64, height as f64 - start.1 - corner.1 as f64, along.0, -along.1, across.0, -across.1]
    }

    /// Whether the last bits of our double precision can't change how the
    /// axis rounds.
    fn sure(&self, height: usize, corner: (usize, usize)) -> bool {
        settled(&self.rounded(height, corner))
    }
}

/// Whether numbers a few last bits off in double precision are the same in
/// single.
fn settled(v: &[f64]) -> bool {
    v.iter().all(|v| (v - 1e-10) as f32 == (v + 1e-10) as f32 || (*v as f32 as f64 - v).abs() < 1e-10)
}

/// How a place on the axis finds its entry in the table.
struct Table {
    first: f32,
    scale: f32,
}

impl Table {
    fn new(entries: usize) -> Table {
        let first = 1.0 / entries as f32;
        Table { first, scale: (entries as f32 + 2.0 - 1.0 / 256.0) / (1.0 + first + first) }
    }

    fn entry(&self, t: f32) -> usize {
        ((t + self.first) * self.scale) as usize
    }
}

/// Circles from a focus, of no radius, to one around a centre.
#[derive(Clone)]
struct Circle {
    /// The gradient's space from pixels: x's, then y's, multipliers.
    back: [f64; 6],
    focus: (f64, f64),
    centre: (f64, f64),
    r: f64,
}

impl Circle {
    /// The unit circle's matrix to the pixels of a clip box, from its corner,
    /// y down: its x's way, its y's, and the centre.
    fn forward(&self, height: usize, corner: (usize, usize)) -> [f64; 6] {
        let (b, r) = (&self.back, self.r);
        let det = b[0] * b[4] - b[1] * b[3];
        let (u, v) = (self.centre.0 - b[2], self.centre.1 - b[5]);
        let (x, y) = ((b[4] * u - b[1] * v) / det, (b[0] * v - b[3] * u) / det);
        [r * b[4] / det, r * b[3] / det, -r * b[1] / det, -r * b[0] / det, x - corner.0 as f64, height as f64 - y - corner.1 as f64]
    }

    /// The matrix back, by x's, y's and constant multipliers for each: that
    /// to the pixels is rounded to single precision, and the one found from it
    /// again. (Found from the entry each pixel took, 0 of 86 million off in
    /// 280 circles of ours, plain, scaled, turned, skewed and clipped.)
    fn factors(&self, height: usize, corner: (usize, usize)) -> [[f32; 3]; 2] {
        let [a, b, c, d, x, y] = self.forward(height, corner).map(|v| v as f32 as f64);
        let det = a * d - b * c;
        [[(d / det) as f32, (-c / det) as f32, ((c * y - d * x) / det) as f32], [(-b / det) as f32, (a / det) as f32, ((b * x - a * y) / det) as f32]]
    }

    /// Which of the circles goes through the middle of a pixel, y up: 0 the
    /// focus, 1 the outer one.
    fn place(&self, x: usize, y: usize) -> f32 {
        let (x, y, b) = (x as f64 + 0.5, y as f64 + 0.5, &self.back);
        let (x, y) = (b[0] * x + b[1] * y + b[2] - self.focus.0, b[3] * x + b[4] * y + b[5] - self.focus.1);
        let (dx, dy) = (self.centre.0 - self.focus.0, self.centre.1 - self.focus.1);
        let (a, half) = (dx * dx + dy * dy - self.r * self.r, x * dx + y * dy);
        ((half - (half * half - a * (x * x + y * y)).sqrt()) / a) as f32
    }
}

/// The order in which a row takes the thresholds' columns.
enum Pattern {
    Every,
    Pairs,
    Fours,
}

/// How far off a place along the axis may be when its rounding isn't sure:
/// three times single precision's last bit under 1.
const PLACE_MARGIN: f32 = 1.8e-7;
/// A radial one's: 1.0e-6 from the next entry one of 72 was drawn with it.
const RADIUS_MARGIN: f32 = 4e-6;

/// A table's entries but the first and last, for an axis of this length, and
/// whether that's sure.
fn size(length: f64, axis: &Axis) -> (usize, bool) {
    let size = |length: f64| (((length + 2.0) / 16.0).ceil() * 16.0).min(4096.0) as usize;
    let short = |v: f64| v * 1024.0 == (v * 1024.0).round();
    let exact = [axis.start.0, axis.start.1, axis.along.0, axis.along.1, length].into_iter().all(short);
    (size(length) - 2, exact || size(length - 1e-9) == size(length + 1e-9))
}

impl Gradient {
    /// `stops` along an axis `length` pixels long.
    pub fn new(stops: &[Stop], length: f64, axis: Axis) -> Gradient {
        let mut stops: Vec<Stop> = stops.iter().map(|s| Stop { colour: generic(s.colour), at: s.at }).collect();
        // By place, whatever their order (SVG would clamp them).
        stops.sort_by(|a, b| a.at.total_cmp(&b.at));
        let (count, sized) = size(length, &axis);
        // An axis along x or y has the length ours has (some 70 of ours at a
        // boundary, circles too); 9 of 50 diagonal ones there had another.
        let sized = sized || axis.along.0 == 0.0 || axis.along.1 == 0.0;
        // An entry's place is its middle's in single precision.
        let place = |i: usize| f64::from((i as f32 + 0.5) * (1.0 / count as f32));
        let entries = (0..count).map(|i| out(between(&stops, place(i)))).collect();
        Gradient { entries, before: out(between(&stops, 0.0)), after: out(between(&stops, 1.0)), axis, opacity: 255, boxes: None, sized, circle: None, margin: 0.0 }
    }

    pub fn radial(stops: &[Stop], length: f64, back: [f64; 6], focus: (f64, f64), centre: (f64, f64), r: f64) -> Gradient {
        let gradient = Gradient::new(stops, length, Axis::default());
        // Unturned, a length is as exact as its digits; turned, its last bits
        // may differ. With the focus off the centre the size isn't known (2
        // of 7 accepted were drawn with another).
        let size = |length: f64| ((length + 2.0) / 16.0).ceil();
        let sized = gradient.sized && (back[1] == 0.0 && back[3] == 0.0 || size(length - 1e-9) == size(length + 1e-9)) && focus == centre;
        Gradient { circle: Some(Circle { back, focus, centre, r }), sized, ..gradient }
    }

    /// A PDF's, of a colour for each place from 0 to 1, in sRGB unmultiplied:
    /// the same table, without the way through Generic RGB. An entry's place is
    /// its middle's in single precision, its colour is found in double, and that
    /// times 255 is single again (9,000 random RGB gradients of ours, none a
    /// level off; a grey one has a `margin`). `circle` is a radial one's way
    /// back from pixels, centre and radius.
    pub fn shaded(colour: &dyn Fn(f64) -> Option<[f64; 4]>, extend: [bool; 2], margin: f64, length: f64, axis: Axis, circle: Option<([f64; 6], (f64, f64), f64)>, kept: Option<usize>) -> Option<Gradient> {
        // (One kept has the first and the last entry too, and serves lengths
        // up to all of them.)
        let (new, sized) = size(length, &axis);
        let (count, sized) = match kept {
            Some(k) if length <= (k + 2) as f64 => (k, sized || (length - (k + 2) as f64).abs() > 1e-9),
            Some(k) => (new, sized && length - (k + 2) as f64 > 1e-9),
            None => (new, sized),
        };
        let level = |t: f64| Some(colour(t)?.map(|v| f64::from(v as f32 * 255.0)));
        let each = 1.0 / count as f32;
        let entries = (0..count).map(|i| level(f64::from((i as f32 + 0.5) * each))).collect::<Option<_>>()?;
        let beyond = |t: f64, there: bool| if there { level(t) } else { Some([0.0; 4]) };
        let sized = sized && circle.is_none_or(|(back, ..)| back[1] == 0.0 && back[3] == 0.0 || size(length - 1e-9, &Axis::default()).0 == size(length + 1e-9, &Axis::default()).0);
        Some(Gradient {
            entries,
            before: beyond(0.0, extend[0])?,
            after: beyond(1.0, extend[1])?,
            axis,
            opacity: 255,
            boxes: Some(true),
            sized,
            circle: circle.map(|(back, centre, r)| Circle { back, focus: centre, centre, r }),
            margin,
        })
    }

    /// The entries of its table.
    pub fn table(&self) -> usize {
        self.entries.len()
    }

    /// The premultiplied bytes of `width` pixels of the row `y` from the top
    /// of a bitmap `height` pixels high, from the pixel `corner`, at the top
    /// left of the shape's box, on; and how certain each is.
    pub fn row(&self, y: usize, height: usize, corner: (usize, usize), width: usize) -> Vec<([u8; 4], Certain)> {
        let [step, down, from] = self.axis.factors(height, corner);
        let row = y.saturating_sub(corner.1);
        let mut t = 0.5 * step + (row as f32 + 0.5) * down + from;
        let table = Table::new(self.entries.len());
        let thresholds = &DITHER[row % 16];
        // Circles around one centre: the pixel in the unit circle's space,
        // stepped along the row as `t` is.
        let round = self.circle.as_ref().filter(|c| c.focus == c.centre);
        let [along, turned] = round.map_or([[0.0; 3]; 2], |c| c.factors(height, corner));
        let begin = |f: [f32; 3]| 0.5 * f[0] + (row as f32 + 0.5) * f[1] + f[2];
        let (mut u, mut v) = (begin(along), begin(turned));
        let margin = match (&self.circle, round) {
            (Some(_), None) => RADIUS_MARGIN,
            (_, Some(c)) if settled(&c.forward(height, corner)) => 0.0,
            (None, _) if self.axis.sure(height, corner) => 0.0,
            _ => PLACE_MARGIN,
        };
        // How the pattern's columns go along the row: by one; around one
        // centre, unrotated, 0, 1, 1, 2, 2 and so on; and in a row of one
        // colour 0, 1, 1, 2, then 1, 2, 2, 3 and so on by fours.
        let pattern = match &self.circle {
            None if step == 0.0 => Pattern::Fours,
            // Beyond the circle as a line, by the row's single precision y (350
            // circles of ours where that isn't the same as all its pixels
            // beyond, or it only touches the circle).
            Some(c) if c.focus == c.centre && c.back[3] == 0.0 => match v.abs() > 1.0 {
                true => Pattern::Fours,
                false => Pattern::Pairs,
            },
            _ => Pattern::Every,
        };
        (0..width)
            .map(|x| {
                let mut place = t;
                t += step;
                if round.is_some() {
                    place = u.mul_add(u, v * v).sqrt();
                    u += along[0];
                    v += turned[0];
                } else if let Some(c) = &self.circle {
                    place = c.place(corner.0 + x, height - 1 - y);
                }
                let column = match pattern {
                    Pattern::Every => x,
                    Pattern::Pairs => x.div_ceil(2),
                    Pattern::Fours => x / 4 + (x & 1) + (x >> 1 & 1),
                };
                let up = 1.0 - (thresholds[column % 16] as f64 + 0.5) / 256.0;
                let bytes = |c: &[f64; 4]| c.map(|v| (v as f32 + up as f32).floor() as u8);
                let at = |t: f32| {
                    if t < 0.0 {
                        return &self.before;
                    }
                    if t > 1.0 {
                        return &self.after;
                    }
                    match table.entry(t) {
                        0 => &self.before,
                        i => &self.entries[i - 1],
                    }
                };
                let colour = at(place);
                let pixel = bytes(colour);
                let near = colour.iter().any(|v| *v != 0.0 && *v != 255.0 && ((v + up) - (v + up).round()).abs() < self.margin);
                // The most another pixel is off by, of a place a little to either side.
                let off = [place - margin, place + margin].iter().flat_map(|t| std::iter::zip(bytes(at(*t)), pixel)).map(|(a, b)| a.abs_diff(b)).max();
                let certain = match off {
                    _ if !self.sized => Certain::No,
                    Some(0) if !near => Certain::Yes,
                    Some(0 | 1) => Certain::Close,
                    _ => Certain::No,
                };
                (pixel, certain)
            })
            .collect()
    }
}

fn generic(c: [f64; 4]) -> [f64; 4] {
    let [r, g, b] = to_generic([c[0] as f32, c[1] as f32, c[2] as f32]).map(f64::from);
    [r, g, b, c[3]]
}

/// A table's entry in levels, premultiplied, each step in single precision.
fn out(c: [f64; 4]) -> [f64; 4] {
    let [r, g, b] = to_srgb([c[0] as f32, c[1] as f32, c[2] as f32]);
    let alpha = c[3] as f32 * 255.0;
    [r * alpha, g * alpha, b * alpha, alpha].map(f64::from)
}

/// The colour at a place: of stops at one offset the last is the one there.
fn between(stops: &[Stop], t: f64) -> [f64; 4] {
    match stops.partition_point(|s| s.at <= t) {
        0 => stops[0].colour,
        i if i == stops.len() => stops[i - 1].colour,
        i => {
            let (a, b) = (&stops[i - 1], &stops[i]);
            let u = (t - a.at) / (b.at - a.at);
            std::array::from_fn(|c| a.colour[c].mul_add(1.0 - u, b.colour[c] * u))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(axis: Axis, height: usize, corner: (usize, usize), pixel: (usize, usize), entries: usize) -> usize {
        let [step, down, from] = axis.factors(height, corner);
        let mut t = 0.5 * step + ((pixel.1 - corner.1) as f32 + 0.5) * down + from;
        (corner.0..pixel.0).for_each(|_| t += step);
        Table::new(entries).entry(t)
    }

    /// Where CoreGraphics moved a gradient's first pixel from one entry to
    /// the next: the last and first single precision x of the axis' start,
    /// its y, the way to its end, the entries, and the first of the two.
    /// Each is one that `t` not rounded this way gets wrong.
    #[test]
    fn places_change_entry_as_core_graphics() {
        for (last, first, y, d, entries, before) in [
            (-984.4132690429688, -984.413330078125, -6.0, (1695.1631676314014, 252.65252075806973), 1726, 982),
            (-158.3498077392578, -158.34979248046875, 142.625, (-49.30202728343658, -100.83003992191568), 126, 65),
            (-105.47320556640625, -105.47319793701172, 111.0, (-29.75110417154714, -34.69767327849848), 46, 15),
            (17.54466438293457, 17.544662475585938, -145.0, (28.948086261572453, 7.971245418698749), 46, 34),
            (99.69536590576172, 99.69535827636719, 281.625, (183.788377003179, -76.48296893417553), 206, 17),
        ] {
            let at = |x: f64| entry(Axis { start: (x, y), along: d, across: (-d.1, d.0) }, 1, (0, 0), (0, 0), entries);
            assert_eq!((at(last), at(first)), (before, before + 1), "from {last} {y}");
        }
    }

    /// Pixels of skewed gradients clipped to a box, drawn by CoreGraphics:
    /// the axis' start, the way to its end and that way turned, the bitmap's
    /// height, the box' corner, the pixel, the entries and the one it took.
    #[test]
    fn skewed_gradients_as_core_graphics() {
        for (start, along, across, corner, pixel, entries, took) in [
            ((599.8713639162837, -4.113927134484584), (-476.5058476742226, 773.1488366405084), (-1029.4165651291153, -1560.7615273788983), (53, 0), (133, 81), 910, 517),
            ((397.27463964230276, 283.5585946282446), (862.1485447218446, 148.20767718286737), (444.5594383944716, -1719.1050916710046), (53, 16), (468, 21), 878, 49),
            ((482.39918356188895, 49.38290606817375), (-49.53246387253307, 543.4485890364749), (556.7393832203122, -106.86095207953848), (171, 23), (426, 57), 558, 108),
            ((-94.03048953201815, -27.342075714065516), (882.3545878719641, 133.2424898522851), (-127.74300255410583, 430.92356712846424), (179, 57), (472, 210), 894, 560),
        ] {
            assert_eq!(entry(Axis { start, along, across }, 220, corner, pixel, entries), took, "at {pixel:?}");
        }
    }

    /// Of stops at one place the last is the colour there, and before the
    /// first or after the last if they are at an end (nine of ours, drawn by
    /// CoreGraphics; two of 1,600 SVGs of ours had such at 0).
    #[test]
    fn stops_at_one_place() {
        let stops = |at: &[f64]| -> Vec<Stop> { at.iter().enumerate().map(|(i, at)| Stop { colour: [i as f64; 4], at: *at }).collect() };
        for (at, t, took) in [
            (&[0.0, 0.25, 0.25, 1.0][..], 0.25, 2.0),
            (&[0.0, 0.25, 0.25, 0.25, 1.0], 0.25, 3.0),
            (&[0.25, 0.25, 1.0], 0.25, 1.0),
            (&[0.25, 0.25, 0.25, 1.0], 0.0, 0.0),
            (&[0.0, 0.25, 0.25], 0.25, 2.0),
            (&[0.0, 0.0, 1.0], 0.0, 1.0),
            (&[0.0, 1.0, 1.0], 1.0, 2.0),
        ] {
            assert_eq!(between(&stops(at), t), [took; 4], "{at:?} at {t}");
        }
    }
}
