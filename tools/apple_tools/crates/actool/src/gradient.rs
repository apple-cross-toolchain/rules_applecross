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
//!   `(t (size - 2) + 1) / size · (size - 1/256)`, rounded down.
//! - Each channel, premultiplied, is dithered into a byte by an ordered
//!   pattern of 16 by 16 thresholds from the top left pixel of the shape's
//!   box (`Pattern`).

use std::sync::OnceLock;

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

/// Generic RGB's and sRGB's colorants, as their profiles hold them, by X, Y
/// and Z and then red, green and blue, in units of 2^-16.
const GENERIC: [[f64; 3]; 3] = [[29773.0, 23157.0, 10266.0], [15854.0, 44147.0, 5535.0], [976.0, 5940.0, 47158.0]];
const SRGB: [[f64; 3]; 3] = [[28578.0, 25241.0, 9376.0], [14581.0, 46981.0, 3972.0], [912.0, 6362.0, 46799.0]];

/// The matrices from linear sRGB to linear Generic RGB and back, each
/// profile's rows scaled to one white first.
fn matrices() -> &'static [[[f64; 3]; 3]; 2] {
    static M: OnceLock<[[[f64; 3]; 3]; 2]> = OnceLock::new();
    M.get_or_init(|| {
        let white = |m: [[f64; 3]; 3]| m.map(|r| r.map(|v| v / (r[0] + r[1] + r[2])));
        let (g, s) = (white(GENERIC), white(SRGB));
        let product = |a: [[f64; 3]; 3], b: [[f64; 3]; 3]| -> [[f64; 3]; 3] { std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum())) };
        [product(crate::colour::invert(&g), s), product(crate::colour::invert(&s), g)]
    })
}

fn apply(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
}

/// An sRGB colour in Generic RGB: gamma 1.8, with a line of slope 16 at its
/// foot.
fn to_generic(c: [f64; 3]) -> [f64; 3] {
    let linear = c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
    apply(&matrices()[0], linear).map(|v| v.clamp(0.0, 1.0)).map(|v| v.powf(1.0 / 1.8).min(16.0 * v))
}

fn to_srgb(c: [f64; 3]) -> [f64; 3] {
    let linear = c.map(|v| v.powf(1.8).max(v / 16.0));
    apply(&matrices()[1], linear).map(|v| if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }).map(|v| v.clamp(0.0, 1.0))
}

/// A colour of a gradient, sRGB unmultiplied and its opacity, 0 to 1, at
/// its place on the axis.
#[derive(Clone, Copy)]
pub struct Stop {
    pub colour: [f64; 4],
    pub at: f64,
}

/// A gradient drawn into pixels.
#[derive(Clone)]
pub struct Gradient {
    /// The entries' premultiplied channels, 0 to 255; before the axis'
    /// start; from its end on.
    entries: Vec<[f64; 4]>,
    before: [f64; 4],
    after: [f64; 4],
    /// The place on the axis (0 to 1) of a point in pixels, y up:
    /// `t[0] x + t[1] y + t[2]`.
    t: [f64; 3],
    /// Scales its dithered pixels.
    pub opacity: u8,
    circle: Option<Circle>,
    /// How far from a threshold a value has to be to be sure, in levels.
    margin: f64,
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

/// How far off a place along the axis may be: three times single precision's
/// last bit under 1 (no pixel of 1.7 million was further off).
const PLACE_MARGIN: f32 = 1.8e-7;
const RADIUS_MARGIN: f32 = 1e-6;

impl Gradient {
    /// `stops` along an axis `length` pixels long, with `t` the place on it.
    pub fn new(stops: &[Stop], length: f64, t: [f64; 3]) -> Gradient {
        // Black and white convert exactly. Other colours are off by up to
        // 0.00024 of a level (3,534 values), as ColorSync's powers are
        // approximate.
        let pure = stops.iter().all(|s| s.colour[..3] == [0.0; 3]) || stops.iter().all(|s| s.colour[..3] == [1.0; 3]);
        let margin = if pure { 0.00004 } else { 0.0003 };
        let mut stops: Vec<Stop> = stops.iter().map(|s| Stop { colour: generic(s.colour), at: s.at }).collect();
        // By place, whatever their order (SVG would clamp them).
        stops.sort_by(|a, b| a.at.total_cmp(&b.at));
        let count = (((length + 2.0) / 16.0).ceil() * 16.0).min(4096.0) as usize - 2;
        let entries = (0..count).map(|i| out(between(&stops, (i as f64 + 0.5) / count as f64))).collect();
        Gradient { entries, before: out(stops[0].colour), after: out(stops[stops.len() - 1].colour), t, opacity: 255, circle: None, margin }
    }

    pub fn radial(stops: &[Stop], length: f64, back: [f64; 6], focus: (f64, f64), centre: (f64, f64), r: f64) -> Gradient {
        Gradient { circle: Some(Circle { back, focus, centre, r }), ..Gradient::new(stops, length, [0.0; 3]) }
    }

    /// The premultiplied bytes of `width` pixels of the row `y` from the top
    /// of a bitmap `height` pixels high, from the pixel `corner`, at the top
    /// left of the shape's box, on; and whether each is sure, not decided by
    /// the last bits of CoreGraphics' arithmetic.
    pub fn row(&self, y: usize, height: usize, corner: (usize, usize), width: usize) -> Vec<([u8; 4], bool)> {
        // The place is stepped from pixel to pixel in single precision (1.7
        // million pixels: 8 take the wrong one of two entries, for 102 in
        // exact arithmetic).
        let [step, down, from] = self.t.map(|v| v as f32);
        let mut t = down.mul_add((height - 1 - y) as f32 + 0.5, step.mul_add(corner.0 as f32 + 0.5, from));
        // The table's size with an entry more at each end.
        let size = self.entries.len() as f32 + 2.0;
        let (scale, first) = ((size - 2.0) / size, 1.0 / size);
        let thresholds = &DITHER[y.saturating_sub(corner.1) % 16];
        let margin = if self.circle.is_some() { RADIUS_MARGIN } else { PLACE_MARGIN };
        // How the pattern's columns go along the row: by one; around one
        // centre, unrotated, 0, 1, 1, 2, 2 and so on; and in a row of one
        // colour 0, 1, 1, 2, then 1, 2, 2, 3 and so on by fours.
        let pattern = match &self.circle {
            None if step == 0.0 => Pattern::Fours,
            Some(c) if c.focus == c.centre && c.back[1] == 0.0 && c.back[3] == 0.0 => {
                if (0..width).all(|x| c.place(corner.0 + x, height - 1 - y) > 1.0) {
                    Pattern::Fours
                } else {
                    Pattern::Pairs
                }
            }
            _ => Pattern::Every,
        };
        (0..width)
            .map(|x| {
                let mut place = t;
                t += step;
                if let Some(c) = &self.circle {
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
                    match (t.mul_add(scale, first) * (size - 1.0 / 256.0)) as usize {
                        0 => &self.before,
                        i => &self.entries[i - 1],
                    }
                };
                let colour = at(place);
                let pixel = bytes(colour);
                let near = colour.iter().any(|v| *v != 0.0 && *v != 255.0 && ((v + up) - (v + up).round()).abs() < self.margin);
                let sure = !near && bytes(at(place - margin)) == pixel && bytes(at(place + margin)) == pixel;
                (pixel, sure)
            })
            .collect()
    }
}

fn generic(c: [f64; 4]) -> [f64; 4] {
    let [r, g, b] = to_generic([c[0], c[1], c[2]]);
    [r, g, b, c[3]]
}

fn out(c: [f64; 4]) -> [f64; 4] {
    let [r, g, b] = to_srgb([c[0], c[1], c[2]]);
    [r * c[3] * 255.0, g * c[3] * 255.0, b * c[3] * 255.0, c[3] * 255.0]
}

fn between(stops: &[Stop], t: f64) -> [f64; 4] {
    if t <= stops[0].at {
        return stops[0].colour;
    }
    for s in stops.windows(2) {
        if t <= s[1].at {
            let u = (t - s[0].at) / (s[1].at - s[0].at);
            return std::array::from_fn(|i| s[0].colour[i] + (s[1].colour[i] - s[0].colour[i]) * u);
        }
    }
    stops[stops.len() - 1].colour
}
