//! An SVG of fills and strokes as paths in pixels, read in double
//! precision as CoreSVG reads it (crate::vector draws them with
//! crate::cgraster): usvg keeps paths in float32, which CoreGraphics' 1/4096
//! grid shows at 2x and 3x (a probe of a circle, byte-identical to Xcode's at
//! 1x only).
//!
//! What it reads: the root's size and view box (fitted to it centred, the
//! default `xMidYMid meet`); groups, and a clip over the whole view box;
//! paths of lines, cubics, quadratics and arcs;
//! rectangles, rounded ones too; circles and ellipses as four cubics
//! (`κ = 0.5522847498`, a probe of every start and direction, all the same);
//! lines, polylines and polygons; transforms; `fill` and `fill-rule`, with a
//! colour or a gradient (crate::gradient); opacity; and
//! `stroke` with its width, caps, joins and miter limit, for widths over a
//! pixel, as the fill of its outline (crate::cgstroke). Those are read from
//! attributes, `style` and style sheets of classes. Anything else (dashes,
//! other clips, masks, other elements) is None, for the other drawing.

use crate::cgraster::{Element, Point};
use crate::cgstroke::{Cap, Join, Style};
use crate::gradient::{Axis, Gradient, Stop};
use crate::pdf::{Fill, Through};

const KAPPA: f64 = 0.5522847498307936;

type Matrix = [f64; 6];

fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

fn number(n: roxmltree::Node, name: &str) -> Option<f64> {
    n.attribute(name).map_or(Some(0.0), |v| v.trim().parse::<f64>().ok())
}

/// The fills of `data` in pixels at `scale`, y up from the bottom of a
/// canvas of `height` points, and whether every stroke's outline is one that
/// always matched CoreGraphics'; None where it holds anything else. A symbol's
/// `glyph` is placed across by one matrix, an image in two steps.
pub fn fills(data: &[u8], scale: f64, height: f64, glyph: bool) -> Option<(Vec<Fill>, bool)> {
    let text = std::str::from_utf8(data).ok()?;
    let doc = roxmltree::Document::parse_with_options(text, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }).ok()?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" || root.attribute("preserveAspectRatio").is_some() {
        return None;
    }
    let size = crate::icon::svg_size(data).ok()?;
    // The view box fitted to the size, centred.
    let mut base: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    if let Some(vb) = root.attribute("viewBox") {
        let n: Vec<f64> = vb.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).map(|s| s.parse::<f64>().ok()).collect::<Option<_>>()?;
        let [x, y, w, h] = n[..] else { return None };
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let s = (size.0 / w).min(size.1 / h);
        base = [s, 0.0, 0.0, s, (size.0 - w * s) / 2.0 - x * s, (size.1 - h * s) / 2.0 - y * s];
    }
    // From the SVG's user space to pixels, y up.
    let to_pixels = |m: &Matrix, (px, py): (f64, f64)| {
        let (x, y) = (m[0] * px + m[2] * py + m[4], m[1] * px + m[3] * py + m[5]);
        // In this order: the last bit decides where some strokes are divided;
        // a glyph's by one matrix, where it decides which side of the canvas'
        // edge an end of a rectangle's left side is (crate::cgraster).
        let across = if glyph { m[0] * scale * px + m[2] * scale * py + m[4] * scale } else { x * scale };
        Point { x: across, y: height * scale - y * scale }
    };
    let sheet = sheet(root)?;
    let mut out = (Vec::new(), true);
    walk(root, &base, &Paint { canvas: (size.0 * scale, height * scale), ..Paint::default() }, &sheet, scale, &to_pixels, &mut out)?;
    Some(out)
}

/// What a shape is painted with.
#[derive(Clone)]
enum Source {
    /// sRGB, and its opacity.
    Colour([u8; 3], f64),
    /// The element of this identifier.
    Url(String),
}

/// The painting properties an element inherits.
#[derive(Clone)]
struct Paint {
    fill: Option<Source>,
    even_odd: bool,
    stroke: Option<Source>,
    width: f64,
    style: Style,
    fill_opacity: f64,
    stroke_opacity: f64,
    /// The element's own, not inherited.
    opacity: f64,
    /// The groups' around it, multiplied.
    around: f64,
    /// What it's all painted through.
    through: Option<Through>,
    /// The canvas in pixels.
    canvas: (f64, f64),
}

impl Default for Paint {
    fn default() -> Paint {
        Paint { fill: Some(Source::Colour([0, 0, 0], 1.0)), even_odd: false, stroke: None, width: 1.0, style: Style { join: Join::Miter, cap: Cap::Butt, miter_limit: 4.0 }, fill_opacity: 1.0, stroke_opacity: 1.0, opacity: 1.0, around: 1.0, through: None, canvas: (0.0, 0.0) }
    }
}

const PROPERTIES: [&str; 14] = ["fill-opacity", "stroke-opacity", "opacity", "fill", "fill-rule", "stroke", "stroke-width", "stroke-linecap", "stroke-linejoin", "stroke-miterlimit", "stroke-dasharray", "display", "visibility", "clip-rule"];

impl Paint {
    /// Sets one property; None for a value this can't draw.
    fn set(&mut self, name: &str, value: &str) -> Option<()> {
        let colour = |v: &str| -> Option<Option<Source>> {
            if v == "none" {
                return Some(None);
            }
            if let Some(id) = v.strip_prefix("url(#").and_then(|v| v.strip_suffix(')')) {
                return Some(Some(Source::Url(id.to_string())));
            }
            // `#rgba` and `#rrggbbaa` paint nothing.
            if v.starts_with('#') && [5, 9].contains(&v.len()) {
                return Some(None);
            }
            let c = plain(v)?;
            let opacity = match v.strip_prefix("rgba(").and_then(|v| v.strip_suffix(')')) {
                Some(v) => v.rsplit(',').next().and_then(opacity)?,
                None => 1.0,
            };
            Some(Some(Source::Colour([c.red, c.green, c.blue], opacity)))
        };
        match (name, value) {
            ("fill", v) => self.fill = colour(v)?,
            ("stroke", v) => self.stroke = colour(v)?,
            ("fill-rule", "nonzero") => self.even_odd = false,
            ("fill-rule", "evenodd") => self.even_odd = true,
            ("stroke-width", v) => self.width = v.strip_suffix("px").unwrap_or(v).parse().ok().filter(|w| *w >= 0.0)?,
            ("stroke-linecap", "butt") => self.style.cap = Cap::Butt,
            ("stroke-linecap", "round") => self.style.cap = Cap::Round,
            ("stroke-linecap", "square") => self.style.cap = Cap::Square,
            ("stroke-linejoin", "miter") => self.style.join = Join::Miter,
            ("stroke-linejoin", "round") => self.style.join = Join::Round,
            ("stroke-linejoin", "bevel") => self.style.join = Join::Bevel,
            ("stroke-miterlimit", v) => self.style.miter_limit = v.parse().ok().filter(|m| *m >= 1.0)?,
            ("stroke-dasharray", "none") => {}
            ("fill-opacity", v) => self.fill_opacity = opacity(v)?,
            ("stroke-opacity", v) => self.stroke_opacity = opacity(v)?,
            ("opacity", v) => self.opacity = opacity(v)?,
            // CoreSVG draws hidden elements like others (nine probes).
            ("display" | "visibility", _) => {}
            // Changes nothing, in a `clipPath` either (its paths are filled
            // by the nonzero rule always; 18 probes).
            ("clip-rule", _) => {}
            // About the whole document's backdrop, which filters alone use.
            ("enable-background", _) => {}
            // CoreSVG paints what's blended like anything else.
            ("mix-blend-mode", "normal" | "multiply" | "overlay") => {}
            _ => return None,
        }
        Some(())
    }
}

/// A number, or a percentage as its share of one.
fn share(v: &str) -> Option<f64> {
    match v.trim().strip_suffix('%') {
        Some(v) => v.parse::<f64>().ok().map(|v| v / 100.0),
        None => v.trim().parse::<f64>().ok(),
    }
}

/// An opacity as a number (CoreSVG ignores percentages).
fn opacity(v: &str) -> Option<f64> {
    v.trim().parse::<f64>().ok().filter(|o| (0.0..=1.0).contains(o))
}

/// A colour by name, `#rgb`, `#rrggbb`, or `rgb()` or `rgba()` of numbers
/// with commas; CoreSVG doesn't read others as CSS does.
fn plain(v: &str) -> Option<svgtypes::Color> {
    let named = v.chars().all(|c| c.is_ascii_alphabetic());
    let hex = v.starts_with('#') && [4, 7].contains(&v.len());
    let call = |name: &str, commas: usize| v.starts_with(name) && !v.contains(['%', '/']) && v.matches(',').count() == commas;
    v.parse().ok().filter(|_| named || hex || call("rgb(", 2) || call("rgba(", 3))
}

type Declarations = Vec<(String, String)>;

fn declarations(text: &str) -> Option<Declarations> {
    text.split(';').map(str::trim).filter(|d| !d.is_empty()).map(|d| d.split_once(':').map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))).collect()
}

/// A style sheet's rule for a class, and where in the document its sheet is:
/// it applies to elements after that alone.
struct Rule {
    class: String,
    body: Declarations,
    at: usize,
}

/// The document's style sheets, rules of classes alone, in order.
fn sheet(root: roxmltree::Node) -> Option<Vec<Rule>> {
    let mut out = Vec::new();
    for style in root.descendants().filter(|n| n.tag_name().name() == "style") {
        let text: String = style.children().filter_map(|c| c.text()).collect();
        for rule in text.split('}').map(str::trim).filter(|r| !r.is_empty()) {
            let (selectors, body) = rule.split_once('{')?;
            let body = declarations(body)?;
            for s in selectors.split(',') {
                let class = s.trim().strip_prefix('.')?;
                if class.is_empty() || !class.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                    return None;
                }
                out.push(Rule { class: class.to_string(), body: body.clone(), at: style.range().start });
            }
        }
    }
    Some(out)
}

/// The drawing of the element `n` (and its children), `ctm` from its user
/// space, with the painting it inherits.
fn walk(n: roxmltree::Node, ctm: &Matrix, paint: &Paint, sheet: &[Rule], scale: f64, to_pixels: &dyn Fn(&Matrix, (f64, f64)) -> Point, out: &mut (Vec<Fill>, bool)) -> Option<()> {
    let tag = n.tag_name().name();
    let geometry: &[&str] = match tag {
        "svg" if n.parent_element().is_none() => &["width", "height", "viewBox", "version", "x", "y"],
        "g" => &[],
        "path" => &["d"],
        "rect" => &["x", "y", "width", "height", "rx", "ry"],
        "circle" => &["cx", "cy", "r"],
        "ellipse" => &["cx", "cy", "rx", "ry"],
        "line" => &["x1", "y1", "x2", "y2"],
        "polygon" | "polyline" => &["points"],
        // Drawn only where something uses them.
        "title" | "desc" | "style" | "clipPath" | "filter" | "linearGradient" | "radialGradient" => return Some(()),
        "defs" if n.children().all(|c| !c.is_element() || ["style", "clipPath", "filter", "linearGradient", "radialGradient"].contains(&c.tag_name().name())) => return Some(()),
        _ => return None,
    };
    for a in n.attributes() {
        let name = a.name();
        let allowed = geometry.contains(&name) || PROPERTIES.contains(&name) || ["transform", "id", "class", "style", "data-name", "clip-path"].contains(&name) || (tag == "g" && name == "filter");
        // The root's namespace declarations come as attributes in no namespace.
        let namespace = a.namespace().is_some() || name == "xmlns";
        if !allowed && !namespace {
            return None;
        }
    }
    let outside = *ctm;
    let ctm = match n.attribute("transform") {
        Some(t) => {
            let t: svgtypes::Transform = t.parse().ok()?;
            multiply(&[t.a, t.b, t.c, t.d, t.e, t.f], ctm)
        }
        None => *ctm,
    };
    // The style sheets' classes, the last of its `class` winning; then its
    // attributes, over them; then `style` (eleven probes).
    let mut paint = Paint { opacity: 1.0, ..paint.clone() };
    let mut clip = None;
    for class in n.attribute("class").unwrap_or("").split_whitespace() {
        for rule in sheet.iter().filter(|r| r.class == class && r.at < n.range().start) {
            for (name, value) in &rule.body {
                if name == "clip-path" {
                    clip = Some(value.clone());
                    continue;
                }
                paint.set(name, value)?;
            }
        }
    }
    for name in PROPERTIES {
        if let Some(v) = n.attribute(name) {
            paint.set(name, v.trim())?;
        }
    }
    clip = n.attribute("clip-path").map(str::to_string).or(clip);
    for (name, value) in declarations(n.attribute("style").unwrap_or(""))? {
        if name == "clip-path" {
            clip = Some(value);
            continue;
        }
        // CoreSVG draws a group as if its filter weren't there (a shape's it
        // applies).
        if tag != "g" || name != "filter" {
            paint.set(&name, &value)?;
        }
    }
    if let Some(t) = clip.map_or(Some(None), |c| through(n, &c, &outside, to_pixels))? {
        // (A rectangle around the canvas clips nothing.)
        if !(t.rect && around(&t.path, paint.canvas)) {
            // A clip through another isn't looked at.
            if paint.through.is_some() {
                return None;
            }
            paint.through = Some(t);
        }
    }
    // Nor how one goes with an opacity.
    if paint.through.is_some() && paint.opacity * paint.around != 1.0 {
        return None;
    }
    let p = |x: f64, y: f64| to_pixels(&ctm, (x, y));
    let (path, rounded);
    match tag {
        "svg" | "g" if paint.opacity != 1.0 => {
            // A group within one takes that one's opacity as well as its own.
            paint.around *= paint.opacity;
            let mut layer = (Vec::new(), true);
            for c in n.children().filter(|c| c.is_element()) {
                walk(c, &ctm, &paint, sheet, scale, to_pixels, &mut layer)?;
            }
            out.1 &= layer.1;
            out.0.push(apart(layer.0, paint.around));
            return Some(());
        }
        "svg" | "g" => {
            for c in n.children().filter(|c| c.is_element()) {
                walk(c, &ctm, &paint, sheet, scale, to_pixels, out)?;
            }
            return Some(());
        }
        _ => (path, rounded) = outline(n, &p)?,
    }
    if path.is_empty() {
        // With a gradient it isn't always nothing: one in `userSpaceOnUse` fills
        // the whole canvas in Xcode's bitmaps, or all of a clip (measured for an
        // empty `d` or none, and a `rect` or `circle` without a size; one in the
        // shape's own box draws nothing). A stroke's isn't measured.
        let gradient = |paint: &Option<Source>| matches!(paint, Some(Source::Url(_)));
        return (!gradient(&paint.fill) && !gradient(&paint.stroke)).then_some(());
    }
    // One paint takes the element's opacity as its own; two are drawn apart.
    // An opacity of its own takes the groups' around it as well, as a group's
    // does (150 random nestings).
    let own = if paint.opacity == 1.0 { 1.0 } else { paint.opacity * paint.around };
    let layered = paint.opacity != 1.0 && paint.fill.is_some() && paint.stroke.is_some();
    let painted = |source: &Source, path: Vec<Element>, even_odd: bool, opacity: f64, boxes: Option<bool>, stroked: bool| -> Option<Fill> {
        let alone = if layered { 1.0 } else { own };
        Some(match source {
            Source::Colour([r, g, b], alpha) => {
                let opacity = opacity * alpha * alone;
                // In single precision, which decides halves (684 of them, each
                // channel times each hundredth).
                let alpha = opacity as f32 * 255.0;
                let colour = [*r, *g, *b, 255].map(|c| (c as f32 / 255.0 * alpha).round() as u8);
                Fill { hair: None, path, even_odd, clip: paint.through.clone(), stroke: None, colour, deep: None, gradient: None, shading: None, whole: None, image: None, layer: None, blend: Default::default() }
            }
            Source::Url(id) => {
                let mut gradient = gradient(n, id, &path, stroked, opacity, &ctm, scale, to_pixels)?;
                gradient.opacity = (alone * 255.0).round() as u8;
                gradient.boxes = boxes;
                Fill { hair: None, path, even_odd, clip: paint.through.clone(), stroke: None, colour: [0; 4], deep: None, gradient: Some(gradient), shading: None, whole: None, image: None, layer: None, blend: Default::default() }
            }
        })
    };
    let stroke = 'stroke: {
    match &paint.stroke {
        Some(source) if paint.width > 0.0 => {
            // A similarity, so the stroke keeps one width, over a pixel.
            let [a, b, c, d, ..] = ctm;
            if (a * a + b * b - c * c - d * d).abs() > 1e-12 || (a * c + b * d).abs() > 1e-12 {
                return None;
            }
            let width = paint.width * a.hypot(b) * scale;
            // Where the last bit matters, it's known without a transform only.
            let plain = ctm == [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
            // One at most a pixel wide isn't outlined (crate::cgthin), and
            // known in one colour without a clip only.
            let thin = width <= 1.0;
            if thin && (paint.through.is_some() || !matches!(source, Source::Colour(..))) {
                return None;
            }
            // Outlined as the SVG is, y down, which isn't the outline's mirror
            // image drawn y up.
            // One the transform mirrors is outlined before that: the
            // outline's order decides a level where edges meet (3 of 48
            // mirrored strokes).
            let across = if a * d - b * c < 0.0 { -1.0 } else { 1.0 };
            if thin {
                out.1 &= !rounded;
                let mut fill = painted(source, path.clone(), false, paint.stroke_opacity, None, true)?;
                fill.stroke = Some(crate::pdf::Stroke { width, style: paint.style, mirrored: false, plain, thin: None, turned: b != 0.0 });
                break 'stroke Some(fill);
            }
            let (outline, sure) = crate::cgstroke::stroke(&mirrored(&path, across), width, &paint.style, plain);
            out.1 &= sure && !rounded;
            // A gradient is clipped to the outline by the shape's own rule.
            let even_odd = paint.even_odd && matches!(source, Source::Url(_));
            let mut fill = painted(source, mirrored(&outline, across), even_odd, paint.stroke_opacity, None, true)?;
            fill.hair = crate::cgstroke::off_level(&path, width);
            Some(fill)
        }
        _ => None,
    }
    };
    // A line has no inside.
    let mut fills = Vec::new();
    if let Some(source) = paint.fill.as_ref().filter(|_| tag != "line") {
        let boxes = match tag {
            // 70 of 70 begun rightwards and then down are clip rectangles, but
            // 2 of 4 begun downwards aren't; the other ways are too few.
            "path" => match path[..] {
                [Element::Move(a), Element::Line(b), Element::Line(c), ..] if b.x > a.x && b.y == a.y && c.y < b.y => Some(true),
                _ => None,
            },
            "rect" if ctm[0] * ctm[3] - ctm[1] * ctm[2] < 0.0 => match path[..] {
                // Mirrored left to right (8 of 8).
                [Element::Move(a), Element::Line(b), Element::Line(c), ..] if b.x < a.x && b.y == a.y && c.y < b.y => Some(true),
                _ => None,
            },
            "rect" => Some(false),
            _ => None,
        };
        fills.push(painted(source, path, paint.even_odd, paint.fill_opacity, boxes, false)?);
    }
    fills.extend(stroke);
    if layered {
        fills = vec![apart(fills, own)];
    }
    out.0.extend(fills);
    Some(())
}

/// The outline of a shape's element in pixels (`p` places a point), none for one
/// without an area, and whether it's a rectangle with a side all corners.
fn outline(n: roxmltree::Node, p: &dyn Fn(f64, f64) -> Point) -> Option<(Vec<Element>, bool)> {
    let tag = n.tag_name().name();
    let mut path = Vec::new();
    let mut rounded = false;
    match tag {
        "path" => {
            let (mut cur, mut start, mut last_ctrl) = ((0.0, 0.0), (0.0, 0.0), None::<(f64, f64)>);
            let mut last_quad = None::<(f64, f64)>;
            let quadratic = |c: (f64, f64), b: (f64, f64)| Element::Quadratic(p(c.0, c.1), p(b.0, b.1));
            for seg in svgtypes::PathParser::from(n.attribute("d")?) {
                use svgtypes::PathSegment as S;
                let seg = seg.ok()?;
                let rel = |abs: bool, x: f64, y: f64, cur: (f64, f64)| if abs { (x, y) } else { (cur.0 + x, cur.1 + y) };
                match seg {
                    S::MoveTo { abs, x, y } => {
                        cur = rel(abs, x, y, cur);
                        start = cur;
                        path.push(Element::Move(p(cur.0, cur.1)));
                        last_ctrl = None;
                    }
                    S::LineTo { abs, x, y } => {
                        cur = rel(abs, x, y, cur);
                        path.push(Element::Line(p(cur.0, cur.1)));
                        last_ctrl = None;
                    }
                    S::HorizontalLineTo { abs, x } => {
                        cur = (if abs { x } else { cur.0 + x }, cur.1);
                        path.push(Element::Line(p(cur.0, cur.1)));
                        last_ctrl = None;
                    }
                    S::VerticalLineTo { abs, y } => {
                        cur = (cur.0, if abs { y } else { cur.1 + y });
                        path.push(Element::Line(p(cur.0, cur.1)));
                        last_ctrl = None;
                    }
                    S::CurveTo { abs, x1, y1, x2, y2, x, y } => {
                        let (a, b, e) = (rel(abs, x1, y1, cur), rel(abs, x2, y2, cur), rel(abs, x, y, cur));
                        path.push(Element::Cubic(p(a.0, a.1), p(b.0, b.1), p(e.0, e.1)));
                        (cur, last_ctrl) = (e, Some(b));
                    }
                    S::SmoothCurveTo { abs, x2, y2, x, y } => {
                        let a = last_ctrl.map_or(cur, |c| (2.0 * cur.0 - c.0, 2.0 * cur.1 - c.1));
                        let (b, e) = (rel(abs, x2, y2, cur), rel(abs, x, y, cur));
                        path.push(Element::Cubic(p(a.0, a.1), p(b.0, b.1), p(e.0, e.1)));
                        (cur, last_ctrl) = (e, Some(b));
                    }
                    S::Quadratic { abs, x1, y1, x, y } => {
                        let (c, e) = (rel(abs, x1, y1, cur), rel(abs, x, y, cur));
                        path.push(quadratic(c, e));
                        (cur, last_ctrl, last_quad) = (e, None, Some(c));
                        continue;
                    }
                    S::SmoothQuadratic { abs, x, y } => {
                        let c = last_quad.map_or(cur, |c| (2.0 * cur.0 - c.0, 2.0 * cur.1 - c.1));
                        let e = rel(abs, x, y, cur);
                        path.push(quadratic(c, e));
                        (cur, last_ctrl, last_quad) = (e, None, Some(c));
                        continue;
                    }
                    S::EllipticalArc { abs, rx, ry, x_axis_rotation, large_arc, sweep, x, y } => {
                        let e = rel(abs, x, y, cur);
                        // CoreSVG's own path has this line of no length.
                        path.push(Element::Line(p(cur.0, cur.1)));
                        for [a, b, c] in arc(cur, (rx, ry), x_axis_rotation, large_arc, sweep, e)? {
                            path.push(Element::Cubic(p(a.0, a.1), p(b.0, b.1), p(c.0, c.1)));
                        }
                        (cur, last_ctrl) = (e, None);
                    }
                    S::ClosePath { .. } => {
                        path.push(Element::Close);
                        cur = start;
                        last_ctrl = None;
                    }
                }
                last_quad = None;
            }
        }
        "rect" => {
            let (x, y, w, h) = (number(n, "x")?, number(n, "y")?, number(n, "width")?, number(n, "height")?);
            if w <= 0.0 || h <= 0.0 {
                return Some((path, false));
            }
            let radius = |name: &str| n.attribute(name).map(|_| number(n, name).filter(|r| *r >= 0.0));
            let (rx, ry) = match (radius("rx"), radius("ry")) {
                (None, None) => (0.0, 0.0),
                (Some(r), None) | (None, Some(r)) => (r?, r?),
                (Some(rx), Some(ry)) => (rx?, ry?),
            };
            let (rx, ry) = (rx.min(w / 2.0), ry.min(h / 2.0));
            // A side with nothing between its corners: of such strokes 5 of 15
            // turned ones differed, and 1 of 16 upright ones.
            rounded = rx >= w / 2.0 - 1e-6 || ry >= h / 2.0 - 1e-6;
            if rx == 0.0 || ry == 0.0 {
                path.extend([Element::Move(p(x, y)), Element::Line(p(x + w, y)), Element::Line(p(x + w, y + h)), Element::Line(p(x, y + h)), Element::Close]);
            } else {
                // From the middle of the right side, down first.
                let (r, b, jx, jy) = (x + w, y + h, rx * (1.0 - KAPPA), ry * (1.0 - KAPPA));
                path.push(Element::Move(p(r, y + h / 2.0)));
                path.push(Element::Line(p(r, b - ry)));
                path.push(Element::Cubic(p(r, b - jy), p(r - jx, b), p(r - rx, b)));
                path.push(Element::Line(p(x + rx, b)));
                path.push(Element::Cubic(p(x + jx, b), p(x, b - jy), p(x, b - ry)));
                path.push(Element::Line(p(x, y + ry)));
                path.push(Element::Cubic(p(x, y + jy), p(x + jx, y), p(x + rx, y)));
                path.push(Element::Line(p(r - rx, y)));
                path.push(Element::Cubic(p(r - jx, y), p(r, y + jy), p(r, y + ry)));
                path.push(Element::Close);
            }
        }
        "circle" | "ellipse" => {
            let (cx, cy) = (number(n, "cx")?, number(n, "cy")?);
            let (rx, ry) = if tag == "circle" { (number(n, "r")?, number(n, "r")?) } else { (number(n, "rx")?, number(n, "ry")?) };
            if rx <= 0.0 || ry <= 0.0 {
                return Some((path, false));
            }
            let (kx, ky) = (rx * KAPPA, ry * KAPPA);
            path.push(Element::Move(p(cx + rx, cy)));
            path.push(Element::Cubic(p(cx + rx, cy + ky), p(cx + kx, cy + ry), p(cx, cy + ry)));
            path.push(Element::Cubic(p(cx - kx, cy + ry), p(cx - rx, cy + ky), p(cx - rx, cy)));
            path.push(Element::Cubic(p(cx - rx, cy - ky), p(cx - kx, cy - ry), p(cx, cy - ry)));
            path.push(Element::Cubic(p(cx + kx, cy - ry), p(cx + rx, cy - ky), p(cx + rx, cy)));
            path.push(Element::Close);
        }
        "line" => path.extend([Element::Move(p(number(n, "x1")?, number(n, "y1")?)), Element::Line(p(number(n, "x2")?, number(n, "y2")?))]),
        "polygon" | "polyline" => {
            let v: Vec<f64> = n.attribute("points")?.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).map(|s| s.parse::<f64>().ok()).collect::<Option<_>>()?;
            if v.len() < 6 || v.len() % 2 != 0 {
                return None;
            }
            for (i, q) in v.chunks(2).enumerate() {
                path.push(if i == 0 { Element::Move(p(q[0], q[1])) } else { Element::Line(p(q[0], q[1])) });
            }
            if tag == "polygon" {
                path.push(Element::Close);
            }
        }
        _ => return None,
    }
    Some((path, rounded))
}

/// What a `clip-path` lets through, and None in it where that's everything: one
/// that isn't there or is empty clips nothing. `ctm` is the space around the
/// element that has it: CoreSVG places a clip as if neither the element nor the
/// `clipPath` had a transform, but a shape in it keeps its own; several shapes
/// are one outline, filled by the nonzero rule (4,000 probes).
fn through(n: roxmltree::Node, value: &str, ctm: &Matrix, to_pixels: &dyn Fn(&Matrix, (f64, f64)) -> Point) -> Option<Option<Through>> {
    if value == "none" {
        return Some(None);
    }
    let id = value.trim().strip_prefix("url(#")?.strip_suffix(')')?;
    let root = n.document().root_element();
    let Some(clip) = root.descendants().find(|c| c.attribute("id") == Some(id)) else { return Some(None) };
    if clip.tag_name().name() != "clipPath" || !clip.attributes().all(|a| ["id", "clip-rule", "fill-rule", "transform", "class"].contains(&a.name())) {
        return None;
    }
    // Whether it's a rectangle is known where no more than the clip's own
    // transforms place it (none of 1,259 wrong), and of a `rect` that nothing
    // turns (none of 703); else a last bit decides (55 of 971 wrong).
    let straight = |m: &Matrix| m[1] == 0.0 && m[2] == 0.0;
    let mut certain = *ctm == [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let (mut path, mut shapes, mut element) = (Vec::new(), 0, false);
    for c in clip.children().filter(|c| c.is_element()) {
        let tag = c.tag_name().name();
        // (What it's painted with says nothing.)
        let shape: &[&str] = match tag {
            "path" => &["d"],
            "rect" => &["x", "y", "width", "height", "rx", "ry"],
            "circle" => &["cx", "cy", "r"],
            "ellipse" => &["cx", "cy", "rx", "ry"],
            "polygon" => &["points"],
            _ => return None,
        };
        if !c.attributes().all(|a| shape.contains(&a.name()) || ["id", "class", "transform", "fill", "fill-rule", "clip-rule", "fill-opacity", "opacity"].contains(&a.name())) {
            return None;
        }
        let own = match c.attribute("transform") {
            Some(t) => {
                let t: svgtypes::Transform = t.parse().ok()?;
                multiply(&[t.a, t.b, t.c, t.d, t.e, t.f], ctm)
            }
            None => *ctm,
        };
        let (outline, _) = outline(c, &|x, y| to_pixels(&own, (x, y)))?;
        element |= tag == "rect";
        certain |= tag == "rect" && straight(ctm) && straight(&own) && own[0] * ctm[0] > 0.0 && own[3] * ctm[3] > 0.0;
        path.extend(outline);
        shapes += 1;
    }
    if shapes == 0 {
        return Some(None);
    }
    // One without an area lets nothing through, in a way not looked at.
    if path.is_empty() {
        return None;
    }
    let doubt = !certain && lone_box(&path, 1e-6);
    // One that also draws its last side comes back beside where it began (4 of
    // 1,300 were a level off along a side).
    if doubt && path.len() > 5 {
        return None;
    }
    Some(Some(Through { even_odd: false, rect: lone_box(&path, 0.0), doubt, svg: true, element, of: n.id().get(), path }))
}

/// Whether a path is a lone upright rectangle (within so many pixels), which is
/// a clip of another kind.
fn lone_box(path: &[Element], within: f64) -> bool {
    let (Some(Element::Move(a)), Some(Element::Close)) = (path.first(), path.last()) else { return false };
    let mut corners = vec![*a];
    for e in &path[1..path.len() - 1] {
        let Element::Line(b) = e else { return false };
        corners.push(*b);
    }
    if corners.len() == 5 && (corners[4].x - a.x).abs() <= within && (corners[4].y - a.y).abs() <= within {
        corners.pop();
    }
    let level = |i: usize| (corners[i].y - corners[(i + 1) % 4].y).abs() <= within;
    let plumb = |i: usize| (corners[i].x - corners[(i + 1) % 4].x).abs() <= within;
    corners.len() == 4 && ((0..4).all(|i| if i % 2 == 0 { level(i) } else { plumb(i) }) || (0..4).all(|i| if i % 2 == 0 { plumb(i) } else { level(i) }))
}

/// Whether a rectangle has all of a canvas in it.
fn around(path: &[Element], (w, h): (f64, f64)) -> bool {
    bounds(path, &|p| (p.x, p.y)).is_some_and(|[l, b, r, t]| l <= 0.0 && b <= 0.0 && r >= w && t >= h)
}

/// `fills` drawn apart, then with this opacity.
fn apart(fills: Vec<Fill>, opacity: f64) -> Fill {
    Fill { hair: None, path: Vec::new(), even_odd: false, clip: None, stroke: None, colour: [0; 4], deep: None, gradient: None, shading: None, whole: None, image: None, layer: Some(crate::pdf::Layer { fills, opacity: (opacity * 255.0).round() as u8, alpha: opacity, srgb: true, mask: None, direct: false }), blend: Default::default() }
}

/// The gradient `id` for the shape `path` (in pixels; a stroke's
/// outline, when `stroked`) of the element `n`, whose user space `ctm` is from; None for one this can't draw.
fn gradient(n: roxmltree::Node, id: &str, path: &[Element], stroked: bool, opacity: f64, ctm: &Matrix, scale: f64, to_pixels: &dyn Fn(&Matrix, (f64, f64)) -> Point) -> Option<Gradient> {
    let root = n.document().root_element();
    // CoreSVG ignores `spreadMethod` (a probe of each).
    let g = root.descendants().find(|c| c.attribute("id") == Some(id)).filter(|c| ["linearGradient", "radialGradient"].contains(&c.tag_name().name()))?;
    let radial = g.tag_name().name() == "radialGradient";
    let ends: &[&str] = if radial { &["cx", "cy", "r", "fx", "fy"] } else { &["x1", "y1", "x2", "y2"] };
    if !g.attributes().all(|a| ends.contains(&a.name()) || ["id", "gradientUnits", "gradientTransform", "spreadMethod"].contains(&a.name())) {
        return None;
    }
    let mut stops = Vec::new();
    for s in g.children().filter(|c| c.is_element()) {
        if s.tag_name().name() != "stop" || !s.attributes().all(|a| ["offset", "stop-color", "stop-opacity", "style"].contains(&a.name())) {
            return None;
        }
        let (mut colour, mut alpha) = (svgtypes::Color::black(), 1.0);
        let mut set = |name: &str, v: &str| -> Option<()> {
            match name {
                "stop-color" => colour = plain(v.trim()).filter(|c| c.alpha == 255)?,
                "stop-opacity" => alpha = self::opacity(v)?,
                _ => return None,
            }
            Some(())
        };
        for name in ["stop-color", "stop-opacity"] {
            if let Some(v) = s.attribute(name) {
                set(name, v)?;
            }
        }
        for (name, v) in declarations(s.attribute("style").unwrap_or(""))? {
            set(&name, &v)?;
        }
        let at = share(s.attribute("offset").unwrap_or("0")).filter(|o| (0.0..=1.0).contains(o))?;
        let c = |v: u8| v as f64 / 255.0;
        stops.push(Stop { colour: [c(colour.red), c(colour.green), c(colour.blue), alpha * opacity], at });
    }
    if stops.len() < 2 {
        return None;
    }
    let user = match g.attribute("gradientUnits") {
        Some("userSpaceOnUse") => true,
        None | Some("objectBoundingBox") => false,
        Some(_) => return None,
    };
    // A percentage is its share of one in the user space too, as `x2`'s
    // default of 100% is; and an axis of no length runs one along x (eight
    // probes).
    let place = |name: &str, none: f64| g.attribute(name).map_or(Some(none), share);
    let (from, mut to) = ((place("x1", 0.0)?, place("y1", 0.0)?), (place("x2", 1.0)?, place("y2", 0.0)?));
    if from == to {
        to.0 += 1.0;
    }
    // From the gradient's space to the shape's.
    let mut space: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    if let Some(t) = g.attribute("gradientTransform") {
        let t: svgtypes::Transform = t.parse().ok()?;
        space = [t.a, t.b, t.c, t.d, t.e, t.f];
    }
    if !user {
        // The box around the shape in its own space.
        let origin = to_pixels(ctm, (0.0, 0.0));
        let (i, j) = (to_pixels(ctm, (1.0, 0.0)), to_pixels(ctm, (0.0, 1.0)));
        let (a, b, c, d) = (i.x - origin.x, i.y - origin.y, j.x - origin.x, j.y - origin.y);
        let det = a * d - b * c;
        if det == 0.0 {
            return None;
        }
        let back = |p: Point| (((p.x - origin.x) * d - (p.y - origin.y) * c) / det, ((p.y - origin.y) * a - (p.x - origin.x) * b) / det);
        // CoreGraphics' box of a path is that of its pixels, taken back; the
        // pixels of a circle, an ellipse and a `rect` are those of the box
        // around it here (a stroke's are its outline's).
        let around = |[x0, y0, x1, y1]: [f64; 4]| [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
        let pixels = match n.tag_name().name() {
            "circle" | "ellipse" | "rect" if !stroked => {
                let corners = around(bounds(path, &back)?).map(|(x, y)| Element::Line(Point { x: a * x + c * y + origin.x, y: b * x + d * y + origin.y }));
                bounds(&corners, &|p| (p.x, p.y))?
            }
            _ => bounds(path, &|p| (p.x, p.y))?,
        };
        let corners = around(pixels).map(|(x, y)| Element::Line(Point { x, y }));
        let [x0, y0, x1, y1] = bounds(&corners, &back)?;
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        space = multiply(&space, &[x1 - x0, 0.0, 0.0, y1 - y0, x0, y0]);
    }
    let space = multiply(&space, ctm);
    if radial {
        let (centre, r) = ((place("cx", 0.5)?, place("cy", 0.5)?), place("r", 0.5)?);
        let focus = (place("fx", centre.0)?, place("fy", centre.1)?);
        let [a, b, c, d, ..] = space;
        // Pixels to the gradient's space.
        let at = to_pixels(&space, (0.0, 0.0));
        let (a, b, c, d) = (a * scale, -b * scale, c * scale, -d * scale);
        let det = a * d - b * c;
        // From a focus outside the circle CoreGraphics draws a cone.
        if det == 0.0 || r <= 0.0 || (centre.0 - focus.0).hypot(centre.1 - focus.1) >= r {
            return None;
        }
        let back = [d / det, -c / det, (c * at.y - d * at.x) / det, -b / det, a / det, (b * at.x - a * at.y) / det];
        return Some(Gradient::radial(&stops, (r + (centre.0 - focus.0).hypot(centre.1 - focus.1)) * a.hypot(b), back, focus, centre, r));
    }
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let (start, end) = (to_pixels(&space, from), to_pixels(&space, to));
    // Unit steps of the gradient's space in pixels, and back.
    let (a, b, c, d) = (space[0] * scale, -space[1] * scale, space[2] * scale, -space[3] * scale);
    if a * d - b * c == 0.0 || (dx == 0.0 && dy == 0.0) {
        return None;
    }
    let along = (end.x - start.x, end.y - start.y);
    let axis = Axis { start: (start.x, start.y), along, across: (c * dx - a * dy, d * dx - b * dy) };
    Some(Gradient::new(&stops, along.0.hypot(along.1), axis))
}

/// The box around a path's points, its curves' control points too, taken
/// through `back`.
fn bounds(path: &[Element], back: &dyn Fn(Point) -> (f64, f64)) -> Option<[f64; 4]> {
    let points = path.iter().flat_map(|e| match *e {
        Element::Move(p) | Element::Line(p) => vec![p],
        Element::Cubic(a, b, c) => vec![a, b, c],
        Element::Quadratic(a, b) => vec![a, b],
        Element::Close => vec![],
    });
    points.map(back).map(|p| [p.0, p.1, p.0, p.1]).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
}

/// The cubics of an SVG arc from `from` to `to`, as CoreSVG has them (20
/// arcs, their curves read from its drawing into a PDF): quarter turns from
/// its start and one for the rest, SVG's own conversion from ends to centre
/// (its appendix B.2.4) with radii too short scaled up. Where a radius just
/// reaches, what rounding leaves shows, as the square root of it, in a
/// symbol's depth: products taken left to right and fused into the sums, as
/// arm64 compiles them, and angles by arc cosine (the depths of 76 of 80
/// half circles made to end on the baseline, to a float32's last digits; the
/// other four are circles turned by 45 or 90 degrees).
pub fn arc(from: (f64, f64), radii: (f64, f64), rotation: f64, large: bool, sweep: bool, to: (f64, f64)) -> Option<Vec<[(f64, f64); 3]>> {
    use std::f64::consts::{FRAC_PI_2, TAU};
    let (mut rx, mut ry) = (radii.0.abs(), radii.1.abs());
    if rx == 0.0 || ry == 0.0 || from == to {
        return None;
    }
    let (sin, cos) = rotation.to_radians().sin_cos();
    let (dx, dy) = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    let (x, y) = (cos.mul_add(dx, sin * dy), (-sin).mul_add(dx, cos * dy));
    let size = (x * x) / (rx * rx) + (y * y) / (ry * ry);
    if size > 1.0 {
        (rx, ry) = (rx * size.sqrt(), ry * size.sqrt());
    }
    // rx²ry² − rx²y² − ry²x² over rx²y² + ry²x².
    let over = (-(ry * ry * x)).mul_add(x, (-(rx * rx * y)).mul_add(y, rx * rx * ry * ry));
    let under = (ry * ry * x).mul_add(x, rx * rx * y * y);
    let k = (over / under).max(0.0).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let (u, v) = (k * rx * y / ry, -k * ry * x / rx);
    let (cx, cy) = (cos.mul_add(u, -(sin * v)) + (from.0 + to.0) / 2.0, sin.mul_add(u, cos * v) + (from.1 + to.1) / 2.0);
    let angle = |a: (f64, f64), b: (f64, f64)| {
        let length = |p: (f64, f64)| p.0.mul_add(p.0, p.1 * p.1).sqrt();
        let turn = a.0.mul_add(b.1, -(a.1 * b.0));
        let cosine = a.0.mul_add(b.0, a.1 * b.1) / (length(a) * length(b));
        cosine.clamp(-1.0, 1.0).acos() * if turn < 0.0 { -1.0 } else { 1.0 }
    };
    let (first, last) = (((x - u) / rx, (y - v) / ry), ((-x - u) / rx, (-y - v) / ry));
    let start = angle((1.0, 0.0), first);
    let mut turn = angle(first, last);
    if sweep && turn < 0.0 {
        turn += TAU;
    } else if !sweep && turn > 0.0 {
        turn -= TAU;
    }
    let sign = turn.signum();
    let at = |a: f64, b: f64| (cx + cos * rx * a - sin * ry * b, cy + sin * rx * a + cos * ry * b);
    let (mut angle, mut left) = (start, turn.abs());
    let mut out = Vec::new();
    while left > 1e-9 {
        let step = left.min(FRAC_PI_2);
        let k = 4.0 / 3.0 * (step / 4.0).tan() * sign;
        let ((s0, c0), (s1, c1)) = (angle.sin_cos(), (angle + sign * step).sin_cos());
        out.push([at(c0 - k * s0, s0 + k * c0), at(c1 + k * s1, s1 - k * c1), at(c1, s1)]);
        angle += sign * step;
        left -= step;
    }
    Some(out)
}

/// A path upside down, and its x times `across`.
pub fn mirrored(path: &[Element], across: f64) -> Vec<Element> {
    let mut at = Point { x: 0.0, y: 0.0 };
    let m = |p: Point| Point { x: p.x * across, y: -p.y };
    let mut out = Vec::new();
    for e in path {
        let e = match *e {
            Element::Move(p) => (Element::Move(m(p)), p),
            Element::Line(p) => (Element::Line(m(p)), p),
            Element::Cubic(a, b, c) => (Element::Cubic(m(a), m(b), m(c)), c),
            // As the cubic it is, for its stroke.
            Element::Quadratic(c, p) => {
                let third = |e: Point| Point { x: (e.x + 2.0 * c.x) / 3.0, y: (e.y + 2.0 * c.y) / 3.0 };
                (Element::Cubic(m(third(at)), m(third(p)), m(p)), p)
            }
            Element::Close => (Element::Close, at),
        };
        out.push(e.0);
        at = e.1;
    }
    out
}

#[cfg(test)]
mod tests {
    /// SVGs of ours through a clip path (data/svg_clips.txt), drawn as macOS 27.2 does.
    #[test]
    fn clips_are_coresvg_s() {
        use sha2::{Digest, Sha256};
        let mut wrong = Vec::new();
        for line in include_str!("../data/svg_clips.txt").lines().filter(|l| !l.starts_with('#')) {
            let [kind, scale, want, rest] = line.splitn(4, ' ').collect::<Vec<_>>()[..] else { panic!("{line}") };
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" {rest}"#);
            let scale: f64 = scale.parse().unwrap();
            let (fills, known) = super::fills(svg.as_bytes(), scale, 24.0, false).unwrap_or_else(|| panic!("{kind}: not drawn"));
            let side = 24 * scale as usize;
            let (drawn, sure) = crate::vector::draw_fills(&fills, 1.0, None, false, side, side);
            if !(known && sure) || Sha256::digest(&drawn).iter().map(|b| format!("{b:02x}")).collect::<String>() != want {
                wrong.push(kind);
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// What isn't known of a clip isn't drawn: one in another, with an
    /// opacity, and a box a last bit decides about that draws its last side.
    #[test]
    fn other_clips_are_refused() {
        let drawn = |view: &str, body: &str| {
            let clip = r#"<clipPath id="a"><path d="M2 3h9v9z"/></clipPath><clipPath id="b"><path d="M4.02 -0.14h9.68v6.91h-9.68v-6.91z"/></clipPath><linearGradient id="g"><stop/><stop offset="1" stop-color="red"/></linearGradient>"#;
            super::fills(format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="{view}">{body}{clip}</svg>"#).as_bytes(), 1.0, 24.0, false).is_some()
        };
        let shape = r#"<path d="M1 1h9v9z"/>"#;
        assert!(drawn("0 0 24 24", &format!(r#"<g clip-path="url(#a)">{shape}</g>"#)));
        assert!(!drawn("0 0 24 24", &format!(r#"<g clip-path="url(#a)"><g clip-path="url(#b)">{shape}</g></g>"#)));
        assert!(!drawn("0 0 24 24", &format!(r#"<g clip-path="url(#a)" opacity=".5">{shape}</g>"#)));
        assert!(drawn("0 0 24 24", r##"<g clip-path="url(#a)"><path fill="url(#g)" d="M1 1h9v9z"/></g>"##));
        assert!(drawn("0 0 24 24", &format!(r#"<g clip-path="url(#b)">{shape}</g>"#)));
        assert!(!drawn("2 3 20 20", &format!(r#"<g clip-path="url(#b)">{shape}</g>"#)));
    }

    /// Gradients through a clip are drawn, and warned of or refused where what was
    /// painted before leaves something not known.
    #[test]
    fn gradients_go_through_clips() {
        let sure = |body: &str| {
            let clips = r#"<clipPath id="path"><path d="M2 3h9v9z"/></clipPath><clipPath id="box"><path d="M2 2h12v12H2z"/></clipPath><clipPath id="part"><path d="M2.5 2h12v12h-12z"/></clipPath><clipPath id="element"><rect x="4" y="4" width="8" height="8"/></clipPath>"#;
            let gradient = r##"<linearGradient id="g" gradientUnits="userSpaceOnUse" x1="1" x2="20" y1="0" y2="0"><stop stop-color="#00f"/><stop offset="1" stop-color="red"/></linearGradient>"##;
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">{body}<defs>{clips}{gradient}</defs></svg>"#);
            let (fills, known) = super::fills(svg.as_bytes(), 1.0, 24.0, false)?;
            Some(known && crate::vector::draw_fills(&fills, 1.0, None, false, 24, 24).1)
        };
        let shape = |clip: &str, fill: &str, d: &str| format!(r#"<g clip-path="url(#{clip})"><path fill="{fill}" d="{d}"/></g>"#);
        let (curve, square) = ("M1 1h9v9z", "M3 3h6v6H3z");
        for clip in ["path", "box", "part", "element"] {
            assert_eq!(sure(&shape(clip, "url(#g)", curve)), Some(true), "{clip}");
            assert_eq!(sure(&shape(clip, "url(#g)", square)), Some(true), "{clip}");
        }
        // Twice through a path.
        assert_eq!(sure(&shape("path", "url(#g)", curve).repeat(2)), Some(false));
        // Through a rectangle in one that ends inside a pixel, and is no `path`.
        let first = shape("part", "red", curve);
        assert_eq!(sure(&format!("{first}{}", shape("box", "url(#g)", square))), Some(true));
        assert_eq!(sure(&format!("{first}{}", shape("element", "red", curve))), Some(false));
        // In another shape, through a rectangle in another.
        assert_eq!(sure(&format!("{}{}", shape("box", "red", curve), shape("element", "url(#g)", curve))), Some(false));
        // One with nothing in it fills all the clip, or the canvas without one.
        assert_eq!(sure(&shape("box", "url(#g)", "")), None);
        for nothing in ["<path fill=\"url(#g)\" d=\"\"/>", "<rect fill=\"url(#g)\" width=\"0\" height=\"5\"/>", "<path stroke=\"url(#g)\" fill=\"none\" d=\"\"/>"] {
            assert_eq!(sure(nothing), None, "{nothing}");
        }
        assert_eq!(sure(r#"<path fill="red" d=""/>"#), Some(true));
    }
}
