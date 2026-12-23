//! An SVG of opaque fills and strokes as paths in pixels, read in double
//! precision as CoreSVG reads it (crate::vector draws them with
//! crate::cgraster): usvg keeps paths in float32, which CoreGraphics' 1/4096
//! grid shows at 2x and 3x (a probe of a circle, byte-identical to Xcode's at
//! 1x only).
//!
//! What it reads: the root's size and view box (fitted to it centred, the
//! default `xMidYMid meet`); groups, and a clip over the whole view box;
//! paths of lines, cubics and arcs (quadratics aren't established);
//! rectangles, rounded ones too; circles and ellipses as four cubics
//! (`κ = 0.5522847498`, a probe of every start and direction, all the same);
//! lines, polylines and polygons; transforms; `fill` and `fill-rule`; and
//! `stroke` with its width, caps, joins and miter limit, for widths over a
//! pixel, as the fill of its outline (crate::cgstroke). Those are read from
//! attributes, `style` and style sheets of classes. Anything else (dashes,
//! opacity, other clips, masks, other elements) is None, for the other
//! drawing.

use crate::cgraster::{Element, Point};
use crate::cgstroke::{Cap, Join, Style};
use crate::pdf::Fill;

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
/// always matched CoreGraphics'; None where it holds anything else.
pub fn fills(data: &[u8], scale: f64, height: f64) -> Option<(Vec<Fill>, bool)> {
    let text = std::str::from_utf8(data).ok()?;
    let doc = roxmltree::Document::parse_with_options(text, roxmltree::ParsingOptions { allow_dtd: false, ..Default::default() }).ok()?;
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
    let to_pixels = |m: &Matrix, (x, y): (f64, f64)| {
        let (x, y) = (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        Point { x: x * scale, y: (height - y) * scale }
    };
    let sheet = sheet(root)?;
    let mut out = (Vec::new(), true);
    walk(root, &base, &Paint::default(), &sheet, scale, &to_pixels, &mut out)?;
    Some(out)
}

/// The painting properties an element inherits.
#[derive(Clone)]
struct Paint {
    fill: Option<[u8; 3]>,
    even_odd: bool,
    stroke: Option<[u8; 3]>,
    width: f64,
    style: Style,
}

impl Default for Paint {
    fn default() -> Paint {
        Paint { fill: Some([0, 0, 0]), even_odd: false, stroke: None, width: 1.0, style: Style { join: Join::Miter, cap: Cap::Butt, miter_limit: 4.0 } }
    }
}

const PROPERTIES: [&str; 10] = ["fill", "fill-rule", "stroke", "stroke-width", "stroke-linecap", "stroke-linejoin", "stroke-miterlimit", "stroke-dasharray", "display", "visibility"];

impl Paint {
    /// Sets one property; None for a value this can't draw.
    fn set(&mut self, name: &str, value: &str) -> Option<()> {
        let colour = |v: &str| -> Option<Option<[u8; 3]>> {
            if v == "none" {
                return Some(None);
            }
            let c: svgtypes::Color = v.parse().ok()?;
            (c.alpha == 255).then_some(Some([c.red, c.green, c.blue]))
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
            // CoreSVG draws hidden elements like others (nine probes).
            ("display" | "visibility", _) => {}
            // About the whole document's backdrop, which filters alone use.
            ("enable-background", _) => {}
            _ => return None,
        }
        Some(())
    }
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
        "g" if n.attribute("clip-path").is_none_or(|c| clips_nothing(n, c)) => &["clip-path"],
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
        let allowed = geometry.contains(&name) || PROPERTIES.contains(&name) || ["transform", "id", "class", "style", "data-name"].contains(&name) || (tag == "g" && name == "filter");
        // The root's namespace declarations come as attributes in no namespace.
        let namespace = a.namespace().is_some() || name == "xmlns";
        if !allowed && !namespace {
            return None;
        }
    }
    let ctm = match n.attribute("transform") {
        Some(t) => {
            let t: svgtypes::Transform = t.parse().ok()?;
            multiply(&[t.a, t.b, t.c, t.d, t.e, t.f], ctm)
        }
        None => *ctm,
    };
    // The style sheets' classes, the last of its `class` winning; then its
    // attributes, over them; then `style` (eleven probes).
    let mut paint = paint.clone();
    for class in n.attribute("class").unwrap_or("").split_whitespace() {
        for rule in sheet.iter().filter(|r| r.class == class && r.at < n.range().start) {
            for (name, value) in &rule.body {
                paint.set(name, value)?;
            }
        }
    }
    for name in PROPERTIES {
        if let Some(v) = n.attribute(name) {
            paint.set(name, v.trim())?;
        }
    }
    for (name, value) in declarations(n.attribute("style").unwrap_or(""))? {
        // CoreSVG draws a group as if its filter weren't there (a shape's it
        // applies).
        if tag != "g" || name != "filter" {
            paint.set(&name, &value)?;
        }
    }
    let p = |x: f64, y: f64| to_pixels(&ctm, (x, y));
    let mut path = Vec::new();
    match tag {
        "svg" | "g" => {
            for c in n.children().filter(|c| c.is_element()) {
                walk(c, &ctm, &paint, sheet, scale, to_pixels, out)?;
            }
            return Some(());
        }
        "path" => {
            let (mut cur, mut start, mut last_ctrl) = ((0.0, 0.0), (0.0, 0.0), None::<(f64, f64)>);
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
                    _ => return None,
                }
            }
        }
        "rect" => {
            let (x, y, w, h) = (number(n, "x")?, number(n, "y")?, number(n, "width")?, number(n, "height")?);
            if w <= 0.0 || h <= 0.0 {
                return Some(());
            }
            let radius = |name: &str| n.attribute(name).map(|_| number(n, name).filter(|r| *r >= 0.0));
            let (rx, ry) = match (radius("rx"), radius("ry")) {
                (None, None) => (0.0, 0.0),
                (Some(r), None) | (None, Some(r)) => (r?, r?),
                (Some(rx), Some(ry)) => (rx?, ry?),
            };
            let (rx, ry) = (rx.min(w / 2.0), ry.min(h / 2.0));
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
                return Some(());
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
        _ => unreachable!(),
    }
    let stroke = match paint.stroke {
        Some(colour) if paint.width > 0.0 => {
            // A similarity, so the stroke keeps one width, over a pixel.
            let [a, b, c, d, ..] = ctm;
            if (a * a + b * b - c * c - d * d).abs() > 1e-12 || (a * c + b * d).abs() > 1e-12 {
                return None;
            }
            let width = paint.width * a.hypot(b) * scale;
            if width <= 1.0 {
                return None;
            }
            // Outlined as the SVG is, y down, which isn't the outline's mirror
            // image drawn y up.
            let (outline, sure) = crate::cgstroke::stroke(&mirrored(&path), width, &paint.style);
            out.1 &= sure;
            Some(Fill { path: mirrored(&outline), even_odd: false, colour })
        }
        _ => None,
    };
    // A line has no inside.
    if let Some(colour) = paint.fill.filter(|_| tag != "line") {
        out.0.push(Fill { path, even_odd: paint.even_odd, colour });
    }
    out.0.extend(stroke);
    Some(())
}

/// Whether the `clip-path` of `n` is a rectangle over the whole view box,
/// as design tools write; CoreSVG draws as without it.
fn clips_nothing(n: roxmltree::Node, value: &str) -> bool {
    let root = n.document().root_element();
    let inside = || {
        let id = value.trim().strip_prefix("url(#")?.strip_suffix(')')?;
        let clip = root.descendants().find(|c| c.tag_name().name() == "clipPath" && c.attribute("id") == Some(id))?;
        let mut children = clip.children().filter(|c| c.is_element());
        let rect = children.next().filter(|r| r.tag_name().name() == "rect")?;
        let plain = clip.attributes().all(|a| a.name() == "id") && rect.attributes().all(|a| ["x", "y", "width", "height", "fill"].contains(&a.name()));
        // In the root's own space.
        let moved = n.ancestors().any(|a| a.attribute("transform").is_some());
        let view: Vec<f64> = root.attribute("viewBox")?.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).map(|s| s.parse().ok()).collect::<Option<_>>()?;
        let [vx, vy, vw, vh] = view[..] else { return None };
        let (x, y, w, h) = (number(rect, "x")?, number(rect, "y")?, number(rect, "width")?, number(rect, "height")?);
        Some(plain && !moved && children.next().is_none() && x <= vx && y <= vy && x + w >= vx + vw && y + h >= vy + vh)
    };
    inside().unwrap_or(false)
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

/// A path upside down.
fn mirrored(path: &[Element]) -> Vec<Element> {
    let m = |p: Point| Point { x: p.x, y: -p.y };
    path.iter()
        .map(|e| match *e {
            Element::Move(p) => Element::Move(m(p)),
            Element::Line(p) => Element::Line(m(p)),
            Element::Cubic(a, b, c) => Element::Cubic(m(a), m(b), m(c)),
            Element::Close => Element::Close,
        })
        .collect()
}
