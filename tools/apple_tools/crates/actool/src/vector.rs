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
        // At a scale with a fraction (a watch's own, crate::imageset) the
        // product as it is: 100 points at 2.2 take 221 (four such sizes).
        Kind::Svg if scale.fract() != 0.0 => v.ceil() as u32,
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
///
/// And a PDF's second bitmap, in premultiplied half floats, where it has
/// colours outside sRGB. `close` is set where a gradient's pixel may be a level
/// off all the same.
pub fn render(kind: Kind, data: &[u8], points: (f64, f64), scale: f64, pixels: (u32, u32), close: &mut bool) -> Result<(Rgba, Option<Vec<u16>>, bool), String> {
    let mut doubts = GlyphDoubts::default();
    let listed = if kind == Kind::Pdf { crate::pdf::lists_wide(data) } else { Some(false) };
    if let Some((fills, _)) = (listed != Some(false)).then(|| crate::pdf::fills(data, scale)).flatten() {
        let (width, height) = pixels;
        let (page, sure) = draw_deep(&fills, false, scale, width as usize, height as usize);
        let (bitmaps, certain) = page.bitmaps();
        match bitmaps {
            Some((bytes, halves)) if page.known && listed == Some(true) => return Ok((straight(bytes, width, height), Some(halves), sure)),
            Some(_) => {
                let (drawn, _) = draw_fills(&fills, scale, None, false, width as usize, height as usize);
                return Ok((straight(drawn, width, height), None, false));
            }
            None => {
                let (image, exact) = render_in(kind, data, points, scale, pixels, None, &mut doubts)?;
                *close = doubts.close;
                return Ok((image, None, exact && certain && (sure || !page.known)));
            }
        }
    }
    let (image, exact) = render_in(kind, data, points, scale, pixels, None, &mut doubts)?;
    *close = doubts.close;
    Ok((image, None, exact))
}

/// The coverage a group's clip leaves, its path in pixels, rows from the bottom,
/// and whether it's certain.
fn clipped(clip: &crate::pdf::Through, path: &[crate::cgraster::Element], width: usize, height: usize) -> (Vec<Vec<u8>>, bool) {
    use crate::cgraster::{clip_rect, coverage_of_other, polygons, Rule};
    match clip.rect.then(|| clip_rect(path, width, height, None)).flatten() {
        Some((rows, _, known)) => (rows, known),
        None => coverage_of_other(&polygons(path), width, height, if clip.even_odd { Rule::EvenOdd } else { Rule::NonZero }),
    }
}

/// A page's or a group's fills in 16 bits (crate::deep), of sRGB if it's a group
/// of its own, through the coverage they'd have in 8 bits; those not known so,
/// about as they are, from 8 bits. Also whether the coverage is certain.
fn draw_deep(fills: &[crate::pdf::Fill], srgb: bool, scale: f64, width: usize, height: usize) -> (crate::deep::Page, bool) {
    let (mut page, mut sure) = (crate::deep::Page::new(width, height), true);
    for f in fills {
        // (Not measured in 16 bits.)
        sure &= f.blend == crate::pdf::Blend::Normal;
        match (&f.layer, f.deep) {
            (Some(l), _) if !l.direct && l.mask.is_none() => {
                let through = f.clip.as_ref().map(|c| clipped(c, &scaled(&c.path, scale), width, height));
                sure &= through.as_ref().is_none_or(|(_, known)| *known);
                let through = through.map(|(rows, _)| rows.into_iter().rev().flatten().collect::<Vec<u8>>());
                let (mut group, certain) = draw_deep(&l.fills, srgb || l.srgb, scale, width, height);
                if l.srgb && !srgb {
                    group = group.into_p3();
                }
                page.paint_page(&group, l.alpha, through.as_deref());
                // (Through a clip that ends inside a pixel, a few in 100,000 are
                // a level off.)
                let whole = through.is_none_or(|t| t.iter().all(|a| matches!(a, 0 | 255)));
                (page.known, sure) = (page.known && group.known && whole, sure && certain);
            }
            (None, Some(colour)) if thin(f, scale).is_none() && f.gradient.is_none() && f.shading.is_none() && f.image.is_none() => {
                let (alone, certain) = draw_fills(&[crate::pdf::Fill { colour: [255; 4], ..f.clone() }], scale, None, false, width, height);
                page.paint(if srgb { colour.srgb } else { colour.p3 }, alone.chunks_exact(4).map(|p| p[3]));
                (page.known, sure) = (page.known && (srgb || colour.known), sure && certain);
            }
            _ => {
                let (alone, _) = draw_fills(std::slice::from_ref(f), scale, None, false, width, height);
                let mut one = crate::deep::Page::new(width, height);
                one.pixels.iter_mut().zip(alone.chunks_exact(4)).for_each(|(d, s)| *d = std::array::from_fn(|k| u16::from(s[k]) * 257));
                page.paint_page(&if srgb { one } else { one.into_p3() }, 1.0, None);
                page.known = false;
            }
        }
    }
    (page, sure)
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
            for e in f.clip.iter().flat_map(|c| &c.path).chain(filled(f, scale).iter()) {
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
        Kind::Pdf => crate::pdf::fills(data, scale).is_some_and(|(f, _)| any(&f, scale)),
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

/// Whether it has a pixel that hangs on a near-level edge
/// (cgraster::level_edges_in_doubt).
pub fn level_edges_in_doubt(kind: Kind, data: &[u8], points: (f64, f64), scale: f64, pixels: (u32, u32)) -> bool {
    hangs(kind, data, points, scale, pixels, &crate::cgraster::level_edges_in_doubt)
}

/// Whether it has a thin stroke along a curve with a level that hangs on a last
/// bit (cgthin::curves_in_doubt).
pub fn thin_curves_in_doubt(kind: Kind, data: &[u8], points: (f64, f64), scale: f64, pixels: (u32, u32)) -> bool {
    match kind {
        Kind::Svg => crate::svgfills::fills(data, scale, points.1, false).is_some_and(|(f, _)| thin_curves(&f, 1.0, pixels)),
        Kind::Pdf => crate::pdf::fills(data, scale).is_some_and(|(f, _)| thin_curves(&f, scale, pixels)),
    }
}

/// Whether it has a wider stroke with a level that may be another one because it
/// leans by a hair (`leans_a_hair`).
pub fn leaning_strokes_in_doubt(kind: Kind, data: &[u8], points: (f64, f64), scale: f64) -> bool {
    match kind {
        Kind::Svg => crate::svgfills::fills(data, scale, points.1, false).is_some_and(|(f, _)| leaning(&f, 1.0)),
        Kind::Pdf => crate::pdf::fills(data, scale).is_some_and(|(f, _)| leaning(&f, scale)),
    }
}

fn leaning(fills: &[crate::pdf::Fill], scale: f64) -> bool {
    fills.iter().any(|f| f.layer.as_ref().is_some_and(|l| leaning(&l.fills, scale) || l.mask.as_ref().is_some_and(|m| leaning(&m.fills, scale))) || leans_a_hair(f, scale).is_some())
}

fn thin_curves(fills: &[crate::pdf::Fill], scale: f64, (w, h): (u32, u32)) -> bool {
    fills.iter().any(|f| match (&f.layer, &f.stroke) {
        (Some(l), _) => thin_curves(&l.fills, scale, (w, h)) || l.mask.as_ref().is_some_and(|m| thin_curves(&m.fills, scale, (w, h))),
        (_, Some(s)) => thin(f, scale).is_some_and(|width| crate::cgthin::curves_in_doubt(&scaled(s.thin.as_ref().unwrap_or(&f.path), scale), width, s.style.cap, w as usize, h as usize)),
        _ => false,
    })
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
        clip || doubt(&filled(f, scale), f.even_odd)
    })
}

fn hangs(kind: Kind, data: &[u8], points: (f64, f64), scale: f64, pixels: (u32, u32), doubt: &Doubt) -> bool {
    match kind {
        Kind::Svg => crate::svgfills::fills(data, scale, points.1, false).is_some_and(|(f, _)| any_hangs(&f, 1.0, pixels, doubt)),
        Kind::Pdf => crate::pdf::fills(data, scale).is_some_and(|(f, _)| any_hangs(&f, scale, pixels, doubt)),
    }
}

/// Whether a glyph drawn of `fills` as `drawn`, clipped to `clip`, is another one where its points
/// are a last bit further to any side: Xcode has the lowest or leftmost point of
/// a glyph it interpolates itself, which is on the canvas' very edge, a last bit
/// outside in some templates, where the canvas cuts it, and in others not (of
/// 1,526 templates of ours whose bitmaps show it 39% of the lowest points and
/// 69% of the leftmost ones). Which isn't known: the orders of the arithmetic
/// tried tell no better than always saying the same. (A glyph of the template
/// itself, one with a `clip`, showed the same once in 800, by one step of 255, and
/// only its points on that edge are moved: the others' places are known.)
fn on_an_edge(fills: &[crate::pdf::Fill], drawn: &[u8], clip: Option<(f64, f64)>, (w, h): (u32, u32)) -> bool {
    use crate::cgraster::{Element, Point};
    const BIT: f64 = 1e-12;
    // (And by less, which moves where the canvas cuts a steep edge and not where it
    // cuts a flat one: where that is halfway between two 1/4096 of a pixel, the two
    // are rounded apart. One of 600 random templates was a level off so.)
    const LESS: f64 = 4e-15;
    const WAYS: [(f64, f64); 8] = [(BIT, 0.0), (-BIT, 0.0), (0.0, BIT), (0.0, -BIT), (LESS, 0.0), (-LESS, 0.0), (0.0, LESS), (0.0, -LESS)];
    WAYS.iter().any(|(x, y)| {
        // By how much a coordinate is moved, where the canvas ends at `end`.
        let moved = |v: f64, by: f64, end: Option<f64>| match end {
            Some(end) if v.abs() > 1e-9 && (v - end).abs() > 1e-9 => v,
            _ => v + by,
        };
        let by = |p: &Point| Point { x: moved(p.x, *x, clip.map(|c| c.0)), y: moved(p.y, *y, clip.map(|c| c.1)) };
        let mut fills = fills.to_vec();
        for f in &mut fills {
            for e in &mut f.path {
                *e = match e {
                    Element::Move(p) => Element::Move(by(p)),
                    Element::Line(p) => Element::Line(by(p)),
                    Element::Cubic(a, b, p) => Element::Cubic(by(a), by(b), by(p)),
                    Element::Quadratic(a, p) => Element::Quadratic(by(a), by(p)),
                    Element::Close => Element::Close,
                };
            }
        }
        draw_fills(&fills, 1.0, clip, true, w as usize, h as usize).0 != drawn
    })
}

/// What of a bitmap, a glyph's but for the last, isn't certain.
#[derive(Default)]
pub struct GlyphDoubts {
    /// A point on the canvas' edge that a last bit may put outside.
    pub on_edge: bool,
    /// A level along an edge that is nearly level (cgraster::level_edges_in_doubt).
    pub level: bool,
    /// A gradient's pixel that may be a level off.
    pub close: bool,
}

/// A symbol's glyph, `points` in size, drawn at `scale` as an SVG is, but
/// at that very scale from its top at its height (its SVG's numbers are
/// rounded, its view box's too, and not fitted to the size), and clipped to
/// its size if `clipped`: where the bitmap is rounded up, the top row and right column
/// show only the part of a pixel it covers. `doubts` are set where a clipped
/// one's point on its edge may be drawn another way.
pub fn render_glyph(svg: &[u8], points: (f64, f64), scale: f64, pixels: (u32, u32), clipped: bool, doubts: &mut GlyphDoubts) -> Result<(Rgba, bool), String> {
    render_in(Kind::Svg, svg, points, scale, pixels, Some(clipped), doubts)
}

fn render_in(kind: Kind, data: &[u8], points: (f64, f64), scale: f64, pixels: (u32, u32), glyph: Option<bool>, doubts: &mut GlyphDoubts) -> Result<(Rgba, bool), String> {
    let (glyph, clipped) = (glyph.is_some(), glyph != Some(false));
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
            let clip = (clipped && (glyph || size.0.fract() != 0.0 || size.1.fract() != 0.0)).then_some(size);
            let own = (tree.size().width() as f64, tree.size().height() as f64);
            let fills = crate::svgfills::fills(data, scale, points.1, glyph).or_else(|| svg_fills(tree.root(), (scale * points.0 / own.0, scale * points.1 / own.1), own.1).map(|f| (f, false)));
            if let Some((fills, known)) = fills {
                let (drawn, exact, close) = draw_closely(&fills, 1.0, clip, glyph, width as usize, height as usize);
                doubts.close |= close;
                // (A glyph with a cut in doubt isn't warned of, but refused, and so is
                // one that isn't clipped with an edge in doubt.)
                let edge = glyph && on_an_edge(&fills, &drawn, clip, pixels);
                doubts.on_edge |= edge && clipped;
                doubts.level |= glyph && any_hangs(&fills, 1.0, pixels, &crate::cgraster::level_edges_in_doubt);
                let exact = exact && !(glyph && (close || any_hangs(&fills, 1.0, pixels, &crate::cgraster::cuts_in_doubt) || thin_curves(&fills, 1.0, pixels) || leaning(&fills, 1.0))) && (clipped || !edge);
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
            if let Some((fills, _)) = crate::pdf::fills(data, scale) {
                let (drawn, exact, close) = draw_closely(&fills, scale, None, false, width as usize, height as usize);
                doubts.close |= close;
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
                out.push(crate::pdf::Fill { hair: None, path, even_odd: fill.rule() == usvg::FillRule::EvenOdd, clip: None, stroke: None, colour: [c.red, c.green, c.blue, 255], deep: None, gradient: None, shading: None, whole: None, image: None, layer: None, blend: Default::default() });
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

/// The width of a stroke that isn't filled as its outline, being at most a
/// pixel wide at `scale`, where how it's drawn is known (crate::cgthin): in
/// one colour, through no clip.
fn thin(f: &crate::pdf::Fill, scale: f64) -> Option<f64> {
    let plain = f.clip.is_none() && f.gradient.is_none() && f.shading.is_none() && f.whole.is_none() && f.image.is_none();
    f.stroke.as_ref().map(|s| s.width * scale).filter(|w| *w <= 1.0 && plain)
}

/// Whether a fill is a stroke wider than a pixel that is off level by a hair
/// (cgstroke::off_level).
fn leans_a_hair(f: &crate::pdf::Fill, scale: f64) -> Option<bool> {
    f.hair.or_else(|| f.stroke.as_ref().and_then(|s| crate::cgstroke::off_level(&scaled(&f.path, scale), s.width * scale)))
}

/// The path a fill or stroke fills, none for a thin one.
fn filled(f: &crate::pdf::Fill, scale: f64) -> std::borrow::Cow<'_, [crate::cgraster::Element]> {
    if thin(f, scale).is_some() { Vec::new().into() } else { outline(f, scale).0 }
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
pub(crate) fn draw_fills(fills: &[crate::pdf::Fill], scale: f64, clip: Option<(f64, f64)>, own: bool, width: usize, height: usize) -> (Vec<u8>, bool) {
    let (drawn, sure, close) = draw_closely(fills, scale, clip, own, width, height);
    (drawn, sure && !close)
}

/// `draw_fills`, but for a gradient's pixel that may be a level off, which is
/// said apart.
fn draw_closely(fills: &[crate::pdf::Fill], scale: f64, clip: Option<(f64, f64)>, own: bool, width: usize, height: usize) -> (Vec<u8>, bool, bool) {
    let tables = Tables::of(fills);
    let (drawn, sure) = draw_over(fills, scale, clip, own, width, height, ((0, 0), height), Inside::Page, &tables);
    (drawn, sure, tables.close.get())
}

/// The sizes of the tables of colours CoreGraphics has made of a page's
/// shadings while it draws a bitmap: a shading object that's painted with
/// again keeps its table, but where it's to be larger it's made anew. Another
/// object that says the same has its own (120 pairs of lengths of ours).
struct Tables {
    kept: std::cell::RefCell<Vec<(*const crate::shading::Shading, usize)>>,
    /// Those a mask paints with that something else does too, whose tables
    /// aren't known.
    shared: Vec<*const crate::shading::Shading>,
    /// Whether a pixel of a gradient may be a level off.
    close: std::cell::Cell<bool>,
}

impl Tables {
    fn of(fills: &[crate::pdf::Fill]) -> Tables {
        // Each place a shading is painted in, and whether that's a mask.
        fn places(fills: &[crate::pdf::Fill], in_mask: bool, out: &mut Vec<(*const crate::shading::Shading, bool)>) {
            for f in fills {
                out.extend(f.shading.iter().map(|(s, _)| (std::rc::Rc::as_ptr(s), in_mask)));
                if let Some(l) = &f.layer {
                    places(&l.fills, in_mask, out);
                    l.mask.iter().for_each(|m| places(&m.fills, true, out));
                }
            }
        }
        let mut all = Vec::new();
        places(fills, false, &mut all);
        let shared = all.iter().filter(|(s, m)| *m && all.iter().filter(|(t, _)| s == t).count() > 1).map(|(s, _)| *s).collect();
        Tables { kept: Default::default(), shared, close: Default::default() }
    }

    /// A shading's gradient with the table it has when it's painted with now,
    /// where any of it is `seen`.
    fn gradient(&self, shading: &std::rc::Rc<crate::shading::Shading>, matrix: &crate::pdf::Matrix, scale: f64, at: (usize, usize), seen: bool) -> Option<crate::gradient::Gradient> {
        let id = std::rc::Rc::as_ptr(shading);
        if self.shared.contains(&id) {
            return None;
        }
        let mut kept = self.kept.borrow_mut();
        let before = kept.iter().position(|k| k.0 == id);
        let drawn = shading.gradient(matrix, scale, at, before.map(|i| kept[i].1))?;
        match before {
            _ if !seen => {}
            Some(i) => kept[i].1 = drawn.table(),
            None => kept.push((id, drawn.table())),
        }
        Some(drawn)
    }
}

/// What fills are drawn in: the page's bitmap, or a mask of its kind.
#[derive(Clone, Copy, PartialEq)]
enum Inside {
    Page,
    Alpha,
    Luminosity,
}

impl Inside {
    fn of(mask: &crate::pdf::LayerMask) -> Self {
        if mask.luminosity { Self::Luminosity } else { Self::Alpha }
    }
}

/// How what is painted meets what's below it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mixed {
    Over,
    Multiply,
    /// A whole group at full opacity: what shows of each beside the other is
    /// rounded, then the product.
    MultiplyTwice,
    Overlay,
}

impl Mixed {
    fn of(blend: crate::pdf::Blend, whole: bool) -> Self {
        match blend {
            crate::pdf::Blend::Normal => Self::Over,
            crate::pdf::Blend::Multiply if whole => Self::MultiplyTwice,
            crate::pdf::Blend::Multiply => Self::Multiply,
            crate::pdf::Blend::Overlay => Self::Overlay,
        }
    }

    /// Premultiplied `s` onto `d`, as the PDF reference has the two modes, all
    /// of it rounded once (13 tables of ours of 65,536 pairs of colours, at
    /// some 40 opacities of each, none off for either mode).
    fn mix(self, s: [u32; 4], d: &mut [u8]) {
        let (a, e) = (s[3], d[3] as u32);
        let near = |v: u32| (v + 127) / 255;
        for (&s, d) in s.iter().zip(d.iter_mut()).take(3) {
            let below = *d as u32;
            let beside = s * (255 - e) + below * (255 - a);
            *d = match self {
                Self::MultiplyTwice => near(beside) + near(s * below),
                Self::Overlay if 2 * below > e => near(beside + a * e - 2 * (e - below) * (a - s)),
                Self::Overlay => near(beside + 2 * s * below),
                _ => near(beside + s * below),
            } as u8;
        }
        d[3] = match self {
            Self::MultiplyTwice => near(a * (255 - e) + e * (255 - a)) + near(a * e),
            _ => a + e - near(a * e),
        } as u8;
    }
}

/// `draw_fills`, or a mask's fills: there what is painted is rounded up, and
/// what is below shows through rounded down (62 sets of ours of a level, an
/// alpha and an edge over each other, and every pair of levels, none off).
/// The canvas has its lower left corner at `at` in the bitmap, which is `tall`
/// pixels high.
fn draw_over(fills: &[crate::pdf::Fill], scale: f64, clip: Option<(f64, f64)>, own: bool, width: usize, height: usize, (at, tall): ((usize, usize), usize), inside: Inside, tables: &Tables) -> (Vec<u8>, bool) {
    use crate::cgraster::{clip_rect, coverage, coverage_in, coverage_of_other, coverage_of_stroke, coverage_through, is_rect, pixel_box, polygons, through_veil, Element, Point, Rule, Veil};
    use crate::clips::{boxes, times, Next, Painted};
    use crate::gradient::Certain;
    // A path in this canvas' pixels.
    let scaled = |path: &[crate::cgraster::Element], scale: f64| moved(scaled(path, scale), at);
    let in_mask = inside != Inside::Page;
    let (mut out, mut sure) = (vec![0u8; width * height * 4], true);
    let mut before = Painted::default();
    // Premultiplied `c`, scaled by `a`, over `d`.
    let over = |c: [u8; 4], a: u8, d: &mut [u8], how: Mixed| {
        let c = c.map(|c| (c as u32 * a as u32 + if in_mask { 254 } else { 127 }) / 255);
        let alpha = c[3];
        if how != Mixed::Over {
            how.mix(c, d);
            return;
        }
        for (c, d) in c.iter().zip(d) {
            *d = (c + (*d as u32 * (255 - alpha) + if in_mask { 0 } else { 127 }) / 255) as u8;
        }
    };
    // A group's or a mask's fills on a canvas of their own, cut to the pixels
    // of a box (which shows where the outline crosses itself or that box).
    let apart = |fills: &[crate::pdf::Fill], ((x0, x1), (y0, y1)): ((usize, usize), (usize, usize)), inside: Inside| {
        if (x0, y0, x1, y1) == (0, 0, width, height) {
            return draw_over(fills, scale, clip, own, width, height, (at, tall), inside, tables);
        }
        let mut whole = vec![0u8; width * height * 4];
        if x0 >= x1 || y0 >= y1 {
            return (whole, true);
        }
        let (drawn, sure) = draw_over(fills, scale, clip, own, x1 - x0, y1 - y0, ((at.0 + x0, at.1 + y0), tall), inside, tables);
        for (row, from) in drawn.chunks_exact((x1 - x0) * 4).enumerate() {
            let to = ((height - y1 + row) * width + x0) * 4;
            whole[to..to + from.len()].copy_from_slice(from);
        }
        (whole, sure && clip.is_none())
    };
    // The pixels a mask's box touches.
    let touched = |m: &crate::pdf::LayerMask, sure: &mut bool| {
        let mut side = |v: f64, n: usize, up: bool| {
            let whole = (v - v.round()).abs() < 1e-6;
            *sure &= !whole || v == v.round() || v < 0.5 || v > n as f64 - 0.5;
            (if whole { v.round() } else if up { v.ceil() } else { v.floor() }).clamp(0.0, n as f64) as usize
        };
        let [a, b, c, d] = m.bounds.map(|v| v * scale);
        let (x, y) = (at.0 as f64, at.1 as f64);
        ((side(a - x, width, false), side(c - x, width, true)), (side(b - y, height, false), side(d - y, height, true)))
    };
    for f in fills {
        // One straight through a mask is painted as without it, but that its
        // coverage goes through the mask, and the mask's box is a clip.
        let (f, veil) = match &f.layer {
            Some(crate::pdf::Layer { direct: true, fills, mask: Some(m), .. }) => (&fills[0], Some(m)),
            _ => (f, None),
        };
        if let Some(l) = &f.layer {
            // What it's painted through: its clip's coverage, then the mask,
            // rounded down where the clip is a rectangle's (measured in 45 sets
            // of up to 4,096 pairs of levels, none off).
            let mut through = vec![255u8; width * height];
            let rect = |p: &[crate::cgraster::Element]| is_rect(&polygons(&scaled(p, scale)), width, height);
            let mut upright = false;
            let how = Mixed::of(f.blend, l.opacity == 255);
            // (Not measured: one in a mask, or through a mask at an opacity.)
            sure &= how == Mixed::Over || !in_mask && (l.mask.is_none() || l.opacity == 255);
            // It's all drawn on the pixels the clip's box touches that the
            // mask's box does too: beside them nothing is painted.
            let ((x0, x1), (y0, y1)) = l.mask.as_ref().map_or(((0, width), (0, height)), |m| touched(m, &mut sure));
            let ((a, c), (b, d)) = f.clip.as_ref().map_or(((0, width), (0, height)), |c| pixel_box(&polygons(&scaled(&c.path, scale)), width, height));
            let canvas = ((x0.max(a), x1.min(c)), (y0.max(b), y1.min(d)));
            // (The mask as well, which shows where its own gradients' dither
            // starts.)
            let (layer, known) = apart(&l.fills, canvas, inside);
            sure &= known;
            if let Some(c) = &f.clip {
                let (rows, known) = clipped(c, &scaled(&c.path, scale), width, height);
                sure &= known;
                through.iter_mut().zip(rows.iter().rev().flatten()).for_each(|(t, c)| *t = *c);
                upright = rect(&c.path);
            }
            if let Some(m) = &l.mask {
                let (drawn, known) = apart(&m.fills, canvas, Inside::of(m));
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
            // In an alpha mask what goes through another is rounded to the nearest
            // and its opacity comes after that, rounded up (all 65,536 pairs of
            // an alpha and a mask's level, at three opacities, none off).
            let first = inside == Inside::Alpha && l.mask.is_some();
            // (With a clip too its edges weren't measured.)
            sure &= !first || f.clip.is_none();
            for (i, (t, d)) in through.iter().zip(out.chunks_exact_mut(4)).enumerate() {
                if first {
                    let c: [u32; 4] = std::array::from_fn(|k| ((layer[i * 4 + k] as u32 * *t as u32 + 127) / 255 * l.opacity as u32 + 254) / 255);
                    for (k, d) in d.iter_mut().enumerate() {
                        *d = (c[k] + *d as u32 * (255 - c[3]) / 255) as u8;
                    }
                    continue;
                }
                let c: [u8; 4] = std::array::from_fn(|k| ((layer[i * 4 + k] as u32 * l.opacity as u32 + if in_mask { 254 } else { 127 }) / 255) as u8);
                // (In a mask it goes through a clip as through a mask, and what
                // is below shows through as ever there.)
                if in_mask && f.clip.is_some() {
                    let c = c.map(|c| (c as u32 * *t as u32 + if upright { 0 } else { 127 }) / 255);
                    for (k, d) in d.iter_mut().enumerate() {
                        *d = (c[k] + *d as u32 * (255 - c[3]) / 255) as u8;
                    }
                    continue;
                }
                over(c, *t, d, how);
            }
            continue;
        }
        let how = Mixed::of(f.blend, false);
        sure &= how == Mixed::Over || !in_mask && veil.is_none() && f.gradient.is_none() && f.shading.is_none() && f.image.is_none();
        let hair = thin(f, scale).filter(|_| veil.is_none());
        let (path, known) = if hair.is_some() { (Vec::new().into(), true) } else { outline(f, scale) };
        sure &= known && leans_a_hair(f, scale) != Some(true);
        let path = scaled(&path, scale);
        let rule = if f.even_odd { Rule::EvenOdd } else { Rule::NonZero };
        let polys = polygons(&path);
        // (Beside the canvas nothing is painted, and no table made.)
        let seen = || {
            let ((a, c), (b, d)) = pixel_box(&polys, width, height);
            let ((e, g), (f, h)) = f.clip.as_ref().map_or(((0, width), (0, height)), |c| pixel_box(&polygons(&scaled(&c.path, scale)), width, height));
            a.max(e) < c.min(g) && b.max(f) < d.min(h)
        };
        let shaded = f.shading.as_ref().map(|(s, matrix)| tables.gradient(s, matrix, scale, at, seen()));
        if matches!(shaded, Some(None)) {
            sure = false;
            continue;
        }
        let mut shaded = shaded.flatten();
        shaded.iter_mut().for_each(|g| g.opacity = f.colour[3]);
        let gradient = f.gradient.as_ref().or(shaded.as_ref());
        // The pixels it's painted on: under a mask, those the mask's box and
        // the clip's both touch, where the mask is drawn alone.
        let page = ((0, width), (0, height));
        let mut everything = page;
        let veil = veil.map(|m| {
            let ((a, c), (b, d)) = match &f.clip {
                Some(c) => pixel_box(&polygons(&scaled(&c.path, scale)), width, height),
                None if f.whole.is_some() => pixel_box(&polys, width, height),
                None => page,
            };
            let ((x0, x1), (y0, y1)) = touched(m, &mut sure);
            everything = ((x0.max(a), x1.min(c)), (y0.max(b), y1.min(d)));
            let (drawn, known) = apart(&m.fills, everything, Inside::of(m));
            sure &= known;
            let ((x0, x1), (y0, y1)) = everything;
            let level = |x: usize, y: usize| drawn[((height - 1 - y) * width + x) * 4 + if m.luminosity { 0 } else { 3 }];
            let levels = (0..height).map(|y| (0..width).map(|x| if (x0..x1).contains(&x) && (y0..y1).contains(&y) { level(x, y) } else { 0 }).collect()).collect();
            Veil { levels, touched: everything }
        });
        // An image's own pixels, through what clips it.
        let image = f.image.as_ref().map(|(i, matrix)| {
            let (across, up) = pixel_box(&polys, width, height);
            let seen = if across.0 < across.1 && up.0 < up.1 { (across, up) } else { ((0, width), (0, height)) };
            // Whether each pixel is painted wholly or not at all: a rectangle
            // along the pixels' edges, but for 1/512 of one, or around all of
            // the image, and no mask. (A mask's own canvas never is so.)
            let points = || polys.iter().flatten();
            let [l, r] = [f64::min as fn(f64, f64) -> f64, f64::max].map(|m| points().map(|p| p.x).reduce(m).unwrap_or(0.0));
            let [b, t] = [f64::min as fn(f64, f64) -> f64, f64::max].map(|m| points().map(|p| p.y).reduce(m).unwrap_or(0.0));
            let upright = polys.len() == 1 && polys[0].len() == 4 && points().all(|p| (p.x == l || p.x == r) && (p.y == b || p.y == t));
            let within = |[l, r]: [f64; 2], from: usize, size: f64, by: f64| {
                let [p, q] = [by * scale - from as f64, (by + size) * scale - from as f64];
                l <= p.min(q) && p.max(q) <= r
            };
            let around = within([l, r], at.0, matrix[0], matrix[4]) && within([b, t], at.1, matrix[3], matrix[5]);
            let hard = veil.is_none() && !in_mask && upright && (around || [l, b, r, t].iter().all(|v| (v - v.round()).abs() <= 1.0 / 512.0));
            // (One of another shape that covers the page is none at all, and
            // one that meets the image within a pixel only isn't known.)
            let apart = |[l, r]: [f64; 2], from: usize, size: f64, by: f64| {
                let [p, q] = [by * scale - from as f64, (by + size) * scale - from as f64];
                l >= p.max(q) || p.min(q) >= r
            };
            if !upright && veil.is_none() && is_rect(&polys, width, height) || apart([l, r], at.0, matrix[0], matrix[4]) || apart([b, t], at.1, matrix[3], matrix[5]) {
                sure = false;
            }
            i.drawn(matrix, scale, (width, height), at, tall, seen, hard)
        });
        if matches!(image, Some(None)) {
            sure = false;
            continue;
        }
        let image = image.flatten().map(|(pixels, known)| {
            sure &= known;
            pixels
        });
        // A gradient fills the canvas through its shape as a clip, as an image does.
        let boxed = gradient.is_some_and(|g| g.boxes != Some(false) && (f.shading.is_none() || f.whole.is_some_and(|w| w.rect))) || image.is_some() && f.whole.is_some_and(|w| w.rect);
        let rect = boxed.then(|| clip_rect(&path, width, height, clip)).flatten();
        // What an SVG painted before counts for what it's painted through.
        let of_clip = f.clip.as_ref().filter(|c| c.rect).and_then(|c| clip_rect(&scaled(&c.path, scale), width, height, None)).map(|r| r.1);
        let next = Next { clip: f.clip.as_ref(), of_clip, own: rect.as_ref().filter(|_| f.gradient.is_some()).map(|r| r.1), gradient: gradient.is_some(), seen: seen(), canvas: (width, height) };
        let (around, settled) = if f.gradient.is_some() || f.clip.as_ref().is_none_or(|c| c.svg) { before.around(&next) } else { (Vec::new(), true) };
        sure &= settled;
        // A fill of one colour, of a path of its own.
        let plain = f.stroke.is_none() && f.whole.is_none() && gradient.is_none() && image.is_none();
        // The pixels a path was covered in, to clip a gradient's box.
        let mut covered = None;
        let (rows, exact) = match (&rect, clip) {
            _ if hair.is_some() => {
                let (s, width_of) = (f.stroke.as_ref().unwrap(), hair.unwrap());
                let (rows, known) = crate::cgthin::coverage(&scaled(s.thin.as_ref().unwrap_or(&f.path), scale), width_of, s.turned, s.style.cap, width, height);
                match clip {
                    // (An upright line, or a level one, by itself is drawn some
                    // other way in the pixels the clip ends inside.)
                    Some(clip) => {
                        let (last, ends) = ((width - 1, height - 1), (clip.0.fract() != 0.0, clip.1.fract() != 0.0));
                        let there = ends.0 && rows.iter().any(|row| row[last.0] != 0) || ends.1 && rows[last.1].iter().any(|a| *a != 0);
                        let alone = matches!(f.path[..], [Element::Move(a), Element::Line(b)] if a.x == b.x || a.y == b.y);
                        (crate::cgraster::levels_in(rows, clip), known && own && !(alone && there))
                    }
                    None => (rows, known),
                }
            }
            _ if f.clip.is_some() => {
                let c = f.clip.as_ref().unwrap();
                let rule_of = if c.even_odd { Rule::EvenOdd } else { Rule::NonZero };
                let drawn = |rect: bool| coverage_through((&scaled(&c.path, scale), rule_of, rect), veil.as_ref(), (&polys, rule, plain), width, height, (&around, gradient.is_none()));
                let (mut rows, mut known) = drawn(c.rect);
                let settled = !c.doubt || drawn(!c.rect).0 == rows;
                match (&rect, next.sides().filter(|_| of_clip.is_some())) {
                    (Some(_), Some(now)) => rows = boxes(now, &around, (width, height)),
                    (Some((own, sides, _)), None) => {
                        let (inside, certain, pixels) = before.inside(&scaled(&c.path, scale), c, *sides, (width, height));
                        (rows, covered) = (times(own, &inside), Some(pixels));
                        known &= certain;
                    }
                    _ => {}
                }
                // (An SVG's canvas that ends inside a pixel is another clip.)
                (rows, known && settled && clip.is_none())
            }
            // (Without a clip the mask's box is one, along the pixels' edges.)
            _ if veil.is_some() && f.whole.is_none() && f.stroke.is_none() => {
                let v = veil.as_ref().unwrap();
                let [a, b, c, d] = [v.touched.0 .0, v.touched.1 .0, v.touched.0 .1, v.touched.1 .1].map(|v| v as f64);
                let square = [Element::Move(Point { x: a, y: b }), Element::Line(Point { x: c, y: b }), Element::Line(Point { x: c, y: d }), Element::Line(Point { x: a, y: d }), Element::Close];
                coverage_through((&square, Rule::NonZero, false), Some(v), (&polys, rule, plain), width, height, (&[], true))
            }
            (Some((_, sides, sure)), _) if !around.is_empty() => (boxes(*sides, &around, (width, height)), *sure && gradient.is_none_or(|g| g.boxes.is_some())),
            (Some((rows, _, sure)), _) => (rows.clone(), *sure && gradient.is_none_or(|g| g.boxes.is_some())),
            (None, Some(clip)) => coverage_in(&polys, width, height, rule, clip, own),
            (None, None) if at == (0, 0) && plain && veil.is_none() => coverage(&polys, width, height, rule),
            (None, None) if f.stroke.is_some() => coverage_of_stroke(&polys, width, height, rule),
            (None, None) => coverage_of_other(&polys, width, height, rule),
        };
        let mut rows = rows;
        if let Some(veil) = veil.as_ref().filter(|_| f.clip.is_none() && (f.whole.is_some() || f.stroke.is_some())) {
            let upright = f.stroke.is_none() && is_rect(&polys, width, height);
            through_veil(&mut rows, &veil.levels, upright);
        }
        // The pixel at the top left of the shape's box, in the bitmap, where
        // the dither starts: the box of what the canvas' rows leave of the
        // shape, to 1/4096 of a pixel (moving a corner over a pixel's edge,
        // the dither moved 1/8192 past it).
        // (Through a clip, of what the pixels its box touches leave of the
        // shape, then of what the two boxes share.)
        let through = f.clip.as_ref().filter(|_| gradient.is_some()).map(|c| polygons(&scaled(&c.path, scale)));
        let page = covered.map_or(page, |b| ((b[0] as usize, b[2] as usize), (b[1] as usize, b[3] as usize)));
        let (mut painted, [beside, flat, sliver, beyond]) = extent(&polys, through.as_ref().filter(|_| veil.is_none()).map_or(if f.whole.is_some() { page } else { everything }, |c| pixel_box(c, width, height)));
        if let Some((_, [x0, _, x1, y1], _)) = rect {
            (painted[0], painted[2], painted[3]) = (x0, x1, y1);
        }
        if veil.is_some() {
            let ((x0, x1), (y0, y1)) = everything;
            let [l, b, r, t] = [x0, y0, x1, y1].map(|v| v as f64);
            painted = [painted[0].max(l), painted[1].max(b), painted[2].min(r), painted[3].min(t)];
        }
        if let Some([l, b, r, t]) = through.map(|c| extent(&c, page).0) {
            painted = [painted[0].max(l), painted[1].max(b), painted[2].min(r), painted[3].min(t)];
        }
        // (And of what a gradient that ends paints of the pixels that touches.)
        let pixels = [painted[0].floor(), painted[1].floor(), painted[2].ceil(), painted[3].ceil()];
        if let Some(corners) = f.shading.as_ref().filter(|_| painted[0] < painted[2]).and_then(|(s, matrix)| s.corners(matrix, scale, at, pixels)) {
            let [l, b, r, t] = corners.into_iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]);
            painted = [painted[0].max(l), painted[1].max(b), painted[2].min(r), painted[3].min(t)];
        }
        let [left, _, right, top] = painted;
        let corner_of = |off: f64| (((left + off) * 4096.0).round().max(0.0) as usize / 4096, height - (((top - off) * 4096.0).round().max(0.0) as usize).div_ceil(4096).min(height));
        let corner = corner_of(0.0);
        // (Through a clip or in a mask some 1 of 40 with a piece beside it is
        // off, and one in some with a piece without an area, for reasons not
        // found, and a clip a thousandth of a pixel over a row was as if it
        // weren't.)
        let just = |v: f64| f.clip.is_some() && (1e-5..4e-3).contains(&(v - v.round()).abs());
        let curved = path.iter().any(|e| matches!(e, Element::Cubic(..) | Element::Quadratic(..)));
        let doubt = flat || sliver || beyond && curved || beside && (f.clip.is_some() || in_mask || veil.is_some()) || just(left) || just(top) || corner_of(-4e-6) != corner || corner_of(4e-6) != corner;
        let exact = exact && (gradient.is_none() || !doubt);
        let across = (right.max(0.0).ceil() as usize).min(width).saturating_sub(corner.0);
        // (One with no opacity paints nothing, wherever it is.)
        sure &= exact || plain && f.colour[3] == 0;
        for (y, row) in rows.iter().enumerate() {
            let at = (height - 1 - y) * width * 4;
            let source = gradient.map(|g| g.row(height - 1 - y, height, corner, across));
            for (x, &a) in row.iter().enumerate().filter(|(_, a)| **a != 0) {
                // A gradient's own pixel, then the coverage.
                let (colour, known) = source.as_ref().map_or((f.colour, Certain::Yes), |s| s.get(x.wrapping_sub(corner.0)).copied().unwrap_or(([0; 4], Certain::No)));
                sure &= known != Certain::No;
                tables.close.set(tables.close.get() || known == Certain::Close);
                let (colour, opacity) = match &image {
                    Some(pixels) => (pixels[(height - 1 - y) * width + x], Some(f.colour[3])),
                    None => (colour, gradient.map(|g| g.opacity)),
                };
                let colour = opacity.map_or(colour, |o| colour.map(|c| ((c as u32 * o as u32 + if in_mask { 254 } else { 127 }) / 255) as u8));
                let to = &mut out[at + x * 4..at + x * 4 + 4];
                // (A gradient over a clip at full opacity is mixed with what's
                // below in one rounding, down in a mask: 47,000 and 196,000
                // pixels of ours.)
                if f.whole.is_some_and(|w| w.opaque) && colour[3] == 255 {
                    for (c, d) in colour.iter().zip(to) {
                        *d = ((*c as u32 * a as u32 + *d as u32 * (255 - a as u32) + if in_mask { 0 } else { 127 }) / 255) as u8;
                    }
                    continue;
                }
                over(colour, a, to, how);
            }
        }
    }
    (out, sure)
}

/// The box (left, bottom, right, top) of what some columns and rows of pixels
/// leave of polygons, as CoreGraphics takes it for a gradient. It seems to cut
/// them to the rows, then to the columns, and to count the point each piece
/// starts at after the first cut though the second takes it away: one that
/// starts beside the columns, or comes back over the top or the foot there,
/// reaches as high or low as that point. One without a pixel in the columns
/// isn't counted, nor one without an area: whether there was either too (5,000 shapes of ours, a third of
/// them reaching past the canvas). Cut to the columns first, some start at
/// another: 3 of 9,000 were right with that and 2 with this, so such a one is
/// told too. And whether a point the second cut takes away is the highest, which
/// lines always count, but not all curves (where both their control points are
/// over the top too, it seems).
fn extent(polys: &[Vec<crate::cgraster::Point>], ((x0, x1), (y0, y1)): ((usize, usize), (usize, usize))) -> ([f64; 4], [bool; 4]) {
    use crate::cgraster::Point;
    let cut = |poly: &[Point], inside: &dyn Fn(Point) -> f64| -> Vec<Point> {
        let mut out = Vec::new();
        for (i, q) in poly.iter().enumerate() {
            let p = poly[(i + poly.len() - 1) % poly.len()];
            let (from, to) = (inside(p), inside(*q));
            if (from < 0.0) != (to < 0.0) {
                let t = from / (from - to);
                out.push(Point { x: p.x + (q.x - p.x) * t, y: p.y + (q.y - p.y) * t });
            }
            if to >= 0.0 {
                out.push(*q);
            }
        }
        out
    };
    let [x0, x1, y0, y1] = [x0, x1, y0, y1].map(|v| v as f64);
    let (mut out, mut beside, mut flat) = ([f64::MAX, f64::MAX, f64::MIN, f64::MIN], false, false);
    let (mut one, mut other) = (f64::MAX, f64::MAX);
    let (mut top, mut beyond) = (f64::MIN, f64::MIN);
    let add = |to: &mut [f64; 4], p: &Point| *to = [to[0].min(p.x), to[1].min(p.y), to[2].max(p.x), to[3].max(p.y)];
    for poly in polys {
        let mut own = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        poly.iter().for_each(|p| add(&mut own, p));
        let rows = cut(&cut(poly, &|p| p.y - y0), &|p| y1 - p.y);
        let left = cut(&cut(&rows, &|p| p.x - x0), &|p| x1 - p.x);
        if own[0] == own[2] || own[1] == own[3] {
            flat = true;
            continue;
        }
        if left.is_empty() {
            beside = true;
            continue;
        }
        left.iter().for_each(|p| {
            add(&mut out, p);
            one = one.min(p.x);
            top = top.max(p.y);
        });
        cut(&cut(&cut(&cut(poly, &|p| p.x - x0), &|p| x1 - p.x), &|p| p.y - y0), &|p| y1 - p.y).iter().for_each(|p| other = other.min(p.x));
        let first = poly.first().filter(|p| (y0..=y1).contains(&p.y)).copied();
        let edges = [y0, y1].into_iter().filter(|y| (own[1]..own[3]).contains(y)).filter_map(|y| rows.iter().find(|p| (p.y - y).abs() < 1e-9).copied());
        for p in first.into_iter().chain(edges) {
            add(&mut out, &Point { x: p.x.clamp(x0, x1), y: p.y });
            beyond = beyond.max(p.y);
        }
    }
    (out, [beside, flat, (one + 1e-6).floor() != (other + 1e-6).floor(), (top - 1e-6).ceil() < (beyond - 1e-6).ceil()])
}

/// A Vector rendition (layout 9): flags 4, no size or scale, pixel format
/// `PDF ` or `SVG ` (stored backwards), the composition and 0x3ee TLVs, and
/// the file as `DWAR`, a flag and its length: an SVG LZFSE-compressed (flag
/// 1) when that is smaller, a PDF uncompressed (flag 0) as CoreGraphics
/// writes it again (crate::pdf), or as it is where this actool can't (then
/// the second value says why).
pub fn csi(name: &str, kind: Kind, data: &[u8], flags: u32) -> (Vec<u8>, Option<String>) {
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
    (data_csi(name, LAYOUT_VECTOR, 4 | flags, 0, 0, format, &t, &payload), error)
}

#[cfg(test)]
mod tests {
    use super::{cuts_in_doubt, draw_fills, leaning_strokes_in_doubt, level_edges_in_doubt, twins_in_doubt, uneven_at_foot, Kind, Mixed};

    /// Premultiplied colours, what is below them and what Xcode 27.2 made of
    /// the two: pixels in which another order of rounding gives another value.
    #[test]
    fn multiply_and_overlay_are_xcode_s() {
        type Pixel = [u8; 4];
        let cases: &[(Mixed, Pixel, Pixel, Pixel)] = &[
            (Mixed::Multiply, [78, 71, 150, 204], [15, 19, 5, 20], [79, 75, 142, 208]),
            (Mixed::Multiply, [52, 39, 56, 87], [70, 35, 11, 156], [81, 44, 31, 190]),
            (Mixed::Multiply, [103, 141, 71, 161], [98, 73, 73, 153], [117, 124, 76, 217]),
            (Mixed::Multiply, [49, 25, 11, 61], [25, 95, 55, 102], [53, 97, 51, 139]),
            (Mixed::MultiplyTwice, [14, 14, 16, 20], [7, 37, 17, 59], [17, 47, 29, 75]),
            (Mixed::MultiplyTwice, [115, 19, 67, 209], [7, 77, 122, 158], [48, 27, 79, 237]),
            (Mixed::MultiplyTwice, [28, 39, 3, 102], [77, 61, 109, 231], [57, 49, 67, 240]),
            (Mixed::Overlay, [90, 163, 109, 194], [77, 108, 3, 128], [119, 200, 58, 225]),
            (Mixed::Overlay, [54, 39, 110, 181], [43, 18, 16, 77], [71, 38, 95, 203]),
            (Mixed::Overlay, [11, 64, 64, 95], [229, 121, 193, 232], [229, 141, 204, 241]),
        ];
        for &(how, s, d, want) in cases {
            let mut got = d;
            how.mix(s.map(u32::from), &mut got);
            assert_eq!(got, want, "{how:?} {s:?} on {d:?}");
        }
    }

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

    /// Whether an SVG is known to be drawn as Xcode does, and whether it's warned of
    /// for a stroke.
    fn known(size: (u32, u32), body: &str, scale: f64) -> (bool, bool) {
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{0}" height="{1}" viewBox="0 0 {0} {1}">{body}</svg>"#, size.0, size.1);
        let points = (size.0 as f64, size.1 as f64);
        let pixels = ((points.0 * scale) as u32, (points.1 * scale) as u32);
        let (_, _, exact) = super::render(Kind::Svg, svg.as_bytes(), points, scale, pixels, &mut false).unwrap();
        (exact, leaning_strokes_in_doubt(Kind::Svg, svg.as_bytes(), points, scale))
    }

    /// Strokes that are level or upright but for a hair: refused with an edge near a
    /// pixel's, where Xcode draws a whole row more, and warned of elsewhere.
    #[test]
    fn strokes_off_level_by_a_hair() {
        let at = |d: &str, width: f64, cap: &str| known((28, 16), &format!(r##"<path d="{d}" fill="none" stroke="#000" stroke-width="{width}" stroke-linecap="{cap}"/>"##), 1.0);
        assert_eq!(at("M0 6.5001L28 6.5002", 3.0, "butt"), (false, true));
        assert_eq!(at("M2 6.75L20 6.7501", 3.0, "butt"), (true, true));
        // Level, or leaning by more than that.
        assert_eq!(at("M2 6.75L20 6.75", 3.0, "butt"), (true, false));
        assert_eq!(at("M2 6.75L20 7.25", 3.0, "butt"), (true, false));
        // A last leg hardly there, and a level one a hair off a pixel's edge.
        assert_eq!(at("M2 6.75L20 6.75L20.004 6.75", 3.0, "butt").1, true);
        assert_eq!(at("M4 6.5002L20 6.5002", 3.0, "round"), (true, true));
    }

    /// What the canvas leaves of a square cap is a rectangle, whose curve goes
    /// under the canvas beside it: one pixel of it was a level off.
    #[test]
    fn caps_cut_to_a_rectangle() {
        let at = |x: f64| {
            let page = format!("0.527036 0.3802195 0.631455 RG 11.658 w 2 J 0 j {x} -0.5 m 66.9 -0.5 69.9 -0.2 72 0.1 c S\n");
            let pdf = format!("%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 57 22] /Contents 4 0 R /Resources << >> >>\nendobj\n4 0 obj\n<< /Length {} >>\nstream\n{page}endstream\nendobj\ntrailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n", page.len());
            super::render(Kind::Pdf, pdf.as_bytes(), (57.0, 22.0), 1.0, (57, 22), &mut false).unwrap().2
        };
        assert!(!at(62.4));
        // Wholly beside the canvas.
        assert!(at(63.4));
    }

    /// Shapes through a rectangle that ends right at their step, as in the probes that
    /// Xcode drew otherwise, or leaves a sliver of them, which isn't drawn.
    #[test]
    fn shapes_a_hair_inside_a_clip() {
        let through = |size, clip: &str, d: &str, scale| known(size, &format!(r##"<g clip-path="url(#a)"><path d="{d}" fill="#24e7fd"/></g><defs><clipPath id="a"><path d="{clip}"/></clipPath></defs>"##), scale).0;
        let step = "M7 9L5.7 9L5.7 0L-1 0L-1 -1L7 -1Z";
        assert!(through((7, 10), "M5.7135 7L0 7L0 0L5.7135 0Z", step, 1.0));
        assert!(through((7, 10), "M7 7L0 7L0 0L7 0Z", step, 1.0));
        let sliver = "M0 -1L1.005 -1L1.005 4.002L4 4.002L4 10L0 10Z";
        assert!(through((11, 15), "M1 4L2 4L2 0.0116L1 0.0116Z", sliver, 1.0));
        let house = "M16 25.99985L16 23L23.5 9L31 23L31 25.99985Z";
        assert!(!through((31, 30), "M29.5539 13.0001L9.996 13.0001L9.996 5L29.5539 5Z", house, 2.0));
        assert!(through((31, 30), "M29.5539 13L9.996 13L9.996 5L29.5539 5Z", house, 2.0));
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
            let (fills, _) = crate::pdf::fills(&pdf, scale as f64)?;
            let (ours, sure) = draw_fills(&fills, scale as f64, None, false, w, h);
            let hex = |c: [u8; 4]| c.map(|b| format!("{b:02x}")).concat();
            let off: Vec<String> = ours.chunks_exact(4).zip(want.chunks_exact(4)).enumerate().map(|(i, (a, b))| (i, [a[0], a[1], a[2], a[3]], [b[2], b[1], b[0], b[3]])).filter(|(_, a, b)| a != b).map(|(i, a, b)| format!("{},{}:{}:{}", i % w, i / w, hex(a), hex(b))).collect();
            let points = (w as f64 / scale as f64, h as f64 / scale as f64);
            if off.is_empty() || !sure || [twins_in_doubt, cuts_in_doubt, level_edges_in_doubt].iter().any(|doubt| doubt(Kind::Pdf, &pdf, points, scale as f64, (w as u32, h as u32))) {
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
