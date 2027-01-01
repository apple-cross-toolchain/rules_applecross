//! Icon Composer's raster of a layer's SVG paths, its first Metal pass
//! (`pass001` of the captures, the input of the glass passes), modelled
//! black-box from Visor's own document and the triangle probe
//! (docs/clean-room/icon-renderer.md), in half precision:
//!
//! - The texture spans the layers' bounds rounded out to whole pixels:
//!   origin floor(min), size ceil(max) - floor(min).
//! - Every polygon edge selects one pixel per row (steep edges, |dy| >= |dx|):
//!   the one whose centre x lies in [xe - 0.5, xe + 0.5), xe the edge's x at
//!   the row's centre; or one pixel per column (shallow edges): the one whose
//!   centre y lies in (ye - 0.5, ye + 0.5] when dy/dx > 0 and in
//!   [ye - 0.5, ye + 0.5) when dy/dx < 0 (a GPU's top-left rule on a
//!   one-pixel strip along the edge, NDC y up). So does the pixel an edge
//!   starts in, within the diamond |dx| + |dy| < 0.5 about its centre or on
//!   the diamond's two lower sides: these
//!   are a GPU's lines, by the diamond-exit rule.
//! - A selected pixel takes the exact area of polygon ∩ pixel; every other
//!   pixel is 1 where its centre is inside the polygon and 0 elsewhere. So
//!   the sliver an edge leaves in the neighbouring pixel vanishes and a row's
//!   coverage is not conserved (which is where exact area coverage missed
//!   518 of Visor's 2059 edge pixels).
//! - A curve is flattened into n segments of equal parameter, n = ceil(sqrt(3 m)) for a cubic and ceil(sqrt(2 m)) for a
//!   quadratic, m the length of the largest second difference of its control points on each axis (Wang's bound for a quarter
//!   of a pixel). Read off the curves of two flat documents, each of which one n fits: 7 and 8 (a 60 degree arc in two
//!   directions), 14, 20 and 21; the quadratic's 2 is read off two corners alone.
//! - `<circle>`, `<ellipse>` and a rectangle at least 2.5 pixels thick, a `<rect>` or a plain path, are not paths: coverage is smoothstep(d / fwidth(d) + 0.5), d the signed distance
//!   inside the outline, its derivatives taken over the 2x2 texels of a GPU quad (`Primitive`).
//! - Premultiplied colour rgb = H(H(c) · H(a)), alpha H(a), c the fill's
//!   components k/255.
//!
//! Visor's 616x624 union raster: 226224 of its 226286 non-zero pixels exact
//! in alpha, the other 62 one half ulp off (before `Edges`, which has the
//! order in single precision); the triangle probe 180600 of 180600. Not
//! modelled: the fractional rectangle probes show a sub-1/500 px placement
//! shift of a GPU's vertex snapping.
//! - Strokes are distances to their centre line; dashed ones are filled
//!   outlines (tiny-skia's stroker). A fill's or stroke's opacity scales
//!   coverage. Layers draw the last listed first, source-over
//!   in half. Storybook's four overlapping glass-off layers (strokes, rects,
//!   circles, an opacity-0.9 fill, linear gradients): alpha exact on 99.6% of
//!   its 387972 non-zero pixels, every channel within 1/512 on 98.7%.
//! - Linear gradients interpolate the stops' encoded sRGB components and
//!   dither with the fill's 32x32 noise at the texel. The pre-dither values
//!   are not exact: Storybook's cover rows fit a line best with t = 0 about a
//!   third of a pixel above the SVG's start, and no one line, ramp texture
//!   or half-precision order fits all three channels (8-11% of rows).
#![allow(dead_code)]

use crate::colour::to_half;
use crate::glass::{h, Ramp};
use std::collections::{HashMap, HashSet};

/// A filled path: its rings in canvas coordinates (pixels of the 1024 canvas), colour components in 0..1.
#[derive(Clone)]
pub struct Polygon {
    pub colour: [f64; 3],
    pub rings: Vec<Vec<(f64, f64)>>,
    pub even_odd: bool,
    /// A linear gradient's paint instead of `colour`.
    pub gradient: Option<Linear>,
    /// The fill's or stroke's opacity, applied to coverage.
    pub opacity: f64,
    /// The clip paths it is drawn through: the rings of each and whether its rule is even-odd.
    pub clips: Vec<(Vec<Vec<(f64, f64)>>, bool)>,
    /// The bounds of its curves, which its rings' chords fall short of.
    pub reach: Option<(f64, f64, f64, f64)>,
    /// Whether it is drawn a pixel further than its bounds: a stroked line's or rectangle's corner then shows in the pixel diagonally
    /// outside it.
    pub past: bool,
    /// Whether its edge's ramp is a pixel wide, whatever its 2x2 block of texels: a stroked `<rect>`'s, but a square's, and a line's
    /// whose sides all lie on pixels' edges.
    pub even: bool,
    /// What its coverage is multiplied by: a stroke of less than a pixel is one of a whole pixel that much fainter.
    pub faint: f64,
    /// A stroke's bounds as those of its layer's image are taken from: its path's points and half the pen, not the curve through them nor
    /// where flat ends stop, and a pixel more about a circle or a `Edge::Thin` line.
    pub about: Option<Box4>,
    /// The bounds of its path's points, those off its curves among them.
    pub points: Option<(f64, f64, f64, f64)>,
    /// The shape its coverage is computed from instead of its rings.
    pub primitive: Option<Primitive>,
    /// The rectangle a layer's own fill is drawn as, the polygon masking it: where one of its sides lies on the rectangle's, its
    /// coverage is taken twice. A solid fill is drawn so in a shadow's tile.
    pub within: Option<Primitive>,
    /// The rectangle its layer's canvas cuts it at: its coverage is multiplied by the rectangle's.
    pub cut: Option<(f64, f64, f64, f64)>,
    /// The corner its image's 2x2 blocks of texels are counted from, where that isn't the image's own; nothing is painted before it.
    pub from: Option<(i32, i32)>,
    /// A stroke's bounds as its place on its layer's shared sheet is taken from them (`outline_box`).
    pub outline: Option<Box4>,
    /// How far a path of one line goes across and down in the SVG's units, from its coordinates in double precision (`thinner`).
    pub way: Option<(f64, f64)>,
    /// Where its layer's image lies on the sheet it shares with others (`sheet::places`): the sheet, and its corner there less that on the canvas.
    pub place: Option<(usize, i32, i32)>,
    /// The layer it is in and that layer's opacity, where that isn't 1 or the layer has a blend mode: the layer's shapes are drawn over one another first, in an image
    /// of its own, which is then laid over the others at that opacity.
    pub veil: Option<(usize, f64)>,
    /// Which of the layers drawn together it is in, `APART` for an image of its own (`corner_of`).
    pub layer: usize,
    /// Its layer's blend mode (`glass::blended`), 0 for none: how it, or the image `veil` says, is laid over the layers below in its group.
    pub blend: u32,
    /// The pieces of a filled path on the canvas, its points as written, where its coverage is worked out from its edges in single precision (`Edges`).
    pub path: Option<std::sync::Arc<Vec<Piece>>>,
    /// The picture it is, a PNG layer's, and whether it is drawn in its own colours: its coverage is the picture's alpha.
    pub picture: Option<(std::sync::Arc<Picture>, Ink)>,
    /// Its plain colour in Display P3, where the SVG gives it so and it isn't replaced by its layer's fill.
    pub wide: Option<[f64; 3]>,
}

/// A PNG layer's image where it lies on the canvas.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// RGBA, premultiplied, of 255.
    pub texels: Vec<[f32; 4]>,
    /// Its corner on the canvas (or a shadow's tile), and how many pixels one of its texels is.
    pub corner: (f64, f64),
    pub by: f64,
    /// Whether it is read by a cubic through its texels (Catmull and Rom's), as a scaled one is and all of a smaller canvas are, not between two of them.
    pub cubic: bool,
}

impl Picture {
    /// Whether it reaches past a canvas of this size, as drawn from its corner on a whole pixel.
    pub fn reaches_past(&self, canvas: f64) -> bool {
        let (x, y) = self.corner;
        x < 0.0 || y < 0.0 || x + self.width as f64 * self.by > canvas || y + self.height as f64 * self.by > canvas
    }
}

/// What a picture's colours are drawn as.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ink {
    /// Its own.
    Own,
    /// Its own in Display P3.
    P3,
    /// The greys of its own (`glass::picture_grey`).
    Grey,
    /// Its layer's fill.
    Fill,
}

impl Picture {
    /// The image as a shadow's tile takes it: halved, each texel the mean of four, as often as is nearest to its scale there.
    pub fn halved(mut self) -> Picture {
        while self.by < std::f64::consts::FRAC_1_SQRT_2 && self.width > 1 && self.height > 1 {
            let (w, h) = (self.width / 2, self.height / 2);
            let t = |x: usize, y: usize, c: usize| self.texels[y * self.width + x][c];
            let texels = (0..w * h).map(|i| (2 * (i % w), 2 * (i / w))).map(|(x, y)| std::array::from_fn(|c| (t(x, y, c) + t(x + 1, y, c) + t(x, y + 1, c) + t(x + 1, y + 1, c)) / 4.0)).collect();
            self = Picture { width: w, height: h, texels, by: self.by * self.width as f64 / w as f64, ..self };
        }
        Picture { cubic: false, ..self }
    }

    /// The image at the middle of a pixel, read between its texels.
    fn at(&self, x: f64, y: f64) -> [f64; 4] {
        // the texel before the point and how far on it lies
        let place = |v: f64, from: f64| {
            let t = (v - from) / self.by - 0.5;
            (t.floor(), t - t.floor())
        };
        let ((i, u), (j, v)) = (place(x, self.corner.0), place(y, self.corner.1));
        let t = |x: f64, y: f64, c: usize| {
            let on = |v: f64, n: usize| (v.max(0.0) as usize).min(n - 1);
            self.texels[on(y, self.height) * self.width + on(x, self.width)][c] as f64 / 255.0
        };
        let weights = |f: f64| {
            if self.cubic {
                vec![(-1.0, f * (-0.5 + f * (1.0 - 0.5 * f))), (0.0, 1.0 + f * f * (1.5 * f - 2.5)), (1.0, f * (0.5 + f * (2.0 - 1.5 * f))), (2.0, f * f * (0.5 * f - 0.5))]
            } else {
                let f = (f * 256.0).round() / 256.0;
                vec![(0.0, 1.0 - f), (1.0, f)]
            }
        };
        let (across, down) = (weights(u), weights(v));
        let sum = |c: usize| down.iter().map(|(b, q)| q * across.iter().map(|(a, p)| p * t(i + a, j + b, c)).sum::<f64>()).sum::<f64>();
        let alpha = h(sum(3).clamp(0.0, 1.0));
        std::array::from_fn(|c| if c == 3 { alpha } else { h(sum(c).max(0.0)) })
    }
}

/// How far past a whole pixel a filled rectangle's side still counts as on it: 0.004 does and 0.005 doesn't, and one the least short of a whole
/// pixel doesn't either (201 rectangles of our own).
const PAST: f64 = 0.0045;

/// The canvas to its own space, where they are the same (`Primitive::inverse`).
const AS_IT_IS: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// Where a stroke or a filled rectangle may differ from Xcode's (`Polygon::edge_doubts`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EdgeDoubt {
    Whole,
    Soft,
    Near,
    Middle,
    Edge,
    Cut,
    /// One of several segments, or curved or dashed.
    Joined,
    /// A line of just `THIN` pixels that isn't a path of its own, whose coordinates as written aren't known here (`thinner`).
    Just,
    /// A filled shape no wider than that, which is drawn by its area.
    Thin,
    /// A filled shape other than an upright rectangle.
    Round,
    /// A line on whole pixels whose soft or crisp ends `falls_short` tells, 412 of 414 of them right.
    Told,
    /// One that a clip path cuts, in a layer with a fill of its own: Xcode's edges are others there (docs/clean-room/icon-renderer.md).
    Shared,
    /// A rounded rectangle alone in such a layer: whether it covers its edge once or twice isn't always as `is_single` says.
    Alone,
}

/// An SVG circle, ellipse or rectangle, or the stroke of a line, drawn analytically.
#[derive(Clone, Debug, PartialEq)]
pub struct Primitive {
    /// The canvas to its own space, as (a, b, c, d, e, f): u = a x + c y + e, v = b x + d y + f.
    pub inverse: [f64; 6],
    pub shape: Shape,
    /// The width of the pen where it is a stroke.
    pub pen: Option<f64>,
}

/// A line through points, its bounds (x0, y0, x1, y1), and the directions its ends are cut square to where they aren't its first and
/// last segments'. Then which of the points are the path's own corners: the chords of a curve join round whatever they turn.
type Line = (Vec<(f64, f64)>, (f64, f64, f64, f64), Option<[(f64, f64); 2]>, Vec<bool>);

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// An ellipse, or with corner radii a rectangle, by its centre and half its width and height.
    Box { centre: (f64, f64), half: (f64, f64), corner: Option<(f64, f64)> },
    /// Lines through points, each with its bounds.
    /// They are drawn `wider` than their pen by so many pixels where that is less than one (`thin_strokes`).
    Lines { lines: Vec<Line>, end: End, joint: Joint, ramp: Edge, wider: f64 },
}

/// How wide the ramp along a line's edge is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edge {
    /// As wide as the distance changes over its 2x2 block: one segment's.
    Block,
    /// A pixel, whatever its direction: that of several segments, curves or dashes.
    Pixel,
    /// A straight one of `Primitive::thin`.
    Thin,
}

/// How a stroke's lines end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Round,
    /// Cut square to the line, this many pens past its end.
    Flat(f64),
}

/// How a stroke's segments join, but where they turn too little to tell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Joint {
    Round,
    /// Pointed, unless the point is longer than this many pens: then as `Bevel`.
    Miter(f64),
    Bevel,
}

impl Primitive {
    /// A rectangle of the canvas by its bounds.
    pub fn upright((x0, y0, x1, y1): (f64, f64, f64, f64)) -> Primitive {
        let shape = Shape::Box { centre: ((x0 + x1) / 2.0, (y0 + y1) / 2.0), half: ((x1 - x0) / 2.0, (y1 - y0) / 2.0), corner: Some((0.0, 0.0)) };
        Primitive { inverse: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], shape, pen: None }
    }

    /// How much further than its bounds the quad it is drawn through goes on each axis: a pixel, but an ellipse's only as much of one across
    /// its narrow side as that is of its long one, as if the whole grew by a pixel of that (of 267 rows and columns whose centre lies less than
    /// half a pixel past an ellipse, the seven that are empty lie past this; at (17, 4.25) the one above, on its side to the last place, is
    /// painted and the one below isn't).
    fn further(&self, b: Box4) -> (f64, f64) {
        match self.shape {
            Shape::Box { corner: None, .. } => {
                let (w, h) = (b.2 - b.0, b.3 - b.1);
                (w / w.max(h), h / w.max(h))
            }
            _ => (1.0, 1.0),
        }
    }

    /// The pixels its quad paints, by their centres: from the first corner, itself included, to the last.
    fn painted(&self, b: Box4) -> Box4 {
        let (ex, ey) = self.further(b);
        (on_256th(b.0 - ex), on_256th(b.1 - ey), on_256th(b.2 + ex), on_256th(b.3 + ey))
    }

    /// It drawn through a quad about its bounds, `further` on each side, whose corners go to the nearest 256th of a pixel: what lies between
    /// them moves with them (763 sides of filled rectangles, 692 of which come out without it, 760 with). A turned one is as it was.
    fn snapped(&self, b: Box4) -> Primitive {
        let m = self.inverse;
        if m[1] != 0.0 || m[2] != 0.0 {
            return self.clone();
        }
        let (ex, ey) = self.further(b);
        let ((x, sx), (y, sy)) = (on_256ths(b.0, b.2, ex), on_256ths(b.1, b.3, ey));
        Primitive { inverse: [m[0] * sx, 0.0, 0.0, m[3] * sy, m[4] + m[0] * x, m[5] + m[3] * y], ..self.clone() }
    }

    /// A point of the canvas in the shape's space, as the quad of a line's segment from `a` to `b` has it: each segment has one of its own, half the
    /// pen and a pixel further than the segment on every side. That of a slanted line with flat ends reaches a pixel past them.
    /// That of a slanted segment of several is but half a pixel wider than the pen, and `past` says how far it goes past its ends; without that it is
    /// drawn as if its quad weren't moved.
    fn on_quad(&self, at: (f64, f64), a: (f64, f64), b: (f64, f64), past: Option<[[f64; 2]; 2]>) -> (f64, f64) {
        let m = self.inverse;
        let upright = m[1] == 0.0 && m[2] == 0.0;
        if let (true, Some(past), true) = (upright, past, matches!(self.shape, Shape::Lines { ramp: Edge::Pixel, .. })) {
            return self.on_slanted_quad(at, a, b, past, 0.5 - self.wider() / 2.0);
        }
        if upright && a.0 != b.0 && a.1 != b.1 {
            if self.is_one_flat_line() || matches!(self.shape, Shape::Lines { ramp: Edge::Thin, .. }) {
                let half = self.pen.unwrap_or(0.0) / 2.0 / m[0].abs();
                let past = if let Shape::Lines { end: End::Flat(p), .. } = &self.shape { p * 2.0 * half } else { half } + 1.0;
                return self.on_slanted_quad(at, a, b, [[past; 2]; 2], 1.0);
            }
            if let Some(past) = past {
                return self.on_slanted_quad(at, a, b, past, 0.5);
            }
        }
        if !upright || a.0 != b.0 && a.1 != b.1 {
            return (m[0] * at.0 + m[2] * at.1 + m[4], m[1] * at.0 + m[3] * at.1 + m[5]);
        }
        let pen = self.pen.unwrap_or(0.0) / 2.0;
        let on = |v: f64, a: f64, b: f64, m: f64, o: f64| {
            let (p, q) = ((a.min(b) - pen - o) / m, (a.max(b) + pen - o) / m);
            let (from, by) = on_256ths(p.min(q), p.max(q), 1.0);
            m * (from + v * by) + o
        };
        (on(at.0, a.0, b.0, m[0], m[4]), on(at.1, a.1, b.1, m[3], m[5]))
    }

    /// How far past its two ends the quad of a slanted segment of several goes, in pixels, on the left and on the right of its way: `joined` tells of each end how
    /// far the line turns there to the next segment, in radians to the right, and whether it is a joint with a shape of its own. At a flat end it is half the pen less
    /// half a pixel, at a square one half the pen and half a pixel, and none at a pointed or bevelled joint. At a round one or on a curve the quad is cut half a pixel past
    /// the line halving the angle or, where that is less than a right one, goes half the pen and half a pixel on. (Of 57,000 pixels along 390 strokes of straight
    /// segments and 128 curves of our own.)
    fn past_ends(&self, joined: [Option<(f64, bool)>; 2]) -> Option<[[f64; 2]; 2]> {
        let Shape::Lines { end, wider, .. } = &self.shape else { return None };
        // the pen's own half, not the wider line's
        let half = (self.pen? / self.inverse[0].abs() - wider) / 2.0;
        let past = |j: Option<(f64, bool)>| match (j, end) {
            (Some((_, true)), _) => [0.0; 2],
            (Some((turn, _)), _) if turn.abs() < std::f64::consts::FRAC_PI_2 => {
                let cut = (half + 0.5) * (turn / 2.0).tan();
                [0.5 + cut, 0.5 - cut]
            }
            (None, End::Flat(p)) if *p == 0.0 => [half - 0.5; 2],
            _ => [half + 0.5; 2],
        };
        Some(joined.map(past))
    }

    /// How many pixels wider than its pen it is drawn.
    fn wider(&self) -> f64 {
        if let Shape::Lines { wider, .. } = &self.shape { *wider } else { 0.0 }
    }

    /// Whether it is lines of one segment each, with flat ends.
    fn is_one_flat_line(&self) -> bool {
        matches!(&self.shape, Shape::Lines { lines, end: End::Flat(_), .. } if lines.iter().all(|l| l.0.len() == 2))
    }

    /// `on_quad` for a slanted segment, its quad `back` and `fore` past its ends and `over` wider than the pen on each side
    /// (`moved`).
    fn on_slanted_quad(&self, at: (f64, f64), a: (f64, f64), b: (f64, f64), [back, fore]: [[f64; 2]; 2], over: f64) -> (f64, f64) {
        let m = self.inverse;
        let canvas = |p: (f64, f64)| ((p.0 - m[4]) / m[0], (p.1 - m[5]) / m[3]);
        let (p, q, half) = (canvas(a), canvas(b), self.pen.unwrap_or(0.0) / 2.0 / m[0].abs());
        let l = (q.0 - p.0).hypot(q.1 - p.1);
        let u = ((q.0 - p.0) / l, (q.1 - p.1) / l);
        let to = |along: f64, across: f64| (p.0 + u.0 * along - u.1 * across, p.1 + u.1 * along + u.0 * across);
        let own = [to(-back[0], -half - over), to(l + fore[0], -half - over), to(l + fore[1], half + over), to(-back[1], half + over)];
        let (x, y) = moved(at, own);
        (m[0] * x + m[4], m[3] * y + m[5])
    }

    /// The corners of a stroke's square ends, in its own space: on a curve they lie along its last chord, off its outline's.
    fn square_corners(&self) -> Vec<(f64, f64)> {
        let (Shape::Lines { lines, end: End::Flat(past), .. }, Some(pen)) = (&self.shape, self.pen) else { return Vec::new() };
        let open = lines.iter().map(|l| &l.0).filter(|l| *past > 0.0 && l.len() > 1 && l.first() != l.last());
        let ends = open.flat_map(|l| [(l[1], l[0]), (l[l.len() - 2], l[l.len() - 1])]);
        ends.filter_map(|(a, b)| {
            let (u, r) = (unit(a, b)?, pen / 2.0);
            let (x, y) = (b.0 + u.0 * past * pen, b.1 + u.1 * past * pen);
            Some([(x - u.1 * r, y + u.0 * r), (x + u.1 * r, y - u.0 * r)])
        }).flatten().collect()
    }

    /// The signed distance inside the outline of a point of the canvas, in the shape's own units.
    fn distance(&self, x: f64, y: f64) -> f64 {
        let m = &self.inverse;
        let at = (x, y);
        let (x, y) = (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        let (centre, half, corner) = match &self.shape {
            Shape::Box { centre, half, corner } => (centre, half, corner),
            Shape::Lines { lines, end, joint, ramp, wider } => {
                let pen = self.pen.unwrap_or(0.0) / 2.0;
                // a line whose bounds are further than its edge's ramp reaches covers nothing here
                let pixel = m[0].hypot(m[1]);
                let tip = pen * if let Joint::Miter(limit) = joint { limit.max(std::f64::consts::SQRT_2) } else { std::f64::consts::SQRT_2 };
                let reach = tip + if *ramp == Edge::Pixel { 2.0 * pixel } else { f64::INFINITY };
                let (flat, past) = match end {
                    End::Round => (false, 0.0),
                    End::Flat(p) => (true, p * 2.0 * pen),
                };
                let near = |(_, b, ..): &&Line| x > b.0 - reach && y > b.1 - reach && x < b.2 + reach && y < b.3 + reach;
                // the joints of a pen of half a pixel or less are round ones
                let joined = *joint != Joint::Round && (pen * 2.0 / pixel - wider) as f32 > 0.5;
                // the distance to one segment, and the room to a flat end: a line's end segments go on past it, so that the nearest
                // segment tells which
                let to = |a: (f64, f64), b: (f64, f64), first: bool, last: bool, cut: &Option<[(f64, f64); 2]>, quad: Option<[[f64; 2]; 2]>| {
                    let (x, y) = self.on_quad(at, a, b, quad);
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    // a line of no length is a dot
                    let l = dx.hypot(dy);
                    let (ux, uy) = if l > 0.0 { (dx / l, dy / l) } else { (0.0, 0.0) };
                    let along = (x - a.0) * ux + (y - a.1) * uy;
                    // an end piece of no more than a pixel is cut a pixel further out, and a dash of no more than two is at its far end (2 is, 2.0005 isn't)
                    let short = |than: f64| if (l / pixel) as f32 <= than as f32 { pixel } else { 0.0 };
                    let dash = first && last && *ramp == Edge::Pixel;
                    // how far a curve's own end, square to the way it goes and not to its last chord, narrows the pen, unless that is hardly any
                    let bend = |i: usize| cut.map_or(0.0, |c| pen * (c[i].0 * uy - c[i].1 * ux).abs());
                    let more = |i: usize| Some(bend(i)).filter(|b| *b > BENT * pixel).map_or(0.0, |b| b + 0.5 * pixel);
                    let square = |i: usize| dash || bend(i) <= BENT * pixel;
                    let (before, after) = (if square(0) { short(1.0) } else { 0.0 }, if square(1) { short(if dash { 2.0 } else { 1.0 }) } else { 0.0 });
                    // its quad's ends cut it, by the pixels' centres
                    if let (Some([back, fore]), Edge::Pixel, true) = (quad, ramp, l > 0.0) {
                        let side = 0.5 + ((y - a.1) * ux - (x - a.0) * uy) * (m[0] * m[3]).signum() / (2.0 * pen + (1.0 - wider) * pixel);
                        let of = |ends: [f64; 2]| (ends[0] + (ends[1] - ends[0]) * side) * pixel;
                        if !(0.0..=1.0).contains(&side) || along < -of(back) - before - if first { more(0) } else { 0.0 } || along > l + of(fore) + after + if last { more(1) } else { 0.0 } {
                            return (f64::INFINITY, 0.0);
                        }
                    }
                    // as far as the pen reaches about the end, not into the rest of a line that comes back there
                    let on = pen + past + 3.0 * pixel;
                    let t = along.clamp(if first { -on } else { 0.0 }, if last { l + on } else { l });
                    let [s, e] = cut.unwrap_or([(ux, uy); 2]);
                    let (from, left) = ((x - a.0) * s.0 + (y - a.1) * s.1, (b.0 - x) * e.0 + (b.1 - y) * e.1);
                    // such an end cuts only the piece past where it starts to narrow the pen (84 of 193 ends of our own have full pixels up to there,
                    // 110 of 113 of the pixels at them)
                    let up_to = |i: usize, far: f64| bend(i) > BENT * pixel && far >= bend(i);
                    let whole = cut.is_some() && !dash && *ramp == Edge::Pixel && (!first || up_to(0, along)) && (!last || up_to(1, l - along));
                    let room = if whole {
                        f64::INFINITY
                    } else {
                        (if first { from + before } else { f64::INFINITY }).min(if last { left + after } else { f64::INFINITY }) + past
                    };
                    ((x - a.0 - t * ux).hypot(y - a.1 - t * uy), room)
                };
                // the room to the edge about a joint past both of its segments' ends
                let corner = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| {
                    let (u, v) = (unit(a, b)?, unit(b, c)?);
                    let dot = u.0 * v.0 + u.1 * v.1;
                    let here = (x - b.0, y - b.1);
                    // the joint's own edges are the pen's, not the wider line's
                    let pen = pen - wider / 2.0 * pixel;
                    if !joined || turn(a, b, c)? < TURN {
                        return None;
                    }
                    // half the angle turned by: the point is 1 / cos of it pens long, the bevel's middle cos of it out
                    let half = ((1.0 + dot) / 2.0).sqrt();
                    let pointed = matches!(joint, Joint::Miter(limit) if half * limit >= 1.0);
                    // it is painted through a quad of its own, half a pixel wider than the pen, which a turn near all the way round makes
                    // narrow: from the joint to both sides and to a pixel past a point, or as far as the two sides' normals go together for a bevel's
                    // (none of 2,145 pixels at the edges of 340 joints otherwise, but one)
                    let wide = pen + 0.5 * pixel;
                    let (side, up) = (wide * (1.0 - half * half).max(0.0).sqrt(), wide * half);
                    let tip = if pointed { pen / half + pixel } else { 2.0 * up };
                    let (out, l) = ((u.0 - v.0, u.1 - v.1), (u.0 - v.0).hypot(u.1 - v.1));
                    let normal = |u: (f64, f64)| if u.0 * out.1 > u.1 * out.0 { (-u.1, u.0) } else { (u.1, -u.0) };
                    let (px, py) = if m[1] == 0.0 && m[2] == 0.0 {
                        let to = |(x, y): (f64, f64), far: f64| ((b.0 + x * far - m[4]) / m[0], (b.1 + y * far - m[5]) / m[3]);
                        let (x, y) = moved(at, [to(out, -pixel / l), to(normal(u), wide), to(out, tip / l), to(normal(v), wide)]);
                        (m[0] * x + m[4] - b.0, m[3] * y + m[5] - b.1)
                    } else {
                        here
                    };
                    let ((nx, ny), (ox, oy)) = (normal(u), normal(v));
                    let miter = pen - (px * nx + py * ny).max(px * ox + py * oy);
                    let (away, across) = ((out.0 * px + out.1 * py) / l, ((u.0 + v.0) * px + (u.1 + v.1) * py).abs() / (u.0 + v.0).hypot(u.1 + v.1));
                    // on the inside it goes on to a pixel from a point's joint, narrowing, and to one back along both segments from a bevel's, but where that turns by less
                    // than 50 degrees (0.986 of one is painted there and 0.992 isn't)
                    let inner = if pointed || half > 0.906 { across * (up + pixel) <= side * (away + pixel) + 1e-9 } else { across * half - away * (1.0 - half * half).sqrt() <= 0.99 * pixel && (away > 0.0 || away.hypot(across) < 1.42 * pixel) };
                    if side * (away - up) + (tip - up) * (across - side) > 1e-9 || !inner {
                        return None;
                    }
                    Some(if pointed { miter } else { miter.min(pen * half - away) })
                };
                let depth = |(l, _, cut, own): &Line| {
                    let closed = l.len() > 2 && l.first() == l.last();
                    let flat = flat && !closed;
                    let n = l.len() - 1;
                    // the quad of the segment before point i
                    let quad = |i: usize| {
                        let u = unit(l[i - 1], l[i])?;
                        // the next segment that way with a length, and how far the line turns to it
                        let other = |back: bool| {
                            let ways = (1..n).map(|k| if back { i as isize - k as isize } else { (i + k) as isize });
                            let on = |k: isize| if closed { Some((k - 1).rem_euclid(n as isize) as usize + 1) } else { (1..=n as isize).contains(&k).then_some(k as usize) };
                            ways.map_while(on).find_map(|k| unit(l[k - 1], l[k]))
                        };
                        let joint = |back: bool, k: usize| {
                            let v = other(back)?;
                            let way = if back { -1.0 } else { 1.0 } * (m[0] * m[3]).signum();
                            let turn = way * (u.0 * v.1 - u.1 * v.0).atan2(u.0 * v.0 + u.1 * v.1);
                            Some((turn, joined && own[k] && turn.abs() >= TURN))
                        };
                        self.past_ends([joint(true, i - 1), joint(false, i)])
                    };
                    // past a segment's end at a joint is the next segment's part, or the joint's own: a sharp one's corner, else round about it,
                    // where neither segment reaches. So a flat end cuts its own segment only, not another it lies on
                    let past = |i: usize| {
                        let at = |k: usize, u: (f64, f64), next: usize| {
                            if !(closed || (k > 0 && k < n)) || !beyond((x - l[k].0, y - l[k].1), u) {
                                return false;
                            }
                            let (a, c) = if k == 0 || k == n { (l[n - 1], l[1]) } else { (l[k - 1], l[k + 1]) };
                            let sharp = joined && own[k] && turn(a, l[k], c).is_some_and(|t| t >= TURN);
                            sharp || unit(l[k], l[next]).is_some_and(|v| (x - l[k].0) * v.0 + (y - l[k].1) * v.1 > 0.0)
                        };
                        let before = if i > 1 { i - 2 } else { n - 1 };
                        let after = if i < n { i + 1 } else { 1 };
                        unit(l[i - 1], l[i]).is_some_and(|u| at(i - 1, (-u.0, -u.1), before) || at(i, u, after))
                    };
                    // a segment further off than its pen and ramp reach covers nothing here
                    let far = if *ramp == Edge::Pixel { 2.0 * pen + 3.0 * pixel } else { f64::INFINITY };
                    let close = |i: usize| {
                        let (a, b) = (l[i - 1], l[i]);
                        x > a.0.min(b.0) - far && x < a.0.max(b.0) + far && y > a.1.min(b.1) - far && y < a.1.max(b.1) + far
                    };
                    let d = (1..=n).filter(|i| close(*i) && !past(*i)).map(|i| to(l[i - 1], l[i], flat && i == 1, flat && i == n, cut, quad(i))).map(|(d, room)| (pen - d).min(room)).fold(f64::NEG_INFINITY, f64::max);
                    if !joined {
                        return d;
                    }
                    let seam = (closed && own[0]).then(|| (l[l.len() - 2], l[0], l[1]));
                    l.windows(3).zip(&own[1..]).filter(|(_, own)| **own).map(|(w, _)| (w[0], w[1], w[2])).chain(seam).filter_map(|(a, b, c)| corner(a, b, c)).fold(d, f64::max)
                };
                return lines.iter().filter(near).map(depth).fold(f64::NEG_INFINITY, f64::max);
            }
        };
        let (px, py) = ((x - centre.0).abs(), (y - centre.1).abs());
        // about an ellipse's centre, or that of a rectangle's corner; unequal radii are not measured
        let round = |x: f64, y: f64, r: (f64, f64)| match r {
            (a, b) if a == b => a - x.hypot(y),
            // one without a width or a height covers nothing
            (a, b) if a.min(b) <= 0.0 => -x.hypot(y),
            (a, b) => (1.0 - (x / a).hypot(y / b)) * a.min(b),
        };
        let d = match corner {
            None => round(px, py, *half),
            Some(r) => {
                let (qx, qy) = (px - (half.0 - r.0), py - (half.1 - r.1));
                if qx > 0.0 && qy > 0.0 && r.0 > 0.0 && r.1 > 0.0 {
                    round(qx, qy, *r)
                } else {
                    (r.0 - qx).min(r.1 - qy)
                }
            }
        };
        self.pen.map_or(d, |w| w / 2.0 - d.abs())
    }

    /// The coverage of the pixel about (x, y) by a line of a scaled layer whose pen is less than `THIN` pixels: that of its two sides together, times its two ends'.
    /// Each goes straight up, over as much as the distance changes a pixel across and a pixel down together, where the line's quad has them (`on_quad`; 160 lines
    /// of our own, pens of 0.5 to 2.45: of 2,900 pixels, those off by a level go from 134 to 40 with the quad's corners on 256ths, to 14 with the slopes from it too).
    fn thin(&self, x: f64, y: f64) -> f64 {
        let (Shape::Lines { lines, end, .. }, Some(pen)) = (&self.shape, self.pen) else { return 0.0 };
        let (m, k) = (&self.inverse, scale(&self.inverse));
        let canvas = |p: (f64, f64)| ((p.0 - m[4]) / m[0], (p.1 - m[5]) / m[3]);
        let wide = pen * k;
        // a round end is a square one
        let past = if let End::Flat(p) = end { *p } else { 0.5 } * wide;
        lines.iter().filter_map(|(l, ..)| {
            let (a, b) = (canvas(l[0]), canvas(l[1]));
            let (u, length) = (unit(a, b)?, (b.0 - a.0).hypot(b.1 - a.1));
            // how far along the line and across it
            let at = |x: f64, y: f64| {
                let (x, y) = canvas(self.on_quad((x, y), l[0], l[1], None));
                [(x - a.0) * u.0 + (y - a.1) * u.1, (x - a.0) * u.1 - (y - a.1) * u.0]
            };
            let step = 1e-4;
            let (here, right, below) = (at(x, y), at(x + step, y), at(x, y + step));
            let slope = |i: usize| ((right[i] - here[i]).abs() + (below[i] - here[i]).abs()) / step;
            let both = |near: f64, far: f64, slope: f64| {
                let up = |d: f64| (d / slope + 0.5).clamp(0.0, 1.0);
                (up(near) + up(far) - 1.0).max(0.0)
            };
            Some(both(wide / 2.0 + here[1], wide / 2.0 - here[1], slope(1)) * both(here[0] + past, length - here[0] + past, slope(0)))
        }).fold(0.0, f64::max)
    }

    /// The coverage of texel (x, y) of a texture whose corner is at `origin` on the canvas.
    fn coverage(&self, x: usize, y: usize, origin: (i32, i32), even: bool) -> f64 {
        if matches!(self.shape, Shape::Lines { ramp: Edge::Thin, .. }) {
            return self.thin(origin.0 as f64 + x as f64 + 0.5, origin.1 as f64 + y as f64 + 0.5);
        }
        let at = |x: usize, y: usize| self.distance(origin.0 as f64 + x as f64 + 0.5, origin.1 as f64 + y as f64 + 0.5);
        let d = at(x, y);
        let width = match &self.shape {
            Shape::Lines { ramp: Edge::Pixel, .. } => 1.0 / scale(&self.inverse),
            _ if even => 1.0 / scale(&self.inverse),
            _ => (at(x | 1, y) - at(x & !1, y)).abs() + (at(x, y | 1) - at(x, y & !1)).abs(),
        };
        let t = if width > 0.0 { (d / width + 0.5).clamp(0.0, 1.0) } else { (d > 0.0) as u8 as f64 };
        // the ramp is worked out in halves
        let t = h(t);
        h(h(t * t) * h(3.0 - 2.0 * t))
    }
}

impl Polygon {
    /// A PNG layer's.
    pub fn of_picture(picture: std::sync::Arc<Picture>, ink: Ink) -> Polygon {
        let (p, w, h) = (&picture, picture.width as f64 * picture.by, picture.height as f64 * picture.by);
        let (x0, y0, x1, y1) = (p.corner.0, p.corner.1, p.corner.0 + w, p.corner.1 + h);
        Polygon { colour: [0.0; 3], rings: vec![vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]], even_odd: false, gradient: None, opacity: 1.0, clips: vec![], reach: None, points: None, primitive: None, within: None, cut: None, from: None, wide: None, past: false, even: false, faint: 1.0, about: None, outline: None, way: None, place: None, veil: None, blend: 0, layer: 0, path: None, picture: Some((picture, ink)) }
    }

    /// Whether it is an upright rectangle with square corners, filled.
    pub fn plain_rectangle(&self) -> bool {
        matches!(&self.primitive, Some(Primitive { shape: Shape::Box { corner: Some((rx, ry)), .. }, pen: None, .. }) if *rx == 0.0 && *ry == 0.0)
    }

    /// Whether it is an upright rectangle with round corners, filled.
    pub fn is_rounded_rectangle(&self) -> bool {
        matches!(&self.primitive, Some(Primitive { shape: Shape::Box { corner: Some((rx, ry)), .. }, pen: None, inverse }) if *rx > 0.0 && *ry > 0.0 && inverse[1] == 0.0 && inverse[2] == 0.0) && self.clips.is_empty()
    }

    /// Whether it is a line on whole pixels that has a soft edge all the same in an image with this corner (`falls_short`).
    fn softens(&self, corner: (i32, i32)) -> bool {
        let Some(Primitive { inverse: m, shape: Shape::Lines { lines, end: End::Flat(past), .. }, pen: Some(pen) }) = &self.primitive else { return false };
        if m[1] != 0.0 || m[2] != 0.0 {
            return false;
        }
        // in the canvas's pixels, whatever the layer's scale
        let short = |a: f64, b: f64, axis: usize, from: i32| {
            let at = |v: f64| (v - m[4 + axis]) / m[3 * axis] - from as f64;
            falls_short(at(a), at(b), past * pen / m[3 * axis].abs())
        };
        self.even && lines.iter().any(|l| matches!(l.0[..], [a, b] if short(a.0, b.0, 0, corner.0) || short(a.1, b.1, 1, corner.1)))
    }

    /// It with the edge a filled upright rectangle has: crisp where its sides all lie on whole pixels or a hair past them (`PAST`), else a pixel further, with a ramp as wide
    /// as the distance changes over 2x2 pixels, as a line's is. Another shape is as it was.
    pub fn cornered(self) -> Polygon {
        if !self.plain_rectangle() {
            return self;
        }
        let whole = self.reach.map(pixels).is_some_and(|b| [b.0, b.1, b.2, b.3].iter().all(|v| v - v.floor() < PAST));
        Polygon { even: whole, past: !whole, ..self }
    }

    /// A plain rectangle cut by clip paths that are upright rectangles too: the rectangle they share, whose sides cover once. One thinner than
    /// `THIN`, before or after, is drawn as a path (all 24 of an icon of ours, on canvases of 104 pixels and less).
    fn clipped(self) -> Polygon {
        let boxes: Option<Vec<_>> = self.clips.iter().map(|c| upright_box(&c.0)).collect();
        let slim = |b: Box4| (b.2 - b.0).min(b.3 - b.1) < THIN;
        let slim_path = self.primitive.is_none() && self.way.is_none() && upright_box(&self.rings).is_some_and(slim);
        let Some(boxes) = boxes.filter(|b| !b.is_empty() && (self.plain_rectangle() || slim_path)) else { return self };
        let b = boxes.into_iter().fold(self.reach.unwrap_or_else(|| self.extent()), |a, b| (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3)));
        if b.0 >= b.2 || b.1 >= b.3 {
            return self;
        }
        Polygon { rings: vec![vec![(b.0, b.1), (b.2, b.1), (b.2, b.3), (b.0, b.3)]], clips: vec![], path: None, reach: Some(b), points: Some(b), primitive: (!slim(b)).then(|| Primitive::upright(b)), ..self }
    }

    /// Whether its bounds and their size are numbers of single precision.
    pub fn is_single(&self) -> bool {
        let b = self.extent();
        [b.0, b.1, b.2, b.3, b.2 - b.0, b.3 - b.1].iter().all(|v| crate::glass::f(*v) == *v)
    }

    /// Whether a rounded rectangle, unmoved and at its own size on the iPhone's canvas, reaches past its own bounds in a group whose first pixel
    /// across is `from` (1,176 of our own, each way). Its corners' radii are kept as parts of its width and its height; where the two come back
    /// different, it is drawn wider or narrower by what one is of the other and brought back by the reciprocal, all in single precision. `None` where it is
    /// another shape, or moved or scaled, which isn't known.
    pub fn outgrows(&self, from: f64) -> Option<bool> {
        let Some(Primitive { inverse, shape: Shape::Box { corner: Some((rx, ry)), .. }, pen: None }) = &self.primitive else { return None };
        if *inverse != [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] || rx != ry || !self.is_rounded_rectangle() || !self.is_single() {
            return None;
        }
        let b = self.extent();
        let (x, w, h, r) = (b.0 as f32, (b.2 - b.0) as f32, (b.3 - b.1) as f32, *rx as f32);
        let narrower = (r / w * w) / (r / h * h);
        let back = |v: f32| v * narrower * (1.0 / narrower);
        Some(back(x) - from as f32 + back(w) > x - from as f32 + w)
    }

    /// Whether it is a plain rectangle on whole pixels: its sides' coordinates are whole numbers.
    pub fn on_pixels(&self) -> bool {
        self.plain_rectangle() && self.clips.is_empty() && self.reach.map(|_| pixels(self.extent())).is_some_and(|b| [b.0, b.1, b.2, b.3].iter().all(|v| v.fract() == 0.0))
    }

    /// The whole pixels a plain rectangle touches, which it fills in the distance field's mask when it is alone in its group: none where
    /// its near side and its size, in single precision, come to more than an epsilon of the size past its far side (45 `<rect>`s
    /// and six paths of our own, and four moved ones the rule was not found from).
    pub fn filled_pixels(&self) -> Option<Primitive> {
        use crate::glass::f;
        let b = Some(self.extent()).filter(|_| self.reach.is_some() && self.plain_rectangle() && self.clips.is_empty())?;
        let past = |near: f64, far: f64| f(f(near) + f(far - near)) - f(far) > f32::EPSILON as f64 * (far - near);
        let (x0, y0, x1, y1) = pixels(b);
        (!past(b.0, b.2) && !past(b.1, b.3)).then(|| Primitive::upright((x0.floor(), y0.floor(), x1.ceil(), y1.ceil())))
    }

    /// Its paint made the grey Tintable draws it in, from its colour in sRGB, a Display P3 one's outside it too.
    pub fn make_grey(&mut self) {
        match &mut self.gradient {
            Some(g) => g.make_grey(),
            None => self.colour = [crate::glass::solid_grey(self.colour).clamp(0.0, 1.0); 3],
        }
    }

    /// Its paint taken to Display P3, a gradient's stops: the way between them is theirs there.
    pub fn make_p3(&mut self) {
        self.colour = self.wide.unwrap_or_else(|| crate::glass::to_p3(self.colour));
        if let Some(g) = &mut self.gradient {
            for (stop, l) in g.stops.iter_mut().zip(&g.linear) {
                stop.1 = crate::glass::stop_colour_p3(*l);
            }
        }
    }

    /// The bounds (x0, y0, x1, y1) of its points, cut to its clips' and its layer's canvas.
    pub fn extent(&self) -> (f64, f64, f64, f64) {
        self.clips.iter().map(|c| extent_of(&c.0)).chain(self.cut).fold(self.reach.unwrap_or_else(|| extent_of(&self.rings)), |a, b| (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3)))
    }

    /// Whether any of it lies on a canvas of `size` pixels.
    pub fn shows(&self, size: f64) -> bool {
        let b = self.extent();
        b.0 < size && b.1 < size && b.2 > 0.0 && b.3 > 0.0
    }

    /// `extent`, but `about` it, a pixel past the canvas too where that doesn't cut the shape itself.
    fn image(&self) -> Box4 {
        self.cut.filter(|c| self.reach.is_none_or(|b| b.0 < c.0 || b.1 < c.1 || b.2 > c.2 || b.3 > c.3)).into_iter().fold(self.about.unwrap_or_else(|| self.extent()), |a, b| (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3)))
    }

    /// Whether its outline runs slantwise, by less than 20 degrees, along a side of a `size` canvas within 3 pixels of it, two of
    /// its bounds lie inside the canvas by no more than a pixel, or one by more than that and less than 3.
    pub fn grazes(&self, size: f64) -> bool {
        let b = self.extent();
        let inset = |v: f64| v > 1e-6 && v <= 1.0;
        if (inset(b.0) || inset(size - b.2)) && (inset(b.1) || inset(size - b.3)) {
            return true;
        }
        if [b.0, b.1, size - b.2, size - b.3].iter().any(|&v| v > 1.0 + 1e-6 && v < 3.0 - 1e-6) {
            return true;
        }
        let near = |v: f64| v.abs() < 3.0 || (size - v).abs() < 3.0;
        self.rings.iter().flat_map(|r| r.iter().zip(r.iter().cycle().skip(1))).any(|(p, q)| {
            let (dx, dy) = ((q.0 - p.0).abs(), (q.1 - p.1).abs());
            let along = |near: bool, on: f64, off: f64| near && off > 1e-3 && off < 0.36 * on;
            along(near(p.0) && near(q.0), dy, dx) || along(near(p.1) && near(q.1), dx, dy)
        })
    }

    /// Where it, a stroke or a filled upright rectangle, may be off Xcode's image: at the corners of a line whose sides all lie on whole
    /// pixels, which Xcode sometimes gives a line's soft edge all the same (`falls_short` tells which of one segment with flat ends, in a layer that
    /// isn't scaled and is its group's only one, others weren't measured, and those have a level off there now and then); at those of a filled rectangle with a side next to a whole pixel,
    /// which Xcode sometimes takes for one on it (0.004 off did, 0.006 didn't); at a corner in the very middle of a pixel, where that edge has
    /// no width and the last place of a distance decides; along an edge that isn't on a whole pixel; at the ends and joints of a line of several
    /// segments, dashes included; along a line exactly `THIN` wide that isn't a `<path>`, whose way of drawing the last place of a length decides; at the corners where its
    /// layer's canvas, `to`, cuts it, or a filled round shape less than 3 pixels wide; along any edge of a filled shape that isn't an upright
    /// rectangle; and in a filled one of `THIN` or less. `corner` is that of its layer's image, where the layer is alone in its group.
    pub fn edge_doubts(&self, to: Box4, corner: Option<(i32, i32)>) -> Vec<EdgeDoubt> {
        let (x0, y0, x1, y1) = self.reach.unwrap_or_else(|| extent_of(&self.rings));
        let cut = x0 < to.0 || y0 < to.1 || x1 > to.2 || y1 > to.3;
        let narrow = |by: f64| (x1 - x0).min(y1 - y0) < by + 1e-3;
        let filled = if narrow(THIN) { EdgeDoubt::Thin } else { EdgeDoubt::Round };
        let Some(Primitive { inverse, shape, pen }) = &self.primitive else {
            return vec![filled];
        };
        if pen.is_none() && !self.even && !self.past {
            // the one of 105 round shapes cut by their canvas that differs is 2.75 pixels high
            return if cut && narrow(3.0) { vec![filled, EdgeDoubt::Cut] } else { vec![filled] };
        }
        let off = |v: f64| (v - v.round()).abs();
        // a soft edge has pixels a level off now and then wherever it lies
        let part = |v: f64| off(v) > 1e-4 || pen.is_none() && off(v) > 0.0;
        let middle = |v: f64| (v - v.floor() - 0.5).abs() < 1e-4;
        let inside = pen.map_or(0.0, |pen| pen * scale(inverse));
        let line = self.even && matches!(shape, Shape::Lines { .. });
        let single = match shape {
            Shape::Lines { lines, ramp: Edge::Block, .. } => lines.first().map(|l| (l.0[0], l.0[1])),
            _ => None,
        };
        let measured = corner.is_some() && *inverse == AS_IT_IS && single.is_some() && matches!(shape, Shape::Lines { end: End::Flat(_), .. });
        let soft = corner.is_some_and(|c| self.softens(c));
        // four upright lines about a rectangle, as those of a `<rect>` are
        let framed = matches!(shape, Shape::Lines { lines, .. } if matches!(&lines[..], [l] if l.0.len() == 5 && l.0[0] == l.0[4] && l.0.windows(2).all(|w| w[0].0 == w[1].0 || w[0].1 == w[1].1)));
        let edge = [x0, y0, x1, y1].into_iter().chain([x0 + inside, y0 + inside].into_iter().filter(|_| framed || matches!(shape, Shape::Box { .. }))).any(part);
        let joined = matches!(shape, Shape::Lines { .. }) && single.is_none() && !(framed && !edge);
        let corner = |i: &f64| (middle(x0 + i) || middle(x1 - i)) && (middle(y0 + i) || middle(y1 - i));
        let just = single.is_some() && self.way.is_none() && (inside - THIN).abs() < 1e-4;
        [
            (EdgeDoubt::Whole, line && !measured),
            (EdgeDoubt::Soft, line && measured && soft),
            (EdgeDoubt::Told, line && measured && !soft),
            (EdgeDoubt::Near, pen.is_none() && [x0, y0, x1, y1].into_iter().any(|v| (0.00405..0.00595).contains(&(v - v.floor())))),
            (EdgeDoubt::Middle, self.past && [0.0, inside].iter().any(corner)),
            // a round one's soft edge is off wherever it lies, if the pen is thin
            (EdgeDoubt::Edge, edge || pen.is_some() && !self.even && !self.past && inside < THIN || single.is_some_and(|(a, b)| a.0 != b.0 && a.1 != b.1)),
            (EdgeDoubt::Joined, joined),
            (EdgeDoubt::Just, just),
            (EdgeDoubt::Thin, pen.is_none() && narrow(THIN)),
            (EdgeDoubt::Cut, cut),
        ].into_iter().filter(|d| d.1).map(|d| d.0).collect()
    }

    /// The rings its light is taken from: they run along the cut its layer's canvas makes.
    pub fn lit_rings(&self) -> Vec<Vec<(f64, f64)>> {
        let Some(to) = self.cut else { return self.rings.clone() };
        let sides = [(0, to.0, true), (1, to.1, true), (0, to.2, false), (1, to.3, false)];
        self.rings.iter().map(|r| sides.iter().fold(r.clone(), |r, &(axis, at, above)| clip(&r, axis, at, above))).filter(|r| r.len() > 2).collect()
    }

    /// Whether the point is painted.
    pub fn holds(&self, x: f64, y: f64) -> bool {
        inside(&self.rings, x, y, self.even_odd) && self.clips.iter().all(|(r, eo)| inside(r, x, y, *eo))
    }

    /// The paint at a point: its colour, a gradient's times its opacity, and its opacity.
    pub fn paint_at(&self, x: f64, y: f64) -> ([f64; 3], f64) {
        match &self.gradient {
            None => (self.colour, self.opacity),
            Some(g) => g.at(x, y, self.opacity),
        }
    }
}

/// A place of the canvas as a quad drawn there has it, whose corners go to the nearest 256th of a pixel each: in between it has what its triangle of three of
/// them gives it (halved the other way, 160 thin lines have 57 pixels off by a level, not 14).
fn moved(at: (f64, f64), own: [(f64, f64); 4]) -> (f64, f64) {
    let drawn = own.map(|c| (on_256th(c.0), on_256th(c.1)));
    let cross = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    // the triangle on the point's side of the diagonal
    let k = if (cross(drawn[0], drawn[2], at) >= 0.0) == (cross(drawn[0], drawn[2], drawn[1]) >= 0.0) { 1 } else { 3 };
    let all = cross(drawn[0], drawn[2], drawn[k]);
    let share = [cross(drawn[2], drawn[k], at) / all, cross(drawn[k], drawn[0], at) / all, cross(drawn[0], drawn[2], at) / all];
    let mix = |f: fn((f64, f64)) -> f64| share[0] * f(own[0]) + share[1] * f(own[2]) + share[2] * f(own[k]);
    (mix(|c| c.0), mix(|c| c.1))
}

/// Where a quad's sides at `lo` and `hi`, `further` out, go when its corners go to the nearest 256th of a pixel: a place v of the canvas then
/// has what lies at from + v by.
fn on_256ths(lo: f64, hi: f64, further: f64) -> (f64, f64) {
    use crate::glass::f;
    let (lo, hi) = (f(lo - further), f(hi + further));
    let by = (hi - lo) / (on_256th(hi) - on_256th(lo));
    (lo - on_256th(lo) * by, by)
}

/// The nearest 256th of a pixel, from a place in single precision: where a quad's corner goes.
fn on_256th(v: f64) -> f64 {
    (crate::glass::f(v) * 256.0 + 0.5).floor() / 256.0
}

/// `on_256th` of a corner of a path, which goes to the even one of two as near. That is a guess still: one surveyed icon shows that they don't go up, and little says
/// that they don't go down (docs/clean-room/icon-strokes/fills.txt, H, is to decide it).
fn corner_on_256th(v: f64) -> f64 {
    (crate::glass::f(v) * 256.0).round_ties_even() / 256.0
}

/// Whether an upright line on whole pixels, drawn from `a` to `b` along one axis and `past` further at each end, has an end worked out short of
/// its pixel, `a` and `b` counted from the corner of its layer's image. The line's direction is what it spans over its length in single precision, by the
/// processor's estimate of a reciprocal and two steps, and its end the start and the length along that. Such a line has a soft edge (all of 1,795
/// lines of 318 lengths come out, and 324 older ones; eighteen other ways to divide don't give them).
fn falls_short(a: f64, b: f64, past: f64) -> bool {
    let (from, to, past) = (a as f32, b as f32, past as f32);
    let l = (to - from).abs();
    if l == 0.0 {
        return false;
    }
    let unit = (to - from) * reciprocal(l);
    let further = past.copysign(unit);
    unit.mul_add(-past, from) < from - further || unit.mul_add(past, unit.mul_add(l, from)) < to + further
}

/// 1 / v as an ARM processor's vector instructions give it, from FRECPE's estimate and two FRECPS steps, each step rounded once.
fn reciprocal(v: f32) -> f32 {
    // the architecture's estimate: 8 bits, from the first 8 behind the point
    let (bits, exponent) = (v.to_bits(), (v.to_bits() >> 23 & 0xff) as i32 - 127);
    let part = (bits >> 15 & 0xff) + 256;
    let near = ((1 << 19) / (part * 2 + 1)).div_ceil(2);
    let estimate = (near as f64 / 256.0 * 2f64.powi(-exponent - 1)) as f32;
    let step = |r: f32| r * (2.0 - v as f64 * r as f64) as f32;
    step(step(estimate))
}

/// Whether a pixel's centre, seen from a line's end, is past it in the direction `to`. One right on the seam goes to the piece to its right or, where the
/// seam is level, below: the one whose left or top edge it is (29 of 29 at bevelled corners).
fn beyond(p: (f64, f64), to: (f64, f64)) -> bool {
    let s = p.0 * to.0 + p.1 * to.1;
    s > 0.0 || s == 0.0 && (to.0 > 0.0 || to.0 == 0.0 && to.1 > 0.0)
}

/// The direction from one point to another.
fn unit(a: (f64, f64), b: (f64, f64)) -> Option<(f64, f64)> {
    let l = (b.0 - a.0).hypot(b.1 - a.1);
    (l > 0.0).then(|| ((b.0 - a.0) / l, (b.1 - a.1) / l))
}

/// The angle turned by at the middle one of three points.
fn turn(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> Option<f64> {
    let (u, v) = (unit(a, b)?, unit(b, c)?);
    Some((u.0 * v.1 - u.1 * v.0).atan2(u.0 * v.0 + u.1 * v.1).abs())
}

/// The turn, in radians, that a joint of any kind is round below.
const TURN: f64 = 0.01;

pub fn extent_of(rings: &[Vec<(f64, f64)>]) -> (f64, f64, f64, f64) {
    rings.iter().flatten().fold((f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY), |b, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1)))
}

/// The extent of several polygons; None without any.
pub fn extent<'a>(polys: impl Iterator<Item = &'a Polygon>) -> Option<(f64, f64, f64, f64)> {
    polys.map(Polygon::extent).filter(|e| e.0 < e.2 && e.1 < e.3).reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
}

/// A gradient (pad spread), linear or radial: canvas to gradient space, the gradient vector there, and its stops (offset, sRGB
/// colour).
#[derive(Clone, PartialEq)]
pub struct Linear {
    /// The inverse of the gradient-space-to-canvas map, as (a, b, c, d, e, f): u = a x + c y + e, v = b x + d y + f.
    pub inverse: [f64; 6],
    pub p1: (f64, f64),
    pub p2: (f64, f64),
    pub stops: Vec<(f64, [f64; 3])>,
    /// An SVG's stops in linear light, which Tintable's greys come from; empty for an icon's own gradient.
    pub linear: Vec<[f64; 3]>,
    /// The stops' opacities.
    pub alphas: Vec<f64>,
    /// Radial: the radius about `p1`.
    pub radius: Option<f64>,
    /// An icon's own gradient on a layer, eased with a smoothstep over the upper 70% of the way or, for a light colour (true),
    /// the lower.
    pub eased: Option<Ramp>,
}

impl Linear {
    /// Its stops made the greys Tintable draws them in.
    pub fn make_grey(&mut self) {
        for (stop, l) in self.stops.iter_mut().zip(&self.linear) {
            stop.1 = crate::glass::stop_grey(*l);
        }
    }

    /// The colour, times its opacity, and the opacity at canvas point (x, y), the whole of an opacity: interpolated between the
    /// stops' encoded sRGB components times their opacities, as Xcode's layer pass does (Storybook's cover and our translucent
    /// gradients, `docs/clean-room/icon-renderer.md`).
    pub fn at(&self, x: f64, y: f64, opacity: f64) -> ([f64; 3], f64) {
        let m = self.inverse;
        let (u, v) = (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        let (dx, dy) = (self.p2.0 - self.p1.0, self.p2.1 - self.p1.1);
        let len2 = dx * dx + dy * dy;
        let t = if let Some(r) = self.radius { ((u - self.p1.0).hypot(v - self.p1.1) / r).min(1.0) } else if len2 > 0.0 { (((u - self.p1.0) * dx + (v - self.p1.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
        let stop = |i: usize| {
            let a = h(self.alphas[i] * opacity);
            (self.stops[i].1.map(|c| h(h(c) * a)), a)
        };
        if let Some(ramp) = self.eased {
            // the way down as the background's gradient has it, all halves; the smoothstep is multiplied out, a + t t (3 d - 2 d t)
            // in halves, fused where a product is added to, three times the difference taken before it is rounded: every value of four gradients of our own (250,000 pixels), in one of
            // forty orders. The last colour is so up to a few units in the last place off the one asked for
            let t = match ramp {
                Ramp::Automatic { light } => h(h(t) * h(1.0 / 0.7) - if light { h(0.3 / 0.7) } else { 0.0 }).clamp(0.0, 1.0),
                Ramp::Even => h(t),
            };
            let ((c0, a0), (c1, a1)) = (stop(0), stop(1));
            // two colours end in the second itself, the automatic gradient in the sum below (probes turned to end inside
            // their layer: one's 6,570 wrong pixels became 704 so, while three automatic ones' 1,851 would become 6,054)
            if ramp == Ramp::Even && t >= 1.0 {
                return (c1, a1);
            }
            let mix = |a: f64, b: f64| {
                let d = h(b - a);
                h(a + h(t * h(h(3.0 * (b - a)) - 2.0 * d * t)) * t)
            };
            return ([0, 1, 2].map(|j| mix(c0[j], c1[j])), mix(a0, a1));
        }
        let last = self.stops.len() - 1;
        let i = self.stops.iter().position(|s| t <= s.0).unwrap_or(last);
        if i == 0 || t > self.stops[last].0 {
            return stop(i);
        }
        let ((c0, a0), (c1, a1), (o0, o1)) = (stop(i - 1), stop(i), (self.stops[i - 1].0, self.stops[i].0));
        // the way between the two stops: the position times a scale, less an offset, all halves
        let l = if o1 > o0 { h(h(t) * h(1.0 / (o1 - o0)) - h(o0 / (o1 - o0))) } else { 1.0 };
        ([0, 1, 2].map(|j| crate::glass::mix(c0[j], c1[j], l)), crate::glass::mix(a0, a1, l))
    }
}

/// A fill's gradient across a layer's `bounds`, from one place in them to another as `orientation` has them (0 to 1): the layer's
/// own, or what a light layer takes from the icon's in Dark.
pub fn eased(bounds: (f64, f64, f64, f64), orientation: [f32; 4], top: [f64; 3], bottom: [f64; 3], ramp: Ramp) -> Linear {
    let at = |u: f32, v: f32| (bounds.0 + u as f64 * (bounds.2 - bounds.0), bounds.1 + v as f64 * (bounds.3 - bounds.1));
    let [x0, y0, x1, y1] = orientation;
    Linear { inverse: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], p1: at(x0, y0), p2: at(x1, y1), stops: vec![(0.0, top), (1.0, bottom)], linear: vec![], alphas: vec![1.0; 2], radius: None, eased: Some(ramp) }
}

/// Bounds in single precision, which whole pixels are counted from: a circle about 395.71 of radius 204.71 starts at 191, not at
/// 190.99999999999997, and a turned path of Playground's at 223.99998, a pixel before 224. The far sides are the near ones and the
/// size.
pub fn pixels(b: (f64, f64, f64, f64)) -> (f64, f64, f64, f64) {
    use crate::glass::f;
    let (x, y) = (f(b.0), f(b.1));
    (x, y, f(x + f(b.2 - b.0)), f(y + f(b.3 - b.1)))
}

/// The texture rectangle of these polygons: (x, y, width, height), their bounds rounded out to whole pixels.
pub fn bounds(polys: &[Polygon]) -> (i32, i32, usize, usize) {
    let Some((x0, y0, x1, y1)) = extent(polys.iter()).map(pixels) else { return (0, 0, 0, 0) };
    let (fx, fy) = (x0.floor(), y0.floor());
    (fx as i32, fy as i32, (x1.ceil() - fx) as usize, (y1.ceil() - fy) as usize)
}

/// Sutherland-Hodgman: the part of `poly` on the `keep_ge` side of `axis = lo`.
fn clip(poly: &[(f64, f64)], axis: usize, lo: f64, keep_ge: bool) -> Vec<(f64, f64)> {
    let coord = |p: (f64, f64)| if axis == 0 { p.0 } else { p.1 };
    let inside = |p: (f64, f64)| if keep_ge { coord(p) >= lo } else { coord(p) <= lo };
    let mut out = Vec::with_capacity(poly.len() + 4);
    let n = poly.len();
    for i in 0..n {
        let (p, q) = (poly[i], poly[(i + 1) % n]);
        let (pin, qin) = (inside(p), inside(q));
        if pin {
            out.push(p);
        }
        if pin != qin {
            let t = (lo - coord(p)) / (coord(q) - coord(p));
            out.push((p.0 + t * (q.0 - p.0), p.1 + t * (q.1 - p.1)));
        }
    }
    out
}

/// The area a ring goes round, negative when it runs the other way.
fn area(poly: &[(f64, f64)]) -> f64 {
    let n = poly.len();
    let s: f64 = (0..n)
        .map(|i| {
            let ((x0, y0), (x1, y1)) = (poly[i], poly[(i + 1) % n]);
            x0 * y1 - x1 * y0
        })
        .sum();
    s / 2.0
}

/// The area of `ring` inside the unit pixel whose corner is (x, y).
fn pixel_area(ring: &[(f64, f64)], x: f64, y: f64) -> f64 {
    let mut p = clip(ring, 0, x, true);
    for (axis, lo, ge) in [(0, x + 1.0, false), (1, y, true), (1, y + 1.0, false)] {
        if p.len() < 3 {
            return 0.0;
        }
        p = clip(&p, axis, lo, ge);
    }
    if p.len() < 3 {
        0.0
    } else {
        area(&p)
    }
}

/// The winding number of the rings about the point (positive for rings of positive signed area).
fn winding(rings: &[Vec<(f64, f64)>], px: f64, py: f64) -> i32 {
    let mut w = 0;
    for ring in rings {
        let n = ring.len();
        for i in 0..n {
            let ((x0, y0), (x1, y1)) = (ring[i], ring[(i + 1) % n]);
            if (y0 > py) != (y1 > py) && px < x0 + (py - y0) * (x1 - x0) / (y1 - y0) {
                w += if y1 > y0 { 1 } else { -1 };
            }
        }
    }
    w
}

/// Whether the point is inside the rings, by the even-odd or the non-zero rule.
pub(crate) fn inside(rings: &[Vec<(f64, f64)>], px: f64, py: f64, even_odd: bool) -> bool {
    let w = winding(rings, px, py);
    if even_odd {
        w % 2 != 0
    } else {
        w != 0
    }
}

/// How much of the unit pixel whose corner is (x, y) the rings cover: the sum of their areas in it, signed by the way each runs, and none
/// of it taken for the whole pixel's once over (non-zero) or folded back at each whole (even-odd). Where rings cross in a pixel that is
/// not the area of their union.
fn covered(rings: &[Vec<(f64, f64)>], even_odd: bool, x: f64, y: f64) -> f64 {
    once(rings.iter().map(|r| pixel_area(r, x, y)).sum::<f64>().abs(), even_odd)
}

/// The part of a pixel that areas adding up to `sum` cover: none of it is taken more than once, by the even-odd rule every other whole is left out.
fn once(sum: f64, even_odd: bool) -> f64 {
    if even_odd {
        let part = sum % 2.0;
        part.min(2.0 - part)
    } else {
        sum.min(1.0)
    }
}

/// The edges of a filled path in single precision, counted from the corner of its layer's image: how Xcode's images show its coverage worked out. Each
/// step was picked by what it leaves of the pixels our own filled paths differ in from Xcode's, by a level or two (nine icons of 660 paths:
/// docs/clean-room/icon-renderer.md, "Filled paths in single precision").
struct Edges {
    corner: (i32, i32),
    rings: Vec<Vec<(f32, f32)>>,
}

/// One over a number, which is the single above the true value as soon as that is 0.4 of the way there. It is a measured mean: the place differs
/// a little from number to number.
fn over(v: f32) -> f32 {
    let exact = 1.0 / v.abs() as f64;
    let near = exact as f32;
    let below = if near as f64 > exact { near.next_down() } else { near };
    let part = (exact - below as f64) / (below.next_up() as f64 - below as f64);
    (if part > 0.4 { below.next_up() } else { below }).copysign(v)
}

impl Edges {
    /// Those of a path on the canvas: its points less the corner rounded, curves as Horner's rule gives them, each product added unrounded, at whole
    /// numbers of steps of one over their number.
    fn new(path: &[Piece], corner: (i32, i32)) -> Edges {
        let near = |p: &(f64, f64)| ((p.0 - corner.0 as f64) as f32, (p.1 - corner.1 as f64) as f32);
        let wide = |p: (f32, f32)| (p.0 as f64, p.1 as f64);
        let (mut rings, mut cur, mut last) = (Vec::new(), Vec::new(), (0.0f32, 0.0f32));
        let mut start = last;
        for s in path {
            if matches!(s, Piece::Move(_) | Piece::Close) {
                rings.push(std::mem::take(&mut cur));
            } else if cur.is_empty() {
                cur.push(last);
            }
            match s {
                Piece::Move(a) => {
                    start = near(a);
                    last = start;
                    cur.push(last);
                }
                Piece::Close => last = start,
                Piece::Line(a) => {
                    last = near(a);
                    cur.push(last);
                }
                Piece::Quadratic(c) => {
                    let [b, a] = c.each_ref().map(near);
                    let n = segments(&[last, b, a].map(wide), TOLERANCE);
                    let on = |t: f32, p: f32, q: f32, r: f32| {
                        let c = 2.0 * (q - p);
                        ((r - p) - c).mul_add(t, c).mul_add(t, p)
                    };
                    let step = 1.0 / n as f32;
                    cur.extend((1..n).map(|i| i as f32 * step).map(|t| (on(t, last.0, b.0, a.0), on(t, last.1, b.1, a.1))));
                    cur.push(a);
                    last = a;
                }
                Piece::Cubic(c) => {
                    let [b, c, a] = c.each_ref().map(near);
                    let n = segments(&[last, b, c, a].map(wide), TOLERANCE);
                    let on = |t: f32, p: f32, q: f32, r: f32, s: f32| {
                        let (first, second, third) = (q - p, r - q, s - r);
                        let cubed = (-2f32).mul_add(second, third) + first;
                        cubed.mul_add(t, 3.0 * (second - first)).mul_add(t, 3.0 * first).mul_add(t, p)
                    };
                    let step = 1.0 / n as f32;
                    cur.extend((1..n).map(|i| i as f32 * step).map(|t| (on(t, last.0, b.0, c.0, a.0), on(t, last.1, b.1, c.1, a.1))));
                    cur.push(a);
                    last = a;
                }
            }
        }
        rings.push(cur);
        for r in &mut rings {
            if r.len() > 3 && r.first() == r.last() {
                r.pop();
            }
        }
        rings.retain(|r| r.len() >= 3);
        Edges { corner, rings }
    }

    /// Its rings on the canvas.
    fn on_canvas(&self) -> Vec<Vec<(f64, f64)>> {
        let on = |p: &(f32, f32)| (p.0 as f64 + self.corner.0 as f64, p.1 as f64 + self.corner.1 as f64);
        self.rings.iter().map(|r| r.iter().map(on).collect()).collect()
    }

    fn sides(ring: &[(f32, f32)]) -> impl Iterator<Item = ((f32, f32), (f32, f32))> + '_ {
        (0..ring.len()).map(|i| (ring[i], ring[(i + 1) % ring.len()]))
    }

    /// How much of the unit pixel whose corner is (x, y) on the canvas is right of an edge between the heights it spans there, summed over all of them by the way each
    /// runs. An edge is the line x = m y + q, q from its first point; where it meets the pixel's top, m y is rounded before the rest is added, at its bottom it isn't. One whose
    /// lower end is on the pixel's top, to the nearest 256th, isn't counted there.
    fn covered(&self, even_odd: bool, x: f64, y: f64) -> f64 {
        let (x, y) = ((x - self.corner.0 as f64) as f32, (y - self.corner.1 as f64) as f32);
        let below = |u: f64| if u <= 0.0 { 0.0 } else if u >= 1.0 { u - 0.5 } else { u * u / 2.0 };
        let mut sum = 0.0;
        for (a, b) in self.rings.iter().flat_map(|r| Edges::sides(r)) {
            let (top, bottom) = (a.1.min(b.1), a.1.max(b.1));
            if top == bottom || top >= y + 1.0 || corner_on_256th(bottom as f64) <= y as f64 {
                continue;
            }
            let (from, to) = (((top - y) as f64).max(0.0), ((bottom - y) as f64).min(1.0));
            let m = (b.0 - a.0) * over(b.1 - a.1);
            let q = (-m).mul_add(a.1, a.0) - x;
            let (first, last) = ((m * y + q) as f64, m.mul_add(y + 1.0, q) as f64);
            let m = last - first;
            let (u, v) = (first + m * from, first + m * to);
            let left = if (v - u).abs() < 1e-9 { u.clamp(0.0, 1.0) * (to - from) } else { (below(v) - below(u)) / m };
            sum += (to - from - left).copysign((b.1 - a.1) as f64);
        }
        once(sum.abs(), even_odd)
    }

    /// The pixels (texture coordinates) right of a bit of an edge that isn't counted in their row, whose rings don't add up to a whole there.
    fn uneven(&self, rect: (i32, i32, usize, usize), out: &mut HashSet<(usize, usize)>) {
        let (ox, oy) = ((rect.0 - self.corner.0) as i64, (rect.1 - self.corner.1) as i64);
        let right = self.rings.iter().flatten().fold(f32::MIN, |m, p| m.max(p.0)).ceil() as i64 - ox;
        for (a, b) in self.rings.iter().flat_map(|r| Edges::sides(r)) {
            let low = if a.1 > b.1 { a } else { b };
            let y = low.1.floor() as i64 - oy;
            if low.1 > low.1.floor() && corner_on_256th(low.1 as f64) <= low.1.floor() as f64 && (0..rect.3 as i64).contains(&y) {
                out.extend(((low.0.floor() as i64 - ox).max(0)..right.min(rect.2 as i64)).map(|x| (x as usize, y as usize)));
            }
        }
    }
}

/// The pixels the edges of a large path select for exact coverage (texture coordinates): the others are full or empty by their
/// centres.
fn selected(rings: &[Vec<(f64, f64)>], ox: i32, oy: i32, w: usize, h: usize) -> HashSet<(usize, usize)> {
    let mut sel = HashSet::new();
    let mut take = |col: i64, row: i64| {
        let (col, row) = (col - ox as i64, row - oy as i64);
        if (0..w as i64).contains(&col) && (0..h as i64).contains(&row) {
            sel.insert((col as usize, row as usize));
        }
    };
    for ring in rings {
        let n = ring.len();
        for i in 0..n {
            let ((x0, y0), (x1, y1)) = (ring[i], ring[(i + 1) % n]);
            let [x0, y0, x1, y1] = [x0, y0, x1, y1].map(corner_on_256th);
            let (dx, dy) = (x1 - x0, y1 - y0);
            // the pixel it starts in, where that is in the diamond about its centre: of two edges, one steep and one shallow, neither
            // may pass the centre's row or column (the middles of round corners, Printer's and Shireworks')
            let (right, down) = (x0 - x0.floor() - 0.5, y0 - y0.floor() - 0.5);
            if right.abs() + down.abs() < 0.5 || right.abs() + down.abs() == 0.5 && down > 0.0 {
                take(x0.floor() as i64, y0.floor() as i64);
            }
            if dy.abs() >= dx.abs() && dy != 0.0 {
                let (ya, yb) = (y0.min(y1), y0.max(y1));
                for row in ya.floor() as i64..yb.ceil() as i64 {
                    let yc = row as f64 + 0.5;
                    if yc < ya || yc > yb {
                        continue;
                    }
                    let xe = x0 + (yc - y0) * dx / dy;
                    take(xe.ceil() as i64 - 1, row);
                }
            } else if dx != 0.0 {
                let (xa, xb) = (x0.min(x1), x0.max(x1));
                for col in xa.floor() as i64..xb.ceil() as i64 {
                    let xc = col as f64 + 0.5;
                    if xc < xa || xc > xb {
                        continue;
                    }
                    let ye = y0 + (xc - x0) * dy / dx;
                    take(col, if dy / dx > 0.0 { ye.floor() as i64 } else { ye.ceil() as i64 - 1 });
                }
            }
        }
    }
    sel
}

/// The pixels a path's points must span for its coverage to be exact at some of its edge's pixels only.
const LARGE: f64 = 16384.0;

/// How near none or all of a texel a path's coverage counts as that in the field's mask (between 0.0025 and 0.00268).
const CLEAR: f64 = 1.0 / 384.0;

/// Whether a path is measured at every pixel its edge touches: its points' bounds, rounded out to whole pixels, take fewer
/// than `LARGE`.
fn small((x0, y0, x1, y1): (f64, f64, f64, f64)) -> bool {
    (x1.ceil() - x0.floor()) * (y1.ceil() - y0.floor()) < LARGE
}

/// Every pixel the rings' edges pass through (texture coordinates).
fn touched(rings: &[Vec<(f64, f64)>], ox: i32, oy: i32, w: usize, h: usize) -> HashSet<(usize, usize)> {
    let mut sel = HashSet::new();
    for ring in rings {
        for i in 0..ring.len() {
            let ((x0, y0), (x1, y1)) = (ring[i], ring[(i + 1) % ring.len()]);
            for row in y0.min(y1).floor() as i64..=y0.max(y1).floor() as i64 {
                let at = |y: f64| if y0 == y1 { x0 } else { x0 + ((y - y0) / (y1 - y0)).clamp(0.0, 1.0) * (x1 - x0) };
                let (a, b) = if y0 == y1 { (x0, x1) } else { (at(row as f64), at(row as f64 + 1.0)) };
                for col in a.min(b).floor() as i64..=a.max(b).floor() as i64 {
                    let (col, row) = (col - ox as i64, row - oy as i64);
                    if (0..w as i64).contains(&col) && (0..h as i64).contains(&row) {
                        sel.insert((col as usize, row as usize));
                    }
                }
            }
        }
    }
    sel
}

/// The raster of the polygons, drawn in order, as RGBA16F premultiplied texels of the texture rectangle `rect`; a gradient's
/// dither is read `dither` texels on.
pub fn raster(polys: &[Polygon], rect: (i32, i32, usize, usize), dither: (usize, usize)) -> Vec<u8> {
    draw(polys, rect, dither, Store::Halves).iter().flat_map(|v| to_half(*v).to_le_bytes()).collect()
}

/// The coverage alone of the polygons, as their distance field reads it: that of an analytic shape or a small path is blended in
/// 8 bits, a large path's in halves, and all of it is drawn as a rectangle of their bounds, which covers the pixels under its own sides in part once more.
pub fn mask(polys: &[Polygon], rect: (i32, i32, usize, usize), on: (i32, i32)) -> Vec<f64> {
    let solid: Vec<Polygon> = polys.iter().map(|p| Polygon { opacity: 1.0, gradient: None, place: Some((0, on.0, on.1)), ..p.clone() }).collect();
    let sides = extent(polys.iter()).map(Primitive::upright);
    let side = |i: usize| sides.as_ref().map_or(0.0, |s| h(s.coverage(i % rect.2, i / rect.2, (rect.0, rect.1), false)));
    draw(&solid, rect, (0, 0), Store::Mask).chunks_exact(4).enumerate().map(|(i, t)| if t[3] > 0.0 { h(t[3] * side(i)) } else { 0.0 }).collect()
}

/// What an image keeps of a blend.
#[derive(Clone, Copy, PartialEq)]
enum Store {
    Halves,
    /// 255ths.
    Bytes,
    /// `mask`.
    Mask,
}

/// `raster`, each shape blended into an image of `store`. The shapes of a layer drawn through its bounds are first drawn over one
/// another in halves, and their coverage is then taken through the rectangle and painted once.
fn draw(polys: &[Polygon], rect: (i32, i32, usize, usize), dither: (usize, usize), store: Store) -> Vec<f64> {
    let mut out = vec![0.0f64; rect.2 * rect.3 * 4];
    for layer in polys.chunk_by(|a, b| a.veil == b.veil) {
        let Some((_, opacity)) = layer[0].veil.filter(|_| store != Store::Mask) else {
            draw_on(&mut out, layer, rect, dither, store);
            continue;
        };
        let mut own = vec![0.0f64; out.len()];
        let (mode, plain) = (layer[0].blend, layer.iter().map(|p| Polygon { blend: 0, ..p.clone() }).collect::<Vec<_>>());
        draw_on(&mut own, &plain, rect, dither, store);
        let o = h(opacity);
        for (under, over) in out.chunks_exact_mut(4).zip(own.chunks_exact(4)).filter(|(_, o)| o[3] > 0.0) {
            let left = h(1.0 - h(over[3] * o));
            let blend = (mode != 0).then(|| crate::glass::blended(mode, [0, 1, 2, 3].map(|k| under[k]), [0, 1, 2, 3].map(|k| h(over[k] * o)), false));
            for k in 0..4 {
                let v = blend.map_or_else(|| h(h(over[k] * o) + under[k] * left), |b| b[k]);
                under[k] = if store == Store::Bytes { h((v * 255.0).round() / 255.0) } else { v };
            }
        }
    }
    out
}

/// `Polygon::layer` of the shapes of a layer that are first drawn into an image of their own.
const APART: usize = usize::MAX;

/// The corner of the canvas that the points of a path in `layer` count from, drawn with `polys`: a group's colours are drawn into one image, which starts at the corner
/// of all its shapes; the image of a single layer, its own colours' or the one of a field's mask, lies a pixel in from its place on a sheet, and its points count from that sheet's corner.
fn corner_of(layer: usize, polys: &[Polygon], store: Store) -> (i32, i32) {
    let all = extent(polys.iter().filter(|p| store != Store::Mask || p.layer == layer)).map(pixels).unwrap_or_default();
    let corner = (all.0.floor() as i32, all.1.floor() as i32);
    if store == Store::Mask {
        let on = polys.iter().find(|p| p.layer == layer).and_then(|p| p.place).map_or((0, 0), |p| (p.1, p.2));
        return (corner.0 - on.0 - 1, corner.1 - on.1 - 1);
    }
    if layer != APART {
        return corner;
    }
    polys.iter().find_map(|p| p.place).map_or((corner.0 - 1, corner.1 - 1), |p| (-p.1 - 1, -p.2 - 1))
}

/// `draw` onto an image, layers of any opacity as they are.
fn draw_on(out: &mut [f64], polys: &[Polygon], rect: (i32, i32, usize, usize), dither: (usize, usize), store: Store) {
    let (ox, oy, w, hh) = rect;
    let mut corners = std::collections::BTreeMap::<usize, (i32, i32)>::new();
    for p in polys.iter().filter(|p| p.path.is_some()) {
        corners.entry(p.layer).or_insert_with(|| corner_of(p.layer, polys, store));
    }
    let one = |a: &Polygon, b: &Polygon| store != Store::Mask && a.within.is_some() && a.within == b.within && a.place == b.place && a.colour == b.colour && a.opacity == b.opacity && a.blend == b.blend && a.gradient == b.gradient;
    let ends = |p: &Polygon, c: Box4| match &p.within {
        Some(Primitive { shape: Shape::Box { centre, half, .. }, .. }) => centre.0 - half.0 > c.0 - 1e-3 && centre.1 - half.1 > c.1 - 1e-3 && centre.0 + half.0 < c.2 + 1e-3 && centre.1 + half.1 < c.3 + 1e-3,
        _ => false,
    };
    let thin = |p: &Polygon| matches!(&p.primitive, Some(Primitive { shape: Shape::Lines { ramp: Edge::Thin, .. }, .. }));
    for shapes in polys.chunk_by(one) {
        let p = &shapes[0];
        if let Some((picture, ink)) = &p.picture {
            let (bx, by, bw, bh) = bounds(shapes);
            for y in (by - oy).max(0)..(by - oy + bh as i32).min(hh as i32) {
                for x in (bx - ox).max(0)..(bx - ox + bw as i32).min(w as i32) {
                    let (px, py) = ((x + ox) as f64 + 0.5, (y + oy) as f64 + 0.5);
                    let mut t = picture.at(px, py);
                    let through: f64 = p.within.iter().map(|s| s.coverage(x as usize, y as usize, (ox, oy), false)).product();
                    let (paint, opacity) = p.paint_at(px, py);
                    if *ink == Ink::Grey {
                        let grey = crate::glass::picture_grey([t[0], t[1], t[2]]);
                        t = [grey, grey, grey, t[3]];
                    }
                    if *ink == Ink::P3 && t[3] > 0.0 {
                        let c = crate::glass::to_p3([t[0], t[1], t[2]].map(|v| h(v / t[3])));
                        (0..3).for_each(|k| t[k] = h(c[k] * t[3]));
                    }
                    let cover = h(t[3] * through);
                    let src = match (ink, &p.gradient) {
                        (Ink::Fill, None) => { let a = h(cover * h(opacity)); [h(h(p.colour[0]) * a), h(h(p.colour[1]) * a), h(h(p.colour[2]) * a), a] }
                        (Ink::Fill, Some(_)) => {
                            let n = crate::glass::noise(x as usize + dither.0, y as usize + dither.1);
                            let c = [0, 1, 2].map(|j| h(crate::glass::dith(paint[j], n[j], opacity) * cover));
                            [c[0], c[1], c[2], h(cover * h(opacity))]
                        }
                        _ => t.map(|v| h(h(v * through) * h(opacity))),
                    };
                    if src[3] <= 0.0 {
                        continue;
                    }
                    let o = (y as usize * w + x as usize) * 4;
                    let below = [0, 1, 2, 3].map(|k| out[o + k]);
                    let under = h(1.0 - src[3]);
                    let v = if p.blend != 0 && store != Store::Mask { crate::glass::blended(p.blend, below, src, false) } else { [0, 1, 2, 3].map(|k| h(src[k] + below[k] * under)) };
                    (0..4).for_each(|k| out[o + k] = if store == Store::Bytes || store == Store::Mask { h((v[k] * 255.0).round() / 255.0) } else { v[k] });
                }
            }
            continue;
        }
        // that is an image of its own, whose quads start a pixel outside the layer's bounds
        let merged = (shapes.len() > 1).then(|| {
            let bare: Vec<_> = shapes.iter().map(|p| Polygon { opacity: 1.0, gradient: None, within: None, from: None, veil: None, blend: 0, layer: APART, ..p.clone() }).collect();
            let (left, top, ..) = shapes.iter().map(Polygon::image).filter(|b| b.0 < b.2 && b.1 < b.3).reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))).map(pixels).unwrap_or_default();
            let odd = |edge: f64, from: i32| (edge.floor() as i32 - 1 - from).rem_euclid(2);
            let (l, t) = p.place.map_or((odd(left, ox), odd(top, oy)), |(_, x, y)| ((ox + x + 1).rem_euclid(2), (oy + y + 1).rem_euclid(2)));
            (draw(&bare, (ox - l, oy - t, w + l as usize, hh + t as usize), dither, Store::Halves), w + l as usize, l as usize, t as usize)
        });
        // a clip that is an upright rectangle covers what one drawn by its distances does, 0.844 of a pixel it has three quarters of (nine
        // clipped icons of our own: 11,661 pixels more than a level off with its area there, 1,762 with this)
        let boxes: Vec<_> = p.clips.iter().filter(|_| merged.is_none()).filter_map(|c| upright_box(&c.0)).map(Primitive::upright).collect();
        // a filled path's own edges, which its coverage is taken from: counted from the corner of its layer's shapes, wherever the image drawn here starts
        let edges = p.path.as_ref().filter(|_| p.primitive.is_none() && merged.is_none()).map(|path| Edges::new(path, corners[&p.layer]));
        let settled = edges.as_ref().map(Edges::on_canvas);
        let own_rings = settled.as_ref().unwrap_or(&p.rings);
        let areas: Vec<_> = Some((own_rings, p.even_odd))
            .into_iter()
            .filter(|_| p.primitive.is_none())
            .chain(p.clips.iter().filter(|c| upright_box(&c.0).is_none()).map(|c| (&c.0, c.1)))
            .filter(|_| merged.is_none())
            .map(|(rings, eo)| {
                let own = std::ptr::eq(rings, own_rings);
                let points = p.points.filter(|_| own).unwrap_or_else(|| extent_of(rings));
                let edges = edges.as_ref().filter(|_| own);
                let edge = if small(points) {
                    let mut edge = touched(rings, ox, oy, w, hh);
                    edges.inspect(|e| e.uneven(rect, &mut edge));
                    edge
                } else {
                    selected(rings, ox, oy, w, hh)
                };
                (rings, eo, edge, edges)
            })
            .collect();
        // the mask keeps analytic shapes and small paths in 8 bits
        let bytes = p.primitive.is_some() || small(p.points.unwrap_or_else(|| extent_of(&p.rings)));
        let c = p.colour.map(h);
        // a lone shape in its layer's own fill ends where its canvas cuts it, and that is all the cut there is; several are cut in the
        // image of their own and once more by that fill's end
        let cut = p.cut.filter(|c| !ends(p, *c) && !thin(p)).map(Primitive::upright);
        // a thin line's canvas ends at whole pixels
        let within_canvas = |x: f64, y: f64| merged.is_some() || !thin(p) || p.cut.is_none_or(|c| x > c.0 && y > c.1 && x < c.2 && y < c.3);
        // an upright shape of its own, filled or stroked; a line's segments each have a quad of their own (`on_quad`)
        let quad = p.primitive.as_ref().is_some_and(|s| matches!(s.shape, Shape::Box { .. }) && s.inverse[1] == 0.0 && s.inverse[2] == 0.0);
        let painted = p.primitive.as_ref().filter(|s| merged.is_none() && quad && matches!(s.shape, Shape::Box { corner: None, .. })).zip(p.reach).map(|(s, b)| s.painted(b));
        let own = p.primitive.as_ref().filter(|_| merged.is_none()).map(|s| match p.reach {
            Some(b) if quad => s.snapped(b),
            _ => s.clone(),
        });
        let within = p.within.as_ref().map(|s| match &s.shape {
            Shape::Box { centre: c, half: h, .. } if p.even || p.past => s.snapped((c.0 - h.0, c.1 - h.1, c.0 + h.0, c.1 + h.1)),
            _ => s.clone(),
        });
        let (bx, by, bw, bh) = bounds(shapes);
        let even = p.even && !p.softens(p.from.unwrap_or((ox, oy)));
        // a mitre's ramp goes past the bounds of its point
        let mitred = |p: &Polygon| matches!(&p.primitive, Some(Primitive { shape: Shape::Lines { joint: Joint::Miter(_), ramp: Edge::Pixel, .. }, .. }));
        // and so does the edge of a round shape, where its 2x2 block's distances change by more than a pixel's worth
        let round = |p: &Polygon| matches!(&p.primitive, Some(Primitive { shape: Shape::Box { .. }, pen: None, .. })) && !p.plain_rectangle();
        let far = i32::from(shapes.iter().any(|p| p.past || p.even && !even || mitred(p) || round(p) || thin(p)));
        let (bx, by, bw, bh) = (bx - far, by - far, bw + 2 * far as usize, bh + 2 * far as usize);
        let (fx, fy) = p.from.map_or((0, 0), |c| (c.0 - ox, c.1 - oy));
        let (x0, y0) = ((bx - ox).max(fx).max(0) as usize, (by - oy).max(fy).max(0) as usize);
        let (x1, y1) = (((bx - ox) as i64 + bw as i64).clamp(0, w as i64) as usize, ((by - oy) as i64 + bh as i64).clamp(0, hh as i64) as usize);
        let (l, t) = p.from.map_or((0, 0), |c| ((c.0 - ox).rem_euclid(2), (c.1 - oy).rem_euclid(2)));
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = ((x as i32 + ox) as f64, (y as i32 + oy) as f64);
                if painted.is_some_and(|b| px + 0.5 < b.0 || py + 0.5 < b.1 || px + 0.5 >= b.2 || py + 0.5 >= b.3) {
                    continue;
                }
                if !within_canvas(px + 0.5, py + 0.5) {
                    continue;
                }
                // a clip's coverage multiplies the path's
                let mut a: f64 = own.iter().map(|s| s.coverage(x + l as usize, y + t as usize, (ox - l, oy - t), even)).product();
                a *= within.iter().map(|s| s.coverage(x, y, (ox, oy), even)).product::<f64>();
                // the canvas's own edge is as it was measured, however wide the shape's is
                a *= cut.iter().filter(|_| merged.is_none()).map(|s| s.coverage(x, y, (ox, oy), false)).product::<f64>();
                if merged.is_none() {
                    a *= p.faint;
                }
                if let Some((m, wide, by, down)) = &merged {
                    a *= m[((y + down) * wide + x + by) * 4 + 3];
                }
                a *= boxes.iter().map(|s| s.coverage(x, y, (ox, oy), even)).product::<f64>();
                for (rings, eo, sel, edges) in &areas {
                    a *= if sel.contains(&(x, y)) {
                        edges.map_or_else(|| covered(rings, *eo, px, py), |e| e.covered(*eo, px, py))
                    } else if inside(rings, px + 0.5, py + 0.5, *eo) {
                        1.0
                    } else {
                        0.0
                    };
                    if a <= 0.0 {
                        break;
                    }
                }
                if a <= 0.0 {
                    continue;
                }
                let (paint, opacity) = p.paint_at(px + 0.5, py + 0.5);
                let cover = match h(a) {
                    a if store != Store::Mask || p.primitive.is_some() => a,
                    a if a < CLEAR => continue,
                    a if a > 1.0 - CLEAR => 1.0,
                    a => a,
                };
                let a = h(cover * h(opacity));
                let [r, g, b] = match &p.gradient {
                    None => c.map(|c| h(c * a)),
                    // a gradient's colour is dithered with the fill's noise at the texel, times its opacity, before coverage
                    Some(_) => {
                        let n = crate::glass::noise(x + dither.0, y + dither.1);
                        let c = [0, 1, 2].map(|j| crate::glass::dith(paint[j], n[j], opacity));
                        c.map(|v| h(v * cover))
                    }
                };
                let src = [r, g, b, a];
                let o = (y * w + x) * 4;
                let under = h(1.0 - a);
                if p.blend != 0 && store != Store::Mask {
                    let v = crate::glass::blended(p.blend, [0, 1, 2, 3].map(|k| out[o + k]), src, false);
                    (0..4).for_each(|k| out[o + k] = if store == Store::Bytes { h((v[k] * 255.0).round() / 255.0) } else { v[k] });
                    continue;
                }
                for k in 0..4 {
                    // over a half a clipped shape rounds what it leaves of the image before adding to it (Playground's light and creases)
                    let below = out[o + k] * under;
                    out[o + k] = if store == Store::Bytes || store == Store::Mask && bytes {
                        h((h(src[k] + below) * 255.0).round() / 255.0)
                    } else {
                        h(src[k] + if p.clips.is_empty() { below } else { h(below) })
                    };
                }
            }
        }
    }
}

/// The shapes in an image of 8 bits, as a shadow's tile has them: its texels in 255ths, premultiplied.
pub fn tile(polys: &[Polygon], rect: (i32, i32, usize, usize)) -> Vec<[u8; 4]> {
    let image = draw(polys, rect, (0, 0), Store::Bytes);
    image.chunks_exact(4).map(|t| [0, 1, 2, 3].map(|k| (t[k] * 255.0).round() as u8)).collect()
}

/// `raster` in Tintable: the shapes, their paints made grey (`make_grey`), are blended into an 8-bit image, whose texels then
/// become greys (`glass::grey`). Dithering before the 8 bits is why a dark grey follows the green noise alone.
pub fn grey_raster(polys: &[Polygon], rect: (i32, i32, usize, usize), dither: (usize, usize)) -> Vec<u8> {
    // a plain colour far enough outside sRGB has the image in halves, all of the group's, wherever it lies and however faint; a
    // gradient's stops don't
    if polys.iter().any(|p| p.wide.is_some_and(crate::glass::beyond_8_bits)) {
        let half = |v: f64| to_half(v).to_le_bytes();
        let grey = |t: &[f64]| half(crate::glass::grey_in_halves([t[0], t[1], t[2], t[3]]));
        return draw(polys, rect, dither, Store::Halves).chunks_exact(4).flat_map(|t| [grey(t), grey(t), grey(t), half(t[3])].concat()).collect();
    }
    let image = draw(polys, rect, dither, Store::Bytes);
    let mut out = Vec::with_capacity(image.len() * 2);
    let half = |v: u8| to_half(v as f64 / 255.0).to_le_bytes();
    for t in image.chunks_exact(4) {
        let c = [0, 1, 2, 3].map(|k| (t[k] * 255.0).round() as u8);
        let g = half(crate::glass::grey(c));
        out.extend([g, g, g, half(c[3])].concat());
    }
    out
}

/// The polygons of an SVG's fills and strokes (plain colours or gradients), each point placed by `at` from the SVG's user
/// units onto the canvas; curves flattened as Xcode does. An error names what this model doesn't cover.
pub fn svg_polygons(data: &[u8], at: &dyn Fn(f64, f64) -> (f64, f64)) -> Result<Vec<Polygon>, String> {
    read_svg(data, at, false, false)
}

/// Those of a layer drawn in a fill of its own (`all_filled`), where a stroke painted with a gradient is drawn as any other.
pub fn svg_in_a_fill(data: &[u8], at: &dyn Fn(f64, f64) -> (f64, f64)) -> Result<Vec<Polygon>, String> {
    read_svg(data, at, false, true)
}

fn read_svg(data: &[u8], at: &dyn Fn(f64, f64) -> (f64, f64), shapes: bool, one_fill: bool) -> Result<Vec<Polygon>, String> {
    let (tree, marks) = parse(data)?;
    let mut out = Vec::new();
    collect(tree.root(), &Reading { at, shapes, one_fill, marks }, &[], 1.0, &mut out)?;
    Ok(out)
}

const OPACITIES: [&str; 3] = ["opacity", "fill-opacity", "stroke-opacity"];

/// An SVG as a layer drawn in a fill of its own has it: every shape filled, a `fill="none"` one too, whether it is stroked or not
/// painted at all (nine probes: a white outline in Dark, where the layer takes the background's colour, comes out as a solid shape).
/// Their opacities count no more than their colours do (nine more probes).
pub fn all_filled(data: &[u8]) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(data) else { return data.to_vec() };
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let Ok(doc) = roxmltree::Document::parse_with_options(text, options) else { return data.to_vec() };
    // each property of a style, in place
    let styled = |style: &str| -> String {
        let declaration = |d: &str| match d.split_once(':') {
            Some((k, v)) if k.trim() == "fill" && v.trim() == "none" => format!("{k}:#000"),
            Some((k, _)) if OPACITIES.contains(&k.trim()) => format!("{k}:1"),
            _ => d.to_string(),
        };
        let block = |b: &str| b.split(';').map(declaration).collect::<Vec<_>>().join(";");
        style.split_inclusive(['{', '}']).map(|part| match part.chars().last() {
            Some(end @ ('{' | '}')) => format!("{}{end}", block(&part[..part.len() - 1])),
            _ => block(part),
        }).collect()
    };
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for n in doc.descendants() {
        for a in n.attributes() {
            match a.name() {
                "fill" if a.value().trim() == "none" => edits.push((a.range_value(), "#000".into())),
                k if OPACITIES.contains(&k) => edits.push((a.range_value(), "1".into())),
                "style" => edits.push((a.range_value(), styled(&text[a.range_value()]))),
                _ => {}
            }
        }
        if n.is_text() && n.parent().is_some_and(|p| p.tag_name().name() == "style") {
            edits.push((n.range(), styled(&text[n.range()])));
        }
    }
    let (mut out, mut end) = (String::with_capacity(text.len()), 0);
    for (range, new) in edits {
        out.push_str(&text[end..range.start]);
        out.push_str(&new);
        end = range.end;
    }
    out.push_str(&text[end..]);
    out.into_bytes()
}

/// The shapes whose union the layer's distance field (its glow, rims and body edge) is measured from: every path filled, a
/// `fill="none"` one too, with the outline of its stroke (Issues' badges: rings lit as discs, a dashed one as its centre line's disc
/// with the dashes standing out of it). The colours mean nothing here.
pub fn svg_shapes(data: &[u8], at: &dyn Fn(f64, f64) -> (f64, f64)) -> Result<Vec<Polygon>, String> {
    read_svg(data, at, true, false)
}

/// A layer's shapes cut at an upright rectangle (x0, y0, x1, y1), its canvas, those it leaves nothing of dropped. They are as they were where it
/// cuts none.
pub fn cut_to(shapes: Vec<Polygon>, to: Box4) -> Vec<Polygon> {
    let leaves = |b: Box4| b.0 < to.0 || b.1 < to.1 || b.2 > to.2 || b.3 > to.3;
    if !shapes.iter().any(|p| leaves(p.extent())) {
        return shapes;
    }
    let cut = |p: Polygon| Some(Polygon { cut: Some(to), ..p }).filter(|p| Some(p.extent()).is_some_and(|b| b.0 < b.2 && b.1 < b.3));
    shapes.into_iter().filter_map(cut).collect()
}

/// The box of a layer's image on a sheet it shares, in whole pixels (x0, y0, x1, y1): that of its shapes' outlines, each cut at its layer's canvas
/// and at the icon's, `size` pixels wide and high. Shapes that lie wholly off one of them don't count, ones without paint do.
pub fn taken(shapes: &[Polygon], size: f64) -> Option<(i32, i32, i32, i32)> {
    let whole = |p: &Polygon| p.outline.or(p.reach).unwrap_or_else(|| extent_of(&p.rings));
    let cut = |p: &Polygon| p.clips.iter().map(|c| extent_of(&c.0)).chain(p.cut).chain([(0.0, 0.0, size, size)]).fold(whole(p), |a: Box4, b: Box4| (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3)));
    shapes.iter().map(cut).filter(|b| b.0 < b.2 && b.1 < b.3).reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))).map(crate::sheet::taken)
}

/// Has the 2x2 blocks a group's image is smoothed over start at the box of its shapes' outlines on a canvas of `size` pixels (`Polygon::from`): a curve's stroke
/// can leave that further out than what is drawn of it. The image itself starts at `start`, or, of a scaled layer (None), at that box too.
pub fn start_at_outlines(shapes: &mut [Polygon], size: f64, start: Option<(i32, i32)>) {
    let before = |v: i32, start: i32| start - (start - v).rem_euclid(2);
    let from = taken(shapes, size).map(|b| start.map_or((b.0, b.1), |s| (before(b.0, s.0), before(b.1, s.1))));
    for p in shapes {
        p.from = from;
    }
}

/// Has the strokes of a layer drawn as thin as its scale makes them. One of less than a pixel is one of a whole pixel and that much fainter, but a line that then covers
/// whole pixels, which it fills. Single straight ones up to `THIN` have the edges of `Primitive::thin`, and in a layer that isn't `even`ly scaled every line has a ramp
/// of a pixel. A circle's or a square's stroke is one of lines unless the layer is as wide as it is high to the last digit (`round`).
pub fn thin_strokes(shapes: &mut [Polygon], even: bool, round: bool) {
    let further = |b: Box4| (b.0 - 1.0, b.1 - 1.0, b.2 + 1.0, b.3 + 1.0);
    for p in shapes {
        let Some(stroke) = p.primitive.as_mut().filter(|s| s.pen.is_some()) else { continue };
        let k = scale(&stroke.inverse);
        if !round {
            stroke.shape = ring(stroke, k).unwrap_or(stroke.shape.clone());
        }
        let Primitive { inverse, shape, pen: Some(pen) } = stroke else { continue };
        let drawn = *pen * k;
        if drawn < 1.0 {
            *pen = 1.0 / k;
            p.faint = drawn;
            let by = (1.0 - drawn) / 2.0;
            p.reach = p.reach.map(|b| (b.0 - by, b.1 - by, b.2 + by, b.3 + by));
        }
        let pen = *pen;
        let Shape::Lines { lines, end, ramp, wider, .. } = shape else {
            p.about = p.about.map(further);
            continue;
        };
        *wider = (1.0 - drawn).max(0.0);
        let upright = inverse[1] == 0.0 && inverse[2] == 0.0;
        let single = match &lines[..] {
            [l] if l.0.len() == 2 && upright => {
                let canvas = |p: (f64, f64)| ((p.0 - inverse[4]) / inverse[0], (p.1 - inverse[5]) / inverse[3]);
                Some((canvas(l.0[0]), canvas(l.0[1])))
            }
            _ => None,
        };
        if let Some((a, b)) = single {
            let whole = |v: f64| (v - v.round()).abs() < PAST;
            let half = pen * k / 2.0;
            let past = if let End::Flat(p) = end { *p } else { 0.5 } * pen * k;
            let (x, y) = if a.0 == b.0 { (half, past) } else { (past, half) };
            let sides = |a: f64, b: f64, by: f64| whole(a.min(b) - by) && whole(a.max(b) + by);
            if (a.0 == b.0 || a.1 == b.1) && sides(a.0, b.0, x) && sides(a.1, b.1, y) {
                p.faint = 1.0;
            }
        }
        *ramp = match single {
            _ if !even => Edge::Pixel,
            Some(_) if thinner(p.way.unwrap_or_else(|| (lines[0].0[1].0 - lines[0].0[0].0, lines[0].0[1].1 - lines[0].0[0].1)), pen * k) => Edge::Thin,
            _ => *ramp,
        };
        if *ramp == Edge::Thin {
            p.about = p.about.map(further);
        }
    }
}

/// Whether a line that goes this `way` in the SVG's units is drawn as thinner than `THIN` with a pen of `pen` pixels: one whose pen is just that is where its
/// direction, in single precision and with the processor's estimate of a reciprocal and two steps as in `falls_short`, is shorter than one (147 of 147
/// lines of our own, then 108 of 108 untouched ones; `EdgeDoubt::Just`).
fn thinner(way: (f64, f64), pen: f64) -> bool {
    if (pen as f32) < THIN as f32 {
        return true;
    }
    let (x, y) = (way.0 as f32, way.1 as f32);
    let l = (x * x + y * y).sqrt();
    let by = reciprocal(l);
    let (x, y) = ((x * by) as f64, (y * by) as f64);
    pen as f32 == THIN as f32 && l > 0.0 && x * x + y * y < 1.0
}

/// The bounds of a ring that is an upright rectangle.
fn upright_box(rings: &[Vec<(f64, f64)>]) -> Option<Box4> {
    let [ring] = rings else { return None };
    let mut points = ring.clone();
    points.dedup();
    if points.len() == 5 && points[0] == points[4] {
        points.pop();
    }
    let b = extent_of(rings);
    let turns = |i: usize| (points[i].0 == points[(i + 1) % 4].0) != (points[i].1 == points[(i + 1) % 4].1);
    (points.len() == 4 && (0..4).all(turns) && points.iter().all(|p| (p.0 == b.0 || p.0 == b.2) && (p.1 == b.1 || p.1 == b.3))).then_some(b)
}

/// The rings of a clip path of one plain path, and whether its rule is even-odd.
fn clip_rings(clip: &usvg::ClipPath, group: usvg::Transform, at: &dyn Fn(f64, f64) -> (f64, f64)) -> Result<(Vec<Vec<(f64, f64)>>, bool), String> {
    let (None, [usvg::Node::Path(p)]) = (clip.clip_path(), clip.root().children()) else { return Err("an SVG clip path of more than one path".into()) };
    let t = settled(group.pre_concat(clip.transform()).pre_concat(p.abs_transform()));
    let map = |q: usvg::tiny_skia_path::Point| {
        let (x, y) = (q.x as f64, q.y as f64);
        at(t.sx as f64 * x + t.kx as f64 * y + t.tx as f64, t.ky as f64 * x + t.sy as f64 * y + t.ty as f64)
    };
    Ok((rings(p.data(), &map, false), p.fill().is_some_and(|f| f.rule() == usvg::FillRule::EvenOdd)))
}

/// A path's own units to the canvas.
type Map<'a> = dyn Fn(usvg::tiny_skia_path::Point) -> (f64, f64) + 'a;

/// The segments of a curve that stands for itself.
const FINE: usize = 64;

/// The ids of an SVG's shapes that are not paths, `<rect>`s true, with their boxes in double precision, which usvg reads them out
/// of; and of its gradients in user space.
struct Marks {
    shapes: HashMap<String, (bool, Option<Box4>)>,
    /// The boxes of its `<path>`s' curves, likewise.
    outlines: HashMap<String, Box4>,
    /// Its `<path>`s, likewise.
    written: HashMap<String, Vec<Piece>>,
    /// How far each `<line>` and `<path>` of one line alone goes across and down, likewise.
    ways: HashMap<String, (f64, f64)>,
    placed: HashSet<String>,
    /// The colours that stand for a Display P3 one, which usvg doesn't read and paints black, and that one.
    wide: HashMap<[u8; 3], [f64; 3]>,
}

impl Marks {
    /// A plain paint's own colour where the SVG gives it in Display P3.
    fn wide_of(&self, paint: &usvg::Paint) -> Option<[f64; 3]> {
        let usvg::Paint::Color(c) = paint else { return None };
        self.wide.get(&[c.red, c.green, c.blue]).copied()
    }
}

/// CSS's functions that give a colour and that usvg doesn't read: it fills black, and leaves a stroke out.
const UNREAD: [&str; 11] = ["color", "color-mix", "device-cmyk", "env", "hwb", "lab", "lch", "light-dark", "oklab", "oklch", "var"];

/// The components of `color(display-p3 r g b)`: three numbers, in the one spelling that was measured.
fn p3_components(colour: &str) -> Option<[f64; 3]> {
    let inner = colour.strip_prefix("color(display-p3")?.strip_suffix(')')?;
    let c: Vec<f64> = inner.split_whitespace().map(|v| v.parse().ok().filter(|v: &f64| v.is_finite())).collect::<Option<_>>()?;
    <[f64; 3]>::try_from(c).ok().filter(|_| inner.starts_with(|c: char| c.is_ascii_whitespace()))
}

/// The first colour an SVG's text gives by a function that isn't read, whatever its capitals: any of `UNREAD` but a Display P3
/// one of three numbers. Drawn, it would be black.
pub fn unread_colour(data: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(data).ok()?;
    let lower = text.to_ascii_lowercase();
    lower.match_indices('(').find_map(|(open, _)| {
        let name = lower.as_bytes()[..open].iter().rposition(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))).map_or(0, |k| k + 1);
        let end = lower[open..].find(')').map_or(text.len(), |e| open + e + 1);
        let colour = &text[name..end];
        (UNREAD.contains(&&lower[name..open]) && p3_components(colour).is_none()).then_some(colour)
    })
}

/// An SVG's text with each `color(display-p3 r g b)` in it replaced by what `with` makes of its components.
fn without_p3(text: &str, mut with: impl FnMut([f64; 3]) -> [u8; 3]) -> Option<String> {
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(i) = rest.find("color(display-p3") {
        let end = i + rest[i..].find(')')? + 1;
        let [r, g, b] = with(p3_components(&rest[i..end])?);
        out.push_str(&rest[..i]);
        out.push_str(&format!("#{r:02x}{g:02x}{b:02x}"));
        rest = &rest[end..];
    }
    out.push_str(rest);
    Some(out)
}

/// An SVG with its Display P3 colours made sRGB's nearest, for a drawing in sRGB.
pub fn in_srgb(data: &[u8]) -> Result<Vec<u8>, String> {
    if let Some(colour) = unread_colour(data) {
        return Err(format!("the colour {colour:?} is not supported by this actool"));
    }
    let near = |c| crate::glass::p3_in_srgb(c).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    Ok(std::str::from_utf8(data).ok().and_then(|t| without_p3(t, near)).map_or_else(|| data.to_vec(), String::into_bytes))
}

/// Whether a gradient of an SVG has a stop in Display P3: drawn close to Xcode's, not exactly.
pub fn has_p3_stops(data: &[u8]) -> bool {
    parse(data).is_ok_and(|(tree, marks)| !marks.wide.is_empty() && colours(tree.root()).1.iter().any(|c| marks.wide.contains_key(c)))
}

/// Whether an SVG paints anything in Display P3.
pub fn has_p3(data: &[u8]) -> bool {
    parse(data).is_ok_and(|(tree, marks)| {
        let (plain, stops) = colours(tree.root());
        marks.wide.keys().any(|c| plain.contains(c) || stops.contains(c))
    })
}

/// The Display P3 colours an SVG's shapes are painted in, but for its gradients' stops.
pub fn p3_plain(data: &[u8]) -> Vec<[f64; 3]> {
    parse(data).map_or_else(|_| Vec::new(), |(tree, marks)| colours(tree.root()).0.iter().filter_map(|c| marks.wide.get(c).copied()).collect())
}

/// The plain colours a tree's paths are painted in, and those of its gradients' stops.
fn colours(group: &usvg::Group) -> (HashSet<[u8; 3]>, HashSet<[u8; 3]>) {
    let own = |c: usvg::Color| [c.red, c.green, c.blue];
    let (mut plain, mut stops) = (HashSet::new(), HashSet::new());
    for node in group.children() {
        match node {
            usvg::Node::Group(g) => {
                let (p, s) = colours(g);
                plain.extend(p);
                stops.extend(s);
            }
            usvg::Node::Path(p) => {
                for paint in p.fill().map(|f| f.paint()).into_iter().chain(p.stroke().map(|s| s.paint())) {
                    match paint {
                        usvg::Paint::Color(c) => _ = plain.insert(own(*c)),
                        usvg::Paint::LinearGradient(g) => stops.extend(g.stops().iter().map(|s| own(s.color()))),
                        usvg::Paint::RadialGradient(g) => stops.extend(g.stops().iter().map(|s| own(s.color()))),
                        usvg::Paint::Pattern(_) => {}
                    }
                }
            }
            _ => {}
        }
    }
    (plain, stops)
}

type Box4 = (f64, f64, f64, f64);

/// The box of a `<rect>`, `<circle>` or `<ellipse>` whose attributes are plain numbers.
fn exact_box(n: roxmltree::Node) -> Option<Box4> {
    let number = |name: &str| n.attribute(name).map_or(Some(0.0), |v| v.trim().parse::<f64>().ok());
    if n.tag_name().name() == "rect" {
        let (x, y) = (number("x")?, number("y")?);
        return Some((x, y, x + number("width")?, y + number("height")?));
    }
    let (rx, ry) = if n.tag_name().name() == "circle" { (number("r")?, number("r")?) } else { (number("rx")?, number("ry")?) };
    let (x, y) = (number("cx")?, number("cy")?);
    Some((x - rx, y - ry, x + rx, y + ry))
}

type Clips = [(Vec<Vec<(f64, f64)>>, bool)];

/// The document, and the ids of its `<rect>`s (true), `<circle>`s and `<ellipse>`s, those without one given one: usvg makes a
/// path of each, which only the id tells from a `<path>`.
///
/// usvg places a gradient's box itself, and leaves a gradient in user space its id.
fn parse(data: &[u8]) -> Result<(usvg::Tree, Marks), String> {
    let read = |data: &[u8]| usvg::Tree::from_data(data, &usvg::Options::default()).map_err(|e| e.to_string());
    let mut marks = Marks { shapes: HashMap::new(), outlines: HashMap::new(), written: HashMap::new(), ways: HashMap::new(), placed: HashSet::new(), wide: HashMap::new() };
    let Ok(text) = std::str::from_utf8(data) else { return Ok((read(data)?, marks)) };
    // a Display P3 colour goes through usvg as an sRGB one that the SVG doesn't have
    let mut own = None;
    if text.contains("color(display-p3") {
        let (plain, stops) = colours(read(data)?.root());
        let mut free = (1u32..1 << 24).map(|i| [(i >> 16) as u8, (i >> 8) as u8, i as u8]).filter(|c| !plain.contains(c) && !stops.contains(c));
        own = without_p3(text, |c| {
            let known = marks.wide.iter().find(|(_, w)| **w == c).map(|(k, _)| *k);
            known.or_else(|| free.next()).inspect(|k| _ = marks.wide.insert(*k, c)).unwrap_or([0; 3])
        });
        if own.is_none() {
            return Err("an SVG colour in Display P3 that isn't three numbers".into());
        }
    }
    let text = own.as_deref().unwrap_or(text);
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let Ok(doc) = roxmltree::Document::parse_with_options(text, options) else { return Ok((read(data)?, marks)) };
    let href = |n: roxmltree::Node| n.attributes().find(|a| a.name() == "href").and_then(|a| a.value().trim().strip_prefix('#').map(String::from));
    for n in doc.descendants().filter(|n| matches!(n.tag_name().name(), "linearGradient" | "radialGradient")) {
        // the units may be those of a gradient it refers to
        let mut at = Some(n);
        for _ in 0..16 {
            let Some(g) = at.filter(|g| g.attribute("gradientUnits").is_none()) else { break };
            at = href(g).and_then(|id| doc.descendants().find(|c| c.attribute("id") == Some(&id)));
        }
        if let (Some("userSpaceOnUse"), Some(id)) = (at.and_then(|g| g.attribute("gradientUnits")), n.attribute("id")) {
            marks.placed.insert(id.to_string());
        }
    }
    let (mut marked, mut end) = (String::with_capacity(text.len()), 0);
    for n in doc.descendants().filter(|n| matches!(n.tag_name().name(), "rect" | "circle" | "ellipse" | "line" | "path")) {
        // after the tag's name, prefix and all
        let start = n.range().start;
        let name = start + text[start..].find(|c: char| c.is_whitespace() || c == '/' || c == '>').unwrap_or(0);
        let id = match n.attribute("id") {
            Some(id) => id.to_string(),
            None if name == start => continue,
            None => {
                let id = format!("actool-primitive-{start}");
                marked.push_str(&text[end..name]);
                marked.push_str(&format!(" id=\"{id}\""));
                end = name;
                id
            }
        };
        if n.tag_name().name() == "line" {
            let at = |name| n.attribute(name).map_or(Some(0.0), |v| v.trim().parse::<f64>().ok());
            if let (Some(x1), Some(y1), Some(x2), Some(y2)) = (at("x1"), at("y1"), at("x2"), at("y2")) {
                marks.ways.insert(id, (x2 - x1, y2 - y1));
            }
            continue;
        }
        if n.tag_name().name() != "path" {
            marks.shapes.insert(id, (n.tag_name().name() == "rect", exact_box(n)));
            continue;
        }
        let Some((d, (pieces, arcs))) = n.attribute_node("d").and_then(|d| Some((d, pieces(d.value())?))) else { continue };
        if let [Piece::Move(a), Piece::Line(b)] = pieces[..] {
            marks.ways.insert(id.clone(), (b.0 - a.0, b.1 - a.1));
        }
        // one of straight lines alone is as its corners in single precision have it (`lone_rectangles`)
        if pieces.iter().any(|p| matches!(p, Piece::Cubic(_) | Piece::Quadratic(_))) {
            marks.outlines.extend(exact_outline(&pieces).map(|b| (id.clone(), b)));
        }
        if arcs {
            let range = d.range_value();
            marked.push_str(&text[end..range.start]);
            marked.push_str(&written(&pieces));
            end = range.end;
        }
        marks.written.insert(id, pieces);
    }
    marked.push_str(&text[end..]);
    Ok((read(marked.as_bytes())?, marks))
}

/// A piece of a path in its own units, or on the canvas, whole coordinates.
#[derive(Clone)]
pub enum Piece {
    Move((f64, f64)),
    Line((f64, f64)),
    Cubic([(f64, f64); 3]),
    Quadratic([(f64, f64); 2]),
    Close,
}

/// A path's data read in double precision, its arcs made curves as Xcode makes them: one for each quarter turn from where the arc
/// starts, then one for the rest. And whether it has any.
fn pieces(data: &str) -> Option<(Vec<Piece>, bool)> {
    use svgtypes::PathSegment::*;
    let segments = svgtypes::PathParser::from(data).collect::<Result<Vec<_>, _>>().ok()?;
    let arcs = segments.iter().any(|s| matches!(s, EllipticalArc { .. }));
    let mut out = Vec::with_capacity(segments.len());
    let (mut at, mut start) = ((0.0, 0.0), (0.0, 0.0));
    // the last segment's control point, for a smooth one to reflect: a curve's, then a quadratic's
    let (mut cubic, mut quadratic) = (None, None);
    for s in segments {
        let from = |abs: bool, x: f64, y: f64| if abs { (x, y) } else { (at.0 + x, at.1 + y) };
        let mirror = |c: Option<(f64, f64)>| c.map_or(at, |c| (2.0 * at.0 - c.0, 2.0 * at.1 - c.1));
        let (mut c, mut q) = (None, None);
        let to = match s {
            MoveTo { abs, x, y } => {
                start = from(abs, x, y);
                out.push(Piece::Move(start));
                start
            }
            LineTo { abs, x, y } => from(abs, x, y),
            HorizontalLineTo { abs, x } => (from(abs, x, 0.0).0, at.1),
            VerticalLineTo { abs, y } => (at.0, from(abs, 0.0, y).1),
            CurveTo { abs, x1, y1, x2, y2, x, y } => {
                c = Some(from(abs, x2, y2));
                out.push(Piece::Cubic([from(abs, x1, y1), from(abs, x2, y2), from(abs, x, y)]));
                from(abs, x, y)
            }
            SmoothCurveTo { abs, x2, y2, x, y } => {
                c = Some(from(abs, x2, y2));
                out.push(Piece::Cubic([mirror(cubic), from(abs, x2, y2), from(abs, x, y)]));
                from(abs, x, y)
            }
            Quadratic { abs, x1, y1, x, y } => {
                q = Some(from(abs, x1, y1));
                out.push(Piece::Quadratic([from(abs, x1, y1), from(abs, x, y)]));
                from(abs, x, y)
            }
            SmoothQuadratic { abs, x, y } => {
                q = Some(mirror(quadratic));
                out.push(Piece::Quadratic([mirror(quadratic), from(abs, x, y)]));
                from(abs, x, y)
            }
            EllipticalArc { abs, rx, ry, x_axis_rotation, large_arc, sweep, x, y } => {
                let p = from(abs, x, y);
                match arc(at, p, (rx.abs(), ry.abs()), x_axis_rotation.to_radians(), large_arc, sweep) {
                    Some(curves) => out.extend(curves.into_iter().map(Piece::Cubic)),
                    None => out.push(Piece::Line(p)),
                }
                p
            }
            ClosePath { .. } => {
                out.push(Piece::Close);
                start
            }
        };
        if matches!(s, LineTo { .. } | HorizontalLineTo { .. } | VerticalLineTo { .. }) {
            out.push(Piece::Line(to));
        }
        (at, cubic, quadratic) = (to, c, q);
    }
    Some((out, arcs))
}

impl Piece {
    fn map(self, on: &dyn Fn((f64, f64)) -> (f64, f64)) -> Piece {
        match self {
            Piece::Move(a) => Piece::Move(on(a)),
            Piece::Line(a) => Piece::Line(on(a)),
            Piece::Cubic(c) => Piece::Cubic(c.map(on)),
            Piece::Quadratic(c) => Piece::Quadratic(c.map(on)),
            Piece::Close => Piece::Close,
        }
    }
}

/// The pieces of a path of usvg's, as its data has them, in double precision, where it is that data's: two paths may have the same id.
fn as_written(path: &usvg::tiny_skia_path::Path, data: Option<&Vec<Piece>>) -> Vec<Piece> {
    let read = pieces_of(path);
    let near = |a: &(f64, f64), b: &(f64, f64)| (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3;
    let same = |a: &Piece, b: &Piece| match (a, b) {
        (Piece::Move(a), Piece::Move(b)) | (Piece::Line(a), Piece::Line(b)) => near(a, b),
        (Piece::Cubic(a), Piece::Cubic(b)) => a.iter().zip(b).all(|(a, b)| near(a, b)),
        (Piece::Quadratic(a), Piece::Quadratic(b)) => a.iter().zip(b).all(|(a, b)| near(a, b)),
        (Piece::Close, Piece::Close) => true,
        _ => false,
    };
    data.filter(|d| d.len() == read.len() && d.iter().zip(&read).all(|(a, b)| same(a, b))).cloned().unwrap_or(read)
}

/// The pieces of a path of usvg's.
fn pieces_of(path: &usvg::tiny_skia_path::Path) -> Vec<Piece> {
    use usvg::tiny_skia_path::PathSegment::*;
    let on = |p: usvg::tiny_skia_path::Point| (p.x as f64, p.y as f64);
    path.segments().map(|s| match s {
        MoveTo(a) => Piece::Move(on(a)),
        LineTo(a) => Piece::Line(on(a)),
        QuadTo(b, a) => Piece::Quadratic([b, a].map(on)),
        CubicTo(b, c, a) => Piece::Cubic([b, c, a].map(on)),
        Close => Piece::Close,
    }).collect()
}

/// A path's data written out again.
fn written(pieces: &[Piece]) -> String {
    let points = |letter: &str, p: &[(f64, f64)]| format!("{letter}{}", p.iter().map(|p| format!("{} {}", p.0, p.1)).collect::<Vec<_>>().join(" "));
    pieces.iter().map(|p| match p {
        Piece::Move(p) => points("M", &[*p]),
        Piece::Line(p) => points("L", &[*p]),
        Piece::Cubic(p) => points("C", p),
        Piece::Quadratic(p) => points("Q", p),
        Piece::Close => "Z".into(),
    }).collect()
}

/// The bounds of a path's curves themselves: those of its points and of where its curves turn back. An arc that ends at 128 can pass
/// it by a few millionths of a pixel, which starts the layer's image a pixel sooner, and the noise in its gradient with it.
fn exact_outline(pieces: &[Piece]) -> Option<Box4> {
    let (mut on, mut last, mut start) = (Vec::new(), (0.0, 0.0), (0.0, 0.0));
    for p in pieces {
        match p {
            Piece::Move(a) => {
                start = *a;
                last = *a;
                continue;
            }
            Piece::Line(a) => on.extend([last, *a]),
            Piece::Cubic([b, c, a]) => extremes([last, *b, *c, *a], &mut on),
            Piece::Quadratic([b, a]) => extremes(raised(last, *b, *a), &mut on),
            Piece::Close => {}
        }
        last = on.last().copied().filter(|_| !matches!(p, Piece::Close)).unwrap_or(start);
    }
    (!on.is_empty()).then(|| extent_of(&[on]))
}

/// A quadratic as a cubic.
fn raised(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> [(f64, f64); 4] {
    let third = |p: (f64, f64)| (p.0 + 2.0 / 3.0 * (b.0 - p.0), p.1 + 2.0 / 3.0 * (b.1 - p.1));
    [a, third(a), third(c), c]
}

/// A cubic's ends and the points where it turns back in x or in y, its own end last.
fn extremes(curve: [(f64, f64); 4], on: &mut Vec<(f64, f64)>) {
    on.push(curve[0]);
    for [p, q, r, s] in [curve.map(|p| p.0), curve.map(|p| p.1)] {
        // its slope over three: a t t + 2 b t + c
        let (a, b, c) = (s - p + 3.0 * (q - r), p - 2.0 * q + r, q - p);
        let far = -(b + (b * b - a * c).max(0.0).sqrt().copysign(b));
        for t in [far / a, c / far] {
            if t > 0.0 && t < 1.0 {
                let m = 1.0 - t;
                let at = |v: [f64; 4]| m * m * m * v[0] + 3.0 * m * m * t * v[1] + 3.0 * m * t * t * v[2] + t * t * t * v[3];
                on.push((at(curve.map(|p| p.0)), at(curve.map(|p| p.1))));
            }
        }
    }
    on.push(curve[3]);
}

/// The curves of an SVG arc, each by its two control points and its end; None where it is a line.
fn arc(from: (f64, f64), to: (f64, f64), (rx, ry): (f64, f64), turned: f64, large: bool, sweep: bool) -> Option<Vec<[(f64, f64); 3]>> {
    if from == to {
        return Some(Vec::new());
    }
    if rx == 0.0 || ry == 0.0 {
        return None;
    }
    // the SVG recommendation's way from the ends to the centre (F.6.5)
    let (sin, cos) = turned.sin_cos();
    let (dx, dy) = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    let (x, y) = (cos * dx + sin * dy, cos * dy - sin * dx);
    let grow = ((x / rx).powi(2) + (y / ry).powi(2)).sqrt().max(1.0);
    let (rx, ry) = (rx * grow, ry * grow);
    let (a, b) = ((rx * y).powi(2) + (ry * x).powi(2), (rx * ry).powi(2));
    let k = ((b - a).max(0.0) / a).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let (cx, cy) = (k * rx * y / ry, -k * ry * x / rx);
    let centre = (cos * cx - sin * cy + (from.0 + to.0) / 2.0, sin * cx + cos * cy + (from.1 + to.1) / 2.0);
    let first = ((y - cy) / ry).atan2((x - cx) / rx);
    let last = ((-y - cy) / ry).atan2((-x - cx) / rx);
    let quarter = std::f64::consts::FRAC_PI_2;
    let turn = (last - first).rem_euclid(4.0 * quarter) - if sweep { 0.0 } else { 4.0 * quarter };
    let at = |x: f64, y: f64| (centre.0 + cos * rx * x - sin * ry * y, centre.1 + sin * rx * x + cos * ry * y);
    let n = (turn.abs() / quarter - 1e-6).ceil().max(1.0) as usize;
    let place = |i: usize| first + if i == n { turn } else { quarter.copysign(turn) * i as f64 };
    let mut out: Vec<[(f64, f64); 3]> = (0..n)
        .map(|i| {
            let (t, u) = (place(i), place(i + 1));
            let h = 4.0 / 3.0 * ((u - t) / 4.0).tan();
            [at(t.cos() - h * t.sin(), t.sin() + h * t.cos()), at(u.cos() + h * u.sin(), u.sin() - h * u.cos()), at(u.cos(), u.sin())]
        })
        .collect();
    out.last_mut()?[2] = to;
    Some(out)
}

/// A circle or an ellipse by its bounds, as Xcode draws its stroke: four curves from three o'clock, clockwise.
fn oval(b: usvg::tiny_skia_path::Rect) -> Option<usvg::tiny_skia_path::Path> {
    let mut path = usvg::tiny_skia_path::PathBuilder::new();
    let (cx, cy, rx, ry) = ((b.left() + b.right()) / 2.0, (b.top() + b.bottom()) / 2.0, b.width() / 2.0, b.height() / 2.0);
    const K: f32 = 0.552_284_8;
    let at = |x: f32, y: f32| (cx + x * rx, cy + y * ry);
    path.move_to(b.right(), cy);
    for (x, y) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0f32)] {
        // from (x, y) a quarter on, to (-y, x)
        let (a, c, p) = (at(x - K * y, y + K * x), at(-y + K * x, x + K * y), at(-y, x));
        path.cubic_to(a.0, a.1, c.0, c.1, p.0, p.1);
    }
    path.close();
    path.finish()
}

/// A rectangle with round corners as Xcode draws its stroke: one curve a corner. usvg makes two of some, for a rounding error past the
/// quarter turn, and chords in other places (four of 71).
fn rounded(p: &Primitive) -> Option<usvg::tiny_skia_path::Path> {
    let Shape::Box { centre: c, half: h, corner: Some((rx, ry)) } = p.shape else { return None };
    let mut path = usvg::tiny_skia_path::PathBuilder::new();
    const K: f64 = 0.552_284_749_830_793_4;
    // a corner by the way into it and the way out, from the top side clockwise
    let at = |x: f64, y: f64| ((c.0 + x) as f32, (c.1 + y) as f32);
    let (a, b) = at(rx - h.0, -h.1);
    path.move_to(a, b);
    for (i, (sx, sy)) in [(1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0f64)].into_iter().enumerate() {
        let on = |u: f64, v: f64| at(sx * (h.0 - rx * u), sy * (h.1 - ry * v));
        // where the corner's curve is u of its radii from the sides
        let (from, p, q, to) = if i % 2 == 0 { (on(1.0, 0.0), on(1.0 - K, 0.0), on(0.0, 1.0 - K), on(0.0, 1.0)) } else { (on(0.0, 1.0), on(0.0, 1.0 - K), on(1.0 - K, 0.0), on(1.0, 0.0)) };
        if path.last_point().is_none_or(|l| (l.x - from.0).abs().max((l.y - from.1).abs()) > 1e-4) {
            path.line_to(from.0, from.1);
        }
        path.cubic_to(p.0, p.1, q.0, q.1, to.0, to.1);
    }
    path.close();
    path.finish()
}

/// A transform without the rounding error usvg leaves in its translation where it centres a view box in the size (240 less 100 times
/// 2.4 in single precision): it would put an edge on a whole pixel just before it, and the raster a pixel early.
fn settled(t: usvg::Transform) -> usvg::Transform {
    let rest = |v: f32| if v.abs() < 5e-5 { 0.0 } else { v };
    usvg::Transform { tx: rest(t.tx), ty: rest(t.ty), ..t }
}

/// What reading an SVG needs at every group.
struct Reading<'a> {
    /// The SVG's user units to the canvas.
    at: &'a dyn Fn(f64, f64) -> (f64, f64),
    /// Read for `svg_shapes`.
    shapes: bool,
    /// Read for `svg_in_a_fill`.
    one_fill: bool,
    marks: Marks,
}

/// The primitive a marked element's path is, `map` taking its units to the canvas.
fn primitive(path: &usvg::tiny_skia_path::Path, rect: bool, map: &Map) -> Option<Primitive> {
    use usvg::tiny_skia_path::PathSegment::*;
    let b = path.bounds();
    let (left, top, w, h) = (b.left() as f64, b.top() as f64, b.width() as f64, b.height() as f64);
    let start = path.segments().next();
    let reaches = b.right() - b.width() * 1e-4;
    let curve = path.segments().find_map(|s| match s {
        QuadTo(_, p) | CubicTo(_, _, p) if p.x >= reaches => Some(p),
        _ => None,
    });
    // a rounded rectangle starts where its top left corner ends, and its top right one ends where its curves, one or more, first
    // reach the right side
    let corner = match (rect, start, curve) {
        (false, ..) => None,
        (true, Some(MoveTo(a)), Some(p)) => Some((a.x as f64 - left, p.y as f64 - top)),
        _ => Some((0.0, 0.0)),
    };
    // a rectangle too thin is drawn as a path, by area
    if rect && is_thin(b, map) {
        return None;
    }
    let inverse = inverse(&|x, y| map(usvg::tiny_skia_path::Point::from_xy(x as f32, y as f32)))?;
    // a rectangle turned off the axes is drawn as a path (Applications' cards: its edges are the paths' above)
    let turned = inverse[1].hypot(inverse[2]) > 1e-6 && inverse[0].hypot(inverse[3]) > 1e-6;
    (!rect || !turned).then_some(Primitive { inverse, shape: Shape::Box { centre: (left + w / 2.0, top + h / 2.0), half: (w / 2.0, h / 2.0), corner }, pen: None })
}

/// The pixels a curve's end that isn't square to its last chord has to narrow the pen by for that to show (between 0.0086 and 0.0104).
const BENT: f64 = 0.009;

/// The drawn pixels a rectangle's thinner side needs for it to be an analytic shape (between 2.34 and 2.58).
const THIN: f64 = 2.5;

/// Whether a rectangle is thinner than `THIN` as drawn.
fn is_thin(b: usvg::tiny_skia_path::Rect, map: &Map) -> bool {
    let at = |x: f32, y: f32| map(usvg::tiny_skia_path::Point::from_xy(x, y));
    let (o, x, y) = (at(b.left(), b.top()), at(b.right(), b.top()), at(b.left(), b.bottom()));
    (x.0 - o.0).hypot(x.1 - o.1).min((y.0 - o.0).hypot(y.1 - o.1)) < THIN
}

/// Whether a path is one closed line.
fn closed(path: &usvg::tiny_skia_path::Path) -> bool {
    path.segments().last() == Some(usvg::tiny_skia_path::PathSegment::Close)
}

/// Whether a path is one rectangle with its sides along the axes: Xcode draws one as it does a `<rect>`.
fn rectangle(path: &usvg::tiny_skia_path::Path) -> bool {
    use usvg::tiny_skia_path::PathSegment::*;
    let mut points = Vec::new();
    for (i, s) in path.segments().enumerate() {
        match s {
            MoveTo(p) if i == 0 => points.push(p),
            LineTo(p) => points.push(p),
            Close => {}
            _ => return false,
        }
    }
    if points.len() == 5 && points[0] == points[4] {
        points.pop();
    }
    let [a, b, c, d] = points[..] else { return false };
    (a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x) || (a.x == b.x && b.y == c.y && c.x == d.x && d.y == a.y)
}

/// A path in its own space, its curves made chords as they are at a canvas's scale of `k` to one.
fn flattened(path: &usvg::tiny_skia_path::Path, k: f64, split: Split) -> Vec<Vec<(f64, f64)>> {
    let own = |(x, y)| (x / k, y / k);
    chords(path, &|p| (p.x as f64 * k, p.y as f64 * k), split).into_iter().map(|l| l.into_iter().map(own).collect()).collect()
}

/// The lines a circle's or a square's stroke is drawn as where it isn't one of its own.
fn ring(p: &Primitive, k: f64) -> Option<Shape> {
    let Primitive { shape: Shape::Box { centre: (x, y), half: (w, h), corner }, pen: Some(pen), .. } = p else { return None };
    let around = usvg::tiny_skia_path::Rect::from_ltrb((x - w) as f32, (y - h) as f32, (x + w) as f32, (y + h) as f32)?;
    let (path, pointed) = match corner {
        None => (oval(around)?, false),
        Some((a, b)) if *a > 0.0 && *b > 0.0 => (rounded(p)?, false),
        Some(_) => (usvg::tiny_skia_path::PathBuilder::from_rect(around), true),
    };
    let line = |l: Vec<(f64, f64)>| (l.clone(), extent_of(std::slice::from_ref(&l)), None, vec![pointed; l.len()]);
    let lines = flattened(&path, k, Split::Stroke(stroke_tolerance(*pen))).into_iter().map(line).collect();
    let joint = if pointed { Joint::Miter(4.0) } else { Joint::Round };
    Some(Shape::Lines { lines, end: End::Flat(0.0), joint, ramp: Edge::Pixel, wider: 0.0 })
}

/// The primitive a path's stroke is: the distance to its centre line, or to each of its dashes. Its curves are flattened as Xcode does,
/// and dashes are cut from the chords. A flat end is cut square to the curve
/// at the path's own ends, dashed or not, and to its chord at a dash's others; a square one to its chord.
fn line(path: &usvg::tiny_skia_path::Path, stroke: &usvg::Stroke, map: &Map) -> Option<Primitive> {
    let inverse = inverse(&|x, y| map(usvg::tiny_skia_path::Point::from_xy(x as f32, y as f32)))?;
    // the path in its own space, its curves flattened at the canvas's scale but not turned
    let flat = |split: Split| flattened(path, scale(&inverse), split);
    let split = Split::Stroke(stroke_tolerance(stroke.width().get() as f64));
    let dashes = match &stroke.to_tiny_skia().dash {
        Some(d) => {
            let mut flattened = usvg::tiny_skia_path::PathBuilder::new();
            for line in flat(split) {
                for (i, (x, y)) in line.iter().map(|p| (p.0 as f32, p.1 as f32)).enumerate() {
                    if i == 0 { flattened.move_to(x, y) } else { flattened.line_to(x, y) }
                }
            }
            Some(flattened.finish()?.dash(d, 1.0)?)
        }
        None => None,
    };
    let end = match stroke.linecap() {
        usvg::LineCap::Round => End::Round,
        usvg::LineCap::Butt => End::Flat(0.0),
        usvg::LineCap::Square => End::Flat(0.5),
    };
    let joint = match stroke.linejoin() {
        usvg::LineJoin::Round => Joint::Round,
        usvg::LineJoin::Bevel => Joint::Bevel,
        _ => Joint::Miter(stroke.miterlimit().get() as f64),
    };
    let of = |p: &usvg::tiny_skia_path::Path| chords(p, &|p| (p.x as f64, p.y as f64), Split::Fine);
    let centre = flat(split);
    let ramp = dashes.is_some() || centre.len() != 1 || centre[0].len() != 2 || inverse[1].hypot(inverse[2]) > 1e-6;
    // the curve's own ends, and the directions there
    let ends: Vec<_> = if end == End::Flat(0.0) { centre.iter().map(|l| [l[0], l[l.len() - 1]]).zip(tangents(path)).collect() } else { Vec::new() };
    let turns = corners(path);
    let lines = dashes.as_ref().map_or(centre, of).into_iter().map(|l| {
        let bounds = extent_of(std::slice::from_ref(&l));
        let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1) < 1e-3;
        let (first, last) = (l[0], l[l.len() - 1]);
        let of = |i: usize, at: (f64, f64)| ends.iter().find(|(e, _)| near(e[i], at)).map(|(_, t)| t[i]);
        let cut = match (of(0, first), of(1, last)) {
            (None, None) => None,
            (s, e) => {
                let s = s.or_else(|| l[1..].iter().find_map(|q| unit(first, *q)));
                let e = e.or_else(|| l.iter().rev().find_map(|q| unit(*q, last)));
                s.zip(e).map(|(s, e)| [s, e])
            }
        };
        let own = l.iter().map(|p| turns.iter().any(|c| near(*c, *p))).collect();
        (l, bounds, cut, own)
    }).collect();
    let ramp = if ramp { Edge::Pixel } else { Edge::Block };
    let shape = Shape::Lines { lines, end, joint, ramp, wider: 0.0 };
    Some(Primitive { inverse, shape, pen: Some(stroke.width().get() as f64) })
}

/// The directions each of a path's lines starts and ends in.
fn tangents(path: &usvg::tiny_skia_path::Path) -> Vec<[(f64, f64); 2]> {
    use usvg::tiny_skia_path::PathSegment::*;
    let (mut lines, mut cur) = (Vec::new(), Vec::new());
    for s in path.segments() {
        match s {
            MoveTo(a) => {
                lines.push(std::mem::take(&mut cur));
                cur.push(a);
            }
            LineTo(a) => cur.push(a),
            QuadTo(b, a) => cur.extend([b, a]),
            CubicTo(b, c, a) => cur.extend([b, c, a]),
            Close => {
                cur.extend(cur.first().copied());
                lines.push(std::mem::take(&mut cur));
            }
        }
    }
    lines.push(cur);
    let of = |l: Vec<usvg::tiny_skia_path::Point>| {
        let p: Vec<(f64, f64)> = l.iter().map(|q| (q.x as f64, q.y as f64)).collect();
        let first = p[1..].iter().find_map(|q| unit(p[0], *q)).unwrap_or_default();
        let last = p.iter().rev().find_map(|q| unit(*q, p[p.len() - 1])).unwrap_or_default();
        [first, last]
    };
    lines.into_iter().filter(|l| l.len() >= 2).map(of).collect()
}

/// A path's own points where the way it goes turns by `TURN` or more, its curves taken by the ways they start and end in.
fn corners(path: &usvg::tiny_skia_path::Path) -> Vec<(f64, f64)> {
    use usvg::tiny_skia_path::PathSegment::*;
    let p = |q: usvg::tiny_skia_path::Point| (q.x as f64, q.y as f64);
    let (mut out, mut lines, mut cur) = (Vec::new(), Vec::new(), Vec::<Vec<(f64, f64)>>::new());
    let mut last = (0.0, 0.0);
    for s in path.segments() {
        let piece = match s {
            MoveTo(a) => {
                lines.push((std::mem::take(&mut cur), false));
                last = p(a);
                cur.push(vec![last]);
                continue;
            }
            LineTo(a) => vec![last, p(a)],
            QuadTo(b, a) => vec![last, p(b), p(a)],
            CubicTo(b, c, a) => vec![last, p(b), p(c), p(a)],
            Close => {
                let Some(first) = cur.first().map(|f| f[0]) else { continue };
                cur.push(vec![last, first]);
                lines.push((std::mem::take(&mut cur), true));
                last = first;
                cur.push(vec![last]);
                continue;
            }
        };
        last = piece[piece.len() - 1];
        cur.push(piece);
    }
    lines.push((cur, false));
    for (line, closed) in lines {
        // the way each piece starts and ends in, those without a length left out
        let ways: Vec<_> = line.iter().filter_map(|c| Some((c[0], c[1..].iter().find_map(|q| unit(c[0], *q))?, c.iter().rev().find_map(|q| unit(*q, c[c.len() - 1]))?))).collect();
        let n = ways.len();
        for i in (if closed { 0 } else { 1 })..n {
            let ((_, _, u), (at, v, _)) = (ways[(i + n - 1) % n], ways[i]);
            if (u.0 * v.1 - u.1 * v.0).atan2(u.0 * v.0 + u.1 * v.1).abs() >= TURN {
                out.push(at);
            }
        }
    }
    out
}

/// What Xcode takes a stroke's map to scale by, given its inverse: its x term, so that turned 17 degrees it is cos 17 of the scale (not
/// measured turned further).
fn scale(m: &[f64; 6]) -> f64 {
    m[3].abs().max(m[1].abs()) / (m[0] * m[3] - m[1] * m[2]).abs()
}

/// The inverse of an affine map, read off three points.
fn inverse(map: &dyn Fn(f64, f64) -> (f64, f64)) -> Option<[f64; 6]> {
    let (o, ex, ey) = (map(0.0, 0.0), map(1000.0, 0.0), map(0.0, 1000.0));
    let (a, b, c, d) = ((ex.0 - o.0) / 1000.0, (ex.1 - o.1) / 1000.0, (ey.0 - o.0) / 1000.0, (ey.1 - o.1) / 1000.0);
    let det = a * d - b * c;
    let (ia, ib, ic, id) = (d / det, -b / det, -c / det, a / det);
    (det.abs() >= 1e-12).then(|| [ia, ib, ic, id, -(ia * o.0 + ic * o.1), -(ib * o.0 + id * o.1)])
}

/// Whether a group draws one fill or one stroke and nothing else.
fn alone(group: &usvg::Group) -> bool {
    match group.children() {
        [usvg::Node::Path(p)] => p.fill().is_some() != p.stroke().is_some(),
        [usvg::Node::Group(g)] => alone(g),
        _ => false,
    }
}

fn collect(group: &usvg::Group, reading: &Reading, clips: &Clips, opacity: f64, out: &mut Vec<Polygon>) -> Result<(), String> {
    if group.mask().is_some() || !group.filters().is_empty() || group.blend_mode() != usvg::BlendMode::Normal {
        return Err("an SVG group with a mask, a filter or a blend mode".into());
    }
    let opacity = match group.opacity().get() as f64 {
        1.0 => opacity,
        // of one shape it is its paint's; one of several is drawn over what is below as a whole
        own if alone(group) => opacity * own,
        _ => return Err("an SVG group of several shapes with opacity".into()),
    };
    let at = reading.at;
    let mut clips = clips.to_vec();
    if let Some(clip) = group.clip_path() {
        clips.push(clip_rings(clip, group.abs_transform(), at)?);
    }
    for node in group.children() {
        match node {
            usvg::Node::Group(g) => collect(g, reading, &clips, opacity, out)?,
            usvg::Node::Path(p) if !p.is_visible() => {}
            usvg::Node::Path(p) => {
                if p.paint_order() != usvg::PaintOrder::FillAndStroke {
                    return Err("an SVG path painting its stroke first".into());
                }
                let t = settled(p.abs_transform());
                let map = |q: usvg::tiny_skia_path::Point| {
                    let (x, y) = (q.x as f64, q.y as f64);
                    at(t.sx as f64 * x + t.kx as f64 * y + t.tx as f64, t.ky as f64 * x + t.sy as f64 * y + t.ty as f64)
                };
                let mark = reading.marks.shapes.get(p.id());
                let shape = mark.and_then(|m| primitive(p.data(), m.0, &map));
                // its box, where it is upright: the outline's, taken in single precision, may be a rounding error off
                let place = |b: Box4, pen: f64| {
                    let on = |x: f64, y: f64| at(t.sx as f64 * x + t.tx as f64, t.sy as f64 * y + t.ty as f64);
                    Some(b).filter(|b| t.kx == 0.0 && t.ky == 0.0 && b.0 < b.2 && b.1 < b.3).map(|b| extent_of(&[vec![on(b.0 - pen, b.1 - pen), on(b.2 + pen, b.3 + pen)]]))
                };
                let upright = |pen: f64| mark.and_then(|m| m.1).and_then(|b| place(b, pen));
                // a polygon of a path, its paint aside: a primitive's rings are its shape for all but coverage
                let polygon = |path: &usvg::tiny_skia_path::Path, even_odd, primitive: Option<Primitive>| {
                    let fine = rings(path, &map, true);
                    let reach = curved(path, &map);
                    let points = extent_of(&[path.points().iter().map(|p| map(*p)).collect()]);
                    // a filled path's points as written, not as usvg rounds them
                    let whole = (primitive.is_none() && std::ptr::eq(path, p.data())).then(|| {
                        let on = |q: (f64, f64)| at(t.sx as f64 * q.0 + t.kx as f64 * q.1 + t.tx as f64, t.ky as f64 * q.0 + t.sy as f64 * q.1 + t.ty as f64);
                        std::sync::Arc::new(as_written(path, reading.marks.written.get(p.id())).into_iter().map(|p| p.map(&on)).collect::<Vec<_>>())
                    });
                    let rings = if primitive.is_some() { fine } else { rings(path, &map, false) };
                    Polygon { colour: [0.0; 3], rings, even_odd, gradient: None, opacity: 1.0, clips: clips.clone(), reach: Some(reach), points: Some(points), primitive, within: None, cut: None, from: None, wide: None, past: false, even: false, faint: 1.0, about: None, outline: None, way: None, place: None, veil: None, blend: 0, layer: 0, path: whole, picture: None }
                };
                let even_odd = |f: &usvg::Fill| f.rule() == usvg::FillRule::EvenOdd;
                // a stroke is drawn as the fill of its outline (tiny-skia's stroker, in user units), non-zero
                let stroke = |s: &usvg::Stroke| -> Result<Polygon, String> {
                    // a rounded rectangle's stroke is drawn along its curves, not from its corners' centres (one of 40 px about corners of
                    // 96: 867 pixels against 5,531)
                    let soft = |p: &Primitive| matches!(p.shape, Shape::Box { corner: Some((x, y)), .. } if x > 0.0 && y > 0.0);
                    // one as wide as it is high is drawn as the shape it is, an ellipse with two radii as its curves (58 of 58: 11,900 pixels up to
                    // 255 levels off as a shape of its own), a rectangle as four lines and a rounded one along its curves
                    let square = |p: &Primitive| matches!(p.shape, Shape::Box { half: (a, b), .. } if (a - b).abs() < 1e-3);
                    let own = shape.clone().filter(|p| s.dasharray().is_none() && square(p)).map(|p| Primitive { pen: Some(s.width().get() as f64), ..p });
                    let round = shape.as_ref().and_then(|s| match s.shape {
                        Shape::Box { corner: None, .. } => oval(p.data().bounds()),
                        _ if soft(s) => rounded(s),
                        _ => None,
                    });
                    // a path that is an upright rectangle, as filled ones are
                    let whole_path = || (shape.is_none() && s.dasharray().is_none() && s.linejoin() == usvg::LineJoin::Miter && closed(p.data()) && rectangle(p.data())).then(|| primitive(p.data(), true, &map)).flatten();
                    let drawn_path = whole_path().map(|r| Primitive { pen: Some(s.width().get() as f64), ..r });
                    let ring = own.or(drawn_path).or_else(|| line(round.as_ref().unwrap_or(p.data()), s, &map));
                    let outline = stroke_outline(p, s)?;
                    let corners = ring.iter().flat_map(Primitive::square_corners).map(|(x, y)| map(usvg::tiny_skia_path::Point::from_xy(x as f32, y as f32))).collect::<Vec<_>>();
                    let mut drawn = polygon(&outline, false, ring);
                    // and a whole one's, the pen's half further on each side
                    if s.dasharray().is_none() {
                        let half = s.width().get() as f64 / 2.0;
                        let lines = round_lines(p.data(), s).filter(|_| t.kx == 0.0 && t.ky == 0.0).map(|b| {
                            let place = |x: f64, y: f64| at(t.sx as f64 * x + t.tx as f64, t.sy as f64 * y + t.ty as f64);
                            extent_of(&[vec![place(b.0 - half, b.1 - half), place(b.2 + half, b.3 + half)]])
                        });
                        drawn.reach = upright(half).or(lines).or(drawn.reach);
                    }
                    if let (Some(r), false) = (&mut drawn.reach, corners.is_empty()) {
                        let c = extent_of(&[corners]);
                        *r = (r.0.min(c.0), r.1.min(c.1), r.2.max(c.2), r.3.max(c.3));
                    }
                    drawn.about = drawn.reach.zip(inverse(&|x, y| map(usvg::tiny_skia_path::Point::from_xy(x as f32, y as f32)))).map(|(r, m)| {
                        let (b, by) = (extent_of(&[p.data().points().iter().map(|q| map(*q)).collect()]), s.width().get() as f64 * scale(&m) / 2.0);
                        let b = (b.0 - by, b.1 - by, b.2 + by, b.3 + by);
                        // the outline is a rounding error off, and only points and square ends reach further
                        let further = s.linecap() == usvg::LineCap::Square || s.linejoin() == usvg::LineJoin::Miter && !self::corners(p.data()).is_empty();
                        if further { (r.0.min(b.0), r.1.min(b.1), r.2.max(b.2), r.3.max(b.3)) } else { b }
                    });
                    drawn.outline = outline_box(p.data(), s, &map);
                    drawn.way = reading.marks.ways.get(p.id()).copied();
                    let bounds = drawn.reach.map(pixels);
                    let whole = bounds.is_some_and(|b| [b.0, b.1, b.2, b.3].iter().all(|v| v.fract() == 0.0));
                    let upright = |l: &Line| l.0.windows(2).all(|w| w[0].0 == w[1].0 || w[0].1 == w[1].1);
                    let even = match drawn.primitive.as_ref().map(|p| &p.shape) {
                        Some(Shape::Box { corner: Some(_), .. }) => Some(false),
                        Some(Shape::Lines { ramp: Edge::Block, lines, .. }) => Some(whole && lines.iter().all(upright)),
                        _ => None,
                    };
                    drawn.even = even == Some(true);
                    drawn.past = even == Some(false);
                    // dashes have too many points to measure a field from their fine outlines
                    Ok(if s.dasharray().is_some() { Polygon { rings: rings(&outline, &map, false), ..drawn } } else { drawn })
                };
                // a path that is an upright rectangle is drawn as one, in the field's mask too
                let filled = || shape.clone().or_else(|| rectangle(p.data()).then(|| primitive(p.data(), true, &map)).flatten());
                let cornered = |f: Polygon| if t.kx == 0.0 && t.ky == 0.0 { f.clipped().cornered() } else { f };
                if reading.shapes {
                    out.push(cornered(polygon(p.data(), p.fill().is_some_and(even_odd), filled())));
                    if let Some(s) = p.stroke() {
                        out.push(stroke(s)?);
                    }
                    out.retain(|p| !p.rings.is_empty());
                    continue;
                }
                // a gradient's place, about the box of what it paints unless it is in user space
                let about = |outline: &usvg::tiny_skia_path::Path, whole: bool| {
                    let to = gradient_box(outline, whole, t);
                    move |q: usvg::tiny_skia_path::Point, id: &str| match to {
                        Some(to) if !reading.marks.placed.contains(id) => map(boxed(p, to, q)),
                        _ => map(q),
                    }
                };
                if let Some(fill) = p.fill() {
                    let own = |f: Polygon| Polygon { reach: upright(0.0).or_else(|| reading.marks.outlines.get(p.id()).and_then(|b| place(*b, 0.0))).or(f.reach), ..f };
                    let (colour, gradient) = paint(fill.paint(), &reading.marks.wide, &about(p.data(), mark.is_some()))?;
                    // one that thin has no round corners (of 135 of our own, 120 are Xcode's to a level with square ones only, none with round ones only)
                    let square = mark.filter(|m| m.0 && is_thin(p.data().bounds(), &map)).map(|_| usvg::tiny_skia_path::PathBuilder::from_rect(p.data().bounds()));
                    out.push(Polygon { colour, gradient, wide: reading.marks.wide_of(fill.paint()), opacity: opacity * fill.opacity().get() as f64, ..cornered(own(polygon(square.as_ref().unwrap_or(p.data()), even_odd(fill), filled()))) });
                }
                if let Some(s) = p.stroke() {
                    let (colour, gradient) = paint(s.paint(), &reading.marks.wide, &about(&stroke_outline(p, s)?, false))?;
                    // a gradient fills a stroke's outline, as any path, unless the layer's own fill paints it
                    let drawn = match filled_outline(dashed(p, s)?.as_ref().unwrap_or(p.data()), s) {
                        Some(o) if gradient.is_some() && !reading.one_fill => polygon(&o, false, None),
                        _ => stroke(s)?,
                    };
                    out.push(Polygon { colour, gradient, wide: reading.marks.wide_of(s.paint()), opacity: opacity * s.opacity().get() as f64, ..drawn });
                }
            }
            _ => return Err("an SVG element other than a path".into()),
        }
    }
    Ok(())
}

/// A stroke's bounds as the size of its layer's image is taken from them, dashes or not: where the pen's sides run, its square and round ends reach and its
/// round corners and points go; about a corner whose point is too long as far as the pen's half, and along a curve that far beyond it on every side,
/// at its ends too. (765 layers of our own; each of these left out puts some of them elsewhere.)
fn outline_box(path: &usvg::tiny_skia_path::Path, stroke: &usvg::Stroke, map: &Map) -> Option<Box4> {
    use usvg::tiny_skia_path::PathSegment::*;
    let half = stroke.width().get() as f64 / 2.0;
    let p = |q: usvg::tiny_skia_path::Point| (q.x as f64, q.y as f64);
    // the map's columns: how far one unit across and one down go
    let to = inverse(&|x, y| map(usvg::tiny_skia_path::Point::from_xy(x as f32, y as f32)))?;
    let det = to[0] * to[3] - to[1] * to[2];
    let (a, b, c, d) = (to[3] / det, -to[1] / det, -to[2] / det, to[0] / det);
    let (e, f) = (-(a * to[4] + c * to[5]), -(b * to[4] + d * to[5]));
    let on = |(x, y): (f64, f64)| (a * x + c * y + e, b * x + d * y + f);
    let mut all: Vec<(f64, f64)> = Vec::new();
    let about = |q: (f64, f64), all: &mut Vec<(f64, f64)>| {
        let (q, by) = (on(q), (half * a.hypot(c), half * b.hypot(d)));
        all.extend([(q.0 - by.0, q.1 - by.1), (q.0 + by.0, q.1 + by.1)]);
    };
    // each line of the path: its pieces by the ways they start and end in, those without a length left out
    let (mut lines, mut cur, mut last, mut first) = (Vec::new(), Vec::new(), (0.0, 0.0), (0.0, 0.0));
    let piece = |points: &[(f64, f64)], cur: &mut Vec<_>, all: &mut Vec<_>| {
        let (from, end) = (points[0], points[points.len() - 1]);
        let (Some(u), Some(v)) = (points[1..].iter().find_map(|q| unit(from, *q)), points.iter().rev().find_map(|q| unit(*q, end))) else { return };
        if points.len() == 2 {
            let side = (-u.1 * half, u.0 * half);
            all.extend([from, end].iter().flat_map(|q| [on((q.0 + side.0, q.1 + side.1)), on((q.0 - side.0, q.1 - side.1))]));
        } else {
            let mut along = Vec::new();
            let four = if points.len() == 3 { raised(from, points[1], end) } else { [from, points[1], points[2], end] };
            extremes(four.map(on), &mut along);
            let by = (half * a.hypot(c), half * b.hypot(d));
            all.extend(along.iter().flat_map(|q| [(q.0 - by.0, q.1 - by.1), (q.0 + by.0, q.1 + by.1)]));
        }
        cur.push((from, u, end, v));
    };
    for s in path.segments() {
        match s {
            MoveTo(q) => {
                lines.push((std::mem::take(&mut cur), false));
                (last, first) = (p(q), p(q));
            }
            LineTo(q) => {
                piece(&[last, p(q)], &mut cur, &mut all);
                last = p(q);
            }
            QuadTo(q, r) => {
                piece(&[last, p(q), p(r)], &mut cur, &mut all);
                last = p(r);
            }
            CubicTo(q, r, t) => {
                piece(&[last, p(q), p(r), p(t)], &mut cur, &mut all);
                last = p(t);
            }
            Close => {
                piece(&[last, first], &mut cur, &mut all);
                lines.push((std::mem::take(&mut cur), true));
                last = first;
            }
        }
    }
    lines.push((cur, false));
    for (line, closed) in &lines {
        let n = line.len();
        for i in (if *closed { 0 } else { 1 })..n {
            let ((_, _, _, u), (at, v, _, _)) = (line[(i + n - 1) % n], line[i]);
            match stroke.linejoin() {
                usvg::LineJoin::Round => about(at, &mut all),
                usvg::LineJoin::Bevel => {}
                _ => {
                    let (out, cos) = ((u.0 - v.0, u.1 - v.1), ((1.0 + u.0 * v.0 + u.1 * v.1) / 2.0).max(0.0).sqrt());
                    let l = out.0.hypot(out.1);
                    if cos * stroke.miterlimit().get() as f64 >= 1.0 {
                        if l > 1e-9 {
                            all.push(on((at.0 + out.0 / l * half / cos, at.1 + out.1 / l * half / cos)));
                        }
                    } else {
                        about(at, &mut all);
                    }
                }
            }
        }
        let (Some(start), Some(end)) = (line.first().filter(|_| !closed), line.last()) else { continue };
        for (q, u) in [(start.0, (-start.1.0, -start.1.1)), (end.2, end.3)] {
            match stroke.linecap() {
                usvg::LineCap::Butt => {}
                usvg::LineCap::Round => about(q, &mut all),
                usvg::LineCap::Square => all.extend([1.0, -1.0].map(|s| on((q.0 + (u.0 - s * u.1) * half, q.1 + (u.1 + s * u.0) * half)))),
            }
        }
    }
    (!all.is_empty()).then(|| extent_of(&[all]))
}

/// The box of the points of a path of straight lines alone, where a round pen draws them with round ends and corners: it reaches half
/// its width further on each side, to the last digit.
fn round_lines(path: &usvg::tiny_skia_path::Path, stroke: &usvg::Stroke) -> Option<Box4> {
    use usvg::tiny_skia_path::PathSegment::*;
    let round = stroke.linecap() == usvg::LineCap::Round && stroke.linejoin() == usvg::LineJoin::Round;
    let straight = path.segments().all(|s| matches!(s, MoveTo(_) | LineTo(_) | Close));
    (round && straight).then(|| extent_of(&[path.points().iter().map(|p| (p.x as f64, p.y as f64)).collect()]))
}

/// The outline Core Graphics' public stroking call gives a path (`cgstroke`), which Xcode fills with a gradient where a stroke is
/// painted with one: 18 pixels of a curved 5-px stroke differ, against 3,104 for one drawn from its distance.
fn filled_outline(path: &usvg::tiny_skia_path::Path, stroke: &usvg::Stroke) -> Option<usvg::tiny_skia_path::Path> {
    use crate::cgraster::{Element, Point};
    use crate::cgstroke::{Cap, Join, Style};
    use usvg::tiny_skia_path::{PathBuilder, PathSegment};
    let to = |p: usvg::tiny_skia_path::Point| Point { x: p.x as f64, y: p.y as f64 };
    let mut cur = Point { x: 0.0, y: 0.0 };
    let elements: Vec<_> = path
        .segments()
        .map(|s| {
            let (e, p) = match s {
                PathSegment::MoveTo(p) => (Element::Move(to(p)), Some(p)),
                PathSegment::LineTo(p) => (Element::Line(to(p)), Some(p)),
                PathSegment::QuadTo(c, p) => {
                    let near = |a: Point, c: Point| Point { x: a.x + (c.x - a.x) * 2.0 / 3.0, y: a.y + (c.y - a.y) * 2.0 / 3.0 };
                    (Element::Cubic(near(cur, to(c)), near(to(p), to(c)), to(p)), Some(p))
                }
                PathSegment::CubicTo(a, b, p) => (Element::Cubic(to(a), to(b), to(p)), Some(p)),
                PathSegment::Close => (Element::Close, None),
            };
            cur = p.map_or(cur, to);
            e
        })
        .collect();
    let style = Style {
        join: match stroke.linejoin() {
            usvg::LineJoin::Round => Join::Round,
            usvg::LineJoin::Bevel => Join::Bevel,
            _ => Join::Miter,
        },
        cap: match stroke.linecap() {
            usvg::LineCap::Butt => Cap::Butt,
            usvg::LineCap::Round => Cap::Round,
            usvg::LineCap::Square => Cap::Square,
        },
        miter_limit: stroke.miterlimit().get() as f64,
    };
    let mut out = PathBuilder::new();
    let (outline, _) = crate::cgstroke::stroke(&elements, stroke.width().get() as f64, &style, false);
    let f = |p: Point| (p.x as f32, p.y as f32);
    for e in outline {
        match e {
            Element::Move(p) => out.move_to(f(p).0, f(p).1),
            Element::Line(p) => out.line_to(f(p).0, f(p).1),
            Element::Cubic(a, b, p) => out.cubic_to(f(a).0, f(a).1, f(b).0, f(b).1, f(p).0, f(p).1),
            Element::Quadratic(a, p) => out.quad_to(f(a).0, f(a).1, f(p).0, f(p).1),
            Element::Close => out.close(),
        }
    }
    out.finish()
}

/// A path cut into its stroke's dashes; None where it has none.
fn dashed(p: &usvg::Path, stroke: &usvg::Stroke) -> Result<Option<usvg::tiny_skia_path::Path>, String> {
    match &stroke.to_tiny_skia().dash {
        Some(d) => Ok(Some(p.data().dash(d, 1.0).ok_or("an SVG stroke whose dashes can't be cut")?)),
        None => Ok(None),
    }
}

/// The outline of a path's stroke, its dashes cut.
fn stroke_outline(p: &usvg::Path, stroke: &usvg::Stroke) -> Result<usvg::tiny_skia_path::Path, String> {
    let pen = stroke.to_tiny_skia();
    dashed(p, stroke)?.as_ref().unwrap_or(p.data()).stroke(&pen, 1.0).ok_or("an SVG stroke with no outline".into())
}

/// A gradient's units, its transform applied, to the canvas, its id given.
type Placed<'a> = dyn Fn(usvg::tiny_skia_path::Point, &str) -> (f64, f64) + 'a;

/// The box a shape's gradient is about where Xcode takes it, `outline` its path, or its stroke's: that of the points of the path
/// drawn, its curves' control points too, taken back (a curve that reaches 237 to 679 between control points at 163 and 753 is
/// painted from 163 to 753; one turned by 30 degrees over the wider box of the turned one; the rule `svgfills` has from
/// CoreGraphics' drawing). A circle's, an ellipse's and a rectangle's are the points of their own box.
fn gradient_box(outline: &usvg::tiny_skia_path::Path, whole: bool, t: usvg::Transform) -> Option<Box4> {
    let corners = |b: Box4| vec![(b.0, b.1), (b.2, b.1), (b.0, b.3), (b.2, b.3)];
    let points: Vec<_> = outline.points().iter().map(|p| (p.x as f64, p.y as f64)).collect();
    let points = if whole { corners(extent_of(&[points])) } else { points };
    let (a, b, c, d) = (t.sx as f64, t.ky as f64, t.kx as f64, t.sy as f64);
    let det = a * d - b * c;
    let drawn = extent_of(&[points.iter().map(|(x, y)| (a * x + c * y, b * x + d * y)).collect()]);
    (det != 0.0).then(|| extent_of(&[corners(drawn).iter().map(|(x, y)| ((d * x - c * y) / det, (a * y - b * x) / det)).collect()]))
}

/// A point of a gradient as usvg has it, about the path, moved to be about this box.
fn boxed(p: &usvg::Path, to: Box4, q: usvg::tiny_skia_path::Point) -> usvg::tiny_skia_path::Point {
    let drawn = p.bounding_box();
    let along = |v: f32, a: f32, l: f32, b: f64, e: f64| if l > 0.0 { (b + (v as f64 - a as f64) / l as f64 * (e - b)) as f32 } else { v };
    usvg::tiny_skia_path::Point::from_xy(along(q.x, drawn.x(), drawn.width(), to.0, to.2), along(q.y, drawn.y(), drawn.height(), to.1, to.3))
}

type Paint = ([f64; 3], Option<Linear>);

/// A gradient's paint: linear from `p1` to `p2`, or radial about `p1`.
fn gradient(g: &usvg::BaseGradient, wide: &HashMap<[u8; 3], [f64; 3]>, p1: (f64, f64), p2: (f64, f64), radius: Option<f64>, map: &Placed) -> Result<Paint, String> {
    if g.spread_method() != usvg::SpreadMethod::Pad || g.stops().is_empty() {
        return Err("an SVG gradient with another spread".into());
    }
    // gradient space -> user space (its transform) -> canvas (the path's transform, then `at`)
    let gt = g.transform();
    let to_canvas = |u: f64, v: f64| {
        let (x, y) = (gt.sx as f64 * u + gt.kx as f64 * v + gt.tx as f64, gt.ky as f64 * u + gt.sy as f64 * v + gt.ty as f64);
        map(usvg::tiny_skia_path::Point::from_xy(x as f32, y as f32), g.id())
    };
    let inverse = inverse(&to_canvas).ok_or("a degenerate SVG gradient transform")?;
    let alphas = g.stops().iter().map(|s| s.opacity().get() as f64).collect();
    let linear: Vec<_> = g.stops().iter().map(|s| crate::glass::gradient_stop(colour(s.color(), wide))).collect();
    let stops = g.stops().iter().zip(&linear).map(|(s, l)| (s.offset().get() as f64, crate::glass::stop_colour(*l))).collect();
    Ok(([0.0; 3], Some(Linear { inverse, p1, p2, radius, stops, linear, alphas, eased: None })))
}

/// A colour in sRGB, one in Display P3 outside it where it lies there.
fn colour(c: usvg::Color, wide: &HashMap<[u8; 3], [f64; 3]>) -> [f64; 3] {
    let own = [c.red, c.green, c.blue];
    wide.get(&own).map_or_else(|| own.map(|k| k as f64 / 255.0), |p| crate::glass::p3_in_srgb(*p))
}

/// A fill's or stroke's paint: a plain colour, or a gradient (pad) mapped onto the canvas.
fn paint(paint: &usvg::Paint, wide: &HashMap<[u8; 3], [f64; 3]>, map: &Placed) -> Result<Paint, String> {
    Ok(match paint {
        usvg::Paint::Color(c) => (colour(*c, wide), None),
        usvg::Paint::LinearGradient(g) => return gradient(g, wide, (g.x1() as f64, g.y1() as f64), (g.x2() as f64, g.y2() as f64), None, map),
        usvg::Paint::RadialGradient(g) if (g.fx(), g.fy()) == (g.cx(), g.cy()) => {
            let c = (g.cx() as f64, g.cy() as f64);
            return gradient(g, wide, c, c, Some(g.r().get() as f64), map);
        }
        _ => return Err("an SVG paint that is not a plain colour or a linear or centred radial gradient".into()),
    })
}

/// The segments a curve is flattened into, its control points on the canvas, for its chords to keep within `tolerance` pixels of it.
fn segments(p: &[(f64, f64)], tolerance: f64) -> usize {
    let bend = |of: fn(&(f64, f64)) -> f64| p.windows(3).map(|w| (of(&w[0]) - 2.0 * of(&w[1]) + of(&w[2])).abs()).fold(0.0, f64::max);
    let k = if p.len() == 4 { 0.75 } else { 0.5 } / tolerance;
    ((k * bend(|q| q.0).hypot(bend(|q| q.1))).sqrt().ceil() as usize).max(1)
}

/// The bounds of a path's curves on the canvas (`exact_outline`), from its points in single precision.
fn curved(path: &usvg::tiny_skia_path::Path, map: &Map) -> Box4 {
    use usvg::tiny_skia_path::PathSegment::*;
    let (mut on, mut last) = (Vec::new(), (0.0, 0.0));
    for s in path.segments() {
        match s {
            MoveTo(a) | LineTo(a) => on.push(map(a)),
            QuadTo(b, a) => extremes(raised(last, map(b), map(a)), &mut on),
            CubicTo(b, c, a) => extremes([last, map(b), map(c), map(a)], &mut on),
            Close => continue,
        }
        last = on[on.len() - 1];
    }
    extent_of(&[on])
}

/// A path's rings on the canvas, curves flattened as Xcode does, or (`fine`) into chords that keep to them.
fn rings(path: &usvg::tiny_skia_path::Path, map: &Map, fine: bool) -> Vec<Vec<(f64, f64)>> {
    let mut rings = chords(path, map, if fine { Split::Fine } else { Split::Fill });
    for r in &mut rings {
        if r.len() > 3 && r.first() == r.last() {
            r.pop();
        }
    }
    rings.retain(|r| r.len() >= 3);
    rings
}

/// How curves are made chords.
#[derive(Clone, Copy, PartialEq)]
enum Split {
    /// Keeping to the curve.
    Fine,
    /// As Xcode flattens those of a fill.
    Fill,
    /// As it does those of a stroke, the tolerance given: a quadratic is made a cubic first.
    Stroke(f64),
}

/// How far Xcode's chords may be from a curve, in pixels.
const TOLERANCE: f64 = 0.25;

/// That of a stroke, by the pen's width in the path's own units: less for a wide pen, whose edges are further from the curve
/// (rings of radius 41 to 65 change their number of chords between 0.1656 and 0.1672 for a pen of 30 and between 0.1311 and 0.1321 for
/// one of 38; a curve drawn with one of 63 has its between 0.0786 and 0.0814, at a scale of 15/64 too).
fn stroke_tolerance(pen: f64) -> f64 {
    (5.0 / pen).min(TOLERANCE)
}

/// A path's lines, one through its points for each of its parts; a closed one's last point is its first.
fn chords(path: &usvg::tiny_skia_path::Path, map: &Map, split: Split) -> Vec<Vec<(f64, f64)>> {
    let mut rings: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut cur: Vec<(f64, f64)> = Vec::new();
    let mut last = (0.0, 0.0);
    let finish = |cur: &mut Vec<(f64, f64)>, rings: &mut Vec<Vec<(f64, f64)>>| {
        if cur.len() >= 2 {
            rings.push(std::mem::take(cur));
        } else {
            cur.clear();
        }
    };
    for s in path.segments() {
        use usvg::tiny_skia_path::PathSegment;
        match s {
            PathSegment::MoveTo(a) => {
                finish(&mut cur, &mut rings);
                last = map(a);
                cur.push(last);
            }
            PathSegment::LineTo(a) => {
                last = map(a);
                cur.push(last);
            }
            PathSegment::QuadTo(b, a) => {
                let (b, a) = (map(b), map(a));
                let third = |p: (f64, f64)| (p.0 + 2.0 / 3.0 * (b.0 - p.0), p.1 + 2.0 / 3.0 * (b.1 - p.1));
                let n = match split {
                    Split::Fine => FINE,
                    Split::Fill => segments(&[last, b, a], TOLERANCE),
                    Split::Stroke(tolerance) => segments(&[last, third(last), third(a), a], tolerance),
                };
                for i in 1..=n {
                    let t = i as f64 / n as f64;
                    let m = 1.0 - t;
                    cur.push((m * m * last.0 + 2.0 * m * t * b.0 + t * t * a.0, m * m * last.1 + 2.0 * m * t * b.1 + t * t * a.1));
                }
                last = a;
            }
            PathSegment::CubicTo(b, c2, a) => {
                let (b, c2, a) = (map(b), map(c2), map(a));
                let n = match split {
                    Split::Fine => FINE,
                    Split::Stroke(tolerance) => segments(&[last, b, c2, a], tolerance),
                    _ => segments(&[last, b, c2, a], TOLERANCE),
                };
                for i in 1..=n {
                    let t = i as f64 / n as f64;
                    let m = 1.0 - t;
                    let w = [m * m * m, 3.0 * m * m * t, 3.0 * m * t * t, t * t * t];
                    cur.push((w[0] * last.0 + w[1] * b.0 + w[2] * c2.0 + w[3] * a.0, w[0] * last.1 + w[1] * b.1 + w[2] * c2.1 + w[3] * a.1));
                }
                last = a;
            }
            PathSegment::Close => {
                cur.extend(cur.first().copied());
                finish(&mut cur, &mut rings)
            }
        }
    }
    finish(&mut cur, &mut rings);
    rings
}

/// Visor's own document's layers, as probe data for the capture tests: drawn in Icon Composer's order (the last listed first).
#[cfg(test)]
pub(crate) mod probe {
    use super::*;

    const VISOR: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024"><path fill="#FF343B" d="M 232 456 H 792 L 820 484 V 540 L 792 568 H 232 L 204 540 V 484 Z"/></svg>"##;
    const JAW: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024"><path fill="#F4F1E9" d="M 264 594 L 438 634 L 462 828 H 426 L 282 680 Z M 760 594 L 586 634 L 562 828 H 598 L 742 680 Z"/></svg>"##;
    const FOREHEAD: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024"><path fill="#F4F1E9" d="M 360 204 H 664 L 784 324 V 414 L 760 428 H 264 L 240 414 V 324 Z"/></svg>"##;

    pub fn visor_layers(at: &dyn Fn(f64, f64) -> (f64, f64)) -> [Vec<Polygon>; 3] {
        [FOREHEAD, JAW, VISOR].map(|svg| svg_polygons(svg, at).unwrap())
    }

    pub fn visor() -> Vec<Polygon> {
        visor_layers(&|x, y| (x, y)).into_iter().flatten().collect()
    }
}

/// A filled shape in white, for tests.
#[cfg(test)]
pub fn filled(rings: Vec<Vec<(f64, f64)>>) -> Polygon {
    Polygon { colour: [1.0; 3], rings, even_odd: false, gradient: None, opacity: 1.0, clips: vec![], reach: None, points: None, primitive: None, within: None, cut: None, from: None, wide: None, past: false, even: false, faint: 1.0, about: None, outline: None, way: None, place: None, veil: None, blend: 0, layer: 0, path: None, picture: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(dir: &str, pat: &str) -> Vec<u8> {
        let p = std::fs::read_dir(dir).unwrap().filter_map(Result::ok).map(|e| e.path()).find(|p| p.file_name().unwrap().to_str().unwrap().starts_with(pat)).unwrap_or_else(|| panic!("{pat} in {dir}"));
        std::fs::read(p).unwrap()
    }

    /// A Display P3 paint keeps its colour outside sRGB, and an sRGB one of the SVG that looks like its stand-in keeps its own.
    #[test]
    fn display_p3_paints() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><path d="M0 0H9V3H0Z" style="fill:#123456;fill:color(display-p3 0.2 0.5 1.0)"/><path d="M0 3H9V6H0Z" fill="#000001"/><path d="M0 6H9V9H0Z" fill="color(display-p3 0.2 0.5 1.0)"/></svg>"##;
        let polygons = svg_polygons(svg, &|x, y| (x, y)).unwrap();
        let blue = crate::glass::p3_in_srgb([0.2, 0.5, 1.0]);
        assert!(blue[2] > 1.0);
        assert_eq!(polygons.iter().map(|p| p.colour).collect::<Vec<_>>(), [blue, [0.0, 0.0, 1.0 / 255.0], blue]);
        let mut grey = polygons[0].clone();
        grey.make_grey();
        assert!(blue[0] < 0.0);
        assert_eq!(grey.colour, [crate::glass::solid_grey(blue); 3]);
        assert!(has_p3(svg) && !has_p3_stops(svg));
        let flat = String::from_utf8(in_srgb(svg).unwrap()).unwrap();
        assert!(!flat.contains("display-p3") && flat.contains("ff\"/></svg>"), "{flat}");
        let ramp = br##"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><linearGradient id="g"><stop stop-color="color(display-p3 1 0 0)"/><stop offset="1"/></linearGradient><path d="M0 0H9V9H0Z" fill="url(#g)"/></svg>"##;
        assert!(has_p3(ramp) && has_p3_stops(ramp));
        assert!(svg_polygons(br#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><path d="M0 0H9V9H0Z" fill="color(display-p3 1 0 0 / 0.5)"/></svg>"#, &|x, y| (x, y)).is_err());
    }

    /// Every other spelling of a colour usvg doesn't read is found, and named as the SVG has it: none is painted black.
    #[test]
    fn unread_colours() {
        let unread = |colour: &str| {
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><path d="M0 0H9V9H0Z" style="fill:#123456;fill:{colour}"/></svg>"#).into_bytes();
            let found = unread_colour(&svg).map(String::from);
            assert_eq!(in_srgb(&svg).is_err(), found.is_some(), "{colour}");
            found
        };
        for colour in [
            "color(display-p3 1 0 0 / 0.5)", "color(display-p3 100% 0% 0%)", "color(display-p3 none 0 1)", "color(display-p3 1 0)", "color(display-p3 1 0 nan)",
            "color(display-p3 1, 0, 0)", "color( display-p3 1 0 0)", "color(\ndisplay-p3 1 0 0)", "color(\tdisplay-p3 1 0 0)", "Color(display-p3 1 0 0)",
            "color(Display-P3 1 0 0)", "COLOR(DISPLAY-P3 1 0 0)", "color(display-p3-linear 1 0 0)", "color(srgb 1 0 0)", "color(rec2020 1 0 0)", "lab(50% 40 59.5)",
            "LCH(52% 72 50)", "oklab(40% 0.1 0.1)", "oklch(40% 0.2 30)", "hwb(194 0% 0%)", "color-mix(in srgb, red, blue)", "light-dark(red, blue)", "var(--accent)",
            "device-cmyk(0 1 1 0)", "env(accent)",
        ] {
            assert_eq!(unread(colour).as_deref(), Some(colour));
        }
        for colour in ["color(display-p3 1 0 0)", "color(display-p3\n 1.0  -0.25 0 )", "rgb(255, 0, 0)", "RGB(255, 0, 0)", "hsl(120, 100%, 50%)", "url(#lab)", "#abc", "red"] {
            assert_eq!(unread(colour), None, "{colour}");
        }
        assert_eq!(unread("#CD853F icc-color(acmecmyk, 0.11, 0.48)"), None);
    }

    /// A 45 degree edge through pixel corners: every edge pixel exactly half, and a shallow edge's integer crossing goes below
    /// for a positive slope, above for a negative one.
    #[test]
    fn edge_rules() {
        let tri = Polygon { colour: [1.0; 3], rings: vec![vec![(300.0, 0.0), (600.0, 600.0), (0.0, 600.0)]], even_odd: false, gradient: None, opacity: 1.0, clips: vec![], reach: None, points: None, primitive: None, within: None, cut: None, from: None, wide: None, past: false, even: false, faint: 1.0, about: None, outline: None, way: None, place: None, veil: None, blend: 0, layer: 0, path: None, picture: None };
        let out = raster(std::slice::from_ref(&tri), (0, 0, 600, 600), (0, 0));
        let at = |x: usize, y: usize| crate::colour::half_to_f64(u16::from_le_bytes([out[(y * 600 + x) * 8 + 6], out[(y * 600 + x) * 8 + 7]]));
        assert_eq!((at(299, 0), at(300, 0), at(299, 1), at(300, 1)), (0.25, 0.25, 0.75, 0.75));
        assert_eq!((at(149, 300), at(150, 300), at(149, 301)), (0.25, 1.0, 0.75));
        // the Jaw's top edges: (264,594)->(438,634) crosses y = 604 at x = 307.5; its mirror crosses it at 716.5
        let jaw = probe::visor();
        let b = bounds(&jaw);
        assert_eq!(b, (204, 204, 616, 624));
        let out = raster(&jaw, b, (0, 0));
        let at = |x: usize, y: usize| crate::colour::half_to_f64(u16::from_le_bytes([out[(y * 616 + x) * 8 + 6], out[(y * 616 + x) * 8 + 7]]));
        assert_eq!(at(103, 399), 0.0);
        assert!((at(103, 400) - 0.97126).abs() < 2e-4, "{}", at(103, 400));
        assert!((at(512, 399) - 0.02873).abs() < 2e-5, "{}", at(512, 399));
        assert_eq!(at(512, 400), 1.0);
    }

    /// A clip path's upright rectangle covers as one drawn by its distances, not by its area.
    #[test]
    fn a_clip_s_rectangle() {
        let square = |b: Box4| vec![vec![(b.0, b.1), (b.2, b.1), (b.2, b.3), (b.0, b.3)]];
        let shape = |clip| Polygon { rings: square((0.0, 0.0, 9.0, 9.0)), clips: vec![(clip, false)], ..filled(square((0.0, 0.0, 9.0, 9.0))) };
        let alpha = |clip| draw(&[shape(clip)], (0, 0, 9, 9), (0, 0), Store::Halves)[(4 * 9 + 6) * 4 + 3];
        assert_eq!(alpha(square((1.0, 1.0, 6.75, 8.0))), 0.84375);
        assert_eq!(alpha(vec![vec![(1.0, 1.0), (6.75, 1.0), (6.75, 8.0), (3.0, 8.5), (1.0, 8.0)]]), 0.75);
    }

    /// Pictures alone in their group that hide the light line along a dark icon's edge in Xcode's image, and ones that don't: by their size, scale and move.
    #[test]
    fn pictures_past_the_icon() {
        for (w, h, by, (x, y), past) in [
            (1024, 1024, 1.0, (40.0, 0.0), true),
            (1024, 1024, 1.0, (0.25, 0.0), false),
            (1024, 1024, 1.0, (-30.0, -50.0), true),
            (1024, 1024, 1.25, (0.0, 0.0), true),
            (1024, 1024, 0.9, (0.0, 0.0), false),
            (1024, 1024, 1.001, (0.0, 0.0), true),
            (1023, 1023, 1.0, (0.0, 0.0), false),
            (1000, 1024, 1.0, (0.0, 0.0), false),
            (1024, 1025, 1.0, (0.0, 0.0), true),
            (1025, 1000, 1.0, (0.0, 0.0), true),
            (1026, 1026, 1.0, (0.0, 0.0), true),
            (700, 700, 1.6, (0.0, 0.0), true),
            (2048, 2048, 0.5, (0.0, 0.0), false),
            (1300, 1300, 0.7, (0.0, 0.0), false),
        ] {
            let corner = |v: usize, by: f64, to: f64| (512.0 - v as f64 * by / 2.0 + to).floor();
            let p = Picture { width: w, height: h, texels: vec![], corner: (corner(w, by, x), corner(h, by, y)), by, cubic: false };
            assert_eq!(p.reaches_past(1024.0), past, "{w} {h} {by} {x} {y}");
        }
    }

    /// A picture is halved as often as is nearest to its scale in a shadow's tile, and a scaled one goes through its texels.
    #[test]
    fn pictures() {
        let of = |by, cubic| Picture { width: 8, height: 8, texels: (0..64).map(|i| [0.0, 0.0, 0.0, (i % 8 * 32) as f32]).collect(), corner: (0.0, 0.0), by, cubic };
        assert_eq!([0.9, 0.6, 15.0 / 64.0].map(|by| of(by, false).halved().width), [8, 4, 2]);
        assert_eq!(of(0.6, false).halved().texels[1][3], 80.0);
        for cubic in [false, true] {
            assert_eq!(of(2.0, cubic).at(7.0, 7.0)[3], h(96.0 / 255.0));
        }
    }

    /// A clipped shape's blend rounds twice over halves, an unclipped one's once; an image of 8 bits doesn't tell them apart.
    #[test]
    fn a_clipped_shape_s_blend() {
        let square = vec![vec![(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)]];
        let shape = |grey, opacity, clips| Polygon { colour: [grey; 3], rings: square.clone(), even_odd: false, gradient: None, opacity, clips, reach: None, points: None, primitive: None, within: None, cut: None, from: None, wide: None, past: false, even: false, faint: 1.0, about: None, outline: None, way: None, place: None, veil: None, blend: 0, layer: 0, path: None, picture: None };
        let red = |clips, store| draw(&[shape(0.7, 1.0, vec![]), shape(0.1, 0.3, clips)], (0, 0, 4, 4), (0, 0), store)[(4 + 1) * 4];
        let clip = vec![(square.clone(), false)];
        assert_eq!((red(vec![], Store::Halves), red(clip.clone(), Store::Halves)), (0.5205078125, 0.52001953125));
        assert_eq!(red(vec![], Store::Bytes), red(clip, Store::Bytes));
    }

    /// USBImageImporter's layer in Any: rows whose red, green and blue its image pins, which other orders of rounding miss.
    #[test]
    fn an_eased_gradient() {
        let (top, bottom) = ([1.0576171875, 0.634765625, 0.61376953125], [1.0, 0.493896484375, 0.47412109375]);
        let at = |light, y: f64| eased((0.0, 203.0, 1.0, 820.93701171875), [0.5, 0.0, 0.5, 1.0], top, bottom, Ramp::Automatic { light }).at(0.0, y + 0.5, 1.0).0;
        let rows = [
            (317.0, [1.0478515625, 0.6103515625, 0.58984375]),
            (391.0, [1.0341796875, 0.57763671875, 0.55712890625]),
            (400.0, [1.0322265625, 0.57373046875, 0.55322265625]),
            (424.0, [1.02734375, 0.5615234375, 0.54150390625]),
        ];
        for (y, row) in rows {
            assert_eq!(at(false, y), row, "{y}");
        }
        // the last colour, up to four units in the last place off the one asked for: a channel each of three gradients of our
        // own, as Xcode's images pin it
        let (first, last) = ([0.299560546875, 0.349853515625, 0.41943359375], [0.12548828125, 0.1612548828125, 0.2481689453125]);
        assert_eq!(eased((0.0, 0.0, 1.0, 100.0), [0.5, 0.0, 0.5, 1.0], first, last, Ramp::Automatic { light: false }).at(0.0, 90.0, 1.0).0, [0.125244140625, 0.1611328125, 0.248291015625]);
        // a light colour's keeps its top stop over the upper 30%
        assert_eq!((at(true, 380.0), at(true, 820.0)), (top, bottom));
    }

    /// A radial gradient drawn through a clip.
    #[test]
    fn clip_and_radial() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><defs><clipPath id="c"><path d="M2.5 0H6V8H2.5Z"/></clipPath>
<radialGradient id="g" gradientUnits="userSpaceOnUse" cx="4" cy="4" r="4"><stop stop-color="#FFFFFF"/><stop offset="1" stop-color="#000000" stop-opacity="0"/></radialGradient></defs>
<g clip-path="url(#c)"><path d="M0 0H8V8H0Z" fill="url(#g)"/></g></svg>"##;
        let polys = svg_polygons(svg, &|x, y| (x, y)).unwrap();
        assert_eq!(polys[0].extent(), (2.5, 0.0, 6.0, 8.0));
        assert!(polys[0].holds(3.0, 1.0) && !polys[0].holds(1.0, 1.0));
        // half way out: half the opacity, and the premultiplied mix keeps the opaque stop's white
        let (c, a) = polys[0].paint_at(4.0, 2.0);
        assert!((a - 0.5).abs() < 1e-3 && c.iter().all(|v| (v - a).abs() < 1e-3), "{c:?} {a}");
        // the clip's edge covers half of column 2
        let r = raster(&polys, (0, 0, 8, 8), (0, 0));
        let alpha = |x: usize| crate::colour::half_to_f64(u16::from_le_bytes([r[(4 * 8 + x) * 8 + 6], r[(4 * 8 + x) * 8 + 7]]));
        assert!(alpha(1) == 0.0 && (alpha(2) / polys[0].paint_at(2.5, 4.5).1 - 0.5).abs() < 0.01);
    }

    /// A translucent gradient mixes its stops times their opacities and takes the dither times the alpha: a gradient of one colour is
    /// that colour times the alpha, half the noise about it at half the opacity.
    #[test]
    fn translucent_gradients() {
        let texel = |opacity: f64, x: usize| {
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><defs><linearGradient id="g" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="32" y2="0"><stop stop-color="#808080"/><stop offset=".5" stop-color="#808080"/><stop offset="1" stop-color="#808080"/></linearGradient></defs><path d="M0 0H32V32H0Z" fill="url(#g)" fill-opacity="{opacity}"/></svg>"##);
            let r = raster(&svg_polygons(svg.as_bytes(), &|x, y| (x, y)).unwrap(), (0, 0, 32, 32), (0, 0));
            [0, 3].map(|k| crate::colour::half_to_f64(u16::from_le_bytes([r[(8 * 32 + x) * 8 + k * 2], r[(8 * 32 + x) * 8 + k * 2 + 1]])))
        };
        for x in 0..32 {
            let ([whole, _], [half, a]) = (texel(1.0, x), texel(0.5, x));
            assert_eq!(a, 0.5);
            assert!((half - whole / 2.0).abs() < 0.0003, "{x}: {whole} {half}");
        }
    }

    /// A gradient about a curve runs over the box of its control points, one in user space where it says; a rectangle's box is its own.
    #[test]
    fn gradient_boxes() {
        let rows = |units: &str, d: &str| {
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><defs><linearGradient id="g" {units} x2="0" y2="1"><stop stop-color="#000"/><stop offset="1" stop-color="#fff"/></linearGradient></defs><path d="{d}" fill="url(#g)"/></svg>"##);
            let g = svg_polygons(svg.as_bytes(), &|x, y| (x, y)).unwrap()[0].gradient.clone().unwrap();
            // the canvas rows of the gradient's ends
            [0.0, 1.0].map(|v| ((v - g.inverse[5]) / g.inverse[3]).round())
        };
        let curve = "M10 50C10 10 90 10 90 50S10 90 10 50Z";
        assert_eq!(rows("", curve), [10.0, 90.0]);
        assert_eq!(rows("", "M10 20H90V60H10Z"), [20.0, 60.0]);
        assert_eq!(rows(r##"gradientUnits="userSpaceOnUse" gradientTransform="translate(0 5)""##, curve), [5.0, 6.0]);
    }

    /// A circle's box is worked out in double precision and rounded to single: one that starts on a whole pixel does, a side
    /// 0.00002 short of one doesn't.
    #[test]
    fn whole_pixels() {
        assert_eq!([pixels((190.99999999999997, 0.0, 9.0, 9.0)).0, pixels((223.99997874554992, 0.0, 9.0, 9.0)).0.floor()], [191.0, 223.0]);
        let circle = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><circle cx="574.87" cy="395.71" r="204.71"/></svg>"##;
        assert_eq!(bounds(&svg_polygons(circle.as_bytes(), &|x, y| (x, y)).unwrap()).1, 191);
    }

    /// Curves are measured where they are, not at their ends: Xcode starts these images a pixel sooner where the curve passes a whole
    /// pixel by more than rounding to single precision takes back, by 0.0000139 at 236 and by 0.0000297 at 250 but not at 570.
    #[test]
    fn curves_past_whole_pixels() {
        let corner = |d: &str| {
            let b = bounds(&svg_polygons(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><path d="{d}Z"/></svg>"##).as_bytes(), &|x, y| (x, y)).unwrap());
            (b.0, b.1)
        };
        let blob = |r: &str, s: [&str; 5]| corner(&format!("M{}A{r} {r} 0 0 1 {}A{r} {r} 0 0 1 {}A{r} {r} 0 0 1 {}A{r} {r} 0 0 1 {}", s[0], s[1], s[2], s[3], s[4]));
        assert_eq!(blob("122.9416328", ["359 187", "482 310", "359 433", "236 310", "359 187"]), (235, 186));
        assert_eq!(blob("109.9192551", ["360 570", "470 680", "360 790", "250 680", "360 570"]), (249, 570));
        assert_eq!(blob("147.9379571", ["726 545", "874 693", "726 841", "578 693", "726 545"]), (578, 545));
        assert_eq!(corner("M692 573c75.6630039 -0.0573058 137.0573058 61.3369961 137 137c0.0573058 75.6630039 -61.3369961 137.0573058 -137 137c-75.6630039 0.0573058 -137.0573058 -61.3369961 -137 -137c-0.0573058 -75.6630039 61.3369961 -137.0573058 137 -137"), (554, 572));
    }

    /// Which rectangles fill the pixels they touch when alone in a group: of the first six `<rect>`s the last three, whose near side and
    /// size come past the far side, don't; a path of the fourth's sides does, and a rounded one doesn't.
    #[test]
    fn lone_rectangles() {
        let filled = |body: &str| svg_polygons(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024">{body}</svg>"##).as_bytes(), &|x, y| (x, y)).unwrap()[0].filled_pixels();
        let rect = |b: [&str; 4], rest: &str| filled(&format!(r##"<rect x="{}" y="{}" width="{}" height="{}"{rest}/>"##, b[0], b[1], b[2], b[3]));
        assert_eq!(rect(["200.25", "300.25", "500", "300"], ""), Some(Primitive::upright((200.0, 300.0, 701.0, 601.0))));
        let all = [["653.76", "324.31", "158.42", "402.08"], ["452.23", "180.85", "258.91", "651.34"], ["299.85", "318.79", "486.18", "547.54"], ["200.4", "300.6", "500.2", "300.2"], ["408.87", "142.33", "322.01", "251.82"], ["382.92", "448.35", "463.76", "396.53"]];
        assert_eq!(all.map(|b| rect(b, "").is_some()), [true, true, true, false, false, false]);
        assert!(filled(r##"<path d="M200.4 300.6H700.6V600.8H200.4Z"/>"##).is_some());
        assert!(rect(all[0], r##" rx="9""##).is_none());
    }

    /// A layer with a fill of its own fills its outlines and the shapes that aren't painted.
    #[test]
    fn shapes_in_a_filled_layer() {
        for (body, plain, filled) in [
            (r##"<path d="M4 4H30V30Z" fill="none" stroke="#fff"/>"##, 1, 2),
            (r##"<path d="M4 4H30V30Z" fill="none"/>"##, 0, 1),
            (r##"<g fill="none"><path d="M4 4H30V30Z" stroke="#fff"/></g>"##, 1, 2),
            (r##"<path d="M4 4H30V30Z" style="stroke:#fff; fill : none"/>"##, 1, 2),
            (r##"<style>.a{fill:none;stroke:#fff}</style><path class="a" d="M4 4H30V30Z"/>"##, 1, 2),
            (r##"<path d="M4 4H30V30Z" fill="#123456"/>"##, 1, 1),
        ] {
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40">{body}</svg>"#).into_bytes();
            let count = |svg: &[u8]| svg_polygons(svg, &|x, y| (x, y)).unwrap().len();
            assert_eq!((count(&svg), count(&all_filled(&svg))), (plain, filled), "{body}");
        }
    }

    /// Rectangles on whole pixels fill their corners' texels in the field's mask, drawn as rectangles or as paths.
    #[test]
    fn rectangles_on_pixels() {
        let shapes = |body: &str| svg_shapes(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40">{body}</svg>"##).as_bytes(), &|x, y| (x, y)).unwrap();
        let four = r##"<rect x="4" y="4" width="8" height="8"/><path d="M12 4H20V12H12Z"/><rect x="4" y="12" width="8" height="8"/><rect x="12" y="12" width="8" height="8"/>"##;
        let mut polys = shapes(four);
        let middle = |polys: &[Polygon]| mask(polys, (-1, -1, 42, 42), (0, 0))[13 * 42 + 13];
        assert!(polys.iter().all(Polygon::on_pixels) && middle(&polys) == 1.0);
        polys.iter_mut().for_each(|p| p.primitive = None);
        assert_eq!(middle(&polys), 1.0);
        assert!(!shapes(r##"<rect x="4" y="4" width="8.5" height="8"/><rect x="4" y="20" width="8" height="8" rx="2"/>"##).iter().any(Polygon::on_pixels));
    }

    /// The shapes of a filled layer are merged before they are taken through its bounds, once.
    #[test]
    fn merged_fills() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><rect x="4" y="4" width="16.5" height="20"/><rect x="8" y="4" width="12.5" height="20"/></svg>"##;
        let mut polys = svg_polygons(svg.as_bytes(), &|x, y| (x, y)).unwrap();
        polys.iter_mut().for_each(|p| p.within = Some(Primitive::upright((4.0, 4.0, 20.5, 24.0))));
        let alpha = |polys: &[Polygon]| draw(polys, (0, 0, 40, 40), (0, 0), Store::Halves)[(10 * 40 + 20) * 4 + 3];
        // each covers half the texel, and so do the bounds
        assert_eq!(alpha(&polys), 0.375);
        polys[1].colour = [1.0; 3];
        assert_eq!(alpha(&polys), 0.4375);
    }

    /// A rounded corner's radii, whether usvg makes one curve of it or two.
    #[test]
    fn rounded_corners() {
        for (w, h, r) in [(147.16, 386.33, 64.95), (508.12, 294.03, 21.52), (631.65, 130.33, 31.94), (60.0, 60.0, 30.0)] {
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><rect x="254.52" y="267.82" width="{w}" height="{h}" rx="{r}"/></svg>"##);
            let Some(Primitive { shape: Shape::Box { corner: Some((x, y)), .. }, .. }) = svg_polygons(svg.as_bytes(), &|x, y| (x, y)).unwrap()[0].primitive.clone() else { panic!("{r}") };
            assert!((x - r).abs() < 1e-3 && (y - r).abs() < 1e-3, "{r}: {x} {y}");
        }
    }

    /// Two gradients' ends: one about a turned path is about the box of the turned points, a stroke's about its outline's.
    #[test]
    fn turned_gradient_boxes() {
        let gradient = r##"<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop stop-color="#000"/><stop offset="1" stop-color="#FFF"/></linearGradient></defs>"##;
        let ends = |body: &str| {
            let polys = svg_polygons(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">{gradient}{body}</svg>"##).as_bytes(), &|x, y| (x, y)).unwrap();
            let g = polys[0].gradient.clone().unwrap();
            // the shares of the way down at two points
            [(32.0, 32.0), (32.0, 42.0)].map(|(x, y)| (g.inverse[1] * x + g.inverse[3] * y + g.inverse[5] - g.p1.1) / (g.p2.1 - g.p1.1))
        };
        // a diamond, the square of a turned square: its box taken back from the pixels is twice as wide
        let [a, b] = ends(r##"<path d="M22 22H42V42H22Z" transform="rotate(45 32 32)" fill="url(#g)"/>"##);
        assert!((a - 0.5).abs() < 1e-4 && (b - a - 10.0 * 0.5f64.sqrt() / 40.0).abs() < 1e-4, "{a} {b}");
        let [a, b] = ends(r##"<path d="M12 22H42V42H12Z" fill="none" stroke="url(#g)" stroke-width="4"/>"##);
        // 24 high, not 20
        assert!((a - 0.5).abs() < 1e-4 && (b - a - 10.0 / 24.0).abs() < 1e-4, "{a} {b}");
    }

    /// A hole takes its area from the outline's edge pixels, whichever way it is drawn under the even-odd rule; a ring inside
    /// a filled one adds nothing under the non-zero rule.
    #[test]
    fn ring_areas() {
        let square = |a: f64, b: f64, back: bool| {
            let mut r = vec![(a, a), (b, a), (b, b), (a, b)];
            if back {
                r.reverse();
            }
            r
        };
        let p = |back, even_odd| Polygon { colour: [1.0; 3], rings: vec![square(1.0, 9.0, false), square(3.25, 6.75, back)], even_odd, gradient: None, opacity: 1.0, clips: vec![], reach: None, points: None, primitive: None, within: None, cut: None, from: None, wide: None, past: false, even: false, faint: 1.0, about: None, outline: None, way: None, place: None, veil: None, blend: 0, layer: 0, path: None, picture: None };
        let part = |back, even_odd| covered(&p(back, even_odd).rings, even_odd, 3.0, 5.0);
        assert_eq!([part(true, false), part(false, true), part(true, true), part(false, false)], [0.25, 0.25, 0.25, 1.0]);
        let out = raster(&[p(true, false)], (0, 0, 10, 10), (0, 0));
        let at = |x: usize, y: usize| crate::colour::half_to_f64(u16::from_le_bytes([out[(y * 10 + x) * 8 + 6], out[(y * 10 + x) * 8 + 7]]));
        assert_eq!((at(3, 5), at(5, 5), at(2, 5)), (0.25, 0.0, 1.0));
    }

    /// The light's shapes: a ring is its disc, with the stroke's outline; dashes stand out of the disc of the centre line.
    #[test]
    fn stroked_shapes() {
        let id = |x: f64, y: f64| (x, y);
        let doc = |dash: &str| format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024"><circle cx="500" cy="500" r="100" fill="none" stroke="#000" stroke-width="20"{dash}/></svg>"##);
        let holds = |polys: &[Polygon], x: f64| polys.iter().any(|p| inside(&p.rings, x, 500.3, p.even_odd));
        let ring = doc("");
        assert!(!holds(&svg_polygons(ring.as_bytes(), &id).unwrap(), 500.0));
        let shapes = svg_shapes(ring.as_bytes(), &id).unwrap();
        assert!(holds(&shapes, 500.0) && holds(&shapes, 609.0) && !holds(&shapes, 611.0));
        let dashed = doc(r#" stroke-dasharray="16 14" stroke-dashoffset="-10""#);
        let shapes = svg_shapes(dashed.as_bytes(), &id).unwrap();
        assert!(holds(&shapes, 599.0) && !holds(&shapes, 605.0));
    }

    /// The segments Xcode's images show for curves of Playground's and Storybook's documents and Applications' cards.
    #[test]
    fn curves_take_the_measured_segments() {
        let arc = |turn: f64| {
            let (s, c) = turn.to_radians().sin_cos();
            [(263.0, 177.45), (287.1333, 163.5166), (316.8667, 163.5166), (341.0, 177.45)].map(|(x, y): (f64, f64)| (c * x - s * y, s * x + c * y))
        };
        assert_eq!([0.0, 60.0, 120.0].map(|t| segments(&arc(t), TOLERANCE)), [7, 8, 8]);
        assert_eq!(segments(&[(512.0, 316.0), (420.0, 266.0), (278.0, 256.0), (140.0, 288.0)], TOLERANCE), 14);
        assert_eq!(segments(&[(842.4576, 512.0), (842.4576, 565.0), (740.4576, 588.2102), (608.4576, 512.0)], TOLERANCE), 21);
        assert_eq!(segments(&[(380.0, 380.1), (380.0, 227.6795), (308.8993, 150.95), (263.0, 177.45)], TOLERANCE), 20);
        assert_eq!(segments(&[(140.0, 288.0), (124.0, 292.0), (124.0, 308.0)], TOLERANCE), 7);
        assert_eq!(segments(&[(124.0, 746.0), (124.0, 764.0), (142.0, 760.0)], TOLERANCE), 8);
        // GitHubDrive's branch, a stroke with round ends, on the canvas and in its shadow's tile
        let branch = [(652.0, 324.0), (652.0, 504.0), (372.0, 490.0), (372.0, 625.0)];
        assert_eq!([1.0, 15.0 / 64.0].map(|k| segments(&branch.map(|(x, y)| (x * k, y * k)), stroke_tolerance(63.0))), [57, 28]);
    }

    /// Which elements are drawn analytically, and the coverage of a circle's edge (the left end of one of Storybook's lines, of
    /// radius 11 about (318, 350); Xcode's image rounded to hundredths).
    #[test]
    fn primitives() {
        let read = |body: &str| {
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">{body}</svg>"#);
            svg_polygons(svg.as_bytes(), &|x, y| (x, y)).unwrap()
        };
        let line = r##"<path d="M318 350H440" fill="none" stroke="#fff" stroke-width="22" stroke-linecap="round"/>"##;
        let analytic = |body: &str| read(body).iter().map(|p| p.primitive.is_some()).collect::<Vec<_>>();
        assert_eq!(analytic(r##"<circle r="9" cx="50" cy="50" stroke="#fff"/><rect id="a" width="20" height="9" rx="3"/><path d="M0 0H9V9Z"/>"##), [true, true, true, false]);
        assert_eq!(analytic(r#"<rect width="20" height="9" transform="rotate(5)"/><rect width="20" height="9" transform="rotate(90)"/>"#), [false, true]);
        assert_eq!(analytic(&line.replace("H440", "H440V400")), [true]);
        assert_eq!(analytic(r#"<path d="M0 0H9V9H0Z"/><path d="M0 0H2V9H0Z"/><path d="M0 0H9V9H1Z"/><rect width="2" height="9"/>"#), [true, false, false, false]);
        let cap = read(line)[0].primitive.clone().unwrap();
        // the group's raster starts on an odd row
        let at = |x: usize, y: usize| cap.coverage(x - 220, y - 339, (220, 339), false);
        for (x, y, want) in [(313, 339, 0.09), (315, 339, 0.74), (311, 340, 0.06), (312, 340, 0.53), (310, 341, 0.16), (308, 344, 0.52), (307, 347, 0.75), (307, 350, 1.0)] {
            assert!((at(x, y) - want).abs() < 0.012, "{x},{y}: {}", at(x, y));
        }
        assert_eq!((at(306, 350), at(400, 350)), (0.0, 1.0));
    }

    /// Visor's union raster against Xcode's when `GLASS_DUMPS_VISOR` names the capture folder (pass001, 616x624).
    #[test]
    fn visor_union_raster_matches_capture() {
        let Ok(dir) = std::env::var("GLASS_DUMPS_VISOR") else { return };
        let target = read(&dir, "pass001-");
        let polys = probe::visor();
        let got = raster(&polys, bounds(&polys), (0, 0));
        assert_eq!(got.len(), target.len());
        let total = got.len() / 2;
        let exact = got.chunks_exact(2).zip(target.chunks_exact(2)).filter(|(a, b)| a == b).count();
        let alpha_exact = got.chunks_exact(8).zip(target.chunks_exact(8)).filter(|(a, b)| a[6..] == b[6..]).count();
        eprintln!("Visor union raster: {exact}/{total} channels exact, alpha {alpha_exact}/{} pixels", total / 4);
        // the Python model: 62 alpha misses of 226286 non-zero pixels, every one a half ulp; rgb follows alpha
        assert!(total - exact <= 400 && total / 4 - alpha_exact <= 80);
    }

    /// Storybook's union raster (four glass-off layers: strokes, rounded rects, circles, a translucent fill and linear
    /// gradients) against Xcode's when `GLASS_DUMPS_BOOK` names the capture folder (pass001, 776x552, its last row
    /// empty) and `BOOK_ICON` the document. Alpha 386286 of the 387972 non-zero pixels exact, 98.7% of pixels within
    /// 1/512 in every channel; the gradients' pre-dither values miss by a half ulp (not established).
    #[test]
    fn storybook_union_raster_matches_capture() {
        let (Ok(dir), Ok(doc)) = (std::env::var("GLASS_DUMPS_BOOK"), std::env::var("BOOK_ICON")) else { return };
        let target = read(&dir, "pass001-");
        let id = |x: f64, y: f64| (x, y);
        let polys: Vec<Polygon> = ["Cover", "Pages", "Code", "Controls"]
            .iter()
            .flat_map(|n| svg_polygons(&std::fs::read(format!("{doc}/Assets/{n}.svg")).unwrap(), &id).unwrap())
            .collect();
        let b = bounds(&polys);
        assert_eq!(b, (124, 239, 776, 551));
        let got = raster(&polys, b, (0, 0));
        let half = |d: &[u8], i: usize| crate::colour::half_to_f64(u16::from_le_bytes([d[i * 2], d[i * 2 + 1]]));
        let (mut n, mut alpha, mut close) = (0, 0, 0);
        for i in 0..776 * 551 {
            let (g, t): (Vec<f64>, Vec<f64>) = (0..4).map(|k| (half(&got, i * 4 + k), half(&target, i * 4 + k))).unzip();
            if g[3] == 0.0 && t[3] == 0.0 {
                continue;
            }
            n += 1;
            alpha += (g[3] == t[3]) as usize;
            close += (0..4).all(|k| (g[k] - t[k]).abs() <= 1.0 / 512.0) as usize;
        }
        eprintln!("Storybook union raster: alpha {alpha}/{n} exact, {close}/{n} within 1/512");
        assert!(n - alpha <= 2000 && n - close <= 6000);
    }

    /// A line of no length is a dot as wide as its pen, and an ellipse without a height is nothing, not NaN.
    #[test]
    fn degenerate_shapes() {
        let inverse = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        let dot = Primitive { inverse, shape: Shape::Lines { lines: vec![(vec![(8.0, 8.0), (8.0, 8.0)], (8.0, 8.0, 8.0, 8.0), None, vec![false; 2])], end: End::Round, joint: Joint::Round, ramp: Edge::Block, wider: 0.0 }, pen: Some(6.0) };
        assert_eq!((dot.distance(8.0, 8.0), dot.distance(8.0, 12.0)), (3.0, -1.0));
        assert_eq!((dot.coverage(8, 8, (0, 0), false), dot.coverage(14, 8, (0, 0), false)), (1.0, 0.0));
        let flat = Primitive { inverse, shape: Shape::Box { centre: (8.0, 8.0), half: (4.0, 0.0), corner: None }, pen: None };
        assert_eq!((flat.distance(8.0, 9.0), flat.coverage(8, 9, (0, 0), false)), (-1.0, 0.0));
    }

    /// A layer's own fill is a rectangle over the layer's bounds that its shapes mask: a side on the bounds is anti-aliased twice.
    #[test]
    fn a_layer_fill_s_rectangle() {
        let square = vec![vec![(1.25, 1.0), (7.0, 1.0), (7.0, 9.0), (1.25, 9.0)]];
        let plain = Polygon { colour: [1.0; 3], rings: square, even_odd: false, gradient: None, opacity: 1.0, clips: vec![], reach: None, points: None, primitive: None, within: None, cut: None, from: None, wide: None, past: false, even: false, faint: 1.0, about: None, outline: None, way: None, place: None, veil: None, blend: 0, layer: 0, path: None, picture: None };
        let filled = Polygon { within: Some(Primitive::upright(plain.extent())), ..plain.clone() };
        let alpha = |p: &Polygon, x: usize| {
            let t = &raster(std::slice::from_ref(p), (0, 0, 10, 10), (0, 0))[(5 * 10 + x) * 8..];
            crate::colour::half_to_f64(u16::from_le_bytes([t[6], t[7]]))
        };
        assert_eq!((alpha(&plain, 1), alpha(&plain, 4)), (0.75, 1.0));
        assert!((alpha(&filled, 1) - 0.75 * 0.84375).abs() < 1e-3);
        assert_eq!(alpha(&filled, 4), 1.0);
    }

    /// Flat and square ends, mitres and bevels: coverages that give Xcode's image of a stroke of our own within a level, and which
    /// corners are cut.
    #[test]
    fn undashed_ends_and_corners() {
        let alpha = |attributes: &str, d: &str, x: usize, y: usize| {
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100"><path d="{d}" fill="none" stroke="#000" {attributes}/></svg>"##);
            let t = &raster(&svg_polygons(svg.as_bytes(), &|x, y| (x, y)).unwrap(), (0, 0, 100, 100), (0, 0))[(y * 100 + x) * 8 + 6..];
            crate::colour::half_to_f64(u16::from_le_bytes([t[0], t[1]]))
        };
        let slanted = |x, y| alpha(r#"stroke-width="6""#, "M10 50L70 85", x, y);
        for ((x, y), want) in [((11, 47), 0.53), ((12, 47), 0.10), ((10, 48), 0.17), ((12, 48), 0.92)] {
            assert!((slanted(x, y) - want).abs() < 0.01, "{x} {y}: {}", slanted(x, y));
        }
        let corner = |join: &str| alpha(&format!(r#"stroke-width="16" stroke-linejoin="{join}""#), "M10 40H60V80", 66, 33);
        assert_eq!([corner("miter"), corner("bevel"), corner("round")], [1.0, 0.0, 0.0]);
        let end = |cap: &str| alpha(&format!(r#"stroke-width="16" stroke-linecap="{cap}""#), "M10 40H60", 66, 40);
        assert_eq!([end("butt"), end("square")], [0.0, 1.0]);
    }

    /// Dashes are distances: a flat end at 0.9 of a pixel covers smoothstep(0.9) of it, and one whose last piece is shorter than a
    /// pixel is cut a pixel further out (Xcode's images of our dashed lines and ring).
    #[test]
    fn dashes_are_distances() {
        let read = |body: &str| svg_polygons(format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="60" height="40" viewBox="0 0 60 40">{body}</svg>"#).as_bytes(), &|x, y| (x, y)).unwrap();
        let alpha = |body: &str, x: usize, y: usize| {
            let t = &raster(&read(body), (0, 0, 60, 40), (0, 0))[(y * 60 + x) * 8 + 6..];
            crate::colour::half_to_f64(u16::from_le_bytes([t[0], t[1]]))
        };
        let line = r##"<path d="M10 20H50" fill="none" stroke="#000" stroke-width="10" stroke-dasharray="6.9 5"/>"##;
        assert_eq!((alpha(line, 15, 20), alpha(line, 17, 20)), (1.0, 0.0));
        assert!((alpha(line, 16, 20) - 0.972).abs() < 0.001);
        let bent = r##"<path d="M10 20H16.5V21" fill="none" stroke="#000" stroke-width="2" stroke-linejoin="round" stroke-dasharray="7 9"/>"##;
        assert_eq!(alpha(bent, 16, 20), 1.0);
    }

    /// A dashed ring as Issues has it: square to the curve where it starts, and to one of ten chords a quarter elsewhere.
    #[test]
    fn dashed_ring() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="110" height="110"><circle cx="54" cy="54" r="42" fill="none" stroke="#000" stroke-width="22" stroke-dasharray="16 14"/></svg>"##;
        let read = svg_polygons(svg.as_bytes(), &|x, y| (x, y)).unwrap();
        let t = raster(&read, (0, 0, 110, 110), (0, 0));
        let alpha = |x: usize, y: usize| crate::colour::half_to_f64(u16::from_le_bytes([t[(y * 110 + x) * 8 + 6], t[(y * 110 + x) * 8 + 7]]));
        for x in [87, 96, 105] {
            // a millionth of it is left where the quad's corners have moved, nothing of a level
            assert!(alpha(x, 53) < 1e-5 && alpha(x, 54) == 1.0, "{x}");
        }
        let Some(Primitive { shape: Shape::Lines { lines, .. }, .. }) = &read[0].primitive else { panic!() };
        let (p, q) = (lines[0].0[0], lines[0].0[1]);
        let turned = (q.1 - 54.0).atan2(q.0 - 54.0).to_degrees() - (p.1 - 54.0).atan2(p.0 - 54.0).to_degrees();
        assert!((turned - 9.3).abs() < 0.1, "{turned}");
    }

    /// A mask holds an analytic shape's coverage and a small path's in 255ths, as halves, and a large path's as it is.
    #[test]
    fn masks() {
        let of = |body: &str| {
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200">{body}</svg>"#);
            mask(&svg_polygons(svg.as_bytes(), &|x, y| (x, y)).unwrap(), (0, 0, 200, 200), (0, 0)).into_iter().filter(|a| *a > 0.0 && *a < 1.0).collect::<Vec<_>>()
        };
        let whole = |a: &f64| *a == h((a * 255.0).round() / 255.0);
        let (disc, small, large) = (of(r#"<circle cx="20" cy="20" r="12"/>"#), of(r#"<path d="M12 5L30 14L16 33L5 20Z"/>"#), of(r#"<path d="M5 5L190 28L20 193Z"/>"#));
        assert!(disc.len() > 40 && disc.iter().all(whole), "{disc:?}");
        assert!(small.len() > 40 && small.iter().all(whole), "{small:?}");
        assert!(large.iter().filter(|a| !whole(a)).count() > 100);
    }

    /// A side's ramp is worked out in halves: 0.3 along it is a half's last place over 0.216's nearest.
    #[test]
    fn a_ramp_in_halves() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><rect x="4" y="4" width="16.3" height="20"/></svg>"#;
        let primitive = svg_polygons(svg.as_bytes(), &|x, y| (x, y)).unwrap()[0].primitive.clone().unwrap();
        assert_eq!(primitive.coverage(20, 10, (0, 0), false), 0.216064453125);
        assert_eq!(h(0.3 * 0.3 * (3.0 - 0.6)), 0.2159423828125);
    }

    /// A texel a path all but fills is full in the mask, and one it all but misses empty.
    #[test]
    fn a_mask_s_slivers() {
        let row = |left: f64| {
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><path d="M2 2H20V38H2Z"/><path d="M24 4L{left} 20L24 36L38 20Z"/></svg>"#);
            let polys = svg_polygons(svg.as_bytes(), &|x, y| (x, y)).unwrap();
            (mask(&polys, (0, 0, 40, 40), (0, 0)), raster(&polys, (0, 0, 40, 40), (0, 0)))
        };
        // the part of the tip in the texel right of its point
        let part = |tip: f64| pixel_area(&[(24.0, 4.0), (tip, 20.0), (24.0, 36.0), (38.0, 20.0)], tip.floor(), 20.0).abs();
        let (thin, thick) = (21.98, 21.95);
        assert!(part(thin) < CLEAR && part(thick) > CLEAR, "{} {}", part(thin), part(thick));
        let at = |m: &[f64]| m[20 * 40 + 21];
        assert_eq!(at(&row(thin).0), 0.0);
        assert!(at(&row(thick).0) > 0.0);
        // the raster keeps what the mask drops
        assert!(row(thin).1[(20 * 40 + 21) * 8 + 6..][..2] != [0, 0]);
    }

    /// A path that is an upright rectangle has its ramp in the mask, not its area.
    #[test]
    fn a_rectangle_s_mask() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><path d="M4 4H20.25V24H4Z"/><path d="M2 30L38 30L34 38Z"/></svg>"#;
        let mask = mask(&svg_polygons(svg.as_bytes(), &|x, y| (x, y)).unwrap(), (0, 0, 40, 40), (0, 0));
        assert_eq!(mask[10 * 40 + 20], h(40.0 / 255.0));
    }

    /// A path's sides between pixels are masked twice where they are its bounds, and once where another path reaches further.
    #[test]
    fn a_mask_s_sides() {
        let row = |body: &str| {
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40">{body}</svg>"#);
            mask(&svg_polygons(svg.as_bytes(), &|x, y| (x, y)).unwrap(), (0, 0, 40, 40), (0, 0))[20 * 40 + 19..20 * 40 + 21].to_vec()
        };
        let card = r#"<path d="M2 2H14L20.25 8V38H2Z"/>"#;
        // a quarter is 64 of the 255ths, 0.15625 of that 10
        assert_eq!(row(card), [1.0, h(10.0 / 255.0)]);
        assert_eq!(row(&format!(r#"{card}<path d="M30 2L38 2L34 9Z"/>"#)), [1.0, h(64.0 / 255.0)]);
    }

    /// Lines of just 2.5 pixels on sheets of our own, by how Xcode drew them.
    #[test]
    fn lines_just_as_wide_as_thin_ones() {
        let thin = [((422.0, 95.0), (431.875, 101.0)), ((885.424, 652.724), (885.424, 657.524)), ((179.25, 804.5), (192.25, 804.5)), ((764.5, 550.5), (772.5, 562.0)), ((82.0, 756.62), (131.0, 810.62)), ((347.075, 454.575), (347.075, 477.075))];
        let wide = [((558.0, 666.515), (564.5, 673.0)), ((884.62, 411.12), (944.62, 426.62)), ((1020.0, 84.625), (1034.4062, 95.5625)), ((380.0, 250.4375), (423.25, 284.8125)), ((690.65, 416.5), (714.9, 434.65)), ((413.0, 555.75), (430.4375, 559.5)), ((472.0, 632.5), (497.0, 660.4)), ((856.875, 788.125), (856.875, 799.125))];
        let way = |l: &((f64, f64), (f64, f64))| (l.1.0 - l.0.0, l.1.1 - l.0.1);
        let is = |l: &((f64, f64), (f64, f64))| thinner(way(l), THIN);
        assert_eq!((thin.iter().filter(|l| is(l)).count(), wide.iter().filter(|l| is(l)).count()), (thin.len(), 0));
        assert!(!thinner(way(&thin[0]), 2.6) && thinner(way(&wide[0]), 2.4));
        // as written in the SVG, not as usvg has it: 1034.4062 is 1034.40625 in single precision, with which the line would be a thin one
        let read = |d: &str| svg_polygons(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="2048" height="2048"><path d="{d}" stroke="#fff" stroke-width="2.5" fill="none"/></svg>"##).as_bytes(), &|x, y| (x, y)).unwrap()[0].way.unwrap();
        assert_eq!(["M1020 84.625L1034.4062 95.5625", "m1020 84.625l14.4062 10.9375", "M1020 84.625L1034.40625 95.5625"].map(|d| thinner(read(d), THIN)), [false, false, true]);
    }

    /// The boxes of layers' images on the sheet they share: each is the one with which Xcode's 2x2 blocks start where they do on our own sheets of plain
    /// shapes. What the icon's edge cuts off changes nothing there (icon-strokes/opacity.py, E); what a clip path cuts isn't settled.
    #[test]
    fn a_layer_s_place_is_taken_from_its_strokes() {
        let read = |body: &str| svg_in_a_fill(&all_filled(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" fill="none"><linearGradient id="g"><stop stop-color="#fff"/><stop offset="1"/></linearGradient>{body}</svg>"##).as_bytes()), &|x, y| (x, y)).unwrap();
        let taken = |body: &str| super::taken(&read(body), 1024.0);
        // two of the shapes lie off the icon; a ring is filled too
        let off = r##"<circle cx="66.625" cy="834.75" r="5.7" stroke="#FFFFFF" stroke-width="1"/><rect x="-211.5" y="802.5" width="1.5" height="1.5" fill="#FFFFFF"/><rect x="172" y="1141" width="1.5" height="1.5" fill="#FFFFFF"/><rect x="86.375" y="854" width="14.4" height="12.7" rx="5" fill="#FFFFFF"/>"##;
        assert_eq!(taken(off), Some((60, 828, 101, 867)));
        assert_eq!(read(off).iter().map(|p| p.shows(1024.0)).collect::<Vec<_>>(), [true, true, false, false, true]);
        // a dot without paint counts, and a curve's pen on all sides of it, painted with a gradient too, which is a stroke as any other here
        assert_eq!(taken(r##"<rect x="10.5" y="20.5" width="1.5" height="1.5" fill="#FFF"/><rect x="90.5" y="98" width="1.5" height="1.5" fill="none"/>"##), Some((10, 20, 92, 100)));
        let curve = r##"<path d="M14.5 24.5C14.5 36.5 17.5 44.5 34.5 46.5" stroke="url(#g)" stroke-width="8"/>"##;
        assert_eq!(taken(curve), Some((10, 20, 39, 51)));
        assert!(read(curve)[1].primitive.is_some() && svg_polygons(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><linearGradient id="g"><stop/><stop offset="1" stop-color="#fff"/></linearGradient>{}</svg>"##, curve.replace("<path", "<path fill=\"none\"")).as_bytes(), &|x, y| (x, y)).unwrap()[0].primitive.is_none());
    }

    /// A pixel an edge only clips is measured in a path of fewer than 16384 pixels, and full in one that has them.
    #[test]
    fn small_paths() {
        let corner = |w: f64, h: f64| {
            let ring = vec![(0.0, 0.0), (w - 2.5, 0.0), (w, 2.5), (w, h), (0.0, h)];
            let p = Polygon { colour: [1.0; 3], rings: vec![ring], even_odd: false, gradient: None, opacity: 1.0, clips: vec![], reach: None, points: None, primitive: None, within: None, cut: None, from: None, wide: None, past: false, even: false, faint: 1.0, about: None, outline: None, way: None, place: None, veil: None, blend: 0, layer: 0, path: None, picture: None };
            let w = w as usize;
            // the edge crosses the row's pixels half way: a corner of one, then a corner of the next left
            let out = draw(&[p], (0, 0, w, 4), (0, 0), Store::Halves);
            [w - 3, w - 2].map(|x| out[x * 4 + 3])
        };
        assert_eq!(corner(129.0, 127.0), [0.875, 0.125]);
        assert_ne!(corner(128.0, 128.0), [0.875, 0.125]);
        assert!(small((0.5, 0.0, 127.5, 127.9)) == (128.0 * 128.0 < LARGE));
    }

    /// An arc is a curve for each quarter turn from its start and one for the rest, and the commands about it stay as they were.
    #[test]
    fn arcs() {
        assert!(!pieces("M1 2L3 4").unwrap().1);
        let path = written(&pieces("M20 10a10 10 0 0 1 -20 0h5s1 1 2 2z").unwrap().0);
        let numbers: Vec<f64> = path.split(|c: char| c.is_ascii_uppercase() || c == ' ').filter(|n| !n.is_empty()).map(|n| n.parse().unwrap()).collect();
        assert_eq!(path.chars().filter(|c| c.is_ascii_uppercase()).collect::<String>(), "MCCLCZ");
        // from (20, 10) about (10, 10) by way of the bottom
        for (got, want) in numbers.iter().zip([20.0, 10.0, 20.0, 15.5228, 15.5228, 20.0, 10.0, 20.0, 4.4772, 20.0, 0.0, 15.5228, 0.0, 10.0, 5.0, 10.0, 5.0, 10.0, 6.0, 11.0, 7.0, 12.0]) {
            assert!((got - want).abs() < 1e-3, "{path}");
        }
        // 120 degrees: 90, then 30
        let third = arc((10.0, 0.0), (-5.0, 75f64.sqrt()), (10.0, 10.0), 0.0, false, true).unwrap();
        assert_eq!(third.len(), 2);
        assert!(third[0][2].0.abs() < 1e-9 && (third[0][2].1 - 10.0).abs() < 1e-9);
        assert_eq!(arc((0.0, 0.0), (5.0, 0.0), (0.0, 3.0), 0.0, false, true), None);
    }

    /// The pixel where a steep edge meets a shallow one that pass neither its centre's row nor its column: taken where they meet in
    /// the diamond about the centre.
    #[test]
    fn a_pixel_edges_meet_in() {
        let taken = |x: f64, y: f64| selected(&[vec![(10.7, 0.0), (x, y), (0.0, 12.0), (0.0, 0.0)]], 0, 0, 16, 16).contains(&(10, 10));
        assert_eq!([taken(10.4, 10.3), taken(10.1, 10.1)], [true, false]);
        // the diamond's two lower sides are in it, its upper ones aren't
        let corner = |x: f64, y: f64, far: f64| selected(&[vec![(x, y), (11.5, far), (9.0, far)]], 0, 0, 32, 32).contains(&(10, 10));
        assert_eq!([corner(10.25, 10.75, 30.0), corner(10.75, 10.75, 30.0), corner(10.25, 10.25, 0.0), corner(10.75, 10.25, 0.0)], [true, true, false, false]);
    }

    /// A shadow's tile is in Display P3 for a layer-colour shadow, and in sRGB for a neutral one.
    #[test]
    fn tiles() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><path fill="#f00" d="M0 0H8V8H0Z"/></svg>"##;
        let red = svg_polygons(svg, &|x, y| (x, y)).unwrap();
        let own = tile(&red, (0, 0, 8, 8))[4 * 8 + 4];
        let mut red = red;
        red.iter_mut().for_each(Polygon::make_p3);
        assert_eq!([tile(&red, (0, 0, 8, 8))[4 * 8 + 4], own], [[234, 51, 35, 255], [255, 0, 0, 255]]);
        // a blue whose green comes to 94.65 of 255 but for the tables' steps
        assert_eq!(crate::glass::to_p3([32.0, 96.0, 224.0].map(|v| v / 255.0)).map(|v| (v * 255.0).round()), [51.0, 94.0, 216.0]);
    }

    /// A lone point, closed or not, has no line, and so no ends for a later part of the path to take.
    #[test]
    fn a_lone_point_shifts_no_ends() {
        let tree = usvg::Tree::from_str(r##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="80"><path stroke="#000" fill="none" d="M5 5M10 40H60M70 10V50"/></svg>"##, &usvg::Options::default()).unwrap();
        let usvg::Node::Path(p) = &tree.root().children()[0] else { panic!("a path") };
        let lines = chords(p.data(), &|p| (p.x as f64, p.y as f64), Split::Fine);
        assert_eq!(lines.iter().map(|l| l[0]).collect::<Vec<_>>(), [(10.0, 40.0), (70.0, 10.0)]);
        assert_eq!(tangents(p.data()), [[(1.0, 0.0); 2], [(0.0, 1.0); 2]]);
    }

    /// A stroked circle is four curves, and a wide pen has its flattened more finely.
    #[test]
    fn ring_chords() {
        let ring = |r: f32| oval(usvg::tiny_skia_path::Rect::from_ltrb(0.0, 0.0, 2.0 * r, 2.0 * r).unwrap()).unwrap();
        let count = |r, pen| (chords(&ring(r), &|p| (p.x as f64, p.y as f64), Split::Stroke(stroke_tolerance(pen)))[0].len() - 2) / 4;
        assert_eq!([(42.6, 14.0), (43.0, 14.0), (42.0, 22.0), (42.2, 30.0), (42.6, 30.0), (62.1, 38.0), (62.6, 38.0)].map(|(r, w)| count(r, w)), [9, 10, 10, 11, 12, 15, 16]);
    }

    fn drawn(body: &str) -> Result<Vec<Polygon>, String> {
        let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><defs><linearGradient id="g"><stop stop-color="#fff"/><stop offset="1"/></linearGradient></defs>{body}</svg>"##);
        svg_polygons(svg.as_bytes(), &|x, y| (x, y))
    }

    /// The levels at the corners of white strokes in Xcode's images of our own icons (docs/clean-room/icon-strokes, seed 5151), each with its layer's corner: a
    /// `<rect>`'s ramp is a pixel wide; a square's and a path's is as wide as the distance changes over 2x2 texels, which shows diagonally outside; a line on
    /// whole pixels has neither.
    #[test]
    fn stroke_corners() {
        let near = |body: &str, layer: (i32, i32), want: &[(i32, i32, i32)]| {
            let p = drawn(&body.replace("/>", " fill=\"none\" stroke=\"#fff\"/>")).unwrap();
            let (w, h) = (1024 - layer.0 as usize, 1024 - layer.1 as usize);
            let image = draw(&p, (layer.0, layer.1, w, h), (0, 0), Store::Mask);
            for &(x, y, level) in want {
                let a = image[((y - layer.1) as usize * w + (x - layer.0) as usize) * 4 + 3];
                assert!(((a * 255.0).round() as i32 - level).abs() <= 3, "{body} at {x},{y}: {} for {level}", a * 255.0);
            }
        };
        near(r#"<rect x="527.125" y="96.065" width="54.544" height="42.855" stroke-width="28.838"/>"#, (69, 66), &[(512, 81, 53), (513, 81, 75), (512, 153, 53), (596, 81, 5), (541, 110, 143), (542, 110, 122), (567, 124, 214), (567, 110, 214), (596, 153, 6)]);
        near(r#"<rect x="678" y="391" width="42" height="69" stroke-width="19"/>"#, (63, 72), &[(668, 381, 128), (729, 469, 128), (687, 400, 129), (710, 400, 128), (688, 401, 0), (730, 470, 0)]);
        near(r#"<rect x="825" y="680" width="49" height="49" stroke-width="20"/>"#, (61, 68), &[(814, 669, 40), (883, 738, 214), (834, 689, 214), (863, 718, 39), (815, 669, 0), (884, 739, 0)]);
        near(r#"<path d="M373 825H425V868H373Z" stroke-width="22"/>"#, (61, 68), &[(361, 813, 0), (362, 814, 255), (362, 878, 213), (435, 878, 214), (384, 856, 41), (413, 856, 40)]);
        near(r#"<path d="M420 402V443" stroke-width="8"/>"#, (63, 75), &[(415, 401, 0), (424, 443, 0), (416, 402, 255), (423, 442, 255), (423, 402, 255), (416, 442, 255)]);
        near(r#"<line x1="709.25" y1="399.25" x2="709.25" y2="470.375" stroke-width="24.357" stroke-linecap="square"/>"#, (69, 73), &[(697, 387, 255), (721, 387, 102), (697, 482, 183), (721, 482, 101), (722, 482, 1)]);
    }

    /// The pixel at a bevelled corner whose centre is right on the seam between a segment and the corner: the corner's where its left or top side is there
    /// (the first three), else the segment's. Xcode's levels (sheet RB0 of docs/clean-room/icon-strokes/rows.py).
    #[test]
    fn seams() {
        let near = |d: &str, pen: &str, want: &[(usize, usize, i32)]| {
            let image = draw(&drawn(&format!(r##"<path d="{d}" fill="none" stroke="#fff" stroke-width="{pen}" stroke-linejoin="bevel"/>"##)).unwrap(), (0, 0, 1024, 1024), (0, 0), Store::Mask);
            for &(x, y, level) in want {
                let a = image[(y * 1024 + x) * 4 + 3] * 255.0;
                assert!((a.round() as i32 - level).abs() <= 2, "{d} at {x},{y}: {a} for {level}");
            }
        };
        near("M550.25 157.5H517V139.25", "7.995", &[(513, 157, 241)]);
        near("M76.688 545.5H106.5V517.5", "12.179", &[(112, 545, 152), (106, 551, 152)]);
        near("M706 202.5H724.25V222", "6.867", &[(727, 202, 195)]);
        near("M580.213 265.5H605.5V288.128", "6.623", &[(605, 262, 207), (608, 265, 229)]);
        near("M612 351.699H580.5V328.25", "4.5", &[(580, 353, 253)]);
    }

    /// A filled rectangle is crisp on whole pixels; one with a side elsewhere shows in the pixel outside a corner too. Xcode's levels (sheet
    /// RF0 of docs/clean-room/icon-strokes/rows.py).
    #[test]
    fn filled_corners() {
        let near = |body: &str, want: &[(usize, usize, i32)]| {
            let image = draw(&drawn(body).unwrap(), (0, 0, 1024, 1024), (0, 0), Store::Mask);
            for &(x, y, level) in want {
                let a = image[(y * 1024 + x) * 4 + 3] * 255.0;
                assert!((a.round() as i32 - level).abs() <= 3, "{body} at {x},{y}: {a} for {level}");
            }
        };
        near(r#"<rect x="131" y="69" width="26" height="26"/>"#, &[(131, 69, 255), (156, 69, 255), (131, 94, 255), (156, 94, 255), (130, 68, 0)]);
        near(r#"<path d="M951 129H985V161H951Z"/>"#, &[(951, 129, 255), (984, 129, 255), (951, 160, 255), (984, 160, 255)]);
        near(r#"<rect x="197.5" y="68.046" width="36.5" height="42"/>"#, &[(197, 67, 11), (234, 67, 32), (234, 110, 38)]);
        near(r#"<path d="M386 70.084H433V97.084H386Z"/>"#, &[(385, 69, 25)]);
        near(r#"<rect x="193.5" y="256" width="43" height="43"/>"#, &[(193, 255, 19), (236, 255, 19)]);
    }

    /// The corners of a slanted line's quad go to 256ths of a pixel, and a point in it is moved as they are.
    #[test]
    fn slanted_lines_on_256ths() {
        let line = |body: &str| drawn(body).unwrap()[0].primitive.clone().unwrap();
        let p = line(r##"<path d="M380 394L443 457" fill="none" stroke="#fff" stroke-width="28"/>"##);
        // across an exact diagonal all four corners move alike: 15 / 2^0.5 is 10.6066, which goes to 10.60547
        let (x, y) = p.on_quad((400.5, 434.5), (380.0, 394.0), (443.0, 457.0), None);
        let across = |x: f64, y: f64| ((y - 394.0) - (x - 380.0)) / 2f64.sqrt();
        assert!((across(x, y) / across(400.5, 434.5) - 10.606601717798213 / 10.60546875).abs() < 1e-6, "{x} {y}");
        // a line of several segments isn't moved
        let p = line(r##"<path d="M380 394L443 457L500 420" fill="none" stroke="#fff" stroke-width="28"/>"##);
        assert_eq!(p.on_quad((400.5, 434.5), (380.0, 394.0), (443.0, 457.0), None), (400.5, 434.5));
    }

    /// Which whole-pixel lines have a soft edge in Xcode's images: by where they start and end.
    #[test]
    fn lines_that_fall_short() {
        for (a, b) in [(2.0, 69.0), (61.0, 128.0), (72.0, 188.0), (95.0, 270.0), (193.0, 799.0), (256.0, 914.0), (98.0, 33.0), (221.0, 22.0), (381.0, 121.0)] {
            assert!(falls_short(a, b, 0.0), "{a} to {b}");
        }
        for (a, b) in [(62.0, 129.0), (127.0, 194.0), (72.0, 189.0), (95.0, 247.5), (128.0, 61.0), (69.0, 2.0), (33.0, 98.0), (5.0, 5.0)] {
            assert!(!falls_short(a, b, 0.0), "{a} to {b}");
        }
        // from a layer's corner at 64, 73 and 63, the last with square ends of a pen of 32
        assert!(falls_short(90.0 - 64.0, 157.0 - 64.0, 0.0) && falls_short(84.0 - 73.0, 129.0 - 73.0, 0.0) && falls_short(95.0 - 63.0, 160.0 - 63.0, 16.0));
        assert!(!falls_short(90.0, 157.0, 0.0) && !falls_short(84.0, 129.0, 0.0) && !falls_short(95.0, 160.0, 16.0));
        assert_eq!([1.0, 2.0, 67.0, 65.0].map(|v| v * reciprocal(v) - 1.0), [0.0, 0.0, -f32::EPSILON / 2.0, f32::EPSILON]);
    }

    /// A filled path's edges in single precision give the areas its rings have, to less than a ten-thousandth, wherever its layer's image starts, and curves end in
    /// their own last points.
    #[test]
    fn edges_in_single_precision() {
        let path = [Piece::Move((610.123, 420.457)), Piece::Cubic([(700.9, 431.204), (655.55, 502.013), (633.871, 560.229)]), Piece::Line((588.302, 541.77)), Piece::Quadratic([(571.006, 470.91), (601.44, 455.03)]), Piece::Close];
        for corner in [(0, 0), (587, 419)] {
            let edges = Edges::new(&path, corner);
            let rings = edges.on_canvas();
            assert!(rings[0].iter().any(|p| (p.0 - 633.871).abs() < 1e-4 && (p.1 - 560.229).abs() < 1e-4));
            for y in 418..562 {
                for x in 570..690 {
                    let (own, exact) = (edges.covered(false, x as f64, y as f64), covered(&rings, false, x as f64, y as f64));
                    assert!((own - exact).abs() < 1e-4, "{x} {y} from {corner:?}: {own} for {exact}");
                }
            }
        }
    }

    /// A filled path's coverage is the same to the last bit wherever the image it is drawn into starts: its points count from its layer's corner.
    #[test]
    fn edges_count_from_the_layer() {
        let p = drawn(r##"<path d="M137.123 92.457L421.9 131.204L255.55 402.013Z" fill="#fff"/>"##).unwrap();
        let (a, b) = (draw(&p, (0, 0, 440, 440), (0, 0), Store::Halves), draw(&p, (-2, -2, 442, 442), (0, 0), Store::Halves));
        let differ = (0..440 * 440).filter(|i| a[i * 4 + 3] != b[((i / 440 + 2) * 442 + i % 440 + 2) * 4 + 3]).count();
        assert_eq!(differ, 0);
    }

    /// Where the points of two layers' paths count from: in the group's colours, in an image of a layer's own, and in the field's mask.
    #[test]
    fn corners_of_layers() {
        let layer = |layer: usize, d: &str| Polygon { layer, ..drawn(&format!(r##"<path d="{d}" fill="#fff"/>"##)).unwrap().remove(0) };
        let (a, b) = (layer(0, "M137.1 92.4L421.9 131.2L255.5 402Z"), layer(1, "M640 180.5L860.5 210L800 400.2Z"));
        let both = [a.clone(), b];
        assert_eq!([0, 1].map(|l| corner_of(l, &both, Store::Halves)), [(137, 92); 2]);
        assert_eq!([0, 1].map(|l| corner_of(l, &both, Store::Mask)), [(136, 91), (639, 179)]);
        assert_eq!(corner_of(APART, &[Polygon { layer: APART, ..a.clone() }], Store::Halves), (136, 91));
        // on a sheet that others share, from its corner: the layer's own image lies a pixel in from its place there
        assert_eq!(corner_of(0, &[Polygon { place: Some((0, 383, 20)), ..a }], Store::Mask), (137 - 383 - 1, 92 - 20 - 1));
    }

    /// Halfway between two 256ths of a pixel a path's corner goes to the even one, a rectangle's to the next.
    #[test]
    fn halves_of_256ths() {
        let at = |v: f64| v / 512.0;
        assert_eq!([257.0, 259.0, 261.0].map(|v| corner_on_256th(at(v)) * 256.0), [128.0, 130.0, 130.0]);
        assert_eq!([257.0, 259.0, 261.0].map(|v| on_256th(at(v)) * 256.0), [129.0, 130.0, 131.0]);
    }

    /// A filled path's points are those its data gives, which usvg rounds, and its own where another path has its id too.
    #[test]
    fn points_as_written() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><path id="a" d="M400.123456 300H500L460 420.654321Z"/><path id="a" d="M600.123456 300H700L660 420.654321Z"/><path d="M800.123456 300h100l-40 120.654321z"/></svg>"##;
        let firsts: Vec<_> = svg_polygons(svg.as_bytes(), &|x, y| (x, y)).unwrap().iter().map(|p| match p.path.as_ref().unwrap()[0] { Piece::Move(a) => a.0, _ => 0.0 }).collect();
        // the second path of the two with one id is the one kept
        assert_eq!(firsts, [400.123456f32 as f64, 600.123456, 800.123456]);
    }

    /// An edge whose lower end is on a row's top, to the nearest 256th of a pixel, isn't counted in that row, whose pixels to its right then lack what it
    /// covers there; one whose upper end is as near the row's bottom is.
    #[test]
    fn edges_count_by_rows() {
        let part = |low: f64, x: f64, y: f64| Edges::new(&[Piece::Move((10.25, low)), Piece::Line((30.5, 4.0)), Piece::Line((40.0, 60.0)), Piece::Close], (0, 0)).covered(false, x, y);
        // the two edges that meet there run down to it and on from it: without the first's bit its height is missing
        assert!((part(20.0015, 25.0, 20.0) - (1.0 - 0.0015)).abs() < 1e-5);
        assert!((part(20.0025, 25.0, 20.0) - 1.0).abs() < 1e-5);
        assert!((part(20.9985, 25.0, 20.0) - 1.0).abs() < 1e-5);
        let mut right = HashSet::new();
        let edges = |low: f64| Edges::new(&[Piece::Move((10.25, low)), Piece::Line((30.5, 4.0)), Piece::Line((40.0, 60.0)), Piece::Close], (0, 0));
        edges(20.0025).uneven((0, 0, 64, 64), &mut right);
        edges(20.9985).uneven((0, 0, 64, 64), &mut right);
        assert!(right.is_empty());
        edges(20.0015).uneven((0, 0, 64, 64), &mut right);
        assert_eq!(right, (10..40).map(|x| (x, 20)).collect());
    }

    /// A filled rectangle's sides go to the nearest 256th of a pixel: 0.341 to 87 of them, 0.342 to 88.
    #[test]
    fn sides_on_256ths() {
        let level = |body: &str, x: usize, y: usize| draw(&drawn(body).unwrap(), (0, 0, 1024, 1024), (0, 0), Store::Mask)[(y * 1024 + x) * 4 + 3];
        let same = |a: &str, b: &str| (level(a, 107, 110) - level(b, 107, 110)).abs() < 0.002;
        let to = |v: &str| format!(r#"<rect x="100" y="100" width="{v}" height="20"/>"#);
        assert!(same(&to("7.341"), &to("7.33984375")) && same(&to("7.342"), &to("7.34375")) && !same(&to("7.341"), &to("7.342")));
    }

    /// What of a stroke or a filled rectangle a warning names.
    #[test]
    fn edges_in_doubt() {
        use EdgeDoubt::*;
        const OPEN: Box4 = (-4096.0, -4096.0, 4096.0, 4096.0);
        let doubts = |body: &str| drawn(&body.replace("/>", " fill=\"none\" stroke=\"#fff\"/>")).unwrap()[0].edge_doubts(OPEN, Some((0, 0)));
        assert_eq!(doubts(r#"<path d="M90 421H157" stroke-width="16"/>"#), [Told]);
        assert_eq!(doubts(r#"<path d="M12 421H79" stroke-width="16"/>"#), [Soft]);
        assert_eq!(doubts(r#"<path d="M90 421H157" stroke-width="16" stroke-linecap="square"/>"#), [Told]);
        let line = &drawn(r##"<path d="M90 421H157" fill="none" stroke="#fff" stroke-width="16"/>"##).unwrap()[0];
        assert_eq!((line.edge_doubts(OPEN, None), line.edge_doubts(OPEN, Some((64, 71)))), (vec![Whole], vec![Soft]));
        assert_eq!(doubts(r#"<path d="M90 421H157V500" stroke-width="16"/>"#), [Joined]);
        assert_eq!(doubts(r#"<rect x="815" y="670" width="60" height="40" stroke-width="20"/>"#), []);
        assert_eq!(doubts(r#"<rect x="815" y="670" width="60" height="40" stroke-width="19"/>"#), [Edge, Joined]);
        assert_eq!(doubts(r#"<path d="M815 670H875V710H815Z" stroke-width="20"/>"#), []);
        assert_eq!(doubts(r#"<path d="M815 670H875V710H815Z" stroke-width="19"/>"#), [Middle, Edge]);
        assert_eq!(doubts(r#"<path d="M846 101V150" stroke-width="29" stroke-linecap="square"/>"#), [Middle, Edge]);
        assert_eq!(doubts(r#"<path d="M846 101V150" stroke-width="29"/>"#), [Edge]);
        assert_eq!(doubts(r#"<rect x="815.2" y="670" width="60" height="40" stroke-width="20"/>"#), [Edge, Joined]);
        assert_eq!(doubts(r#"<path d="M846 101L900 150" stroke-width="29"/>"#), [Edge]);
        assert_eq!(doubts(r#"<path d="M846 101L900 150" stroke-width="2.5"/>"#), [Edge]);
        assert_eq!(doubts(r#"<line x1="846" y1="101" x2="900" y2="150" stroke-width="2.5"/>"#), [Edge]);
        // written with a unit, whose digits aren't read
        assert_eq!(doubts(r#"<line x1="846px" y1="101" x2="900" y2="150" stroke-width="2.5"/>"#), [Edge, Just]);
        assert_eq!(doubts(r#"<path d="M846 101C900 101 900 150 950 150" stroke-width="16"/>"#), [Joined]);
        let fill = |body: &str, to: Box4| drawn(body).unwrap()[0].edge_doubts(to, Some((0, 0)));
        assert_eq!(fill(r#"<rect x="815.2" y="670" width="60" height="40"/>"#, OPEN), [Edge]);
        assert_eq!(fill(r#"<rect x="815" y="670" width="60" height="40"/>"#, OPEN), []);
        assert_eq!(fill(r#"<rect x="815.25" y="670.0625" width="60" height="40"/>"#, OPEN), [Edge]);
        assert_eq!(fill(r#"<rect x="815.5" y="670" width="60" height="40"/>"#, OPEN), [Edge]);
        assert_eq!(fill(r#"<path d="M815.5 670H875V710.5H815.5Z"/>"#, OPEN), [Middle, Edge]);
        assert_eq!(fill(r#"<rect x="696" y="68" width="26.004" height="26.004"/>"#, OPEN), [Edge]);
        assert_eq!(fill(r#"<rect x="696" y="68" width="26.0045" height="26.004"/>"#, OPEN), [Near, Edge]);
        assert_eq!(fill(r#"<rect x="815" y="670" width="60" height="40"/>"#, (0.0, 0.0, 850.5, 4096.0)), [Cut]);
        assert_eq!(fill(r#"<rect x="815.2" y="670" width="60" height="40" rx="4"/>"#, (0.0, 0.0, 850.5, 4096.0)), [Round]);
        assert_eq!(fill(r#"<rect x="815.2" y="670" width="60" height="2.8" rx="1"/>"#, (0.0, 0.0, 850.5, 4096.0)), [Round, Cut]);
        assert_eq!(fill(r#"<rect x="815.2" y="670" width="60" height="2.8" rx="1"/>"#, OPEN), [Round]);
        assert_eq!(fill(r#"<rect x="815.2" y="670" width="60" height="2.5" rx="1"/>"#, OPEN), [Thin]);
        assert_eq!(fill(r#"<rect x="815" y="670" width="60" height="2"/>"#, OPEN), [Thin]);
        assert_eq!(fill(r#"<path d="M815 670H875L840 710Z"/>"#, OPEN), [Round]);
        assert_eq!(doubts(r#"<circle cx="300" cy="300" r="10" stroke-width="2"/>"#), [Edge]);
        assert_eq!(doubts(r#"<circle cx="300" cy="300" r="10" stroke-width="4"/>"#), []);
    }

    /// A rectangle's stroke is a line about it, along its curves where its corners are round, and a stroke painted with a gradient is its outline, filled.
    #[test]
    fn strokes_by_paint_and_shape() {
        let lines = |body: &str| matches!(drawn(body).unwrap()[0].primitive, Some(Primitive { shape: Shape::Lines { .. }, .. }));
        assert!(lines(r##"<rect x="100" y="100" width="300" height="200" rx="40" fill="none" stroke="#fff" stroke-width="20"/>"##));
        assert!(lines(r##"<rect x="100" y="100" width="300" height="200" fill="none" stroke="#fff" stroke-width="20"/>"##));
        // but one of a square is the shape itself, as a circle's is
        assert!(!lines(r##"<rect x="100" y="100" width="200" height="200" fill="none" stroke="#fff" stroke-width="20"/>"##));
        assert!(!lines(r##"<rect x="100" y="100" width="200" height="200" rx="40" fill="none" stroke="#fff" stroke-width="20"/>"##));
        let painted = |paint: &str| drawn(&format!(r##"<path d="M100 200C100 100 300 100 300 200" fill="none" stroke="{paint}" stroke-width="20"/>"##)).unwrap()[0].primitive.is_some();
        assert_eq!((painted("#fff"), painted("url(#g)")), (true, false));
    }

    /// A wide line's flat end goes on past it no further than the pen: the other end of one that comes back there is whole.
    #[test]
    fn an_end_cuts_no_other() {
        let line = drawn(r##"<path d="M300 330C300 220 420 180 540 200C720 230 830 340 800 520C770 700 640 830 470 800C330 775 300 640 300 520" fill="none" stroke="#fff" stroke-width="60"/>"##).unwrap();
        let inside = |x, y| line[0].primitive.as_ref().unwrap().distance(x, y) > 0.0;
        assert_eq!([(280.0, 325.0), (320.0, 325.0), (280.0, 525.0), (280.0, 340.0), (280.0, 510.0)].map(|(x, y)| inside(x, y)), [true, true, true, false, false]);
    }

    /// A round pen's bounds, in a view box that single precision doesn't quite centre: on whole pixels to the last digit.
    #[test]
    fn a_round_pen_s_bounds() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="240" height="240"><g stroke="#fff" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"><path d="M12 28H58"/><rect x="12" y="18" width="46" height="34" rx="6"/></g></svg>"##;
        for p in svg_polygons(svg, &|x, y| (152.0 + 3.0 * x, 152.0 + 3.0 * y)).unwrap().iter().filter(|p| p.extent().0 < 230.0) {
            assert_eq!(pixels(p.extent()).0, 224.0);
        }
    }

    /// The opacity of a group of one shape is its paint's; of several it is not measured. A layer in a fill of its own drops every one.
    #[test]
    fn group_opacity() {
        let (one, two) = (r##"<path fill="#fff" fill-opacity=".5" d="M0 0H8V8Z"/>"##, r##"<path fill="#fff" d="M20 0H28V8Z"/>"##);
        assert_eq!(drawn(&format!(r##"<g opacity=".5"><g>{one}</g></g>"##)).unwrap()[0].opacity, 0.25);
        let both = format!(r##"<g opacity=".5">{one}{two}</g>"##);
        assert!(drawn(&both).is_err());
        let filled = all_filled(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">{both}</svg>"##).as_bytes());
        assert!(svg_polygons(&filled, &|x, y| (x, y)).unwrap().iter().all(|p| p.opacity == 1.0));
    }

    /// A shape is cut at its layer's canvas; one inside is left alone, and one outside dropped.
    #[test]
    fn cut_shapes() {
        let shapes = drawn(r##"<circle cx="10" cy="20" r="15"/><rect x="-5" y="4" width="20" height="8"/><path d="M12 12h9v9z"/><rect x="41" y="4" width="20" height="8"/>"##).unwrap();
        let cut = cut_to(shapes, (0.0, 0.0, 40.0, 40.0));
        assert_eq!(cut.len(), 3);
        assert_eq!((cut[0].extent().0, cut[0].extent().2), (0.0, 25.0));
        assert!(cut[0].primitive.is_some() && cut[0].lit_rings()[0].iter().filter(|p| p.0 == 0.0).count() == 2);
        assert!(cut[1].plain_rectangle() && cut[1].extent() == (0.0, 4.0, 15.0, 12.0));
        assert_eq!(cut[2].rings[0].len(), 3);
    }

    /// Shapes whose light at the canvas's edge isn't Xcode's to within a few hundred pixels.
    #[test]
    fn grazing_shapes() {
        let grazes = |body: &str| drawn(body).unwrap().iter().any(|p| p.grazes(1024.0));
        assert!(grazes(r##"<circle cx="200" cy="500" r="200"/>"##) && grazes(r##"<rect x="1" y="1" width="1022" height="1022"/>"##));
        assert!(!grazes(r##"<circle cx="100" cy="500" r="200"/>"##) && !grazes(r##"<rect width="1024" height="1024"/>"##) && !grazes(r##"<rect x="1" y="300" width="500" height="400"/>"##));
        assert!(grazes(r##"<rect x="2" y="300" width="500" height="400"/>"##) && !grazes(r##"<rect x="3" y="300" width="500" height="400"/>"##));
    }

    /// The level, of 255, that white shapes on black have at a pixel, in an image with this corner.
    fn level_at(polys: &[Polygon], (left, top): (i32, i32), x: i32, y: i32) -> i32 {
        let (w, h) = ((x - left) as usize + 3, (y - top) as usize + 3);
        let out = raster(polys, (left, top, w, h), (0, 0));
        let at = ((y - top) as usize * w + (x - left) as usize) * 8 + 6;
        (crate::colour::half_to_f64(u16::from_le_bytes([out[at], out[at + 1]])) * 255.0).round() as i32
    }

    /// A round shape's ramp goes a pixel past its bounds, where its block's distances change by more than a pixel's worth (Xcode: 13 above this
    /// ellipse, 12 beside the other).
    #[test]
    fn round_shapes_past_their_bounds() {
        let ellipse = |x, y, rx, ry| drawn(&format!(r##"<ellipse cx="{x}" cy="{y}" rx="{rx}" ry="{ry}" fill="#fff"/>"##)).unwrap();
        assert_eq!([343, 344].map(|x| level_at(&ellipse(344.0, 155.03, 5.0, 19.0), (68, 72), x, 135)), [13, 13]);
        assert!((level_at(&ellipse(407.0, 722.25, 19.0, 6.0), (68, 72), 387, 722) - 12).abs() <= 1);
    }

    /// A filled rectangle is crisp with sides up to 0.004 past whole pixels, and soft with one 0.001 short of one.
    #[test]
    fn a_hair_past_a_pixel() {
        let crisp = |x: f64, y: f64, w: f64, h: f64| drawn(&format!(r##"<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="#fff"/>"##)).unwrap()[0].even;
        assert!([(890.0, 71.0, 21.0, 32.0), (702.0, 387.0, 37.001, 40.0), (196.0, 72.003, 32.0, 17.0), (766.0, 575.004, 9.0, 38.0), (826.0, 640.0, 8.0, 34.004)].iter().all(|r| crisp(r.0, r.1, r.2, r.3)));
        assert!(![(766.0, 511.0, 25.0, 21.999), (829.005, 513.0, 40.0, 16.0), (700.0, 449.998, 26.004, 22.001), (133.002, 73.0, 25.005, 35.001)].iter().any(|r| crisp(r.0, r.1, r.2, r.3)));
    }

    /// Rounded rectangles that reach past their own bounds or not, as Xcode's pictures have them: the near side, the width, the height, the
    /// radius and their group's first pixel. The same one does in one group and not in another.
    #[test]
    fn rounded_rectangles_that_outgrow_themselves() {
        for (x, w, h, r, from, want) in [
            (38.25, 123.75, 189.75, 24.0, 38.0, true),
            (42.25, 123.75, 189.75, 24.0, 38.0, false),
            (41.25, 123.75, 189.75, 24.0, 41.0, true),
            (45.25, 123.75, 189.75, 24.0, 41.0, false),
            (46.75, 123.75, 189.75, 24.0, 43.0, true),
            (90.25, 123.75, 189.75, 24.0, 2.0, false),
            (133.25, 123.75, 189.75, 24.0, 133.0, true),
            (793.75, 123.75, 189.75, 24.0, 7.0, true),
            (308.25, 123.75, 189.75, 24.0, 2.0, false),
            (44.25, 100.25, 182.0, 28.0, 44.0, false),
            (44.25, 105.25, 182.0, 28.0, 44.0, true),
            (779.25, 100.25, 182.0, 28.0, 44.0, false),
            (779.25, 110.25, 182.0, 28.0, 44.0, false),
            (779.25, 105.25, 182.0, 28.0, 44.0, true),
        ] {
            let of = |x: f64, at: &dyn Fn(f64, f64) -> (f64, f64)| svg_polygons(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><rect x="{x}" y="6.75" width="{w}" height="{h}" rx="{r}" fill="#fff"/></svg>"##).as_bytes(), at).unwrap().remove(0);
            assert_eq!(of(x, &|x, y| (x, y)).outgrows(from), Some(want), "{x} {w}x{h} {r} from {from}");
            assert_eq!(of(x, &|x, y| (x * 0.8, y * 0.8)).outgrows(from), None);
        }
    }

    /// The blocks of a scaled layer start at its bounds, not at its image's corner a pixel before: these lines on whole pixels, of a layer at half its
    /// size, have soft corners where Xcode's do.
    #[test]
    fn a_scaled_layer_s_blocks() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><path d="M6 11H20M70 271H738M72 301H726" stroke="#fff" stroke-width="6"/></svg>"##;
        let line = |d: &str| String::from_utf8_lossy(svg).replace("M6 11H20M70 271H738M72 301H726", d);
        let halved = |d: &str| svg_polygons(line(d).as_bytes(), &|x, y| (256.0 + x / 2.0, 256.0 + y / 2.0)).unwrap();
        // the layer's bounds start at (259, 260)
        let mut layer: Vec<_> = ["M6 11H20", "M70 271H738", "M72 301H726"].iter().flat_map(|d| halved(d)).collect();
        start_at_outlines(&mut layer, 1024.0, None);
        assert_eq!([(290, 389), (625, 389), (290, 393), (625, 393), (291, 404), (619, 408)].map(|(x, y)| level_at(&layer, (258, 259), x, y)), [40, 40, 0, 0, 0, 40]);
    }

    /// Xcode's pixels of our own ellipse, 17 by 4.25 about (532.407, 168): it paints the row above, whose centres lie on its quad's side, and not the one below.
    #[test]
    fn an_ellipse_s_quad() {
        let svg = drawn(r##"<ellipse cx="532.407" cy="168" rx="17" ry="4.25" fill="#fff"/>"##).unwrap();
        let row = |y: i32| (527..538).map(|x| level_at(&svg, (67, 82), x, y)).collect::<Vec<_>>();
        assert_eq!(row(172), [0; 11]);
        assert!(row(163).iter().zip([5, 16, 26, 34, 38, 40, 39, 33, 25, 13, 6]).all(|(a, b)| (a - b).abs() <= 2), "{:?}", row(163));
    }

    /// Rectangles cut by a clip that is one too, on a macOS canvas of 104: 27.5 units high cut to 24.5, 2.49 pixels, and one that is 2.39 pixels before
    /// it is cut to 1.27. Both are the rectangle they share, drawn as a path: Xcode's pixels, white on black, inside it and along the sides the light
    /// leaves alone (the bottom, and the right of the first).
    #[test]
    fn a_thin_rectangle_a_clip_leaves() {
        let of = |x: f64, y: f64, w: f64, h: f64, (cw, ch): (f64, f64)| {
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><clipPath id="c"><rect x="{x}" y="{y}" width="{cw}" height="{ch}"/></clipPath><g clip-path="url(#c)"><rect x="{x}" y="{y}" width="{w}" height="{h}" fill="#FFFFFF"/></g></svg>"##);
            let shapes = svg_in_a_fill(svg.as_bytes(), &|x, y| (x * 104.0 / 1024.0, y * 104.0 / 1024.0)).unwrap();
            assert!(shapes.iter().all(|p| p.clips.is_empty() && p.primitive.is_none()));
            shapes
        };
        let (first, second) = (of(670.5, 30.5, 67.5, 27.5, (54.5, 24.5)), of(30.5, 158.5, 84.5, 23.5, (79.5, 12.5)));
        for (shapes, x, y, xcode) in [(&first, 69, 4, 255), (&first, 70, 4, 255), (&first, 73, 4, 162), (&first, 69, 5, 149), (&second, 4, 17, 94), (&second, 5, 17, 94), (&second, 5, 18, 0)] {
            let ours = level_at(shapes, (0, 0), x, y);
            assert!((ours - xcode).abs() <= 1, "({x}, {y}): {ours}, Xcode {xcode}");
        }
        // one that isn't thin keeps its formula
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><clipPath id="c"><rect x="100" y="100" width="200" height="300"/></clipPath><g clip-path="url(#c)"><rect x="150" y="50" width="400" height="200" fill="#FFFFFF"/></g></svg>"##;
        let shapes = svg_in_a_fill(svg, &|x, y| (x, y)).unwrap();
        assert!(shapes[0].plain_rectangle() && shapes[0].extent() == (150.0, 100.0, 300.0, 250.0));
    }

    /// Xcode's pixels of thin lines of our own, in a layer at a quarter of its size at (385, 377).
    #[test]
    fn thin_lines_of_a_scaled_layer() {
        let thin = |d: &str, pen: f64| {
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><rect width="9" height="9" fill="#fff"/><path d="{d}" fill="none" stroke="#fff" stroke-width="{pen}"/></svg>"##);
            let mut line = svg_polygons(svg.as_bytes(), &|x, y| (385.0 + x / 4.0, 377.0 + y / 4.0)).unwrap();
            thin_strokes(&mut line, true, true);
            start_at_outlines(&mut line, 1024.0, None);
            line
        };
        let near = |line: &[Polygon], x: i32, y: i32, rows: &[&[i32]]| {
            for (j, row) in (0..).zip(rows) {
                let ours: Vec<_> = (0..row.len() as i32).map(|i| level_at(line, (384, 376), x + i, y + j)).collect();
                assert!(ours.iter().zip(*row).all(|(a, b)| (a - b).abs() <= 1), "row {}: {ours:?}, Xcode {row:?}", y + j);
            }
        };
        near(&thin("M523 98H541", 8.0), 515, 400, &[&[32, 128, 127, 127, 128, 31, 0], &[63, 255, 255, 255, 255, 64, 1], &[32, 128, 127, 128, 128, 32, 0]]);
        // a pen of half a pixel is a whole one at half its opacity
        near(&thin("M640 169H667", 2.0), 544, 418, &[&[0, 33, 32, 32, 32, 31, 32, 25, 0], &[0, 95, 96, 96, 95, 96, 95, 72, 0], &[0; 9]]);
        near(&thin("M145.138 74.5L162.5 102.25", 7.0), 420, 395, &[&[21, 123, 77, 0], &[60, 238, 185, 28], &[1, 139, 255, 126], &[0, 42, 198, 225]]);
        // a pen of 2.75 pixels isn't thin
        assert!(matches!(&thin("M523 98H541", 11.0)[1].primitive, Some(Primitive { shape: Shape::Lines { ramp: Edge::Block, .. }, .. })));
    }

    /// Shapes of our own as Xcode drew them, one for each way of drawing seen in our icons.
    #[test]
    fn shapes_as_xcode_draws_them() {
        let (mut off, mut shapes) = (Vec::new(), 0);
        for line in include_str!("../data/layer_shapes.txt").lines().filter(|l| !l.starts_with('#')) {
            let [what, layer, body, patch, pixels] = line.split('|').collect::<Vec<_>>()[..] else { panic!("{line}") };
            let n = |s: &str| s.split(' ').map(|v| v.parse::<f64>().unwrap()).collect::<Vec<_>>();
            let (l, p) = (n(layer), n(patch));
            let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" fill="none">{body}</svg>"##);
            let mut polys = svg_polygons(svg.as_bytes(), &|x, y| (l[1] + l[0] * x, l[2] + l[0] * y)).unwrap();
            thin_strokes(&mut polys, l[5] == 1.0, l[6] == 1.0);
            polys.iter_mut().for_each(|q| q.from = Some((l[3] as i32, l[4] as i32)));
            let levels: Vec<_> = pixels.as_bytes().chunks(2).map(|h| i32::from_str_radix(std::str::from_utf8(h).unwrap(), 16).unwrap()).collect();
            let (x, y, w) = (p[0] as i32, p[1] as i32, p[2] as usize);
            let out = raster(&polys, (x, y, w, levels.len() / w), (0, 0));
            let ours = out.chunks(8).map(|t| (crate::colour::half_to_f64(u16::from_le_bytes([t[6], t[7]])) * 255.0).round() as i32);
            let worst = ours.zip(&levels).map(|(a, b)| (a - b).abs()).max().unwrap();
            shapes += 1;
            if worst > 2 {
                off.push((what, worst));
            }
        }
        assert_eq!((shapes, off), (114, vec![]));
    }

    /// Two shapes of a layer with a fill of its own, cut by its canvas: Xcode has 107 where that covers 0.6 of a pixel, its coverage taken twice.
    #[test]
    fn shapes_of_one_fill_cut_by_their_canvas() {
        let two = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><path d="M900 70H1050V95H900Z" fill="#fff"/><path d="M100 70H150V95H100Z" fill="#fff"/></svg>"##;
        let to = (13.0, 66.0, 934.6, 987.6);
        let mut shapes = cut_to(svg_polygons(two.as_bytes(), &|x, y| (13.0 + 0.9 * x, 66.0 + 0.9 * y)).unwrap(), to);
        shapes.iter_mut().for_each(|p| p.within = Some(Primitive::upright(to)));
        start_at_outlines(&mut shapes, 1024.0, None);
        assert!((level_at(&shapes, (100, 128), 934, 135) - 107).abs() <= 1);
    }
}
