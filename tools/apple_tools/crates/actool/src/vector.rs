//! Vector images, PDF and SVG: Xcode stores each as it is in a Vector
//! rendition (layout 9) and also draws it into a bitmap at each of the
//! platform's scales. Opaque fills and SVGs' plain strokes are drawn as
//! CoreGraphics draws them (crate::cgraster, crate::cgstroke); an image with
//! anything else is drawn by resvg or hayro and compiles only relaxed
//! (`--config=relax_actool_vector`; docs/clean-room/actool.md, "Vector
//! images' bitmaps").

use crate::icon::{data_csi, tlv, LAYOUT_VECTOR};
use crate::image::Rgba;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Pdf,
    Svg,
}

impl Kind {
    /// The kind of a file Xcode takes as vector content, by its extension.
    pub fn of(filename: &str) -> Option<Kind> {
        let lower = filename.to_ascii_lowercase();
        if lower.ends_with(".pdf") {
            Some(Kind::Pdf)
        } else if lower.ends_with(".svg") {
            Some(Kind::Svg)
        } else {
            None
        }
    }
}

/// A vector image's size in points: an SVG's as crate::icon reads it (its
/// width and height, or its view box), a PDF's first page's (its crop box,
/// rotated).
pub fn size(kind: Kind, data: &[u8]) -> Result<(f64, f64), String> {
    let (w, h) = match kind {
        Kind::Svg => crate::icon::svg_size(data)?,
        Kind::Pdf => {
            let pdf = hayro::hayro_syntax::Pdf::new(data.to_vec()).map_err(|e| format!("not a PDF Xcode could read ({e:?})"))?;
            let pages = pdf.pages();
            if pages.len() != 1 {
                return Err(format!("a PDF of {} pages is not supported by this actool", pages.len()));
            }
            let (w, h) = pages[0].render_dimensions();
            (w as f64, h as f64)
        }
    };
    // An SVG under a point wide draws as wide as its content (one probe).
    if !(w >= 1.0 && h >= 1.0 && w <= 10_000.0 && h <= 10_000.0) {
        return Err(format!("a vector image of {w} x {h} points is not supported by this actool"));
    }
    Ok((w, h))
}

/// The pixels a side of `points` takes at `scale`: a PDF's rounded to the
/// nearest (halves up), an SVG's up (fourteen probes, 0.6 to 170.05
/// points).
pub fn pixels(kind: Kind, points: f64, scale: f64) -> u32 {
    let v = points * scale;
    match kind {
        Kind::Pdf => (v + 0.5).floor() as u32,
        Kind::Svg => (v - 1e-9).ceil() as u32,
    }
}

/// The pixels of the image a bitmap's slice says it holds: a side of
/// `points` at `scale` rounded to the nearest, halves up, for both kinds.
/// An SVG's bitmap is rounded up, so its slice can be a pixel short of it
/// (ten probes).
pub fn slice_pixels(points: f64, scale: f64) -> u32 {
    (points * scale + 0.5).floor() as u32
}

/// The image drawn at `scale` (its size in points, `points`, times it)
/// into a bitmap of `pixels`, transparent where it paints nothing; and
/// whether everything in it is of a kind measured the same as Xcode's.
pub fn render(kind: Kind, data: &[u8], points: (f64, f64), scale: f64, pixels: (u32, u32)) -> Result<(Rgba, bool), String> {
    render_in(kind, data, points, scale, pixels, false)
}

/// Whether an image has a path of rectangles that touches its lower edge and
/// also goes below it, or whose points on the edge aren't at one height (its
/// last beside its first, say). Of 846 random images of rectangles 2 weren't
/// Xcode's, both among the 16 such; the 92 with every point on the edge
/// exactly on it, and none below, all were.
pub fn uneven_at_foot(kind: Kind, data: &[u8], points: (f64, f64), scale: f64) -> bool {
    use crate::cgraster::Element;
    fn any(fills: &[crate::pdf::Fill], scale: f64) -> bool {
        fills.iter().any(|f| {
            if let Some(l) = &f.layer {
                return any(&l.fills, scale) || l.mask.as_ref().is_some_and(|m| any(&m.fills, scale));
            }
            // The corners, each path apart; None at a curve.
            let mut shapes: Vec<Vec<(f64, f64)>> = Vec::new();
            for e in f.clip.iter().flat_map(|c| &c.path).chain(outline(f, scale).0.iter()) {
                match *e {
                    Element::Move(p) => shapes.push(vec![(p.x * scale, p.y * scale)]),
                    Element::Line(p) => match shapes.last_mut() {
                        Some(shape) => shape.push((p.x * scale, p.y * scale)),
                        None => return false,
                    },
                    Element::Close => {}
                    _ => return false,
                }
            }
            shapes.retain(|s| s.len() > 1);
            const NEAR: f64 = 1.0 / 64.0;
            let upright = shapes.iter().all(|s| (0..s.len()).all(|i| {
                let (a, b) = (s[i], s[(i + 1) % s.len()]);
                (a.0 - b.0).abs() < NEAR || (a.1 - b.1).abs() < NEAR
            }));
            let heights = || shapes.iter().flatten().map(|p| p.1);
            let foot: Vec<f64> = heights().filter(|y| y.abs() < NEAR).collect();
            upright && foot.first().is_some_and(|first| foot.iter().any(|y| y != first) || heights().any(|y| y <= -NEAR))
        })
    }
    match kind {
        Kind::Svg => crate::svgfills::fills(data, scale, points.1, false).is_some_and(|(f, _)| any(&f, 1.0)),
        Kind::Pdf => crate::pdf::fills(data).is_some_and(|(f, _)| any(&f, scale)),
    }
}

/// Whether an image drawn as `render` does has a pixel that hangs on edges on
/// each other, or nearly, taken in a way not certain
/// (cgraster::twins_in_doubt).
pub fn twins_in_doubt(kind: Kind, data: &[u8], points: (f64, f64), scale: f64, pixels: (u32, u32)) -> bool {
    hangs(kind, data, points, scale, pixels, &crate::cgraster::twins_in_doubt)
}

/// Whether it has a pixel that hangs on a cut in doubt, where edges cross or
/// touch at one place (cgraster::cuts_in_doubt).
pub fn cuts_in_doubt(kind: Kind, data: &[u8], points: (f64, f64), scale: f64, pixels: (u32, u32)) -> bool {
    hangs(kind, data, points, scale, pixels, &crate::cgraster::cuts_in_doubt)
}

/// What tells of a shape, its canvas and rule, whether a pixel hangs on
/// something not certain.
type Doubt = dyn Fn(&[Vec<crate::cgraster::Point>], usize, usize, crate::cgraster::Rule) -> bool;

/// Whether any shape of `fills` or clip they go through is in `doubt`.
fn any_hangs(fills: &[crate::pdf::Fill], scale: f64, (w, h): (u32, u32), doubt_of: &Doubt) -> bool {
    use crate::cgraster::{polygons, Element, Rule};
    fills.iter().any(|f| {
        let doubt = |path: &[Element], even_odd: bool| doubt_of(&polygons(&scaled(path, scale)), w as usize, h as usize, if even_odd { Rule::EvenOdd } else { Rule::NonZero });
        let clip = f.clip.as_ref().is_some_and(|c| doubt(&c.path, c.even_odd));
        if let Some(l) = &f.layer {
            return clip || any_hangs(&l.fills, scale, (w, h), doubt_of) || l.mask.as_ref().is_some_and(|m| any_hangs(&m.fills, scale, (w, h), doubt_of));
        }
        clip || doubt(&outline(f, scale).0, f.even_odd)
    })
}

fn hangs(kind: Kind, data: &[u8], points: (f64, f64), scale: f64, pixels: (u32, u32), doubt: &Doubt) -> bool {
    match kind {
        Kind::Svg => crate::svgfills::fills(data, scale, points.1, false).is_some_and(|(f, _)| any_hangs(&f, 1.0, pixels, doubt)),
        Kind::Pdf => crate::pdf::fills(data).is_some_and(|(f, _)| any_hangs(&f, scale, pixels, doubt)),
    }
}

/// Whether a PDF paints a shape straight through a soft mask: such a one can be
/// a level off in a few edge pixels, though it's right without the mask (2 of
/// 513 random catalogs; why isn't known). One whose sides are all upright or
/// level has no such edge.
pub fn through_mask(kind: Kind, data: &[u8]) -> bool {
    use crate::cgraster::Element;
    fn any(fills: &[crate::pdf::Fill]) -> bool {
        let upright = |f: &crate::pdf::Fill| {
            f.stroke.is_none() && f.path.iter().all(|e| !matches!(e, Element::Cubic(..) | Element::Quadratic(..)))
                && crate::cgraster::polygons(&f.path).iter().all(|p| (0..p.len()).all(|i| { let (a, b) = (p[i], p[(i + 1) % p.len()]); a.x == b.x || a.y == b.y }))
        };
        fills.iter().filter_map(|f| f.layer.as_ref()).any(|l| {
            l.direct && l.mask.is_some() && !l.fills.iter().all(upright) || any(&l.fills) || l.mask.as_ref().is_some_and(|m| any(&m.fills))
        })
    }
    matches!(kind, Kind::Pdf) && crate::pdf::fills(data).is_some_and(|(f, _)| any(&f))
}

/// A symbol's glyph, `points` in size, drawn at `scale` as an SVG is, but
/// at that very scale from its top at its height (its SVG's numbers are
/// rounded, its view box's too, and not fitted to the size), and clipped to
/// its size: where the bitmap is rounded up, the top row and right column
/// show only the part of a pixel it covers.
pub fn render_glyph(svg: &[u8], points: (f64, f64), scale: f64, pixels: (u32, u32)) -> Result<(Rgba, bool), String> {
    render_in(Kind::Svg, svg, points, scale, pixels, true)
}

fn render_in(kind: Kind, data: &[u8], points: (f64, f64), scale: f64, pixels: (u32, u32), glyph: bool) -> Result<(Rgba, bool), String> {
    let (width, height) = pixels;
    let premultiplied: Vec<u8> = match kind {
        Kind::Svg => {
            let tree = usvg::Tree::from_data(data, &usvg::Options::default()).map_err(|e| e.to_string())?;
            // Opaque fills, drawn as CoreGraphics draws a PDF of them (Xcode
            // draws the two the same: probes of a PDF and an SVG of one
            // drawing at 1x, 2x and 3x). Read in double precision where this
            // actool can (crate::svgfills), else from usvg's float32 paths.
            // Clipped to its size, which shows where that ends inside a pixel
            // (a PDF's page isn't: 146 of 146 plain fills).
            let size = (points.0 * scale, points.1 * scale);
            let clip = (glyph || size.0.fract() != 0.0 || size.1.fract() != 0.0).then_some(size);
            let own = (tree.size().width() as f64, tree.size().height() as f64);
            let fills = crate::svgfills::fills(data, scale, points.1, glyph).or_else(|| svg_fills(tree.root(), (scale * points.0 / own.0, scale * points.1 / own.1), own.1).map(|f| (f, false)));
            if let Some((fills, known)) = fills {
                let (drawn, exact) = draw_fills(&fills, 1.0, clip, glyph, width as usize, height as usize);
                // (A glyph with a cut in doubt isn't warned of, but refused.)
                let exact = exact && !(glyph && any_hangs(&fills, 1.0, pixels, &crate::cgraster::cuts_in_doubt));
                return Ok((straight(drawn, width, height), known && exact));
            }
            let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or("an empty image")?;
            let s = scale as f32;
            let fit = tiny_skia::Transform::from_scale(s * points.0 as f32 / tree.size().width(), s * points.1 as f32 / tree.size().height());
            resvg::render(&tree, fit, &mut pixmap.as_mut());
            pixmap.take()
        }
        // A page of opaque fills, drawn as CoreGraphics draws it, from the
        // bitmap's lower left corner (its top a fraction of a pixel short of
        // the bitmap's, where the bitmap is rounded up: probes of pages of
        // 200.5 x 150.75 and 200.25 x 150.5 points, a PDF's and an SVG's the
        // same).
        Kind::Pdf => {
            if let Some((fills, _)) = crate::pdf::fills(data) {
                let (drawn, exact) = draw_fills(&fills, scale, None, false, width as usize, height as usize);
                return Ok((straight(drawn, width, height), exact));
            }
            use hayro::hayro_interpret::util::TransformExt;
            use hayro::vello_cpu;
            let pdf = hayro::hayro_syntax::Pdf::new(data.to_vec()).map_err(|e| format!("not a PDF Xcode could read ({e:?})"))?;
            let pages = pdf.pages();
            let page = &pages[0];
            let (w, h) = (u16::try_from(width).map_err(|_| "too wide")?, u16::try_from(height).map_err(|_| "too tall")?);
            let mut ctx = vello_cpu::RenderContext::new(w, h);
            let transform = hayro::kurbo::Affine::scale(scale) * page.initial_transform(true).to_kurbo();
            let cache = hayro::RenderCache::new();
            hayro::render_into(page, &cache, &Default::default(), &Default::default(), &mut ctx, transform);
            ctx.flush();
            let mut pixmap = vello_cpu::Pixmap::new(w, h);
            let settings = vello_cpu::RasterizerSettings { target_init: vello_cpu::TargetInit::Clear(vello_cpu::color::palette::css::TRANSPARENT), ..Default::default() };
            ctx.render_with(&mut pixmap, &mut vello_cpu::Resources::default(), settings);
            pixmap.data_as_u8_slice().to_vec()
        }
    };
    Ok((straight(premultiplied, width, height), false))
}

/// Straight alpha, as a PNG's pixels are (premultiplying again gives every
/// premultiplied value back).
fn straight(premultiplied: Vec<u8>, width: u32, height: u32) -> Rgba {
    let mut out = Vec::with_capacity(premultiplied.len());
    for p in premultiplied.chunks_exact(4) {
        let a = p[3] as u32;
        let c = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a / 2) / a).min(255) as u8 };
        out.extend_from_slice(&[c(p[0]), c(p[1]), c(p[2]), p[3]]);
    }
    Rgba { width: width as usize, height: height as usize, data: out }
}

/// An SVG's paths as fills in pixels, y up from its bottom edge (`height`,
/// in its own units), when all it draws is opaque
/// fills of a colour (no strokes, gradients, clips, masks, filters, group
/// opacity, images or text, and no quadratic curves); None otherwise.
fn svg_fills(group: &usvg::Group, fit: (f64, f64), height: f64) -> Option<Vec<crate::pdf::Fill>> {
    use crate::cgraster::{Element, Point};
    if group.opacity().get() != 1.0 || group.clip_path().is_some() || group.mask().is_some() || !group.filters().is_empty() || group.blend_mode() != usvg::BlendMode::Normal {
        return None;
    }
    let mut out = Vec::new();
    for node in group.children() {
        match node {
            usvg::Node::Group(g) => out.extend(svg_fills(g, fit, height)?),
            usvg::Node::Path(p) if !p.is_visible() => {}
            usvg::Node::Path(p) => {
                let fill = p.fill()?;
                let usvg::Paint::Color(c) = fill.paint() else { return None };
                if p.stroke().is_some() || fill.opacity().get() != 1.0 {
                    return None;
                }
                let t = p.abs_transform();
                let at = |q: usvg::tiny_skia_path::Point| {
                    let (x, y) = (q.x as f64, q.y as f64);
                    let (x, y) = (t.sx as f64 * x + t.kx as f64 * y + t.tx as f64, t.ky as f64 * x + t.sy as f64 * y + t.ty as f64);
                    Point { x: x * fit.0, y: (height - y) * fit.1 }
                };
                let mut path = Vec::new();
                for s in p.data().segments() {
                    use usvg::tiny_skia_path::PathSegment;
                    path.push(match s {
                        PathSegment::MoveTo(a) => Element::Move(at(a)),
                        PathSegment::LineTo(a) => Element::Line(at(a)),
                        PathSegment::CubicTo(a, b, c) => Element::Cubic(at(a), at(b), at(c)),
                        PathSegment::Close => Element::Close,
                        PathSegment::QuadTo(..) => return None,
                    });
                }
                out.push(crate::pdf::Fill { path, even_odd: fill.rule() == usvg::FillRule::EvenOdd, clip: None, stroke: None, colour: [c.red, c.green, c.blue, 255], gradient: None, layer: None });
            }
            _ => return None,
        }
    }
    Some(out)
}

/// The path a fill or stroke fills, and whether a stroke's outline is of a
/// kind that always matched, at `scale`: over a pixel wide (not by a
/// rounding of the transform), and outlined before a CTM mirrors it.
fn outline(f: &crate::pdf::Fill, scale: f64) -> (std::borrow::Cow<'_, [crate::cgraster::Element]>, bool) {
    let Some(s) = &f.stroke else { return (f.path.as_slice().into(), true) };
    let turned = |path: &[crate::cgraster::Element]| if s.mirrored { crate::svgfills::mirrored(path, 1.0) } else { path.to_vec() };
    let width = s.width * scale;
    let (path, sure) = crate::cgstroke::stroke(&turned(&scaled(&f.path, scale)), width, &s.style, s.plain);
    (scaled(&turned(&path), 1.0 / scale).into(), sure && width > 1.0 + 1e-4)
}

/// A path at `scale`.
fn scaled(path: &[crate::cgraster::Element], scale: f64) -> Vec<crate::cgraster::Element> {
    use crate::cgraster::{Element, Point};
    let px = |p: Point| Point { x: p.x * scale, y: p.y * scale };
    path.iter()
        .map(|e| match *e {
            Element::Move(p) => Element::Move(px(p)),
            Element::Line(p) => Element::Line(px(p)),
            Element::Cubic(a, b, c) => Element::Cubic(px(a), px(b), px(c)),
            Element::Quadratic(a, b) => Element::Quadratic(px(a), px(b)),
            Element::Close => Element::Close,
        })
        .collect()
}

/// A path in the pixels of a canvas with its corner at `at`.
fn moved(mut path: Vec<crate::cgraster::Element>, at: (usize, usize)) -> Vec<crate::cgraster::Element> {
    use crate::cgraster::Element;
    for p in path.iter_mut().filter(|_| at != (0, 0)).flat_map(|e| match e {
        Element::Move(p) | Element::Line(p) => vec![p],
        Element::Quadratic(a, p) => vec![a, p],
        Element::Cubic(a, b, p) => vec![a, b, p],
        Element::Close => Vec::new(),
    }) {
        // (In single precision first: the other way round one of some 1,700
        // bitmaps of ours was a level off.)
        p.x = f64::from(p.x as f32) - at.0 as f64;
        p.y = f64::from(p.y as f32) - at.1 as f64;
    }
    path
}

/// A page's fills drawn as CoreGraphics draws them into an 8-bit
/// premultiplied sRGB bitmap at `scale`: each one's coverage
/// (crate::cgraster), each channel composited as `c · a / 255` plus
/// `d · (255 − a) / 255`, `a` the source's own alpha by then, each rounded to
/// the nearest, over what is there
/// (24,576 channels of an SVG's and a PDF's bitmaps, over clear and
/// translucent pixels; opaque ones by whole catalogs). Rows top first; and
/// whether every fill's coverage is of a kind measured exact. A `clip` is a
/// rectangle of that size from the lower left corner, a glyph's `own` box or an
/// SVG's size.
fn draw_fills(fills: &[crate::pdf::Fill], scale: f64, clip: Option<(f64, f64)>, own: bool, width: usize, height: usize) -> (Vec<u8>, bool) {
    draw_over(fills, scale, clip, own, width, height, (0, 0), false)
}

/// `draw_fills`, or a mask's fills: there what is painted is rounded up, and
/// what is below shows through rounded down (62 sets of ours of a level, an
/// alpha and an edge over each other, and every pair of levels, none off).
/// The canvas has its lower left corner at `at` in the bitmap.
fn draw_over(fills: &[crate::pdf::Fill], scale: f64, clip: Option<(f64, f64)>, own: bool, width: usize, height: usize, at: (usize, usize), in_mask: bool) -> (Vec<u8>, bool) {
    use crate::cgraster::{clip_rect, coverage, coverage_in, coverage_through, is_rect, pixel_box, polygons, Rule};
    // A path in this canvas' pixels.
    let scaled = |path: &[crate::cgraster::Element], scale: f64| moved(scaled(path, scale), at);
    let (mut out, mut sure) = (vec![0u8; width * height * 4], true);
    // Premultiplied `c`, scaled by `a`, over `d`.
    let over = |c: [u8; 4], a: u8, d: &mut [u8]| {
        let c = c.map(|c| (c as u32 * a as u32 + if in_mask { 254 } else { 127 }) / 255);
        let alpha = c[3];
        for (c, d) in c.iter().zip(d) {
            *d = (c + (*d as u32 * (255 - alpha) + if in_mask { 0 } else { 127 }) / 255) as u8;
        }
    };
    // A group's or a mask's fills on a canvas of their own, cut to the pixels
    // of a box (which shows where the outline crosses itself or that box).
    let apart = |fills: &[crate::pdf::Fill], ((x0, x1), (y0, y1)): ((usize, usize), (usize, usize)), in_mask: bool| {
        if (x0, y0, x1, y1) == (0, 0, width, height) {
            return draw_over(fills, scale, clip, own, width, height, at, in_mask);
        }
        let mut whole = vec![0u8; width * height * 4];
        if x0 >= x1 || y0 >= y1 {
            return (whole, true);
        }
        let (drawn, sure) = draw_over(fills, scale, clip, own, x1 - x0, y1 - y0, (at.0 + x0, at.1 + y0), in_mask);
        for (row, from) in drawn.chunks_exact((x1 - x0) * 4).enumerate() {
            let to = ((height - y1 + row) * width + x0) * 4;
            whole[to..to + from.len()].copy_from_slice(from);
        }
        (whole, sure && clip.is_none())
    };
    for f in fills {
        if let Some(l) = &f.layer {
            // What it's painted through: its clip's coverage, or a painting's own
            // straight through its mask, then the mask, rounded down where
            // either is a rectangle's (measured in 45 sets of up to 4,096 pairs
            // of levels, none off).
            let mut through = vec![255u8; width * height];
            let straight = l.fills.first().filter(|_| l.direct);
            let rect = |p: &[crate::cgraster::Element]| is_rect(&polygons(&scaled(p, scale)), width, height);
            let mut upright = false;
            // It's all drawn on the pixels the clip's box touches that the
            // mask's box does too: beside them nothing is painted.
            let mut side = |v: f64, n: usize, up: bool| {
                let whole = (v - v.round()).abs() < 1e-6;
                sure &= !whole || v == v.round() || v < 0.5 || v > n as f64 - 0.5;
                (if whole { v.round() } else if up { v.ceil() } else { v.floor() }).clamp(0.0, n as f64) as usize
            };
            let ((x0, x1), (y0, y1)) = l.mask.as_ref().map_or(((0, width), (0, height)), |m| {
                let [a, b, c, d] = m.bounds.map(|v| v * scale);
                let (x, y) = (at.0 as f64, at.1 as f64);
                ((side(a - x, width, false), side(c - x, width, true)), (side(b - y, height, false), side(d - y, height, true)))
            });
            let ((a, c), (b, d)) = f.clip.as_ref().map_or(((0, width), (0, height)), |c| pixel_box(&polygons(&scaled(&c.path, scale)), width, height));
            let canvas = ((x0.max(a), x1.min(c)), (y0.max(b), y1.min(d)));
            let (layer, known) = match straight {
                Some(f) => {
                    let white = crate::pdf::Fill { colour: [255; 4], ..f.clone() };
                    let (drawn, known) = apart(&[white], canvas, in_mask);
                    through.iter_mut().zip(drawn.chunks_exact(4)).for_each(|(t, p)| *t = p[3]);
                    upright = f.stroke.is_none() && rect(&f.path) || f.clip.as_ref().is_some_and(|c| rect(&c.path));
                    (Vec::new(), known)
                }
                None => apart(&l.fills, canvas, in_mask),
            };
            sure &= known;
            if let Some(c) = &f.clip {
                let path = scaled(&c.path, scale);
                let (rows, known) = match c.rect.then(|| clip_rect(&path, width, height, None)).flatten() {
                    Some((rows, _, known)) => (rows, known),
                    None => coverage(&polygons(&path), width, height, if c.even_odd { Rule::EvenOdd } else { Rule::NonZero }),
                };
                sure &= known;
                through.iter_mut().zip(rows.iter().rev().flatten()).for_each(|(t, c)| *t = *c);
                upright = rect(&c.path);
            }
            if let Some(m) = &l.mask {
                let (drawn, known) = apart(&m.fills, ((x0, x1), (y0, y1)), true);
                sure &= known;
                for (i, (t, p)) in through.iter_mut().zip(drawn.chunks_exact(4)).enumerate() {
                    if !(x0..x1).contains(&(i % width)) || !(y0..y1).contains(&(height - 1 - i / width)) {
                        *t = 0;
                        continue;
                    }
                    let v = if m.luminosity { p[0] } else { p[3] };
                    *t = ((*t as u32 * v as u32 + if upright { 0 } else { 127 }) / 255) as u8;
                }
            }
            for (i, (t, d)) in through.iter().zip(out.chunks_exact_mut(4)).enumerate() {
                let c = straight.map_or_else(|| std::array::from_fn(|k| ((layer[i * 4 + k] as u32 * l.opacity as u32 + if in_mask { 254 } else { 127 }) / 255) as u8), |f| f.colour);
                // (In a mask it goes through a clip as through a mask, and what
                // is below shows through as ever there.)
                if in_mask && f.clip.is_some() {
                    let c = c.map(|c| (c as u32 * *t as u32 + if upright { 0 } else { 127 }) / 255);
                    for (k, d) in d.iter_mut().enumerate() {
                        *d = (c[k] + *d as u32 * (255 - c[3]) / 255) as u8;
                    }
                    continue;
                }
                over(c, *t, d);
            }
            continue;
        }
        let (path, known) = outline(f, scale);
        sure &= known;
        let path = scaled(&path, scale);
        let rule = if f.even_odd { Rule::EvenOdd } else { Rule::NonZero };
        let polys = polygons(&path);
        // A gradient fills the canvas through its shape as a clip.
        let rect = f.gradient.as_ref().filter(|g| g.boxes != Some(false)).and_then(|_| clip_rect(&path, width, height, clip));
        let (rows, exact) = match (&rect, clip) {
            _ if f.clip.is_some() => {
                let c = f.clip.as_ref().unwrap();
                let rule_of = if c.even_odd { Rule::EvenOdd } else { Rule::NonZero };
                coverage_through((&scaled(&c.path, scale), rule_of, c.rect), &polys, rule, width, height)
            }
            (Some((rows, _, sure)), _) => (rows.clone(), *sure && f.gradient.as_ref().is_some_and(|g| g.boxes.is_some())),
            (None, Some(clip)) => coverage_in(&polys, width, height, rule, clip, own),
            (None, None) => coverage(&polys, width, height, rule),
        };
        // The pixel at the top left of the shape's box, in the bitmap, where
        // the dither starts: the box of what the canvas' rows leave of the
        // shape, to 1/4096 of a pixel (moving a corner over a pixel's edge,
        // the dither moved 1/8192 past it).
        let (left, right, top) = within(&polys, height as f64).iter().flatten().fold((f64::MAX, f64::MIN, f64::MIN), |b, p| (b.0.min(p.x), b.1.max(p.x), b.2.max(p.y)));
        let (left, right, top) = rect.map_or((left, right, top), |(_, [x0, _, x1, y1], _)| (x0, x1, y1));
        let corner_of = |off: f64| (((left + off) * 4096.0).round().max(0.0) as usize / 4096, height - (((top - off) * 4096.0).round().max(0.0) as usize).div_ceil(4096).min(height));
        let corner = corner_of(0.0);
        let exact = exact && (f.gradient.is_none() || corner_of(-4e-6) == corner && corner_of(4e-6) == corner);
        let across = (right.max(0.0).ceil() as usize).min(width).saturating_sub(corner.0);
        sure &= exact;
        for (y, row) in rows.iter().enumerate() {
            let at = (height - 1 - y) * width * 4;
            let source = f.gradient.as_ref().map(|g| g.row(height - 1 - y, height, corner, across));
            for (x, &a) in row.iter().enumerate().filter(|(_, a)| **a != 0) {
                // A gradient's own pixel, then the coverage.
                let (colour, known) = source.as_ref().map_or((f.colour, true), |s| s.get(x.wrapping_sub(corner.0)).copied().unwrap_or(([0; 4], false)));
                sure &= known;
                let colour = f.gradient.as_ref().map_or(colour, |g| colour.map(|c| ((c as u32 * g.opacity as u32 + 127) / 255) as u8));
                over(colour, a, &mut out[at + x * 4..at + x * 4 + 4]);
            }
        }
    }
    (out, sure)
}

/// Polygons cut to the rows from 0 to `height`.
fn within(polys: &[Vec<crate::cgraster::Point>], height: f64) -> Vec<Vec<crate::cgraster::Point>> {
    use crate::cgraster::Point;
    let cut = |poly: &[Point], at: f64, side: f64| -> Vec<Point> {
        let mut out = Vec::new();
        for (i, q) in poly.iter().enumerate() {
            let p = poly[(i + poly.len() - 1) % poly.len()];
            let (from, to) = ((p.y - at) * side, (q.y - at) * side);
            if (from < 0.0) != (to < 0.0) {
                out.push(Point { x: p.x + (q.x - p.x) * (from / (from - to)), y: at });
            }
            if to >= 0.0 {
                out.push(*q);
            }
        }
        out
    };
    polys.iter().map(|p| cut(&cut(p, 0.0, 1.0), height, -1.0)).collect()
}

/// A Vector rendition (layout 9): flags 4, no size or scale, pixel format
/// `PDF ` or `SVG ` (stored backwards), the composition and 0x3ee TLVs, and
/// the file as `DWAR`, a flag and its length: an SVG LZFSE-compressed (flag
/// 1) when that is smaller, a PDF uncompressed (flag 0) as CoreGraphics
/// writes it again (crate::pdf), or as it is where this actool can't (then
/// the second value says why).
pub fn csi(name: &str, kind: Kind, data: &[u8]) -> (Vec<u8>, Option<String>) {
    let rewritten = match kind {
        Kind::Pdf => Some(crate::pdf::rewrite(data)),
        Kind::Svg => None,
    };
    let (rewritten, error) = match rewritten {
        Some(Err(e)) => (None, Some(e)),
        Some(Ok(d)) => (Some(d), None),
        None => (None, None),
    };
    let data = rewritten.as_deref().unwrap_or(data);
    let (format, compressed) = match kind {
        Kind::Pdf => (b" FDP", None),
        Kind::Svg => (b" GVS", Some(lzfse::encode(data)).filter(|c| c.len() < data.len())),
    };
    let (flag, stored) = match &compressed {
        Some(c) => (1u32, c.as_slice()),
        None => (0, data),
    };
    let mut payload = b"DWAR".to_vec();
    payload.extend_from_slice(&flag.to_le_bytes());
    payload.extend_from_slice(&(stored.len() as u32).to_le_bytes());
    payload.extend_from_slice(stored);
    let mut t = Vec::new();
    let mut composition = 0u32.to_le_bytes().to_vec();
    composition.extend_from_slice(&1.0f32.to_le_bytes());
    tlv(&mut t, 0x3ec, &composition);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    (data_csi(name, LAYOUT_VECTOR, 4, 0, 0, format, &t, &payload), error)
}

#[cfg(test)]
mod tests {
    use super::{cuts_in_doubt, draw_fills, twins_in_doubt, uneven_at_foot, Kind};

    #[test]
    fn rectangles_uneven_at_the_foot() {
        let at = |d: &str| {
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="29" height="29" viewBox="0 0 29 29"><path d="{d}"/></svg>"#);
            uneven_at_foot(Kind::Svg, svg.as_bytes(), (29.0, 29.0), 1.0)
        };
        // One goes on below the edge, one ends beside its start on it.
        assert!(at("M6.5118 29h9.48v-8.89h-9.48v8.89zm3.85 3v2h4.11v-2h-4.11z"));
        assert!(at("M4.7 29h8v-5.8177h-8v5.8177l0 0.00008z"));
        // To the edge and no further, clear of it, and across it.
        assert!(!at("M0 0h29v29h-29z"));
        assert!(!at("M4 4h8v8h-8z"));
        assert!(!at("M4 4h8v30h-8z"));
        // Not rectangles.
        assert!(!at("M4 29L12 29L9 31L8 32z"));
    }

    /// The bitmaps strict mode draws a level off without a warning, in the
    /// app survey's PDFs (docs/clean-room/actool.md), are those of
    /// known_pixels.txt: no other, and those as they were. It needs the PDFs and
    /// CoreGraphics' drawing of them, which stay out of the repository:
    /// `ACTOOL_PDF_RASTERS` has directories of `<name>_<scale>.pdf`, each with a
    /// `.raw`, its width and height (u32, little endian) and BGRA rows from the
    /// top.
    #[test]
    #[ignore]
    fn real_pdfs_differ_only_where_known() {
        use sha2::{Digest, Sha256};
        let root = std::env::var("ACTOOL_PDF_RASTERS").expect("ACTOOL_PDF_RASTERS");
        let mut files: Vec<_> = std::fs::read_dir(root).unwrap().flat_map(|d| std::fs::read_dir(d.unwrap().path()).unwrap()).map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "pdf")).collect();
        files.sort();
        // The line of known_pixels.txt for a file that differs silently.
        let line = |path: &std::path::Path| -> Option<String> {
            let scale: u32 = path.file_stem()?.to_str()?.rsplit('_').next()?.parse().unwrap();
            let (pdf, raw) = (std::fs::read(path).unwrap(), std::fs::read(path.with_extension("raw")).unwrap());
            let side = |i: usize| u32::from_le_bytes(raw[i..i + 4].try_into().unwrap()) as usize;
            let (w, h, want) = (side(0), side(4), &raw[8..]);
            let (fills, _) = crate::pdf::fills(&pdf)?;
            let (ours, sure) = draw_fills(&fills, scale as f64, None, false, w, h);
            let hex = |c: [u8; 4]| c.map(|b| format!("{b:02x}")).concat();
            let off: Vec<String> = ours.chunks_exact(4).zip(want.chunks_exact(4)).enumerate().map(|(i, (a, b))| (i, [a[0], a[1], a[2], a[3]], [b[2], b[1], b[0], b[3]])).filter(|(_, a, b)| a != b).map(|(i, a, b)| format!("{},{}:{}:{}", i % w, i / w, hex(a), hex(b))).collect();
            let points = (w as f64 / scale as f64, h as f64 / scale as f64);
            if off.is_empty() || !sure || [twins_in_doubt, cuts_in_doubt].iter().any(|doubt| doubt(Kind::Pdf, &pdf, points, scale as f64, (w as u32, h as u32))) {
                return None;
            }
            let sha = Sha256::digest(&pdf).iter().map(|b| format!("{b:02x}")).collect::<String>();
            Some(format!("{sha} {} {scale} {w} {h} {}", pdf.len(), off.join(" ")))
        };
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        let mut found: Vec<String> = std::thread::scope(|s| {
            let parts: Vec<_> = (0..threads).map(|t| { let (files, line) = (&files, &line); s.spawn(move || files.iter().skip(t).step_by(threads).filter_map(|f| line(f)).collect::<Vec<_>>()) }).collect();
            parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
        });
        found.sort();
        found.dedup();
        let mut known: Vec<&str> = include_str!("../data/known_pixels.txt").lines().filter(|l| !l.starts_with('#')).collect();
        known.sort_unstable();
        assert_eq!(found, known, "of {} bitmaps", files.len());
    }
}
